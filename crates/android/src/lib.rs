//! Lumina Photos on Android: a NativeActivity whose every line is Rust.
#![cfg(target_os = "android")]
mod film;
mod system;
mod video;
mod wide;

use android_activity::input::{InputEvent, KeyAction, Keycode, MotionAction};
use android_activity::{AndroidApp, AndroidAppWaker, InputStatus, MainEvent, PollEvent};
use anyhow::{Context, Result};
use droid::jvm;
use droid::tilt::Tilt;
use lumina::gfx::Renderer;
use lumina::ui::{App, Phase};
use ndk::native_window::{FrameRateCompatibility, NativeWindow};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::Duration;
use system::{Life, System};

struct Log;
impl log::Log for Log {
    fn enabled(&self, m: &log::Metadata) -> bool {
        // The GPU libraries talk a lot; only their trouble is interesting.
        m.level() <= if m.target().starts_with("lumina") { log::LevelFilter::Debug } else { log::LevelFilter::Warn }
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
            unsafe { ndk_sys::__android_log_write(prio, c"Lumina".as_ptr(), t.as_ptr()) };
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

fn clock() -> f64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // The clock touch events are stamped with.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) };
    t.tv_sec as f64 + t.tv_nsec as f64 * 1e-9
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
    fn new(gpu: &Renderer, surface: wgpu::Surface<'static>, window: NativeWindow) -> Result<Self> {
        let caps = surface.get_capabilities(&gpu.adapter);
        let format = caps.formats.iter().copied().find(|f| matches!(f, wgpu::TextureFormat::Rgba8Unorm | wgpu::TextureFormat::Bgra8Unorm)).or(caps.formats.first().copied()).context("no surface format")?;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: window.width().max(1) as u32,
            height: window.height().max(1) as u32,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&gpu.dev.device, &config);
        let _ = window.set_frame_rate(120.0, FrameRateCompatibility::Default);
        Ok(Screen { surface, config, window })
    }
    /// Follows rotation and split screen.
    fn fit(&mut self, gpu: &Renderer) -> bool {
        let (w, h) = (self.window.width().max(1) as u32, self.window.height().max(1) as u32);
        let changed = (w, h) != (self.config.width, self.config.height);
        if changed {
            (self.config.width, self.config.height) = (w, h);
            self.surface.configure(&gpu.dev.device, &self.config);
        }
        changed
    }
}

/// Turns uneven wake-up times into the even beat of the display, so motion never jitters.
struct Beat {
    time: f64,
    period: f64,
}
impl Beat {
    fn next(&mut self, now: f64) -> f64 {
        let gap = now - self.time;
        let n = (gap / self.period).round().max(1.0);
        self.time = if gap > 0.1 || gap < 0.0 {
            now
        } else {
            let ideal = self.time + n * self.period;
            // Close to the beat: keep it, and lean towards real time a little.
            if (now - ideal).abs() < self.period * 0.75 { ideal + (now - ideal) * 0.06 } else { now }
        };
        self.time
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    let _ = log::set_logger(&Log).map(|()| log::set_max_level(if std::path::Path::new("/data/local/tmp/lumina-debug").exists() { log::LevelFilter::Debug } else { log::LevelFilter::Info }));
    std::panic::set_hook(Box::new(|p| {
        log::error!("{p}");
        // Only the raw decoders are allowed to give up; anything else would leave the app hanging.
        if !lumina::raw::guarded() {
            std::process::abort();
        }
    }));
    if let Err(e) = run(app) {
        log::error!("stopped: {e:?}");
    }
}

fn run(droid: AndroidApp) -> Result<()> {
    let sys = Arc::new(System::new(droid.clone())?);
    lumina::util::set_indonesian(matches!(droid.config().language().as_deref(), Some("in" | "id")));
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::VULKAN | wgpu::Backends::GL;
    let inst = wgpu::Instance::new(desc);
    let mut tilt = Tilt::new(c"app.lumina.photos");
    let mut app: Option<App> = None;
    let mut screen: Option<Screen> = None;
    let mut wide: Option<wide::Wide> = None;
    // When the screen was last asked how bright it can be, and how many plain frames followed a bright one.
    let (mut asked, mut plain) = (0.0, 0);
    let mut beat = Beat { time: clock(), period: 1.0 / sys.refresh_rate().max(30.0) as f64 };
    let (mut running, mut alive, mut dirty) = (false, true, true);
    let mut keyboard_until = 0.0;
    let mut count = (0, clock());
    sys.prefer_fast_display();
    sys.watch();
    while alive {
        let typing = sys.typing.load(Relaxed);
        let wait = if screen.is_none() || !running {
            None
        } else if dirty {
            Some(Duration::ZERO)
        } else if typing || clock() < keyboard_until {
            Some(Duration::from_millis(30))
        } else if wide.as_ref().is_some_and(|w| w.shown) {
            // The room above white follows the brightness of the screen.
            Some(Duration::from_millis(100))
        } else {
            None
        };
        let mut window_ready = false;
        droid.poll_events(wait, |e| match e {
            // Also reported for every sensor reading, which alone needs no new frame.
            PollEvent::Wake => dirty |= WOKEN.swap(false, Relaxed),
            PollEvent::Main(e) => match e {
                MainEvent::InitWindow { .. } => window_ready = true,
                MainEvent::TerminateWindow { .. } => (wide, screen) = (None, None),
                MainEvent::WindowResized { .. } | MainEvent::RedrawNeeded { .. } | MainEvent::ContentRectChanged { .. } | MainEvent::InsetsChanged { .. } | MainEvent::GainedFocus => {
                    sys.poll_insets();
                    dirty = true;
                }
                MainEvent::ConfigChanged { .. } => {
                    lumina::util::set_indonesian(matches!(droid.config().language().as_deref(), Some("in" | "id")));
                    if let Some(a) = &mut app {
                        a.set_theme();
                    }
                    sys.poll_insets();
                    dirty = true;
                }
                MainEvent::Resume { .. } => {
                    running = true;
                    dirty = true;
                    beat.period = 1.0 / sys.refresh_rate().max(30.0) as f64;
                    tilt.on(true);
                    sys.live(Life::Front);
                    if let Some(a) = &mut app {
                        a.resumed();
                    }
                }
                MainEvent::Pause => {
                    if wide.as_ref().is_some_and(|w| !w.shown) {
                        wide = None;
                    }
                    running = false;
                    tilt.on(false);
                    sys.live(Life::Behind);
                    if let Some(a) = &mut app {
                        a.paused();
                    }
                }
                MainEvent::Stop => {
                    if let Some(a) = &mut app {
                        a.lock();
                    }
                }
                MainEvent::LowMemory => {
                    if wide.as_ref().is_some_and(|w| !w.shown) {
                        wide = None;
                    }
                    if let Some(a) = &mut app {
                        a.ui.trim();
                    }
                }
                MainEvent::Destroy => {
                    alive = false;
                    sys.live(Life::Over);
                }
                _ => {}
            },
            _ => {}
        });
        if window_ready {
            if let Some(window) = droid.native_window() {
                let surface = Screen::surface(&inst, &window)?;
                if app.is_none() {
                    let t = clock();
                    let gpu = Renderer::new(&inst, Some(&surface))?;
                    let wake = droid.create_waker();
                    app = Some(App::new(gpu, sys.clone(), Arc::new(move || crate::wake(&wake)), &["/system/fonts"]));
                    log::info!("ready in {:.0} ms", (clock() - t) * 1000.0);
                }
                let a = app.as_mut().unwrap();
                screen = Some(Screen::new(&a.ui.gpu, surface, window)?);
                a.ui.hdr.can = a.ui.gpu.adapter.get_info().backend == wgpu::Backend::Vulkan && sys.bright().is_some();
                sys.poll_insets();
                dirty = true;
            }
        }
        let (Some(a), Some(s)) = (&mut app, &mut screen) else { continue };
        if sys.reload.swap(false, Relaxed) {
            a.reload();
            dirty = true;
        }
        s.fit(&a.ui.gpu);
        let (w, h) = (s.config.width, s.config.height);
        // Phones lay out on 402 points across, like the originals; tablets get more room.
        let density = droid.config().density().unwrap_or(420) as f32 / 160.0;
        let short = w.min(h) as f32;
        let scale = if short / density < 600.0 { short / 402.0 } else { density * 1.08 };
        dirty |= input(&droid, a, scale);
        if !running {
            continue;
        }
        if typing != sys.typing.load(Relaxed) {
            keyboard_until = clock() + 0.7;
        }
        if typing || clock() < keyboard_until {
            sys.poll_insets();
        }
        if typing {
            sys.poll_text();
        }
        if let Some(l) = tilt.changed(a.ui.light) {
            a.ui.light = l;
            dirty = true;
        }
        if a.ui.hdr.on() && clock() - asked > 0.1 {
            asked = clock();
            let room = sys.bright().unwrap_or(1.0);
            dirty |= (room - a.ui.hdr.room).abs() > 0.01;
            a.ui.hdr.room = room;
        }
        if !dirty {
            continue;
        }
        // Pictures brighter than white go to their own layer, for as long as there are any.
        if a.ui.hdr.on() && a.ui.gpu.widen() {
            if !wide.as_ref().is_some_and(|l| l.is(w, h)) {
                wide = None; // the old one goes first
                match wide::Wide::new(&inst, &a.ui.gpu, &s.window, w, h) {
                    Ok(l) => wide = Some(l),
                    Err(e) => {
                        log::warn!("no light above white: {e:#}");
                        a.ui.hdr.can = false;
                    }
                }
            }
            if let Some(l) = &mut wide {
                let Some(frame) = l.begin(&a.ui.gpu) else {
                    std::thread::sleep(Duration::from_millis(8));
                    continue;
                };
                a.ui.inset = sys.insets(scale);
                let view = frame.texture.create_view(&Default::default());
                dirty = a.frame(w, h, scale, beat.next(clock()), Some((&view, lumina::gfx::WIDE)));
                l.present(&a.ui.gpu, frame, a.ui.hdr.top(), a.ui.hdr.want);
                // The next frame may be a plain one again.
                dirty |= !a.ui.hdr.on();
                plain = 0;
                sys.bars(a.light_bars(), a.immersive());
                continue;
            }
        }
        use wgpu::CurrentSurfaceTexture as C;
        let frame = match s.surface.get_current_texture() {
            C::Success(f) | C::Suboptimal(f) => f,
            C::Lost | C::Outdated => {
                s.surface.configure(&a.ui.gpu.dev.device, &s.config);
                continue;
            }
            // Behind another window or late: try again shortly without spinning.
            _ => {
                std::thread::sleep(Duration::from_millis(8));
                continue;
            }
        };
        a.ui.inset = sys.insets(scale);
        let view = frame.texture.create_view(&Default::default());
        dirty = a.frame(w, h, scale, beat.next(clock()), Some((&view, s.config.format)));
        a.ui.gpu.dev.queue.present(frame);
        // The window is up to date again under the bright layer; give it a moment to arrive.
        if let Some(l) = wide.as_mut().filter(|l| l.shown) {
            plain += 1;
            dirty = true;
            if plain > 2 {
                l.hide();
            }
        }
        // Bright pictures wait for their layer.
        dirty |= a.ui.hdr.on();
        count.0 += 1;
        if clock() - count.1 > 5.0 {
            log::debug!("{} frames in {:.1} s", count.0, clock() - count.1);
            count = (0, clock());
        }
        sys.bars(a.light_bars(), a.immersive());
    }
    Ok(())
}

/// Feeds touches and the Back key to the app; true if anything came in.
fn input(droid: &AndroidApp, a: &mut App, scale: f32) -> bool {
    let mut any = false;
    let Ok(mut it) = droid.input_events_iter() else { return false };
    while it.next(|e| {
        match e {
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
            InputEvent::KeyEvent(k) if k.key_code() == Keycode::Back => {
                any = true;
                match k.action() {
                    KeyAction::Up if a.back() => InputStatus::Handled,
                    // Nothing left to close: the system takes the app off the screen.
                    KeyAction::Up => {
                        hide(droid);
                        InputStatus::Handled
                    }
                    _ => InputStatus::Handled,
                }
            }
            _ => InputStatus::Unhandled,
        }
    }) {}
    any
}

/// Sends the app to the background, as Back does on a home screen app.
fn hide(droid: &AndroidApp) {
    // SAFETY: see `System::new`.
    if let Ok(j) = unsafe { jvm::Jvm::new(droid.vm_as_ptr(), droid.activity_as_ptr()) } {
        j.quiet("leaving", |env, act| {
            jvm::call(env, act, "moveTaskToBack", "(Z)Z", &[jni::objects::JValue::Bool(1)])?;
            Ok(())
        });
    }
}
