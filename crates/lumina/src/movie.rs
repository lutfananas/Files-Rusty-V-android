//! Making videos: trimming, speed, looks and crops on existing ones, and films out of slideshows.
use crate::edit::{self, Recipe};
use crate::gfx::{Device, Image};
use crate::platform::{Media, Movie, MovieSpec, Platform, Sound, Track};
use anyhow::{Context, Result, ensure};
use std::io::{Read, Seek, SeekFrom, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc;

/// Shared between the worker and the progress ring on screen.
#[derive(Default)]
pub struct Progress {
    /// Thousandths.
    pub done: AtomicU32,
    pub stop: AtomicBool,
}
impl Progress {
    pub fn set(&self, f: f32) {
        self.done.store((f.clamp(0.0, 1.0) * 1000.0) as u32, Relaxed);
    }
    pub fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Relaxed), "stopped");
        Ok(())
    }
}

/// Changes the length of sound without changing its pitch: overlapping pieces are laid out at
/// the new pace, each shifted to where it continues the one before best (WSOLA).
pub struct Stretch {
    speed: f64,
    ch: usize,
    win: usize,
    look: usize,
    buf: Vec<f32>, // waiting input, interleaved
    pos: f64,      // where the next piece is wanted, in samples of `buf`
    tail: Vec<f32>,
    next: usize, // where the last piece would have gone on
}
impl Stretch {
    pub fn new(speed: f32, rate: u32, ch: usize) -> Self {
        let win = (rate as usize / 24).next_multiple_of(2);
        Stretch { speed: speed.clamp(0.1, 10.0) as f64, ch, win, look: win / 3, buf: vec![], pos: 0.0, tail: vec![], next: 0 }
    }
    pub fn push(&mut self, pcm: &[i16], out: &mut Vec<i16>) {
        if self.speed == 1.0 {
            return out.extend_from_slice(pcm);
        }
        self.buf.extend(pcm.iter().map(|v| *v as f32));
        let (ch, half) = (self.ch, self.win / 2);
        while (self.pos as usize).max(self.next) + self.win + self.look * 2 < self.buf.len() / ch {
            let want = self.pos as usize;
            let at = if self.tail.is_empty() { want } else { self.best(want) };
            let g = |i: usize| 0.5 - 0.5 * (i as f32 / half as f32 * std::f32::consts::PI).cos();
            for i in 0..half {
                for c in 0..ch {
                    let v = self.buf[(at + i) * ch + c];
                    let v = if self.tail.is_empty() { v } else { self.tail[i * ch + c] * (1.0 - g(i)) + v * g(i) };
                    out.push(v.clamp(-32768.0, 32767.0) as i16);
                }
            }
            self.tail = self.buf[(at + half) * ch..(at + self.win) * ch].to_vec();
            self.next = at + half;
            self.pos += half as f64 * self.speed;
            // Forget what lies behind.
            let gone = (self.pos as usize).min(self.next).saturating_sub(self.look);
            if gone > 1 << 15 {
                self.buf.drain(..gone * ch);
                self.pos -= gone as f64;
                self.next -= gone;
            }
        }
    }
    fn best(&self, want: usize) -> usize {
        let ch = self.ch;
        let lo = want.saturating_sub(self.look);
        let mut best = (f32::MIN, want);
        let score = |at: usize, step: usize| {
            let (mut dot, mut e) = (0.0f32, 1.0f32);
            for i in (0..self.win / 2).step_by(step) {
                let (a, b) = (self.tail[i * ch], self.buf[(at + i) * ch]);
                dot += a * b;
                e += b * b;
            }
            dot / e.sqrt()
        };
        for at in (lo..want + self.look).step_by(6) {
            let s = score(at, 8);
            if s > best.0 {
                best = (s, at);
            }
        }
        let mid = best.1;
        best.0 = f32::MIN;
        for at in mid.saturating_sub(6)..mid + 7 {
            let s = score(at, 4);
            if s > best.0 {
                best = (s, at);
            }
        }
        best.1
    }
}

pub fn gain(pcm: &mut [i16], v: f32) {
    if v != 1.0 {
        pcm.iter_mut().for_each(|s| *s = (*s as f32 * v) as i16);
    }
}

/// Changes the sample rate and channel count, one piece after the other.
pub struct Convert {
    from: (u32, usize),
    to: (u32, usize),
    last: [f32; 2],
    pos: f64,
}
impl Convert {
    pub fn new(from: (u32, usize), to: (u32, usize)) -> Self {
        Convert { from, to, last: [0.0; 2], pos: 0.0 }
    }
    pub fn push(&mut self, pcm: &[i16], out: &mut Vec<i16>) {
        if self.from == self.to {
            return out.extend_from_slice(pcm);
        }
        let ch = self.from.1.max(1);
        let n = pcm.len() / ch;
        let at = |i: usize| -> [f32; 2] { [pcm[i * ch] as f32, pcm[i * ch + (ch > 1) as usize] as f32] };
        let step = self.from.0 as f64 / self.to.0 as f64;
        // Position 0 is the last sample of the piece before.
        while self.pos < n as f64 {
            let (i, f) = (self.pos as usize, self.pos.fract() as f32);
            let a = if i == 0 { self.last } else { at(i - 1) };
            let b = at(i);
            let v = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
            if self.to.1 == 1 { out.push(((v[0] + v[1]) * 0.5) as i16) } else { out.extend([v[0] as i16, v[1] as i16]) }
            self.pos += step;
        }
        self.pos -= n as f64;
        if n > 0 {
            self.last = at(n - 1);
        }
    }
}

/// Sound that is handed out exactly as far as the pictures have come.
struct Feed {
    src: Box<dyn Sound>,
    stretch: Stretch,
    volume: f32,
    left: usize, // samples of the source still to use
    ready: Vec<i16>,
    given: usize,
    ended: bool,
}
impl Feed {
    fn upto(&mut self, us: i64, movie: &mut dyn Movie) -> Result<()> {
        let ch = self.src.channels();
        let want = (us.max(0) as f64 * 1e-6 * self.src.rate() as f64) as usize * ch;
        while self.given + self.ready.len() < want && !self.ended {
            match self.src.next()? {
                Some(mut p) if self.left > 0 => {
                    p.truncate(self.left);
                    self.left -= p.len();
                    gain(&mut p, self.volume);
                    self.stretch.push(&p, &mut self.ready);
                }
                _ => {
                    // Silence pushes out what is still being stretched.
                    self.ended = true;
                    self.stretch.push(&vec![0; self.src.rate() as usize / 4 * ch], &mut self.ready);
                }
            }
        }
        let n = self.ready.len().min(want.saturating_sub(self.given));
        if n > 0 {
            movie.sound(&self.ready[..n])?;
            self.ready.drain(..n);
            self.given += n;
        }
        Ok(())
    }
}

/// Even size that keeps the shape, at most `max` on the long side.
pub fn even(w: u32, h: u32, max: u32) -> (u32, u32) {
    let k = (max as f32 / w.max(h) as f32).min(1.0);
    let e = |v: u32| ((v as f32 * k / 2.0 + 0.01) as u32 * 2).max(16);
    (e(w), e(h))
}

/// Writes an edited copy of a video and returns its id.
pub fn edit_video(plat: &Arc<dyn Platform>, dev: &Device, m: &Media, r: &Recipe, name: &str, p: &Progress) -> Result<u64> {
    // Not every phone writes what it can play: then a smaller size will do.
    let mut last = None;
    for most in [3840, 1920, 1280] {
        match edit_at(plat, dev, m, r, name.to_owned(), p, most) {
            Ok(id) => return Ok(id),
            Err(e) => {
                p.check()?;
                log::warn!("video at {most}: {e:#}");
                last = Some(e);
                if m.w.max(m.h) <= most / 2 {
                    break;
                }
            }
        }
    }
    Err(last.unwrap())
}
fn edit_at(plat: &Arc<dyn Platform>, dev: &Device, m: &Media, r: &Recipe, name: String, p: &Progress, most: u32) -> Result<u64> {
    let (start, end) = r.clip.range(m.dur);
    ensure!(end > start, "nothing to save");
    let speed = r.clip.speed.clamp(0.1, 10.0);
    // Depth and healed pixels belong to single photos.
    let r = &Recipe { blur: 0.0, ops: vec![], ..r.clone() };
    let mut frames = plat.frames(m, start, most)?;
    let (from, to) = (start as i64 * 1000, end as i64 * 1000);
    // Pictures are decoded ahead, developed here and handed to the encoder.
    let first = frames.next()?.context("no pictures in this video")?;
    let (fw, fh) = (first.1.w, first.1.h);
    let (w, h) = r.output(fw, fh);
    let (w, h) = even(w, h, most);
    let sound = if r.clip.volume > 0.0 { plat.sound(&Track::Video(m.id), start)? } else { None };
    let fps = (frames.rate() * speed).clamp(10.0, 60.0);
    let mut movie = plat.movie(&MovieSpec { w, h, fps, sound: sound.as_ref().map(|s| (s.rate(), s.channels())), name, taken: m.taken, geo: plat.video_place(m) })?;
    let mut feed = sound.map(|s| {
        let ch = s.channels();
        Feed { left: ((to - from) as f64 * 1e-6 * s.rate() as f64) as usize * ch, stretch: Stretch::new(speed, s.rate(), ch), volume: r.clip.volume, src: s, ready: vec![], given: 0, ended: false }
    });
    let raw = r.plain_colors() && r.crop.is_identity() && r.marks.is_empty() && (w, h) == (fw, fh);
    // Only some sliders look at their surroundings; for the rest one tone guide will do.
    let g = |a: edit::Adj| r.adj[a as usize] != 0.0;
    use edit::Adj::*;
    let look = r.look();
    let guided = g(Brilliance) || g(Highlights) || g(Shadows) || g(Definition) || g(Halation) || g(Bloom) || look.halation + look.bloom > 0.0;
    let lut = dev.lut(&r.look().bake(r.tone, r.color));
    std::thread::scope(|sc| -> Result<()> {
        let (tx, rx) = mpsc::sync_channel::<Result<(i64, Image)>>(2);
        sc.spawn(move || {
            let mut item = Ok(Some(first));
            loop {
                match item {
                    Ok(Some((t, f))) if t < to => {
                        if tx.send(Ok((t, Image { w: f.w, h: f.h, px: f.px }))).is_err() {
                            return;
                        }
                    }
                    Ok(_) => return,
                    Err(e) => {
                        let _ = tx.send(Err(e));
                        return;
                    }
                }
                item = frames.next();
            }
        });
        let mut tex = None;
        let mut last = i64::MIN;
        let gap = (1e6 / 60.0 * 0.9) as i64;
        for f in rx {
            p.check()?;
            let (t, img) = f?;
            let out = ((t - from).max(0) as f64 / speed as f64) as i64;
            if last != i64::MIN && out - last < gap {
                continue; // faster than any screen shows
            }
            last = out;
            if raw {
                movie.picture(out, &img)?;
            } else {
                dev.film_tex(&mut tex, &img, Some(&lut), guided);
                let t = tex.as_ref().context("no texture")?;
                let mut pic = dev.develop(t, &r.params(img.w as f32, img.h as f32), w, h)?;
                if !r.marks.is_empty() {
                    let (sw, sh) = (img.w as f32, img.h as f32);
                    let inv = edit::invert(&r.crop.matrix(sw, sh));
                    let crop_w = r.crop.w * r.crop.turned(sw, sh).0 / sw;
                    edit::draw_marks(&mut pic, &r.marks, crop_w, |x, y| edit::apply(&inv, x, y));
                }
                movie.picture(out, &pic)?;
            }
            if let Some(f) = &mut feed {
                f.upto(out, &mut *movie)?;
            }
            p.set((t - from) as f32 / (to - from) as f32);
        }
        Ok(())
    })?;
    if let Some(f) = &mut feed {
        f.upto(((to - from) as f64 / speed as f64) as i64, &mut *movie)?;
    }
    movie.finish()
}

/// Writes the date a video was taken into a finished MP4 file. False if it has no place for it.
pub fn set_date(f: &mut (impl Read + Write + Seek), ms: i64) -> Result<bool> {
    let len = f.seek(SeekFrom::End(0))?;
    let (mut at, mut end) = (0u64, len);
    // Into `moov`, then to its `mvhd`.
    while at + 8 <= end {
        f.seek(SeekFrom::Start(at))?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8])?;
        let (mut size, mut head) = (u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64, 8);
        if size == 1 {
            f.read_exact(&mut h[8..])?;
            size = u64::from_be_bytes(h[8..].try_into()?);
            head = 16;
        } else if size == 0 {
            size = end - at;
        }
        ensure!(size >= head && size <= end - at, "broken box at {at}");
        match &h[4..8] {
            b"moov" => {
                end = at + size;
                at += head;
                continue;
            }
            b"mvhd" => {
                let mut v = [0u8; 4];
                f.read_exact(&mut v)?;
                // Seconds since 1904.
                let t = (ms / 1000 + 2_082_844_800).max(0) as u64;
                if v[0] == 1 { f.write_all(&[t.to_be_bytes(), t.to_be_bytes()].concat())? } else { f.write_all(&[(t as u32).to_be_bytes(), (t as u32).to_be_bytes()].concat())? }
                return Ok(true);
            }
            _ => at += size,
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_go_into_the_header() {
        let b = |k: &[u8], body: &[u8]| [&(body.len() as u32 + 8).to_be_bytes()[..], k, body].concat();
        let mvhd = b(b"mvhd", &[0; 24]);
        let file = [b(b"ftyp", b"isom"), b(b"mdat", &[7; 30]), b(b"moov", &[b(b"free", &[]), mvhd].concat())].concat();
        let mut c = std::io::Cursor::new(file.clone());
        assert!(set_date(&mut c, 0).unwrap());
        let out = c.into_inner();
        assert_eq!(out.len(), file.len());
        let i = out.windows(4).position(|w| w == b"mvhd").unwrap();
        assert_eq!(out[i + 8..i + 12], 2_082_844_800u32.to_be_bytes());
        assert!(!set_date(&mut std::io::Cursor::new(b(b"ftyp", b"isom")), 0).unwrap());
        assert!(set_date(&mut std::io::Cursor::new(vec![0, 0, 0, 3, 1, 2, 3, 4, 5]), 0).is_err());
        assert!(set_date(&mut std::io::Cursor::new(vec![255; 40]), 0).is_err());
    }
    fn tone(n: usize, ch: usize) -> Vec<i16> {
        (0..n).flat_map(|i| vec![((i as f32 * 0.0576).sin() * 9000.0) as i16; ch]).collect() // 440 Hz at 48 kHz
    }
    fn crossings(v: &[i16], ch: usize) -> f32 {
        let l: Vec<i16> = v.iter().step_by(ch).copied().collect();
        l.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count() as f32 / l.len() as f32
    }
    #[test]
    fn faster_sound_keeps_its_pitch() {
        for speed in [0.5, 1.5, 2.0] {
            for ch in [1, 2] {
                let src = tone(96_000, ch);
                let mut s = Stretch::new(speed, 48_000, ch);
                let mut out = vec![];
                src.chunks(2048 * ch).for_each(|c| s.push(c, &mut out));
                let len = out.len() as f32 / ch as f32 * speed / 96_000.0;
                assert!((0.90..1.02).contains(&len), "length {len} at {speed}");
                assert!((crossings(&out, ch) / crossings(&src, ch) - 1.0).abs() < 0.03, "pitch at {speed}");
                assert!(out.iter().map(|v| v.unsigned_abs()).max().unwrap() < 9600);
            }
        }
    }
    #[test]
    fn converting_keeps_length_and_pitch() {
        let src = tone(44_100, 1);
        let mut c = Convert::new((44_100, 1), (48_000, 2));
        let mut out = vec![];
        src.chunks(1000).for_each(|p| c.push(p, &mut out));
        assert!((out.len() as i32 / 2 - 48_000).abs() < 4, "{}", out.len());
        assert!((crossings(&out, 2) / crossings(&src, 1) * 48.0 / 44.1 - 1.0).abs() < 0.01);
    }
    #[test]
    fn sizes_are_even() {
        assert_eq!(even(1081, 1919, 3840), (1080, 1918));
        assert_eq!(even(8000, 4000, 1920), (1920, 960));
        assert_eq!(even(3, 3, 100), (16, 16));
    }
}
