use std::collections::VecDeque;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

const SLOW_THREADS: usize = 2;
const SLOW_QUEUE_CAPACITY: usize = 32;

type BlockingJob = Box<dyn FnOnce() + Send + 'static>;

#[derive(Debug, Clone, Copy)]
pub enum WorkerLane {
    Interactive,
    SlowIo,
    Persistence,
    Stream,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerError {
    Busy,
    Unavailable,
    NoResponse,
    Panicked,
}

impl fmt::Display for WorkerError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Busy => "Background queue is full. Try again.",
            Self::Unavailable => "Could not start background workers.",
            Self::NoResponse => "Background work ended without a response.",
            Self::Panicked => "Background work failed unexpectedly.",
        })
    }
}

impl std::error::Error for WorkerError {}

type PendingJob = (u64, BlockingJob);

struct Pool {
    queue: Mutex<VecDeque<PendingJob>>,
    ready: Condvar,
    next: AtomicU64,
    capacity: usize,
}

impl Pool {
    fn start(name: &str, threads: usize, capacity: usize) -> Result<Arc<Self>, WorkerError> {
        let pool = Arc::new(Self {
            queue: Mutex::new(VecDeque::new()),
            ready: Condvar::new(),
            next: AtomicU64::new(0),
            capacity,
        });
        let mut started = false;
        for index in 0..threads {
            let worker = Arc::clone(&pool);
            let thread = std::thread::Builder::new()
                .name(format!("sought-{name}-{index}"))
                .spawn(move || {
                    loop {
                        let job = {
                            let mut queue = worker.queue.lock().unwrap();
                            while queue.is_empty() {
                                queue = worker.ready.wait(queue).unwrap();
                            }
                            queue.pop_front().unwrap().1
                        };
                        let _ = run_worker_job(job);
                    }
                });
            started |= thread.is_ok();
        }
        if started {
            Ok(pool)
        } else {
            Err(WorkerError::Unavailable)
        }
    }

    fn submit(self: &Arc<Self>, job: BlockingJob) -> Result<WorkerJob, WorkerError> {
        let mut queue = self.queue.lock().unwrap();
        if queue.len() == self.capacity {
            return Err(WorkerError::Busy);
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        queue.push_back((id, job));
        self.ready.notify_one();
        Ok(WorkerJob {
            pool: Arc::clone(self),
            queued_id: Some(id),
        })
    }
}

/// Dropping a pending job removes it from its lane. Once it starts, its caller's
/// cancellation flag or output channel controls cooperative interruption.
#[must_use]
pub struct WorkerJob {
    pool: Arc<Pool>,
    queued_id: Option<u64>,
}

impl WorkerJob {
    /// Let accepted work complete even if the caller stops receiving updates.
    pub fn detach(mut self) {
        self.queued_id = None;
    }
}

impl Drop for WorkerJob {
    fn drop(&mut self) {
        let Some(queued_id) = self.queued_id else {
            return;
        };
        let removed = {
            let mut queue = self.pool.queue.lock().unwrap();
            let index = queue.iter().position(|(id, _)| *id == queued_id);
            index.and_then(|index| queue.remove(index))
        };
        // A job can hold other resources with their own drop code.
        drop(removed);
    }
}

pub fn run_worker_job<T>(work: impl FnOnce() -> T) -> Result<T, WorkerError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).map_err(|_| WorkerError::Panicked)
}

/// Nonblocking admission into a process-wide lane. Await completion from the
/// caller, never by blocking a worker that the submitted work may need.
pub fn spawn_worker(
    lane: WorkerLane,
    job: impl FnOnce() + Send + 'static,
) -> Result<WorkerJob, WorkerError> {
    static INTERACTIVE: OnceLock<Result<Arc<Pool>, WorkerError>> = OnceLock::new();
    static SLOW_IO: OnceLock<Result<Arc<Pool>, WorkerError>> = OnceLock::new();
    static PERSISTENCE: OnceLock<Result<Arc<Pool>, WorkerError>> = OnceLock::new();
    static STREAM: OnceLock<Result<Arc<Pool>, WorkerError>> = OnceLock::new();

    let (pool, name, threads, capacity) = match lane {
        WorkerLane::Interactive => {
            let interactive_threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(2, 8))
                .unwrap_or(4);
            (&INTERACTIVE, "worker", interactive_threads, 64)
        }
        WorkerLane::SlowIo => (&SLOW_IO, "slow-io", SLOW_THREADS, SLOW_QUEUE_CAPACITY),
        WorkerLane::Persistence => (&PERSISTENCE, "persist", 1, 16),
        WorkerLane::Stream => (&STREAM, "stream", 2, 64),
    };
    pool.get_or_init(|| Pool::start(name, threads, capacity))
        .as_ref()
        .map_err(|error| *error)?
        .submit(Box::new(job))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn bounded_slow_queue_leaves_room_for_producers_and_other_work() {
        let timeout = Duration::from_secs(5);
        let mut consumers = Vec::new();
        let mut senders = Vec::new();
        let (entered_tx, entered_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        for _ in 0..SLOW_THREADS {
            let (send, receive) = mpsc::sync_channel(0);
            let entered = entered_tx.clone();
            let finished = finished_tx.clone();
            consumers.push(
                spawn_worker(WorkerLane::SlowIo, move || {
                    entered.send(()).unwrap();
                    finished.send(receive.recv().unwrap()).unwrap();
                })
                .unwrap(),
            );
            senders.push(send);
        }
        for _ in 0..SLOW_THREADS {
            entered_rx.recv_timeout(timeout).unwrap();
        }

        let mut queued = Vec::new();
        for _ in 0..SLOW_QUEUE_CAPACITY {
            queued.push(spawn_worker(WorkerLane::SlowIo, || {}).unwrap());
        }
        assert!(matches!(
            spawn_worker(WorkerLane::SlowIo, || {}),
            Err(WorkerError::Busy)
        ));
        drop(queued.pop());
        queued.push(spawn_worker(WorkerLane::SlowIo, || {}).unwrap());

        for lane in [WorkerLane::Interactive, WorkerLane::Persistence] {
            let (tx, rx) = mpsc::channel();
            let _task = spawn_worker(lane, move || tx.send(()).unwrap()).unwrap();
            rx.recv_timeout(timeout).unwrap();
        }

        let _producer = spawn_worker(WorkerLane::Stream, move || {
            for sender in senders {
                sender.send(7).unwrap();
            }
        })
        .unwrap();
        for _ in 0..SLOW_THREADS {
            assert_eq!(finished_rx.recv_timeout(timeout).unwrap(), 7);
        }
    }

    #[test]
    fn panic_becomes_a_typed_error() {
        assert_eq!(
            run_worker_job(|| panic!("fixture")),
            Err::<(), _>(WorkerError::Panicked)
        );
    }
}
