//! Generative fill: a network that has seen millions of photos paints what was behind a hole.
use super::net::model;
use crate::gfx::Image;
use anyhow::Result;

model!(net, "fill.onnx");
pub const N: usize = 512;

/// A square window of the photo, `N` x `N`, with the hole painted in.
pub struct Window {
    pub x: f32,
    pub y: f32,
    /// Photo pixels per window pixel.
    pub k: f32,
    pub px: Vec<[f32; 3]>,
}

fn mirror(i: i32, n: i32) -> i32 {
    let m = i.rem_euclid(2 * n);
    if m < n { m } else { 2 * n - 1 - m }
}

/// `mask` has the size of the photo; anything above 8 is painted new. `b` is the hole's bounds.
pub fn paint(img: &Image, mask: &[u8], b: [i32; 4]) -> Result<Window> {
    let (w, h) = (img.w as i32, img.h as i32);
    let long = w.max(h) as f32;
    // Enough surroundings to understand the scene, the same at every resolution.
    let hole = (b[2] - b[0] + 1).max(b[3] - b[1] + 1) as f32;
    let side = (hole * 2.4).max(long * 0.25).min(long.max(hole)).max(16.0);
    let place = |lo: i32, hi: i32, n: i32| {
        let p = (lo + hi + 1) as f32 / 2.0 - side / 2.0;
        if side >= n as f32 { (n as f32 - side) / 2.0 } else { p.clamp(0.0, n as f32 - side) }
    };
    let (x0, y0) = (place(b[0], b[2], w), place(b[1], b[3], h));
    let k = side / N as f32;
    // Source columns and rows of each window pixel, averaged; beyond the photo it is mirrored.
    let span = |o: f32, i: usize| {
        let a = (o + i as f32 * k).floor() as i32;
        let z = ((o + (i + 1) as f32 * k).ceil() as i32 - 1).max(a);
        (a, z)
    };
    let mut t = vec![0f32; 4 * N * N];
    let mut keep = vec![[0f32; 3]; N * N];
    for y in 0..N {
        let (r0, r1) = span(y0, y);
        for x in 0..N {
            let (c0, c1) = span(x0, x);
            let (mut sum, mut n, mut gone) = ([0f32; 3], 0f32, false);
            for sy in r0..=r1 {
                let row = mirror(sy, h) * w;
                for sx in c0..=c1 {
                    let i = (row + mirror(sx, w)) as usize;
                    gone |= mask[i] > 8;
                    let p = &img.px[i * 4..];
                    (0..3).for_each(|c| sum[c] += p[c] as f32);
                    n += 255.0;
                }
            }
            let i = y * N + x;
            keep[i] = sum.map(|v| v / n);
            for c in 0..3 {
                t[c * N * N + i] = if gone { 0.0 } else { keep[i][c] };
            }
            t[3 * N * N + i] = gone as u8 as f32;
        }
    }
    let hole: Vec<bool> = t[3 * N * N..].iter().map(|v| *v > 0.5).collect();
    let out = net()?.run([1, 4, N, N], t)?;
    let v = &out[0].v;
    anyhow::ensure!(v.len() == 3 * N * N, "fill model");
    for i in 0..N * N {
        if hole[i] {
            keep[i] = std::array::from_fn(|c| v[c * N * N + i].clamp(0.0, 1.0));
        }
    }
    Ok(Window { x: x0, y: y0, k, px: keep })
}
