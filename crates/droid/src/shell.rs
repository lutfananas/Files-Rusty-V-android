//! The life of a one-window app: log, swapchain, touches, frames.
use crate::jvm::{Jvm, call, obj};
use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::{AndroidApp, AndroidAppWaker, InputStatus, MainEvent, PollEvent};
use anyhow::{Context, Result, ensure};
use jni::objects::JValue;
use lumina::gfx::Renderer;
use lumina::ui::Phase;
use ndk::native_window::{FrameRateCompatibility, NativeWindow};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct Log(&'static std::ffi::CStr);
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        // The GPU libraries talk a lot; only their trouble is interesting.
        let own = ["lumina", "droid", "camera", "probe"].iter().any(|p| m.target().starts_with(p));
        m.level() <= if own { log::LevelFilter::Debug } else { log::LevelFilter::Warn }
    }
    fn log(&self, r: &log::Record) {
        if self.enabled(r.metadata()) {
            let prio = match r.level() {
                log::Level::Error => 6,
                log::Level::Warn => 5,
                _ => 4,
            };
            let t = std::ffi::CString::new(r.args().to_string().replace('\0', " ")).unwrap_or_default();
            // SAFETY: both strings end in zero and live through the call.
            unsafe { ndk_sys::__android_log_write(prio, self.0.as_ptr(), t.as_ptr()) };
        }
    }
    fn flush(&self) {}
}

static WOKEN: AtomicBool = AtomicBool::new(false);
/// Asks the main loop for a new frame, from any thread.
pub fn wake(w: &AndroidAppWaker) {
    WOKEN.store(true, Relaxed);
    w.wake();
}

/// Seconds on the clock touch events are stamped with.
pub fn clock() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills the struct it is given.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
}

/// How eagerly the calling thread gets a processor: -10 for the one that draws, 0 for others.
pub fn eager(n: i32) {
    // SAFETY: plain system call; 0 is the calling thread.
    if unsafe { libc::setpriority(libc::PRIO_PROCESS as _, 0, n) } != 0 {
        log::warn!("priority {n}: {}", std::io::Error::last_os_error());
    }
}

/// Threads that want a least clock, in 1024ths of the fastest: only root may give them one, see
/// [`crate::rate::Held`]. Those that have ended are left in, there are few.
pub(crate) static HURRIED: Mutex<Vec<(i32, u32)>> = Mutex::new(vec![]);

/// Puts the calling thread on the faster half of the processor, and wishes that the clock never
/// goes below `least` of 1024 for it. Between two pictures a thread that draws rests, and the system
/// takes that for a reason to slow down, or to move it to a small core.
pub fn swift(least: u32) {
    let hz: Vec<(usize, u64)> = (0..64).map_while(|i| Some((i, std::fs::read_to_string(format!("/sys/devices/system/cpu/cpu{i}/cpufreq/cpuinfo_max_freq")).ok()?.trim().parse().ok()?))).collect();
    let mut order: Vec<u64> = hz.iter().map(|h| h.1).collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    // The fastest one alone would be fought over.
    let line = order.first().map_or(0, |m| m * 4 / 5).min(order.get(2).copied().unwrap_or(0));
    let cores: Vec<usize> = hz.iter().filter(|h| h.1 >= line).map(|h| h.0).collect();
    if line > 0 && cores.len() < hz.len() {
        // SAFETY: the set is plain data; 0 is the calling thread.
        let r = unsafe {
            let mut set: libc::cpu_set_t = std::mem::zeroed();
            cores.iter().for_each(|c| libc::CPU_SET(*c, &mut set));
            libc::sched_setaffinity(0, size_of::<libc::cpu_set_t>(), &set)
        };
        if r != 0 {
            log::warn!("cores {cores:?}: {}", std::io::Error::last_os_error());
        }
    }
    // SAFETY: asks for a number.
    HURRIED.lock().unwrap().push((unsafe { libc::gettid() }, least));
    log::info!("thread on cores {cores:?} of {}", hz.len());
}

/// The window's swapchain. Gone while the app is in the background.
struct Screen {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    window: NativeWindow, // keeps the window alive; dropped last
}
impl Screen {
    fn surface(inst: &wgpu::Instance, window: &NativeWindow) -> Result<wgpu::Surface<'static>> {
        let raw = raw_window_handle::AndroidNdkWindowHandle::new(window.ptr().cast());
        // SAFETY: `Screen` holds the window for as long as the surface.
        Ok(unsafe {
            inst.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_window_handle::AndroidDisplayHandle::new().into()),
                raw_window_handle: raw.into(),
            })
        }?)
    }
    fn new(gpu: &Renderer, surface: wgpu::Surface<'static>, window: NativeWindow, deep: u32) -> Result<Self> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps.formats.iter().copied().find(|f| matches!(f, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm)).or(caps.formats.first().copied()).context("no surface format")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: window.width().max(1) as u32,
            height: window.height().max(1) as u32,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: deep,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&gpu.dev.device, &config);
        let _ = window.set_frame_rate(120.0, FrameRateCompatibility::Default);
        Ok(Screen { surface, config, window })
    }
    fn fit(&mut self, gpu: &Renderer) {
        let (w, h) = (self.window.width().max(1) as u32, self.window.height().max(1) as u32);
        if (w, h) != (self.config.width, self.config.height) {
            (self.config.width, self.config.height) = (w, h);
            self.surface.configure(&gpu.dev.device, &self.config);
        }
    }
}

/// Turns uneven wake-up times into the even beat of the display, so motion never jitters.
struct Beat {
    time: f64,
    period: f64,
}
/// Nanoseconds between two refreshes, as the system last said. It changes while an app runs.
static PERIOD: AtomicI64 = AtomicI64::new(0);
/// The panel's fastest mode: its number and, as bits, its rate.
static BEST: (AtomicI32, AtomicU32) = (AtomicI32::new(0), AtomicU32::new(0));
pub fn best() -> (i32, f32) {
    (BEST.0.load(Relaxed), f32::from_bits(BEST.1.load(Relaxed)))
}
/// Pictures a second the screen shows now, and could show at most. Zero while not known.
pub fn rates() -> (f32, f32) {
    let p = PERIOD.load(Relaxed);
    (if p > 0 { (1e9 / p as f64) as f32 } else { 0.0 }, best().1)
}
unsafe extern "C" fn on_rate(period: i64, _: *mut c_void) {
    PERIOD.store(period, Relaxed);
}
impl Beat {
    fn next(&mut self, now: f64) -> f64 {
        let p = PERIOD.load(Relaxed) as f64 * 1e-9;
        if (0.004..0.05).contains(&p) && (p - self.period).abs() > 1e-5 {
            log::info!("screen: {:.1} pictures a second", 1.0 / p);
            self.period = p;
        }
        let gap = now - self.time;
        let n = (gap / self.period).round().max(1.0);
        self.time = if !(0.0..=0.1).contains(&gap) {
            now
        } else {
            let ideal = self.time + n * self.period;
            if (now - ideal).abs() < self.period * 0.75 { ideal + (now - ideal) * 0.06 } else { now }
        };
        self.time
    }
}

/// Tells the system how long drawing takes and may take, so that the processor runs as fast as
/// the screen needs and no faster. Android 13 and later.
struct Hint {
    session: *mut c_void,
    aim: unsafe extern "C" fn(*mut c_void, i64) -> i32,
    took: unsafe extern "C" fn(*mut c_void, i64) -> i32,
    both: Option<Both>,
    period: f64,
}
/// The same with the graphics chip's share, from Android 15 on.
struct Both {
    work: *mut c_void,
    /// Start, all, processor, graphics chip.
    set: [unsafe extern "C" fn(*mut c_void, i64); 4],
    took: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
}
impl Both {
    fn new() -> Option<Self> {
        // SAFETY: names and signatures as in <android/performance_hint.h>.
        unsafe {
            let f = |n: &std::ffi::CStr| Some(libc::dlsym(libc::RTLD_DEFAULT, n.as_ptr())).filter(|p| !p.is_null());
            let set = |n| Some(std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i64)>(f(n)?));
            let set = [set(c"AWorkDuration_setWorkPeriodStartTimestampNanos")?, set(c"AWorkDuration_setActualTotalDurationNanos")?, set(c"AWorkDuration_setActualCpuDurationNanos")?, set(c"AWorkDuration_setActualGpuDurationNanos")?];
            let took = std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32>(f(c"APerformanceHint_reportActualWorkDuration2")?);
            let create: unsafe extern "C" fn() -> *mut c_void = std::mem::transmute(f(c"AWorkDuration_create")?);
            let work = create();
            (!work.is_null()).then_some(Both { work, set, took })
        }
    }
}
impl Hint {
    fn new(period: f64) -> Option<Self> {
        // SAFETY: the names and signatures are those of <android/performance_hint.h>; a missing one
        // ends this. The session lives as long as the drawing thread.
        unsafe {
            let f = |n: &std::ffi::CStr| Some(libc::dlsym(libc::RTLD_DEFAULT, n.as_ptr())).filter(|p| !p.is_null());
            let manager: unsafe extern "C" fn() -> *mut c_void = std::mem::transmute(f(c"APerformanceHint_getManager")?);
            let create: unsafe extern "C" fn(*mut c_void, *const i32, usize, i64) -> *mut c_void = std::mem::transmute(f(c"APerformanceHint_createSession")?);
            let (aim, took) = (std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i64) -> i32>(f(c"APerformanceHint_updateTargetWorkDuration")?), std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, i64) -> i32>(f(c"APerformanceHint_reportActualWorkDuration")?));
            let m = manager();
            if m.is_null() {
                return None;
            }
            let session = create(m, &libc::gettid(), 1, (period * 0.6e9) as i64);
            (!session.is_null()).then(|| Hint { session, aim, took, both: Both::new(), period })
        }
    }
    /// `start` of the drawing, seconds it took the processor and, if known, the graphics chip.
    fn drew(&mut self, start: f64, secs: f64, gpu: f64, period: f64) {
        // SAFETY: as in `new`; both numbers are above zero.
        unsafe {
            if period != self.period {
                self.period = period;
                (self.aim)(self.session, (period * 0.6e9) as i64);
            }
            let ns = |s: f64| ((s * 1e9) as i64).max(1);
            if let Some(b) = self.both.as_ref().filter(|_| gpu > 0.0) {
                for (set, v) in b.set.iter().zip([start, secs + gpu, secs, gpu]) {
                    set(b.work, ns(v));
                }
                if (b.took)(self.session, b.work) == 0 {
                    return;
                }
                self.both = None;
            }
            (self.took)(self.session, ns(secs.max(gpu)));
        }
    }
}

/// Where the time of the drawing thread went, in seconds since this was last taken.
#[derive(Default, Clone, Copy)]
pub struct Spent {
    /// Until the screen took back a picture to draw into.
    pub wait: f64,
    pub cpu: f64,
    /// Of that: handing the work to the graphics chip, and the picture to the screen.
    pub hand: f64,
    pub show: f64,
    /// Pictures drawn right after another, and how many of those missed a refresh.
    pub drawn: u32,
    pub late: u32,
    pub worst: f64,
}
static SPENT: Mutex<Spent> = Mutex::new(Spent { wait: 0.0, cpu: 0.0, hand: 0.0, show: 0.0, drawn: 0, late: 0, worst: 0.0 });
pub fn spent() -> Spent {
    std::mem::take(&mut *SPENT.lock().unwrap())
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Key {
    Back,
    /// Volume or camera button.
    Shutter,
}
/// One frame to draw. Sizes in pixels, insets in points.
pub struct Slot<'a> {
    pub w: u32,
    pub h: u32,
    pub scale: f32,
    pub time: f64,
    pub top: f32,
    pub bottom: f32,
    pub out: (&'a wgpu::TextureView, wgpu::TextureFormat),
}
pub trait Host {
    /// Pictures that may wait for the screen. More of them forgive a slow one now and then, but
    /// what is shown is that much older.
    const DEEP: u32 = 2;
    fn gpu(&self) -> &Renderer;
    /// True while something moves.
    fn frame(&mut self, s: Slot) -> bool;
    fn touch(&mut self, id: i32, ph: Phase, x: f32, y: f32, t: f64);
    /// False hands the key back to the system.
    fn key(&mut self, k: Key, down: bool) -> bool;
    fn resumed(&mut self) {}
    fn paused(&mut self) {}
}
#[derive(Clone)]
pub struct Env {
    pub droid: AndroidApp,
    pub jvm: Arc<Jvm>,
    pub waker: AndroidAppWaker,
}
impl Env {
    pub fn wake(&self) {
        wake(&self.waker);
    }
    pub fn on_main(&self, what: &'static str, f: impl FnOnce(&mut crate::jvm::Env, &crate::jvm::Obj) -> Result<()> + Send + 'static) {
        let jvm = self.jvm.clone();
        self.droid.run_on_java_main_thread(Box::new(move || jvm.quiet(what, f)));
    }
}

pub fn setup(tag: &'static std::ffi::CStr) {
    let _ = log::set_boxed_logger(Box::new(Log(tag))).map(|()| log::set_max_level(log::LevelFilter::Info));
    std::panic::set_hook(Box::new(|p| {
        log::error!("{p}");
        // Only the raw decoders are allowed to give up; anything else would leave the app hanging.
        if !lumina::raw::guarded() {
            std::process::abort();
        }
    }));
}

/// Fastest mode of the panel, drawing under the cutout, light icons on dark.
fn dress(e: &Env) {
    e.on_main("window", |env, act| {
        let d = obj(env, act, "getDisplay", "()Landroid/view/Display;", &[])?;
        let now = obj(env, &d, "getMode", "()Landroid/view/Display$Mode;", &[])?;
        let read = |env: &mut crate::jvm::Env, m: &crate::jvm::Obj| -> Result<(i32, i32, f32)> { Ok((call(env, m, "getModeId", "()I", &[])?.i()?, call(env, m, "getPhysicalWidth", "()I", &[])?.i()?, call(env, m, "getRefreshRate", "()F", &[])?.f()?)) };
        let mut best = read(env, &now)?;
        let modes: jni::objects::JObjectArray = obj(env, &d, "getSupportedModes", "()[Landroid/view/Display$Mode;", &[])?.into();
        for i in 0..env.get_array_length(&modes)? {
            let m = env.get_object_array_element(&modes, i)?;
            let c = read(env, &m)?;
            if c.1 == best.1 && c.2 > best.2 + 1.0 && c.2 < 125.0 {
                best = c;
            }
            env.delete_local_ref(m)?;
        }
        BEST.0.store(best.0, Relaxed);
        BEST.1.store(best.2.to_bits(), Relaxed);
        let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
        let a = obj(env, &w, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", &[])?;
        env.set_field(&a, "preferredDisplayModeId", "I", JValue::Int(best.0))?;
        env.set_field(&a, "layoutInDisplayCutoutMode", "I", JValue::Int(3))?;
        call(env, &w, "setAttributes", "(Landroid/view/WindowManager$LayoutParams;)V", &[(&a).into()])?;
        let c = obj(env, &w, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?;
        ensure!(!c.is_null(), "no controller");
        call(env, &c, "setSystemBarsAppearance", "(II)V", &[JValue::Int(0), JValue::Int(24)])?;
        Ok(())
    });
}
fn poll_insets(e: &Env, to: &Arc<Mutex<[i32; 2]>>) {
    let (to, waker) = (to.clone(), e.waker.clone());
    e.on_main("insets", move |env, act| {
        let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
        let v = obj(env, &w, "getDecorView", "()Landroid/view/View;", &[])?;
        let i = obj(env, &v, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?;
        ensure!(!i.is_null(), "not attached yet");
        let bars = obj(env, &i, "getInsetsIgnoringVisibility", "(I)Landroid/graphics/Insets;", &[JValue::Int(1 | 2 | 128)])?;
        *to.lock().unwrap() = [env.get_field(&bars, "top", "I")?.i()?, env.get_field(&bars, "bottom", "I")?.i()?];
        wake(&waker);
        Ok(())
    });
}

/// Runs until the activity is destroyed. `make` is called once, with the first window.
pub fn run<H: Host>(droid: AndroidApp, make: impl FnOnce(Renderer, Env) -> H) -> Result<()> {
    // SAFETY: both pointers belong to the activity this thread serves.
    let jvm = unsafe { Jvm::new(droid.vm_as_ptr(), droid.activity_as_ptr()) }?;
    let env = Env { waker: droid.create_waker(), droid: droid.clone(), jvm };
    lumina::util::set_indonesian(matches!(droid.config().language().as_deref(), Some("in" | "id")));
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let inst = wgpu::Instance::new(desc);
    let (mut make, mut app, mut screen) = (Some(make), None::<H>, None::<Screen>);
    let insets = Arc::new(Mutex::new([0; 2]));
    let rate = env.jvm.with(|e, act| {
        let d = obj(e, act, "getDisplay", "()Landroid/view/Display;", &[])?;
        Ok(call(e, &d, "getRefreshRate", "()F", &[])?.f()?)
    }).unwrap_or(60.0);
    let mut beat = Beat { time: clock(), period: 1.0 / rate.max(30.0) as f64 };
    // SAFETY: this thread has a looper, and the callback only stores a number.
    unsafe {
        let c = ndk_sys::AChoreographer_getInstance();
        if !c.is_null() {
            ndk_sys::AChoreographer_registerRefreshRateCallback(c, Some(on_rate), std::ptr::null_mut());
        }
    }
    let mut hint = Hint::new(beat.period);
    let (mut running, mut alive, mut dirty) = (false, true, true);
    // Start of the picture before, if this one follows it without a rest.
    let mut before = None;
    dress(&env);
    while alive {
        let wait = (screen.is_some() && running && dirty).then_some(Duration::ZERO);
        let mut ready = false;
        droid.poll_events(wait, |e| match e {
            PollEvent::Wake => dirty |= WOKEN.swap(false, Relaxed),
            PollEvent::Main(e) => match e {
                MainEvent::InitWindow { .. } => ready = true,
                MainEvent::TerminateWindow { .. } => screen = None,
                MainEvent::WindowResized { .. } | MainEvent::RedrawNeeded { .. } | MainEvent::ContentRectChanged { .. } | MainEvent::InsetsChanged { .. } | MainEvent::GainedFocus | MainEvent::ConfigChanged { .. } => {
                    poll_insets(&env, &insets);
                    dirty = true;
                }
                MainEvent::Resume { .. } => {
                    (running, dirty) = (true, true);
                    if let Some(a) = &mut app {
                        a.resumed();
                    }
                }
                MainEvent::Pause => {
                    running = false;
                    if let Some(a) = &mut app {
                        a.paused();
                    }
                }
                MainEvent::Destroy => alive = false,
                _ => {}
            },
            _ => {}
        });
        if ready && let Some(window) = droid.native_window() {
            let surface = Screen::surface(&inst, &window)?;
            if let Some(make) = make.take() {
                let gpu = Renderer::new(&inst, Some(&surface))?;
                let mut a = make(gpu, env.clone());
                if running {
                    a.resumed();
                }
                app = Some(a);
            }
            screen = Some(Screen::new(app.as_ref().context("no app")?.gpu(), surface, window, H::DEEP)?);
            poll_insets(&env, &insets);
            dirty = true;
        }
        let (Some(a), Some(s)) = (&mut app, &mut screen) else { continue };
        s.fit(a.gpu());
        let (w, h) = (s.config.width, s.config.height);
        // Phones lay out on 402 points across, like the originals; tablets get more room.
        let density = droid.config().density().unwrap_or(420) as f32 / 160.0;
        let short = w.min(h) as f32;
        let scale = if short / density < 600.0 { short / 402.0 } else { density * 1.08 };
        dirty |= input(&env, a, scale);
        if !running || !dirty {
            before = None;
            continue;
        }
        let asked = clock();
        use wgpu::CurrentSurfaceTexture as C;
        let frame = match s.surface.get_current_texture() {
            C::Success(f) | C::Suboptimal(f) => f,
            C::Lost | C::Outdated => {
                s.surface.configure(&a.gpu().dev.device, &s.config);
                continue;
            }
            // Behind another window or late: try again shortly without spinning.
            _ => {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }
        };
        let view = frame.texture.create_view(&Default::default());
        let [t, b] = *insets.lock().unwrap();
        let start = clock();
        // The fingers have moved on while this waited for the screen.
        input(&env, a, scale);
        dirty = a.frame(Slot { w, h, scale, time: beat.next(start), top: (t as f32 / scale).max(14.0), bottom: b as f32 / scale, out: (&view, s.config.format) });
        let drawn = clock();
        a.gpu().dev.queue.present(frame);
        let (cpu, show, hand, period) = (clock() - start, clock() - drawn, a.gpu().handing, beat.period);
        let late = before.is_some_and(|b: f64| start - b > period * 1.5);
        {
            let mut s = SPENT.lock().unwrap();
            (s.wait, s.cpu, s.worst) = (s.wait + start - asked, s.cpu + cpu, s.worst.max(cpu));
            (s.hand, s.show) = (s.hand + hand, s.show + show);
            (s.drawn, s.late) = (s.drawn + 1, s.late + late as u32);
        }
        before = dirty.then_some(start);
        if let Some(h) = &mut hint {
            // A missed refresh is what counts in the end: then all has to run faster, whichever
            // part of it was the slow one.
            let least = if late { period } else { 0.0 };
            let gpu = a.gpu().spent();
            h.drew(start, cpu.max(least), if gpu > 0.0 { gpu.max(least) } else { 0.0 }, period);
        }
    }
    Ok(())
}

/// Feeds touches and keys to the app; true if anything came in.
fn input<H: Host>(e: &Env, a: &mut H, scale: f32) -> bool {
    let mut any = false;
    let Ok(mut it) = e.droid.input_events_iter() else { return false };
    while it.next(|ev| {
        match ev {
            InputEvent::MotionEvent(m) => {
                any = true;
                let t = m.event_time() as f64 * 1e-9;
                let mut send = |i: usize, ph: Phase| {
                    let p = m.pointer_at_index(i);
                    a.touch(p.pointer_id(), ph, p.x() / scale, p.y() / scale, t);
                };
                match m.action() {
                    MotionAction::Down | MotionAction::PointerDown => send(m.pointer_index(), Phase::Down),
                    MotionAction::Up | MotionAction::PointerUp => send(m.pointer_index(), Phase::Up),
                    MotionAction::Move => (0..m.pointer_count()).for_each(|i| send(i, Phase::Move)),
                    MotionAction::Cancel => (0..m.pointer_count()).for_each(|i| send(i, Phase::Cancel)),
                    _ => {}
                }
                InputStatus::Handled
            }
            InputEvent::KeyEvent(k) => {
                let key = match k.key_code() {
                    Keycode::Back => Key::Back,
                    Keycode::VolumeUp | Keycode::VolumeDown | Keycode::Camera => Key::Shutter,
                    _ => return InputStatus::Unhandled,
                };
                any = true;
                let down = k.action() == KeyAction::Down;
                if down && k.repeat_count() > 0 {
                    return InputStatus::Handled;
                }
                if !a.key(key, down) {
                    if key != Key::Back {
                        return InputStatus::Unhandled;
                    }
                    if !down {
                        e.jvm.quiet("leaving", |env, act| {
                            call(env, act, "moveTaskToBack", "(Z)Z", &[JValue::Bool(1)])?;
                            Ok(())
                        });
                    }
                }
                InputStatus::Handled
            }
            _ => InputStatus::Unhandled,
        }
    }) {}
    any
}
