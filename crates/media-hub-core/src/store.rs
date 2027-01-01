use media_hub_library::Library;
use std::{fmt::Display, sync::mpsc, thread, time::Instant};
use tokio::sync::oneshot;

type Job = Box<dyn FnOnce(&mut Library) + Send>;

#[derive(Clone)]
pub struct Store {
    jobs: mpsc::Sender<Job>,
    name: &'static str,
}

impl Store {
    pub fn new(library: Library) -> Self {
        Self::named(library, "library")
    }

    pub fn named(mut library: Library, name: &'static str) -> Self {
        let (jobs, pending) = mpsc::channel::<Job>();
        thread::Builder::new()
            .name(format!("sqlite-{name}"))
            .spawn(move || {
                for job in pending {
                    job(&mut library);
                }
            })
            .expect("SQLite worker");
        Self { jobs, name }
    }

    // Capture the caller before constructing the future, so even existing
    // callers have a useful source location in the trace.
    #[track_caller]
    pub fn run<'a, T, E>(
        &'a self,
        job: impl FnOnce(&mut Library) -> Result<T, E> + Send + 'static,
    ) -> impl std::future::Future<Output = Result<T, String>> + Send + 'a
    where
        T: Send + 'static,
        E: Display + 'a,
    {
        self.run_named(
            std::panic::Location::caller().file(),
            std::panic::Location::caller().line(),
            job,
        )
    }

    async fn run_named<T, E>(
        &self,
        file: &'static str,
        line: u32,
        job: impl FnOnce(&mut Library) -> Result<T, E> + Send + 'static,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        E: Display,
    {
        let (reply, result) = oneshot::channel();
        let name = self.name;
        let queued = Instant::now();
        let id = crate::diagnostics::id();
        crate::diagnostics::log(format_args!(
            "db queued id={id} worker={name} source={file}:{line}"
        ));
        self.post(move |db| {
            let queue_ms = queued.elapsed().as_millis();
            if !reply.is_closed() {
                crate::diagnostics::log(format_args!("db start id={id} worker={name} source={file}:{line} queue_ms={queue_ms}"));
                let started = Instant::now();
                let output = job(db).map_err(|error| error.to_string());
                crate::diagnostics::log(format_args!("db end id={id} worker={name} source={file}:{line} queue_ms={queue_ms} exec_ms={} ok={}", started.elapsed().as_millis(), output.is_ok()));
                let _ = reply.send(output);
            } else {
                crate::diagnostics::log(format_args!("db skipped id={id} worker={name} queue_ms={queue_ms}"));
            }
        })?;
        result
            .await
            .map_err(|_| "Library worker is unavailable".to_owned())?
    }

    pub fn post(&self, job: impl FnOnce(&mut Library) + Send + 'static) -> Result<(), String> {
        self.jobs
            .send(Box::new(job))
            .map_err(|_| "Library worker is unavailable".into())
    }

    pub fn flush(&self) {
        let (ready, flushed) = mpsc::channel();
        if self
            .post(move |_| {
                let _ = ready.send(());
            })
            .is_ok()
        {
            let _ = flushed.recv();
        }
    }
}
