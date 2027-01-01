//! From the light a sensor saw to a picture for people: colours, and light spread so that both
//! the sky and what stands in the shade can be seen.
use crate::dng::{Matrix, Raw};
use lumina::gfx::Image;
use rayon::prelude::*;

/// What can be set by hand, all in stops or parts from -1 to 1; 0 is what the scene asks for.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Look {
    pub bright: f32,
    pub shadows: f32,
    /// Warmer above, cooler below.
    pub warm: f32,
    /// Stronger colours above, weaker below, by the measure of the photo editor; so is `warm`.
    pub vivid: f32,
    /// A night stays a night, but may be lifted much further.
    pub night: bool,
    /// Enlarged so many times already; 0 counts as 1.
    pub zoom: f32,
    /// How bright the preview was on the whole, 0..1 as on the screen, so that the photo is no
    /// surprise; 0 when nobody looked.
    pub mean: f32,
    /// The owner's taste, -1..1: finer edges, less noise, deeper contrast.
    pub sharp: f32,
    pub smooth: f32,
    pub contrast: f32,
    /// Also tell how the lights shine on a screen that goes beyond white.
    pub ultra: bool,
    /// Takes its time for the finest detail.
    pub finest: bool,
    /// What an imported config asks for.
    pub tune: crate::config::Tune,
}

impl Look {
    /// The taste of the owner and of the config as one.
    fn tuned(&self) -> Look {
        let t = &self.tune;
        Look {
            sharp: (self.sharp + t.sharp).clamp(-1.0, 1.0),
            smooth: (self.smooth + t.smooth).clamp(-1.0, 1.0),
            contrast: (self.contrast + t.contrast).clamp(-1.0, 1.0),
            shadows: self.shadows + t.shadows,
            warm: self.warm + t.warm,
            ..*self
        }
    }
}

type M3 = [[f32; 3]; 3];
type V3 = [f32; 3];
fn mul(a: &M3, b: &M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}
fn by(m: &M3, v: V3) -> V3 {
    std::array::from_fn(|r| m[r][0] * v[0] + m[r][1] * v[1] + m[r][2] * v[2])
}
fn inverse(m: &M3) -> Option<M3> {
    let c = |r: usize, k: usize| { let (a, b, x, y) = ((r + 1) % 3, (r + 2) % 3, (k + 1) % 3, (k + 2) % 3); m[a][x] * m[b][y] - m[a][y] * m[b][x] };
    let d = m[0][0] * c(0, 0) + m[0][1] * c(0, 1) + m[0][2] * c(0, 2);
    (d.abs() > 1e-9).then(|| std::array::from_fn(|r| std::array::from_fn(|k| c(k, r) / d)))
}
fn diagonal(v: V3) -> M3 {
    [[v[0], 0.0, 0.0], [0.0, v[1], 0.0], [0.0, 0.0, v[2]]]
}
const ONE: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
const D50: V3 = [0.9642, 1.0, 0.8249];
const D50_TO_SRGB: M3 = [[3.1338561, -1.6168667, -0.4906146], [-0.9787684, 1.9161415, 0.0334540], [0.0719453, -0.2289914, 1.4052427]];
const BRADFORD: M3 = [[0.8951, 0.2664, -0.1614], [-0.7502, 1.7135, 0.0367], [0.0389, -0.0685, 1.0296]];
/// Kelvin of the kinds of light EXIF knows.
fn kelvin(light: u16) -> f32 {
    match light {
        2 | 14 => 4150.0,
        3 | 17 => 2856.0,
        1 | 4 | 9 | 18 | 20 => 5503.0,
        10 | 19 | 21 => 6504.0,
        11 | 22 => 7504.0,
        12 => 6430.0,
        13 | 23 => 5003.0,
        15 => 3450.0,
        24 => 3200.0,
        _ => 5000.0,
    }
}
fn temperature(x: f32, y: f32) -> f32 {
    let n = (x - 0.3320) / (0.1858 - y);
    (449.0 * n.powi(3) + 3525.0 * n * n + 6823.3 * n + 5520.33).clamp(1800.0, 15000.0)
}
/// From balanced sensor colours to linear sRGB, for the light the picture was taken under.
pub fn colours(r: &Raw) -> M3 {
    let set = |m: &Matrix| -> Option<M3> { (m.len() == 9 && m.iter().any(|v| *v != 0.0)).then(|| std::array::from_fn(|r| std::array::from_fn(|c| m[r * 3 + c]))) };
    let Some(first) = set(&r.color[0]).or(set(&r.color[1])) else { return ONE };
    let second = set(&r.color[1]).unwrap_or(first);
    let (t0, t1) = (1.0 / kelvin(r.light[0]), 1.0 / kelvin(r.light[1]));
    let mix = |a: &M3, b: &M3, t: f32| -> M3 { std::array::from_fn(|r| std::array::from_fn(|c| a[r][c] + (b[r][c] - a[r][c]) * t)) };
    let part = |k: f32| if (t1 - t0).abs() < 1e-7 { 0.0 } else { ((1.0 / k - t0) / (t1 - t0)).clamp(0.0, 1.0) };
    let cal = [set(&r.calibration[0]).unwrap_or(ONE), set(&r.calibration[1]).unwrap_or(ONE)];
    let n = r.neutral;
    // Which light it is and which matrix belongs to it depend on each other.
    let (mut k, mut white) = (5000.0, D50);
    for _ in 0..12 {
        let m = mul(&mix(&cal[0], &cal[1], part(k)), &mix(&first, &second, part(k)));
        let Some(i) = inverse(&m) else { break };
        white = by(&i, n);
        let s = white[0] + white[1] + white[2];
        k = temperature(white[0] / s, white[1] / s);
    }
    let t = part(k);
    let c = mix(&cal[0], &cal[1], t);
    let to_d50 = match (set(&r.forward[0]), set(&r.forward[1])) {
        (Some(a), b) => {
            let own = inverse(&c).unwrap_or(ONE);
            let seen = by(&own, n);
            mul(&mul(&mix(&a, &b.unwrap_or(a), t), &diagonal(seen.map(|v| 1.0 / v.max(1e-4)))), &mul(&own, &diagonal(n)))
        }
        _ => {
            let m = mul(&c, &mix(&first, &second, t));
            let (Some(i), Some(back)) = (inverse(&m), inverse(&BRADFORD)) else { return ONE };
            let (a, b) = (by(&BRADFORD, white.map(|v| v / white[1])), by(&BRADFORD, D50));
            let adapt = mul(&back, &mul(&diagonal([b[0] / a[0], b[1] / a[1], b[2] / a[2]]), &BRADFORD));
            mul(&adapt, &mul(&i, &diagonal(n)))
        }
    };
    let mut m = mul(&D50_TO_SRGB, &to_d50);
    // White stays white, whatever the rounding.
    for r in &mut m {
        let s: f32 = r.iter().sum();
        if s > 1e-3 {
            r.iter_mut().for_each(|v| *v /= s);
        }
    }
    m
}

fn encode(x: f32) -> f32 {
    if x <= 0.0031308 { x.max(0.0) * 12.92 } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}
fn decode(x: f32) -> f32 {
    if x <= 0.04045 { x.max(0.0) / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
}
fn luma(c: V3) -> f32 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// A plane of numbers.
#[derive(Clone)]
struct Plane {
    w: usize,
    h: usize,
    v: Vec<f32>,
}
impl Plane {
    fn new(w: usize, h: usize) -> Self {
        Plane { w, h, v: vec![0.0; w * h] }
    }
    fn of(w: usize, h: usize, f: impl Fn(usize, usize) -> f32 + Sync) -> Self {
        let mut p = Plane::new(w, h);
        p.v.par_chunks_exact_mut(w).enumerate().for_each(|(y, r)| r.iter_mut().enumerate().for_each(|(x, v)| *v = f(x, y)));
        p
    }
    fn with(&self, o: &Plane, f: impl Fn(f32, f32) -> f32 + Sync) -> Plane {
        Plane { w: self.w, h: self.h, v: self.v.par_iter().zip(&o.v).map(|(a, b)| f(*a, *b)).collect() }
    }
    fn at(&self, x: isize, y: isize) -> f32 {
        self.v[y.clamp(0, self.h as isize - 1) as usize * self.w + x.clamp(0, self.w as isize - 1) as usize]
    }
    fn half(&self) -> Plane {
        const K: [f32; 5] = [1.0 / 16.0, 4.0 / 16.0, 6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
        let w = self.w.div_ceil(2);
        let across = Plane::of(w, self.h, |x, y| (0..5).map(|k| K[k] * self.at(x as isize * 2 + k as isize - 2, y as isize)).sum());
        Plane::of(w, self.h.div_ceil(2), |x, y| (0..5).map(|k| K[k] * across.at(x as isize, y as isize * 2 + k as isize - 2)).sum())
    }
    fn double(&self, w: usize, h: usize) -> Plane {
        Plane::of(w, h, |x, y| self.smooth(x as f32 / 2.0, y as f32 / 2.0))
    }
    /// Between its values.
    fn smooth(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.0), y.clamp(0.0, self.h as f32 - 1.0));
        let (i, j) = ((x as usize).min(self.w.saturating_sub(2)), (y as usize).min(self.h.saturating_sub(2)));
        let (p, q) = (x - i as f32, y - j as f32);
        let (r, d) = (1.min(self.w - 1), if self.h > 1 { self.w } else { 0 });
        let k = j * self.w + i;
        let a = self.v[k] + (self.v[k + r] - self.v[k]) * p;
        let b = self.v[k + d] + (self.v[k + d + r] - self.v[k + d]) * p;
        a + (b - a) * q
    }
    /// Mean of everything up to `r` away.
    fn blur(&self, r: usize) -> Plane {
        let line = |src: &[f32], out: &mut [f32]| {
            let n = src.len();
            let get = |i: isize| src[i.clamp(0, n as isize - 1) as usize];
            let mut s: f64 = (-(r as isize)..=r as isize).map(|i| get(i) as f64).sum();
            let k = 1.0 / (2 * r + 1) as f64;
            for (i, o) in out.iter_mut().enumerate() {
                *o = (s * k) as f32;
                s += (get(i as isize + r as isize + 1) - get(i as isize - r as isize)) as f64;
            }
        };
        let mut a = Plane::new(self.w, self.h);
        a.v.par_chunks_exact_mut(self.w).zip(self.v.par_chunks_exact(self.w)).for_each(|(o, s)| line(s, o));
        let mut out = Plane::new(self.w, self.h);
        // Down the columns, many side by side.
        let k = 1.0 / (2 * r + 1) as f32;
        let (w, h) = (self.w, self.h);
        let part = h.div_ceil(rayon::current_num_threads().max(1)).max(32);
        out.v.par_chunks_mut(w * part).enumerate().for_each(|(i, o)| {
            let y0 = (i * part) as isize;
            let row = |y: isize| &a.v[y.clamp(0, h as isize - 1) as usize * w..][..w];
            let mut s = vec![0.0f32; w];
            for y in y0 - r as isize..=y0 + r as isize {
                s.iter_mut().zip(row(y)).for_each(|(s, v)| *s += v);
            }
            for (j, o) in o.chunks_exact_mut(w).enumerate() {
                let y = y0 + j as isize;
                o.iter_mut().zip(&s).for_each(|(o, s)| *o = s * k);
                let (n, l) = (row(y + r as isize + 1), row(y - r as isize));
                s.iter_mut().zip(n).zip(l).for_each(|((s, n), l)| *s += n - l);
            }
        });
        out
    }
}
/// Fits `p` to `guide` around every place: `p = a * guide + b`. Edges of the guide stay edges.
fn guided(guide: &Plane, p: &Plane, r: usize, eps: f32) -> (Plane, Plane) {
    let (mg, mp) = (guide.blur(r), p.blur(r));
    let (gp, gg) = (guide.with(p, |a, b| a * b).blur(r), guide.with(guide, |a, b| a * b).blur(r));
    let mut a = Plane::new(p.w, p.h);
    let mut b = Plane::new(p.w, p.h);
    a.v.par_iter_mut().zip(&mut b.v).enumerate().for_each(|(i, (a, b))| {
        *a = (gp.v[i] - mg.v[i] * mp.v[i]) / (gg.v[i] - mg.v[i] * mg.v[i] + eps).max(1e-12);
        *b = mp.v[i] - *a * mg.v[i];
    });
    (a.blur(r), b.blur(r))
}

/// How many photosites of the sensor one value of the small picture stands for, each way.
const SMALL: usize = 8;
/// Log of how much brighter every spot becomes, as a line over the log of its own brightness.
struct Light {
    a: Plane,
    b: Plane,
    black: f32,
    bend: f32,
}
const DARK: f32 = 1.0 / 4096.0;
fn step(v: f32, a: f32, b: f32) -> f32 {
    let t = ((v - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// How much place `i` counts when light is measured: the middle more than the rims, where people
/// stand, and what is bright anyway (`shown`, 0..1) next to nothing, the less the more light
/// comes from `behind`: a sky must not decide how dark somebody before it becomes.
fn matters(p: &Plane, i: usize, shown: f32, behind: f32) -> f32 {
    let (u, v) = ((i % p.w) as f32 / p.w as f32 * 2.0 - 1.0, (i / p.w) as f32 / p.h as f32 * 2.0 - 1.0);
    (0.35 + 0.65 * (-(u * u + v * v) * 1.2).exp()) * (1.0 - 0.96 * step(shown, 0.70 - 0.22 * behind, 0.95 - 0.27 * behind))
}
/// 0..1: how much brighter the bright parts are than most of the picture.
fn behind(y: &Plane) -> f32 {
    let mut b: Vec<(f32, f32)> = y.v.iter().enumerate().step_by(3).map(|(i, v)| (v.max(DARK), matters(y, i, 0.0, 0.0))).collect();
    b.sort_by(|a, b| a.0.total_cmp(&b.0));
    let all: f32 = b.iter().map(|b| b.1).sum();
    let at = |part: f32| {
        let mut left = all * part;
        b.iter().find(|b| { left -= b.1; left <= 0.0 }).map_or(DARK, |b| b.0)
    };
    step((at(0.9) / at(0.15)).log2(), 3.0, 5.2)
}
/// How far the scene asks to be lifted: once for its lights, once for its shade.
fn needs(y: &Plane, look: &Look) -> (f32, f32) {
    let mut v: Vec<f32> = y.v.iter().copied().step_by(3).collect();
    v.sort_by(f32::total_cmp);
    let at = |q: f32| v[((v.len() - 1) as f32 * q) as usize].max(DARK);
    let short = 0.55 / at(0.99);
    let behind = behind(y);
    let (mut sum, mut all) = (0.0, 1e-6);
    for (i, v) in y.v.iter().enumerate().step_by(3) {
        let k = if look.night { 1.0 } else { matters(y, i, encode((v * short).min(1.0)), behind) };
        (sum, all) = (sum + k * v.max(DARK).ln(), all + k);
    }
    let mean = (sum / all).exp();
    // The darker it is, the darker it should look; and little is gained by lifting what is
    // bright already.
    let goal = if look.night { 0.075 + 0.05 * (mean / 0.02).min(1.0) } else { 0.15 + 0.10 * (mean / 0.05).min(1.0) };
    let long = (goal / mean).clamp(1.0, if look.night { 40.0 } else { 14.0 }).max(0.5 / at(0.98).max(0.02)).min(if look.night { 40.0 } else { 16.0 });
    let short = short.clamp(0.6, long) * look.tune.lights.exp2();
    let long = long.min(short * look.tune.ratio).max(short);
    ((short * look.bright.exp2()).max(0.2), (long * (look.bright + look.shadows).exp2()).max(0.2))
}
/// Shots with different light are thought up from the one there is, and of each the well-lit
/// parts are taken: "Exposure Fusion" (Mertens et al., 2007).
fn fuse(y: &Plane, short: f32, long: f32, look: &Look) -> Light {
    let stops = (long / short).max(1.0).log2();
    let n = (stops.ceil() as usize + 1).clamp(1, 5);
    let levels = ((y.w.min(y.h) as f32).log2() as usize).saturating_sub(2).clamp(1, 7);
    let log = Plane { w: y.w, h: y.h, v: y.v.par_iter().map(|v| (v + DARK).ln()).collect() };
    let shots: Vec<Plane> = (0..n).map(|i| {
        let g = short * (stops * i as f32 / (n - 1).max(1) as f32).exp2();
        Plane { w: y.w, h: y.h, v: y.v.par_iter().map(|v| encode((v * g).min(1.0))).collect() }
    }).collect();
    let mut weights: Vec<Plane> = shots.iter().map(|s| Plane { w: y.w, h: y.h, v: s.v.par_iter().map(|v| (-(v - 0.5).powi(2) / (2.0 * 0.2 * 0.2)).exp() + 1e-5).collect() }).collect();
    let mut sum = weights[0].clone();
    for w in &weights[1..] {
        sum = sum.with(w, |a, b| a + b);
    }
    weights.iter_mut().for_each(|w| *w = w.with(&sum, |a, b| a / b));
    let mut out: Vec<Plane> = vec![];
    for (s, w) in shots.into_iter().zip(weights) {
        let (mut s, mut w) = (s, w);
        for l in 0..levels {
            let part = if l + 1 < levels {
                let less = s.half();
                let fine = s.with(&less.double(s.w, s.h), |a, b| a - b);
                let p = fine.with(&w, |a, b| a * b);
                (s, w) = (less, w.half());
                p
            } else {
                s.with(&w, |a, b| a * b)
            };
            if out.len() <= l { out.push(part) } else { out[l] = out[l].with(&part, |a, b| a + b) }
        }
    }
    let mut all = out.pop().unwrap();
    while let Some(p) = out.pop() {
        all = p.with(&all.double(p.w, p.h), |a, b| a + b);
    }
    // What lies next to each other differs a little more: without it, light from behind looks foggy.
    if !look.night {
        let wide = all.blur((y.w.min(y.h) / 24).max(2));
        all = all.with(&wide, |v, w| v + ((v - w) * 0.28).clamp(-0.06, 0.05));
    }
    let gain = all.with(y, |f, y| ((decode(f.clamp(0.0, 1.0)) + DARK * short) / (y + DARK)).ln());
    let r = (y.w.max(y.h) / if look.night { 48 } else { 36 }).max(2);
    let (a, b) = guided(&log, &gain, r, if look.night { 0.15 } else { 1.2 });
    // The darkest spots become nearly black: that is what takes the haze away.
    let mut v: Vec<f32> = all.v.iter().copied().step_by(3).collect();
    v.sort_by(f32::total_cmp);
    let black = ((v[v.len() / 100] - 0.005).clamp(0.0, 0.11) * look.tune.deep).min(0.16);
    let behind = if look.night { 0.0 } else { behind(y) };
    let (mut mean, mut count) = (0.0, 1e-6);
    for (i, v) in all.v.iter().enumerate().step_by(3) {
        let k = if look.night { 1.0 } else { matters(y, i, encode((y.v[i] * short).min(1.0)), behind) };
        (mean, count) = (mean + k * tone(*v, black, 1.0, 0.5), count + k);
    }
    let mean = mean / count;
    // Few scenes should look darker than this as a whole, unless they are.
    let mid = if look.night { 0.30 } else { 0.44 };
    let (mid, least, most) = if look.mean > 0.0 {
        // `bright` was seen on the screen already.
        // With the light behind what matters, the preview was dark for the sake of the sky.
        let trust = 0.75 * (1.0 - behind);
        let m = mid * (1.0 - trust) + look.mean * trust;
        (if look.night { m.clamp(0.28, 0.60) } else { m.clamp(0.22, 0.74) }, 0.42, 1.6)
    } else {
        ((mid * (look.bright * 0.45).exp2()).clamp(0.05, 0.9), 0.62 * (-look.bright.max(0.0) * 0.5).exp2(), 1.15 * (-look.bright.min(0.0) * 0.8).exp2())
    };
    let mid = (mid * (look.shadows * 0.15 + look.tune.bright * 0.45).exp2()).clamp(0.05, 0.9);
    Light { a, b, black, bend: (f32::ln(mid) / mean.clamp(0.02, 0.98).ln()).clamp(least, most) }
}

/// The most a light may shine beyond white, in stops.
const SHINE: f32 = 2.0;
/// Paper white hides how much brighter lamps, sky and glitter really were: the picture had to push
/// them down to fit them in. Where it did, a screen with more light may give some of it back.
fn lights(y: &Plane, l: &Light, turn: u8) -> Option<lumina::hdr::Map> {
    let gain = |i: usize| l.a.v[i] * (y.v[i] + DARK).ln() + l.b.v[i];
    let shown = |i: usize| tone(encode(((y.v[i]) * gain(i).exp()).min(1.0)), l.black, l.bend, 0.5);
    // What the middling parts got is the measure for all.
    let mut mid: Vec<f32> = (0..y.v.len()).step_by(5).filter(|i| (0.25..0.6).contains(&shown(*i))).map(gain).collect();
    if mid.len() < 32 {
        return None;
    }
    let k = mid.len() / 2;
    let usual = *mid.select_nth_unstable_by(k, f32::total_cmp).1;
    let v = Plane { w: y.w, h: y.h, v: (0..y.v.len()).into_par_iter().map(|i| {
        let lost = ((usual - gain(i)) / std::f32::consts::LN_2).max(0.0) * 0.7;
        // Where the sensor was full, nobody knows how bright it was: rather bright.
        let full = step(y.v[i], 0.85, 1.0) * 0.8;
        ((lost + full) * step(shown(i), 0.55, 0.95) / SHINE).clamp(0.0, 1.0)
    }).collect() }.blur(1);
    if v.v.iter().all(|v| *v < 0.02) {
        return None;
    }
    let px = v.v.iter().flat_map(|v| { let v = (v * 255.0 + 0.5) as u8; [v, v, v, 255] }).collect();
    Some(lumina::hdr::Map { img: lumina::hdr::turned(Image { w: y.w as u32, h: y.h as u32, px }, turn), stops: SHINE })
}

/// What a white wall looks like here, as the sensor's own idea of the light often leaves a tint of
/// leaves or of the open sky: the centre of all that is nearly grey. What has to be done to red,
/// green and blue so that it is grey, and partly so for the warm light people like.
fn cast(c: &[V3]) -> V3 {
    let seen: Vec<[f32; 2]> = c.iter().filter(|c| c.iter().all(|v| *v > 0.002) && c.iter().all(|v| *v < 0.85)).map(|c| [(c[0] / c[1]).ln(), (c[2] / c[1]).ln()]).collect();
    if seen.len() < 64 {
        return [1.0; 3];
    }
    let (mut at, mut part) = ([0.0f32; 2], 0.0);
    for _ in 0..8 {
        let (mut sum, mut all) = ([0.0f32; 2], 0.0);
        for v in &seen {
            let d = (v[0] - at[0]).powi(2) + (v[1] - at[1]).powi(2);
            // Held back to where it began: a meadow is no wall.
            let k = (-d / 0.03 - (v[0] * v[0] + v[1] * v[1]) / 0.08).exp();
            (sum, all) = ([sum[0] + v[0] * k, sum[1] + v[1] * k], all + k);
        }
        at = sum.map(|s| s / all.max(1e-6));
        part = all / seen.len() as f32;
    }
    let sure = step(part, 0.008, 0.04);
    let fix = at.map(|v| v.clamp(-0.2, 0.2) * sure);
    // Less red or blue than green is a tint; more red is an evening.
    let k = [(-fix[0] * if fix[0] > 0.0 { 0.45 } else { 0.85 }).exp(), 1.0, (-fix[1] * if fix[1] < 0.0 { 0.45 } else { 0.7 }).exp()];
    let l = luma(k);
    k.map(|v| v / l)
}
/// Colours as people like to remember them: for red, yellow, green, cyan, blue and magenta and
/// what lies halfway between, how far the hue turns (in sixths of the circle), how strong the
/// colour and how light it becomes. Skin is light and rosy, leaves are fresh without poison, skies
/// deep; tints of cyan and violet in the shade fade.
const STYLE: [[f32; 3]; 12] = [
    [0.02, 1.02, 1.02],
    [-0.02, 0.90, 1.04],
    [0.0, 0.88, 1.05],
    [0.02, 0.98, 1.07],
    [-0.10, 0.98, 1.06],
    [-0.12, 0.84, 1.02],
    [0.10, 0.84, 0.99],
    [0.04, 1.00, 0.97],
    [-0.13, 1.00, 0.96],
    [-0.16, 0.86, 0.98],
    [0.0, 0.88, 1.0],
    [0.04, 0.98, 1.01],
];
fn style(c: V3, l: f32) -> V3 {
    let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = hi - lo;
    if d < 1e-5 || hi <= 0.0 {
        return c;
    }
    let h = if hi == c[0] { (c[1] - c[2]) / d } else if hi == c[1] { 2.0 + (c[2] - c[0]) / d } else { 4.0 + (c[0] - c[1]) / d };
    let h = if h < 0.0 { h + 6.0 } else { h };
    let (i, t) = ((h * 2.0) as usize % 12, (h * 2.0).fract());
    let of = |k: usize| STYLE[i][k] + (STYLE[(i + 1) % 12][k] - STYLE[i][k]) * t;
    // Greys have no hue to speak of.
    let much = step(d / hi, 0.04, 0.30);
    let (turn, strong, light) = (of(0) * much, 1.0 + (of(1) - 1.0) * much, 1.0 + (of(2) - 1.0) * much);
    let h = (h + turn).rem_euclid(6.0);
    let of = |k: f32| { let x = (h - k).rem_euclid(6.0); let x = x.min(6.0 - x); lo + d * (2.0 - x).clamp(0.0, 1.0) };
    let n = [of(0.0), of(2.0), of(4.0)];
    let m = luma(n);
    n.map(|v| (l + (v - m) * strong) * light)
}

/// How many times as strong detail becomes, from waves of two pixels to waves of sixteen; set so
/// that the pictures of the HDR+ dataset have as much of it on every scale as Google's own.
const STRONG: [f32; 4] = [3.1, 2.1, 1.35, 1.08];
/// Part of the noise of a single pixel that is found in each of those: neighbours share some of it,
/// as two of three colours were made up from them.
const SPREAD: [f32; 4] = [0.68, 0.34, 0.16, 0.08];
/// How far above the noise detail begins: lower and nights get rough, higher and they lose what
/// can still be seen.
const DOUBT: f32 = 0.7;
/// By day there is light enough to rather keep a little grain than lose hair, leaves and skin.
const DOUBT_DAY: f32 = 0.3;
/// Detail made stronger and noise made weaker, on every scale by itself.
struct Fine {
    gain: [f32; 4],
    /// How far above the noise something has to be to count as detail, squared.
    doubt: f32,
    /// How much of what passes for noise stays: skies without any grain look painted, and so does skin.
    left: f32,
}
impl Fine {
    /// `noise`: of the light itself, after all shots came together.
    fn new(look: &Look, noise: f32) -> Self {
        // What was enlarged has its detail in wider waves, and none in the finest.
        let up = look.zoom.max(1.0).log2();
        let sharp = (look.sharp * 1.6).exp2();
        let at = |k: f32| if k < -1.0 { 1.0 } else if k < 0.0 { 1.0 + (STRONG[0] - 1.0) * (1.0 + k) } else {
            let (i, t) = ((k as usize).min(3), k.fract());
            let next = STRONG.get(i + 1).copied().unwrap_or(1.0);
            STRONG[i] + (next - STRONG[i]) * t
        };
        // Rooms in the evening are taken for day, but are as noisy as nights.
        let day = if look.night { 0.0 } else { 1.0 - ((noise.max(1e-7) / 1.2e-4).log2() / 2.5).clamp(0.0, 1.0) };
        Fine { gain: std::array::from_fn(|k| 1.0 + (at(k as f32 - up) - 1.0) * sharp), left: 0.12 + 0.18 * day, doubt: (DOUBT + (DOUBT_DAY - DOUBT) * day) * (look.smooth * 3.0).exp2() }
    }
    /// `s`: rows of brightness, `w` wide; `grain`: how noisy each block of four by four is.
    /// Also tells how sure it is, 0..1, that there is something to be seen at all.
    fn of(&self, s: &[f32], w: usize, grain: &[f32], nw: usize) -> (Vec<f32>, Vec<f32>) {
        let h = s.len() / w;
        let mut sure = vec![0.0f32; s.len()];
        let mut out = vec![0.0f32; s.len()];
        let mut now = s.to_vec();
        let (mut half, mut next) = (vec![0.0f32; s.len()], vec![0.0f32; s.len()]);
        for k in 0..4 {
            let d = 1usize << k;
            wide(&now, &mut half, &mut next, w, h, d);
            let least = (SPREAD[k] * SPREAD[k]) * self.doubt;
            now.iter_mut().zip(&next).for_each(|(a, b)| *a -= b);
            // How much goes on around a place, on this scale: of nine places, so that a single one
            // cannot pass for detail.
            for (o, s) in half.chunks_exact_mut(w).zip(now.chunks_exact(w)) {
                let sq = |x: usize| s[x] * s[x];
                for (x, o) in o.iter_mut().enumerate() {
                    *o = sq(x.saturating_sub(d)) + sq(x) + sq((x + d).min(w - 1));
                }
            }
            for y in 0..h {
                let line = |y: usize| &half[y * w..][..w];
                let (up, here, down) = (line(y.saturating_sub(d)), line(y), line((y + d).min(h - 1)));
                let noise = &grain[(y / 4) * nw..][..nw];
                let (row, sure, band) = (&mut out[y * w..][..w], &mut sure[y * w..][..w], &now[y * w..][..w]);
                for x in 0..w {
                    let all = up[x] + here[x] + down[x];
                    let n = noise[x / 4] * noise[x / 4] * least;
                    // One that stands alone is a speck, unless it is far too strong for that: a star.
                    // None of those is dark.
                    let own = band[x] * band[x];
                    let e = if own > n * 80.0 && band[x] > 0.0 { all / 9.0 } else { (all / 9.0).min((all - own) * (1.2 / 8.0)) };
                    let real = ((e - n) / (e + n * 0.5 + 1e-9)).max(0.0);
                    // No grain is as strong as a speck.
                    let most = noise[x / 4] * SPREAD[k] * 2.0;
                    row[x] += band[x] * real * self.gain[k] * (0.25 + 0.75 * real) + band[x].clamp(-most, most) * (1.0 - real) * self.left;
                    if k < 2 {
                        sure[x] += real * 0.5;
                    }
                }
            }
            std::mem::swap(&mut now, &mut next);
        }
        for y in 0..h {
            for x in 0..w {
                let i = y * w + x;
                // Never far beyond what is around, or edges get a glow.
                let (mut lo, mut hi) = (s[i], s[i]);
                for r in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                    for v in &s[r * w + x.saturating_sub(1)..=r * w + (x + 1).min(w - 1)] {
                        (lo, hi) = (lo.min(*v), hi.max(*v));
                    }
                }
                let room = ((hi - lo) * 0.7).min(0.09);
                out[i] = (out[i] + now[i]).clamp(lo - room, hi + room);
            }
        }
        (out, sure)
    }
}
/// Every value becomes the largest one up to `r` away, each way.
fn widest(s: &mut [f32], w: usize, r: usize) {
    let old = s.to_vec();
    for (o, s) in s.chunks_exact_mut(w).zip(old.chunks_exact(w)) {
        for (x, o) in o.iter_mut().enumerate() {
            *o = s[x.saturating_sub(r)..(x + r + 1).min(w)].iter().fold(0.0, |a, b| f32::max(a, *b));
        }
    }
    let old = s.to_vec();
    let h = old.len() / w;
    for (y, o) in s.chunks_exact_mut(w).enumerate() {
        for l in y.saturating_sub(r)..(y + r + 1).min(h) {
            o.iter_mut().zip(&old[l * w..][..w]).for_each(|(o, v)| *o = o.max(*v));
        }
    }
}
/// `s` without its waves of up to `4 * d`: `half` is only a place to work in.
fn wide(s: &[f32], half: &mut [f32], out: &mut [f32], w: usize, h: usize, d: usize) {
    const K: [f32; 3] = [6.0 / 16.0, 4.0 / 16.0, 1.0 / 16.0];
    for (o, s) in half.chunks_exact_mut(w).zip(s.chunks_exact(w)) {
        let sum = |x: usize, l: usize, ll: usize, r: usize, rr: usize| s[x] * K[0] + (s[l] + s[r]) * K[1] + (s[ll] + s[rr]) * K[2];
        let e = (2 * d).min(w / 2);
        for x in (0..e).chain(w - e..w) {
            o[x] = sum(x, x.saturating_sub(d), x.saturating_sub(2 * d), (x + d).min(w - 1), (x + 2 * d).min(w - 1));
        }
        let n = w - 2 * e;
        if n > 0 && e == 2 * d {
            let (a, b, c, f, g) = (&s[..n], &s[d..][..n], &s[2 * d..][..n], &s[3 * d..][..n], &s[4 * d..][..n]);
            for (i, o) in o[e..][..n].iter_mut().enumerate() {
                *o = c[i] * K[0] + (b[i] + f[i]) * K[1] + (a[i] + g[i]) * K[2];
            }
        }
    }
    for (y, o) in out.chunks_exact_mut(w).enumerate() {
        let row = |y: usize| &half[y.min(h - 1) * w..][..w];
        let (a, b, c, f, g) = (row(y.saturating_sub(2 * d)), row(y.saturating_sub(d)), row(y), row(y + d), row(y + 2 * d));
        for (i, o) in o.iter_mut().enumerate() {
            *o = c[i] * K[0] + (b[i] + f[i]) * K[1] + (a[i] + g[i]) * K[2];
        }
    }
}

/// Rows worked on at a time, and how many more are looked at on each side.
const STRIP: usize = 128;
const EDGE: usize = 32;

/// `v`: the sensor's values above black, 0..1, row by row. `noise`: what is left of it, as in
/// [`crate::plus::Burst::noise`].
pub fn picture(about: &Raw, mut v: Vec<f32>, noise: [f32; 2], look: &Look) -> (Image, Option<lumina::hdr::Map>) {
    let (w, h) = (about.w & !1, about.h & !1);
    let full = about.w;
    let look = &look.tuned();
    let tune = &look.tune;
    // Which colour each photosite of a square has.
    let cfa = about.cfa();
    let mut wb = about.neutral.map(|n| 1.0 / n.max(0.05));
    wb.iter_mut().zip(tune.gain).for_each(|(w, g)| *w *= g);
    let least = wb[0].min(wb[1]).min(wb[2]);
    let wb = wb.map(|v| v / least);
    let m = tune.matrix.unwrap_or_else(|| colours(about));

    // Evenly lit and balanced. Where the sensor was full, all colours end at 1: white.
    v.par_chunks_exact_mut(full).enumerate().for_each(|(y, row)| {
        let mut gain = [[1.0f32; 2]; 65];
        let steps = 64;
        for (i, g) in gain.iter_mut().enumerate() {
            for (k, g) in g.iter_mut().enumerate() {
                let c = (y & 1) * 2 + k;
                *g = wb[cfa[c]] * shade(about, i as f32 / steps as f32, y as f32 / about.h.max(2) as f32, about.plane(c));
            }
        }
        let k = steps as f32 / full as f32;
        for (x, v) in row.iter_mut().enumerate() {
            let t = x as f32 * k;
            let i = t as usize;
            let (a, b) = (gain[i][x & 1], gain[i + 1][x & 1]);
            *v = (*v * (a + (b - a) * (t - i as f32))).min(1.0);
        }
    });
    if noise[0] > 3e-4 {
        lone(&mut v, full, w, h, noise, look.night);
    }
    calm(&mut v, full, w, h, &cfa, wb, noise.map(|n| n * (look.smooth * 3.0).exp2() * tune.specks));

    let green = cfa.iter().position(|k| *k == 1).unwrap_or(1);
    let (sw, sh) = (w / SMALL, h / SMALL);
    let mut tiny: Vec<V3> = (0..sw * sh).into_par_iter().map(|i| {
            let (x, y) = (i % sw, i / sw);
            let mut c = [0.0f32; 4];
            for j in 0..SMALL {
                let row = &v[(y * SMALL + j) * full + x * SMALL..][..SMALL];
                row.iter().enumerate().for_each(|(i, v)| c[(j & 1) * 2 + (i & 1)] += v);
            }
            let mut rgb = [0.0f32; 3];
            (0..4).for_each(|i| rgb[cfa[i]] += c[i] / if cfa[i] == 1 { 2.0 } else { 1.0 });
            by(&m, rgb.map(|v| v * 4.0 / (SMALL * SMALL) as f32))
    }).collect();
    // Where the sensor was full it stays white.
    let tint = if look.night { [1.0; 3] } else { cast(&tiny) };
    // Warmth is a matter of taste and comes last, or it would be taken for a cast.
    let warm = look.warm.clamp(-1.0, 1.0);
    let taste = [0.34, 0.03, -0.52].map(|k| (warm * k).exp2());
    let even = luma(taste);
    let tint: V3 = std::array::from_fn(|k| tint[k] * taste[k] / even);
    let untint = |c: V3, full: f32| -> V3 { let t = step(full, 0.80, 0.99); std::array::from_fn(|k| c[k] * (tint[k] + (1.0 - tint[k]) * t)) };
    tiny.par_iter_mut().for_each(|c| *c = untint(*c, luma(*c)));
    let small = Plane { w: sw, h: sh, v: tiny.iter().map(|c| luma(*c).max(0.0)).collect() };
    drop(tiny);
    log::info!("tint {tint:?}");
    let (short, long) = needs(&small, look);
    let light = fuse(&small, short, long, look);
    let map = look.ultra.then(|| lights(&small, &light, about.turn as u8)).flatten();
    // What is lifted a lot needs deeper shade next to it.
    let bend = look.contrast.clamp(-1.0, 1.0) * 0.5 + 0.5 + if look.night { 0.0 } else { (1.0 - light.bend).clamp(0.0, 0.5) * 1.35 };
    let fine = Fine::new(look, noise[0]);
    let vivid = 1.0 + look.vivid.clamp(-1.0, 1.0) * if look.vivid > 0.0 { 0.85 } else { 1.0 };
    let (curved, coloured) = (tune.curved(), tune.colours());
    // The noise of every colour, balanced as it is now.
    let loud: [[f32; 2]; 3] = std::array::from_fn(|c| [noise[0] * wb[c], noise[1] * wb[c] * wb[c]]);
    // How much every place was brightened against the dark corners of the lens, noise and all.
    let lit = Plane::of(17, 13, |x, y| shade(about, x as f32 / 16.0, y as f32 / 12.0, about.plane(green)));

    let mut px = vec![255u8; w * h * 4];
    px.par_chunks_mut(w * 4 * STRIP).enumerate().for_each(|(k, px)| {
        let rows = px.len() / (w * 4);
        let y0 = k * STRIP;
        let (top, end) = (y0.saturating_sub(EDGE) & !1, (y0 + rows + EDGE).min(h));
        let mut rgb = demosaic(&v, full, w, h, top, end, &cfa, &loud);
        // To the colours of screens, with the light of its surroundings.
        let mut shine = vec![0.0f32; rgb.len()];
        // Goes on below black: there is noise on both sides of it, and it has to cancel out.
        let below = tone(light.black + 0.02, light.black, light.bend, bend) / 0.02;
        let shown = |l: f32| {
            let e = if l < 0.0 { l * 12.92 } else { encode(l) };
            if e < light.black + 0.02 { (e - light.black) * below } else { tone(e, light.black, light.bend, bend) }
        };
        // How far noise throws the brightness around, as it will be seen: for blocks of four.
        let (nw, nh) = (w.div_ceil(4), (end - top).div_ceil(4));
        let mut grain = vec![0.0f32; nw * nh];
        // The brightness before anything was done to it, and how much brighter it became.
        let mut plain = vec![[0.0f32; 2]; rgb.len()];
        // Where the sensor was full, and up to three pixels around it: lenses draw coloured
        // lines there.
        let mut rim: Vec<f32> = rgb.iter().map(|c| step(c[0].min(c[1]).min(c[2]), 0.75, 0.97)).collect();
        widest(&mut rim, w, 3);
        for (i, c) in rgb.iter_mut().enumerate() {
            let (x, y) = (i % w, i / w + top);
            let o = untint(by(&m, *c), c[0].min(c[1]).min(c[2]));
            let l = luma(o);
            let (sx, sy) = ((x as f32 + 0.5) / SMALL as f32 - 0.5, (y as f32 + 0.5) / SMALL as f32 - 0.5);
            let s = lit.smooth(x as f32 / w as f32 * 16.0, y as f32 / h as f32 * 12.0);
            // What only noise makes brighter or darker is lit like its surroundings.
            let around = small.smooth(sx, sy);
            let var = (noise[0] * around * s + noise[1] * s * s).max(1e-12);
            let off = l - around;
            let seen = (around + off * (off * off / (off * off + var * 4.0))).max(0.0);
            let g = (light.a.smooth(sx, sy) * (seen + DARK).ln() + light.b.smooth(sx, sy)).exp().clamp(0.05, 64.0);
            *c = o;
            plain[i] = [l, g];
            shine[i] = shown(l * g);
            if x % 4 == 1 && (y - top) % 4 == 1 {
                let l = around.max(0.0);
                grain[(y - top) / 4 * nw + x / 4] = (shown((l + var.sqrt()) * g) - shown(l * g)).abs();
            }
        }
        let (better, sure) = fine.of(&shine, w, &grain, nw);
        for y in 0..rows {
            let r = y0 - top + y;
            for x in 0..w {
                let i = r * w + x;
                let want = better[i].clamp(0.0, 1.0);
                let want = decode(if curved { tune.curve(want) } else { want });
                let [l, g] = plain[i];
                // Where all is noise, colour and brightness are those of a few pixels together.
                let few = |f: &dyn Fn(usize) -> f32| {
                    let (u, d) = (r.saturating_sub(2), (r + 2).min(end - top - 1));
                    let (a, b) = (x.saturating_sub(2), (x + 2).min(w - 1));
                    f(i) * 0.2 + (f(r * w + a) + f(r * w + b) + f(u * w + x) + f(d * w + x) + f(u * w + a) + f(u * w + b) + f(d * w + a) + f(d * w + b)) * 0.1
                };
                let t = sure[i];
                let own = if t < 0.98 { let l0 = few(&|i| plain[i][0]); l0 + (l - l0) * t } else { l };
                let c: V3 = std::array::from_fn(|k| {
                    let d = rgb[i][k] - l;
                    if t < 0.98 { let d0 = few(&|i| rgb[i][k] - plain[i][0]); d0 + (d - d0) * t } else { d }
                });
                let c = if coloured { tune.colour(c) } else { c };
                let c = style([c[0] + own, c[1] + own, c[2] + own], own);
                // Lighter or darker than it was, for some colours.
                let light = luma(c) / own.max(1e-6);
                let want = if own > 1e-5 { want * (1.0 + (light - 1.0) * (1.0 - want)) } else { want };
                let now = luma(c);
                let mut c = c.map(|v| v - now);
                let edge = rim[i] * step(1.0 - shine[i], 0.12, 0.40);
                if edge > 0.0 {
                    // Violet, blue and cyan come from the lens; green and yellow may be leaves.
                    let k = if c[2] > c[1] || c[2] > c[0] { 0.85 } else if c[0] > c[1] { 0.45 } else { 0.15 };
                    c = c.map(|v| v * (1.0 - edge * k));
                }
                // The same light in less or more colour: towards white where it gets too bright.
                let k = (want / own.max(1e-6)).min(g * 4.0);
                // The deepest shade has next to none: what is there came with the noise.
                // And what is strong already needs no help: faces by lamplight, meadows in the sun.
                let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
                let much = ((hi - lo) / (hi + now).max(1e-6)).clamp(0.0, 1.0);
                let mut strong = vivid * (1.42 - 0.34 * much) * (0.45 + 0.55 * step(better[i], 0.04, 0.22));
                // Colours no screen has lose strength, not their hue.
                let low = c[0].min(c[1]).min(c[2]) * k;
                if want + low * strong < 0.0 {
                    strong = (want / -low).min(strong);
                }
                let mut o = c.map(|v| want + v * k * strong);
                let most = o[0].max(o[1]).max(o[2]);
                // Evening skies and lamps rather get a little darker than white.
                let want = if most > 1.0 {
                    let less = ((most - 1.0) * 0.6).min(want * 0.35);
                    o = o.map(|v| v - less * (v / most).max(0.0));
                    luma(o)
                } else { want };
                let most = o[0].max(o[1]).max(o[2]);
                if most > 1.0 {
                    let t = (1.0 - want) / (most - want).max(1e-6);
                    o = o.map(|v| want + (v - want) * t);
                }
                let d = &mut px[(y * w + x) * 4..][..3];
                for (d, v) in d.iter_mut().zip(o) {
                    *d = (encode(v.clamp(0.0, 1.0)) * 255.0 + 0.5) as u8;
                }
            }
        }
    });
    let img = Image { w: w as u32, h: h as u32, px };
    (lumina::hdr::turned(img, about.turn as u8), map)
}
/// A gentle S: deeper shade, clearer lights.
fn tone(x: f32, black: f32, bend: f32, deep: f32) -> f32 {
    let x = ((x - black) / (1.0 - black)).clamp(0.0, 1.0);
    // Lifting is for the shade: skies keep their blue.
    let up = x.powf(bend);
    let x = if bend < 1.0 { up + (x - up) * step(x, 0.35, 0.90) } else { up };
    let s = x * x * (3.0 - 2.0 * x);
    // More than all of it, and the deepest shade would turn round.
    x + (s - x) * deep.min(1.0)
}
/// How much a place (0..1) has to be brightened for photosite `c` of the order R, G, G, B.
pub fn shade(r: &Raw, x: f32, y: f32, c: usize) -> f32 {
    let Some((cols, rows, v)) = &r.shade else { return 1.0 };
    if *cols < 2 || *rows < 2 || v.len() != cols * rows * 4 {
        return 1.0;
    }
    let (x, y) = (x.clamp(0.0, 1.0) * (cols - 1) as f32, y.clamp(0.0, 1.0) * (rows - 1) as f32);
    let (i, j) = ((x as usize).min(cols - 2), (y as usize).min(rows - 2));
    let (p, q) = (x - i as f32, y - j as f32);
    let at = |i: usize, j: usize| v[(j * cols + i) * 4 + c];
    (at(i, j) * (1.0 - p) + at(i + 1, j) * p) * (1.0 - q) + (at(i, j + 1) * (1.0 - p) + at(i + 1, j + 1) * p) * q
}
/// In poor light single photosites stray far from all eight of their colour around them. They are
/// taken back to the nearest of those; but at night a bright one may be a star.
fn lone(v: &mut [f32], full: usize, w: usize, h: usize, noise: [f32; 2], night: bool) {
    let old = v.to_vec();
    v.par_chunks_exact_mut(full).take(h).enumerate().skip(2).take(h.saturating_sub(4)).for_each(|(y, out)| {
        let (a, b, c) = (&old[(y - 2) * full..][..w], &old[y * full..][..w], &old[(y + 2) * full..][..w]);
        for x in 2..w.max(4) - 2 {
            let all = [a[x - 2], a[x], a[x + 2], b[x - 2], b[x + 2], c[x - 2], c[x], c[x + 2]];
            // The second from either end, as strays may come in pairs.
            let (mut lo, mut less, mut hi, mut more) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for v in all {
                if v < lo { (lo, less) = (v, lo) } else if v < less { less = v }
                if v > hi { (hi, more) = (v, hi) } else if v > more { more = v }
            }
            let room = (noise[0] * ((less + more) * 0.5).max(0.0) + noise[1]).sqrt();
            out[x] = b[x].clamp(less - room, if night { f32::MAX } else { more + room });
        }
    });
}
/// Takes the coloured specks out: how red and blue differ from green changes only where green
/// does.
fn calm(v: &mut [f32], full: usize, w: usize, h: usize, cfa: &[usize; 4], wb: V3, noise: [f32; 2]) {
    let (pw, ph) = (w / 2, h / 2);
    let green: Vec<usize> = (0..4).filter(|i| cfa[*i] == 1).collect();
    let get = |v: &[f32], i: usize, x: usize, y: usize| v[(y * 2 + i / 2) * full + x * 2 + i % 2];
    let g = Plane::of(pw, ph, |x, y| (get(v, green[0], x, y) + get(v, green[1], x, y)) * 0.5);
    for c in [0, 2] {
        let at = cfa.iter().position(|k| *k == c).unwrap();
        let first = Plane::of(pw, ph, |x, y| get(v, at, x, y) - g.v[y * pw + x]);
        let mut d = first.clone();
        // Both what the light itself brings and what the electronics add, at a middling light.
        let eps = (noise[0] * 0.1 + noise[1]) * wb[c] * wb[c] * 6.0;
        // In poor light the noise has wide spots as well, which only a wider look takes out.
        let poor = step((noise[0].max(1e-7) / 1e-4).log2(), 0.0, 3.0);
        for (r, much) in [(3, 1.0), (14, poor)] {
            if much <= 0.0 {
                continue;
            }
            let (a, b) = guided(&g, &d, r, eps);
            d.v.par_iter_mut().enumerate().for_each(|(i, d)| {
                let e = g.v[i];
                // Only what noise can explain is taken away; real colour stands out of it.
                let var = (noise[0] * e.max(0.0) + noise[1]) * wb[c] * wb[c];
                let off = a.v[i] * e + b.v[i] - *d;
                *d += off * much / (1.0 + off * off / (var * 40.0 + 1e-9));
            });
        }
        v.par_chunks_exact_mut(full * 2).take(ph).enumerate().for_each(|(y, rows)| {
            for x in 0..pw {
                let i = y * pw + x;
                rows[at / 2 * full + x * 2 + at % 2] += d.v[i] - first.v[i];
            }
        });
    }
}
/// The two missing colours of every photosite in rows `top..end`: green along the calmer way,
/// the others by how they differ from green. `loud`: the noise of each colour; what it explains
/// must not get from one colour into another.
#[allow(clippy::too_many_arguments)]
fn demosaic(v: &[f32], full: usize, w: usize, h: usize, top: usize, end: usize, cfa: &[usize; 4], loud: &[[f32; 2]; 3]) -> Vec<V3> {
    let at = |x: isize, y: isize| {
        // Mirrored at the borders, which keeps the pattern.
        let m = |i: isize, n: usize| { let n = n as isize; (if i < 0 { -i } else if i >= n { 2 * n - 2 - i } else { i }) as usize };
        v[m(y, h) * full + m(x, w)]
    };
    let kind = |x: usize, y: usize| cfa[(y & 1) * 2 + (x & 1)];
    // Green, two rows more on each side.
    let (t, e) = (top as isize - 2, end as isize + 2);
    let mut green = vec![0.0f32; w * (e - t) as usize];
    for y in t..e {
        let row = &mut green[(y - t) as usize * w..][..w];
        let own = (y.rem_euclid(2)) as usize;
        for (x, o) in row.iter_mut().enumerate() {
            let xi = x as isize;
            let c = at(xi, y);
            if cfa[own * 2 + (x & 1)] == 1 {
                *o = c;
                continue;
            }
            let (l, r, u, d) = (at(xi - 1, y), at(xi + 1, y), at(xi, y - 1), at(xi, y + 1));
            let (ll, rr, uu, dd) = (at(xi - 2, y), at(xi + 2, y), at(xi, y - 2), at(xi, y + 2));
            let gh = (l - r).abs() + (2.0 * c - ll - rr).abs() + 0.5 * ((at(xi - 3, y) - l).abs() + (at(xi + 3, y) - r).abs());
            let gv = (u - d).abs() + (2.0 * c - uu - dd).abs() + 0.5 * ((at(xi, y - 3) - u).abs() + (at(xi, y + 3) - d).abs());
            let n = loud[cfa[own * 2 + (x & 1)]];
            let var = n[0] * ((ll + rr + uu + dd) * 0.25).max(0.0) + n[1];
            let more = |d: f32| d * (d * d / (d * d + var * 1.5 + 1e-12));
            let hor = (l + r) * 0.5 + more((2.0 * c - ll - rr) * 0.25);
            let ver = (u + d) * 0.5 + more((2.0 * c - uu - dd) * 0.25);
            let (a, b) = (1.0 / (gh * gh + var * 6.0 + 1e-7), 1.0 / (gv * gv + var * 6.0 + 1e-7));
            let g = (hor * a + ver * b) / (a + b);
            // Never far beyond its neighbours.
            let (lo, hi) = (l.min(r).min(u).min(d), l.max(r).max(u).max(d));
            let room = (hi - lo) * 0.5;
            *o = g.clamp(lo - room, hi + room);
        }
    }
    let g = |x: isize, y: isize| { let x = if x < 0 { -x } else if x >= w as isize { 2 * w as isize - 2 - x } else { x }; green[(y - t) as usize * w + x as usize] };
    let mut out = Vec::with_capacity(w * (end - top));
    for y in top..end {
        let yi = y as isize;
        for x in 0..w {
            let xi = x as isize;
            let here = g(xi, yi);
            let diff = |dx: isize, dy: isize| at(xi + dx, yi + dy) - g(xi + dx, yi + dy);
            let k = kind(x, y);
            let mut c = [0.0, here, 0.0];
            if k == 1 {
                let side = kind(x ^ 1, y);
                c[side] = here + (diff(-1, 0) + diff(1, 0)) * 0.5;
                c[2 - side] = here + (diff(0, -1) + diff(0, 1)) * 0.5;
            } else {
                c[k] = at(xi, yi);
                // The calmer of the two slants.
                let (a, b, p, q) = (diff(-1, -1), diff(1, 1), diff(1, -1), diff(-1, 1));
                let (s, z) = ((g(xi - 1, yi - 1) - g(xi + 1, yi + 1)).abs() + (a - b).abs(), (g(xi + 1, yi - 1) - g(xi - 1, yi + 1)).abs() + (p - q).abs());
                let (i, j) = (1.0 / (s * s + 1e-7), 1.0 / (z * z + 1e-7));
                c[2 - k] = here + ((a + b) * i + (p + q) * j) * 0.5 / (i + j);
            }
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lifting_keeps_the_order_of_light() {
        for bend in [0.42, 0.6, 0.9, 1.0, 1.5] {
            for deep in [0.0, 0.5, 1.2] {
                let v: Vec<f32> = (0..=500).map(|i| tone(i as f32 / 500.0, 0.03, bend, deep)).collect();
                assert!(v.windows(2).all(|p| p[1] >= p[0] - 1e-5) && (v[500] - 1.0).abs() < 1e-4, "{bend} {deep}");
            }
        }
    }
    #[test]
    fn taste_makes_colours_warmer_and_stronger() {
        let about = Raw { w: 256, h: 256, white: 1, neutral: [1.0; 3], ..Default::default() };
        let cfa = about.cfa();
        // A grey wall next to a red one, lit so that neither end of the range is near.
        let of = |x: usize, c: usize| if x < 128 { 0.25 } else { [0.32, 0.20, 0.18][c] };
        let v: Vec<f32> = (0..256 * 256).map(|i| of(i % 256, cfa[(i / 256 % 2) * 2 + i % 2])).collect();
        let at = |warm: f32, vivid: f32, x: usize| {
            let (i, _) = picture(&about, v.clone(), [1e-6, 1e-8], &Look { mean: 0.45, warm, vivid, ..Default::default() });
            let p = &i.px[(128 * i.w as usize + x) * 4..][..3];
            [p[0] as i32, p[1] as i32, p[2] as i32]
        };
        let (grey, warm, cool) = (at(0.0, 0.0, 64), at(0.10, 0.21, 64), at(-0.10, 0.0, 64));
        assert!((grey[0] - grey[2]).abs() < 5 && warm[0] - warm[2] > grey[0] - grey[2] + 4 && cool[0] < cool[2], "{grey:?} {warm:?} {cool:?}");
        let (plain, strong) = (at(0.0, 0.0, 192), at(0.0, 0.21, 192));
        assert!(strong[0] - strong[1] > plain[0] - plain[1] + 3, "{plain:?} {strong:?}");
    }
    #[test]
    fn strays_go_and_stars_and_edges_stay() {
        let (w, h) = (16usize, 16usize);
        let mut v: Vec<f32> = (0..w * h).map(|i| if i % w < 8 { 0.1 } else { 0.5 }).collect();
        let edge = v.clone();
        v[5 * w + 4] = 0.0;
        v[9 * w + 11] = 1.0;
        let (mut day, mut night) = (v.clone(), v);
        lone(&mut day, w, w, h, [1e-3, 1e-7], false);
        lone(&mut night, w, w, h, [1e-3, 1e-7], true);
        assert!(day.iter().zip(&edge).all(|(a, b)| (a - b).abs() < 0.03));
        assert!(night[9 * w + 11] == 1.0 && night[5 * w + 4] > 0.08);
        // Nothing to look around in.
        lone(&mut [0.5; 4], 2, 2, 2, [1e-3, 1e-7], false);
    }
    #[test]
    fn tints_go_and_colours_stay() {
        // A white wall in the shade of leaves, and much that is really green.
        let wall = [0.24, 0.28, 0.27];
        let mut c = vec![wall; 300];
        c.extend(vec![[0.05, 0.12, 0.02]; 1500]);
        let k = cast(&c);
        let (r, b) = (wall[0] * k[0] / (wall[1] * k[1]), wall[2] * k[2] / (wall[1] * k[1]));
        assert!(r > 0.94 && r < 1.02 && b > 0.95 && b < 1.03, "{k:?}");
        // Nothing but meadow: nobody knows.
        assert!(cast(&vec![[0.05, 0.12, 0.02]; 2000]).iter().all(|k| (k - 1.0).abs() < 0.02));
        // Skin stays skin, grey stays grey.
        let o = style([0.5, 0.3, 0.2], luma([0.5, 0.3, 0.2]));
        assert!(o[0] > o[1] && o[1] > o[2]);
        assert!(style([0.2; 3], 0.2).iter().all(|v| (v - 0.2).abs() < 1e-4));
    }
    /// Somebody before a bright window, and a preview made dark by it.
    #[test]
    fn who_stands_before_the_light_can_be_seen() {
        let (w, h) = (1024usize, 768usize);
        let inside = |x: usize, y: usize| (380..640).contains(&x) && y > 200;
        let v: Vec<f32> = (0..w * h).map(|i| if inside(i % w, i / w) { 0.004 + 0.016 * ((i % w / 16 + i / w / 16) % 2) as f32 } else { 0.55 }).collect();
        let about = Raw { w, h, white: 1, neutral: [1.0; 3], ..Default::default() };
        let (i, _) = picture(&about, v, [1e-5, 1e-7], &Look { mean: 0.35, ..Default::default() });
        let at = |x: usize, y: usize| (0..32 * 32).map(|k| i.px[((y + k / 32) * i.w as usize + x + k % 32) * 4 + 1] as u32).sum::<u32>() / 1024;
        let (who, sky) = (at(496, 496), at(100, 300));
        assert!(who > 60 && sky < 253 && sky > who, "{who} {sky}");
    }
}
