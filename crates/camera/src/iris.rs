//! The shutter of the classic mode: eight curved blades that close over the picture and open again.
//! Everything here is worked out in half diagonals of the view. The blade is painted once, into a
//! picture; from then on it is only moved, turned and made see-through.
use lumina::gfx::{Canvas, Color, Device, Image, Rect, Tex, rect};
use std::f32::consts::FRAC_PI_4;
use std::sync::mpsc::{Receiver, channel};
use std::sync::Arc;

/// Milliseconds: closing, staying shut long enough to be enjoyed, opening.
pub const CLOSE: f64 = 400.0;
pub const SHUT: f64 = 1200.0;
pub const OPEN: f64 = 700.0;
/// The picture does not wait for the blades, or it would show a moment that has passed.
pub const TAKE: f64 = 150.0;
/// The short dark blink for those who want less motion.
pub const CALM: f64 = 120.0;
const TURN: f32 = 38.0;
const SHADE: f32 = 0.28;
const DIM: f32 = 0.85;

// -- the blade. Its edge is an arc through the middle of the view when shut; `y` points outwards.
const ROUND: f32 = 1.7;
/// Where the blade ends, outwards, and along the edge to both sides. Shut, the blades reach past
/// the corners of the view by 15 % of the half diagonal.
const DEEP: f32 = 0.56;
const TAIL: f32 = 0.46;
const LONG: f32 = 1.17;
/// The width of the shadow a blade throws on the next.
const SOFT: f32 = 0.045;
/// How far out a blade is when open: nothing of it, nor its shadow, is over the picture.
const AWAY: f32 = 1.06;
/// The painted part around the blade.
const BOX: [f32; 4] = [-TAIL - 0.01, -0.53, LONG + 0.01, DEEP + 0.01];

/// A CSS cubic-bezier: how far along at the time `x`.
pub fn bezier([x1, y1, x2, y2]: [f32; 4], x: f32) -> f32 {
    if x <= 0.0 || x >= 1.0 {
        return x.clamp(0.0, 1.0);
    }
    let at = |a: f32, b: f32, t: f32| ((1.0 + 3.0 * a - 3.0 * b) * t + (3.0 * b - 6.0 * a)) * t * t + 3.0 * a * t;
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..24 {
        let m = (lo + hi) / 2.0;
        if at(x1, x2, m) < x { lo = m } else { hi = m }
    }
    at(y1, y2, (lo + hi) / 2.0)
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Pose {
    /// 0 open, 1 shut.
    pub shut: f32,
    /// Clockwise, in degrees.
    pub turn: f32,
    /// Darkness at the rim of the view.
    pub shade: f32,
    /// Darkness of the whole view, instead of blades.
    pub dim: f32,
}
/// How it looks `ms` after the press; `None` when it is over.
pub fn pose(ms: f64, calm: bool) -> Option<Pose> {
    if calm {
        let t = (ms / CALM) as f32;
        return (ms < CALM).then(|| Pose { dim: DIM * (1.0 - (2.0 * t - 1.0).abs()), ..Default::default() });
    }
    let shut = match ms {
        t if t < CLOSE => bezier([0.45, 0.0, 0.85, 0.35], (t / CLOSE) as f32),
        t if t < CLOSE + SHUT => 1.0,
        t if t < CLOSE + SHUT + OPEN => 1.0 - bezier([0.16, 1.0, 0.3, 1.0], ((t - CLOSE - SHUT) / OPEN) as f32),
        _ => return None,
    };
    Some(Pose { shut, turn: TURN * shut, shade: SHADE * shut, dim: 0.0 })
}

/// The painted blade and its size in pixels for a half diagonal.
struct Skin {
    size: u32,
    blade: Arc<Tex>,
    rim: Arc<Tex>,
}
/// What has to happen in a frame.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Due {
    pub take: bool,
    /// The blades meet: this is when a shutter is heard.
    pub clap: bool,
}
#[derive(Default)]
pub struct Iris {
    /// When the shutter was pressed, in seconds; NaN until the next frame says what time it is.
    from: Option<f64>,
    calm: bool,
    taken: bool,
    heard: bool,
    now: Option<Pose>,
    skin: Option<Skin>,
    coming: Option<(u32, Receiver<Skin>)>,
}
impl Iris {
    /// From the press until the blades are open again the shutter is locked.
    pub fn busy(&self) -> bool {
        self.from.is_some()
    }
    /// The picture was asked for, but not taken yet.
    pub fn owes(&self) -> bool {
        self.busy() && !self.taken
    }
    /// False if it still runs.
    pub fn start(&mut self, calm: bool) -> bool {
        if self.busy() {
            return false;
        }
        (self.from, self.calm, self.taken, self.heard) = (Some(f64::NAN), calm, false, false);
        true
    }
    /// Open at once, whatever was going on. A picture not taken yet is not taken any more.
    pub fn stop(&mut self) {
        (self.from, self.now) = (None, None);
    }
    /// Once for every displayed frame. The picture and the sound are each due in just one of them.
    pub fn step(&mut self, now: f64, dt: f64) -> Due {
        let Some(from) = &mut self.from else { return Due::default() };
        // The first frame after the press moves already.
        let tick = dt.clamp(0.0, 1.0 / 60.0);
        if from.is_nan() {
            *from = now - tick;
        }
        let ms = (now - *from) * 1e3;
        self.now = pose(ms, self.calm);
        // The frame nearest to the moment.
        let (take, clap) = if self.calm { (CALM / 2.0, CALM / 2.0) } else { (TAKE, CLOSE) };
        let past = |at: f64| ms + tick * 500.0 >= at;
        let due = Due { take: !self.taken && past(take), clap: !self.heard && past(clap) };
        self.taken |= due.take;
        self.heard |= due.clap;
        if self.now.is_none() {
            self.from = None;
        }
        due
    }
    /// Paints the blade for a view of this size, away from the drawing thread, before it is needed.
    pub fn ready(&mut self, dev: &Device, view: Rect, scale: f32) {
        let size = ((view.w.hypot(view.h) / 2.0 * scale).round() as u32).clamp(64, 1100);
        if let Some((_, from)) = &self.coming
            && let Ok(s) = from.try_recv()
        {
            (self.skin, self.coming) = (Some(s), None);
        }
        if view.w < 1.0 || self.coming.is_some() || self.skin.as_ref().is_some_and(|s| s.size.abs_diff(size) < 3) {
            return;
        }
        let (tx, rx) = channel();
        let dev = dev.clone();
        std::thread::spawn(move || {
            let _ = tx.send(Skin { size, blade: dev.upload_mips(&blade(size as f32), 1), rim: dev.upload_mips(&rim(), 1) });
        });
        self.coming = Some((size, rx));
    }
    /// Nothing can be seen of what is behind the blades.
    pub fn hides(&self) -> bool {
        self.skin.is_some() && self.now.is_some_and(|p| p.shut >= 1.0)
    }
    /// Over the picture and within it.
    pub fn draw(&self, cv: &mut Canvas, view: Rect) {
        let Some(p) = self.now else { return };
        if p.dim > 0.0 {
            cv.fill(view, Color::BLACK.a(p.dim));
        }
        let Some(skin) = self.skin.as_ref().filter(|_| p.shut > 0.0) else { return };
        let far = view.w.hypot(view.h) / 2.0;
        // On a whole pixel, so that the four parts meet without a seam.
        let whole = |v: f32| (v * cv.scale).round() / cv.scale;
        let (cx, cy) = (whole(view.cx()), whole(view.cy()));
        let (turn, out) = (p.turn.to_radians(), AWAY * (1.0 - p.shut));
        for part in 0..4 {
            let (right, low) = (part % 2 == 1, part > 1);
            let (x0, x1) = if right { (cx, view.right()) } else { (view.x, cx) };
            let (y0, y1) = if low { (cy, view.bottom()) } else { (view.y, cy) };
            cv.save();
            cv.clip(rect(x0, y0, x1 - x0, y1 - y0), 0.0);
            for k in seen(out) {
                let a = turn + ((first(turn, part) + k) % 8) as f32 * FRAC_PI_4;
                let (s, c) = a.sin_cos();
                let (x, y) = ((BOX[0] + BOX[2]) / 2.0, (BOX[1] + BOX[3]) / 2.0 + out);
                let (w, h) = ((BOX[2] - BOX[0]) * far, (BOX[3] - BOX[1]) * far);
                let mid = (cx + (x * c - y * s) * far, cy + (x * s + y * c) * far);
                cv.sprite(&skin.blade, rect(mid.0 - w / 2.0, mid.1 - h / 2.0, w, h), a, 1.0);
            }
            cv.restore();
        }
        cv.save();
        cv.clip(view, 0.0);
        cv.sprite(&skin.rim, view, 0.0, p.shade);
        cv.restore();
    }
}
/// Which of the blades, in the order of painting, a quarter of the view can show at all. Around the
/// last speck of light, when they are this far `out`, all of them can.
fn seen(out: f32) -> std::ops::Range<usize> {
    if out > 0.0 && out < 0.12 { 0..8 } else { 1..7 }
}
/// Each blade lies on the one before, the first on the last: no order of painting does that at
/// once. In a quarter of the view, though, the place where the order breaks can be on the far side.
/// This is the blade to begin with there.
fn first(turn: f32, part: usize) -> usize {
    let mid = [-135f32, -45.0, 135.0, 45.0][part].to_radians();
    ((mid - turn) / FRAC_PI_4 + 2.6).round().rem_euclid(8.0) as usize
}
/// Distance to the edge that shows and to the whole outline; negative within.
fn blade_at(x: f32, y: f32) -> (f32, f32) {
    let edge = ROUND - x.hypot(y + ROUND);
    (edge, edge.max(y - DEEP).max(-x - TAIL).max(x - LONG))
}
/// One blade, `size` pixels for a half diagonal; colours multiplied by the opacity.
fn blade(size: f32) -> Image {
    let (w, h) = (((BOX[2] - BOX[0]) * size).round() as u32, ((BOX[3] - BOX[1]) * size).round() as u32);
    let hex = |c: u32| [(c >> 16) as f32, (c >> 8 & 255) as f32, (c & 255) as f32];
    let (light, dark, bevel) = (hex(0x3A3D42), hex(0x17191C), hex(0x6B7078));
    let mut px = vec![0u8; (w * h * 4) as usize];
    let row = |j: usize, line: &mut [u8]| {
        for (i, p) in line.chunks_exact_mut(4).enumerate() {
            let (x, y) = (BOX[0] + (i as f32 + 0.5) / size, BOX[1] + (j as f32 + 0.5) / size);
            let (edge, d) = blade_at(x, y);
            let body = (0.5 - d * size).clamp(0.0, 1.0);
            // Lit along the edge, darker where the next blade lies on it.
            let t = ((y * 0.985 - x * 0.17 + 0.42) / 0.85).clamp(0.0, 1.0);
            let b = 0.35 * (1.0 - (edge * size + 1.3).abs()).clamp(0.0, 1.0);
            let side = y < DEEP && x > -TAIL && x < LONG;
            let shadow = if side { 0.55 * (1.0 - edge / SOFT).clamp(0.0, 1.0).powi(2) } else { 0.0 };
            for k in 0..3 {
                let c = light[k] + (dark[k] - light[k]) * t;
                p[k] = ((c + (bevel[k] - c) * b) * body + 0.5) as u8;
            }
            p[3] = ((body + shadow * (1.0 - body)) * 255.0 + 0.5) as u8;
        }
    };
    let line = (w * 4) as usize;
    let part = (h as usize).div_ceil(4);
    std::thread::scope(|s| {
        for (n, rows) in px.chunks_mut(part * line).enumerate() {
            let row = &row;
            s.spawn(move || rows.chunks_exact_mut(line).enumerate().for_each(|(j, l)| row(n * part + j, l)));
        }
    });
    Image { w, h, px }
}
/// Black that thickens towards the rim.
fn rim() -> Image {
    const N: u32 = 128;
    let px = (0..N * N).flat_map(|i| {
        let q = |v: u32| (v as f32 + 0.5) / N as f32 * 2.0 - 1.0;
        let r = (q(i % N).hypot(q(i / N)) - 0.75) / 0.66;
        let t = r.clamp(0.0, 1.0);
        [0, 0, 0, (t * t * (3.0 - 2.0 * t) * 255.0) as u8]
    });
    Image { w: N, h: N, px: px.collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lumina::gfx::{Renderer, instance};

    #[test]
    fn the_curves_are_those_of_css() {
        for c in [[0.45, 0.0, 0.85, 0.35], [0.16, 1.0, 0.3, 1.0]] {
            assert!(bezier(c, 0.0).abs() < 1e-3 && (bezier(c, 1.0) - 1.0).abs() < 1e-3);
            assert!((1..=100).all(|i| bezier(c, i as f32 / 100.0) >= bezier(c, (i - 1) as f32 / 100.0) - 1e-4));
        }
        // A straight one, and "ease" as browsers have it.
        assert!((bezier([0.0, 0.0, 1.0, 1.0], 0.3) - 0.3).abs() < 1e-3);
        assert!((bezier([0.25, 0.1, 0.25, 1.0], 0.5) - 0.8024).abs() < 1e-3);
        // Slow at first when closing, fast at first when opening, and never beyond the end.
        assert!(bezier([0.45, 0.0, 0.85, 0.35], 0.5) < 0.25 && bezier([0.16, 1.0, 0.3, 1.0], 0.3) > 0.8);
    }
    #[test]
    fn it_closes_stays_and_opens_in_time() {
        let p = |ms| pose(ms, false);
        assert_eq!(p(0.0), Some(Pose::default()));
        for ms in [CLOSE, 700.0, CLOSE + SHUT - 0.1] {
            assert_eq!(p(ms), Some(Pose { shut: 1.0, turn: 38.0, shade: 0.28, dim: 0.0 }));
        }
        assert!(p(CLOSE - 1.0).unwrap().shut < 1.0 && p(CLOSE + SHUT + 5.0).unwrap().shut < 1.0);
        assert!(p(2299.0).unwrap().shut < 0.001 && p(2300.0).is_none());
        let c = |ms| pose(ms, true);
        assert!((c(60.0).unwrap().dim - 0.85).abs() < 1e-6 && c(0.0).unwrap().dim == 0.0 && c(120.0).is_none());
        assert!(c(60.0).unwrap().shut == 0.0 && c(60.0).unwrap().turn == 0.0);
    }
    #[test]
    fn one_press_takes_one_picture_at_the_right_moment() {
        for hz in [60.0, 90.0, 120.0] {
            for calm in [false, true] {
                let (mut i, t0) = (Iris::default(), 77.123);
                assert!(i.start(calm));
                let (mut taken, mut heard, mut n) = (vec![], vec![], 0);
                loop {
                    let (due, ms) = (i.step(t0 + n as f64 / hz, 1.0 / hz), (n + 1) as f64 / hz * 1e3);
                    taken.extend(due.take.then_some(ms));
                    heard.extend(due.clap.then_some(ms));
                    // Something is to be seen in the very first frame.
                    assert!(n > 0 || i.now.unwrap() != Pose::default());
                    n += 1;
                    if !i.busy() {
                        break;
                    }
                    assert!(!i.start(calm), "a second press while it runs");
                }
                let (take, clap, end) = if calm { (60.0, 60.0, 120.0) } else { (150.0, 400.0, 2300.0) };
                for (got, due) in [(taken, take), (heard, clap)] {
                    assert_eq!(got.len(), 1);
                    assert!((got[0] - due).abs() <= 500.0 / hz + 0.01, "{hz} {calm}: {got:?}");
                }
                assert!((n as f64 / hz * 1e3 - end).abs() <= 1000.0 / hz + 0.01);
            }
        }
    }
    #[test]
    fn stopped_midway_it_is_open_and_takes_nothing() {
        let mut i = Iris::default();
        i.start(false);
        for n in 0..8 {
            assert_eq!(i.step(n as f64 / 120.0, 1.0 / 120.0), Due::default());
        }
        assert!(i.owes());
        i.stop();
        assert!(!i.busy() && i.now.is_none() && i.step(0.3, 1.0 / 120.0) == Due::default());
        assert!(i.start(false));
    }
    #[test]
    fn blades_that_are_left_out_would_not_be_seen() {
        for step in 0..=120 {
            let shut = step as f32 / 120.0;
            let (turn, out) = ((TURN * shut).to_radians(), AWAY * (1.0 - shut));
            let (mut used, mut shadow) = ([0u32; 8], [0u32; 8]);
            for i in 0..9000 {
                let (a, r) = (i as f32 * 2.399_963, (i as f32 / 9000.0).sqrt());
                if out == 0.0 && r < 0.06 {
                    // Shut, all edges and shadows meet in the middle: dark on dark.
                    continue;
                }
                let (x, y) = (a.cos() * r, a.sin() * r);
                let part = (x >= 0.0) as usize + 2 * (y >= 0.0) as usize;
                let c = covers(x, y, turn, out);
                for k in 0..8 {
                    let n = (first(turn, part) + k) % 8;
                    let (s, co) = (turn + n as f32 * FRAC_PI_4).sin_cos();
                    let (lx, ly) = (x * co + y * s, y * co - x * s - out);
                    if c[(n + 1) % 8] {
                        continue;
                    }
                    if c[n] {
                        used[k] += 1;
                    } else if blade_at(lx, ly).0 < SOFT && ly < DEEP && lx > -TAIL && lx < LONG && !c[(n + 2) % 8] {
                        shadow[k] += 1;
                    }
                }
            }
            // No blade that is left out, and as good as nothing of their shadows.
            assert!((0..8).all(|k| seen(out).contains(&k) || used[k] == 0 && shadow[k] < 2), "{shut}: {used:?} {shadow:?}");
        }
    }
    /// Which blade covers the point, for all eight.
    fn covers(x: f32, y: f32, turn: f32, out: f32) -> [bool; 8] {
        std::array::from_fn(|i| {
            let (s, c) = (turn + i as f32 * FRAC_PI_4).sin_cos();
            blade_at(x * c + y * s, y * c - x * s - out).1 < 0.0
        })
    }
    #[test]
    fn shut_there_is_no_gap_as_far_as_the_corners_and_beyond() {
        for i in 1..=200_000 {
            let (a, r) = (i as f32 * 2.399_963, (i as f32 / 200_000.0).sqrt() * 1.15);
            assert!(covers(a.cos() * r, a.sin() * r, 38f32.to_radians(), 0.0).contains(&true), "{a} {r}");
        }
    }
    #[test]
    fn each_blade_lies_on_the_one_before() {
        for step in 0..=30 {
            let shut = step as f32 / 30.0;
            let (turn, out) = ((TURN * shut).to_radians(), AWAY * (1.0 - shut));
            for i in 0..6000 {
                let (a, r) = (i as f32 * 2.399_963, (i as f32 / 6000.0).sqrt());
                let (x, y) = (a.cos() * r, a.sin() * r);
                let c = covers(x, y, turn, out);
                if !c.contains(&true) {
                    continue;
                }
                assert!(shut > 0.0, "open, nothing is in the way");
                let first = first(turn, (x >= 0.0) as usize + 2 * (y >= 0.0) as usize);
                let top = seen(out).map(|k| (first + k) % 8).rfind(|k| c[*k]).unwrap();
                assert!(!c[(top + 1) % 8], "{shut}: {x} {y}");
            }
        }
    }
    #[test]
    fn it_hides_the_view_and_nothing_else() {
        let mut g = Renderer::new(&instance(), None).unwrap();
        let mut cv = Canvas::new(&[]);
        let (w, h, view) = (300, 500, rect(0.0, 60.0, 300.0, 400.0));
        let mut i = Iris::default();
        let give_up = std::time::Instant::now();
        while i.skin.is_none() {
            i.ready(&g.dev, view, 1.0);
            assert!(give_up.elapsed().as_secs() < 20);
        }
        let mut shot = |ms: f64| {
            i.now = pose(ms, false);
            cv.begin(w, h, 1.0);
            cv.fill(cv.screen(), Color::hex(0xFF00FF));
            i.draw(&mut cv, view);
            g.render(&mut cv, w, h, Color::BLACK, [0.0, -1.0, 1.0], None);
            g.screenshot().unwrap()
        };
        let at = |i: &Image, x: u32, y: u32| { let p = ((y * w + x) * 4) as usize; [i.px[p], i.px[p + 1], i.px[p + 2]] };
        let bare = |i: &Image| (0..w * h).filter(|p| at(i, p % w, p / w) == [255, 0, 255]).count();
        assert_eq!(bare(&shot(0.0)), (w * h) as usize);
        let shut = shot(CLOSE + 10.0);
        assert_eq!(bare(&shut), (w * 100) as usize, "all of the view, none of what is around it");
        for y in 60..460 {
            for x in 0..w {
                let c = at(&shut, x, y);
                assert!(c[0].abs_diff(c[1]) < 12 && c[0] < 0x70, "light at {x} {y}: {c:?}");
            }
        }
        let (a, b) = (bare(&shot(CLOSE * 0.53)), bare(&shot(CLOSE * 0.87)));
        assert!(a > b && b > (w * 100) as usize, "{a} {b}");
    }
}
