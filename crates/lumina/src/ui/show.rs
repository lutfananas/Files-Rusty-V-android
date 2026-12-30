//! Slideshows and memories: full-screen pictures that drift and dissolve to music, on screen or
//! into a video file. Both run through the same `Plan`.
use super::*;
use crate::movie::{Convert, Progress, even, gain};
use crate::music;
use crate::platform::{Frames, Media, MovieSpec, Track, Tune, Video};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};

pub const STYLES: [(&str, &str); 7] = [("Drift", "Melayang"), ("Dissolve", "Larut"), ("Slide", "Geser"), ("Depth", "Kedalaman"), ("Wipe", "Sapu"), ("Zoom", "Perbesar"), ("Fade Through Black", "Lewat Hitam")];
const PACE: [f32; 4] = [1.6, 2.4, 3.8, 6.0];
pub const PACES: [(&str, &str); 4] = [("Very Fast", "Sangat Cepat"), ("Fast", "Cepat"), ("Medium", "Sedang"), ("Slow", "Lambat")];
const CROSS: f32 = 1.0;
/// Videos play for this long at most.
const CLIP: f32 = 8.0;

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub enum Music {
    None,
    Mood(usize),
    Song(u64, String),
}
/// What the owner chose last, for the next slideshow.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Choice {
    pub style: u8,
    pub pace: u8,
    pub once: bool,
    /// `None`: a piece that fits is picked.
    pub music: Option<Music>,
}
impl Default for Choice {
    fn default() -> Self {
        Choice { style: 0, pace: 2, once: false, music: None }
    }
}

/// The course of a slideshow, the same on screen and in a file.
#[derive(Clone)]
struct Plan {
    items: Vec<Media>,
    style: u8,
    pace: u8,
    title: String,
    sub: String,
}
/// Where the pictures come from: the app's caches, or files read for a film.
trait Stage {
    fn cv(&mut self) -> &mut Canvas;
    /// Draws the `k`th picture, `t` seconds after it first showed.
    fn put(&mut self, k: usize, t: f32, r: Rect, uv: [f32; 4]);
    /// Fills `r` with its colours only.
    fn soft(&mut self, k: usize, t: f32, r: Rect, uv: [f32; 4]);
}
impl Plan {
    fn len(&self, k: usize) -> f32 {
        let m = &self.items[k % self.items.len()];
        let p = PACE[self.pace as usize % PACE.len()];
        if m.video && m.dur > 0 { (m.dur as f32 / 1000.0 - CROSS).clamp(p.min(2.0), CLIP) } else { p }
    }
    fn cross(&self) -> f32 {
        CROSS.min(PACE[self.pace as usize % PACE.len()] * 0.5)
    }
    fn total(&self) -> f32 {
        (0..self.items.len()).map(|k| self.len(k)).sum()
    }
    /// The screen `at` seconds into picture `i`. `more`: another one follows it.
    fn frame(&self, st: &mut dyn Stage, i: usize, at: f32, more: bool) {
        let s = st.cv().screen();
        st.cv().fill(s, Color::BLACK);
        let (len, cross) = (self.len(i), self.cross());
        let left = len - at;
        let turning = left < cross && more && self.items.len() > 1;
        let x = if turning { ease(1.0 - left / cross) } else { 0.0 };
        let leave = match self.style {
            6 => 1.0 - (x * 2.0).min(1.0),
            _ => 1.0,
        };
        // Flying through a picture, the next one waits behind it.
        if self.style == 5 && turning {
            self.slide(st, i + 1, cross - left, self.len(i + 1) + cross, 1.0, 0.0, 0.0);
            return self.slide(st, i, at + cross, len + cross, 1.0 - x, 0.0, x);
        }
        self.slide(st, i, at + cross, len + cross, leave, 0.0, x);
        if turning {
            let alpha = match self.style {
                2 | 4 => 1.0,
                6 => (x * 2.0 - 1.0).max(0.0),
                _ => x,
            };
            let n = i + 1;
            self.slide(st, n, cross - left, self.len(n) + cross, alpha, 1.0 - x, 0.0);
        }
    }
    /// `enter` runs from 1 to 0 while the picture comes in, `leave` from 0 to 1 while it goes.
    fn slide(&self, st: &mut dyn Stage, k: usize, time: f32, whole: f32, alpha: f32, enter: f32, leave: f32) {
        if alpha <= 0.0 {
            return;
        }
        let t = (time / whole).clamp(0.0, 1.0);
        let s = st.cv().screen();
        let m = &self.items[k % self.items.len()];
        let asp = m.aspect();
        let sa = s.w / s.h;
        let keep = (sa / asp).min(asp / sa);
        let cv = st.cv();
        cv.save();
        cv.fade(alpha);
        match self.style {
            2 => cv.translate(s.w * enter - s.w * 0.3 * leave, 0.0),
            3 => cv.zoom(s.cx(), s.cy(), 1.0 + enter * 0.25),
            4 if enter > 0.0 => cv.clip(rect(s.w * enter, 0.0, s.w, s.h), 0.0),
            5 => cv.zoom(s.cx(), s.cy(), 1.0 + leave * 0.9),
            _ => {}
        }
        // Slow camera move; direction alternates so it never feels mechanical.
        let d = if k % 2 == 0 { 1.0 } else { -1.0 };
        let z = match self.style {
            1 | 2 | 4 => 1.0,
            _ if m.video => 1.0,
            _ => 1.0 + 0.10 * if d > 0.0 { t } else { 1.0 - t },
        };
        let uv = uv_crop(asp, &s);
        if keep > 0.5 {
            let (cx, cy) = ((uv[0] + uv[2]) / 2.0, (uv[1] + uv[3]) / 2.0);
            let (w, h) = ((uv[2] - uv[0]) / z, (uv[3] - uv[1]) / z);
            let px = if m.video { 0.0 } else { d * (t - 0.5) * (1.0 - w).max(0.0).min(0.06) };
            let cx = (cx + px).clamp(w / 2.0, 1.0 - w / 2.0);
            let cy = cy.clamp(h / 2.0, 1.0 - h / 2.0);
            st.put(k, time, s, [cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0]);
        } else {
            // Would lose too much when cropped: shown whole, over a soft copy of itself.
            st.soft(k, time, s, uv);
            st.cv().fill(s, Color::BLACK.a(0.32));
            let f = s.fit(asp);
            st.put(k, time, rect(f.cx() - f.w * z / 2.0, f.cy() - f.h * z / 2.0, f.w * z, f.h * z), [0.0, 0.0, 1.0, 1.0]);
        }
        st.cv().restore();
    }
    /// The opening title, `t` seconds after the start.
    fn titles(&self, cv: &mut Canvas, t: f32, bottom: f32, least: f32) {
        let s = cv.screen();
        let a = (1.0 - (t - 3.0).max(0.0) / 0.8).clamp(0.0, 1.0) * ((t - 0.3) / 0.7).clamp(0.0, 1.0);
        if a.max(least) > 0.0 {
            cv.gradient(rect(0.0, s.h - 320.0, s.w, 320.0), 0.0, Color::BLACK.a(0.0), Color::BLACK.a(0.55 * a.max(least)), false);
        }
        if a > 0.0 {
            let y = s.h - bottom;
            cv.label_max(&self.title, s.cx(), y, 34.0, 800, Color::WHITE.a(a), Align::Center, s.w - 40.0);
            cv.label_max(&self.sub, s.cx(), y + 32.0, 16.0, 600, Color::WHITE.a(0.85 * a), Align::Center, s.w - 40.0);
        }
    }
}

// ------------------------------------------------------------------------- on screen
struct Clip {
    k: usize,
    v: Box<dyn Video>,
    tex: Option<Arc<Tex>>,
    soft: Option<Arc<Tex>>,
}
pub struct Show {
    plan: Plan,
    i: usize,
    at: f32, // seconds into the current picture
    pub open: Spring,
    chrome: Spring,
    pub paused: bool,
    title: f32,
    pub music: Music,
    tune: Option<Box<dyn Tune>>,
    /// Counts choices of music, so that a slow one cannot replace a newer one.
    asked: u32,
    clips: Vec<Clip>,
    ended: bool,
}
struct Live<'a> {
    a: &'a mut App,
    items: &'a [Media],
    clips: &'a [Clip],
}
impl Stage for Live<'_> {
    fn cv(&mut self) -> &mut Canvas {
        &mut self.a.ui.cv
    }
    fn put(&mut self, k: usize, _: f32, r: Rect, uv: [f32; 4]) {
        let k = k % self.items.len();
        let m = &self.items[k];
        let film = self.clips.iter().find(|c| c.k == k).and_then(|c| c.tex.clone());
        match film.or_else(|| self.a.ui.picture(m, false)) {
            Some(x) => self.a.ui.cv.image(&x, r, 0.0, uv, Color::WHITE, 0.0),
            None => {
                self.a.ui.thumb_uv(m, r, 0.0, uv, Color::WHITE);
            }
        }
    }
    fn soft(&mut self, k: usize, _: f32, r: Rect, uv: [f32; 4]) {
        let k = k % self.items.len();
        let film = self.clips.iter().find(|c| c.k == k).and_then(|c| c.soft.clone());
        if let Some(x) = film.or_else(|| self.a.ui.picture(&self.items[k], false)?.soft.clone()) {
            self.a.ui.cv.image(&x, r, 0.0, uv, Color::WHITE, 0.0);
        }
    }
}

impl App {
    pub fn show_act(&mut self, s: ShowAct) {
        match s {
            ShowAct::Start(m) => {
                let items: Vec<Media> = m.ids.iter().filter_map(|i| self.lib.get(*i).cloned()).collect();
                if items.is_empty() {
                    return;
                }
                let mut open = Spring::new(0.0, 0.5, 1.0);
                open.to = 1.0;
                self.ui.plat.keep_awake(true);
                if let Some(v) = &mut self.viewer {
                    v.pause();
                }
                let c = &self.lib.user.show;
                // The same memory always sounds the same.
                let own = m.title.bytes().fold(items.len(), |h, b| h.wrapping_mul(31).wrapping_add(b as usize)) % music::MOODS.len();
                let music = c.music.clone().unwrap_or(Music::Mood(own));
                let plan = Plan { items, style: c.style, pace: c.pace, title: m.title, sub: m.sub };
                self.show = Some(Show { plan, i: 0, at: 0.0, open, chrome: Spring::new(0.0, 0.3, 1.0), paused: false, title: 0.0, music, tune: None, asked: 0, clips: vec![], ended: false });
                self.load_tune();
            }
            ShowAct::Songs => {
                // The list opens once it has been read, or once the owner has allowed it.
                self.want_songs = true;
                self.find_songs();
            }
            ShowAct::Save => {
                if self.show.as_ref().is_some_and(|v| v.open.to > 0.0) {
                    self.save_show();
                }
            }
            other => {
                let Some(v) = &mut self.show else { return };
                let c = &mut self.lib.user.show;
                match other {
                    ShowAct::Tap => v.chrome.to = 1.0 - v.chrome.to,
                    ShowAct::Pause => {
                        if v.ended {
                            (v.i, v.at, v.title, v.ended) = (0, 0.0, 0.0, false);
                            v.clips.clear();
                        }
                        v.pause(!v.paused);
                        self.ui.plat.keep_awake(!v.paused);
                    }
                    ShowAct::Style(k) => (v.plan.style, c.style) = (k, k),
                    ShowAct::Pace(k) => (v.plan.pace, c.pace) = (k, k),
                    ShowAct::Loop => c.once = !c.once,
                    ShowAct::Music(m) => {
                        c.music = Some(m.clone());
                        v.music = m;
                        self.load_tune();
                    }
                    _ => {
                        v.open.to = 0.0;
                        v.tune = None;
                    }
                }
                self.dirty_user = Some(self.ui.time);
            }
        }
    }
    fn load_tune(&mut self) {
        let Some(v) = &mut self.show else { return };
        v.tune = None;
        v.asked += 1;
        let (n, music, dir) = (v.asked, v.music.clone(), self.ui.plat.data_dir());
        match music {
            Music::None => {}
            Music::Song(id, _) => self.tuned(n, Some(Track::Song(id))),
            Music::Mood(k) => self.job(true, move || Done::Tune(n, music::file(&dir, k).inspect_err(|e| log::error!("music: {e:#}")).ok().map(Track::File))),
        }
    }
    pub fn tuned(&mut self, n: u32, t: Option<Track>) {
        let Some(v) = self.show.as_mut().filter(|v| v.asked == n && v.open.to > 0.0) else { return };
        let Some(t) = t else { return };
        v.tune = self.ui.plat.tune(&t);
        if let Some(t) = &mut v.tune {
            t.volume(0.8);
            t.play(!v.paused);
        }
    }
    pub fn find_songs(&mut self) {
        let plat = self.ui.plat.clone();
        self.job(true, move || Done::Songs(plat.songs()));
    }
    pub fn found_songs(&mut self, s: Option<Vec<crate::platform::Song>>) {
        match s {
            None if self.want_songs && !self.asked_songs => {
                self.asked_songs = true;
                self.ui.plat.ask_songs();
            }
            None => {
                self.want_songs = false;
                self.say(tr("Allow access to music in the system settings", "Izinkan akses musik di setelan sistem"));
            }
            Some(v) => {
                self.songs = v;
                if std::mem::take(&mut self.want_songs) && self.show.is_some() {
                    if self.songs.is_empty() {
                        self.say(tr("No songs on this phone", "Tidak ada lagu di ponsel ini"));
                    } else {
                        self.open_menu(M::Songs);
                    }
                }
            }
        }
    }
    fn save_show(&mut self) {
        let Some(p) = self.begin_film() else { return };
        let Some(v) = &mut self.show else { return };
        v.pause(true);
        let (plan, music) = (v.plan.clone(), v.music.clone());
        let (plat, now, fonts) = (self.ui.plat.clone(), self.ui.plat.now(), self.ui.fonts.clone());
        let (full, less) = (self.ui.gpu.beside(), self.ui.gpu.beside());
        self.job(true, move || {
            let mut r = film(&plat, full(), &fonts, &plan, &music, now, &p, 1080);
            if let Some(e) = r.as_ref().err().filter(|_| p.check().is_ok()) {
                log::warn!("slideshow at 1080: {e:#}");
                r = film(&plat, less(), &fonts, &plan, &music, now, &p, 720);
            }
            Done::Filmed(r.map(|_| ()).map_err(|e| format!("{e:#}")))
        });
    }
}

impl Show {
    pub fn pause(&mut self, on: bool) {
        self.paused = on;
        self.tune.iter_mut().for_each(|t| t.play(!on));
        self.clips.iter_mut().for_each(|c| c.v.play(!on));
    }
    pub fn choice(&self) -> (u8, u8) {
        (self.plan.style, self.plan.pace)
    }
    pub fn draw(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        a.ui.run(&mut self.open);
        a.ui.run(&mut self.chrome);
        let o = self.open.t();
        let n = self.plan.items.len();
        let once = a.lib.user.show.once;
        let len = self.plan.len(self.i);
        if !self.paused {
            self.at += a.ui.dt;
            self.title += a.ui.dt;
            a.ui.busy = true;
        }
        // The next picture must be ready before its turn.
        for k in 1..=2 {
            let m = self.plan.items[(self.i + k) % n].clone();
            a.ui.load_picture(&m, false);
        }
        if self.at >= len {
            if once && self.i + 1 >= n {
                self.at = len;
                self.ended = true;
                self.pause(true);
                a.ui.plat.keep_awake(false);
                self.chrome.to = 1.0;
            } else {
                self.at -= len;
                self.i = (self.i + 1) % n;
            }
        }
        // Videos start as they come into view and stop when they are gone.
        let next = (self.i + 1) % n;
        let near = self.plan.len(self.i) - self.at < self.plan.cross() + 0.25 && !(once && self.i + 1 >= n);
        let (i, items) = (self.i, &self.plan.items);
        self.clips.retain(|c| c.k == i || (near && c.k == next));
        for k in [Some(i), near.then_some(next)].into_iter().flatten() {
            if items[k].video && self.open.to > 0.0 && !self.clips.iter().any(|c| c.k == k) {
                if let Some(mut v) = a.ui.plat.video(&items[k]) {
                    v.mute(true);
                    v.play(!self.paused);
                    self.clips.push(Clip { k, v, tex: None, soft: None });
                }
            }
        }
        for c in &mut self.clips {
            if let Some(f) = c.v.frame() {
                a.ui.gpu.dev.refill(f.w, f.h, &f.px, &mut c.tex);
                if f.w > 0 && f.h > 0 {
                    c.soft = Some(a.ui.gpu.dev.soften(f.w, f.h, &f.px));
                }
            }
        }
        a.ui.cv.save();
        a.ui.cv.fade(o);
        self.plan.frame(&mut Live { a, items: &self.plan.items, clips: &self.clips }, self.i, self.at, !(once && self.i + 1 >= n));
        let c = self.chrome.t();
        let foot = a.ui.inset.bottom + 150.0 + c * 60.0;
        self.plan.titles(&mut a.ui.cv, self.title, foot, c);
        a.ui.hit(s, What::Block);
        a.ui.tap(s, Act::Show(ShowAct::Tap));
        if c > 0.01 {
            let th = a.ui.th;
            a.ui.th = Theme::new(true);
            a.ui.cv.save();
            a.ui.cv.fade(c);
            a.ui.cv.backdrop();
            let w = Color::WHITE;
            let top = a.ui.inset.top + 28.0;
            a.ui.round_icon(38.0, top, 44.0, "xmark", 19.0, w, Act::Show(ShowAct::Close));
            // What plays, and a tap away from something else.
            let name = match &self.music {
                Music::None => tr("No Music", "Tanpa Musik").to_owned(),
                Music::Mood(k) => tr(music::MOODS[*k].0, music::MOODS[*k].1).to_owned(),
                Music::Song(_, t) => t.clone(),
            };
            let tw = a.ui.cv.measure(&name, 14.5, 600).min(s.w - 190.0);
            let r = rect(s.cx() - (tw + 54.0) / 2.0, top - 20.0, tw + 54.0, 40.0);
            a.ui.glass_button(r, Act::Menu(M::Music));
            a.ui.cv.icon("music_note_2", r.x + 21.0, r.cy(), 17.0, w);
            a.ui.cv.label_max(&name, r.x + 37.0, r.cy(), 14.5, 600, w, Align::Left, s.w - 190.0);
            let y = s.h - a.ui.inset.bottom.max(12.0) - 40.0;
            let icon = if self.ended { "arrow_counterclockwise" } else if self.paused { "play_fill" } else { "pause_fill" };
            a.ui.round_icon(s.cx(), y, 60.0, icon, 26.0, w, Act::Show(ShowAct::Pause));
            let gap = ((s.w - 60.0) / 5.0).min(84.0);
            let on = if once { w.a(0.55) } else { YELLOW };
            for (x, icon, c, act) in [(-2.0, "sparkles", w, Act::Menu(M::ShowStyle)), (-1.0, "timer", w, Act::Menu(M::Show)), (1.0, "repeat", on, Act::Show(ShowAct::Loop)), (2.0, "square_arrow_down", w, Act::Show(ShowAct::Save))] {
                a.ui.round_icon(s.cx() + x * gap, y, 48.0, icon, 21.0, c, act);
            }
            let bar = rect(24.0, y - 52.0, s.w - 48.0, 4.0);
            a.ui.cv.rrect(bar, 2.0, w.a(0.28));
            let f = (self.i as f32 + self.at / len) / n as f32;
            a.ui.cv.rrect(Rect { w: (bar.w * f).max(4.0), ..bar }, 2.0, w);
            a.ui.cv.restore();
            a.ui.th = th;
        }
        a.ui.cv.restore();
    }
}

// ------------------------------------------------------------------------- into a file
struct Still {
    k: usize,
    tex: Option<Arc<Tex>>,
    /// Of a video; a photo's is in `tex`.
    soft: Option<Arc<Tex>>,
    /// The pictures of a video, and the time of the one in `tex`.
    film: Option<(Box<dyn Frames>, f32)>,
}
struct Offscreen<'a> {
    plat: &'a Arc<dyn Platform>,
    dev: Device,
    cv: Canvas,
    items: &'a [Media],
    have: Vec<Still>,
}
impl Offscreen<'_> {
    fn picture(&mut self, k: usize, t: f32) -> Option<Arc<Tex>> {
        let k = k % self.items.len();
        if !self.have.iter().any(|s| s.k == k) {
            let m = &self.items[k];
            let film = if m.video { self.plat.frames(&Track::Video(m.id), 0, 1920).inspect_err(|e| log::warn!("video {}: {e:#}", m.id)).ok() } else { None };
            let img = if film.is_none() { self.plat.decode(m, 2160) } else { None };
            if self.have.len() > 1 {
                self.have.remove(0);
            }
            self.have.push(Still { k, soft: None, tex: img.map(|i| self.dev.upload_soft(&i)), film: film.map(|f| (f, -1.0)) });
        }
        let s = self.have.iter_mut().find(|s| s.k == k)?;
        if let Some((f, at)) = &mut s.film {
            let mut new = None;
            while *at < t {
                match f.next() {
                    Ok(Some((us, p))) => {
                        *at = us as f32 * 1e-6;
                        new = Some(p);
                    }
                    // The last picture stays.
                    _ => *at = f32::MAX,
                }
            }
            if let Some(p) = new {
                // Not into the texture in use: the frame before may still be waiting for the GPU.
                s.tex = None;
                self.dev.refill(p.w, p.h, &p.px, &mut s.tex);
                if p.w > 0 && p.h > 0 {
                    s.soft = Some(self.dev.soften(p.w, p.h, &p.px));
                }
            }
        }
        s.tex.clone()
    }
}
impl Stage for Offscreen<'_> {
    fn cv(&mut self) -> &mut Canvas {
        &mut self.cv
    }
    fn put(&mut self, k: usize, t: f32, r: Rect, uv: [f32; 4]) {
        if let Some(x) = self.picture(k, t) {
            self.cv.image(&x, r, 0.0, uv, Color::WHITE, 0.0);
        }
    }
    fn soft(&mut self, k: usize, t: f32, r: Rect, uv: [f32; 4]) {
        let x = self.picture(k, t);
        let k = k % self.items.len();
        let film = self.have.iter().find(|s| s.k == k).and_then(|s| s.soft.clone());
        if let Some(x) = film.or_else(|| x?.soft.clone()) {
            self.cv.image(&x, r, 0.0, uv, Color::WHITE, 0.0);
        }
    }
}

/// Music for a film: any track, over and over, fading out at the end.
struct Band<'a> {
    plat: &'a Arc<dyn Platform>,
    track: Track,
    src: Box<dyn crate::platform::Sound>,
    conv: Convert,
    ready: Vec<i16>,
    given: usize,
    total: usize,
}
const SOUND: (u32, usize) = (music::RATE, 2);
impl<'a> Band<'a> {
    fn new(plat: &'a Arc<dyn Platform>, track: Track, secs: f32) -> Result<Self> {
        let src = plat.sound(&track, 0)?.context("no sound in it")?;
        let conv = Convert::new((src.rate(), src.channels()), SOUND);
        Ok(Band { plat, track, src, conv, ready: vec![], given: 0, total: (secs * SOUND.0 as f32) as usize * SOUND.1 })
    }
    fn upto(&mut self, secs: f32, m: &mut dyn crate::platform::Movie) -> Result<()> {
        let want = ((secs * SOUND.0 as f32) as usize * SOUND.1).min(self.total);
        let mut empty = 0;
        while self.given + self.ready.len() < want {
            match self.src.next()? {
                Some(p) => {
                    self.conv.push(&p, &mut self.ready);
                    empty = 0;
                }
                None => {
                    empty += 1;
                    ensure!(empty < 3, "the song is empty");
                    self.src = self.plat.sound(&self.track, 0)?.context("no sound in it")?;
                }
            }
        }
        let n = want - self.given;
        let mut out: Vec<i16> = self.ready.drain(..n).collect();
        gain(&mut out, 0.8);
        let fade = 2.0 * SOUND.0 as f32 * SOUND.1 as f32;
        for (i, s) in out.iter_mut().enumerate() {
            let left = (self.total - self.given - i) as f32 / fade;
            if left < 1.0 {
                *s = (*s as f32 * left * left) as i16;
            }
        }
        self.given = want;
        m.sound(&out)
    }
}

/// A slideshow straight into a file, without the app around it.
pub fn film_items(plat: &Arc<dyn Platform>, gpu: Renderer, title: &str, items: Vec<Media>, c: &Choice, p: &Progress, short: u32) -> Result<u64> {
    let plan = Plan { items, style: c.style, pace: c.pace, title: title.into(), sub: String::new() };
    film(plat, gpu, &[], &plan, c.music.as_ref().unwrap_or(&Music::Mood(0)), plat.now(), p, short)
}
fn film(plat: &Arc<dyn Platform>, mut gpu: Renderer, fonts: &[&'static str], plan: &Plan, music: &Music, now: i64, p: &Progress, short: u32) -> Result<u64> {
    // Upright unless most pictures lie on their side.
    let wide = plan.items.iter().filter(|m| m.aspect() > 1.0).count() * 2 > plan.items.len();
    let long = short * 16 / 9;
    let (w, h) = if wide { (long, short) } else { (short, long) };
    let (w, h) = even(w, h, 1920);
    let track = match music {
        Music::None => None,
        Music::Mood(k) => Some(Track::File(music::file(&plat.data_dir(), *k)?)),
        Music::Song(id, _) => Some(Track::Song(*id)),
    };
    const FPS: f32 = 30.0;
    let total = plan.total();
    let mut band = track.map(|t| Band::new(plat, t, total)).transpose()?;
    let name: String = plan.title.chars().map(|c| if c.is_alphanumeric() { c } else { '_' }).take(40).collect();
    let mut movie = plat.movie(&MovieSpec { w, h, fps: FPS, sound: band.as_ref().map(|_| SOUND), name: format!("{name}.mp4"), taken: now, geo: None, to: None })?;
    let mut st = Offscreen { plat, dev: gpu.dev.clone(), cv: canvas(fonts, plat), items: &plan.items, have: vec![] };
    let scale = w.min(h) as f32 / 402.0;
    let (mut i, mut from) = (0, 0.0);
    for n in 0..(total * FPS) as usize {
        p.check()?;
        let t = n as f32 / FPS;
        while t - from >= plan.len(i) && i + 1 < plan.items.len() {
            from += plan.len(i);
            i += 1;
        }
        st.cv.begin(w, h, scale);
        plan.frame(&mut st, i, t - from, i + 1 < plan.items.len());
        plan.titles(&mut st.cv, t, 120.0, 0.0);
        // Out to black. The first frame stays bright: galleries show it as the cover.
        let dark = (1.0 - (total - t) / 1.2).clamp(0.0, 1.0);
        let s = st.cv.screen();
        st.cv.fill(s, Color::BLACK.a(dark));
        gpu.render(&mut st.cv, w, h, Color::BLACK, [0.0, 0.0, 1.0], None);
        movie.picture((n as f64 / FPS as f64 * 1e6) as i64, &gpu.screenshot()?)?;
        if let Some(b) = &mut band {
            b.upto(t, &mut *movie)?;
        }
        p.set(t / total);
    }
    if let Some(b) = &mut band {
        b.upto(total, &mut *movie)?;
    }
    movie.finish()
}
