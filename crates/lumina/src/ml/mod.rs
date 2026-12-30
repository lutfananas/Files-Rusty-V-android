//! On-device recognition with tract, a neural network engine written in Rust. Nothing leaves the phone.
use crate::edit::look;
use crate::gfx::{Image, luma8};
use crate::library::{Face, Facts};
use anyhow::{Context, Result};
use std::sync::{Mutex, OnceLock};
use tract_onnx::prelude::*;

type Net = Arc<TypedRunnableModel<TypedModel>>;
use std::sync::Arc;

fn net(slot: &'static OnceLock<Option<Net>>, bytes: &'static [u8], size: usize) -> Result<Net> {
    slot.get_or_init(|| {
        let load = || -> TractResult<Net> {
            Ok(Arc::new(
                tract_onnx::onnx()
                    .model_for_read(&mut &bytes[..])?
                    .with_input_fact(0, f32::fact([1, 3, size, size]).into())?
                    .into_optimized()?
                    .into_runnable()?,
            ))
        };
        load().inspect_err(|e| log::error!("model: {e:?}")).ok()
    })
    .clone()
    .context("model failed to load")
}
macro_rules! model {
    ($name:ident, $file:literal, $size:expr) => {
        fn $name() -> Result<Net> {
            static S: OnceLock<Option<Net>> = OnceLock::new();
            net(&S, include_bytes!(concat!("../../../../assets/models/", $file)), $size)
        }
    };
}
model!(scene_net, "scene.onnx", 224);
model!(face_net, "face_find.onnx", FACE_IN);
model!(id_net, "face_id.onnx", 112);
model!(subject_net, "subject.onnx", 320);
const FACE_IN: usize = 320;

fn input(img: &Image, f: impl Fn([f32; 3], usize) -> f32) -> TValue {
    let (w, h) = (img.w as usize, img.h as usize);
    let mut t = vec![0f32; 3 * w * h];
    for (i, p) in img.px.chunks_exact(4).enumerate() {
        let rgb = [p[0] as f32, p[1] as f32, p[2] as f32];
        for c in 0..3 {
            t[c * w * h + i] = f(rgb, c);
        }
    }
    Tensor::from_shape(&[1, 3, h, w], &t).expect("shape").into()
}
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

// ------------------------------------------------------------------- content labels
fn names() -> &'static Vec<&'static str> {
    static N: OnceLock<Vec<&'static str>> = OnceLock::new();
    N.get_or_init(|| include_str!("../../../../assets/labels.txt").lines().collect())
}
pub const SUNSET: u16 = 1000;
pub const NIGHT: u16 = 1001;

/// (first, last, group, words in both languages)
const GROUPS: &[(u16, u16, &str, &str)] = &[
    (0, 397, "animals", "animal animals hewan binatang"),
    (151, 268, "dog", "dog dogs puppy anjing"),
    (281, 285, "cat", "cat cats kitten kucing"),
    (7, 24, "bird", "bird birds burung"),
    (80, 100, "bird", "bird birds burung"),
    (127, 146, "bird", "bird birds burung"),
    (0, 6, "fish", "fish ikan"),
    (389, 397, "fish", "fish ikan"),
    (300, 326, "insect", "insect serangga butterfly kupu"),
    (924, 969, "food", "food makanan"),
    (970, 980, "nature", "nature alam landscape pemandangan"),
    (970, 970, "mountain", "mountain mountains gunung"),
    (972, 972, "mountain", "cliff tebing"),
    (979, 980, "mountain", "mountain valley gunung lembah"),
    (975, 978, "beach", "beach sea ocean pantai laut"),
    (984, 989, "flower", "flower flowers bunga"),
    (985, 985, "flower", "flower flowers bunga"),
    (404, 405, "aircraft", "plane pesawat"),
    (895, 895, "aircraft", "plane pesawat"),
    (436, 436, "car", "car mobil"),
    (468, 468, "car", "car taxi mobil taksi"),
    (511, 511, "car", "car mobil"),
    (627, 627, "car", "car mobil"),
    (656, 656, "car", "car mobil"),
    (751, 751, "car", "car mobil"),
    (817, 817, "car", "car mobil"),
    (670, 671, "bike", "motorcycle bike motor sepeda"),
    (444, 444, "bike", "bicycle sepeda"),
    (497, 497, "building", "building church bangunan gereja"),
    (668, 668, "building", "building mosque bangunan masjid"),
    (698, 698, "building", "building palace bangunan istana"),
    (832, 832, "building", "building stupa candi bangunan"),
    (SUNSET, SUNSET, "sunset", "sunset sunrise senja matahari terbenam"),
    (NIGHT, NIGHT, "night", "night malam"),
];
pub fn label_has(l: u16, group: &str) -> bool {
    GROUPS.iter().any(|g| l >= g.0 && l <= g.1 && g.2 == group)
}
pub fn label_name(l: u16) -> &'static str {
    names().get(l as usize).copied().unwrap_or("")
}
/// Everything a label can be searched by.
pub fn label_words(l: u16) -> &'static str {
    static W: OnceLock<Vec<String>> = OnceLock::new();
    let w = W.get_or_init(|| {
        (0..=NIGHT)
            .map(|l| {
                let mut s = label_name(l).to_owned();
                for g in GROUPS.iter().filter(|g| l >= g.0 && l <= g.1) {
                    s.push(' ');
                    s.push_str(g.3);
                }
                s
            })
            .collect()
    });
    w.get(l as usize).map_or("", |s| s)
}

fn labels(img: &Image) -> Result<Vec<u16>> {
    // Centre square, as the network was trained.
    let s = img.w.min(img.h);
    let c = img.crop((img.w - s) / 2, (img.h - s) / 2, s, s).resized(224, 224);
    let out = scene_net()?.run(tvec!(input(&c, |p, i| (p[i] / 255.0 - MEAN[i]) / STD[i])))?;
    let v = out[0].to_array_view::<f32>()?;
    let v = v.as_slice().context("layout")?;
    let max = v.iter().cloned().fold(f32::MIN, f32::max);
    let sum: f32 = v.iter().map(|x| (x - max).exp()).sum();
    let mut p: Vec<(u16, f32)> = v.iter().enumerate().map(|(i, x)| (i as u16, (x - max).exp() / sum)).collect();
    p.sort_by(|a, b| b.1.total_cmp(&a.1));
    Ok(p.iter().take(3).enumerate().filter(|(n, x)| x.1 > if *n == 0 { 0.28 } else { 0.18 }).map(|(_, x)| x.0).collect())
}

/// Sunset and night from colour alone.
fn sky(img: &Image) -> Option<u16> {
    let s = img.resized(32, 32);
    let mut y = 0.0;
    let (mut warm, mut dark) = (0, 0);
    for p in s.px.chunks_exact(4) {
        let l = luma8(p);
        y += l;
        dark += (l < 0.16) as u32;
        let o = look::oklab([p[0], p[1], p[2]].map(|v| v as f32 / 255.0));
        let hue = o[2].atan2(o[1]).to_degrees();
        warm += (o[1].hypot(o[2]) > 0.09 && (10.0..80.0).contains(&hue) && o[0] > 0.45) as u32;
    }
    // A sunset is bright and warm on top, dark at the bottom, and smooth across.
    let row = |r: usize| (0..32).map(|x| luma8(&s.px[(r * 32 + x) * 4..])).sum::<f32>() / 32.0;
    let (top, bottom) = ((4..18).map(row).sum::<f32>() / 14.0, (24..32).map(row).sum::<f32>() / 8.0);
    let rough: f32 = (2..14).map(|r| (1..32).map(|x| (luma8(&s.px[(r * 32 + x) * 4..]) - luma8(&s.px[(r * 32 + x - 1) * 4..])).abs()).sum::<f32>()).sum::<f32>() / 372.0;
    if warm > 260 && top > bottom * 1.6 && rough < 0.035 {
        Some(SUNSET)
    } else if y / 1024.0 < 0.17 && dark > 640 {
        Some(NIGHT)
    } else {
        None
    }
}

// --------------------------------------------------------------------------- faces
struct Found {
    score: f32,
    r: [f32; 4],          // pixels
    pts: [(f32, f32); 5], // eyes, nose, mouth corners
}

fn find_faces(img: &Image) -> Result<Vec<Found>> {
    let k = FACE_IN as f32 / img.w.max(img.h) as f32;
    let small = img.resized(((img.w as f32 * k) as u32).max(1), ((img.h as f32 * k) as u32).max(1));
    let mut sq = Image { w: FACE_IN as u32, h: FACE_IN as u32, px: vec![0; FACE_IN * FACE_IN * 4] };
    for y in 0..small.h as usize {
        let n = small.w as usize * 4;
        sq.px[y * FACE_IN * 4..y * FACE_IN * 4 + n].copy_from_slice(&small.px[y * n..(y + 1) * n]);
    }
    let out = face_net()?.run(tvec!(input(&sq, |p, c| p[2 - c])))?; // BGR
    let mut found = vec![];
    for (si, s) in [8usize, 16, 32].into_iter().enumerate() {
        let n = FACE_IN / s;
        let v = |i: usize| out[i * 3 + si].to_array_view::<f32>();
        let (cls, obj, bb, kp) = (v(0)?, v(1)?, v(2)?, v(3)?);
        for i in 0..n * n {
            let score = (cls[[0, i, 0]].clamp(0.0, 1.0) * obj[[0, i, 0]].clamp(0.0, 1.0)).sqrt();
            if score < 0.78 {
                continue;
            }
            let (c, r) = ((i % n) as f32, (i / n) as f32);
            let s = s as f32;
            let (cx, cy) = ((c + bb[[0, i, 0]]) * s, (r + bb[[0, i, 1]]) * s);
            let (w, h) = (bb[[0, i, 2]].exp() * s, bb[[0, i, 3]].exp() * s);
            let pts = std::array::from_fn(|k5| ((kp[[0, i, k5 * 2]] + c) * s / k, (kp[[0, i, k5 * 2 + 1]] + r) * s / k));
            found.push(Found { score, r: [(cx - w / 2.0) / k, (cy - h / 2.0) / k, w / k, h / k], pts });
        }
    }
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut keep: Vec<Found> = vec![];
    for f in found {
        if keep.iter().all(|k| iou(&k.r, &f.r) < 0.3) {
            keep.push(f);
        }
    }
    keep.truncate(12);
    Ok(keep)
}
fn iou(a: &[f32; 4], b: &[f32; 4]) -> f32 {
    let w = ((a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0])).max(0.0);
    let h = ((a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1])).max(0.0);
    w * h / (a[2] * a[3] + b[2] * b[3] - w * h).max(1e-3)
}

/// Least-squares similarity that puts the eyes, nose and mouth where the network expects them.
fn align(img: &Image, pts: &[(f32, f32); 5]) -> Image {
    const T: [(f32, f32); 5] = [(38.2946, 51.6963), (73.5318, 51.5014), (56.0252, 71.7366), (41.5493, 92.3655), (70.7299, 92.2041)];
    let mean = |p: &[(f32, f32); 5]| (p.iter().map(|v| v.0).sum::<f32>() / 5.0, p.iter().map(|v| v.1).sum::<f32>() / 5.0);
    let (ms, mt) = (mean(pts), mean(&T));
    let (mut a, mut b, mut d) = (0.0, 0.0, 0.0);
    for (s, t) in pts.iter().zip(&T) {
        let (sx, sy, tx, ty) = (s.0 - ms.0, s.1 - ms.1, t.0 - mt.0, t.1 - mt.1);
        // template -> image
        a += tx * sx + ty * sy;
        b += tx * sy - ty * sx;
        d += tx * tx + ty * ty;
    }
    let (a, b) = (a / d, b / d);
    let mut px = Vec::with_capacity(112 * 112 * 4);
    for y in 0..112 {
        for x in 0..112 {
            let (u, v) = (x as f32 - mt.0, y as f32 - mt.1);
            let (sx, sy) = (a * u - b * v + ms.0, b * u + a * v + ms.1);
            let (x0, y0) = (sx.floor(), sy.floor());
            let (fx, fy) = (sx - x0, sy - y0);
            let at = |x: f32, y: f32, c: usize| {
                if x < 0.0 || y < 0.0 || x >= img.w as f32 || y >= img.h as f32 { 0.0 } else { img.px[((y as u32 * img.w + x as u32) * 4) as usize + c] as f32 }
            };
            for c in 0..3 {
                let t = at(x0, y0, c) * (1.0 - fx) + at(x0 + 1.0, y0, c) * fx;
                let l = at(x0, y0 + 1.0, c) * (1.0 - fx) + at(x0 + 1.0, y0 + 1.0, c) * fx;
                px.push((t * (1.0 - fy) + l * fy) as u8);
            }
            px.push(255);
        }
    }
    Image { w: 112, h: 112, px }
}

fn faces(img: &Image) -> Result<Vec<Face>> {
    let (w, h) = (img.w as f32, img.h as f32);
    let mut out = vec![];
    for f in find_faces(img)? {
        // Tiny faces give unreliable identities.
        let v = if f.r[2] >= 36.0 {
            let a = align(img, &f.pts);
            let e = id_net()?.run(tvec!(input(&a, |p, c| p[c])))?;
            let e = e[0].to_array_view::<f32>()?;
            let n = e.iter().map(|v| v * v).sum::<f32>().sqrt().max(1e-6);
            e.iter().map(|v| (v / n * 127.0).round() as i8).collect()
        } else {
            vec![]
        };
        out.push(Face { r: [f.r[0] / w, f.r[1] / h, f.r[2] / w, f.r[3] / h], person: 0, v });
    }
    Ok(out)
}

/// Grows people one face at a time. Each person keeps a running mean embedding.
#[derive(Default)]
pub struct People {
    centers: Vec<(u32, Vec<f32>)>,
    next: u32,
}
impl People {
    pub fn from_faces<'a>(it: impl Iterator<Item = &'a Face>) -> Self {
        let mut p = People::default();
        for f in it.filter(|f| f.person > 0 && !f.v.is_empty()) {
            p.learn(f.person, &f.v);
        }
        p
    }
    fn learn(&mut self, id: u32, v: &[i8]) {
        self.next = self.next.max(id);
        match self.centers.iter_mut().find(|c| c.0 == id) {
            Some(c) => c.1.iter_mut().zip(v).for_each(|(a, b)| *a += *b as f32),
            None => self.centers.push((id, v.iter().map(|b| *b as f32).collect())),
        }
    }
    pub fn assign(&mut self, f: &mut Face) {
        if f.v.is_empty() {
            return;
        }
        let best = self.centers.iter().map(|c| (c.0, cosine(&c.1, &f.v))).max_by(|a, b| a.1.total_cmp(&b.1));
        f.person = match best {
            Some((id, s)) if s > 0.42 => id,
            _ => self.next + 1,
        };
        let v = f.v.clone();
        self.learn(f.person, &v);
    }
}
fn cosine(a: &[f32], b: &[i8]) -> f32 {
    let (mut d, mut na, mut nb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let y = *y as f32;
        d += x * y;
        na += x * x;
        nb += y * y;
    }
    d / (na.sqrt() * nb.sqrt()).max(1e-6)
}

// ------------------------------------------------------------------------- subject
/// Mask of the main subject, 320 x 320, 0..=255.
pub fn subject(img: &Image) -> Result<Image> {
    // Two seconds of work: never run two at once.
    static ONE: Mutex<()> = Mutex::new(());
    let _g = ONE.lock();
    let s = img.resized(320, 320);
    let max = s.px.chunks_exact(4).flat_map(|p| &p[..3]).copied().max().unwrap_or(255).max(1) as f32;
    let out = subject_net()?.run(tvec!(input(&s, |p, i| (p[i] / max - MEAN[i]) / STD[i])))?;
    let v = out[0].to_array_view::<f32>()?;
    let (lo, hi) = v.iter().fold((f32::MAX, f32::MIN), |a, x| (a.0.min(*x), a.1.max(*x)));
    let k = 1.0 / (hi - lo).max(1e-4);
    let px = v.iter().flat_map(|x| { let m = (((x - lo) * k - 0.5) * 1.6 + 0.5).clamp(0.0, 1.0); [(m * 255.0) as u8; 4] }).collect();
    Ok(Image { w: 320, h: 320, px })
}

/// Cuts the subject out: transparent background, cropped to its bounds.
pub fn cut_out(img: &Image) -> Result<Image> {
    let m = subject(img)?;
    let mut out = img.clone();
    let (mut x0, mut y0, mut x1, mut y1) = (img.w, img.h, 0, 0);
    for y in 0..img.h {
        let fy = ((y as f32 + 0.5) / img.h as f32 * 320.0 - 0.5).clamp(0.0, 318.99);
        for x in 0..img.w {
            let fx = ((x as f32 + 0.5) / img.w as f32 * 320.0 - 0.5).clamp(0.0, 318.99);
            let at = |x: usize, y: usize| m.px[(y * 320 + x) * 4] as f32;
            let (xi, yi, tx, ty) = (fx as usize, fy as usize, fx.fract(), fy.fract());
            let a = (at(xi, yi) * (1.0 - tx) + at(xi + 1, yi) * tx) * (1.0 - ty) + (at(xi, yi + 1) * (1.0 - tx) + at(xi + 1, yi + 1) * tx) * ty;
            let p = &mut out.px[((y * img.w + x) * 4) as usize..][..4];
            p[3] = a as u8;
            if a > 40.0 {
                (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
            }
        }
    }
    anyhow::ensure!(x1 > x0 && y1 > y0, "no subject");
    Ok(out.crop(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

// ------------------------------------------------------------------------ analysis
/// Difference hash: 64 bits that survive rescaling and recompression.
pub fn hash(img: &Image) -> u64 {
    let s = img.resized(9, 8);
    let l = |x: usize, y: usize| luma8(&s.px[(y * 9 + x) * 4..]);
    let mut h = 0;
    for y in 0..8 {
        for x in 0..8 {
            h = h << 1 | (l(x, y) > l(x + 1, y)) as u64;
        }
    }
    h
}
fn sharpness(img: &Image) -> f32 {
    let s = img.fit_within(320);
    let l: Vec<f32> = s.px.chunks_exact(4).map(luma8).collect();
    let w = s.w as usize;
    let (mut v, mut n) = (0.0, 0.0);
    for y in 1..(s.h as usize).saturating_sub(1) {
        for x in 1..w.saturating_sub(1) {
            let i = y * w + x;
            v += (4.0 * l[i] - l[i - 1] - l[i + 1] - l[i - w] - l[i + w]).powi(2);
            n += 1.0;
        }
    }
    (v / f32::max(n, 1.0)).sqrt() * 8.0
}
fn paper(img: &Image) -> bool {
    let s = img.resized(96, 96);
    let mut white = 0;
    let mut edges = 0;
    for (i, p) in s.px.chunks_exact(4).enumerate() {
        let (mx, mn) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        white += (mn > 150 && mx - mn < 34) as u32;
        if i % 96 > 0 {
            edges += ((luma8(p) - luma8(&s.px[(i - 1) * 4..])).abs() > 0.07) as u32;
        }
    }
    white > 5500 && edges > 900
}

pub fn analyse(img: &Image) -> Facts {
    let mut f = Facts { hash: hash(img), sharp: sharpness(img), doc: paper(img), ..Default::default() };
    match labels(img) {
        Ok(l) => f.labels = l,
        Err(e) => log::warn!("labels: {e:?}"),
    }
    f.labels.extend(sky(img));
    match faces(img) {
        Ok(v) => f.faces = v,
        Err(e) => log::warn!("faces: {e:?}"),
    }
    f
}

// -------------------------------------------------------------------------- places
/// Nearest town, from an offline table (GeoNames). Returns "Town, Region".
pub fn place(lat: f32, lon: f32) -> Option<String> {
    static P: OnceLock<Vec<(i16, i16, &'static str, &'static str)>> = OnceLock::new();
    let t = P.get_or_init(|| {
        include_str!("../../../../assets/places.tsv").lines().filter_map(|l| {
            let mut i = l.split('\t');
            Some((i.next()?.parse().ok()?, i.next()?.parse().ok()?, i.next()?, i.next()?))
        }).collect()
    });
    let y = (lat * 100.0) as i16;
    let lo = t.partition_point(|p| p.0 < y.saturating_sub(60));
    let hi = t.partition_point(|p| p.0 <= y.saturating_add(60));
    let best = t[lo..hi].iter().map(|p| (crate::library::km((lat, lon), (p.0 as f32 / 100.0, p.1 as f32 / 100.0)), p)).min_by(|a, b| a.0.total_cmp(&b.0))?;
    (best.0 < 60.0).then(|| if best.1.3.is_empty() || best.1.3 == best.1.2 { best.1.2.to_owned() } else { format!("{}, {}", best.1.2, best.1.3) })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn places_resolve_offline() {
        assert!(place(-6.2, 106.82).unwrap().contains("Jakarta"));
        assert!(place(48.85, 2.35).is_some());
        assert_eq!(place(0.0, -140.0), None); // open ocean
    }
    #[test]
    fn hash_survives_rescale() {
        let img = Image { w: 90, h: 80, px: (0..7200u32).flat_map(|i| { let v = ((i % 90) * (i / 90) * 7 % 251) as u8; [v / 2 + (i % 90) as u8, v, 99, 255] }).collect() };
        assert!((hash(&img) ^ hash(&img.resized(270, 240))).count_ones() <= 4);
    }
    #[test]
    fn same_vector_is_same_person() {
        let mut p = People::default();
        let face = |s: i32| Face { r: [0.0; 4], person: 0, v: (0..128).map(|i| (((i * s) % 37) - 18) as i8).collect() };
        let (mut a, mut b, mut c) = (face(5), face(5), face(11));
        p.assign(&mut a);
        p.assign(&mut b);
        p.assign(&mut c);
        assert_eq!(a.person, b.person);
        assert_ne!(a.person, c.person);
    }
}
