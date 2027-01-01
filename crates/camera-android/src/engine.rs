//! Drives the camera on a thread of its own. The app says what it wants; this finds the way there.
use crate::clock;
use crate::phone::Phone;
use crate::session;
use crate::tape::{Feeder, Pace, Spec, Tape};
use anyhow::{Context as _, Result, bail, ensure};
use camera::dng::{self, Raw};
use camera::eyes::Eyes;
use camera::feed::Feed;
use camera::flow::{Motion, Watch};
use camera::lens::{Comes, PLAIN, Show, Way, Whole};
use camera::rig::*;
use camera::series::{Kind, Raws, Series};
use droid::cams::{self, Cam, Manager, Meta};
use droid::log;
use lumina::gfx::{Device as Chip, Tex};
use lumina::util::tr;
use ndk_sys as sys;
use ndk_sys::acamera_metadata_tag as T;
use std::collections::VecDeque;
use std::ffi::{CString, c_int, c_void};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicI64, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::Duration;

/// What a finished exposure says about itself.
#[derive(Clone, Debug, Default)]
pub struct Seen {
    pub time: i64,
    pub iso: f32,
    pub seconds: f32,
    af: i32,
    ae: i32,
    neutral: Vec<f32>,
    black: Vec<f32>,
    white: i32,
    aperture: f32,
    focal: f32,
    shade: Vec<f32>,
    noise: [f32; 2],
    /// How the sensor was read, in the maker's own numbers.
    modes: [Option<i32>; 3],
}
pub enum Msg {
    Want(Want),
    Cmd(Cmd),
    /// A picture taken with the shutter began, and when.
    Began(u32, i64),
    Took(u32, Box<Seen>),
    Seen(u32, Seen),
    Jpeg(u32, Vec<u8>),
    Raw(u32, usize, usize, Vec<u16>),
    /// The camera dropped a picture.
    Lost(u32),
    /// The camera went away: taken by another app (0) or broken.
    Gone(u32, i32),
    Filmed(Result<(), String>, String),
    Quit,
}

/// The newest preview picture, for the drawing thread.
#[derive(Default)]
pub struct Slot {
    image: Option<Image>,
    /// The same, already on the graphics chip.
    tex: Option<Arc<Tex>>,
    about: About,
    zoom: f32,
    /// The motion since the picture handed over last.
    step: Option<Motion>,
}
#[derive(Clone, Copy, Default)]
struct About {
    lens: usize,
    serial: u32,
    turn: i32,
    mirror: bool,
    base: f32,
}
struct Image(*mut sys::AImage);
// SAFETY: images are plain handles; each is used by the one that holds it.
unsafe impl Send for Image {}
impl Drop for Image {
    fn drop(&mut self) {
        // SAFETY: owned; the reader it came from is only deleted once nobody holds one of its images.
        unsafe { sys::AImage_delete(self.0) }
    }
}
/// What the preview takes, in seconds, for the log.
#[derive(Default)]
pub struct Cost {
    pub came: u32,
    pub measuring: f64,
    /// Bringing it to the graphics chip, which is part of the former.
    pub bringing: f64,
    pub seen: u32,
    pub showing: f64,
    /// By how much, at most, the driver was wrong about the zoom of a picture (1: not at all).
    pub wrong: f32,
}
#[derive(Default)]
pub struct Shared {
    slot: Mutex<Slot>,
    /// Held while the drawing thread reads a picture.
    using: Mutex<()>,
    pub cost: Mutex<Cost>,
    /// When the last picture came, in milliseconds.
    pub last: AtomicI64,
    /// Zoom by the moment of exposure.
    zooms: Mutex<VecDeque<(i64, f32)>>,
    pub light: Mutex<Light>,
    pub events: Mutex<Vec<Event>>,
    /// Brings the pictures to the graphics chip.
    pub feed: OnceLock<(Chip, Mutex<Feed>, Arc<Eyes>)>,
}
impl Shared {
    fn event(&self, p: &Phone, e: Event) {
        self.events.lock().unwrap().push(e);
        p.wake();
    }
    fn zoom(&self, time: i64, z: f32) {
        let mut q = self.zooms.lock().unwrap();
        match q.iter_mut().rev().find(|e| e.0 == time) {
            Some(e) => e.1 = z,
            None => q.push_back((time, z)),
        }
        while q.len() > 40 {
            q.pop_front();
        }
    }
    /// The zoom a picture was taken with, as far as is known by now.
    fn zoom_at(&self, time: i64) -> f32 {
        let q = self.zooms.lock().unwrap();
        q.iter().find(|e| e.0 == time).or(q.back()).map_or(1.0, |e| e.1)
    }
    /// Hands the newest picture over, if it was not shown yet.
    pub fn show(&self, show: &mut dyn FnMut(&Frame, Option<Arc<Tex>>)) -> bool {
        let _using = self.using.lock().unwrap();
        let start = droid::shell::clock();
        // Out of the slot at once: the camera must never wait for the screen, or it runs out of
        // buffers and loses pictures.
        let (i, a, zoom, step, tex) = {
            let mut s = self.slot.lock().unwrap();
            let Some(i) = s.image.take() else { return false };
            (i, s.about, s.zoom, s.step.take(), s.tex.take())
        };
        let Some(f) = i.frame(a, zoom, step) else { return false };
        show(&f, tex);
        drop(i);
        let mut c = self.cost.lock().unwrap();
        (c.seen, c.showing) = (c.seen + 1, c.showing + droid::shell::clock() - start);
        true
    }
}
impl Image {
    fn time(&self) -> i64 {
        let mut time = 0;
        // SAFETY: the image is owned.
        unsafe { sys::AImage_getTimestamp(self.0, &mut time) };
        time
    }
    fn frame(&self, a: About, zoom: f32, step: Option<Motion>) -> Option<Frame<'_>> {
        // SAFETY: the planes live as long as the image, which the result borrows.
        unsafe {
            let (mut w, mut h) = (0, 0);
            sys::AImage_getWidth(self.0, &mut w);
            sys::AImage_getHeight(self.0, &mut h);
            let plane = |n: c_int| -> Option<(&[u8], usize, usize)> {
                let (mut p, mut len, mut row, mut step) = (null_mut(), 0, 0, 0);
                let r = sys::AImage_getPlaneData(self.0, n, &mut p, &mut len);
                sys::AImage_getPlaneRowStride(self.0, n, &mut row);
                sys::AImage_getPlanePixelStride(self.0, n, &mut step);
                (r.0 == 0 && !p.is_null() && len > 0).then(|| (std::slice::from_raw_parts(p, len as usize), row as usize, step as usize))
            };
            let (y, u, v) = (plane(0)?, plane(1)?, plane(2)?);
            Some(Frame { w: w as u32, h: h as u32, y: y.0, y_row: y.1, u: u.0, v: v.0, c_row: u.1, c_step: u.2, turn: a.turn, mirror: a.mirror, lens: a.lens, serial: a.serial, zoom: zoom * a.base, time: self.time(), step })
        }
    }
}

/// What the callbacks of one session know. They may come after the session was closed, so this
/// small thing is never freed.
struct Ctx {
    serial: u32,
    tx: Sender<Msg>,
    shared: Arc<Shared>,
    phone: Arc<Phone>,
    about: About,
    watch: Mutex<Watch>,
    /// Takes the preview for Live Photos.
    live: Mutex<Option<Feeder>>,
    /// Callbacks read it for as long as they use their reader.
    closed: RwLock<bool>,
}
impl Ctx {
    fn new(serial: u32, tx: Sender<Msg>, shared: Arc<Shared>, phone: Arc<Phone>, about: About) -> &'static Self {
        Box::leak(Box::new(Ctx { serial, tx, shared, phone, about, watch: Default::default(), live: Mutex::new(None), closed: RwLock::new(false) }))
    }
    /// The same for another try: once closed, also by a try that was refused, one stays deaf.
    fn again(&self) -> &'static Self {
        Self::new(self.serial, self.tx.clone(), self.shared.clone(), self.phone.clone(), self.about)
    }
}
unsafe fn ctx<'a>(p: *mut c_void) -> &'a Ctx {
    // SAFETY: every callback is registered with a leaked `Ctx`.
    unsafe { &*(p as *const Ctx) }
}
unsafe extern "C" fn on_state(_: *mut c_void, _: *mut sys::ACameraCaptureSession) {}
unsafe extern "C" fn on_gone(c: *mut c_void, _: *mut sys::ACameraDevice) {
    let c = unsafe { ctx(c) };
    let _ = c.tx.send(Msg::Gone(c.serial, 0));
}
unsafe extern "C" fn on_error(c: *mut c_void, _: *mut sys::ACameraDevice, e: c_int) {
    let c = unsafe { ctx(c) };
    let _ = c.tx.send(Msg::Gone(c.serial, e));
}
unsafe extern "C" fn on_started(c: *mut c_void, _: *mut sys::ACameraCaptureSession, r: *const sys::ACaptureRequest, time: i64) {
    let c = unsafe { ctx(c) };
    // SAFETY: the entry is read at once.
    unsafe {
        let mut e: sys::ACameraMetadata_const_entry = std::mem::zeroed();
        if sys::ACaptureRequest_getConstEntry(r, T::ACAMERA_CONTROL_ZOOM_RATIO.0, &mut e).0 == 0 && e.count > 0 {
            c.shared.zoom(time, *e.data.f);
        }
    }
}
unsafe extern "C" fn on_shot(p: *mut c_void, s: *mut sys::ACameraCaptureSession, r: *const sys::ACaptureRequest, time: i64) {
    unsafe { on_started(p, s, r, time) };
    let c = unsafe { ctx(p) };
    let _ = c.tx.send(Msg::Began(c.serial, time));
}
fn seen(m: &Meta, all: bool) -> Seen {
    let f = |t: sys::acamera_metadata_tag| m.f32s(t.0).first().copied().unwrap_or(0.0);
    let boost = m.int(T::ACAMERA_CONTROL_POST_RAW_SENSITIVITY_BOOST.0).unwrap_or(100) as f32 / 100.0;
    let mut s = Seen {
        time: m.i64s(T::ACAMERA_SENSOR_TIMESTAMP.0).first().copied().unwrap_or(0),
        iso: m.int(T::ACAMERA_SENSOR_SENSITIVITY.0).unwrap_or(0) as f32,
        seconds: m.i64s(T::ACAMERA_SENSOR_EXPOSURE_TIME.0).first().copied().unwrap_or(0) as f32 * 1e-9,
        af: m.int(T::ACAMERA_CONTROL_AF_STATE.0).unwrap_or(0),
        ae: m.int(T::ACAMERA_CONTROL_AE_STATE.0).unwrap_or(0),
        ..Default::default()
    };
    if all {
        s.neutral = m.f32s(T::ACAMERA_SENSOR_NEUTRAL_COLOR_POINT.0);
        s.black = m.f32s(T::ACAMERA_SENSOR_DYNAMIC_BLACK_LEVEL.0);
        s.white = m.int(T::ACAMERA_SENSOR_DYNAMIC_WHITE_LEVEL.0).unwrap_or(0);
        s.aperture = f(T::ACAMERA_LENS_APERTURE);
        s.focal = f(T::ACAMERA_LENS_FOCAL_LENGTH);
        s.shade = m.f32s(T::ACAMERA_STATISTICS_LENS_SHADING_MAP.0);
        s.modes = cams::tag::XIAOMI_MODES.map(|t| m.int(t));
        if let Some(cams::Val::F64(v)) = m.get(T::ACAMERA_SENSOR_NOISE_PROFILE.0)
            && v.len() >= 2
        {
            let n = (v.len() / 2) as f64;
            s.noise = [0, 1].map(|k| (v.iter().skip(k).step_by(2).sum::<f64>() / n) as f32);
        }
    } else {
        s.iso *= boost;
    }
    s
}
unsafe extern "C" fn on_seen(p: *mut c_void, _: *mut sys::ACameraCaptureSession, _: *mut sys::ACaptureRequest, m: *const sys::ACameraMetadata) {
    let c = unsafe { ctx(p) };
    // SAFETY: only read inside this call.
    let m = unsafe { Meta::borrowed(m) };
    let s = seen(&m, false);
    if let Some(z) = m.f32s(T::ACAMERA_CONTROL_ZOOM_RATIO.0).first() {
        c.shared.zoom(s.time, *z);
    }
    *c.shared.light.lock().unwrap() = Light { iso: s.iso, seconds: s.seconds, focused: matches!(s.af, 2 | 4) };
    let _ = c.tx.send(Msg::Seen(c.serial, s));
}
unsafe extern "C" fn on_took(p: *mut c_void, _: *mut sys::ACameraCaptureSession, _: *mut sys::ACaptureRequest, m: *const sys::ACameraMetadata) {
    let c = unsafe { ctx(p) };
    // SAFETY: only read inside this call.
    let s = seen(&unsafe { Meta::borrowed(m) }, true);
    let _ = c.tx.send(Msg::Took(c.serial, Box::new(s)));
}
unsafe extern "C" fn on_lost(p: *mut c_void, _: *mut sys::ACameraCaptureSession, _: *mut sys::ACaptureRequest, _: *mut sys::ACameraCaptureFailure) {
    let c = unsafe { ctx(p) };
    let _ = c.tx.send(Msg::Lost(c.serial));
}
unsafe extern "C" fn on_preview(p: *mut c_void, r: *mut sys::AImageReader) {
    let c = unsafe { ctx(p) };
    let closed = c.closed.read().unwrap();
    if *closed {
        return;
    }
    let mut i = null_mut();
    // SAFETY: a new image is owned from here on.
    if unsafe { sys::AImageReader_acquireLatestImage(r, &mut i) }.0 != 0 || i.is_null() {
        return;
    }
    let start = droid::shell::clock();
    let i = Image(i);
    thread_local!(static SWIFT: () = droid::shell::swift(560));
    SWIFT.with(|_| ());
    let zoom = c.shared.zoom_at(i.time());
    let mut brought = 0.0;
    let tex = c.shared.feed.get().and_then(|(d, f, eyes)| {
        let frame = i.frame(c.about, zoom, None)?;
        let t = f.lock().unwrap().show(d, &frame);
        brought = droid::shell::clock() - start;
        eyes.show(&frame);
        t
    });
    if let Some(l) = &*c.live.lock().unwrap()
        && let Some(f) = i.frame(c.about, zoom, None)
    {
        l.give(&f);
    }
    // Measured here, so that the drawing thread keeps its time for the 120 pictures a second.
    let (zoom, step, wrong) = {
        let mut w = c.watch.lock().unwrap();
        let step = i.frame(c.about, zoom, None).and_then(|f| w.see(&f));
        let z = w.zoom(zoom);
        (z, step, (z / zoom).max(zoom / z))
    };
    let mut s = c.shared.slot.lock().unwrap();
    // One the screen never saw: its motion belongs to the way to this one.
    s.step = if s.image.is_some() && s.about.serial == c.about.serial { s.step.zip(step).map(|(a, b)| a.then(b)) } else { step };
    (s.image, s.tex, s.about, s.zoom) = (Some(i), tex, c.about, zoom);
    drop(s);
    c.shared.last.store((start * 1e3) as i64, Relaxed);
    c.phone.wake();
    let mut k = c.shared.cost.lock().unwrap();
    k.bringing += brought;
    (k.came, k.measuring, k.wrong) = (k.came + 1, k.measuring + droid::shell::clock() - start, k.wrong.max(wrong));
}
unsafe extern "C" fn on_jpeg(p: *mut c_void, r: *mut sys::AImageReader) {
    let c = unsafe { ctx(p) };
    let closed = c.closed.read().unwrap();
    if *closed {
        return;
    }
    let mut i = null_mut();
    // SAFETY: the bytes are copied before the image is given back.
    unsafe {
        while sys::AImageReader_acquireNextImage(r, &mut i).0 == 0 && !i.is_null() {
            let own = Image(i);
            let (mut d, mut n) = (null_mut(), 0);
            if sys::AImage_getPlaneData(own.0, 0, &mut d, &mut n).0 == 0 && !d.is_null() && n > 0 {
                let _ = c.tx.send(Msg::Jpeg(c.serial, std::slice::from_raw_parts(d, n as usize).to_vec()));
            }
            i = null_mut();
        }
    }
}
/// Every photosite without compression. It is packed right here: nothing else waits for this thread.
unsafe extern "C" fn on_loose(p: *mut c_void, r: *mut sys::AImageReader) {
    // SAFETY: as the camera calls it.
    unsafe { loose(p, r, true) }
}
/// The same next to a raw one, which is the one that counts.
unsafe extern "C" fn on_beside(p: *mut c_void, r: *mut sys::AImageReader) {
    // SAFETY: as above.
    unsafe { loose(p, r, false) }
}
unsafe fn loose(p: *mut c_void, r: *mut sys::AImageReader, wanted: bool) {
    let c = unsafe { ctx(p) };
    let closed = c.closed.read().unwrap();
    if *closed {
        return;
    }
    let mut i = null_mut();
    // SAFETY: a new image is owned from here on.
    let e = unsafe { sys::AImageReader_acquireNextImage(r, &mut i) }.0;
    if e != 0 || i.is_null() {
        log::error!("every photosite: came, but cannot be taken ({e})");
        return;
    }
    let i = Image(i);
    let start = clock::us();
    let Some(f) = i.frame(c.about, 1.0, None) else {
        log::error!("every photosite: came, but cannot be read");
        return;
    };
    let l = camera::still::Loose { w: f.w as usize, h: f.h as usize, y: f.y, y_row: f.y_row, u: f.u, v: f.v, c_row: f.c_row, c_step: f.c_step };
    let came = camera::whole::loose(&l);
    log::info!("every photosite: finished picture {} x {}, rows of {} and {}: {came:?}, {:.2} as fine as it could be", f.w, f.h, f.y_row, f.c_row, camera::whole::fine(&l));
    if !wanted {
        return;
    }
    if !came.good() {
        let _ = c.tx.send(Msg::Lost(c.serial));
        return;
    }
    match camera::still::packed(l, 92) {
        Ok(d) => {
            log::info!("every photosite: {} x {} packed in {} ms", f.w, f.h, (clock::us() - start) / 1000);
            let _ = c.tx.send(Msg::Jpeg(c.serial, d));
        }
        Err(e) => log::error!("every photosite: {e:#}"),
    }
}
/// A preview nobody looks at.
unsafe extern "C" fn on_spare(p: *mut c_void, r: *mut sys::AImageReader) {
    let c = unsafe { ctx(p) };
    let closed = c.closed.read().unwrap();
    let mut i = null_mut();
    // SAFETY: given back at once.
    if !*closed && unsafe { sys::AImageReader_acquireLatestImage(r, &mut i) }.0 == 0 && !i.is_null() {
        drop(Image(i));
    }
}
unsafe extern "C" fn on_raw(p: *mut c_void, r: *mut sys::AImageReader) {
    let c = unsafe { ctx(p) };
    let closed = c.closed.read().unwrap();
    if *closed {
        return;
    }
    let mut i = null_mut();
    // SAFETY: as above.
    unsafe {
        if sys::AImageReader_acquireNextImage(r, &mut i).0 != 0 || i.is_null() {
            return;
        }
        let own = Image(i);
        let (mut d, mut n, mut w, mut h, mut row) = (null_mut(), 0, 0, 0, 0);
        sys::AImage_getWidth(own.0, &mut w);
        sys::AImage_getHeight(own.0, &mut h);
        sys::AImage_getPlaneRowStride(own.0, 0, &mut row);
        if sys::AImage_getPlaneData(own.0, 0, &mut d, &mut n).0 == 0 && !d.is_null() && n > 0 {
            let all = std::slice::from_raw_parts(d, n as usize);
            // Copied line by line: at twenty a second there is no time for more.
            let mut px = Vec::<u16>::with_capacity(w as usize * h as usize);
            for l in all.chunks(row.max(1) as usize).take(h as usize).filter(|l| l.len() >= w as usize * 2) {
                let at = px.len();
                std::ptr::copy_nonoverlapping(l.as_ptr(), px.as_mut_ptr().add(at).cast(), w as usize * 2);
                px.set_len(at + w as usize);
            }
            if px.len() == (w * h) as usize {
                let _ = c.tx.send(Msg::Raw(c.serial, w as usize, h as usize, px));
            } else {
                log::warn!("raw {w}x{h}: {n} bytes in rows of {row} are not enough");
            }
        }
    }
}

/// Marks on buffers: for the graphics chip, and for what puts the screen together.
const SCREEN: u64 = 1 << 8 | 1 << 11;
struct Reader(*mut sys::AImageReader, *mut sys::ANativeWindow);
impl Reader {
    /// `marks`: more that the buffers are for.
    fn new(format: i32, (w, h): (i32, i32), most: i32, marks: u64, c: &'static Ctx, f: unsafe extern "C" fn(*mut c_void, *mut sys::AImageReader)) -> Result<Self> {
        // SAFETY: the reader is owned by the result; the listener's context is never freed.
        unsafe {
            let mut r = null_mut();
            // 3: the processor reads it often. Else: for the screen.
            let s = sys::AImageReader_newWithUsage(w, h, format, if format == cams::PRIVATE { SCREEN } else { 3 } | marks, most, &mut r);
            ensure!(s.0 == 0 && !r.is_null(), "no buffers for {w}x{h} ({})", s.0);
            let mut me = Reader(r, null_mut());
            let mut l = sys::AImageReader_ImageListener { context: c as *const Ctx as *mut c_void, onImageAvailable: Some(f) };
            sys::AImageReader_setImageListener(r, &mut l);
            sys::AImageReader_getWindow(r, &mut me.1);
            ensure!(!me.1.is_null(), "no window");
            Ok(me)
        }
    }
}
/// One reader of each kind, with windows whose addresses rise in this order: so the NDK sets them
/// up one after the other, and [`camera::lens::rising`] tells why that matters. No buffers are made
/// before the camera needs them, so those that are left over cost nothing.
fn lined(makes: &[&dyn Fn() -> Result<Reader>]) -> Result<Vec<Reader>> {
    let mut made: Vec<Vec<Reader>> = makes.iter().map(|_| vec![]).collect();
    for n in 1.. {
        for (m, v) in makes.iter().zip(&mut made) {
            v.push(m()?);
        }
        let at: Vec<Vec<usize>> = made.iter().map(|v| v.iter().map(|r| r.1 as usize).collect()).collect();
        // So many never took turns without luck. Then in any order: better than no camera.
        let Some(pick) = camera::lens::rising(&at).or((n == 24).then(|| vec![0; makes.len()])) else { continue };
        log::info!("outputs in order {} after {n} tries", n < 24);
        return Ok(made.iter_mut().zip(pick).map(|(v, i)| v.swap_remove(i)).collect());
    }
    unreachable!()
}
impl Drop for Reader {
    fn drop(&mut self) {
        // SAFETY: no more calls, then gone. Images of it have been given back before.
        unsafe {
            sys::AImageReader_setImageListener(self.0, null_mut());
            sys::AImageReader_delete(self.0);
        }
    }
}

/// Which outputs a session has.
#[derive(Clone, Debug)]
struct Plan {
    view: (i32, i32),
    jpeg: Option<(i32, i32)>,
    raw: Option<(i32, i32)>,
    film: Option<Spec>,
    live: bool,
    way: Way,
    /// The JPEG has every photosite.
    whole: Option<Whole>,
}
impl Plan {
    /// Has to give more pictures than the driver may be willing to.
    fn quick(&self) -> bool {
        !self.live && self.film.is_some_and(|f| f.fps >= 50)
    }
    /// Gets a camera that was just opened: the driver may have decided things back then.
    fn fresh(&self) -> bool {
        self.quick() || self.whole.is_some()
    }
    /// Every photosite comes as the sensor saw it.
    fn sees(&self) -> bool {
        self.whole.is_some_and(|w| w.comes.raw())
    }
    /// The size of its photos.
    fn size(&self) -> Option<(i32, i32)> {
        if self.sees() { self.raw } else { self.jpeg }
    }
}
/// The settings that need a new session when they change.
#[derive(Clone, Debug, PartialEq)]
struct Setup {
    lens: usize,
    film: Option<(Film, Mode)>,
    photo: usize,
    whole: bool,
    deep: bool,
    raw: bool,
    live: bool,
    steady: bool,
}
impl Setup {
    fn of(w: &Want) -> Self {
        let film = w.mode.films().then_some((w.film, w.mode));
        let whole = w.whole && film.is_none();
        Setup { lens: w.lens, film, photo: if film.is_some() { 0 } else { w.photo }, whole, deep: whole && w.deep, raw: w.raw, live: w.live, steady: w.steady && film.is_some() }
    }
}
struct Session {
    ptr: *mut sys::ACameraCaptureSession,
    view: Reader,
    /// Another preview, which only the driver needs.
    spare: Option<Reader>,
    jpeg: Option<Reader>,
    raw: Option<Reader>,
    tape: Option<Tape>,
    plan: Plan,
    ctx: &'static Ctx,
    /// Pictures per second.
    fps: u32,
}
impl Session {
    /// Where every picture of the preview goes, in the order Xiaomi's app has them.
    fn views(&self) -> Vec<*mut sys::ANativeWindow> {
        [self.spare.as_ref().map(|r| r.1), Some(self.view.1)].into_iter().flatten().collect()
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        // Waits for callbacks that are at work; later ones do nothing. A picture still in the slot,
        // or in the hands of the drawing thread, goes back before its reader.
        *self.ctx.closed.write().unwrap() = true;
        *self.ctx.live.lock().unwrap() = None;
        let mut s = self.ctx.shared.slot.lock().unwrap();
        if s.about.serial == self.ctx.serial {
            (s.image, s.tex) = (None, None);
        }
        drop(s);
        drop(self.ctx.shared.using.lock().unwrap());
    }
}
struct Device {
    ptr: *mut sys::ACameraDevice,
    lens: usize,
    door: usize,
    /// It has had a session already.
    used: std::cell::Cell<bool>,
}
impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: open until here.
        unsafe { sys::ACameraDevice_close(self.ptr) };
    }
}
struct Request(*mut sys::ACaptureRequest, Vec<*mut sys::ACameraOutputTarget>);
impl Drop for Request {
    fn drop(&mut self) {
        // SAFETY: both owned.
        unsafe {
            for t in &self.1 {
                sys::ACaptureRequest_removeTarget(self.0, *t);
                sys::ACameraOutputTarget_free(*t);
            }
            sys::ACaptureRequest_free(self.0);
        }
    }
}
impl Request {
    fn new(d: &Device, template: u32, to: &[*mut sys::ANativeWindow]) -> Result<Self> {
        // SAFETY: windows live as long as their session, requests shorter.
        unsafe {
            let mut r = null_mut();
            let s = sys::ACameraDevice_createCaptureRequest(d.ptr, sys::ACameraDevice_request_template(template), &mut r);
            ensure!(s.0 == 0 && !r.is_null(), "no request ({})", s.0);
            let mut me = Request(r, vec![]);
            for w in to {
                let mut t = null_mut();
                sys::ACameraOutputTarget_create(*w, &mut t);
                ensure!(!t.is_null(), "no target");
                me.1.push(t);
                sys::ACaptureRequest_addTarget(r, t);
            }
            Ok(me)
        }
    }
    fn u8(&self, t: sys::acamera_metadata_tag, v: u8) {
        // SAFETY: the value is copied. Unknown settings are refused and left alone.
        unsafe { sys::ACaptureRequest_setEntry_u8(self.0, t.0, 1, &v) };
    }
    fn i32s(&self, t: sys::acamera_metadata_tag, v: &[i32]) -> i32 {
        // SAFETY: as above.
        unsafe { sys::ACaptureRequest_setEntry_i32(self.0, t.0, v.len() as u32, v.as_ptr()) }.0
    }
    fn i64(&self, t: sys::acamera_metadata_tag, v: i64) {
        // SAFETY: as above.
        unsafe { sys::ACaptureRequest_setEntry_i64(self.0, t.0, 1, &v) };
    }
    fn f32(&self, t: sys::acamera_metadata_tag, v: f32) {
        // SAFETY: as above.
        unsafe { sys::ACaptureRequest_setEntry_float(self.0, t.0, 1, &v) };
    }
}

/// Whether a file that should have every photosite is a picture all over.
fn whole_file(d: &[u8], size: (u32, u32)) -> bool {
    if size.0 as u64 * (size.1 as u64) < 30_000_000 {
        return true;
    }
    match lumina::meta::unjpeg(d) {
        Ok(i) => {
            let came = camera::whole::photo(&i);
            log::info!("every photosite: file of {} x {}, fine detail {:.2}: {came:?}", i.w, i.h, camera::still::fine(&i));
            came.good()
        }
        Err(e) => {
            log::warn!("every photosite: not readable: {e:#}");
            false
        }
    }
}

/// A press of the shutter that is still coming in.
struct Pending {
    /// Requests, and the pictures that come of each.
    n: usize,
    each: usize,
    shot: Shot,
    /// Raw pictures that belong to it, and those that came.
    raws: usize,
    px: Vec<(usize, usize, Vec<u16>)>,
    series: Option<Series>,
    zoom: f32,
    seen: Option<Box<Seen>>,
    live: bool,
    /// Moment of the first exposure on the steady clock, microseconds.
    at: Option<i64>,
    /// When something was heard of it last, and how long to wait for more.
    news: i64,
    wait: i64,
    turn: i32,
    mirror: bool,
    lost: usize,
    began: usize,
    /// Only to see whether this session gives what it promised.
    test: bool,
}
impl Pending {
    fn whole(&self) -> bool {
        self.shot.jpegs.len() + self.px.len() + self.lost >= self.n * self.each
    }
}
/// Lighting up and measuring before a picture with flash.
struct Before {
    n: u32,
    since: i64,
    started: bool,
}

/// A camera as the app knows it, with what only the engine needs.
pub struct Known {
    pub lens: Lens,
    pub cam: Cam,
    /// The same lens as a camera of its own, where that one can film at 60 pictures a second or
    /// gives every photosite.
    pub doors: Vec<Cam>,
}
impl Known {
    /// The camera behind a door of a [`Way`].
    fn door(&self, d: usize) -> &Cam {
        d.checked_sub(1).and_then(|d| self.doors.get(d)).unwrap_or(&self.cam)
    }
}
fn films(c: &Cam) -> (Vec<Film>, Vec<Film>) {
    let (mut v, mut fast) = (vec![], vec![]);
    for (w, h) in [(3840, 2160), (1920, 1080), (1280, 720)] {
        if !c.has(cams::PRIVATE, w, h) || (h == 720 && !v.is_empty()) {
            continue;
        }
        let rate = c.rate(cams::PRIVATE, w, h);
        for fps in [240, 120, 60, 30, 24] {
            let range = c.fps.iter().any(|f| f.1 == fps && (f.0 == fps || fps >= 30));
            if rate + 1.0 >= fps as f32 && (range || fps == 30) {
                let f = Film { w: w as u32, h: h as u32, fps: fps as u32 };
                if fps > 60 { fast.push(f) } else { v.push(f) }
            }
        }
    }
    (v, fast)
}
fn ratio(a: (i32, i32)) -> f32 {
    a.0 as f32 / a.1.max(1) as f32
}
fn photos(c: &Cam) -> Vec<(u32, u32)> {
    let mut v: Vec<(i32, i32)> = c.streams.iter().filter(|s| s.0 == cams::JPEG).map(|s| (s.1, s.2)).collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.0 as i64 * s.1 as i64));
    v.dedup();
    let largest = v.first().copied();
    let mut four: Vec<_> = v.into_iter().filter(|s| (ratio(*s) - 4.0 / 3.0).abs() < 0.02 && s.0 * s.1 > 3_000_000).collect();
    if four.is_empty() {
        four.extend(largest);
    }
    four.truncate(4);
    four.into_iter().map(|s| (s.0 as u32, s.1 as u32)).collect()
}
/// All cameras worth showing: also single lenses that the phone only names when asked for them.
pub fn cameras(m: &Manager) -> Vec<Known> {
    let listed = m.ids();
    let mut ids = listed.clone();
    ids.extend((0..64).map(|i| i.to_string()).filter(|i| !listed.contains(i)));
    let mut out: Vec<Known> = vec![];
    let mut main = [0.0f32; 2];
    for id in ids {
        let Ok(meta) = m.traits(&id) else { continue };
        let c = Cam::read(&id, &meta);
        let side = c.facing as usize;
        let usable = side < 2 && (c.caps.is_empty() || c.caps.contains(&0)) && c.largest(cams::YUV).is_some() && c.largest(cams::JPEG).is_some();
        // Tiny sensors measure depth or are for the very close.
        if !usable || c.array.0 as i64 * (c.array.1 as i64) < 1_800_000 {
            continue;
        }
        let mm = if c.mm > 1.0 { c.mm } else { 26.0 };
        if main[side] == 0.0 {
            main[side] = mm;
        }
        let base = mm / main[side];
        let base = if (base - 1.0).abs() < 0.03 { 1.0 } else { base };
        let front = c.facing == 0;
        let zoom = (c.zoom.0.max(0.1), c.zoom.1.max(1.0));
        let range = (zoom.0 * base, zoom.1 * base);
        // Another door to a view that is already there.
        let same = out.iter().any(|k| k.lens.front == front && ((k.lens.base / base - 1.0).abs() < 0.2 || (k.cam.physical.contains(&id) && k.lens.range.0 <= range.0 * 1.05)));
        if same {
            let quick = c.sixty.as_ref().is_some_and(|s| !s.is_empty());
            if let Some(k) = out.iter_mut().find(|k| k.lens.front == front && k.cam.physical.contains(&id) && (quick || c.whole.is_some()) && (k.lens.mm / mm - 1.0).abs() < 0.03) {
                log::info!("camera {id} is lens {} alone, films at 60 {quick}, every photosite {:?}", k.lens.id, c.whole);
                k.lens.whole = k.lens.whole.or(c.whole.map(|s| (s.0 as u32, s.1 as u32)));
                k.doors.push(c);
            }
            continue;
        }
        let (mut films, fast) = films(&c);
        let sixty = c.sixty.as_ref().map(|s| camera::lens::sixty(s, &c.fast, c.has(cams::PRIVATE, 3840, 2160))).unwrap_or_default();
        let mut quick_from = range.0;
        for f in sixty.iter().filter(|f| c.has(cams::PRIVATE, f.w as i32, f.h as i32)) {
            if !films.contains(f) {
                films.push(*f);
                // The switch is for the main lens; the wide one behind the same door stays at 30.
                quick_from = range.0.max(base);
            }
        }
        films.sort_by_key(|f| std::cmp::Reverse((f.h, f.fps)));
        let ev = (c.ev.0 as f32 * c.ev.2, c.ev.1 as f32 * c.ev.2);
        let lens = Lens {
            id: id.clone(),
            front,
            mm,
            base,
            range,
            flash: c.flash,
            ev,
            raw: c.caps.contains(&3) && c.largest(cams::RAW16).is_some(),
            focus: c.regions.1 > 0 && c.af.contains(&1),
            close: c.closest >= 14.0,
            films,
            fast,
            photos: photos(&c),
            whole: c.whole.map(|s| (s.0 as u32, s.1 as u32)),
            steady: c.vstab.iter().any(|v| *v > 0),
            quick_from,
            // It has to take orders and to show what it saw.
            sensor: c.largest(cams::RAW16).filter(|_| c.caps.contains(&1) && c.caps.contains(&3) && c.iso.1 > c.iso.0 && c.shutter.1 > c.shutter.0).map(|s| Sensor { size: (s.0 as u32, s.1 as u32), iso: (c.iso.0 as f32, c.iso.1 as f32), seconds: (c.shutter.0 as f32 * 1e-9, c.shutter.1 as f32 * 1e-9) }),
        };
        log::info!("lens {id}: {} {:.0} mm base {:.2} zoom {:?} level {} caps {:?} films {:?} fast {:?} regular, {:?} fast sessions, photos {:?} raw {}", if front { "front" } else { "back" }, mm, base, range, c.level, c.caps, lens.films, lens.fast, c.fast, lens.photos, lens.raw);
        out.push(Known { lens, cam: c, doors: vec![] });
    }
    out
}

pub struct Engine {
    mgr: Manager,
    cams: Arc<Vec<Known>>,
    phone: Arc<Phone>,
    shared: Arc<Shared>,
    tx: Sender<Msg>,
    want: Option<Want>,
    dev: Option<Device>,
    ses: Option<Session>,
    setup: Option<Setup>,
    last: Option<Setup>,
    /// Sessions of before, and when they may be cleared away.
    old: Vec<(i64, Session)>,
    serial: u32,
    /// The request that runs now, as text: a new one is only sent when it differs.
    running: String,
    sent: i64,
    pending: VecDeque<Pending>,
    before: Option<Before>,
    seen: Seen,
    /// The tap the lens was last sent to, and whether brightness is held.
    aimed: u32,
    aim_at: i64,
    recording: Option<(String, Pace)>,
    next_lapse: i64,
    lapses: u32,
    retry: i64,
    fails: u32,
    /// Moments of the first pictures of a session, to see whether it is as quick as promised.
    beats: Vec<i64>,
    /// How many plans were too slow for this setup.
    skip: usize,
    /// Since when a session has to prove that it is quick enough.
    proving: Option<i64>,
    /// The ways to 60 pictures a second that worked, kept from run to run: a line for each size.
    best: String,
    /// Recording was asked for, but the session is still being tried.
    armed: Option<i64>,
    /// Lens and film for which none did.
    slow: Vec<(usize, Film)>,
    /// Since when a session for every photosite waits for its test picture, and whether that one was
    /// asked for already.
    trial: Option<(i64, bool)>,
    /// No way to every photosite was found since the app started.
    searched: bool,
    /// The lens whose ways are being tried, and how many of them are known not to work: who leaves
    /// the app meanwhile, or turns it off and on, does not have to wait for these again.
    passed: (usize, usize),
    /// The last way was taken but gave no picture: the driver may still be at it, and crash over it
    /// when it is asked for the next.
    stuck: bool,
    /// How often the camera could not be opened in a row while a way was to be tried.
    away: u32,
    /// Preview pictures this session gave.
    came: u32,
    /// The shutter was pressed meanwhile.
    held: Option<u32>,
    /// Whether the driver's list for guests has the kinds for every photosite, be it from the phone's
    /// maker or changed as root; None if nobody tried.
    door: Option<bool>,
    /// It may have them, but this app cannot look.
    hope: bool,
}

const SEC: i64 = 1_000_000;
/// So long without any news of a picture, and it is taken for lost.
const WAIT: i64 = 12 * SEC;
/// Stands for the best way where none was good.
const NONE: &str = "none";
/// The same for every photosite. The number grows with new ways, so that they get their chance.
const NOWHERE: &str = "none of 6";
/// The same with the driver's list for guests changed.
const NOWHERE_INVITED: &str = "none of 6, invited";
/// Older versions wrote these lines differently, and took a copied preview for every photosite.
fn known(line: &str) -> bool {
    line.contains("name:") && !line.contains("loose:") || [NONE, NOWHERE, NOWHERE_INVITED].iter().any(|n| line.ends_with(n))
}
impl Engine {
    pub fn start(cams: Arc<Vec<Known>>, phone: Arc<Phone>, shared: Arc<Shared>, tx: Sender<Msg>, rx: Receiver<Msg>) -> Result<std::thread::JoinHandle<()>> {
        let Some(mgr) = Manager::new() else { bail!("no camera service") };
        let best = std::fs::read_to_string(phone.file("sixty")).unwrap_or_default().lines().filter(|l| known(l)).collect::<Vec<_>>().join("\n");
        let mut e = Engine {
            proving: None, best, armed: None, slow: vec![], trial: None, searched: false, passed: (0, 0), stuck: false, away: 0, came: 0, held: None, door: None, hope: false,
            mgr, cams, phone, shared, tx, want: None, dev: None, ses: None, setup: None, last: None, old: vec![], serial: 0, running: String::new(), sent: 0, pending: VecDeque::new(), before: None,
            seen: Seen::default(), aimed: 0, aim_at: 0, recording: None, next_lapse: 0, lapses: 0, retry: 0, fails: 0, beats: vec![], skip: 0,
        };
        Ok(std::thread::Builder::new().name("camera".into()).spawn(move || e.run(&rx))?)
    }
    fn run(&mut self, rx: &Receiver<Msg>) {
        // Its helpers, which measure the pictures, start with the same.
        droid::shell::eager(-4);
        loop {
            let first = rx.recv_timeout(Duration::from_millis(if self.pending.is_empty() && self.old.is_empty() && self.recording.is_none() { 200 } else { 12 }));
            if matches!(first, Err(RecvTimeoutError::Disconnected)) {
                break;
            }
            for m in first.into_iter().chain(rx.try_iter()) {
                if matches!(m, Msg::Quit) {
                    self.close(true);
                    return;
                }
                self.take(m);
            }
            self.tick();
        }
        self.close(true);
    }
    fn event(&self, e: Event) {
        self.shared.event(&self.phone, e);
    }
    fn trouble(&self, t: &str) {
        self.event(Event::Trouble(t.into()));
    }
    fn take(&mut self, m: Msg) {
        let now = self.serial;
        match m {
            Msg::Want(w) => {
                if !w.deep && self.want.as_ref().is_some_and(|o| o.deep) {
                    self.shut();
                }
                self.want = Some(w);
            }
            Msg::Cmd(c) => {
                let r = match c {
                    Cmd::Shoot(n) => self.shoot(n, None),
                    Cmd::Series(s, n) => self.shoot(n, Some(s)),
                    Cmd::Stop => {
                        self.stop();
                        Ok(())
                    }
                    Cmd::Record(true) => self.record(),
                    Cmd::Record(false) => {
                        self.finish();
                        Ok(())
                    }
                    Cmd::Pause(on) => {
                        if let Some(t) = self.ses.as_ref().and_then(|s| s.tape.as_ref()) {
                            t.pause(on);
                        }
                        Ok(())
                    }
                };
                if let Err(e) = r {
                    log::error!("camera: {e:#}");
                    self.trouble(&format!("{e}"));
                }
            }
            Msg::Began(s, t) if s == now => {
                if let Some(p) = self.pending.iter_mut().find(|p| p.began < p.n) {
                    p.news = clock::us();
                    p.began += 1;
                    if p.at.is_none() {
                        p.at = Some(clock::mono(t / 1000));
                        if !p.test {
                            self.event(Event::Exposed);
                        }
                    }
                }
            }
            Msg::Took(s, m) if s == now => {
                if self.ses.as_ref().is_some_and(|s| s.plan.whole.is_some()) {
                    log::info!("every photosite: taken at ISO {:.0}, 1/{:.0} s, sensor mode, quad, reordered: {:?}", m.iso, 1.0 / m.seconds.max(1e-6), m.modes);
                }
                if let Some(p) = self.pending.iter_mut().find(|p| p.raws > 0 && p.seen.is_none()) {
                    p.seen = Some(m);
                }
            }
            Msg::Seen(s, m) if s == now => {
                self.pace(m.time);
                self.came += 1;
                self.seen = m;
            }
            Msg::Jpeg(s, mut d) if s == now => {
                let loose = self.ses.as_ref().is_some_and(|s| s.plan.whole.is_some_and(|w| w.comes.loose()));
                if let Some(p) = self.pending.iter_mut().find(|p| !p.whole()) {
                    if loose {
                        camera::still::turned(&mut d, p.turn);
                    }
                    p.news = clock::us();
                    p.shot.jpegs.push(d);
                }
            }
            Msg::Raw(s, w, h, px) if s == now => {
                if self.whole() {
                    let came = camera::whole::raw(&px, w, h);
                    let (least, most) = px.iter().step_by(997).fold((u16::MAX, 0), |(a, b), v| (a.min(*v), b.max(*v)));
                    log::info!("every photosite: raw {w}x{h}, values {least}..{most}: {came:?}");
                    if !came.good() {
                        return self.take(Msg::Lost(s));
                    }
                }
                if let Some(p) = self.pending.iter_mut().find(|p| p.px.len() < p.raws) {
                    p.news = clock::us();
                    p.px.push((w, h, px));
                }
            }
            Msg::Lost(s) if s == now => {
                if let Some(p) = self.pending.iter_mut().find(|p| !p.whole()) {
                    p.lost += p.each;
                }
            }
            Msg::Gone(s, e) if s == now || self.ses.is_none() => {
                log::warn!("camera gone ({e})");
                // While a way to every photosite is being tried, a driver that crashed looks the same
                // as another app that took the camera.
                let trial = self.trial.take().is_some();
                let proving = self.proving.take().is_some() && e > 0 || trial;
                self.close(true);
                self.retry = clock::us() + SEC;
                if !proving && self.searching() {
                    // Whoever asked for the session knows already, and goes on with the next way.
                    return;
                }
                if proving {
                    // That way was too much for the driver. The next one, without a word.
                    self.skip += 1;
                    if trial {
                        self.pass(self.skip);
                    }
                    return;
                }
                self.trouble(if e == 0 { tr("Another app is using the camera", "Kamera sedang dipakai aplikasi lain") } else { tr("The camera stopped and is starting again", "Kamera terhenti dan sedang dimulai lagi") });
            }
            Msg::Filmed(r, uri) => match r {
                Ok(()) => self.event(Event::Filmed(Some(uri))),
                Err(e) => {
                    log::error!("film: {e}");
                    self.phone.discard(&uri);
                    self.event(Event::Filmed(None));
                    self.trouble(&format!("{}: {e}", tr("The video was not saved", "Video tidak tersimpan")));
                }
            },
            _ => {}
        }
    }
    fn tick(&mut self) {
        let now = clock::us();
        self.old.retain(|o| o.0 > now);
        let Some(w) = self.want.clone() else { return };
        if !w.on || w.lens >= self.cams.len() {
            if self.dev.is_some() {
                // A photo still on its way: who leaves the app right after taking it gets it all the same.
                if self.ses.is_some() && self.recording.is_none() && self.pending.iter().any(|p| !p.test) {
                    self.collect(now);
                    if self.pending.iter().any(|p| !p.test) {
                        return;
                    }
                }
                self.finish();
                self.close(true);
            }
            (self.proving, self.armed, self.held) = (None, None, None);
            return;
        }
        let setup = Setup::of(&w);
        if self.last.as_ref() != Some(&setup) {
            self.last = Some(setup.clone());
            self.skip = if self.searching() && self.passed.0 == w.lens { self.passed.1 } else { 0 };
        }
        if self.recording.is_none() && self.pending.iter().all(|p| p.test) && (self.ses.is_none() || self.setup.as_ref() != Some(&setup)) && now >= self.retry {
            match self.open(&w, setup.clone()) {
                Ok(()) => self.fails = 0,
                Err(e) => {
                    log::error!("opening: {e:#}");
                    self.close(true);
                    self.fails += 1;
                    self.retry = now + SEC * self.fails.min(5) as i64;
                    if self.fails == 2 {
                        self.trouble(&format!("{}: {e}", tr("The camera does not open", "Kamera tidak mau terbuka")));
                    }
                }
            }
        }
        if self.ses.is_none() {
            return;
        }
        if self.proving.is_some_and(|t| now - t > 4 * SEC) && self.recording.is_none() {
            log::warn!("session {}: no pictures", self.serial);
            self.next_way();
            return;
        }
        if let Some((t, asked)) = self.trial {
            // Once the brightness has settled.
            if !asked && self.came >= 8 {
                self.trial = Some((now, true));
                if let Err(e) = self.fire(&w, 1, true) {
                    log::warn!("test: {e:#}");
                    self.next_way();
                    return;
                }
            } else if !asked && now - t > 4 * SEC {
                log::warn!("session {}: no pictures", self.serial);
                self.next_way();
                return;
            }
        } else if let Some(n) = self.held.take()
            && let Err(e) = self.shoot(n, None)
        {
            log::error!("camera: {e:#}");
            self.trouble(&format!("{e}"));
        }
        if self.armed.is_some_and(|t| self.proving.is_none() || now - t > 3 * SEC)
            && let Err(e) = self.record()
        {
            log::error!("camera: {e:#}");
            self.trouble(&format!("{e}"));
        }
        self.aim(&w, now);
        // More often than the camera takes pictures would only fill its queue.
        if now - self.sent > 14_000
            && let Err(e) = self.repeat(&w)
        {
            log::warn!("settings: {e:#}");
        }
        if let Err(e) = self.flash(&w, now) {
            log::warn!("flash: {e:#}");
            self.before = None;
        }
        self.lapse(&w, now);
        self.collect(now);
        if self.recording.is_some() && self.ses.as_ref().and_then(|s| s.tape.as_ref()).is_some_and(|t| t.trouble()) {
            self.finish();
        }
    }

    /// Some drivers take a session for 60 pictures a second and then give 30. That shows in the
    /// first second; the next plan gets its turn then, before anything is recorded.
    fn pace(&mut self, time: i64) {
        const FIRST: usize = 12;
        const LAST: usize = 32;
        /// Half the wanted rate shows sooner.
        const EARLY: usize = 20;
        let Some(s) = &self.ses else { return };
        let Some(want) = s.plan.film.filter(|_| s.plan.quick() && self.proving.is_some()) else { return };
        if self.recording.is_some() {
            // Not while filming, and not across it either.
            self.beats.clear();
            self.proving = Some(clock::us());
            return;
        }
        if self.beats.last().is_some_and(|b| time <= *b) {
            return;
        }
        self.beats.push(time);
        let n = self.beats.len();
        if n < EARLY {
            return;
        }
        let rate = (n - 1 - FIRST) as f64 * 1e9 / (time - self.beats[FIRST]) as f64;
        if n < LAST && rate > want.fps as f64 * 0.6 {
            return;
        }
        let way = format!("{:?}", s.plan.way);
        log::info!("session {}: {rate:.1} pictures a second, {} wanted, {way}", self.serial, want.fps);
        if rate < want.fps as f64 * 0.85 {
            self.next_way();
            return;
        }
        self.proving = None;
        if self.cam(self.setup.as_ref().map_or(0, |s| s.lens)).sixty.is_none() {
            return;
        }
        // From here on this one is the first in the row.
        self.skip = 0;
        if self.best(want.w) != way {
            self.learn(want.w, &way);
        }
    }
    /// Keeps what is best for films this wide, for the next time.
    fn learn(&mut self, wide: u32, way: &str) {
        let size = format!("{wide} ");
        let mut lines: Vec<String> = self.best.lines().filter(|l| !l.starts_with(&size)).map(str::to_owned).collect();
        lines.push(size + way);
        self.best = lines.join("\n");
        if let Err(e) = std::fs::write(self.phone.file("sixty"), &self.best) {
            log::warn!("sixty: {e}");
        }
    }
    /// What worked for films this wide.
    fn best(&self, wide: u32) -> &str {
        self.best.lines().find_map(|l| l.split_once(' ').filter(|l| l.0.parse() == Ok(wide))).map_or("", |l| l.1)
    }
    /// The test picture of a session for every photosite is here, or will not come.
    fn judge(&mut self, got: Option<(u32, u32)>) {
        let Some((key, size)) = self.ses.as_ref().and_then(|s| Some((format!("{:?}", (s.plan.way, s.plan.whole?)), s.plan.size()?))) else { return };
        log::info!("every photosite: wanted {size:?}, got {got:?} by {key}");
        if got != Some((size.0 as u32, size.1 as u32)) {
            self.next_way();
            return;
        }
        (self.trial, self.skip) = (None, 0);
        self.learn(size.0 as u32, &key);
        self.event(Event::Whole(true));
    }
    /// So many ways are known not to work.
    fn pass(&mut self, ways: usize) {
        if let Some(w) = &self.want {
            self.passed = (w.lens, ways);
        }
    }
    fn next_way(&mut self) {
        if self.trial.is_some() {
            self.stuck = true;
            self.pass(self.skip + 1);
        }
        (self.proving, self.setup, self.trial) = (None, None, None);
        self.skip += 1;
        self.beats.clear();
    }

    // ------------------------------------------------------------------ sessions
    fn close(&mut self, device: bool) {
        if let Some(s) = self.ses.take() {
            // SAFETY: open until here.
            unsafe {
                sys::ACameraCaptureSession_stopRepeating(s.ptr);
                sys::ACameraCaptureSession_abortCaptures(s.ptr);
                sys::ACameraCaptureSession_close(s.ptr);
            }
            // The camera may still write into the buffers for a moment.
            self.old.push((clock::us() + SEC, s));
        }
        // What the screen shows is a copy.
        *self.shared.slot.lock().unwrap() = Slot::default();
        if self.pending.drain(..).any(|p| !p.test) {
            self.trouble(tr("The picture was lost", "Foto hilang"));
        }
        (self.setup, self.before, self.trial, self.came) = (None, None, None, 0);
        self.running.clear();
        if device {
            // Waits until the camera has let go of everything.
            self.dev = None;
            self.old.clear();
        }
    }
    fn view(&self, c: &Cam, aspect: f32, wide: i32, fps: u32) -> (i32, i32) {
        let ok = |s: &&(i32, i32, i32)| s.0 == cams::YUV && s.1 <= wide && c.rate(cams::YUV, s.1, s.2) + 1.0 >= fps as f32;
        let near = |s: &(i32, i32, i32)| ((ratio((s.1, s.2)) - aspect).abs() * 100.0) as i32;
        let best = c.streams.iter().filter(ok).min_by_key(|s| (near(s).max(1), -s.1)).or_else(|| c.streams.iter().filter(|s| s.0 == cams::YUV && s.1 <= wide).min_by_key(|s| (near(s).max(1), -s.1)));
        best.map_or((640, 480), |s| (s.1, s.2))
    }
    fn plans(&self, w: &Want) -> Vec<Plan> {
        let k = &self.cams[w.lens];
        let c = &k.cam;
        let mut v = vec![];
        if w.mode.films() {
            let mut speeds = vec![w.film.fps];
            speeds.extend([60, 30].into_iter().filter(|f| *f < w.film.fps));
            speeds.retain(|f| !self.slow.contains(&(w.lens, Film { fps: *f, ..w.film })));
            for fps in speeds {
                let film = Spec { w: w.film.w, h: w.film.h, fps };
                let still = k.lens.photos.iter().map(|p| (p.0 as i32, p.1 as i32)).find(|p| p.0 <= film.w as i32 + 300);
                let size = c.has(cams::JPEG, film.w as i32, film.h as i32).then_some((film.w as i32, film.h as i32)).or(still);
                let size = size.filter(|_| fps < 60);
                // Behind the maker's switch the plain ranges say nothing: every way is tried.
                if fps == 60 && c.sixty.is_some() {
                    let best = self.best(film.w);
                    // Where nothing helped before, only the likeliest are tried again.
                    let most = if best == NONE { 3 } else { usize::MAX };
                    for way in camera::lens::ways(k.doors.len(), (c.xiaomi, c.named), w.steady && k.lens.steady, best).into_iter().take(most) {
                        let c = k.door(way.door);
                        if c.has(cams::PRIVATE, film.w as i32, film.h as i32) {
                            v.push(Plan { view: self.view(c, 16.0 / 9.0, 1920, fps), jpeg: None, raw: None, film: Some(film), live: false, way, whole: None });
                        }
                    }
                    continue;
                }
                for (wide, jpeg) in [(1920, size), (1920, None), (1280, None), (720, None)] {
                    let view = self.view(c, 16.0 / 9.0, wide, fps);
                    let p = Plan { view, jpeg, raw: None, film: Some(film), live: false, way: PLAIN, whole: None };
                    if v.last().is_none_or(|l: &Plan| (l.view, l.jpeg) != (p.view, p.jpeg)) || v.last().is_some_and(|l| l.film != p.film) {
                        v.push(p);
                    }
                }
            }
            return v;
        }
        if let Some(size) = k.lens.whole.filter(|_| w.whole).map(|s| (s.0 as i32, s.1 as i32)) {
            let best = self.best(size.0 as u32);
            // When nothing worked, the likeliest get another chance each time the app starts.
            let most = if self.searched { 0 } else if best == self.nowhere() { 3 } else { usize::MAX };
            if let Some(door) = (1..=k.doors.len()).chain([0]).find(|d| k.door(*d).whole == Some(size)) {
                let d = k.door(door);
                // What the maker's app shows meanwhile.
                let view = Some((1440, 1080)).filter(|v| d.has(cams::YUV, v.0, v.1) && ratio(size) < 1.4).unwrap_or_else(|| self.view(d, ratio(size), 1600, 24));
                v.extend(camera::lens::wholes(door, (c.xiaomi, c.named), self.door == Some(true) || self.hope, best).into_iter().take(most).map(|(way, whole)| Plan { view, jpeg: Some(size), raw: (whole.comes.raw() || whole.comes == Comes::Beside).then_some(size), film: None, live: false, way, whole: Some(whole) }));
            }
        }
        let size = k.lens.photos.get(w.photo).or(k.lens.photos.last()).map(|s| (s.0 as i32, s.1 as i32)).unwrap_or((640, 480));
        let raw = c.largest(cams::RAW16).filter(|_| w.raw);
        let a = ratio(size);
        for (wide, raw, live) in [(1600, raw, w.live), (1600, None, w.live), (1600, raw, false), (1600, None, false), (1280, None, false), (720, None, false)] {
            let view = self.view(c, a, wide, 24);
            let film = live.then_some(Spec { w: view.0 as u32, h: view.1 as u32, fps: 30 });
            v.push(Plan { view, jpeg: Some(size), raw, film, live, way: PLAIN, whole: None });
        }
        v
    }
    /// Writes the kinds of every photosite into the driver's list for guests, once the owner wants it.
    /// Phones whose own list has them need no root for it.
    fn invite(&mut self, w: &Want) {
        if !(w.whole && !w.mode.films()) || self.door.is_some() {
            return;
        }
        let welcome = camera::lens::welcome(|f| std::fs::read_to_string(f));
        self.hope = welcome.is_none();
        if welcome == Some(true) {
            log::info!("the driver's list for guests: has every photosite already");
            (self.door, self.searched, self.skip, self.passed) = (Some(true), false, 0, (0, 0));
            return;
        }
        if !w.deep {
            return;
        }
        let r = droid::door::open(camera::lens::GUESTS, camera::lens::INVITED, |old| {
            // The driver starts anew, so nobody may hold on to it.
            self.close(true);
            self.trouble(tr("Opening 50 MP as root…", "Membuka 50 MP lewat root…"));
            camera::lens::invited(old)
        });
        log::info!("the driver's list for guests: changed {r:?}");
        self.door = Some(r.is_ok());
        match r {
            Ok(_) => (self.searched, self.skip, self.passed) = (false, 0, (0, 0)),
            Err(e) => self.trouble(&format!("{}: {e}", tr("50 MP as root", "50 MP lewat root"))),
        }
    }
    /// Gives the driver its own list back.
    fn shut(&mut self) {
        self.close(true);
        let r = droid::door::shut(camera::lens::GUESTS, camera::lens::INVITED);
        log::info!("the driver's list for guests: its own again {r:?}");
        (self.door, self.searched, self.skip, self.passed, self.retry) = (None, false, 0, (0, 0), clock::us() + SEC);
        // What was found with it is gone as well.
        for s in self.cams.iter().filter_map(|k| k.lens.whole).collect::<Vec<_>>() {
            self.learn(s.0, "");
        }
    }
    fn nowhere(&self) -> &'static str {
        if self.door == Some(true) { NOWHERE_INVITED } else { NOWHERE }
    }
    fn open(&mut self, w: &Want, setup: Setup) -> Result<()> {
        self.invite(w);
        let plans = self.plans(w);
        // The quick plans come first; with all of them too slow, they are not tried again.
        if let Some((f, _)) = setup.film
            && self.skip > 0
            && plans.get(self.skip).is_some_and(|p| p.film.is_some_and(|p| p.fps < f.fps))
            && f.fps == 60
        {
            log::warn!("no way to {f:?} worked");
            if self.best(f.w).is_empty() {
                self.learn(f.w, NONE);
            }
            self.slow.push((w.lens, f));
            self.skip = 0;
            return self.open(w, setup);
        }
        // The driver may have decided things when the camera was opened, so each way starts afresh.
        let (door, quick) = plans.get(self.skip).map_or((0, false), |p| (p.way.door, p.fresh()));
        self.close(self.dev.as_ref().is_some_and(|d| (d.lens, d.door) != (w.lens, door) || quick && d.used.get()));
        self.serial += 1;
        self.beats.clear();
        let k = self.cams.clone();
        let k = &k[w.lens];
        let about = About { lens: w.lens, serial: self.serial, turn: k.cam.turn, mirror: k.lens.front, base: k.lens.base };
        let c = Ctx::new(self.serial, self.tx.clone(), self.shared.clone(), self.phone.clone(), about);
        let t0 = clock::us();
        let mut unknown = self.searching();
        let ways = plans.iter().filter(|p| p.whole.is_some()).count();
        if unknown && self.away == 0 && self.skip < ways {
            self.trouble(&format!("{} ({}/{ways})", tr("Looking for a way to 50 MP…", "Mencari jalan ke 50 MP…"), self.skip + 1));
        }
        let mut last = anyhow::anyhow!("no way to set it up");
        for (i, p) in plans.into_iter().enumerate().skip(self.skip) {
            if unknown && p.whole.is_none() {
                unknown = false;
                self.give_up(k.lens.whole);
            }
            if self.dev.as_ref().is_some_and(|d| d.door != p.way.door || p.fresh() && d.used.get()) {
                self.dev = None;
            }
            if self.dev.is_none() {
                match self.device(w.lens, p.way.door, c) {
                    Ok(d) => (self.dev, self.away) = (Some(d), 0),
                    // A driver that crashed needs some seconds before there is a camera again.
                    Err(e) if p.whole.is_some() && self.away < 12 => {
                        log::warn!("door {}, not yet: {e:#}", p.way.door);
                        (self.away, self.skip, self.retry) = (self.away + 1, i, clock::us() + SEC);
                        return Ok(());
                    }
                    Err(e) if p.way.door > 0 => {
                        log::warn!("door {}: {e:#}", p.way.door);
                        last = e;
                        continue;
                    }
                    Err(e) => return Err(e),
                }
            }
            match self.build(w, &p, c) {
                Ok(s) => {
                    log::info!("session {} lens {} plan {i}: {p:?} in {} ms", self.serial, k.lens.id, (clock::us() - t0) / 1000);
                    if let (Some(f), Some((want, _))) = (p.film, setup.film)
                        && f.fps < want.fps
                    {
                        self.event(Event::Trouble(format!("{} {} fps {} {} fps", want.name(), want.fps, tr("is refused by this ROM's camera driver, using", "ditolak driver kamera ROM ini, memakai"), f.fps)));
                    }
                    if w.live && !p.live {
                        self.trouble(tr("Live Photo is not possible together with this setting", "Live Photo tidak bisa bersama setelan ini"));
                    }
                    if w.whole {
                        match &p.whole {
                            Some(x) if self.best(p.size().map_or(0, |s| s.0 as u32)) == format!("{:?}", (p.way, x)) => self.event(Event::Whole(true)),
                            Some(_) => {
                                (self.trial, self.skip, self.stuck) = (Some((clock::us(), false)), i, false);
                                self.pass(i);
                            }
                            None => {
                                self.give_up(k.lens.whole);
                                self.event(Event::Whole(false));
                            }
                        }
                    }
                    self.proving = p.quick().then(clock::us);
                    if self.proving.is_some() {
                        // Those before it were refused outright.
                        self.skip = i;
                    }
                    self.ses = Some(s);
                    self.setup = Some(setup);
                    self.sent = 0;
                    return Ok(());
                }
                Err(e) => {
                    log::warn!("plan {i} {p:?}: {e:#}");
                    let crashed = p.whole.is_some() && !format!("{e}").ends_with("-10009)");
                    last = e;
                    if self.dev.is_none() {
                        break;
                    }
                    if crashed {
                        // Not a no, but a driver that is starting again. The next way, when it is back.
                        self.close(true);
                        // If that was still about the way before, this one has not had its turn yet.
                        (self.skip, self.retry) = (i + !self.stuck as usize, clock::us() + 2 * SEC);
                        self.stuck = false;
                        self.pass(self.skip);
                        return Ok(());
                    }
                }
            }
        }
        Err(last)
    }
    /// No way to every photosite: from here on only the usual ones are in the row.
    fn give_up(&mut self, size: Option<(u32, u32)>) {
        if let Some(s) = size {
            self.learn(s.0, self.nowhere());
        }
        (self.searched, self.skip, self.passed) = (true, 0, (0, 0));
    }
    /// This session is for every photosite.
    fn whole(&self) -> bool {
        self.ses.as_ref().is_some_and(|s| s.plan.whole.is_some())
    }
    /// It is not known yet how, or whether, this lens gives every photosite.
    fn searching(&self) -> bool {
        let size = self.want.as_ref().filter(|w| w.whole && !w.mode.films()).and_then(|w| self.cams.get(w.lens)?.lens.whole);
        size.is_some_and(|s| !self.best(s.0).contains("Whole {") && self.best(s.0) != self.nowhere())
    }
    fn device(&self, lens: usize, door: usize, c: &'static Ctx) -> Result<Device> {
        let id = CString::new(self.cams[lens].door(door).id.as_str())?;
        let mut cb = sys::ACameraDevice_StateCallbacks { context: c as *const Ctx as *mut c_void, onDisconnected: Some(on_gone), onError: Some(on_error) };
        let mut d = null_mut();
        // SAFETY: the callbacks are copied by the camera service.
        let r = unsafe { sys::ACameraManager_openCamera(self.mgr.0.as_ptr(), id.as_ptr(), &mut cb, &mut d) };
        ensure!(r.0 == 0 && !d.is_null(), "{}", match r.0 {
            -10010 | -10011 => tr("another app is using it", "sedang dipakai aplikasi lain").to_owned(),
            -10012 | -10013 => tr("not allowed", "tidak diizinkan").to_owned(),
            e => format!("{e}"),
        });
        Ok(Device { ptr: d, lens, door, used: Default::default() })
    }
    /// The camera that is open, for this lens.
    fn cam(&self, lens: usize) -> &Cam {
        self.cams[lens].door(self.dev.as_ref().map_or(0, |d| d.door))
    }
    fn build(&self, w: &Want, p: &Plan, c: &Ctx) -> Result<Session> {
        let c = c.again();
        let Some(d) = &self.dev else { bail!("closed") };
        let show = p.whole.map_or(Show::Plain, |w| w.show);
        let view = || Reader::new(cams::YUV, p.view, 5, 0, c, on_preview);
        let spare = || Reader::new(cams::PRIVATE, p.view, 4, 0, c, on_spare);
        let jpeg = |s| match p.whole {
            Some(Whole { comes: Comes::Loose | Comes::Beside, .. }) => Reader::new(cams::YUV, s, 2, camera::lens::COMPUTE, c, on_loose),
            Some(Whole { comes: Comes::RawToo, .. }) => Reader::new(cams::YUV, s, 2, camera::lens::COMPUTE, c, on_beside),
            Some(_) => Reader::new(cams::JPEG, s, 2, camera::lens::COMPUTE, c, on_jpeg),
            None => Reader::new(cams::JPEG, s, if p.film.is_some() && !p.live { 2 } else { 10 }, 0, c, on_jpeg),
        };
        // A hundred megabytes each, when it is every photosite.
        let raw = |s| if p.whole.is_some() { Reader::new(cams::RAW16, s, 2, camera::lens::COMPUTE, c, on_raw) } else { Reader::new(cams::RAW16, s, 8, 0, c, on_raw) };
        let (view, spare, jpeg, raw) = match show {
            Show::Plain => (view()?, None, p.jpeg.map(jpeg).transpose()?, p.raw.map(raw).transpose()?),
            Show::Both => {
                // As Xiaomi's app has them: for the screen, the photo, for the processor, raw.
                let (photo, seen) = (p.jpeg.map(|s| move || jpeg(s)), p.raw.map(|s| move || raw(s)));
                let mut all: Vec<&dyn Fn() -> Result<Reader>> = vec![&spare];
                all.extend(photo.as_ref().map(|f| f as &dyn Fn() -> Result<Reader>));
                all.push(&view);
                all.extend(seen.as_ref().map(|f| f as &dyn Fn() -> Result<Reader>));
                let mut v = lined(&all)?.into_iter();
                let mut next = || v.next().context("an output is missing");
                let spare = next()?;
                let photo = photo.is_some().then(&mut next).transpose()?;
                (next()?, Some(spare), photo, seen.is_some().then(next).transpose()?)
            }
        };
        let tape = p.film.map(|f| Tape::new(f, p.live)).transpose()?;
        let mut s = Session { ptr: null_mut(), view, spare, jpeg, raw, tape, plan: p.clone(), ctx: c, fps: p.film.filter(|_| !p.live).map_or(30, |f| f.fps) };
        let mut all = s.views();
        all.extend([s.jpeg.as_ref().map(|r| r.1), s.raw.as_ref().map(|r| r.1), s.tape.as_ref().and_then(|t| t.window.as_ref()).map(|t| t.ptr().as_ptr())].into_iter().flatten());
        // The frame rate is part of the setup: many drivers plan their buffers and clocks by it.
        let first = Request::new(d, if s.tape.is_some() && !p.live { 3 } else { 1 }, &[])?;
        self.dress(&first, w, &s, false);
        if s.fps == 60 {
            // SAFETY: only asks; the entry is not kept.
            let read = |t: u32| unsafe {
                let mut e: sys::ACameraMetadata_const_entry = std::mem::zeroed();
                (sys::ACaptureRequest_getConstEntry(first.0, t, &mut e).0 == 0 && e.count == 1).then(|| *e.data.i32_)
            };
            log::info!("asking camera {} for 60 pictures a second: switch {:?}, usage {:x?}, as {:?}", self.cam(w.lens).id, read(cams::tag::MTK_SIXTY), read(cams::tag::XIAOMI_USAGE), p.way.name.unwrap_or("itself"));
        }
        // SAFETY: container and outputs are freed again on every way out; the callbacks are copied.
        unsafe {
            let (mut box_, mut outs) = (null_mut(), vec![]);
            sys::ACaptureSessionOutputContainer_create(&mut box_);
            for a in &all {
                let mut o = null_mut();
                sys::ACaptureSessionOutput_create(*a, &mut o);
                sys::ACaptureSessionOutputContainer_add(box_, o);
                outs.push(o);
            }
            d.used.set(true);
            let ok = sys::ACameraDevice_isSessionConfigurationSupported(d.ptr, box_).0;
            let cb = sys::ACameraCaptureSession_stateCallbacks { context: c as *const Ctx as *mut c_void, onClosed: Some(on_state), onReady: Some(on_state), onActive: Some(on_state) };
            // -10009 is a clear no; others only mean that the driver cannot tell beforehand.
            // A size that is not in the lists always gets one, so there only trying helps.
            let r = if ok == -10009 && p.whole.is_none() {
                ok
            } else {
                let (r, told) = session::of_kind(p.whole.map_or(0, |w| w.kind), || sys::ACameraDevice_createCaptureSessionWithSessionParameters(d.ptr, box_, first.0, &cb, &mut s.ptr).0);
                if !told {
                    log::warn!("the camera service did not hear about the kind of session ({r})");
                }
                r
            };
            sys::ACaptureSessionOutputContainer_free(box_);
            for o in outs {
                sys::ACaptureSessionOutput_free(o);
            }
            ensure!(r == 0 && !s.ptr.is_null(), "refused ({ok}, {r})");
        }
        *c.live.lock().unwrap() = s.tape.as_ref().filter(|_| p.live).map(|t| t.feeder());
        Ok(s)
    }

    // ------------------------------------------------------------------ settings
    /// Degrees a picture has to be turned clockwise to be upright, with the phone held as it is.
    fn upright(&self, w: &Want) -> i32 {
        let c = self.cam(w.lens);
        (c.turn + if c.facing == 0 { -w.turn } else { w.turn }).rem_euclid(360)
    }
    fn dress(&self, r: &Request, w: &Want, s: &Session, still: bool) {
        let k = &self.cams[w.lens];
        let c = self.cam(w.lens);
        let film = s.tape.is_some() && !s.plan.live;
        r.u8(T::ACAMERA_CONTROL_MODE, 1);
        if c.zoom.1 > c.zoom.0 {
            r.f32(T::ACAMERA_CONTROL_ZOOM_RATIO, (w.zoom / k.lens.base).clamp(c.zoom.0, c.zoom.1));
        }
        // As even as the film needs it; for photos the exposure may take its time.
        let range = if film {
            c.fps.iter().filter(|f| f.1 == s.fps as i32).max_by_key(|f| f.0).copied().unwrap_or((s.fps as i32, s.fps as i32))
        } else {
            c.fps.iter().filter(|f| f.1 >= 24 && f.1 <= 30).min_by_key(|f| (30 - f.1, f.0)).or(c.fps.first()).copied().unwrap_or((15, 30))
        };
        r.i32s(T::ACAMERA_CONTROL_AE_TARGET_FPS_RANGE, &[range.0, range.1]);
        if c.ev.2 > 0.0 {
            r.i32s(T::ACAMERA_CONTROL_AE_EXPOSURE_COMPENSATION, &[((w.ev / c.ev.2).round() as i32).clamp(c.ev.0, c.ev.1)]);
        }
        let flash = c.flash && !film;
        r.u8(T::ACAMERA_CONTROL_AE_MODE, match w.flash {
            Flash::Auto if flash => 2,
            Flash::On if flash => 3,
            _ => 1,
        });
        r.u8(T::ACAMERA_FLASH_MODE, if w.torch && c.flash && film { 2 } else { 0 });
        if let Some((iso, time)) = w.hand.filter(|_| k.lens.sensor.is_some()) {
            // The view goes on at a pace one can follow, with the same light as far as that is possible.
            let most = if film { 1.0 / s.fps.max(1) as f32 } else if still { 60.0 } else { 1.0 / 15.0 };
            let t = time.min(most).max(c.shutter.0 as f32 * 1e-9);
            r.u8(T::ACAMERA_CONTROL_AE_MODE, 0);
            r.i32s(T::ACAMERA_SENSOR_SENSITIVITY, &[((iso * time / t) as i32).clamp(c.iso.0, c.iso.1)]);
            r.i64(T::ACAMERA_SENSOR_EXPOSURE_TIME, ((t * 1e9) as i64).clamp(c.shutter.0, c.shutter.1));
            r.i64(T::ACAMERA_SENSOR_FRAME_DURATION, (t.max(1.0 / range.1.max(1) as f32) * 1e9) as i64);
        }
        // Drivers that offer the switch want it both ways, or keep the last state.
        if film && c.sixty.is_some() {
            r.i32s(T(cams::tag::MTK_SIXTY), &[(s.fps == 60 && range.1 == 60) as i32]);
        }
        if let Some(u) = s.plan.way.usage {
            let r = r.i32s(T(cams::tag::XIAOMI_USAGE), &[u]);
            if r != 0 {
                log::warn!("usage {u:x} refused ({r})");
            }
        }
        if let Some(n) = s.plan.way.name {
            // SAFETY: the bytes are copied.
            let r = unsafe { sys::ACaptureRequest_setEntry_u8(r.0, cams::tag::XIAOMI_NAME, n.len() as u32, n.as_ptr()) }.0;
            if r != 0 {
                log::warn!("name {n:?} refused ({r})");
            }
        }
        if let Some(x) = s.plan.whole {
            for t in cams::tag::XIAOMI_ORDER {
                r.u8(T(t), 1);
            }
            if x.guest {
                r.u8(T(cams::tag::XIAOMI_GUEST), 1);
                r.u8(T(cams::tag::XIAOMI_LOOSE), x.comes.loose() as u8);
            }
            if still && x.comes.raw() {
                // The chip's own word for it.
                r.i32s(T(cams::tag::MTK_ORDER), &[1]);
            }
        }
        // Where to look.
        let tapped = w.point.is_some() && k.lens.focus;
        let af = if tapped { 1 } else if film && c.af.contains(&3) { 3 } else if c.af.contains(&4) { 4 } else { c.af.first().copied().unwrap_or(0) };
        r.u8(T::ACAMERA_CONTROL_AF_MODE, af as u8);
        r.u8(T::ACAMERA_CONTROL_AF_TRIGGER, 0);
        if let Some(f) = w.focus.filter(|_| c.closest > 0.0) {
            r.u8(T::ACAMERA_CONTROL_AF_MODE, 0);
            r.f32(T::ACAMERA_LENS_FOCUS_DISTANCE, f.clamp(0.0, 1.0) * c.closest);
        }
        if let Some((u, v, _)) = w.point {
            let a = self.area(w, s, u, v);
            if c.regions.1 > 0 {
                r.i32s(T::ACAMERA_CONTROL_AF_REGIONS, &a);
            }
            if c.regions.0 > 0 {
                r.i32s(T::ACAMERA_CONTROL_AE_REGIONS, &a);
            }
        }
        r.u8(T::ACAMERA_CONTROL_AE_LOCK, (w.lock && self.aimed > 0 && clock::us() - self.aim_at > SEC) as u8);
        if c.ois {
            r.u8(T::ACAMERA_LENS_OPTICAL_STABILIZATION_MODE, 1);
        }
        // Mode 2 steadies what is seen as well, so that the film looks like the screen.
        let steady = [2, 1].into_iter().find(|m| c.vstab.contains(m)).filter(|_| film && w.steady && s.plan.way.steady).unwrap_or(0);
        r.u8(T::ACAMERA_CONTROL_VIDEO_STABILIZATION_MODE, steady as u8);
        if still {
            r.i32s(T::ACAMERA_JPEG_ORIENTATION, &[self.upright(w)]);
            // Files of every photosite would else outgrow the buffer, which is made for the usual size.
            r.u8(T::ACAMERA_JPEG_QUALITY, if s.plan.whole.is_some() { 90 } else { 97 });
            if s.raw.is_some() {
                r.u8(T::ACAMERA_STATISTICS_LENS_SHADING_MAP_MODE, 1);
            }
        }
    }
    /// A spot of the upright picture as an area of the sensor.
    fn area(&self, w: &Want, s: &Session, u: f32, v: f32) -> [i32; 5] {
        let c = self.cam(w.lens);
        let (x, y) = camera::rig::on_sensor(u, v, c.turn, c.facing == 0);
        let (aw, ah) = (c.array.0 as f32, c.array.1 as f32);
        // The preview is cut out of the middle of the sensor.
        let (p, a) = (ratio(s.plan.view), aw / ah.max(1.0));
        let (vw, vh) = if p > a { (aw, aw / p) } else { (ah * p, ah) };
        let (cx, cy, half) = ((aw - vw) / 2.0 + x * vw, (ah - vh) / 2.0 + y * vh, aw * 0.05);
        [(cx - half).max(0.0) as i32, (cy - half).max(0.0) as i32, (cx + half).min(aw - 1.0) as i32, (cy + half).min(ah - 1.0) as i32, 1000]
    }
    /// What the repeating request depends on.
    fn state(&self, w: &Want) -> String {
        let lock = w.lock && clock::us() - self.aim_at > SEC;
        let film = self.recording.as_ref().is_some_and(|r| r.1 != Pace::Lapse);
        format!("{:.4} {:.2} {:?} {} {:?} {lock} {film} {} {:?} {:?}", w.zoom, w.ev, w.flash, w.torch, w.point, w.steady, w.hand, w.focus)
    }
    fn callbacks(c: &'static Ctx, shot: bool) -> sys::ACameraCaptureSession_captureCallbacks {
        sys::ACameraCaptureSession_captureCallbacks {
            context: c as *const Ctx as *mut c_void,
            onCaptureStarted: Some(if shot { on_shot } else { on_started }),
            onCaptureProgressed: None,
            onCaptureCompleted: Some(if shot { on_took } else { on_seen }),
            onCaptureFailed: if shot { Some(on_lost) } else { None },
            onCaptureSequenceCompleted: None,
            onCaptureSequenceAborted: None,
            onCaptureBufferLost: None,
        }
    }
    /// The preview, and into the film while one is made.
    fn stream(&self, w: &Want) -> Result<Request> {
        let (Some(d), Some(s)) = (&self.dev, &self.ses) else { bail!("closed") };
        let mut to = s.views();
        let on = self.recording.as_ref().is_some_and(|r| r.1 != Pace::Lapse);
        if let Some(t) = s.tape.as_ref().filter(|_| on).and_then(|t| t.window.as_ref()) {
            to.push(t.ptr().as_ptr());
        }
        let r = Request::new(d, if s.tape.is_some() && !s.plan.live { 3 } else { 1 }, &to)?;
        self.dress(&r, w, s, false);
        Ok(r)
    }
    fn repeat(&mut self, w: &Want) -> Result<()> {
        let state = self.state(w);
        if state == self.running {
            return Ok(());
        }
        let r = self.stream(w)?;
        let Some(s) = &self.ses else { return Ok(()) };
        let mut cb = Self::callbacks(s.ctx, false);
        let mut p = r.0;
        // SAFETY: request and callbacks are copied.
        let e = unsafe { sys::ACameraCaptureSession_setRepeatingRequest(s.ptr, &mut cb, 1, &mut p, null_mut()) };
        ensure!(e.0 == 0, "refused ({})", e.0);
        self.running = state;
        self.sent = clock::us();
        Ok(())
    }
    /// Sends the lens to a new spot.
    fn aim(&mut self, w: &Want, now: i64) {
        let n = w.point.map_or(0, |p| p.2);
        if n == self.aimed {
            return;
        }
        (self.aimed, self.aim_at) = (n, now);
        let k = &self.cams[w.lens];
        let trigger = if n == 0 { 2 } else { 1 };
        if !k.lens.focus {
            return;
        }
        let Ok(r) = self.stream(w) else { return };
        r.u8(T::ACAMERA_CONTROL_AF_TRIGGER, trigger);
        r.u8(T::ACAMERA_CONTROL_AE_LOCK, 0);
        self.once(&r, false);
        self.sent = 0;
    }
    fn once(&self, r: &Request, shot: bool) -> i32 {
        let Some(s) = &self.ses else { return -1 };
        let mut cb = Self::callbacks(s.ctx, shot);
        let mut p = r.0;
        // SAFETY: request and callbacks are copied.
        unsafe { sys::ACameraCaptureSession_capture(s.ptr, &mut cb, 1, &mut p, null_mut()) }.0
    }

    // ------------------------------------------------------------------ pictures
    fn shoot(&mut self, n: u32, series: Option<Series>) -> Result<()> {
        let Some(w) = self.want.clone() else { return Ok(()) };
        if self.trial.is_some() || w.whole && self.setup.as_ref() != Some(&Setup::of(&w)) {
            // As soon as it is known how.
            self.held = Some(n);
            return Ok(());
        }
        ensure!(self.ses.as_ref().is_some_and(|s| s.jpeg.is_some() || s.plan.sees()), "{}", tr("No photo while filming at this size", "Tidak bisa memotret saat merekam ukuran ini"));
        let c = &self.cams[w.lens].cam;
        let light = c.flash && !w.mode.films() && (w.flash == Flash::On || w.flash == Flash::Auto && self.seen.ae == 4);
        if light {
            self.before = Some(Before { n, since: clock::us(), started: false });
            return Ok(());
        }
        match series {
            Some(s) if self.ses.as_ref().is_some_and(|s| s.raw.is_some() && s.plan.whole.is_none()) => self.series(&w, s).or_else(|e| {
                log::warn!("series: {e:#}");
                self.fire(&w, n, false)
            }),
            _ => self.fire(&w, n, false),
        }
    }
    /// One exposure after another with the same settings, untouched by the camera's own picture
    /// making; and at the end a picture of its own, for its data and in case the rest fails.
    fn series(&mut self, w: &Want, x: Series) -> Result<()> {
        let (Some(d), Some(s)) = (&self.dev, &self.ses) else { bail!("closed") };
        let (Some(raw), Some(jpeg)) = (&s.raw, &s.jpeg) else { bail!("no raw") };
        let c = self.cam(w.lens);
        let shortest = c.shortest.iter().filter(|t| t.0 == cams::RAW16).map(|t| t.3).max().unwrap_or(50_000_000);
        let time = ((x.seconds as f64 * 1e9) as i64).clamp(c.shutter.0, c.shutter.1);
        let mut all = vec![];
        for _ in 0..x.frames.max(1) {
            // The screen keeps its last picture: these would only make it flicker.
            let r = Request::new(d, 1, &[raw.1])?;
            self.dress(&r, w, s, true);
            r.u8(T::ACAMERA_CONTROL_AE_MODE, 0);
            r.u8(T::ACAMERA_FLASH_MODE, 0);
            r.i32s(T::ACAMERA_SENSOR_SENSITIVITY, &[(x.iso as i32).clamp(c.iso.0, c.iso.1)]);
            r.i64(T::ACAMERA_SENSOR_EXPOSURE_TIME, time);
            r.i64(T::ACAMERA_SENSOR_FRAME_DURATION, time.max(shortest));
            all.push(r);
        }
        let last = Request::new(d, 2, &[s.view.1, jpeg.1])?;
        // It is only there for the notes in the file: quick, however long the others take.
        self.dress(&last, &Want { hand: w.hand.map(|(i, t)| (i, t.min(1.0 / 15.0))), ..w.clone() }, s, true);
        all.push(last);
        let mut cb = Self::callbacks(s.ctx, true);
        let mut ps: Vec<_> = all.iter().map(|r| r.0).collect();
        // SAFETY: requests and callbacks are copied.
        let e = unsafe { sys::ACameraCaptureSession_capture(s.ptr, &mut cb, ps.len() as c_int, ps.as_mut_ptr(), null_mut()) };
        ensure!(e.0 == 0, "refused ({})", e.0);
        log::info!("series {x:?} at zoom {:.2}", w.zoom);
        let shot = Shot { taken: clock::wall(), ..Default::default() };
        let zoom = w.zoom / self.cams[w.lens].lens.base;
        self.pending.push_back(Pending { n: all.len(), each: 1, shot, raws: all.len() - 1, px: vec![], series: Some(x), zoom, seen: None, live: s.plan.live && w.live && x.long() < 1.0, at: None, news: clock::us(), wait: WAIT + (x.seconds * 3e6) as i64, turn: self.upright(w), mirror: w.mirror, lost: 0, began: 0, test: false });
        Ok(())
    }
    /// Ends a series early.
    fn stop(&mut self) {
        let Some(s) = &self.ses else { return };
        let now = clock::us();
        let mut any = false;
        for p in &mut self.pending {
            if p.series.is_some() && !p.whole() {
                // Those that will not come any more may not say so.
                (p.news, p.wait) = (now, 1_500_000);
                any = true;
            }
        }
        if any {
            // SAFETY: the session is open.
            let e = unsafe { sys::ACameraCaptureSession_abortCaptures(s.ptr) };
            log::info!("series ended early ({})", e.0);
            // That took the preview along.
            self.running.clear();
        }
    }
    /// Lights up first, waits until the brightness is known, then takes the picture.
    fn flash(&mut self, w: &Want, now: i64) -> Result<()> {
        let Some(b) = &mut self.before else { return Ok(()) };
        if !b.started {
            (b.started, b.since) = (true, now);
            let r = self.stream(w)?;
            r.u8(T::ACAMERA_CONTROL_AE_PRECAPTURE_TRIGGER, 1);
            self.once(&r, false);
            return Ok(());
        }
        let ready = matches!(self.seen.ae, 2..=4) && now - b.since > 350_000;
        if ready || now - b.since > 2 * SEC {
            let n = b.n;
            self.before = None;
            self.fire(w, n, false)?;
        }
        Ok(())
    }
    fn fire(&mut self, w: &Want, n: u32, test: bool) -> Result<()> {
        let (Some(d), Some(s)) = (&self.dev, &self.ses) else { bail!("closed") };
        let film = s.tape.is_some() && !s.plan.live;
        let mut all = vec![];
        // Only for those who asked for the file.
        let sees = s.plan.sees();
        let raw = s.raw.is_some() && (n == 1 && w.keep && s.plan.whole.is_none() || sees);
        for _ in 0..n {
            // Next to a photo of every photosite Xiaomi's app only asks for the picture for the screen.
            let mut to = s.spare.as_ref().filter(|_| s.jpeg.is_some() || sees).map_or_else(|| s.views(), |r| vec![r.1]);
            to.extend([s.jpeg.as_ref().map(|r| r.1), s.raw.as_ref().filter(|_| raw).map(|r| r.1)].into_iter().flatten());
            // The film goes on while a picture is taken.
            if let Some(t) = s.tape.as_ref().and_then(|t| t.window.as_ref())
                && self.recording.as_ref().is_some_and(|r| r.1 != Pace::Lapse)
            {
                to.push(t.ptr().as_ptr());
            }
            let r = Request::new(d, if film { 4 } else { 2 }, &to)?;
            self.dress(&r, w, s, true);
            if test && w.hand.is_none() {
                r.u8(T::ACAMERA_CONTROL_AE_MODE, 1);
            }
            all.push(r);
        }
        let mut cb = Self::callbacks(s.ctx, true);
        let mut ps: Vec<_> = all.iter().map(|r| r.0).collect();
        // SAFETY: requests and callbacks are copied.
        let e = unsafe { sys::ACameraCaptureSession_capture(s.ptr, &mut cb, ps.len() as c_int, ps.as_mut_ptr(), null_mut()) };
        ensure!(e.0 == 0, "{} ({})", tr("The camera refused the picture", "Kamera menolak pengambilan"), e.0);
        let shot = Shot { taken: clock::wall(), ..Default::default() };
        self.pending.push_back(Pending { n: n as usize, each: if sees { 1 } else { 1 + raw as usize }, shot, raws: if sees { n as usize } else { raw as usize }, px: vec![], series: None, zoom: 1.0, seen: None, live: s.plan.live && w.live, at: None, news: clock::us(), wait: WAIT, turn: self.upright(w), mirror: w.mirror, lost: 0, began: 0, test });
        Ok(())
    }
    /// Passes on what is complete.
    fn collect(&mut self, now: i64) {
        const AFTER: i64 = 1_400_000;
        while let Some(p) = self.pending.front() {
            let all = p.whole() && (p.px.is_empty() || p.seen.is_some());
            // The encoder needs a moment for the last pictures.
            let filmed = !p.live || p.at.is_some_and(|a| now > a + AFTER + 200_000);
            let late = now - p.news > p.wait;
            if !late && !(all && filmed) {
                return;
            }
            let Some(mut p) = self.pending.pop_front() else { return };
            if p.test {
                let got = p.px.first().map(|r| (r.0 as u32, r.1 as u32)).or_else(|| p.shot.jpegs.first().and_then(|j| camera::still::size(j)).filter(|s| !self.whole() || whole_file(&p.shot.jpegs[0], *s)));
                self.judge(got);
                return;
            }
            let sees = self.ses.as_ref().is_some_and(|s| s.plan.sees());
            if p.shot.jpegs.is_empty() && p.px.is_empty() && self.whole() {
                // What worked once does not any more: all ways are tried anew.
                let wide = self.ses.as_ref().and_then(|s| s.plan.size()).map_or(0, |s| s.0);
                self.learn(wide as u32, "");
                self.setup = None;
            }
            if sees && p.seen.is_none() {
                // What the preview was taken with is near enough.
                p.seen = Some(Box::new(self.seen.clone()));
            }
            if p.shot.jpegs.is_empty() && (p.series.is_none() && !sees || p.px.is_empty() || p.seen.is_none()) {
                self.trouble(tr("The camera gave no picture", "Kamera tidak memberi gambar"));
                continue;
            }
            if let (Some((w, h)), Some(m)) = (p.px.first().map(|s| (s.0, s.1)), p.seen.take()) {
                let mut about = self.raw(w, h, &m, p.turn, p.shot.taken);
                let full = camera::series::filled(&p.px[0].2, w, h);
                if full < h {
                    log::warn!("only {full} of {h} rows came from the sensor");
                    p.px.iter_mut().for_each(|s| s.2 = camera::series::middle(&s.2, w, h, full).0);
                    (about.w, about.h) = camera::series::middle(&[], w, h, full).1;
                    // It is meant for the whole sensor.
                    about.shade = None;
                }
                if sees {
                    p.shot.raws = Some(Raws { about, shots: p.px.drain(..).take(1).map(|p| p.2).collect(), noise: m.noise, zoom: 1.0, kind: Kind::Day, mirror: p.mirror });
                } else if let Some(x) = p.series {
                    log::info!("series: {} raw of {}, {} lost, noise {:?}, neutral {:?}, shading {:?}", p.px.len(), p.raws, p.lost, m.noise, m.neutral, about.shade.as_ref().map(|s| (s.0, s.1, s.2.len())));
                    p.shot.raws = Some(Raws { about, shots: p.px.drain(..).map(|p| p.2).collect(), noise: m.noise, zoom: p.zoom, kind: x.kind, mirror: p.mirror });
                } else {
                    about.px = p.px.swap_remove(0).2;
                    p.shot.raw = Some(dng::write(&about));
                }
            }
            if let (true, Some(at), Some(t)) = (p.live, p.at, self.ses.as_ref().and_then(|s| s.tape.as_ref())) {
                match t.cut(at, 1_500_000, AFTER, p.turn, &self.phone.file("live.mp4")) {
                    Ok(f) => p.shot.film = Some(f),
                    Err(e) => log::warn!("live: {e:#}"),
                }
            }
            if p.mirror {
                for j in &mut p.shot.jpegs {
                    if let Some(m) = camera::still::flipped(j) {
                        *j = m;
                    }
                }
            }
            self.event(Event::Shot(p.shot));
        }
    }
    /// All about a raw picture but its values.
    fn raw(&self, w: usize, h: usize, m: &Seen, turn: i32, taken: i64) -> Raw {
        let lens = self.setup.as_ref().map_or(0, |s| s.lens);
        let k = &self.cams[lens];
        let empty = || Raw { w, h, ..Default::default() };
        let mut r = empty();
        if let Ok(t) = self.mgr.traits(if self.whole() { &self.cam(lens).id } else { &k.lens.id }) {
            let f = |x: sys::acamera_metadata_tag| t.f32s(x.0);
            let i = |x: sys::acamera_metadata_tag| t.i32s(x.0);
            r.order = i(T::ACAMERA_SENSOR_INFO_COLOR_FILTER_ARRANGEMENT).first().copied().unwrap_or(0) as u8;
            let black: Vec<f32> = if m.black.len() == 4 { m.black.clone() } else { i(T::ACAMERA_SENSOR_BLACK_LEVEL_PATTERN).iter().map(|v| *v as f32).collect() };
            if black.len() == 4 {
                r.black.copy_from_slice(&black);
            }
            r.white = if m.white > 0 { m.white } else { i(T::ACAMERA_SENSOR_INFO_WHITE_LEVEL).first().copied().unwrap_or(1023) } as u32;
            r.color = [f(T::ACAMERA_SENSOR_COLOR_TRANSFORM1), f(T::ACAMERA_SENSOR_COLOR_TRANSFORM2)];
            r.calibration = [f(T::ACAMERA_SENSOR_CALIBRATION_TRANSFORM1), f(T::ACAMERA_SENSOR_CALIBRATION_TRANSFORM2)];
            r.forward = [f(T::ACAMERA_SENSOR_FORWARD_MATRIX1), f(T::ACAMERA_SENSOR_FORWARD_MATRIX2)];
            r.light = [T::ACAMERA_SENSOR_REFERENCE_ILLUMINANT1, T::ACAMERA_SENSOR_REFERENCE_ILLUMINANT2].map(|x| i(x).first().copied().unwrap_or(21) as u16);
            let size = i(T::ACAMERA_LENS_INFO_SHADING_MAP_SIZE);
            if size.len() == 2 {
                r.shade = Some((size[0] as usize, size[1] as usize, m.shade.clone()));
            }
        }
        if m.neutral.len() == 3 {
            let most = m.neutral.iter().copied().fold(1e-3, f32::max);
            r.neutral = std::array::from_fn(|i| m.neutral[i] / most);
        } else {
            r.neutral = [0.5, 1.0, 0.6];
        }
        r.turn = match turn { 90 => 6, 180 => 3, 270 => 8, _ => 1 };
        (r.iso, r.seconds, r.aperture, r.focal) = (m.iso as u16, m.seconds, m.aperture, m.focal);
        (r.make, r.model) = self.phone.model.clone();
        r.taken = clock::text(taken + self.phone.offset * 1000);
        r
    }

    // ------------------------------------------------------------------ films
    fn record(&mut self) -> Result<()> {
        if self.recording.is_some() {
            return Ok(());
        }
        let Some(w) = self.want.clone() else { return Ok(()) };
        // Pressed at once after a change of mode: the camera first has to get there.
        if self.setup.as_ref() != Some(&Setup::of(&w)) {
            self.tick();
        }
        // Still finding out whether this session is quick enough: a film begun now might get half
        // the pictures, all the way through. It takes less than a second, and never more than three.
        let now = clock::us();
        if self.proving.is_some() && now - *self.armed.get_or_insert(now) < 3 * SEC {
            return Ok(());
        }
        self.armed = None;
        let turn = self.upright(&w);
        let film = self.ses.as_ref().filter(|s| !s.plan.live).and_then(|s| s.tape.as_ref()).map(|t| (t.spec, t.mime));
        let Some((spec, mime)) = film else { bail!("{}", tr("The camera is not ready yet", "Kamera belum siap")) };
        let pace = match w.mode {
            Mode::TimeLapse => Pace::Lapse,
            Mode::SloMo => Pace::Slow(spec.fps as f32 / 30.0),
            _ if w.glide && spec.fps >= 48 => Pace::Slow(2.0),
            _ => Pace::Real,
        };
        let (uri, file) = self.phone.film()?;
        log::info!("film {spec:?} {mime} {pace:?} turn {turn} -> {uri}");
        let Some(t) = self.ses.as_mut().and_then(|s| s.tape.as_mut()) else { bail!("closed") };
        t.record(file, turn, pace, true);
        self.recording = Some((uri, pace));
        (self.next_lapse, self.lapses) = (0, 0);
        self.repeat(&w)?;
        self.event(Event::Recording);
        Ok(())
    }
    fn finish(&mut self) {
        self.armed = None;
        let Some((uri, _)) = self.recording.take() else {
            // Let go before it began.
            return;
        };
        if let Some(w) = self.want.clone() {
            // The film's end is now; the camera goes on without it.
            let _ = self.repeat(&w);
        }
        let (tx, phone) = (self.tx.clone(), self.phone.clone());
        if let Some(t) = self.ses.as_mut().and_then(|s| s.tape.as_mut()) {
            t.end(move |r| {
                let r = r.and_then(|()| phone.publish(&uri)).map_err(|e| format!("{e:#}"));
                let _ = tx.send(Msg::Filmed(r, uri));
            });
        }
    }
    fn lapse(&mut self, w: &Want, now: i64) {
        if !matches!(self.recording, Some((_, Pace::Lapse))) || now < self.next_lapse {
            return;
        }
        // Two pictures a second; for long takes ever fewer, so that the film stays short.
        let every = SEC / 2 << (self.lapses / 1200).min(5);
        self.next_lapse = now + every;
        self.lapses += 1;
        let (Some(d), Some(s)) = (&self.dev, &self.ses) else { return };
        let Some(film) = s.tape.as_ref().and_then(|t| t.window.as_ref()) else { return };
        if let Ok(r) = Request::new(d, 3, &[s.view.1, film.ptr().as_ptr()]) {
            self.dress(&r, w, s, false);
            self.once(&r, false);
        }
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.close(true);
    }
}
// SAFETY: moved to its thread once, before anything is open.
unsafe impl Send for Engine {}
