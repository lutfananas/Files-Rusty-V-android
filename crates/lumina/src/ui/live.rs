//! Live Text and Live Photos in the viewer.
use super::*;
use crate::ml::text::{Find, Line, finds, plain};
use crate::platform::Video;
use std::path::PathBuf;
use std::rc::Rc;

/// Text selected in a photo.
pub struct Reading {
    pub id: u64,
    pub lines: Rc<Vec<Line>>,
    /// First and last selected character: line, character. Not in order while dragging.
    pub sel: Option<[(usize, usize); 2]>,
    pub x: Spring,
}
impl Reading {
    /// The character under a point of the photo on screen, and how far away it is.
    fn hit(&self, r: Rect, x: f32, y: f32) -> Option<((usize, usize), f32)> {
        let mut best: Option<((usize, usize), f32)> = None;
        for (i, l) in self.lines.iter().enumerate() {
            let p = |k: usize| (r.x + l.q[k][0] * r.w, r.y + l.q[k][1] * r.h);
            let (a, b, d) = (p(0), p(1), p(3));
            let (u, v) = ((b.0 - a.0, b.1 - a.1), (d.0 - a.0, d.1 - a.1));
            let det = u.0 * v.1 - u.1 * v.0;
            if det.abs() < 1e-3 || l.at.len() < 2 {
                continue;
            }
            let q = (x - a.0, y - a.1);
            let (s, t) = ((q.0 * v.1 - q.1 * v.0) / det, (u.0 * q.1 - u.1 * q.0) / det);
            let far = |f: f32, len: f32| (-f).max(f - 1.0).max(0.0) * len;
            let dist = far(s, u.0.hypot(u.1)) * 0.6 + far(t, v.0.hypot(v.1));
            if best.is_none_or(|b| dist < b.1) {
                let c = l.at.partition_point(|a| *a <= s).clamp(1, l.at.len() - 1) - 1;
                best = Some(((i, c), dist));
            }
        }
        best
    }
    fn span(&self) -> Option<((usize, usize), (usize, usize))> {
        self.sel.map(|s| (s[0].min(s[1]), s[0].max(s[1])))
    }
    /// First character and the one after the last, of a line.
    fn part(&self, i: usize) -> Option<(usize, usize)> {
        let (a, b) = self.span()?;
        let n = self.lines[i].at.len() - 1;
        (a.0 <= i && i <= b.0).then(|| (if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 + 1 } else { n }.min(n)))
    }
    pub fn text(&self) -> String {
        let cut: Vec<Line> = (0..self.lines.len())
            .filter_map(|i| {
                let (a, b) = self.part(i)?;
                Some(Line { text: self.lines[i].text.chars().skip(a).take(b - a).collect(), ..self.lines[i].clone() })
            })
            .collect();
        plain(&cut)
    }
    fn word(&self, (i, c): (usize, usize)) -> [(usize, usize); 2] {
        let t: Vec<char> = self.lines[i].text.chars().collect();
        let c = c.min(t.len().saturating_sub(1));
        let part = |k: usize| !t[k].is_whitespace();
        let (mut a, mut b) = (c, c);
        if !t.is_empty() && part(c) {
            while a > 0 && part(a - 1) {
                a -= 1;
            }
            while b + 1 < t.len() && part(b + 1) {
                b += 1;
            }
        }
        [(i, a), (i, b)]
    }
    pub fn all(&mut self) {
        if let Some(l) = self.lines.last() {
            self.sel = Some([(0, 0), (self.lines.len() - 1, l.at.len().saturating_sub(2))]);
        }
    }
    pub fn tap(&mut self, r: Rect, x: f32, y: f32) {
        let hit = self.hit(r, x, y).filter(|h| h.1 < 26.0);
        self.sel = hit.map(|h| self.word(h.0));
    }
    pub fn drag(&mut self, r: Rect, d: Dr) {
        match d.ph {
            Ph::Begin => {
                // Where the finger came down, before it began to move.
                let from = self.hit(r, d.x - d.tx, d.y - d.ty).filter(|h| h.1 < 40.0);
                self.sel = from.map(|h| [h.0; 2]);
            }
            _ => {
                if let (Some((h, _)), Some(s)) = (self.hit(r, d.x, d.y), &mut self.sel) {
                    s[1] = h;
                }
            }
        }
    }
    pub fn draw(&self, cv: &mut Canvas, r: Rect, tint: Color) {
        let k = ease(self.x.t());
        cv.fill(r, Color::BLACK.a(0.38 * k));
        for (i, l) in self.lines.iter().enumerate() {
            let p = |u: f32, v: f32| {
                let q = l.point(u, v);
                (r.x + q[0] * r.w, r.y + q[1] * r.h)
            };
            let (a, b) = (p(0.0, 0.0), p(0.0, 1.0));
            let h = (a.0 - b.0).hypot(a.1 - b.1);
            cv.line(p(0.0, 0.5), p(1.0, 0.5), h * 0.92, Color::WHITE.a(0.20 * k));
            if let Some((c0, c1)) = self.part(i).filter(|c| c.1 > c.0) {
                cv.line(p(l.at[c0], 0.5), p(l.at[c1], 0.5), h * 0.92, tint.a(0.46 * k));
            }
        }
    }
}

/// The moving part of a Live Photo.
pub struct Motion {
    pub id: u64,
    /// `None` while it is being taken out of the photo.
    clip: Option<Box<dyn Video>>,
    tex: Option<Arc<Tex>>,
    /// Plays over and over, without sound.
    pub endless: bool,
    x: Spring,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tx {
    Toggle,
    All,
    Copy,
    Share,
    Look,
    Open(String),
}
/// What to do with a Live Photo.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lv {
    Loop(bool),
    Video,
    Bounce,
    Long,
}

impl App {
    /// The writing in a photo; `None` until it is known.
    pub fn reading(&mut self, id: u64) -> Option<Rc<Vec<Line>>> {
        if let Some(r) = self.reads.get(&id) {
            return r.clone();
        }
        let m = self.lib.get(id).filter(|m| !m.video)?.clone();
        if self.reads.len() > 400 {
            self.reads.clear();
        }
        // Recognition may already know that nothing is written there.
        if self.lib.index.seen.get(&id).is_some_and(|f| f.v >= crate::library::Facts::NOW && f.text.is_empty()) {
            self.reads.insert(id, Some(Rc::default()));
            return Some(Rc::default());
        }
        // One at a time: leafing through photos must not fill every worker with reading.
        if self.lib.user.no_index || self.reads.values().any(Option::is_none) {
            return None;
        }
        self.reads.insert(id, None);
        let plat = self.ui.plat.clone();
        self.job(false, move || {
            let r = plat.decode(&m, 2400).map(|i| crate::ml::text::read(&i).inspect_err(|e| log::warn!("text of {}: {e:#}", m.id)).unwrap_or_default());
            Done::Read(id, r.unwrap_or_default())
        });
        None
    }
    /// Where the video of a Live Photo lies once it is taken out.
    fn motion_file(&self, id: u64) -> PathBuf {
        self.ui.plat.data_dir().join(format!("live_{id}.mp4"))
    }
    pub fn motion(&mut self, id: u64, endless: bool) -> Option<Motion> {
        self.lib.get(id)?;
        self.with_motion(id, |_, m, f, ms| Done::Motion(m.id, Some((f.to_owned(), ms))));
        let mut x = Spring::new(0.0, 0.22, 1.0);
        x.to = 1.0;
        Some(Motion { id, clip: None, tex: None, endless, x })
    }
    /// Takes the video out of a Live Photo and goes on with it in the background.
    fn with_motion(&mut self, id: u64, f: impl FnOnce(&Arc<dyn Platform>, &crate::platform::Media, &std::path::Path, u32) -> Done + Send + 'static) {
        let Some(m) = self.lib.get(id).cloned() else { return };
        let (plat, to) = (self.ui.plat.clone(), self.motion_file(id));
        self.job(true, move || match crate::movie::take_out(&plat, &m, &to) {
            Ok(ms) => f(&plat, &m, &to, ms),
            Err(e) => {
                log::warn!("live photo {}: {e:#}", m.id);
                Done::Motion(m.id, None)
            }
        });
    }
    pub fn live_act(&mut self, l: Lv) {
        let Some(id) = self.viewer.as_ref().and_then(|v| v.id()) else { return };
        let named = |m: &crate::platform::Media, tail: &str| format!("{}_{tail}", m.name.rsplit_once('.').map_or(m.name.as_str(), |s| s.0));
        let done = |r: anyhow::Result<u64>, ok: &str| match r {
            Ok(_) => Done::Made(ok.to_owned()),
            Err(e) => Done::Say(format!("{e:#}")),
        };
        match l {
            Lv::Loop(on) => {
                if on { self.lib.user.loops.insert(id) } else { self.lib.user.loops.remove(&id) };
                self.dirty_user = Some(self.ui.time);
                if let Some(v) = &mut self.viewer {
                    v.still_again();
                }
            }
            Lv::Video => {
                self.say(tr("Saving…", "Menyimpan…"));
                self.with_motion(id, move |plat, m, f, _| {
                    done(
                        (|| {
                            let mut o = std::fs::OpenOptions::new().read(true).write(true).open(f)?;
                            crate::movie::set_date(&mut o, m.taken)?;
                            plat.add_file(f, &named(m, "live.mp4"), "video/mp4")
                        })(),
                        tr("Saved as a video", "Disimpan sebagai video"),
                    )
                });
            }
            Lv::Bounce => {
                let Some(p) = self.begin_film() else { return };
                self.with_motion(id, move |plat, m, f, _| {
                    let r = crate::movie::bounce(plat, f, &named(m, "bounce.mp4"), m.taken, &p);
                    Done::Filmed(r.map(|_| ()).map_err(|e| format!("{e:#}")))
                });
            }
            Lv::Long => {
                self.say(tr("Long exposure…", "Eksposur panjang…"));
                self.with_motion(id, move |plat, m, f, _| {
                    done(
                        (|| {
                            let i = crate::movie::long_exposure(plat, f)?;
                            plat.save_jpeg(&crate::meta::jpeg(&i, 95, None)?, &named(m, "long.jpg"), m.taken)
                        })(),
                        tr("Saved as a new photo", "Disimpan sebagai foto baru"),
                    )
                });
            }
        }
    }
    pub fn text_menu(&mut self, r: &Reading, y: f32) {
        if r.sel.is_none() {
            let t = tr("Tap a word or drag across the text", "Ketuk kata atau geser di atas teks");
            let w = self.ui.cv.measure(t, 14.0, 500) + 36.0;
            let p = rect(self.ui.cv.w / 2.0 - w / 2.0, y - 19.0, w, 38.0);
            let g = self.ui.pane(p, 19.0);
            self.ui.cv.glass(g);
            let l = self.ui.th.label;
            self.ui.cv.label(t, p.cx(), p.cy(), 14.0, 500, l, Align::Center);
            return;
        }
        let text = r.text();
        let mut rows = vec![vec![
            (tr("Copy", "Salin").to_owned(), Act::Text(Tx::Copy)),
            (tr("Select All", "Pilih Semua").to_owned(), Act::Text(Tx::All)),
            (tr("Look Up", "Cari").to_owned(), Act::Text(Tx::Look)),
            (tr("Share", "Bagikan").to_owned(), Act::Text(Tx::Share)),
        ]];
        rows.extend(finds(&text).into_iter().take(2).map(|f| {
            let (n, u) = match f {
                Find::Web(u) => (u.trim_start_matches("https://").to_owned(), u),
                Find::Mail(m) => (format!("{} {m}", tr("Email", "Kirim email")), format!("mailto:{m}")),
                Find::Phone(p) => (format!("{} {p}", tr("Call", "Telepon")), format!("tel:{p}")),
            };
            vec![(n, Act::Text(Tx::Open(u)))]
        }));
        let l = self.ui.th.label;
        for (i, row) in rows.into_iter().enumerate() {
            let most = self.ui.cv.w - 60.0;
            let ws: Vec<f32> = row.iter().map(|b| (self.ui.cv.measure(&b.0, 14.5, 600) + 26.0).min(most)).collect();
            let w: f32 = ws.iter().sum::<f32>() + 8.0;
            let p = rect(self.ui.cv.w / 2.0 - w / 2.0, y - 21.0 - i as f32 * 50.0, w, 42.0);
            let g = self.ui.pane(p, 21.0);
            self.ui.cv.glass(g);
            let mut x = p.x + 4.0;
            for ((n, act), bw) in row.into_iter().zip(ws) {
                let b = rect(x, p.y, bw, p.h);
                let c = l.a(1.0 - 0.5 * self.ui.held(&act));
                self.ui.cv.label_max(&n, b.cx(), b.cy(), 14.5, 600, c, Align::Center, bw - 16.0);
                self.ui.tap(b, act);
                x += bw;
            }
        }
    }
    pub fn text_act(&mut self, r: &mut Reading, t: Tx) {
        match t {
            Tx::Toggle => r.x.to = 0.0,
            Tx::All => r.all(),
            Tx::Copy => {
                self.ui.plat.copy(&r.text());
                self.ui.haptic(Haptic::Success);
                self.say(tr("Copied", "Disalin"));
                r.sel = None;
            }
            Tx::Share => self.ui.plat.send_text(&r.text()),
            Tx::Look => {
                let q: String = r.text().chars().take(300).collect::<String>().bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect();
                self.ui.plat.open_url(&format!("https://www.google.com/search?q={q}"));
            }
            Tx::Open(u) => self.ui.plat.open_url(&u),
        }
    }
}
impl Motion {
    pub fn ready(&mut self, plat: &Arc<dyn Platform>, f: &std::path::Path, ms: u32) {
        self.clip = plat.clip(f, ms);
        if let Some(c) = &mut self.clip {
            c.mute(self.endless);
            c.play(true);
        }
    }
    pub fn stop(&mut self) {
        self.x.to = 0.0;
    }
    /// Draws over the still picture. False once it is over.
    pub fn draw(&mut self, ui: &mut Ui, r: Rect, held: bool) -> bool {
        ui.busy = true;
        if let Some(c) = &mut self.clip {
            if let Some(f) = c.frame() {
                ui.gpu.dev.refill(f.w, f.h, &f.px, &mut self.tex);
            }
            let (at, len) = (c.position(), c.duration());
            if len > 0 && at + 60 >= len {
                if self.endless { c.seek(0) } else { self.x.to = 0.0 }
            }
        }
        if !self.endless && !held {
            self.x.to = 0.0;
        }
        if self.tex.is_some() || self.x.to == 0.0 {
            ui.run(&mut self.x);
        }
        if let Some(t) = &self.tex {
            // The video shows a little less than the photo: fill the same frame.
            let (tw, th) = (t.w as f32, t.h as f32);
            let k = (tw / th) / (r.w / r.h).max(1e-3);
            let uv = if k > 1.0 { [0.5 - 0.5 / k, 0.0, 0.5 + 0.5 / k, 1.0] } else { [0.0, 0.5 - 0.5 * k, 1.0, 0.5 + 0.5 * k] };
            ui.cv.image(t, r, 0.0, uv, Color::WHITE.a(ease(self.x.t())), 0.0);
        }
        self.x.to > 0.0 || self.x.x > 0.01
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn reading() -> Reading {
        let l = |t: &str, y: f32| Line { text: t.into(), q: [[0.1, y], [0.9, y], [0.9, y + 0.1], [0.1, y + 0.1]], at: (0..=t.chars().count()).map(|i| i as f32 / t.chars().count() as f32).collect() };
        Reading { id: 1, lines: Rc::new(vec![l("Kopi susu", 0.1), l("Rp 18.000", 0.3)]), sel: None, x: Spring::new(1.0, 0.3, 1.0) }
    }
    #[test]
    fn words_and_ranges_are_selected() {
        let (mut r, s) = (reading(), rect(0.0, 0.0, 100.0, 100.0));
        assert_eq!(r.text(), "");
        r.tap(s, 70.0, 15.0);
        assert_eq!(r.text(), "susu");
        r.tap(s, 50.0, 95.0);
        assert_eq!(r.sel, None);
        let d = |ph, x: f32, y: f32| Dr { ph, x, y, dx: 0.0, dy: 0.0, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 };
        r.drag(s, d(Ph::Begin, 60.0, 15.0));
        r.drag(s, d(Ph::Move, 20.0, 35.0));
        assert_eq!(r.text(), "susu\nRp");
        // Backwards works as well.
        r.drag(s, d(Ph::Move, 12.0, 15.0));
        assert_eq!(r.text(), "Kopi s");
        r.all();
        assert_eq!(r.text(), "Kopi susu\nRp 18.000");
    }
}
