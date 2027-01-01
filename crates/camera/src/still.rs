//! What happens to pictures after the shutter: night shots from several exposures, panoramas,
//! crop and style.
use lumina::edit::Recipe;
use lumina::gfx::{Device, Image};
use rayon::prelude::*;

/// Brightness only, in halving sizes; the first is the largest.
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}
impl Gray {
    pub fn of(i: &Image) -> Self {
        let px = i.px.par_chunks_exact(4).map(|p| ((p[0] as u32 * 54 + p[1] as u32 * 183 + p[2] as u32 * 19) >> 8) as u8).collect();
        Gray { w: i.w as usize, h: i.h as usize, px }
    }
    fn half(&self) -> Self {
        let (w, h) = ((self.w / 2).max(1), (self.h / 2).max(1));
        let at = |x: usize, y: usize| self.px[y.min(self.h - 1) * self.w + x.min(self.w - 1)] as u32;
        let px = (0..w * h).into_par_iter().map(|i| { let (x, y) = (i % w * 2, i / w * 2); ((at(x, y) + at(x + 1, y) + at(x, y + 1) + at(x + 1, y + 1) + 2) / 4) as u8 }).collect();
        Gray { w, h, px }
    }
    pub fn pyramid(self, small: usize) -> Vec<Gray> {
        let mut v = vec![self];
        while v.last().is_some_and(|g| g.w.min(g.h) > small * 2) {
            v.push(v.last().unwrap().half());
        }
        v
    }
    /// Mean difference to `o` moved by (dx, dy), inside a rectangle of `self`.
    fn differs(&self, o: &Gray, r: [i32; 4], dx: i32, dy: i32) -> f32 {
        let (x0, x1) = (r[0].max(0).max(-dx), r[2].min(self.w as i32).min(o.w as i32 - dx));
        let (y0, y1) = (r[1].max(0).max(-dy), r[3].min(self.h as i32).min(o.h as i32 - dy));
        if (x1 - x0) * 3 < r[2] - r[0] || (y1 - y0) * 3 < r[3] - r[1] || x1 - x0 < 2 || y1 - y0 < 2 {
            return f32::MAX;
        }
        // Every pixel is not needed on larger areas.
        let step = (((x1 - x0) * (y1 - y0)) / 6000).clamp(1, 7) as usize | 1;
        let (mut sum, mut n) = (0u32, 0u32);
        let mut y = y0;
        while y < y1 {
            let a = &self.px[y as usize * self.w..];
            let b = &o.px[(y + dy) as usize * o.w..];
            for x in (x0..x1).step_by(step) {
                sum += a[x as usize].abs_diff(b[(x + dx) as usize]) as u32;
                n += 1;
            }
            y += 1 + (step as i32 / 3);
        }
        sum as f32 / n.max(1) as f32
    }
}
fn search(a: &Gray, b: &Gray, r: [i32; 4], from: (i32, i32), reach: i32) -> ((i32, i32), f32) {
    let mut best = (from, a.differs(b, r, from.0, from.1));
    for dy in -reach..=reach {
        for dx in -reach..=reach {
            let c = (from.0 + dx, from.1 + dy);
            let d = a.differs(b, r, c.0, c.1);
            if d < best.1 {
                best = (c, d);
            }
        }
    }
    best
}
/// Where the content of `a` lies in `b`: add this to a position in `a`.
pub fn moved(a: &[Gray], b: &[Gray], reach: i32) -> ((i32, i32), f32) {
    let mut at = ((0, 0), 0.0);
    for (i, (p, q)) in a.iter().zip(b).enumerate().rev() {
        let whole = [0, 0, p.w as i32, p.h as i32];
        at = if i + 1 == a.len() { search(p, q, whole, (0, 0), reach) } else { search(p, q, whole, (at.0.0 * 2, at.0.1 * 2), 2) };
    }
    at
}

/// Several exposures of the same scene become one with less noise. What moved stays as it was
/// in the first.
pub fn merge(mut shots: Vec<Image>) -> Option<Image> {
    let first = shots.first()?;
    let (w, h) = (first.w as usize, first.h as usize);
    shots.retain(|s| (s.w as usize, s.h as usize) == (w, h));
    if shots.len() < 2 || w < 64 || h < 64 {
        return Some(shots.swap_remove(0));
    }
    let pyr: Vec<Vec<Gray>> = shots.par_iter().map(|s| Gray::of(s).pyramid(60)).collect();
    const T: usize = 128;
    let (tw, th) = (w.div_ceil(T), h.div_ceil(T));
    // Per picture and tile: how far it moved.
    let moves: Vec<Vec<(i32, i32)>> = pyr[1..]
        .par_iter()
        .map(|p| {
            let all = moved(&pyr[0], p, 10).0;
            (0..tw * th)
                .into_par_iter()
                .map(|i| {
                    let (x, y) = ((i % tw * T) as i32, (i / tw * T) as i32);
                    let l = 1.min(p.len() - 1);
                    let k = 1 << l;
                    let r = [x / k - 16, y / k - 16, (x + T as i32) / k + 16, (y + T as i32) / k + 16];
                    let c = search(&pyr[0][l], &p[l], r, (all.0 / k, all.1 / k), 3).0;
                    search(&pyr[0][0], &p[0], [x, y, x + T as i32, y + T as i32], (c.0 * k, c.1 * k), k - 1).0
                })
                .collect()
        })
        .collect();
    // How noisy the first is: the typical difference between neighbours in calm places.
    let noise = {
        let g = &pyr[0][0];
        let mut d: Vec<u8> = (0..20_000).map(|i| { let p = (i * 7919) % (g.w * g.h - 2); g.px[p].abs_diff(g.px[p + 1]) }).collect();
        d.sort_unstable();
        (d[d.len() / 2] as f32).max(1.5)
    };
    let lin: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0).powi(2)).collect();
    let mut px = vec![255u8; w * h * 4];
    px.par_chunks_exact_mut(w * 4).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let i = y * w + x;
            let base: [f32; 3] = std::array::from_fn(|k| lin[shots[0].px[i * 4 + k] as usize]);
            let (mut sum, mut n) = (base, 1.0f32);
            let near = |g: &Gray, x: i32, y: i32| {
                let mut s = 0i32;
                for (a, b) in [(0, 0), (-2, 0), (2, 0), (0, -2), (0, 2)] {
                    s += g.px[((y + b).clamp(0, h as i32 - 1) as usize) * w + (x + a).clamp(0, w as i32 - 1) as usize] as i32;
                }
                s as f32 / 5.0
            };
            let here = near(&pyr[0][0], x as i32, y as i32);
            // Between tiles the movement is taken from the nearest one with a woven border, which
            // hides the seam.
            let weave = ((x * 5 + y * 3) % 16) as i32 - 8;
            let t = (((y as i32 + weave).clamp(0, h as i32 - 1) as usize) / T) * tw + ((x as i32 + weave).clamp(0, w as i32 - 1) as usize) / T;
            for (s, (p, m)) in shots[1..].iter().zip(pyr[1..].iter().zip(&moves)) {
                let (sx, sy) = (x as i32 + m[t].0, y as i32 + m[t].1);
                if sx < 0 || sy < 0 || sx >= w as i32 || sy >= h as i32 {
                    continue;
                }
                let d = (near(&p[0], sx, sy) - here).abs() / (noise * 1.6);
                let k = 1.0 / (1.0 + d * d * d * d);
                let j = (sy as usize * w + sx as usize) * 4;
                for c in 0..3 {
                    sum[c] += lin[s.px[j + c] as usize] * k;
                }
                n += k;
            }
            for c in 0..3 {
                row[x * 4 + c] = ((sum[c] / n).sqrt() * 255.0 + 0.5) as u8;
            }
        }
    });
    Some(Image { w: w as u32, h: h as u32, px })
}
/// Brightens a dark picture as far as it bears, keeping the lights.
pub fn lift(img: &mut Image, most: f32) {
    let mut hist = [0u32; 256];
    img.px.chunks_exact(4).step_by(37).for_each(|p| hist[p[1] as usize] += 1);
    let n: u32 = hist.iter().sum();
    let at = |q: f32| { let mut s = 0; hist.iter().position(|v| { s += v; s as f32 >= n as f32 * q }).unwrap_or(255) as f32 / 255.0 };
    let mid = at(0.5).max(0.01);
    let g = (0.36 / mid).clamp(1.0, most);
    if g < 1.03 {
        return;
    }
    // Rises by g at the dark end, and ends at white.
    let lut: Vec<u8> = (0..256).map(|v| { let x = v as f32 / 255.0; ((g * x / (1.0 + (g - 1.0) * x)) * 255.0 + 0.5) as u8 }).collect();
    img.px.par_chunks_exact_mut(4).for_each(|p| {
        let l = p[0].max(p[1]).max(p[2]).max(1) as usize;
        let k = lut[l] as f32 / l as f32;
        for c in &mut p[..3] {
            *c = (*c as f32 * k).min(255.0) as u8;
        }
    });
}

/// A panorama growing while the phone is swept from left to right (or back).
#[derive(Default)]
pub struct Pano {
    last: Option<(Vec<Gray>, Image)>,
    /// Columns so far, each as tall as the frames.
    strips: Vec<Image>,
    /// Vertical place of every strip.
    drift: Vec<i32>,
    y: i32,
    pub width: u32,
    /// 1 to the right, -1 to the left, 0 not known yet.
    pub way: i32,
    /// Pixels per frame lately, for the hint to slow down.
    pub speed: f32,
}
impl Pano {
    pub const MOST: u32 = 16_000;
    /// Takes the next upright frame. True when it added something.
    pub fn push(&mut self, f: Image) -> bool {
        if self.width >= Self::MOST {
            return false;
        }
        let small = f.fit_within(320);
        let k = f.w as f32 / small.w as f32;
        let g = Gray::of(&small).pyramid(40);
        let Some((last, img)) = &self.last else {
            self.last = Some((g, f));
            return false;
        };
        if (img.w, img.h) != (f.w, f.h) {
            return false;
        }
        let ((dx, dy), _) = moved(last, &g, 14);
        // Content moves against the camera.
        let (step, up) = ((-dx as f32 * k).round() as i32, (-dy as f32 * k).round() as i32);
        self.speed = self.speed * 0.7 + step.abs() as f32 * 0.3;
        if step.abs() < (f.w as i32 / 40).max(4) {
            return false;
        }
        if self.way == 0 {
            self.way = step.signum();
            // The half the camera came from is taken from the first frame.
            let half = img.w / 2;
            let s = img.crop(if self.way > 0 { 0 } else { half }, 0, half, img.h);
            self.width += s.w;
            self.strips.push(s);
            self.drift.push(0);
        }
        if step.signum() != self.way {
            return false;
        }
        // Finer, at full size, around what the small copies said.
        let (fx, fy) = finer(img, &f, (-step, -up), (k.ceil() as i32).max(1));
        let step = (-fx).unsigned_abs().min(f.w / 2);
        self.y -= fy;
        let mid = f.w / 2;
        let s = f.crop(if self.way > 0 { mid - step } else { mid }, 0, step.max(1), f.h);
        self.width += s.w;
        self.strips.push(s);
        self.drift.push(self.y);
        self.last = Some((g, f));
        true
    }
    pub fn progress(&self) -> f32 {
        self.width as f32 / Self::MOST as f32
    }
    pub fn finish(mut self) -> Option<Image> {
        let (_, l) = self.last.take()?;
        if self.strips.len() < 2 {
            return Some(l);
        }
        let half = l.w / 2;
        self.strips.push(l.crop(if self.way > 0 { half } else { 0 }, 0, l.w - half, l.h));
        self.drift.push(self.y);
        if self.way < 0 {
            self.strips.reverse();
            self.drift.reverse();
        }
        let h = l.h as i32;
        let (top, low) = (*self.drift.iter().max()?, *self.drift.iter().min()?);
        let oh = h - (top - low);
        if oh < h / 4 {
            return None;
        }
        // Light changes on the way; the seams get a short blend.
        let w: u32 = self.strips.iter().map(|s| s.w).sum();
        let mut px = vec![255u8; (w as i32 * oh) as usize * 4];
        let mut x0 = 0usize;
        for (i, (s, d)) in self.strips.iter().zip(&self.drift).enumerate() {
            let from = (top - d) as usize;
            let before = i.checked_sub(1).map(|j| (&self.strips[j], (top - self.drift[j]) as usize));
            for y in 0..oh as usize {
                let a = ((y + from) * s.w as usize) * 4;
                let row = &s.px[a..a + s.w as usize * 4];
                let at = (y * w as usize + x0) * 4;
                px[at..at + row.len()].copy_from_slice(row);
                if let Some((b, bf)) = before {
                    let e = ((y + bf) * b.w as usize + b.w as usize - 1) * 4;
                    let n = (s.w as usize).min(12);
                    for x in 0..n {
                        let t = 0.5 * (1.0 - x as f32 / n as f32);
                        for c in 0..3 {
                            // Shifts this strip's edge halfway to the other's.
                            let diff = b.px[e + c] as f32 - row[c] as f32;
                            if diff.abs() < 40.0 {
                                let v = &mut px[at + x * 4 + c];
                                *v = (*v as f32 + diff * t).clamp(0.0, 255.0) as u8;
                            }
                        }
                    }
                }
            }
            x0 += s.w as usize;
        }
        Some(Image { w, h: oh as u32, px })
    }
}
fn finer(a: &Image, b: &Image, near: (i32, i32), reach: i32) -> (i32, i32) {
    let (a, b) = (Gray::of(a), Gray::of(b));
    let (w, h) = (a.w as i32, a.h as i32);
    search(&a, &b, [w / 4, h / 5, w * 3 / 4, h * 4 / 5], near, reach).0
}

/// How a picture is cut: width by height, upright.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Cut {
    pub aspect: f32,
    /// Enlarges the middle: zoom beyond what the camera did itself.
    pub zoom: f32,
}
pub fn cut(img: Image, c: Cut) -> Image {
    let (w, h) = (img.w as f32, img.h as f32);
    // A picture taken with the phone on its side is cut the other way round.
    let a = if w > h { 1.0 / c.aspect } else { c.aspect };
    let (cw, ch) = if w / h > a { (h * a, h) } else { (w, w / a) };
    let (cw, ch) = (((cw / c.zoom).round() as u32).clamp(1, img.w), ((ch / c.zoom).round() as u32).clamp(1, img.h));
    if (cw, ch) == (img.w, img.h) {
        return img;
    }
    img.crop((img.w - cw) / 2, (img.h - ch) / 2, cw, ch)
}
/// Cameras like to paint skin and everything else between orange and yellow far too strong,
/// most of all where light comes back from a yellow wall. Only what is stronger than faces are is
/// brought nearer to them; other colours, and brightness, stay. False if there was nothing to do.
pub fn soothe(img: &mut Image) -> bool {
    use lumina::edit::look::{from_oklab, oklab};
    const FACE: f32 = 0.075;
    let step = |a: f32, b: f32, x: f32| { let t = ((x - a) / (b - a)).clamp(0.0, 1.0); t * t * (3.0 - 2.0 * t) };
    let calm = move |p: &[u8]| -> Option<[u8; 3]> {
        if (p[0] as i32) < p[2] as i32 + 24 {
            return None;
        }
        let o = oklab([p[0], p[1], p[2]].map(|v| v as f32 / 255.0));
        let (c, hue) = (o[1].hypot(o[2]), o[2].atan2(o[1]));
        let much = step(0.45, 0.8, hue) * (1.0 - step(1.75, 2.05, hue));
        if much <= 0.0 || c <= FACE * 0.6 {
            return None;
        }
        let to = c - (c - FACE).max(0.0) * much * 0.55;
        // Yellow faces turn a little towards red as well.
        let hue = hue - 0.12 * much * step(1.0, 1.25, hue) * step(FACE * 0.6, FACE * 1.4, c);
        Some(from_oklab([o[0], to * hue.cos(), to * hue.sin()]).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8))
    };
    let far = |p: &&[u8]| calm(p).is_some_and(|n| n.iter().zip(*p).any(|(a, b)| a.abs_diff(*b) > 12));
    let all = (img.px.len() / (4 * 97)).max(1);
    if img.px.chunks_exact(4).step_by(97).filter(far).count() * 200 < all {
        return false;
    }
    img.px.par_chunks_exact_mut(4).with_min_len(4096).for_each(|p| {
        if let Some(n) = calm(p) {
            p[..3].copy_from_slice(&n);
        }
    });
    true
}
/// Style and lens blur, on the graphics chip.
pub fn develop(d: &Device, img: Image, r: &Recipe) -> anyhow::Result<Image> {
    if r.plain_colors() && r.blur == 0.0 {
        return Ok(img);
    }
    let look = d.lut(&r.look().bake(r.tone, r.color));
    let mut t = d.photo_tex(&img, &look);
    let mut r = r.clone();
    if r.blur > 0.0 {
        let n = lumina::ml::depth::near(&img)?;
        if r.focus < 0.0 {
            r.focus = n.pivot;
        }
        t = d.with_near(&t, n.w, n.h, &n.v);
    }
    d.develop(&t, &r.params(img.w as f32, img.h as f32), img.w, img.h)
}

/// Turns a JPEG file into its mirror image: by its EXIF note alone where there is one.
pub fn flipped(d: &[u8]) -> Option<Vec<u8>> {
    if let Some(p) = note(d) {
        let mut out = d.to_vec();
        let (le, o) = (p.1, if p.1 { d[p.0] } else { d[p.0 + 1] });
        let m = [2, 1, 4, 3, 6, 5, 8, 7][(o.clamp(1, 8) - 1) as usize];
        out[p.0 + !le as usize] = m;
        return Some(out);
    }
    let i = lumina::hdr::turned(lumina::meta::unjpeg(d).ok()?, 2);
    lumina::meta::jpeg(&i, 97, lumina::meta::exif_for_copy(d).as_deref()).ok()
}
/// A picture as the camera's own chip makes it: brightness, and colours at half the size.
pub struct Loose<'a> {
    pub w: usize,
    pub h: usize,
    pub y: &'a [u8],
    pub y_row: usize,
    pub u: &'a [u8],
    pub v: &'a [u8],
    pub c_row: usize,
    pub c_step: usize,
}
impl jpeg_encoder::ImageBuffer for Loose<'_> {
    fn get_jpeg_color_type(&self) -> jpeg_encoder::JpegColorType {
        jpeg_encoder::JpegColorType::Ycbcr
    }
    fn width(&self) -> u16 {
        self.w as u16
    }
    fn height(&self) -> u16 {
        self.h as u16
    }
    fn fill_buffers(&self, y: u16, to: &mut [Vec<u8>; 4]) {
        let (y, c) = (y as usize * self.y_row, y as usize / 2 * self.c_row);
        to[0].extend_from_slice(&self.y[y..y + self.w]);
        for (to, from) in to[1..3].iter_mut().zip([self.u, self.v]) {
            to.extend((0..self.w).map(|x| from[c + x / 2 * self.c_step]));
        }
    }
}
/// Writes into a file by how many degrees it is to be turned clockwise, where it has a place for it.
pub fn turned(d: &mut [u8], degrees: i32) {
    if let Some((p, le)) = note(d) {
        d[p + !le as usize] = [1, 6, 3, 8][degrees.rem_euclid(360) as usize / 90];
    }
}
/// Turns it into a JPEG file with a place for [`turned`].
pub fn packed(l: Loose, quality: u8) -> anyhow::Result<Vec<u8>> {
    let (w, h) = (l.w, l.h);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    anyhow::ensure!(w > 0 && h > 0 && w < 65_536 && h < 65_536 && l.y_row >= w && l.c_step > 0 && l.c_row > (cw - 1) * l.c_step, "odd picture {w}x{h}");
    anyhow::ensure!(l.y.len() >= l.y_row * (h - 1) + w && l.u.len().min(l.v.len()) > l.c_row * (ch - 1) + (cw - 1) * l.c_step, "the picture is not complete");
    let exif = [b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".as_slice(), &[1, 0, 0, 0], &[0; 4]].concat();
    let mut out = Vec::with_capacity(w * h / 3);
    let mut e = jpeg_encoder::Encoder::new(&mut out, quality);
    e.set_sampling_factor(jpeg_encoder::SamplingFactor::F_2_2);
    e.add_app_segment(1, &exif)?;
    e.encode_image(l)?;
    Ok(out)
}
/// Width and height of a JPEG file, by its head.
pub fn size(d: &[u8]) -> Option<(u32, u32)> {
    let mut p = 2;
    while d.get(p)? == &0xFF {
        let m = *d.get(p + 1)?;
        let two = |q: usize| Some(u16::from_be_bytes([*d.get(q)?, *d.get(q + 1)?]) as u32);
        if matches!(m, 0xC0..=0xCF) && !matches!(m, 0xC4 | 0xC8 | 0xCC) {
            return Some((two(p + 7)?, two(p + 5)?));
        }
        p += 2 + two(p + 2)? as usize;
    }
    None
}
/// How much of what the finest lines of a picture can hold is there, compared with lines twice as
/// wide: next to nothing where a smaller picture was only blown up.
pub fn fine(i: &Image) -> f32 {
    let (w, h) = (i.w as usize, i.h as usize);
    let (n, m) = (w.min(1024), h.min(1024));
    if n < 16 || m < 16 {
        return 0.0;
    }
    let g = |x: usize, y: usize| i.px[(y * w + x) * 4 + 1] as f32;
    let (x0, y0) = ((w - n) / 2, (h - m) / 2);
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for y in y0..y0 + m {
        for x in x0 + 4..x0 + n - 4 {
            let bend = |d: usize| (g(x, y) - (g(x - d, y) + g(x + d, y)) / 2.0).powi(2) as f64;
            (a, b) = (a + bend(1), b + bend(2));
        }
    }
    if b > 0.0 { (a / b) as f32 } else { 0.0 }
}
/// Where the orientation's two bytes stand in the file, and whether the lower one is first.
fn note(d: &[u8]) -> Option<(usize, bool)> {
    let mut p = 2;
    while d.get(p)? == &0xFF && d.get(p + 1)? != &0xDA {
        let n = u16::from_be_bytes([*d.get(p + 2)?, *d.get(p + 3)?]) as usize;
        if d[p + 1] == 0xE1 && d.get(p + 4..p + 10)? == b"Exif\0\0" {
            let t = p + 10;
            let le = d.get(t..t + 2)? == b"II";
            let two = |q: usize| -> Option<usize> { let b: [u8; 2] = d.get(q..q + 2)?.try_into().ok()?; Some(if le { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } as usize) };
            let four = |q: usize| -> Option<usize> { let b: [u8; 4] = d.get(q..q + 4)?.try_into().ok()?; Some(if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } as usize) };
            let ifd = t + four(t + 4)?;
            return (0..two(ifd)?).map(|i| ifd + 2 + i * 12).find(|q| two(*q) == Some(0x0112)).map(|q| (q + 8, le));
        }
        p += 2 + n;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rnd(s: &mut u32) -> f32 {
        *s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        (*s >> 8) as f32 / 16_777_216.0
    }
    /// A town at night: blocks of many sizes, seen from (x, y).
    fn town(w: u32, h: u32, ox: i32, oy: i32) -> Image {
        let px = (0..h as i32).flat_map(|y| (0..w as i32).flat_map(move |x| {
            let (x, y) = (x + ox, y + oy);
            let cell = |s: i32, k: u32| { let v = (x.div_euclid(s).wrapping_mul(73_856_093) ^ y.div_euclid(s).wrapping_mul(19_349_663)) as u32; ((v ^ k).wrapping_mul(2654435761) >> 24) as f32 / 255.0 };
            let v = 0.12 + 0.3 * cell(37, 1) + 0.2 * cell(11, 2) + 0.25 * cell(90, 3);
            [(v * 230.0) as u8, (v * 210.0) as u8, (v * 180.0) as u8, 255]
        })).collect();
        Image { w, h, px }
    }
    fn away(a: &Image, b: &Image, m: u32) -> f32 {
        let (mut s, mut n) = (0.0, 0.0);
        for y in m..a.h - m {
            for x in m..a.w - m {
                for c in 0..3 {
                    let i = ((y * a.w + x) * 4 + c) as usize;
                    s += (a.px[i] as f32 - b.px[i] as f32).powi(2);
                    n += 1.0;
                }
            }
        }
        f32::sqrt(s / n)
    }
    #[test]
    fn loose_pictures_become_files() {
        // Grey from left to right, red below; rows are longer than they have to be.
        let (w, h, row) = (64usize, 48usize, 80usize);
        let y: Vec<u8> = (0..row * h).map(|i| (i % row * 3) as u8).collect();
        let c: Vec<u8> = (0..row * h / 2).map(|i| if i / row < h / 4 { 128 } else { [100, 200][i % 2] }).collect();
        let l = |y| Loose { w, h, y, y_row: row, u: &c, v: &c[1..], c_row: row, c_step: 2 };
        let mut f = packed(l(&y), 95).unwrap();
        turned(&mut f, 90);
        assert_eq!(size(&f), Some((64, 48)));
        assert_eq!(f[note(&f).unwrap().0], 6);
        let i = lumina::meta::unjpeg(&f).unwrap();
        let at = |x: usize, y: usize| { let p = (y * i.w as usize + x) * 4; [i.px[p] as i32, i.px[p + 1] as i32, i.px[p + 2] as i32] };
        assert!(at(40, 5).iter().all(|v| (v - 120).abs() < 8), "{:?}", at(40, 5));
        assert!(at(40, 40)[0] > at(40, 40)[1] + 60, "{:?}", at(40, 40));
        assert!(packed(l(&y[..row * 20]), 95).is_err());
    }
    #[test]
    fn a_shaky_night_shot_gets_calm() {
        let clean = town(512, 384, 100, 100);
        let mut seed = 7;
        let mut shot = |dx, dy, extra: bool| {
            let mut i = town(512, 384, 100 + dx, 100 + dy);
            if extra {
                // Someone walks through.
                for y in 120..260 { for x in 200..260 { i.px[((y * 512 + x) * 4) as usize..][..3].fill(250); } }
            }
            for p in i.px.chunks_exact_mut(4) { for c in &mut p[..3] { *c = (*c as f32 + (rnd(&mut seed) + rnd(&mut seed) + rnd(&mut seed) - 1.5) * 36.0).clamp(0.0, 255.0) as u8; } }
            i
        };
        let shots = vec![shot(0, 0, false), shot(5, -3, false), shot(-9, 4, false), shot(13, 11, true), shot(-2, -14, false), shot(3, 8, false)];
        let before = away(&shots[0], &clean, 30);
        let m = merge(shots).unwrap();
        let after = away(&m, &clean, 30);
        assert!(after < before * 0.52, "noise {before} -> {after}");
        // No ghost.
        let i = ((190 * 512 + 230) * 4) as usize;
        assert!((m.px[i] as i32 - clean.px[i] as i32).abs() < 40, "{} {}", m.px[i], clean.px[i]);
    }
    #[test]
    fn dark_pictures_rise_and_bright_ones_stay() {
        let mut i = Image { w: 40, h: 40, px: [20, 20, 20, 255].repeat(1600) };
        lift(&mut i, 4.0);
        assert!(i.px[0] > 60);
        let mut b = Image { w: 40, h: 40, px: [150, 150, 150, 255].repeat(1600) };
        lift(&mut b, 4.0);
        assert_eq!(b.px[0], 150);
    }
    #[test]
    fn a_sweep_becomes_one_wide_picture() {
        for way in [1, -1] {
            let mut p = Pano::default();
            let (mut x, mut y) = (3000, 200);
            let (from, mut seed) = (x, 5);
            for _ in 0..30 {
                p.push(town(240, 320, x, y));
                x += way * (14 + (rnd(&mut seed) * 14.0) as i32);
                y += (rnd(&mut seed) * 5.0) as i32 - 2;
            }
            let last = p.last.as_ref().unwrap().1.w;
            assert_eq!((p.way, last), (way, 240));
            let img = p.finish().unwrap();
            let swept = (x - from).unsigned_abs();
            assert!(img.w.abs_diff(swept + 240) < 45, "{} {}", img.w, swept + 240);
            // The same town, all along: compare with one picture of it, wherever it sits.
            let whole = town(img.w, img.h, if way > 0 { from } else { from - (img.w as i32 - 240) }, 200);
            let ((dx, dy), _) = moved(&Gray::of(&img).pyramid(40), &Gray::of(&whole).pyramid(40), 14);
            let mut err = 0.0;
            let mut n = 0.0;
            for y in 30..img.h as i32 - 30 { for x in (30..img.w as i32 - 60).step_by(3) {
                let (u, v) = (x + dx, y + dy);
                if u < 0 || v < 0 || u >= whole.w as i32 || v >= whole.h as i32 { continue; }
                err += (img.px[((y * img.w as i32 + x) * 4) as usize] as f32 - whole.px[((v * whole.w as i32 + u) * 4) as usize] as f32).abs(); n += 1.0;
            } }
            assert!(err / n < 9.0, "way {way}: {}", err / n);
        }
        assert!(Pano::default().finish().is_none());
    }
    #[test]
    fn cuts_follow_the_way_the_phone_was_held() {
        let i = |w, h| Image { w, h, px: vec![0; (w * h * 4) as usize] };
        let c = |i, aspect, zoom| { let r = cut(i, Cut { aspect, zoom }); (r.w, r.h) };
        assert_eq!(c(i(300, 400), 0.75, 1.0), (300, 400));
        assert_eq!(c(i(300, 400), 1.0, 1.0), (300, 300));
        assert_eq!(c(i(400, 300), 9.0 / 16.0, 1.0), (400, 225));
        assert_eq!(c(i(300, 400), 0.75, 2.0), (150, 200));
    }
    #[test]
    fn faces_are_not_yellow_and_the_rest_stays() {
        let one = |c: [u8; 3]| { let mut i = Image { w: 32, h: 32, px: [c[0], c[1], c[2], 255].repeat(1024) }; let did = soothe(&mut i); (did, [i.px[0], i.px[1], i.px[2]]) };
        // Foreheads as a phone painted them: blue comes back, brightness stays.
        for c in [[190, 133, 52], [151, 94, 41], [199, 129, 4]] {
            let (did, n) = one(c);
            let light = |c: [u8; 3]| c[0] as f32 * 0.21 + c[1] as f32 * 0.72 + c[2] as f32 * 0.07;
            assert!(did && n[2] > c[2] + 12 && n[0] < c[0], "{c:?} {n:?}");
            assert!((light(n) - light(c)).abs() < 8.0, "{c:?} {n:?}");
        }
        // Good skin, white, sky, leaves and a red flower.
        for c in [[224, 184, 160], [240, 240, 236], [90, 150, 220], [70, 130, 50], [200, 30, 60]] {
            assert_eq!(one(c), (false, c));
        }
    }
    #[test]
    fn the_size_and_the_detail_of_a_file_are_known() {
        let t = town(640, 480, 0, 0);
        let d = lumina::meta::jpeg(&t, 95, None).unwrap();
        assert_eq!((size(&d), size(&d[..20]), size(b"")), (Some((640, 480)), None, None));
        // Blown up to twice the size there is nothing new in it.
        let noise = Image { w: 256, h: 256, px: (0..65536u32).flat_map(|i| [(i.wrapping_mul(2654435761) >> 25) as u8; 4]).collect() };
        let at = |x: usize, y: usize| noise.px[(y.min(255) * 256 + x.min(255)) * 4] as u32;
        let big = Image { w: 512, h: 512, px: (0..512 * 512).flat_map(|i| { let (x, y) = (i % 512, i / 512); [((at(x / 2, y / 2) + at(x.div_ceil(2), y / 2)) / 2) as u8; 4] }).collect() };
        assert!(fine(&noise) > 0.6 && fine(&big) < 0.35, "{} {}", fine(&noise), fine(&big));
    }
    #[test]
    fn a_mirrored_file_is_a_mirrored_picture() {
        let img = Image { w: 16, h: 8, px: (0..128).flat_map(|i| if i % 16 < 8 { [250, 20, 20, 255] } else { [20, 20, 250, 255] }).collect() };
        // With an EXIF note that says how it was held, and without one.
        for o in [0u8, 1, 3, 6, 8] {
            let exif = [b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".as_slice(), &[o, 0, 0, 0], &[0; 4]].concat();
            let d = lumina::meta::jpeg(&img, 95, (o > 0).then_some(&exif)).unwrap();
            let see = |d: &[u8]| lumina::hdr::turned(lumina::meta::unjpeg(d).unwrap(), lumina::meta::orientation(d));
            let (a, b) = (lumina::hdr::turned(see(&d), 2), see(&flipped(&d).unwrap()));
            assert_eq!((a.w, a.h), (b.w, b.h));
            assert!(a.px.iter().zip(&b.px).all(|(a, b)| a.abs_diff(*b) < 12), "orientation {o}");
        }
    }
}
