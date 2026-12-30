//! Camera metadata: reading it, and carrying it over to edited copies.
use exif::{In, Reader, Tag, Value};
use std::io::Cursor;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Meta {
    /// When it was taken, in the local time of the place, as if that were UTC.
    pub taken: Option<i64>,
    pub camera: String,
    pub lens: String,
    pub iso: String,
    pub focal: String,
    pub ev: String,
    pub aperture: String,
    pub shutter: String,
    pub geo: Option<(f32, f32)>,
    /// How many bytes before the end of the file the video of a Live Photo begins.
    pub motion: Option<u64>,
}

/// Keeps whatever is readable: phones often write slightly broken thumbnail directories.
fn parse(head: &[u8]) -> Option<exif::Exif> {
    let mut r = Reader::new();
    r.continue_on_error(true);
    r.read_from_container(&mut Cursor::new(head)).or_else(|e| e.distill_partial_result(|_| ())).ok()
}

/// The XML note of a picture.
fn note(head: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
    let find = |b: &[u8], n: &[u8]| b.windows(n.len()).position(|w| w == n);
    let x = &head[find(head, b"<x:xmpmeta")?..];
    Some(String::from_utf8_lossy(&x[..find(x, b"</x:xmpmeta").unwrap_or(x.len())]))
}
/// A value stands in an attribute or in an element of its own.
fn value<'a>(x: &'a str, k: &str) -> Option<&'a str> {
    x.match_indices(k).find_map(|(i, _)| {
        let t = x[i + k.len()..].trim_start();
        match t.as_bytes().first()? {
            b'=' => t[1..].trim_start().get(1..)?.split(['"', '\'']).next(),
            b'>' => t[1..].split('<').next(),
            _ => None,
        }
    })
}
/// The moment of its video a Live Photo was taken at, in microseconds; -1 if nobody knows.
pub fn moment(head: &[u8]) -> i64 {
    note(head).and_then(|x| value(&x, "PresentationTimestampUs")?.trim().parse().ok()).unwrap_or(-1)
}
/// Live Photos of Android phones carry their video behind the picture, and say so in an XML note.
pub fn motion(head: &[u8]) -> Option<u64> {
    let x = note(head)?;
    let yes = |k: &str| value(&x, k).is_some_and(|v| v.trim() == "1");
    if yes(":MicroVideo") {
        return value(&x, ":MicroVideoOffset")?.trim().parse().ok().filter(|v| *v > 0);
    }
    if !yes(":MotionPhoto") {
        return None;
    }
    // The parts of the file in order. The video is one of them, usually the last.
    let mut left = None;
    for item in x.split("<rdf:li").skip(1) {
        let long: u64 = value(item, ":Length").and_then(|v| v.trim().parse().ok()).unwrap_or(0);
        if value(item, ":Semantic") == Some("MotionPhoto") {
            left = Some(long);
        } else if let Some(l) = &mut left {
            *l += long;
        }
    }
    left.filter(|v| *v > 0)
}

pub fn read(head: &[u8]) -> Meta {
    let motion = motion(head);
    let Some(e) = parse(head) else { return Meta { motion, ..Default::default() } };
    let text = |t: Tag| match e.get_field(t, In::PRIMARY).map(|f| &f.value) {
        Some(Value::Ascii(v)) => v.first().map(|b| String::from_utf8_lossy(b).trim_matches(['\0', ' ']).to_owned()).unwrap_or_default(),
        _ => String::new(),
    };
    let num = |t: Tag| match e.get_field(t, In::PRIMARY).map(|f| &f.value) {
        Some(Value::Rational(v)) => v.first().map(|r| r.to_f64()),
        Some(Value::SRational(v)) => v.first().map(|r| r.to_f64()),
        Some(v) => v.get_uint(0).map(|u| u as f64),
        None => None,
    }
    .filter(|v| v.is_finite());
    let geo = |t: Tag, r: Tag, neg: &str| -> Option<f32> {
        let Some(Value::Rational(v)) = e.get_field(t, In::PRIMARY).map(|f| &f.value) else { return None };
        let d = v.first()?.to_f64() + v.get(1).map_or(0.0, |m| m.to_f64() / 60.0) + v.get(2).map_or(0.0, |s| s.to_f64() / 3600.0);
        d.is_finite().then_some(if text(r) == neg { -d } else { d } as f32)
    };
    let (make, model) = (text(Tag::Make), text(Tag::Model));
    let camera = if make.is_empty() || model.to_lowercase().starts_with(&make.to_lowercase()) { model } else { format!("{make} {model}") };
    let place = geo(Tag::GPSLatitude, Tag::GPSLatitudeRef, "S").zip(geo(Tag::GPSLongitude, Tag::GPSLongitudeRef, "W"));
    let stamp = text(Tag::DateTimeOriginal);
    let n: Vec<i64> = stamp.split([':', ' ', '-']).filter_map(|p| p.trim().parse().ok()).collect();
    let taken = match n[..] {
        [y, m, d, h, i, s] if (1970..2200).contains(&y) && (1..=12).contains(&m) && (1..=31).contains(&d) && h < 24 && i < 60 && s < 61 => Some(((crate::util::days(y, m, d) * 24 + h) * 60 + i) * 60_000 + s * 1000),
        _ => None,
    };
    Meta {
        motion,
        taken,
        camera,
        lens: text(Tag::LensModel),
        iso: num(Tag::PhotographicSensitivity).map(|v| format!("ISO {v:.0}")).unwrap_or_default(),
        focal: num(Tag::FocalLengthIn35mmFilm).filter(|v| *v > 0.0).or(num(Tag::FocalLength)).map(|v| format!("{v:.0} mm")).unwrap_or_default(),
        ev: num(Tag::ExposureBiasValue).map(|v| format!("{} ev", (v * 10.0).round() / 10.0 + 0.0)).unwrap_or_default(),
        aperture: num(Tag::FNumber).map(|v| format!("ƒ{}", (v * 100.0).round() / 100.0)).unwrap_or_default(),
        shutter: num(Tag::ExposureTime).filter(|v| *v > 0.0).map(|v| if v < 0.4 { format!("1/{:.0} s", 1.0 / v) } else { format!("{v:.1} s") }).unwrap_or_default(),
        // Some cameras write 0, 0 when they have no fix.
        geo: place.filter(|g| g.0.abs() <= 90.0 && g.1.abs() <= 180.0 && *g != (0.0, 0.0)),
    }
}

/// How the camera was held: 1 is upright.
pub fn orientation(head: &[u8]) -> u8 {
    // The note stands at the start; no need to hand the whole file over.
    parse(&head[..head.len().min(256 << 10)]).and_then(|e| e.get_field(Tag::Orientation, In::PRIMARY)?.value.get_uint(0)).filter(|o| (1..=8).contains(o)).unwrap_or(1) as u8
}

/// The original's EXIF block, made to fit an upright, edited copy: orientation reset, old thumbnail dropped.
pub fn exif_for_copy(head: &[u8]) -> Option<Vec<u8>> {
    let e = parse(head)?;
    let mut b = e.buf().to_vec();
    if b.len() < 14 || b.len() > 65_000 {
        return None;
    }
    let le = &b[..2] == b"II";
    let u16_at = |b: &[u8], p: usize| -> Option<u16> { let v = b.get(p..p + 2)?.try_into().ok()?; Some(if le { u16::from_le_bytes(v) } else { u16::from_be_bytes(v) }) };
    let u32_at = |b: &[u8], p: usize| -> Option<u32> { let v = b.get(p..p + 4)?.try_into().ok()?; Some(if le { u32::from_le_bytes(v) } else { u32::from_be_bytes(v) }) };
    let ifd = u32_at(&b, 4)? as usize;
    let n = u16_at(&b, ifd)? as usize;
    for i in 0..n {
        let p = ifd + 2 + i * 12;
        if u16_at(&b, p)? == 0x0112 {
            let one = if le { 1u16.to_le_bytes() } else { 1u16.to_be_bytes() };
            b.get_mut(p + 8..p + 10)?.copy_from_slice(&one);
        }
    }
    let next = ifd + 2 + n * 12;
    b.get_mut(next..next + 4)?.fill(0);
    let mut out = b"Exif\0\0".to_vec();
    out.extend(b);
    Some(out)
}

pub fn jpeg(img: &crate::gfx::Image, quality: u8, exif: Option<&[u8]>) -> anyhow::Result<Vec<u8>> {
    use jpeg_encoder::{ColorType, Encoder, SamplingFactor};
    anyhow::ensure!(img.w <= 65_535 && img.h <= 65_535, "too large for JPEG");
    let mut out = Vec::with_capacity(img.px.len() / 6);
    let mut e = Encoder::new(&mut out, quality);
    e.set_sampling_factor(if quality >= 92 { SamplingFactor::F_1_1 } else { SamplingFactor::F_2_2 });
    if let Some(x) = exif {
        e.add_app_segment(1, x)?;
    }
    e.encode(&img.px, img.w as u16, img.h as u16, ColorType::Rgba)?;
    Ok(out)
}

pub fn unjpeg(d: &[u8]) -> anyhow::Result<crate::gfx::Image> {
    let i = image::load_from_memory(d)?.to_rgba8();
    Ok(crate::gfx::Image { w: i.width(), h: i.height(), px: i.into_raw() })
}
pub fn png(img: &crate::gfx::Image) -> anyhow::Result<Vec<u8>> {
    let mut p = tiny_skia::Pixmap::new(img.w, img.h).ok_or_else(|| anyhow::anyhow!("empty image"))?;
    for (d, s) in p.pixels_mut().iter_mut().zip(img.px.chunks_exact(4)) {
        *d = tiny_skia::ColorU8::from_rgba(s[0], s[1], s[2], s[3]).premultiply();
    }
    Ok(p.encode_png()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gfx::Image;
    /// Little-endian EXIF: orientation 6, GPS 6°12' S 106°48' E.
    fn sample() -> Vec<u8> {
        let mut b = b"II*\0\x08\0\0\0".to_vec();
        let ent = |b: &mut Vec<u8>, t: u16, ty: u16, n: u32, v: u32| {
            b.extend(t.to_le_bytes());
            b.extend(ty.to_le_bytes());
            b.extend(n.to_le_bytes());
            b.extend(v.to_le_bytes());
        };
        b.extend(2u16.to_le_bytes());
        ent(&mut b, 0x0112, 3, 1, 6);
        ent(&mut b, 0x8825, 4, 1, 38);
        b.extend(999u32.to_le_bytes()); // a thumbnail directory that must go
        assert_eq!(b.len(), 38);
        b.extend(4u16.to_le_bytes());
        ent(&mut b, 1, 2, 2, u32::from_le_bytes(*b"S\0\0\0"));
        ent(&mut b, 2, 5, 3, 92);
        ent(&mut b, 3, 2, 2, u32::from_le_bytes(*b"E\0\0\0"));
        ent(&mut b, 4, 5, 3, 116);
        b.extend(0u32.to_le_bytes());
        for v in [6u32, 1, 12, 1, 0, 1, 106, 1, 48, 1, 0, 1] {
            b.extend(v.to_le_bytes());
        }
        b
    }
    #[test]
    fn exif_survives_an_edit_and_turns_upright() {
        let img = Image { w: 16, h: 8, px: vec![128; 16 * 8 * 4] };
        let mut raw = b"Exif\0\0".to_vec();
        raw.extend(sample());
        let first = jpeg(&img, 90, Some(&raw)).unwrap();
        let g = read(&first).geo.unwrap();
        assert!((g.0 + 6.2).abs() < 1e-3 && (g.1 - 106.8).abs() < 1e-3);
        let copy = jpeg(&img, 95, exif_for_copy(&first).as_deref()).unwrap();
        assert_eq!(read(&copy).geo, Some(g));
        let e = Reader::new().read_from_container(&mut Cursor::new(&copy)).unwrap();
        assert_eq!(e.get_field(Tag::Orientation, In::PRIMARY).unwrap().value.get_uint(0), Some(1));
    }
    #[test]
    fn junk_is_not_metadata() {
        assert_eq!(read(b"not a picture"), Meta::default());
        assert!(exif_for_copy(&[]).is_none());
    }
    #[test]
    fn live_photos_are_recognised() {
        let x = |b: &str| motion(format!("\u{0}junk<x:xmpmeta xmlns:x='adobe:ns:meta/'>{b}</x:xmpmeta> more").as_bytes());
        let li = |s: &str, l: u32| format!("<rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Mime=\"x\" Item:Semantic=\"{s}\" Item:Length=\"{l}\"/></rdf:li>");
        assert_eq!(x("<rdf:Description GCamera:MicroVideo=\"1\" GCamera:MicroVideoVersion=\"1\" GCamera:MicroVideoOffset=\"4711\"/>"), Some(4711));
        assert_eq!(x(&format!("<rdf:Description Camera:MotionPhotoVersion=\"1\" Camera:MotionPhoto=\"1\">{}{}</rdf:Description>", li("Primary", 0), li("MotionPhoto", 900))), Some(900));
        assert_eq!(x(&format!("<a Camera:MotionPhoto=\"1\"/>{}{}{}", li("Primary", 5), li("MotionPhoto", 900), li("Other", 30))), Some(930));
        assert_eq!(x(&format!("<a Camera:MotionPhoto=\"0\"/>{}", li("MotionPhoto", 900))), None);
        assert_eq!(x("<Camera:MicroVideo>1</Camera:MicroVideo><Camera:MicroVideoOffset>77</Camera:MicroVideoOffset>"), Some(77));
        assert_eq!((motion(b""), motion(b"<x:xmpmeta"), x("<a Camera:MotionPhoto=")), (None, None, None));
    }
}
