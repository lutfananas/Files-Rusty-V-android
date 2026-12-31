//! Long exposures from short ones: water turns to silk and lamps to lines while the rest stays
//! sharp; or, with the phone following something, that is sharp and the world behind it flies by.
use crate::plus::{self, Burst, Levels, Moves};
use rayon::prelude::*;

/// Movement of a whole view between two shots: a shift, and a little turning and growing.
/// Lengths are in squares of the sensor.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shift {
    a: f32,
    b: f32,
    x: f32,
    y: f32,
}
impl Shift {
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (self.a * x - self.b * y + self.x, self.b * x + self.a * y + self.y)
    }
    /// This one, then the next.
    fn then(&self, n: &Shift) -> Shift {
        let (x, y) = n.at(self.x, self.y);
        // Products of two tiny turnings are left out.
        Shift { a: self.a + n.a, b: self.b + n.b, x: self.x + x, y: self.y + y }
    }
    fn back(&self) -> Shift {
        let i = Shift { a: -self.a, b: -self.b, x: -self.x, y: -self.y };
        let (x, y) = self.at(self.x, self.y);
        Shift { x: i.x + x - self.x, y: i.y + y - self.y, ..i }
    }
}
fn place(i: usize, m: &Moves, w: usize, h: usize) -> (f32, f32) {
    ((i % m.cols) as f32 * 8.0 - w as f32 / 2.0, (i / m.cols) as f32 * 8.0 - h as f32 / 2.0)
}
fn middle(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.0;
    }
    let k = v.len() / 2;
    *v.select_nth_unstable_by(k, f32::total_cmp).1
}
/// What most tiles do; with `centre`, what those in the middle of the view do. `flat`: tiles that
/// have nothing to hold on to.
fn common(m: &Moves, w: usize, h: usize, centre: bool, flat: &[bool]) -> Shift {
    let near = |i: usize| { let (x, y) = place(i, m, w, h); !flat[i] && (!centre || (x / (0.20 * w as f32)).powi(2) + (y / (0.20 * h as f32)).powi(2) < 1.0) };
    let all: Vec<usize> = (0..m.v.len()).filter(|i| near(*i)).collect();
    // Each tile votes for its own movement and those next to it.
    let mut votes = std::collections::HashMap::<(i16, i16), u32>::new();
    for i in &all {
        let (x, y) = m.v[*i];
        (-1..2).for_each(|dy| (-1..2).for_each(|dx| *votes.entry((x + dx, y + dy)).or_default() += 1));
    }
    // Of what many do, the least movement: a hand holds still or follows, the rest runs.
    let many = votes.values().max().map_or(0, |n| n * 6 / 10);
    let Some(most) = votes.into_iter().filter(|(_, n)| *n >= many).map(|(v, n)| (v.0.abs() + v.1.abs(), u32::MAX - n, v)).min().map(|v| v.2) else { return Shift::default() };
    let mut s = Shift { x: most.0 as f32, y: most.1 as f32, ..Default::default() };
    if all.len() < 24 {
        return s;
    }
    // From there it grows over the view, as far as turning takes the tiles further out.
    for round in 0..10 {
        let far = if round < 7 { 3.0 } else { 1.2 };
        // Least squares over all tiles that agree so far.
        let (mut n, mut xs, mut ys, mut rr, mut dx, mut dy, mut p, mut q) = (0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64, 0.0f64);
        for i in &all {
            let (x, y) = place(*i, m, w, h);
            let (u, v) = (m.v[*i].0 as f32, m.v[*i].1 as f32);
            let (a, b) = s.at(x, y);
            if (a - u).hypot(b - v) > far {
                continue;
            }
            let (x, y, u, v) = (x as f64, y as f64, u as f64, v as f64);
            (n, xs, ys, rr, dx, dy) = (n + 1.0, xs + x, ys + y, rr + x * x + y * y, dx + u, dy + v);
            (p, q) = (p + x * u + y * v, q + x * v - y * u);
        }
        if n < 24.0 {
            break;
        }
        let d = rr - (xs * xs + ys * ys) / n;
        if d < 1.0 {
            break;
        }
        let a = (p - (xs * dx + ys * dy) / n) / d;
        let b = (q - (xs * dy - ys * dx) / n) / d;
        s = Shift { a: a as f32, b: b as f32, x: ((dx - a * xs + b * ys) / n) as f32, y: ((dy - b * xs - a * ys) / n) as f32 };
    }
    s
}
/// Which tiles have no structure that rises above the noise.
fn flat(b: &Burst, s: &[u16], m: &Moves) -> Vec<bool> {
    let (pw, ph) = (b.w / 2, b.h / 2);
    let scale = 1.0 / (b.white - b.black[0]).max(1.0);
    (0..m.v.len()).into_par_iter().map(|i| {
        let (x0, y0) = ((i % m.cols * 8).saturating_sub(8).min(pw - 16), (i / m.cols * 8).saturating_sub(8).min(ph - 16));
        // Green only, four by four together.
        let mut v = [0.0f32; 16];
        for y in 0..16 {
            for x in 0..16 {
                v[y / 4 * 4 + x / 4] += (s[(y0 + y) * 2 * b.w + (x0 + x) * 2 + 1] as f32 - b.black[1]) * scale / 16.0;
            }
        }
        let mean = v.iter().sum::<f32>() / 16.0;
        let var = v.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / 16.0;
        var < (b.noise[0] * mean.max(0.0) + b.noise[1]) / 16.0 * 6.0 + 1e-7
    }).collect()
}
fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// 0..1 above black, like [`plus::merge`]. `pan`: the phone follows what is in the middle.
pub fn traces(b: &Burst, pan: bool) -> Vec<f32> {
    let (w, h, n) = (b.w, b.h, b.shots.len());
    let (mut sharp, base) = plus::merge(b);
    if n < 2 {
        return sharp;
    }
    let (pw, ph) = (w / 2, h / 2);
    let greys: Vec<Levels> = b.shots.iter().map(|s| Levels::of(s, w, h, b.white)).collect();
    let steps: Vec<Moves> = (1..n).map(|i| plus::align(&greys[i - 1], &greys[i])).collect();
    drop(greys);
    let bare = flat(b, b.shots[base], &steps[0]);
    let own: Vec<Shift> = steps.iter().map(|m| common(m, pw, ph, pan, &bare)).collect();
    // Where the still part of the base is in each shot.
    let mut at = vec![Shift::default(); n];
    for i in base + 1..n {
        at[i] = at[i - 1].then(&own[i - 1]);
    }
    for i in (0..base).rev() {
        at[i] = at[i + 1].then(&own[i].back());
    }
    // How each tile moves against that, from each shot to the next; the last goes on like the one
    // before it.
    let (cols, rows) = (steps[0].cols, steps[0].rows);
    let runs: Vec<Vec<(f32, f32)>> = (0..n).map(|i| {
        let k = i.min(n - 2);
        let m = &steps[k];
        let v: Vec<(f32, f32)> = (0..cols * rows).map(|t| {
            if bare[t] {
                return (0.0, 0.0);
            }
            let (x, y) = place(t, m, pw, ph);
            let (a, b) = own[k].at(x, y);
            (m.v[t].0 as f32 - a, m.v[t].1 as f32 - b)
        }).collect();
        // A tile that disagrees with all around it is wrong.
        (0..cols * rows).map(|t| {
            let (tx, ty) = (t % cols, t / cols);
            let near = |f: fn(&(f32, f32)) -> f32| middle((ty.saturating_sub(1)..(ty + 2).min(rows)).flat_map(|y| (tx.saturating_sub(1)..(tx + 2).min(cols)).map(move |x| (x, y))).map(|(x, y)| f(&v[y * cols + x])).collect());
            (near(|v| v.0), near(|v| v.1))
        }).collect()
    }).collect();
    let span = b.black.map(|k| 1.0 / (b.white - k).max(1.0));
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_exact_mut(w * 2).enumerate().for_each(|(y, o)| {
        for x in 0..pw {
            let mut sum = [0.0f32; 4];
            let mut many = 0.0f32;
            let t = (y + 4) / 8 * cols + (x + 4) / 8;
            let (px, py) = (x as f32 - pw as f32 / 2.0, y as f32 - ph as f32 / 2.0);
            for i in 0..n {
                let (dx, dy) = at[i].at(px, py);
                let (ux, uy) = runs[i][t.min(cols * rows - 1)];
                // Between two shots it went on; the gap is filled by what was there, moved on.
                let k = (ux.hypot(uy).round() as usize).clamp(1, 48);
                let one = 1.0 / k as f32;
                for s in 0..k {
                    let f = s as f32 * one;
                    let (sx, sy) = ((x as f32 + dx - ux * f).round(), (y as f32 + dy - uy * f).round());
                    if sx < 0.0 || sy < 0.0 || sx >= pw as f32 || sy >= ph as f32 {
                        continue;
                    }
                    let p = sy as usize * 2 * w + sx as usize * 2;
                    let q = b.shots[i];
                    for (c, v) in [q[p], q[p + 1], q[p + w], q[p + w + 1]].into_iter().enumerate() {
                        sum[c] += (v as f32 - b.black[c]) * span[c] * one;
                    }
                    many += one;
                }
            }
            if many > 0.0 {
                for c in 0..4 {
                    o[c / 2 * w + x * 2 + c % 2] = sum[c] / many;
                }
            }
        }
    });
    // Where the traces are wanted, on the grid of the tiles.
    let part: Vec<f32> = if pan {
        (0..cols * rows).map(|t| if bare[t] { 1.0 } else { smooth(1.0, 3.0, runs.iter().map(|r| r[t].0.hypot(r[t].1)).sum::<f32>() / n as f32) }).collect()
    } else {
        (0..cols * rows).into_par_iter().map(|t| {
            let (x0, y0) = ((t % cols * 8).saturating_sub(4).min(pw - 8), (t / cols * 8).saturating_sub(4).min(ph - 8));
            let (mut d, mut m) = (0.0f32, 0.0f32);
            for y in 0..8 {
                for x in 0..8 {
                    let p = (y0 + y) * 2 * w + (x0 + x) * 2 + 1;
                    d += (out[p] - sharp[p]).abs() / 64.0;
                    m += sharp[p] / 64.0;
                }
            }
            smooth(1.6, 4.0, d / (((b.noise[0] * m.max(0.0) + b.noise[1]) / n as f32).sqrt() + m * 0.03 + 1e-4))
        }).collect()
    };
    let soft: Vec<f32> = (0..cols * rows).map(|t| {
        let (tx, ty) = (t % cols, t / cols);
        let (mut s, mut k) = (0.0, 0.0);
        for y in ty.saturating_sub(1)..(ty + 2).min(rows) {
            for x in tx.saturating_sub(1)..(tx + 2).min(cols) {
                (s, k) = (s + part[y * cols + x], k + 1.0);
            }
        }
        s / k
    }).collect();
    sharp.par_chunks_exact_mut(w).zip(out.par_chunks_exact(w)).enumerate().for_each(|(y, (s, o))| {
        let v = (y / 2) as f32 / 8.0;
        let (j, g) = ((v as usize).min(rows - 2), v.fract());
        for (x, (s, o)) in s.iter_mut().zip(o).enumerate() {
            let u = (x / 2) as f32 / 8.0;
            let (i, f) = ((u as usize).min(cols - 2), u.fract());
            let r = |j: usize| soft[j * cols + i] * (1.0 - f) + soft[j * cols + i + 1] * f;
            *s += (o - *s) * (r(j) * (1.0 - g) + r(j + 1) * g);
        }
    });
    sharp
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: usize = 640;
    const H: usize = 480;
    /// A pattern without repetition, 0..1.
    fn wall(x: f32, y: f32) -> f32 {
        let n = |i: i32, j: i32| ((i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177) as u32 >> 16) as f32 / 65_535.0;
        let (x, y) = (x / 7.0, y / 7.0);
        let (i, j) = (x.floor() as i32, y.floor() as i32);
        let (f, g) = (x - x.floor(), y - y.floor());
        (n(i, j) * (1.0 - f) + n(i + 1, j) * f) * (1.0 - g) + (n(i, j + 1) * (1.0 - f) + n(i + 1, j + 1) * f) * g
    }
    fn shots(n: usize, see: impl Fn(usize, f32, f32) -> f32) -> Vec<Vec<u16>> {
        (0..n).map(|i| (0..W * H).map(|p| {
            // The four photosites of a square see the same.
            let (x, y) = ((p % W / 2) as f32, (p / W / 2) as f32);
            let r = ((p as u32 ^ (i as u32) << 20).wrapping_mul(2_654_435_761) >> 16) as f32 / 65_535.0 - 0.5;
            (64.0 + 900.0 * see(i, x, y) + r * 8.0) as u16
        }).collect()).collect()
    }
    fn run(s: &[Vec<u16>], pan: bool) -> Vec<f32> {
        traces(&Burst { w: W, h: H, shots: s.iter().map(|s| s.as_slice()).collect(), black: [64.0; 4], white: 1023.0, noise: [1e-6, 7e-6] }, pan)
    }
    fn detail(v: &[f32], x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> f32 {
        y.flat_map(|y| x.clone().map(move |x| (x, y))).map(|(x, y)| (v[y * 2 * W + x * 2] - v[y * 2 * W + x * 2 + 4]).abs()).sum()
    }
    #[test]
    fn shifts_add_up() {
        let s = Shift { a: 0.002, b: -0.003, x: 14.0, y: -5.0 };
        let r = s.then(&s.back());
        assert!(r.x.abs() < 0.1 && r.y.abs() < 0.1 && r.a == 0.0, "{r:?}");
    }
    #[test]
    fn what_moves_leaves_a_trace_and_the_rest_stays_sharp() {
        // A hand that shakes, and a stream in the lower half.
        let hand = |i: usize| ([0.0, 2.0, -1.0, 3.0, 1.0, -2.0, 0.0, 2.0][i], [0.0, -1.0, 2.0, 1.0, 0.0, 1.0, -2.0, 1.0][i]);
        let see = |i: usize, x: f32, y: f32| { let (hx, hy) = hand(i); let (x, y) = (x + hx, y + hy); if y > 120.0 { 0.2 + 0.4 * wall(x - i as f32 * 9.0, y) } else { 0.2 + 0.4 * wall(x, y) } };
        let s = shots(8, see);
        let one: Vec<f32> = s[0].iter().map(|v| (*v as f32 - 64.0) / 959.0).collect();
        let v = run(&s, false);
        let still = detail(&v, 30..290, 20..100) / detail(&one, 30..290, 20..100);
        let flows = detail(&v, 60..260, 145..220) / detail(&one, 60..260, 145..220);
        assert!(still > 0.85 && flows < 0.35, "still {still:.2}, flowing {flows:.2}");
    }
    #[test]
    fn what_is_followed_stays_sharp() {
        // Something in the middle, the world behind it rushing past.
        let see = |i: usize, x: f32, y: f32| if (x - 160.0).abs() < 50.0 && (y - 120.0).abs() < 45.0 { 0.2 + 0.4 * wall(x + i as f32, y + 500.0) } else { 0.2 + 0.4 * wall(x + i as f32 * 12.0, y) };
        let s = shots(7, see);
        let one: Vec<f32> = s[0].iter().map(|v| (*v as f32 - 64.0) / 959.0).collect();
        let v = run(&s, true);
        let it = detail(&v, 125..195, 90..150) / detail(&one, 125..195, 90..150);
        let world = detail(&v, 20..90, 20..220) / detail(&one, 20..90, 20..220);
        assert!(it > 0.85 && world < 0.35, "followed {it:.2}, behind {world:.2}");
    }
}
