use super::*;
use crate::Event;
use media_hub_library::Library;
use media_hub_providers::stalker::{Config, Device};
use std::{
    io::{BufRead, BufReader},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::sync::mpsc;

struct FixtureDir(PathBuf);
impl FixtureDir {
    fn new() -> Self {
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path =
            std::env::temp_dir().join(format!("media-hub-transfers-{}-{time}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for FixtureDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn item(kind: &str, id: &str) -> Item {
    Item {
        kind: kind.into(),
        id: id.into(),
        title: format!("{kind} {id}"),
        parent: None,
        raw: serde_json::json!({"cmd":format!("/media/file_{id}.mpg")}).to_string(),
        added: None,
    }
}
fn select(item: Item) -> Selection {
    Selection {
        entry: Entry {
            channel_number: None,
            item,
            favorite: false,
            portal_favorite: false,
            watched: false,
            position: 0,
        },
        episode: None,
    }
}

async fn wait_for(transfers: &Transfers, account: &str, id: i64, state: TransferState) -> Transfer {
    let deadline = Instant::now() + Duration::from_secs(16);
    loop {
        let job = transfers
            .list(account.into())
            .await
            .unwrap()
            .into_iter()
            .find(|j| j.id == id)
            .unwrap();
        if job.state == state {
            return job;
        }
        assert!(
            Instant::now() < deadline,
            "waiting for {state:?}, got {job:?}"
        );
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
}

#[tokio::test]
async fn recover_queue_with_stable_episode_identity_and_account_scope() {
    let fixture = FixtureDir::new();
    let path = fixture.0.join("library.sqlite");
    let account = "fixture";
    let mut db = Library::open(&path).unwrap();
    let episode = TransferTarget::Episode {
        movie: "10".into(),
        season: "20".into(),
        episode: "30".into(),
        number: Some("4".into()),
    };
    db.cache_series_nodes(
        account,
        "10",
        None,
        &[media_hub_library::SeriesNode {
            id: "20".into(),
            title: "Season 3".into(),
            number: None,
        }],
    )
    .unwrap();
    let interrupted = db
        .enqueue_transfer(account, &episode, "Episode 4")
        .unwrap()
        .unwrap();
    assert_eq!(
        db.claim_transfer(account, false).unwrap().unwrap().id,
        interrupted
    );
    let completed = db
        .enqueue_transfer("other", &episode, "Other account")
        .unwrap()
        .unwrap();
    assert_eq!(
        db.claim_transfer("other", false).unwrap().unwrap().id,
        completed
    );
    let live = db
        .enqueue_transfer(account, &TransferTarget::Live("5".into()), "Channel 5")
        .unwrap()
        .unwrap();
    assert_eq!(db.claim_transfer(account, true).unwrap().unwrap().id, live);
    let cancel = db
        .enqueue_transfer(account, &TransferTarget::Movie("6".into()), "Movie 6")
        .unwrap()
        .unwrap();
    db.stop_transfer(account, cancel).unwrap();
    fs::write(partial_path(&fixture.0, interrupted), b"partial").unwrap();
    fs::write(fixture.0.join(format!("{completed}.mkv")), b"published").unwrap();
    drop(db);

    let (portal, mut replies) = mpsc::unbounded_channel();
    let store = Store::new(Library::open(path).unwrap());
    let queue = Transfers::open(fixture.0.clone(), store.clone(), portal.clone()).unwrap();
    assert!(Transfers::open(fixture.0.clone(), store, portal).is_err());
    assert_eq!(
        wait_for(&queue, account, interrupted, TransferState::Queued)
            .await
            .target,
        episode
    );
    assert!(!partial_path(&fixture.0, interrupted).exists());
    wait_for(&queue, account, live, TransferState::Failed).await;
    wait_for(&queue, account, cancel, TransferState::Canceled).await;
    assert!(queue.offline(account.into(), completed).await.is_err());
    assert_eq!(
        queue
            .offline("other".into(), completed)
            .await
            .unwrap()
            .0
            .entry
            .item
            .id,
        r#"["10","20","30"]"#
    );
    assert!(
        replies.try_recv().is_err(),
        "offline playback and recovery must not use the portal"
    );

    queue.connected(account.into());
    let request = tokio::time::timeout(Duration::from_secs(2), replies.recv())
        .await
        .unwrap()
        .unwrap();
    let Command::Capture {
        account: requested,
        selection,
        reply,
    } = request
    else {
        panic!("expected capture request");
    };
    assert_eq!(requested, account);
    let selection = selection.episode.unwrap();
    assert_eq!(
        (
            &*selection.movie,
            &*selection.season,
            &*selection.id,
            selection.number.as_deref()
        ),
        ("10", "20", "30", Some("4"))
    );
    queue.stop(account.into(), interrupted).await.unwrap();
    wait_for(&queue, account, interrupted, TransferState::Canceled).await;
    assert!(
        reply.is_closed(),
        "cancel while resolving must drop the pending link"
    );
    queue.retry(account.into(), interrupted).await.unwrap();
    queue.shutdown().await;
    wait_for(&queue, account, interrupted, TransferState::Queued).await;
}

#[tokio::test]
#[ignore = "requires FFmpeg, FFprobe and localhost TCP"]
async fn captures_http_movie_hls_episode_and_live_recording() {
    let fixture = FixtureDir::new();
    let segment = fixture.0.join("sample.ts");
    assert!(Process::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=128x96:rate=25",
            "-t",
            "2",
            "-c:v",
            "mpeg2video",
            "-f",
            "mpegts"
        ])
        .arg(&segment)
        .status()
        .unwrap()
        .success());

    let live_media = fixture.0.join("live.ts");
    assert!(Process::new("ffmpeg")
        .args(["-v", "error", "-stream_loop", "30", "-i"])
        .arg(&segment)
        .args(["-c", "copy", "-f", "mpegts"])
        .arg(&live_media)
        .status()
        .unwrap()
        .success());

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let stop_server = Arc::new(AtomicBool::new(false));
    let http = thread::spawn({
        let (origin, requests, stop) = (origin.clone(), requests.clone(), stop_server.clone());
        let media = Arc::new(fs::read(&segment).unwrap());
        let live_media = Arc::new(fs::read(live_media).unwrap());
        move || {
            while !stop.load(Ordering::Relaxed) {
                if let Ok((socket, _)) = listener.accept() {
                    let (origin, requests, stop, media) = (
                        origin.clone(),
                        requests.clone(),
                        stop.clone(),
                        media.clone(),
                    );
                    let live_media = live_media.clone();
                    thread::spawn(move || {
                        serve(socket, &origin, &requests, &stop, &media, &live_media)
                    });
                } else {
                    thread::sleep(Duration::from_millis(10));
                }
            }
        }
    });
    let mut library = Library::memory().unwrap();
    for (kind, id) in [("movie", "10"), ("live", "20")] {
        library.category("fixture", kind, "1", "Fixture").unwrap();
        library
            .merge_category("fixture", kind, "1", &[item(kind, id)], true)
            .unwrap();
    }
    library.category("fixture", "series", "1", "Shows").unwrap();
    let series = Item {
        title: "Fixture Show".into(),
        ..item("series", "40")
    };
    library
        .merge_category("fixture", "series", "1", &[series], true)
        .unwrap();
    library
        .cache_series_nodes(
            "fixture",
            "40",
            None,
            &[media_hub_library::SeriesNode {
                id: "50".into(),
                title: "Season 7".into(),
                number: Some("7".into()),
            }],
        )
        .unwrap();
    let store = Store::new(library);
    let (portal, commands) = mpsc::unbounded_channel();
    let (sender, mut events) = mpsc::unbounded_channel();
    let worker_store = store.clone();
    let worker =
        thread::spawn(move || crate::worker_with_store(Some(worker_store), commands, sender));
    let queue = Transfers::open(fixture.0.clone(), store, portal.clone()).unwrap();
    let movie = queue
        .enqueue("fixture".into(), select(item("movie", "10")))
        .await
        .unwrap();
    let episode = Selection {
        episode: Some(Episode {
            movie: "40".into(),
            season: "50".into(),
            id: "60".into(),
            number: Some("2".into()),
        }),
        ..select(item("episode", "60"))
    };
    let episode = queue.enqueue("fixture".into(), episode).await.unwrap();
    assert!(queue
        .enqueue("fixture".into(), select(item("live", "20")))
        .await
        .is_err());
    portal
        .send(Command::Connect {
            account: "fixture".into(),
            profile: 1,
            config: Config {
                endpoint: reqwest::Url::parse(&origin).unwrap(),
                mac: "00:00:00:00:00:00".into(),
                serial: "fixture".into(),
                device_id: "fixture".into(),
                device_id2: "fixture".into(),
                timezone: "UTC".into(),
                user_agent: "fixture".into(),
                device: Device::Generic,
                options: Default::default(),
            },
        })
        .unwrap();
    assert!(matches!(
        tokio::time::timeout(Duration::from_secs(5), events.recv())
            .await
            .unwrap(),
        Some(Event::Connected { .. })
    ));
    for (scope, expected) in [(None, 1), (Some(("50".into(), "Season 7".into())), 0)] {
        let (reply, response) = oneshot::channel();
        portal
            .send(Command::SeriesDownload {
                account: "fixture".into(),
                movie: "40".into(),
                title: "Fixture Show".into(),
                season: scope,
                reply,
            })
            .unwrap();
        assert_eq!(response.await.unwrap().unwrap(), expected);
    }
    let group_episode = queue
        .list("fixture".into())
        .await
        .unwrap()
        .into_iter()
        .find(
            |job| matches!(&job.target, TransferTarget::Episode { episode, .. } if episode == "61"),
        )
        .unwrap()
        .id;
    let catchup = queue
        .enqueue_catchup(
            "fixture".into(),
            item("live", "20"),
            "2023-11-14".into(),
            media_hub_providers::stalker::ArchiveProgram {
                id: "101".into(),
                title: "Archived show".into(),
                start: 1700000000,
                end: 1700001800,
            },
        )
        .await
        .unwrap();
    queue.connected("fixture".into());
    let live = queue
        .enqueue("fixture".into(), select(item("live", "20")))
        .await
        .unwrap();
    wait_for(&queue, "fixture", live, TransferState::Running).await;
    let competing = queue.list("fixture".into()).await.unwrap();
    assert!(competing
        .iter()
        .any(|job| job.id == movie && job.state == TransferState::Running));
    for id in [movie, episode, group_episode, catchup] {
        wait_for(&queue, "fixture", id, TransferState::Complete).await;
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    while file_size(&partial_path(&fixture.0, live)) == 0 {
        let job = queue
            .list("fixture".into())
            .await
            .unwrap()
            .into_iter()
            .find(|job| job.id == live)
            .unwrap();
        assert!(
            Instant::now() < deadline && job.state == TransferState::Running,
            "recording never started writing: {job:?}"
        );
        tokio::time::sleep(Duration::from_millis(80)).await;
    }
    queue.stop("fixture".into(), live).await.unwrap();
    wait_for(&queue, "fixture", live, TransferState::Complete).await;
    queue.shutdown().await;
    let (reply, done) = oneshot::channel();
    portal.send(Command::Shutdown(reply)).unwrap();
    done.await.unwrap();
    worker.join().unwrap();
    stop_server.store(true, Ordering::Relaxed);
    http.join().unwrap();
    let mut recording_path = None;
    for id in [movie, episode, group_episode, catchup, live] {
        let (_, path) = queue.offline("fixture".into(), id).await.unwrap();
        let filename = path.file_name().unwrap().to_str().unwrap();
        if id == movie {
            assert_eq!(filename, "movie 10.mkv");
        } else if id == episode {
            assert_eq!(filename, "Fixture Show-S07E02.mkv");
        } else if id == group_episode {
            assert_eq!(filename, "Fixture Show-S07E03.mkv");
        } else if id == catchup {
            assert_eq!(filename, "live 20 - Archived show-2023-11-14.mkv");
        } else {
            let timestamp = filename
                .strip_prefix("live 20-")
                .unwrap()
                .strip_suffix(".mkv")
                .unwrap();
            assert_eq!(timestamp.len(), 19);
            assert_eq!(&timestamp[10..11], "_");
            recording_path = Some(path.clone());
        }
        assert!(Process::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=codec_name",
                "-of",
                "csv=p=0"
            ])
            .arg(path)
            .output()
            .unwrap()
            .stdout
            .starts_with(b"mpeg2video"));
    }
    queue.remove("fixture".into(), live).await.unwrap();
    assert!(!recording_path.unwrap().exists());
    assert!(queue.offline("fixture".into(), live).await.is_err());
    let requests = requests.lock().unwrap();
    assert!(requests.iter().any(|url| url.contains("movie_id=40")
        && url.contains("season_id=50")
        && url.contains("episode_id=60")));
    assert!(requests
        .iter()
        .any(|url| url.contains("action=create_link") && url.contains("series=2")));
    assert!(requests
        .iter()
        .any(|url| url.contains("action=create_link") && url.contains("type=tv_archive")));
    assert!(!requests
        .iter()
        .any(|url| url.contains("action=set_last_id")));
}

fn serve(
    mut socket: TcpStream,
    origin: &str,
    requests: &Mutex<Vec<String>>,
    stop: &AtomicBool,
    media: &[u8],
    live_media: &[u8],
) {
    let _ = socket.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = socket.set_write_timeout(Some(Duration::from_secs(3)));
    let mut reader = BufReader::new(&socket);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let Some(url) = line.split_whitespace().nth(1).map(str::to_owned) else {
        return;
    };
    loop {
        line.clear();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if !url.contains("/server/load.php?") {
            let header = line.to_ascii_lowercase();
            assert!(!header.starts_with("authorization:") && !header.starts_with("cookie:"));
        }
    }
    requests.lock().unwrap().push(url.clone());
    if url == "/live" {
        let _ = write!(
            socket,
            "HTTP/1.0 200 OK\r\nContent-Type: video/mp2t\r\n\r\n"
        );
        for chunk in live_media.chunks(16 * 1024) {
            if stop.load(Ordering::Relaxed) || socket.write_all(chunk).is_err() {
                break;
            }
            thread::sleep(Duration::from_millis(45));
        }
        return;
    }
    let body = if url == "/movie.ts" || url == "/episode.ts" {
        if url == "/movie.ts" {
            thread::sleep(Duration::from_secs(2));
        }
        media.to_vec()
    } else if url == "/episode.m3u8" {
        b"#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:2\n#EXTINF:2.0,\nepisode.ts\n#EXT-X-ENDLIST\n".to_vec()
    } else {
        let payload = if url.contains("action=handshake") {
            serde_json::json!({"token":"test-token"})
        } else if url.contains("action=get_profile") {
            serde_json::json!({"id":"fixture"})
        } else if url.contains("action=get_simple_data_table") {
            serde_json::json!({"data":[{"id":"101","ch_id":"20","name":"Archived show","mark_archive":1,
                "start_timestamp":1700000000_i64,"stop_timestamp":1700001800_i64}]})
        } else if url.contains("action=get_ordered_list") {
            if url.contains("movie_id=40&season_id=0&episode_id=0") {
                serde_json::json!({"data":[{"id":"50","is_season":true,"season_number":"7","name":"Season 7"}]})
            } else if url.contains("movie_id=40&season_id=50&episode_id=0") {
                serde_json::json!({"data":[
                    {"id":"60","is_episode":true,"series_number":"2","name":"Episode 2"},
                    {"id":"61","is_episode":true,"series_number":"3","name":"Episode 3"}
                ]})
            } else {
                serde_json::json!({"data":[{"cmd":"/media/file_10.mpg"}]})
            }
        } else if url.contains("action=create_link") {
            let path = if url.contains("type=itv") {
                "/live"
            } else if url.contains("type=tv_archive") {
                "/episode.m3u8"
            } else if url.contains("series=2") || url.contains("series=3") {
                "/episode.m3u8"
            } else {
                "/movie.ts"
            };
            serde_json::json!({"cmd": format!("ffmpeg {origin}{path}")})
        } else {
            serde_json::json!({})
        };
        serde_json::json!({"js":payload}).to_string().into_bytes()
    };
    let _ = write!(
        socket,
        "HTTP/1.0 200 OK\r\nContent-Length: {}\r\n\r\n",
        body.len()
    );
    let _ = socket.write_all(&body);
}

#[test]
fn filename_reservations_avoid_existing_files_and_keep_series_numbers() {
    let fixture = FixtureDir::new();
    let mut db = Library::memory().unwrap();
    let account = "fixture";
    fs::write(fixture.0.join("A_B.mkv"), b"existing").unwrap();
    let movie = TransferTarget::Movie("1".into());
    db.enqueue_transfer(account, &movie, "A/B").unwrap();
    let job = db.claim_transfer(account, false).unwrap().unwrap();
    assert_eq!(
        names::reserve(&db, &fixture.0, account, &job).unwrap(),
        "A_B (2).mkv"
    );

    db.enqueue_transfer("second", &movie, "a_b (2)").unwrap();
    let job = db.claim_transfer("second", false).unwrap().unwrap();
    assert_eq!(
        names::reserve(&db, &fixture.0, "second", &job).unwrap(),
        "a_b (2) (2).mkv"
    );

    let episode = TransferTarget::Episode {
        movie: "10".into(),
        season: "987".into(),
        episode: "654".into(),
        number: None,
    };
    db.cache_series_nodes(
        account,
        "10",
        None,
        &[media_hub_library::SeriesNode {
            id: "987".into(),
            title: "Season 4".into(),
            number: None,
        }],
    )
    .unwrap();
    db.cache_series_nodes(
        account,
        "10",
        Some("987"),
        &[
            media_hub_library::SeriesNode {
                id: "650".into(),
                title: "Premiere".into(),
                number: None,
            },
            media_hub_library::SeriesNode {
                id: "654".into(),
                title: "Another episode".into(),
                number: None,
            },
        ],
    )
    .unwrap();
    db.enqueue_transfer(account, &episode, "The Show · Season 4 · Another episode")
        .unwrap();
    let job = db.claim_transfer(account, false).unwrap().unwrap();
    assert_eq!(
        names::reserve(&db, &fixture.0, account, &job).unwrap(),
        "The Show-S04E02.mkv"
    );
}

#[tokio::test]
async fn scoped_worker_preserves_other_portal_and_waits_for_playback_guard() {
    let fixture = FixtureDir::new();
    let path = fixture.0.join("library.sqlite");
    let mut db = Library::open(&path).unwrap();
    let target = TransferTarget::Episode {
        movie: "10".into(),
        season: "1".into(),
        episode: "1".into(),
        number: Some("1".into()),
    };
    db.cache_series_nodes(
        "one",
        "10",
        None,
        &[media_hub_library::SeriesNode {
            id: "1".into(),
            title: "Season 1".into(),
            number: Some("1".into()),
        }],
    )
    .unwrap();
    db.cache_series_nodes(
        "one",
        "10",
        Some("1"),
        &[media_hub_library::SeriesNode {
            id: "1".into(),
            title: "Episode 1".into(),
            number: Some("1".into()),
        }],
    )
    .unwrap();
    let id = db
        .enqueue_transfer("one", &target, "Series · Season 1 · Episode 1")
        .unwrap()
        .unwrap();
    let other = db
        .enqueue_transfer("two", &target, "Other")
        .unwrap()
        .unwrap();
    db.claim_transfer("two", false).unwrap().unwrap();
    let other_live = db
        .enqueue_transfer("two", &TransferTarget::Live("5".into()), "Other channel")
        .unwrap()
        .unwrap();
    drop(db);
    let (portal, mut requests) = mpsc::unbounded_channel();
    let store = Store::new(Library::open(path).unwrap());
    let permit = Arc::new(crate::playback::StreamLimit::new(false));
    let occupied = permit.try_acquire().unwrap();
    let worker = Transfers::open_scoped(
        fixture.0.clone(),
        store.clone(),
        portal,
        "one".into(),
        permit.clone(),
    )
    .unwrap();
    worker.connected("one".into());
    tokio::time::sleep(Duration::from_millis(900)).await;
    assert!(requests.try_recv().is_err());
    assert_eq!(
        worker.list("one".into()).await.unwrap()[0].state,
        TransferState::Queued
    );
    assert_eq!(
        store
            .run(move |db| db.transfer("two", other))
            .await
            .unwrap()
            .state,
        TransferState::Running
    );
    assert_eq!(
        store
            .run(move |db| db.transfer("two", other_live))
            .await
            .unwrap()
            .state,
        TransferState::Queued
    );
    drop(occupied);
    let command = tokio::time::timeout(Duration::from_secs(3), requests.recv())
        .await
        .unwrap()
        .unwrap();
    let Command::Capture { account, reply, .. } = command else {
        panic!("expected capture");
    };
    assert_eq!(account, "one");
    assert!(permit.try_acquire().is_none());
    worker.stop("one".into(), id).await.unwrap();
    wait_for(&worker, "one", id, TransferState::Canceled).await;
    assert!(reply.is_closed());
    worker.shutdown().await;
}
