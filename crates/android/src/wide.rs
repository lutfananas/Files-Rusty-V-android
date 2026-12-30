//! A second layer above the window that can shine brighter than white. Android lets an app say
//! how bright a layer may be only for layers it hands over itself, so the pictures are drawn into
//! an image queue and passed on from there.
use crate::Screen;
use anyhow::{Context, Result, ensure};
use lumina::gfx::{Renderer, WIDE};
use ndk::native_window::NativeWindow;
use ndk_sys::{AHardwareBuffer, AImage, AImageReader, ANativeWindow};
use std::ffi::{c_char, c_int, c_void};
use std::ptr::{NonNull, null_mut};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

#[link(name = "android")]
unsafe extern "C" {
    fn ASurfaceControl_createFromWindow(parent: *mut ANativeWindow, name: *const c_char) -> *mut c_void;
    fn ASurfaceControl_release(sc: *mut c_void);
    fn ASurfaceTransaction_create() -> *mut c_void;
    fn ASurfaceTransaction_delete(t: *mut c_void);
    fn ASurfaceTransaction_apply(t: *mut c_void);
    fn ASurfaceTransaction_reparent(t: *mut c_void, sc: *mut c_void, parent: *mut c_void);
    fn ASurfaceTransaction_setOnComplete(t: *mut c_void, ctx: *mut c_void, f: extern "C" fn(*mut c_void, *mut c_void));
    fn ASurfaceTransaction_setOnCommit(t: *mut c_void, ctx: *mut c_void, f: extern "C" fn(*mut c_void, *mut c_void));
    fn ASurfaceTransactionStats_getPreviousReleaseFenceFd(s: *mut c_void, sc: *mut c_void) -> c_int;
    fn ASurfaceTransaction_setVisibility(t: *mut c_void, sc: *mut c_void, v: i8);
    fn ASurfaceTransaction_setZOrder(t: *mut c_void, sc: *mut c_void, z: i32);
    fn ASurfaceTransaction_setBuffer(t: *mut c_void, sc: *mut c_void, b: *mut AHardwareBuffer, fence: c_int);
    fn ASurfaceTransaction_setBufferTransparency(t: *mut c_void, sc: *mut c_void, v: i8);
    fn ASurfaceTransaction_setBufferDataSpace(t: *mut c_void, sc: *mut c_void, space: i32);
}
/// Android 14.
type SetBrightness = unsafe extern "C" fn(*mut c_void, *mut c_void, f32, f32);

const FP16: i32 = 0x16;
const SAMPLED: u64 = 1 << 8;
const OVERLAY: u64 = 1 << 11;
const OPAQUE: i8 = 2;
/// sRGB that goes on above 1.
const SCRGB: i32 = 411_107_328;

/// Lives until the last frame has left the screen, which can be after the window is gone.
struct Layer {
    sc: *mut c_void,
    reader: *mut AImageReader,
    /// Frames handed over that the screen has not taken yet.
    ahead: Mutex<u32>,
    taken: Condvar,
}
// SAFETY: both handles may be used from any thread.
unsafe impl Send for Layer {}
unsafe impl Sync for Layer {}
impl Drop for Layer {
    fn drop(&mut self) {
        // SAFETY: nobody else holds them any more.
        unsafe {
            ASurfaceControl_release(self.sc);
            ndk_sys::AImageReader_delete(self.reader);
        }
    }
}

struct Handed {
    layer: Arc<Layer>,
    /// The picture this frame replaced.
    old: *mut AImage,
}
extern "C" fn committed(ctx: *mut c_void, _: *mut c_void) {
    // SAFETY: made by `Arc::into_raw` for exactly one call.
    let l = unsafe { Arc::from_raw(ctx.cast::<Layer>()) };
    let mut n = l.ahead.lock().unwrap();
    *n = n.saturating_sub(1);
    l.taken.notify_all();
}
extern "C" fn completed(ctx: *mut c_void, stats: *mut c_void) {
    // SAFETY: made by `Box::into_raw` for exactly one call; the image is not used elsewhere.
    unsafe {
        let h = Box::from_raw(ctx.cast::<Handed>());
        let fence = ASurfaceTransactionStats_getPreviousReleaseFenceFd(stats, h.layer.sc);
        if !h.old.is_null() {
            ndk_sys::AImage_deleteAsync(h.old, fence);
        } else if fence >= 0 {
            libc::close(fence);
        }
    }
}

pub struct Wide {
    surface: wgpu::Surface<'static>, // draws into the reader's queue, so it goes first
    config: wgpu::SurfaceConfiguration,
    layer: Arc<Layer>,
    now: *mut AImage,
    set: SetBrightness,
    pub shown: bool,
}
impl Wide {
    pub fn new(inst: &wgpu::Instance, gpu: &Renderer, window: &NativeWindow, w: u32, h: u32) -> Result<Self> {
        // SAFETY: a plain lookup; the signature is that of surface_control.h.
        let set = unsafe {
            let f = libc::dlsym(libc::RTLD_DEFAULT, c"ASurfaceTransaction_setExtendedRangeBrightness".as_ptr());
            ensure!(!f.is_null(), "this Android has no extended brightness");
            std::mem::transmute::<*mut c_void, SetBrightness>(f)
        };
        // SAFETY: plain constructors; what they return is checked before it is used.
        let (layer, target) = unsafe {
            let mut reader = null_mut();
            let r = ndk_sys::AImageReader_newWithUsage(w as i32, h as i32, FP16, SAMPLED | OVERLAY, 4, &mut reader);
            ensure!(r.0 == 0 && !reader.is_null(), "no image queue: {}", r.0);
            let sc = ASurfaceControl_createFromWindow(window.ptr().as_ptr().cast(), c"lumina-light".as_ptr());
            if sc.is_null() {
                ndk_sys::AImageReader_delete(reader);
                anyhow::bail!("no layer");
            }
            let layer = Arc::new(Layer { sc, reader, ahead: Mutex::new(0), taken: Condvar::new() });
            let mut p = null_mut();
            ndk_sys::AImageReader_getWindow(reader, &mut p);
            (layer, NativeWindow::clone_from_ptr(NonNull::new(p).context("no window")?.cast()))
        };
        let surface = Screen::surface(inst, &target)?;
        let caps = surface.get_capabilities(&gpu.adapter);
        ensure!(caps.formats.contains(&WIDE), "no half floats for the screen, only {:?}", caps.formats);
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: WIDE,
            width: w,
            height: h,
            present_mode: wgpu::PresentMode::Fifo,
            desired_maximum_frame_latency: 2,
            alpha_mode: caps.alpha_modes.first().copied().unwrap_or(wgpu::CompositeAlphaMode::Auto),
            view_formats: vec![],
            color_space: Default::default(),
        };
        surface.configure(&gpu.dev.device, &config);
        Ok(Wide { surface, config, layer, now: null_mut(), set, shown: false })
    }
    pub fn is(&self, w: u32, h: u32) -> bool {
        (self.config.width, self.config.height) == (w, h)
    }
    /// The next frame to draw. Waits for the beat of the screen, which an image queue lacks.
    pub fn begin(&mut self, gpu: &Renderer) -> Option<wgpu::SurfaceTexture> {
        let n = self.layer.ahead.lock().unwrap();
        let (mut n, late) = self.layer.taken.wait_timeout_while(n, Duration::from_millis(100), |n| *n > 1).unwrap();
        if late.timed_out() {
            *n = 0;
        }
        drop(n);
        use wgpu::CurrentSurfaceTexture as C;
        match self.surface.get_current_texture() {
            C::Success(f) | C::Suboptimal(f) => Some(f),
            C::Lost | C::Outdated => {
                self.surface.configure(&gpu.dev.device, &self.config);
                None
            }
            _ => None,
        }
    }
    /// Shows the frame. `now` is the brightest it holds and `want` what it would like, both as
    /// multiples of white.
    pub fn present(&mut self, gpu: &Renderer, f: wgpu::SurfaceTexture, now: f32, want: f32) {
        gpu.dev.queue.present(f);
        // SAFETY: every handle is live; the image belongs to this struct until a later frame has
        // replaced it on the screen, and the fences change hands as the functions say.
        unsafe {
            let (mut img, mut fence) = (null_mut(), -1);
            for _ in 0..20 {
                if ndk_sys::AImageReader_acquireNextImageAsync(self.layer.reader, &mut img, &mut fence).0 == 0 && !img.is_null() {
                    break;
                }
                img = null_mut();
                std::thread::sleep(Duration::from_millis(1));
            }
            let mut buf = null_mut();
            if img.is_null() || ndk_sys::AImage_getHardwareBuffer(img, &mut buf).0 != 0 {
                log::warn!("a bright frame got lost");
                if !img.is_null() {
                    ndk_sys::AImage_deleteAsync(img, fence);
                }
                return;
            }
            let (t, sc) = (ASurfaceTransaction_create(), self.layer.sc);
            ASurfaceTransaction_setBuffer(t, sc, buf, fence);
            ASurfaceTransaction_setBufferDataSpace(t, sc, SCRGB);
            (self.set)(t, sc, now.max(1.0), want.max(1.0));
            if !self.shown {
                ASurfaceTransaction_setBufferTransparency(t, sc, OPAQUE);
                ASurfaceTransaction_setZOrder(t, sc, 1);
                ASurfaceTransaction_setVisibility(t, sc, 1);
            }
            *self.layer.ahead.lock().unwrap() += 1;
            ASurfaceTransaction_setOnCommit(t, Arc::into_raw(self.layer.clone()).cast_mut().cast(), committed);
            let old = std::mem::replace(&mut self.now, img);
            ASurfaceTransaction_setOnComplete(t, Box::into_raw(Box::new(Handed { layer: self.layer.clone(), old })).cast(), completed);
            ASurfaceTransaction_apply(t);
            ASurfaceTransaction_delete(t);
        }
        self.shown = true;
    }
    /// Uncovers the window below.
    pub fn hide(&mut self) {
        // SAFETY: live handles.
        unsafe {
            let t = ASurfaceTransaction_create();
            ASurfaceTransaction_setVisibility(t, self.layer.sc, 0);
            ASurfaceTransaction_apply(t);
            ASurfaceTransaction_delete(t);
        }
        self.shown = false;
    }
}
impl Drop for Wide {
    fn drop(&mut self) {
        // SAFETY: live handles; the layer itself goes with its last frame.
        unsafe {
            let t = ASurfaceTransaction_create();
            ASurfaceTransaction_setVisibility(t, self.layer.sc, 0);
            ASurfaceTransaction_reparent(t, self.layer.sc, null_mut());
            ASurfaceTransaction_apply(t);
            ASurfaceTransaction_delete(t);
        }
    }
}
