//! Music for slideshows, composed and played by this file: no recordings, so nothing to license.
use anyhow::Result;
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const RATE: u32 = 44_100;
/// The name of each piece, in English and Indonesian.
pub const MOODS: [(&str, &str); 6] = [("Quiet Morning", "Pagi Tenang"), ("Sunny Road", "Jalan Cerah"), ("Horizon", "Cakrawala"), ("Late Café", "Kafe Malam"), ("City Lights", "Lampu Kota"), ("Lullaby", "Nina Bobo")];
const VERSION: u32 = 1;

struct Rng(u32);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Voice {
    Piano,
    Pad,
    Pluck,
    Electric,
    Bell,
    Bass,
    Kick,
    Snare,
    Hat,
    Shaker,
}

/// The piece as a ring: whatever rings on past the end is heard at the start again, so it loops
/// without a seam.
struct Mix {
    l: Vec<f32>,
    r: Vec<f32>,
    /// What goes to the reverb.
    wet: Vec<f32>,
    beat: f32, // seconds
    rng: Rng,
}
fn hz(note: f32) -> f32 {
    440.0 * 2f32.powf((note - 69.0) / 12.0)
}
impl Mix {
    fn new(bpm: f32, beats: usize) -> Self {
        let n = (beats as f32 * 60.0 / bpm * RATE as f32) as usize;
        Mix { l: vec![0.0; n], r: vec![0.0; n], wet: vec![0.0; n], beat: 60.0 / bpm, rng: Rng(0x9E37_79B9) }
    }
    /// `at` and `len` in beats; `pan` from -1 to 1; `send` is the share for the reverb.
    fn play(&mut self, v: Voice, at: f32, len: f32, note: f32, vel: f32, pan: f32, send: f32) {
        // Nobody plays exactly on the grid, nor equally hard.
        let human = if matches!(v, Voice::Kick | Voice::Pad) { 0.0 } else { self.rng.next() * 0.007 };
        let vel = vel * (1.0 + self.rng.next() * 0.09);
        let start = ((at * self.beat + human).max(0.0) * RATE as f32) as usize;
        let len = len * self.beat;
        let sr = RATE as f32;
        let f = hz(note);
        let tail = match v {
            Voice::Piano => len + 1.4,
            Voice::Pad => len + 1.2,
            Voice::Pluck => 1.6,
            Voice::Electric => len + 0.7,
            Voice::Bell => 2.4,
            Voice::Bass => len + 0.08,
            Voice::Kick => 0.34,
            Voice::Snare => 0.24,
            Voice::Hat => 0.07,
            Voice::Shaker => 0.10,
        };
        let n = (tail * sr) as usize;
        let mut out = vec![0f32; n];
        match v {
            Voice::Piano => {
                // Partials of a struck string: slightly sharp, the higher the shorter.
                for k in 1..=9 {
                    let fk = f * k as f32 * (1.0 + 0.0004 * (k * k) as f32).sqrt();
                    if fk > 9000.0 {
                        break;
                    }
                    let a = 1.0 / (k as f32).powf(1.25 + 0.55 * (1.0 - vel)) * if k == 7 { 0.3 } else { 1.0 };
                    let decay = (0.55 + 0.0011 * fk) * (1.0 + 0.25 * k as f32);
                    for (det, g) in [(1.0, 0.6), (1.0009, 0.4)] {
                        osc(&mut out, fk * det, a * g, |t| (-t * decay).exp());
                    }
                }
                let mut low = 0.0;
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    // The felt of the hammer.
                    low += (self.rng.next() - low) * 0.12;
                    *s = (*s + low * 0.5 * (-t * 90.0).exp()) * (t / 0.004).min(1.0) * if t > len { (-(t - len) * 4.5).exp() } else { 1.0 };
                }
            }
            Voice::Pad => {
                for (det, ph) in [(0.9965, 0.1), (1.0, 0.4), (1.0037, 0.7)] {
                    for k in 1..=8 {
                        let fk = f * k as f32 * det;
                        if fk > 5000.0 {
                            break;
                        }
                        let a = 0.34 / (k as f32).powf(1.75);
                        osc(&mut out, fk, a, |t| 1.0 + 0.16 * (t * 0.8 * TAU + ph * TAU + k as f32).sin());
                    }
                }
                let rise = (len * 0.4).min(1.1);
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    let up = (t / rise).min(1.0);
                    let down = (1.0 - (t - len) / 1.2).clamp(0.0, 1.0);
                    *s *= up * up * (3.0 - 2.0 * up) * down * down;
                }
            }
            Voice::Pluck => {
                // Karplus-Strong: a burst of noise going round a short string.
                let p = sr / f;
                let size = p as usize;
                let frac = p - size as f32;
                let mut s: Vec<f32> = (0..size + 2).map(|_| self.rng.next()).collect();
                for _ in 0..2 {
                    for i in 1..s.len() {
                        s[i] = s[i] * 0.55 + s[i - 1] * 0.45;
                    }
                }
                let keep = 0.5f32.powf(1.0 / (f * 0.42)).min(0.9985);
                let (mut i, m, mut last) = (0usize, s.len(), 0.0);
                for o in out.iter_mut() {
                    let a = s[i % m];
                    let b = s[(i + 1) % m];
                    let c = a * (1.0 - frac) + b * frac;
                    let y = (c * 0.52 + last * 0.48) * keep;
                    last = c;
                    s[(i + size) % m] = y;
                    *o = c * 1.9;
                    i += 1;
                }
                let e = n.min(2000);
                for k in 0..e {
                    out[n - 1 - k] *= k as f32 / e as f32;
                }
            }
            Voice::Electric => {
                let (mut p, mut q) = (0.0f32, 0.0f32);
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    p = (p + f / sr).fract();
                    q = (q + f * 14.0 / sr).fract();
                    let tine = (q * TAU).sin() * 0.13 * vel * (-t * 14.0).exp();
                    let body = ((p * TAU) + (p * TAU).sin() * 0.85 * vel * (-t * 2.6).exp() + tine * 3.0).sin();
                    let gone = if t > len { (-(t - len) * 7.0).exp() } else { 1.0 };
                    *s = body * (-t * 1.15).exp() * (t / 0.003).min(1.0) * gone * (1.0 + 0.14 * (t * 4.6 * TAU).sin());
                }
            }
            Voice::Bell => {
                for (k, a, d) in [(1.0, 1.0, 1.7), (2.0, 0.35, 2.6), (3.01, 0.22, 4.0), (5.43, 0.10, 7.0)] {
                    osc(&mut out, f * k, a, |t| (-t * d).exp() * (t / 0.002).min(1.0));
                }
            }
            Voice::Bass => {
                for (k, a) in [(1.0, 1.0), (2.0, 0.34), (3.0, 0.12)] {
                    osc(&mut out, f * k, a, |t| (-t * (0.9 + k * 0.7)).exp() * (t / 0.006).min(1.0) * (1.0 - (t - len) / 0.08).clamp(0.0, 1.0));
                }
            }
            Voice::Kick => {
                let mut p = 0.0f32;
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    p += (46.0 + 120.0 * (-t * 38.0).exp()) / sr;
                    *s = (p * TAU).sin() * (-t * 11.0).exp() * (t / 0.0012).min(1.0);
                }
            }
            Voice::Snare => {
                let (mut lo, mut band, mut p) = (0.0f32, 0.0f32, 0.0f32);
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    let w = self.rng.next();
                    lo += (w - lo) * 0.35;
                    band += (lo - band) * 0.08;
                    p += 185.0 / sr;
                    *s = ((lo - band) * 1.1 * (-t * 21.0).exp() + (p * TAU).sin() * 0.4 * (-t * 28.0).exp()) * (t / 0.001).min(1.0);
                }
            }
            Voice::Hat | Voice::Shaker => {
                let (mut lo, d) = (0.0f32, if v == Voice::Hat { 75.0 } else { 45.0 });
                for (i, s) in out.iter_mut().enumerate() {
                    let t = i as f32 / sr;
                    let w = self.rng.next();
                    lo += (w - lo) * 0.6;
                    *s = (w - lo) * (-t * d).exp() * (t / if v == Voice::Hat { 0.0005 } else { 0.018 }).min(1.0);
                }
            }
        }
        let (gl, gr) = ((0.5 * (1.0 - pan)).sqrt() * 1.414, (0.5 * (1.0 + pan)).sqrt() * 1.414);
        let all = self.l.len();
        for (i, s) in out.into_iter().enumerate() {
            let k = (start + i) % all;
            let s = s * vel;
            self.l[k] += s * gl;
            self.r[k] += s * gr;
            self.wet[k] += s * send;
        }
    }
    /// Reverb, a gentle ceiling and a level that suits all pieces.
    fn finish(mut self, room: f32) -> Vec<i16> {
        let n = self.l.len();
        let wet = &self.wet;
        let echo = |shift: usize| {
            let combs = [1557, 1617, 1491, 1422, 1277, 1356, 1188, 1116].map(|d: usize| d + shift);
            let mut sum = vec![0f32; n];
            for d in combs {
                let mut buf = vec![0f32; d];
                let mut low = 0.0f32;
                // Twice around: the first lap only fills the room.
                for lap in 0..2 {
                    for i in 0..n {
                        let k = (lap * n + i) % d;
                        let y = buf[k];
                        low = y * 0.72 + low * 0.28;
                        buf[k] = wet[i] * 0.03 + low * (0.80 + 0.13 * room);
                        if lap == 1 {
                            sum[i] += y;
                        }
                    }
                }
            }
            for d in [556, 441, 341, 225].map(|d: usize| d + shift) {
                let mut buf = vec![0f32; d];
                for lap in 0..2 {
                    for i in 0..n {
                        let k = (lap * n + i) % d;
                        let (y, x) = (buf[k], sum[i]);
                        buf[k] = x + y * 0.5;
                        if lap == 1 {
                            sum[i] = y - x;
                        }
                    }
                }
            }
            sum
        };
        // Both ears at once.
        let (l, r) = std::thread::scope(|s| {
            let l = s.spawn(|| echo(0));
            let r = echo(23);
            (l.join().unwrap(), r)
        });
        self.l.iter_mut().zip(&l).for_each(|(a, b)| *a += b);
        self.r.iter_mut().zip(&r).for_each(|(a, b)| *a += b);
        let rms = (self.l.iter().chain(&self.r).map(|v| v * v).sum::<f32>() / (2 * n) as f32).sqrt().max(1e-6);
        let g = 0.125 / rms;
        self.l.iter().zip(&self.r).flat_map(|(a, b)| [a, b].map(|v| ((v * g).tanh() * 31_000.0) as i16)).collect()
    }
}
/// Adds a sine with an envelope. The rotation keeps this many times faster than `sin`.
fn osc(out: &mut [f32], f: f32, a: f32, env: impl Fn(f32) -> f32) {
    let w = TAU * f / RATE as f32;
    let (s, c) = w.sin_cos();
    let (mut x, mut y) = (1.0f32, 0.0f32);
    let mut e0 = env(0.0);
    // The envelope moves slowly: a new value every 32 samples, straight lines between.
    for (b, part) in out.chunks_mut(32).enumerate() {
        let e1 = env(((b + 1) * 32) as f32 / RATE as f32);
        for (i, o) in part.iter_mut().enumerate() {
            *o += y * a * (e0 + (e1 - e0) * i as f32 / 32.0);
            (x, y) = (x * c - y * s, x * s + y * c);
        }
        let k = 1.5 - 0.5 * (x * x + y * y);
        (x, y) = (x * k, y * k);
        e0 = e1;
    }
}

/// One chord per bar: a bass note and the notes above it.
type Bar = (f32, [f32; 4]);

fn compose(mood: usize) -> Vec<i16> {
    use Voice::*;
    match mood {
        // Quiet Morning: a slow piano over warm strings.
        0 => {
            let bars: [Bar; 8] = [(41.0, [57.0, 60.0, 64.0, 67.0]), (40.0, [55.0, 60.0, 64.0, 67.0]), (38.0, [57.0, 60.0, 65.0, 69.0]), (43.0, [55.0, 59.0, 62.0, 67.0]), (45.0, [57.0, 60.0, 64.0, 67.0]), (41.0, [57.0, 60.0, 65.0, 69.0]), (36.0, [55.0, 60.0, 64.0, 67.0]), (43.0, [55.0, 60.0, 62.0, 67.0])];
            let tune: [&[(f32, f32, f32)]; 8] = [&[(0.0, 2.0, 76.0), (2.0, 1.0, 79.0), (3.0, 1.0, 76.0)], &[(0.0, 3.0, 74.0)], &[(0.0, 2.0, 72.0), (2.0, 2.0, 77.0)], &[(0.0, 3.0, 74.0), (3.0, 1.0, 71.0)], &[(0.0, 2.0, 72.0), (2.0, 1.0, 76.0), (3.0, 1.0, 79.0)], &[(0.0, 2.0, 81.0), (2.0, 2.0, 77.0)], &[(0.0, 2.0, 79.0), (2.0, 2.0, 76.0)], &[(0.0, 4.0, 74.0)]];
            let mut m = Mix::new(70.0, 64);
            for b in 0..16 {
                let (at, (bass, c)) = (b as f32 * 4.0, bars[b % 8]);
                m.play(Piano, at, 3.6, bass, 0.50, -0.2, 0.3);
                for (i, n) in [0, 1, 2, 3, 2, 1, 2, 1].into_iter().enumerate() {
                    m.play(Piano, at + i as f32 * 0.5, 1.4, c[n], if i == 0 { 0.34 } else { 0.25 }, -0.15 + n as f32 * 0.12, 0.4);
                }
                for n in c {
                    m.play(Pad, at, 4.0, n, 0.10, (n - 62.0) * 0.05, 0.6);
                }
                // The tune rests in the first four bars and comes back an octave of light above.
                if b >= 4 {
                    for (t, l, n) in tune[b % 8] {
                        m.play(Piano, at + t, l + 0.3, *n, 0.50, 0.15, 0.6);
                        if b >= 12 {
                            m.play(Bell, at + t, *l, n + 12.0, 0.055, 0.3, 0.9);
                        }
                    }
                }
            }
            m.finish(0.7)
        }
        // Sunny Road: picked strings, hand claps and a whistled line.
        1 => {
            let bars: [Bar; 8] = [(48.0, [60.0, 64.0, 67.0, 72.0]), (43.0, [59.0, 62.0, 67.0, 71.0]), (45.0, [60.0, 64.0, 69.0, 72.0]), (41.0, [60.0, 65.0, 69.0, 72.0]), (48.0, [60.0, 64.0, 67.0, 72.0]), (43.0, [59.0, 62.0, 67.0, 74.0]), (41.0, [57.0, 60.0, 65.0, 72.0]), (43.0, [59.0, 62.0, 67.0, 71.0])];
            let tune: [&[(f32, f32)]; 8] = [&[(0.0, 79.0), (0.5, 76.0), (1.0, 79.0), (2.5, 84.0)], &[(0.0, 83.0), (1.0, 79.0), (2.0, 74.0)], &[(0.0, 76.0), (0.5, 72.0), (1.0, 76.0), (2.5, 81.0)], &[(0.0, 79.0), (1.0, 77.0), (2.0, 76.0), (3.0, 74.0)], &[(0.0, 79.0), (0.5, 76.0), (1.0, 79.0), (2.5, 84.0)], &[(0.0, 86.0), (1.0, 83.0), (2.0, 79.0)], &[(0.0, 81.0), (1.0, 79.0), (2.0, 77.0), (3.0, 76.0)], &[(0.0, 74.0), (1.5, 79.0)]];
            let mut m = Mix::new(108.0, 96);
            for b in 0..24 {
                let (at, (bass, c)) = (b as f32 * 4.0, bars[b % 8]);
                // Down, down-up, up-down-up: the strum of a ukulele.
                for (t, up, v) in [(0.0, false, 0.42), (1.0, false, 0.32), (1.5, true, 0.24), (2.5, true, 0.27), (3.0, false, 0.33), (3.5, true, 0.24)] {
                    for i in 0..4 {
                        let k = if up { 3 - i } else { i };
                        m.play(Pluck, at + t + i as f32 * 0.028, 0.5, c[k], v, -0.25, 0.25);
                    }
                }
                m.play(Bass, at, 1.3, bass - 12.0, 0.52, 0.0, 0.02);
                m.play(Bass, at + 2.0, 0.9, bass - 5.0, 0.38, 0.0, 0.02);
                if b >= 4 {
                    m.play(Kick, at, 0.0, 0.0, 0.55, 0.0, 0.0);
                    m.play(Kick, at + 2.0, 0.0, 0.0, 0.50, 0.0, 0.0);
                    for t in [1.0, 3.0] {
                        m.play(Snare, at + t, 0.0, 0.0, 0.26, 0.1, 0.5);
                    }
                    for i in 0..8 {
                        m.play(Shaker, at + i as f32 * 0.5, 0.0, 0.0, if i % 2 == 1 { 0.13 } else { 0.07 }, 0.45, 0.1);
                    }
                }
                if (8..24).contains(&b) {
                    for (t, n) in tune[b % 8] {
                        m.play(Bell, at + t, 1.0, *n, 0.17, 0.22, 0.6);
                        m.play(Pluck, at + t, 1.0, *n, 0.20, 0.22, 0.4);
                    }
                }
            }
            m.finish(0.25)
        }
        // Horizon: strings that open up over a steady piano.
        2 => {
            let bars: [Bar; 8] = [(40.0, [59.0, 64.0, 67.0, 71.0]), (36.0, [60.0, 64.0, 67.0, 71.0]), (43.0, [59.0, 62.0, 67.0, 71.0]), (38.0, [57.0, 62.0, 66.0, 69.0]), (40.0, [59.0, 64.0, 67.0, 71.0]), (36.0, [60.0, 64.0, 67.0, 72.0]), (43.0, [59.0, 62.0, 67.0, 74.0]), (38.0, [57.0, 62.0, 66.0, 74.0])];
            let lead = [(76.0, 78.0), (79.0, 76.0), (74.0, 71.0), (69.0, 74.0), (76.0, 79.0), (84.0, 83.0), (83.0, 79.0), (78.0, 74.0)];
            let mut m = Mix::new(76.0, 96);
            for b in 0..24 {
                let (at, (bass, c)) = (b as f32 * 4.0, bars[b % 8]);
                let grow = [0.45, 0.8, 1.0][b / 8];
                for n in c {
                    m.play(Pad, at, 4.0, n, 0.17 * grow, (n - 65.0) * 0.06, 0.7);
                    m.play(Pad, at, 4.0, n + 12.0, 0.05 * grow, (65.0 - n) * 0.06, 0.8);
                }
                m.play(Pad, at, 4.0, bass, 0.30 * grow, 0.0, 0.3);
                m.play(Bass, at, 3.6, bass - 12.0 + if bass < 38.0 { 12.0 } else { 0.0 }, 0.34 * grow, 0.0, 0.1);
                for (i, n) in [0, 2, 1, 3, 2, 3, 1, 2].into_iter().enumerate() {
                    m.play(Piano, at + i as f32 * 0.5, 0.9, c[n] + 12.0, (if i == 0 { 0.32 } else { 0.22 }) * (0.7 + 0.3 * grow), if i % 2 == 0 { -0.3 } else { 0.3 }, 0.6);
                }
                if b >= 8 {
                    let (x, y) = lead[b % 8];
                    m.play(Pad, at, 2.0, x, 0.24 * grow, 0.1, 0.8);
                    m.play(Pad, at + 2.0, 2.0, y, 0.24 * grow, 0.1, 0.8);
                }
                if b >= 16 {
                    m.play(Kick, at, 0.0, 0.0, 0.75, 0.0, 0.5);
                    m.play(Kick, at + 2.5, 0.0, 0.0, 0.45, 0.0, 0.5);
                    for (t, v) in [(3.0, 0.10), (3.5, 0.16)] {
                        m.play(Snare, at + t, 0.0, 0.0, v, 0.0, 0.9);
                    }
                }
            }
            m.finish(1.0)
        }
        // Late Café: electric piano, lazy drums.
        3 => {
            let bars: [Bar; 8] = [(38.0, [60.0, 64.0, 65.0, 69.0]), (43.0, [59.0, 64.0, 65.0, 69.0]), (36.0, [59.0, 62.0, 64.0, 67.0]), (45.0, [55.0, 60.0, 64.0, 67.0]), (38.0, [60.0, 64.0, 65.0, 69.0]), (43.0, [59.0, 63.0, 65.0, 68.0]), (40.0, [59.0, 62.0, 67.0, 71.0]), (45.0, [58.0, 61.0, 64.0, 67.0])];
            let tune: [&[(f32, f32)]; 8] = [&[(0.62, 76.0), (1.0, 77.0), (2.0, 81.0)], &[(1.0, 79.0), (1.62, 76.0), (2.0, 74.0)], &[(0.62, 71.0), (1.0, 74.0), (2.62, 79.0)], &[(0.0, 76.0)], &[(0.62, 81.0), (1.0, 84.0), (2.0, 81.0), (3.0, 77.0)], &[(0.0, 80.0), (1.0, 77.0), (2.62, 74.0)], &[(0.0, 74.0), (1.62, 71.0), (2.0, 74.0)], &[(0.0, 73.0), (2.0, 76.0)]];
            let mut m = Mix::new(80.0, 96);
            for b in 0..24 {
                let (at, (bass, c)) = (b as f32 * 4.0, bars[b % 8]);
                for (i, n) in c.into_iter().enumerate() {
                    m.play(Electric, at + i as f32 * 0.012, 1.9, n, 0.26, -0.3 + i as f32 * 0.2, 0.3);
                    m.play(Electric, at + 2.62 + i as f32 * 0.012, 0.9, n, 0.19, -0.3 + i as f32 * 0.2, 0.3);
                }
                m.play(Bass, at, 1.5, bass, 0.52, 0.0, 0.02);
                m.play(Bass, at + 1.62, 0.3, bass, 0.30, 0.0, 0.02);
                m.play(Bass, at + 2.62, 1.0, bass + 7.0, 0.36, 0.0, 0.02);
                if b >= 4 {
                    for (t, v) in [(0.0, 0.62), (1.62, 0.34), (2.0, 0.5)] {
                        m.play(Kick, at + t, 0.0, 0.0, v, 0.0, 0.05);
                    }
                    for t in [1.0, 3.0] {
                        m.play(Snare, at + t + 0.02, 0.0, 0.0, 0.25, 0.05, 0.35);
                    }
                    for i in 0..4 {
                        m.play(Hat, at + i as f32, 0.0, 0.0, 0.13, 0.3, 0.05);
                        m.play(Hat, at + i as f32 + 0.62, 0.0, 0.0, 0.08, 0.3, 0.05);
                    }
                }
                if b >= 8 {
                    for (t, n) in tune[b % 8] {
                        m.play(Electric, at + t, 1.1, *n, 0.27, 0.2, 0.6);
                    }
                }
            }
            m.finish(0.45)
        }
        // City Lights: a pulse for fast pictures.
        4 => {
            let bars: [Bar; 4] = [(45.0, [57.0, 60.0, 64.0, 69.0]), (41.0, [57.0, 60.0, 65.0, 69.0]), (48.0, [55.0, 60.0, 64.0, 67.0]), (43.0, [55.0, 59.0, 62.0, 67.0])];
            let hook = [(0.0, 76.0), (0.75, 76.0), (1.5, 74.0), (2.0, 72.0), (3.0, 74.0), (3.5, 76.0)];
            let hook2 = [(0.0, 79.0), (0.75, 79.0), (1.5, 76.0), (2.0, 74.0), (3.0, 72.0), (3.5, 74.0)];
            let mut m = Mix::new(120.0, 128);
            for b in 0..32 {
                let (at, (bass, c)) = (b as f32 * 4.0, bars[b % 4]);
                let full = b >= 8;
                for i in 0..16 {
                    let n = c[[0, 2, 1, 3, 2, 0, 3, 1][i % 8]] + if i % 8 > 3 { 12.0 } else { 0.0 };
                    m.play(Pluck, at + i as f32 * 0.25, 0.25, n, if i % 4 == 0 { 0.34 } else { 0.22 }, if i % 2 == 0 { -0.4 } else { 0.4 }, 0.35);
                }
                for beat in 0..4 {
                    let t = at + beat as f32;
                    // The strings duck under every beat.
                    for n in c {
                        m.play(Pad, t + 0.25, 0.6, n, 0.16, (n - 62.0) * 0.06, 0.4);
                    }
                    if full {
                        m.play(Kick, t, 0.0, 0.0, 0.72, 0.0, 0.0);
                        m.play(Hat, t + 0.5, 0.0, 0.0, 0.20, 0.25, 0.08);
                        m.play(Shaker, t + 0.25, 0.0, 0.0, 0.07, -0.4, 0.05);
                        m.play(Shaker, t + 0.75, 0.0, 0.0, 0.07, -0.4, 0.05);
                    }
                    m.play(Bass, t + 0.5, 0.42, bass, 0.46, 0.0, 0.0);
                    if beat % 2 == 1 && full {
                        m.play(Snare, t, 0.0, 0.0, 0.28, 0.0, 0.4);
                    }
                }
                if b >= 16 {
                    for (t, n) in if b % 4 == 2 { hook2 } else { hook } {
                        m.play(Bell, at + t, 0.6, n, 0.17, 0.15, 0.5);
                        m.play(Electric, at + t, 0.5, n, 0.20, 0.0, 0.4);
                    }
                }
            }
            m.finish(0.35)
        }
        // Lullaby: a music box in three-four time.
        _ => {
            let bars: [Bar; 8] = [(43.0, [59.0, 62.0, 67.0, 71.0]), (40.0, [59.0, 64.0, 67.0, 71.0]), (48.0, [60.0, 64.0, 67.0, 72.0]), (38.0, [57.0, 62.0, 66.0, 69.0]), (43.0, [59.0, 62.0, 67.0, 71.0]), (45.0, [57.0, 60.0, 64.0, 69.0]), (38.0, [57.0, 60.0, 62.0, 66.0]), (43.0, [55.0, 59.0, 62.0, 67.0])];
            let tune: [&[(f32, f32)]; 8] = [&[(0.0, 83.0), (2.0, 86.0)], &[(0.0, 83.0), (1.0, 79.0)], &[(0.0, 76.0), (1.0, 79.0), (2.0, 84.0)], &[(0.0, 81.0)], &[(0.0, 83.0), (2.0, 86.0)], &[(0.0, 88.0), (1.0, 84.0), (2.0, 81.0)], &[(0.0, 78.0), (1.0, 81.0), (2.0, 84.0)], &[(0.0, 79.0)]];
            let mut m = Mix::new(84.0, 72);
            for b in 0..24 {
                let (at, (bass, c)) = (b as f32 * 3.0, bars[b % 8]);
                for (i, n) in [0, 1, 2, 3, 2, 1].into_iter().enumerate() {
                    m.play(Bell, at + i as f32 * 0.5, 0.8, c[n] + 12.0, 0.12, if i % 2 == 0 { -0.35 } else { 0.35 }, 0.7);
                }
                for n in c {
                    m.play(Pad, at, 3.0, n, 0.13, (n - 62.0) * 0.05, 0.6);
                }
                m.play(Pad, at, 3.0, bass, 0.22, 0.0, 0.3);
                if b >= 8 {
                    for (t, n) in tune[b % 8] {
                        m.play(Bell, at + t, 1.5, *n, 0.30, 0.0, 0.7);
                        m.play(Piano, at + t, 1.5, n - 12.0, 0.26, 0.1, 0.5);
                    }
                }
            }
            m.finish(0.8)
        }
    }
}

/// The piece as a WAV file, made on first use.
pub fn file(dir: &Path, mood: usize) -> Result<PathBuf> {
    // Saving a slideshow while its music is still being made waits for that music.
    static MAKING: [Mutex<()>; MOODS.len()] = [const { Mutex::new(()) }; MOODS.len()];
    let _one = MAKING[mood].lock().unwrap_or_else(|e| e.into_inner());
    let p = dir.join(format!("music_{mood}_v{VERSION}.wav"));
    if !p.exists() {
        let pcm = compose(mood);
        let n = (pcm.len() * 2) as u32;
        let mut v = Vec::with_capacity(n as usize + 44);
        v.extend_from_slice(b"RIFF");
        v.extend((n + 36).to_le_bytes());
        v.extend_from_slice(b"WAVEfmt ");
        for x in [16u32, 0x0002_0001, RATE, RATE * 4, 0x0010_0004] {
            v.extend(x.to_le_bytes());
        }
        v.extend_from_slice(b"data");
        v.extend(n.to_le_bytes());
        v.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
        // Written aside first: half a file must never pass for a whole one.
        let tmp = p.with_extension(format!("{:?}.tmp", std::thread::current().id()));
        std::fs::write(&tmp, v)?;
        std::fs::rename(&tmp, &p)?;
    }
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_piece_wanted_twice_is_made_once() {
        let dir = std::env::temp_dir().join(format!("lumina-music-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let made = std::thread::scope(|s| {
            let v: Vec<_> = (0..3).map(|_| s.spawn(|| std::fs::metadata(file(&dir, 0).unwrap()).unwrap().modified().unwrap())).collect();
            v.into_iter().map(|t| t.join().unwrap()).collect::<Vec<_>>()
        });
        assert!(made.iter().all(|t| *t == made[0]));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
    }
    #[test]
    fn every_piece_is_clean_and_loops() {
        std::thread::scope(|s| {
            for k in 0..MOODS.len() {
                s.spawn(move || {
                    let v = compose(k);
                    let secs = v.len() as f32 / 2.0 / RATE as f32;
                    assert!((30.0..80.0).contains(&secs), "{k}: {secs} s");
                    let peak = v.iter().map(|s| s.unsigned_abs()).max().unwrap();
                    assert!((12_000..31_001).contains(&peak), "{k}: peak {peak}");
                    let rms = (v.iter().map(|s| (*s as f64).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
                    assert!((2500.0..6000.0).contains(&rms), "{k}: level {rms}");
                    // The step from the end to the start is no larger than steps elsewhere.
                    let step = |a: usize, b: usize| (v[a] as i32 - v[b] as i32).abs();
                    let most = (2..v.len()).map(|i| step(i, i - 2)).max().unwrap();
                    assert!(step(0, v.len() - 2) <= most, "{k}: seam");
                });
            }
        });
    }
}
