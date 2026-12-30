//! How it looks: drawn anew for every displayed frame.
use crate::app::*;
use crate::lens::{self, OCTAVE};
use crate::rig::*;
use lumina::edit::look::Group;
use lumina::gfx::*;
use lumina::ui::{ease, lerp};
use lumina::util::tr;
use std::f32::consts::{FRAC_PI_2, TAU};

pub const YELLOW: Color = Color::hex(0xFFD60A);
const RED: Color = Color::hex(0xFF3B30);
const W: Color = Color::WHITE;
const K: Color = Color::BLACK;
/// Dark clear glass, as over a viewfinder.
const DARK: Color = Color([0.08, 0.08, 0.09, 0.34]);

fn glass(r: Rect, radius: f32, tint: Color) -> Glass {
    Glass { shadow: 0.22, bezel: 11.0, refract: 13.0, ..Glass::new(r, radius, tint) }
}
fn clock(s: f64) -> String {
    let s = s as u64;
    format!("{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}
pub(crate) fn tool_icon(t: Tool) -> &'static str {
    match t {
        Tool::Flash => "bolt_fill",
        Tool::Live => "smallcircle_circle",
        Tool::Timer => "timer",
        Tool::Exposure => "plus_slash_minus",
        Tool::Styles => "square_grid_3x2",
        Tool::Aspect => "selection_pin_in_out",
        Tool::Night => "moon",
        Tool::Format => "photo",
        Tool::Grid => "square_grid_3x2",
        Tool::Level => "line_horizontal_3_decrease",
        Tool::Size => "videocam",
        Tool::Steady => "hand_draw",
        Tool::Depth => "f_cursive_circle",
        Tool::Settings => "gear",
    }
}
fn tool_name(t: Tool) -> &'static str {
    match t {
        Tool::Flash => tr("Flash", "Lampu Kilat"),
        Tool::Live => tr("Live", "Live"),
        Tool::Timer => tr("Timer", "Timer"),
        Tool::Exposure => tr("Exposure", "Pajanan"),
        Tool::Styles => tr("Styles", "Gaya"),
        Tool::Aspect => tr("Aspect", "Aspek"),
        Tool::Night => tr("Night", "Malam"),
        Tool::Format => "RAW",
        Tool::Grid => tr("Grid", "Kisi"),
        Tool::Level => tr("Level", "Datar"),
        Tool::Size => tr("Resolution", "Resolusi"),
        Tool::Steady => tr("Stabilize", "Stabil"),
        Tool::Depth => tr("Depth", "Kedalaman"),
        Tool::Settings => tr("Settings", "Pengaturan"),
    }
}
/// What the lens blur stands for as an aperture.
fn stop(depth: f32) -> f32 {
    (16.0f32).powf(1.0 - depth) * 1.4f32.powf(depth)
}

/// The strips of `v` that a picture drawn at `p`, turned a little, may leave bare.
fn bare(v: Rect, p: Rect, turn: f32) -> impl Iterator<Item = Rect> {
    let i = p.inset(1.0 + turn.abs() * p.w.max(p.h) / 2.0);
    [rect(v.x, v.y, i.x - v.x, v.h), rect(i.right(), v.y, v.right() - i.right(), v.h), rect(v.x, v.y, v.w, i.y - v.y), rect(v.x, i.bottom(), v.w, v.bottom() - i.bottom())].into_iter().filter(|b| b.w > 0.0 && b.h > 0.0)
}
/// From the drawn picture to the one taken, for a view that turned since.
fn turned(s: &Shown) -> [[f32; 3]; 3] {
    let (n, c) = s.moved.turn.sin_cos();
    let a = s.tex.w as f32 / s.tex.h as f32;
    [[c, n / a, 0.5 - 0.5 * c - 0.5 * n / a], [-n * a, c, 0.5 - 0.5 * c + 0.5 * n * a], [0.0, 0.0, 1.0]]
}

impl App {
    fn tools(&self) -> Vec<Tool> {
        let raw = self.lens_now().is_some_and(|l| l.raw);
        match self.mode {
            Mode::Photo => [Tool::Flash, Tool::Live, Tool::Timer, Tool::Exposure, Tool::Styles, Tool::Aspect, Tool::Night, Tool::Format, Tool::Grid, Tool::Level, Tool::Settings].into_iter().filter(|t| *t != Tool::Format || raw).collect(),
            Mode::Portrait => vec![Tool::Flash, Tool::Timer, Tool::Exposure, Tool::Styles, Tool::Depth, Tool::Grid, Tool::Level, Tool::Settings],
            Mode::Pano => vec![Tool::Exposure, Tool::Styles, Tool::Level, Tool::Settings],
            _ => vec![Tool::Flash, Tool::Exposure, Tool::Size, Tool::Steady, Tool::Grid, Tool::Settings],
        }
    }
    fn lit(&self, t: Tool) -> bool {
        let p = &self.prefs;
        match t {
            Tool::Flash if self.mode.films() => self.torch,
            Tool::Flash => p.flash == Flash::On,
            Tool::Live => p.live,
            Tool::Timer => p.timer > 0,
            Tool::Exposure => self.ev != 0.0,
            Tool::Styles => !p.look.is_empty() || p.tone != 0.0 || p.color != 0.0,
            Tool::Aspect => p.aspect != 0,
            Tool::Night => self.night() > 0,
            Tool::Format => p.raw,
            Tool::Grid => p.grid,
            Tool::Level => p.level,
            Tool::Steady => p.steady,
            _ => false,
        }
    }
    fn held(&self, a: Act) -> f32 {
        (self.pressed == Some(a)) as u8 as f32
    }
    /// An icon that stays upright however the phone is held.
    fn sign(&mut self, name: &'static str, x: f32, y: f32, size: f32, c: Color) {
        let a = self.spin.x;
        self.cv.save();
        self.cv.turn(x, y, a);
        self.cv.icon(name, x, y, size, c);
        self.cv.restore();
    }
    fn word(&mut self, t: &str, x: f32, y: f32, size: f32, weight: u16, c: Color) {
        let a = self.spin.x;
        self.cv.save();
        self.cv.turn(x, y, a);
        self.cv.label(t, x, y, size, weight, c, Align::Center);
        self.cv.restore();
    }
    fn knob(&mut self, x: f32, y: f32, d: f32, act: Act) {
        let h = self.held(act);
        let r = rect(x - d / 2.0, y - d / 2.0, d, d).inset(-h * 2.5);
        self.cv.glass(Glass { touch: (h > 0.0).then_some((x, y, h)), ..glass(r, r.h / 2.0, DARK) });
        self.hits.push((r.inset(-6.0), Zone::Act(act)));
    }
    fn draw_tool(&mut self, t: Tool, x: f32, y: f32, size: f32, c: Color) {
        let films = self.mode.films();
        match t {
            Tool::Flash => {
                self.sign("bolt_fill", x, y, size, c);
                let off = if films { !self.torch } else { self.prefs.flash == Flash::Off };
                if off {
                    self.slash(x, y, size, c);
                } else if !films && self.prefs.flash == Flash::Auto {
                    self.word("A", x + size * 0.42, y + size * 0.36, size * 0.42, 700, c);
                }
            }
            Tool::Live => {
                self.cv.ring(x, y, size * 0.13, size * 0.13, 1.0, c);
                self.cv.ring(x, y, size * 0.30, size * 0.075, 1.0, c);
                for i in 0..16 {
                    let a = i as f32 / 16.0 * TAU;
                    let (s, k) = a.sin_cos();
                    let d = size * 0.075;
                    self.cv.rrect(rect(x + s * size * 0.46 - d / 2.0, y + k * size * 0.46 - d / 2.0, d, d), d / 2.0, c);
                }
                if !self.prefs.live {
                    self.slash(x, y, size, c);
                }
            }
            Tool::Aspect => self.word(["4:3", "16:9", "1:1"][self.prefs.aspect.min(2) as usize], x, y, size * 0.60, 650, c),
            Tool::Timer if self.prefs.timer > 0 => self.word(&format!("{}s", self.prefs.timer), x, y, size * 0.72, 650, c),
            Tool::Exposure if self.ev != 0.0 => self.word(&format!("{:+.1}", self.ev), x, y, size * 0.66, 650, c),
            Tool::Format => self.word("RAW", x, y, size * 0.52, 700, c),
            Tool::Size => {
                let f = self.film();
                self.word(f.name(), x, y - size * 0.24, size * 0.50, 700, c);
                self.word(&f.fps.to_string(), x, y + size * 0.30, size * 0.50, 700, c);
            }
            Tool::Styles => {
                for i in 0..9 {
                    let (a, b) = ((i % 3) as f32 - 1.0, (i / 3) as f32 - 1.0);
                    let d = size * if a == 0.0 && b == 0.0 { 0.24 } else { 0.16 };
                    self.cv.rrect(rect(x + a * size * 0.33 - d / 2.0, y + b * size * 0.33 - d / 2.0, d, d), d / 2.0, c);
                }
            }
            Tool::Grid => {
                let r = rect(x - size * 0.42, y - size * 0.42, size * 0.84, size * 0.84);
                self.cv.border(r, size * 0.16, c.a(0.0), size * 0.07, c);
                for i in [1.0, 2.0] {
                    let d = r.w * i / 3.0;
                    self.cv.fill(rect(r.x + d - 0.5, r.y, 1.0, r.h), c);
                    self.cv.fill(rect(r.x, r.y + d - 0.5, r.w, 1.0), c);
                }
            }
            Tool::Level => {
                let l = size * 0.17;
                self.cv.line((x - size * 0.48, y), (x - l, y), size * 0.085, c);
                self.cv.line((x + l, y), (x + size * 0.48, y), size * 0.085, c);
                self.cv.ring(x, y, l * 0.9, size * 0.075, 1.0, c);
            }
            _ => self.sign(tool_icon(t), x, y, size, c),
        }
    }
    fn slash(&mut self, x: f32, y: f32, size: f32, c: Color) {
        let d = size * 0.46;
        self.cv.save();
        self.cv.turn(x, y, self.spin.x);
        self.cv.line((x - d, y - d), (x + d, y + d), size * 0.09, c);
        self.cv.restore();
    }

    pub(crate) fn draw(&mut self, top: f32, bottom: f32) {
        self.hits.clear();
        let (w, h) = (self.cv.w, self.cv.h);
        let low = bottom.max(12.0);
        let pill_y = h - low - 38.0;
        let shutter_y = pill_y - 76.0;
        // -- where the picture goes
        let tall = (w / self.aspect()).min(h - top - 8.0);
        let photo_top = top + 46.0;
        let y = match self.aspect() {
            a if a > 0.9 => photo_top + (w / 0.75 - tall) / 2.0,
            a if a > 0.7 => photo_top,
            _ => top + 4.0,
        };
        if self.view_h.x == 0.0 {
            (self.view_y.x, self.view_h.x) = (y, tall);
        }
        (self.view_y.to, self.view_h.to) = (y, tall);
        self.view = rect(0.0, self.view_y.x, w, self.view_h.x);
        self.picture_layer();
        self.hits.push((self.view, Zone::View));
        self.aids();
        self.cv.backdrop();
        self.marks();
        let zoom_y = (self.view.bottom() - 34.0).min(shutter_y - 66.0);
        self.zoom_controls(zoom_y, w);
        self.top_bar(top + 22.0, w);
        self.bottom_bar(shutter_y, pill_y, w);
        self.panel_layer(shutter_y - 50.0, w);
        self.overlays(w, h);
        if self.sheet.x > 0.002 {
            self.sheet_layer(top, bottom);
        }
    }

    // ------------------------------------------------------------------ picture
    /// The rectangle a preview picture covers so that the middle shows the zoom. With `pair` a wider
    /// one lies beneath, and this one may be a little too small.
    fn cover(&self, s: &Shown, pair: bool) -> Rect {
        let v = self.view;
        let a = s.tex.w as f32 / s.tex.h as f32;
        let (bw, bh) = if v.w / v.h > a { (v.w, v.w / a) } else { (v.h * a, v.h) };
        // Until the camera has caught up, the graphics chip makes up the difference.
        let k = (self.seen() / s.zoom.max(0.01)).max(if pair { 0.5 } else { 1.0 });
        rect(v.cx() - bw * k / 2.0, v.cy() - bh * k / 2.0, bw * k, bh * k)
    }
    /// The same, put where the view has moved to since.
    fn moved(&self, s: &Shown, pair: bool) -> Rect {
        let (p, m) = (self.cover(s, pair), s.moved);
        let (one, k) = (p.h * s.zoom, m.size.exp());
        rect(p.cx() + m.x * one - p.w * k / 2.0, p.cy() + m.y * one - p.h * k / 2.0, p.w * k, p.h * k)
    }
    fn picture_layer(&mut self) {
        let v = self.view;
        let radius = if self.aspect() < 0.6 { 22.0 } else { 0.0 };
        self.cv.save();
        self.cv.clip(v, radius);
        let r = self.recipe();
        if let Some(s) = self.cur.take() {
            let under = self.under.take();
            let pair = under.is_some();
            self.picture = self.cover(&s, false);
            let p = self.moved(&s, pair);
            if let Some(t) = self.tuned.clone() {
                let mut q = r.params(p.w, p.h);
                if let Some(f) = self.subject().filter(|_| r.blur > 0.0) {
                    q.lens[1] = f;
                }
                // Colours cost more than plain pictures: the one beneath is only drawn where the
                // edges are bare.
                if let Some(u) = &under {
                    let (up, uq) = (self.moved(u, pair), PhotoParams { h: turned(u), ..q });
                    let t = self.gpu.dev.with_src(&t, u.tex.clone());
                    for bare in bare(v, p, s.moved.turn) {
                        self.cv.save();
                        self.cv.clip(bare, 0.0);
                        self.cv.photo(&t, up, 0.0, &uq);
                        self.cv.restore();
                    }
                }
                q.h = turned(&s);
                self.cv.photo(&self.gpu.dev.with_src(&t, s.tex.clone()), p, 0.0, &q);
            } else {
                // Behind the edges the picture moved away from, there is the one before.
                if let Some(u) = &under {
                    let up = self.moved(u, pair);
                    for bare in bare(v, p, s.moved.turn) {
                        self.cv.save();
                        self.cv.clip(bare, 0.0);
                        self.cv.picture(&u.tex, up, u.moved.turn);
                        self.cv.restore();
                    }
                }
                self.cv.picture(&s.tex, p, s.moved.turn);
                if radius > 0.0 {
                    self.cv.corners(v, radius, K);
                }
            }
            (self.cur, self.under) = (Some(s), under);
        }
        // The other lens's last picture melts into this one.
        if let Some(o) = self.old.take() {
            let p = self.cover(&o, false);
            self.cv.image(&o.tex, p, 0.0, [0.0, 0.0, 1.0, 1.0], W.a(self.fade.t()), 0.0);
            self.old = Some(o);
        }
        if self.veil.x > 0.004 {
            if let Some(t) = self.veil_tex.clone() {
                let p = if self.picture.w > 0.0 { self.picture } else { v };
                self.cv.image(&t, p, 0.0, [0.0, 0.0, 1.0, 1.0], W.a(self.veil.t()), 0.0);
                self.cv.fill(v, K.a(0.22 * self.veil.t()));
            } else {
                self.cv.fill(v, Color::hex(0x101012).a(self.veil.t()));
            }
        }
        if self.blink.x > 0.004 {
            self.cv.fill(v, K.a(self.blink.t() * 0.85));
        }
        self.cv.restore();
    }
    /// Lines that help to aim.
    fn aids(&mut self) {
        let v = self.view;
        if self.prefs.grid {
            for i in [1.0, 2.0] {
                self.cv.fill(rect(v.x + v.w * i / 3.0, v.y, 0.7, v.h), W.a(0.5));
                self.cv.fill(rect(v.x, v.y + v.h * i / 3.0, v.w, 0.7), W.a(0.5));
            }
        }
        if self.prefs.level && !self.mode.films() && self.mode != Mode::Pano && self.level.is_some_and(|l| (0.0..11.0).contains(&l.abs())) {
            let d = self.tilt.x;
            let is = d.abs() < 0.7;
            // Once it lies level for a while the line has done its job.
            let a = ((11.0 - d.abs()) / 3.0).clamp(0.0, 1.0) * (1.0 - ((self.now - self.level_at - 1.2) / 0.4).clamp(0.0, 1.0) as f32);
            let c = if is { YELLOW } else { W }.a(a * 0.95);
            let (cx, cy) = (v.cx(), v.cy());
            // The middle part stays with the ground, the outer ones with the phone.
            let on = self.turn as f32;
            self.cv.save();
            self.cv.turn(cx, cy, -on.to_radians());
            for s in [-1.0, 1.0] {
                self.cv.line((cx + s * 54.0, cy), (cx + s * 74.0, cy), 1.4, c);
            }
            self.cv.turn(cx, cy, -(on + if is { 0.0 } else { d }).to_radians());
            self.cv.line((cx - 48.0, cy), (cx + 48.0, cy), 1.4, c);
            self.cv.restore();
        }
    }
    /// Focus, codes, the portrait frame, the sweep.
    fn marks(&mut self) {
        let v = self.view;
        if let Some(f) = &self.focus {
            let (x, y, age, idle) = (f.x, f.y, (self.now - f.born) as f32, (self.now - f.used) as f32);
            let grow = lerp(1.45, 1.0, ease((age / 0.24).min(1.0)));
            let a = if self.lock { 1.0 } else if idle > 2.2 { lerp(1.0, 0.45, ((idle - 2.2) / 0.4).min(1.0)) } else { 1.0 };
            let s = 74.0 * grow;
            let r = rect(x - s / 2.0, y - s / 2.0, s, s);
            let c = YELLOW.a(a * (age / 0.1).min(1.0));
            self.cv.border(r, 1.0, c.a(0.0), 1.2, c);
            for (dx, dy) in [(0.0, -1.0), (0.0, 1.0), (-1.0, 0.0), (1.0, 0.0)] {
                let (px, py) = (x + dx * s / 2.0, y + dy * s / 2.0);
                self.cv.line((px, py), (px - dx * 5.0, py - dy * 5.0), 1.2, c);
            }
            // The sun sits on the side with more room.
            let sx = if x + 78.0 > v.w { r.x - 20.0 } else { r.right() + 20.0 };
            let sy = y - self.ev / 2.0 * 62.0;
            if self.ev != 0.0 || idle < 1.0 && age > 0.3 {
                self.cv.fill(rect(sx - 0.5, y - 70.0, 1.0, (sy - 12.0 - y + 70.0).max(0.0)), c);
                self.cv.fill(rect(sx - 0.5, sy + 12.0, 1.0, (y + 70.0 - sy - 12.0).max(0.0)), c);
            }
            self.cv.icon("sun_max", sx, sy, 21.0, c);
        }
        if self.lock {
            let t = tr("AE/AF LOCK", "KUNCI AE/AF");
            let r = rect(v.cx() - 58.0, v.y + if v.y < 60.0 { 60.0 } else { 14.0 }, 116.0, 25.0);
            self.cv.rrect(r, 6.0, YELLOW);
            self.cv.label(t, r.cx(), r.cy(), 13.0, 600, K, Align::Center);
            self.hits.push((r.inset(-8.0), Zone::Act(Act::Unlock)));
        }
        if self.mode == Mode::Portrait && self.veil.x < 0.5 {
            let ready = self.subject().is_some();
            let c = if ready { YELLOW } else { W }.a(0.9);
            let (bw, bh) = (v.w * 0.52, v.w * 0.62);
            let r = rect(v.cx() - bw / 2.0, v.cy() - bh / 2.0 - 10.0, bw, bh);
            for (x, y, sx, sy) in [(r.x, r.y, 1.0, 1.0), (r.right(), r.y, -1.0, 1.0), (r.x, r.bottom(), 1.0, -1.0), (r.right(), r.bottom(), -1.0, -1.0)] {
                self.cv.line((x, y), (x + 22.0 * sx, y), 1.6, c);
                self.cv.line((x, y), (x, y + 22.0 * sy), 1.6, c);
            }
            let t = if ready { tr("NATURAL LIGHT", "CAHAYA ALAMI") } else { tr("Finding depth…", "Mencari kedalaman…") };
            let tw = self.cv.measure(t, 12.5, 600) + 20.0;
            let y = self.view.bottom() - 74.0;
            self.cv.rrect(rect(v.cx() - tw / 2.0, y - 12.0, tw, 24.0), 5.0, if ready { YELLOW } else { K.a(0.4) });
            self.cv.label(t, v.cx(), y, 12.5, 600, if ready { K } else { W }, Align::Center);
        }
        if let Some(k) = self.code().filter(|_| self.mode == Mode::Photo && !self.recording && self.panel.to == 0.0) {
            let p = self.picture;
            let at = k.at.map(|q| (p.x + q[0] * p.w, p.y + q[1] * p.h));
            for i in 0..4 {
                let (a, b) = (at[i], at[(i + 1) % 4]);
                let m = |t: f32| (lerp(a.0, b.0, t), lerp(a.1, b.1, t));
                self.cv.line(a, m(0.22), 2.6, YELLOW);
                self.cv.line(m(0.78), b, 2.6, YELLOW);
            }
            let t = k.text.trim_start_matches("https://").trim_start_matches("http://").trim_start_matches("www.").trim_end_matches('/').to_owned();
            let tw = (self.cv.measure(&t, 15.0, 600) + 58.0).min(v.w - 60.0);
            let r = rect(v.cx() - tw / 2.0, v.bottom() - 116.0, tw, 38.0);
            self.cv.rrect(r, 19.0, YELLOW);
            self.cv.icon("qrcode", r.x + 21.0, r.cy(), 17.0, K);
            self.cv.label_max(&t, r.x + 38.0, r.cy(), 15.0, 600, K, Align::Left, tw - 54.0);
            self.hits.push((r, Zone::Act(Act::Code)));
        }
        if self.mode == Mode::Pano {
            self.sweep();
        }
    }
    fn sweep(&mut self) {
        let v = self.view;
        let r = rect(14.0, v.cy() - 52.0, v.w - 28.0, 104.0);
        let (mut at, mut way, mut speed, mut on) = (0.0, 1.0, 0.0, false);
        if let Some(p) = &self.pano {
            let p = p.lock().unwrap();
            (at, speed, on) = (p.progress(), p.speed, true);
            way = if p.way < 0 { -1.0 } else { 1.0 };
        }
        self.cv.rrect(r, 14.0, K.a(0.42));
        let tw = 78.0;
        let x = if way > 0.0 { r.x + (r.w - tw) * at } else { r.right() - tw - (r.w - tw) * at };
        let done = if way > 0.0 { rect(r.x, r.y, x - r.x + tw, r.h) } else { rect(x, r.y, r.right() - x, r.h) };
        self.cv.border(done, 14.0, W.a(0.10), 1.4, W.a(0.9));
        if let Some(s) = &self.cur {
            let t = s.tex.clone();
            self.cv.image(&t, rect(x + 3.0, r.y + 3.0, tw - 6.0, r.h - 6.0), 11.0, [0.0, 0.0, 1.0, 1.0], W, 0.0);
        }
        let ax = if way > 0.0 { x + tw + 20.0 } else { x - 20.0 };
        if at < 0.9 {
            self.cv.icon(if way > 0.0 { "arrow_right_arrow_left" } else { "chevron_left" }, ax, r.cy(), 0.1, W);
            let d = way * 11.0;
            self.cv.line((ax - d, r.cy()), (ax + d, r.cy()), 3.6, W);
            self.cv.line((ax + d, r.cy()), (ax + d * 0.2, r.cy() - 9.0), 3.6, W);
            self.cv.line((ax + d, r.cy()), (ax + d * 0.2, r.cy() + 9.0), 3.6, W);
        }
        let t = match (on, speed > 130.0) {
            (false, _) => tr("Press the shutter, then sweep slowly", "Tekan rana, lalu geser perlahan"),
            (true, true) => tr("Slow down", "Pelankan"),
            _ => tr("Keep going, level with the line", "Teruskan, tetap sejajar garis"),
        };
        self.cv.label(t, v.cx(), r.y - 22.0, 15.0, 600, W, Align::Center);
        self.cv.fill(rect(r.x, r.cy() - 0.4, r.w, 0.8), YELLOW.a(0.8));
    }

    // ------------------------------------------------------------------ zoom
    /// The stop a finger at `x` is on.
    pub(crate) fn stop_at(&self, x: f32) -> Option<f32> {
        let n = self.stops.len() as f32;
        let i = ((x - self.cv.w / 2.0) / 44.0 + n / 2.0).floor();
        self.stops.get(i.max(0.0) as usize).copied().filter(|_| i >= 0.0)
    }
    fn zoom_controls(&mut self, y: f32, w: f32) {
        if self.mode == Mode::Pano || self.lenses.is_empty() {
            return;
        }
        let open = self.wheel.x.clamp(0.0, 1.1);
        let z = self.zoom.now();
        let n = self.stops.len() as f32;
        // Which button speaks for the zoom: the last stop at or below it.
        let goal = if self.zoom.held { z } else { self.zoom.goal() };
        let mine = self.stops.iter().rposition(|s| goal >= s * 0.985).unwrap_or(0);
        if open < 0.98 {
            self.cv.save();
            self.cv.fade(1.0 - open * 1.6);
            for (i, s) in self.stops.clone().into_iter().enumerate() {
                let on = i == mine;
                let x = w / 2.0 + (i as f32 - (n - 1.0) / 2.0) * lerp(44.0, 60.0, open);
                let d = if on { 40.0 } else { 31.0 } * (1.0 - 0.25 * open);
                self.cv.glass(Glass { alpha: (1.0 - open * 1.6).max(0.0), ..glass(rect(x - d / 2.0, y - d / 2.0, d, d), d / 2.0, DARK) });
                let t = if on { format!("{}×", lens::text(z)) } else { lens::text(s) };
                self.word(&t, x, y, if on { 13.5 } else { 12.0 }, 650, if on { YELLOW } else { W });
            }
            self.cv.restore();
        }
        if open > 0.01 {
            self.dial(y, w, open.min(1.0), z);
        }
        let hw = if self.wheel.to > 0.0 { w } else { n * 44.0 + 14.0 };
        let r = if self.wheel.to > 0.0 { rect(0.0, y - 78.0, w, 112.0) } else { rect((w - hw) / 2.0, y - 26.0, hw, 50.0) };
        if self.panel.to == 0.0 {
            self.hits.push((r, Zone::Zoom));
        }
    }
    /// The wheel: a large disc of which only the rim looks out. Its marks move with the finger.
    fn dial(&mut self, y: f32, w: f32, open: f32, z: f32) {
        const R: f32 = 300.0;
        let (cx, cy) = (w / 2.0, y - 66.0 + R + (1.0 - open) * 70.0);
        let v = self.view;
        self.cv.save();
        let low = (y + 30.0).min(v.bottom());
        self.cv.clip(rect(0.0, v.y, w, low - v.y), 0.0);
        self.cv.fade(open);
        self.cv.rrect(rect(cx - R, cy - R, R * 2.0, R * 2.0), R, K.a(0.46));
        self.cv.ring(cx, cy, R, 0.7, 1.0, W.a(0.22));
        let (lo, hi) = self.stops_range();
        let at = |l: f32| (l - z.log2()) * OCTAVE / R;
        let spot = |a: f32, r: f32| (cx + a.sin() * r, cy - a.cos() * r);
        // Ten marks from one doubling to the next.
        let (a, b) = ((lo.log2() * 10.0).ceil() as i32, (hi.log2() * 10.0).floor() as i32);
        for i in a..=b {
            let l = i as f32 / 10.0;
            let t = at(l);
            if t.abs() > 0.72 {
                continue;
            }
            let edge = ((0.72 - t.abs()) / 0.16).clamp(0.0, 1.0);
            self.cv.line(spot(t, R - 7.0), spot(t, R - 14.0), 1.1, W.a(0.62 * edge));
        }
        for s in self.stops.clone() {
            let t = at(s.log2());
            if t.abs() > 0.72 {
                continue;
            }
            let edge = ((0.72 - t.abs()) / 0.16).clamp(0.0, 1.0);
            self.cv.line(spot(t, R - 6.0), spot(t, R - 17.0), 1.8, W.a(edge));
            // Under the pointer the big number takes over.
            let c = edge * ((t.abs() - 0.10) / 0.08).clamp(0.0, 1.0);
            let (x, yy) = spot(t, R - 34.0);
            self.cv.save();
            self.cv.turn(x, yy, t);
            self.cv.label(&lens::text(s), x, yy, 14.0, 650, W.a(c), Align::Center);
            let mm = self.lens_mm(s);
            self.cv.label(&format!("{mm:.0} MM"), x, yy + 15.0, 9.0, 600, W.a(c * 0.6), Align::Center);
            self.cv.restore();
        }
        let (px, py) = (cx, cy - R);
        self.cv.line((px, py + 4.0), (px, py + 19.0), 2.2, YELLOW);
        self.cv.label(&format!("{}×", lens::text(z)), px, py + 35.0, 17.0, 700, YELLOW, Align::Center);
        self.cv.label(&format!("{:.0} MM", self.lens_mm(z)), px, py + 52.0, 9.5, 650, YELLOW.a(0.8), Align::Center);
        self.cv.restore();
    }
    fn stops_range(&self) -> (f32, f32) {
        self.reach()
    }
    fn lens_mm(&self, z: f32) -> f32 {
        // All of them count from the same 1×.
        self.lens_now().map_or(26.0, |l| l.mm / l.base) * z
    }

    // ------------------------------------------------------------------ bars
    fn top_bar(&mut self, y: f32, w: f32) {
        let films = self.mode.films();
        if self.recording {
            let t = clock(self.length);
            let tw = self.cv.measure("00:00:00", 16.0, 600) + 26.0;
            let r = rect(w / 2.0 - tw / 2.0, y - 14.0, tw, 28.0);
            self.cv.glass(glass(r, 14.0, if self.paused { DARK } else { RED.a(0.86) }));
            self.cv.label(&t, w / 2.0, y, 16.0, 600, W, Align::Center);
            return;
        }
        let known = self.tools();
        let pins: Vec<Tool> = if films { &self.prefs.film_pins } else { &self.prefs.pins }.iter().copied().filter(|t| known.contains(t)).collect();
        // The first stays left, the others line up on the right.
        for (i, t) in pins.iter().copied().enumerate() {
            let x = if i == 0 { 32.0 } else { w - 32.0 - (pins.len() - 1 - i) as f32 * 46.0 };
            self.knob(x, y, 38.0, Act::Tool(t));
            let c = if self.lit(t) { YELLOW } else { W };
            self.draw_tool(t, x, y, if t == Tool::Size { 24.0 } else { 20.0 }, c);
        }
        let night = self.night();
        if night > 0 {
            let s = (night as f32 * self.rig.light().seconds).max(1.0).round();
            let x = if pins.is_empty() { 32.0 } else { 82.0 };
            let r = rect(x - 19.0, y - 15.0, 56.0, 30.0);
            self.cv.rrect(r, 15.0, YELLOW);
            self.cv.icon("moon", r.x + 17.0, y, 16.0, K);
            self.cv.label(&format!("{s:.0}s"), r.x + 38.0, y, 13.5, 650, K, Align::Center);
            self.hits.push((r, Zone::Act(Act::Tool(Tool::Night))));
        }
    }
    fn bottom_bar(&mut self, y: f32, pill_y: f32, w: f32) {
        let cx = w / 2.0;
        // -- shutter
        let roll = self.rolling.x.clamp(0.0, 1.1);
        let films = self.mode.films();
        let press = self.press.x;
        let out = 38.0;
        self.cv.ring(cx, y, out, 3.6, 1.0, W);
        if self.mode == Mode::TimeLapse {
            for i in 0..36 {
                let (s, c) = (i as f32 / 36.0 * TAU).sin_cos();
                self.cv.line((cx + s * 30.0, y + c * 30.0), (cx + s * 33.0, y + c * 33.0), 1.0, W.a(0.8));
            }
        }
        let r0 = if self.mode == Mode::TimeLapse { 27.0 } else { 32.0 };
        let side = lerp(r0 * 2.0, 30.0, roll) * (1.0 - 0.09 * press.clamp(-0.4, 1.0));
        let color = if films || self.pano.is_some() { RED } else { W };
        let (side, round) = if self.pano.is_some() { (28.0, 7.0) } else { (side, lerp(side / 2.0, 8.0, roll)) };
        self.cv.rrect(rect(cx - side / 2.0, y - side / 2.0, side, side), round, color);
        if let Some((from, long)) = self.busy {
            let t = ((self.now - from) as f32 / long).min(1.0);
            self.cv.ring(cx, y, out + 5.0, 3.0, t, YELLOW);
        }
        self.hits.push((rect(cx - 48.0, y - 48.0, 96.0, 96.0), Zone::Shutter));
        if self.burst > 0 && self.touch.is_some() {
            self.cv.label(&self.burst.to_string(), cx, y - 58.0, 26.0, 600, W, Align::Center);
        }
        // -- beside it
        let sx = 84.0f32.min(w * 0.21);
        if self.recording {
            // At 60 a second the camera has no time for full pictures in between.
            if !self.quick_film() {
                self.knob(cx - sx - 24.0, y, 46.0, Act::Still);
                self.cv.rrect(rect(cx - sx - 24.0 - 14.0, y - 14.0, 28.0, 28.0), 14.0, W);
            }
            // Pausing makes no sense for single pictures.
            if self.mode == Mode::Video {
                let x = cx + sx + 24.0;
                self.knob(x, y, 46.0, Act::Pause);
                self.sign(if self.paused { "videocam_fill" } else { "pause_fill" }, x, y, 20.0, if self.paused { RED } else { W });
            }
        } else {
            let x = cx + sx + 24.0;
            self.knob(x, y, 42.0, Act::Panel);
            let c = if self.panel.to > 0.0 { YELLOW } else { W };
            for i in 0..6 {
                let (a, b) = ((i % 3) as f32 - 1.0, (i / 3) as f32 - 0.5);
                self.cv.rrect(rect(x + a * 8.0 - 2.4, y + b * 8.0 - 2.4, 4.8, 4.8), 2.4, c);
            }
            if self.mode == Mode::Portrait {
                let x = cx - sx - 24.0;
                self.knob(x, y, 42.0, Act::Tool(Tool::Depth));
                self.word(&format!("ƒ{:.1}", stop(self.prefs.depth)), x, y, 12.5, 650, YELLOW);
            }
        }
        // -- picture, modes, other side
        let away = self.mode_open.t().max(if self.recording { roll.min(1.0) } else { 0.0 });
        if away < 0.99 {
            self.cv.save();
            self.cv.fade(1.0 - away);
            let gx = 42.0 - away * 30.0;
            let k = self.thumb_in.x;
            let d = 46.0;
            if let Some(t) = self.thumb.clone() {
                let a = t.w as f32 / t.h as f32;
                let uv = if a > 1.0 { [0.5 - 0.5 / a, 0.0, 0.5 + 0.5 / a, 1.0] } else { [0.0, 0.5 - 0.5 * a, 1.0, 0.5 + 0.5 * a] };
                let s = d * k;
                self.cv.image(&t, rect(gx - s / 2.0, pill_y - s / 2.0, s, s), s / 2.0, uv, W, self.spin.x);
                self.cv.ring(gx, pill_y, s / 2.0, 1.0, 1.0, W.a(0.35));
            } else {
                self.cv.rrect(rect(gx - d / 2.0, pill_y - d / 2.0, d, d), d / 2.0, W.a(0.14));
            }
            if self.saving > 0 {
                let a = (self.now * 1.2).fract() as f32 * TAU;
                self.cv.rrect(rect(gx + a.sin() * 26.0 - 2.0, pill_y - a.cos() * 26.0 - 2.0, 4.0, 4.0), 2.0, W);
            }
            let fx = w - 42.0 + away * 30.0;
            self.cv.glass(Glass { alpha: 1.0 - away, ..glass(rect(fx - 23.0, pill_y - 23.0, 46.0, 46.0).inset(-2.0 * self.held(Act::Flip)), 23.0, DARK) });
            self.sign("arrow_2_squarepath", fx, pill_y, 24.0, W);
            self.cv.restore();
            if away < 0.5 {
                self.hits.push((rect(gx - 28.0, pill_y - 28.0, 56.0, 56.0), Zone::Act(Act::Gallery)));
                self.hits.push((rect(fx - 28.0, pill_y - 28.0, 56.0, 56.0), Zone::Act(Act::Flip)));
            }
        }
        if !self.recording || roll < 0.9 {
            self.mode_pill(pill_y, w, 1.0 - roll.clamp(0.0, 1.0));
        }
    }
    /// Middle and width of every name in the pill, along one line.
    fn names(&mut self) -> Vec<(f32, f32)> {
        let mut x = 0.0;
        MODES.iter().map(|m| {
            let w = self.cv.measure(mode_name(*m), 13.5, 650) + 26.0;
            x += w;
            (x - w / 2.0, w)
        }).collect()
    }
    /// The part of that line the pill shows, and where its middle is.
    fn window(&mut self, w: f32) -> (Vec<(f32, f32)>, f32, f32) {
        let n = self.names();
        let last = n.len() - 1;
        let x = self.mode_x.x.clamp(0.0, last as f32);
        let (i, t) = (x as usize, x.fract());
        let mid = lerp(n[i].0, n[(i + 1).min(last)].0, t);
        // At rest: this mode and its neighbour on the way to Video or Photo.
        let pair = |i: usize| if i < 2 { (i, i + 1) } else if i == 2 { (2, 3) } else { (i - 1, i) };
        let span = |i: usize| { let (a, b) = pair(i); (n[a].0 - n[a].1 / 2.0, n[b].0 + n[b].1 / 2.0) };
        let (a, b) = (span(i), span((i + 1).min(last)));
        let (l, r) = (lerp(a.0, b.0, t), lerp(a.1, b.1, t));
        let open = self.mode_open.x.clamp(0.0, 1.05);
        let half = (w - 28.0) / 2.0;
        (n, lerp((l + r) / 2.0, mid, open), lerp((r - l) / 2.0 + 4.0, half, open))
    }
    pub(crate) fn mode_at(&mut self, x: f32) -> f32 {
        let w = self.cv.w;
        let (n, mid, _) = self.window(w);
        let at = x - w / 2.0 + mid;
        n.iter().enumerate().min_by(|a, b| (a.1.0 - at).abs().total_cmp(&(b.1.0 - at).abs())).map_or(3.0, |b| b.0 as f32)
    }
    fn mode_pill(&mut self, y: f32, w: f32, alpha: f32) {
        let (n, mid, half) = self.window(w);
        let r = rect(w / 2.0 - half, y - 23.0, half * 2.0, 46.0);
        self.cv.save();
        self.cv.fade(alpha);
        self.cv.glass(Glass { alpha, ..glass(r, 23.0, DARK) });
        self.cv.clip(r, 23.0);
        let last = n.len() - 1;
        let x = self.mode_x.x.clamp(0.0, last as f32);
        let (i, t) = (x as usize, x.fract());
        let j = (i + 1).min(last);
        let (c, cw) = (lerp(n[i].0, n[j].0, t), lerp(n[i].1, n[j].1, t));
        let at = |p: f32| w / 2.0 + p - mid;
        self.cv.rrect(rect(at(c) - cw / 2.0 + 1.0, y - 19.0, cw - 2.0, 38.0), 19.0, W.a(0.17));
        for (k, m) in MODES.iter().enumerate() {
            let near = (1.0 - (x - k as f32).abs()).clamp(0.0, 1.0);
            // Names fade towards the rounded ends.
            let p = at(n[k].0);
            let edge = ((half - (p - w / 2.0).abs()) / 34.0).clamp(0.0, 1.0);
            self.cv.label(mode_name(*m), p, y, 13.5, 650, W.mix(YELLOW, near).a(edge), Align::Center);
        }
        self.cv.restore();
        if !self.recording {
            self.hits.push((r.inset(-6.0), Zone::Modes));
        }
    }

    // ------------------------------------------------------------------ controls
    fn panel_layer(&mut self, low: f32, w: f32) {
        let t = self.panel.x;
        if t < 0.004 {
            return;
        }
        let tools = self.tools();
        let rows = tools.len().div_ceil(4) as f32;
        let inner = match self.tool {
            Some(Tool::Styles) => 268.0,
            Some(Tool::Size) => 58.0 + 48.0 * (self.films().len() as f32 / 2.0).ceil().max(1.0) + 10.0,
            Some(_) => 142.0,
            None => 54.0 + rows * 84.0,
        };
        let full = 54.0 + rows * 84.0;
        let tall = if self.tool.is_some() { lerp(full, inner, self.tool_in.t()) } else { full };
        let r = rect(10.0, low - tall * (0.55 + 0.45 * t), w - 20.0, tall * (0.55 + 0.45 * t));
        let a = (t * 1.6).clamp(0.0, 1.0);
        self.cv.save();
        self.cv.backdrop();
        self.cv.glass(Glass { alpha: a, blur: 4.4, bezel: 17.0, refract: 20.0, ..glass(r, 34.0, Color([0.09, 0.09, 0.10, 0.62])) });
        self.cv.fade(a);
        self.cv.clip(r, 34.0);
        // Touches on the glass itself do nothing.
        self.hits.push((r, Zone::Act(Act::Nothing)));
        let ty = r.y + 27.0;
        match self.tool {
            None => {
                let ed = self.editing;
                self.text_button(if ed { tr("Done", "Selesai") } else { tr("Edit", "Edit") }, r.x + 20.0, ty, Act::PanelEdit, Align::Left);
                if ed {
                    self.text_button(tr("Reset", "Atur Ulang"), r.right() - 20.0, ty, Act::PanelReset, Align::Right);
                    self.cv.label(tr("Choose what stays on screen", "Pilih yang tampil di layar"), r.cx(), ty, 12.5, 500, W.a(0.65), Align::Center);
                }
                let step = (r.w - 24.0) / 4.0;
                let pins = if self.mode.films() { self.prefs.film_pins.clone() } else { self.prefs.pins.clone() };
                for (i, t) in tools.into_iter().enumerate() {
                    let (x, y) = (r.x + 12.0 + step * ((i % 4) as f32 + 0.5), r.y + 78.0 + (i / 4) as f32 * 84.0);
                    let on = if ed { pins.contains(&t) } else { self.lit(t) };
                    let h = self.held(Act::Tool(t));
                    let d = 54.0 + h * 4.0;
                    self.cv.rrect(rect(x - d / 2.0, y - d / 2.0, d, d), d / 2.0, if on { W.a(0.94) } else { W.a(0.13 + 0.12 * h) });
                    self.draw_tool(t, x, y, 24.0, if on { K } else { W });
                    self.cv.label(tool_name(t), x, y + 39.0, 11.5, 550, W.a(0.85), Align::Center);
                    if ed {
                        let (bx, by) = (x + 20.0, y - 20.0);
                        self.cv.rrect(rect(bx - 9.0, by - 9.0, 18.0, 18.0), 9.0, if on { RED } else { Color::hex(0x34C759) });
                        self.cv.icon(if on { "minus" } else { "plus" }, bx, by, 11.0, W);
                    }
                    self.hits.push((rect(x - step / 2.0, y - 34.0, step, 82.0), Zone::Act(Act::Tool(t))));
                }
            }
            Some(t) => {
                self.cv.icon("chevron_left", r.x + 25.0, ty, 18.0, W);
                self.hits.push((rect(r.x, r.y, 64.0, 52.0), Zone::Act(Act::PanelBack)));
                self.cv.label(tool_name(t), r.cx(), ty, 16.0, 650, W, Align::Center);
                self.tool_page(t, r);
            }
        }
        self.cv.restore();
    }
    fn text_button(&mut self, t: &str, x: f32, y: f32, act: Act, al: Align) {
        let c = YELLOW.a(1.0 - 0.5 * self.held(act));
        let w = self.cv.label(t, x, y, 16.0, 550, c, al);
        let x = if al == Align::Right { x - w } else { x };
        self.hits.push((rect(x - 12.0, y - 22.0, w + 24.0, 44.0), Zone::Act(act)));
    }
    fn choices(&mut self, t: Tool, r: Rect, names: &[String], now: usize, columns: usize) {
        let n = names.len();
        let cols = columns.min(n.max(1));
        let step = (r.w - 32.0) / cols as f32;
        for (i, s) in names.iter().enumerate() {
            let c = rect(r.x + 16.0 + step * (i % cols) as f32 + 4.0, r.y + 58.0 + 48.0 * (i / cols) as f32, step - 8.0, 40.0);
            let on = i == now;
            self.cv.rrect(c, 20.0, if on { W.a(0.94) } else { W.a(0.13 + 0.1 * self.held(Act::Choice(t, i))) });
            self.cv.label(s, c.cx(), c.cy(), 15.0, 600, if on { K } else { W }, Align::Center);
            self.hits.push((c.inset(-4.0), Zone::Act(Act::Choice(t, i))));
        }
    }
    /// A ruler that moves under its pointer.
    fn ruler(&mut self, s: Slider, r: Rect, at: f32, step: f32, marks: (i32, i32), text: &str) {
        let y = r.y + 92.0;
        for i in marks.0..=marks.1 {
            let x = r.cx() + (i as f32 - at) * step;
            let a = (1.0 - ((x - r.cx()).abs() / (r.w * 0.46)).powi(2)).clamp(0.0, 1.0);
            let big = i % 5 == 0;
            self.cv.rrect(rect(x - 0.8, y - if big { 9.0 } else { 5.0 }, 1.6, if big { 18.0 } else { 10.0 }), 0.8, W.a(a * if big { 0.95 } else { 0.5 }));
        }
        self.cv.rrect(rect(r.cx() - 1.3, y - 16.0, 2.6, 32.0), 1.3, YELLOW);
        self.cv.label(text, r.cx(), y + 30.0, 14.5, 650, YELLOW, Align::Center);
        self.hits.push((rect(r.x, r.y + 56.0, r.w, r.h - 56.0), Zone::Slide(s)));
    }
    fn tool_page(&mut self, t: Tool, r: Rect) {
        let s = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        match t {
            Tool::Flash => {
                let now = [Flash::Auto, Flash::On, Flash::Off].iter().position(|f| *f == self.prefs.flash).unwrap_or(0);
                self.choices(t, r, &s(&[tr("Auto", "Otomatis"), tr("On", "Nyala"), tr("Off", "Mati")]), now, 3);
            }
            Tool::Timer => {
                let now = [0, 3, 5, 10].iter().position(|f| *f == self.prefs.timer).unwrap_or(0);
                self.choices(t, r, &s(&[tr("Off", "Mati"), "3s", "5s", "10s"]), now, 4);
            }
            Tool::Aspect => self.choices(t, r, &s(&["4:3", "16:9", "1:1"]), self.prefs.aspect as usize, 3),
            Tool::Size => {
                let (all, now) = (self.films(), self.film());
                let i = all.iter().position(|f| *f == now).unwrap_or(0);
                self.choices(t, r, &all.iter().map(|f| format!("{} · {} fps", f.name(), f.fps)).collect::<Vec<_>>(), i, 2);
            }
            Tool::Exposure => {
                let v = self.ev;
                self.ruler(Slider::Exposure, r, v * 6.0, 10.0, (-12, 12), &format!("{v:+.1}"));
            }
            Tool::Depth => {
                let v = self.prefs.depth;
                self.ruler(Slider::Depth, r, v * 26.0, 10.0, (1, 26), &format!("ƒ{:.1}", stop(v)));
            }
            Tool::Styles => self.styles(r),
            _ => {}
        }
    }
    fn styles(&mut self, r: Rect) {
        use lumina::edit::look::LOOKS;
        let step = 58.0;
        let y = r.y + 82.0;
        self.looks_span = ((LOOKS.len() + 1) as f32 * step + 24.0 - r.w).max(0.0);
        self.hits.push((rect(r.x, y - 32.0, r.w, 80.0), Zone::Slide(Slider::Looks)));
        let mut last = None;
        for i in 0..=LOOKS.len() {
            let x = r.x + 12.0 + step * (i as f32 + 0.5) - self.looks_x;
            if x < r.x - step || x > r.right() + step {
                continue;
            }
            let l = App::look_at(i);
            let on = l.map_or("", |l| l.id) == self.prefs.look;
            // A sky, a face and leaves, as this look would show them.
            let c = |c: [f32; 3]| { let c = l.map_or(c, |l| l.eval(c, 0.0, 0.0)); Color([c[0], c[1], c[2], 1.0]) };
            let (sky, skin, leaf) = (c([0.45, 0.66, 0.90]), c([0.88, 0.68, 0.56]), c([0.30, 0.42, 0.22]));
            let b = rect(x - 22.0, y - 22.0, 44.0, 44.0);
            self.cv.gradient(b, 22.0, sky, leaf, false);
            self.cv.rrect(rect(x - 10.0, y - 10.0, 20.0, 20.0), 10.0, skin);
            if on {
                self.cv.ring(x, y, 26.0, 2.0, 1.0, YELLOW);
            }
            let group = l.map(|l| l.group);
            if group != last && i > 0 && group.is_some() {
                self.cv.fill(rect(x - step / 2.0, y - 16.0, 1.0, 32.0), W.a(0.25));
            }
            last = group;
            self.cv.label_max(l.map_or(tr("Standard", "Standar"), |l| tr(l.name.0, l.name.1)), x, y + 34.0, 10.0, if on { 650 } else { 500 }, if on { YELLOW } else { W.a(0.8) }, Align::Center, step - 4.0);
            let hit = rect(x - step / 2.0, y - 26.0, step, 70.0).intersect(&r);
            self.hits.push((hit, Zone::Act(Act::Look(i))));
        }
        let _ = Group::Style;
        // Tone up and down, colour left and right.
        let p = rect(r.cx() - 62.0, r.y + 134.0, 124.0, 118.0);
        for i in 0..121 {
            let (a, b) = ((i % 11) as f32 / 5.0 - 1.0, (i / 11) as f32 / 5.0 - 1.0);
            let far = ((a - self.prefs.color).powi(2) + (b + self.prefs.tone).powi(2)).sqrt();
            let d = lerp(4.4, 2.2, (far * 1.8).min(1.0));
            let c = Color([0.62 + 0.3 * a.max(0.0) - 0.1 * b, 0.62 - 0.08 * a.abs() - 0.1 * b, 0.62 - 0.32 * a - 0.1 * b, 1.0]);
            self.cv.rrect(rect(p.cx() + a * p.w * 0.46 - d / 2.0, p.cy() + b * p.h * 0.46 - d / 2.0, d, d), d / 2.0, c);
        }
        let (kx, ky) = (p.cx() + self.prefs.color * p.w * 0.46, p.cy() - self.prefs.tone * p.h * 0.46);
        self.cv.shadow(rect(kx - 10.0, ky - 10.0, 20.0, 20.0), 10.0, 5.0, K.a(0.5));
        self.cv.border(rect(kx - 10.0, ky - 10.0, 20.0, 20.0), 10.0, W, 2.0, YELLOW);
        self.hits.push((p.inset(-8.0), Zone::Slide(Slider::Tone)));
        for (x, n, v) in [((r.x + p.x) / 2.0, tr("TONE", "NADA"), self.prefs.tone), ((r.right() + p.right()) / 2.0, tr("COLOR", "WARNA"), self.prefs.color)] {
            self.cv.label(&format!("{:+.0}", v * 100.0), x, p.cy() - 9.0, 20.0, 600, W, Align::Center);
            self.cv.label(n, x, p.cy() + 13.0, 11.0, 600, W.a(0.6), Align::Center);
        }
    }

    // ------------------------------------------------------------------ over everything
    fn overlays(&mut self, w: f32, h: f32) {
        let v = self.view;
        if let Some(end) = self.countdown {
            let left = end - self.now;
            let n = left.ceil().max(1.0);
            let t = (n - left) as f32;
            self.cv.save();
            self.cv.zoom(v.cx(), v.cy(), 1.0 - 0.18 * t);
            self.cv.fade(1.0 - (t - 0.6).max(0.0) * 1.8);
            self.cv.label(&format!("{n}"), v.cx() + 2.0, v.cy() + 3.0, 170.0, 300, K.a(0.25), Align::Center);
            self.cv.label(&format!("{n}"), v.cx(), v.cy(), 170.0, 300, W, Align::Center);
            self.cv.restore();
        }
        if self.busy.is_some() {
            self.cv.label(tr("Hold still", "Tahan diam"), v.cx(), v.y + 80.0, 17.0, 600, W, Align::Center);
        }
        if self.lenses.is_empty() {
            self.cv.icon("camera", v.cx(), v.cy() - 30.0, 46.0, W.a(0.6));
            self.cv.paragraph(tr("Lumina Camera needs permission to use the camera. Allow it in Settings.", "Kamera Lumina memerlukan izin memakai kamera. Izinkan di Pengaturan."), rect(40.0, v.cy() + 14.0, w - 80.0, 90.0), 15.0, 500, W.a(0.8), Align::Center, 4);
        }
        if let Some((t, at)) = self.toast.clone() {
            let a = (((self.now - at) / 0.15).min((3.2 - (self.now - at)) / 0.3)).clamp(0.0, 1.0) as f32;
            let tw = (self.cv.measure(&t, 14.0, 600) + 30.0).min(w - 40.0);
            let r = rect(w / 2.0 - tw / 2.0, v.y.max(60.0) + 44.0, tw, 32.0);
            self.cv.save();
            self.cv.fade(a);
            self.cv.rrect(r, 10.0, YELLOW);
            self.cv.label_max(&t, r.cx(), r.cy(), 14.0, 600, K, Align::Center, tw - 20.0);
            self.cv.restore();
        }
        let _ = (h, FRAC_PI_2);
    }

    // ------------------------------------------------------------------ settings
    /// Heading or row: name, what it is set to, and whether that is a switch.
    fn rows(&self) -> Vec<(String, Option<String>, Option<bool>)> {
        let p = &self.prefs;
        let head = |t: &str| (t.to_owned(), None, None);
        let val = |t: &str, v: String| (t.to_owned(), Some(v), None);
        let sw = |t: &str, on: bool| (t.to_owned(), None, Some(on));
        let l = self.lens_now();
        let mp = l.and_then(|l| l.photos.get(p.photo.min(l.photos.len().saturating_sub(1)))).map_or("–".into(), |s| format!("{:.0} MP", s.0 as f32 * s.1 as f32 / 1e6));
        let film = |f: Film| format!("{} · {} fps", f.name(), f.fps);
        let near = |all: Option<&Vec<Film>>, f: Film| all.is_some_and(|a| a.contains(&f));
        let f = if near(l.map(|l| &l.films), p.film) { p.film } else { l.and_then(|l| l.films.first().copied()).unwrap_or(p.film) };
        let slow = match l.map(|l| &l.fast) {
            Some(v) if !v.is_empty() => film(if v.contains(&p.slow) { p.slow } else { v[0] }),
            _ => {
                let fps = l.and_then(|l| l.films.iter().map(|f| f.fps).max()).unwrap_or(30);
                format!("{fps} fps")
            }
        };
        vec![
            head(tr("CAPTURE", "PENGAMBILAN")),
            val(tr("Photo Resolution", "Resolusi Foto"), mp),
            val(tr("Record Video", "Rekam Video"), film(f)),
            val(tr("Record Slo-mo", "Rekam Slo-mo"), slow),
            sw(tr("Video Stabilization", "Stabilisasi Video"), p.steady),
            sw(tr("Night Mode by Itself", "Mode Malam Otomatis"), p.night),
            head(tr("COMPOSITION", "KOMPOSISI")),
            sw(tr("Grid", "Kisi"), p.grid),
            sw(tr("Level", "Penanda Datar"), p.level),
            sw(tr("Mirror Front Camera", "Cerminkan Kamera Depan"), p.mirror),
            head(tr("OTHER", "LAINNYA")),
            sw(tr("Scan QR Codes", "Pindai Kode QR"), p.codes),
            sw(tr("Camera Sounds", "Suara Kamera"), p.sound),
            sw(tr("Keep Last Mode", "Pertahankan Mode Terakhir"), p.keep),
        ]
    }
    pub(crate) fn row(&mut self, i: usize) {
        let l = self.lens_now().cloned();
        let next = |all: &[Film], now: Film| all.get((all.iter().position(|f| *f == now).unwrap_or(0) + 1) % all.len().max(1)).copied().unwrap_or(now);
        let p = &mut self.prefs;
        match i {
            1 => p.photo = (p.photo + 1) % l.map_or(1, |l| l.photos.len().max(1)),
            2 => p.film = next(&l.map(|l| l.films).unwrap_or_default(), p.film),
            3 => p.slow = next(&l.map(|l| l.fast).unwrap_or_default(), p.slow),
            4 => p.steady = !p.steady,
            5 => p.night = !p.night,
            7 => p.grid = !p.grid,
            8 => p.level = !p.level,
            9 => p.mirror = !p.mirror,
            11 => p.codes = !p.codes,
            12 => p.sound = !p.sound,
            13 => p.keep = !p.keep,
            _ => {}
        }
    }
    fn sheet_layer(&mut self, top: f32, bottom: f32) {
        let (w, h) = (self.cv.w, self.cv.h);
        let t = self.sheet.t();
        self.cv.fill(self.cv.screen(), K.a(0.5 * t));
        let s = rect(0.0, lerp(h, top + 10.0, t), w, h);
        self.hits.clear();
        self.hits.push((rect(0.0, 0.0, w, h), Zone::Act(Act::Settings(false))));
        self.hits.push((s, Zone::Slide(Slider::Sheet)));
        self.cv.rrect(s, 34.0, Color::hex(0x1C1C1E));
        self.cv.save();
        self.cv.clip(rect(0.0, s.y + 58.0, w, h), 0.0);
        let mut y = s.y + 66.0 - self.sheet_y;
        let rows = self.rows();
        let mut i = 0;
        while i < rows.len() {
            if rows[i].1.is_none() && rows[i].2.is_none() {
                self.cv.label(&rows[i].0, 34.0, y + 16.0, 12.5, 500, W.a(0.5), Align::Left);
                y += 34.0;
                i += 1;
                continue;
            }
            let n = rows[i..].iter().take_while(|r| r.1.is_some() || r.2.is_some()).count();
            let card = rect(16.0, y, w - 32.0, 52.0 * n as f32);
            self.cv.rrect(card, 26.0, Color::hex(0x2C2C2E));
            for k in 0..n {
                let (name, val, on) = &rows[i + k];
                let cy = card.y + 52.0 * (k as f32 + 0.5);
                let act = Act::Row(i + k);
                if k > 0 {
                    self.cv.fill(rect(card.x + 18.0, card.y + 52.0 * k as f32, card.w - 36.0, 0.6), W.a(0.13));
                }
                self.cv.label_max(name, card.x + 18.0, cy, 16.5, 450, W, Align::Left, card.w * 0.62);
                if let Some(v) = val {
                    self.cv.label_max(v, card.right() - 38.0, cy, 15.5, 450, W.a(0.55), Align::Right, card.w * 0.5);
                    self.cv.icon("chevron_right", card.right() - 22.0, cy, 13.0, W.a(0.35));
                }
                if let Some(on) = on {
                    let r = rect(card.right() - 76.0, cy - 14.0, 60.0, 28.0);
                    self.cv.rrect(r, 14.0, if *on { Color::hex(0x30D158) } else { W.a(0.2) });
                    self.cv.rrect(rect(r.x + if *on { 21.0 } else { 2.0 }, r.y + 2.0, 37.0, 24.0), 12.0, W);
                }
                let hit = rect(card.x, card.y + 52.0 * k as f32, card.w, 52.0);
                if hit.y > s.y + 40.0 {
                    self.hits.push((hit, Zone::Act(act)));
                }
            }
            y = card.bottom() + 12.0;
            i += n;
        }
        self.cv.restore();
        self.sheet_span = (y + self.sheet_y + bottom + 20.0 - h).max(0.0);
        self.cv.rrect(rect(w / 2.0 - 18.0, s.y + 7.0, 36.0, 5.0), 2.5, W.a(0.3));
        self.cv.label(tr("Camera Settings", "Pengaturan Kamera"), w / 2.0, s.y + 36.0, 17.0, 650, W, Align::Center);
        let (x, cy) = (w - 38.0, s.y + 36.0);
        self.cv.rrect(rect(x - 16.0, cy - 16.0, 32.0, 32.0), 16.0, W.a(0.14));
        self.cv.icon("xmark", x, cy, 14.0, W.a(0.8));
        self.hits.push((rect(x - 24.0, cy - 24.0, 48.0, 48.0), Zone::Act(Act::Settings(false))));
    }
}
