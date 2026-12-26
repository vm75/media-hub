//! Persistent acquisition of authorized media.
mod names;
use crate::{
    finish_playback, resolve_playback, Command, Episode, PortalSender, Reply, Selection, Store,
};
use media_hub_library::{Entry, Item, Transfer, TransferState, TransferTarget};
use media_hub_providers::stalker::{Playback, Stalker};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command as Process, Stdio},
    time::{Duration, Instant},
};
use tokio::sync::{oneshot, watch};

const POLL: Duration = Duration::from_millis(400);

/// Holds the source open until the capture process is reaped.
pub struct CaptureLink {
    playback: Playback,
    release: oneshot::Sender<()>,
    finished: oneshot::Receiver<()>,
}

impl CaptureLink {
    async fn finish(self) {
        let _ = self.release.send(());
        let _ = tokio::time::timeout(Duration::from_secs(3), self.finished).await;
    }
}

pub(crate) async fn resolve_capture(
    mut portal: Stalker,
    selection: Selection,
    reply: Reply<CaptureLink>,
) {
    if reply.is_closed() {
        return;
    }
    match resolve_playback(&mut portal, &selection, None).await {
        Ok(playback) => {
            let (release, released) = oneshot::channel();
            let (done, finished) = oneshot::channel();
            let link = CaptureLink {
                playback: playback.clone(),
                release,
                finished,
            };
            if reply.send(Ok(link)).is_ok() {
                let _ = released.await;
            }
            finish_playback(Some(&mut portal), &playback, None).await;
            let _ = done.send(());
        }
        Err(_) => {
            let _ = reply.send(Err(
                "The portal could not open the media for capture.".into()
            ));
        }
    }
}

#[derive(Clone, Default)]
struct Connection {
    account: Option<String>,
    shutdown: bool,
}

#[derive(Clone)]
pub struct Transfers {
    root: PathBuf,
    store: Store,
    connection: watch::Sender<Connection>,
    done: watch::Receiver<bool>,
}

impl Transfers {
    pub fn open(root: PathBuf, store: Store, portal: PortalSender) -> Result<Self, String> {
        Self::open_inner(root, store, portal, None, None, None)
    }

    /// Server workers are permanently scoped to a portal and share its playback permit.
    pub fn open_scoped(
        root: PathBuf,
        store: Store,
        portal: PortalSender,
        account: String,
        permit: std::sync::Arc<crate::playback::StreamLimit>,
    ) -> Result<Self, String> {
        Self::open_inner(root, store, portal, Some(account), None, Some(permit))
    }

    pub fn open_catalog_scoped(
        root: PathBuf,
        store: Store,
        portal: PortalSender,
        account: String,
        permit: std::sync::Arc<crate::playback::StreamLimit>,
    ) -> Result<Self, String> {
        let prefix = media_hub_library::catalog_namespace_prefix(&account);
        Self::open_inner(
            root,
            store,
            portal,
            Some(account),
            Some(prefix),
            Some(permit),
        )
    }

    fn open_inner(
        root: PathBuf,
        store: Store,
        portal: PortalSender,
        scope: Option<String>,
        namespace_prefix: Option<String>,
        permit: Option<std::sync::Arc<crate::playback::StreamLimit>>,
    ) -> Result<Self, String> {
        let mut directory = fs::DirBuilder::new();
        directory.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            directory.mode(0o700);
        }
        directory
            .create(&root)
            .map_err(|_| "Could not create the downloads directory.")?;
        let lock_name = if let Some(account) = &scope {
            use sha2::{Digest, Sha256};
            format!(".lock-{:x}", Sha256::digest(account.as_bytes()))
        } else {
            ".lock".into()
        };
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(lock_name))
            .map_err(|_| "Could not open the download queue lock.")?;
        lock.try_lock()
            .map_err(|_| "The download queue is already open.")?;
        let (connection, receiver) = watch::channel(Connection::default());
        let (ended, done) = watch::channel(false);
        let worker = Worker {
            root: root.clone(),
            store: store.clone(),
            portal,
            scope,
            namespace_prefix,
            permit,
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .map_err(|_| "Could not start the transfer worker.")?;
        let (start, started) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("media-transfers".into())
            .spawn(move || {
                runtime.block_on(async {
                    let recovery = worker.recover().await;
                    let ready = recovery.is_ok();
                    if start.send(recovery).is_err() || !ready {
                        return;
                    }
                    tokio::join!(
                        worker.lane(receiver.clone(), false),
                        worker.lane(receiver, true)
                    );
                });
                drop(lock);
                ended.send_replace(true);
            })
            .map_err(|_| "Could not start the transfer worker.")?;
        started
            .recv()
            .map_err(|_| "Could not start the transfer worker.")??;
        Ok(Self {
            root,
            store,
            connection,
            done,
        })
    }

    pub fn connected(&self, account: String) {
        self.connection
            .send_modify(|connected| connected.account = Some(account));
    }

    pub fn disconnected(&self) {
        self.connection
            .send_modify(|connected| connected.account = None);
    }

    pub async fn shutdown(&self) {
        self.connection
            .send_modify(|connected| connected.shutdown = true);
        let _ = self.done.clone().wait_for(|done| *done).await;
    }

    pub async fn enqueue(&self, account: String, selection: Selection) -> Result<i64, String> {
        let item = selection.entry.item;
        let target = match (selection.episode, item.kind.as_str()) {
            (Some(e), "episode") => TransferTarget::Episode {
                movie: e.movie,
                season: e.season,
                episode: e.id,
                number: e.number,
            },
            (None, "movie") if !is_series(&item.raw) => TransferTarget::Movie(item.id),
            (None, "live") => TransferTarget::Live(item.id),
            _ => return Err("Select a movie, episode, or live channel.".into()),
        };
        if matches!(target, TransferTarget::Live(_))
            && self.connection.borrow().account.as_ref() != Some(&account)
        {
            return Err("Connect to this channel's portal before recording.".into());
        }
        self.store
            .run(move |db| db.enqueue_transfer(&account, &target, &item.title))
            .await?
            .ok_or_else(|| "A different channel is already queued or recording.".into())
    }

    pub async fn enqueue_catchup(
        &self,
        account: String,
        channel: Item,
        date: String,
        program: media_hub_providers::stalker::ArchiveProgram,
    ) -> Result<i64, String> {
        let target = TransferTarget::Catchup {
            channel: channel.id,
            date,
            program: program.id,
            channel_title: channel.title,
            start: program.start,
        };
        self.store
            .run(move |db| db.enqueue_transfer(&account, &target, &program.title))
            .await?
            .ok_or_else(|| "Could not queue the catch-up download.".into())
    }

    pub async fn list(&self, account: String) -> Result<Vec<Transfer>, String> {
        self.store.run(move |db| db.transfers(&account)).await
    }

    pub async fn stop(&self, account: String, id: i64) -> Result<(), String> {
        self.store
            .run(move |db| db.stop_transfer(&account, id))
            .await?
            .then_some(())
            .ok_or_else(|| "This transfer is no longer queued or running.".into())
    }

    pub async fn retry(&self, account: String, id: i64) -> Result<(), String> {
        self.store
            .run(move |db| db.retry_transfer(&account, id))
            .await?
            .then_some(())
            .ok_or_else(|| "Only failed or canceled downloads can be retried.".into())
    }

    pub async fn remove(&self, account: String, id: i64) -> Result<(), String> {
        let root = self.root.clone();
        let removed = self
            .store
            .run(move |db| {
                let job = db.transfer(&account, id)?;
                db.remove_transfer(&account, id, || {
                    let partial = partial_path(&root, id);
                    let saved =
                        (job.state == TransferState::Complete).then(|| saved_path(&root, &job));
                    for path in std::iter::once(partial).chain(saved) {
                        match fs::remove_file(path) {
                            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                                return Err(error)
                            }
                            _ => {}
                        }
                    }
                    Ok(())
                })
            })
            .await
            .map_err(|_| "Could not remove the saved transfer.")?;
        removed
            .then_some(())
            .ok_or_else(|| "Stop this transfer before removing it.".into())
    }

    pub async fn offline(&self, account: String, id: i64) -> Result<(Selection, PathBuf), String> {
        let root = self.root.clone();
        self.store
            .run(move |db| {
                let job = db
                    .transfer(&account, id)
                    .map_err(|_| "Saved media is unavailable.")?;
                let path = saved_path(&root, &job);
                if job.state != TransferState::Complete || file_size(&path) == 0 {
                    return Err("The saved media file is unavailable.");
                }
                Ok((selection(&job, None), path))
            })
            .await
    }
}

pub fn is_series(raw: &str) -> bool {
    let raw: serde_json::Value = serde_json::from_str(raw).unwrap_or_default();
    matches!(&raw["is_series"], flag if *flag == true || *flag == 1 || *flag == "1")
}

fn selection(job: &Transfer, item: Option<Item>) -> Selection {
    let episode = match &job.target {
        TransferTarget::Episode {
            movie,
            season,
            episode,
            number,
        } => Some(Episode {
            movie: movie.clone(),
            season: season.clone(),
            id: episode.clone(),
            number: number.clone(),
        }),
        _ => None,
    };
    let item = item.unwrap_or_else(|| {
        let (kind, id) = if job.target.channel_id().is_some() {
            ("recording", job.id.to_string())
        } else {
            (job.target.kind(), job.target.media_id())
        };
        Item {
            id,
            kind: kind.into(),
            title: job.title.clone(),
            raw: String::new(),
            added: None,
            parent: episode.as_ref().map(|e| e.movie.clone()),
        }
    });
    Selection {
        entry: Entry {
            channel_number: None,
            item,
            favorite: false,
            portal_favorite: false,
            watched: false,
            position: 0,
        },
        episode,
    }
}

fn saved_path(root: &Path, job: &Transfer) -> PathBuf {
    root.join(
        job.filename
            .clone()
            .unwrap_or_else(|| format!("{}.mkv", job.id)),
    )
}

fn published_size(root: &Path, job: &Transfer) -> i64 {
    let saved = saved_path(root, job);
    if job.filename.is_some() && !linked_file(&partial_path(root, job.id), &saved) {
        return 0;
    }
    file_size(&saved)
}

#[cfg(unix)]
fn linked_file(partial: &Path, saved: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::symlink_metadata(partial), fs::symlink_metadata(saved)) {
        (Ok(a), Ok(b)) => a.is_file() && b.is_file() && a.dev() == b.dev() && a.ino() == b.ino(),
        _ => false,
    }
}

#[cfg(not(unix))]
fn linked_file(_partial: &Path, _saved: &Path) -> bool {
    false
}
fn partial_path(root: &Path, id: i64) -> PathBuf {
    root.join(format!("{id}.part"))
}
fn file_size(path: &Path) -> i64 {
    fs::symlink_metadata(path)
        .ok()
        .filter(|m| m.is_file())
        .map_or(0, |m| i64::try_from(m.len()).unwrap_or(i64::MAX))
}

struct Worker {
    root: PathBuf,
    store: Store,
    portal: PortalSender,
    scope: Option<String>,
    namespace_prefix: Option<String>,
    permit: Option<std::sync::Arc<crate::playback::StreamLimit>>,
}

impl Worker {
    async fn recover(&self) -> Result<(), String> {
        let root = self.root.clone();
        let scope = self.scope.clone();
        let prefix = self.namespace_prefix.clone();
        self.store
            .run(move |db| {
                for (account, job) in db.interrupted_transfers()? {
                    if scope.as_ref().is_some_and(|scope| scope != &account)
                        && !prefix.as_ref().is_some_and(|p| account.starts_with(p))
                    {
                        continue;
                    }
                    let bytes = published_size(&root, &job);
                    if bytes > 0 {
                        db.recover_published_transfer(job.id, bytes)?;
                    } else {
                        db.finish_transfer(
                            &account,
                            job.id,
                            0,
                            Some("Recording was interrupted."),
                            true,
                            || Ok(()),
                        )?;
                    }
                    let _ = fs::remove_file(partial_path(&root, job.id));
                }
                if let Some(scope) = scope {
                    if let Some(prefix) = prefix {
                        db.cancel_catalog_recordings(&scope, &prefix)
                    } else {
                        db.cancel_account_recordings(&scope)
                    }
                } else {
                    db.cancel_pending_recordings(None)
                }
            })
            .await
    }

    async fn lane(&self, connection: watch::Receiver<Connection>, live: bool) {
        loop {
            let current = connection.borrow().clone();
            if current.shutdown || connection.has_changed().is_err() {
                return;
            }
            if let Some(account) = current.account {
                if self.scope.as_ref().is_some_and(|scope| scope != &account)
                    && !self
                        .namespace_prefix
                        .as_ref()
                        .is_some_and(|p| account.starts_with(p))
                {
                    tokio::time::sleep(POLL).await;
                    continue;
                }
                let _permit = if let Some(permit) = &self.permit {
                    // Never interrupt a Play request just to poll an empty queue.
                    let scope = account.clone();
                    if !self
                        .store
                        .run(move |db| db.has_queued_transfer(&scope, live))
                        .await
                        .unwrap_or(false)
                    {
                        tokio::time::sleep(POLL).await;
                        continue;
                    }
                    match permit.try_acquire() {
                        Some(permit) => Some(permit),
                        None => {
                            tokio::time::sleep(POLL).await;
                            continue;
                        }
                    }
                } else {
                    None
                };
                let scoped = self.scope.is_some();
                let scope = account.clone();
                match self
                    .store
                    .run(move |db| {
                        if live && !scoped {
                            db.cancel_pending_recordings(Some(&scope))?;
                        }
                        db.claim_transfer(&scope, live)
                    })
                    .await
                {
                    Ok(Some(mut job)) => {
                        let (root, scope, pending) =
                            (self.root.clone(), account.clone(), job.clone());
                        let filename = self
                            .store
                            .run(move |db| names::reserve(db, &root, &scope, &pending))
                            .await;
                        let result = match filename {
                            Ok(filename) => {
                                job.filename = Some(filename);
                                self.capture(&account, &job, &connection).await
                            }
                            Err(error) => Outcome {
                                error: Some(error),
                                resume: false,
                            },
                        };
                        loop {
                            if let Err(error) = self.commit(&account, &job, &result).await {
                                eprintln!("Could not commit transfer result: {error}");
                                if connection.borrow().shutdown || connection.has_changed().is_err()
                                {
                                    return;
                                }
                                tokio::time::sleep(Duration::from_secs(2)).await;
                            } else {
                                break;
                            }
                        }
                        continue;
                    }
                    Ok(None) => {}
                    Err(error) => eprintln!("Could not read the transfer queue: {error}"),
                }
            }
            tokio::time::sleep(POLL).await;
        }
    }

    async fn commit(&self, account: &str, job: &Transfer, outcome: &Outcome) -> Result<(), String> {
        let account = account.to_owned();
        let id = job.id;
        let partial = partial_path(&self.root, id);
        let saved = saved_path(&self.root, job);
        let published = published_size(&self.root, job);
        let bytes = published.max(file_size(&partial));
        let outcome = if outcome.error.is_none()
            && published == 0
            && File::open(&partial)
                .and_then(|file| file.sync_all())
                .is_err()
        {
            Outcome::failed("Could not save the media file.")
        } else {
            outcome.clone()
        };
        self.store
            .run(move |db| {
                db.finish_transfer(
                    &account,
                    id,
                    bytes,
                    outcome.error.as_deref(),
                    outcome.resume,
                    || {
                        if published > 0 {
                            return Ok(());
                        }
                        if bytes == 0 {
                            return Err(std::io::ErrorKind::UnexpectedEof.into());
                        }
                        // Keep the staging inode until SQLite commits so recovery can
                        // distinguish our published file from an unrelated filename collision.
                        fs::hard_link(&partial, &saved)
                    },
                )
                .map_err(|error| error.to_string())?;
                let _ = fs::remove_file(partial);
                Ok::<_, String>(())
            })
            .await
    }

    async fn capture(
        &self,
        account: &str,
        job: &Transfer,
        connection: &watch::Receiver<Connection>,
    ) -> Outcome {
        let partial = partial_path(&self.root, job.id);
        if let Err(error) = fs::remove_file(&partial) {
            if error.kind() != std::io::ErrorKind::NotFound {
                return Outcome::failed("Could not clear the incomplete media file.");
            }
        }
        let live = job.target.kind() == "live";
        let link = self.source(account, job);
        tokio::pin!(link);
        let mut poll = tokio::time::interval(POLL);
        let link = loop {
            tokio::select! {
                result = &mut link => match result {
                    Ok(link) => break link,
                    Err(_) => return Outcome::failed("Could not open the media source."),
                },
                _ = poll.tick() => match self.control(account, job.id, live, 0, connection).await {
                    Control::Run => {}
                    Control::Stop => return Outcome::failed("Capture stopped before any media was saved."),
                    Control::Suspend => return Outcome::suspended(),
                },
            }
        };
        let outcome = match CaptureProcess::start(&link.playback, &partial) {
            Ok(mut child) => loop {
                let bytes = file_size(&partial);
                let control = self.control(account, job.id, live, bytes, connection).await;
                match control {
                    Control::Suspend if !live => break Outcome::suspended(),
                    Control::Stop if !live => break Outcome::failed("Download canceled."),
                    Control::Stop | Control::Suspend => child.stop(),
                    Control::Run => {}
                }
                match child.result() {
                    Ok(Some(true)) if bytes > 0 || file_size(&partial) > 0 => {
                        break Outcome::complete()
                    }
                    Ok(Some(_)) | Err(_) => {
                        break Outcome::failed("FFmpeg could not save playable media.")
                    }
                    Ok(None) => {}
                }
                tokio::time::sleep(POLL).await;
            },
            Err(error) => Outcome::failed(error),
        };
        // The capture process drops (and is reaped) before the portal link is released.
        link.finish().await;
        outcome
    }

    async fn source(&self, account: &str, job: &Transfer) -> Result<CaptureLink, String> {
        let item = match &job.target {
            TransferTarget::Movie(id) | TransferTarget::Live(id) => {
                let (scope, id, kind) = (account.to_owned(), id.clone(), job.target.kind());
                Some(
                    self.store
                        .run(move |db| db.transfer_item(&scope, kind, &id))
                        .await?,
                )
            }
            TransferTarget::Catchup {
                channel,
                date,
                program,
                ..
            } => Some(Item {
                id: channel.clone(),
                kind: "catchup".into(),
                title: job.title.clone(),
                raw: serde_json::json!({ "date": date, "program": program }).to_string(),
                added: None,
                parent: None,
            }),
            TransferTarget::Episode { .. } => None,
        };
        let (reply, result) = oneshot::channel();
        self.portal
            .send(Command::Capture {
                account: account.into(),
                selection: selection(job, item),
                reply,
            })
            .map_err(|_| "The portal worker is unavailable.")?;
        result
            .await
            .map_err(|_| "The portal worker is unavailable.")?
    }

    async fn control(
        &self,
        account: &str,
        id: i64,
        live: bool,
        bytes: i64,
        connection: &watch::Receiver<Connection>,
    ) -> Control {
        let scope = account.to_owned();
        match self
            .store
            .run(move |db| db.transfer_progress(&scope, id, bytes))
            .await
        {
            Ok(TransferState::Stopping) => return Control::Stop,
            Err(_) => return Control::Suspend,
            _ => {}
        }
        let current = connection.borrow();
        if current.shutdown
            || connection.has_changed().is_err()
            || (live && current.account.as_deref() != Some(account))
        {
            Control::Suspend
        } else {
            Control::Run
        }
    }
}

enum Control {
    Run,
    Stop,
    Suspend,
}

#[derive(Clone)]
struct Outcome {
    error: Option<String>,
    resume: bool,
}
impl Outcome {
    fn complete() -> Self {
        Self {
            error: None,
            resume: false,
        }
    }
    fn failed(error: &'static str) -> Self {
        Self {
            error: Some(error.into()),
            resume: false,
        }
    }
    fn suspended() -> Self {
        Self {
            error: Some("Recording was interrupted.".into()),
            resume: true,
        }
    }
}

struct CaptureProcess {
    child: Child,
    stopping: Option<Instant>,
}

impl CaptureProcess {
    fn start(link: &Playback, path: &Path) -> Result<Self, &'static str> {
        // Supply only the resolved HTTP(S) URL and content headers. Never run the
        // portal command or pass the portal API's authentication to a media host.
        let mut command = Process::new("ffmpeg");
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::process::CommandExt;
            let parent = std::process::id() as libc::pid_t;
            // SAFETY: the child hook uses only system calls and constructs
            // errors from numeric errno values before exec.
            unsafe {
                command.pre_exec(move || {
                    if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL, 0, 0, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                    // The parent might have exited before the hook could arm the signal.
                    if libc::getppid() != parent {
                        return Err(std::io::Error::from_raw_os_error(libc::ESRCH));
                    }
                    Ok(())
                });
            }
        }
        let child = command
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-nostats",
                "-n",
                "-xerror",
                "-abort_on",
                "empty_output",
                "-protocol_whitelist",
                "http,https,tcp,tls,crypto",
                "-rw_timeout",
                "10000000",
                "-user_agent",
                &link.media_user_agent,
                "-headers",
                "Accept-Encoding: identity\r\n",
                "-i",
            ])
            .arg(link.url.as_str())
            .args([
                "-map", "0:v?", "-map", "0:a?", "-c", "copy", "-f", "matroska",
            ])
            .arg(path)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    "Install FFmpeg to download or record media."
                } else {
                    "Could not start FFmpeg."
                }
            })?;
        Ok(Self {
            child,
            stopping: None,
        })
    }

    fn stop(&mut self) {
        if self.stopping.is_none() {
            self.stopping = Some(Instant::now());
            if let Some(mut input) = self.child.stdin.take() {
                let _ = input.write_all(b"q\n");
            }
        }
    }

    fn result(&mut self) -> std::io::Result<Option<bool>> {
        let status = self.child.try_wait()?;
        if status.is_none()
            && self
                .stopping
                .is_some_and(|time| time.elapsed() >= Duration::from_secs(12))
        {
            return Ok(Some(false));
        }
        Ok(status.map(|status| status.success()))
    }
}

impl Drop for CaptureProcess {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[cfg(test)]
mod tests;
