//! Light beyond white. A photo keeps its ordinary picture; a gain map says how much brighter
//! each part becomes on a screen that can show it (Ultra HDR, ISO 21496-1).
use crate::gfx::{Image, half};
use anyhow::{Context, Result, ensure};

/// Stops of extra light, upright, usually smaller than the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Gain {
    pub w: u32,
    pub h: u32,
    /// Four half floats per pixel: red, green and blue in stops.
    pub px: Vec<[u16; 4]>,
    /// Added to the picture and to the result, against trouble near black.
    pub off: [f32; 2],
    /// Room above white in stops: from where on the map counts, and where it counts fully.
    pub cap: [f32; 2],
}

/// How a stored map turns into stops, for each colour.
#[derive(Clone, Debug, PartialEq)]
pub struct Scale {
    pub min: [f32; 3],
    pub max: [f32; 3],
    pub gamma: [f32; 3],
    pub off: [f32; 2],
    pub cap: [f32; 2],
}
impl Default for Scale {
    fn default() -> Self {
        Scale { min: [0.0; 3], max: [1.0; 3], gamma: [1.0; 3], off: [1.0 / 64.0; 2], cap: [0.0, 1.0] }
    }
}
impl Scale {
    fn sound(&self) -> bool {
        let all = self.min.iter().chain(&self.max).chain(&self.gamma).chain(&self.off).chain(&self.cap);
        all.clone().all(|v| v.is_finite() && v.abs() < 64.0) && self.gamma.iter().all(|g| *g > 0.0) && self.cap[1] > self.cap[0] && (0..3).all(|i| self.max[i] >= self.min[i])
    }
}

fn find(b: &[u8], n: &[u8]) -> Option<usize> {
    b.windows(n.len()).position(|w| w == n)
}
/// A value in an XML note: in an attribute, or in an element of its own (one or three numbers).
fn numbers(x: &str, k: &str) -> Option<Vec<f32>> {
    x.match_indices(k).find_map(|(i, _)| {
        let t = x[i + k.len()..].trim_start();
        let v: Vec<f32> = match t.as_bytes().first()? {
            b'=' => vec![t[1..].trim_start().get(1..)?.split(['"', '\'']).next()?.trim().parse().ok()?],
            b'>' => {
                let end = t.find(&format!("</hdrgm:{}", k.trim_start_matches("hdrgm:")))?;
                t[1..end].split(['<', '>']).filter_map(|p| p.trim().parse().ok()).collect()
            }
            _ => return None,
        };
        (!v.is_empty()).then_some(v)
    })
}
fn from_xmp(d: &[u8]) -> Option<Scale> {
    let a = find(d, b"<x:xmpmeta")?;
    let x = &d[a..];
    let x = String::from_utf8_lossy(&x[..find(x, b"</x:xmpmeta")?]);
    let three = |k: &str, or: f32| numbers(&x, k).map_or([or; 3], |v| if v.len() >= 3 { [v[0], v[1], v[2]] } else { [v[0]; 3] });
    let one = |k: &str| numbers(&x, k).map(|v| v[0]);
    // Without a maximum it is some other note.
    numbers(&x, "hdrgm:GainMapMax")?;
    if x.contains("BaseRenditionIsHDR=\"True\"") {
        return None;
    }
    let max = three("hdrgm:GainMapMax", 1.0);
    Some(Scale {
        min: three("hdrgm:GainMapMin", 0.0),
        max,
        gamma: three("hdrgm:Gamma", 1.0),
        off: [three("hdrgm:OffsetSDR", 1.0 / 64.0)[1], three("hdrgm:OffsetHDR", 1.0 / 64.0)[1]],
        cap: [one("hdrgm:HDRCapacityMin").unwrap_or(0.0), one("hdrgm:HDRCapacityMax").unwrap_or(max[1])],
    })
}
const ISO: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";
fn from_iso(d: &[u8]) -> Option<Scale> {
    let mut i = 0;
    let mut u32_ = |signed: bool| -> Option<f64> {
        let v = u32::from_be_bytes(d.get(5 + i..9 + i)?.try_into().ok()?);
        i += 4;
        Some(if signed { v as i32 as f64 } else { v as f64 })
    };
    if d.get(..2)? != [0, 0] {
        return None; // needs a newer reader
    }
    let flags = *d.get(4)?;
    // Bit 2: the stored picture is the HDR one.
    if flags & 4 != 0 {
        return None;
    }
    let common = if flags & 8 != 0 { Some(u32_(false)?) } else { None };
    let mut ratio = |signed: bool| -> Option<f32> {
        let n = u32_(signed)?;
        let d = match common {
            Some(c) => c,
            None => u32_(false)?,
        };
        (d != 0.0).then_some((n / d) as f32)
    };
    let mut s = Scale { cap: [ratio(false)?, ratio(false)?], ..Default::default() };
    let n = if flags & 0x80 != 0 { 3 } else { 1 };
    for c in 0..n {
        (s.min[c], s.max[c], s.gamma[c]) = (ratio(true)?, ratio(true)?, ratio(false)?);
        let off = [ratio(true)?, ratio(true)?];
        if c == 0 || c == 1 {
            s.off = off;
        }
    }
    if n == 1 {
        (s.min, s.max, s.gamma) = ([s.min[0]; 3], [s.max[0]; 3], [s.gamma[0]; 3]);
    }
    Some(s)
}

/// The pieces of a JPEG before its picture data: marker, and where its content lies.
fn segments(d: &[u8]) -> Vec<(u8, std::ops::Range<usize>)> {
    let mut v = vec![];
    let mut i = 2;
    if d.get(..2) != Some(&[0xFF, 0xD8]) {
        return v;
    }
    while let Some(&[0xFF, m, a, b]) = d.get(i..i + 4) {
        let n = u16::from_be_bytes([a, b]) as usize;
        if m == 0xDA || n < 2 || i + 2 + n > d.len() {
            break;
        }
        v.push((m, i + 4..i + 2 + n));
        i += 2 + n;
    }
    v
}
/// The pictures behind the first one, as the multi-picture note lists them.
fn others(d: &[u8]) -> Vec<&[u8]> {
    let Some(at) = segments(d).into_iter().find(|s| s.0 == 0xE2 && d[s.1.clone()].starts_with(b"MPF\0")).map(|s| s.1.start + 4) else { return vec![] };
    let t = &d[at..];
    let le = t.starts_with(b"II");
    let n16 = |p: usize| t.get(p..p + 2).map(|b| if le { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) } as usize);
    let n32 = |p: usize| t.get(p..p + 4).map(|b| { let b = [b[0], b[1], b[2], b[3]]; if le { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } } as usize);
    let list = || -> Option<Vec<&[u8]>> {
        let ifd = n32(4)?;
        for k in 0..n16(ifd)? {
            let e = ifd + 2 + k * 12;
            if n16(e)? == 0xB002 {
                let (count, from) = (n32(e + 4)? / 16, n32(e + 8)?);
                return Some((1..count.min(16)).filter_map(|i| {
                    let (len, off) = (n32(from + i * 16 + 4)?, n32(from + i * 16 + 8)?);
                    d.get(at.checked_add(off)?..at.checked_add(off)?.checked_add(len)?)
                }).filter(|p| p.starts_with(&[0xFF, 0xD8])).collect());
            }
        }
        None
    };
    list().unwrap_or_default()
}

impl Gain {
    /// From stored values, 0..1 for each colour.
    pub fn new(i: &Image, s: &Scale) -> Option<Self> {
        if !s.sound() || i.w == 0 || i.h == 0 {
            return None;
        }
        let lut: [Vec<u16>; 3] = std::array::from_fn(|c| (0..256).map(|v| half(s.min[c] + (s.max[c] - s.min[c]) * (v as f32 / 255.0).powf(1.0 / s.gamma[c]))).collect());
        let px = i.px.chunks_exact(4).map(|p| [lut[0][p[0] as usize], lut[1][p[1] as usize], lut[2][p[2] as usize], 0]).collect();
        Some(Gain { w: i.w, h: i.h, px, off: s.off, cap: s.cap })
    }
    /// The map inside a JPEG file, turned upright like the picture itself.
    pub fn read(d: &[u8]) -> Option<Self> {
        let turn = crate::meta::orientation(d);
        others(d).into_iter().find_map(|p| {
            let seg = segments(p);
            let iso = seg.iter().filter(|s| s.0 == 0xE2).find_map(|s| from_iso(p[s.1.clone()].strip_prefix(ISO)?));
            let s = iso.or_else(|| seg.iter().filter(|s| s.0 == 0xE1).find_map(|s| from_xmp(&p[s.1.clone()])))?;
            let i = crate::meta::unjpeg(p).ok()?;
            Gain::new(&turned(i, turn), &s)
        })
    }
    /// The map of the picture once `op` has changed its pixels. What was painted anew shines
    /// like the things around it.
    pub fn after(self, op: &crate::edit::PixelOp) -> Option<Self> {
        use crate::edit::PixelOp;
        let get = |p: &[u16; 4], k: f32| { let v = |i: usize| crate::gfx::unhalf(p[i]) * k; [v(0), v(1), v(2), k] };
        let (w, h, v) = match op {
            PixelOp::Heal(s) => {
                let m = crate::edit::heal_mask(s, self.w, self.h);
                (self.w, self.h, self.px.iter().zip(&m).map(|(p, m)| get(p, (*m == 0) as u8 as f32)).collect::<Vec<_>>())
            }
            PixelOp::Extend(by) => {
                let side = |k: f32, n: u32| (k.max(0.0) * n as f32).round() as u32;
                let [l, t, r, b] = [side(by[0], self.w), side(by[1], self.h), side(by[2], self.w), side(by[3], self.h)];
                let (w, h) = (self.w + l + r, self.h + t + b);
                let mut v = vec![[0.0; 4]; (w * h) as usize];
                for y in 0..self.h {
                    for x in 0..self.w {
                        v[((y + t) * w + x + l) as usize] = get(&self.px[(y * self.w + x) as usize], 1.0);
                    }
                }
                (w, h, v)
            }
            // Everything moved by its own distance.
            PixelOp::Reframe(_) => return None,
        };
        let px = closed(v, w as usize, h as usize).into_iter().map(|p| [half(p[0]), half(p[1]), half(p[2]), 0]).collect();
        Some(Gain { w, h, px, ..self })
    }
    /// How much of the map a screen with `room` times the light of white can show.
    pub fn weight(&self, room: f32) -> f32 {
        weight(self.cap, room)
    }
    /// The brightest it wants to be, as a multiple of white.
    pub fn peak(&self) -> f32 {
        self.cap[1].exp2()
    }
}

pub fn weight(cap: [f32; 2], room: f32) -> f32 {
    ((room.max(1.0).log2() - cap[0]) / (cap[1] - cap[0]).max(1e-3)).clamp(0.0, 1.0)
}

/// Closes holes (weight 0 in the last value) with what surrounds them, coarse to fine.
fn closed(mut v: Vec<[f32; 4]>, w: usize, h: usize) -> Vec<[f32; 4]> {
    if v.iter().all(|p| p[3] > 0.0) || (w == 1 && h == 1) {
        return v;
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut c = vec![[0.0f32; 4]; cw * ch];
    for y in 0..h {
        for x in 0..w {
            (0..4).for_each(|i| c[y / 2 * cw + x / 2][i] += v[y * w + x][i]);
        }
    }
    c.iter_mut().filter(|p| p[3] > 0.0).for_each(|p| *p = p.map(|q| q / p[3]));
    let c = closed(c, cw, ch);
    for y in 0..h {
        for x in 0..w {
            if v[y * w + x][3] == 0.0 {
                // Between the four nearest, so no steps show.
                let near = |a: usize, n: usize| (a / 2, if a % 2 == 1 { (a / 2 + 1).min(n - 1) } else { (a / 2).saturating_sub(1) });
                let ((x0, x1), (y0, y1)) = (near(x, cw), near(y, ch));
                let p = |x: usize, y: usize| c[y * cw + x];
                let (a, b, d, e) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
                v[y * w + x] = std::array::from_fn(|i| a[i] * 0.5625 + (b[i] + d[i]) * 0.1875 + e[i] * 0.0625);
            }
        }
    }
    v
}

/// Undoes the way the camera was held (EXIF orientation 1..8).
pub fn turned(i: Image, o: u8) -> Image {
    if !(2..=8).contains(&o) {
        return i;
    }
    let (w, h) = (i.w as usize, i.h as usize);
    let (ow, oh) = if o > 4 { (h, w) } else { (w, h) };
    let mut px = Vec::with_capacity(i.px.len());
    for y in 0..oh {
        for x in 0..ow {
            let (sx, sy) = match o {
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (y, h - 1 - x),
                7 => (w - 1 - y, h - 1 - x),
                _ => (w - 1 - y, x),
            };
            px.extend_from_slice(&i.px[(sy * w + sx) * 4..][..4]);
        }
    }
    Image { w: ow as u32, h: oh as u32, px }
}

/// A new map: its picture, and how many stops full white in it stands for.
pub struct Map {
    pub img: Image,
    pub stops: f32,
}

const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
fn xmp(body: &str) -> Vec<u8> {
    [XMP, b"<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">", body.as_bytes(), b"</rdf:RDF></x:xmpmeta>"].concat()
}
/// The map as a JPEG of its own, described twice: for Android 14 and by the ISO standard.
fn map_jpeg(m: &Map) -> Result<Vec<u8>> {
    use jpeg_encoder::{ColorType, Encoder};
    let s = m.stops;
    let note = xmp(&format!("<rdf:Description rdf:about=\"\" xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\" hdrgm:GainMapMin=\"0\" hdrgm:GainMapMax=\"{s:.6}\" hdrgm:Gamma=\"1\" hdrgm:OffsetSDR=\"0.015625\" hdrgm:OffsetHDR=\"0.015625\" hdrgm:HDRCapacityMin=\"0\" hdrgm:HDRCapacityMax=\"{s:.6}\" hdrgm:BaseRenditionIsHDR=\"False\"/>"));
    let mut iso = ISO.to_vec();
    iso.extend([0, 0, 0, 0, 0x40]);
    let full = (s * 100_000.0) as u32;
    // Room without and with the map; then minimum, maximum, gamma and both offsets.
    for v in [0, 1, full, 100_000, 0, 1, full, 100_000, 1, 1, 1, 64, 1, 64] {
        iso.extend(v.to_be_bytes());
    }
    let mut out = vec![];
    let mut e = Encoder::new(&mut out, 92);
    e.add_app_segment(1, &note)?;
    e.add_app_segment(2, &iso)?;
    let grey: Vec<u8> = m.img.px.chunks_exact(4).map(|p| p[0]).collect();
    e.encode(&grey, m.img.w as u16, m.img.h as u16, ColorType::Luma)?;
    Ok(out)
}

/// Turns a finished JPEG into a Live Photo without touching its picture: the note goes in
/// front, the video behind.
pub fn attach(jpeg: &[u8], film: &[u8], us: i64) -> Result<Vec<u8>> {
    ensure!(jpeg.starts_with(&[0xFF, 0xD8]), "not a JPEG");
    let note = xmp(&format!(
        "<rdf:Description rdf:about=\"\" xmlns:Container=\"http://ns.google.com/photos/1.0/container/\" xmlns:Item=\"http://ns.google.com/photos/1.0/container/item/\" xmlns:GCamera=\"http://ns.google.com/photos/1.0/camera/\" GCamera:MotionPhoto=\"1\" GCamera:MotionPhotoVersion=\"1\" GCamera:MotionPhotoPresentationTimestampUs=\"{us}\"><Container:Directory><rdf:Seq><rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"image/jpeg\" Item:Semantic=\"Primary\" Item:Padding=\"0\"/></rdf:li><rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"video/mp4\" Item:Semantic=\"MotionPhoto\" Item:Length=\"{}\" Item:Padding=\"0\"/></rdf:li></rdf:Seq></Container:Directory></rdf:Description>",
        film.len()
    ));
    // Behind the camera data, which readers expect first; another note of this kind goes.
    let mut at = 2;
    let mut out = jpeg[..2].to_vec();
    while let Some([0xFF, m @ (0xE0 | 0xE1), a, b]) = jpeg.get(at..at + 4) {
        let end = at + 2 + u16::from_be_bytes([*a, *b]) as usize;
        let Some(s) = jpeg.get(at..end) else { break };
        if *m == 0xE1 && !s[4..].starts_with(b"Exif") {
            at = end;
            continue;
        }
        out.extend_from_slice(s);
        at = end;
    }
    out.extend([0xFF, 0xE1]);
    out.extend((note.len() as u16 + 2).to_be_bytes());
    out.extend_from_slice(&note);
    out.extend_from_slice(&jpeg[at..]);
    out.extend_from_slice(film);
    Ok(out)
}

/// One file with everything: the picture, its camera data, its light beyond white and the
/// video that makes it a Live Photo (and at which microsecond of it the picture was taken).
pub fn file(img: &Image, exif: Option<&[u8]>, map: Option<&Map>, film: Option<(&[u8], i64)>, quality: u8) -> Result<Vec<u8>> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    if map.is_none() && film.is_none() {
        return crate::meta::jpeg(img, quality, exif);
    }
    ensure!(img.w <= 65_535 && img.h <= 65_535, "too large for JPEG");
    let map = map.map(map_jpeg).transpose()?;
    let item = |mime: &str, what: &str, len: usize| format!("<rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"{mime}\" Item:Semantic=\"{what}\" Item:Length=\"{len}\" Item:Padding=\"0\"/></rdf:li>");
    let mut items = item("image/jpeg", "Primary", 0).replace(" Item:Length=\"0\"", "");
    let mut about = String::new();
    if let Some(m) = &map {
        items += &item("image/jpeg", "GainMap", m.len());
        about += " xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\"";
    }
    if let Some((f, us)) = film {
        items += &item("video/mp4", "MotionPhoto", f.len());
        about += &format!(" xmlns:GCamera=\"http://ns.google.com/photos/1.0/camera/\" GCamera:MotionPhoto=\"1\" GCamera:MotionPhotoVersion=\"1\" GCamera:MotionPhotoPresentationTimestampUs=\"{us}\"");
    }
    let note = xmp(&format!("<rdf:Description rdf:about=\"\" xmlns:Container=\"http://ns.google.com/photos/1.0/container/\" xmlns:Item=\"http://ns.google.com/photos/1.0/container/item/\"{about}><Container:Directory><rdf:Seq>{items}</rdf:Seq></Container:Directory></rdf:Description>"));
    let mut out = Vec::with_capacity(img.px.len() / 6);
    let mut e = Encoder::new(&mut out, quality);
    e.set_sampling_factor(SamplingFactor::F_1_1);
    if let Some(x) = exif {
        e.add_app_segment(1, x)?;
    }
    e.add_app_segment(1, &note)?;
    if map.is_some() {
        e.add_app_segment(2, &[ISO, &[0, 0, 0, 0]].concat())?;
        // Two pictures; their sizes are filled in below.
        let mut mpf = b"MPF\0II*\0\x08\0\0\0\x03\0".to_vec();
        for (tag, kind, n, v) in [(0xB000u16, 7u16, 4u32, u32::from_le_bytes(*b"0100")), (0xB001, 4, 1, 2), (0xB002, 7, 32, 50)] {
            mpf.extend(tag.to_le_bytes());
            mpf.extend(kind.to_le_bytes());
            mpf.extend(n.to_le_bytes());
            mpf.extend(v.to_le_bytes());
        }
        mpf.extend([0; 36]);
        e.add_app_segment(2, &mpf)?;
    }
    e.encode(&img.px, img.w as u16, img.h as u16, ColorType::Rgba)?;
    if let Some(m) = &map {
        let at = segments(&out).into_iter().find(|s| s.0 == 0xE2 && out[s.1.clone()].starts_with(b"MPF\0")).context("no place for the map")?.1.start + 4;
        let len = out.len();
        // Kind (the first is the main picture), size, distance from the start of this note.
        for (k, v) in [0x0003_0000, len as u32, 0, 0, 0, m.len() as u32, (len - at) as u32, 0].into_iter().enumerate() {
            out[at + 50 + k * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(m);
    }
    if let Some((f, _)) = film {
        out.extend_from_slice(f);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn picture(w: u32, h: u32, f: impl Fn(u32, u32) -> u8) -> Image {
        Image { w, h, px: (0..w * h).flat_map(|i| { let v = f(i % w, i / w); [v, v, v, 255] }).collect() }
    }
    #[test]
    fn a_file_carries_light_and_motion() {
        let img = picture(64, 48, |x, _| (x * 4) as u8);
        let map = Map { img: picture(32, 24, |x, _| if x < 16 { 0 } else { 255 }), stops: 2.5 };
        let film = b"\0\0\0\x18ftypisom and the rest".to_vec();
        let d = file(&img, None, Some(&map), Some((&film, 700_000)), 95).unwrap();
        // The motion is found from the end, as other apps do.
        let back = crate::meta::motion(&d).unwrap() as usize;
        assert_eq!(&d[d.len() - back..], &film[..]);
        let g = Gain::read(&d).unwrap();
        assert_eq!((g.w, g.h, g.cap), (32, 24, [0.0, 2.5]));
        assert!(g.px[2][0] < half(0.05) && g.px[30][1] >= half(2.45));
        assert_eq!((g.weight(1.0), g.weight(8.0)), (0.0, 1.0));
        assert!((g.weight(2.0) - 0.4).abs() < 1e-3);
        // Every reader still sees an ordinary picture.
        let p = crate::meta::unjpeg(&d).unwrap();
        assert_eq!((p.w, p.h), (64, 48));
        // Both descriptions say the same.
        let m = map_jpeg(&map).unwrap();
        let s = segments(&m);
        let x = from_xmp(&m[s.iter().find(|s| s.0 == 0xE1).unwrap().1.clone()]).unwrap();
        let i = from_iso(m[s.iter().find(|s| s.0 == 0xE2).unwrap().1.clone()].strip_prefix(ISO).unwrap()).unwrap();
        assert!((x.max[0] - i.max[0]).abs() < 1e-4 && x.cap == i.cap && x.off == i.off && x.gamma == i.gamma);
    }
    #[test]
    fn a_finished_picture_takes_a_film() {
        let img = picture(64, 48, |x, _| (x * 4) as u8);
        let plain = crate::meta::jpeg(&img, 90, None).unwrap();
        let film = b"\0\0\0\x18ftypisom and the rest".to_vec();
        let d = attach(&plain, &film, 5).unwrap();
        assert_eq!(crate::meta::motion(&d), Some(film.len() as u64));
        assert_eq!(crate::meta::unjpeg(&d).unwrap().px, crate::meta::unjpeg(&plain).unwrap().px);
        for n in 0..plain.len().min(400) {
            let _ = attach(&plain[..n], &film, 5);
        }
    }
    #[test]
    fn notes_of_other_cameras_are_understood() {
        let x = b"<x:xmpmeta><hdrgm:GainMapMax><rdf:Seq><rdf:li>3.1</rdf:li><rdf:li>2.9</rdf:li><rdf:li>3</rdf:li></rdf:Seq></hdrgm:GainMapMax><hdrgm:GainMapMin>-0.5</hdrgm:GainMapMin><a hdrgm:HDRCapacityMax='3.5'/></x:xmpmeta>";
        let s = from_xmp(x).unwrap();
        assert_eq!((s.max, s.min, s.cap), ([3.1, 2.9, 3.0], [-0.5; 3], [0.0, 3.5]));
        assert!(from_xmp(b"<x:xmpmeta><a b='1'/></x:xmpmeta>").is_none());
        // Damaged files give nothing, and never a crash.
        let img = picture(16, 16, |_, _| 9);
        let d = file(&img, None, Some(&Map { img: img.clone(), stops: 1.0 }), None, 95).unwrap();
        for n in (0..d.len()).step_by(7) {
            let _ = Gain::read(&d[..n]);
            let mut b = d.clone();
            b[n] ^= 0x5A;
            let _ = Gain::read(&b);
        }
    }
    #[test]
    fn holes_close_with_their_surroundings() {
        use crate::edit::{PixelOp, Stroke};
        let g = Gain { w: 40, h: 30, px: (0..1200).map(|i| [if i % 40 > 17 && i % 40 < 22 { half(3.0) } else { half(1.0) }; 4]).collect(), off: [0.0; 2], cap: [0.0, 3.0] };
        let s = Stroke { tool: 3, color: [0.0; 4], width: 0.3, pts: vec![[0.5, -0.2], [0.5, 1.2]] };
        let h = g.clone().after(&PixelOp::Heal(s)).unwrap();
        assert!(h.px.iter().all(|p| (crate::gfx::unhalf(p[0]) - 1.0).abs() < 0.01), "the light went with the thing");
        let e = g.clone().after(&PixelOp::Extend([0.5, 0.0, 0.0, 0.0])).unwrap();
        assert_eq!((e.w, e.h), (60, 30));
        assert!((crate::gfx::unhalf(e.px[3][1]) - 1.0).abs() < 0.01);
        assert!(g.after(&PixelOp::Reframe([0.1; 3])).is_none());
    }
    #[test]
    fn pictures_turn_upright() {
        // Corner values of a 3x2 picture.
        let i = picture(3, 2, |x, y| (y * 3 + x) as u8);
        let v = |o: u8| turned(i.clone(), o).px.chunks(4).map(|p| p[0]).collect::<Vec<_>>();
        assert_eq!(v(1), [0, 1, 2, 3, 4, 5]);
        assert_eq!(v(3), [5, 4, 3, 2, 1, 0]);
        assert_eq!(v(6), [3, 0, 4, 1, 5, 2]);
        assert_eq!(v(8), [2, 5, 1, 4, 0, 3]);
    }
}
