//! A photo as the editor and the viewer want it: its picture, and what the file knows beyond that.
use crate::edit::{self, PixelOp};
use crate::gfx::Image;
use crate::hdr::Gain;
use crate::platform::{Media, Platform};
use std::sync::Arc;

#[derive(Clone)]
pub struct Photo {
    pub img: Image,
    /// Each colour has ten bits; the lowest two of all three share the byte for opacity.
    pub deep: bool,
    pub gain: Option<Gain>,
}
impl From<Image> for Photo {
    fn from(img: Image) -> Self {
        Photo { img, deep: false, gain: None }
    }
}
impl std::ops::Deref for Photo {
    type Target = Image;
    fn deref(&self) -> &Image {
        &self.img
    }
}
/// The ten bits of each colour.
pub fn ten(p: &[u8]) -> [u32; 3] {
    std::array::from_fn(|i| (p[i] as u32) << 2 | (p[3] >> (i * 2)) as u32 & 3)
}
pub fn pack(q: [u32; 3]) -> [u8; 4] {
    [(q[0] >> 2) as u8, (q[1] >> 2) as u8, (q[2] >> 2) as u8, (q[0] & 3 | (q[1] & 3) << 2 | (q[2] & 3) << 4) as u8]
}

impl Photo {
    pub fn fit_within(self, max: u32) -> Photo {
        if self.img.w.max(self.img.h) <= max {
            return self;
        }
        if !self.deep {
            return Photo { img: self.img.fit_within(max), ..self };
        }
        let (sw, sh) = (self.img.w as usize, self.img.h as usize);
        let k = |v: usize| ((v * max as usize + sw.max(sh) / 2) / sw.max(sh)).max(1);
        let (w, h) = (k(sw), k(sh));
        let mut px = Vec::with_capacity(w * h * 4);
        for y in 0..h {
            let (y0, y1) = (y * sh / h, ((y + 1) * sh / h).max(y * sh / h + 1));
            for x in 0..w {
                let (x0, x1) = (x * sw / w, ((x + 1) * sw / w).max(x * sw / w + 1));
                let mut s = [0u32; 3];
                for j in y0..y1 {
                    for p in self.img.px[(j * sw + x0) * 4..(j * sw + x1) * 4].chunks_exact(4) {
                        let t = ten(p);
                        (0..3).for_each(|i| s[i] += t[i]);
                    }
                }
                let n = ((y1 - y0) * (x1 - x0)) as u32;
                px.extend(pack(s.map(|v| (v + n / 2) / n)));
            }
        }
        Photo { img: Image { w: w as u32, h: h as u32, px }, ..self }
    }
    /// As every other part of the app expects it: eight bits and opaque.
    pub fn plain(mut self) -> Photo {
        if std::mem::take(&mut self.deep) {
            self.img.px.chunks_exact_mut(4).for_each(|p| p[3] = 255);
        }
        self
    }
    pub fn run_ops(self, ops: &[PixelOp]) -> Photo {
        ops.iter().fold(self, |p, op| p.run_op(op))
    }
    pub fn run_op(self, op: &PixelOp) -> Photo {
        let p = self.plain();
        Photo { gain: p.gain.and_then(|g| g.after(op)), img: edit::run_op(p.img, op), deep: false }
    }
}

/// The light a file keeps beyond white, if any.
pub fn light(plat: &Arc<dyn Platform>, m: &Media) -> Option<Gain> {
    use std::io::Read;
    if m.video || crate::raw::known(&m.mime, &m.name) {
        return None;
    }
    if !m.mime.contains("jpeg") && !m.mime.contains("jpg") {
        return plat.gain(m);
    }
    // The note about more pictures stands at the start; most files have none.
    if !plat.head(m, 256 << 10)?.windows(4).any(|w| w == b"MPF\0") {
        return None;
    }
    let mut d = vec![];
    plat.file(m).ok()?.read_to_end(&mut d).ok()?;
    Gain::read(&d)
}
/// The best this app can get out of a file, at most `max` pixels on the long side.
pub fn open(plat: &Arc<dyn Platform>, m: &Media, max: u32) -> Option<Photo> {
    if crate::raw::known(&m.mime, &m.name) {
        match plat.file(m).and_then(|f| crate::raw::open(f, max)) {
            Ok(p) => return Some(p),
            Err(e) => log::warn!("{}: {e:#}; the system's own reading has to do", m.id),
        }
    }
    let img = plat.decode(m, max)?;
    // A map that was turned or cut differently belongs to another picture.
    let same = |g: &Gain| ((g.w as f32 / g.h as f32) / (img.w as f32 / img.h as f32) - 1.0).abs() < 0.05;
    let gain = light(plat, m).filter(same);
    Some(Photo { img, deep: false, gain })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ten_bits_survive() {
        for q in [[0, 1, 2], [1023, 512, 3], [777, 1, 1022]] {
            assert_eq!(ten(&pack(q)), q);
        }
        let img = Image { w: 4, h: 2, px: (0..8).flat_map(|i| pack([400 + i % 2, 401, 402])).collect() };
        let p = Photo { img, deep: true, gain: None }.fit_within(2);
        assert_eq!((p.w, p.h), (2, 1));
        assert_eq!(ten(&p.px), [401, 401, 402]);
        assert!(p.plain().px.chunks(4).all(|p| p[3] == 255));
    }
}
