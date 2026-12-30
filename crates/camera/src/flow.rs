//! Motion between preview pictures. The screen shows 120 pictures a second, a camera gives 30 or 60.
//! How the view moved from one picture to the next is measured finer than a pixel; for every
//! refresh of the screen the nearest picture is then put where it would have been at that moment.
use crate::rig::Frame;
use lumina::gfx::Tex;
use std::collections::VecDeque;
use std::sync::Arc;

/// Long side of the grid that motion is measured on.
const GRID: usize = 160;

/// From a picture to a later one. Lengths are in heights of the upright picture at zoom 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Motion {
    pub x: f32,
    pub y: f32,
    /// Clockwise, in radians.
    pub turn: f32,
    /// Logarithm of how much larger things became.
    pub size: f32,
}
impl Motion {
    pub fn part(self, k: f32) -> Self {
        Motion { x: self.x * k, y: self.y * k, turn: self.turn * k, size: self.size * k }
    }
    /// This one, then the next. Good for the small motions there are between pictures.
    pub fn then(self, n: Self) -> Self {
        Motion { x: self.x + n.x, y: self.y + n.y, turn: self.turn + n.turn, size: self.size + n.size }
    }
    /// The longest way a spot goes, in heights at zoom 1.
    pub fn length(&self) -> f32 {
        self.x.hypot(self.y) + (self.turn.abs() + self.size.abs()) * 0.5
    }
}

struct Level {
    w: usize,
    h: usize,
    px: Vec<f32>,
}
impl Level {
    fn half(&self) -> Self {
        let (w, h) = (self.w / 2, self.h / 2);
        let at = |x: usize, y: usize| self.px[y * self.w + x];
        let px = (0..w * h).map(|i| { let (x, y) = (i % w * 2, i / w * 2); (at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1)) / 4.0 }).collect();
        Level { w, h, px }
    }
    fn at(&self, x: f32, y: f32) -> Option<f32> {
        if !(x >= 0.0 && y >= 0.0 && x < (self.w - 1) as f32 && y < (self.h - 1) as f32) {
            return None;
        }
        let (i, j) = (x as usize, y as usize);
        let (a, b) = (x - i as f32, y - j as f32);
        let p = &self.px[j * self.w + i..];
        let q = &p[self.w..];
        Some((p[0] * (1.0 - a) + p[1] * a) * (1.0 - b) + (q[0] * (1.0 - a) + q[1] * a) * b)
    }
}
/// The brightness of a picture, upright, on a coarse grid and two coarser ones.
pub struct Luma(Vec<Level>);
impl Luma {
    pub fn of(f: &Frame) -> Self {
        let (fw, fh) = (f.w as usize, f.h as usize);
        let k = (fw.max(fh) as f32 / GRID as f32).max(1.0);
        // Multiples of four, so that the coarser grids fit exactly.
        let (gw, gh) = (((fw as f32 / k) as usize & !3).max(4), ((fh as f32 / k) as usize & !3).max(4));
        // Whole areas are averaged, or fine patterns would seem to move by themselves. Every
        // second line is enough for that.
        let edge = |i: usize, n: usize, size: usize| i * size / n;
        let mut cells = vec![0u32; gw];
        let mut grid = Vec::with_capacity(gw * gh);
        for gy in 0..gh {
            cells.fill(0);
            let (from, to) = (edge(gy, gh, fh), edge(gy + 1, gh, fh).max(edge(gy, gh, fh) + 1));
            let mut lines = 0;
            for y in (from..to).step_by(2) {
                let Some(line) = f.y.get(y * f.y_row..y * f.y_row + fw) else { continue };
                lines += 1;
                for (gx, c) in cells.iter_mut().enumerate() {
                    *c += line[edge(gx, gw, fw)..edge(gx + 1, gw, fw)].iter().map(|v| *v as u32).sum::<u32>();
                }
            }
            grid.extend(cells.iter().enumerate().map(|(gx, c)| *c as f32 / ((edge(gx + 1, gw, fw) - edge(gx, gw, fw)) * lines.max(1)) as f32));
        }
        // Upright, as in `feed`.
        let quarter = f.turn.rem_euclid(180) == 90;
        let (w, h) = if quarter { (gh, gw) } else { (gw, gh) };
        let px = (0..w * h).map(|i| {
            let (x, y) = ((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            let (u, v) = crate::rig::on_sensor(x / w as f32, y / h as f32, f.turn, f.mirror);
            grid[(v * gh as f32) as usize * gw + (u * gw as f32) as usize]
        }).collect();
        let a = Level { w, h, px };
        let b = a.half();
        let c = b.half();
        Luma(vec![a, b, c])
    }
}
/// Solves for the change of the five unknowns.
fn solve(mut m: [[f64; 6]; 5]) -> Option<[f64; 5]> {
    for i in 0..5 {
        let p = (i..5).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, p);
        if m[i][i].abs() < 1e-9 {
            return None;
        }
        for r in 0..5 {
            if r != i {
                let k = m[r][i] / m[i][i];
                let row = m[i];
                m[r].iter_mut().zip(row).for_each(|(a, b)| *a -= k * b);
            }
        }
    }
    Some(std::array::from_fn(|i| m[i][5] / m[i][i]))
}
/// How the view moved from `a` (taken at zoom `za`) to `b` (at `zb`), starting to look around
/// `guess`. None if the two have too little in common, as after a cut.
pub fn measure(a: &Luma, za: f32, b: &Luma, zb: f32, guess: Motion) -> Option<Motion> {
    if (a.0[0].w, a.0[0].h) != (b.0[0].w, b.0[0].h) {
        return None;
    }
    let zoomed = (zb / za) as f64;
    // Scale times cosine and sine, shift in cells of the level, and the change of brightness.
    let (mut k, mut t) = (zoomed * (guess.size as f64).exp(), guess.turn as f64);
    let tall = a.0[0].h as f64;
    let (mut dx, mut dy, mut m) = (guess.x as f64 * zb as f64 * tall, guess.y as f64 * zb as f64 * tall, 0.0f64);
    // Every `every`th spot of every `every`th line counts.
    let diff = |a: &Level, b: &Level, every: usize, k: f64, t: f64, dx: f64, dy: f64, m: f64, mut each: Option<&mut [[f64; 6]; 5]>| -> (f64, usize) {
        let (cx, cy) = ((a.w - 1) as f32 / 2.0, (a.h - 1) as f32 / 2.0);
        let (c, s) = ((k * t.cos()) as f32, (k * t.sin()) as f32);
        let (dx, dy, m) = (dx as f32, dy as f32, m as f32);
        let half = 2.0 / a.h as f32;
        let (mut sum, mut n) = (0.0f64, 0);
        for y in (1..a.h - 1).step_by(every) {
            // One line fits single precision; the lines are added up in double.
            let (mut line, mut acc) = (0.0f32, [0.0f32; 20]);
            // Staggered, so that no column is left out.
            for x in (1 + y / every % every..a.w - 1).step_by(every) {
                let (px, py) = (x as f32 - cx, y as f32 - cy);
                let Some(v) = b.at(cx + c * px - s * py + dx, cy + s * px + c * py + dy) else { continue };
                let i = y * a.w + x;
                let r = v - a.px[i] - m;
                // Someone walking through counts little; the view as a whole decides.
                let w = 1.0 / (1.0 + r * r * (1.0 / 81.0));
                line += w * r * r;
                n += 1;
                if each.is_some() {
                    let (gx, gy) = ((a.px[i + 1] - a.px[i - 1]) / 2.0, (a.px[i + a.w] - a.px[i - a.w]) / 2.0);
                    // Size and turn in units of half the height, so all unknowns weigh alike.
                    let (gs, gt) = ((gx * px + gy * py) * half, (gy * px - gx * py) * half);
                    let (wx, wy, ws, wt, wr) = (w * gx, w * gy, w * gs, w * gt, w * r);
                    let new = [wx * gx, wx * gy, wx * gs, wx * gt, -wx, -wx * r, wy * gy, wy * gs, wy * gt, -wy, -wy * r, ws * gs, ws * gt, -ws, -ws * r, wt * gt, -wt, -wt * r, w, wr];
                    acc.iter_mut().zip(new).for_each(|(a, b)| *a += b);
                }
            }
            sum += line as f64;
            if let Some(h) = each.as_deref_mut() {
                let mut it = acc.iter();
                for (p, row) in h.iter_mut().enumerate() {
                    row[p..].iter_mut().zip(&mut it).for_each(|(a, b)| *a += *b as f64);
                }
            }
        }
        (sum / n.max(1) as f64, n)
    };
    for l in (0..a.0.len()).rev() {
        let (la, lb) = (&a.0[l], &b.0[l]);
        let f = (1 << l) as f64;
        // The finest grid has more spots than are needed to be exact.
        let every = if l == 0 { 2 } else { 1 };
        for _ in 0..if l == 0 { 10 } else { 24 } {
            let mut h = [[0.0; 6]; 5];
            let (_, n) = diff(la, lb, every, k, t, dx / f, dy / f, m, Some(&mut h));
            if n * 3 * every * every < la.w * la.h {
                return None;
            }
            for p in 0..5 {
                for q in 0..p {
                    h[p][q] = h[q][p];
                }
            }
            // Where there is nothing to hold on to, nothing moves.
            let hold = n as f64 * 0.02;
            for (p, more) in [1.0, 1.0, 1.5, 1.5, 0.01].into_iter().enumerate() {
                h[p][p] += hold * more;
            }
            let d = solve(h)?;
            let half = la.h as f64 / 2.0;
            (dx, dy) = (dx + d[0] * f, dy + d[1] * f);
            (k, t, m) = (k + d[2] / half, t + d[3] / half, m + d[4]);
            if d[0].abs() + d[1].abs() + d[2].abs() + d[3].abs() < if l == 0 { 0.004 } else { 0.01 } {
                break;
            }
        }
    }
    let (la, lb) = (&a.0[0], &b.0[0]);
    let size = (k / zoomed).ln();
    if !(dx.abs() < la.w as f64 * 0.4 && dy.abs() < la.h as f64 * 0.4 && t.abs() < 0.2 && size.abs() < 0.3) {
        return None;
    }
    // It has to explain the new picture better than standing still does.
    let ((with, _), (still, _)) = (diff(la, lb, 2, k, t, dx, dy, m, None), diff(la, lb, 2, zoomed, 0.0, 0.0, 0.0, m, None));
    if with > still * 1.02 + 0.05 || with > 60.0 {
        return None;
    }
    let d = zb as f64 * tall;
    Some(Motion { x: (dx / d) as f32, y: (dy / d) as f32, turn: t as f32, size: size as f32 })
}

/// Follows the pictures of the camera, away from the drawing thread.
#[derive(Default)]
pub struct Watch {
    last: Option<(Luma, f32, u32)>,
    step: Motion,
    /// How much closer the last picture really is than the driver said, as a logarithm.
    off: f32,
    /// When the zoom last changed, and the time of the last picture, in seconds.
    zoomed: f64,
    time: f64,
    /// Pictures to let pass, and how many it was the last time.
    rest: u32,
    rested: u32,
    /// Slow ones in a row.
    slow: u32,
}
/// Longer than this for one picture, in seconds, and the camera would run out of buffers.
const SLOW: f64 = 0.02;
impl Watch {
    /// How the view moved since the picture before; None for the first of a session. On a phone
    /// too hot or too busy for it, it pauses, longer each time: pictures come first.
    pub fn see(&mut self, f: &Frame) -> Option<Motion> {
        if self.rest > 0 {
            self.rest -= 1;
            return None;
        }
        let start = std::time::Instant::now();
        let step = self.compare(f);
        self.took(start.elapsed().as_secs_f64());
        step
    }
    fn took(&mut self, secs: f64) {
        self.slow = if secs > SLOW { self.slow + 1 } else { 0 };
        // One hiccup is what the spare buffers are for.
        if self.slow > 3 || secs > SLOW * 5.0 {
            self.slow = 0;
            self.rested = (self.rested * 4).clamp(60, 1 << 20);
            (self.rest, self.last, self.step, self.off) = (self.rested, None, Motion::default(), 0.0);
        } else if self.slow == 0 && self.last.is_some() && self.rested > 0 {
            // Fine again; forgotten bit by bit.
            self.rested -= 1;
        }
    }
    /// Drivers say for each picture which zoom it has, and are often a few pictures early or late
    /// with it. Shown by that number, a zoom would jolt. So while the zoom changes, how much
    /// larger things really became is believed instead, and the difference is kept in `off`.
    fn compare(&mut self, f: &Frame) -> Option<Motion> {
        let l = Luma::of(f);
        let time = f.time as f64 * 1e-9;
        let dt = (time - self.time).clamp(0.0, 1.0) as f32;
        let Some((p, z, _)) = self.last.as_ref().filter(|p| p.2 == f.serial) else {
            (self.last, self.step, self.off, self.zoomed, self.time) = (Some((l, f.zoom, f.serial)), Motion::default(), 0.0, f64::MIN, time);
            return None;
        };
        let said = (f.zoom / z).ln();
        // Motion goes on much as before; failing that, it began or ended just now, or the zoom did
        // not change yet, whatever the driver says.
        let guesses = [self.step, Motion::default(), Motion { size: -said, ..self.step }];
        let found = (0..3).filter(|i| !guesses[..*i].contains(&guesses[*i])).find_map(|i| measure(p, *z, &l, f.zoom, guesses[i]));
        if said.abs() > 0.0005 {
            self.zoomed = time;
        }
        let calm = time - self.zoomed > 0.3;
        let was = self.off;
        self.step = found.unwrap_or_default();
        let step = found.map(|m| {
            if !calm || was != 0.0 {
                self.off = (was + m.size).clamp(-0.7, 0.7);
            }
            if calm {
                // By now the driver is right; back to its number, too slowly to be seen.
                self.off *= (-dt / 0.35).exp();
                if self.off.abs() < 0.0003 {
                    self.off = 0.0;
                }
            }
            Motion { size: m.size - (self.off - was), ..m }
        });
        self.last = Some((l, f.zoom, f.serial));
        self.time = time;
        step
    }
    /// The zoom that a picture just seen really has.
    pub fn zoom(&self, said: f32) -> f32 {
        said * self.off.exp()
    }
}

/// A preview picture on the graphics chip.
#[derive(Clone)]
pub struct Still {
    pub tex: Arc<Tex>,
    /// The zoom it was taken with.
    pub zoom: f32,
    /// Seconds, on the camera's clock.
    pub time: f64,
    /// How the view came here from the picture before, if that is known.
    pub step: Option<Motion>,
}
/// The last pictures, and the moment the screen shows.
#[derive(Default)]
pub struct Path {
    all: VecDeque<Still>,
    /// Seconds from the camera's clock to the screen's when each of the last pictures came.
    late: VecDeque<f64>,
    /// Seconds between two pictures.
    period: f64,
    /// Doublings of the zoom between the pictures at the moment that is shown.
    pub zoom: f32,
    /// The moment on the screen, and when that was asked for.
    shown: f64,
    asked: f64,
}
impl Path {
    pub fn clear(&mut self) {
        *self = Path::default();
    }
    pub fn add(&mut self, s: Still, now: f64) {
        if let Some(l) = self.all.back() {
            let gap = s.time - l.time;
            if !(0.0..0.5).contains(&gap) || gap == 0.0 {
                // The clock jumped or the camera paused: a new beginning.
                self.clear();
            } else if self.period == 0.0 {
                // Now it is known how far behind to run.
                (self.period, self.asked) = (gap, 0.0);
            } else {
                // A missing picture does not make the camera slower.
                self.period += (gap.min(self.period * 1.6) - self.period) * 0.08;
            }
        }
        self.late.push_back(now - s.time);
        if self.late.len() > 48 {
            self.late.pop_front();
        }
        self.all.push_back(s);
        // Whatever lies wholly behind the screen is done with.
        while self.all.len() > 6 || self.all.len() > 2 && self.all[1].time < self.shown {
            self.all.pop_front();
        }
    }
    /// What to show at `now`: the picture, and how it moves from where it was taken. Then the one
    /// on the other side of the moment, for the edges the first leaves bare. The screen runs one
    /// picture behind the camera, so that it always lies between two known ones.
    pub fn at(&mut self, now: f64) -> Option<((Still, Motion), Option<(Still, Motion)>)> {
        let new = self.all.back()?;
        // The screen must not run dry when a picture comes late, but one that was held up for
        // once does not count. A little room, as pictures are only noticed at a refresh.
        let (mut most, mut late) = (f64::MIN, f64::MIN);
        for l in &self.late {
            if *l > most {
                (most, late) = (*l, most);
            } else {
                late = late.max(*l);
            }
        }
        let aim = now - if late > f64::MIN { late } else { most } - self.period - 0.002;
        // The clock of the screen runs evenly. It is only made a little faster or slower to stay
        // on course, and never goes backwards.
        let dt = (now - self.asked).max(0.0);
        let on = self.shown + dt;
        let t = if self.asked == 0.0 || (aim - on).abs() > 0.1 { aim } else { on + ((aim - on) * 3.0 * dt).clamp(-0.04 * dt, 0.04 * dt) };
        let t = t.max(self.shown).min(new.time);
        (self.shown, self.asked) = (t, now);
        let i = self.all.iter().position(|s| s.time >= t).unwrap_or(self.all.len() - 1);
        let b = &self.all[i];
        let (Some(a), Some(step)) = (i.checked_sub(1).map(|i| &self.all[i]), b.step) else {
            self.zoom = b.zoom.log2();
            return Some(((b.clone(), Motion::default()), None));
        };
        let k = ((t - a.time) / (b.time - a.time)).clamp(0.0, 1.0) as f32;
        self.zoom = a.zoom.log2() * (1.0 - k) + b.zoom.log2() * k;
        // The nearer one is moved: less to make up, and things that move by themselves keep an even beat.
        let (a, b) = ((a.clone(), step.part(k)), (b.clone(), step.part(k - 1.0)));
        Some(if k < 0.5 { (a, Some(b)) } else { (b, Some(a)) })
    }
    /// Whether the next refresh of the screen will look different without a new picture.
    pub fn moving(&self) -> bool {
        let Some(n) = self.all.back() else { return false };
        // About a quarter of a pixel on a tall screen.
        self.shown < n.time - 1e-4 || self.all.iter().any(|s| s.step.is_some_and(|m| m.length() * s.zoom > 0.00015))
    }
    pub fn newest(&self) -> Option<&Still> {
        self.all.back()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::feed::nv12;
    use lumina::gfx::Image;
    /// A scene with large and small things, seen after a motion.
    fn see(m: Motion, zoom: f32, light: f32) -> Image {
        let (w, h) = (360u32, 480u32);
        let f = |x: f32, y: f32| {
            let v = 110.0 + 45.0 * (x * 9.0 + (y * 5.0).sin()).sin() * (y * 11.0 + 1.0).cos() + 30.0 * ((x * 31.0).sin() * (y * 27.0 + x * 8.0).cos()) + 25.0 * (((x * 3.0).floor() + (y * 3.0).floor()) % 2.0);
            v + light
        };
        let px = (0..w * h).flat_map(|i| {
            let (x, y) = (((i % w) as f32 + 0.5 - w as f32 / 2.0) / h as f32 / zoom, ((i / w) as f32 + 0.5 - h as f32 / 2.0) / h as f32 / zoom);
            // Backwards through the motion, to where this spot was before.
            let (x, y) = (x - m.x, y - m.y);
            let (s, c) = (-m.turn).sin_cos();
            let k = (-m.size).exp();
            let v = f((x * c - y * s) * k, (x * s + y * c) * k).clamp(0.0, 255.0) as u8;
            [v, v, v, 255]
        }).collect();
        Image { w, h, px }
    }
    fn luma(i: &Image, turn: i32, mirror: bool) -> Luma {
        let (w, h, y, c) = nv12(i, turn, mirror);
        Luma::of(&Frame { w, h, y: &y, y_row: w as usize, u: &c, v: &c[1..], c_row: w as usize, c_step: 2, turn, mirror, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None })
    }
    #[test]
    fn motion_is_found_finer_than_a_pixel() {
        for (turn, mirror) in [(90, false), (270, true), (0, false)] {
            let a = luma(&see(Motion::default(), 1.0, 0.0), turn, mirror);
            for m in [Motion::default(), Motion { x: 0.004, y: -0.002, ..Default::default() }, Motion { x: -0.05, y: 0.03, turn: 0.02, size: 0.01 }, Motion { x: 0.0, y: 0.0, turn: -0.03, size: -0.02 }] {
                // The light changes a little too, as it does.
                let b = luma(&see(m, 1.0, 6.0), turn, mirror);
                let g = measure(&a, 1.0, &b, 1.0, Motion::default()).expect("found");
                let d = Motion { x: g.x - m.x, y: g.y - m.y, turn: g.turn - m.turn, size: g.size - m.size };
                // 0.0006 of the height: less than one pixel and a half on a screen 2400 tall.
                assert!(d.length() < 0.0009, "turn {turn}: {m:?} found as {g:?}");
            }
        }
    }
    /// `cargo test --release -p camera --lib quick -- --ignored --nocapture`
    #[test]
    #[ignore = "a measurement"]
    fn quick() {
        let i = [0.0, 0.006].map(|x| see(Motion { x, y: x, ..Default::default() }, 1.0, 0.0).resized(1080, 1440));
        let f = i.map(|i| nv12(&i, 90, false));
        let clock = std::time::Instant::now();
        let l: Vec<_> = (0..100).map(|i| { let (w, h, y, c) = &f[i % 2]; Luma::of(&Frame { w: *w, h: *h, y, y_row: *w as usize, u: c, v: &c[1..], c_row: *w as usize, c_step: 2, turn: 90, mirror: false, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None }) }).collect();
        let a = clock.elapsed().as_secs_f64() * 10.0;
        let clock = std::time::Instant::now();
        for i in 1..100 {
            std::hint::black_box(measure(&l[i - 1], 1.0, &l[i], 1.0, Motion::default()));
        }
        println!("grid {a:.2} ms, motion {:.2} ms", clock.elapsed().as_secs_f64() * 10.0);
    }
    #[test]
    fn a_slow_phone_lets_pictures_pass() {
        let (w, h, y, c) = nv12(&see(Motion::default(), 1.0, 0.0), 90, false);
        let f = Frame { w, h, y: &y, y_row: w as usize, u: &c, v: &c[1..], c_row: w as usize, c_step: 2, turn: 90, mirror: false, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None };
        let mut s = Watch::default();
        s.took(1.0);
        assert!((0..60).all(|_| s.see(&f).is_none()) && s.rest == 0 && s.last.is_none());
        s.took(1.0);
        assert_eq!(s.rest, 240);
        // Now and then a slow one does no harm, four in a row do.
        let mut s = Watch::default();
        for i in 0..40 {
            s.took(if i % 4 < 3 { 0.03 } else { 0.004 });
        }
        assert_eq!(s.rest, 0);
        (0..4).for_each(|_| s.took(0.03));
        assert_eq!(s.rest, 60);
    }
    #[test]
    fn zooming_is_not_motion() {
        let (a, b) = (luma(&see(Motion::default(), 1.0, 0.0), 90, false), luma(&see(Motion::default(), 1.08, 0.0), 90, false));
        let g = measure(&a, 1.0, &b, 1.08, Motion::default()).unwrap();
        assert!(g.length() < 0.0012, "{g:?}");
        let (a, b) = (luma(&see(Motion::default(), 2.0, 0.0), 90, false), luma(&see(Motion { x: 0.01, ..Default::default() }, 2.0, 0.0), 90, false));
        let g = measure(&a, 2.0, &b, 2.0, Motion::default()).unwrap();
        assert!((g.x - 0.01).abs() < 0.0006, "{g:?}");
    }
    /// The zoom goes from 1 to 2 and rests. The driver says so three pictures too early.
    #[test]
    fn a_driver_that_errs_about_the_zoom() {
        let real = |i: i32| 2f32.powf(((i - 5) as f32 / 12.0).clamp(0.0, 1.0));
        let mut s = Watch::default();
        let (mut last, mut worst, mut said_worst) = (None::<f32>, 0.0f32, 0.0f32);
        for i in 0..40 {
            let (w, h, y, c) = nv12(&see(Motion::default(), real(i), 0.0), 90, false);
            let said = real(i + 3);
            let step = s.see(&Frame { w, h, y: &y, y_row: w as usize, u: &c, v: &c[1..], c_row: w as usize, c_step: 2, turn: 90, mirror: false, lens: 0, serial: 0, zoom: said, time: i as i64 * 33_333_333, step: None });
            // How large things look when shown at zoom 1 by the number that is believed.
            let look = (real(i) / s.zoom(said)).ln();
            if let Some(l) = last {
                let m = step.expect("found");
                // What is left is known as motion, so the screen can spread it.
                assert!((look - l - m.size).abs() < 0.004, "{i}: {} for {}", m.size, look - l);
                worst = worst.max((look - l).abs());
                said_worst = said_worst.max(((real(i) / said) / (real(i - 1) / real(i + 2))).ln().abs());
            }
            last = Some(look);
        }
        assert!(worst < 0.025 && said_worst > 0.05, "leaps of {worst}, by the driver's word {said_worst}");
        assert!(last.unwrap().abs() < 0.01 && s.off.abs() < 0.001, "{last:?} {}", s.off);
    }
    #[test]
    fn a_zoom_the_driver_kept_silent_about() {
        for k in [1.15f32, 1.0 / 1.15, 1.25, 0.8] {
            let (a, b) = (luma(&see(Motion::default(), 1.0, 0.0), 90, false), luma(&see(Motion::default(), k, 0.0), 90, false));
            let g = measure(&a, 1.0, &b, 1.0, Motion::default()).expect("found");
            assert!((g.size - k.ln()).abs() < 0.0015, "{k}: {} for {}", g.size, k.ln());
        }
    }
    #[test]
    fn nothing_to_see_stands_still_and_a_cut_is_no_motion() {
        let flat = |v: u8| luma(&Image { w: 360, h: 480, px: [v, v, v, 255].repeat(360 * 480) }, 90, false);
        assert!(measure(&flat(90), 1.0, &flat(120), 1.0, Motion::default()).is_none_or(|m| m.length() < 1e-4));
        let noise = |seed: u32| { let mut s = seed; luma(&Image { w: 360, h: 480, px: (0..360 * 480).flat_map(|i| { if i % 7 == 0 { s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); } let v = (s >> 24) as u8; [v, v, v, 255] }).collect() }, 90, false) };
        let m = measure(&noise(1), 1.0, &noise(77), 1.0, Motion::default());
        assert!(m.is_none_or(|m| m.length() < 0.02), "{m:?}");
    }
    #[test]
    fn the_screen_moves_evenly_between_the_pictures() {
        let r = lumina::gfx::Renderer::new(&lumina::gfx::instance(), None).unwrap();
        let tex = r.dev.upload_mips(&Image { w: 4, h: 4, px: vec![0; 64] }, 1);
        for rate in [30.0, 60.0] {
            let mut p = Path::default();
            // A steady pan: 0.3 heights a second. Pictures come unevenly, 50 to 56 ms late.
            let (mut n, mut last, mut worst) = (0u32, None::<f32>, 0.0f32);
            for i in 0..480 {
                let now = 10.0 + i as f64 / 120.0;
                while let t = 9.9 + n as f64 / rate
                    && t + 0.050 + (n * 7 % 4) as f64 * 0.002 <= now
                {
                    p.add(Still { tex: tex.clone(), zoom: 1.0, time: t, step: (n > 0).then(|| Motion { x: 0.3 / rate as f32, ..Default::default() }) }, now);
                    n += 1;
                }
                let Some(((s, m), _)) = p.at(now) else { continue };
                // Where something stands on the screen that was at 0 when the pan began.
                let x = (s.time - 9.9) as f32 * 0.3 + m.x;
                if let Some(l) = last.filter(|_| i > 120) {
                    worst = worst.max((x - l - 0.3 / 120.0).abs());
                }
                last = Some(x);
            }
            // Each of the 120 steps a second is the same to within a tenth.
            assert!(worst < 0.00025, "{rate}: {worst}");
        }
    }
}
