//! Non-destructive editing: a `Recipe` describes every change; the original is never touched.
pub mod auto;
pub mod fill;
pub mod look;

use crate::gfx::{IDENTITY, Image, PhotoParams};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(usize)]
pub enum Adj {
    Exposure, Brilliance, Highlights, Shadows, Contrast, Brightness, BlackPoint, Saturation, Vibrance,
    Warmth, Tint, Sharpness, Definition, Noise, Vignette, Grain, Bloom, Halation,
}
impl Adj {
    pub const COUNT: usize = 18;
    pub const ALL: [Adj; Self::COUNT] = [
        Adj::Exposure, Adj::Brilliance, Adj::Highlights, Adj::Shadows, Adj::Contrast, Adj::Brightness, Adj::BlackPoint, Adj::Saturation, Adj::Vibrance,
        Adj::Warmth, Adj::Tint, Adj::Sharpness, Adj::Definition, Adj::Noise, Adj::Vignette, Adj::Grain, Adj::Bloom, Adj::Halation,
    ];
    /// Icon, English, Indonesian.
    pub fn info(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Adj::Exposure => ("plus_slash_minus", "Exposure", "Pajanan"),
            Adj::Brilliance => ("sun_haze", "Brilliance", "Kecemerlangan"),
            Adj::Highlights => ("circle_righthalf_fill", "Highlights", "Sorotan"),
            Adj::Shadows => ("circle_lefthalf_fill", "Shadows", "Bayangan"),
            Adj::Contrast => ("circle_lefthalf_fill", "Contrast", "Kontras"),
            Adj::Brightness => ("sun_max", "Brightness", "Kecerahan"),
            Adj::BlackPoint => ("circle_fill", "Black Point", "Titik Hitam"),
            Adj::Saturation => ("circle_grid_hex", "Saturation", "Saturasi"),
            Adj::Vibrance => ("rays", "Vibrance", "Kehidupan"),
            Adj::Warmth => ("thermometer", "Warmth", "Kehangatan"),
            Adj::Tint => ("drop", "Tint", "Rona"),
            Adj::Sharpness => ("triangle", "Sharpness", "Ketajaman"),
            Adj::Definition => ("square_stack_3d_up", "Definition", "Definisi"),
            Adj::Noise => ("circle_grid_hex", "Noise Reduction", "Reduksi Derau"),
            Adj::Vignette => ("viewfinder", "Vignette", "Vinyet"),
            Adj::Grain => ("film", "Grain", "Butiran"),
            Adj::Bloom => ("sparkles", "Glow", "Pendar"),
            Adj::Halation => ("flame", "Halation", "Halasi"),
        }
    }
    /// Sliders that only make sense from zero upwards.
    pub fn one_sided(self) -> bool {
        matches!(self, Adj::Sharpness | Adj::Definition | Adj::Noise | Adj::Grain | Adj::Bloom | Adj::Halation)
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
pub struct Crop {
    /// Centre and size, as fractions of the turned image.
    pub cx: f32,
    pub cy: f32,
    pub w: f32,
    pub h: f32,
    pub turns: u8, // quarter turns counter-clockwise
    pub flip: bool,
    pub angle: f32, // degrees
    pub vert: f32,
    pub horz: f32,
}
impl Default for Crop {
    fn default() -> Self {
        Crop { cx: 0.5, cy: 0.5, w: 1.0, h: 1.0, turns: 0, flip: false, angle: 0.0, vert: 0.0, horz: 0.0 }
    }
}

type M3 = [[f32; 3]; 3];
pub fn mul(a: M3, b: M3) -> M3 {
    std::array::from_fn(|r| std::array::from_fn(|c| (0..3).map(|k| a[r][k] * b[k][c]).sum()))
}
pub fn apply(m: &M3, x: f32, y: f32) -> (f32, f32) {
    let r = |i: usize| m[i][0] * x + m[i][1] * y + m[i][2];
    let z = r(2);
    (r(0) / z, r(1) / z)
}

impl Crop {
    /// Quarter turn to the left, keeping the same part of the picture.
    pub fn turn_left(&mut self) {
        (self.cx, self.cy) = (self.cy, 1.0 - self.cx);
        (self.w, self.h) = (self.h, self.w);
        self.turns = (self.turns + 1) % 4;
    }
    /// Mirrors what is on screen left to right.
    pub fn mirror(&mut self) {
        self.cx = 1.0 - self.cx;
        self.angle = -self.angle;
        self.horz = -self.horz;
        self.flip = !self.flip;
        self.turns = (4 - self.turns % 4) % 4;
    }
    /// The largest frame of a given shape (width / height in pixels) around the current centre.
    pub fn shape(&mut self, aspect: f32, w: f32, h: f32) {
        let (tw, th) = self.turned(w, h);
        let k = aspect * th / tw; // width / height in fractions
        (self.w, self.h) = if k >= 1.0 { (1.0, 1.0 / k) } else { (k, 1.0) };
        self.constrain(w, h);
    }
    /// Size of the image after quarter turns.
    pub fn turned(&self, w: f32, h: f32) -> (f32, f32) {
        if self.turns % 2 == 1 { (h, w) } else { (w, h) }
    }
    /// Homography from crop uv (0..1) to source uv, for a source of `w` x `h` pixels.
    pub fn matrix(&self, w: f32, h: f32) -> M3 {
        let (tw, th) = self.turned(w, h);
        let size = [[self.w * tw, 0.0, -0.5 * self.w * tw], [0.0, self.h * th, -0.5 * self.h * th], [0.0, 0.0, 1.0]];
        let k = 0.55 / tw.max(th);
        let persp = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [self.horz * k, self.vert * k, 1.0]];
        let (s, c) = (-self.angle).to_radians().sin_cos();
        let rot = [[c, -s, self.cx * tw], [s, c, self.cy * th], [0.0, 0.0, 1.0]];
        let norm = [[1.0 / tw, 0.0, 0.0], [0.0, 1.0 / th, 0.0], [0.0, 0.0, 1.0]];
        let mut m = mul(norm, mul(rot, mul(persp, size)));
        // Undo the turns: display uv -> source uv.
        for _ in 0..self.turns % 4 {
            m = mul([[0.0, -1.0, 1.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]], m);
        }
        if self.flip {
            m = mul([[-1.0, 0.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], m);
        }
        m
    }
    pub fn inside(&self, w: f32, h: f32) -> bool {
        let m = self.matrix(w, h);
        [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)].iter().all(|&(u, v)| {
            let z = m[2][0] * u + m[2][1] * v + m[2][2];
            let (x, y) = apply(&m, u, v);
            z > 0.05 && (-1e-3..=1.001).contains(&x) && (-1e-3..=1.001).contains(&y)
        })
    }
    /// Shrinks (and if needed recentres) the frame until no empty corner shows.
    pub fn constrain(&mut self, w: f32, h: f32) {
        self.cx = self.cx.clamp(0.02, 0.98);
        self.cy = self.cy.clamp(0.02, 0.98);
        if self.inside(w, h) {
            return;
        }
        let want = *self;
        let mut best = Crop { w: 0.0, ..want };
        // Trade a small shift towards the centre against the size that fits there.
        for i in 0..=10 {
            let t = i as f32 / 10.0;
            let mut c = want;
            c.cx += (0.5 - c.cx) * t;
            c.cy += (0.5 - c.cy) * t;
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..14 {
                let m = (lo + hi) * 0.5;
                let q = Crop { w: want.w * m, h: want.h * m, ..c };
                if q.inside(w, h) { lo = m } else { hi = m }
            }
            c.w = want.w * lo;
            c.h = want.h * lo;
            if c.w > best.w * 1.01 {
                best = c;
            }
        }
        if best.w > 0.0 {
            *self = best;
        }
    }
    /// The same frame on a video that shows the middle of the photo in another shape: the
    /// moving part of a Live Photo.
    pub fn onto(&self, photo: (f32, f32), film: (f32, f32)) -> Crop {
        let k = (film.0 / film.1) / (photo.0 / photo.1);
        if self.is_identity() || (k - 1.0).abs() < 0.01 {
            return *self;
        }
        let mut c = *self;
        // How much of the photo's width and height the video covers.
        let (mut x, mut y) = if k > 1.0 { (1.0, 1.0 / k) } else { (k, 1.0) };
        if self.turns % 2 == 1 {
            (x, y) = (y, x);
        }
        // What the video lacks is given up on both axes, so the shape stays.
        let s = (x / c.w).min(y / c.h).min(1.0);
        (c.w, c.h) = ((c.w * s / x).min(1.0), (c.h * s / y).min(1.0));
        c.cx = (0.5 + (c.cx - 0.5) / x).clamp(c.w / 2.0, 1.0 - c.w / 2.0);
        c.cy = (0.5 + (c.cy - 0.5) / y).clamp(c.h / 2.0, 1.0 - c.h / 2.0);
        c.constrain(film.0, film.1);
        c
    }
    pub fn is_identity(&self) -> bool {
        *self == Crop::default()
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub struct Stroke {
    pub tool: u8, // 0 pen, 1 highlighter, 2 pencil, 3 heal
    pub color: [f32; 4],
    pub width: f32, // fraction of the source width
    pub pts: Vec<[f32; 2]>, // source uv
}

/// Changes to the pixels themselves, replayed in order on the original.
#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
pub enum PixelOp {
    Heal(Stroke),
    Extend([f32; 4]),
    /// The camera moves: right, down, towards the scene.
    Reframe([f32; 3]),
}

#[derive(Clone, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Recipe {
    pub adj: [f32; Adj::COUNT],
    pub auto: f32,
    pub look: String,
    pub look_amount: f32,
    pub tone: f32,
    pub color: f32,
    pub crop: Crop,
    pub ops: Vec<PixelOp>,
    pub marks: Vec<Stroke>,
    /// Lens blur, 0..1, and what is in focus: 0 far .. 1 close, below 0 the subject.
    pub blur: f32,
    pub focus: f32,
    /// Videos only.
    pub clip: Clip,
}
/// What part of a video plays, and how.
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize, Debug)]
#[serde(default)]
pub struct Clip {
    /// Milliseconds; an end of 0 means all of it.
    pub start: u32,
    pub end: u32,
    pub speed: f32,
    pub volume: f32,
}
impl Default for Clip {
    fn default() -> Self {
        Clip { start: 0, end: 0, speed: 1.0, volume: 1.0 }
    }
}
impl Clip {
    pub fn range(&self, len: u32) -> (u32, u32) {
        let end = if self.end == 0 { len } else { self.end.min(len) };
        (self.start.min(end.saturating_sub(1)), end)
    }
}
impl Default for Recipe {
    fn default() -> Self {
        Recipe { adj: [0.0; Adj::COUNT], auto: 0.0, look: String::new(), look_amount: 1.0, tone: 0.0, color: 0.0, crop: Crop::default(), ops: vec![], marks: vec![], blur: 0.0, focus: -1.0, clip: Clip::default() }
    }
}

impl Recipe {
    /// Neither sliders nor a look are in use.
    pub fn plain_colors(&self) -> bool {
        self.adj == [0.0; Adj::COUNT] && self.look.is_empty() && self.tone == 0.0 && self.color == 0.0
    }
    pub fn is_empty(&self) -> bool {
        self.clip == Clip::default() && self.plain_colors() && self.blur == 0.0 && self.crop.is_identity() && self.ops.is_empty() && self.marks.is_empty()
    }
    pub fn look(&self) -> look::Look {
        *look::find(&self.look).unwrap_or(&look::NEUTRAL)
    }
    /// Shader input. `w`, `h` is the size of the source after pixel operations.
    pub fn params(&self, w: f32, h: f32) -> PhotoParams {
        let g = |a: Adj| self.adj[a as usize];
        let l = self.look();
        let k = self.look_amount;
        let on = !self.look.is_empty() || self.tone != 0.0 || self.color != 0.0;
        PhotoParams {
            h: if self.crop.is_identity() { IDENTITY } else { self.crop.matrix(w, h) },
            exposure: g(Adj::Exposure),
            brilliance: g(Adj::Brilliance),
            highlights: g(Adj::Highlights),
            shadows: g(Adj::Shadows),
            contrast: g(Adj::Contrast),
            brightness: g(Adj::Brightness),
            black_point: g(Adj::BlackPoint),
            saturation: g(Adj::Saturation),
            vibrance: g(Adj::Vibrance),
            warmth: g(Adj::Warmth),
            tint: g(Adj::Tint),
            sharpness: g(Adj::Sharpness),
            definition: g(Adj::Definition),
            noise: g(Adj::Noise),
            vignette: g(Adj::Vignette) + l.vignette * k,
            look: if on { k } else { 0.0 },
            grain: (g(Adj::Grain) + l.grain * k).min(1.2),
            halation: g(Adj::Halation) + l.halation * k,
            bloom: g(Adj::Bloom) + l.bloom * k,
            cam: [0.0; 4],
            lens: [self.blur * 0.034, self.focus],
            ..Default::default()
        }
    }
    /// Pixel size of the finished picture.
    pub fn output(&self, w: u32, h: u32) -> (u32, u32) {
        let (tw, th) = self.crop.turned(w as f32, h as f32);
        (((tw * self.crop.w).round() as u32).max(1), ((th * self.crop.h).round() as u32).max(1))
    }
}

/// Everything a stroke takes away.
pub fn heal_mask(s: &Stroke, w: u32, h: u32) -> Vec<u8> {
    let mut m = stroke_mask(s, w, h);
    circled(s, &mut m, w, h);
    m
}
pub fn run_op(mut img: Image, op: &PixelOp) -> Image {
    match op {
        PixelOp::Heal(s) => {
            let m = heal_mask(s, img.w, img.h);
            fill::fill(&mut img, &m);
            img
        }
        PixelOp::Extend(by) => fill::extend(&img, *by),
        PixelOp::Reframe(cam) => match crate::ml::depth::reframe(&img, *cam) {
            Ok(i) => i,
            Err(e) => {
                log::error!("reframe: {e:#}");
                img
            }
        },
    }
}

/// Whether a stroke was drawn around something instead of over it.
pub fn closed(s: &Stroke, w: f32, h: f32) -> bool {
    let p = |i: usize| (s.pts[i][0] * w, s.pts[i][1] * h);
    if s.pts.len() < 8 {
        return false;
    }
    let len: f32 = (1..s.pts.len()).map(|i| (p(i).0 - p(i - 1).0).hypot(p(i).1 - p(i - 1).1)).sum();
    let (a, b) = (p(0), p(s.pts.len() - 1));
    let area: f32 = (0..s.pts.len()).map(|i| { let (q, r) = (p(i), p((i + 1) % s.pts.len())); q.0 * r.1 - r.0 * q.1 }).sum::<f32>().abs() / 2.0;
    let brush = s.width * w;
    // The ends meet, and there is more inside than the brush alone would cover.
    (a.0 - b.0).hypot(a.1 - b.1) < (len * 0.18).max(brush) && area > len * len * 0.03 && area > brush * brush * 2.0
}
/// Fills the inside of a closed stroke.
fn circled(s: &Stroke, m: &mut [u8], w: u32, h: u32) {
    if !closed(s, w as f32, h as f32) {
        return;
    }
    let p: Vec<(f32, f32)> = s.pts.iter().map(|p| (p[0] * w as f32, p[1] * h as f32)).collect();
    for y in 0..h {
        let c = y as f32 + 0.5;
        let mut x: Vec<f32> = (0..p.len()).filter_map(|i| {
            let (a, b) = (p[i], p[(i + 1) % p.len()]);
            ((a.1 <= c) != (b.1 <= c)).then(|| a.0 + (c - a.1) / (b.1 - a.1) * (b.0 - a.0))
        }).collect();
        x.sort_by(f32::total_cmp);
        for s in x.chunks_exact(2) {
            let (a, b) = (s[0].clamp(0.0, w as f32) as u32, s[1].clamp(0.0, w as f32) as u32);
            m[(y * w + a) as usize..(y * w + b) as usize].fill(255);
        }
    }
}

/// Coverage of a brush stroke, 0..=255, with a soft rim.
pub fn stroke_mask(s: &Stroke, w: u32, h: u32) -> Vec<u8> {
    let mut m = vec![0u8; (w * h) as usize];
    let r = (s.width * w as f32 * 0.5).max(1.5);
    let soft = (r * 0.15).max(1.0);
    let pts: Vec<(f32, f32)> = s.pts.iter().map(|p| (p[0] * w as f32, p[1] * h as f32)).collect();
    for i in 0..pts.len() {
        let (a, b) = (pts[i], *pts.get(i + 1).unwrap_or(&pts[i]));
        let e = r + soft;
        let lim = |v: f32, n: u32| v.clamp(0.0, n as f32) as u32;
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = (dx * dx + dy * dy).max(1e-6);
        for y in lim(a.1.min(b.1) - e, h)..lim(a.1.max(b.1) + e + 1.0, h) {
            for x in lim(a.0.min(b.0) - e, w)..lim(a.0.max(b.0) + e + 1.0, w) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let t = (((px - a.0) * dx + (py - a.1) * dy) / l2).clamp(0.0, 1.0);
                let d = (px - a.0 - dx * t).hypot(py - a.1 - dy * t);
                let c = ((r + soft - d) / soft).clamp(0.0, 1.0) * 255.0;
                let o = &mut m[(y * w + x) as usize];
                *o = (*o).max(c as u8);
            }
        }
    }
    m
}

/// Paints markup strokes onto a finished image. `to_out` maps source uv to output uv.
pub fn draw_marks(img: &mut Image, marks: &[Stroke], crop_w: f32, to_out: impl Fn(f32, f32) -> (f32, f32)) {
    for s in marks {
        let mut t = s.clone();
        for p in &mut t.pts {
            let q = to_out(p[0], p[1]);
            *p = [q.0, q.1];
        }
        t.width = s.width / crop_w.max(0.01);
        let m = stroke_mask(&t, img.w, img.h);
        for (p, a) in img.px.chunks_exact_mut(4).zip(m) {
            let a = a as f32 / 255.0 * s.color[3];
            for c in 0..3 {
                let v = p[c] as f32;
                p[c] = (v + (s.color[c] * 255.0 - v) * a + 0.5) as u8;
            }
        }
    }
}

pub fn invert(m: &M3) -> M3 {
    let c = |a: usize, b: usize, d: usize, e: usize| m[a][b] * m[d][e] - m[a][e] * m[d][b];
    let adj = [
        [c(1, 1, 2, 2), -c(0, 1, 2, 2), c(0, 1, 1, 2)],
        [-c(1, 0, 2, 2), c(0, 0, 2, 2), -c(0, 0, 1, 2)],
        [c(1, 0, 2, 1), -c(0, 0, 2, 1), c(0, 0, 1, 1)],
    ];
    let det = m[0][0] * adj[0][0] + m[0][1] * adj[1][0] + m[0][2] * adj[2][0];
    let k = if det.abs() < 1e-12 { 0.0 } else { 1.0 / det };
    adj.map(|r| r.map(|v| v * k))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn near(a: (f32, f32), b: (f32, f32)) -> bool {
        (a.0 - b.0).abs() < 1e-3 && (a.1 - b.1).abs() < 1e-3
    }
    #[test]
    fn identity_crop_maps_corners() {
        let m = Crop::default().matrix(400.0, 300.0);
        for p in [(0.0, 0.0), (1.0, 0.0), (0.3, 0.7), (1.0, 1.0)] {
            assert!(near(apply(&m, p.0, p.1), p));
        }
    }
    #[test]
    fn quarter_turn_goes_counter_clockwise() {
        // After one turn left, the top-left of the screen shows the source's top-right.
        let m = Crop { turns: 1, ..Default::default() }.matrix(400.0, 300.0);
        assert!(near(apply(&m, 0.0, 0.0), (1.0, 0.0)));
        assert!(near(apply(&m, 1.0, 0.0), (1.0, 1.0)));
        let four = Crop { turns: 4, ..Default::default() }.matrix(400.0, 300.0);
        assert!(near(apply(&four, 0.2, 0.9), (0.2, 0.9)));
    }
    #[test]
    fn straighten_never_shows_empty_corners() {
        for angle in [-45.0, -12.0, 3.0, 30.0] {
            for (vert, horz) in [(0.0, 0.0), (0.7, -0.4), (-1.0, 1.0)] {
                for turns in 0..4 {
                    let mut c = Crop { angle, vert, horz, turns, cx: 0.7, ..Default::default() };
                    c.constrain(4000.0, 3000.0);
                    assert!(c.inside(4000.0, 3000.0), "{c:?}");
                    assert!(c.w > 0.15, "{c:?}");
                }
            }
        }
    }
    #[test]
    fn mirror_and_turn_keep_the_subject() {
        let c = Crop { cx: 0.6, cy: 0.4, w: 0.4, h: 0.3, angle: 9.0, turns: 1, vert: 0.2, horz: 0.3, ..Default::default() };
        let (w, h) = (800.0, 600.0);
        let mut m = c;
        m.mirror();
        for (u, v) in [(0.1, 0.2), (0.8, 0.6)] {
            assert!(near(apply(&c.matrix(w, h), u, v), apply(&m.matrix(w, h), 1.0 - u, v)));
        }
        let c = Crop { vert: 0.0, horz: 0.0, ..c };
        let mut t = c;
        t.turn_left();
        // Turning left moves the right edge to the top.
        assert!(near(apply(&c.matrix(w, h), 1.0, 0.25), apply(&t.matrix(w, h), 0.25, 0.0)));
    }
    #[test]
    fn the_video_of_a_live_photo_shows_the_same_part() {
        let photo = (4000.0, 3000.0);
        let film = (1920.0, 1080.0);
        // Same shape: the same frame.
        let c = Crop { cx: 0.6, cy: 0.4, w: 0.4, h: 0.4, ..Default::default() };
        assert_eq!(c.onto(photo, (1440.0, 1080.0)), c);
        // 16:9 shows the full width and three quarters of the height.
        let v = c.onto(photo, film);
        assert!((v.w - 0.4).abs() < 1e-3 && (v.h - 0.4 / 0.75).abs() < 1e-3, "{v:?}");
        assert!((v.cx - 0.6).abs() < 1e-3 && (v.cy - (0.5 - 0.1 / 0.75)).abs() < 1e-3, "{v:?}");
        // What the video lacks is given up, but the shape stays.
        let tall = Crop { w: 0.5, h: 1.0, ..Default::default() }.onto(photo, film);
        assert!(tall.h <= 1.0 && tall.w <= 1.0);
        let shape = (tall.w * 1920.0) / (tall.h * 1080.0);
        assert!((shape - 2000.0 / 3000.0).abs() < 0.01, "{shape}");
        // Turned a quarter, in both directions of the mismatch.
        for (a, b) in [(photo, film), ((3000.0, 4000.0), film), (film, photo)] {
            let t = Crop { turns: 1, w: 0.9, h: 0.9, ..Default::default() }.onto(a, b);
            let shape = |c: &Crop, s: (f32, f32)| (s.1 * c.w) / (s.0 * c.h);
            let was = shape(&Crop { turns: 1, w: 0.9, h: 0.9, ..Default::default() }, a);
            assert!((shape(&t, b) / was - 1.0).abs() < 0.02 && t.w <= 1.0 && t.h <= 1.0, "{t:?}");
        }
    }
    #[test]
    fn shape_has_the_asked_aspect() {
        for turns in 0..2 {
            let mut c = Crop { turns, cx: 0.3, ..Default::default() };
            c.shape(9.0 / 16.0, 4000.0, 3000.0);
            let (tw, th) = c.turned(4000.0, 3000.0);
            assert!((c.w * tw / (c.h * th) - 9.0 / 16.0).abs() < 1e-3);
            assert!(c.inside(4000.0, 3000.0));
        }
    }
    #[test]
    fn inverse_round_trips() {
        let m = Crop { angle: 13.0, vert: 0.3, horz: -0.2, w: 0.5, h: 0.6, turns: 3, flip: true, ..Default::default() }.matrix(800.0, 600.0);
        let i = invert(&m);
        let p = apply(&m, 0.25, 0.8);
        assert!(near(apply(&i, p.0, p.1), (0.25, 0.8)));
    }
    #[test]
    fn a_ring_covers_its_inside_and_a_line_does_not() {
        let ring = |to: f32| Stroke { tool: 3, color: [1.0; 4], width: 0.02, pts: (0..=30).map(|i| { let a = i as f32 / 30.0 * to; [0.5 + 0.2 * a.cos(), 0.5 + 0.2 * a.sin()] }).collect() };
        let (w, h) = (200u32, 200u32);
        for (s, inside) in [(ring(6.1), 255), (ring(3.0), 0)] {
            let mut m = stroke_mask(&s, w, h);
            circled(&s, &mut m, w, h);
            assert_eq!(m[(100 * w + 100) as usize], inside);
            assert_eq!(m[(10 * w + 10) as usize], 0);
        }
    }
    #[test]
    fn older_recipes_still_open() {
        let mut v = serde_json::to_value(Recipe::default()).unwrap();
        for k in ["blur", "focus", "clip"] {
            v.as_object_mut().unwrap().remove(k);
        }
        assert_eq!(serde_json::from_value::<Recipe>(v).unwrap(), Recipe::default());
    }
    #[test]
    fn recipe_survives_json() {
        let mut r = Recipe { look: "sierra".into(), ..Default::default() };
        r.ops.push(PixelOp::Extend([0.1, 0.0, 0.1, 0.0]));
        assert!(!r.is_empty() && Recipe::default().is_empty());
        let s = serde_json::to_string(&r).unwrap();
        assert_eq!(serde_json::from_str::<Recipe>(&s).unwrap(), r);
    }
}
