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
