//! Pictures of every photosite: whether what came is one at all, and how raw ones become usual.
//!
//! Drivers fill the buffer of a size they only half support with whatever they have: one copies its
//! little preview to the front of it and leaves the rest empty, which then looks plain green.
use crate::dng::Raw;
use crate::still::Loose;
use lumina::gfx::Image;
use rayon::prelude::*;

/// What a buffer holds.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Came {
    Whole,
    /// So much of it, 0..1, was never written.
    Hollow(f32),
    /// The numbers stand in another order than they should; how much so.
    Torn(f32),
}
impl Came {
    pub fn good(self) -> bool {
        self == Came::Whole
    }
}
/// Looks at some rows and columns. `at`: how bright a place is; None where nothing was written.
/// `step`: how far the next place of the same colour is.
fn look(w: usize, h: usize, step: usize, at: impl Fn(usize, usize) -> Option<i32>) -> Came {
    const ROWS: usize = 192;
    const COLS: usize = 256;
    if w <= step * 2 || h <= step * 2 {
        return Came::Hollow(1.0);
    }
    // Odd steps, so that no pattern in the picture beats with them.
    let (xs, ys): (Vec<_>, Vec<_>) = ((0..COLS).map(|i| ((2 * i + 1) * w / (2 * COLS) + i * 7 % step.max(2)).min(w - 1 - step)).collect(), (0..ROWS).map(|i| ((2 * i + 1) * h / (2 * ROWS) + i * 5 % step.max(2)).min(h - 1 - step)).collect());
    let mut wide = vec![false; ROWS];
    let mut high = vec![false; COLS];
    let (mut across, mut down) = (0i64, 0i64);
    for (j, y) in ys.iter().enumerate() {
        for (i, x) in xs.iter().enumerate() {
            let Some(v) = at(*x, *y) else { continue };
            (wide[j], high[i]) = (true, true);
            across += (v - at(*x + step, *y).unwrap_or(0)).abs() as i64;
            down += (v - at(*x, *y + step).unwrap_or(0)).abs() as i64;
        }
    }
    let empty = |v: &[bool]| v.iter().filter(|v| !**v).count() as f32 / v.len() as f32;
    let hollow = empty(&wide).max(empty(&high));
    if hollow > 0.02 {
        return Came::Hollow(hollow);
    }
    // Next to each other is always much alike, whichever way one goes.
    let torn = (across.max(down) + 4096) as f32 / (across.min(down) + 4096) as f32;
    if torn > 8.0 { Came::Torn(torn) } else { Came::Whole }
}
/// How much the smallest details differ from those twice as large, for the log: about 0.3 or less where
/// a picture of a quarter of the size was made larger, or where everything is blurred; 1 in pure noise.
pub fn fine(l: &Loose) -> f32 {
    let bend = |by: usize| -> u64 {
        (0..64).map(|i| (2 * i + 1) * l.h / 128).map(|y| {
            let row = l.y.get(y * l.y_row..).unwrap_or_default();
            let row = &row[..row.len().min(l.w)];
            (by..row.len().saturating_sub(by)).step_by(7).map(|x| (row[x - by] as i32 + row[x + by] as i32 - 2 * row[x] as i32).unsigned_abs() as u64).sum::<u64>()
        }).sum()
    };
    bend(1) as f32 / bend(2).max(1) as f32
}
pub fn loose(l: &Loose) -> Came {
    look(l.w, l.h, 1, |x, y| {
        let c = y / 2 * l.c_row + x / 2 * l.c_step;
        let (v, a, b) = (*l.y.get(y * l.y_row + x)?, *l.u.get(c)?, *l.v.get(c)?);
        // Black has its colours in the middle, at 128. All zeros no camera makes.
        (v > 0 || a > 0 || b > 0).then_some(v as i32)
    })
}
/// The sensor's own numbers: even the deepest black is some way above zero.
pub fn raw(px: &[u16], w: usize, h: usize) -> Came {
    if px.len() != w * h {
        return Came::Hollow(1.0);
    }
    // Four further is the same colour whether or not four of a kind stand together.
    look(w, h, 4, |x, y| Some(px[y * w + x] as i32).filter(|v| *v > 0))
}
/// A file that the camera packed itself: there the empty rest became the green that stands for zeros.
pub fn photo(i: &Image) -> Came {
    let w = i.w as usize;
    look(w, i.h as usize, 1, |x, y| {
        let p = &i.px[(y * w + x) * 4..][..3];
        (p[0] > 3 || p[2] > 3 || !(128..=142).contains(&p[1])).then_some(p[1] as i32)
    })
}

/// Whether four photosites of a colour stand together, as the sensor is built, instead of in the
/// usual order.
fn fours(px: &[u16], w: usize, h: usize) -> bool {
    // Neighbours two apart are of one colour in the usual order, and never in fours.
    let (mut one, mut two) = (0u64, 0u64);
    for y in (0..h).step_by((h / 300).max(1) | 1) {
        let row = &px[y * w..][..w];
        for x in (0..w.saturating_sub(4)).step_by(((w / 400).max(1) * 4).max(4)) {
            one += (row[x].abs_diff(row[x + 1]) + row[x + 2].abs_diff(row[x + 3])) as u64;
            two += (row[x].abs_diff(row[x + 2]) + row[x + 1].abs_diff(row[x + 3])) as u64;
        }
    }
    one * 3 < two * 2
}
/// Brings photosites in fours into the usual order: each colour is moved to where it belongs, by
/// what its neighbours say about the edges there. `cfa`: as [`Raw::cfa`], of the usual order.
fn ordered(px: &[u16], w: usize, h: usize, cfa: &[usize; 4]) -> Vec<u16> {
    const ROWS: usize = 64;
    const PAD: usize = 4;
    let four = |x: usize, y: usize| cfa[(y >> 1 & 1) * 2 + (x >> 1 & 1)];
    let usual = |x: usize, y: usize| cfa[(y & 1) * 2 + (x & 1)];
    // For every place of a square of sixteen: where the wanted colour is around it, and how near.
    let near: Vec<Vec<(isize, isize, f32)>> = (0..16).map(|i| {
        let (x, y) = (i % 4, i / 4);
        let want = usual(x, y);
        let mut v = vec![];
        for dy in -3isize..=3 {
            for dx in -3isize..=3 {
                if four((x as isize + dx + 4) as usize, (y as isize + dy + 4) as usize) == want && dx * dx + dy * dy <= 10 {
                    v.push((dx, dy, 1.0 / ((dx * dx + dy * dy).max(1) as f32).powi(2)));
                }
            }
        }
        v
    }).collect();
    let mut out = vec![0u16; w * h];
    out.par_chunks_mut(w * ROWS).enumerate().for_each(|(k, out)| {
        let y0 = k * ROWS;
        let rows = out.len() / w;
        let (top, end) = (y0.saturating_sub(PAD), (y0 + rows + PAD).min(h));
        let at = |x: isize, y: isize| -> f32 {
            // Beyond the edge the same colours go on, sixteen by sixteen.
            let inside = |v: isize, n: usize| if v < 0 { v + 4 } else if v >= n as isize { v - 4 } else { v }.clamp(0, n as isize - 1) as usize;
            px[inside(y, h) * w + inside(x, w)] as f32
        };
        // Green everywhere, along the edges instead of across them.
        let mut green = vec![0.0f32; (end - top) * w];
        for y in top..end {
            for x in 0..w {
                let (i, j) = (x as isize, y as isize);
                green[(y - top) * w + x] = if four(x, y) == 1 { px[y * w + x] as f32 } else {
                    let (a, b) = ((x & 1) as isize, (y & 1) as isize);
                    let (l, r, u, d) = (at(i - a - 1, j), at(i + 2 - a, j), at(i, j - b - 1), at(i, j + 2 - b));
                    // How much the nearer one counts.
                    let mix = |p: f32, q: f32, far: isize| if far == 0 { (p * 2.0 + q) / 3.0 } else { (p + q * 2.0) / 3.0 };
                    let own = at(i, j);
                    let side = (own - at(i - 4, j)).abs() + (own - at(i + 4, j)).abs();
                    let over = (own - at(i, j - 4)).abs() + (own - at(i, j + 4)).abs();
                    let wh = 1.0 / (1.0 + ((l - r).abs() * 2.0 + side).powi(2));
                    let wv = 1.0 / (1.0 + ((u - d).abs() * 2.0 + over).powi(2));
                    (mix(l, r, a) * wh + mix(u, d, b) * wv) / (wh + wv)
                };
            }
        }
        for (n, o) in out.iter_mut().enumerate() {
            let (x, y) = (n % w, n / w + y0);
            let (want, has) = (usual(x, y), four(x, y));
            *o = if want == has {
                px[y * w + x]
            } else {
                let g = green[(y - top) * w + x];
                if want == 1 {
                    g.round() as u16
                } else {
                    // Colours change slower than brightness does.
                    let (mut sum, mut all) = (0.0, 0.0);
                    for &(dx, dy, k) in &near[(y & 3) * 4 + (x & 3)] {
                        let (p, q) = (x as isize + dx, y as isize + dy);
                        if p < 0 || q < top as isize || p >= w as isize || q >= end as isize {
                            continue;
                        }
                        let n = green[(q as usize - top) * w + p as usize];
                        let k = k / (1.0 + (n - g).abs() * 0.1);
                        (sum, all) = (sum + (px[q as usize * w + p as usize] as f32 - n) * k, all + k);
                    }
                    (g + if all > 0.0 { sum / all } else { 0.0 }).clamp(0.0, 65_535.0).round() as u16
                }
            };
        }
    });
    out
}
/// Makes a raw picture of every photosite what the rest of the app expects: colours in the usual
/// order, and black and white as its numbers really are. The camera tells those for the small ones.
pub fn tidy(px: &mut Vec<u16>, r: &mut Raw) {
    let (w, h) = (r.w, r.h);
    if px.len() != w * h || w < 16 || h < 16 {
        return;
    }
    let mut some: Vec<u16> = px.iter().step_by((px.len() / 200_000).max(1) | 1).copied().collect();
    some.sort_unstable();
    let (low, high) = (some[some.len() / 100] as f32, some[some.len() - 1 - some.len() / 2000] as f32);
    let was = r.white;
    let by = |r: &mut Raw, k: f32| {
        r.white = ((r.white as f32 + 1.0) * k) as u32 - 1;
        r.black.iter_mut().for_each(|b| *b *= k);
    };
    while r.white < 65_535 && high > r.white as f32 * 1.02 {
        by(r, 4.0);
    }
    // Nothing is darker than black.
    while r.white > 1023 && low < r.black[0] * 0.8 && high <= r.white as f32 / 4.0 * 1.02 {
        by(r, 0.25);
    }
    let fours = fours(px, w, h);
    if fours {
        *px = ordered(px, w, h, &r.cfa());
    }
    log::info!("every photosite: raw {w}x{h}, values {low}..{high}, black {:?}, white {was} taken as {}, colours in fours: {fours}", r.black, r.white);
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A scene with edges in all directions and some noise; what each colour of the sensor sees.
    fn scene(x: usize, y: usize, c: usize) -> u16 {
        let (u, v) = (x as f32 / 37.0, y as f32 / 29.0);
        let round = ((x as f32 - 300.0).hypot(y as f32 - 200.0) / 40.0) as usize % 2;
        let l = 0.5 + 0.3 * (u.sin() * v.cos()) + 0.15 * round as f32;
        let c = [0.45, 1.0, 0.6][c] * if (x / 160 + y / 130) % 2 == 0 { 1.0 } else { [1.3, 0.8, 0.9][c] };
        let grain = ((x * 7919 + y * 104_729) as u32).wrapping_mul(2_654_435_761) >> 30;
        64 + (l * c * 700.0) as u16 + grain as u16
    }
    const CFA: [usize; 4] = [0, 1, 1, 2];
    fn usual(w: usize, h: usize) -> Vec<u16> {
        (0..w * h).map(|i| scene(i % w, i / w, CFA[(i / w & 1) * 2 + (i % w & 1)])).collect()
    }
    fn quad(w: usize, h: usize) -> Vec<u16> {
        (0..w * h).map(|i| scene(i % w, i / w, CFA[(i / w >> 1 & 1) * 2 + (i % w >> 1 & 1)])).collect()
    }
    #[test]
    fn enlarged_pictures_have_no_small_details() {
        let (w, h) = (1024, 768);
        let random = |i: usize| ((i as u32).wrapping_mul(2_654_435_761).rotate_left(13).wrapping_mul(0x85eb_ca6b) >> 25) as i32;
        let (real, c) = ((0..w * h).map(|i| (60 + random(i)) as u8).collect::<Vec<_>>(), vec![128u8; w * h / 2]);
        let big: Vec<u8> = (0..w * h).map(|i| {
            let (x, y) = (i % w, i / w / 2);
            let at = |x: usize| real[y * w + x / 2] as u32;
            (at(x) + at(x + 1)).div_ceil(2) as u8
        }).collect();
        let f = |y: &[u8]| fine(&Loose { w, h, y, y_row: w, u: &c, v: &c, c_row: w, c_step: 2 });
        assert!(f(&real) > 0.8 && f(&big) < 0.4, "{} {}", f(&real), f(&big));
        assert!(f(&[]).is_finite());
    }
    #[test]
    fn a_preview_in_a_large_buffer_is_no_photo() {
        // Just what a phone did: 1440x1080 copied to the front of 8192x6144, the rest left alone.
        let (w, h) = (2048, 1536);
        let (sw, sh) = (360, 270);
        let light = |x: usize, y: usize| (scene(x, y, 1) >> 2) as u8;
        let (mut y, mut uv) = (vec![0u8; w * h], vec![0u8; w * h / 2]);
        for i in 0..sw * sh {
            y[i] = light(i % sw, i / sw);
        }
        uv[..sw * sh / 2].fill(128);
        let l = |y, uv: &[u8]| { let (a, b) = (uv.to_vec(), uv[1..].to_vec()); move |f: &dyn Fn(&Loose)| f(&Loose { w, h, y, y_row: w, u: &a, v: &b, c_row: w, c_step: 2 }) };
        l(&y, &uv)(&|l| assert!(matches!(loose(l), Came::Hollow(p) if p > 0.9), "{:?}", loose(l)));
        // A real one, and one of a dark room.
        let all: Vec<u8> = (0..w * h).map(|i| light(i % w, i / w)).collect();
        let grey = vec![128u8; w * h / 2];
        l(&all, &grey)(&|l| assert_eq!(loose(l), Came::Whole));
        l(&vec![0; w * h], &grey)(&|l| assert_eq!(loose(l), Came::Whole));
        // The same as a file: it turns green.
        let green = Image { w: w as u32, h: h as u32, px: (0..w * h).flat_map(|i| if i < 40_000 { [light(i, 0); 4] } else { [0, 135, 0, 255] }).collect() };
        assert!(matches!(photo(&green), Came::Hollow(p) if p > 0.9));
        let real = Image { w: w as u32, h: h as u32, px: all.iter().flat_map(|v| [*v, *v, *v, 255]).collect() };
        assert_eq!(photo(&real), Came::Whole);
        // A lawn is green too, but not so.
        let lawn = Image { w: 512, h: 512, px: [60, 135, 40, 255].repeat(512 * 512) };
        assert_eq!(photo(&lawn), Came::Whole);
    }
    #[test]
    fn raw_ones_have_to_be_whole_as_well() {
        let (w, h) = (1024, 768);
        let (a, b) = (usual(w, h), quad(w, h));
        assert!(raw(&a, w, h).good() && raw(&b, w, h).good(), "{:?} {:?}", raw(&a, w, h), raw(&b, w, h));
        assert!(raw(&vec![64; w * h], w, h).good());
        // A quarter of the size in the middle of nothing, at the front, or only some columns.
        let part = |f: &dyn Fn(usize, usize) -> bool| -> Vec<u16> { a.iter().enumerate().map(|(i, v)| if f(i % w, i / w) { *v } else { 0 }).collect() };
        assert!(matches!(raw(&part(&|_, y| y < h / 4), w, h), Came::Hollow(p) if (p - 0.75).abs() < 0.02));
        assert!(!raw(&part(&|x, _| x < w / 2), w, h).good() && !raw(&[], w, h).good());
        // Packed tighter than it should be: the numbers of each row stand in another order.
        let torn: Vec<u16> = (0..w * h).map(|i| 64 + ((i % w * 7919) % 900) as u16 + (i / w / 64) as u16).collect();
        assert!(matches!(raw(&torn, w, h), Came::Torn(_)));
    }
    #[test]
    fn fours_come_into_the_usual_order() {
        let (w, h) = (640, 480);
        let (want, have) = (usual(w, h), quad(w, h));
        assert!(!fours(&want, w, h) && fours(&have, w, h));
        let mut px = have.clone();
        let mut r = Raw { w, h, black: [64.0; 4], white: 1023, ..Default::default() };
        tidy(&mut px, &mut r);
        let off = |a: &[u16]| (a.iter().zip(&want).map(|(a, b)| (*a as f64 - *b as f64).powi(2)).sum::<f64>() / a.len() as f64).sqrt();
        println!("off by {:.1} before, {:.1} after", off(&have), off(&px));
        assert!(off(&px) < 14.0 && off(&px) * 8.0 < off(&have) && !fours(&px, w, h));
        assert_eq!((r.white, r.black), (1023, [64.0; 4]));
    }
    #[test]
    fn black_and_white_are_what_the_numbers_say() {
        let (w, h) = (640, 480);
        let about = |black: f32, white| Raw { w, h, black: [black; 4], white, ..Default::default() };
        // Told for ten bits, but there are twelve; and the other way round.
        let (mut r, mut px) = (about(64.0, 1023), usual(w, h).iter().map(|v| v * 4).collect::<Vec<_>>());
        tidy(&mut px, &mut r);
        assert_eq!((r.white, r.black[0]), (4095, 256.0));
        let (mut r, mut px) = (about(1024.0, 16_383), usual(w, h));
        tidy(&mut px, &mut r);
        assert_eq!((r.white, r.black[0]), (1023, 64.0));
        // A dark picture changes nothing.
        let (mut r, mut px) = (about(1024.0, 16_383), vec![1030; w * h]);
        tidy(&mut px, &mut r);
        assert_eq!((r.white, r.black[0]), (16_383, 1024.0));
    }
}
