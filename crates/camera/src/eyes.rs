//! What looks at the preview besides the owner: codes, depth for portraits, the panorama.
//! Everything runs on its own threads, on copies, and only on the newest picture.
use crate::feed;
use crate::rig::{Frame, Store};
use crate::sphere::{M3, Sphere};
use crate::still::Pano;
use lumina::gfx::Image;
use lumina::ml::depth::Near;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// A code that was read, and its corners in fractions of the picture.
#[derive(Clone, Debug)]
pub struct Keep {
    pub text: String,
    pub at: [[f32; 2]; 4],
    seen: Instant,
}
/// A copy of a preview picture that may leave the thread.
struct Copy {
    w: u32,
    h: u32,
    y: Vec<u8>,
    y_row: usize,
    u: Vec<u8>,
    v: Vec<u8>,
    c_row: usize,
    c_step: usize,
    turn: i32,
    mirror: bool,
}
impl Copy {
    fn of(f: &Frame) -> Self {
        Copy { w: f.w, h: f.h, y: f.y.to_vec(), y_row: f.y_row, u: f.u.to_vec(), v: f.v.to_vec(), c_row: f.c_row, c_step: f.c_step, turn: f.turn, mirror: f.mirror }
    }
    fn image(&self, max: u32) -> Image {
        feed::small(&Frame { w: self.w, h: self.h, y: &self.y, y_row: self.y_row, u: &self.u, v: &self.v, c_row: self.c_row, c_step: self.c_step, turn: self.turn, mirror: self.mirror, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None }, max)
    }
}
#[derive(Default)]
struct Seen {
    code: Mutex<Option<Keep>>,
    near: Mutex<Option<Arc<Near>>>,
    deep: AtomicBool,
    codes: AtomicBool,
    small: Mutex<Option<Image>>,
    /// Session and time of the last picture looked at.
    last: Mutex<Option<(u32, i64)>>,
}
pub struct Eyes {
    seen: Arc<Seen>,
    code: SyncSender<Image>,
    depth: SyncSender<Image>,
    sweep: SyncSender<(Copy, Arc<Mutex<Pano>>)>,
    ball: std::sync::mpsc::Sender<(Copy, M3, Arc<Mutex<Sphere>>)>,
}

/// Reads the first code in a picture.
pub fn read(img: &Image) -> Option<(String, [[f32; 2]; 4])> {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut p = rqrr::PreparedImage::prepare_from_greyscale(w, h, |x, y| {
        let i = (y * w + x) * 4;
        ((img.px[i] as u32 * 54 + img.px[i + 1] as u32 * 183 + img.px[i + 2] as u32 * 19) >> 8) as u8
    });
    p.detect_grids().into_iter().find_map(|g| {
        let (_, t) = g.decode().ok()?;
        (!t.is_empty()).then(|| (t, g.bounds.map(|b| [b.x as f32 / w as f32, b.y as f32 / h as f32])))
    })
}

impl Eyes {
    pub fn new(store: Arc<dyn Store>) -> Self {
        let seen = Arc::new(Seen::default());
        // A full queue means the last picture is still being looked at: the new one is skipped.
        let (code, from) = sync_channel::<Image>(1);
        let (s, wake) = (seen.clone(), store.clone());
        std::thread::spawn(move || {
            for i in from {
                let now = Instant::now();
                match read(&i) {
                    Some((text, at)) => *s.code.lock().unwrap() = Some(Keep { text, at, seen: now }),
                    // It may just have been blurred for a moment.
                    None => {
                        s.code.lock().unwrap().take_if(|k| now.duration_since(k.seen).as_secs_f32() > 1.2);
                    }
                }
                wake.wake();
            }
        });
        let (depth, from) = sync_channel::<Image>(1);
        let s = seen.clone();
        std::thread::spawn(move || {
            for i in from {
                match lumina::ml::depth::near(&i) {
                    Ok(mut n) => {
                        let mut last = s.near.lock().unwrap();
                        // Flows from one map to the next instead of jumping.
                        if let Some(l) = last.as_ref().filter(|l| l.v.len() == n.v.len()) {
                            n.v.iter_mut().zip(&l.v).for_each(|(a, b)| *a = *a * 0.6 + b * 0.4);
                            n.pivot = n.pivot * 0.6 + l.pivot * 0.4;
                        }
                        *last = Some(Arc::new(n));
                    }
                    Err(e) => log::warn!("depth: {e:#}"),
                }
                store.wake();
            }
        });
        let (sweep, from) = sync_channel::<(Copy, Arc<Mutex<Pano>>)>(1);
        std::thread::spawn(move || {
            for (c, p) in from {
                let i = c.image(1600);
                p.lock().unwrap().push(i);
            }
        });
        // None of these may be lost.
        let (ball, from) = std::sync::mpsc::channel::<(Copy, M3, Arc<Mutex<Sphere>>)>();
        std::thread::spawn(move || {
            for (c, turn, s) in from {
                let i = c.image(1600);
                s.lock().unwrap().add(i, turn);
            }
        });
        Eyes { seen, code, depth, sweep, ball }
    }
    pub fn wish(&self, deep: bool, codes: bool) {
        if self.seen.deep.swap(deep, Relaxed) && !deep {
            *self.seen.near.lock().unwrap() = None;
        }
        if self.seen.codes.swap(codes, Relaxed) && !codes {
            *self.seen.code.lock().unwrap() = None;
        }
    }
    /// To be called with every picture, best where it comes in: some are looked at, a few times a
    /// second.
    pub fn show(&self, f: &Frame) {
        let gap = if self.seen.deep.load(Relaxed) { 120_000_000 } else { 300_000_000 };
        {
            let mut last = self.seen.last.lock().unwrap();
            if last.is_some_and(|l| l.0 == f.serial && l.1.abs_diff(f.time) < gap) {
                return;
            }
            *last = Some((f.serial, f.time));
        }
        *self.seen.small.lock().unwrap() = Some(feed::small(f, 256));
        if self.seen.codes.load(Relaxed) {
            let _ = self.code.try_send(feed::small(f, 640));
        }
        if self.seen.deep.load(Relaxed) {
            let _ = self.depth.try_send(feed::small(f, 512));
        }
    }
    pub fn sweep(&self, f: &Frame, p: &Arc<Mutex<Pano>>) {
        let _ = self.sweep.try_send((Copy::of(f), p.clone()));
    }
    /// One of the pictures of a sphere, and how the phone was held for it.
    pub fn ball(&self, f: &Frame, turn: M3, s: &Arc<Mutex<Sphere>>) {
        let _ = self.ball.send((Copy::of(f), turn, s.clone()));
    }
    /// The newest picture looked at, small, if it was not taken yet.
    pub fn small(&self) -> Option<Image> {
        self.seen.small.lock().unwrap().take()
    }
    /// Look at the very next picture.
    pub fn soon(&self) {
        *self.seen.last.lock().unwrap() = None;
    }
    pub fn code(&self) -> Option<Keep> {
        self.seen.code.lock().unwrap().clone().filter(|k| k.seen.elapsed().as_secs_f32() < 2.5)
    }
    pub fn near(&self) -> Option<Arc<Near>> {
        self.seen.near.lock().unwrap().clone()
    }
}
