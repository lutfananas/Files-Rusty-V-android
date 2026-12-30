//! One-tap enhance: reads the tones of the photo and proposes slider values.
use super::{Adj, Recipe};
use crate::gfx::{Image, luma8};

pub fn enhance(img: &Image) -> [f32; Adj::COUNT] {
    let s = img.fit_within(256);
    let n = (s.w * s.h) as f32;
    let mut hist = [0u32; 256];
    let (mut chroma, mut warm) = (0.0, 0.0);
    let (mut greys, mut hot) = (0.0, 0.0);
    for p in s.px.chunks_exact(4) {
        hist[(luma8(p) * 255.0) as usize] += 1;
        let (r, g, b) = (p[0] as f32, p[1] as f32, p[2] as f32);
        let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
        let sat = if mx > 0.0 { (mx - mn) / mx } else { 0.0 };
        chroma += sat;
        // Vivid colours already near the limit of one channel burn out first.
        if mx > 215.0 && sat > 0.45 {
            hot += 1.0;
        }
        // Colour cast is judged on near-neutral midtones only.
        if sat < 0.25 && mx > 50.0 && mx < 235.0 {
            warm += (r - b) / mx;
            greys += 1.0;
        }
    }
    let pct = |q: f32| {
        let mut left = (n * q) as i64;
        hist.iter().position(|&c| { left -= c as i64; left < 0 }).unwrap_or(255) as f32 / 255.0
    };
    let (p1, p10, p50, p90, p99) = (pct(0.01), pct(0.10), pct(0.50), pct(0.90), pct(0.99));
    let room = 1.0 - (hot / n * 3.0f32).min(0.85);
    let mut a = [0.0; Adj::COUNT];
    let mut set = |k: Adj, v: f32, lo: f32, hi: f32| a[k as usize] = (v.clamp(lo, hi) * 100.0).round() / 100.0;
    // Night scenes should stay night: aim for a midtone between the photo's own and 0.46.
    let target = p50 + (0.46 - p50) * 0.45;
    set(Adj::Exposure, (target / p50.max(0.04)).log2() * 0.55 * room - (p99 - 0.97).max(0.0), -0.35, 0.45);
    set(Adj::Brilliance, (0.12 + (0.30 - p10).max(0.0) * 0.5) * (0.4 + 0.6 * room), 0.04, 0.32);
    set(Adj::Highlights, -(p90 - 0.72).max(0.0) * 1.1, -0.26, 0.0);
    set(Adj::Shadows, (0.20 - p10).max(0.0) * 1.3, 0.0, 0.30);
    set(Adj::BlackPoint, (p1 - 0.015) * 2.2, 0.0, 0.40);
    set(Adj::Contrast, (0.62 - (p90 - p10)) * 0.45, -0.05, 0.25);
    set(Adj::Vibrance, (0.30 - chroma / n * 0.55) * room, 0.0, 0.28);
    if greys > n * 0.05 {
        set(Adj::Warmth, -(warm / greys - 0.03) * 0.9, -0.22, 0.22);
    }
    set(Adj::Definition, 0.10, 0.0, 0.1);
    a
}

/// Scales a full enhancement, the way the Auto dial does.
pub fn apply(r: &mut Recipe, full: &[f32; Adj::COUNT], amount: f32) {
    for (d, v) in r.adj.iter_mut().zip(full) {
        *d = v * amount;
    }
    r.auto = amount;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn flat(f: impl Fn(u32) -> u8) -> Image {
        Image { w: 64, h: 64, px: (0..64 * 64).flat_map(|i| [f(i); 3].into_iter().chain([255])).collect() }
    }
    #[test]
    fn dark_photos_get_brighter_and_bright_ones_do_not() {
        let dark = enhance(&flat(|i| (10 + i % 60) as u8));
        let bright = enhance(&flat(|i| (190 + i % 65) as u8));
        assert!(dark[Adj::Exposure as usize] > 0.1);
        assert!(bright[Adj::Exposure as usize] <= 0.0);
        assert!(bright[Adj::Highlights as usize] < 0.0);
    }
    #[test]
    fn hazy_photo_gets_black_point_and_contrast() {
        let a = enhance(&flat(|i| (100 + i % 50) as u8));
        assert!(a[Adj::BlackPoint as usize] > 0.2 && a[Adj::Contrast as usize] > 0.1);
        assert!(enhance(&flat(|_| 0)).iter().all(|v| v.is_finite()));
    }
}
