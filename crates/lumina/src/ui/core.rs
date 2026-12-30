//! Interface foundation: springs, scrolling, touch routing, theme and shared widgets.
use super::Act;
use crate::gfx::*;
use crate::library::Library;
use crate::platform::{Haptic, Media, Platform};
use crate::work::{Inbox, Pool, Waker};
use std::{
    collections::HashMap,
    sync::Arc,
};

// ------------------------------------------------------------------------- motion
#[derive(Clone, Copy, Debug)]
pub struct Spring {
    pub x: f32,
    pub v: f32,
    pub to: f32,
    k: f32,
    c: f32,
}
impl Spring {
    /// `response` is roughly the settle time in seconds; damping 1 never overshoots.
    pub fn new(x: f32, response: f32, damping: f32) -> Self {
        let w = std::f32::consts::TAU / response;
        Spring { x, v: 0.0, to: x, k: w * w, c: 2.0 * damping * w }
    }
    pub fn step(&mut self, dt: f32) -> bool {
        if self.x == self.to && self.v == 0.0 {
            return false;
        }
        let n = (dt / 0.004).ceil().max(1.0);
        let h = dt / n;
        for _ in 0..n as u32 {
            self.v += (self.k * (self.to - self.x) - self.c * self.v) * h;
            self.x += self.v * h;
        }
        if (self.x - self.to).abs() < 0.0006 && self.v.abs() < 0.01 {
            self.snap(self.to);
        }
        true
    }
    pub fn snap(&mut self, x: f32) {
        (self.x, self.to, self.v) = (x, x, 0.0);
    }
    pub fn moving(&self) -> bool {
        self.x != self.to || self.v != 0.0
    }
    /// Current value clamped to 0..=1.
    pub fn t(&self) -> f32 {
        self.x.clamp(0.0, 1.0)
    }
}

/// Resistance when pulled past an edge, same curve as UIScrollView.
pub fn rubber(d: f32, dim: f32) -> f32 {
    (1.0 - 1.0 / (d.abs() * 0.55 / dim + 1.0)) * dim * d.signum()
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Scroller {
    pub pos: f32,
    pub vel: f32,
    pub max: f32,
    pub drag: bool,
    raw: f32,
    goal: Option<f32>,
    pub dim: f32,
}
impl Scroller {
    pub fn begin(&mut self) {
        self.drag = true;
        self.vel = 0.0;
        self.goal = None;
        self.raw = self.pos;
    }
    pub fn by(&mut self, d: f32) {
        self.raw -= d;
        let edge = self.raw.clamp(0.0, self.max);
        self.pos = edge + rubber(self.raw - edge, self.dim.max(100.0));
    }
    pub fn end(&mut self, v: f32) {
        self.drag = false;
        self.vel = -v;
    }
    pub fn go(&mut self, to: f32) {
        self.goal = Some(to.clamp(0.0, self.max));
        self.vel = 0.0;
    }
    pub fn jump(&mut self, to: f32) {
        *self = Scroller { pos: to.clamp(0.0, self.max), max: self.max, dim: self.dim, ..Default::default() };
    }
    /// Like `jump`, but may start past an edge and glide back.
    pub fn place(&mut self, to: f32) {
        *self = Scroller { pos: to, max: self.max, dim: self.dim, ..Default::default() };
    }
    pub fn moving(&self) -> bool {
        self.drag || self.vel != 0.0 || self.goal.is_some() || self.pos < 0.0 || self.pos > self.max
    }
    pub fn step(&mut self, dt: f32) {
        if self.drag {
            return;
        }
        if let Some(g) = self.goal {
            self.pos += (g - self.pos) * (1.0 - (-dt * 11.0).exp());
            if (g - self.pos).abs() < 0.3 {
                self.pos = g;
                self.goal = None;
            }
            return;
        }
        let edge = self.pos.clamp(0.0, self.max);
        if edge != self.pos {
            // Critically damped return; carries the fling's speed over the edge.
            let n = (dt / 0.004).ceil().max(1.0);
            let (h, w) = (dt / n, 13.0);
            for _ in 0..n as u32 {
                self.vel += (-w * w * (self.pos - edge) - 2.0 * w * self.vel) * h;
                self.pos += self.vel * h;
            }
            if (self.pos - edge).abs() < 0.25 && self.vel.abs() < 8.0 {
                self.pos = edge;
                self.vel = 0.0;
            }
            return;
        }
        if self.vel != 0.0 {
            // UIScrollView's normal deceleration: 0.998 per millisecond, integrated exactly.
            let k = 0.998f32.ln() * 1000.0;
            let f = (k * dt).exp();
            self.pos += self.vel * (f - 1.0) / k;
            self.vel *= f;
            if self.vel.abs() < 6.0 {
                self.vel = 0.0;
            }
        }
    }
}

/// Speed from the last few touch samples.
#[derive(Default, Clone)]
pub struct Tracker {
    s: Vec<(f64, f32, f32)>,
}
impl Tracker {
    pub fn clear(&mut self) {
        self.s.clear();
    }
    pub fn push(&mut self, t: f64, x: f32, y: f32) {
        self.s.push((t, x, y));
        if self.s.len() > 24 {
            self.s.remove(0);
        }
    }
    pub fn velocity(&self, now: f64) -> (f32, f32) {
        let recent: Vec<_> = self.s.iter().filter(|s| now - s.0 < 0.09).collect();
        let (Some(a), Some(b)) = (recent.first(), recent.last()) else { return (0.0, 0.0) };
        let dt = (b.0 - a.0) as f32;
        if dt < 0.004 || now - b.0 > 0.06 {
            return (0.0, 0.0);
        }
        let cap = |v: f32| v.clamp(-9000.0, 9000.0);
        (cap((b.1 - a.1) / dt), cap((b.2 - a.2) / dt))
    }
}

// -------------------------------------------------------------------------- touch
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Tap(Act),
    /// Tap plus long press.
    Hold(Act, Act),
    Scroll(u32, bool), // id, horizontal
    Drag(u32, Axis),
    Block,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Axis {
    Any,
    H,
    V,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ph {
    Begin,
    Move,
    End,
}
/// One step of a drag: position, change since the last step, total change, speed.
#[derive(Clone, Copy, Debug)]
pub struct Dr {
    pub ph: Ph,
    pub x: f32,
    pub y: f32,
    pub dx: f32,
    pub dy: f32,
    pub tx: f32,
    pub ty: f32,
    pub vx: f32,
    pub vy: f32,
}
#[derive(Clone, Debug)]
pub struct Hit {
    pub r: Rect,
    pub what: What,
}

pub struct Press {
    pub act: Act,
    pub r: Rect,
}

#[derive(Clone, Copy)]
pub struct Theme {
    pub dark: bool,
    pub bg: Color,
    pub card: Color,
    pub label: Color,
    pub dim: Color,
    pub faint: Color,
    pub sep: Color,
    pub blue: Color,
    pub red: Color,
    pub glass: Color,
    pub hole: Color,
}
pub const YELLOW: Color = Color::hex(0xFFD60A);
impl Theme {
    pub fn new(dark: bool) -> Self {
        if dark {
            Theme {
                dark,
                bg: Color::hex(0x000000),
                card: Color::hex(0x1C1C1E),
                label: Color::hex(0xFFFFFF),
                dim: Color::hex(0xEBEBF5).a(0.62),
                faint: Color::hex(0xEBEBF5).a(0.32),
                sep: Color::hex(0x545458).a(0.55),
                blue: Color::hex(0x0091FF),
                red: Color::hex(0xFF4245),
                glass: Color::hex(0x1D1D20).a(0.52),
                hole: Color::hex(0x222224),
            }
        } else {
            Theme {
                dark,
                bg: Color::hex(0xFFFFFF),
                card: Color::hex(0xF2F2F7),
                label: Color::hex(0x000000),
                dim: Color::hex(0x3C3C43).a(0.62),
                faint: Color::hex(0x3C3C43).a(0.32),
                sep: Color::hex(0x3C3C43).a(0.22),
                blue: Color::hex(0x0088FF),
                red: Color::hex(0xFF383C),
                glass: Color::hex(0xFFFFFF).a(0.56),
                hole: Color::hex(0xE9E9EE),
            }
        }
    }
}

pub struct Insets {
    pub top: f32,
    pub bottom: f32,
    pub keyboard: f32,
}

/// Light above white on the screen.
pub struct Hdr {
    /// Whether this screen can do it at all.
    pub can: bool,
    /// How much brighter than white it can be right now. The system decides.
    pub room: f32,
    /// What the pictures of this frame ask for; 1 without any.
    pub want: f32,
    now: Spring,
}
impl Hdr {
    /// Whether the frame just drawn needs a screen that goes above white.
    pub fn on(&self) -> bool {
        self.can && (self.want > 1.0 || self.now.x > 1.01)
    }
    /// The brightest thing in it.
    pub fn top(&self) -> f32 {
        self.now.x.max(1.0)
    }
}
impl Default for Hdr {
    fn default() -> Self {
        Hdr { can: false, room: 1.0, want: 1.0, now: Spring::new(1.0, 0.45, 1.0) }
    }
}

/// Full pictures for the viewer: a screen-sized version, then the original when zoomed.
#[derive(Default)]
struct Pictures {
    have: HashMap<(u64, bool), (Arc<Tex>, u64)>,
    wait: HashMap<(u64, bool), ()>,
    failed: HashMap<u64, ()>,
    /// The same with their light above white; `None` for those without, or not known yet.
    lit: HashMap<u64, (Option<Arc<PhotoTex>>, u64)>,
}

pub struct Ui {
    pub cv: Canvas,
    pub gpu: Renderer,
    pub plat: Arc<dyn Platform>,
    pub pool: Pool,
    pub wake: Waker,
    pub th: Theme,
    pub time: f64,
    pub dt: f32,
    pub inset: Insets,
    pub hits: Vec<Hit>,
    pub press: Option<Press>,
    pub press_amt: Spring,
    pub finger: (f32, f32),
    /// Something on screen is still moving or loading.
    pub busy: bool,
    pub light: [f32; 2],
    pub scrolls: HashMap<u32, Scroller>,
    frame: u64,
    thumbs: Inbox<(u64, bool, Option<ThumbData>)>,
    wanted: HashMap<u64, u64>,
    failed: HashMap<u64, f64>,
    born: HashMap<u64, f64>,
    pub fonts: Vec<&'static str>,
    pics: Pictures,
    pic_in: Inbox<(u64, bool, Option<Arc<Tex>>)>,
    lit_in: Inbox<(u64, Option<Arc<PhotoTex>>)>,
    pub hdr: Hdr,
}

pub fn uv_crop(a: f32, r: &Rect) -> [f32; 4] {
    let b = r.w / r.h.max(0.01);
    if a > b {
        let w = b / a;
        [0.5 - w / 2.0, 0.0, 0.5 + w / 2.0, 1.0]
    } else {
        let h = a / b;
        // Portraits are cropped a little above the middle, where faces are.
        let c = 0.5 - (1.0 - h) * 0.12;
        [0.0, c - h / 2.0, 1.0, c + h / 2.0]
    }
}

pub fn canvas(fonts: &[&str], plat: &Arc<dyn Platform>) -> Canvas {
    let mut cv = Canvas::new(fonts);
    if plat.paints_emoji() {
        let p = plat.clone();
        cv.text.emoji = Some(Box::new(move |t, px| p.emoji(t, px)));
    }
    cv
}
impl Ui {
    pub fn new(gpu: Renderer, plat: Arc<dyn Platform>, wake: Waker, font_dirs: &[&'static str]) -> Self {
        Ui {
            fonts: font_dirs.to_vec(),
            cv: canvas(font_dirs, &plat),
            gpu,
            plat,
            pool: Pool::new(5),
            wake,
            th: Theme::new(false),
            time: 0.0,
            dt: 0.0,
            inset: Insets { top: 54.0, bottom: 20.0, keyboard: 0.0 },
            hits: vec![],
            press: None,
            press_amt: Spring::new(0.0, 0.28, 0.72),
            finger: (0.0, 0.0),
            busy: false,
            light: [-0.55, -0.83],
            scrolls: HashMap::new(),
            frame: 0,
            thumbs: Inbox::default(),
            wanted: HashMap::new(),
            failed: HashMap::new(),
            born: HashMap::new(),
            pics: Pictures::default(),
            pic_in: Inbox::default(),
            lit_in: Inbox::default(),
            hdr: Hdr::default(),
        }
    }

    pub fn begin(&mut self) {
        self.frame += 1;
        self.busy = false;
        self.hits.clear();
        let dt = self.dt;
        for s in self.scrolls.values_mut() {
            s.step(dt);
            self.busy |= s.moving() && !s.drag;
        }
        self.busy |= self.press_amt.step(dt);
        let h = &mut self.hdr;
        h.now.to = if h.want > 1.0 { h.room.max(1.0) } else { 1.0 };
        h.want = 1.0;
        self.busy |= h.now.step(dt);
        // Bounded uploads per frame keep a fast fling free of hitches.
        for _ in 0..8 {
            let Some((id, large, d)) = self.thumbs.next() else { break };
            self.wanted.remove(&tag(id, large));
            match d {
                Some(d) => {
                    if self.gpu.thumb(id, large).is_none() {
                        self.born.insert(id, self.time);
                    }
                    self.gpu.put_thumb(id, &d);
                }
                None => {
                    self.failed.insert(id, self.time);
                }
            }
            self.busy = true;
        }
        while let Some((id, p)) = self.lit_in.next() {
            if let Some(l) = self.pics.lit.get_mut(&id) {
                l.0 = p;
            }
        }
        while self.pics.lit.values().filter(|l| l.0.is_some()).count() > 4 {
            let Some(old) = self.pics.lit.iter().filter(|l| l.1.0.is_some()).min_by_key(|l| l.1.1).map(|l| *l.0) else { break };
            self.pics.lit.remove(&old);
        }
        while let Some((id, full, t)) = self.pic_in.next() {
            self.pics.wait.remove(&(id, full));
            match t {
                Some(t) => {
                    self.pics.have.insert((id, full), (t, self.frame));
                }
                None => {
                    self.pics.failed.insert(id, ());
                }
            }
            self.busy = true;
        }
        for (full, cap) in [(false, 7), (true, 1)] {
            while self.pics.have.keys().filter(|k| k.1 == full).count() > cap {
                let Some(old) = self.pics.have.iter().filter(|e| e.0.1 == full).min_by_key(|e| e.1.1).map(|e| *e.0) else { break };
                self.pics.have.remove(&old);
            }
        }
        if self.frame % 20 == 0 {
            // Requests that scrolled away are dropped before anyone decodes them.
            let f = self.frame;
            let w = &self.wanted;
            for t in self.pool.drop_where(|t| w.get(&t).is_some_and(|s| f - s > 24)) {
                self.wanted.remove(&t);
            }
            let now = self.time;
            self.born.retain(|_, t| now - *t < 1.0);
        }
    }

    /// Advances a spring and keeps frames coming while it moves.
    pub fn run(&mut self, s: &mut Spring) -> f32 {
        self.busy |= s.step(self.dt);
        s.x
    }
    /// Registers a scrollable area and returns its position.
    pub fn scroll(&mut self, id: u32, area: Rect, content: f32, horizontal: bool) -> f32 {
        let dim = if horizontal { area.w } else { area.h };
        let s = self.scrolls.entry(id).or_default();
        s.max = (content - dim).max(0.0);
        s.dim = dim;
        let p = s.pos;
        self.hit(area, What::Scroll(id, horizontal));
        p
    }

    // -- touch targets --------------------------------------------------------
    pub fn hit(&mut self, r: Rect, what: What) {
        self.hits.push(Hit { r, what });
    }
    pub fn tap(&mut self, r: Rect, act: Act) {
        self.hit(r, What::Tap(act));
    }
    /// 0..1 while this control is held.
    pub fn held(&self, act: &Act) -> f32 {
        match &self.press {
            Some(p) if p.act == *act => self.press_amt.x.max(0.0),
            _ => 0.0,
        }
    }
    pub fn haptic(&self, h: Haptic) {
        self.plat.haptic(h);
    }

    // -- pictures -------------------------------------------------------------
    /// Draws a cropped thumbnail, loading it if needed. `None` until something is there.
    pub fn thumb(&mut self, m: &Media, r: Rect, radius: f32, c: Color) -> bool {
        self.thumb_uv(m, r, radius, uv_crop(m.aspect(), &r), c)
    }
    pub fn thumb_uv(&mut self, m: &Media, r: Rect, radius: f32, uv: [f32; 4], c: Color) -> bool {
        let screen = self.cv.screen();
        let near = r.bottom() > -screen.h * 0.6 && r.y < screen.h * 1.6 && r.right() > -screen.w && r.x < screen.w * 2.0;
        if !near {
            return true;
        }
        let large = r.h * self.cv.scale / (uv[3] - uv[1]).max(0.05) > THUMB_S as f32 * 1.25;
        let got = self.gpu.thumb(m.id, large);
        if got.is_none_or(|g| !g.1) {
            self.want(m, large);
        }
        let visible = r.bottom() > 0.0 && r.y < screen.h;
        if !visible {
            return true;
        }
        match got {
            Some((t, _)) => {
                let mut c = c;
                if let Some(b) = self.born.get(&m.id) {
                    let a = ((self.time - b) / 0.18) as f32;
                    if a < 1.0 {
                        self.cv.rrect(r, radius, self.th.hole);
                        c = c.a(a.max(0.05));
                        self.busy = true;
                    }
                }
                self.cv.thumb(t, r, radius, uv, c);
                true
            }
            None => {
                self.cv.rrect(r, radius, self.th.hole);
                false
            }
        }
    }
    fn want(&mut self, m: &Media, large: bool) {
        let t = tag(m.id, large);
        if self.failed.get(&m.id).is_some_and(|at| self.time - at < 20.0) {
            return;
        }
        if let Some(f) = self.wanted.get_mut(&t) {
            *f = self.frame;
            return;
        }
        self.wanted.insert(t, self.frame);
        let (m, plat, tx, wake) = (m.clone(), self.plat.clone(), self.thumbs.sender(), self.wake.clone());
        self.pool.urgent(t, move || {
            let px = if large { THUMB_L } else { 256 };
            let d = plat.thumbnail(&m, px).map(|i| ThumbData::new(&i, large));
            let _ = tx.send((m.id, large, d));
            wake();
        });
    }
    /// Best available texture for the viewer. `full` asks for the original resolution.
    pub fn picture(&mut self, m: &Media, full: bool) -> Option<Arc<Tex>> {
        let f = self.frame;
        for q in [full, !full] {
            if q == full && !self.pics.have.contains_key(&(m.id, q)) {
                self.load_picture(m, q);
            }
            if let Some(t) = self.pics.have.get_mut(&(m.id, q)) {
                t.1 = f;
                return Some(t.0.clone());
            }
        }
        None
    }
    pub fn load_picture(&mut self, m: &Media, full: bool) {
        let k = (m.id, full);
        if m.video || self.pics.have.contains_key(&k) || self.pics.wait.contains_key(&k) || self.pics.failed.contains_key(&m.id) {
            return;
        }
        self.pics.wait.insert(k, ());
        let max = if full { self.gpu.dev.max_dim } else { (self.cv.w.max(self.cv.h) * self.cv.scale * 0.75) as u32 };
        let (m, plat, tx, wake, dev) = (m.clone(), self.plat.clone(), self.pic_in.sender(), self.wake.clone(), self.gpu.dev.clone());
        self.pool.urgent(u64::MAX, move || {
            let mut img = plat.decode(&m, max);
            // The system often knows only the small preview inside a raw file.
            if full && crate::raw::known(&m.mime, &m.name) && img.as_ref().is_none_or(|i| i.w.max(i.h) < max.min(m.w.max(m.h)) * 9 / 10) {
                match plat.file(&m).and_then(|f| crate::raw::open(f, max)) {
                    Ok(p) => img = Some(p.plain().img),
                    Err(e) => log::warn!("{}: {e:#}", m.id),
                }
            }
            let t = img.map(|i| if full { dev.upload(&i) } else { dev.upload_soft(&i) });
            let _ = tx.send((m.id, full, t));
            wake();
        });
    }
    /// The picture `t` with its light above white, once that is known.
    pub fn lit(&mut self, m: &Media, t: &Arc<Tex>) -> Option<Arc<PhotoTex>> {
        if !self.hdr.can || m.video {
            return None;
        }
        if let Some(l) = self.pics.lit.get_mut(&m.id) {
            l.1 = self.frame;
            let p = l.0.as_mut()?;
            if !Arc::ptr_eq(&p.src, t) {
                *p = self.gpu.dev.with_src(p, t.clone());
            }
            return Some(p.clone());
        }
        self.pics.lit.insert(m.id, (None, self.frame));
        let (m, t, plat, tx, wake, dev) = (m.clone(), t.clone(), self.plat.clone(), self.lit_in.sender(), self.wake.clone(), self.gpu.dev.clone());
        self.pool.urgent(u64::MAX, move || {
            let fits = |g: &crate::hdr::Gain| ((g.w as f32 / g.h as f32) / (t.w as f32 / t.h as f32) - 1.0).abs() < 0.05;
            if let Some(g) = crate::photo::light(&plat, &m).filter(fits) {
                let _ = tx.send((m.id, Some(dev.lit(t, &g))));
                wake();
            }
        });
        None
    }
    /// How bright `t` may be drawn now, as a multiple of white; also asks for that light.
    pub fn bright(&mut self, t: &PhotoTex) -> f32 {
        if !self.hdr.can || !t.has_light() {
            return 1.0;
        }
        self.hdr.want = self.hdr.want.max(t.stops().exp2());
        self.hdr.now.x.max(1.0)
    }
    pub fn forget(&mut self, id: u64) {
        self.pics.lit.remove(&id);
        self.gpu.forget_thumb(id);
        self.pics.have.retain(|k, _| k.0 != id);
        self.failed.remove(&id);
        self.pics.failed.remove(&id);
    }
    /// Memory is short: big pictures go, they load again in a moment.
    pub fn trim(&mut self) {
        self.pics.have.clear();
        self.pics.lit.clear();
    }

    // -- widgets --------------------------------------------------------------
    pub fn pane(&self, r: Rect, radius: f32) -> Glass {
        let mut g = Glass::new(r, radius, self.th.glass);
        if self.th.dark {
            g.shadow = 0.30;
        }
        g
    }
    /// A glass control that swells and lights up under the finger.
    pub fn glass_button(&mut self, r: Rect, act: Act) -> Rect {
        let h = self.held(&act);
        let grow = h * (r.h * 0.07).min(4.5);
        let r2 = r.inset(-grow);
        let mut g = self.pane(r2, r2.h / 2.0);
        if h > 0.0 {
            g.touch = Some((self.finger.0, self.finger.1, h));
        }
        self.cv.glass(g);
        self.tap(r, act);
        r2
    }
    pub fn round_icon(&mut self, cx: f32, cy: f32, d: f32, icon: &'static str, size: f32, c: Color, act: Act) {
        self.glass_button(rect(cx - d / 2.0, cy - d / 2.0, d, d), act);
        self.cv.icon(icon, cx, cy, size, c);
    }
    pub fn switch(&mut self, x: f32, cy: f32, on: bool, act: Act) {
        let r = rect(x - 60.0, cy - 14.0, 60.0, 28.0);
        let t = on as u8 as f32;
        self.cv.rrect(r, 14.0, if on { Color::hex(0x34C759) } else { self.th.faint.a(0.7) });
        let k = rect(r.x + 2.0 + t * 19.0, r.y + 2.0, 37.0, 24.0);
        self.cv.shadow(k, 12.0, 3.0, Color::BLACK.a(0.18));
        self.cv.rrect(k, 12.0, Color::WHITE);
        self.tap(r.inset(-8.0), act);
    }
    /// Blur and tint that let content fade out under the header.
    pub fn top_edge(&mut self, h: f32) {
        let r = rect(0.0, 0.0, self.cv.w, h);
        let bg = self.th.bg;
        self.cv.edge_blur(r, false, 3.2, bg.a(if self.th.dark { 0.50 } else { 0.62 }));
    }
    pub fn bottom_edge(&mut self, h: f32) {
        let r = rect(0.0, self.cv.h - h, self.cv.w, h);
        let bg = self.th.bg;
        self.cv.edge_blur(r, true, 2.2, bg.a(if self.th.dark { 0.38 } else { 0.42 }));
    }
    pub fn badges(&mut self, lib: &Library, m: &Media, r: Rect, picking: bool) {
        if r.w < 58.0 {
            return;
        }
        let s = (r.w / 130.0).clamp(0.75, 1.15);
        let fav = lib.is_fav(m);
        // The mark of a selection sits where the length stands.
        let video = m.video && !picking;
        if video || fav {
            let g = rect(r.x, r.bottom() - 30.0 * s, r.w, 30.0 * s);
            self.cv.gradient(g, 0.0, Color::BLACK.a(0.0), Color::BLACK.a(0.34), false);
        }
        if video {
            self.cv.label(&crate::util::duration(m.dur), r.right() - 6.0 * s, r.bottom() - 11.0 * s, 12.5 * s, 600, Color::WHITE, Align::Right);
        }
        if fav {
            self.cv.icon("heart_fill", r.x + 13.0 * s, r.bottom() - 12.0 * s, 14.0 * s, Color::WHITE);
        }
    }
}

fn tag(id: u64, large: bool) -> u64 {
    id << 1 | large as u64
}

pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn spring_settles_and_is_frame_rate_independent() {
        let run = |dt: f32| {
            let mut s = Spring::new(0.0, 0.4, 0.85);
            s.to = 1.0;
            let mut t = 0.0;
            while t < 0.2 {
                s.step(dt);
                t += dt;
            }
            let mid = s.x;
            for _ in 0..600 {
                s.step(dt);
            }
            assert_eq!(s.x, 1.0);
            mid
        };
        assert!((run(1.0 / 60.0) - run(1.0 / 120.0)).abs() < 0.06);
    }
    #[test]
    fn fling_past_the_end_comes_back() {
        let mut s = Scroller { max: 1000.0, dim: 800.0, pos: 900.0, ..Default::default() };
        s.begin();
        s.by(-20.0);
        s.end(-4000.0);
        let mut peak = 0.0f32;
        for _ in 0..400 {
            s.step(1.0 / 120.0);
            peak = peak.max(s.pos);
        }
        assert!(peak > 1000.0 && peak < 1400.0, "peak {peak}");
        assert_eq!(s.pos, 1000.0);
        assert!(!s.moving());
    }
    #[test]
    fn drag_past_the_edge_resists() {
        let mut s = Scroller { max: 0.0, dim: 800.0, ..Default::default() };
        s.begin();
        s.by(200.0);
        assert!(s.pos < -50.0 && s.pos > -120.0);
    }
    #[test]
    fn crop_keeps_aspect() {
        let r = rect(0.0, 0.0, 100.0, 100.0);
        for a in [0.4, 0.75, 1.0, 1.5, 3.0] {
            let uv = uv_crop(a, &r);
            assert!(uv.iter().all(|v| (-0.001..=1.001).contains(v)));
            assert!(((uv[2] - uv[0]) * a / (uv[3] - uv[1]) - 1.0).abs() < 1e-3);
        }
    }
}
