//! The parts of the editor only videos have: playing, trimming, speed, volume and stills.
use super::editor::Editor;
use super::*;
use crate::edit::Clip;
use crate::platform::Video;

pub const THUMBS: usize = 9;
const SPEEDS: [f32; 6] = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0];
/// The shortest video, in milliseconds.
const LEAST: u32 = 300;

pub struct Film {
    v: Option<Box<dyn Video>>,
    pub play: bool,
    /// Already told the player.
    speed: f32,
    volume: f32,
    /// Where the finger wants the video to be, until the player gets there.
    seek: Option<u32>,
    sought: f64,
    fresh: f64,
    pub thumbs: Vec<Option<Arc<Tex>>>,
    grip: i8, // -1 start, 1 end, 0 playhead
    /// 0 nothing, 1 speed, 2 volume.
    pub pick: usize,
}
impl Film {
    pub fn new() -> Self {
        Film { v: None, play: true, speed: 1.0, volume: 1.0, seek: None, sought: 0.0, fresh: -1.0, thumbs: vec![None; THUMBS], grip: 0, pick: 0 }
    }
}

fn clock(ms: u32) -> String {
    format!("{}:{:02}.{}", ms / 60_000, ms / 1000 % 60, ms / 100 % 10)
}

impl Editor {
    fn clip(&self) -> (u32, u32, u32) {
        let len = self.src.dur.max(1);
        let (a, b) = self.recipe.clip.range(len);
        (a, b, len)
    }
    /// Feeds the newest picture of the playing video into the preview.
    pub fn roll(&mut self, a: &mut App) {
        let (start, end, _) = self.clip();
        let Clip { speed, volume, .. } = self.recipe.clip;
        let ready = self.ready.is_some() && self.open.to == 1.0;
        let Some(f) = &mut self.film else { return };
        if !ready {
            // Closing: the sound stops with it.
            if self.open.to == 0.0 {
                f.v = None;
            }
            return;
        }
        if f.v.is_none() {
            let Some(mut v) = a.ui.plat.video(&self.src) else { return };
            v.seek(start);
            v.play(f.play);
            f.v = Some(v);
        }
        let v = f.v.as_mut().unwrap();
        if f.speed != speed {
            f.speed = speed;
            v.speed(speed);
        }
        if f.volume != volume {
            f.volume = volume;
            v.volume(volume);
        }
        let now = a.ui.time;
        if let Some(t) = f.seek {
            // Players take a moment per jump; more often would only queue up.
            if now - f.sought > 0.06 {
                v.seek(t);
                f.sought = now;
                f.seek = None;
            }
            a.ui.busy = true;
        }
        if let Some(p) = v.frame() {
            let img = Image { w: p.w, h: p.h, px: p.px };
            let fresh = now - f.fresh > 0.7;
            if fresh {
                f.fresh = now;
            }
            a.ui.gpu.dev.film_tex(&mut self.tex, &img, None, fresh);
        }
        let at = v.position();
        if f.play && now - f.sought > 0.25 && (at + 40 >= end || at + 300 < start) {
            v.seek(start);
            f.sought = now;
        }
        if f.play {
            a.ui.busy = true;
        }
    }
    pub fn strip(&mut self, id: u64, i: usize, t: Option<Arc<Tex>>) {
        if let Some(f) = self.film.as_mut().filter(|_| self.m.id == id) {
            f.thumbs[i] = t;
        }
    }
    pub fn pause_film(&mut self) {
        if let Some(f) = &mut self.film {
            f.play = false;
            f.v.iter_mut().for_each(|v| v.play(false));
        }
    }
    fn play_film(&mut self, a: &App) {
        let (start, end, _) = self.clip();
        let Some(f) = &mut self.film else { return };
        f.play = !f.play;
        if let Some(v) = &mut f.v {
            if f.play && (v.position() + 60 >= end || v.position() < start) {
                v.seek(start);
                f.sought = a.ui.time;
            }
            v.play(f.play);
        }
        a.ui.plat.keep_awake(f.play);
    }
    pub fn act_film(&mut self, a: &mut App, e: Ed) {
        a.ui.haptic(Haptic::Tick);
        match e {
            Ed::Play => self.play_film(a),
            Ed::Film(i) => {
                if let Some(f) = &mut self.film {
                    f.pick = if f.pick == i { 0 } else { i };
                }
            }
            Ed::Speed(v) => {
                self.mark();
                self.recipe.clip.speed = v;
            }
            Ed::Frame => {
                let at = self.film.as_ref().and_then(|f| f.v.as_ref()).map_or(0, |v| v.position());
                self.pause_film();
                a.save_frame(self.src.clone(), at, Some(self.recipe.clone()));
            }
            _ => {}
        }
    }
    fn band(&self, a: &App) -> Rect {
        rect(74.0, self.panel_top(a) - 4.0, a.ui.cv.w - 74.0 - 28.0, 50.0)
    }
    pub fn drag_trim(&mut self, a: &mut App, d: Dr) {
        let b = self.band(a);
        let (start, end, len) = self.clip();
        let x = |ms: u32| b.x + b.w * ms as f32 / len as f32;
        if d.ph == Ph::Begin {
            let p = d.x - d.tx;
            let (l, r) = (p - x(start) + 7.0, p - x(end) - 7.0);
            let grip = if l.abs() < 24.0 && l.abs() <= r.abs() { -1 } else if r.abs() < 24.0 { 1 } else { 0 };
            if grip != 0 {
                self.mark();
            }
            self.pause_film();
            if let Some(f) = &mut self.film {
                f.grip = grip;
            }
        }
        let Some(f) = &mut self.film else { return };
        if d.ph == Ph::End {
            if f.grip != 0 && self.undo.last() == Some(&self.recipe) {
                self.undo.pop();
            }
            return;
        }
        let at = ((d.x - b.x) / b.w * len as f32).clamp(0.0, len as f32) as u32;
        let c = &mut self.recipe.clip;
        let least = LEAST.min(len);
        let to = match f.grip {
            -1 => {
                c.start = at.min(end - least.min(end));
                c.start
            }
            1 => {
                c.end = at.max(start + least).min(len);
                let e = c.end;
                if c.end == len {
                    c.end = 0;
                }
                e.saturating_sub(30)
            }
            _ => at.clamp(start, end.saturating_sub(30)),
        };
        f.seek = Some(to);
    }
    pub fn draw_film(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let b = self.band(a);
        let (start, end, len) = self.clip();
        let Some(f) = &self.film else { return };
        let (play, pick) = (f.play, f.pick);
        let at = f.seek.unwrap_or_else(|| f.v.as_ref().map_or(start, |v| v.position())).clamp(start, end);
        let w = Color::WHITE;
        // Play, next to the film.
        let pb = rect(16.0, b.y, 42.0, b.h);
        a.ui.cv.rrect(pb, 10.0, w.a(0.13));
        a.ui.cv.icon(if play { "pause_fill" } else { "play_fill" }, pb.cx(), pb.cy(), 20.0, w);
        a.ui.tap(pb.inset(-6.0), Act::Ed(Ed::Play));
        // The film itself, dark outside the part that stays.
        a.ui.cv.rrect(b, 6.0, w.a(0.08));
        a.ui.cv.save();
        a.ui.cv.clip(b, 6.0);
        let tw = b.w / THUMBS as f32;
        for (i, t) in f.thumbs.iter().enumerate() {
            if let Some(t) = t {
                let r = rect(b.x + tw * i as f32, b.y, tw + 0.5, b.h);
                a.ui.cv.image(t, r, 0.0, uv_crop(t.w as f32 / t.h as f32, &r), w, 0.0);
            }
        }
        a.ui.cv.restore();
        let x = |ms: u32| b.x + b.w * ms as f32 / len as f32;
        let (x0, x1) = (x(start), x(end));
        a.ui.cv.fill(rect(b.x, b.y, x0 - b.x, b.h), Color::BLACK.a(0.62));
        a.ui.cv.fill(rect(x1, b.y, b.right() - x1, b.h), Color::BLACK.a(0.62));
        let trimmed = start > 0 || end < len;
        let c = if trimmed { YELLOW } else { Color::hex(0x5A5A5E) };
        let frame = rect(x0 - 14.0, b.y - 3.0, x1 - x0 + 28.0, b.h + 6.0);
        a.ui.cv.fill(rect(x0 - 2.0, frame.y, x1 - x0 + 4.0, 3.0), c);
        a.ui.cv.fill(rect(x0 - 2.0, frame.bottom() - 3.0, x1 - x0 + 4.0, 3.0), c);
        for (hx, icon) in [(frame.x, "chevron_left"), (x1, "chevron_right")] {
            a.ui.cv.rrect(rect(hx, frame.y, 14.0, frame.h), 5.0, c);
            a.ui.cv.icon(icon, hx + 7.0, frame.cy(), 12.0, if trimmed { Color::BLACK } else { w });
        }
        let px = x(at).clamp(x0 + 1.5, x1 - 1.5);
        a.ui.cv.shadow(rect(px - 1.5, b.y - 5.0, 3.0, b.h + 10.0), 1.5, 3.0, Color::BLACK.a(0.5));
        a.ui.cv.rrect(rect(px - 1.5, b.y - 5.0, 3.0, b.h + 10.0), 1.5, w);
        a.ui.hit(rect(b.x - 16.0, b.y - 10.0, b.w + 34.0, b.h + 18.0), What::Drag(D_TRIM, Axis::Any));

        let clip = self.recipe.clip;
        let my = y + 77.0;
        match pick {
            1 => {
                let cw = (s.w - 32.0) / SPEEDS.len() as f32;
                for (i, v) in SPEEDS.into_iter().enumerate() {
                    let r = rect(16.0 + cw * i as f32 + 3.0, my - 16.0, cw - 6.0, 32.0);
                    let on = clip.speed == v;
                    a.ui.cv.rrect(r, 16.0, if on { YELLOW } else { w.a(0.10) });
                    a.ui.cv.label(&format!("{v}×"), r.cx(), r.cy(), 14.0, 600, if on { Color::BLACK } else { w }, Align::Center);
                    a.ui.tap(r.inset(-3.0), Act::Ed(Ed::Speed(v)));
                }
            }
            2 => self.draw_dial(a, my),
            _ => {
                let kept = ((end - start) as f32 / clip.speed) as u32;
                a.ui.cv.label(&clock(at - start), 20.0, my, 13.0, 600, w.a(0.75), Align::Left);
                a.ui.cv.label(&clock(kept), s.w - 20.0, my, 13.0, 600, w.a(0.75), Align::Right);
                a.ui.cv.label(tr("Drag the ends to trim", "Geser ujungnya untuk memotong"), s.cx(), my, 13.0, 500, w.a(0.45), Align::Center);
            }
        }
        let vol = (clip.volume * 100.0).round();
        let chips = [
            ("speedometer", format!("{} {}×", tr("Speed", "Laju"), clip.speed), Ed::Film(1), pick == 1 || clip.speed != 1.0),
            (if vol == 0.0 { "speaker_slash_fill" } else { "speaker_2_fill" }, format!("{} {vol:.0}", tr("Volume", "Suara")), Ed::Film(2), pick == 2 || vol != 100.0),
            ("camera_viewfinder", tr("Save Frame", "Simpan Frame").to_owned(), Ed::Frame, false),
        ];
        let cw = (s.w - 32.0) / 3.0;
        for (i, (icon, text, ed, on)) in chips.into_iter().enumerate() {
            let r = rect(16.0 + cw * i as f32 + 3.0, y + 106.0, cw - 6.0, 40.0);
            let act = Act::Ed(ed);
            let r = r.inset(-a.ui.held(&act) * 1.5);
            a.ui.cv.rrect(r, 20.0, w.a(0.11));
            let c = if on { YELLOW } else { w };
            a.ui.cv.icon(icon, r.x + 19.0, r.cy(), 17.0, c);
            a.ui.cv.label_max(&text, r.x + 33.0, r.cy(), 13.0, 600, c, Align::Left, r.w - 40.0);
            a.ui.tap(r.inset(-3.0), act);
        }
    }
}
