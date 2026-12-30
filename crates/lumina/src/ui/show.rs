//! Slideshows and memories: full-screen pictures that drift and dissolve.
use super::*;

pub const STYLES: [(&str, &str); 4] = [("Drift", "Melayang"), ("Dissolve", "Larut"), ("Slide", "Geser"), ("Depth", "Kedalaman")];
const PACE: [f32; 3] = [2.4, 3.8, 6.0];
const CROSS: f32 = 1.0;

pub struct Show {
    m: Moment,
    i: usize,
    at: f32, // seconds into the current picture
    pub open: Spring,
    chrome: Spring,
    pub paused: bool,
    pub style: u8,
    pub pace: u8,
    title: f32,
}

impl App {
    pub fn show_act(&mut self, s: ShowAct) {
        match s {
            ShowAct::Start(m) => {
                let mut m = *m;
                m.ids.retain(|i| self.lib.get(*i).is_some());
                if m.ids.is_empty() {
                    return;
                }
                let mut open = Spring::new(0.0, 0.5, 1.0);
                open.to = 1.0;
                self.ui.plat.keep_awake(true);
                self.show = Some(Show { m, i: 0, at: 0.0, open, chrome: Spring::new(0.0, 0.3, 1.0), paused: false, style: 0, pace: 1, title: 0.0 });
            }
            other => {
                let Some(v) = &mut self.show else { return };
                match other {
                    ShowAct::Tap => v.chrome.to = 1.0 - v.chrome.to,
                    ShowAct::Pause => {
                        v.paused = !v.paused;
                        self.ui.plat.keep_awake(!v.paused);
                    }
                    ShowAct::Style(k) => v.style = k,
                    ShowAct::Pace(k) => v.pace = k,
                    _ => v.open.to = 0.0,
                }
            }
        }
    }
}

impl Show {
    fn slide(&self, a: &mut App, k: usize, t: f32, alpha: f32, enter: f32) {
        let s = a.ui.cv.screen();
        let id = self.m.ids[k % self.m.ids.len()];
        let Some(m) = a.lib.get(id).cloned() else { return };
        let asp = m.aspect();
        let sa = s.w / s.h;
        let keep = (sa / asp).min(asp / sa);
        a.ui.cv.save();
        a.ui.cv.fade(alpha);
        match self.style {
            2 => a.ui.cv.translate(s.w * enter, 0.0),
            3 => a.ui.cv.zoom(s.cx(), s.cy(), 1.0 + enter * 0.25),
            _ => {}
        }
        // Slow camera move; direction alternates so it never feels mechanical.
        let d = if k % 2 == 0 { 1.0 } else { -1.0 };
        let z = match self.style {
            1 | 2 => 1.0,
            _ => 1.0 + 0.10 * if d > 0.0 { t } else { 1.0 - t },
        };
        let tex = a.ui.picture(&m, false);
        let mut put = |r: Rect, uv: [f32; 4]| match &tex {
            Some(x) => a.ui.cv.image(x, r, 0.0, uv, Color::WHITE, 0.0),
            None => {
                a.ui.thumb_uv(&m, r, 0.0, uv, Color::WHITE);
            }
        };
        if keep > 0.5 {
            let uv = uv_crop(asp, &s);
            let (cx, cy) = ((uv[0] + uv[2]) / 2.0, (uv[1] + uv[3]) / 2.0);
            let (w, h) = ((uv[2] - uv[0]) / z, (uv[3] - uv[1]) / z);
            let px = d * (t - 0.5) * (1.0 - w).max(0.0).min(0.06);
            let cx = (cx + px).clamp(w / 2.0, 1.0 - w / 2.0);
            let cy = cy.clamp(h / 2.0, 1.0 - h / 2.0);
            put(s, [cx - w / 2.0, cy - h / 2.0, cx + w / 2.0, cy + h / 2.0]);
        } else {
            // Would lose too much when cropped: shown whole, over a soft copy of itself.
            let uv = uv_crop(asp, &s);
            put(s, uv);
            a.ui.cv.backdrop();
            let mut g = Glass::new(s.inset(-40.0), 0.0, Color::BLACK.a(0.34));
            (g.blur, g.refract, g.shadow) = (5.0, 0.0, 0.0);
            a.ui.cv.glass(g);
            let f = s.fit(asp);
            let r = rect(f.cx() - f.w * z / 2.0, f.cy() - f.h * z / 2.0, f.w * z, f.h * z);
            match &tex {
                Some(x) => a.ui.cv.image(x, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE, 0.0),
                None => { a.ui.thumb_uv(&m, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE); }
            }
        }
        a.ui.cv.restore();
    }
    pub fn draw(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        a.ui.run(&mut self.open);
        a.ui.run(&mut self.chrome);
        let o = self.open.t();
        let len = PACE[self.pace as usize];
        if !self.paused {
            self.at += a.ui.dt;
            self.title += a.ui.dt;
            a.ui.busy = true;
        }
        let n = self.m.ids.len();
        // The next picture must be ready before its turn.
        for k in 1..=2 {
            if let Some(m) = a.lib.get(self.m.ids[(self.i + k) % n]).cloned() {
                a.ui.load_picture(&m, false);
            }
        }
        if self.at >= len {
            self.at -= len;
            self.i = (self.i + 1) % n;
        }
        a.ui.cv.save();
        a.ui.cv.fade(o);
        a.ui.cv.fill(s, Color::BLACK);
        let whole = len + CROSS;
        self.slide(a, self.i, (self.at + CROSS) / whole, 1.0, 0.0);
        let left = len - self.at;
        if left < CROSS && n > 1 {
            let x = ease(1.0 - left / CROSS);
            self.slide(a, self.i + 1, (CROSS - left) / whole, if self.style == 2 { 1.0 } else { x }, 1.0 - x);
        }
        // Opening title.
        let ta = (1.0 - (self.title - 3.0).max(0.0) / 0.8).clamp(0.0, 1.0) * ((self.title - 0.3) / 0.7).clamp(0.0, 1.0);
        let c = self.chrome.t();
        a.ui.cv.gradient(rect(0.0, s.h - 320.0, s.w, 320.0), 0.0, Color::BLACK.a(0.0), Color::BLACK.a(0.55 * ta.max(c)), false);
        if ta > 0.0 {
            let y = s.h - a.ui.inset.bottom - 150.0;
            a.ui.cv.label_max(&self.m.title, s.cx(), y, 34.0, 800, Color::WHITE.a(ta), Align::Center, s.w - 40.0);
            a.ui.cv.label_max(&self.m.sub, s.cx(), y + 32.0, 16.0, 600, Color::WHITE.a(0.85 * ta), Align::Center, s.w - 40.0);
        }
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
            a.ui.round_icon(s.w - 38.0, top, 44.0, "ellipsis", 21.0, w, Act::Menu(M::Show));
            let y = s.h - a.ui.inset.bottom.max(12.0) - 40.0;
            a.ui.round_icon(s.cx(), y, 60.0, if self.paused { "play_fill" } else { "pause_fill" }, 26.0, w, Act::Show(ShowAct::Pause));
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
