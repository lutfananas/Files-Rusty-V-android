//! The app: state, gestures and what every action does. Screens live in the submodules.
pub mod core;
mod editor;
mod film;
mod grid;
mod home;
mod jobs;
mod live;
pub use jobs::render;
pub use live::Lv;
pub use show::{Choice, Music, film_items};
mod overlay;
mod pages;
mod shared;
mod show;
mod viewer;

pub use self::core::*;
use crate::edit::Recipe;
use crate::gfx::*;
use crate::movie::Progress;
use crate::library::{self, Filter, Library, Moment, Part, Source};
use crate::platform::{Access, Haptic, Platform};
use crate::share::{Hub, Level};
use crate::util::{self, tr};
use crate::work::{Inbox, Waker};
use editor::Editor;
use grid::GridView;
use jobs::Done;
use overlay::{Menu, Prompt};
use show::Show;
use std::{collections::BTreeSet, collections::HashMap, sync::Arc};
use viewer::Viewer;

/// Everything a touch can ask for.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Nothing,
    Access,
    Tab(usize),
    Zone(usize),
    ZoneTo(usize, i64),
    Open(u64),
    Peek(u64),
    Toggle(u64),
    Go(Box<Go>),
    Back,
    Select(bool),
    SelectAll,
    Menu(M),
    CloseMenu,
    Filter(Filter),
    Fold(&'static str),
    Section(&'static str, i32),
    Op(Op),
    // viewer
    Close,
    ViewTap,
    ViewHold,
    Info,
    Play,
    Mute,
    /// The photo gains depth and moves with the phone.
    Scene,
    Rate(u8),
    Ask(Ask),
    Map,
    DropWord(String),
    // editor
    Edit,
    Ed(Ed),
    // slideshow
    Show(ShowAct),
    // search
    Query(String),
    ClearRecent,
    // overlays
    PromptOk,
    PromptCancel,
    // settings
    Theme(u8),
    Square(bool),
    Indexing(bool),
    PasteEdits,
    MergeDup(usize),
    MergeAll,
    Dismiss,
    Sh(Sh),
    Text(live::Tx),
    Live(live::Lv),
    Stars(bool),
    /// Which photos of the shared album on screen.
    Part(Part),
    /// Hands text to another app.
    SendText(String),
    /// Gives up on the video being written.
    StopFilm,
    WideFilm,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Go {
    Grid(Source),
    Albums,
    People,
    Memories,
    Trips,
    Duplicates,
    Settings,
    Customize,
    Shared,
    /// Who may see a shared album, and how they get there.
    Invite(u32),
}
/// Shared albums.
#[derive(Clone, Debug, PartialEq)]
pub enum Sh {
    New(String, Vec<u64>),
    Add(u32),
    Out(u32),
    On(u32, bool),
    Expire(u32, bool),
    Places(u32, bool),
    /// What new guests may do, or one of them.
    Level(u32, Option<u32>, Level),
    Kick(u32, u32),
    NewLink(u32),
    Drop(u32),
    Net,
    Talk,
    Hush,
    React(String),
    Unsay(u32),
}
#[derive(Clone, Debug, PartialEq)]
pub enum M {
    Filter,
    Stars,
    Viewer,
    Selected,
    Page(Source),
    AddTo,
    Album(u32),
    DropAlbum(u32),
    Person(u32),
    Aspect,
    EditMore,
    Extend,
    Discard,
    Show,
    ShowStyle,
    Music,
    Songs,
    AddShared,
    Level(u32, Option<u32>),
    Relink(u32),
    DropShared(u32),
    Live,
    By(u32, Part),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    Share,
    Fav(bool),
    Hide(bool),
    Trash,
    Restore,
    Delete,
    AddTo(u32),
    NewAlbum,
    OutOf(u32),
    Wallpaper,
    OpenWith,
    CopyEdits,
    PasteEdits,
    Revert,
    Duplicate,
    Play,
    KeepAsCover(u32),
    DropAlbum(u32),
    /// The picture a video stands at becomes a photo.
    Frame,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    NewAlbum,
    RenameAlbum(u32),
    NamePerson(u32),
    Caption,
    Word,
    NewShared,
    RenameShared(u32),
    Host,
    Emoji(u32, u64),
    Say(u32, u64),
}
#[derive(Clone, Debug, PartialEq)]
pub enum Ed {
    Tab(usize),
    Adj(usize),
    Auto,
    Look(usize),
    Undo,
    Redo,
    Cancel,
    Discard,
    Done,
    Reset,
    Copy,
    Paste,
    Aspect(f32),
    Turn,
    Flip,
    Dial(usize),
    Extend(u8),
    Tool(u8),
    Ink(u32),
    Width(u8),
    Pad,
    Compare,
    ClearInk,
    /// Which of the tools in the Tools tab.
    Pick(usize),
    Focus,
    Recenter,
    Reframe,
    // videos
    Play,
    Frame,
    Film(usize),
    Speed(f32),
}
#[derive(Clone, Debug, PartialEq)]
pub enum ShowAct {
    Start(Box<Moment>),
    Tap,
    Pause,
    Style(u8),
    Pace(u8),
    Loop,
    Music(Music),
    /// Pick from the songs on the phone.
    Songs,
    /// Write it to a video file.
    Save,
    Close,
}

// Drag targets.
pub const D_VIEW: u32 = 1;
/// Across the text of a photo.
pub const D_TEXT: u32 = 40;
pub const D_STRIP: u32 = 2;
pub const D_TABS: u32 = 3;
pub const D_SCRUB: u32 = 4;
pub const D_SELECT: u32 = 5;
pub const D_INFO: u32 = 6;
pub const D_VIDEO: u32 = 7;
pub const D_DIAL: u32 = 8;
pub const D_PAD: u32 = 9;
pub const D_CROP: u32 = 10;
pub const D_BRUSH: u32 = 11;
pub const D_LOOK: u32 = 12;
pub const D_CAM: u32 = 13;
pub const D_TRIM: u32 = 14;

pub enum Page {
    Grid(Box<GridView>),
    Other(Go),
}
pub struct Nav {
    pub page: Page,
    pub id: u32,
    pub x: Spring, // 0 off to the right, 1 in place
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Phase {
    Down,
    Move,
    Up,
    Cancel,
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Idle,
    Pending,
    Scroll(u32, bool),
    Drag(u32),
    Back,
    Pinch,
    Dead,
}
struct Touch {
    /// Seconds the finger has rested, in drawn time: when frames are late, a waiting
    /// finger-up must not turn into a hold.
    held: f32,
    pts: Vec<(i32, f32, f32)>,
    mode: Mode,
    start: (f32, f32),
    last: (f32, f32),
    long: Option<Act>,
    vs: Option<u32>,
    hs: Option<u32>,
    drag: Option<(u32, Axis)>,
    track: Tracker,
    pinch: (f32, f32, f32), // distance at the start, last centre
}

/// Lists built from the library, rebuilt when it changes.
#[derive(Default)]
pub struct Cache {
    ver: u64,
    pub memories: Vec<Moment>,
    pub trips: Vec<Moment>,
    pub people: Vec<(u32, u64, [f32; 4], usize)>,
    pub days: Vec<(i64, u64, usize)>,
    pub folders: Vec<(String, u64, usize)>,
    pub dups: Vec<Vec<u64>>,
    pub months: Vec<home::Month>,
    pub years: Vec<(i32, u64, usize)>,
    pub counts: HashMap<&'static str, usize>,
    pub total: (usize, usize),
}

pub struct App {
    pub ui: Ui,
    pub lib: Library,
    pub ver: u64,
    pub cache: Cache,
    tab: usize,
    tab_x: Spring,
    tab_lens: Spring,
    stacks: [Vec<Nav>; 3],
    next_id: u32,
    library: Option<Box<GridView>>,
    results: Option<Box<GridView>>,
    zone: usize,
    zone_x: Spring,
    bar: Spring, // 0 tab bar, 1 compact bar with Years / Months / All
    filter: Filter,
    sel: Option<BTreeSet<u64>>,
    sel_x: Spring,
    sweep: Option<(usize, usize, bool, BTreeSet<u64>)>,
    /// Where each photo was drawn last frame, for zoom transitions.
    cells: Vec<(u64, Rect)>,
    viewer: Option<Viewer>,
    editor: Option<Editor>,
    show: Option<Show>,
    menu: Option<Menu>,
    prompt: Option<Prompt>,
    toast: Option<(String, f64, Spring)>,
    query: String,
    typing: bool,
    touch: Touch,
    scrub: Spring,
    done: Inbox<Done>,
    access: Access,
    loaded: bool,
    loading: bool,
    reload_again: bool,
    dirty_user: Option<f64>,
    indexer: jobs::Indexer,
    saving: usize,
    /// The video being written, whether its pill shows, and when it was last wide.
    film: Option<(Arc<Progress>, Spring)>,
    film_wide: (f64, Spring),
    metas: HashMap<u64, crate::meta::Meta>,
    /// Writing found in photos looked at; `None` while it is being read.
    reads: HashMap<u64, Option<std::rc::Rc<Vec<crate::ml::text::Line>>>>,
    unlocked: bool,        // the private pages are open
    want: Option<Source>, // private page waiting for the device lock
    find: Spring, // search field open
    kb: Spring,
    heights: HashMap<u32, f32>,
    hub: Arc<Hub>,
    hub_ver: u64,
    hub_at: f64,
    /// When to ask for the local network.
    net_at: Option<f64>,
    talk: Option<shared::Talk>,
    code: shared::Code,
    songs: Vec<crate::platform::Song>,
    want_songs: bool,
    asked_songs: bool,
    last_tab: usize,
    last_pos: f32,
}

impl App {
    pub fn new(gpu: Renderer, plat: Arc<dyn Platform>, wake: Waker, font_dirs: &[&'static str]) -> Self {
        let dir = plat.data_dir();
        let mut lib = Library::default();
        lib.user = library::load(&dir, "user.json");
        lib.index = library::load(&dir, "index.json");
        (lib.offset, lib.now) = (plat.utc_offset(), plat.now());
        if lib.user.columns == 0 || lib.user.columns > 4 {
            lib.user.columns = 1;
        }
        let access = plat.access();
        let indexer = jobs::Indexer::new(&lib);
        let columns = lib.user.columns;
        let hub = Hub::new(plat.clone(), wake.clone());
        let mut a = App {
            ui: Ui::new(gpu, plat, wake, font_dirs),
            lib,
            ver: 1,
            cache: Cache::default(),
            tab: 0,
            tab_x: Spring::new(0.0, 0.34, 0.78),
            tab_lens: Spring::new(0.0, 0.32, 0.8),
            stacks: [vec![], vec![], vec![]],
            next_id: 100,
            library: Some(Box::new(GridView::new(Source::All, 1, columns))),
            results: None,
            zone: 2,
            zone_x: Spring::new(2.0, 0.38, 0.92),
            bar: Spring::new(0.0, 0.42, 0.80),
            filter: Filter::default(),
            sel: None,
            sel_x: Spring::new(0.0, 0.34, 0.86),
            sweep: None,
            cells: vec![],
            viewer: None,
            editor: None,
            show: None,
            menu: None,
            prompt: None,
            toast: None,
            query: String::new(),
            typing: false,
            touch: Touch { pts: vec![], mode: Mode::Idle, start: (0.0, 0.0), held: 0.0, last: (0.0, 0.0), long: None, vs: None, hs: None, drag: None, track: Tracker::default(), pinch: (1.0, 0.0, 0.0) },
            scrub: Spring::new(0.0, 0.3, 0.9),
            done: Inbox::default(),
            access,
            loaded: false,
            loading: false,
            reload_again: false,
            dirty_user: None,
            indexer,
            saving: 0,
            film: None,
            film_wide: (0.0, Spring::new(1.0, 0.42, 0.82)),
            metas: HashMap::new(),
            reads: HashMap::new(),
            unlocked: false,
            want: None,
            find: Spring::new(0.0, 0.40, 0.86),
            kb: Spring::new(0.0, 0.32, 1.0),
            heights: HashMap::new(),
            hub,
            hub_ver: 0,
            hub_at: -100.0,
            net_at: None,
            talk: None,
            code: None,
            songs: vec![],
            want_songs: false,
            asked_songs: false,
            last_tab: 0,
            last_pos: 0.0,
        };
        a.set_theme();
        a.reload();
        a
    }

    pub fn set_theme(&mut self) {
        let dark = match self.lib.user.theme {
            1 => false,
            2 => true,
            _ => self.ui.plat.dark(),
        };
        self.ui.th = Theme::new(dark);
    }
    /// The app came to the front, or the system said the media store changed.
    pub fn resumed(&mut self) {
        self.lib.offset = self.ui.plat.utc_offset();
        self.lib.now = self.ui.plat.now();
        self.set_theme();
        let a = self.ui.plat.access();
        if a != self.access {
            self.access = a;
        }
        self.reload();
        self.hub.sync();
        if self.want_songs {
            self.find_songs();
        }
        if let Some(s) = self.want.take() {
            if self.ui.plat.unlocked() {
                self.unlocked = true;
                self.act(Act::Go(Box::new(Go::Grid(s))));
            }
        }
    }
    /// Hidden and Recently Deleted lock again whenever the app leaves the screen, which a
    /// system sheet over it does not count as.
    pub fn lock(&mut self) {
        self.unlocked = false;
        for s in &mut self.stacks {
            s.retain(|n| !matches!(&n.page, Page::Grid(g) if g.src.private()));
        }
        let seen = self.viewer.as_ref().and_then(|v| v.id());
        if seen.is_some_and(|i| self.lib.user.hidden.contains(&i) || !self.lib.by_id.contains_key(&i)) {
            self.viewer = None;
            self.menu = None;
        }
    }
    pub fn paused(&mut self) {
        if let Some(v) = &mut self.viewer {
            v.pause();
        }
        if let Some(s) = &mut self.show {
            s.pause(true);
        }
        if let Some(e) = &mut self.editor {
            e.pause_film();
        }
        self.ui.plat.keep_awake(false);
        self.save_user();
        self.indexer.save(&self.lib, &self.ui.plat.data_dir());
    }
    /// Photos still waiting for recognition.
    pub fn unseen(&self) -> usize {
        self.indexer.left()
    }
    /// Light or white icons in the status bar.
    pub fn light_bars(&self) -> bool {
        self.editor.is_some() || self.show.is_some() || self.ui.th.dark || self.viewer.as_ref().is_some_and(|v| v.chrome.to < 0.5 && v.open.to > 0.5)
    }
    pub fn immersive(&self) -> bool {
        self.show.is_some() || (self.editor.is_none() && self.viewer.as_ref().is_some_and(|v| v.chrome.to < 0.5 && v.open.to > 0.5))
    }

    pub fn changed(&mut self) {
        self.ver += 1;
        self.dirty_user = Some(self.ui.time);
    }
    fn save_user(&mut self) {
        if self.dirty_user.take().is_some() {
            if let Err(e) = library::store(&self.ui.plat.data_dir(), "user.json", &self.lib.user) {
                log::error!("saving user data: {e}");
            }
        }
    }
    pub fn say(&mut self, s: impl Into<String>) {
        let mut x = Spring::new(0.0, 0.4, 0.8);
        x.to = 1.0;
        self.toast = Some((s.into(), self.ui.time, x));
    }

    // ----------------------------------------------------------------------- touch
    /// Positions are in points, `t` in seconds.
    pub fn touch(&mut self, id: i32, phase: Phase, x: f32, y: f32, t: f64) {
        self.ui.finger = (x, y);
        match phase {
            Phase::Down => {
                self.touch.pts.retain(|p| p.0 != id);
                self.touch.pts.push((id, x, y));
                match self.touch.pts.len() {
                    1 => self.down(x, y, t),
                    2 => self.pinch_begin(t),
                    _ => {}
                }
            }
            Phase::Move => {
                let Some(p) = self.touch.pts.iter_mut().find(|p| p.0 == id) else { return };
                (p.1, p.2) = (x, y);
                if self.touch.mode == Mode::Pinch {
                    self.pinch_move();
                } else if self.touch.pts[0].0 == id {
                    self.moved(x, y, t);
                }
            }
            Phase::Up | Phase::Cancel => {
                let known = self.touch.pts.iter().any(|p| p.0 == id);
                let first = self.touch.pts.first().is_some_and(|p| p.0 == id);
                self.touch.pts.retain(|p| p.0 != id);
                if !known {
                    return;
                }
                if self.touch.mode == Mode::Pinch {
                    self.pinch(Ph::End, 1.0, 0.0, 0.0, 0.0, 0.0);
                    self.touch.mode = Mode::Dead;
                } else if first {
                    self.up(x, y, t, phase == Phase::Cancel);
                }
                if self.touch.pts.is_empty() {
                    self.touch.mode = Mode::Idle;
                }
            }
        }
    }
    fn down(&mut self, x: f32, y: f32, t: f64) {
        let tc = &mut self.touch;
        tc.start = (x, y);
        tc.last = (x, y);
        tc.held = 0.0;
        tc.mode = Mode::Pending;
        tc.track.clear();
        tc.track.push(t, x, y);
        (tc.long, tc.vs, tc.hs, tc.drag) = (None, None, None, None);
        self.ui.press = None;
        self.ui.press_amt.snap(0.0);
        let mut tap: Option<(Act, Rect)> = None;
        for h in self.ui.hits.iter().rev().filter(|h| h.r.contains(x, y)) {
            match &h.what {
                What::Tap(a) if tap.is_none() => tap = Some((a.clone(), h.r)),
                What::Hold(a, l) if tap.is_none() => {
                    tap = Some((a.clone(), h.r));
                    tc.long = Some(l.clone());
                }
                What::Scroll(id, true) if tc.hs.is_none() && tc.drag.is_none() => tc.hs = Some(*id),
                What::Scroll(id, false) if tc.vs.is_none() && tc.drag.is_none() => tc.vs = Some(*id),
                What::Drag(id, a) if tc.drag.is_none() => tc.drag = Some((*id, *a)),
                What::Block => break,
                _ => {}
            }
        }
        // Touching a gliding list stops it, and does nothing else.
        let mut caught = false;
        for id in [tc.vs, tc.hs].into_iter().flatten() {
            if let Some(s) = self.ui.scrolls.get_mut(&id) {
                caught |= s.vel.abs() > 60.0;
                s.vel = 0.0;
            }
        }
        if caught {
            tc.long = None;
            return;
        }
        if let Some((act, r)) = tap {
            self.ui.press = Some(Press { act, r });
            self.ui.press_amt.to = 1.0;
        }
    }
    fn moved(&mut self, x: f32, y: f32, t: f64) {
        self.touch.track.push(t, x, y);
        let (sx, sy) = self.touch.start;
        let (tx, ty) = (x - sx, y - sy);
        if self.touch.mode == Mode::Pending {
            if tx.hypot(ty) < 8.0 {
                return;
            }
            let h = tx.abs() > ty.abs();
            let can_back = self.can_swipe_back();
            let tc = &mut self.touch;
            let drag = tc.drag.filter(|(_, a)| match a {
                Axis::Any => true,
                Axis::H => h,
                Axis::V => !h,
            });
            let scroll = if h { tc.hs.map(|s| (s, true)) } else { tc.vs.map(|s| (s, false)) };
            tc.mode = if let Some((d, _)) = drag {
                Mode::Drag(d)
            } else if let Some((s, h)) = scroll {
                Mode::Scroll(s, h)
            } else if h && tx > 0.0 && can_back {
                Mode::Back
            } else {
                Mode::Dead
            };
            tc.long = None;
            tc.last = (x, y);
            self.release_press();
            match self.touch.mode {
                Mode::Scroll(id, _) => {
                    if let Some(s) = self.ui.scrolls.get_mut(&id) {
                        s.begin();
                    }
                }
                Mode::Drag(id) => self.drag(id, Dr { ph: Ph::Begin, x, y, dx: 0.0, dy: 0.0, tx, ty, vx: 0.0, vy: 0.0 }),
                _ => {}
            }
            return;
        }
        let (dx, dy) = (x - self.touch.last.0, y - self.touch.last.1);
        self.touch.last = (x, y);
        match self.touch.mode {
            Mode::Scroll(id, h) => {
                if let Some(s) = self.ui.scrolls.get_mut(&id) {
                    s.by(if h { dx } else { dy });
                }
            }
            Mode::Drag(id) => self.drag(id, Dr { ph: Ph::Move, x, y, dx, dy, tx, ty, vx: 0.0, vy: 0.0 }),
            Mode::Back => {
                let w = self.ui.cv.w;
                if let Some(n) = self.stacks[self.tab].last_mut() {
                    n.x.snap((1.0 - (tx - 8.0) / w).clamp(0.0, 1.0));
                }
            }
            _ => {}
        }
    }
    fn release_press(&mut self) {
        self.ui.press_amt.to = 0.0;
    }
    fn up(&mut self, x: f32, y: f32, t: f64, cancel: bool) {
        let (vx, vy) = if cancel { (0.0, 0.0) } else { self.touch.track.velocity(t) };
        let (sx, sy) = self.touch.start;
        self.release_press();
        self.touch.long = None;
        match self.touch.mode {
            Mode::Pending if !cancel => {
                if let Some(p) = &self.ui.press {
                    if p.r.inset(-14.0).contains(x, y) {
                        // A quick tap still shows its bounce.
                        self.ui.press_amt.x = self.ui.press_amt.x.max(0.7);
                        let a = p.act.clone();
                        self.act(a);
                    }
                }
            }
            Mode::Scroll(id, h) => {
                if let Some(s) = self.ui.scrolls.get_mut(&id) {
                    s.end(if h { vx } else { vy });
                }
            }
            Mode::Drag(id) => self.drag(id, Dr { ph: Ph::End, x, y, dx: 0.0, dy: 0.0, tx: x - sx, ty: y - sy, vx, vy }),
            Mode::Back => {
                let w = self.ui.cv.w;
                if let Some(n) = self.stacks[self.tab].last_mut() {
                    let go = !cancel && (vx > 500.0 || (n.x.x < 0.55 && vx > -300.0));
                    n.x.to = if go { 0.0 } else { 1.0 };
                    n.x.v = -vx / w;
                }
            }
            _ => {}
        }
        self.touch.mode = Mode::Idle;
    }
    fn can_swipe_back(&self) -> bool {
        self.viewer.is_none() && self.editor.is_none() && self.show.is_none() && self.menu.is_none() && self.prompt.is_none() && self.sel.is_none() && self.stacks[self.tab].last().is_some_and(|n| n.x.to == 1.0)
    }
    fn span_of(&self) -> (f32, f32, f32) {
        let (a, b) = (self.touch.pts[0], self.touch.pts[1]);
        ((a.1 - b.1).hypot(a.2 - b.2).max(20.0), (a.1 + b.1) / 2.0, (a.2 + b.2) / 2.0)
    }
    fn pinch_begin(&mut self, _t: f64) {
        match self.touch.mode {
            Mode::Scroll(id, _) => {
                if let Some(s) = self.ui.scrolls.get_mut(&id) {
                    s.end(0.0);
                }
            }
            Mode::Drag(id) => {
                let (x, y) = self.touch.last;
                self.drag(id, Dr { ph: Ph::End, x, y, dx: 0.0, dy: 0.0, tx: 0.0, ty: 0.0, vx: 0.0, vy: 0.0 });
            }
            Mode::Back => {
                if let Some(n) = self.stacks[self.tab].last_mut() {
                    n.x.to = 1.0;
                }
            }
            _ => {}
        }
        self.release_press();
        self.ui.press = None;
        self.touch.long = None;
        self.touch.mode = Mode::Pinch;
        let s = self.span_of();
        self.touch.pinch = s;
        self.pinch(Ph::Begin, 1.0, s.1, s.2, 0.0, 0.0);
    }
    fn pinch_move(&mut self) {
        let s = self.span_of();
        let p = self.touch.pinch;
        self.touch.pinch = (p.0, s.1, s.2);
        self.pinch(Ph::Move, s.0 / p.0, s.1, s.2, s.1 - p.1, s.2 - p.2);
    }
    fn pinch(&mut self, ph: Ph, k: f32, x: f32, y: f32, dx: f32, dy: f32) {
        if self.menu.is_some() || self.prompt.is_some() || self.show.is_some() {
            return;
        }
        if let Some(e) = &mut self.editor {
            return e.pinch(ph, k, x, y, dx, dy, self.ui.cv.screen());
        }
        if let Some(v) = &mut self.viewer {
            return v.pinch(ph, k, x, y, dx, dy, self.ui.cv.screen());
        }
        let ui = &mut self.ui;
        let g = match self.stacks[self.tab].last_mut() {
            Some(Nav { page: Page::Grid(g), .. }) => Some(g),
            Some(_) => None,
            None if self.tab == 0 && self.zone == 2 => self.library.as_mut(),
            None if self.tab == 2 => self.results.as_mut(),
            None => None,
        };
        if let Some(g) = g {
            g.pinch(ui, ph, k, x, y);
            if ph == Ph::End && g.level() < 4 {
                self.lib.user.columns = g.level();
                self.dirty_user = Some(self.ui.time);
            }
        }
    }
    fn drag(&mut self, id: u32, d: Dr) {
        match id {
            D_TEXT | D_VIEW | D_STRIP | D_INFO | D_VIDEO => {
                if let Some(mut v) = self.viewer.take() {
                    v.drag(self, id, d);
                    self.viewer = Some(v);
                }
            }
            D_DIAL | D_PAD | D_CROP | D_BRUSH | D_LOOK | D_CAM | D_TRIM => {
                if let Some(mut e) = self.editor.take() {
                    e.drag(self, id, d);
                    self.editor = Some(e);
                }
            }
            D_TABS => self.drag_tabs(d),
            D_SCRUB => self.drag_scrub(d),
            D_SELECT => self.drag_select(d),
            _ => {}
        }
    }

    /// Android's back gesture. `false` means there is nothing left to close.
    pub fn back(&mut self) -> bool {
        if self.prompt.is_some() {
            self.act(Act::PromptCancel);
        } else if self.menu.as_ref().is_some_and(|m| m.x.to > 0.0) {
            self.act(Act::CloseMenu);
        } else if self.talk.as_ref().is_some_and(|t| t.x.to > 0.0) {
            self.act(Act::Sh(Sh::Hush));
        } else if self.viewer.as_mut().is_some_and(|v| self.show.is_none() && self.editor.is_none() && v.back()) {
            // The text of the photo was open.
        } else if self.show.is_some() {
            self.act(Act::Show(ShowAct::Close));
        } else if self.editor.is_some() {
            self.act(Act::Ed(Ed::Cancel));
        } else if let Some(v) = &mut self.viewer {
            if v.info.to > 0.0 {
                v.info.to = 0.0;
            } else {
                self.act(Act::Close);
            }
        } else if self.sel.is_some() {
            self.act(Act::Select(false));
        } else if self.typing {
            self.stop_typing();
        } else if self.stacks[self.tab].iter().any(|n| n.x.to == 1.0) {
            self.act(Act::Back);
        } else if self.tab == 0 && self.zone != 2 {
            self.act(Act::Zone(2));
        } else if self.tab != 0 {
            self.act(Act::Tab(0));
        } else {
            return false;
        }
        true
    }

    // --------------------------------------------------------------------- actions
    /// What the current command applies to: the menu's photo, the open photo, or the selection.
    pub fn targets(&self) -> Vec<u64> {
        if let Some(p) = self.menu.as_ref().filter(|m| m.x.to > 0.0).and_then(|m| m.peek.as_ref()) {
            return vec![p.0];
        }
        if let Some(v) = &self.viewer {
            return v.id().into_iter().collect();
        }
        self.sel.iter().flatten().copied().collect()
    }
    pub fn stop_typing(&mut self) {
        self.typing = false;
        self.ui.plat.keyboard(None);
        let q = self.query.trim().to_owned();
        if q.len() > 1 && self.results.as_ref().is_some_and(|g| !g.ids.is_empty()) {
            let r = &mut self.lib.user.recent;
            r.retain(|x| *x != q);
            r.insert(0, q);
            r.truncate(8);
            self.dirty_user = Some(self.ui.time);
        }
    }

    pub fn act(&mut self, a: Act) {
        let keep_menu = matches!(a, Act::Menu(_) | Act::Peek(_) | Act::Filter(_) | Act::Nothing);
        if let Some(m) = &mut self.menu {
            m.fresh = false;
        }
        self.run_act(a);
        if !keep_menu {
            if let Some(m) = self.menu.as_mut().filter(|m| !m.fresh) {
                m.x.to = 0.0;
            }
        }
    }
    fn run_act(&mut self, a: Act) {
        match a {
            Act::Nothing | Act::CloseMenu => {}
            Act::Access => self.ui.plat.request_access(),
            Act::Tab(t) => {
                self.ui.haptic(Haptic::Tick);
                if t == self.tab {
                    // Second tap: up one level, or back to the newest photo.
                    if self.stacks[t].iter().any(|n| n.x.to == 1.0) {
                        self.act(Act::Back);
                    } else if t == 0 {
                        self.act(Act::Zone(2));
                        if let Some(s) = self.ui.scrolls.get_mut(&1) {
                            let end = s.max;
                            if (end - s.pos) > 4000.0 {
                                s.jump(end - 2500.0);
                            }
                            s.go(end);
                        }
                    } else if let Some(s) = self.ui.scrolls.get_mut(&(t as u32 * 10)) {
                        s.go(0.0);
                    }
                }
                self.act(Act::Select(false));
                if self.tab != 2 {
                    self.last_tab = self.tab;
                }
                self.tab = t;
                self.find.to = (t == 2) as u8 as f32;
                if t < 2 {
                    self.tab_x.to = t as f32;
                }
                self.bar.to = 0.0;
                if t == 2 {
                    self.typing = true;
                    let q = self.query.clone();
                    self.ui.plat.keyboard(Some(&q));
                } else if self.typing {
                    self.stop_typing();
                }
            }
            Act::Zone(z) => {
                self.ui.haptic(Haptic::Tick);
                self.zone = z;
                self.zone_x.to = z as f32;
            }
            Act::ZoneTo(z, key) => self.zone_to(z, key),
            Act::Open(id) => self.open(id),
            Act::Peek(id) => {
                self.ui.haptic(Haptic::Tap);
                self.peek(id);
            }
            Act::Toggle(id) => {
                self.ui.haptic(Haptic::Tick);
                if let Some(s) = &mut self.sel {
                    if !s.remove(&id) {
                        s.insert(id);
                    }
                }
            }
            Act::Go(g) => self.go(*g),
            Act::Back => {
                if let Some(n) = self.stacks[self.tab].iter_mut().rev().find(|n| n.x.to == 1.0) {
                    n.x.to = 0.0;
                }
                self.sel = None;
            }
            Act::Select(on) => self.sel = on.then(BTreeSet::new),
            Act::SelectAll => {
                let ids = self.current_ids();
                if let Some(s) = &mut self.sel {
                    if s.len() == ids.len() { s.clear() } else { s.extend(ids.iter()) }
                }
            }
            Act::Menu(m) => self.open_menu(m),
            Act::Filter(f) => {
                self.ui.haptic(Haptic::Tick);
                self.filter = f;
                self.ver += 1;
                self.open_menu(M::Filter);
            }
            Act::Fold(s) => {
                let c = &mut self.lib.user.collapsed;
                if !c.remove(s) {
                    c.insert(s.to_owned());
                }
                self.dirty_user = Some(self.ui.time);
            }
            Act::Section(s, d) => {
                self.ui.haptic(Haptic::Tick);
                let mut order = self.sections();
                if d == 0 {
                    if !self.lib.user.off.remove(s) {
                        self.lib.user.off.insert(s.to_owned());
                    }
                } else if let Some(i) = order.iter().position(|x| *x == s) {
                    let j = (i as i32 + d).clamp(0, order.len() as i32 - 1) as usize;
                    order.swap(i, j);
                }
                self.lib.user.order = order.into_iter().map(str::to_owned).collect();
                self.dirty_user = Some(self.ui.time);
            }
            Act::Op(o) => self.op(o),
            Act::Close => {
                if let Some(v) = &mut self.viewer {
                    v.close();
                    let id = v.id();
                    self.reveal(id);
                }
            }
            Act::ViewTap | Act::ViewHold | Act::Info | Act::Play | Act::Mute | Act::Scene | Act::Rate(_) | Act::Map | Act::DropWord(_) | Act::Dismiss | Act::Text(_) => {
                if let Some(mut v) = self.viewer.take() {
                    v.act(self, a);
                    self.viewer = Some(v);
                }
            }
            Act::Ask(k) => self.ask(k),
            Act::PromptOk => self.prompt_ok(),
            Act::PromptCancel => {
                if let Some(p) = &mut self.prompt {
                    p.x.to = 0.0;
                }
                self.ui.plat.keyboard(None);
            }
            Act::Edit => {
                if let Some(id) = self.viewer.as_ref().and_then(|v| v.id()) {
                    self.start_editor(id);
                }
            }
            Act::Ed(e) => {
                if let Some(mut ed) = self.editor.take() {
                    ed.act(self, e);
                    self.editor = Some(ed);
                }
            }
            Act::Show(s) => self.show_act(s),
            Act::Sh(s) => self.share_act(s),
            Act::Live(l) => self.live_act(l),
            Act::Stars(on) => {
                self.lib.user.stars = on;
                self.dirty_user = Some(self.ui.time);
            }
            Act::Part(p) => {
                if let Some(Nav { page: Page::Grid(g), .. }) = self.stacks[self.tab].iter_mut().rev().find(|n| n.x.to == 1.0) {
                    if let Source::Shared(_, x) = &mut g.src {
                        *x = p;
                    }
                }
                self.ver += 1;
            }
            Act::SendText(t) => self.ui.plat.send_text(&t),
            Act::Query(q) => {
                self.query = q.clone();
                self.ui.plat.keyboard(None);
                self.stop_typing();
                self.ver += 1;
            }
            Act::ClearRecent => {
                self.lib.user.recent.clear();
                self.dirty_user = Some(self.ui.time);
            }
            Act::Theme(t) => {
                self.lib.user.theme = t;
                self.set_theme();
                self.dirty_user = Some(self.ui.time);
            }
            Act::Square(on) => {
                self.lib.user.aspect = !on;
                self.dirty_user = Some(self.ui.time);
            }
            Act::Indexing(on) => {
                self.lib.user.no_index = !on;
                self.dirty_user = Some(self.ui.time);
            }
            Act::WideFilm => self.film_wide.0 = self.ui.time,
            Act::StopFilm => {
                if let Some((p, _)) = &self.film {
                    p.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                }
            }
            Act::PasteEdits => self.op(Op::PasteEdits),
            Act::MergeDup(i) => {
                let g = self.cache.dups.get(i).cloned().unwrap_or_default();
                self.merge(&[g]);
            }
            Act::MergeAll => {
                let g = self.cache.dups.clone();
                self.merge(&g);
            }
        }
    }

    /// Keeps the best picture of each group; the rest go to the trash with their favourites and captions merged in.
    fn merge(&mut self, groups: &[Vec<u64>]) {
        let mut gone = vec![];
        for g in groups {
            let weight = |id: &u64| self.lib.get(*id).map_or((0, 0), |m| (m.w as u64 * m.h as u64, m.size));
            let Some(keep) = g.iter().copied().max_by_key(|i| weight(i)) else { continue };
            let u = &mut self.lib.user;
            for id in g.iter().filter(|i| **i != keep) {
                if u.fav.contains(id) {
                    u.fav.insert(keep);
                }
                if let Some(c) = u.caption.get(id).cloned() {
                    u.caption.entry(keep).or_insert(c);
                }
                for a in &mut u.albums {
                    if a.items.contains(id) && !a.items.contains(&keep) {
                        a.items.push(keep);
                    }
                }
                gone.push(*id);
            }
        }
        self.changed();
        let items: Vec<_> = gone.iter().filter_map(|i| self.lib.get(*i).cloned()).collect();
        if !items.is_empty() {
            self.ui.plat.trash(&self.lib.with_originals(&items), true);
        }
    }

    fn go(&mut self, g: Go) {
        if let Go::Grid(s) = &g {
            if s.private() && !self.unlocked {
                if !self.ui.plat.unlocked() {
                    self.want = Some(s.clone());
                    self.ui.plat.unlock();
                    return;
                }
                self.unlocked = true;
            }
        }
        if self.typing {
            self.stop_typing();
        }
        self.next_id += 1;
        let mut x = Spring::new(0.0, 0.40, 0.98);
        x.to = 1.0;
        let page = match g {
            Go::Grid(s) => Page::Grid(Box::new(GridView::new(s, self.next_id * 16, self.lib.user.columns))),
            g => Page::Other(g),
        };
        self.stacks[self.tab].push(Nav { page, id: self.next_id, x });
        self.sel = None;
    }

    /// The photos of the screen on top.
    fn current_ids(&self) -> std::rc::Rc<Vec<u64>> {
        let g = match self.stacks[self.tab].iter().rev().find(|n| n.x.to == 1.0) {
            Some(Nav { page: Page::Grid(g), .. }) => Some(g),
            Some(_) => None,
            None if self.tab == 0 => self.library.as_ref(),
            None => self.results.as_ref(),
        };
        g.map(|g| g.ids.clone()).unwrap_or_default()
    }
    fn open(&mut self, id: u64) {
        let ids = self.current_ids();
        let i = match ids.iter().position(|x| *x == id) {
            Some(i) => i,
            None => return self.view(std::rc::Rc::new(vec![id]), 0),
        };
        self.view(ids, i);
    }
    fn view(&mut self, ids: std::rc::Rc<Vec<u64>>, i: usize) {
        if self.typing {
            self.stop_typing();
        }
        let lifted = self.menu.as_ref().filter(|m| m.peek.is_some_and(|p| p.0 == ids[i])).map(|m| m.lifted);
        let from = self.cells.iter().find(|c| c.0 == ids[i]).map(|c| c.1).unwrap_or_else(|| self.ui.cv.screen().inset(self.ui.cv.w * 0.35));
        let from = lifted.unwrap_or(from);
        let in_trash = self.lib.trash.iter().any(|m| m.id == ids[i]);
        self.viewer = Some(Viewer::new(ids, i, from, in_trash));
    }

    fn op(&mut self, o: Op) {
        let ids = self.targets();
        let items: Vec<_> = ids.iter().filter_map(|i| self.lib.get(*i).cloned()).collect();
        if items.is_empty() && !matches!(o, Op::NewAlbum | Op::DropAlbum(_)) {
            return;
        }
        let plat = self.ui.plat.clone();
        let mut leave = true;
        match o {
            Op::Share => {
                plat.share(&items);
                leave = false;
            }
            Op::Fav(on) => {
                self.ui.haptic(Haptic::Tap);
                ids.iter().for_each(|i| self.lib.set_fav(*i, on));
                if let Some(v) = &mut self.viewer {
                    v.beat(on);
                }
                self.changed();
            }
            Op::Hide(on) => {
                for i in &ids {
                    if on { self.lib.user.hidden.insert(*i); } else { self.lib.user.hidden.remove(i); }
                }
                self.changed();
                self.say(if on { tr("Moved to Hidden", "Dipindahkan ke Tersembunyi") } else { tr("Visible again", "Ditampilkan lagi") });
            }
            Op::Trash => plat.trash(&self.lib.with_originals(&items), true),
            Op::Restore => plat.trash(&self.lib.with_originals(&items), false),
            Op::Delete => plat.delete(&self.lib.with_originals(&items)),
            Op::AddTo(a) => {
                let mut name = String::new();
                if let Some(a) = self.lib.user.albums.iter_mut().find(|x| x.id == a) {
                    for i in &ids {
                        if !a.items.contains(i) {
                            a.items.push(*i);
                        }
                    }
                    name = a.name.clone();
                }
                self.changed();
                self.say(format!("{} “{}”", tr("Added to", "Ditambahkan ke"), name));
            }
            Op::NewAlbum => return self.ask(Ask::NewAlbum),
            Op::OutOf(a) => {
                if let Some(a) = self.lib.user.albums.iter_mut().find(|x| x.id == a) {
                    a.items.retain(|i| !ids.contains(i));
                }
                self.changed();
            }
            Op::Wallpaper => plat.set_wallpaper(&items[0]),
            Op::OpenWith => plat.open_with(&items[0]),
            Op::CopyEdits => {
                self.lib.user.copied = self.lib.user.edits.get(&ids[0]).map(|e| Recipe { crop: Default::default(), ops: vec![], marks: vec![], clip: Default::default(), ..e.recipe.clone() });
                self.changed();
                self.say(tr("Edits copied", "Editan disalin"));
            }
            Op::PasteEdits => {
                if let Some(r) = self.lib.user.copied.clone() {
                    for m in items {
                        self.export(m, r.clone());
                    }
                }
            }
            Op::Revert => {
                // The edited file goes; its original shows up again on reload.
                let e: Vec<_> = items.iter().filter(|m| self.lib.user.edits.contains_key(&m.id)).cloned().collect();
                for m in &e {
                    self.lib.hand_over(m.id, self.lib.user.edits[&m.id].original);
                }
                if !e.is_empty() {
                    self.changed();
                    plat.delete(&e);
                }
            }
            Op::Duplicate => self.duplicate(items),
            Op::Frame => {
                let at = self.viewer.as_ref().map_or(0, |v| v.time());
                self.save_frame(items[0].clone(), at, None);
            }
            Op::Play => {
                let days = ids.iter().filter_map(|i| self.lib.get(*i)).map(|m| m.taken);
                let sub = days.clone().min().zip(days.max()).filter(|_| ids.len() > 1).map(|d| util::span(d.0, d.1, self.lib.offset)).unwrap_or_default();
                let all = if ids.len() == 1 { self.viewer.as_ref().map_or(ids.clone(), |v| v.rest()) } else { ids.clone() };
                let m = Moment { title: tr("Slideshow", "Salindia").into(), sub, cover: ids[0], ids: all };
                self.sel = None;
                self.show_act(ShowAct::Start(Box::new(m)));
            }
            Op::KeepAsCover(a) => {
                // The first item is the cover.
                if let Some(a) = self.lib.user.albums.iter_mut().find(|x| x.id == a) {
                    a.items.retain(|i| *i != ids[0]);
                    a.items.insert(0, ids[0]);
                }
                self.changed();
                self.say(tr("Album cover changed", "Sampul album diganti"));
            }
            Op::DropAlbum(a) => {
                self.lib.user.albums.retain(|x| x.id != a);
                self.changed();
                self.act(Act::Back);
            }
        }
        if leave && self.sel.is_some() {
            self.sel = None;
        }
    }

    // ----------------------------------------------------------------------- frame
    /// Draws one frame; returns whether another should follow right away.
    pub fn frame(&mut self, w: u32, h: u32, scale: f32, now: f64, out: Option<(&wgpu::TextureView, wgpu::TextureFormat)>) -> bool {
        let gap = now - self.ui.time;
        self.ui.dt = if gap > 0.1 { 1.0 / 120.0 } else { gap.clamp(0.0005, 0.04) as f32 };
        self.ui.time = now;
        self.poll();
        // Long press.
        self.touch.held += self.ui.dt;
        if self.touch.mode == Mode::Pending && self.touch.long.is_some() {
            if self.touch.held > 0.36 {
                let a = self.touch.long.take().unwrap();
                self.touch.mode = Mode::Dead;
                self.release_press();
                self.act(a);
            } else {
                self.ui.busy = true;
            }
        }
        let waiting = self.ui.busy;
        self.ui.cv.begin(w, h, scale);
        self.ui.begin();
        self.ui.busy |= waiting && self.touch.long.is_some();
        self.draw();
        let light = [self.ui.light[0], self.ui.light[1], self.ui.th.dark as u8 as f32];
        let clear = self.ui.th.bg;
        self.ui.gpu.render(&mut self.ui.cv, w, h, clear, light, out);
        self.ui.busy
    }

    fn draw(&mut self) {
        self.refresh_cache();
        let covered = self.editor.as_ref().is_some_and(|e| e.open.x >= 1.0 && e.open.to == 1.0) || self.show.as_ref().is_some_and(|s| s.open.x >= 1.0 && s.open.to == 1.0);
        let see_home = !covered && self.viewer.as_ref().is_none_or(|v| v.see_through());
        if see_home {
            self.draw_home();
        }
        if let Some(mut v) = self.viewer.take() {
            if !covered {
                self.ui.hits.clear();
                v.draw(self);
            }
            if v.gone() {
                self.ui.busy = true;
            } else {
                self.viewer = Some(v);
            }
        }
        if let Some(mut e) = self.editor.take() {
            self.ui.hits.clear();
            let th = self.ui.th;
            self.ui.th = Theme::new(true);
            e.draw(self);
            self.ui.th = th;
            if e.open.to == 0.0 && e.open.x < 0.02 {
                self.ui.busy = true;
            } else {
                self.editor = Some(e);
            }
        }
        if let Some(mut s) = self.show.take() {
            self.ui.hits.clear();
            s.draw(self);
            if s.open.to == 0.0 && s.open.x < 0.02 {
                self.ui.plat.keep_awake(false);
                self.ui.busy = true;
            } else {
                self.show = Some(s);
            }
        }
        self.over_dark(Self::draw_overlays);
    }
}

/// "3 Photos, 1 Video"
pub fn count_text(photos: usize, videos: usize) -> String {
    let p = (photos > 0 || videos == 0).then(|| format!("{} {}", util::count(photos), if photos == 1 { tr("Photo", "Foto") } else { tr("Photos", "Foto") }));
    let v = (videos > 0).then(|| format!("{} {}", util::count(videos), if videos == 1 { tr("Video", "Video") } else { tr("Videos", "Video") }));
    [p, v].into_iter().flatten().collect::<Vec<_>>().join(", ")
}
