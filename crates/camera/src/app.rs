//! State of the camera app: settings, touches, and what happens when the shutter is pressed.
use crate::config::{self, Bad, Config, Found, Kind as Which, Tune};
use crate::eyes::{Eyes, Keep};
use crate::feed::Feed;
use crate::flow::{self, Motion, Still};
use crate::iris::Iris;
use crate::lens::{self, Zoom};
use crate::finish;
use crate::rig::*;
use crate::series::{Kind, Series};
use crate::sphere::{self, Sphere};
use crate::still::{Cut, Pano};
use crate::work::{Done, Job, With, Worker};
use lumina::edit::{Adj, Recipe};
use lumina::edit::look::{LOOKS, Look};
use lumina::gfx::*;
use lumina::platform::Haptic;
use lumina::ui::{Phase, Spring, Tracker};
use lumina::util::tr;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize, Hash)]
pub enum Tool {
    Flash,
    Live,
    Timer,
    Exposure,
    Styles,
    Aspect,
    Night,
    Format,
    Grid,
    Level,
    Size,
    Steady,
    Depth,
    Settings,
    Classic,
    Hdr,
    Shadows,
    Warmth,
    Motion,
    /// Set by hand: how sensitive, how long, how far.
    Iso,
    Shutter,
    Focus,
    /// How photos made of raw ones are finished.
    Sharp,
    Smooth,
    Contrast,
    Vivid,
    /// A slow, calm sweep over a place, at half the speed.
    Glide,
    /// Every photosite by itself: 50 megapixels instead of 12.
    Whole,
    /// Two photos by two people become one of all.
    AddMe,
}
#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub flash: Flash,
    pub live: bool,
    /// 0: 4:3, 1: 16:9, 2: square.
    pub aspect: u8,
    pub timer: u8,
    pub night: bool,
    pub raw: bool,
    pub grid: bool,
    pub level: bool,
    pub codes: bool,
    pub mirror: bool,
    pub sound: bool,
    pub steady: bool,
    pub keep: bool,
    pub mode: Mode,
    pub film: Film,
    pub slow: Film,
    pub photo: usize,
    pub depth: f32,
    pub look: String,
    pub tone: f32,
    pub color: f32,
    pub amount: f32,
    pub pins: Vec<Tool>,
    pub film_pins: Vec<Tool>,
    /// The shutter closes over the picture with blades, as it did in iOS 6.
    pub classic: bool,
    /// Photos made of several raw ones: 0 not, 1 as many as the light asks for, 2 more.
    pub hdr: u8,
    /// Light beyond white, for screens that have it.
    pub ultra: bool,
    pub sharp: f32,
    pub smooth: f32,
    pub contrast: f32,
    /// How much stronger and warmer the colours of photos are than they were; films stay as they are.
    pub vivid: f32,
    pub warm: f32,
    /// Name of the config in use, if any, and the profile chosen in it instead of its own.
    pub config: String,
    pub profile: Option<u32>,
    /// 50 MP may use root to change what the camera driver offers to apps, until the phone restarts.
    pub deep: bool,
    /// Also its corrections for the colours of the sensor it was made for.
    pub sensor: bool,
    /// Which arrangement of the screen the pins were chosen for; 0 before there were several.
    #[serde(default)]
    pub layout: u8,
}
const LAYOUT: u8 = 2;
impl Prefs {
    /// Settings kept by an earlier version, brought up to this one.
    fn read(d: &[u8]) -> Option<Self> {
        let mut p: Prefs = serde_json::from_slice(d).ok()?;
        if p.layout < LAYOUT {
            let new = Prefs::default();
            if p.layout < 1 {
                (p.pins, p.film_pins) = (new.pins, new.film_pins);
            }
            // Since the most is no longer slow it is the usual; off stays off.
            if p.hdr == 1 {
                p.hdr = new.hdr;
            }
            p.layout = new.layout;
        }
        Some(p)
    }
}
/// How strong and how warm photos made of raw ones are at first. The camera's own pictures, and so
/// the preview, have about as much of both already: there only what the owner changed is added.
const VIVID: f32 = 0.21;
const WARM: f32 = 0.10;
/// Every photosite by itself has little room for bright places, so these photos are taken this many
/// stops darker, and made brighter again afterwards.
const ROOM: f32 = 0.5;
impl Default for Prefs {
    fn default() -> Self {
        Prefs {
            flash: Flash::Auto,
            live: false,
            aspect: 0,
            timer: 0,
            night: true,
            raw: false,
            grid: false,
            level: true,
            codes: true,
            mirror: true,
            sound: true,
            steady: true,
            keep: false,
            mode: Mode::Photo,
            film: Film { w: 3840, h: 2160, fps: 60 },
            slow: Film { w: 1920, h: 1080, fps: 240 },
            photo: 0,
            depth: 0.6,
            look: String::new(),
            tone: 0.0,
            color: 0.0,
            amount: 1.0,
            pins: vec![Tool::Format, Tool::Flash, Tool::Live, Tool::Night],
            film_pins: vec![Tool::Size, Tool::Flash],
            classic: false,
            hdr: 2,
            ultra: true,
            sharp: 0.0,
            smooth: 0.0,
            contrast: 0.0,
            vivid: VIVID,
            warm: WARM,
            config: String::new(),
            profile: None,
            deep: false,
            sensor: false,
            layout: LAYOUT,
        }
    }
}

fn tunes(c: Option<&Config>, profile: Option<u32>, sensor: bool) -> [Tune; 3] {
    [Which::Main, Which::Wide, Which::Front].map(|k| c.map_or(Tune::default(), |c| c.tune(k, profile, sensor).0))
}
/// Where the config in use is kept.
const CONFIG: &str = "config";
/// What a row of the list of configs does.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Pick {
    No,
    Profile,
    Sensor,
    Off,
    Ask,
    File(usize),
}
/// A row of the sheet: its name, a value, a switch; with neither of these it is a heading.
pub(crate) type Row = (String, Option<String>, Option<bool>);

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Flip,
    Gallery,
    Panel,
    PanelBack,
    PanelEdit,
    PanelReset,
    Tool(Tool),
    /// One choice of the tool that is open.
    Choice(Tool, usize),
    Look(usize),
    Code,
    Settings(bool),
    Row(usize),
    /// The list of configs in place of the settings.
    Shelf(bool),
    Still,
    Pause,
    Unlock,
    Nothing,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Slider {
    Exposure,
    /// The value of a tool that has just one.
    Of(Tool),
    Tone,
    Depth,
    Looks,
    Sheet,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zone {
    Act(Act),
    Zoom,
    Shutter,
    Modes,
    Slide(Slider),
    View,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Hand {
    Act(Act, Rect),
    /// The stop under the finger, and whether the wheel is out.
    Zoom { stop: Option<f32>, open: bool },
    Shutter { film: bool, burst: bool, locked: bool },
    /// The shutter of the classic mode did its work at the touch.
    Done,
    Modes { base: f32, moved: bool },
    Slide(Slider, f32),
    View { kind: View },
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum View {
    Fresh,
    Modes,
    Panel,
    Sun(f32),
    Held,
}
pub(crate) struct Touch {
    pub hand: Hand,
    pub id: i32,
    pub x0: f32,
    pub y0: f32,
    pub x: f32,
    pub y: f32,
    /// The first frame that knew of it: time only counts while the finger is seen to rest.
    pub t0: f64,
    pub track: Tracker,
}
pub(crate) struct Focus {
    pub x: f32,
    pub y: f32,
    pub born: f64,
    pub used: f64,
    pub n: u32,
}
/// A preview picture on the graphics chip and the zoom it was taken with.
pub(crate) struct Shown {
    pub tex: Arc<Tex>,
    pub zoom: f32,
    /// How the view moved since it was taken.
    pub moved: Motion,
}

/// How far "Add Me" is.
#[derive(Clone, Default)]
pub(crate) enum Add {
    #[default]
    Off,
    First,
    /// The first photo, and as it is laid over the view.
    Second(Arc<lumina::gfx::Image>, Arc<Tex>),
}
impl PartialEq for Add {
    fn eq(&self, o: &Self) -> bool {
        std::mem::discriminant(self) == std::mem::discriminant(o)
    }
}
/// The shortest time on the ruler, and the steps of the one for the distance.
const QUICK: f32 = 1.0 / 8000.0;
const FAR: i32 = 21;
/// Between the marks of the rulers for settings by hand.
pub(crate) const STEP: f32 = 12.0;

pub struct App {
    pub gpu: Renderer,
    pub cv: Canvas,
    pub rig: Box<dyn Rig>,
    pub prefs: Prefs,
    pub(crate) store: Arc<dyn Store>,
    pub(crate) lenses: Vec<Lens>,
    pub(crate) lens: usize,
    pub(crate) front: bool,
    pub(crate) mode: Mode,
    pub zoom: Zoom,
    /// How far (in doublings) the screen is behind `zoom` because no picture shows that much yet,
    /// and the speed of that.
    behind: (f32, f32),
    /// When the phone came to lie level.
    pub(crate) level_at: f64,
    back_taken: bool,
    pub(crate) stops: Vec<f32>,
    feed: Feed,
    path: flow::Path,
    pub(crate) cur: Option<Shown>,
    /// The picture on the other side of the moment, seen where `cur` leaves the edges bare.
    pub(crate) under: Option<Shown>,
    pub(crate) old: Option<Shown>,
    pub(crate) fade: Spring,
    serial: u32,
    pub(crate) small: Option<Image>,
    pub(crate) tuned: Option<Arc<PhotoTex>>,
    pub(crate) veil: Spring,
    pub(crate) veil_tex: Option<Arc<Tex>>,
    veil_since: f64,
    pub(crate) looks: HashMap<String, wgpu::TextureView>,
    // -- motion
    pub(crate) view_y: Spring,
    pub(crate) view_h: Spring,
    pub(crate) wheel: Spring,
    pub(crate) wheel_until: f64,
    pub(crate) mode_x: Spring,
    pub(crate) mode_open: Spring,
    pub(crate) mode_until: f64,
    pub(crate) panel: Spring,
    pub(crate) tool: Option<Tool>,
    pub(crate) tool_in: Spring,
    pub(crate) editing: bool,
    pub(crate) sheet: Spring,
    pub(crate) sheet_y: f32,
    /// The sheet shows configs instead of settings.
    pub(crate) shelf: bool,
    pub(crate) found: Option<Vec<Found>>,
    finding: Option<std::sync::mpsc::Receiver<Vec<Found>>>,
    config: Option<Config>,
    /// What it asks of the main lens, the wide one and the front.
    tunes: [Tune; 3],
    pub(crate) sheet_span: f32,
    pub(crate) looks_x: f32,
    pub(crate) looks_span: f32,
    pub(crate) press: Spring,
    pub(crate) rolling: Spring,
    pub(crate) blink: Spring,
    pub(crate) iris: Iris,
    /// Pictures of the classic mode whose sensor time was not reported yet: they had their sound.
    quiet: u32,
    /// The owner of the phone asked for less motion.
    calm: bool,
    /// The picture reaches beneath the controls, which then are of glass.
    pub(crate) over: bool,
    /// Height of the tool page that is or was open.
    pub(crate) page: f32,
    pub(crate) spin: Spring,
    pub(crate) tilt: Spring,
    pub(crate) thumb_in: Spring,
    pub(crate) pressed: Option<Act>,
    // -- state
    pub turn: i32,
    pub(crate) level: Option<f32>,
    was_level: bool,
    pub(crate) ev: f32,
    /// How much the dark parts are lifted, -1 to 1.
    pub(crate) shadows: f32,
    /// ISO, time and distance set by hand, in steps of the ruler; 0 is automatic.
    pub(crate) pro: [f32; 3],
    /// The light (ISO × seconds) and the brightness on screen when the camera last chose itself.
    metered: (f32, f32),
    pub(crate) glide: bool,
    pub(crate) add: Add,
    /// For the next photos: 0 as always, 1 traces of what moves, 2 the phone follows something,
    /// 3 the sky at night.
    pub(crate) motion: u8,
    /// Every photosite by itself is wished for; see [`App::whole_on`].
    pub(crate) whole: bool,
    /// How fast the view moves, in heights a second, and since when it stands still.
    drift: f32,
    rest: f64,
    pull: [f32; 3],
    /// The part of the view that is white.
    clipped: f32,
    /// How bright it is on the whole.
    mean: f32,
    /// The series on its way.
    pub(crate) going: Option<Series>,
    pub(crate) focus: Option<Focus>,
    pub(crate) lock: bool,
    pub(crate) recording: bool,
    pub(crate) paused: bool,
    pub(crate) since: f64,
    pub(crate) length: f64,
    pub(crate) torch: bool,
    asked: bool,
    quick: Option<Mode>,
    pub(crate) countdown: Option<f64>,
    ticked: i32,
    pub(crate) busy: Option<(f64, f32)>,
    pub(crate) burst: u32,
    waiting: u32,
    pub(crate) saving: u32,
    pub(crate) pano: Option<Arc<std::sync::Mutex<Pano>>>,
    pub(crate) sphere: Option<Arc<std::sync::Mutex<Sphere>>>,
    /// How the phone was held for the picture of it that is due.
    due: Option<sphere::M3>,
    pub(crate) thumb: Option<Arc<Tex>>,
    last_uri: Option<String>,
    pub(crate) toast: Option<(String, f64)>,
    pub(crate) hits: Vec<(Rect, Zone)>,
    pub(crate) touch: Option<Touch>,
    second: Option<(i32, f32, f32)>,
    pinch: Option<f32>,
    pub(crate) view: Rect,
    /// Where the whole preview picture lies, beyond the edges of `view` too.
    pub(crate) picture: Rect,
    pub(crate) now: f64,
    pub(crate) on: bool,
    worker: Worker,
    eyes: Arc<Eyes>,
}

/// The names of the modes as they stand in the pill.
pub(crate) fn mode_name(m: Mode) -> &'static str {
    match m {
        Mode::TimeLapse => tr("TIME-LAPSE", "SELANG WAKTU"),
        Mode::SloMo => tr("SLO-MO", "SLO-MO"),
        Mode::Video => tr("VIDEO", "VIDEO"),
        Mode::Photo => tr("PHOTO", "FOTO"),
        Mode::Portrait => tr("PORTRAIT", "POTRET"),
        Mode::Pano => tr("PANO", "PANO"),
        Mode::Sphere => "SPHERE",
    }
}

impl App {
    pub fn new(gpu: Renderer, rig: Box<dyn Rig>, fonts: &[&str]) -> Self {
        let store = rig.store();
        let prefs: Prefs = store.load("prefs").and_then(|d| Prefs::read(&d)).unwrap_or_default();
        let mode = if prefs.keep { prefs.mode } else { Mode::Photo };
        let config = (!prefs.config.is_empty()).then(|| store.load(CONFIG).and_then(|d| Config::read(&d).ok())).flatten();
        let tunes = tunes(config.as_ref(), prefs.profile, prefs.sensor);
        let s = Spring::new;
        let last = crate::work::last(&*store);
        let dev = gpu.dev.clone();
        let mut a = App {
            feed: Feed::new(&gpu.dev),
            cv: Canvas::new(fonts),
            worker: Worker::new(dev, store.clone()),
            eyes: Arc::new(Eyes::new(store.clone())),
            thumb: last.as_ref().map(|l| gpu.dev.upload_mips(&l.0, 4)),
            last_uri: last.map(|l| l.1),
            gpu,
            rig,
            prefs,
            store,
            lenses: vec![],
            lens: 0,
            front: false,
            mode,
            zoom: Zoom::new((1.0, 1.0)),
            behind: (0.0, 0.0),
            level_at: 0.0,
            back_taken: false,
            stops: vec![1.0],
            path: Default::default(),
            under: None,
            cur: None,
            old: None,
            fade: s(0.0, 0.28, 1.0),
            serial: 0,
            small: None,
            tuned: None,
            veil: s(1.0, 0.34, 1.0),
            veil_tex: None,
            veil_since: 0.0,
            looks: HashMap::new(),
            view_y: s(0.0, 0.42, 0.95),
            view_h: s(0.0, 0.42, 0.95),
            wheel: s(0.0, 0.34, 0.9),
            wheel_until: 0.0,
            mode_x: s(MODES.iter().position(|m| *m == mode).unwrap_or(3) as f32, 0.38, 0.86),
            mode_open: s(0.0, 0.4, 0.9),
            mode_until: 0.0,
            panel: s(0.0, 0.4, 0.86),
            tool: None,
            tool_in: s(0.0, 0.36, 0.95),
            editing: false,
            sheet: s(0.0, 0.45, 1.0),
            sheet_y: 0.0,
            shelf: false,
            found: None,
            finding: None,
            tunes,
            config,
            sheet_span: 0.0,
            looks_x: 0.0,
            looks_span: 0.0,
            press: s(0.0, 0.26, 0.72),
            rolling: s(0.0, 0.36, 0.82),
            blink: s(0.0, 0.16, 1.0),
            iris: Iris::default(),
            quiet: 0,
            calm: false,
            over: false,
            page: 0.0,
            spin: s(0.0, 0.42, 0.85),
            tilt: s(0.0, 0.12, 1.0),
            thumb_in: s(1.0, 0.4, 0.62),
            pressed: None,
            turn: 0,
            level: None,
            was_level: false,
            ev: 0.0,
            shadows: 0.0,
            pro: [0.0; 3],
            metered: (0.0, 0.0),
            glide: false,
            add: Add::Off,
            motion: 0,
            whole: false,
            drift: 0.0,
            rest: 0.0,
            pull: [0.0; 3],
            clipped: 0.0,
            mean: 0.0,
            going: None,
            focus: None,
            lock: false,
            recording: false,
            paused: false,
            since: 0.0,
            length: 0.0,
            torch: false,
            asked: false,
            quick: None,
            countdown: None,
            ticked: 0,
            busy: None,
            burst: 0,
            waiting: 0,
            saving: 0,
            pano: None,
            sphere: None,
            due: None,
            toast: None,
            hits: vec![],
            touch: None,
            second: None,
            pinch: None,
            view: Rect::default(),
            picture: Rect::default(),
            now: 0.0,
            on: true,
        };
        a.meet();
        a
    }
    /// Learns which lenses there are, also after the owner allowed the camera.
    pub fn meet(&mut self) {
        self.lenses = self.rig.lenses();
        self.sides();
    }
    fn sides(&mut self) {
        self.stops = lens::stops(&self.lenses, self.front, self.quick_film());
        self.lens = lens::pick(&self.lenses, self.front, 1.0, self.lens);
        self.zoom.limits(self.reach());
        self.zoom.jump(1.0);
    }
    pub(crate) fn reach(&self) -> (f32, f32) {
        lens::range(&self.lenses, self.front, self.quick_film())
    }
    pub(crate) fn quick_film(&self) -> bool {
        self.mode.films() && self.mode != Mode::TimeLapse && self.film().fps > 30
    }
    pub(crate) fn lens_now(&self) -> Option<&Lens> {
        self.lenses.get(self.lens)
    }
    fn keep(&self) {
        if let Ok(d) = serde_json::to_vec(&self.prefs) {
            self.store.keep("prefs", &d);
        }
    }
    pub fn active(&mut self, on: bool) {
        self.on = on;
        if on {
            self.calm = self.rig.calm();
            self.veil.snap(1.0);
            self.veil_since = self.now;
            // The owner may come back from giving access.
            self.look_for_configs();
        } else {
            self.iris.stop();
            (self.press.to, self.pressed, self.quiet) = (0.0, None, 0);
            if self.recording {
                self.rig.send(Cmd::Record(false));
            }
            self.touch = None;
            self.countdown = None;
            self.keep();
        }
        let w = self.want();
        self.rig.want(&w);
    }
    /// Width by height of what gets saved, upright.
    pub(crate) fn aspect(&self) -> f32 {
        match (self.mode, self.prefs.aspect) {
            (m, _) if m.films() => 9.0 / 16.0,
            (Mode::Photo, 1) => 9.0 / 16.0,
            (Mode::Photo, 2) => 1.0,
            _ => 0.75,
        }
    }
    /// What this lens can really film, nearest to what was chosen.
    pub(crate) fn film(&self) -> Film {
        let Some(l) = self.lens_now() else { return self.prefs.film };
        let (want, all) = if self.mode == Mode::SloMo { (self.prefs.slow, &l.fast) } else { (self.prefs.film, &l.films) };
        let all = if all.is_empty() { &l.films } else { all };
        // Twice as many pictures as it is shown with.
        let want = if self.glides() { Film { fps: 60, ..want } } else { want };
        let far = |f: &&Film| (f.h.abs_diff(want.h) * 1000 + f.fps.abs_diff(want.fps), u32::MAX - f.fps);
        all.iter().min_by_key(far).copied().unwrap_or(want)
    }
    pub(crate) fn films(&self) -> Vec<Film> {
        let Some(l) = self.lens_now() else { return vec![] };
        if self.mode == Mode::SloMo && !l.fast.is_empty() { l.fast.clone() } else { l.films.clone() }
    }
    /// Whether the camera is to give every photosite by itself. It opens anew for that, so not
    /// while the zoom is on its way.
    pub(crate) fn whole_on(&self) -> bool {
        self.whole && self.mode == Mode::Photo && (self.zoom.now() - 1.0).abs() < 0.01 && self.lens_now().is_some_and(|l| l.whole.is_some())
    }
    pub(crate) fn set_whole(&mut self, on: bool) {
        self.whole = on;
        if on {
            (self.motion, self.add) = (0, Add::Off);
            self.zoom.go(1.0);
        }
        self.veil_on();
    }
    /// Whether what the sensor saw is saved as well.
    fn keeps(&self) -> bool {
        self.prefs.raw && !self.whole && self.mode == Mode::Photo && self.lens_now().is_some_and(|l| l.raw)
    }
    fn want(&self) -> Want {
        let film = self.film();
        let shown = self.zoom.now();
        // A film shows what the camera takes in, so there it has to be exact.
        let exact = self.recording || self.asked;
        let zoom = self.lens_now().map_or(shown, |l| lens::ask(l, &self.zoom, exact));
        Want {
            on: self.on && !self.lenses.is_empty(),
            lens: self.lens,
            mode: self.mode,
            film: if self.mode == Mode::TimeLapse { Film { fps: 30, ..film } } else { film },
            photo: self.prefs.photo,
            whole: self.whole_on(),
            deep: self.prefs.deep,
            raw: self.many() || self.keeps(),
            keep: self.keeps(),
            live: self.prefs.live && self.mode == Mode::Photo && !self.whole,
            steady: self.prefs.steady || self.glides(),
            zoom,
            ev: self.ev - if self.whole_on() { ROOM } else { 0.0 },
            flash: if self.night() > 0 { Flash::Off } else { self.prefs.flash },
            torch: self.torch && self.mode.films(),
            point: self.focus.as_ref().map(|f| { let p = self.picture; (((f.x - p.x) / p.w.max(1.0)).clamp(0.0, 1.0), ((f.y - p.y) / p.h.max(1.0)).clamp(0.0, 1.0), f.n) }),
            lock: self.lock,
            turn: self.turn,
            mirror: self.front && self.prefs.mirror,
            sound: true,
            hand: self.by_hand().filter(|_| self.mode != Mode::SloMo),
            focus: self.on_ruler(Tool::Focus),
            glide: self.glides(),
        }
    }
    /// Whether films are slowed for a calm sweep.
    pub(crate) fn glides(&self) -> bool {
        self.glide && self.mode == Mode::Video
    }
    /// How many exposures a night shot takes; 0 when it is bright enough.
    pub(crate) fn night(&self) -> u32 {
        let l = self.rig.light();
        let dark = l.iso * l.seconds;
        if self.mode != Mode::Photo || self.whole || self.by_hand().is_some() || !self.prefs.night || self.prefs.flash == Flash::On || dark < 60.0 { 0 } else if dark < 130.0 { 5 } else { 8 }
    }
    /// The exposures the next photo is made of, when it is made of raw ones.
    pub(crate) fn series(&self) -> Option<Series> {
        let l = self.lens_now()?;
        let s = l.sensor.filter(|_| self.many())?;
        // A wider view than the sensor's own comes from another one.
        if self.zoom.now() < l.base * 0.98 || self.prefs.flash == Flash::On {
            return None;
        }
        let light = self.rig.light();
        if light.iso <= 0.0 || light.seconds <= 0.0 {
            return None;
        }
        if let Some((iso, seconds)) = self.by_hand().filter(|_| !matches!(self.motion, 1 | 2)) {
            let frames = if seconds < 1.0 / 15.0 { 5 } else { ((0.6 / seconds) as u32).clamp(1, 6) };
            return Some(Series { frames, iso, seconds, kind: Kind::Day });
        }
        let still = self.now - self.rest > 1.5;
        Some(match self.motion {
            1 | 2 => Series::motion(&light, &s, self.motion == 2),
            3 => Series::stars(&light, &s, self.mean),
            _ if self.night() > 0 => Series::night(&light, &s, self.mean, self.drift, still),
            // While the last ones are still being worked on, one plain picture is quicker.
            _ if self.waiting + self.saving >= 3 => return None,
            _ => Series::day(&light, &s, self.clipped, self.prefs.hdr > 1),
        }.of(self.tune().frames))
    }
    /// How many steps the ruler of a setting by hand has, after "automatic".
    pub(crate) fn steps(&self, t: Tool) -> i32 {
        let Some(s) = self.lens_now().and_then(|l| l.sensor) else { return 0 };
        let third = |a: f32, b: f32| ((b / a).log2() * 3.0).floor() as i32 + 1;
        match t {
            Tool::Iso => third(s.iso.0, s.iso.1),
            Tool::Shutter => third(s.seconds.0.max(QUICK), s.seconds.1.min(30.0)),
            _ => FAR,
        }
    }
    pub(crate) fn on_ruler(&self, t: Tool) -> Option<f32> {
        let i = match t { Tool::Iso => 0, Tool::Shutter => 1, _ => 2 };
        let (n, s) = (self.pro[i].round(), self.lens_now()?.sensor?);
        if n < 1.0 {
            return None;
        }
        Some(match t {
            Tool::Iso => (s.iso.0 * ((n - 1.0) / 3.0).exp2()).min(s.iso.1),
            Tool::Shutter => s.seconds.0.max(QUICK) * ((n - 1.0) / 3.0).exp2(),
            // Of the nearest it can: far away in fine steps.
            _ => (1.0 - (n - 1.0) / (FAR - 1) as f32).powi(2),
        })
    }
    /// ISO and seconds, if the owner set one of them or both; the other then follows the light.
    pub(crate) fn by_hand(&self) -> Option<(f32, f32)> {
        let s = self.lens_now()?.sensor?;
        let light = self.metered.0;
        match (self.on_ruler(Tool::Iso), self.on_ruler(Tool::Shutter)) {
            (Some(i), Some(t)) => Some((i, t)),
            (Some(i), None) if light > 0.0 => Some((i, (light / i).clamp(s.seconds.0, s.seconds.1.min(0.25)))),
            (None, Some(t)) if light > 0.0 => Some(((light / t).clamp(s.iso.0, s.iso.1), t)),
            _ => None,
        }
    }
    /// What the camera does by itself no longer happens once one of the two is set by hand: then the
    /// brightness on screen is held here.
    fn meter(&mut self) {
        let l = self.rig.light();
        match (self.on_ruler(Tool::Iso), self.on_ruler(Tool::Shutter), self.lens_now().and_then(|l| l.sensor)) {
            (Some(_), Some(_), _) => {}
            (None, None, _) | (_, _, None) => {
                if l.iso > 0.0 && l.seconds > 0.0 {
                    self.metered = (l.iso * l.seconds, self.mean);
                }
            }
            (i, t, Some(s)) => {
                let k = (self.metered.1.clamp(0.1, 0.7) / self.mean.max(0.02)).clamp(0.25, 4.0).powf(0.25);
                let (lo, hi) = match (i, t) {
                    (Some(i), _) => (i * s.seconds.0, i * s.seconds.1.min(0.25)),
                    (_, t) => { let t = t.unwrap_or(1.0); (t * s.iso.0, t * s.iso.1) }
                };
                self.metered.0 = (self.metered.0 * k).clamp(lo, hi);
            }
        }
    }
    /// Whether photos are made of several raw ones here. Larger pictures than the sensor's usual
    /// ones only come from the camera itself.
    pub(crate) fn many(&self) -> bool {
        let Some(l) = self.lens_now() else { return false };
        let px = |s: &(u32, u32)| s.0 as f32 * s.1 as f32;
        matches!(self.mode, Mode::Photo | Mode::Portrait) && !self.whole && self.prefs.hdr > 0 && l.sensor.is_some_and(|s| l.photos.get(self.prefs.photo.min(l.photos.len().saturating_sub(1))).is_none_or(|p| px(p) < px(&s.size) * 1.2))
    }
    pub(crate) fn recipe(&self) -> Recipe {
        let p = &self.prefs;
        let mut r = Recipe::default();
        if !self.mode.films() {
            (r.look, r.tone, r.color, r.look_amount) = (p.look.clone(), p.tone, p.color, p.amount);
        }
        if self.mode == Mode::Portrait {
            r.blur = p.depth;
        }
        if !self.mode.films() {
            // The preview hints at what a config does; the photo itself does it from the raw light.
            let t = self.tune();
            let mut set = |a: Adj, v: f32| r.adj[a as usize] = v.clamp(-1.0, 1.0);
            set(Adj::Shadows, (self.shadows + t.shadows) * 0.6);
            // A sphere is put together without them.
            let taste = (self.mode != Mode::Sphere) as u8 as f32;
            set(Adj::Warmth, (p.warm - WARM) * taste + t.warm);
            set(Adj::Contrast, (p.contrast + t.contrast) * 0.5 + (t.steep - 1.0) * 0.5 + (t.deep - 1.0) * 0.15);
            set(Adj::Brightness, t.bright * 0.3 + t.add - (t.gamma - 1.0) * 0.4);
            set(Adj::Saturation, t.strong - 1.0 + (p.vivid - VIVID) * taste);
            if self.whole_on() {
                // 1.6 stops are the whole way of this one.
                set(Adj::Exposure, ROOM / 1.6);
                set(Adj::Highlights, -0.25);
            }
        }
        r
    }
    /// What the config asks of the lens in use.
    pub(crate) fn tune(&self) -> Tune {
        self.tunes[if self.front { 2 } else { self.lens_now().is_some_and(|l| l.base < 0.95) as usize }]
    }
    fn retune(&mut self) {
        self.tunes = tunes(self.config.as_ref(), self.prefs.profile, self.prefs.sensor);
    }
    /// The list of configs, and what each row does.
    pub(crate) fn shelf_list(&self) -> Vec<(Row, Pick)> {
        let head = |t: &str| ((t.to_owned(), None, None), Pick::No);
        let val = |t: &str, v: String, p: Pick| ((t.to_owned(), Some(v), None), p);
        let mut out = vec![];
        if let Some(c) = &self.config {
            let p = self.prefs.profile;
            let all = c.settings(Which::Main, p);
            let used = c.tune(Which::Main, p, self.prefs.sensor).1.min(all);
            out.push(head(tr("IN USE", "SEDANG DIPAKAI")));
            out.push(val(&self.prefs.config, format!("{used} {} {all}", tr("of", "dari")), Pick::No));
            if c.profiles().len() > 1 {
                out.push(val(tr("Profile", "Profil"), p.map_or_else(|| format!("{} ({})", tr("Automatic", "Otomatis"), c.profile(Which::Main)), |p| p.to_string()), Pick::Profile));
            }
            out.push(((tr("Colours of Its Sensor", "Koreksi Warna Sensornya").into(), None, Some(self.prefs.sensor)), Pick::Sensor));
            out.push(val(tr("Turn Off", "Matikan"), String::new(), Pick::Off));
            out.push(head(tr("Settings in use; the rest patches Google's library", "Setelan yang dipakai; sisanya menambal pustaka Google")));
        }
        out.push(head(tr("ON THIS PHONE", "DI HP INI")));
        match (&self.found, self.store.shelf()) {
            (_, None) => {
                out.push(val(tr("Allow Access to Files", "Izinkan Akses Berkas"), String::new(), Pick::Ask));
                out.push(head(tr("Needed to find .agc and .xml files", "Untuk menemukan berkas .agc dan .xml")));
            }
            (None, _) => out.push(head(tr("Searching…", "Mencari…"))),
            (Some(f), _) if f.is_empty() => out.push(head(tr("No .agc or .xml found, for example in Download", "Tidak ada .agc atau .xml, misalnya di Download"))),
            (Some(f), _) => out.extend(f.iter().enumerate().map(|(i, f)| val(&f.name, f.folder.clone(), Pick::File(i)))),
        }
        out
    }
    /// Searches the phone for configs, aside; again whenever the owner comes back to the list.
    fn look_for_configs(&mut self) {
        self.finding = None;
        let Some(root) = self.store.shelf().filter(|_| self.shelf) else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        let store = self.store.clone();
        std::thread::spawn(move || {
            if tx.send(config::find(&root)).is_ok() {
                store.wake();
            }
        });
        self.finding = Some(rx);
    }
    /// From now on photos follow this file; it is copied, so that it may go.
    fn take_config(&mut self, f: &Found) {
        let d = std::fs::metadata(&f.path).and_then(|m| if m.len() > 8 << 20 { Err(std::io::ErrorKind::FileTooLarge.into()) } else { std::fs::read(&f.path) });
        let c = match d.as_deref().map(Config::read) {
            Ok(Ok(c)) => c,
            Ok(Err(Bad::Empty)) => return self.say(tr("There is no setting in this file", "Tidak ada setelan di berkas ini")),
            Ok(Err(Bad::Unreadable)) => return self.say(tr("Not a config, or locked by its maker", "Bukan config, atau dikunci pembuatnya")),
            Err(e) => {
                log::warn!("config: {e}");
                return self.say(tr("The file cannot be read", "Berkas tidak bisa dibaca"));
            }
        };
        self.store.keep(CONFIG, d.as_deref().unwrap_or_default());
        self.prefs.config = f.name.clone();
        self.prefs.profile = None;
        let (t, n) = c.tune(Which::Main, None, self.prefs.sensor);
        log::info!("config: {n} of {} settings: {t:?}", c.settings(Which::Main, None));
        self.config = Some(c);
        self.retune();
        self.sheet_y = 0.0;
        self.rig.haptic(Haptic::Success);
        self.say(tr("Config is on", "Config aktif"));
    }
    pub(crate) fn shelf_row(&mut self, i: usize) {
        match self.shelf_list().into_iter().nth(i).map(|r| r.1) {
            Some(Pick::Profile) => {
                let Some(c) = &self.config else { return };
                let all = c.profiles();
                // Its own first, then every other, and back.
                self.prefs.profile = match self.prefs.profile {
                    None => all.first().copied(),
                    Some(p) => all.iter().find(|n| **n > p).copied(),
                };
                self.retune();
            }
            Some(Pick::Sensor) => {
                self.prefs.sensor = !self.prefs.sensor;
                self.retune();
            }
            Some(Pick::Off) => {
                self.config = None;
                (self.prefs.config, self.prefs.profile) = (String::new(), None);
                self.retune();
                self.say(tr("Config is off", "Config nonaktif"));
            }
            Some(Pick::Ask) => {
                self.rig.ask_shelf();
                self.say(tr("Turn on access to all files, then come back", "Nyalakan akses semua file, lalu kembali"));
            }
            Some(Pick::File(i)) => {
                if let Some(f) = self.found.as_ref().and_then(|f| f.get(i)).cloned() {
                    self.take_config(&f);
                }
            }
            _ => {}
        }
    }
    pub(crate) fn say(&mut self, t: impl Into<String>) {
        self.toast = Some((t.into(), self.now));
    }
    pub(crate) fn tick(&self) {
        self.rig.haptic(Haptic::Tick);
    }

    // ------------------------------------------------------------------ every frame
    /// One displayed frame. True while something moves.
    pub fn frame(&mut self, w: u32, h: u32, scale: f32, time: f64, top: f32, bottom: f32, out: Option<(&wgpu::TextureView, wgpu::TextureFormat)>) -> bool {
        let dt = (time - self.now).clamp(0.0, 0.05) as f32;
        self.now = time;
        self.events();
        self.hold();
        let due = self.iris.step(time, dt as f64);
        if due.take {
            self.take(true);
        }
        if due.clap && self.prefs.sound {
            self.rig.sound(0);
        }
        if self.classic() {
            self.iris.ready(&self.gpu.dev, self.view, scale);
        }
        let was = self.zoom.now();
        // The mode and the film decide how wide it goes.
        let stops = lens::stops(&self.lenses, self.front, self.quick_film());
        if stops != self.stops {
            self.stops = stops.clone();
            self.zoom.limits(self.reach());
        }
        let moving = self.zoom.step(dt, &stops);
        self.ticks(was);
        if !self.recording && !self.lenses.is_empty() {
            let l = lens::pick(&self.lenses, self.front, self.zoom.now(), self.lens);
            if l != self.lens {
                self.lens = l;
                self.torch = false;
            }
        }
        // Only the main lens has it, and only as it is. Whoever zooms wants something else.
        if self.whole && (self.mode != Mode::Photo || self.front || (self.zoom.goal() - 1.0).abs() > 0.02 || self.motion != 0 || self.add != Add::Off) {
            let zoomed = (self.zoom.goal() - 1.0).abs() > 0.02;
            self.set_whole(false);
            self.say(if zoomed { tr("50 MP Off: only at 1×", "50 MP Nonaktif: hanya di 1×") } else { tr("50 MP Off", "50 MP Nonaktif") });
        }
        let w_ = self.want();
        self.rig.want(&w_);
        self.look();
        // A wider picture takes a moment to come. What is on screen waits, then catches up; its speed
        // does not jump, however unevenly the pictures widen.
        const W: f32 = 18.0;
        let from = self.behind.0;
        for _ in 0..8 {
            let h = dt / 8.0;
            self.behind.1 -= (W * W * self.behind.0 + 2.0 * W * self.behind.1) * h;
            self.behind.0 += self.behind.1 * h;
        }
        let need = if self.cur.is_some() { (self.path.zoom - self.zoom.x()).clamp(0.0, 3.0) } else { 0.0 };
        if self.behind.0 <= need + 0.0003 {
            self.behind = (need, if need > 0.0 && dt > 0.0 { (need - from) / dt } else { 0.0 });
        }
        self.gravity();
        let mut busy = moving | self.path.moving() | (self.behind.0 > 0.0) | self.touch.is_some() | self.countdown.is_some() | self.busy.is_some() | (self.mode == Mode::Sphere) | (self.saving > 0) | self.toast.is_some() | self.iris.busy();
        for s in [&mut self.fade, &mut self.veil, &mut self.view_y, &mut self.view_h, &mut self.wheel, &mut self.mode_x, &mut self.mode_open, &mut self.panel, &mut self.tool_in, &mut self.sheet, &mut self.press, &mut self.rolling, &mut self.blink, &mut self.spin, &mut self.tilt, &mut self.thumb_in] {
            busy |= s.step(dt);
        }
        if self.fade.x <= 0.0 {
            self.old = None;
        }
        if self.blink.x > 0.9 {
            self.blink.to = 0.0;
        }
        self.cv.begin(w, h, scale);
        self.draw(top, bottom);
        self.gpu.render(&mut self.cv, w, h, Color::BLACK, [0.0, -1.0, 1.0], out);
        busy
    }
    /// The zoom on screen.
    pub(crate) fn seen(&self) -> f32 {
        (self.zoom.x() + self.behind.0).exp2()
    }
    /// The wheel clicks as it turns, and harder at a lens.
    fn ticks(&mut self, was: f32) {
        let (a, b) = (was.log2(), self.zoom.x());
        if a == b || self.wheel.x < 0.4 {
            return;
        }
        if self.stops.iter().any(|s| { let s = s.log2(); (a < s && b >= s) || (a > s && b <= s) }) {
            self.rig.haptic(Haptic::Tap);
        } else if (a * 10.0).floor() != (b * 10.0).floor() {
            self.tick();
        }
    }
    fn events(&mut self) {
        for e in self.rig.events() {
            match e {
                Event::Exposed if self.quiet > 0 => self.quiet -= 1,
                Event::Exposed => {
                    self.blink.to = 1.0;
                    if self.prefs.sound && !self.recording {
                        self.rig.sound(0);
                    }
                }
                Event::Shot(s) => {
                    self.waiting = self.waiting.saturating_sub(1);
                    self.busy = None;
                    self.saving += 1;
                    let mut shot = s;
                    if self.recording {
                        shot.film = None;
                    }
                    self.going = None;
                    let night = shot.jpegs.len() > 1;
                    let look = finish::Look { bright: self.ev, shadows: self.shadows, warm: self.prefs.warm, vivid: self.prefs.vivid, mean: self.mean, sharp: self.prefs.sharp, smooth: self.prefs.smooth, contrast: self.prefs.contrast, ultra: self.prefs.ultra, finest: self.prefs.hdr > 1, tune: self.tune(), ..Default::default() };
                    let mut recipe = self.recipe();
                    recipe.adj[Adj::Sharpness as usize] = (self.prefs.sharp + look.tune.sharp).clamp(-1.0, 1.0) * 0.6;
                    recipe.adj[Adj::Noise as usize] = (self.prefs.smooth + look.tune.smooth).clamp(0.0, 1.0) * 0.6;
                    let with = match &self.add {
                        Add::First => With::First,
                        Add::Second(i, _) => With::Second(i.clone()),
                        Add::Off => With::Alone,
                    };
                    let job = Job::Shot { shot, with, recipe, cut: Cut { aspect: self.aspect(), zoom: 1.0 }, night, look, keep: self.keeps() };
                    self.worker.give(job);
                    if matches!(&self.touch, Some(Touch { hand: Hand::Shutter { burst: true, .. }, .. })) {
                        self.burst += 1;
                        self.tick();
                        self.fire(Cmd::Shoot(1));
                    }
                }
                Event::Recording => {
                    (self.recording, self.paused, self.since, self.length) = (true, false, self.now, 0.0);
                    self.rolling.to = 1.0;
                    self.rig.haptic(Haptic::Success);
                }
                Event::Filmed(uri) => {
                    (self.recording, self.asked, self.paused) = (false, false, false);
                    self.rolling.to = 0.0;
                    if self.prefs.sound {
                        self.rig.sound(2);
                    }
                    if let Some(u) = uri {
                        if let Some(i) = &self.small {
                            crate::work::remember(&*self.store, i, &u);
                        }
                        self.last_uri = Some(u);
                        self.picture_in();
                    }
                    if let Some(m) = self.quick.take() {
                        self.set_mode(m);
                    }
                }
                Event::Whole(true) => self.say(if self.rig.light().iso > 500.0 { tr("50 MP ready. In poor light 12 MP is cleaner", "50 MP siap. Di tempat redup 12 MP lebih bersih") } else { tr("50 MP ready. Hold still", "50 MP siap. Tahan diam") }),
                Event::Whole(false) => {
                    self.set_whole(false);
                    self.say(if self.prefs.deep { tr("This ROM's camera gives no 50 MP to apps", "Kamera ROM ini tidak memberi 50 MP ke aplikasi") } else { tr("The driver refuses. Try Settings › 50 MP with Root", "Ditolak driver. Coba Pengaturan › 50 MP lewat Root") });
                }
                Event::Trouble(t) => {
                    log::warn!("trouble: {t}");
                    self.iris.stop();
                    self.quiet = 0;
                    self.say(t);
                    (self.busy, self.waiting, self.asked, self.recording) = (None, 0, false, false);
                    self.going = None;
                    self.rolling.to = 0.0;
                    if let Some(m) = self.quick.take() {
                        self.set_mode(m);
                    }
                }
            }
        }
        if let Some(f) = self.finding.as_ref().and_then(|r| r.try_recv().ok()) {
            (self.found, self.finding) = (Some(f), None);
        }
        for d in self.worker.done() {
            self.saving = self.saving.saturating_sub(1);
            match d {
                Done::Saved(img, uri) => {
                    self.thumb = Some(self.gpu.dev.upload_mips(&img, 4));
                    self.last_uri = Some(uri);
                }
                Done::First(i) => {
                    if self.add == Add::First {
                        self.add = Add::Second(i.clone(), self.gpu.dev.upload_mips(&i.fit_within(1024), 1));
                        self.say(tr("Now swap: line up the picture, then shoot", "Sekarang bertukar: paskan gambarnya, lalu potret"));
                    }
                }
                Done::Both(ok) => {
                    self.add = Add::Off;
                    self.say(if ok { tr("Everyone is in", "Semua sudah masuk") } else { tr("The two photos do not fit; both were saved", "Kedua foto tidak cocok; keduanya disimpan") });
                }
                Done::Failed(t) => self.say(t),
            }
        }
    }
    /// The preview as it is now becomes the little picture in the corner, at once.
    fn picture_in(&mut self) {
        if let Some(i) = &self.small {
            self.thumb = Some(self.gpu.dev.upload_mips(i, 4));
            self.thumb_in.snap(0.55);
            self.thumb_in.to = 1.0;
        }
    }
    /// Takes the newest preview picture.
    fn look(&mut self) {
        let recipe = self.recipe();
        let deep = self.mode == Mode::Portrait;
        let (feed, dev) = (&mut self.feed, &self.gpu.dev);
        let mut serial = 0;
        let pano = self.pano.clone();
        let ball = self.sphere.clone();
        let mut due = self.due.take();
        let eyes = &self.eyes;
        let mut new = None;
        let mut drift = self.drift;
        self.rig.frame(&mut |f, tex| {
            let tex = tex.or_else(|| {
                eyes.show(f);
                feed.show(dev, f)
            });
            let Some(tex) = tex else { return };
            if let Some(m) = f.step {
                // As seen without zoom: hands do not shake more because of it.
                let v = m.length() / f.zoom.max(0.1) * 30.0;
                drift += (v - drift) * 0.15;
            }
            new = Some(Still { tex, zoom: f.zoom, time: f.time as f64 * 1e-9, step: f.step });
            serial = f.serial;
            if let Some(p) = &pano {
                eyes.sweep(f, p);
            }
            if let Some(s) = &ball
                && let Some(turn) = due.take()
            {
                eyes.ball(f, turn, s);
            }
        });
        drop(ball);
        self.due = due;
        self.drift = drift;
        if let Some(n) = new {
            if serial != self.serial {
                // Another session: what was shown so far melts into it.
                self.path.clear();
                self.old = self.cur.take().filter(|_| self.veil.x < 0.5);
                self.fade.snap(if self.old.is_some() { 1.0 } else { 0.0 });
                self.fade.to = 0.0;
                self.serial = serial;
                self.veil.to = 0.0;
                self.tuned = None;
            }
            self.path.add(n, self.now);
            if self.now - self.veil_since > 0.6 {
                self.veil.to = 0.0;
            }
        }
        if let Some((a, b)) = self.path.at(self.now) {
            let shown = |(s, moved): (Still, Motion)| Shown { tex: s.tex, zoom: s.zoom, moved };
            (self.cur, self.under) = (Some(shown(a)), b.map(shown));
        }
        if let Some(i) = self.eyes.small() {
            let white = i.px.chunks_exact(16).filter(|p| p[0].max(p[1]).max(p[2]) > 249).count();
            self.clipped = white as f32 / (i.px.len() / 16).max(1) as f32;
            self.mean = i.px.chunks_exact(16).map(|p| p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07).sum::<f32>() / 255.0 / (i.px.len() / 16).max(1) as f32;
            if self.veil.x < 0.02 || self.veil_tex.is_none() {
                self.veil_tex = Some(self.gpu.dev.upload_soft(&i.fit_within(40)));
            }
            if !recipe.plain_colors() || deep {
                let look = self.lut(&recipe);
                let mut t = self.gpu.dev.photo_tex(&i, &look);
                if deep && let Some(n) = self.eyes.near() {
                    t = self.gpu.dev.with_near(&t, n.w, n.h, &n.v);
                }
                self.tuned = Some(t);
            } else {
                self.tuned = None;
            }
            self.small = Some(i);
            self.meter();
        }
        self.eyes.wish(deep, self.prefs.codes && self.mode == Mode::Photo);
    }
    /// For a rig that brings the pictures over itself: it shows them to these as well.
    pub fn eyes(&self) -> Arc<Eyes> {
        self.eyes.clone()
    }
    pub(crate) fn lut(&mut self, r: &Recipe) -> wgpu::TextureView {
        let key = format!("{} {:.2} {:.2}", r.look, r.tone, r.color);
        if self.looks.len() > 60 {
            self.looks.clear();
        }
        self.looks.entry(key).or_insert_with(|| self.gpu.dev.lut(&r.look().bake(r.tone, r.color))).clone()
    }
    /// The code in view, with its place in the picture.
    pub(crate) fn code(&self) -> Option<Keep> {
        self.eyes.code()
    }
    pub(crate) fn subject(&self) -> Option<f32> {
        self.eyes.near().map(|n| n.pivot)
    }
    fn gravity(&mut self) {
        let [x, y, z] = self.rig.gravity();
        let far = (0..3).map(|i| ([x, y, z][i] - self.pull[i]).abs()).fold(0.0, f32::max);
        for (o, n) in self.pull.iter_mut().zip([x, y, z]) {
            *o += (n - *o) * 0.1;
        }
        // Even the calmest hand moves more than this.
        if far > 0.05 || self.drift > 0.004 {
            self.rest = self.now;
        }
        let flat = (x * x + y * y).sqrt() < 3.0;
        if flat {
            self.level = None;
            return;
        }
        // 0 upright, clockwise.
        let a = (-x).atan2(y).to_degrees();
        let off = |t: i32| { let d = (a - t as f32).rem_euclid(360.0); d.min(360.0 - d) };
        if off(self.turn) > 55.0
            && let Some(t) = [0, 90, 180, 270].into_iter().find(|t| off(*t) < 40.0)
        {
            self.turn = t;
            // Icons turn against the phone, the short way.
            let goal = -(t as f32).to_radians();
            let full = std::f32::consts::TAU;
            self.spin.to = goal + ((self.spin.x - goal) / full).round() * full;
        }
        let _ = z;
        let d = (a - self.turn as f32 + 180.0).rem_euclid(360.0) - 180.0;
        self.level = Some(d);
        self.tilt.to = d;
        let is = d.abs() < 0.7;
        if is && !self.was_level && self.prefs.level && d.abs() < 10.0 && !self.mode.films() {
            self.tick();
        }
        let was = self.was_level;
        self.was_level = if was { d.abs() < 1.6 } else { is };
        if self.was_level && !was {
            self.level_at = self.now;
        } else if !self.was_level {
            self.level_at = f64::MAX;
        }
    }

    // ------------------------------------------------------------------ shutter
    pub(crate) fn veil_on(&mut self) {
        self.veil.to = 1.0;
        self.veil_since = self.now;
    }
    pub fn set_mode(&mut self, m: Mode) {
        if self.recording || m == self.mode {
            return;
        }
        self.leave_iris();
        let i = MODES.iter().position(|x| *x == m).unwrap_or(3);
        self.mode_x.to = i as f32;
        self.mode = m;
        self.prefs.mode = m;
        (self.torch, self.focus, self.lock, self.ev) = (false, None, false, 0.0);
        (self.shadows, self.motion, self.pro, self.glide, self.add) = (0.0, 0, [0.0; 3], false, Add::Off);
        (self.pano, self.sphere, self.due) = (None, None, None);
        if m == Mode::Sphere {
            // The whole of the main lens.
            let base = self.lens_now().map_or(1.0, |l| l.base);
            self.zoom.go(base);
        }
        // Its page would be left behind empty.
        self.open_panel(false);
        self.veil_on();
        self.tick();
    }
    /// Whether it matters which way the phone points.
    pub fn turns(&self) -> bool {
        self.mode == Mode::Sphere
    }
    fn fire(&mut self, c: Cmd) {
        self.waiting += 1;
        let w = self.want();
        self.rig.want(&w);
        self.rig.send(c);
    }
    /// The shutter was pressed and let go.
    pub fn shoot(&mut self) {
        if self.lenses.is_empty() {
            return;
        }
        if self.mode.films() {
            if self.recording {
                self.rig.send(Cmd::Record(false));
            } else if !self.asked {
                self.asked = true;
                if self.prefs.sound {
                    self.rig.sound(1);
                }
                // The camera has to know the mode before it is told to film.
                let w = self.want();
                self.rig.want(&w);
                self.rig.send(Cmd::Record(true));
            }
            return;
        }
        if self.mode == Mode::Sphere {
            self.rig.haptic(Haptic::Tap);
            if self.front {
                self.say(tr("Use the back camera for this", "Pakai kamera belakang untuk ini"));
                return;
            }
            match (self.sphere.take(), self.rig.held()) {
                // Nothing taken yet: just not today.
                (Some(s), _) if s.lock().unwrap().goals.iter().all(|g| !g.done) => self.due = None,
                (Some(s), _) => {
                    self.due = None;
                    self.saving += 1;
                    self.worker.give(Job::Sphere(s));
                    self.picture_in();
                }
                (None, Some(q)) => {
                    let l = self.lens_now().map_or((26.0, 1.0), |l| (l.mm, l.base));
                    self.sphere = Some(Arc::new(std::sync::Mutex::new(Sphere::new(l.0 * self.zoom.now() / l.1, q))));
                }
                _ => self.say(tr("This phone does not tell which way it points", "HP ini tidak memberi tahu arahnya (tanpa giroskop)")),
            }
            return;
        }
        if self.mode == Mode::Pano {
            match self.pano.take() {
                Some(p) => {
                    self.saving += 1;
                    self.worker.give(Job::Pano(p, self.recipe()));
                    self.picture_in();
                }
                None => self.pano = Some(Arc::default()),
            }
            self.rig.haptic(Haptic::Tap);
            return;
        }
        if self.countdown.take().is_some() {
            return;
        }
        // A long one ends when it is pressed again.
        if self.busy.is_some() && self.going.is_some_and(|s| s.long() > 3.0) {
            self.rig.haptic(Haptic::Tap);
            self.rig.send(Cmd::Stop);
            return;
        }
        if self.prefs.timer > 0 {
            self.countdown = Some(self.now + self.prefs.timer as f64);
            self.ticked = 0;
            return;
        }
        self.snap();
    }
    fn snap(&mut self) {
        if self.waiting > 2 || self.busy.is_some() || self.iris.busy() {
            return;
        }
        self.rig.haptic(Haptic::Tap);
        if self.classic() {
            // The blades start now, the picture follows on its own.
            self.iris.start(self.calm);
        } else {
            self.take(false);
        }
    }
    /// Blades instead of a blink: only for photos.
    pub(crate) fn classic(&self) -> bool {
        self.prefs.classic && self.mode == Mode::Photo
    }
    /// Nothing of the shutter is left when the mode or the side changes, but the picture that was
    /// asked for is taken.
    fn leave_iris(&mut self) {
        if self.iris.owes() {
            self.take(true);
        }
        self.iris.stop();
    }
    /// `blades`: they make their own sound, and there is no blink.
    fn take(&mut self, blades: bool) {
        if blades {
            self.quiet += 1;
        }
        let n = self.night();
        let series = self.series();
        if let Some(s) = series.filter(|s| s.kind != Kind::Day) {
            self.busy = Some((self.now, s.long() + 0.3));
        } else if n > 0 {
            self.busy = Some((self.now, n as f32 * self.rig.light().seconds.max(0.066) + 0.5));
        }
        self.going = series;
        self.fire(series.map_or(Cmd::Shoot(n.max(1)), |s| Cmd::Series(s, n.max(1))));
        self.picture_in();
    }
    /// Things that happen by waiting: long presses, the timer, wheels that close.
    fn hold(&mut self) {
        let now = self.now;
        if let Some(end) = self.countdown {
            let left = (end - now).ceil() as i32;
            if left <= 0 {
                self.countdown = None;
                self.snap();
            } else if left != self.ticked {
                self.ticked = left;
                self.rig.sound(3);
                self.tick();
            }
        }
        if let Some(t) = &mut self.touch {
            let still = (t.x - t.x0).hypot(t.y - t.y0) < 9.0;
            if t.t0.is_nan() {
                t.t0 = now;
            }
            let held = now - t.t0;
            match &mut t.hand {
                Hand::Zoom { open, .. } if !*open && held > 0.22 => {
                    *open = true;
                    self.zoom.grab();
                    self.wheel.to = 1.0;
                    self.rig.haptic(Haptic::Tap);
                }
                Hand::Shutter { film, burst, .. } if !*film && !*burst && held > 0.38 && self.mode == Mode::Photo && self.prefs.timer == 0 => {
                    *film = true;
                    self.quick = Some(self.mode);
                    self.set_mode(Mode::Video);
                    self.shoot();
                }
                Hand::View { kind: kind @ View::Fresh } if still && held > 0.55 => {
                    *kind = View::Held;
                    let (x, y) = (t.x0, t.y0);
                    self.lock = true;
                    self.point(x, y);
                    self.rig.haptic(Haptic::Success);
                }
                _ => {}
            }
        }
        if self.zoom.moving() && self.wheel.to > 0.0 {
            self.wheel_until = now + 0.9;
        }
        if self.wheel.to > 0.0 && now > self.wheel_until && !self.zoom.held {
            self.wheel.to = 0.0;
        }
        if self.mode_open.to > 0.0 && now > self.mode_until && !matches!(&self.touch, Some(Touch { hand: Hand::Modes { .. } | Hand::View { kind: View::Modes }, .. })) {
            self.mode_open.to = 0.0;
        }
        if let Some(f) = &self.focus
            && !self.lock
            && now - f.used > 6.0
        {
            self.focus = None;
            self.ev = if self.tool == Some(Tool::Exposure) { self.ev } else { 0.0 };
        }
        if self.toast.as_ref().is_some_and(|t| now - t.1 > 3.2) {
            self.toast = None;
        }
        if self.recording && !self.paused {
            self.length += (now - self.since).clamp(0.0, 1.0);
        }
        self.since = now;
        if let Some(p) = &self.pano
            && p.lock().unwrap().progress() >= 1.0
        {
            self.shoot();
        }
        if let Some(s) = self.sphere.clone()
            && self.due.is_none()
            && let Some(q) = self.rig.held()
        {
            let turn = sphere::matrix(q);
            let mut s = s.lock().unwrap();
            if s.aim(&turn, now).is_some() {
                self.due = Some(turn);
                self.blink.snap(0.6);
                self.blink.to = 0.0;
                self.rig.haptic(Haptic::Tick);
            } else if s.goals.iter().all(|g| g.done) {
                drop(s);
                self.shoot();
            }
        }
    }
    fn point(&mut self, x: f32, y: f32) {
        let n = self.focus.as_ref().map_or(1, |f| f.n + 1);
        self.focus = Some(Focus { x, y, born: self.now, used: self.now, n });
    }

    // ------------------------------------------------------------------ touch
    pub fn touch(&mut self, id: i32, ph: Phase, x: f32, y: f32, t: f64) {
        match ph {
            Phase::Down => {
                if let Some(a) = &self.touch {
                    // The second finger on the picture zooms.
                    if self.second.is_none() && self.mode != Mode::Sphere && matches!(a.hand, Hand::View { .. }) {
                        self.second = Some((id, x, y));
                        self.pinch = Some((a.x - x).hypot(a.y - y).max(20.0));
                        self.zoom.grab();
                        self.wheel_until = self.now + 0.9;
                    }
                    return;
                }
                let Some((r, z)) = self.hits.iter().rev().find(|(r, _)| r.contains(x, y)).copied() else { return };
                let hand = match z {
                    Zone::Act(a) => {
                        self.pressed = Some(a);
                        Hand::Act(a, r)
                    }
                    Zone::Zoom => {
                        let open = self.wheel.to > 0.0;
                        if open {
                            self.zoom.grab();
                        }
                        Hand::Zoom { stop: self.stop_at(x), open }
                    }
                    Zone::Shutter => {
                        self.press.to = 1.0;
                        self.burst = 0;
                        if self.classic() {
                            // At the touch itself, not when the finger leaves.
                            self.shoot();
                            Hand::Done
                        } else {
                            Hand::Shutter { film: false, burst: false, locked: false }
                        }
                    }
                    Zone::Modes => Hand::Modes { base: self.mode_x.x, moved: false },
                    Zone::Slide(s) => {
                        let h = Hand::Slide(s, self.slide_from(s));
                        let from = self.slide_from(s);
                        self.slide(s, from, x, y, x, y);
                        h
                    }
                    Zone::View => Hand::View { kind: View::Fresh },
                };
                let mut track = Tracker::default();
                track.push(t, x, y);
                self.touch = Some(Touch { hand, id, x0: x, y0: y, x, y, t0: f64::NAN, track });
            }
            Phase::Move => {
                if let Some(s) = &mut self.second
                    && s.0 == id
                {
                    (s.1, s.2) = (x, y);
                }
                let Some(a) = &mut self.touch else { return };
                if a.id == id {
                    (a.x, a.y) = (x, y);
                    a.track.push(t, x, y);
                }
                if let (Some(s), Some(d)) = (self.second, self.pinch) {
                    let k = (a.x - s.1).hypot(a.y - s.2) / d;
                    self.zoom.pinch(k);
                    self.wheel_until = self.now + 0.9;
                    return;
                }
                if a.id == id {
                    self.drag();
                }
            }
            Phase::Up | Phase::Cancel => {
                if self.second.is_some() {
                    // Both hands off: what is left of the touch does nothing more.
                    (self.second, self.pinch, self.touch) = (None, None, None);
                    self.zoom.release(0.0);
                    return;
                }
                // A quick flick may end before any movement was told.
                if ph == Phase::Up
                    && let Some(a) = &mut self.touch
                    && a.id == id
                    && (a.x, a.y) != (x, y)
                {
                    (a.x, a.y) = (x, y);
                    a.track.push(t, x, y);
                    self.drag();
                }
                if self.touch.as_ref().is_some_and(|a| a.id == id) {
                    let a = self.touch.take().unwrap();
                    self.lift(a, ph == Phase::Up, t);
                }
            }
        }
    }
    fn drag(&mut self) {
        let Some(a) = &mut self.touch else { return };
        let (x, y, dx, dy) = (a.x, a.y, a.x - a.x0, a.y - a.y0);
        match &mut a.hand {
            Hand::Zoom { open, .. } => {
                if !*open && dx.abs() > 7.0 {
                    *open = true;
                    self.zoom.grab();
                    self.wheel.to = 1.0;
                    // It starts turning under the finger, without a jump.
                    a.x0 = a.x;
                }
                if *open {
                    let d = a.x - a.x0;
                    let stops = self.stops.clone();
                    self.zoom.turn(d, &stops);
                }
            }
            Hand::Shutter { film, burst, locked } => {
                if *film && dx > 60.0 {
                    *locked = true;
                } else if !*film && !*burst && !self.whole && dx < -34.0 && matches!(self.mode, Mode::Photo | Mode::Portrait) {
                    *burst = true;
                    self.fire(Cmd::Shoot(1));
                }
            }
            Hand::Modes { base, moved } => {
                if !self.recording {
                    *moved |= dx.abs() > 6.0;
                    if *moved {
                        let v = (*base - dx / 84.0).clamp(-0.3, MODES.len() as f32 - 0.7);
                        self.mode_x.snap(v);
                        self.mode_open.to = 1.0;
                    }
                }
            }
            Hand::Slide(s, from) => {
                let (s, from, x0, y0) = (*s, *from, a.x0, a.y0);
                self.slide(s, from, x0, y0, x, y);
            }
            Hand::View { kind } => match kind {
                View::Fresh => {
                    if self.focus.is_some() && dy.abs() > 8.0 && dy.abs() > dx.abs() && self.panel.to == 0.0 {
                        *kind = View::Sun(self.ev);
                        a.y0 = y;
                    } else if dx.abs() > 14.0 && dx.abs() > dy.abs() * 1.3 && !self.recording {
                        *kind = View::Modes;
                        self.mode_open.to = 1.0;
                        self.mode_until = self.now + 0.8;
                    } else if dy.abs() > 22.0 && dy.abs() > dx.abs() * 1.3 {
                        *kind = View::Panel;
                        let up = dy < 0.0;
                        self.open_panel(up);
                    }
                }
                View::Sun(from) => {
                    let ev = *from - dy / 90.0;
                    self.set_ev(ev);
                    if let Some(f) = &mut self.focus {
                        f.used = self.now;
                    }
                }
                _ => {}
            },
            Hand::Act(..) if self.panel.to > 0.0 && dy > 46.0 && dy > dx.abs() * 1.3 => {
                a.hand = Hand::Done;
                self.pressed = None;
                self.open_panel(false);
            }
            Hand::Act(..) | Hand::Done => {}
        }
    }
    fn lift(&mut self, a: Touch, up: bool, t: f64) {
        let (dx, dy) = (a.x - a.x0, a.y - a.y0);
        self.press.to = 0.0;
        self.pressed = None;
        match a.hand {
            Hand::Act(act, r) if up && r.inset(-14.0).contains(a.x, a.y) => self.act(act),
            Hand::Zoom { open: true, .. } => {
                self.zoom.release(if up { a.track.velocity(t).0 } else { 0.0 });
                self.wheel_until = self.now + 0.9;
            }
            Hand::Zoom { stop, .. } if up => {
                if let Some(z) = stop {
                    // A second tap on the main lens goes on to what lies between.
                    self.zoom.go(z);
                    self.tick();
                }
            }
            Hand::Shutter { film, burst, locked } => {
                if film {
                    if !locked {
                        self.rig.send(Cmd::Record(false));
                    }
                } else if burst {
                    self.say(format!("{} {}", self.burst.max(1), tr("photos", "foto")));
                } else if up {
                    self.shoot();
                }
            }
            Hand::Modes { moved, .. } if !self.recording => {
                let i = if moved {
                    let v = a.track.velocity(t).0;
                    self.mode_x.x - v / 900.0
                } else {
                    self.mode_at(a.x)
                };
                let i = i.round().clamp(0.0, MODES.len() as f32 - 1.0);
                self.mode_x.to = i;
                self.mode_until = self.now + 0.9;
                self.set_mode(MODES[i as usize]);
            }
            Hand::View { kind: View::Modes } if up => {
                let i = MODES.iter().position(|m| *m == self.mode).unwrap_or(3) as i32;
                if dx.abs() > 40.0 || a.track.velocity(t).0.abs() > 300.0 {
                    self.set_mode(MODES[(i - dx.signum() as i32).clamp(0, MODES.len() as i32 - 1) as usize]);
                }
                self.mode_until = self.now + 0.9;
            }
            Hand::View { kind: View::Fresh } if up && dx.hypot(dy) < 12.0 => {
                if self.panel.to > 0.0 {
                    self.open_panel(false);
                } else if !matches!(self.mode, Mode::Pano | Mode::Sphere) {
                    self.lock = false;
                    self.ev = 0.0;
                    self.point(a.x, a.y);
                    self.tick();
                }
            }
            _ => {}
        }
    }
    pub(crate) fn open_panel(&mut self, on: bool) {
        self.panel.to = on as u8 as f32;
        if on && self.tool.is_none() && self.panel.x < 0.05 {
            self.tool_in.snap(0.0);
        }
        if !on {
            self.tool = None;
            self.editing = false;
        }
    }
    pub(crate) fn set_ev(&mut self, v: f32) {
        let (a, b) = self.lens_now().map_or((-2.0, 2.0), |l| (l.ev.0.max(-2.0), l.ev.1.min(2.0)));
        let v = v.clamp(a, b);
        if v == 0.0 && self.ev != 0.0 {
            self.tick();
        }
        self.ev = v;
    }
    /// The value behind a tool with a ruler.
    pub(crate) fn value(&mut self, t: Tool) -> &mut f32 {
        match t {
            Tool::Warmth => &mut self.prefs.warm,
            Tool::Vivid => &mut self.prefs.vivid,
            Tool::Iso => &mut self.pro[0],
            Tool::Shutter => &mut self.pro[1],
            Tool::Focus => &mut self.pro[2],
            Tool::Sharp => &mut self.prefs.sharp,
            Tool::Smooth => &mut self.prefs.smooth,
            Tool::Contrast => &mut self.prefs.contrast,
            _ => &mut self.shadows,
        }
    }
    fn slide_from(&mut self, s: Slider) -> f32 {
        match s {
            Slider::Exposure => self.ev,
            Slider::Depth => self.prefs.depth,
            Slider::Of(t) => *self.value(t),
            Slider::Looks => self.looks_x,
            Slider::Sheet => self.sheet_y,
            Slider::Tone => 0.0,
        }
    }
    fn slide(&mut self, s: Slider, from: f32, x0: f32, y0: f32, x: f32, y: f32) {
        match s {
            Slider::Exposure => {
                let v = from - (x - x0) / 60.0;
                self.set_ev(if v.abs() < 0.06 { 0.0 } else { v });
            }
            Slider::Depth => self.prefs.depth = (from - (x - x0) / 260.0).clamp(0.05, 1.0),
            Slider::Of(t @ (Tool::Iso | Tool::Shutter | Tool::Focus)) => {
                let v = (from - (x - x0) / STEP).clamp(0.0, self.steps(t) as f32);
                if v.round() != self.value(t).round() {
                    self.tick();
                }
                *self.value(t) = v;
            }
            Slider::Of(t) => {
                let v = (from - (x - x0) / 140.0).clamp(-1.0, 1.0);
                *self.value(t) = if v.abs() < 0.04 { 0.0 } else { v };
            }
            Slider::Looks => self.looks_x = (from + x0 - x).clamp(0.0, self.looks_span),
            Slider::Sheet => {
                let y = from + y0 - y;
                self.sheet_y = y.clamp(0.0, self.sheet_span);
                if y < -90.0 {
                    self.sheet.to = 0.0;
                }
            }
            Slider::Tone => {
                if let Some((r, _)) = self.hits.iter().find(|h| h.1 == Zone::Slide(Slider::Tone)) {
                    let q = |v: f32| if v.abs() < 0.07 { 0.0 } else { v.clamp(-1.0, 1.0) };
                    let (c, t) = (q((x - r.cx()) / r.w * 2.0), q((r.cy() - y) / r.h * 2.0));
                    if (c == 0.0 && self.prefs.color != 0.0) || (t == 0.0 && self.prefs.tone != 0.0) {
                        self.tick();
                    }
                    (self.prefs.color, self.prefs.tone) = (c, t);
                    self.eyes.soon();
                }
            }
        }
    }
    pub(crate) fn act(&mut self, a: Act) {
        match a {
            Act::Flip => {
                if self.recording || lens::side(&self.lenses, !self.front).next().is_none() {
                    return;
                }
                self.leave_iris();
                self.front = !self.front;
                self.veil.snap(self.veil.x.max(0.6));
                self.veil_on();
                (self.focus, self.lock, self.ev, self.torch) = (None, false, 0.0, false);
                self.sides();
                self.tick();
            }
            Act::Gallery => self.rig.open(self.last_uri.as_deref()),
            Act::Panel => {
                let on = self.panel.to == 0.0;
                self.open_panel(on);
                self.tick();
            }
            Act::PanelBack => {
                self.tool = None;
                self.tool_in.to = 0.0;
                self.keep();
            }
            Act::PanelEdit => self.editing = !self.editing,
            Act::PanelReset => {
                let d = Prefs::default();
                (self.prefs.pins, self.prefs.film_pins) = (d.pins, d.film_pins);
                self.keep();
            }
            Act::Tool(t) if self.editing => {
                let film = self.mode.films();
                let p = if film { &mut self.prefs.film_pins } else { &mut self.prefs.pins };
                match p.iter().position(|x| *x == t) {
                    Some(i) => {
                        p.remove(i);
                    }
                    None if p.len() < 5 => p.push(t),
                    None => self.say(tr("Five at most", "Paling banyak lima")),
                }
                self.tick();
                self.keep();
            }
            Act::Tool(t) => self.use_tool(t),
            Act::Choice(t, i) => self.choose(t, i),
            Act::Look(i) => {
                self.prefs.look = LOOKS.get(i.wrapping_sub(1)).map_or(String::new(), |l| l.id.into());
                if i == 0 {
                    (self.prefs.tone, self.prefs.color) = (0.0, 0.0);
                }
                self.eyes.soon();
                self.tick();
                self.keep();
            }
            Act::Code => {
                if let Some(k) = self.code() {
                    self.rig.link(&k.text);
                }
            }
            Act::Shelf(on) => {
                (self.shelf, self.sheet_y) = (on, 0.0);
                self.look_for_configs();
            }
            Act::Settings(on) => {
                self.shelf = false;
                self.sheet.to = on as u8 as f32;
                self.sheet_y = 0.0;
                self.open_panel(false);
                self.keep();
            }
            Act::Row(i) => {
                self.row(i);
                self.tick();
                self.keep();
            }
            // A photo while filming.
            Act::Still => {
                self.fire(Cmd::Shoot(1));
                self.rig.haptic(Haptic::Tap);
            }
            Act::Pause => {
                self.paused = !self.paused;
                self.rig.send(Cmd::Pause(self.paused));
                self.rig.haptic(Haptic::Tap);
            }
            Act::Unlock => (self.lock, self.focus, self.ev) = (false, None, 0.0),
            Act::Nothing => {}
        }
    }
    fn use_tool(&mut self, t: Tool) {
        self.tick();
        let p = &mut self.prefs;
        match t {
            Tool::Live => p.live = !p.live,
            Tool::Grid => p.grid = !p.grid,
            Tool::Level => p.level = !p.level,
            Tool::Steady => p.steady = !p.steady,
            Tool::Classic => p.classic = !p.classic,
            Tool::Glide => self.glide = !self.glide,
            Tool::Whole => {
                let on = !self.whole;
                self.set_whole(on);
            }
            Tool::AddMe => self.add = if self.add == Add::Off { Add::First } else { Add::Off },
            // Depth is what the portrait mode is for.
            Tool::Depth if self.mode != Mode::Portrait => {
                self.open_panel(false);
                return self.set_mode(Mode::Portrait);
            }
            Tool::Flash if self.mode.films() => self.torch = !self.torch,
            Tool::Settings => return self.act(Act::Settings(true)),
            // From the top bar the panel opens right at the tool.
            _ => {
                if self.panel.x < 0.05 {
                    self.tool_in.snap(1.0);
                }
                self.panel.to = 1.0;
                self.tool = Some(t);
                self.tool_in.to = 1.0;
            }
        }
        if t == Tool::Live {
            self.say(if self.prefs.live { tr("Live On", "Live Aktif") } else { tr("Live Off", "Live Nonaktif") });
        }
        if t == Tool::Whole {
            self.say(if self.whole { tr("Preparing 50 MP…", "Menyiapkan 50 MP…") } else { tr("50 MP Off", "50 MP Nonaktif") });
        }
        if t == Tool::Glide {
            self.veil_on();
            self.say(if self.glide { tr("Cinematic Pan: sweep slowly", "Cinematic Pan: gerakkan perlahan") } else { tr("Cinematic Pan Off", "Cinematic Pan Nonaktif") });
        }
        if t == Tool::AddMe {
            self.open_panel(false);
            self.say(if self.add == Add::Off { tr("Add Me Off", "Add Me Nonaktif") } else { tr("Shoot the others, leave room for yourself", "Potret yang lain, sisakan tempat untukmu") });
        }
        if t == Tool::Classic {
            self.say(if self.prefs.classic { tr("Classic Mode On", "Mode Klasik Aktif") } else { tr("Classic Mode Off", "Mode Klasik Nonaktif") });
        }
        self.keep();
    }
    fn choose(&mut self, t: Tool, i: usize) {
        match t {
            Tool::Flash => self.prefs.flash = [Flash::Auto, Flash::On, Flash::Off][i.min(2)],
            Tool::Timer => self.prefs.timer = [0, 3, 5, 10][i.min(3)],
            Tool::Aspect => self.prefs.aspect = i as u8,
            Tool::Night => {
                self.prefs.night = i == 1;
                self.motion = if i == 2 { 3 } else { 0 };
                if i == 2 {
                    self.say(tr("Put the phone on something that stands still", "Letakkan HP di tripod atau sandaran"));
                }
            }
            Tool::Hdr => self.prefs.hdr = i.min(2) as u8,
            Tool::Motion => {
                self.motion = i.min(2) as u8;
                match i {
                    1 => self.say(tr("Hold still: what moves leaves traces", "Tahan diam: yang bergerak meninggalkan jejak")),
                    2 => self.say(tr("Follow what moves", "Ikuti objek yang bergerak")),
                    _ => {}
                }
            }
            Tool::Format => {
                // The sizes, and after them raw.
                let n = self.lens_now().map_or(0, |l| l.photos.len());
                self.prefs.raw = i >= n;
                if i < n {
                    self.prefs.photo = i;
                }
            }
            Tool::Size => {
                if let Some(f) = self.films().get(i).copied() {
                    if self.mode == Mode::SloMo { self.prefs.slow = f } else { self.prefs.film = f }
                    self.veil_on();
                }
            }
            _ => {}
        }
        self.tick();
        self.keep();
    }
    /// The whole list, for the row of round samples: 0 is none.
    pub(crate) fn look_at(i: usize) -> Option<&'static Look> {
        LOOKS.get(i.wrapping_sub(1))
    }
    /// The back gesture closes what is open. False when there is nothing left to close.
    pub fn back(&mut self) -> bool {
        if self.sheet.to > 0.0 && self.shelf {
            self.act(Act::Shelf(false));
        } else if self.sheet.to > 0.0 {
            self.act(Act::Settings(false));
        } else if self.tool.is_some() {
            self.act(Act::PanelBack);
        } else if self.panel.to > 0.0 {
            self.open_panel(false);
        } else if self.countdown.take().is_some() || self.pano.take().is_some() || self.sphere.take().is_some() {
        } else if self.recording {
            self.rig.send(Cmd::Record(false));
        } else {
            return false;
        }
        true
    }
    /// The back key: true when it was for the app. Pressing and letting go get the same answer.
    pub fn back_key(&mut self, down: bool) -> bool {
        if down {
            self.back_taken = self.back();
        }
        self.back_taken
    }
    /// For the lab: does what a button does, wherever it is.
    pub fn act_for_tests(&mut self, a: Act) {
        self.act(a);
    }
    pub fn trouble(&mut self, t: &str) {
        self.say(t);
    }
    pub fn moving(&self) -> bool {
        self.zoom.moving()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_of_an_earlier_version_get_the_new_arrangement() {
        let old = br#"{"flash":"Off","pins":["Flash","Live"],"grid":true}"#;
        let p = Prefs::read(old).unwrap();
        assert_eq!((p.pins.clone(), p.layout, p.classic, p.grid, p.flash), (Prefs::default().pins, LAYOUT, false, true, Flash::Off));
        // The best photos are the usual now, but who had it off keeps it off, and may choose less.
        let hdr = |j: &str| Prefs::read(j.as_bytes()).unwrap().hdr;
        assert_eq!([hdr(r#"{"hdr":1,"layout":1}"#), hdr(r#"{"hdr":0,"layout":1}"#), hdr(r#"{"hdr":1,"layout":2}"#), hdr("{}")], [2, 0, 1, 2]);
        // Colours as the owner likes them, also where nothing was chosen before.
        assert_eq!((p.vivid, p.warm), (0.21, 0.10));
        // What the owner chooses from then on stays.
        let mine = Prefs { pins: vec![Tool::Grid], classic: true, vivid: 0.0, warm: -0.3, ..p };
        assert_eq!(Prefs::read(&serde_json::to_vec(&mine).unwrap()), Some(mine));
    }
}
