//! How close everything in a photo is, from a single picture, and moving the camera with it.
use super::net::{input, model};
use super::{MEAN, STD};
use crate::edit::fill;
use crate::gfx::{Image, box_blur, luma8};
use anyhow::Result;

model!(net, "depth.onnx");
const N: usize = 518;
/// Long side of the finished map.
const FINE: u32 = 1024;

#[derive(Clone)]
pub struct Near {
    pub w: u32,
    pub h: u32,
    /// 0 far .. 1 close.
    pub v: Vec<f32>,
    /// The subject: this stays in place when the camera moves, and in focus.
    pub pivot: f32,
}
impl Near {
    /// Value at a point given in fractions of the picture.
    pub fn at(&self, x: f32, y: f32) -> f32 {
        let (u, v) = ((x * self.w as f32 - 0.5).clamp(0.0, self.w as f32 - 1.0), (y * self.h as f32 - 0.5).clamp(0.0, self.h as f32 - 1.0));
        let (x0, y0) = (u as usize, v as usize);
        let (x1, y1) = ((x0 + 1).min(self.w as usize - 1), (y0 + 1).min(self.h as usize - 1));
        let (fx, fy) = (u.fract(), v.fract());
        let g = |x: usize, y: usize| self.v[y * self.w as usize + x];
        (g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx) * (1.0 - fy) + (g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx) * fy
    }
}

pub fn near(img: &Image) -> Result<Near> {
    let s = img.resized(N as u32, N as u32);
    let out = net()?.run([1, 3, N, N], input(&s, |p, c| (p[c] / 255.0 - MEAN[c]) / STD[c]))?;
    let raw = &out[0].v;
    anyhow::ensure!(raw.len() == N * N, "depth model");
    // The nearest and farthest hundredth may be strays.
    let mut sorted = raw.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let (lo, hi) = (sorted[N * N / 100], sorted[N * N * 99 / 100]);
    let k = 1.0 / (hi - lo).max(1e-3);
    let small = Near { w: N as u32, h: N as u32, v: raw.iter().map(|v| ((v - lo) * k).clamp(0.0, 1.0)).collect(), pivot: 0.0 };
    // Bigger, with its edges pulled onto the edges of the photo (guided filter).
    let g = img.fit_within(FINE);
    let (w, h) = (g.w as usize, g.h as usize);
    let up: Vec<f32> = (0..w * h).map(|i| small.at(((i % w) as f32 + 0.5) / w as f32, ((i / w) as f32 + 0.5) / h as f32)).collect();
    let l: Vec<f32> = g.px.chunks_exact(4).map(luma8).collect();
    let r = (w.max(h) / 200).max(1);
    let mean = |v: &[f32]| box_blur(v, w, h, r);
    let (ml, mu) = (mean(&l), mean(&up));
    let ll = mean(&l.iter().map(|v| v * v).collect::<Vec<_>>());
    let lu = mean(&l.iter().zip(&up).map(|(a, b)| a * b).collect::<Vec<_>>());
    let a: Vec<f32> = (0..w * h).map(|i| (lu[i] - ml[i] * mu[i]) / (ll[i] - ml[i] * ml[i] + 0.002)).collect();
    let b: Vec<f32> = (0..w * h).map(|i| mu[i] - a[i] * ml[i]).collect();
    let (a, b) = (mean(&a), mean(&b));
    let v: Vec<f32> = (0..w * h).map(|i| {
        // Never beyond what is close by in the map itself.
        let q = a[i] * l[i] + b[i];
        q.clamp(up[i].min(mu[i]) - 0.08, up[i].max(mu[i]) + 0.08).clamp(0.0, 1.0)
    }).collect();
    let mut n = Near { w: w as u32, h: h as u32, v, pivot: 0.0 };
    // The subject is most likely what is close in the middle.
    let mut mid: Vec<f32> = (0..40 * 40).map(|i| n.at(0.3 + 0.4 * (i % 40) as f32 / 39.0, 0.3 + 0.4 * (i / 40) as f32 / 39.0)).collect();
    mid.sort_unstable_by(f32::total_cmp);
    n.pivot = mid[mid.len() * 7 / 10];
    Ok(n)
}

/// The photo as a camera shifted by `cam` (x, y, towards the scene) would have taken it.
/// What the first camera could not see is painted new.
pub fn reframe(img: &Image, cam: [f32; 3]) -> Result<Image> {
    if cam == [0.0; 3] {
        return Ok(img.clone());
    }
    let n = near(img)?;
    let (mut out, mask) = shift(img, &n, cam);
    fill::fill(&mut out, &mask);
    Ok(out)
}

fn shift(img: &Image, n: &Near, cam: [f32; 3]) -> (Image, Vec<u8>) {
    let (w, h) = (n.w as usize, n.h as usize);
    // Where a point of the photo ends up, in map pixels.
    let to = |x: f32, y: f32, d: f32| {
        let e = d - n.pivot;
        let z = 1.0 + cam[2] * e;
        ((0.5 + (x / w as f32 - 0.5) * z + cam[0] * e) * w as f32, (0.5 + (y / h as f32 - 0.5) * z + cam[1] * e) * h as f32)
    };
    // Depth steps: the ground right behind an edge shows a mix of both, so it is dropped as well.
    let far_side = 3usize;
    let step = 1.6 / (w.max(h) as f32 * (cam[0].abs().max(cam[1].abs()) + cam[2].abs() * 0.5)).max(1e-3);
    let step = step.clamp(0.02, 0.5);
    let mut gone = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            for (dx, dy) in [(2usize, 0usize), (0, 2)] {
                if x + dx < w && y + dy < h {
                    let j = i + dx + dy * w;
                    if (n.v[i] - n.v[j]).abs() > step * 2.0 {
                        let low = n.v[i].min(n.v[j]) + step;
                        for v in y.saturating_sub(far_side)..(y + dy + far_side + 1).min(h) {
                            for u in x.saturating_sub(far_side)..(x + dx + far_side + 1).min(w) {
                                if n.v[v * w + u] < low {
                                    gone[v * w + u] = true;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    // Rasterise the photo as a rubber sheet, torn at the depth steps; the nearest layer wins.
    let mut seen = vec![-1.0f32; w * h];
    let mut from = vec![[f32::NAN; 2]; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)].map(|(a, b)| (a, b, b.min(h - 1) * w + a.min(w - 1)));
            if c.iter().any(|c| gone[c.2]) {
                continue;
            }
            let d = c.map(|c| n.v[c.2]);
            if d.iter().cloned().fold(f32::MIN, f32::max) - d.iter().cloned().fold(f32::MAX, f32::min) > step {
                continue;
            }
            // Corners sit on pixel edges so the sheet reaches the rim of the photo.
            let p: [(f32, f32); 4] = std::array::from_fn(|i| to(c[i].0 as f32, c[i].1 as f32, d[i]));
            for t in [[0, 1, 2], [1, 3, 2]] {
                let [a, b, q] = t.map(|i| p[i]);
                let area = (b.0 - a.0) * (q.1 - a.1) - (b.1 - a.1) * (q.0 - a.0);
                if area <= 1e-6 {
                    continue; // turned away
                }
                let (x0, x1) = (a.0.min(b.0).min(q.0), a.0.max(b.0).max(q.0));
                let (y0, y1) = (a.1.min(b.1).min(q.1), a.1.max(b.1).max(q.1));
                for v in (y0 - 0.5).ceil().max(0.0) as i32..=((y1 - 0.5).floor() as i32).min(h as i32 - 1) {
                    for u in (x0 - 0.5).ceil().max(0.0) as i32..=((x1 - 0.5).floor() as i32).min(w as i32 - 1) {
                        let (px, py) = (u as f32 + 0.5, v as f32 + 0.5);
                        let kb = ((px - a.0) * (q.1 - a.1) - (py - a.1) * (q.0 - a.0)) / area;
                        let kq = ((b.0 - a.0) * (py - a.1) - (b.1 - a.1) * (px - a.0)) / area;
                        let ka = 1.0 - kb - kq;
                        if ka < -1e-3 || kb < -1e-3 || kq < -1e-3 {
                            continue;
                        }
                        let z = ka * d[t[0]] + kb * d[t[1]] + kq * d[t[2]];
                        let i = v as usize * w + u as usize;
                        if z > seen[i] {
                            seen[i] = z;
                            let g = |f: fn(&(usize, usize, usize)) -> usize| ka * f(&c[t[0]]) as f32 + kb * f(&c[t[1]]) as f32 + kq * f(&c[t[2]]) as f32;
                            from[i] = [g(|c| c.0) / w as f32, g(|c| c.1) / h as f32];
                        }
                    }
                }
            }
        }
    }
    // Back at full size: every pixel reads the original once, which keeps it sharp.
    let (fw, fh) = (img.w as usize, img.h as usize);
    let mut out = Image { w: img.w, h: img.h, px: vec![255; fw * fh * 4] };
    let mut mask = vec![0u8; fw * fh];
    let read = |x: f32, y: f32, c: usize| {
        let (u, v) = ((x * fw as f32 - 0.5).clamp(0.0, fw as f32 - 1.0), (y * fh as f32 - 0.5).clamp(0.0, fh as f32 - 1.0));
        let (x0, y0) = (u as usize, v as usize);
        let (x1, y1) = ((x0 + 1).min(fw - 1), (y0 + 1).min(fh - 1));
        let g = |x: usize, y: usize| img.px[(y * fw + x) * 4 + c] as f32;
        let (fx, fy) = (u - x0 as f32, v - y0 as f32);
        (g(x0, y0) * (1.0 - fx) + g(x1, y0) * fx) * (1.0 - fy) + (g(x0, y1) * (1.0 - fx) + g(x1, y1) * fx) * fy
    };
    for y in 0..fh {
        let gy = ((y as f32 + 0.5) / fh as f32 * h as f32 - 0.5).clamp(0.0, h as f32 - 1.0);
        for x in 0..fw {
            let gx = ((x as f32 + 0.5) / fw as f32 * w as f32 - 0.5).clamp(0.0, w as f32 - 1.0);
            let (x0, y0) = (gx as usize, gy as usize);
            let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
            let (fx, fy) = (gx - x0 as f32, gy - y0 as f32);
            let q = [(x0, y0, (1.0 - fx) * (1.0 - fy)), (x1, y0, fx * (1.0 - fy)), (x0, y1, (1.0 - fx) * fy), (x1, y1, fx * fy)];
            let i = y * fw + x;
            // Neighbours from another layer do not take part.
            let top = q.iter().max_by(|a, b| a.2.total_cmp(&b.2)).unwrap();
            let z = seen[top.1 * w + top.0];
            let (mut s, mut n, mut hole) = ([0.0f32; 2], 0.0, false);
            for (gx, gy, k) in q {
                let j = gy * w + gx;
                if from[j][0].is_nan() {
                    hole = true;
                } else if (seen[j] - z).abs() < step {
                    s = [s[0] + from[j][0] * k, s[1] + from[j][1] * k];
                    n += k;
                }
            }
            if hole || n < 1e-3 {
                mask[i] = 255;
            }
            if n >= 1e-3 {
                for c in 0..3 {
                    out.px[i * 4 + c] = (read(s[0] / n, s[1] / n, c) + 0.5) as u8;
                }
            }
        }
    }
    (out, mask)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A near square on a far wall.
    fn scene() -> (Image, Near) {
        let (w, h) = (200u32, 160u32);
        let inside = |i: u32| (70..130).contains(&(i % w)) && (50..110).contains(&(i / w));
        let img = Image { w, h, px: (0..w * h).flat_map(|i| if inside(i) { [200, 40, 40, 255] } else { [40, 90, (i % w) as u8, 255] }).collect() };
        let v = (0..w * h).map(|i| if inside(i) { 0.9 } else { 0.1 }).collect();
        (img, Near { w, h, v, pivot: 0.1 })
    }
    #[test]
    fn near_things_move_and_uncover_what_is_behind() {
        let (img, n) = scene();
        let (out, mask) = shift(&img, &n, [0.05, 0.0, 0.0]); // 0.05 * 0.8 * 200 = 8 px to the right
        let at = |x: usize, y: usize| (out.px[(y * 200 + x) * 4], mask[y * 200 + x]);
        assert_eq!(at(134, 80), (200, 0));
        assert_eq!(at(100, 80), (200, 0));
        assert_eq!(at(74, 80).1, 255, "uncovered ground is a hole");
        assert_eq!(at(20, 20), (40, 0));
        assert_eq!(at(180, 80), (40, 0));
        let holes = mask.iter().filter(|m| **m > 0).count();
        assert!((400..2000).contains(&holes), "{holes}");
    }
    #[test]
    fn a_flat_scene_moves_as_a_whole() {
        let (img, n) = scene();
        let flat = Near { v: vec![0.4; n.v.len()], ..n };
        // 0.3 off the pivot: 6 px to the right and 2.4 px down. Only the rim it leaves is missing.
        let (out, mask) = shift(&img, &flat, [0.1, 0.05, 0.0]);
        assert_eq!((out.w, out.h), (200, 160));
        let gone = |x: usize, y: usize| mask[y * 200 + x] > 0;
        assert!(gone(3, 80) && gone(100, 0));
        assert!(!gone(9, 80) && !gone(100, 5) && !gone(199, 159));
        assert_eq!(out.px[(80 * 200 + 134) * 4], 200, "the square went along");
        // Moving in by 6% covers the same rim.
        let (_, mask) = shift(&img, &flat, [0.1, 0.05, 0.2]);
        assert!(mask.iter().all(|m| *m == 0));
    }
}
