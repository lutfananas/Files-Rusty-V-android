//! Finishes bursts of the HDR+ dataset (hdrplusdata.org), to set the results beside Google's own.
//! plus <folder with payload_N*.dng> <output.jpg> [how many] [zoom=2] [night] [dim=20]
//! `dim` takes that much of the light away and adds the noise a phone has at ISO 4800; `clean`
//! leaves the noise out, to compare with. `phone=0.4` goes the whole way of the phone, with a
//! preview of that brightness. `noise=2e-4` is for files that do not tell theirs.
use camera::dng::Raw;
use camera::{finish, plus};
use rawler::decoders::{RawDecodeParams, WellKnownIFD};
use rawler::rawimage::RawImageData;
use rawler::rawsource::RawSource;
use rawler::tags::TiffCommonTag;
use std::path::Path;
use std::time::Instant;

fn numbers(d: &[u8], tag: u16) -> Vec<f32> {
    // Only what these files have: little-endian, one directory.
    let n16 = |p: usize| u16::from_le_bytes([d[p], d[p + 1]]) as usize;
    let n32 = |p: usize| u32::from_le_bytes([d[p], d[p + 1], d[p + 2], d[p + 3]]);
    let at = n32(4) as usize;
    for e in (0..n16(at)).map(|k| at + 2 + k * 12).filter(|e| n16(*e) == tag as usize) {
        let (kind, n) = (n16(e + 2), n32(e + 4) as usize);
        let size = [0, 1, 1, 2, 4, 8, 1, 1, 2, 4, 8, 4, 8][kind];
        let p = if size * n <= 4 { e + 8 } else { n32(e + 8) as usize };
        return (0..n).map(|i| p + i * size).map(|p| match kind {
            3 => n16(p) as f32,
            4 => n32(p) as f32,
            5 => n32(p) as f32 / n32(p + 4) as f32,
            10 => n32(p) as i32 as f32 / n32(p + 4) as i32 as f32,
            12 => f64::from_le_bytes(d[p..p + 8].try_into().unwrap()) as f32,
            _ => d[p] as f32,
        }).collect();
    }
    vec![]
}
fn read(p: &Path) -> (Raw, [f32; 2]) {
    let d = std::fs::read(p).unwrap();
    let src = RawSource::new_from_slice(&d);
    let dec = rawler::get_decoder(&src).unwrap();
    let i = dec.raw_image(&src, &RawDecodeParams { image_index: 0 }, false).unwrap();
    let _ = (WellKnownIFD::Raw, TiffCommonTag::Make);
    let RawImageData::Integer(px) = i.data else { panic!("floats") };
    let three = |t| { let v = numbers(&d, t); [v[0], v[1], v[2]] };
    let n = numbers(&d, 51041);
    let black = numbers(&d, 50714);
    let r = Raw {
        w: i.width,
        h: i.height,
        px,
        order: match &numbers(&d, 33422)[..] { [0.0, ..] => 0, [2.0, ..] => 3, [_, 0.0, ..] => 1, _ => 2 },
        black: std::array::from_fn(|i| black[i % black.len()]),
        white: numbers(&d, 50717)[0] as u32,
        color: [numbers(&d, 50721), numbers(&d, 50722)],
        calibration: [numbers(&d, 50723), numbers(&d, 50724)],
        light: [numbers(&d, 50778)[0] as u16, numbers(&d, 50779)[0] as u16],
        neutral: three(50728),
        turn: numbers(&d, 274)[0] as u16,
        ..Default::default()
    };
    (r, if n.len() > 1 { [n[0], n[1]] } else { [0.0; 2] })
}
const DARK: [f32; 2] = [5.3e-3, 4e-7];
fn darken(px: &mut [u16], about: &Raw, dim: f32, noise: [f32; 2], seed: u32) {
    let mut s = seed.wrapping_mul(0x9E37_79B9) | 1;
    let mut even = move || { s ^= s << 13; s ^= s >> 17; s ^= s << 5; (s as f32 / u32::MAX as f32).clamp(1e-7, 1.0) };
    let (b, span) = (about.black[0], about.white as f32 - about.black[0]);
    for p in px {
        let v = ((*p as f32 - b) / span / dim).max(0.0);
        let n = (-2.0 * even().ln()).sqrt() * (even() * std::f32::consts::TAU).cos();
        *p = (b + (v + n * (noise[0] * v + noise[1]).sqrt()) * span).round().clamp(0.0, about.white as f32) as u16;
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = Path::new(&a[1]);
    // The colours the app has unless told otherwise: warm=0.10 vivid=0.21.
    let set = |n: &str| a.iter().find_map(|a| a.strip_prefix(n)?.strip_prefix('=')?.parse().ok()).unwrap_or(0.0f32);
    let (warm, vivid) = (set("warm"), set("vivid"));
    if a[1].ends_with(".jpg") {
        // A finished picture as if a sensor had seen it: only to look at light and colours.
        let i = lumina::meta::unjpeg(&std::fs::read(dir).unwrap()).unwrap();
        let (w, h) = (i.w as usize & !1, i.h as usize & !1);
        let dec = |v: u8| { let v = v as f32 / 255.0; if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) } };
        let v = (0..w * h).map(|k| { let (x, y) = (k % w, k / w); dec(i.px[(y * i.w as usize + x) * 4 + [0, 1, 1, 2][(y & 1) * 2 + (x & 1)]]) }).collect();
        let about = Raw { w, h, white: 1, neutral: [1.0; 3], ..Default::default() };
        let mean = a.iter().find_map(|a| a.strip_prefix("phone=")?.parse().ok()).unwrap_or(0.0);
        let (i, _) = finish::picture(&about, v, [2e-4, 1e-7], &finish::Look { mean, warm, vivid, ..Default::default() });
        std::fs::write(&a[2], lumina::meta::jpeg(&i, 95, None).unwrap()).unwrap();
        return;
    }
    let most = a.get(3).and_then(|v| v.parse().ok()).unwrap_or(20);
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().map(|f| f.unwrap().path()).filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("payload")).collect();
    files.sort();
    files.truncate(most);
    let mut all: Vec<_> = files.iter().map(|f| read(f)).collect();
    let mut noise = all[0].1;
    if let Some(n) = a.iter().find_map(|a| a.strip_prefix("noise=")?.parse().ok()) {
        noise = [n, 1e-6];
    }
    let mut shots: Vec<Vec<u16>> = all.iter_mut().map(|r| std::mem::take(&mut r.0.px)).collect();
    let mut about = all.swap_remove(0).0;
    if let Some(dim) = a.iter().find_map(|a| a.strip_prefix("dim=")?.parse::<f32>().ok()) {
        noise = if a.iter().any(|a| a == "clean") { [1e-6, 1e-9] } else { DARK };
        // More of them than there are: the same view with other noise.
        shots = (0..most).map(|i| shots[i % shots.len()].clone()).collect();
        shots.iter_mut().enumerate().for_each(|(i, s)| darken(s, &about, dim, noise, i as u32 + 1));
    }
    let s = std::fs::read(dir.join("lens_shading_map_N000.tiff")).unwrap();
    let (sw, sh) = (numbers(&s, 256)[0] as usize, numbers(&s, 257)[0] as usize);
    // Some are packed in a way not worth reading here.
    if s.len() >= 8 + sw * sh * 16 {
        about.shade = Some((sw, sh, s[8..8 + sw * sh * 16].chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()));
    }
    println!("{}x{} order {} black {:?} white {} noise {noise:?} guessed {:?}", about.w, about.h, about.order, about.black, about.white, plus::guess(&shots[0], about.w, about.h, about.black[0], about.white as f32));
    println!("colours {:.3?}", finish::colours(&about));
    if let Some(mean) = a.iter().find_map(|a| a.strip_prefix("phone=")?.parse().ok()) {
        // All the way a photo goes on the phone, with a preview as bright as that.
        let r = camera::series::Raws { about, shots, noise, zoom: 1.0, kind: Default::default(), mirror: false };
        let t = Instant::now();
        let d = camera::series::finish(r, &finish::Look { mean, warm, vivid, finest: true, ultra: true, ..Default::default() }, false).unwrap();
        println!("{:.0} ms", t.elapsed().as_secs_f32() * 1e3);
        std::fs::write(&a[2], lumina::meta::jpeg(&d.img, 95, None).unwrap()).unwrap();
        return;
    }
    let t = Instant::now();
    let b = plus::Burst { w: about.w, h: about.h, shots: shots.iter().map(|s| s.as_slice()).collect(), black: about.black, white: about.white as f32, noise };
    let zoom: f32 = a.iter().find_map(|a| a.strip_prefix("zoom=")?.parse().ok()).unwrap_or(1.0);
    let plain = a.iter().any(|a| a == "plain");
    let (v, base) = if zoom > 1.0 && !plain {
        let map = about.clone();
        let r = plus::zoomed(&b, zoom, |x, y, c| finish::shade(&map, x, y, map.plane(c)));
        about.shade = None;
        r
    } else {
        plus::merge(&b)
    };
    let all = shots.len() as f32;
    let n = if zoom > 1.0 && !plain { plus::worth(all) } else { all };
    println!("{all} merged onto {base} in {:.0} ms", t.elapsed().as_secs_f32() * 1e3);
    let t = Instant::now();
    let tune = a.iter().find_map(|a| a.strip_prefix("config=")).map(|f| {
        let c = camera::config::Config::read(&std::fs::read(f).unwrap()).unwrap();
        let p = a.iter().find_map(|a| a.strip_prefix("profile=")?.parse().ok());
        let (t, n) = c.tune(camera::config::Kind::Main, p, a.iter().any(|a| a == "sensor"));
        println!("{n} of {} settings, profiles {:?}: {t:?}", c.settings(camera::config::Kind::Main, p), c.profiles());
        t
    }).unwrap_or_default();
    let look = finish::Look { tune, night: a.iter().any(|a| a == "night"), zoom: if plain { 1.0 } else { zoom }, ultra: true, ..Default::default() };
    let (i, map) = finish::picture(&about, v, [noise[0] / n, noise[1] / n], &look);
    println!("finished in {:.0} ms", t.elapsed().as_secs_f32() * 1e3);
    let i = if plain && zoom > 1.0 {
        // What enlarging alone gives.
        let (w, h) = ((i.w as f32 / zoom) as u32, (i.h as f32 / zoom) as u32);
        let c = i.crop((i.w - w) / 2, (i.h - h) / 2, w, h);
        lumina::gfx::Image { w: i.w, h: i.h, px: (0..i.w as usize * i.h as usize).flat_map(|k| {
            let (x, y) = (((k % i.w as usize) as f32 + 0.5) / zoom - 0.5, ((k / i.w as usize) as f32 + 0.5) / zoom - 0.5);
            let (x, y) = (x.clamp(0.0, w as f32 - 1.01), y.clamp(0.0, h as f32 - 1.01));
            let (a, b, p, q) = (x as usize, y as usize, x.fract(), y.fract());
            let at = |a: usize, b: usize, k: usize| c.px[(b * w as usize + a) * 4 + k] as f32;
            std::array::from_fn::<u8, 4, _>(|k| ((at(a, b, k) * (1.0 - p) + at(a + 1, b, k) * p) * (1.0 - q) + (at(a, b + 1, k) * (1.0 - p) + at(a + 1, b + 1, k) * p) * q) as u8)
        }).collect() }
    } else {
        i
    };
    if let Some(m) = &map {
        println!("light beyond white: {}x{}", m.img.w, m.img.h);
        std::fs::write(format!("{}.map.jpg", a[2]), lumina::meta::jpeg(&m.img, 95, None).unwrap()).unwrap();
    }
    std::fs::write(&a[2], lumina::hdr::file(&i, None, map.as_ref().filter(|_| !plain), None, 97).unwrap()).unwrap();
}
