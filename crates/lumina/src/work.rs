//! Background threads. Newest requests run first, so what is on screen now wins over what flew by.
use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Condvar, Mutex, mpsc},
};

type Job = Box<dyn FnOnce() + Send>;
struct Queue {
    urgent: VecDeque<(u64, Job)>,
    slow: VecDeque<Job>,
    closed: bool,
}
#[derive(Clone)]
pub struct Pool {
    q: Arc<(Mutex<Queue>, Condvar)>,
}
/// Wakes the UI loop from another thread.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

impl Pool {
    pub fn new(threads: usize) -> Self {
        let q = Arc::new((Mutex::new(Queue { urgent: VecDeque::new(), slow: VecDeque::new(), closed: false }), Condvar::new()));
        for n in 0..threads {
            let q = q.clone();
            let spawn = std::thread::Builder::new().name(format!("lumina-{n}")).stack_size(4 << 20).spawn(move || {
                nice(0);
                loop {
                    let job = {
                        let mut g = q.0.lock().unwrap();
                        loop {
                            if g.closed {
                                return;
                            }
                            if let Some((_, j)) = g.urgent.pop_back() {
                                break j;
                            }
                            // One worker never takes slow jobs, so scrolling stays fed during indexing.
                            if n > 0 {
                                if let Some(j) = g.slow.pop_front() {
                                    break j;
                                }
                            }
                            g = q.1.wait(g).unwrap();
                        }
                    };
                    job();
                }
            });
            if let Err(e) = spawn {
                log::error!("worker {n}: {e}");
            }
        }
        Pool { q }
    }
    pub fn urgent(&self, tag: u64, f: impl FnOnce() + Send + 'static) {
        self.q.0.lock().unwrap().urgent.push_back((tag, Box::new(f)));
        self.q.1.notify_one();
    }
    pub fn slow(&self, f: impl FnOnce() + Send + 'static) {
        self.q.0.lock().unwrap().slow.push_back(Box::new(f));
        self.q.1.notify_all();
    }
    /// Forgets queued urgent jobs the caller no longer wants; returns their tags.
    pub fn drop_where(&self, f: impl Fn(u64) -> bool) -> Vec<u64> {
        let mut g = self.q.0.lock().unwrap();
        let mut gone = vec![];
        g.urgent.retain(|(t, _)| {
            let d = f(*t);
            if d {
                gone.push(*t);
            }
            !d
        });
        gone
    }
    pub fn close(&self) {
        self.q.0.lock().unwrap().closed = true;
        self.q.1.notify_all();
    }
}

/// Android starts an app's threads as eager as the one that draws.
/// Everything else has to stand behind it, or scrolling stutters.
#[cfg(unix)]
pub(crate) fn nice(n: i32) {
    // SAFETY: plain system call; 0 is the calling thread.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, n) } != 0 {
        log::debug!("priority {n}: {}", std::io::Error::last_os_error());
    }
}
#[cfg(not(unix))]
pub(crate) fn nice(_: i32) {}

thread_local!(static QUIET: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// Runs work nobody waits for, on time nobody else wants.
pub fn quietly<R>(f: impl FnOnce() -> R) -> R {
    struct Back;
    impl Drop for Back {
        fn drop(&mut self) {
            QUIET.set(false);
            nice(0);
        }
    }
    QUIET.set(true);
    nice(10);
    let _back = Back;
    f()
}
/// The threads the networks run on: half the cores for quiet work.
pub fn net_threads() -> Arc<rten::ThreadPool> {
    static POOLS: [std::sync::OnceLock<Arc<rten::ThreadPool>>; 2] = [const { std::sync::OnceLock::new() }; 2];
    let quiet = QUIET.get();
    // New threads inherit the priority of the one that starts them.
    POOLS[quiet as usize]
        .get_or_init(|| {
            let n = std::thread::available_parallelism().map_or(4, |n| n.get());
            Arc::new(rten::ThreadPool::with_num_threads(if quiet { (n / 2).clamp(1, 3) } else { n }))
        })
        .clone()
}

/// Results of a kind of background job, collected once per frame.
pub struct Inbox<T> {
    tx: mpsc::Sender<T>,
    rx: mpsc::Receiver<T>,
}
impl<T> Default for Inbox<T> {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Inbox { tx, rx }
    }
}
impl<T> Inbox<T> {
    pub fn sender(&self) -> mpsc::Sender<T> {
        self.tx.clone()
    }
    pub fn next(&self) -> Option<T> {
        self.rx.try_recv().ok()
    }
}

/// Which thumbnails are on their way.
#[derive(Default)]
pub struct Pending {
    pub map: HashMap<u64, u64>, // tag -> last frame it was wanted
}
