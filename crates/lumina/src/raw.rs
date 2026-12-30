//! Camera raw files, developed from the numbers of the sensor at full resolution.
use crate::gfx::{Image, half};
use crate::hdr::Gain;
use crate::photo::Photo;
use anyhow::{Context, Result, anyhow, bail, ensure};
use rawler::RawImage;
use rawler::cfa::CFA;
use rawler::decoders::{RawDecodeParams, WellKnownIFD};
use rawler::imgop::sensor::bayer::ppg::PPGDemosaic;
use rawler::imgop::sensor::xtrans::bilinear::XTransBilinearDemosaic;
use rawler::imgop::sensor::{Demosaic, SensorType};
use rawler::imgop::xyz::Illuminant;
use rawler::imgop::{Dim2, Point, Rect};
use rawler::pixarray::PixF32;
use rawler::rawimage::{RawImageData, RawPhotometricInterpretation};
use rawler::rawsource::RawSource;
use rawler::tags::{DngTag, TiffCommonTag};
use rayon::prelude::*;
use std::sync::{Arc, OnceLock};

/// Rows developed at a time, and how many more each piece looks at above and below.
const STRIP: usize = 96;
const EDGE: usize = 12;
/// The map of light beyond white is this much smaller than the picture.
const MAP: usize = 4;

type M3 = [[f32; 3]; 3];
fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}
fn inverse(m: &M3) -> Option<M3> {
    let c = |r: usize, k: usize| {
        let (a, b, x, y) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3);
        m[a][x] * m[b][y] - m[a][y] * m[b][x]
    };
    let d = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    (d.abs() > 1e-9).then(|| std::array::from_fn(|r| std::array::from_fn(|k| c(k, r) / d)))
}
const SRGB_TO_XYZ: M3 = [[0.4124564, 0.3575761, 0.1804375], [0.2126729, 0.7151522, 0.0721750], [0.0193339, 0.1191920, 0.9503041]];

thread_local!(static GUARDED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
/// Whether a panic on this thread only means that a raw file could not be read.
pub fn guarded() -> bool {
    GUARDED.get()
}
/// The threads that develop, behind the one that draws.
fn crew() -> Option<&'static rayon::ThreadPool> {
    static CREW: OnceLock<Option<rayon::ThreadPool>> = OnceLock::new();
    CREW.get_or_init(|| {
        let n = std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8);
        rayon::ThreadPoolBuilder::new().num_threads(n).stack_size(4 << 20).start_handler(|_| {
            crate::work::nice(1);
            GUARDED.set(true);
        }).build().ok()
    })
    .as_ref()
}

/// Brings a raw file to light. `max` is the longest side wanted; the result can be smaller
/// than the sensor, but is only made from fewer pixels when they are not needed.
pub fn develop(file: Vec<u8>, max: u32) -> Result<Photo> {
    // The decoders give up on odd files by panicking.
    crew().context("no threads")?.install(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| inner(file, max as usize))).unwrap_or_else(|_| Err(anyhow!("unusual raw file"))))
}

/// Brightness of the corners, as the camera measured its own lens (DNG "GainMap").
struct Shade {
    area: [usize; 4], // top, left, bottom, right
    pitch: [usize; 2],
    planes: (usize, usize),
    n: [usize; 2], // rows, columns
    step: [f64; 2],
    from: [f64; 2],
    deep: usize,
    v: Vec<f32>,
}
impl Shade {
    fn at(&self, y: f64, x: f64, p: usize) -> f32 {
        let pos = |v: f64, a: usize| {
            let q = ((v - self.from[a]) / self.step[a]).clamp(0.0, (self.n[a] - 1) as f64);
            let i = (q as usize).min(self.n[a].saturating_sub(2));
            (i, (q - i as f64) as f32, (i + 1).min(self.n[a] - 1))
        };
        let ((y0, fy, y1), (x0, fx, x1)) = (pos(y, 0), pos(x, 1));
        let g = |r: usize, c: usize| self.v[(r * self.n[1] + c) * self.deep + p.min(self.deep - 1)];
        let (a, b) = (g(y0, x0) + (g(y0, x1) - g(y0, x0)) * fx, g(y1, x0) + (g(y1, x1) - g(y1, x0)) * fx);
        a + (b - a) * fy
    }
}
/// The lens corrections a DNG asks for, as far as they are known here.
fn shades(d: &[u8]) -> Vec<Shade> {
    let n32 = |p: usize| d.get(p..p + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize);
    let f64_ = |p: usize| d.get(p..p + 8).map(|b| f64::from_be_bytes(b.try_into().unwrap()));
    let mut out = vec![];
    let mut at = 4;
    for _ in 0..n32(0).unwrap_or(0).min(64) {
        let (Some(id), Some(len)) = (n32(at), n32(at + 12)) else { break };
        let p = at + 16;
        at = p.saturating_add(len);
        if id != 9 {
            continue;
        }
        let one = || -> Option<Shade> {
            let u = |i: usize| n32(p + i * 4);
            let n = [u(8)?, u(9)?];
            let deep = u(18)?;
            let count = n[0].checked_mul(n[1])?.checked_mul(deep)?;
            if count == 0 || count > 1 << 20 || u(6)? == 0 || u(7)? == 0 {
                return None;
            }
            let v: Vec<f32> = d.get(p + 76..p + 76 + count * 4)?.chunks_exact(4).map(|b| f32::from_be_bytes([b[0], b[1], b[2], b[3]])).collect();
            let s = Shade {
                area: [u(0)?, u(1)?, u(2)?, u(3)?],
                planes: (u(4)?, u(5)?),
                pitch: [u(6)?, u(7)?],
                n,
                step: [f64_(p + 40)?, f64_(p + 48)?],
                from: [f64_(p + 56)?, f64_(p + 64)?],
                deep,
                v,
            };
            (s.v.iter().all(|v| v.is_finite() && *v > 0.0) && s.step.iter().all(|v| *v > 0.0)).then_some(s)
        };
        out.extend(one());
    }
    out
}

/// From light to picture: a gentle S that keeps middle grey where it belongs and ends at
/// `peak` for the brightest thing the sensor saw.
#[derive(Clone, Copy)]
struct Curve {
    g: f32,
    k: f32,
}
const C: f32 = 1.25;
const GREY: f32 = 0.18;
const GREY_OUT: f32 = 0.25;
impl Curve {
    fn new(white: f32, peak: f32) -> Self {
        let (a, b, m) = (GREY.powf(C), white.powf(C), GREY_OUT / peak);
        let g = a * b * (1.0 - m) / (m * b - a).max(1e-4);
        Curve { g, k: peak * (b + g) / b }
    }
    fn at(&self, x: f32) -> f32 {
        let p = x.max(0.0).powf(C);
        self.k * p / (p + self.g)
    }
    /// How bright the brightest may become without bending the curve the other way.
    fn room(white: f32) -> f32 {
        (0.85 * GREY_OUT * white.powf(C) / GREY.powf(C)).clamp(1.0, 4.0)
    }
}
/// A function on 0..`top`, fast. Finer near black.
struct Table {
    top: f32,
    v: Vec<f32>,
}
impl Table {
    fn new(top: f32, f: impl Fn(f32) -> f32) -> Self {
        const N: usize = 4096;
        Table { top, v: (0..=N + 1).map(|i| f((i as f32 / N as f32).powi(2) * top)).collect() }
    }
    fn at(&self, x: f32) -> f32 {
        let q = (x / self.top).clamp(0.0, 1.0).sqrt() * (self.v.len() - 2) as f32;
        let i = q as usize;
        self.v[i] + (self.v[i + 1] - self.v[i]) * (q - i as f32)
    }
}
fn encode(x: f32) -> f32 {
    if x <= 0.0031308 { x.max(0.0) * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}
fn luma(c: [f32; 3]) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// Everything needed to turn a piece of the sensor into colours.
struct Lab<'a> {
    raw: &'a RawImage,
    cfa: Option<CFA>,
    shades: Vec<Shade>,
    /// Where the lens corrections count from.
    origin: Point,
    black: Vec<f32>,
    /// One over the range, for each value of `black`.
    span: Vec<f32>,
    wb: [f32; 3],
    to_srgb: M3,
}
impl Lab<'_> {
    fn value(&self, i: usize) -> f32 {
        match &self.raw.data {
            RawImageData::Integer(v) => v[i] as f32,
            RawImageData::Float(v) => v[i],
        }
    }
    /// Sensor rows `y0..y1` between columns `x0..x1`, 0..1 and evenly lit; and how much each
    /// place was brightened for that.
    fn even(&self, r: &Rect) -> (Vec<f32>, Vec<f32>) {
        let raw = self.raw;
        let n = raw.cpp;
        let (bw, bh) = (raw.blacklevel.width.max(1), raw.blacklevel.height.max(1));
        let mut out = Vec::with_capacity(r.d.w * r.d.h * n);
        let mut lit = vec![1.0f32; if self.shades.is_empty() { 0 } else { r.d.w * r.d.h }];
        for y in r.p.y..r.p.y + r.d.h {
            for x in r.p.x..r.p.x + r.d.w {
                for c in 0..n {
                    let k = ((y % bh) * bw + x % bw) * n + c;
                    out.push(((self.value((y * raw.width + x) * n + c) - self.black[k]) * self.span[k]).max(0.0));
                }
            }
        }
        for s in &self.shades {
            let (top, left) = (self.origin.y + s.area[0], self.origin.x + s.area[1]);
            let (h, w) = ((s.area[2] - s.area[0]) as f64, (s.area[3] - s.area[1]) as f64);
            let first = |from: usize, at: usize, step: usize| if from >= at { from } else { at + (from as isize - at as isize).rem_euclid(step as isize) as usize };
            for y in (first(top, r.p.y, s.pitch[0])..(self.origin.y + s.area[2]).min(r.p.y + r.d.h)).step_by(s.pitch[0]) {
                for x in (first(left, r.p.x, s.pitch[1])..(self.origin.x + s.area[3]).min(r.p.x + r.d.w)).step_by(s.pitch[1]) {
                    let i = (y - r.p.y) * r.d.w + x - r.p.x;
                    for p in s.planes.0..(s.planes.0 + s.planes.1).min(n) {
                        let g = s.at((y - top) as f64 / h, (x - left) as f64 / w, p - s.planes.0);
                        out[i * n + p] *= g;
                        lit[i] = g;
                    }
                }
            }
        }
        (out, lit)
    }
    /// The colours of a piece in camera terms.
    fn colours(&self, r: &Rect) -> Result<(Vec<[f32; 3]>, Vec<f32>)> {
        let (v, lit) = self.even(r);
        let Some(cfa) = &self.cfa else { return Ok((v.chunks_exact(self.raw.cpp).map(|p| [p[0], p[1], p[2]]).collect(), lit)) };
        let RawPhotometricInterpretation::Cfa(conf) = &self.raw.photometric else { bail!("no pattern") };
        let cfa = cfa.shift(r.p.x % cfa.width, r.p.y % cfa.height);
        let (px, all) = (PixF32::new_with(v, r.d.w, r.d.h), Rect::new(Point::zero(), r.d));
        let rgb = if conf.sensor == SensorType::Xtrans { XTransBilinearDemosaic::new().demosaic(&px, &cfa, &conf.colors, all) } else { PPGDemosaic::new().demosaic(&px, &cfa, &conf.colors, all) };
        Ok((rgb.into_inner(), lit))
    }
    /// Balanced light in linear sRGB. Where the sensor was full it can only have been white.
    fn light(&self, c: [f32; 3], lit: f32) -> [f32; 3] {
        let full = ((c[0].max(c[1]).max(c[2]) / lit - 0.90) / 0.09).clamp(0.0, 1.0);
        let mut b = [c[0] * self.wb[0], c[1] * self.wb[1], c[2] * self.wb[2]];
        if full > 0.0 {
            let top = b[0].max(b[1]).max(b[2]);
            let f = full * full * (3.0 - 2.0 * full);
            b.iter_mut().for_each(|v| *v += (top - *v) * f);
        }
        let m = &self.to_srgb;
        let mut o: [f32; 3] = std::array::from_fn(|r| m[r][0] * b[0] + m[r][1] * b[1] + m[r][2] * b[2]);
        // Colours no screen has lose strength, not their hue.
        let low = o[0].min(o[1]).min(o[2]);
        if low < 0.0 {
            let l = luma(o).max(0.0);
            let t = l / (l - low).max(1e-6);
            o.iter_mut().for_each(|v| *v = (l + (*v - l) * t).max(0.0));
        }
        o
    }
}

/// Whether the lists in a TIFF-like file hold no more than the file could. The decoder takes
/// their word for it, and running out of memory would end the whole app.
fn sound(d: &[u8]) -> bool {
    let le = match d.get(..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return true, // another container
    };
    let n16 = |p: usize| d.get(p..p.checked_add(2)?).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) } as usize);
    let n32 = |p: usize| d.get(p..p.checked_add(4)?).map(|b| if le { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } as usize);
    let (mut todo, mut seen) = (vec![n32(4).unwrap_or(0)], 0);
    while let Some(at) = todo.pop() {
        seen += 1;
        let Some(n) = n16(at).filter(|_| at > 0) else { continue };
        if seen > 256 {
            return false;
        }
        for e in (0..n).map(|k| at + 2 + k * 12) {
            let (Some(tag), Some(kind), Some(count), Some(v)) = (n16(e), n16(e + 2), n32(e + 4), n32(e + 8)) else { return false };
            let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8, 4, 0, 0, 8, 8, 8].get(kind).copied().unwrap_or(1);
            if count * size > d.len() {
                return false;
            }
            // More lists: sub-pictures, camera data, place.
            if [0x14A, 0x8769, 0x8825, 0xA005].contains(&tag) {
                if count == 1 { todo.push(v) } else { todo.extend((0..count.min(64)).filter_map(|i| n32(v + i * 4))) }
            }
        }
        todo.extend(n32(at + 2 + n * 12));
    }
    true
}

fn inner(file: Vec<u8>, max: usize) -> Result<Photo> {
    ensure!(sound(&file), "a damaged file");
    let src = RawSource::new_from_shared_vec(Arc::new(file));
    let dec = rawler::get_decoder(&src).map_err(|e| anyhow!("{e}"))?;
    if let Some(t) = dec.ifd(WellKnownIFD::Raw).ok().flatten() {
        // A damaged file may ask for more memory than any phone has, which ends the whole app.
        let n = |tag: TiffCommonTag| t.get_entry(tag).map_or(1, |e| e.force_u64(0));
        let (w, h, tw, th, c) = (n(TiffCommonTag::ImageWidth), n(TiffCommonTag::ImageLength), n(TiffCommonTag::TileWidth), n(TiffCommonTag::TileLength), n(TiffCommonTag::SamplesPerPixel));
        ensure!([w, h, tw, th].iter().all(|v| (1..=65_535).contains(v)) && c <= 4 && w * h * c <= 400_000_000 && tw * th * c <= 400_000_000, "impossible sizes");
    }
    let raw = dec.raw_image(&src, &RawDecodeParams { image_index: 0 }, false).map_err(|e| anyhow!("{e}"))?;
    let tags = |w: WellKnownIFD| dec.ifd(w).ok().flatten();
    let lens = tags(WellKnownIFD::VirtualDngRawTags).and_then(|t| t.get_entry(DngTag::OpcodeList2).map(|e| shades(e.value.get_data()))).unwrap_or_default();
    let baseline = tags(WellKnownIFD::VirtualDngRootTags).and_then(|t| t.get_entry(DngTag::BaselineExposure).map(|e| e.force_f32(0))).filter(|v| v.is_finite()).unwrap_or(0.0).clamp(-4.0, 4.0);
    drop(dec);
    drop(src);

    ensure!(raw.fuji_rotation_width.is_none(), "a sensor turned by 45 degrees");
    let cfa = match &raw.photometric {
        RawPhotometricInterpretation::Cfa(c) if raw.cpp == 1 && c.cfa.is_rgb() => Some(c.cfa.clone()),
        RawPhotometricInterpretation::LinearRaw if raw.cpp == 3 => None,
        _ => bail!("a sensor of another kind"),
    };
    let xtrans = matches!(&raw.photometric, RawPhotometricInterpretation::Cfa(c) if c.sensor == SensorType::Xtrans);
    let area = raw.active_area.unwrap_or(Rect::new(Point::zero(), Dim2::new(raw.width, raw.height)));
    let crop = raw.crop_area.unwrap_or(area);
    let have = match &raw.data {
        RawImageData::Integer(v) => v.len(),
        RawImageData::Float(v) => v.len(),
    };
    ensure!(crop.d.w >= 32 && crop.d.h >= 32 && crop.p.x + crop.d.w <= raw.width && crop.p.y + crop.d.h <= raw.height && have >= raw.width * raw.height * raw.cpp, "the sizes in this file do not fit");

    // Black and white, for every place of the repeating pattern.
    let black = raw.blacklevel.as_vec();
    let places = raw.blacklevel.width.max(1) * raw.blacklevel.height.max(1) * raw.cpp;
    let black: Vec<f32> = (0..places).map(|i| black.get(i).or(black.first()).copied().unwrap_or(0.0)).collect();
    let white = raw.whitelevel.as_vec();
    let span: Vec<f32> = (0..places).map(|i| 1.0 / (white.get(i % raw.cpp).or(white.first()).copied().unwrap_or(65535.0) - black[i]).max(1.0)).collect();

    // Colour: what the camera calls white becomes white.
    let mut wb = [raw.wb_coeffs[0], raw.wb_coeffs[1], raw.wb_coeffs[2]];
    if wb.iter().any(|v| !v.is_finite() || *v <= 0.0) {
        wb = [1.0; 3];
    }
    let least = wb[0].min(wb[1]).min(wb[2]);
    let wb = wb.map(|v| v / least);
    let matrix = [Illuminant::D65, Illuminant::D55, Illuminant::Daylight, Illuminant::D50, Illuminant::Flash, Illuminant::B, Illuminant::C, Illuminant::D75, Illuminant::A].iter().find_map(|i| raw.color_matrix.get(i)).or_else(|| raw.color_matrix.values().next()).filter(|m| m.len() >= 9);
    let to_srgb = matrix.and_then(|m| {
        let cam: M3 = std::array::from_fn(|r| std::array::from_fn(|c| m[r * 3 + c]));
        let mut m = mul(&cam, &SRGB_TO_XYZ);
        for r in &mut m {
            let s: f32 = r.iter().sum();
            r.iter_mut().for_each(|v| *v /= s);
        }
        inverse(&m)
    }).filter(|m| m.iter().flatten().all(|v| v.is_finite())).unwrap_or([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    let lab = Lab { raw: &raw, cfa, shades: lens, origin: area.p, black, span, wb, to_srgb };

    // A first look at small pieces all over the picture, for the exposure.
    let looks: Vec<f32> = (0..256usize).into_par_iter().flat_map_iter(|i| {
        let (gx, gy) = (i % 16, i / 16);
        let at = Point::new(crop.p.x + (crop.d.w - 16) * gx / 15, crop.p.y + (crop.d.h - 16) * gy / 15);
        let v = lab.colours(&Rect::new(at, Dim2::new(16, 16))).map(|(c, lit)| {
            (0..4).map(|k| { let i = (4 + k / 2 * 7) * 16 + 4 + k % 2 * 7; luma(lab.light(c[i], lit.get(i).copied().unwrap_or(1.0))) }).collect::<Vec<_>>()
        });
        v.unwrap_or_default()
    }).collect();
    let mut looks = looks;
    looks.sort_by(f32::total_cmp);
    ensure!(!looks.is_empty(), "nothing in this file");
    let base = baseline.exp2();
    let bright = looks[looks.len() * 99 / 100].max(1e-4) * base;
    let mean = (looks.iter().map(|v| (v * base).max(1e-5).ln()).sum::<f32>() / looks.len() as f32).exp();
    // Phones often expose raw files darkly to save the sky. A dark evening stays dark.
    let lift = (0.9 / bright).min(0.16 / mean).clamp(1.0, 4.0);
    let light = base * lift;
    let top = wb[0].max(wb[1]).max(wb[2]).max(1.0) * light * lab.shades.iter().flat_map(|s| s.v.iter().copied()).fold(1.0, f32::max);
    let white = light.max(1.0);
    let peak = Curve::room(white);
    let (sdr, hdr) = (Curve::new(white, 1.0), Curve::new(white, peak));
    let (ink, low, high) = (Table::new(top, |x| encode(sdr.at(x)).min(1.0) * 1023.0), Table::new(top, |x| sdr.at(x).min(1.0)), Table::new(top, |x| hdr.at(x).min(peak)));

    // Half the size from two by two pixels: no pattern to solve, and four times as fast.
    let long = crop.d.w.max(crop.d.h);
    // A sixteenth less than asked is close enough: many sensors are 4000-odd wide, screens want 2048.
    let two = if long / 2 >= max - max / 16 && !xtrans { 2 } else { 1 };
    let (w, h) = (crop.d.w / two, crop.d.h / two);
    let (mw, mh) = (w.div_ceil(MAP), h.div_ceil(MAP));
    let mut px = vec![0u8; w * h * 4];
    let mut map = vec![0.0f32; mw * mh];
    px.par_chunks_mut(w * 4 * STRIP).zip(map.par_chunks_mut(mw * STRIP / MAP)).enumerate().try_for_each(|(k, (px, map))| -> Result<()> {
        let rows = px.len() / (w * 4);
        let (y0, y1) = (crop.p.y + k * STRIP * two, crop.p.y + (k * STRIP + rows) * two);
        // Some more on every side, so the pieces fit together.
        let e = if two == 2 { 0 } else { EDGE };
        let (l, t) = (crop.p.x.min(e), y0.min(e));
        let (r, b) = ((raw.width - crop.p.x - w * two).min(e), (raw.height - y1).min(e));
        let piece = Rect::new(Point::new(crop.p.x - l, y0 - t), Dim2::new(w * two + l + r, y1 - y0 + t + b));
        let (rgb, lit) = if two == 2 { lab.even(&piece) } else { (vec![], vec![]) };
        let full = if two == 1 { Some(lab.colours(&piece)?) } else { None };
        let mut n = vec![0u32; map.len()];
        for y in 0..rows {
            for x in 0..w {
                let (c, g) = match &full {
                    Some((c, lit)) => { let i = (y + t) * piece.d.w + x + l; (c[i], lit.get(i).copied().unwrap_or(1.0)) }
                    None => {
                        let (mut s, mut m) = ([0.0f32; 3], [0.0f32; 3]);
                        for j in 0..4 {
                            let (qx, qy) = (x * 2 + j % 2, y * 2 + j / 2);
                            let i = qy * piece.d.w + qx;
                            match &lab.cfa {
                                Some(f) => { let q = f.color_at(piece.p.y + qy, piece.p.x + qx); s[q] += rgb[i]; m[q] += 1.0; }
                                None => (0..3).for_each(|q| { s[q] += rgb[i * 3 + q]; m[q] += 1.0; }),
                            }
                        }
                        (std::array::from_fn(|q| s[q] / m[q].max(1.0)), lit.get(y * 2 * piece.d.w + x * 2).copied().unwrap_or(1.0))
                    }
                };
                let v = lab.light(c, g).map(|v| v * light);
                let q = v.map(|v| (ink.at(v) + 0.5) as u32);
                // Eight bits as usual; two more of each colour where a picture has its opacity.
                px[(y * w + x) * 4..][..4].copy_from_slice(&crate::photo::pack(q));
                let j = y / MAP * mw + x / MAP;
                let (a, b) = (luma(v.map(|v| low.at(v))), luma(v.map(|v| high.at(v))));
                map[j] += ((b + 1.0 / 64.0) / (a + 1.0 / 64.0)).log2();
                n[j] += 1;
            }
        }
        map.iter_mut().zip(n).for_each(|(v, n)| *v /= n.max(1) as f32);
        Ok(())
    })?;
    let turn = [rawler::Orientation::HorizontalFlip, rawler::Orientation::Rotate180, rawler::Orientation::VerticalFlip, rawler::Orientation::Transpose, rawler::Orientation::Rotate90, rawler::Orientation::Transverse, rawler::Orientation::Rotate270].iter().position(|o| *o == raw.orientation).map_or(1, |i| i as u8 + 2);
    drop(lab);
    drop(raw);
    let img = crate::hdr::turned(Image { w: w as u32, h: h as u32, px }, turn);
    let stops = peak.log2();
    let gain = (stops > 0.1).then(|| turn_map(&map, mw, mh, turn)).map(|(mw, mh, v)| Gain { w: mw as u32, h: mh as u32, px: v.into_iter().map(|v| [half(v.max(0.0)), half(v.max(0.0)), half(v.max(0.0)), 0]).collect(), off: [1.0 / 64.0; 2], cap: [0.0, stops] });
    Ok(Photo { img, deep: true, gain }.fit_within(max as u32))
}
fn turn_map(v: &[f32], w: usize, h: usize, o: u8) -> (usize, usize, Vec<f32>) {
    // Through the same turn as the picture, with each value carried in four bytes.
    let i = crate::hdr::turned(Image { w: w as u32, h: h as u32, px: v.iter().flat_map(|v| v.to_le_bytes()).collect() }, o);
    (i.w as usize, i.h as usize, i.px.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect())
}
/// Whether the first bytes are those of a raw file this app can develop.
pub fn known(mime: &str, name: &str) -> bool {
    const ENDS: [&str; 18] = ["dng", "cr2", "cr3", "crw", "nef", "nrw", "arw", "srf", "sr2", "raf", "orf", "rw2", "pef", "srw", "3fr", "iiq", "erf", "mrw"];
    mime.contains("dng") || mime.contains("raw") || name.rsplit_once('.').is_some_and(|(_, e)| ENDS.contains(&e.to_ascii_lowercase().as_str()))
}
/// Reads the file and develops it.
pub fn open(mut f: std::fs::File, max: u32) -> Result<Photo> {
    use std::io::Read;
    let mut d = vec![];
    f.read_to_end(&mut d).context("reading the raw file")?;
    let t = std::time::Instant::now();
    let p = develop(d, max)?;
    log::info!("raw file: {}x{} in {} ms", p.img.w, p.img.h, t.elapsed().as_millis());
    Ok(p)
}

#[cfg(test)]
#[path = "../../lab/src/dng.rs"]
mod dng;
#[cfg(test)]
mod tests {
    use super::dng::{Shot, dng};
    use super::*;
    use crate::photo::ten;
    const PLAIN: Shot = Shot { turn: 1, baseline: 0.0, lens: false };
    fn at(p: &Photo, x: f32, y: f32) -> [f32; 3] {
        let i = ((y * p.h as f32) as usize * p.w as usize + (x * p.w as f32) as usize) * 4;
        let q = if p.deep { ten(&p.px[i..i + 4]) } else { std::array::from_fn(|c| p.px[i + c] as u32 * 4) };
        q.map(|v| { let v = v as f32 / 1023.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } })
    }
    #[test]
    fn colours_come_out_as_they_went_in() {
        // Grey ramp above, clear colours below.
        let f = |x: usize, y: usize| if y < 200 { [0.05 + 0.75 * (x / 100) as f32 / 5.0; 3] } else { [[0.5, 0.2, 0.2], [0.2, 0.5, 0.2], [0.2, 0.2, 0.5], [0.4, 0.4, 0.1], [0.3, 0.3, 0.3], [0.1, 0.1, 0.1]][x / 100] };
        let p = develop(dng(600, 400, &PLAIN, f), 8192).unwrap();
        assert_eq!((p.w, p.h, p.deep), (600, 400, true));
        let mut last = 0.0;
        for k in 0..6 {
            let g = at(&p, (k as f32 + 0.5) / 6.0, 0.25);
            assert!((g[0] - g[1]).abs() < 0.012 && (g[2] - g[1]).abs() < 0.012, "grey has a tint: {g:?}");
            assert!(g[1] > last, "the ramp does not rise");
            last = g[1];
        }
        for (k, main) in [(0, 0), (1, 1), (2, 2)] {
            let c = at(&p, (k as f32 + 0.5) / 6.0, 0.75);
            assert!((0..3).all(|i| i == main || c[main] > c[i] * 1.8), "colour {k} is {c:?}");
            let o: Vec<f32> = (0..3).filter(|i| *i != main).map(|i| c[i]).collect();
            assert!((o[0] - o[1]).abs() < 0.02, "colour {k} leans: {c:?}");
        }
    }
    #[test]
    fn the_whole_sensor_is_used_and_strips_do_not_show() {
        // Lines two pixels wide are gone at half the size.
        let f = |x: usize, y: usize| if y > 300 { [0.18 + 0.1 * y as f32 / 600.0; 3] } else if x / 2 % 2 == 0 { [0.05; 3] } else { [0.4; 3] };
        let d = dng(800, 600, &PLAIN, f);
        let p = develop(d.clone(), 8192).unwrap();
        let v = |x: usize, y: usize| ten(&p.px[(y * 800 + x) * 4..][..4])[1] as i32;
        assert!((v(402, 100) - v(400, 100)).abs() > 250, "fine lines are lost");
        // Smooth parts stay smooth across the pieces developed side by side.
        for y in 310..590 {
            assert!((v(400, y + 1) - v(400, y)).abs() < 14, "a step at row {y}");
        }
        // Small sizes come out right too, and look alike.
        let s = develop(d, 400).unwrap();
        assert_eq!((s.w, s.h), (400, 300));
        let (a, b) = (at(&p, 0.5, 0.8)[1], at(&s, 0.5, 0.8)[1]);
        assert!((a - b).abs() < 0.02, "{a} and {b}");
    }
    #[test]
    fn dark_corners_are_undone_and_pictures_turned() {
        let d = dng(480, 320, &Shot { turn: 6, baseline: 0.5, lens: true }, |x, _| if x > 440 { [0.02; 3] } else { [0.3; 3] });
        let p = develop(d, 8192).unwrap();
        assert_eq!((p.w, p.h), (320, 480));
        // The right side of the sensor is at the bottom.
        assert!(at(&p, 0.5, 0.98)[1] < 0.1);
        let (mid, corner) = (at(&p, 0.5, 0.5)[1], at(&p, 0.03, 0.03)[1]);
        assert!((mid - corner).abs() < 0.03, "middle {mid}, corner {corner}");
    }
    #[test]
    fn bright_skies_shine() {
        let d = dng(400, 300, &PLAIN, |_, y| if y < 60 { [1.6; 3] } else { [0.04; 3] });
        let p = develop(d, 8192).unwrap();
        let g = p.gain.as_ref().unwrap();
        let v = |y: f32| crate::gfx::unhalf(g.px[((y * g.h as f32) as u32 * g.w + g.w / 2) as usize][1]);
        assert!(g.cap[1] > 0.8, "room for {} stops", g.cap[1]);
        assert!(v(0.05) > g.cap[1] * 0.8 && v(0.8) < 0.25, "sky {} ground {}", v(0.05), v(0.8));
        // A full sensor means white, not the tint of its strongest colour.
        let c = at(&p, 0.5, 0.05);
        assert!(c[0] > 0.93 && c[1] > 0.93 && c[2] > 0.93, "{c:?}");
    }
    #[test]
    fn broken_files_are_refused() {
        let d = dng(64, 64, &PLAIN, |_, _| [0.2; 3]);
        assert!(develop(vec![], 100).is_err());
        assert!(develop(b"not a raw file at all, but long enough to look at".to_vec(), 100).is_err());
        for n in [9, 200, 4000] {
            assert!(develop(d[..n].to_vec(), 100).is_err(), "cut at {n}");
        }
        let mut s = 7u32;
        for _ in 0..1500 {
            let mut b = d.clone();
            for _ in 0..3 {
                s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let i = 8 + 64 * 64 * 2 + s as usize % (b.len() - 8 - 64 * 64 * 2);
                b[i] ^= (s >> 24) as u8;
            }
            let _ = develop(b, 100);
        }
        assert!(known("image/x-adobe-dng", "a") && known("application/octet-stream", "P.CR3") && !known("image/jpeg", "a.dng.jpg"));
    }
}
