use std::sync::{mpsc, Arc, Mutex, OnceLock};

type BlockingJob = Box<dyn FnOnce() + Send + 'static>;

fn worker_pool() -> &'static mpsc::Sender<BlockingJob> {
    static POOL: OnceLock<mpsc::Sender<BlockingJob>> = OnceLock::new();
    POOL.get_or_init(|| {
        let (tx, rx) = mpsc::channel::<BlockingJob>();
        let rx = Arc::new(Mutex::new(rx));
        let workers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        for idx in 0..workers {
            let rx = Arc::clone(&rx);
            let _ = std::thread::Builder::new()
                .name(format!("sought-worker-{idx}"))
                .spawn(move || {
                    loop {
                        let job = match rx.lock().ok().and_then(|g| g.recv().ok()) {
                            Some(job) => job,
                            None => break,
                        };
                        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(job));
                    }
                });
        }
        tx
    })
}

/// Dispatch a short-to-medium blocking job onto the shared bounded `sought-worker-*` pool
/// (`2..=8` threads, panics isolated via `catch_unwind`).
pub fn spawn_worker(job: impl FnOnce() + Send + 'static) {
    if worker_pool().send(Box::new(job)).is_err() {
        panic!("background worker pool disconnected");
    }
}
