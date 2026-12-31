//! Everybody in one picture, also the one who took it: two photos of the same place, taken by two
//! people in turn. The second is laid over the first, and who is only in the second is put in.
use lumina::gfx::Image;
use rayon::prelude::*;

type H = [f64; 9];
/// Long side of the pictures the comparing is done on.
const SMALL: u32 = 512;

struct Grey {
    w: usize,
    h: usize,
    v: Vec<f32>,
}
impl Grey {
    fn of(i: &Image) -> Self {
        Grey { w: i.w as usize, h: i.h as usize, v: i.px.chunks_exact(4).map(|p| p[0] as f32 * 0.3 + p[1] as f32 * 0.59 + p[2] as f32 * 0.11).collect() }
    }
    /// The square around a spot without its mean, at length 1; `None` outside or where all is even.
    fn patch(&self, x: i32, y: i32, r: i32) -> Option<Vec<f32>> {
        if x < r || y < r || x + r >= self.w as i32 || y + r >= self.h as i32 {
            return None;
        }
        let mut p: Vec<f32> = (y - r..=y + r).flat_map(|j| &self.v[j as usize * self.w + (x - r) as usize..][..(2 * r + 1) as usize]).copied().collect();
        let mean = p.iter().sum::<f32>() / p.len() as f32;
        p.iter_mut().for_each(|v| *v -= mean);
        let len = p.iter().map(|v| v * v).sum::<f32>().sqrt();
        (len / (p.len() as f32).sqrt() > 3.0).then(|| p.into_iter().map(|v| v / len).collect())
    }
    /// Where `p` fits best around (x, y), finer than a pixel, and how well: 1 is the same.
    fn find(&self, p: &[f32], x: i32, y: i32, r: i32, reach: i32) -> Option<(f64, f64, f32)> {
        let fit = |x: i32, y: i32| self.patch(x, y, r).map_or(-1.0, |q| q.iter().zip(p).map(|(a, b)| a * b).sum::<f32>());
        let mut best = (x, y, -1.0);
        for j in -reach..=reach {
            for i in -reach..=reach {
                let f = fit(x + i, y + j);
                if f > best.2 {
                    best = (x + i, y + j, f);
                }
            }
        }
        let (bx, by, f) = best;
        if f < 0.0 {
            return None;
        }
        let top = |a: f32, b: f32, c: f32| { let d = a - 2.0 * b + c; if d < -1e-6 && a > -1.0 && c > -1.0 { ((a - c) * 0.5 / d).clamp(-0.5, 0.5) } else { 0.0 } };
        Some((bx as f64 + top(fit(bx - 1, by), f, fit(bx + 1, by)) as f64, by as f64 + top(fit(bx, by - 1), f, fit(bx, by + 1)) as f64, f))
    }
}
fn go(h: &H, x: f64, y: f64) -> (f64, f64) {
    let w = h[6] * x + h[7] * y + h[8];
    ((h[0] * x + h[1] * y + h[2]) / w, (h[3] * x + h[4] * y + h[5]) / w)
}
/// The plane-to-plane map that fits the pairs best. Lengths are brought near 1 before.
fn fit(pairs: &[[f64; 4]], size: f64) -> Option<H> {
    let mut m = [[0.0f64; 9]; 8];
    for p in pairs {
        let [x, y, u, v] = p.map(|v| v / size - 0.5);
        for (r, t) in [([x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y], u), ([0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y], v)] {
            for i in 0..8 {
                (0..8).for_each(|j| m[i][j] += r[i] * r[j]);
                m[i][8] += r[i] * t;
            }
        }
    }
    for i in 0..8 {
        let p = (i..8).max_by(|a, b| m[*a][i].abs().total_cmp(&m[*b][i].abs()))?;
        m.swap(i, p);
        if m[i][i].abs() < 1e-12 {
            return None;
        }
        for r in 0..8 {
            if r != i {
                let k = m[r][i] / m[i][i];
                (i..9).for_each(|c| m[r][c] -= k * m[i][c]);
            }
        }
    }
    let q: [f64; 9] = std::array::from_fn(|i| if i < 8 { m[i][8] / m[i][i] } else { 1.0 });
    // Back to pixels: before it x/size - 0.5, after it (u + 0.5) * size.
    let pre = |r: [f64; 3]| [r[0] / size, r[1] / size, r[2] - 0.5 * (r[0] + r[1])];
    let (a, b, c) = (pre([q[0], q[1], q[2]]), pre([q[3], q[4], q[5]]), pre([q[6], q[7], q[8]]));
    let out = |r: [f64; 3]| std::array::from_fn::<f64, 3, _>(|i| (r[i] + 0.5 * c[i]) * size);
    let (a, b) = (out(a), out(b));
    Some([a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]])
}
/// The map most pairs agree on, and those pairs.
fn agreed(pairs: &[[f64; 4]], size: f64, near: f64) -> Option<(H, Vec<[f64; 4]>)> {
    let good = |h: &H| pairs.iter().filter(|p| { let (u, v) = go(h, p[0], p[1]); (u - p[2]).hypot(v - p[3]) < near }).copied().collect::<Vec<_>>();
    if pairs.len() < 12 {
        return None;
    }
    let mut s = 0x9E37_79B9u32;
    let mut best: (usize, Option<H>) = (0, None);
    for _ in 0..1500 {
        let four: [[f64; 4]; 4] = std::array::from_fn(|_| {
            s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            pairs[(s >> 8) as usize % pairs.len()]
        });
        if let Some(h) = fit(&four, size) {
            let n = good(&h).len();
            if n > best.0 {
                best = (n, Some(h));
            }
        }
    }
    let mut h = best.1?;
    for _ in 0..3 {
        h = fit(&good(&h), size)?;
    }
    let g = good(&h);
    (g.len() >= 12 && g.len() * 5 > pairs.len()).then_some((h, g))
}
/// Where every spot of `a` lies in `b`; both as large as each other, pixels at whole numbers.
fn lay(a: &Image, b: &Image) -> Option<H> {
    let of = |n: u32| (Grey::of(&a.fit_within(n)), Grey::of(&b.fit_within(n)));
    let size = a.w.max(a.h) as f64;
    // Far away first, then ever finer.
    let (ca, cb) = of(SMALL / 4);
    let (ma, mb) = of(SMALL);
    let k = ma.w.max(ma.h) as f64 / ca.w.max(ca.h) as f64;
    let spots = |g: &Grey, n: i32, r: i32| {
        let step = (g.w.min(g.h) as i32 / n).max(1);
        (r..g.h as i32 - r).step_by(step as usize).flat_map(|y| (r..g.w as i32 - r).step_by(step as usize).map(move |x| (x, y))).collect::<Vec<_>>()
    };
    let far = (ca.w.max(ca.h) as f32 * 0.2) as i32;
    let pairs: Vec<[f64; 4]> = spots(&ma, 20, 9).into_par_iter().filter_map(|(x, y)| {
        let (cx, cy) = ((x as f64 / k) as i32, (y as f64 / k) as i32);
        let c = cb.find(&ca.patch(cx, cy, 5)?, cx, cy, 5, far).filter(|c| c.2 > 0.75)?;
        let m = mb.find(&ma.patch(x, y, 8)?, ((c.0 - cx as f64) * k) as i32 + x, ((c.1 - cy as f64) * k) as i32 + y, 8, 7).filter(|m| m.2 > 0.8)?;
        Some([x as f64, y as f64, m.0, m.1])
    }).collect();
    let (h, _) = agreed(&pairs, ma.w.max(ma.h) as f64, 2.0)?;
    let (fa, fb) = of(SMALL * 4);
    let f = fa.w.max(fa.h) as f64 / ma.w.max(ma.h) as f64;
    let pairs: Vec<[f64; 4]> = spots(&fa, 36, 12).into_par_iter().filter_map(|(x, y)| {
        let (u, v) = go(&h, x as f64 / f, y as f64 / f);
        let m = fb.find(&fa.patch(x, y, 9)?, (u * f).round() as i32, (v * f).round() as i32, 9, 6).filter(|m| m.2 > 0.8)?;
        Some([x as f64, y as f64, m.0, m.1])
    }).collect();
    let (h, _) = agreed(&pairs, fa.w.max(fa.h) as f64, 1.6)?;
    // To the full size; the middles of pixels lie half a pixel in.
    let z = size / fa.w.max(fa.h) as f64;
    let ends: Vec<[f64; 4]> = [(0.1, 0.1), (0.9, 0.1), (0.1, 0.9), (0.9, 0.9)].iter().map(|(x, y)| {
        let (x, y) = (x * a.w as f64, y * a.h as f64);
        let (u, v) = go(&h, (x + 0.5) / z - 0.5, (y + 0.5) / z - 0.5);
        [x, y, (u + 0.5) * z - 0.5, (v + 0.5) * z - 0.5]
    }).collect();
    fit(&ends, size)
}
/// Between pixels, along a curve through four of them each way. `None` outside.
fn read(i: &Image, x: f64, y: f64) -> Option<[f32; 3]> {
    if !(x >= 0.0 && y >= 0.0 && x <= i.w as f64 - 1.0 && y <= i.h as f64 - 1.0) {
        return None;
    }
    let (ix, iy) = (x as i64, y as i64);
    let w = |t: f32| [t * (-0.5 + t * (1.0 - 0.5 * t)), 1.0 + t * t * (-2.5 + 1.5 * t), t * (0.5 + t * (2.0 - 1.5 * t)), t * t * (-0.5 + 0.5 * t)];
    let (wx, wy) = (w((x - ix as f64) as f32), w((y - iy as f64) as f32));
    let mut o = [0.0f32; 3];
    for (j, b) in wy.iter().enumerate() {
        let row = (iy + j as i64 - 1).clamp(0, i.h as i64 - 1) as usize * i.w as usize;
        for (k, a) in wx.iter().enumerate() {
            let p = &i.px[(row + (ix + k as i64 - 1).clamp(0, i.w as i64 - 1) as usize) * 4..];
            (0..3).for_each(|c| o[c] += p[c] as f32 * a * b);
        }
    }
    Some(o)
}
/// Grows what is set by `r` to every side; with `on` false, shrinks it.
fn grow(m: &[bool], w: usize, h: usize, r: usize, on: bool) -> Vec<bool> {
    let pass = |m: &[bool], sx: usize, sy: usize| -> Vec<bool> {
        (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w);
            let hit = |x: usize, y: usize| m[y * w + x] == on;
            let any = (0..=r).any(|d| (x >= d * sx && y >= d * sy && hit(x - d * sx, y - d * sy)) || (x + d * sx < w && y + d * sy < h && hit(x + d * sx, y + d * sy)));
            any == on
        }).collect()
    };
    pass(&pass(m, 1, 0), 0, 1)
}
fn blur(v: &[f32], w: usize, h: usize, r: i32) -> Vec<f32> {
    let pass = |v: &[f32], dx: i32, dy: i32| -> Vec<f32> {
        (0..w * h).into_par_iter().map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            (-r..=r).map(|d| v[(y + d * dy).clamp(0, h as i32 - 1) as usize * w + (x + d * dx).clamp(0, w as i32 - 1) as usize]).sum::<f32>() / (2 * r + 1) as f32
        }).collect()
    };
    pass(&pass(v, 1, 0), 0, 1)
}
/// The first picture with whoever is only in the second. `None` when the two do not show the same
/// place, or nobody new.
pub fn join(a: &Image, b: &Image) -> Option<Image> {
    if a.w < 256 || a.h < 256 {
        return None;
    }
    let b = if (a.w, a.h) == (b.w, b.h) { std::borrow::Cow::Borrowed(b) } else { std::borrow::Cow::Owned(b.resized(a.w, a.h)) };
    let map = lay(a, &b)?;
    let s = a.fit_within(SMALL);
    let (w, h) = (s.w as usize, s.h as usize);
    let (kx, ky) = (a.w as f64 / w as f64, a.h as f64 / h as f64);
    let sb = b.fit_within(SMALL);
    let over: Vec<Option<[f32; 3]>> = (0..w * h).into_par_iter().map(|i| {
        let (x, y) = go(&map, ((i % w) as f64 + 0.5) * kx - 0.5, ((i / w) as f64 + 0.5) * ky - 0.5);
        read(&sb, (x + 0.5) / kx - 0.5, (y + 0.5) / ky - 0.5)
    }).collect();
    let pa = |i: usize| [s.px[i * 4] as f32, s.px[i * 4 + 1] as f32, s.px[i * 4 + 2] as f32];
    // The two may be lit a little differently: by the middle of all ratios.
    let gain: [f32; 3] = std::array::from_fn(|c| {
        let mut v: Vec<f32> = (0..w * h).filter_map(|i| { let (p, q) = (pa(i)[c], over[i]?[c]); (p > 16.0 && p < 240.0 && q > 16.0 && q < 240.0).then_some(p / q) }).collect();
        if v.len() < 100 {
            return 1.0;
        }
        let m = v.len() / 2;
        *v.select_nth_unstable_by(m, f32::total_cmp).1
    });
    let pb: Vec<Option<[f32; 3]>> = over.iter().map(|p| p.map(|p| std::array::from_fn(|c| (p[c] * gain[c]).min(255.0)))).collect();
    // Different, however one shifts it by a pixel or two.
    let differ: Vec<f32> = (0..w * h).into_par_iter().map(|i| {
        let (x, y) = ((i % w) as i32, (i / w) as i32);
        let p = pa(i);
        let mut least = f32::MAX;
        for j in -2..=2 {
            for k in -2..=2 {
                let (x, y) = (x + k, y + j);
                if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 {
                    continue;
                }
                let Some(q) = pb[y as usize * w + x as usize] else { return 0.0 };
                least = least.min((0..3).map(|c| (p[c] - q[c]).abs()).fold(0.0, f32::max));
            }
        }
        least
    }).collect();
    let differ = blur(&differ, w, h, 1);
    let raw: Vec<bool> = differ.iter().map(|d| *d > 13.0).collect();
    let mask = grow(&grow(&raw, w, h, 4, true), w, h, 4, false);
    let mut seen = vec![false; w * h];
    let mut take = vec![false; w * h];
    let mut new = false;
    for i in 0..w * h {
        if !mask[i] || seen[i] {
            continue;
        }
        let mut blob = vec![i];
        seen[i] = true;
        let mut k = 0;
        while k < blob.len() {
            let (x, y) = (blob[k] % w, blob[k] / w);
            for (ok, j) in [(x > 0, blob[k].wrapping_sub(1)), (x + 1 < w, blob[k] + 1), (y > 0, blob[k].wrapping_sub(w)), (y + 1 < h, blob[k] + w)] {
                if ok && mask[j] && !seen[j] {
                    seen[j] = true;
                    blob.push(j);
                }
            }
            k += 1;
        }
        if blob.len() < w * h / 500 {
            continue;
        }
        // Along the outline, somebody stands out of the background; where nobody is, it goes on.
        let votes: Vec<(usize, f32)> = blob.iter().filter_map(|i| {
            let (x, y) = ((i % w) as i32, (i / w) as i32);
            let at = |x: i32, y: i32| (x >= 0 && y >= 0 && x < w as i32 && y < h as i32).then(|| y as usize * w + x as usize);
            let out = [(1, 0), (-1, 0), (0, 1), (0, -1)].into_iter().find(|(p, q)| at(x + p, y + q).is_some_and(|j| !mask[j]))?;
            let (o, n) = (at(x + out.0 * 3, y + out.1 * 3)?, at(x - out.0 * 3, y - out.1 * 3)?);
            let step = |p: [f32; 3], q: [f32; 3]| (0..3).map(|c| (p[c] - q[c]).abs()).fold(0.0, f32::max);
            Some((*i, step(pb[o]?, pb[n]?) - step(pa(o), pa(n))))
        }).collect();
        let sum: f32 = votes.iter().map(|v| v.1).sum();
        let all: f32 = votes.iter().map(|v| v.1.abs()).sum::<f32>().max(1e-3);
        for i in &blob {
            // Two people who touch: each spot goes with the outline nearest to it.
            let own = if (sum / all).abs() > 0.35 {
                sum
            } else {
                let (x, y) = ((i % w) as f32, (i / w) as f32);
                votes.iter().map(|(j, v)| v / (30.0 + (x - (j % w) as f32).powi(2) + (y - (j / w) as f32).powi(2)).powi(2)).sum()
            };
            take[*i] = own > 0.0;
            new |= own > 0.0;
        }
    }
    if !new {
        return None;
    }
    let soft = blur(&grow(&take, w, h, 6, true).iter().map(|t| *t as u8 as f32).collect::<Vec<_>>(), w, h, 3);
    let mut out = Image { w: a.w, h: a.h, px: a.px.clone() };
    out.px.par_chunks_exact_mut(a.w as usize * 4).enumerate().for_each(|(y, line)| {
        let fy = ((y as f64 + 0.5) / ky - 0.5).clamp(0.0, h as f64 - 1.0);
        let (j, q) = ((fy as usize).min(h - 2), 0.0f32);
        let q = q + (fy - j as f64) as f32;
        for (x, o) in line.chunks_exact_mut(4).enumerate() {
            let fx = ((x as f64 + 0.5) / kx - 0.5).clamp(0.0, w as f64 - 1.0);
            let i = (fx as usize).min(w - 2);
            let p = (fx - i as f64) as f32;
            let m = |i: usize, j: usize| soft[j * w + i];
            let t = (m(i, j) * (1.0 - p) + m(i + 1, j) * p) * (1.0 - q) + (m(i, j + 1) * (1.0 - p) + m(i + 1, j + 1) * p) * q;
            if t <= 0.003 {
                continue;
            }
            let (u, v) = go(&map, x as f64, y as f64);
            if let Some(n) = read(&b, u, v) {
                (0..3).for_each(|c| o[c] = (o[c] as f32 * (1.0 - t) + (n[c] * gain[c]).clamp(0.0, 255.0) * t + 0.5) as u8);
            }
        }
    });
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    const W: u32 = 1200;
    const HH: u32 = 900;
    /// A wall with a pattern that repeats nowhere, seen a little from the side, with people.
    fn scene(h: Option<&H>, light: f32, people: &[(f64, [f32; 3])]) -> Image {
        let noise = |x: f64, y: f64, s: f64| {
            let r = |i: i64, j: i64| { let n = (i.wrapping_mul(374_761_393) ^ j.wrapping_mul(668_265_263)).wrapping_mul(1_274_126_177); ((n >> 16) & 255) as f64 / 255.0 };
            let (x, y) = (x / s, y / s);
            let (i, j) = (x.floor(), y.floor());
            let f = |t: f64| t * t * (3.0 - 2.0 * t);
            let (p, q, i, j) = (f(x - i), f(y - j), i as i64, j as i64);
            (r(i, j) * (1.0 - p) + r(i + 1, j) * p) * (1.0 - q) + (r(i, j + 1) * (1.0 - p) + r(i + 1, j + 1) * p) * q
        };
        let mut px = Vec::new();
        for y in 0..HH {
            for x in 0..W {
                let (u, v) = h.map_or((x as f64, y as f64), |h| go(h, x as f64, y as f64));
                let n = (noise(u, v, 90.0) * 0.5 + noise(u + 9e3, v, 22.0) * 0.35 + noise(u, v + 7e3, 7.0) * 0.15) as f32;
                let mut c = [60.0 + 130.0 * n, 70.0 + 110.0 * n, 80.0 + 90.0 * n];
                for (at, col) in people {
                    let body = ((u - at) / 80.0).powi(2) + ((v - 620.0) / 260.0).powi(2) < 1.0 || (u - at).hypot(v - 310.0) < 62.0;
                    if body {
                        c = col.map(|k| k * (0.8 + 0.2 * n));
                    }
                }
                px.extend(c.map(|v| (v * light).clamp(0.0, 255.0) as u8));
                px.push(255);
            }
        }
        Image { w: W, h: HH, px }
    }
    #[test]
    fn a_map_is_found_again_from_its_pairs() {
        let h: H = [1.03, 0.04, -20.0, -0.03, 0.98, 14.0, 2e-5, -1e-5, 1.0];
        let pairs: Vec<[f64; 4]> = (0..20).map(|i| { let (x, y) = ((i * 37 % 400) as f64, (i * 91 % 300) as f64); let (u, v) = go(&h, x, y); [x, y, u, v] }).collect();
        let f = fit(&pairs, 400.0).unwrap();
        let ((a, b), (c, d)) = (go(&f, 250.0, 120.0), go(&h, 250.0, 120.0));
        assert!((a - c).hypot(b - d) < 1e-6);
    }
    #[test]
    fn the_one_who_took_it_is_put_in() {
        let (red, blue) = ([210.0, 40.0, 40.0], [40.0, 60.0, 220.0]);
        // The other one holds the phone a little differently, and it meters differently.
        let h: H = [1.02, 0.03, -30.0, -0.025, 1.015, 22.0, 1.5e-5, -1e-5, 1.0];
        let a = scene(None, 1.0, &[(330.0, red)]);
        let b = scene(Some(&h), 0.9, &[(820.0, blue)]);
        let both = join(&a, &b).expect("fits");
        let want = scene(None, 1.0, &[(330.0, red), (820.0, blue)]);
        let off: Vec<u32> = both.px.chunks_exact(4).zip(want.px.chunks_exact(4)).map(|(p, q)| (0..3).map(|c| p[c].abs_diff(q[c]) as u32).max().unwrap()).collect();
        let mean = off.iter().sum::<u32>() as f32 / off.len() as f32;
        let bad = off.iter().filter(|o| **o > 40).count() as f32 / off.len() as f32;
        assert!(mean < 3.0 && bad < 0.004, "mean {mean}, bad {bad}");
        // Side by side, touching.
        let b = scene(Some(&h), 1.0, &[(470.0, blue)]);
        let both = join(&a, &b).expect("fits");
        let at = |x: usize, y: usize| { let p = &both.px[(y * W as usize + x) * 4..]; [p[0], p[1], p[2]] };
        assert!(at(290, 620)[0] > 140 && at(520, 620)[2] > 140, "{:?} {:?}", at(290, 620), at(520, 620));
    }
    #[test]
    fn nobody_new_or_another_place_is_said() {
        let a = scene(None, 1.0, &[(330.0, [210.0, 40.0, 40.0])]);
        assert!(join(&a, &scene(None, 1.0, &[])).is_none());
        let far: H = [1.0, 0.0, 9000.0, 0.0, 1.0, 5000.0, 0.0, 0.0, 1.0];
        assert!(join(&a, &scene(Some(&far), 1.0, &[])).is_none());
    }
}
