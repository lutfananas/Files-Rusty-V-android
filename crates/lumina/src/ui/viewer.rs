//! One photo or video, full screen: paging, zoom, details, subject lift.
use super::*;
use crate::library::Library;
use crate::platform::{Media, Video};
use std::rc::Rc;

pub struct Viewer {
    pub ids: Rc<Vec<u64>>,
    pub i: usize,
    in_trash: bool, // opened from Recently Deleted
    x: Spring, // sideways offset of the current photo
    pub open: Spring,
    from: Rect,
    pub chrome: Spring,
    pub info: Spring,
    zoom: Spring,
    px: Spring,
    py: Spring,
    pull: (Spring, Spring),
    pinch: Option<(f32, f32, f32)>, // zoom at the start, focus in photo space
    base: Rect,
    axis: Option<bool>, // Some(true): paging, Some(false): pulling down
    pending_tap: Option<(f64, f32, f32)>,
    video: Option<Player>,
    heart: Option<(f64, bool)>,
    lift: Lift,
    lift_x: Spring,
    scene: Option<Scene>,
    strip: f32,      // position in photos, follows `i`
    scrubbing: bool,
    muted: bool,
    /// The photo as it lies on screen.
    shown: Rect,
    text: Option<live::Reading>,
    motion: Option<live::Motion>,
}
struct Player {
    id: u64,
    v: Box<dyn Video>,
    tex: Option<Arc<Tex>>,
    playing: bool,
    ended: bool,
}
enum Lift {
    None,
    Finding(u64, f64),
    Up(Arc<Tex>),
}
/// A photo with depth: the camera sways a little and follows the tilt of the phone.
struct Scene {
    id: u64,
    pic: Option<(Arc<PhotoTex>, f32)>,
    x: Spring,
    cam: [Spring; 2],
    rest: [f32; 2],
    t: f32,
}
const GAP: f32 = 24.0;

fn clamp_pan(z: f32, base: &Rect, s: &Rect) -> (f32, f32) {
    (((base.w * z - s.w) / 2.0).max(0.0), ((base.h * z - s.h) / 2.0).max(0.0))
}

impl Viewer {
    pub fn new(ids: Rc<Vec<u64>>, i: usize, from: Rect, in_trash: bool) -> Self {
        let mut open = Spring::new(0.0, 0.40, 0.84);
        open.to = 1.0;
        let s = |x| Spring::new(x, 0.36, 0.90);
        Viewer {
            strip: i as f32,
            ids,
            i,
            in_trash,
            x: Spring::new(0.0, 0.36, 0.98),
            open,
            from,
            chrome: Spring::new(1.0, 0.28, 1.0),
            info: Spring::new(0.0, 0.42, 0.90),
            zoom: s(1.0),
            px: s(0.0),
            py: s(0.0),
            pull: (s(0.0), s(0.0)),
            pinch: None,
            base: Rect::default(),
            axis: None,
            pending_tap: None,
            scene: None,
            video: None,
            heart: None,
            lift: Lift::None,
            lift_x: Spring::new(0.0, 0.42, 0.62),
            scrubbing: false,
            muted: false,
            shown: Rect::default(),
            text: None,
            motion: None,
        }
    }
    pub fn id(&self) -> Option<u64> {
        self.ids.get(self.i).copied()
    }
    pub fn rest(&self) -> Vec<u64> {
        self.ids[self.i..].iter().chain(&self.ids[..self.i]).copied().take(200).collect()
    }
    pub fn gone(&self) -> bool {
        (self.open.to == 0.0 && self.open.x < 0.015) || self.ids.is_empty()
    }
    /// The grid shows through while opening, closing or pulling down.
    pub fn see_through(&self) -> bool {
        self.open.x < 0.999 || self.open.to == 0.0 || self.pull.1.x.abs() > 0.5
    }
    /// Its grid cell stays empty while the photo is out.
    pub fn hides(&self) -> Option<u64> {
        self.id()
    }
    pub fn close(&mut self) {
        self.open.to = 0.0;
        self.info.to = 0.0;
        self.pause();
        self.lift = Lift::None;
    }
    pub fn pause(&mut self) {
        // Taken up again by the next picture drawn, if it loops.
        self.motion = None;
        if let Some(p) = &mut self.video {
            p.playing = false;
            p.v.play(false);
        }
    }
    /// A Live Photo plays differently from now on.
    pub fn still_again(&mut self) {
        self.motion.iter_mut().for_each(|m| m.stop());
    }
    pub fn moved(&mut self, plat: &Arc<dyn Platform>, id: u64, f: &std::path::Path, ms: u32) {
        if let Some(m) = self.motion.as_mut().filter(|m| m.id == id) {
            m.ready(plat, f, ms);
        }
    }
    /// Closes what lies over the photo. False if there was nothing.
    pub fn back(&mut self) -> bool {
        match self.text.as_mut().filter(|t| t.x.to > 0.0) {
            Some(t) => t.x.to = 0.0,
            None => return false,
        }
        true
    }
    /// Where the video stands, in milliseconds.
    pub fn time(&self) -> u32 {
        self.video.as_ref().map_or(0, |p| p.v.position())
    }
    /// Lets go of the player, which starts again when the video is next on screen.
    pub fn release(&mut self) {
        self.video = None;
    }
    pub fn beat(&mut self, on: bool) {
        self.heart = Some((-1.0, on));
    }
    pub fn replace(&mut self, old: u64, new: u64) {
        self.ids = Rc::new(self.ids.iter().map(|i| if *i == old { new } else { *i }).collect());
    }
    pub fn prune(&mut self, lib: &Library) {
        // A picture leaves when it moves into the trash, or out of it when browsing the trash.
        let trash: std::collections::HashSet<u64> = lib.trash.iter().map(|m| m.id).collect();
        let keep = |i: &u64| lib.get(*i).is_some_and(|m| trash.contains(i) == self.in_trash && (lib.visible(m) || lib.user.hidden.contains(i)));
        if self.ids.iter().all(keep) {
            return;
        }
        // A reverted edit makes room for its original, in the same place.
        let back = |i: &u64| lib.user.edits.get(i).map(|e| e.original).filter(|o| !keep(i) && keep(o) && !self.ids.contains(o));
        self.ids = Rc::new(self.ids.iter().map(|i| back(i).unwrap_or(*i)).collect());
        let before = self.ids[..self.i].iter().filter(|i| keep(i)).count();
        self.ids = Rc::new(self.ids.iter().copied().filter(keep).collect());
        self.i = before.min(self.ids.len().saturating_sub(1));
        self.strip = self.i as f32;
        self.reset_zoom();
        self.video = None;
    }
    fn reset_zoom(&mut self) {
        self.zoom.snap(1.0);
        self.px.snap(0.0);
        self.py.snap(0.0);
        self.lift = Lift::None;
    }
    fn turn(&mut self, to: usize, ui: &Ui) {
        if to == self.i || to >= self.ids.len() {
            return;
        }
        let dir = to as f32 - self.i as f32;
        self.i = to;
        self.x.x += dir.signum() * (ui.cv.w + GAP);
        self.x.to = 0.0;
        self.reset_zoom();
        self.video = None;
    }

    // -------------------------------------------------------------------- gestures
    pub fn pinch(&mut self, ph: Ph, k: f32, x: f32, y: f32, dx: f32, dy: f32, s: Rect) {
        if self.info.to > 0.0 {
            return;
        }
        match ph {
            Ph::Begin => {
                let z = self.zoom.x;
                self.pinch = Some((z, (x - s.cx() - self.px.x) / z, (y - s.cy() - self.py.x) / z));
                self.lift = Lift::None;
            }
            Ph::Move => {
                let Some((z0, fx, fy)) = self.pinch else { return };
                let raw = z0 * k;
                let max = 8.0;
                let z = if raw < 1.0 { 1.0 - rubber(1.0 - raw, 1.0) * 0.6 } else if raw > max { max + rubber(raw - max, 3.0) } else { raw };
                self.zoom.snap(z);
                self.px.snap(x - s.cx() - fx * z);
                self.py.snap(y - s.cy() - fy * z);
                let _ = (dx, dy);
            }
            Ph::End => {
                self.pinch = None;
                if self.zoom.x < 0.72 {
                    // Pinching in closes the photo, back into its cell.
                    self.pull.0.snap(self.px.x);
                    self.pull.1.snap(self.py.x);
                    self.close();
                    return;
                }
                let z = self.zoom.x.clamp(1.0, 8.0);
                self.settle(z, 0.0, 0.0, &s);
            }
        }
    }
    /// Springs zoom and pan into their allowed range, carrying the finger's speed.
    fn settle(&mut self, z: f32, vx: f32, vy: f32, s: &Rect) {
        let (mx, my) = clamp_pan(z, &self.base, s);
        let r = z / self.zoom.x.max(0.01);
        self.zoom.to = z;
        self.px.to = (self.px.x * r + vx * 0.16).clamp(-mx, mx);
        self.py.to = (self.py.x * r + vy * 0.16).clamp(-my, my);
        self.px.v = vx;
        self.py.v = vy;
    }
    fn double_tap(&mut self, x: f32, y: f32, s: &Rect) {
        if self.zoom.to > 1.01 {
            self.zoom.to = 1.0;
            self.px.to = 0.0;
            self.py.to = 0.0;
        } else {
            let fill = (s.w / self.base.w.max(1.0)).max(s.h / self.base.h.max(1.0));
            let z = if fill > 1.35 { fill.min(4.0) } else { 2.6 };
            let (mx, my) = clamp_pan(z, &self.base, s);
            self.zoom.to = z;
            self.px.to = (-(x - s.cx()) * (z - 1.0)).clamp(-mx, mx);
            self.py.to = (-(y - s.cy()) * (z - 1.0)).clamp(-my, my);
        }
    }
    pub fn drag(&mut self, a: &mut App, id: u32, d: Dr) {
        let s = a.ui.cv.screen();
        match id {
            D_TEXT => {
                if let Some(t) = &mut self.text {
                    t.drag(self.shown, d);
                }
                return;
            }
            D_STRIP => {
                match d.ph {
                    Ph::Begin => self.scrubbing = true,
                    Ph::Move => {
                        self.strip = (self.strip - d.dx / 30.0).clamp(0.0, self.ids.len().saturating_sub(1) as f32);
                        let to = self.strip.round() as usize;
                        if to != self.i {
                            self.i = to;
                            self.x.snap(0.0);
                            self.reset_zoom();
                            self.video = None;
                            a.ui.haptic(Haptic::Tick);
                        }
                    }
                    Ph::End => self.scrubbing = false,
                }
                return;
            }
            D_VIDEO => {
                if let Some(p) = &mut self.video {
                    let (x0, w) = (76.0, s.w - 152.0);
                    let f = ((d.x - x0) / w).clamp(0.0, 1.0);
                    p.v.seek((f * p.v.duration() as f32) as u32);
                    p.ended = false;
                }
                return;
            }
            D_INFO => {
                let h = s.h * INFO_H;
                match d.ph {
                    Ph::End => {
                        self.info.to = if d.vy > 400.0 || (self.info.x < 0.65 && d.vy > -200.0) { 0.0 } else { 1.0 };
                        self.info.v = -d.vy / h;
                    }
                    _ => self.info.snap((1.0 - d.ty / h).clamp(0.0, 1.04)),
                }
                return;
            }
            _ => {}
        }
        if self.info.to > 0.5 {
            // Pulling the photo down closes the details.
            if d.ph == Ph::End && d.ty > 40.0 {
                self.info.to = 0.0;
            }
            return;
        }
        if self.zoom.x > 1.01 {
            match d.ph {
                Ph::End => self.settle(self.zoom.to.max(1.0), d.vx, d.vy, &s),
                _ => {
                    let (mx, my) = clamp_pan(self.zoom.x, &self.base, &s);
                    let soft = |p: f32, d: f32, m: f32| if (p + d).abs() > m && (p + d).abs() > p.abs() { p + d * 0.35 } else { p + d };
                    self.px.snap(soft(self.px.x, d.dx, mx));
                    self.py.snap(soft(self.py.x, d.dy, my));
                }
            }
            return;
        }
        match d.ph {
            Ph::Begin => {
                self.axis = Some(d.tx.abs() > d.ty.abs());
                self.pending_tap = None;
            }
            Ph::Move => match self.axis {
                Some(true) => {
                    let edge = (self.i == 0 && self.x.x + d.dx > 0.0) || (self.i + 1 >= self.ids.len() && self.x.x + d.dx < 0.0);
                    self.x.snap(self.x.x + if edge { d.dx * 0.4 } else { d.dx });
                }
                _ => {
                    if self.pull.1.x + d.dy < -4.0 && self.pull.1.x <= 0.5 {
                        // Upwards: details follow the finger.
                        self.info.snap((-d.ty / (s.h * INFO_H)).clamp(0.0, 1.0));
                    } else {
                        self.pull.0.snap(self.pull.0.x + d.dx);
                        self.pull.1.snap(self.pull.1.x + d.dy);
                    }
                }
            },
            Ph::End => match self.axis.take() {
                Some(true) => {
                    let step = s.w + GAP;
                    self.x.v = d.vx;
                    let to = if d.vx < -350.0 || (self.x.x < -step * 0.4 && d.vx < 200.0) {
                        self.i + 1
                    } else if d.vx > 350.0 || (self.x.x > step * 0.4 && d.vx > -200.0) {
                        self.i.wrapping_sub(1)
                    } else {
                        self.i
                    };
                    self.x.to = 0.0;
                    if to < self.ids.len() && to != self.i {
                        self.turn(to, &a.ui);
                    }
                }
                _ => {
                    if self.info.x > 0.0 && self.pull.1.x < 10.0 {
                        self.info.to = if d.vy < -300.0 || self.info.x > 0.35 { 1.0 } else { 0.0 };
                        self.pull.0.to = 0.0;
                        self.pull.1.to = 0.0;
                    } else if d.vy > 550.0 || (self.pull.1.x > 95.0 && d.vy > -150.0) {
                        self.close();
                        a.reveal(self.id());
                    } else {
                        self.pull.0.to = 0.0;
                        self.pull.1.to = 0.0;
                    }
                }
            },
        }
    }

    pub fn act(&mut self, a: &mut App, act: Act) {
        let s = a.ui.cv.screen();
        let now = a.ui.time;
        match act {
            Act::ViewTap => {
                let (x, y) = a.ui.finger;
                if let Some(t) = self.text.as_mut().filter(|t| t.x.to > 0.0) {
                    return t.tap(self.shown, x, y);
                }
                if !matches!(self.lift, Lift::None) {
                    self.lift = Lift::None;
                    self.lift_x.to = 0.0;
                    return;
                }
                match self.pending_tap.take() {
                    Some((t, px, py)) if now - t < 0.30 && (px - x).hypot(py - y) < 50.0 => self.double_tap(x, y, &s),
                    _ => self.pending_tap = Some((now, x, y)),
                }
            }
            Act::Text(t) => match self.text.take() {
                Some(mut r) => {
                    a.text_act(&mut r, t);
                    self.text = Some(r);
                }
                None => {
                    let Some(id) = self.id() else { return };
                    let Some(lines) = a.reading(id).filter(|l| !l.is_empty()) else { return };
                    a.ui.haptic(Haptic::Tap);
                    let mut x = Spring::new(0.0, 0.30, 1.0);
                    x.to = 1.0;
                    self.pending_tap = None;
                    self.info.to = 0.0;
                    self.text = Some(live::Reading { id, lines, sel: None, x });
                }
            },
            Act::ViewHold => {
                let Some(id) = self.id() else { return };
                if self.text.is_some() {
                    return;
                }
                if a.meta(id).is_some_and(|m| m.motion.is_some()) {
                    a.ui.haptic(Haptic::Tap);
                    self.pending_tap = None;
                    self.motion = a.motion(id, false);
                    return;
                }
                let Some(m) = a.lib.get(id).filter(|m| !m.video).cloned() else { return };
                if self.info.to > 0.0 {
                    return;
                }
                a.ui.haptic(Haptic::Tap);
                self.pending_tap = None;
                self.lift = Lift::Finding(id, now);
                let (plat, dev) = (a.ui.plat.clone(), a.ui.gpu.dev.clone());
                a.job(true, move || {
                    let r = plat.decode(&m, 1280).and_then(|mut img| {
                        let k = crate::ml::subject(&img).ok()?.resized(img.w, img.h);
                        let sum: u64 = k.px.chunks_exact(4).map(|p| (p[0] > 128) as u64).sum();
                        let share = sum as f32 / (img.w * img.h) as f32;
                        // Nothing stands out, or everything does.
                        if !(0.015..0.93).contains(&share) {
                            return None;
                        }
                        img.px.chunks_exact_mut(4).zip(k.px.chunks_exact(4)).for_each(|(p, k)| p[3] = k[0]);
                        Some(dev.upload(&img))
                    });
                    Done::Lift(id, r)
                });
            }
            Act::Info => self.info.to = 1.0 - self.info.to,
            Act::Play => {
                if let Some(p) = &mut self.video {
                    p.playing = !p.playing;
                    if p.playing && p.ended {
                        p.v.seek(0);
                        p.ended = false;
                    }
                    p.v.play(p.playing);
                    a.ui.plat.keep_awake(p.playing);
                }
            }
            Act::Mute => {
                self.muted = !self.muted;
                if let Some(p) = &mut self.video {
                    p.v.mute(self.muted);
                }
            }
            Act::Scene => {
                let Some(m) = self.id().and_then(|i| a.lib.get(i)).filter(|m| !m.video).cloned() else { return };
                a.ui.haptic(Haptic::Tap);
                if let Some(s) = self.scene.as_mut().filter(|s| s.id == m.id) {
                    s.x.to = 1.0 - s.x.to;
                    return;
                }
                let cam = Spring::new(0.0, 0.7, 1.0);
                self.scene = Some(Scene { id: m.id, pic: None, x: Spring::new(0.0, 0.7, 1.0), cam: [cam; 2], rest: a.ui.light, t: 0.0 });
                self.scene.as_mut().unwrap().x.to = 1.0;
                self.reset_zoom();
                let (plat, dev) = (a.ui.plat.clone(), a.ui.gpu.dev.clone());
                a.job(true, move || {
                    let r = plat.decode(&m, 2048).and_then(|img| {
                        let n = crate::ml::depth::near(&img).inspect_err(|e| log::error!("depth: {e:#}")).ok()?;
                        let t = dev.photo_tex(&img, &dev.lut(&crate::edit::look::NEUTRAL.bake(0.0, 0.0)));
                        Some((dev.with_near(&t, n.w, n.h, &n.v), n.pivot))
                    });
                    Done::Scene(m.id, r)
                });
            }
            Act::Rate(n) => {
                if let Some(id) = self.id() {
                    let r = &mut a.lib.user.rating;
                    if r.get(&id) == Some(&n) || n == 0 { r.remove(&id); } else { r.insert(id, n); }
                    a.ui.haptic(Haptic::Tick);
                    a.changed();
                }
            }
            Act::Map => {
                if let Some(id) = self.id() {
                    let name = a.lib.index.seen.get(&id).map(|f| f.place.clone()).unwrap_or_default();
                    if let Some(g) = a.meta(id).and_then(|m| m.geo) {
                        a.ui.plat.open_map(g.0, g.1, &name);
                    }
                }
            }
            Act::DropWord(w) => {
                if let Some(id) = self.id() {
                    if let Some(k) = a.lib.user.keywords.get_mut(&id) {
                        k.retain(|x| *x != w);
                    }
                    a.changed();
                }
            }
            Act::Dismiss => {
                // Save the lifted subject as a picture with a clear background.
                let Some(m) = self.id().and_then(|i| a.lib.get(i)).cloned() else { return };
                self.lift = Lift::None;
                self.lift_x.to = 0.0;
                let plat = a.ui.plat.clone();
                a.say(tr("Saving…", "Menyimpan…"));
                a.job(true, move || {
                    let r = (|| -> anyhow::Result<()> {
                        let img = plat.decode(&m, 2560).ok_or_else(|| anyhow::anyhow!("unreadable"))?;
                        let cut = crate::ml::cut_out(&img)?;
                        plat.save_png(&crate::meta::png(&cut)?, "Lumina_subject.png")?;
                        Ok(())
                    })();
                    match r {
                        Ok(()) => Done::Say(tr("Subject saved to your library", "Subjek disimpan ke perpustakaan").into()),
                        Err(e) => Done::Say(format!("{e:#}")),
                    }
                });
            }
            _ => {}
        }
    }
    pub fn deepened(&mut self, a: &mut App, id: u64, t: Option<(Arc<PhotoTex>, f32)>) {
        let Some(s) = self.scene.as_mut().filter(|s| s.id == id) else { return };
        if t.is_none() {
            a.say(tr("This photo has no depth to work with", "Kedalaman foto ini tidak terbaca"));
            self.scene = None;
            return;
        }
        a.ui.haptic(Haptic::Success);
        s.pic = t;
        s.x.snap(0.0);
        s.x.to = 1.0;
    }
    pub fn lifted(&mut self, a: &mut App, id: u64, t: Option<Arc<Tex>>) {
        if !matches!(self.lift, Lift::Finding(i, _) if i == id) {
            return;
        }
        match t {
            Some(t) => {
                self.lift = Lift::Up(t);
                self.lift_x.snap(0.0);
                self.lift_x.to = 1.0;
                a.ui.haptic(Haptic::Success);
            }
            None => {
                self.lift = Lift::None;
                a.say(tr("No clear subject found", "Tidak ada subjek yang jelas"));
            }
        }
    }

    // --------------------------------------------------------------------- drawing
    fn still(&mut self, a: &mut App, m: &Media, r: Rect, radius: f32, full: bool, c: Color) {
        let uv = uv_crop(m.aspect(), &r);
        let sharp = if self.open.x > 0.75 || self.open.to == 0.0 { a.ui.picture(m, full) } else { None };
        match sharp {
            Some(t) => match a.ui.lit(m, &t).filter(|_| c == Color::WHITE) {
                Some(p) => {
                    let room = a.ui.bright(&p);
                    let h = [[uv[2] - uv[0], 0.0, uv[0]], [0.0, uv[3] - uv[1], uv[1]], [0.0, 0.0, 1.0]];
                    a.ui.cv.photo(&p, r, radius, &PhotoParams { h, room, ..Default::default() });
                }
                None => a.ui.cv.image(&t, r, radius, uv, c, 0.0),
            },
            None => {
                a.ui.load_picture(m, false);
                a.ui.thumb_uv(m, r, radius, uv, c);
            }
        }
    }
    pub fn draw(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let now = a.ui.time;
        if self.ids.is_empty() {
            return;
        }
        for sp in [&mut self.open, &mut self.x, &mut self.chrome, &mut self.info, &mut self.zoom, &mut self.px, &mut self.py, &mut self.pull.0, &mut self.pull.1, &mut self.lift_x] {
            a.ui.run(sp);
        }
        if let Some((t, ..)) = self.pending_tap {
            if now - t > 0.26 {
                self.pending_tap = None;
                self.chrome.to = 1.0 - self.chrome.to;
            }
            a.ui.busy = true;
        }
        let id = self.ids[self.i];
        let Some(m) = a.lib.get(id).cloned() else { return };
        let closing = self.open.to == 0.0;
        let o = self.open.x.clamp(0.0, 1.0);
        let pull = self.pull.1.x.max(0.0);
        let chrome = self.chrome.t() * (1.0 - (pull / 70.0).min(1.0)) * if closing { (o * 2.0 - 1.0).max(0.0) } else { ease(o * 1.5 - 0.5) };

        // Background: page colour with controls showing, black without.
        let bg = a.ui.th.bg.mix(Color::BLACK, 1.0 - self.chrome.t());
        let see = o * (1.0 - (pull / 420.0).min(0.75));
        a.ui.cv.fill(s, bg.a(see));

        // Where the photo sits when open.
        let i = self.info.t();
        let home = s.fit(m.aspect());
        let up = rect(0.0, a.ui.inset.top + 4.0, s.w, s.h * (1.0 - INFO_H) - a.ui.inset.top + 14.0).fit(m.aspect());
        self.base = home;
        let z = self.zoom.x * (1.0 - pull / 1500.0).max(0.62);
        let b = home.lerp(&up, i);
        let (cx, cy) = (b.cx() + self.px.x + self.pull.0.x + self.x.x, b.cy() + self.py.x + self.pull.1.x);
        let open_r = rect(cx - b.w * z / 2.0, cy - b.h * z / 2.0, b.w * z, b.h * z);
        if closing {
            // The grid may have scrolled to show this photo: fly to where its cell is now.
            match a.cells.iter().find(|c| c.0 == id) {
                Some(c) => self.from = c.1,
                None if self.from.h > 0.0 => self.from = rect(s.cx() - 20.0, s.cy() - 20.0, 40.0, 40.0),
                None => {}
            }
        }
        let t = self.open.x;
        let f = self.from;
        let r = if t == 1.0 && !closing { open_r } else { Rect { x: lerp(f.x, open_r.x, t), y: lerp(f.y, open_r.y, t), w: lerp(f.w, open_r.w, t).max(4.0), h: lerp(f.h, open_r.h, t).max(4.0) } };
        let radius = if pull > 1.0 || t < 1.0 { 14.0 * ((pull / 60.0).min(1.0)).max((1.0 - t) * 0.6) } else { 0.0 };

        // Neighbours, only while paging.
        if self.x.x.abs() > 0.5 {
            for (n, d) in [(self.i.wrapping_sub(1), -1.0), (self.i + 1, 1.0)] {
                if let Some(nm) = self.ids.get(n).and_then(|i| a.lib.get(*i)).cloned() {
                    let nr = s.fit(nm.aspect());
                    let nr = rect(nr.x + self.x.x + d * (s.w + GAP), nr.y, nr.w, nr.h);
                    if nr.right() > 0.0 && nr.x < s.w {
                        self.still(a, &nm, nr, 0.0, false, Color::WHITE);
                    }
                }
            }
        } else if o > 0.9 && !closing {
            for n in [self.i + 1, self.i.wrapping_sub(1)] {
                if let Some(nm) = self.ids.get(n).and_then(|i| a.lib.get(*i)).cloned() {
                    a.ui.load_picture(&nm, false);
                }
            }
        }
        let finding = matches!(self.lift, Lift::Finding(..)) || self.scene.as_ref().is_some_and(|s| s.pic.is_none());
        let lx = self.lift_x.x;
        let dim = if lx > 0.0 { Color::WHITE.mix(Color::hex(0x7a7a7a), lx.min(1.0)) } else { Color::WHITE };
        self.still(a, &m, r, radius, self.zoom.x > 1.6, dim);
        self.draw_scene(a, id, r, closing);
        self.shown = r;
        if m.video {
            self.draw_video(a, &m, r, radius);
        }
        // A Live Photo moves while the finger rests on it, or all the time if it is set to loop.
        let calm = !closing && o > 0.98 && self.x.x.abs() < 0.5 && !self.scrubbing;
        if self.motion.as_ref().is_some_and(|v| v.id != id) || !calm {
            self.motion = None;
        }
        if calm && self.motion.is_none() && a.lib.user.loops.contains(&id) && a.editor.is_none() {
            self.motion = a.motion(id, true);
        }
        if let Some(v) = &mut self.motion {
            let held = a.ui.press.is_some();
            if !v.draw(&mut a.ui, r, held) {
                self.motion = None;
            }
        }
        if let Some(t) = &mut self.text {
            a.ui.run(&mut t.x);
            if t.id != id || !calm {
                t.x.to = 0.0;
            }
            if t.id == id {
                t.draw(&mut a.ui.cv, r, a.ui.th.blue);
            }
            if t.x.to == 0.0 && t.x.x < 0.01 {
                self.text = None;
            }
        }
        if finding {
            let t0 = if let Lift::Finding(_, t0) = &self.lift { *t0 } else { 0.0 };
            // A soft band of light sweeps over while the subject is being found.
            let p = ((now - t0) / 1.1).fract() as f32;
            let bw = r.w * 0.5;
            let x = r.x - bw + (r.w + bw) * p;
            a.ui.cv.save();
            a.ui.cv.clip(r, 0.0);
            a.ui.cv.gradient(rect(x, r.y, bw / 2.0, r.h), 0.0, Color::WHITE.a(0.0), Color::WHITE.a(0.20), true);
            a.ui.cv.gradient(rect(x + bw / 2.0, r.y, bw / 2.0, r.h), 0.0, Color::WHITE.a(0.20), Color::WHITE.a(0.0), true);
            a.ui.cv.restore();
            a.ui.busy = true;
        }
        if let Lift::Up(tex) = &self.lift {
            let k = 1.0 + 0.045 * lx;
            let lr = rect(r.cx() - r.w * k / 2.0, r.cy() - r.h * k / 2.0 - 6.0 * lx, r.w * k, r.h * k);
            // Shadow, white outline, then the subject itself.
            a.ui.cv.silhouette(tex, rect(lr.x + 3.0, lr.y + 12.0 * lx, lr.w, lr.h), Color::BLACK.a(0.34 * lx.min(1.0)));
            for q in 0..12 {
                let (sn, cs) = (q as f32 / 12.0 * std::f32::consts::TAU).sin_cos();
                a.ui.cv.silhouette(tex, rect(lr.x + cs * 2.2, lr.y + sn * 2.2, lr.w, lr.h), Color::WHITE.a(lx.min(1.0)));
            }
            a.ui.cv.image(tex, lr, 0.0, FULL, Color::WHITE, 0.0);
        }

        // Touch areas: photo first, controls on top.
        if !closing {
            a.ui.hit(s, What::Block);
            a.ui.hit(s, What::Drag(D_VIEW, Axis::Any));
            a.ui.hit(s, What::Hold(Act::ViewTap, Act::ViewHold));
            if self.text.as_ref().is_some_and(|t| t.x.to > 0.0) {
                a.ui.hit(s, What::Drag(D_TEXT, Axis::Any));
            }
        }
        if let Some((t0, on)) = &mut self.heart {
            if *t0 < 0.0 {
                *t0 = now;
            }
            if now - *t0 > 0.5 {
                self.heart = None;
            } else {
                a.ui.busy = true;
                let _ = on;
            }
        }
        if !self.scrubbing {
            // The strip glides to the open photo.
            let d = self.i as f32 - self.strip - if self.x.x != 0.0 { self.x.x / (s.w + GAP) } else { 0.0 };
            if d.abs() > 0.002 {
                self.strip += if self.touch_paging() { d } else { d * (1.0 - (-a.ui.dt * 16.0).exp()) };
                a.ui.busy = true;
            } else {
                self.strip = self.i as f32;
            }
        }
        if i > 0.01 {
            self.draw_info(a, &m, i);
        }
        if chrome > 0.01 {
            self.draw_chrome(a, &m, chrome, i);
        }
        if let Lift::Up(..) = self.lift {
            let w = 210.0;
            let br = rect(s.cx() - w / 2.0, (r.bottom() + 16.0).min(s.h - 210.0), w, 50.0);
            a.ui.cv.save();
            a.ui.cv.fade(lx);
            a.ui.cv.backdrop();
            a.ui.glass_button(br, Act::Dismiss);
            let l = a.ui.th.label;
            a.ui.cv.icon("square_arrow_down", br.x + 26.0, br.cy(), 20.0, l);
            a.ui.cv.label(tr("Save Subject", "Simpan Subjek"), br.x + 46.0, br.cy(), 16.0, 600, l, Align::Left);
            a.ui.cv.restore();
        }
    }
    fn touch_paging(&self) -> bool {
        self.axis == Some(true)
    }

    fn draw_scene(&mut self, a: &mut App, id: u64, r: Rect, closing: bool) {
        if closing || self.info.to > 0.5 || self.lift_x.x > 0.0 || self.x.x != 0.0 {
            // Anything else on the photo flattens it first.
            self.scene.as_mut().iter_mut().for_each(|s| s.x.to = 0.0);
        }
        let Some(s) = self.scene.as_mut() else { return };
        if s.id != id {
            self.scene = None;
            return;
        }
        a.ui.run(&mut s.x);
        let Some((tex, pivot)) = &s.pic else { return };
        if s.x.x <= 0.001 {
            if s.x.to == 0.0 {
                self.scene = None;
            }
            return;
        }
        s.t += a.ui.dt;
        // The way the phone is held now slowly becomes the new resting position.
        let (l, k) = (a.ui.light, 1.0 - (-a.ui.dt * 0.35).exp());
        for i in 0..2 {
            s.rest[i] += (l[i] - s.rest[i]) * k;
            let sway = [(s.t * 0.9).sin() * 0.020, (s.t * 0.63).sin() * 0.009][i];
            s.cam[i].to = (sway + (l[i] - s.rest[i]) * 0.10).clamp(-0.045, 0.045);
            s.cam[i].step(a.ui.dt);
        }
        let e = ease(s.x.t());
        let mut p = PhotoParams { cam: [s.cam[0].x * e, s.cam[1].x * e, 0.05 * e, *pivot], ..Default::default() };
        // Slightly closer, so the rim never shows.
        let z = 1.0 / (1.0 + 0.055 * e);
        p.h = [[z, 0.0, (1.0 - z) / 2.0], [0.0, z, (1.0 - z) / 2.0], [0.0, 0.0, 1.0]];
        a.ui.cv.photo(tex, r, 0.0, &p);
        a.ui.busy = true;
    }
    fn draw_video(&mut self, a: &mut App, m: &Media, r: Rect, radius: f32) {
        let ready = self.open.x > 0.98 && self.open.to == 1.0 && self.x.x.abs() < 0.5 && !self.scrubbing && a.editor.is_none();
        if self.video.as_ref().is_none_or(|p| p.id != m.id) {
            self.video = None;
            if ready {
                if let Some(mut v) = a.ui.plat.video(m) {
                    v.mute(self.muted);
                    v.play(true);
                    a.ui.plat.keep_awake(true);
                    self.video = Some(Player { id: m.id, v, tex: None, playing: true, ended: false });
                }
            }
        }
        if let Some(p) = &mut self.video {
            if let Some(f) = p.v.frame() {
                a.ui.gpu.dev.refill(f.w, f.h, &f.px, &mut p.tex);
            }
            if let Some(t) = &p.tex {
                a.ui.cv.image(t, r, radius, uv_crop(m.aspect(), &r), Color::WHITE, 0.0);
            }
            let (at, len) = (p.v.position(), p.v.duration());
            if p.playing && len > 0 && at + 60 >= len {
                p.playing = false;
                p.ended = true;
                p.v.play(false);
                a.ui.plat.keep_awake(false);
                self.chrome.to = 1.0;
            }
            if p.playing {
                a.ui.busy = true;
            }
        }
    }

    fn draw_chrome(&mut self, a: &mut App, m: &Media, c: f32, info: f32) {
        let s = a.ui.cv.screen();
        let top = a.ui.inset.top;
        let bottom = s.h - a.ui.inset.bottom.max(12.0) - 4.0;
        let l = a.ui.th.label;
        a.ui.cv.save();
        a.ui.cv.fade(c);
        a.ui.cv.backdrop();
        let slide = (1.0 - c) * 14.0;
        a.ui.cv.save();
        a.ui.cv.translate(0.0, -slide);
        a.ui.round_icon(38.0, top + 28.0, 44.0, "chevron_left", 20.0, l, Act::Close);
        a.ui.round_icon(s.w - 38.0, top + 28.0, 44.0, "ellipsis", 22.0, l, Act::Menu(M::Viewer));
        if !m.video {
            let on = self.scene.as_ref().is_some_and(|s| s.x.to > 0.5);
            a.ui.round_icon(s.w - 38.0, top + 82.0, 40.0, "cube", 20.0, if on { a.ui.th.blue } else { l }, Act::Scene);
        }
        if a.meta(m.id).is_some_and(|x| x.motion.is_some()) {
            let r = rect(16.0, top + 64.0, 82.0, 32.0);
            a.ui.glass_button(r, Act::Menu(M::Live));
            a.ui.cv.icon(if a.lib.user.loops.contains(&m.id) { "repeat" } else { "smallcircle_circle" }, r.x + 18.0, r.cy(), 17.0, l);
            a.ui.cv.label("LIVE", r.x + 32.0, r.cy(), 12.5, 700, l, Align::Left);
            a.ui.cv.icon("chevron_down", r.right() - 13.0, r.cy(), 9.0, l);
        }
        // Date over place, or date over time.
        let when = util::friendly(m.taken, a.lib.now, a.lib.offset);
        let (hh, mm) = util::clock(m.taken, a.lib.offset);
        let place = a.lib.index.seen.get(&m.id).map(|f| f.place.as_str()).filter(|p| !p.is_empty()).map(|p| p.split(',').next().unwrap_or(p).to_owned());
        let (t1, t2) = match place {
            Some(p) => (p, format!("{when}  {hh:02}.{mm:02}")),
            None => (when, format!("{hh:02}.{mm:02}")),
        };
        let t2 = if util::indonesian() { t2 } else { t2.replace('.', ":") };
        let w = a.ui.cv.measure(&t1, 15.0, 600).max(a.ui.cv.measure(&t2, 12.0, 500)).min(s.w - 170.0) + 34.0;
        let r = rect(s.cx() - w / 2.0, top + 6.0, w, 44.0);
        let g = a.ui.pane(r, 22.0);
        a.ui.cv.glass(g);
        let d = a.ui.th.dim;
        a.ui.cv.label_max(&t1, r.cx(), r.cy() - 7.5, 15.0, 600, l, Align::Center, w - 24.0);
        a.ui.cv.label_max(&t2, r.cx(), r.cy() + 9.5, 12.0, 500, d, Align::Center, w - 24.0);
        a.ui.cv.restore();

        a.ui.cv.translate(0.0, slide);
        let trash = a.lib.trash.iter().any(|t| t.id == m.id);
        let cy = bottom - 26.0;
        if trash {
            let half = (s.w - 50.0) / 2.0;
            for (i, (n, o, col)) in [(tr("Recover", "Pulihkan"), Op::Restore, l), (tr("Delete", "Hapus"), Op::Delete, a.ui.th.red)].into_iter().enumerate() {
                let r = rect(20.0 + i as f32 * (half + 10.0), cy - 26.0, half, 52.0);
                a.ui.glass_button(r, Act::Op(o));
                a.ui.cv.label(n, r.cx(), r.cy(), 17.0, 600, col, Align::Center);
            }
        } else {
            a.ui.round_icon(46.0, cy, 52.0, "square_arrow_up", 23.0, l, Act::Op(Op::Share));
            a.ui.round_icon(s.w - 46.0, cy, 52.0, "trash", 23.0, l, Act::Op(Op::Trash));
            let n = 3;
            let pill = rect(s.cx() - n as f32 * 32.0 - 2.0, cy - 26.0, n as f32 * 64.0 + 4.0, 52.0);
            let fav = a.lib.is_fav(m);
            let acts: [(&'static str, Act); 3] = [
                (if fav { "heart_fill" } else { "heart" }, Act::Op(Op::Fav(!fav))),
                ("info_circle", Act::Info),
                ("slider_horizontal_3", Act::Edit),
            ];
            let mut g = a.ui.pane(pill, 26.0);
            for (i, (_, act)) in acts.iter().take(n).enumerate() {
                let h = a.ui.held(act);
                if h > 0.0 {
                    g.touch = Some((pill.x + 34.0 + 64.0 * i as f32, cy, h));
                }
            }
            a.ui.cv.glass(g);
            for (i, (icon, act)) in acts.into_iter().take(n).enumerate() {
                let cx = pill.x + 34.0 + 64.0 * i as f32;
                let mut size = 24.0 + a.ui.held(&act) * 3.0;
                let mut col = if i == 0 && fav { a.ui.th.red } else { l };
                if let (0, Some((t0, true))) = (i, self.heart) {
                    let q = ((a.ui.time - t0) / 0.5) as f32;
                    size += 12.0 * (q * std::f32::consts::PI).sin() * (1.0 - q);
                }
                if i == 1 && info > 0.5 {
                    col = a.ui.th.blue;
                }
                a.ui.cv.icon(icon, cx, cy, size, col);
                a.ui.tap(rect(cx - 32.0, cy - 26.0, 64.0, 52.0), act);
            }
        }
        if info < 0.6 {
            a.ui.cv.fade(1.0 - info * 1.6);
            let y = bottom - 26.0 - if m.video { 120.0 } else { 112.0 };
            // Writing in the photo can be selected.
            if !m.video && self.x.x == 0.0 && a.reading(m.id).is_some_and(|l| !l.is_empty()) {
                let on = self.text.as_ref().is_some_and(|t| t.x.to > 0.0);
                a.ui.round_icon(s.w - 38.0, y, 40.0, "doc_text_viewfinder", 21.0, if on { a.ui.th.blue } else { l }, Act::Text(live::Tx::Toggle));
            }
            match self.text.as_ref().filter(|t| t.x.to > 0.0) {
                Some(t) => a.text_menu(t, y - 52.0),
                None => a.talk_pill(m.id, y),
            }
            if m.video && self.video.is_some() {
                self.draw_timeline(a, bottom - 26.0 - 62.0);
            } else if self.ids.len() > 1 {
                self.draw_strip(a, bottom - 26.0 - 58.0);
            }
        }
        a.ui.cv.restore();
    }

    /// Thin thumbnails along the bottom; the open photo stands wider.
    fn draw_strip(&mut self, a: &mut App, cy: f32) {
        let s = a.ui.cv.screen();
        let (w, h) = (26.0, 38.0);
        let near = |d: f32| (1.0 - d.abs()).clamp(0.0, 1.0);
        let wide = |a: f32| (h * a).clamp(26.0, 62.0) - 26.0 + 14.0;
        let lo = (self.strip - s.w / 60.0 - 2.0).max(0.0) as usize;
        let hi = ((self.strip + s.w / 60.0 + 3.0) as usize).min(self.ids.len());
        let me = self.i;
        let extra = a.lib.get(self.ids[me]).map_or(0.0, |m| wide(m.aspect()) - 14.0);
        for k in lo..hi {
            let Some(m) = a.lib.get(self.ids[k]) else { continue };
            let d = k as f32 - self.strip;
            let e = if self.scrubbing { 0.0 } else { ease(near(d)) };
            // Neighbours make room for the wide one.
            let shove = if self.scrubbing { 0.0 } else { d.clamp(-1.0, 1.0) * (extra * 0.5 + 7.0) };
            let cw = w + if k == me { extra * e } else { 0.0 };
            let x = s.cx() + d * 30.0 + shove;
            let r = rect(x - cw / 2.0, cy - h / 2.0, cw, h);
            a.ui.thumb(m, r, 5.0, Color::WHITE);
        }
        a.ui.hit(rect(0.0, cy - 28.0, s.w, 56.0), What::Drag(D_STRIP, Axis::H));
    }
    fn draw_timeline(&mut self, a: &mut App, cy: f32) {
        let s = a.ui.cv.screen();
        let l = a.ui.th.label;
        let Some(p) = &self.video else { return };
        let (at, len, playing) = (p.v.position(), p.v.duration().max(1), p.playing);
        let bar = rect(16.0, cy - 24.0, s.w - 32.0, 48.0);
        let g = a.ui.pane(bar, 24.0);
        a.ui.cv.glass(g);
        a.ui.cv.icon(if playing { "pause_fill" } else { "play_fill" }, 42.0, cy, 21.0, l);
        a.ui.cv.icon(if self.muted { "speaker_slash_fill" } else { "speaker_2_fill" }, s.w - 42.0, cy, 20.0, l);
        let (x, w) = (76.0, s.w - 152.0);
        let f = (at as f32 / len as f32).clamp(0.0, 1.0);
        a.ui.cv.rrect(rect(x, cy - 9.0, w, 6.0), 3.0, l.a(0.18));
        a.ui.cv.rrect(rect(x, cy - 9.0, (w * f).max(6.0), 6.0), 3.0, l);
        let d = a.ui.th.dim;
        a.ui.cv.label(&util::duration(at), x, cy + 9.0, 11.0, 600, d, Align::Left);
        a.ui.cv.label(&format!("-{}", util::duration(len.saturating_sub(at))), x + w, cy + 9.0, 11.0, 600, d, Align::Right);
        a.ui.hit(bar, What::Drag(D_VIDEO, Axis::H));
        a.ui.tap(rect(16.0, cy - 24.0, 54.0, 48.0), Act::Play);
        a.ui.tap(rect(s.w - 70.0, cy - 24.0, 54.0, 48.0), Act::Mute);
    }

    fn draw_info(&mut self, a: &mut App, m: &Media, t: f32) {
        let s = a.ui.cv.screen();
        let h = s.h * INFO_H;
        let r = rect(0.0, s.h - h * self.info.x, s.w, h + 60.0);
        let th = a.ui.th;
        a.ui.cv.backdrop();
        a.ui.cv.shadow(r, 34.0, 20.0, Color::BLACK.a(0.16 * t));
        a.ui.cv.rrect(r, 34.0, if th.dark { Color::hex(0x141416) } else { Color::WHITE });
        a.ui.hit(r, What::Block);
        let content = a.heights.get(&80).copied().unwrap_or(600.0);
        let view = rect(r.x, r.y + 22.0, r.w, h - 22.0);
        let pos = a.ui.scroll(80, view, content, false);
        a.ui.hit(rect(r.x, r.y, r.w, 64.0), What::Drag(D_INFO, Axis::V));
        a.ui.cv.save();
        a.ui.cv.clip(view, 0.0);
        let (x, w) = (20.0, s.w - 40.0);
        let y0 = view.y + 10.0 - pos;
        let mut y = y0;
        // Caption
        let cap = a.lib.user.caption.get(&m.id).cloned();
        let ch = a.ui.cv.paragraph(cap.as_deref().unwrap_or(tr("Add a Caption", "Tambah Keterangan")), rect(x, y, w, 90.0), 17.0, 400, if cap.is_some() { th.label } else { th.faint }, Align::Left, 4);
        a.ui.tap(rect(x, y - 6.0, w, ch + 12.0), Act::Ask(Ask::Caption));
        y += ch + 14.0;
        // Rating
        let stars = a.lib.user.rating.get(&m.id).copied().unwrap_or(0);
        let rate = a.lib.user.stars || stars > 0;
        for n in 1..=if rate { 5u8 } else { 0 } {
            let cx = x + 11.0 + (n - 1) as f32 * 32.0;
            a.ui.cv.icon(if n <= stars { "star_fill" } else { "star" }, cx, y + 10.0, 21.0, if n <= stars { Color::hex(0xFFB800) } else { th.faint });
            a.ui.tap(rect(cx - 16.0, y - 8.0, 32.0, 38.0), Act::Rate(n));
        }
        y += if rate { 38.0 } else { 0.0 };
        a.ui.cv.fill(rect(x, y, w, 0.7), th.sep);
        y += 14.0;
        // Date
        let (hh, mm) = util::clock(m.taken, a.lib.offset);
        let c = if util::indonesian() { '.' } else { ':' };
        a.ui.cv.label(&format!("{}, {} • {hh:02}{c}{mm:02}", util::day_name(m.taken, a.lib.offset), util::long_date(util::date(m.taken, a.lib.offset))), x, y + 9.0, 15.5, 600, th.label, Align::Left);
        y += 27.0;
        a.ui.cv.label_max(&m.name, x, y + 6.0, 13.5, 400, th.dim, Align::Left, w);
        y += 26.0;
        // Camera card
        let meta = a.meta(m.id).unwrap_or_default();
        let known = !meta.camera.is_empty();
        let shots: Vec<&String> = [&meta.iso, &meta.focal, &meta.ev, &meta.aperture, &meta.shutter].into_iter().filter(|v| !v.is_empty()).collect();
        let card = rect(x, y, w, if shots.is_empty() { 84.0 } else { 122.0 });
        a.ui.cv.rrect(card, 22.0, th.card);
        a.ui.cv.label_max(if known { &meta.camera } else { tr("No camera information", "Tidak ada info kamera") }, x + 16.0, y + 20.0, 15.0, 600, th.label, Align::Left, w - 100.0);
        let kind = m.mime.rsplit('/').next().unwrap_or("").to_uppercase().replace("JPEG", "JPG").replace("X-ADOBE-DNG", "RAW");
        let kw = a.ui.cv.measure(&kind, 11.0, 700) + 14.0;
        a.ui.cv.rrect(rect(x + w - 16.0 - kw, y + 11.0, kw, 19.0), 6.0, th.label.a(0.10));
        a.ui.cv.label(&kind, x + w - 16.0 - kw / 2.0, y + 20.5, 11.0, 700, th.dim, Align::Center);
        a.ui.cv.fill(rect(x, y + 41.0, w, 0.7), th.sep);
        let lens = if meta.lens.is_empty() { String::new() } else { format!("{}  ", meta.lens) };
        let mp = (m.w as f64 * m.h as f64 / 1e6 * 10.0).round() / 10.0;
        let size = if m.video { format!("{} × {}  •  {}  •  {}", m.w, m.h, util::duration(m.dur), util::bytes(m.size)) } else { format!("{mp} MP  •  {} × {}  •  {}", m.w, m.h, util::bytes(m.size)) };
        if !lens.is_empty() && shots.is_empty() {
            a.ui.cv.label_max(&lens, x + 16.0, y + 62.0, 13.5, 400, th.dim, Align::Left, w - 32.0);
        } else {
            a.ui.cv.label_max(&size, x + 16.0, y + 62.0, 13.5, 400, th.dim, Align::Left, w - 32.0);
        }
        if !shots.is_empty() {
            a.ui.cv.fill(rect(x, y + 83.0, w, 0.7), th.sep);
            let cw = w / shots.len() as f32;
            for (i, v) in shots.iter().enumerate() {
                a.ui.cv.label(v, x + cw * (i as f32 + 0.5), y + 103.0, 12.5, 500, th.dim, Align::Center);
                if i > 0 {
                    a.ui.cv.fill(rect(x + cw * i as f32, y + 92.0, 0.7, 22.0), th.sep);
                }
            }
        }
        y += card.h + 14.0;
        // Edited from
        if a.lib.user.edits.contains_key(&m.id) {
            y += a.row_card_at(x, y, w, "arrow_counterclockwise", tr("Revert to Original", "Kembalikan ke Asli"), "", Act::Op(Op::Revert)) + 14.0;
        }
        // Place
        let facts = a.lib.index.seen.get(&m.id).cloned().unwrap_or_default();
        if let Some(g) = meta.geo {
            let name = if facts.place.is_empty() { crate::ml::place(g.0, g.1).unwrap_or_default() } else { facts.place.clone() };
            let coord = format!("{:.4}°, {:.4}°", g.0, g.1);
            let pr = rect(x, y, w, 64.0);
            a.ui.cv.rrect(pr, 22.0, th.card);
            a.ui.cv.rrect(rect(x + 12.0, y + 12.0, 40.0, 40.0), 20.0, th.blue);
            a.ui.cv.icon("map_pin", x + 32.0, y + 32.0, 20.0, Color::WHITE);
            a.ui.cv.label_max(if name.is_empty() { &coord } else { &name }, x + 64.0, y + 23.0, 15.5, 600, th.label, Align::Left, w - 100.0);
            a.ui.cv.label(if name.is_empty() { tr("Open in Maps", "Buka di Peta") } else { &coord }, x + 64.0, y + 42.0, 13.0, 400, th.dim, Align::Left);
            a.ui.cv.icon("arrow_up_right", x + w - 24.0, y + 32.0, 14.0, th.faint);
            a.ui.tap(pr, Act::Map);
            y += 78.0;
        }
        // People
        let faces: Vec<_> = facts.faces.iter().filter(|f| f.person > 0).take(6).cloned().collect();
        if !faces.is_empty() {
            a.ui.cv.label(tr("People", "Orang"), x, y + 8.0, 15.5, 600, th.label, Align::Left);
            y += 26.0;
            for (i, f) in faces.iter().enumerate() {
                let r = rect(x + i as f32 * 60.0, y, 50.0, 50.0);
                a.face(m.id, f.r, r, 25.0);
                a.ui.tap(r, Act::Ask(Ask::NamePerson(f.person)));
                let n = a.lib.user.people.get(&f.person).cloned();
                a.ui.cv.label_max(n.as_deref().unwrap_or("+"), r.cx(), r.bottom() + 10.0, 11.0, 500, th.dim, Align::Center, 58.0);
            }
            y += 78.0;
        }
        // Seen in the photo, and the user's own keywords
        let mut chips: Vec<(String, Option<Act>)> = a.lib.user.keywords.get(&m.id).into_iter().flatten().map(|k| (format!("#{k}  ×"), Some(Act::DropWord(k.clone())))).collect();
        chips.extend(facts.labels.iter().filter(|l| **l < 1000).map(|l| (crate::ml::label_name(*l).to_owned(), None)));
        chips.push((format!("+ {}", tr("Keyword", "Kata Kunci")), Some(Act::Ask(Ask::Word))));
        let mut cx = x;
        for (t, act) in chips {
            let tw = a.ui.cv.measure(&t, 13.5, 500) + 26.0;
            if cx + tw > x + w {
                cx = x;
                y += 40.0;
            }
            let cr = rect(cx, y, tw, 32.0);
            a.ui.cv.rrect(cr, 16.0, th.card);
            a.ui.cv.label(&t, cr.cx(), cr.cy(), 13.5, 500, if act.is_some() { th.blue } else { th.label }, Align::Center);
            if let Some(act) = act {
                a.ui.tap(cr, act);
            }
            cx += tw + 8.0;
        }
        y += 48.0;
        a.ui.cv.restore();
        a.heights.insert(80, y - y0 + 110.0);
        a.ui.cv.rrect(rect(s.cx() - 19.0, r.y + 8.0, 38.0, 5.0), 2.5, th.faint);
        // Rows that slide under the toolbar fade out.
        let e = rect(0.0, s.h - 120.0, s.w, 120.0);
        let base = if th.dark { Color::hex(0x141416) } else { Color::WHITE };
        a.ui.cv.gradient(e, 0.0, base.a(0.0), base.a(t), false);
    }
}
const INFO_H: f32 = 0.56;
const FULL: [f32; 4] = [0.0, 0.0, 1.0, 1.0];
