//! Lumina Camera on Android.
#![cfg(target_os = "android")]
mod clock;
mod engine;
mod phone;
mod session;
mod tape;

use camera::App;
use camera::rig::*;
use droid::android_activity::AndroidApp;
use camera::hold::{Do, Hold};
use droid::rate::{Held, prefer};
use droid::shell::{Env, Host, Key, Slot, run, setup};
use droid::tilt::Tilt;
use engine::{Engine, Msg, Shared};
use lumina::gfx::{Renderer, Tex};
use lumina::platform::Haptic;
use lumina::ui::Phase;
use lumina::util::tr;
use phone::Phone;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{Sender, channel};
use std::thread::JoinHandle;

/// The app's side of the engine.
#[derive(Default)]
struct Link {
    tx: Option<Sender<Msg>>,
    thread: Option<JoinHandle<()>>,
    lenses: Vec<Lens>,
    last: Option<Want>,
}
struct Rigged {
    link: Rc<RefCell<Link>>,
    shared: Arc<Shared>,
    phone: Arc<Phone>,
}
impl Rig for Rigged {
    fn lenses(&self) -> Vec<Lens> {
        self.link.borrow().lenses.clone()
    }
    fn want(&mut self, w: &Want) {
        let mut l = self.link.borrow_mut();
        if l.last.as_ref() != Some(w)
            && let Some(tx) = &l.tx
        {
            let _ = tx.send(Msg::Want(w.clone()));
            l.last = Some(w.clone());
        }
    }
    fn send(&mut self, c: Cmd) {
        if let Some(tx) = &self.link.borrow().tx {
            let _ = tx.send(Msg::Cmd(c));
        }
    }
    fn events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.shared.events.lock().unwrap())
    }
    fn frame(&mut self, show: &mut dyn FnMut(&Frame, Option<Arc<Tex>>)) -> bool {
        self.shared.show(show)
    }
    fn light(&self) -> Light {
        *self.shared.light.lock().unwrap()
    }
    fn gravity(&self) -> [f32; 3] {
        // Without a sensor: held upright.
        Tilt::gravity().unwrap_or([0.0, 9.81, 0.0])
    }
    fn held(&self) -> Option<[f32; 4]> {
        Tilt::held()
    }
    fn haptic(&self, h: Haptic) {
        self.phone.haptic(h);
    }
    fn sound(&self, which: u8) {
        self.phone.sound(which);
    }
    fn calm(&self) -> bool {
        self.phone.calm()
    }
    fn store(&self) -> Arc<dyn Store> {
        self.phone.clone()
    }
    fn open(&self, uri: Option<&str>) {
        self.phone.open(uri);
    }
    fn link(&self, text: &str) {
        self.phone.link(text);
    }
    fn ask_shelf(&self) {
        self.phone.ask_shelf();
    }
}

/// How smoothly the screen is drawn, for the log.
#[derive(Default)]
struct Pulse {
    since: f64,
}
impl Pulse {
    /// True if the app is behind the screen.
    fn beat(&mut self, shared: &Shared, gpu: f64) -> bool {
        let now = droid::shell::clock();
        let secs = now - self.since;
        let mut behind = false;
        if secs > 10.0 {
            let c = std::mem::take(&mut *shared.cost.lock().unwrap());
            let s = droid::shell::spent();
            if secs < 12.0 {
                behind = c.seen > 200 && s.late * 20 > s.drawn;
                let ms = |t: f64, n: u32| t * 1000.0 / n.max(1) as f64;
                droid::log::info!("screen: {:.1} drawn a second, {} of {} late, processor {:.1} ms (worst {:.1}; handing in {:.1}, showing {:.1}), graphics {:.1} ms, waiting {:.1} ms; camera: {:.1} pictures, {:.1} ms to measure, {} shown, {:.1} ms each, {:.1} to bring over, zoom wrong by {:.3}", s.drawn as f64 / secs, s.late, s.drawn, ms(s.cpu, s.drawn), s.worst * 1e3, ms(s.hand, s.drawn), ms(s.show, s.drawn), gpu * 1e3, ms(s.wait, s.drawn), c.came as f64 / secs, ms(c.measuring, c.came), c.seen, ms(c.showing, c.seen), ms(c.bringing, c.came), c.wrong);
            }
            self.since = now;
        }
        behind
    }
}

/// Keeps the screen at its fastest, see [`Hold`].
struct Keeper {
    env: Env,
    file: Option<std::path::PathBuf>,
    hold: Hold,
    root: Option<Held>,
    /// Whether the owner has let this app have root: `None` as long as nobody asked.
    trust: Option<bool>,
    /// The graphics chip once was too slow for the screen: it needs a least clock.
    slow: bool,
}
impl Keeper {
    fn new(env: Env) -> Self {
        let file = env.droid.internal_data_path().map(|d| d.join("screen"));
        let kept = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok()).unwrap_or(0);
        let trust = env.droid.internal_data_path().and_then(|d| std::fs::read_to_string(d.join("root")).ok()).map(|s| s == "1").or((kept == camera::hold::ROOT).then_some(true));
        let slow = env.droid.internal_data_path().is_some_and(|d| d.join("slow").exists());
        Keeper { env, file, hold: Hold::new(kept), root: None, trust, slow }
    }
    /// The answer came.
    fn trusted(&mut self, yes: bool) {
        if self.trust != Some(yes) {
            self.trust = Some(yes);
            if let Some(d) = self.env.droid.internal_data_path() {
                let _ = std::fs::write(d.join("root"), if yes { "1" } else { "0" });
            }
        }
    }
    /// The screen is fast and the app does not keep up: root can keep the clocks from going down.
    fn hurry(&mut self) -> Option<&'static str> {
        if !self.slow && self.trust != Some(false) {
            self.slow = true;
            if let Some(d) = self.env.droid.internal_data_path() {
                let _ = std::fs::write(d.join("slow"), "");
            }
        }
        if let Some(r) = &self.root {
            r.fast_graphics();
        }
        if self.root.is_some() || self.trust.is_some() {
            return None;
        }
        self.root = Some(Held::new());
        Some(tr("Allow root to keep the view at 120 pictures a second", "Izinkan root agar tampilan tetap 120 gambar per detik"))
    }
    /// With every picture drawn; the text is for the owner.
    fn watch(&mut self, on: bool) -> Option<&'static str> {
        let (now, best) = droid::shell::rates();
        if best < 100.0 {
            return None;
        }
        match self.root.as_ref().map(|r| (r.granted(), r.alive())) {
            None if on && self.trust == Some(true) => {
                let r = Held::new();
                if self.slow {
                    r.fast_graphics();
                }
                self.root = Some(r);
            }
            // While the owner makes up their mind there is nothing to do but wait.
            Some((false, true)) => return None,
            Some((yes, _)) => self.trusted(yes),
            None => {}
        }
        self.hold.trusted = self.trust == Some(true);
        let d = self.hold.step(droid::shell::clock(), on, now > best * 0.9)?;
        droid::log::info!("screen: at {now:.0} of {best:.0}: {d:?}");
        match d {
            Do::Ask(way, n) => prefer(&self.env, way, n),
            Do::Root(new) => {
                if !self.root.as_ref().is_some_and(|r| r.again(1)) {
                    self.root = Some(Held::new());
                }
                let new = new && self.trust.is_none();
                return new.then(|| tr("This ROM slows the screen to 60 Hz while the camera runs. Allow root to keep 120 Hz.", "ROM ini menurunkan layar ke 60 Hz saat kamera aktif. Izinkan root agar tetap 120 Hz."));
            }
            Do::Again(n) => {
                prefer(&self.env, 1, n);
                if !self.root.as_ref().is_some_and(|r| r.again(n)) {
                    self.root = None;
                    self.hold.refuse();
                    return Some(tr("The screen stays at 60 Hz: root was not granted or had no effect", "Layar tetap 60 Hz: root tidak diberikan atau tidak berpengaruh"));
                }
            }
            Do::Keep(way) => {
                if let Some(f) = &self.file {
                    let _ = std::fs::write(f, way.to_string());
                }
            }
        }
        None
    }
    /// The system gets its screen back at once.
    fn rest(&mut self) {
        self.root = None;
        self.hold.rest();
    }
}

struct Camera {
    app: App,
    pulse: Pulse,
    tilt: Tilt,
    /// The gyroscope is in use.
    follows: bool,
    phone: Arc<Phone>,
    shared: Arc<Shared>,
    link: Rc<RefCell<Link>>,
    asked: bool,
    keeper: Keeper,
}
impl Camera {
    fn say(&self, t: &str) {
        self.shared.events.lock().unwrap().push(Event::Trouble(t.into()));
    }
    /// Finds the cameras, once they may be used.
    fn meet(&mut self) {
        if !self.link.borrow().lenses.is_empty() || !self.phone.allowed().0 {
            return;
        }
        let Some(m) = droid::cams::Manager::new() else { return };
        let cams = Arc::new(engine::cameras(&m));
        let (tx, rx) = channel();
        match Engine::start(cams.clone(), self.phone.clone(), self.shared.clone(), tx.clone(), rx) {
            Ok(t) => {
                *self.link.borrow_mut() = Link { tx: Some(tx), thread: Some(t), lenses: cams.iter().map(|k| k.lens.clone()).collect(), last: None };
                self.app.meet();
            }
            Err(e) => droid::log::error!("engine: {e:#}"),
        }
    }
}
impl Host for Camera {
    // The camera's own pictures cost extra time, so now and then one takes longer than a refresh.
    const DEEP: u32 = 3;
    fn gpu(&self) -> &Renderer {
        &self.app.gpu
    }
    fn frame(&mut self, s: Slot) -> bool {
        if self.pulse.beat(&self.shared, self.app.gpu.spent())
            && let Some(t) = self.keeper.hurry()
        {
            self.say(t);
        }
        if self.follows != self.app.turns() {
            self.follows = !self.follows;
            self.tilt.follow(self.follows);
        }
        let on = droid::shell::clock() * 1e3 - (self.shared.last.load(Relaxed) as f64) < 300.0;
        if let Some(t) = self.keeper.watch(on) {
            self.say(t);
        }
        self.app.frame(s.w, s.h, s.scale, s.time, s.top, s.bottom, Some(s.out))
    }
    fn touch(&mut self, id: i32, ph: Phase, x: f32, y: f32, t: f64) {
        self.app.touch(id, ph, x, y, t);
    }
    fn key(&mut self, k: Key, down: bool) -> bool {
        match k {
            Key::Shutter => {
                if down {
                    self.app.shoot();
                }
                true
            }
            // Down and up have to agree on who takes the key.
            Key::Back => self.app.back_key(down),
        }
    }
    fn resumed(&mut self) {
        self.tilt.on(true);
        let ok = self.phone.allowed();
        if !(ok.0 && ok.1) && !self.asked {
            self.asked = true;
            self.phone.ask();
        }
        self.meet();
        self.app.active(true);
    }
    fn paused(&mut self) {
        self.tilt.on(false);
        if std::mem::take(&mut self.follows) {
            self.tilt.follow(false);
        }
        self.keeper.rest();
        self.app.active(false);
    }
}
impl Drop for Camera {
    fn drop(&mut self) {
        let mut l = self.link.borrow_mut();
        if let Some(tx) = l.tx.take() {
            let _ = tx.send(Msg::Quit);
        }
        if let Some(t) = l.thread.take() {
            let _ = t.join();
        }
    }
}

#[unsafe(no_mangle)]
fn android_main(droid: AndroidApp) {
    setup(c"LuminaCamera");
    let r = run(droid, |gpu, env| {
        let keeper = Keeper::new(env.clone());
        let phone = Arc::new(Phone::new(env));
        phone.stay_awake();
        let shared = Arc::<Shared>::default();
        let link = Rc::<RefCell<Link>>::default();
        let rig = Rigged { link: link.clone(), shared: shared.clone(), phone: phone.clone() };
        let feed = camera::feed::Feed::new(&gpu.dev);
        let mut app = App::new(gpu, Box::new(rig), &["/system/fonts"]);
        let _ = shared.feed.set((app.gpu.dev.clone(), std::sync::Mutex::new(feed), app.eyes()));
        // Behind the glass here is little more than one picture.
        app.gpu.lean = true;
        // After the app has started its helpers, as they take over how eager this one is.
        droid::shell::eager(-10);
        droid::shell::swift(720);
        Camera { app, pulse: Pulse::default(), tilt: Tilt::new(c"app.lumina.camera"), follows: false, phone, shared, link, asked: false, keeper }
    });
    if let Err(e) = r {
        droid::log::error!("{e:#}");
    }
}
