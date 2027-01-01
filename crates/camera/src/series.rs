//! Which exposures a photo is made of, and one picture from them.
use crate::dng::{self, Raw};
use crate::finish::{self, Look};
use crate::plus::{self, Burst};
use crate::rig::{Light, Sensor};
use lumina::gfx::Image;
use rayon::prelude::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Kind {
    #[default]
    Day,
    Night,
    /// The sky at night, over minutes: only with a phone that stands still.
    Stars,
    /// All that moves leaves its trace.
    Flow,
    /// What moves is sharp, the world behind it flies by.
    Pan,
}
/// Exposures of the same kind, one right after another.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Series {
    pub frames: u32,
    pub iso: f32,
    pub seconds: f32,
    pub kind: Kind,
}
/// Above this much enlargement the shots are laid out finer than the sensor is.
const FINER: f32 = 1.15;
/// Shots that are taken for the sky, at most this long each: longer and the stars become lines.
const STAR: f32 = 10.0;

impl Series {
    /// `clipped`: the part of the preview that is white already. `more`: takes its time.
    pub fn day(l: &Light, s: &Sensor, clipped: f32, more: bool) -> Self {
        // Kept darker than it will look, the more the sky burns out: light can be added afterwards.
        // Not too much so: what stands in the shade needs that light more than the sky does.
        let t = ((clipped - 0.002) / 0.05).clamp(0.0, 1.0).sqrt();
        let want = l.iso.max(1.0) * l.seconds.max(1e-5) * (0.7 * (1.0 - t) + 0.27 * t);
        let (iso, seconds) = split(want, s, 1.0 / 100.0, 1.0 / 15.0);
        let dark = (iso / s.iso.0.max(1.0)).log2().clamp(0.0, 4.0);
        // And with more shots the shade gets its light back: short ones cost next to no time.
        let n = (4.0 + dark + t * 2.0) * if more { 1.9 } else { 1.0 };
        Series { frames: (n.round() as u32).min(15), iso, seconds, kind: Kind::Day }
    }
    /// `drift`: how fast the view moves, in heights a second. `still`: the phone stands on something.
    /// `mean`: how bright the preview is on the whole, 0..1: in the deepest dark it cannot follow.
    pub fn night(l: &Light, s: &Sensor, mean: f32, drift: f32, still: bool) -> Self {
        let dark = (l.iso * l.seconds).max(1.0) * lacks(mean).clamp(1.0, 4.0);
        let longest = if still { 1.0 } else { (0.0014 / drift.max(1e-4)).clamp(1.0 / 15.0, 1.0 / 3.0) };
        let (iso, seconds) = split(dark, s, longest, longest);
        // Six seconds at most in the hand; it does not get better by much after that.
        let whole = 1.5 + 1.5 * (dark / 60.0).log2().clamp(0.0, 3.0);
        Series { frames: ((whole / seconds).ceil() as u32).clamp(6, 15), iso, seconds, kind: Kind::Night }
    }
    pub fn stars(l: &Light, s: &Sensor, mean: f32) -> Self {
        // More than this no sky needs, however dark the preview is.
        let want = ((l.iso * l.seconds).max(1.0) * lacks(mean).clamp(0.5, 60.0)).min(1600.0 * STAR);
        let (iso, seconds) = split(want, s, STAR, STAR);
        Series { frames: 12, iso, seconds, kind: Kind::Stars }
    }
    /// `pan`: the phone follows something.
    pub fn motion(l: &Light, s: &Sensor, pan: bool) -> Self {
        let want = l.iso.max(1.0) * l.seconds.max(1e-5) * 0.8;
        // As long as the light allows, so that the traces have no gaps.
        let (iso, seconds) = split(want, s, if pan { 1.0 / 60.0 } else { 1.0 / 20.0 }, 1.0 / 20.0);
        Series { frames: if pan { 9 } else { 16 }, iso, seconds, kind: if pan { Kind::Pan } else { Kind::Flow } }
    }
    /// With at least as many shots as a config asks for by day and by night.
    pub fn of(self, frames: [u32; 2]) -> Self {
        let n = match self.kind { Kind::Day => frames[0], Kind::Night => frames[1], _ => 0 };
        Series { frames: self.frames.max(n), ..self }
    }
    /// Seconds from the first to the last.
    pub fn long(&self) -> f32 {
        self.frames as f32 * self.seconds.max(0.05)
    }
}
/// How many times more light a preview of that brightness should have had.
fn lacks(mean: f32) -> f32 {
    if mean <= 0.0 { 1.0 } else { 0.13 / mean.powf(2.2).max(1e-3) }
}
/// The light `want` (ISO × seconds) as ISO and time: up to `easy` seconds only time, then both, and
/// never longer than `most` unless the sensor cannot get any more sensitive.
fn split(want: f32, s: &Sensor, easy: f32, most: f32) -> (f32, f32) {
    let least = s.iso.0.max(1.0);
    let t = want / least;
    let t = if t <= easy { t } else { (easy * (t / easy).sqrt()).min(most) }.clamp(s.seconds.0, s.seconds.1);
    let iso = (want / t).clamp(least, s.iso.1.max(least));
    (iso, t)
}

/// What the sensor saw during a series.
#[derive(Clone, Default)]
pub struct Raws {
    /// All about the exposures but their values.
    pub about: Raw,
    pub shots: Vec<Vec<u16>>,
    /// As in [`Burst::noise`]; zeros when the phone does not say.
    pub noise: [f32; 2],
    /// How much of the middle is wanted.
    pub zoom: f32,
    pub kind: Kind,
    pub mirror: bool,
}
/// How many rows hold a picture: a driver that has set the sensor to 16:9 leaves the rest empty.
pub fn filled(px: &[u16], w: usize, h: usize) -> usize {
    let n = px.chunks_exact(w.max(1)).rposition(|l| l.iter().step_by(7).any(|v| *v != 0)).map_or(h, |i| i + 1);
    // Not for a line or two, and never into the middle of a square of colours.
    if n + 16 > h || n < 64 { h } else { n & !1 }
}
/// The middle of the filled rows with the proportions of the whole, and its size.
pub fn middle(px: &[u16], w: usize, h: usize, full: usize) -> (Vec<u16>, (usize, usize)) {
    let wide = (full * w / h) & !1;
    let x = (w - wide) / 2 & !1;
    (px.chunks_exact(w).take(full).flat_map(|l| &l[x..x + wide]).copied().collect(), (wide, full))
}
/// Photosites that shine by themselves in long exposures: alone, while light falls on several.
fn mend(px: &mut [u16], w: usize, h: usize, black: &[f32; 4], white: f32) {
    let old = px.to_vec();
    let few = (white - black[0]) * 0.02;
    px.par_chunks_exact_mut(w).enumerate().skip(2).take(h.saturating_sub(4)).for_each(|(y, row)| {
        for x in 2..w - 2 {
            let k = black[(y & 1) * 2 + (x & 1)];
            let at = |dx: isize, dy: isize| old[(y as isize + dy) as usize * w + (x as isize + dx) as usize] as f32;
            let v = at(0, 0) - k;
            if v < few {
                continue;
            }
            let same = [at(-2, 0), at(2, 0), at(0, -2), at(0, 2)].into_iter().fold(0.0, f32::max) - k;
            let near = [at(-1, 0), at(1, 0), at(0, -1), at(0, 1)].into_iter().fold(0.0, f32::max) - k;
            if v > same.max(1.0) * 4.0 + few && v > near.max(1.0) * 4.0 + few {
                row[x] = (same.max(0.0) + k) as u16;
            }
        }
    });
}
pub struct Done {
    pub img: Image,
    /// How much of its middle is still to be cut out.
    pub zoom: f32,
    pub raw: Option<Vec<u8>>,
    /// How it was taken, for the file.
    pub notes: Vec<u8>,
    /// Its light beyond white.
    pub map: Option<lumina::hdr::Map>,
}
/// More photosites than that are read one by one instead of four together, which not every driver
/// does as it says.
const LARGE: usize = 30_000_000;
/// The finished picture, upright; how much of its middle is still to be cut out; and, if asked
/// for, all exposures as one raw file.
pub fn finish(mut r: Raws, look: &Look, keep: bool) -> Option<Done> {
    let (w, h) = (r.about.w, r.about.h);
    r.shots.retain(|s| s.len() == w * h);
    if r.shots.is_empty() || w < 64 || h < 64 {
        return None;
    }
    let began = std::time::Instant::now();
    if w * h > LARGE {
        r.shots.iter_mut().for_each(|s| crate::whole::tidy(s, &mut r.about));
    }
    let white = r.about.white as f32;
    if matches!(r.kind, Kind::Night | Kind::Stars) {
        let black = r.about.black;
        r.shots.iter_mut().for_each(|s| mend(s, w, h, &black, white));
    }
    // Some say it in other units than they should; no sensor is as noisy as that.
    let seen = plus::guess(&r.shots[0], w, h, r.about.black[0], white);
    if !(r.noise[0] > 0.0 && r.noise[0] < 0.05 && r.noise[1] < 0.05) {
        r.noise = seen;
    }
    // Some say more than there is, and details would go with the noise. What can be measured is
    // never less than what there is.
    let at = |n: [f32; 2]| n[0] * 0.05 + n[1];
    let k = (at(seen) * 1.25 / at(r.noise).max(1e-9)).clamp(0.25, 1.0);
    log::info!("series: noise {:?} measured {seen:?}", r.noise);
    r.noise = r.noise.map(|n| n * k);
    let b = Burst { w, h, shots: r.shots.iter().map(|s| s.as_slice()).collect(), black: r.about.black, white, noise: r.noise };
    let zoom = r.zoom.max(1.0);
    let mut fine = false;
    let (v, left, done) = match r.kind {
        Kind::Flow => (crate::traces::traces(&b, false), zoom, 1.0),
        Kind::Pan => (crate::traces::traces(&b, true), zoom, 1.0),
        _ if zoom >= FINER && b.shots.len() > 1 => {
            fine = true;
            let map = r.about.clone();
            let v = plus::zoomed(&b, zoom, |x, y, c| finish::shade(&map, x, y, map.plane(c))).0;
            r.about.shade = None;
            (v, 1.0, zoom)
        }
        // Several shots fill the gaps between the photosites of one, which shows without any
        // enlargement too: most of all at night, where it also keeps what merging by waves blurs.
        Kind::Day | Kind::Night if b.shots.len() > 2 && (look.finest || r.kind == Kind::Night) => {
            fine = true;
            (plus::zoomed(&b, 1.0, |_, _, _| 1.0).0, zoom, 1.0)
        }
        _ => (plus::merge(&b).0, zoom, 1.0),
    };
    let n = b.shots.len() as f32;
    let n = if fine { plus::worth(n) } else { n };
    let raw = keep.then(|| dng::write(&Raw { px: v.par_iter().map(|v| (v * 65_535.0).clamp(0.0, 65_535.0) as u16).collect(), black: [0.0; 4], white: 65_535, ..r.about.clone() }));
    let took = std::time::Instant::now();
    let look = Look { night: matches!(r.kind, Kind::Night | Kind::Stars), zoom: done, ..*look };
    let (mut img, mut map) = finish::picture(&r.about, v, r.noise.map(|v| v / n), &look);
    log::info!("series: {} shots of {w}x{h} merged in {:.0} ms, finished in {:.0} ms", b.shots.len(), (took - began).as_secs_f32() * 1e3, took.elapsed().as_secs_f32() * 1e3);
    if r.mirror {
        img = lumina::hdr::turned(img, 2);
        map = map.map(|m| lumina::hdr::Map { img: lumina::hdr::turned(m.img, 2), ..m });
    }
    Some(Done { img, zoom: left, raw, notes: dng::notes(&r.about), map })
}

#[cfg(test)]
mod tests {
    use super::*;
    const MAIN: Sensor = Sensor { size: (4096, 3072), iso: (72.0, 6400.0), seconds: (51e-6, 30.0) };
    fn light(iso: f32, seconds: f32) -> Light {
        Light { iso, seconds, focused: true }
    }
    #[test]
    fn exposures_fit_the_light() {
        // Sun: short, at the least noise, and darker when the sky burns out.
        let a = Series::day(&light(72.0, 1.0 / 2000.0), &MAIN, 0.0, false);
        assert!(a.iso == 72.0 && a.seconds < 1.0 / 2000.0 && a.frames == 4, "{a:?}");
        let b = Series::day(&light(72.0, 1.0 / 2000.0), &MAIN, 0.2, false);
        assert!(b.seconds < a.seconds * 0.4 && b.frames > a.frames, "{b:?}");
        assert!(Series::day(&light(1600.0, 1.0 / 30.0), &MAIN, 0.2, true).frames <= 15);
        // Indoors: more of them, never longer than a hand can hold.
        let c = Series::day(&light(800.0, 1.0 / 30.0), &MAIN, 0.0, false);
        assert!(c.iso > 150.0 && c.seconds <= 0.067 && (5..=8).contains(&c.frames), "{c:?}");
        assert!((c.iso * c.seconds / (800.0 / 30.0 * 0.7) - 1.0).abs() < 0.02);
        assert!(Series::day(&light(800.0, 1.0 / 30.0), &MAIN, 0.0, true).frames > c.frames);
        // A config adds shots, by day only those for the day, and never takes any away.
        assert_eq!((c.of([15, 9]).frames, c.of([3, 15]).frames, c.of([0, 0])), (15, c.frames, c));
    }
    #[test]
    fn nights_are_as_long_as_the_hand_allows() {
        let l = light(6400.0, 1.0 / 15.0);
        let (shaky, calm, stand) = (Series::night(&l, &MAIN, 0.4, 0.05, false), Series::night(&l, &MAIN, 0.4, 0.002, false), Series::night(&l, &MAIN, 0.4, 0.0, true));
        assert!(shaky.seconds < 0.07 && (calm.seconds - 1.0 / 3.0).abs() < 0.01 && (stand.seconds - 1.0).abs() < 0.01, "{shaky:?} {calm:?} {stand:?}");
        assert!(shaky.iso > calm.iso && calm.iso > stand.iso && calm.long() <= 6.1, "{shaky:?} {calm:?}");
        // The front camera cannot take longer than its sensor does.
        let front = Sensor { size: (2592, 1944), iso: (50.0, 800.0), seconds: (5e-5, 0.655) };
        let f = Series::stars(&l, &front, 0.05);
        assert!(f.seconds <= 0.655 && f.iso <= 800.0);
        assert!(Series::stars(&l, &MAIN, 0.05).long() == 120.0);
        // Beneath a street lamp nothing turns white.
        let lamp = Series::stars(&l, &MAIN, 0.45);
        assert!(lamp.iso * lamp.seconds < l.iso * l.seconds * 1.1, "{lamp:?}");
    }
    #[test]
    fn stars_stay_and_hot_photosites_go() {
        let (w, h) = (64, 64);
        let mut px = vec![70u16; w * h];
        // A star falls on several photosites, a hot one is alone.
        for (d, v) in [(0, 900), (1, 700), (w, 600), (w + 1, 500)] {
            px[20 * w + 20 + d] = v;
        }
        px[40 * w + 41] = 1000;
        mend(&mut px, w, h, &[64.0; 4], 1023.0);
        assert!(px[20 * w + 20] == 900 && px[40 * w + 41] < 80, "{} {}", px[20 * w + 20], px[40 * w + 41]);
    }
    #[test]
    fn empty_rows_are_left_out() {
        let (w, h) = (400, 300);
        let mut px = vec![64u16; w * h];
        assert_eq!(filled(&px, w, h), h);
        px[225 * w..].fill(0);
        px[1] = 900;
        px[50] = 700;
        let n = filled(&px, w, h);
        let (m, size) = middle(&px, w, h, n);
        assert_eq!((n, size, m.len(), m[0]), (224, (298, 224), 298 * 224, 700));
        // A dark picture is not an empty one.
        assert_eq!(filled(&vec![0; w * h], w, h), h);
    }
    /// A drawn scene without any noise, and a driver that gives numbers in units of its own.
    #[test]
    fn odd_sensors_give_a_photo_too() {
        let (w, h) = (1856, 1392);
        let px: Vec<u16> = (0..w * h).map(|i| {
            let (x, y) = (i % w / 96, i / w / 96);
            [900u16, 2400, 3900, 200, 64][(x * 7 + y * 3) % 5] / (1 + (i % 2 == i / w % 2) as u16)
        }).collect();
        let about = Raw {
            w,
            h,
            black: [64.0; 4],
            white: 4000,
            color: [vec![3.13, -1.62, -0.49, -0.98, 1.92, 0.03, 0.07, -0.23, 1.4], vec![]],
            forward: [vec![0.436, 0.385, 0.143, 0.222, 0.717, 0.061, 0.014, 0.097, 0.714], vec![]],
            light: [23, 0],
            neutral: [1.0; 3],
            shade: Some((17, 13, vec![1.0; 884])),
            ..Default::default()
        };
        for (n, finest) in [(4, false), (15, true)] {
            let at = std::time::Instant::now();
            let r = Raws { about: about.clone(), shots: vec![px.clone(); n], noise: [4.0, 9.95], zoom: 1.0, kind: Kind::Day, mirror: false };
            let Done { img: i, raw, .. } = finish(r, &Look { mean: 0.6, finest, ..Look::default() }, false).unwrap();
            let mean = i.px.iter().map(|v| *v as f64).sum::<f64>() / i.px.len() as f64;
            println!("{n} shots, finest {finest}: {:?}, mean {mean:.0}", at.elapsed());
            assert!(raw.is_none() && (60.0..220.0).contains(&mean), "{mean}");
        }
    }
    /// One raw picture of fifty megapixels, as a phone would send it: its colours in fours.
    #[test]
    #[ignore = "takes a while, and most of a gigabyte"]
    fn every_photosite_becomes_a_photo() {
        let (w, h) = (8192, 6144);
        let cfa = [0, 1, 1, 2];
        let px: Vec<u16> = (0..w * h).into_par_iter().map(|i| {
            let (x, y) = (i % w, i / w);
            let c = cfa[(y >> 1 & 1) * 2 + (x >> 1 & 1)];
            // Sky above, leaves below, and a wall with thin lines.
            let paint = if y < h / 3 { [0.32, 0.50, 0.75] } else if x < w / 2 { [0.16, 0.25, 0.08] } else { [0.5, 0.48, 0.42] };
            let line = if x > w / 2 && (x + y / 9) % 48 < 6 { 0.25 } else { 1.0 };
            let grain = ((i as u32).wrapping_mul(2_654_435_761) >> 27) as f32 - 16.0;
            (64.0 + paint[c] * [0.5, 1.0, 0.6][c] * line * 800.0 + grain).max(1.0) as u16
        }).collect();
        let about = Raw { w, h, black: [64.0; 4], white: 1023, color: [vec![3.13, -1.62, -0.49, -0.98, 1.92, 0.03, 0.07, -0.23, 1.4], vec![]], forward: [vec![0.436, 0.385, 0.143, 0.222, 0.717, 0.061, 0.014, 0.097, 0.714], vec![]], light: [23, 0], neutral: [0.5, 1.0, 0.6], turn: 6, iso: 100, seconds: 0.01, ..Default::default() };
        let at = std::time::Instant::now();
        let d = finish(Raws { about, shots: vec![px], noise: [0.0; 2], zoom: 1.0, kind: Kind::Day, mirror: false }, &Look { mean: 0.5, ..Look::default() }, false).unwrap();
        assert_eq!((d.img.w, d.img.h), (6144, 8192));
        let dot = |x: u32, y: u32| { let p = &d.img.px[((y * d.img.w + x) * 4) as usize..][..3]; [p[0], p[1], p[2]] };
        // A quarter turn clockwise: the sky is on the right, and the leaves are in the upper half.
        let (sky, leaf) = (dot(5200, 4000), dot(1500, 2000));
        println!("{:?}, sky {sky:?}, leaf {leaf:?}, fine detail {:.2}", at.elapsed(), crate::still::fine(&d.img));
        assert!(sky[2] > sky[0] + 20 && leaf[1] > leaf[2] + 20 && crate::whole::photo(&d.img).good());
        let small = d.img.fit_within(900);
        if let Ok(f) = std::env::var("LUMINA_SEE") {
            std::fs::write(f, lumina::meta::jpeg(&small, 92, Some(&d.notes)).unwrap()).unwrap();
        }
    }
}
