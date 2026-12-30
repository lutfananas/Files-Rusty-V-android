//! The photo editor: Adjust, Styles, Crop, Clean Up and Markup over a live GPU preview.
use super::*;
use crate::ml::depth::Near;
use crate::edit::{self, Adj, Crop, PixelOp, Stroke, auto, look};
use crate::photo::Photo;
use crate::platform::Media;
use super::film::{Film, THUMBS};
use std::rc::Rc;

pub struct Loaded {
    base: Photo,
    work: Photo,
    tex: Arc<PhotoTex>,
    small: Arc<PhotoTex>,
    auto: [f32; Adj::COUNT],
}
const PREVIEW: u32 = 2048;
const TABS: [(&str, &str, &str); 5] = [("dial", "Adjust", "Sesuaikan"), ("camera_filters", "Styles", "Gaya"), ("crop_rotate", "Crop", "Pangkas"), ("wand_stars_inverse", "Tools", "Alat"), ("pencil_outline", "Markup", "Coret")];
const T_CLEAN: usize = 0;
const T_EXTEND: usize = 1;
const T_REFRAME: usize = 2;
const T_PORTRAIT: usize = 3;
const T_ENHANCE: usize = 4;
const TOOLS: [(&str, &str, &str); 5] = [("bandage", "Clean Up", "Bersihkan"), ("viewfinder", "Extend", "Perluas"), ("cube", "Reframe", "Bingkai Ulang"), ("f_cursive_circle", "Portrait", "Potret"), ("wand_stars", "Enhance", "Tingkatkan")];
/// How far the camera may move before too much would have to be made up.
const CAM_MAX: f32 = 0.13;
const PANEL: f32 = 158.0;
const PITCH: f32 = 64.0;
const TILE: f32 = 74.0;
const TICK: f32 = 8.0; // points between ruler ticks
const TICKS: f32 = 40.0; // ticks per 1.0
const INKS: [u32; 7] = [0x000000, 0xFFFFFF, 0xFF453A, 0xFFD60A, 0x32D74B, 0x0A84FF, 0xBF5AF2];
/// Every slider, the way they line up in the Adjust tab; Auto comes first.
const N_ADJ: usize = Adj::COUNT + 1;

pub struct Editor {
    pub(super) m: Media,
    /// What the edits apply to: `m`, or its original when that was edited before.
    pub(super) src: Media,
    pub(super) film: Option<Film>,
    pub open: Spring,
    from: Rect,
    pub(super) ready: Option<Rc<Loaded>>,
    failed: bool,
    pub(super) recipe: Recipe,
    start: Recipe,
    pub(super) undo: Vec<Recipe>,
    redo: Vec<Recipe>,
    pub(super) tex: Option<Arc<PhotoTex>>,
    lut_key: (String, f32, f32),
    work: Option<Rc<Photo>>,
    works: Vec<(Vec<PixelOp>, Rc<Photo>)>,
    looks: Vec<Arc<PhotoTex>>,
    tab: usize,
    tab_x: Spring,
    adj_x: Spring,
    look_x: Spring,
    detent: i32,
    pad: bool,
    zoom: Spring,
    px: Spring,
    py: Spring,
    pinch0: (f32, f32, f32),
    // crop
    pub aspect: f32,
    dial: usize,
    wish: Crop,
    grab: Option<(i8, i8, Rect, Crop)>,
    frame: Rect,
    frame_from: Rect,
    frame_t: Spring,
    grid: Spring,
    // brushes
    tool: u8,
    ink: u32,
    width: u8,
    stroke: Option<Stroke>,
    layer: Option<Ink>,
    healing: Option<f64>,
    shot: Rect, // where the photo is on screen
    // tools
    pick: usize,
    near: Option<(Vec<PixelOp>, Rc<Near>)>,
    measuring: bool,
    cam: [Spring; 3],
    cam0: f32,
    focus_at: Option<(f32, f32, f64)>,
}
/// Markup rasterised in the finished frame, updated a segment at a time.
struct Ink {
    key: (Crop, usize),
    base: Image,
    img: Image,
    mask: Vec<u8>,
    tex: Option<Arc<Tex>>,
}

fn over(px: &mut [u8], c: &[f32; 4], a: f32) {
    // Straight alpha "over".
    let (a, b) = (a * c[3], px[3] as f32 / 255.0);
    let o = a + b * (1.0 - a);
    if o <= 0.0 {
        return;
    }
    for k in 0..3 {
        px[k] = ((c[k] * 255.0 * a + px[k] as f32 * b * (1.0 - a)) / o + 0.5) as u8;
    }
    px[3] = (o * 255.0 + 0.5) as u8;
}
fn segment(s: &Stroke, i: usize, crop_w: f32, map: &impl Fn(f32, f32) -> (f32, f32)) -> Stroke {
    let pts = s.pts[i.saturating_sub(1)..=i].iter().map(|p| { let q = map(p[0], p[1]); [q.0, q.1] }).collect();
    Stroke { width: s.width / crop_w.max(0.01), pts, ..s.clone() }
}

impl App {
    pub fn start_editor(&mut self, id: u64) {
        let Some(m) = self.lib.get(id).cloned() else { return };
        let edit = self.lib.user.edits.get(&id).cloned();
        let src = match &edit {
            // Without its original, an edited copy is edited as it is.
            Some(e) => self.lib.get(e.original).cloned(),
            None => None,
        };
        let recipe = if src.is_some() { edit.map(|e| e.recipe).unwrap_or_default() } else { Recipe::default() };
        let src = src.unwrap_or_else(|| m.clone());
        let s = self.ui.cv.screen();
        let mut e = Editor::new(m, src.clone(), s.fit(src.aspect()), recipe.clone());
        e.aspect = 0.0;
        if src.video {
            if let Some(v) = &mut self.viewer {
                v.release();
            }
            e.film = Some(Film::new());
            (e.tab, e.recipe.blur) = (3, 0.0);
            let n = if src.dur > 0 { THUMBS } else { 0 };
            for i in 0..n {
                let (plat, dev, m) = (self.ui.plat.clone(), self.ui.gpu.dev.clone(), src.clone());
                self.job(true, move || Done::Strip(id, i, plat.still(&m, (m.dur as u64 * (i as u64 * 2 + 1) / (n as u64 * 2)) as u32, 160, false).map(|p| dev.upload(&p))));
            }
        }
        // Nothing plays behind the editor.
        self.viewer.iter_mut().for_each(|v| v.pause());
        self.editor = Some(e);
        let (plat, dev) = (self.ui.plat.clone(), self.ui.gpu.dev.clone());
        self.job(true, move || {
            let start = recipe.clip.start;
            let base = if src.video { plat.still(&src, start, 1080, false).or_else(|| plat.thumbnail(&src, 1080)).map(Photo::from) } else { crate::photo::open(&plat, &src, PREVIEW) };
            let Some(base) = base else { return Done::Source(id, None) };
            let work = base.clone().run_ops(&recipe.ops);
            let lut = dev.lut(&look::NEUTRAL.bake(0.0, 0.0));
            let a = auto::enhance(&work.img.fit_within(512));
            let tex = dev.photo_full(&work, &lut);
            let small = dev.photo_tex(&work.img.fit_within(260), &lut);
            Done::Source(id, Some(Loaded { base, work, tex, small, auto: a }))
        });
    }
}

impl Editor {
    fn new(m: Media, src: Media, from: Rect, recipe: Recipe) -> Self {
        let mut open = Spring::new(0.0, 0.40, 0.95);
        open.to = 1.0;
        let s = |x| Spring::new(x, 0.34, 0.92);
        Editor {
            m,
            src,
            film: None,
            open,
            from,
            ready: None,
            failed: false,
            start: recipe.clone(),
            wish: recipe.crop,
            recipe,
            undo: vec![],
            redo: vec![],
            tex: None,
            lut_key: (String::from("?"), 0.0, 0.0),
            work: None,
            works: vec![],
            looks: vec![],
            tab: 0,
            tab_x: Spring::new(0.0, 0.34, 0.8),
            adj_x: s(0.0),
            look_x: s(0.0),
            detent: 0,
            pad: false,
            zoom: s(1.0),
            px: s(0.0),
            py: s(0.0),
            pinch0: (1.0, 0.0, 0.0),
            aspect: 0.0,
            dial: 0,
            grab: None,
            frame: Rect::default(),
            frame_from: Rect::default(),
            frame_t: Spring::new(1.0, 0.36, 0.95),
            grid: Spring::new(0.0, 0.3, 1.0),
            tool: 0,
            ink: 2,
            width: 1,
            stroke: None,
            layer: None,
            healing: None,
            shot: Rect::default(),
            pick: T_CLEAN,
            near: None,
            measuring: false,
            cam: [Spring::new(0.0, 0.3, 1.0); 3],
            cam0: 0.0,
            focus_at: None,
        }
    }
    pub fn loaded(&mut self, a: &mut App, id: u64, l: Option<Loaded>) {
        if id != self.m.id {
            return;
        }
        let Some(mut l) = l else {
            self.failed = true;
            a.say(tr("This photo cannot be opened", "Foto ini tidak bisa dibuka"));
            self.open.to = 0.0;
            return;
        };
        let work = Rc::new(std::mem::replace(&mut l.work, Image { w: 0, h: 0, px: vec![] }.into()));
        self.works.push((self.recipe.ops.clone(), work.clone()));
        self.work = Some(work);
        self.tex = Some(l.tex.clone());
        let p = look::LOOKS.iter().position(|k| k.id == self.recipe.look).map_or(0, |i| i + 1);
        self.look_x.snap(p as f32);
        self.ready = Some(Rc::new(l));
    }
    fn size(&self) -> (f32, f32) {
        self.work.as_ref().map_or((self.m.w.max(1) as f32, self.m.h.max(1) as f32), |w| (w.w as f32, w.h as f32))
    }
    fn crop_aspect(&self, c: &Crop) -> f32 {
        let (w, h) = self.size();
        let (tw, th) = c.turned(w, h);
        (tw * c.w / (th * c.h)).clamp(0.02, 50.0)
    }

    // -------------------------------------------------------------------- history
    pub(super) fn mark(&mut self) {
        if self.undo.last() != Some(&self.recipe) {
            self.undo.push(self.recipe.clone());
            if self.undo.len() > 100 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
    }
    fn restore(&mut self, a: &mut App, r: Recipe) {
        let ops = r.ops != self.recipe.ops;
        self.recipe = r;
        self.wish = self.recipe.crop;
        self.refit();
        if ops {
            self.redo_ops(a);
        }
    }
    /// Pixels for the current list of operations: from memory if they were just there.
    fn redo_ops(&mut self, a: &mut App) {
        if let Some((_, w)) = self.works.iter().find(|w| w.0 == self.recipe.ops) {
            let w = w.clone();
            self.set_work(a, w);
            return;
        }
        let Some(l) = &self.ready else { return };
        let (base, r, id) = (l.base.clone(), self.recipe.clone(), self.m.id);
        self.healing = Some(a.ui.time);
        a.job(true, move || {
            let op = r.ops.last().cloned().unwrap_or(PixelOp::Extend([0.0; 4]));
            Done::Healed(id, base.run_ops(&r.ops), op)
        });
    }
    fn set_work(&mut self, a: &mut App, w: Rc<Photo>) {
        if let Some(l) = &self.ready {
            // Same look, new pixels.
            let _ = l;
            self.cam.iter_mut().for_each(|c| c.snap(0.0));
            let lut = a.ui.gpu.dev.lut(&self.recipe.look().bake(self.recipe.tone, self.recipe.color));
            self.tex = Some(a.ui.gpu.dev.photo_full(&w, &lut));
        }
        self.work = Some(w);
        self.layer = None;
        self.attach(a);
    }
    /// Gives the photo on screen its nearness map, if that is known.
    fn attach(&mut self, a: &App) {
        if let (Some(t), Some((ops, n))) = (&self.tex, &self.near) {
            if *ops == self.recipe.ops && !t.has_near() {
                self.tex = Some(a.ui.gpu.dev.with_near(t, n.w, n.h, &n.v));
            }
        }
    }
    pub fn measured(&mut self, a: &mut App, id: u64, ops: Vec<PixelOp>, n: Option<Near>) {
        if id != self.m.id {
            return;
        }
        self.measuring = false;
        match n {
            Some(n) => self.near = Some((ops, Rc::new(n))),
            None => {
                a.say(tr("This photo has no depth to work with", "Kedalaman foto ini tidak terbaca"));
                self.pick = T_CLEAN;
                self.recipe.blur = 0.0;
            }
        }
        self.attach(a);
    }
    /// Starts measuring depth when a tool or an effect in use needs it.
    fn measure(&mut self, a: &App) {
        let wanted = self.film.is_none() && (self.recipe.blur > 0.0 || (self.tab == 3 && matches!(self.pick, T_REFRAME | T_PORTRAIT)));
        let known = self.near.as_ref().is_some_and(|n| n.0 == self.recipe.ops);
        let Some(w) = self.work.clone().filter(|_| wanted && !known && !self.measuring && self.healing.is_none()) else { return };
        self.measuring = true;
        let (id, ops, img) = (self.m.id, self.recipe.ops.clone(), (*w).clone().plain());
        a.job(true, move || Done::Near(id, ops, crate::ml::depth::near(&img).inspect_err(|e| log::error!("depth: {e:#}")).ok()));
    }
    fn deep(&self) -> bool {
        self.tex.as_ref().is_some_and(|t| t.has_near())
    }
    fn moved(&self) -> bool {
        self.cam.iter().any(|c| c.to.abs() > 0.002)
    }
    /// The camera move on screen becomes part of the picture.
    fn commit_cam(&mut self) -> Option<PixelOp> {
        let c = self.cam.map(|c| c.to);
        (self.moved() && self.deep()).then_some(PixelOp::Reframe(c))
    }
    pub fn healed(&mut self, a: &mut App, id: u64, img: Photo, _op: PixelOp) {
        if id != self.m.id {
            return;
        }
        self.healing = None;
        let w = Rc::new(img);
        self.works.push((self.recipe.ops.clone(), w.clone()));
        if self.works.len() > 6 {
            self.works.remove(1);
        }
        self.set_work(a, w);
        a.ui.haptic(Haptic::Success);
    }
    fn run_op(&mut self, a: &mut App, op: PixelOp) {
        let Some(w) = self.work.clone() else { return };
        if self.healing.is_some() {
            return;
        }
        self.mark();
        self.recipe.ops.push(op.clone());
        let (img, id) = ((*w).clone(), self.m.id);
        self.healing = Some(a.ui.time);
        a.job(true, move || Done::Healed(id, img.run_op(&op), op));
    }

    // -------------------------------------------------------------------- actions
    pub fn act(&mut self, a: &mut App, e: Ed) {
        if self.ready.is_none() && !matches!(e, Ed::Cancel | Ed::Discard) {
            return;
        }
        match e {
            Ed::Compare => {}
            Ed::Play | Ed::Frame | Ed::Film(_) | Ed::Speed(_) => self.act_film(a, e),
            Ed::Pick(i) => {
                a.ui.haptic(Haptic::Tick);
                if i == T_ENHANCE {
                    // One tap: light and colour, then a touch of clarity.
                    self.mark();
                    let on = self.recipe.auto == 0.0;
                    self.auto(on as u8 as f32);
                    self.recipe.adj[Adj::Definition as usize] = if on { 0.18 } else { 0.0 };
                    self.recipe.adj[Adj::Sharpness as usize] = if on { 0.22 } else { 0.0 };
                    if on {
                        self.recipe.auto = 1.0;
                    }
                }
                if i == T_PORTRAIT && self.recipe.blur == 0.0 {
                    self.mark();
                    self.recipe.blur = 0.55;
                }
                self.cam.iter_mut().for_each(|c| c.to = 0.0);
                self.pick = i;
                self.reset_zoom();
            }
            Ed::Focus => {
                let (x, y) = a.ui.finger;
                let p = self.to_source(x, y);
                if let Some((_, n)) = self.near.clone().filter(|_| self.shot.contains(x, y)) {
                    self.mark();
                    self.recipe.focus = n.at(p[0], p[1]);
                    if self.recipe.blur == 0.0 {
                        self.recipe.blur = 0.55;
                    }
                    self.focus_at = Some((x, y, a.ui.time));
                    a.ui.haptic(Haptic::Tap);
                }
            }
            Ed::Recenter => self.cam.iter_mut().for_each(|c| c.to = 0.0),
            Ed::Reframe => {
                if let Some(op) = self.commit_cam() {
                    self.run_op(a, op);
                }
            }
            Ed::Tab(t) => {
                a.ui.haptic(Haptic::Tick);
                self.cam.iter_mut().for_each(|c| c.to = 0.0);
                self.tab = t;
                self.tab_x.to = self.order().iter().position(|k| *k == t).unwrap_or(0) as f32;
                self.pad = false;
                self.reset_zoom();
                self.refit();
            }
            Ed::Adj(i) => {
                if self.adj_x.to.round() as usize == i {
                    // Tapping the selected slider switches it off and on again.
                    self.mark();
                    if i == 0 {
                        self.auto(if self.recipe.auto == 0.0 { 1.0 } else { 0.0 });
                    } else {
                        self.recipe.adj[i - 1] = 0.0;
                    }
                }
                self.adj_x.to = i as f32;
                a.ui.haptic(Haptic::Tick);
            }
            Ed::Auto => {
                self.mark();
                self.auto(if self.recipe.auto == 0.0 { 1.0 } else { 0.0 });
            }
            Ed::Look(i) => {
                a.ui.haptic(Haptic::Tick);
                self.look_x.to = i as f32;
                self.pick_look(i);
            }
            Ed::Undo => {
                if let Some(r) = self.undo.pop() {
                    self.redo.push(self.recipe.clone());
                    self.restore(a, r);
                    a.ui.haptic(Haptic::Tick);
                }
            }
            Ed::Redo => {
                if let Some(r) = self.redo.pop() {
                    self.undo.push(self.recipe.clone());
                    self.restore(a, r);
                    a.ui.haptic(Haptic::Tick);
                }
            }
            Ed::Cancel => {
                if (self.recipe != self.start || self.moved()) && self.ready.is_some() {
                    a.open_menu(M::Discard);
                } else {
                    self.open.to = 0.0;
                }
            }
            Ed::Discard => self.open.to = 0.0,
            Ed::Done => {
                if self.healing.is_some() {
                    return;
                }
                // A camera move that was not confirmed yet still counts.
                if let Some(op) = self.commit_cam() {
                    self.recipe.ops.push(op);
                }
                if self.recipe != self.start {
                    if self.recipe.is_empty() {
                        a.op(Op::Revert);
                    } else {
                        a.export(self.m.clone(), self.recipe.clone());
                    }
                }
                self.open.to = 0.0;
            }
            Ed::Reset => {
                self.mark();
                self.restore(a, Recipe::default());
                self.aspect = 0.0;
            }
            Ed::Copy => {
                a.lib.user.copied = Some(Recipe { crop: Crop::default(), ops: vec![], marks: vec![], clip: Default::default(), ..self.recipe.clone() });
                a.changed();
                a.say(tr("Edits copied", "Editan disalin"));
            }
            Ed::Paste => {
                if let Some(c) = a.lib.user.copied.clone() {
                    self.mark();
                    let r = Recipe { crop: self.recipe.crop, ops: self.recipe.ops.clone(), marks: self.recipe.marks.clone(), clip: self.recipe.clip, blur: if self.film.is_some() { 0.0 } else { c.blur }, ..c };
                    self.restore(a, r);
                }
            }
            Ed::Aspect(x) => {
                self.mark();
                self.aspect = x;
                let (w, h) = self.size();
                let c = &mut self.recipe.crop;
                if x != 0.0 {
                    let (tw, th) = c.turned(w, h);
                    c.shape(if x < 0.0 { tw / th } else { x }, w, h);
                }
                self.wish = *c;
                self.refit();
            }
            Ed::Turn => {
                self.mark();
                self.recipe.crop.turn_left();
                if self.aspect > 0.0 {
                    self.aspect = 0.0;
                }
                self.wish = self.recipe.crop;
                self.refit();
                a.ui.haptic(Haptic::Tick);
            }
            Ed::Flip => {
                self.mark();
                self.recipe.crop.mirror();
                self.wish = self.recipe.crop;
                a.ui.haptic(Haptic::Tick);
            }
            Ed::Dial(i) => {
                a.ui.haptic(Haptic::Tick);
                self.dial = i;
            }
            Ed::Extend(k) => {
                let by = match k {
                    0 => [0.14, 0.14, 0.14, 0.14],
                    1 => [0.20, 0.0, 0.20, 0.0],
                    _ => [0.0, 0.20, 0.0, 0.20],
                };
                if self.healing.is_none() {
                    self.run_op(a, PixelOp::Extend(by));
                    a.ui.haptic(Haptic::Tick);
                    // The canvas grew: show all of it, and keep the ink where it was drawn.
                    self.recipe.crop = Crop::default();
                    self.wish = self.recipe.crop;
                    let (kx, ky) = (1.0 + by[0] + by[2], 1.0 + by[1] + by[3]);
                    for s in &mut self.recipe.marks {
                        s.width /= kx;
                        s.pts.iter_mut().for_each(|p| *p = [(p[0] + by[0]) / kx, (p[1] + by[1]) / ky]);
                    }
                }
            }
            Ed::Tool(t) => {
                a.ui.haptic(Haptic::Tick);
                self.tool = t;
            }
            Ed::Ink(c) => {
                a.ui.haptic(Haptic::Tick);
                self.ink = c;
            }
            Ed::Width(w) => {
                a.ui.haptic(Haptic::Tick);
                self.width = w;
            }
            Ed::Pad => self.pad = !self.pad,
            Ed::ClearInk => {
                if !self.recipe.marks.is_empty() {
                    self.mark();
                    self.recipe.marks.clear();
                    self.layer = None;
                }
            }
        }
    }
    fn auto(&mut self, v: f32) {
        if let Some(l) = &self.ready {
            auto::apply(&mut self.recipe, &l.auto, v);
        }
    }
    fn pick_look(&mut self, i: usize) {
        let id = if i == 0 { "" } else { look::LOOKS[i - 1].id };
        if self.recipe.look != id {
            self.mark();
            self.recipe.look = id.into();
            self.recipe.look_amount = 1.0;
            self.recipe.tone = 0.0;
            self.recipe.color = 0.0;
        }
    }
    fn reset_zoom(&mut self) {
        self.zoom.to = 1.0;
        self.px.to = 0.0;
        self.py.to = 0.0;
    }

    // -------------------------------------------------------------------- gestures
    /// Frame changes glide: the old frame turns into the new one.
    fn refit(&mut self) {
        self.frame_from = self.frame;
        self.frame_t.snap(0.0);
        self.frame_t.to = 1.0;
    }
    pub fn pinch(&mut self, ph: Ph, k: f32, x: f32, y: f32, dx: f32, dy: f32, _s: Rect) {
        self.stroke = None;
        self.layer = None;
        if self.tab == 2 {
            let (w, h) = self.size();
            match ph {
                Ph::Begin => {
                    self.mark();
                    self.wish = self.recipe.crop;
                    self.grid.to = 1.0;
                }
                Ph::Move => {
                    let mut c = self.wish;
                    c.cx = self.recipe.crop.cx;
                    c.cy = self.recipe.crop.cy;
                    let k = 1.0 / k.clamp(0.05, 20.0);
                    let k = k.max(0.06 / c.w.min(c.h));
                    let fit = (1.0 / c.w).min(1.0 / c.h);
                    c.w *= k.min(fit);
                    c.h *= k.min(fit);
                    c.constrain(w, h);
                    self.recipe.crop = c;
                    self.shift(-dx, -dy);
                }
                Ph::End => {
                    self.wish = self.recipe.crop;
                    self.grid.to = 0.0;
                }
            }
            return;
        }
        if self.heals() && self.pick == T_REFRAME {
            match ph {
                Ph::Begin => self.cam0 = self.cam[2].to,
                Ph::Move => self.cam[2].to = (self.cam0 + k.max(0.05).ln() * 0.5).clamp(-0.35, 0.35),
                Ph::End => {}
            }
            return;
        }
        let c = (self.shot.cx() - self.px.x, self.shot.cy() - self.py.x);
        match ph {
            Ph::Begin => self.pinch0 = (self.zoom.x, (x - c.0 - self.px.x) / self.zoom.x, (y - c.1 - self.py.x) / self.zoom.x),
            Ph::Move => {
                let (z0, fx, fy) = self.pinch0;
                let z = (z0 * k).clamp(0.7, 10.0);
                self.zoom.snap(z);
                self.px.snap(x - c.0 - fx * z);
                self.py.snap(y - c.1 - fy * z);
            }
            Ph::End => {
                if self.zoom.x < 1.05 {
                    self.reset_zoom();
                }
            }
        }
    }
    /// Moves the crop window by screen points, as far as the picture reaches.
    fn shift(&mut self, dx: f32, dy: f32) {
        let (w, h) = self.size();
        let f = self.frame;
        let c0 = self.recipe.crop;
        let (tw, th) = c0.turned(w, h);
        let (s, c) = (-c0.angle).to_radians().sin_cos();
        let (px, py) = (dx / f.w * c0.w * tw, dy / f.h * c0.h * th);
        let (mx, my) = ((px * c - py * s) / tw, (px * s + py * c) / th);
        for (ax, ay) in [(mx, my), (mx, 0.0), (0.0, my)] {
            let n = Crop { cx: self.recipe.crop.cx + ax, cy: self.recipe.crop.cy + ay, ..self.recipe.crop };
            if n.inside(w, h) {
                self.recipe.crop = n;
                break;
            }
        }
    }
    fn to_source(&self, x: f32, y: f32) -> [f32; 2] {
        let (w, h) = self.size();
        let r = self.shot;
        let p = edit::apply(&self.recipe.crop.matrix(w, h), (x - r.x) / r.w, (y - r.y) / r.h);
        [p.0, p.1]
    }
    /// Points on screen per unit of source width.
    fn source_scale(&self) -> f32 {
        let (w, h) = self.size();
        let (tw, _) = self.recipe.crop.turned(w, h);
        self.shot.w * w / (self.recipe.crop.w * tw)
    }
    fn dial_value(&self) -> (f32, f32, f32) {
        match self.tab {
            0 => {
                let i = self.adj_x.to.round() as usize;
                if i == 0 { (self.recipe.auto, 0.0, 1.0) } else { (self.recipe.adj[i - 1], if Adj::ALL[i - 1].one_sided() { 0.0 } else { -1.0 }, 1.0) }
            }
            1 => (self.recipe.look_amount, 0.0, 1.0),
            3 if self.film.is_some() => (self.recipe.clip.volume, 0.0, 1.0),
            3 => (self.recipe.blur, 0.0, 1.0),
            _ => {
                let c = &self.recipe.crop;
                ([c.angle / 45.0, c.vert, c.horz][self.dial], -1.0, 1.0)
            }
        }
    }
    fn set_dial(&mut self, v: f32) {
        match self.tab {
            0 => {
                let i = self.adj_x.to.round() as usize;
                if i == 0 { self.auto(v) } else { self.recipe.adj[i - 1] = v }
            }
            1 => self.recipe.look_amount = v,
            3 if self.film.is_some() => self.recipe.clip.volume = v,
            3 => self.recipe.blur = v,
            _ => {
                let (w, h) = self.size();
                let mut c = Crop { angle: self.recipe.crop.angle, vert: self.recipe.crop.vert, horz: self.recipe.crop.horz, ..self.wish };
                match self.dial {
                    0 => c.angle = v * 45.0,
                    1 => c.vert = v,
                    _ => c.horz = v,
                }
                c.constrain(w, h);
                self.recipe.crop = c;
            }
        }
    }
    pub fn drag(&mut self, a: &mut App, id: u32, d: Dr) {
        if self.ready.is_none() {
            return;
        }
        match id {
            D_DIAL => {
                match d.ph {
                    Ph::Begin => {
                        self.mark();
                        self.detent = (self.dial_value().0 * TICKS / 2.0).round() as i32;
                        self.grid.to = (self.tab == 2) as u8 as f32;
                    }
                    Ph::Move => {
                        let (v, lo, hi) = self.dial_value();
                        let mut n = (v - d.dx / (TICK * TICKS)).clamp(lo, hi);
                        // Zero holds on a little.
                        if n.abs() < 0.012 && d.dx.abs() < 1.2 {
                            n = 0.0;
                        }
                        self.set_dial(n);
                        let t = (n * TICKS / 2.0).round() as i32;
                        if t != self.detent {
                            a.ui.haptic(if t == 0 { Haptic::Tap } else { Haptic::Tick });
                            self.detent = t;
                        }
                    }
                    Ph::End => {
                        self.grid.to = 0.0;
                        if self.undo.last() == Some(&self.recipe) {
                            self.undo.pop();
                        }
                    }
                }
            }
            D_LOOK => {
                let (sp, pitch, max) = if self.tab == 0 { (&mut self.adj_x, PITCH, N_ADJ - 1) } else { (&mut self.look_x, TILE + 8.0, look::LOOKS.len()) };
                match d.ph {
                    Ph::End => {
                        sp.to = (sp.x - d.vx * 0.12 / pitch).round().clamp(0.0, max as f32);
                        sp.v = -d.vx / pitch;
                        let i = sp.to as usize;
                        if self.tab == 1 {
                            self.pick_look(i);
                        }
                    }
                    _ => {
                        let was = sp.x.round();
                        let x = sp.x - d.dx / pitch;
                        sp.snap(x.clamp(-0.4, max as f32 + 0.4));
                        sp.to = x.round().clamp(0.0, max as f32);
                        if sp.x.round() != was {
                            a.ui.haptic(Haptic::Tick);
                        }
                    }
                }
            }
            D_PAD => {
                let r = self.pad_rect(a);
                if d.ph == Ph::Begin {
                    self.mark();
                }
                if d.ph != Ph::End {
                    let snap = |v: f32| if v.abs() < 0.05 { 0.0 } else { v };
                    self.recipe.color = snap(((d.x - r.cx()) / (r.w / 2.0 - 14.0)).clamp(-1.0, 1.0));
                    self.recipe.tone = snap((-(d.y - r.cy()) / (r.h / 2.0 - 14.0)).clamp(-1.0, 1.0));
                }
            }
            D_CROP => self.drag_crop(d),
            D_CAM => {
                if d.ph != Ph::End && self.deep() && self.healing.is_none() {
                    let k = 0.42 / self.shot.w.max(1.0);
                    self.cam[0].to = (self.cam[0].to + d.dx * k).clamp(-CAM_MAX, CAM_MAX);
                    self.cam[1].to = (self.cam[1].to + d.dy * k).clamp(-CAM_MAX, CAM_MAX);
                }
            }
            D_TRIM => self.drag_trim(a, d),
            D_BRUSH => self.drag_brush(a, d),
            _ => {}
        }
    }
    fn drag_crop(&mut self, d: Dr) {
        let (w, h) = self.size();
        match d.ph {
            Ph::Begin => {
                self.mark();
                self.grid.to = 1.0;
                let f = self.frame;
                let (sx, sy) = (d.x - d.tx, d.y - d.ty);
                let near = |v: f32, lo: f32, hi: f32| if (v - lo).abs() < 34.0 { -1 } else if (v - hi).abs() < 34.0 { 1 } else { 0 };
                self.grab = Some((near(sx, f.x, f.right()), near(sy, f.y, f.bottom()), f, self.recipe.crop));
            }
            Ph::Move => {
                let Some((gx, gy, f0, c0)) = self.grab else { return };
                if gx == 0 && gy == 0 {
                    return self.shift(-d.dx, -d.dy);
                }
                // Try the full move first, then less of it, until the frame stays on the picture.
                for t in [1.0, 0.85, 0.7, 0.5, 0.3, 0.15, 0.0] {
                    let (mx, my) = (d.tx * t, d.ty * t);
                    let mut f = f0;
                    if gx < 0 { f.x += mx.min(f0.w - 60.0); f.w -= mx.min(f0.w - 60.0); }
                    if gx > 0 { f.w = (f0.w + mx).max(60.0); }
                    if gy < 0 { f.y += my.min(f0.h - 60.0); f.h -= my.min(f0.h - 60.0); }
                    if gy > 0 { f.h = (f0.h + my).max(60.0); }
                    if self.aspect != 0.0 {
                        // Locked shape: the longer pull wins, the opposite side stays.
                        let k = f0.w / f0.h;
                        if gx != 0 && (gy == 0 || (f.w / f0.w - 1.0).abs() > (f.h / f0.h - 1.0).abs()) { f.h = f.w / k } else { f.w = f.h * k }
                        f.x = if gx < 0 { f0.right() - f.w } else if gx > 0 { f0.x } else { f0.cx() - f.w / 2.0 };
                        f.y = if gy < 0 { f0.bottom() - f.h } else if gy > 0 { f0.y } else { f0.cy() - f.h / 2.0 };
                    }
                    let (tw, th) = c0.turned(w, h);
                    let (px, py) = ((f.cx() - f0.cx()) / f0.w * c0.w * tw, (f.cy() - f0.cy()) / f0.h * c0.h * th);
                    let (s, c) = (-c0.angle).to_radians().sin_cos();
                    let n = Crop { w: c0.w * f.w / f0.w, h: c0.h * f.h / f0.h, cx: c0.cx + (px * c - py * s) / tw, cy: c0.cy + (px * s + py * c) / th, ..c0 };
                    if n.inside(w, h) || t == 0.0 {
                        self.recipe.crop = n;
                        self.frame = f;
                        break;
                    }
                }
            }
            Ph::End => {
                self.grid.to = 0.0;
                if self.grab.take().is_some_and(|g| g.0 != 0 || g.1 != 0) {
                    self.refit();
                }
                self.wish = self.recipe.crop;
            }
        }
    }
    /// Photos have tools in the fourth tab, videos their film.
    fn heals(&self) -> bool {
        self.tab == 3 && self.film.is_none()
    }
    fn brush(&self) -> ([f32; 4], f32) {
        if self.heals() {
            return ([1.0, 1.0, 1.0, 0.55], [16.0, 30.0, 52.0][self.width as usize]);
        }
        let c = Color::hex(INKS[self.ink as usize]).0;
        let w = match self.tool {
            1 => [12.0, 20.0, 32.0],
            2 => [1.5, 2.5, 4.0],
            _ => [3.0, 6.0, 11.0],
        }[self.width as usize];
        ([c[0], c[1], c[2], if self.tool == 1 { 0.42 } else { 1.0 }], w)
    }
    fn drag_brush(&mut self, a: &mut App, d: Dr) {
        if self.healing.is_some() {
            return;
        }
        match d.ph {
            Ph::Begin => {
                let (color, w) = self.brush();
                let tool = if self.heals() { 3 } else { self.tool };
                let p = self.to_source(d.x - d.tx, d.y - d.ty);
                self.stroke = Some(Stroke { tool, color, width: w / self.source_scale(), pts: vec![p] });
                self.ink_layer(a);
                self.add_point(a, d.x, d.y);
            }
            Ph::Move => self.add_point(a, d.x, d.y),
            Ph::End => {
                let Some(s) = self.stroke.take() else { return };
                if self.heals() {
                    self.run_op(a, PixelOp::Heal(s));
                    // The painted area keeps glowing until the result is in.
                } else {
                    self.mark();
                    self.recipe.marks.push(s);
                    if let Some(l) = &mut self.layer {
                        l.key.1 = self.recipe.marks.len();
                        l.base = l.img.clone();
                        l.mask.fill(0);
                    }
                }
            }
        }
    }
    fn map_out(&self) -> (f32, impl Fn(f32, f32) -> (f32, f32) + use<>) {
        let (w, h) = self.size();
        let inv = edit::invert(&self.recipe.crop.matrix(w, h));
        let (tw, _) = self.recipe.crop.turned(w, h);
        (self.recipe.crop.w * tw / w, move |x, y| edit::apply(&inv, x, y))
    }
    fn ink_layer(&mut self, a: &mut App) {
        let marks = if self.heals() { 0 } else { self.recipe.marks.len() };
        let key = (self.recipe.crop, marks);
        if self.layer.as_ref().is_some_and(|l| l.key == key && !self.heals()) {
            return;
        }
        let asp = self.crop_aspect(&self.recipe.crop);
        let long = 1400.0f32;
        let (w, h) = if asp >= 1.0 { (long, long / asp) } else { (long * asp, long) };
        let (w, h) = (w.max(2.0) as u32, h.max(2.0) as u32);
        let mut img = Image { w, h, px: vec![0; (w * h * 4) as usize] };
        let (cw, map) = self.map_out();
        for s in &self.recipe.marks[..marks] {
            let t = Stroke { width: s.width / cw, pts: s.pts.iter().map(|p| { let q = map(p[0], p[1]); [q.0, q.1] }).collect(), ..s.clone() };
            let m = edit::stroke_mask(&t, w, h);
            img.px.chunks_exact_mut(4).zip(m).filter(|(_, m)| *m > 0).for_each(|(p, m)| over(p, &s.color, m as f32 / 255.0));
        }
        let mut tex = self.layer.take().and_then(|l| l.tex);
        a.ui.gpu.dev.refill(w, h, &img.px, &mut tex);
        self.layer = Some(Ink { key, base: img.clone(), mask: vec![0; (w * h) as usize], img, tex });
    }
    fn add_point(&mut self, a: &mut App, x: f32, y: f32) {
        let p = self.to_source(x, y);
        let (cw, map) = self.map_out();
        let Some(s) = &mut self.stroke else { return };
        s.pts.push(p);
        let Some(l) = &mut self.layer else { return };
        // Only the box around the newest segment is touched.
        let seg = segment(s, s.pts.len() - 1, cw, &map);
        let (w, h) = (l.img.w, l.img.h);
        let r = seg.width * w as f32 * 0.6 + 3.0;
        let xs = seg.pts.iter().map(|p| p[0] * w as f32);
        let ys = seg.pts.iter().map(|p| p[1] * h as f32);
        let lim = |v: f32, n: u32| v.clamp(0.0, n as f32) as u32;
        let (x0, x1) = (lim(xs.clone().fold(f32::MAX, f32::min) - r, w), lim(xs.fold(f32::MIN, f32::max) + r, w));
        let (y0, y1) = (lim(ys.clone().fold(f32::MAX, f32::min) - r, h), lim(ys.fold(f32::MIN, f32::max) + r, h));
        if x1 <= x0 || y1 <= y0 {
            return;
        }
        let (bw, bh) = (x1 - x0, y1 - y0);
        let local = Stroke {
            width: seg.width * w as f32 / bw as f32,
            pts: seg.pts.iter().map(|p| [(p[0] * w as f32 - x0 as f32) / bw as f32, (p[1] * h as f32 - y0 as f32) / bh as f32]).collect(),
            ..seg
        };
        let m = edit::stroke_mask(&local, bw, bh);
        for y in 0..bh {
            for x in 0..bw {
                let v = m[(y * bw + x) as usize];
                let i = ((y + y0) * w + x + x0) as usize;
                if v > l.mask[i] {
                    l.mask[i] = v;
                    let px = &mut l.img.px[i * 4..i * 4 + 4];
                    px.copy_from_slice(&l.base.px[i * 4..i * 4 + 4]);
                    over(px, &s.color, v as f32 / 255.0);
                }
            }
        }
        a.ui.gpu.dev.refill(w, h, &l.img.px, &mut l.tex);
    }

    // --------------------------------------------------------------------- drawing
    pub(super) fn panel_top(&self, a: &App) -> f32 {
        a.ui.cv.h - a.ui.inset.bottom.max(12.0) - 4.0 - 58.0 - PANEL
    }
    fn pad_rect(&self, a: &App) -> Rect {
        let s = 148.0;
        rect(a.ui.cv.w / 2.0 - s / 2.0, self.panel_top(a) - s - 14.0, s, s)
    }
    fn refresh_look(&mut self, a: &mut App) {
        let Some(l) = self.ready.clone() else { return };
        let r = &self.recipe;
        let key = (r.look.clone(), r.tone, r.color);
        if key != self.lut_key {
            let v = a.ui.gpu.dev.lut(&r.look().bake(r.tone, r.color));
            if let Some(t) = &self.tex {
                self.tex = Some(a.ui.gpu.dev.with_look(t, &v));
            }
            self.lut_key = key;
        }
        // The small previews are baked a few per frame.
        if self.tab == 1 && self.looks.len() <= look::LOOKS.len() {
            for _ in 0..4 {
                let n = self.looks.len();
                if n > look::LOOKS.len() {
                    break;
                }
                let k = if n == 0 { look::NEUTRAL } else { look::LOOKS[n - 1] };
                let v = a.ui.gpu.dev.lut(&k.bake(0.0, 0.0));
                self.looks.push(a.ui.gpu.dev.with_look(&l.small, &v));
            }
            a.ui.busy = true;
        }
    }
    pub fn draw(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        for sp in [&mut self.open, &mut self.tab_x, &mut self.adj_x, &mut self.look_x, &mut self.zoom, &mut self.px, &mut self.py, &mut self.frame_t, &mut self.grid] {
            a.ui.run(sp);
        }
        for i in 0..3 {
            a.ui.run(&mut self.cam[i]);
        }
        self.refresh_look(a);
        self.roll(a);
        self.measure(a);
        let t = self.open.x.clamp(0.0, 1.0);
        a.ui.cv.fill(s, Color::BLACK.a(ease(t * 1.4)));
        a.ui.hit(s, What::Block);
        let top = a.ui.inset.top + 62.0;
        let area = rect(14.0, top, s.w - 28.0, self.panel_top(a) - top - 14.0);
        let crop = self.recipe.crop;
        let fitted = if self.tab == 2 { area.inset(12.0) } else { area }.fit(self.crop_aspect(&crop));
        if self.grab.is_none_or(|g| g.0 == 0 && g.1 == 0) {
            self.frame = self.frame_from.lerp(&fitted, if self.frame_from.w > 0.0 { self.frame_t.x.min(1.02) } else { 1.0 });
        }
        let z = self.zoom.x;
        let f = self.frame;
        self.shot = rect(f.cx() - f.w * z / 2.0 + self.px.x, f.cy() - f.h * z / 2.0 + self.py.x, f.w * z, f.h * z);
        let r = self.from.lerp(&self.shot, t);
        let touching = a.touch.mode == Mode::Pending && a.touch.held > 0.16;
        let compare = touching && a.ui.press.as_ref().is_some_and(|p| p.act == Act::Ed(Ed::Compare));
        if a.touch.mode == Mode::Pending && a.ui.press.as_ref().is_some_and(|p| p.act == Act::Ed(Ed::Compare)) {
            a.ui.busy = true;
        }
        let (w, h) = self.size();
        match &self.tex {
            Some(tex) if t > 0.4 || self.open.to == 0.0 => {
                let mut p = if compare { Recipe { crop, ..Default::default() }.params(w, h) } else { self.recipe.params(w, h) };
                p.room = a.ui.bright(tex);
                if let Some((_, n)) = &self.near {
                    p.cam = [self.cam[0].x, self.cam[1].x, self.cam[2].x, n.pivot];
                    if p.lens[1] < 0.0 {
                        p.lens[1] = n.pivot;
                    }
                }
                a.ui.cv.save();
                a.ui.cv.fade(((t - 0.4) * 5.0).clamp(0.0, 1.0));
                if self.tab == 2 {
                    // The whole picture shows, dimmed outside the frame.
                    let wide = rect(-40.0, top - 60.0, s.w + 80.0, area.h + 90.0);
                    let sub = [[wide.w / r.w, 0.0, (wide.x - r.x) / r.w], [0.0, wide.h / r.h, (wide.y - r.y) / r.h], [0.0, 0.0, 1.0]];
                    p.h = edit::mul(p.h, sub);
                    p.vignette = 0.0;
                    a.ui.cv.photo(tex, wide, 0.0, &p);
                } else {
                    a.ui.cv.photo(tex, r, 0.0, &p);
                }
                a.ui.cv.restore();
                if t < 0.6 {
                    let m = self.m.clone();
                    a.ui.cv.save();
                    a.ui.cv.fade(1.0 - ((t - 0.4) * 5.0).clamp(0.0, 1.0));
                    a.ui.thumb_uv(&m, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE);
                    a.ui.cv.restore();
                }
            }
            _ => {
                let m = self.m.clone();
                match a.ui.picture(&m, false) {
                    Some(p) => a.ui.cv.image(&p, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE, 0.0),
                    None => { a.ui.thumb_uv(&m, r, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE); }
                }
            }
        }
        if t < 0.7 {
            return;
        }
        a.ui.cv.save();
        a.ui.cv.fade(ease((t - 0.7) / 0.3));
        if !compare && self.ready.is_some() {
            self.draw_ink(a);
        }
        // Touch on the photo itself.
        let photo_area = rect(0.0, top - 6.0, s.w, area.h + 20.0);
        match self.tab {
            2 => a.ui.hit(photo_area, What::Drag(D_CROP, Axis::Any)),
            3 if self.film.is_some() => a.ui.tap(photo_area, Act::Ed(Ed::Play)),
            3 if self.pick == T_CLEAN => a.ui.hit(photo_area, What::Drag(D_BRUSH, Axis::Any)),
            3 if self.pick == T_REFRAME => a.ui.hit(photo_area, What::Drag(D_CAM, Axis::Any)),
            3 if self.pick == T_PORTRAIT => a.ui.tap(photo_area, Act::Ed(Ed::Focus)),
            4 => a.ui.hit(photo_area, What::Drag(D_BRUSH, Axis::Any)),
            _ => a.ui.tap(photo_area, Act::Ed(Ed::Compare)),
        }
        if self.tab == 2 {
            self.draw_crop(a, area);
        }
        a.ui.cv.backdrop();
        self.draw_top(a);
        match self.tab {
            0 => self.draw_adjust(a),
            1 => self.draw_looks(a),
            2 => self.draw_crop_tools(a),
            3 if self.film.is_some() => self.draw_film(a),
            3 => self.draw_tools(a),
            _ => self.draw_brushes(a),
        }
        self.draw_tabs(a);
        if compare {
            let r = rect(s.cx() - 50.0, top + 6.0, 100.0, 30.0);
            a.ui.cv.rrect(r, 15.0, Color::BLACK.a(0.55));
            a.ui.cv.label(tr("ORIGINAL", "ASLI"), r.cx(), r.cy(), 12.5, 700, Color::WHITE, Align::Center);
        }
        if (self.ready.is_none() && !self.failed) || (self.measuring && self.healing.is_none()) {
            self.spinner(a, self.shot.cx(), self.shot.cy());
        }
        a.ui.cv.restore();
    }
    fn spinner(&self, a: &mut App, x: f32, y: f32) {
        let r = rect(x - 27.0, y - 27.0, 54.0, 54.0);
        a.ui.cv.rrect(r, 18.0, Color::BLACK.a(0.45));
        let k = (a.ui.time * 9.0) as i32;
        for i in 0..8 {
            let (sn, cs) = (i as f32 / 8.0 * std::f32::consts::TAU).sin_cos();
            let age = (k - i).rem_euclid(8) as f32 / 8.0;
            a.ui.cv.line((x + cs * 7.0, y + sn * 7.0), (x + cs * 13.0, y + sn * 13.0), 3.0, Color::WHITE.a(1.0 - age * 0.85));
        }
        a.ui.busy = true;
    }
    fn draw_ink(&mut self, a: &mut App) {
        if self.tab == 2 {
            // While cropping, ink follows the picture as plain lines.
            let (cw, map) = self.map_out();
            let r = self.shot;
            for s in &self.recipe.marks {
                let c = Color(s.color);
                for p in s.pts.windows(2) {
                    let (p0, p1) = (map(p[0][0], p[0][1]), map(p[1][0], p[1][1]));
                    a.ui.cv.line((r.x + p0.0 * r.w, r.y + p0.1 * r.h), (r.x + p1.0 * r.w, r.y + p1.1 * r.h), s.width / cw * r.w, c);
                }
            }
            return;
        }
        if self.heals() {
            if self.stroke.is_none() && self.healing.is_none() {
                self.layer = None;
            }
        } else if self.stroke.is_none() {
            if self.recipe.marks.is_empty() {
                self.layer = None;
            } else {
                self.ink_layer(a);
            }
        }
        if let Some(t) = self.layer.as_ref().and_then(|l| l.tex.clone()) {
            // The healing area pulses while it is being worked on.
            let k = self.healing.map_or(1.0, |t0| 0.65 + 0.35 * ((a.ui.time - t0) * 5.0).cos() as f32);
            a.ui.cv.image(&t, self.shot, 0.0, [0.0, 0.0, 1.0, 1.0], Color::WHITE.a(k), 0.0);
        }
        if self.healing.is_some() {
            a.ui.busy = true;
            if self.layer.is_none() {
                self.spinner(a, self.shot.cx(), self.shot.cy());
            }
        }
    }
    fn draw_top(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let cy = a.ui.inset.top + 28.0;
        let w = Color::WHITE;
        a.ui.round_icon(38.0, cy, 44.0, "xmark", 19.0, w, Act::Ed(Ed::Cancel));
        let done = Act::Ed(Ed::Done);
        let k = a.ui.held(&done);
        let r = rect(s.w - 60.0, cy - 22.0, 44.0, 44.0).inset(-k * 2.5);
        let on = self.recipe != self.start && self.healing.is_none();
        a.ui.cv.rrect(r, r.h / 2.0, if on { YELLOW } else { Color::hex(0x3A3A3C) });
        a.ui.cv.icon("checkmark_alt", r.cx(), r.cy(), 21.0, if on { Color::BLACK } else { w.a(0.6) });
        a.ui.tap(r, done);
        a.ui.round_icon(s.w - 90.0, cy, 44.0, "ellipsis", 21.0, w, Act::Menu(M::EditMore));
        // Undo and redo appear once there is something to undo.
        if !self.undo.is_empty() || !self.redo.is_empty() {
            let p = rect(70.0, cy - 22.0, 96.0, 44.0);
            let mut g = a.ui.pane(p, 22.0);
            for (i, act) in [Act::Ed(Ed::Undo), Act::Ed(Ed::Redo)].iter().enumerate() {
                let h = a.ui.held(act);
                if h > 0.0 {
                    g.touch = Some((p.x + 24.0 + 48.0 * i as f32, cy, h));
                }
            }
            a.ui.cv.glass(g);
            for (i, (icon, act, on)) in [("arrow_uturn_left", Ed::Undo, !self.undo.is_empty()), ("arrow_uturn_right", Ed::Redo, !self.redo.is_empty())].into_iter().enumerate() {
                let x = p.x + 24.0 + 48.0 * i as f32;
                a.ui.cv.icon(icon, x, cy, 20.0, if on { w } else { w.a(0.3) });
                a.ui.tap(rect(x - 24.0, cy - 22.0, 48.0, 44.0), Act::Ed(act));
            }
        }
    }
    /// The tabs from left to right; a video opens with its own.
    fn order(&self) -> [usize; 5] {
        if self.film.is_some() { [3, 0, 1, 2, 4] } else { [0, 1, 2, 3, 4] }
    }
    fn draw_tabs(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = s.h - a.ui.inset.bottom.max(12.0) - 4.0 - 58.0;
        let r = rect(16.0, y, s.w - 32.0, 58.0);
        let g = a.ui.pane(r, 29.0);
        a.ui.cv.glass(g);
        let sw = (r.w - 8.0) / TABS.len() as f32;
        a.ui.cv.rrect(rect(r.x + 4.0 + self.tab_x.x * sw, y + 4.0, sw, 50.0), 25.0, Color::WHITE.a(0.14));
        for (at, i) in self.order().into_iter().enumerate() {
            let (icon, en, id) = if i == 3 && self.film.is_some() { ("film", "Video", "Video") } else { TABS[i] };
            let cx = r.x + 4.0 + sw * (at as f32 + 0.5);
            let c = Color::WHITE.a(0.72).mix(YELLOW, (1.0 - (self.tab_x.x - at as f32).abs()).clamp(0.0, 1.0));
            a.ui.cv.icon(icon, cx, r.cy() - 7.5, 22.0, c);
            a.ui.cv.label_max(tr(en, id), cx, r.cy() + 14.5, 10.0, 600, c, Align::Center, sw - 4.0);
            a.ui.tap(rect(cx - sw / 2.0, y, sw, 58.0), Act::Ed(Ed::Tab(i)));
        }
    }
    /// The ruler: ticks slide under a fixed marker.
    pub(super) fn draw_dial(&mut self, a: &mut App, cy: f32) {
        let s = a.ui.cv.screen();
        let (v, lo, hi) = self.dial_value();
        let half = 150.0f32;
        let x0 = s.cx() - v * TICKS * TICK;
        for i in (lo * TICKS) as i32..=(hi * TICKS) as i32 {
            let x = x0 + i as f32 * TICK;
            let d = (x - s.cx()).abs() / half;
            if d >= 1.0 {
                continue;
            }
            let major = i % 10 == 0;
            let h = if major { 15.0 } else { 9.0 };
            // Ticks curve away like the edge of a wheel.
            let bend = (1.0 - d * d).sqrt();
            let lit = if v >= 0.0 { i >= 0 && x <= s.cx() } else { i <= 0 && x >= s.cx() };
            let c = if lit && v != 0.0 { YELLOW } else { Color::WHITE.a(if major { 0.85 } else { 0.42 }) };
            a.ui.cv.rrect(rect(s.cx() + (x - s.cx()) * (0.72 + 0.28 * bend) - 0.75, cy - h * bend / 2.0, 1.5, h * bend), 0.75, c.a(bend));
        }
        let zx = x0;
        if (zx - s.cx()).abs() < half * 0.96 {
            let d = (zx - s.cx()).abs() / half;
            let bend = (1.0 - d * d).sqrt();
            a.ui.cv.rrect(rect(s.cx() + (zx - s.cx()) * (0.72 + 0.28 * bend) - 2.5, cy - 19.0, 5.0, 5.0), 2.5, Color::WHITE.a(bend));
        }
        a.ui.cv.rrect(rect(s.cx() - 1.25, cy - 14.0, 2.5, 28.0), 1.25, if v != 0.0 { YELLOW } else { Color::WHITE });
        a.ui.hit(rect(0.0, cy - 30.0, s.w, 58.0), What::Drag(D_DIAL, Axis::Any));
    }
    fn draw_adjust(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let sel = self.adj_x.to.round().clamp(0.0, (N_ADJ - 1) as f32) as usize;
        let info = |i: usize| if i == 0 { ("wand_stars", tr("Auto", "Otomatis")) } else { let n = Adj::ALL[i - 1].info(); (n.0, tr(n.1, n.2)) };
        a.ui.cv.label(info(sel).1, s.cx(), y + 10.0, 14.0, 600, Color::WHITE, Align::Center);
        a.ui.hit(rect(0.0, y + 22.0, s.w, 66.0), What::Drag(D_LOOK, Axis::H));
        for i in 0..N_ADJ {
            let d = i as f32 - self.adj_x.x;
            let x = s.cx() + d * PITCH;
            if !(-40.0..s.w + 40.0).contains(&x) {
                continue;
            }
            let v = if i == 0 { self.recipe.auto } else { self.recipe.adj[i - 1] };
            let act = Act::Ed(Ed::Adj(i));
            let rad = 24.0 + 1.5 * (1.0 - d.abs()).max(0.0) + a.ui.held(&act) * 2.0;
            let cy = y + 55.0;
            a.ui.cv.rrect(rect(x - rad, cy - rad, rad * 2.0, rad * 2.0), rad, Color::WHITE.a(0.09));
            a.ui.cv.ring(x, cy, rad, 2.2, 1.0, Color::WHITE.a(0.16));
            if v > 0.0 {
                a.ui.cv.ring(x, cy, rad, 2.2, v.min(1.0), YELLOW);
            } else if v < 0.0 {
                // Negative values run the other way round.
                a.ui.cv.save();
                a.ui.cv.ring(x, cy, rad, 2.2, 1.0, Color::WHITE);
                a.ui.cv.ring(x, cy, rad, 2.2, 1.0 + v.max(-1.0), Color::hex(0x3c3c3e));
                a.ui.cv.restore();
            }
            let c = if v != 0.0 { YELLOW } else { Color::WHITE };
            if i == sel && v != 0.0 {
                a.ui.cv.label(&format!("{:.0}", v * 100.0), x, cy, 17.0, 600, c, Align::Center);
            } else {
                a.ui.cv.icon(info(i).0, x, cy, 21.0, c);
            }
            a.ui.tap(rect(x - PITCH / 2.0, cy - 30.0, PITCH, 60.0), act);
        }
        self.draw_dial(a, y + 118.0);
    }
    fn draw_looks(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let sel = self.look_x.to.round() as usize;
        let k = if sel == 0 { look::NEUTRAL } else { look::LOOKS[sel - 1] };
        let group = match k.group {
            _ if sel == 0 => "",
            look::Group::Style => tr("Style", "Gaya"),
            look::Group::Classic => tr("Classic", "Klasik"),
            look::Group::Film => "Film",
        };
        let amount = if sel == 0 { String::new() } else { format!("  {:.0}", self.recipe.look_amount * 100.0) };
        let title = format!("{}{amount}", tr(k.name.0, k.name.1));
        a.ui.cv.label(&title, s.cx(), y + 10.0, 14.5, 700, Color::WHITE, Align::Center);
        a.ui.cv.label(group, 20.0, y + 10.0, 12.0, 600, Color::WHITE.a(0.5), Align::Left);
        // Tone and colour pad.
        let pad_on = self.pad || self.recipe.tone != 0.0 || self.recipe.color != 0.0;
        let act = Act::Ed(Ed::Pad);
        let pr = rect(s.w - 58.0, y - 6.0, 42.0, 32.0);
        a.ui.cv.rrect(pr, 12.0, Color::WHITE.a(if self.pad { 0.28 } else { 0.12 }));
        a.ui.cv.icon("square_grid_3x2", pr.cx(), pr.cy(), 17.0, if pad_on { YELLOW } else { Color::WHITE });
        a.ui.tap(pr.inset(-6.0), act);
        a.ui.hit(rect(0.0, y + 26.0, s.w, TILE + 6.0), What::Drag(D_LOOK, Axis::H));
        let asp = self.m.aspect();
        for i in 0..=look::LOOKS.len() {
            let d = i as f32 - self.look_x.x;
            let x = s.cx() + d * (TILE + 8.0);
            if !(-60.0..s.w + 60.0).contains(&x) {
                continue;
            }
            let near = (1.0 - d.abs()).max(0.0);
            let e = TILE / 2.0 + 2.0 * near;
            let r = rect(x - e, y + 28.0 + TILE / 2.0 - e, e * 2.0, e * 2.0);
            match self.looks.get(i) {
                Some(t) => {
                    let mut rec = Recipe { look: if i == 0 { String::new() } else { look::LOOKS[i - 1].id.into() }, ..Default::default() };
                    rec.adj = self.recipe.adj;
                    let mut p = rec.params(t.w as f32, t.h as f32);
                    let uv = uv_crop(asp, &r);
                    p.h = [[uv[2] - uv[0], 0.0, uv[0]], [0.0, uv[3] - uv[1], uv[1]], [0.0, 0.0, 1.0]];
                    (p.grain, p.definition, p.sharpness, p.noise) = (0.0, 0.0, 0.0, 0.0);
                    a.ui.cv.photo(t, r, 16.0, &p);
                }
                None => a.ui.cv.rrect(r, 16.0, Color::WHITE.a(0.08)),
            }
            if i == sel {
                a.ui.cv.border(r.inset(-3.5), 19.5, Color::WHITE.a(0.0), 2.2, if i == 0 { Color::WHITE } else { YELLOW });
            }
            a.ui.tap(rect(x - TILE / 2.0 - 4.0, r.y, TILE + 8.0, TILE), Act::Ed(Ed::Look(i)));
        }
        if sel > 0 {
            self.draw_dial(a, y + 132.0);
        }
        if self.pad {
            let r = self.pad_rect(a);
            let mut g = a.ui.pane(r, 30.0);
            g.blur = 3.2;
            a.ui.cv.glass(g);
            let n = 9;
            let (kx, ky) = (self.recipe.color, -self.recipe.tone);
            for i in 0..n * n {
                let (u, v) = ((i % n) as f32 / (n - 1) as f32 * 2.0 - 1.0, (i / n) as f32 / (n - 1) as f32 * 2.0 - 1.0);
                let q = (1.0 - (u - kx).hypot(v - ky) * 1.1).max(0.0);
                let d = 2.4 + 3.4 * q;
                a.ui.cv.rrect(rect(r.cx() + u * (r.w / 2.0 - 16.0) - d / 2.0, r.cy() + v * (r.h / 2.0 - 16.0) - d / 2.0, d, d), d / 2.0, Color::WHITE.a(0.30 + 0.5 * q));
            }
            let (x, yk) = (r.cx() + kx * (r.w / 2.0 - 16.0), r.cy() + ky * (r.h / 2.0 - 16.0));
            a.ui.cv.shadow(rect(x - 12.0, yk - 12.0, 24.0, 24.0), 12.0, 5.0, Color::BLACK.a(0.35));
            a.ui.cv.rrect(rect(x - 12.0, yk - 12.0, 24.0, 24.0), 12.0, Color::WHITE);
            let val = format!("{} {:.0}   {} {:.0}", tr("Tone", "Nada"), self.recipe.tone * 100.0, tr("Color", "Warna"), self.recipe.color * 100.0);
            let w = a.ui.cv.measure(&val, 12.5, 600) + 24.0;
            a.ui.cv.rrect(rect(r.cx() - w / 2.0, r.y - 34.0, w, 26.0), 13.0, Color::BLACK.a(0.5));
            a.ui.cv.label(&val, r.cx(), r.y - 21.0, 12.5, 600, Color::WHITE, Align::Center);
            a.ui.hit(r.inset(-8.0), What::Drag(D_PAD, Axis::Any));
        }
    }
    fn draw_crop(&mut self, a: &mut App, area: Rect) {
        let s = a.ui.cv.screen();
        let f = self.frame;
        let calm = 1.0 - self.grid.t() * 0.35;
        let c = Color::BLACK.a(0.72 * calm);
        let (t, b) = (area.y - 60.0, area.bottom() + 30.0);
        a.ui.cv.fill(rect(0.0, t, s.w, f.y - t), c);
        a.ui.cv.fill(rect(0.0, f.bottom(), s.w, b - f.bottom()), c);
        a.ui.cv.fill(rect(0.0, f.y, f.x, f.h), c);
        a.ui.cv.fill(rect(f.right(), f.y, s.w - f.right(), f.h), c);
        let g = self.grid.t();
        if g > 0.01 {
            let n = if self.grab.is_none() && a.touch.mode == Mode::Drag(D_DIAL) { 9 } else { 3 };
            for i in 1..n {
                let k = i as f32 / n as f32;
                a.ui.cv.fill(rect(f.x + f.w * k - 0.3, f.y, 0.6, f.h), Color::WHITE.a(0.55 * g));
                a.ui.cv.fill(rect(f.x, f.y + f.h * k - 0.3, f.w, 0.6), Color::WHITE.a(0.55 * g));
            }
        }
        a.ui.cv.border(f, 0.0, Color::WHITE.a(0.0), 1.0, Color::WHITE.a(0.9));
        let w = Color::WHITE;
        for (x, dx) in [(f.x - 3.0, 1.0), (f.right() + 3.0, -1.0)] {
            for (y, dy) in [(f.y - 3.0, 1.0f32), (f.bottom() + 3.0, -1.0)] {
                let l = 22.0;
                a.ui.cv.fill(rect(if dx > 0.0 { x } else { x - l }, if dy > 0.0 { y } else { y - 3.0 }, l, 3.0), w);
                a.ui.cv.fill(rect(if dx > 0.0 { x } else { x - 3.0 }, if dy > 0.0 { y } else { y - l }, 3.0, l), w);
            }
            a.ui.cv.fill(rect(if dx > 0.0 { x } else { x - 3.0 }, f.cy() - 11.0, 3.0, 22.0), w);
        }
        for y in [f.y - 3.0, f.bottom()] {
            a.ui.cv.fill(rect(f.cx() - 11.0, y, 22.0, 3.0), w);
        }
    }
    fn draw_crop_tools(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let w = Color::WHITE;
        let left = [("rotate_left", Act::Ed(Ed::Turn)), ("arrow_left_right", Act::Ed(Ed::Flip))];
        let right = [("crop", Act::Menu(M::Aspect)), ("viewfinder", Act::Menu(M::Extend))];
        for (i, (icon, act)) in left.into_iter().enumerate() {
            a.ui.round_icon(38.0 + 50.0 * i as f32, y + 16.0, 42.0, icon, 20.0, w, act);
        }
        for (i, (icon, act)) in right.into_iter().enumerate() {
            let c = if i == 0 && self.aspect != 0.0 { YELLOW } else { w };
            a.ui.round_icon(s.w - 38.0 - 50.0 * i as f32, y + 16.0, 42.0, icon, 20.0, c, act);
        }
        let c = self.recipe.crop;
        let vals = [c.angle, c.vert * 45.0, c.horz * 45.0];
        for (i, (icon, en, id)) in [("rotate_right", "Straighten", "Luruskan"), ("skew", "Vertical", "Vertikal"), ("perspective", "Horizontal", "Horizontal")].into_iter().enumerate() {
            let x = s.cx() + (i as f32 - 1.0) * PITCH;
            let on = i == self.dial;
            let act = Act::Ed(Ed::Dial(i));
            let cy = y + 62.0;
            a.ui.cv.rrect(rect(x - 21.0, cy - 21.0, 42.0, 42.0), 21.0, w.a(if on { 0.18 } else { 0.08 }));
            let col = if vals[i] != 0.0 { YELLOW } else { w };
            if on && vals[i] != 0.0 {
                a.ui.cv.label(&format!("{:.0}", vals[i]), x, cy, 15.0, 600, col, Align::Center);
            } else {
                a.ui.cv.icon(icon, x, cy, 19.0, col);
            }
            if on {
                a.ui.cv.label(tr(en, id), s.cx(), y + 16.0, 13.5, 600, w, Align::Center);
            }
            a.ui.tap(rect(x - 30.0, cy - 26.0, 60.0, 52.0), act);
        }
        self.draw_dial(a, y + 118.0);
    }
    fn draw_tools(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let w = Color::WHITE;
        let step = (s.w - 24.0) / TOOLS.len() as f32;
        for (i, (icon, en, id)) in TOOLS.into_iter().enumerate() {
            let x = 12.0 + step * (i as f32 + 0.5);
            let act = Act::Ed(Ed::Pick(i));
            let on = self.pick == i;
            let used = match i {
                T_PORTRAIT => self.recipe.blur > 0.0,
                T_ENHANCE => self.recipe.auto > 0.0,
                _ => false,
            };
            let rad = 23.0 + a.ui.held(&act) * 2.0;
            a.ui.cv.rrect(rect(x - rad, y + 18.0 - rad, rad * 2.0, rad * 2.0), rad, w.a(if on { 0.24 } else { 0.09 }));
            a.ui.cv.icon(icon, x, y + 18.0, 21.0, if used || on { YELLOW } else { w });
            a.ui.cv.label_max(tr(en, id), x, y + 52.0, 11.0, 600, if on { w } else { w.a(0.6) }, Align::Center, step - 4.0);
            a.ui.tap(rect(x - step / 2.0, y - 8.0, step, 68.0), act);
        }
        let busy = self.healing.is_some();
        let hint = match self.pick {
            _ if busy => tr("Painting new parts…", "Melukis bagian baru…"),
            _ if self.measuring => tr("Reading depth…", "Membaca kedalaman…"),
            T_CLEAN => tr("Brush over or circle what should go", "Usap atau lingkari yang ingin dihapus"),
            T_EXTEND => tr("Paint more scene around the photo", "Lukis lanjutan pemandangan di sekeliling foto"),
            T_REFRAME => tr("Drag to move the camera, pinch to move closer", "Geser untuk memindah kamera, cubit untuk mendekat"),
            T_PORTRAIT => tr("Tap what should be sharp", "Ketuk bagian yang ingin tajam"),
            _ => if self.recipe.auto > 0.0 { tr("Enhanced", "Sudah ditingkatkan") } else { tr("Tap Enhance again to apply", "Ketuk Tingkatkan lagi untuk memakai") },
        };
        a.ui.cv.label_max(hint, s.cx(), y + 78.0, 13.0, 500, w.a(0.72), Align::Center, s.w - 32.0);
        let cy = y + 121.0;
        let pills: Vec<(&str, Ed, bool)> = match self.pick {
            T_EXTEND => vec![(tr("All Sides", "Semua Sisi"), Ed::Extend(0), !busy), (tr("Wider", "Lebih Lebar"), Ed::Extend(1), !busy), (tr("Taller", "Lebih Tinggi"), Ed::Extend(2), !busy)],
            T_REFRAME => vec![(tr("Reset", "Atur Ulang"), Ed::Recenter, self.moved() && !busy), (tr("Reframe", "Bingkai Ulang"), Ed::Reframe, self.moved() && !busy)],
            _ => vec![],
        };
        let pw = 112.0;
        let x0 = s.cx() - (pills.len() as f32 * (pw + 8.0) - 8.0) / 2.0;
        for (i, (text, act, on)) in pills.into_iter().enumerate() {
            let strong = act == Ed::Reframe && on;
            let act = Act::Ed(act);
            let r = rect(x0 + i as f32 * (pw + 8.0), cy - 19.0, pw, 38.0).inset(-a.ui.held(&act) * 2.0);
            a.ui.cv.rrect(r, r.h / 2.0, if strong { YELLOW } else { w.a(0.13) });
            a.ui.cv.label_max(text, r.cx(), r.cy(), 14.0, 600, if strong { Color::BLACK } else if on { w } else { w.a(0.35) }, Align::Center, pw - 14.0);
            if on {
                a.ui.tap(r, act);
            }
        }
        match self.pick {
            T_CLEAN => self.draw_sizes(a, s.cx() - 60.0, 60.0, cy),
            T_PORTRAIT => {
                self.draw_dial(a, cy + 4.0);
                // The matching lens: f/16 is all sharp, f/1.4 is soft.
                let f = 16.0 * (1.4f32 / 16.0).powf(self.recipe.blur);
                a.ui.cv.label(&if f < 10.0 { format!("ƒ{f:.1}") } else { format!("ƒ{f:.0}") }, 26.0, cy + 4.0, 15.0, 600, if self.recipe.blur > 0.0 { YELLOW } else { w.a(0.6) }, Align::Left);
                if let Some((x, fy, t0)) = self.focus_at {
                    let k = ((a.ui.time - t0) / 1.1) as f32;
                    if k < 1.0 {
                        let e = 34.0 + 14.0 * (1.0 - ease(k * 4.0));
                        a.ui.cv.border(rect(x - e, fy - e, e * 2.0, e * 2.0), 8.0, w.a(0.0), 1.6, YELLOW.a((1.0 - k) * 2.0));
                        a.ui.busy = true;
                    } else {
                        self.focus_at = None;
                    }
                }
            }
            _ => {}
        }
    }
    fn draw_sizes(&mut self, a: &mut App, wx: f32, gap: f32, by: f32) {
        let w = Color::WHITE;
        for i in 0..3u8 {
            let x = wx + i as f32 * gap;
            let on = self.width == i;
            let d = [8.0, 14.0, 22.0][i as usize];
            a.ui.cv.rrect(rect(x - 22.0, by - 22.0, 44.0, 44.0), 22.0, w.a(if on { 0.24 } else { 0.08 }));
            a.ui.cv.rrect(rect(x - d / 2.0, by - d / 2.0, d, d), d / 2.0, if on { YELLOW } else { w });
            a.ui.tap(rect(x - 25.0, by - 26.0, 50.0, 52.0), Act::Ed(Ed::Width(i)));
        }
    }
    fn draw_brushes(&mut self, a: &mut App) {
        let s = a.ui.cv.screen();
        let y = self.panel_top(a);
        let w = Color::WHITE;
        let by = y + 34.0;
        {
            for (i, icon) in ["pencil_outline", "paintbrush_fill", "pencil"].into_iter().enumerate() {
                let x = 46.0 + i as f32 * 52.0;
                let on = self.tool == i as u8;
                a.ui.cv.rrect(rect(x - 22.0, by - 22.0, 44.0, 44.0), 22.0, w.a(if on { 0.24 } else { 0.08 }));
                a.ui.cv.icon(icon, x, by, 22.0, if on { YELLOW } else { w });
                a.ui.tap(rect(x - 26.0, by - 26.0, 52.0, 52.0), Act::Ed(Ed::Tool(i as u8)));
            }
        }
        self.draw_sizes(a, s.w - 166.0, 50.0, by);
        {
            let n = INKS.len() as f32;
            let gap = (s.w - 60.0) / n;
            for (i, c) in INKS.into_iter().enumerate() {
                let x = 30.0 + gap * (i as f32 + 0.5);
                let cy = y + 100.0;
                let on = self.ink == i as u32;
                if on {
                    a.ui.cv.border(rect(x - 19.0, cy - 19.0, 38.0, 38.0), 19.0, w.a(0.0), 2.5, w);
                }
                a.ui.cv.border(rect(x - 14.0, cy - 14.0, 28.0, 28.0), 14.0, Color::hex(c), 0.8, w.a(0.35));
                a.ui.tap(rect(x - gap / 2.0, cy - 24.0, gap, 48.0), Act::Ed(Ed::Ink(i as u32)));
            }
        }
    }
}
