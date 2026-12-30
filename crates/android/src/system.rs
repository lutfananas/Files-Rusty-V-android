//! `Platform` on Android: MediaStore, permissions, sharing, the keyboard and the device lock.
use crate::jvm::{Env, Jvm, Obj, call, new, obj, service, sobj, str, strings, text};
use crate::film;
use crate::video::Clip;
use android_activity::{AndroidApp, AndroidAppWaker, WindowManagerFlags};
use anyhow::{Context, Result, anyhow, ensure};
use jni::objects::{GlobalRef, JObject, JValue};
use lumina::gfx::Image;
use lumina::hdr::{Gain, Scale};
use lumina::platform::{Access, Frames, Haptic, Media, Movie, MovieSpec, Platform, Song, Sound, Track, Tune, Video};
use lumina::ui::Insets;
use lumina::util::tr;
use std::ffi::c_void;
use std::fs::File;
use std::io::Read;
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::Duration;

const PACKAGE: &str = "app.lumina.photos";
const IMAGES: &str = "content://media/external/images/media";
const VIDEOS: &str = "content://media/external/video/media";
const PERMS: [&str; 4] = ["android.permission.READ_MEDIA_IMAGES", "android.permission.READ_MEDIA_VIDEO", "android.permission.READ_MEDIA_VISUAL_USER_SELECTED", "android.permission.ACCESS_MEDIA_LOCATION"];
const GRANT_READ: i32 = 1;

/// Whether the app is in front, behind, or closed.
#[derive(Clone, Copy, PartialEq)]
pub enum Life {
    Front,
    Behind,
    Over,
}

pub struct System {
    pub app: AndroidApp,
    pub jvm: Arc<Jvm>,
    pub waker: AndroidAppWaker,
    pub sdk: i32,
    /// The library changed behind the app's back.
    pub reload: AtomicBool,
    field: Arc<Mutex<Option<GlobalRef>>>, // created, used and dropped on the main thread only
    typed: Arc<Mutex<Option<(String, bool)>>>,
    pub typing: AtomicBool,
    reading: Arc<AtomicBool>,
    pub insets: Arc<Mutex<[i32; 3]>>,
    insets_busy: Arc<AtomicBool>,
    bars: AtomicU8,
    awake: AtomicBool,
    life: Arc<(Mutex<Life>, Condvar)>,
}

fn uri<'a>(env: &mut Env<'a>, m: &Media) -> Result<Obj<'a>> {
    let s = str(env, &format!("{}/{}", if m.video { VIDEOS } else { IMAGES }, m.id))?;
    sobj(env, "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])
}
pub fn parse<'a>(env: &mut Env<'a>, s: &str) -> Result<Obj<'a>> {
    let s = crate::jvm::str(env, s)?;
    sobj(env, "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])
}
pub fn resolver<'a>(env: &mut Env<'a>, act: &Obj) -> Result<Obj<'a>> {
    obj(env, act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])
}
fn granted(env: &mut Env, act: &Obj, perm: &str) -> Result<bool> {
    let p = str(env, perm)?;
    Ok(call(env, act, "checkSelfPermission", "(Ljava/lang/String;)I", &[(&p).into()])?.i()? == 0)
}
pub fn clear(env: &mut Env) {
    let _ = env.exception_clear();
}
pub fn open_fd(env: &mut Env, act: &Obj, u: &Obj, mode: &str) -> Result<File> {
    let r = resolver(env, act)?;
    let mode = str(env, mode)?;
    let p = obj(env, &r, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[u.into(), (&mode).into()])?;
    ensure!(!p.is_null(), "no descriptor");
    let fd = call(env, &p, "detachFd", "()I", &[])?.i()?;
    // SAFETY: detachFd hands the descriptor over to us.
    Ok(unsafe { File::from_raw_fd(fd) })
}
fn put(env: &mut Env, v: &Obj, key: &str, val: &str) -> Result<()> {
    let (k, s) = (str(env, key)?, str(env, val)?);
    call(env, v, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&k).into(), (&s).into()])?;
    Ok(())
}
fn intent<'a>(env: &mut Env<'a>, action: &str) -> Result<Obj<'a>> {
    let a = str(env, action)?;
    new(env, "android/content/Intent", "(Ljava/lang/String;)V", &[(&a).into()])
}
fn start(env: &mut Env, act: &Obj, i: &Obj, title: Option<&str>) -> Result<()> {
    call(env, i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(GRANT_READ)])?;
    let sig = "(Landroid/content/Intent;)V";
    match title {
        Some(t) => {
            let t = str(env, t)?;
            let c = sobj(env, "android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[i.into(), (&t).into()])?;
            call(env, act, "startActivity", sig, &[(&c).into()])?;
        }
        None => {
            call(env, act, "startActivity", sig, &[i.into()])?;
        }
    }
    Ok(())
}
fn common_type(items: &[Media]) -> &'static str {
    match (items.iter().any(|m| m.video), items.iter().any(|m| !m.video)) {
        (true, false) => "video/*",
        (false, _) => "image/*",
        _ => "*/*",
    }
}

// ------------------------------------------------------------------ native decoding
#[repr(C)]
struct AImageDecoder {
    _p: [u8; 0],
}
#[link(name = "jnigraphics")]
unsafe extern "C" {
    fn AImageDecoder_createFromFd(fd: i32, out: *mut *mut AImageDecoder) -> i32;
    fn AImageDecoder_delete(d: *mut AImageDecoder);
    fn AImageDecoder_getHeaderInfo(d: *const AImageDecoder) -> *const c_void;
    fn AImageDecoderHeaderInfo_getWidth(i: *const c_void) -> i32;
    fn AImageDecoderHeaderInfo_getHeight(i: *const c_void) -> i32;
    fn AImageDecoder_setAndroidBitmapFormat(d: *mut AImageDecoder, f: i32) -> i32;
    fn AImageDecoder_setDataSpace(d: *mut AImageDecoder, s: i32) -> i32;
    fn AImageDecoder_setTargetSize(d: *mut AImageDecoder, w: i32, h: i32) -> i32;
    fn AImageDecoder_getMinimumStride(d: *mut AImageDecoder) -> usize;
    fn AImageDecoder_decodeImage(d: *mut AImageDecoder, px: *mut c_void, stride: usize, size: usize) -> i32;
    fn AndroidBitmap_getInfo(env: *mut c_void, bmp: *mut c_void, info: *mut BitmapInfo) -> i32;
    fn AndroidBitmap_lockPixels(env: *mut c_void, bmp: *mut c_void, px: *mut *mut c_void) -> i32;
    fn AndroidBitmap_unlockPixels(env: *mut c_void, bmp: *mut c_void) -> i32;
}
#[repr(C)]
#[derive(Default)]
struct BitmapInfo {
    w: u32,
    h: u32,
    stride: u32,
    format: i32,
    flags: u32,
}
const RGBA_8888: i32 = 1;
const ALPHA_8: i32 = 8;
const SRGB: i32 = 142_671_872;

/// Decodes upright into sRGB, shrinking while decoding, which is far faster than after.
fn decode_fd(f: &File, max: u32) -> Option<Image> {
    // SAFETY: the decoder lives only inside this function, and the buffer is as large as it says.
    unsafe {
        let mut d = std::ptr::null_mut();
        if AImageDecoder_createFromFd(f.as_raw_fd(), &mut d) != 0 {
            return None;
        }
        let i = AImageDecoder_getHeaderInfo(d);
        let (w, h) = (AImageDecoderHeaderInfo_getWidth(i), AImageDecoderHeaderInfo_getHeight(i));
        let k = (max as f32 / w.max(h).max(1) as f32).min(1.0);
        let (tw, th) = (((w as f32 * k).round() as i32).max(1), ((h as f32 * k).round() as i32).max(1));
        let mut ok = w > 0 && h > 0 && AImageDecoder_setAndroidBitmapFormat(d, RGBA_8888) == 0;
        AImageDecoder_setDataSpace(d, SRGB);
        if ok && (tw, th) != (w, h) {
            ok = AImageDecoder_setTargetSize(d, tw, th) == 0;
        }
        let mut px = vec![];
        if ok {
            let stride = AImageDecoder_getMinimumStride(d);
            ok = stride == tw as usize * 4;
            if ok {
                px = vec![0u8; stride * th as usize];
                // Broken or cut-off files still give a partial picture (-1 .. -3 are such errors).
                let r = AImageDecoder_decodeImage(d, px.as_mut_ptr().cast(), stride, px.len());
                ok = r == 0 || r == -1 || r == -3;
            }
        }
        AImageDecoder_delete(d);
        ok.then_some(Image { w: tw as u32, h: th as u32, px })
    }
}
/// A picture with one value for each point, as most light maps are.
fn shades(env: &mut Env, b: &Obj) -> Option<Image> {
    let (e, raw) = (env.get_raw().cast::<c_void>(), b.as_raw().cast::<c_void>());
    let mut i = BitmapInfo::default();
    // SAFETY: `b` is a live bitmap reference and is unlocked before returning.
    unsafe {
        let mut p = std::ptr::null_mut();
        if b.is_null() || AndroidBitmap_getInfo(e, raw, &mut i) != 0 || i.format != ALPHA_8 || AndroidBitmap_lockPixels(e, raw, &mut p) != 0 {
            return None;
        }
        let mut px = Vec::with_capacity((i.w * i.h * 4) as usize);
        for y in 0..i.h as usize {
            let row = std::slice::from_raw_parts(p.cast::<u8>().add(y * i.stride as usize), i.w as usize);
            px.extend(row.iter().flat_map(|v| [*v, *v, *v, 255]));
        }
        AndroidBitmap_unlockPixels(e, raw);
        Some(Image { w: i.w, h: i.h, px })
    }
}
fn bitmap(env: &mut Env, b: &Obj) -> Option<Image> {
    if b.is_null() {
        return None;
    }
    let (e, raw) = (env.get_raw().cast::<c_void>(), b.as_raw().cast::<c_void>());
    let mut i = BitmapInfo::default();
    // SAFETY: `b` is a live bitmap reference.
    if unsafe { AndroidBitmap_getInfo(e, raw, &mut i) } == 0 && i.format != RGBA_8888 {
        // Previews of HDR pictures can come in half floats.
        let n = str(env, "ARGB_8888").ok()?;
        let c = sobj(env, "android/graphics/Bitmap$Config", "valueOf", "(Ljava/lang/String;)Landroid/graphics/Bitmap$Config;", &[(&n).into()]).ok()?;
        let b = obj(env, b, "copy", "(Landroid/graphics/Bitmap$Config;Z)Landroid/graphics/Bitmap;", &[(&c).into(), JValue::Bool(0)]).ok()?;
        return if b.is_null() { None } else { pixels(env, &b) };
    }
    pixels(env, b)
}
fn pixels(env: &mut Env, b: &Obj) -> Option<Image> {
    let (e, raw) = (env.get_raw().cast::<c_void>(), b.as_raw().cast::<c_void>());
    let mut i = BitmapInfo::default();
    // SAFETY: `b` is a live bitmap reference and is unlocked before returning.
    let img = unsafe {
        let mut p = std::ptr::null_mut();
        if AndroidBitmap_getInfo(e, raw, &mut i) != 0 || i.format != RGBA_8888 || AndroidBitmap_lockPixels(e, raw, &mut p) != 0 {
            return None;
        }
        let row = i.w as usize * 4;
        let mut px = Vec::with_capacity(row * i.h as usize);
        for y in 0..i.h as usize {
            px.extend_from_slice(std::slice::from_raw_parts(p.cast::<u8>().add(y * i.stride as usize), row));
        }
        AndroidBitmap_unlockPixels(e, raw);
        Image { w: i.w, h: i.h, px }
    };
    let _ = call(env, b, "recycle", "()V", &[]);
    Some(img)
}

/// A new, still hidden item in the library.
pub fn insert_row<'a>(env: &mut Env<'a>, act: &Obj, video: bool, name: &str, mime: &str, taken: i64) -> Result<Obj<'a>> {
    let r = resolver(env, act)?;
    let v = new(env, "android/content/ContentValues", "()V", &[])?;
    put(env, &v, "_display_name", name)?;
    put(env, &v, "mime_type", mime)?;
    put(env, &v, "relative_path", "DCIM/Lumina/")?;
    put(env, &v, "is_pending", "1")?;
    if taken > 0 {
        put(env, &v, "datetaken", &taken.to_string())?;
    }
    let base = parse(env, if video { VIDEOS } else { IMAGES })?;
    let u = obj(env, &r, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[(&base).into(), (&v).into()])?;
    ensure!(!u.is_null(), "MediaStore refused the new file");
    Ok(u)
}
/// The finished item shows up for everyone. Returns its id.
pub fn publish(env: &mut Env, act: &Obj, u: &Obj) -> Result<u64> {
    let r = resolver(env, act)?;
    let v = new(env, "android/content/ContentValues", "()V", &[])?;
    put(env, &v, "is_pending", "0")?;
    call(env, &r, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Landroid/os/Bundle;)I", &[u.into(), (&v).into(), (&JObject::null()).into()])?;
    let id = env.call_static_method("android/content/ContentUris", "parseId", "(Landroid/net/Uri;)J", &[u.into()])?.j()?;
    Ok(id as u64)
}

impl System {
    pub fn new(app: AndroidApp) -> Result<Self> {
        // SAFETY: both pointers belong to the activity this thread serves.
        let jvm = unsafe { Jvm::new(app.vm_as_ptr(), app.activity_as_ptr()) }?;
        Ok(System {
            waker: app.create_waker(),
            sdk: AndroidApp::sdk_version(),
            app,
            jvm,
            reload: AtomicBool::new(false),
            field: Arc::default(),
            typed: Arc::default(),
            typing: AtomicBool::new(false),
            reading: Arc::default(),
            insets: Arc::default(),
            insets_busy: Arc::default(),
            bars: AtomicU8::new(255),
            awake: AtomicBool::new(false),
            life: Arc::new((Mutex::new(Life::Behind), Condvar::new())),
        })
    }
    pub fn live(&self, l: Life) {
        *self.life.0.lock().unwrap() = l;
        self.life.1.notify_all();
    }
    /// Notices photos that arrive while the app is open. A `ContentObserver` would need a Java
    /// class; Android also counts every change of its media list, and reading that is cheap.
    pub fn watch(self: &Arc<Self>) {
        let (me, life): (Weak<Self>, _) = (Arc::downgrade(self), self.life.clone());
        let spawn = std::thread::Builder::new().name("lumina-watch".into()).spawn(move || {
            let (mut known, mut seen) = (None, None);
            loop {
                let mut l = life.0.lock().unwrap();
                while *l == Life::Behind {
                    l = life.1.wait(l).unwrap();
                }
                let l = life.1.wait_timeout(l, Duration::from_secs(2)).unwrap().0;
                match *l {
                    Life::Over => return,
                    Life::Behind => continue,
                    Life::Front => drop(l),
                }
                let Some(me) = me.upgrade() else { return };
                let now = me.jvm.with(|env, act| {
                    let v = str(env, "external")?;
                    Ok(env.call_static_method("android/provider/MediaStore", "getGeneration", "(Landroid/content/Context;Ljava/lang/String;)J", &[act.into(), (&v).into()])?.j()?)
                });
                let now = match now {
                    Ok(n) => Some(n),
                    Err(e) => return log::warn!("changes in the library go unnoticed: {e:#}"),
                };
                // Wait until a copy of many files has come to rest.
                if known.is_some() && now != known && now == seen {
                    me.reload.store(true, Relaxed);
                    crate::wake(&me.waker);
                }
                if known.is_none() || now == seen {
                    known = now;
                }
                seen = now;
            }
        });
        if let Err(e) = spawn {
            log::warn!("no watch over the library: {e}");
        }
    }
    fn on_main(&self, what: &'static str, f: impl FnOnce(&mut Env, &Obj) -> Result<()> + Send + 'static) {
        let jvm = self.jvm.clone();
        self.app.run_on_java_main_thread(Box::new(move || jvm.quiet(what, f)));
    }
    pub fn refresh_rate(&self) -> f32 {
        self.jvm.with(|env, act| {
            let d = obj(env, act, "getDisplay", "()Landroid/view/Display;", &[])?;
            Ok(call(env, &d, "getRefreshRate", "()F", &[])?.f()?)
        }).unwrap_or(60.0)
    }
    /// How many times brighter than white this screen can be right now; `None` if it cannot tell.
    pub fn bright(&self) -> Option<f32> {
        if let Some(v) = std::fs::read_to_string("/data/local/tmp/lumina-hdr").ok().and_then(|s| s.trim().parse().ok()) {
            return Some(v); // for screens that only pretend
        }
        if self.sdk < 34 {
            return None;
        }
        self.jvm.with(|env, act| {
            let d = obj(env, act, "getDisplay", "()Landroid/view/Display;", &[])?;
            ensure!(call(env, &d, "isHdrSdrRatioAvailable", "()Z", &[])?.z()?, "no extended brightness");
            Ok(call(env, &d, "getHdrSdrRatio", "()F", &[])?.f()?)
        }).ok().filter(|v| v.is_finite())
    }
    /// Asks for the fastest mode the panel has at its current resolution.
    pub fn prefer_fast_display(&self) {
        self.on_main("display mode", |env, act| {
            let d = obj(env, act, "getDisplay", "()Landroid/view/Display;", &[])?;
            let now = obj(env, &d, "getMode", "()Landroid/view/Display$Mode;", &[])?;
            let read = |env: &mut Env, m: &Obj| -> Result<(i32, i32, f32)> { Ok((call(env, m, "getModeId", "()I", &[])?.i()?, call(env, m, "getPhysicalWidth", "()I", &[])?.i()?, call(env, m, "getRefreshRate", "()F", &[])?.f()?)) };
            let mut best = read(env, &now)?;
            let modes: jni::objects::JObjectArray = obj(env, &d, "getSupportedModes", "()[Landroid/view/Display$Mode;", &[])?.into();
            for i in 0..env.get_array_length(&modes)? {
                let m = env.get_object_array_element(&modes, i)?;
                let c = read(env, &m)?;
                // 120 Hz is the target; more only costs battery.
                if c.1 == best.1 && c.2 > best.2 + 1.0 && c.2 < 125.0 {
                    best = c;
                }
                env.delete_local_ref(m)?;
            }
            let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
            let a = obj(env, &w, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", &[])?;
            env.set_field(&a, "preferredDisplayModeId", "I", JValue::Int(best.0))?;
            env.set_field(&a, "layoutInDisplayCutoutMode", "I", JValue::Int(3))?;
            call(env, &w, "setAttributes", "(Landroid/view/WindowManager$LayoutParams;)V", &[(&a).into()])?;
            Ok(())
        });
    }
    /// Reads bar and keyboard sizes on the main thread; the result is there a moment later.
    pub fn poll_insets(&self) {
        if self.insets_busy.swap(true, Relaxed) {
            return;
        }
        let (out, busy, waker) = (self.insets.clone(), self.insets_busy.clone(), self.waker.clone());
        let jvm = self.jvm.clone();
        self.app.run_on_java_main_thread(Box::new(move || {
            let r = jvm.with(|env, act| {
                let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
                let v = obj(env, &w, "getDecorView", "()Landroid/view/View;", &[])?;
                let i = obj(env, &v, "getRootWindowInsets", "()Landroid/view/WindowInsets;", &[])?;
                ensure!(!i.is_null(), "not attached yet");
                let sig = "(I)Landroid/graphics/Insets;";
                // Bars and cutout, whether or not the bars are hidden right now.
                let bars = obj(env, &i, "getInsetsIgnoringVisibility", sig, &[JValue::Int(1 | 2 | 128)])?;
                let ime = obj(env, &i, "getInsets", sig, &[JValue::Int(8)])?;
                Ok([env.get_field(&bars, "top", "I")?.i()?, env.get_field(&bars, "bottom", "I")?.i()?, env.get_field(&ime, "bottom", "I")?.i()?])
            });
            busy.store(false, Relaxed);
            if let Ok(v) = r {
                let mut o = out.lock().unwrap();
                if *o != v {
                    *o = v;
                    crate::wake(&waker);
                }
            }
        }));
    }
    pub fn insets(&self, scale: f32) -> Insets {
        let [t, b, k] = *self.insets.lock().unwrap();
        Insets { top: (t as f32 / scale).max(14.0), bottom: b as f32 / scale, keyboard: k as f32 / scale }
    }
    /// Dark or light icons in the system bars, and whether they show at all.
    pub fn bars(&self, light: bool, hide: bool) {
        let v = light as u8 | (hide as u8) << 1;
        if self.bars.swap(v, Relaxed) == v {
            return;
        }
        self.on_main("system bars", move |env, act| {
            let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
            let c = obj(env, &w, "getInsetsController", "()Landroid/view/WindowInsetsController;", &[])?;
            ensure!(!c.is_null(), "no controller");
            call(env, &c, "setSystemBarsAppearance", "(II)V", &[JValue::Int(if light { 0 } else { 24 }), JValue::Int(24)])?;
            call(env, &c, "setSystemBarsBehavior", "(I)V", &[JValue::Int(2)])?;
            call(env, &c, if hide { "hide" } else { "show" }, "(I)V", &[JValue::Int(3)])?;
            Ok(())
        });
    }
    /// Fetches the text field's content for `typed`.
    pub fn poll_text(&self) {
        if self.reading.swap(true, Relaxed) {
            return;
        }
        let (field, out, busy, waker, jvm) = (self.field.clone(), self.typed.clone(), self.reading.clone(), self.waker.clone(), self.jvm.clone());
        self.app.run_on_java_main_thread(Box::new(move || {
            let t = jvm.with(|env, _| {
                let f = field.lock().unwrap().clone().context("no field")?;
                let e = obj(env, f.as_obj(), "getText", "()Landroid/text/Editable;", &[])?;
                let s = obj(env, &e, "toString", "()Ljava/lang/String;", &[])?;
                Ok(text(env, &s).unwrap_or_default())
            });
            if let Ok(t) = t {
                // Enter types a line break: that is how it is noticed without a listener.
                let v = (t.replace('\n', ""), t.contains('\n'));
                let mut o = out.lock().unwrap();
                if o.as_ref().is_some_and(|o| *o != v) {
                    *o = Some(v);
                    crate::wake(&waker);
                }
            }
            busy.store(false, Relaxed);
        }));
    }

    fn rows(&self, video: bool, trashed: bool) -> Result<Vec<Media>> {
        self.jvm.with(|env, act| {
            let r = resolver(env, act)?;
            let u = parse(env, if video { VIDEOS } else { IMAGES })?;
            let mut cols = vec!["_id", "datetaken", "date_added", "date_modified", "width", "height", "orientation", "_size", "_display_name", "bucket_display_name", "relative_path", "mime_type", "owner_package_name", "is_favorite"];
            if video {
                cols.push("duration");
            }
            let proj = strings(env, &cols)?;
            let args = new(env, "android/os/Bundle", "()V", &[])?;
            let k = str(env, "android:query-arg-match-trashed")?;
            call(env, &args, "putInt", "(Ljava/lang/String;I)V", &[(&k).into(), JValue::Int(if trashed { 3 } else { 0 })])?;
            let c = obj(env, &r, "query", "(Landroid/net/Uri;[Ljava/lang/String;Landroid/os/Bundle;Landroid/os/CancellationSignal;)Landroid/database/Cursor;", &[(&u).into(), (&proj).into(), (&args).into(), (&JObject::null()).into()])?;
            ensure!(!c.is_null(), "MediaStore gave no cursor");
            let cls = env.get_object_class(&c)?;
            let next = env.get_method_id(&cls, "moveToNext", "()Z")?;
            let long = env.get_method_id(&cls, "getLong", "(I)J")?;
            let string = env.get_method_id(&cls, "getString", "(I)Ljava/lang/String;")?;
            use jni::signature::{Primitive, ReturnType};
            let mut out = vec![];
            // SAFETY: method ids and signatures were looked up on this very class.
            unsafe {
                while env.call_method_unchecked(&c, next, ReturnType::Primitive(Primitive::Boolean), &[])?.z()? {
                    let n = |env: &mut Env, i: i32| env.call_method_unchecked(&c, long, ReturnType::Primitive(Primitive::Long), &[JValue::Int(i).as_jni()]).and_then(|v| v.j());
                    let s = |env: &mut Env, i: i32| -> jni::errors::Result<String> {
                        let o = env.call_method_unchecked(&c, string, ReturnType::Object, &[JValue::Int(i).as_jni()])?.l()?;
                        let t = text(env, &o).unwrap_or_default();
                        env.delete_local_ref(o)?;
                        Ok(t)
                    };
                    let (added, modified) = (n(env, 2)? * 1000, n(env, 3)? * 1000);
                    let taken = n(env, 1)?;
                    let (mut w, mut h) = (n(env, 4)? as u32, n(env, 5)? as u32);
                    if n(env, 6)? % 180 == 90 {
                        (w, h) = (h, w);
                    }
                    out.push(Media {
                        id: n(env, 0)? as u64,
                        video,
                        taken: if taken > 0 { taken } else { modified.max(1) },
                        undated: taken <= 0,
                        added,
                        w,
                        h,
                        dur: if video { n(env, 14)? as u32 } else { 0 },
                        size: n(env, 7)? as u64,
                        name: s(env, 8)?,
                        folder: s(env, 9)?,
                        path: s(env, 10)?,
                        mime: s(env, 11)?,
                        owner: s(env, 12)?,
                        fav: n(env, 13)? != 0,
                    });
                }
            }
            call(env, &c, "close", "()V", &[])?;
            Ok(out)
        })
    }
    fn insert(&self, mut data: &[u8], name: &str, mime: &str, taken: i64) -> Result<u64> {
        self.insert_from(&mut data, name, mime, taken)
    }
    fn insert_from(&self, data: &mut dyn std::io::Read, name: &str, mime: &str, taken: i64) -> Result<u64> {
        self.jvm.with(|env, act| {
            let u = insert_row(env, act, mime.starts_with("video/"), name, mime, taken)?;
            let done = (|| -> Result<u64> {
                let mut f = open_fd(env, act, &u, "w")?;
                std::io::copy(data, &mut f)?;
                f.sync_all()?;
                drop(f);
                publish(env, act, &u)
            })();
            if done.is_err() {
                // Never leave half a photo behind.
                clear(env);
                let r = resolver(env, act)?;
                let _ = call(env, &r, "delete", "(Landroid/net/Uri;Landroid/os/Bundle;)I", &[(&u).into(), (&JObject::null()).into()]);
                clear(env);
            }
            done
        })
    }
    /// One picture of a video. Option 2 takes the nearest key frame, 3 the very one.
    fn frame_at(&self, m: &Media, us: i64, option: i32, px: Option<u32>) -> Result<Image> {
        self.jvm.with(|env, act| {
            let u = uri(env, m)?;
            let r = new(env, "android/media/MediaMetadataRetriever", "()V", &[])?;
            let b = call(env, &r, "setDataSource", "(Landroid/content/Context;Landroid/net/Uri;)V", &[act.into(), (&u).into()])
                .and_then(|_| match px {
                    Some(p) => obj(env, &r, "getScaledFrameAtTime", "(JIII)Landroid/graphics/Bitmap;", &[JValue::Long(us), JValue::Int(option), JValue::Int(p as i32), JValue::Int(p as i32)]),
                    None => obj(env, &r, "getFrameAtTime", "(JI)Landroid/graphics/Bitmap;", &[JValue::Long(us), JValue::Int(option)]),
                });
            if b.is_err() {
                clear(env);
            }
            let i = b.and_then(|b| bitmap(env, &b).ok_or_else(|| anyhow!("no frame")));
            clear(env);
            let _ = call(env, &r, "release", "()V", &[]);
            i
        })
    }
    /// Own files change silently, others go through the system's confirmation sheet.
    fn change(&self, items: &[Media], method: &str, trash: Option<bool>) {
        // One foreign file and the whole set waits for that sheet, so it happens completely or not at all.
        let ask = items.iter().any(|m| m.owner != PACKAGE);
        for m in items.iter().filter(|_| !ask) {
            self.jvm.quiet(method, |env, act| {
                let (r, u) = (resolver(env, act)?, uri(env, m)?);
                match trash {
                    Some(on) => {
                        let v = new(env, "android/content/ContentValues", "()V", &[])?;
                        put(env, &v, "is_trashed", if on { "1" } else { "0" })?;
                        call(env, &r, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Landroid/os/Bundle;)I", &[(&u).into(), (&v).into(), (&JObject::null()).into()])?;
                    }
                    None => {
                        call(env, &r, "delete", "(Landroid/net/Uri;Landroid/os/Bundle;)I", &[(&u).into(), (&JObject::null()).into()])?;
                    }
                }
                Ok(())
            });
        }
        if !ask {
            self.reload.store(true, Relaxed);
            crate::wake(&self.waker);
            return;
        }
        self.jvm.quiet(method, |env, act| {
            let r = resolver(env, act)?;
            let list = new(env, "java/util/ArrayList", "()V", &[])?;
            // The system takes at most 2000 per request.
            for m in items.iter().take(2000) {
                let u = uri(env, m)?;
                call(env, &list, "add", "(Ljava/lang/Object;)Z", &[(&u).into()])?;
                env.delete_local_ref(u)?;
            }
            let p = match trash {
                Some(on) => sobj(env, "android/provider/MediaStore", method, "(Landroid/content/ContentResolver;Ljava/util/Collection;Z)Landroid/app/PendingIntent;", &[(&r).into(), (&list).into(), JValue::Bool(on as u8)])?,
                None => sobj(env, "android/provider/MediaStore", method, "(Landroid/content/ContentResolver;Ljava/util/Collection;)Landroid/app/PendingIntent;", &[(&r).into(), (&list).into()])?,
            };
            let s = obj(env, &p, "getIntentSender", "()Landroid/content/IntentSender;", &[])?;
            call(env, act, "startIntentSenderForResult", "(Landroid/content/IntentSender;ILandroid/content/Intent;III)V", &[(&s).into(), JValue::Int(7), (&JObject::null()).into(), JValue::Int(0), JValue::Int(0), JValue::Int(0)])?;
            Ok(())
        });
    }
    /// A key that only works for a few seconds after the owner proved it is them.
    fn gate(&self) -> Result<()> {
        self.jvm.with(|env, _| {
            let (store, name) = (str(env, "AndroidKeyStore")?, str(env, "hidden-album")?);
            let ks = sobj(env, "java/security/KeyStore", "getInstance", "(Ljava/lang/String;)Ljava/security/KeyStore;", &[(&store).into()])?;
            call(env, &ks, "load", "(Ljava/security/KeyStore$LoadStoreParameter;)V", &[(&JObject::null()).into()])?;
            let mut key = obj(env, &ks, "getKey", "(Ljava/lang/String;[C)Ljava/security/Key;", &[(&name).into(), (&JObject::null()).into()])?;
            if key.is_null() {
                let b = new(env, "android/security/keystore/KeyGenParameterSpec$Builder", "(Ljava/lang/String;I)V", &[(&name).into(), JValue::Int(1)])?;
                let me = "Landroid/security/keystore/KeyGenParameterSpec$Builder;";
                let (cbc, pad) = (strings(env, &["CBC"])?, strings(env, &["PKCS7Padding"])?);
                call(env, &b, "setBlockModes", &format!("([Ljava/lang/String;){me}"), &[(&cbc).into()])?;
                call(env, &b, "setEncryptionPaddings", &format!("([Ljava/lang/String;){me}"), &[(&pad).into()])?;
                call(env, &b, "setUserAuthenticationRequired", &format!("(Z){me}"), &[JValue::Bool(1)])?;
                call(env, &b, "setUserAuthenticationParameters", &format!("(II){me}"), &[JValue::Int(15), JValue::Int(3)])?;
                let spec = obj(env, &b, "build", "()Landroid/security/keystore/KeyGenParameterSpec;", &[])?;
                let aes = str(env, "AES")?;
                let g = sobj(env, "javax/crypto/KeyGenerator", "getInstance", "(Ljava/lang/String;Ljava/lang/String;)Ljavax/crypto/KeyGenerator;", &[(&aes).into(), (&store).into()])?;
                call(env, &g, "init", "(Ljava/security/spec/AlgorithmParameterSpec;)V", &[(&spec).into()])?;
                key = obj(env, &g, "generateKey", "()Ljavax/crypto/SecretKey;", &[])?;
            }
            let t = str(env, "AES/CBC/PKCS7Padding")?;
            let c = sobj(env, "javax/crypto/Cipher", "getInstance", "(Ljava/lang/String;)Ljavax/crypto/Cipher;", &[(&t).into()])?;
            // Throws UserNotAuthenticatedException unless the lock was opened just now.
            call(env, &c, "init", "(ILjava/security/Key;)V", &[JValue::Int(1), (&key).into()])?;
            Ok(())
        })
    }
    fn secure(&self) -> bool {
        self.jvm.with(|env, act| {
            let k = service(env, act, "keyguard")?;
            Ok(call(env, &k, "isDeviceSecure", "()Z", &[])?.z()?)
        }).unwrap_or(true)
    }
}

impl Platform for System {
    fn access(&self) -> Access {
        self.jvm.with(|env, act| {
            Ok(if self.sdk < 33 {
                if granted(env, act, "android.permission.READ_EXTERNAL_STORAGE")? { Access::Full } else { Access::None }
            } else if granted(env, act, PERMS[0])? && granted(env, act, PERMS[1])? {
                Access::Full
            } else if (self.sdk >= 34 && granted(env, act, PERMS[2])?) || granted(env, act, PERMS[0])? || granted(env, act, PERMS[1])? {
                Access::Partial
            } else {
                Access::None
            })
        }).unwrap_or(Access::None)
    }
    fn request_access(&self) {
        let list: Vec<&'static str> = match self.sdk {
            ..33 => vec!["android.permission.READ_EXTERNAL_STORAGE", PERMS[3]],
            33 => vec![PERMS[0], PERMS[1], PERMS[3]],
            _ => PERMS.to_vec(),
        };
        // Refused twice, Android no longer asks: the way back is the app's settings page.
        self.on_main("permissions", move |env, act| {
            let a = strings(env, &list)?;
            call(env, act, "requestPermissions", "([Ljava/lang/String;I)V", &[(&a).into(), JValue::Int(1)])?;
            Ok(())
        });
    }
    fn media(&self, trashed: bool) -> Vec<Media> {
        let mut v = vec![];
        for video in [false, true] {
            match self.rows(video, trashed) {
                Ok(r) => v.extend(r),
                Err(e) => log::error!("reading MediaStore: {e}"),
            }
        }
        v
    }
    fn decode(&self, m: &Media, max: u32) -> Option<Image> {
        if !m.video {
            let f = self.jvm.with(|env, act| { let u = uri(env, m)?; open_fd(env, act, &u, "r") });
            match f {
                Ok(f) => {
                    if let Some(i) = decode_fd(&f, max) {
                        return Some(i);
                    }
                }
                Err(e) => log::warn!("opening {}: {e}", m.id),
            }
        }
        // Raw files and video covers come from the system's own previews.
        self.thumbnail(m, max.min(2048))
    }
    fn gain(&self, m: &Media) -> Option<Gain> {
        if m.video || self.sdk < 34 {
            return None;
        }
        let f = self.file(m).ok()?;
        let g = self.jvm.with(|env, _| {
            // Only the map is needed; the picture itself can be small.
            let o = new(env, "android/graphics/BitmapFactory$Options", "()V", &[])?;
            env.set_field(&o, "inSampleSize", "I", JValue::Int(if m.w.max(m.h) > 2048 { 2 } else { 1 }))?;
            let fd = new(env, "java/io/FileDescriptor", "()V", &[])?;
            env.set_field(&fd, "descriptor", "I", JValue::Int(f.as_raw_fd()))?;
            let b = sobj(env, "android/graphics/BitmapFactory", "decodeFileDescriptor", "(Ljava/io/FileDescriptor;Landroid/graphics/Rect;Landroid/graphics/BitmapFactory$Options;)Landroid/graphics/Bitmap;", &[(&fd).into(), (&JObject::null()).into(), (&o).into()])?;
            ensure!(!b.is_null(), "not a picture");
            let g = obj(env, &b, "getGainmap", "()Landroid/graphics/Gainmap;", &[])?;
            if g.is_null() {
                return Ok(None);
            }
            // Android 16 also knows maps that lead from bright to plain.
            if self.sdk >= 36 && call(env, &g, "getGainmapDirection", "()I", &[])?.i()? != 0 {
                return Ok(None);
            }
            let mut three = |name: &str| -> Result<[f32; 3]> {
                let a: jni::objects::JFloatArray = obj(env, &g, name, "()[F", &[])?.into();
                let mut v = [0.0; 3];
                env.get_float_array_region(&a, 0, &mut v)?;
                Ok(v)
            };
            let (min, max, gamma, sdr, hdr) = (three("getRatioMin")?, three("getRatioMax")?, three("getGamma")?, three("getEpsilonSdr")?, three("getEpsilonHdr")?);
            let cap = [call(env, &g, "getMinDisplayRatioForHdrTransition", "()F", &[])?.f()?, call(env, &g, "getDisplayRatioForFullHdr", "()F", &[])?.f()?];
            let c = obj(env, &g, "getGainmapContents", "()Landroid/graphics/Bitmap;", &[])?;
            let i = shades(env, &c).or_else(|| bitmap(env, &c)).context("unusual map")?;
            let s = Scale { min: min.map(f32::log2), max: max.map(f32::log2), gamma, off: [sdr[0], hdr[0]], cap: cap.map(f32::log2) };
            Ok(Gain::new(&i, &s).filter(|_| (i.w > i.h) == (m.w > m.h) || i.w == i.h))
        });
        g.inspect_err(|e| log::warn!("light of {}: {e:#}", m.id)).ok()?
    }
    fn thumbnail(&self, m: &Media, px: u32) -> Option<Image> {
        let r = self.jvm.with(|env, act| {
            let (r, u) = (resolver(env, act)?, uri(env, m)?);
            let s = new(env, "android/util/Size", "(II)V", &[JValue::Int(px as i32), JValue::Int(px as i32)])?;
            let b = obj(env, &r, "loadThumbnail", "(Landroid/net/Uri;Landroid/util/Size;Landroid/os/CancellationSignal;)Landroid/graphics/Bitmap;", &[(&u).into(), (&s).into(), (&JObject::null()).into()])?;
            bitmap(env, &b).ok_or_else(|| anyhow!("unusual bitmap"))
        });
        match r {
            Ok(i) => Some(i),
            Err(e) => {
                log::warn!("thumbnail {}: {e}", m.id);
                if m.video {
                    return self.frame_at(m, 0, 2, Some(px * 2)).inspect_err(|e| log::warn!("first frame {}: {e}", m.id)).ok();
                }
                let f = self.jvm.with(|env, act| { let u = uri(env, m)?; open_fd(env, act, &u, "r") }).ok()?;
                decode_fd(&f, px)
            }
        }
    }
    fn head(&self, m: &Media, bytes: usize) -> Option<Vec<u8>> {
        let mut f = self.jvm.with(|env, act| {
            let u = uri(env, m)?;
            if granted(env, act, PERMS[3])? {
                // The original, with its location still inside.
                let o = sobj(env, "android/provider/MediaStore", "setRequireOriginal", "(Landroid/net/Uri;)Landroid/net/Uri;", &[(&u).into()])?;
                match open_fd(env, act, &o, "r") {
                    Ok(f) => return Ok(f),
                    Err(_) => clear(env),
                }
            }
            open_fd(env, act, &u, "r")
        }).ok()?;
        let mut v = Vec::with_capacity(bytes.min(1 << 20));
        (&mut f).take(bytes as u64).read_to_end(&mut v).ok()?;
        Some(v)
    }
    fn save_jpeg(&self, data: &[u8], name: &str, taken: i64) -> Result<u64> {
        self.insert(data, name, "image/jpeg", taken)
    }
    fn add_file(&self, file: &std::path::Path, name: &str, mime: &str) -> Result<u64> {
        let mut from = File::open(file)?;
        self.insert_from(&mut from, name, mime, 0)
    }
    fn file(&self, m: &Media) -> Result<File> {
        self.jvm.with(|env, act| {
            let u = uri(env, m)?;
            open_fd(env, act, &u, "r")
        })
    }
    fn address(&self) -> Option<std::net::Ipv4Addr> {
        let mut found: Vec<(u8, std::net::Ipv4Addr)> = vec![];
        // SAFETY: the list is read only between getifaddrs and freeifaddrs.
        unsafe {
            let mut list = std::ptr::null_mut();
            if libc::getifaddrs(&mut list) != 0 {
                return None;
            }
            let mut i = list;
            while let Some(a) = i.as_ref() {
                if !a.ifa_addr.is_null() && (*a.ifa_addr).sa_family == libc::AF_INET as libc::sa_family_t && a.ifa_flags & libc::IFF_UP as libc::c_uint != 0 {
                    let ip = std::net::Ipv4Addr::from(u32::from_be((*a.ifa_addr.cast::<libc::sockaddr_in>()).sin_addr.s_addr));
                    let name = std::ffi::CStr::from_ptr(a.ifa_name).to_bytes();
                    // Wi-Fi, the phone's own hotspot, then cables. Mobile data and VPNs lead nowhere.
                    let rank = [&b"wlan"[..], b"ap", b"swlan", b"softap", b"eth", b"rndis", b"usb"].iter().position(|p| name.starts_with(p));
                    if let Some(r) = rank.filter(|_| ip.is_private()) {
                        found.push((r as u8, ip));
                    }
                }
                i = a.ifa_next;
            }
            libc::freeifaddrs(list);
        }
        found.into_iter().min().map(|f| f.1)
    }
    fn reachable(&self, ask: bool) -> bool {
        const LOCAL: &str = "android.permission.ACCESS_LOCAL_NETWORK";
        // Android 17 wants to be asked before anyone on the local network may connect.
        if self.sdk < 37 || self.jvm.with(|env, act| granted(env, act, LOCAL)).unwrap_or(false) {
            return true;
        }
        if ask {
            self.on_main("permissions", move |env, act| {
                let a = strings(env, &[LOCAL])?;
                call(env, act, "requestPermissions", "([Ljava/lang/String;I)V", &[(&a).into(), JValue::Int(3)])?;
                Ok(())
            });
        }
        false
    }
    fn save_png(&self, data: &[u8], name: &str) -> Result<u64> {
        self.insert(data, name, "image/png", 0)
    }
    fn paints_emoji(&self) -> bool {
        true
    }
    fn emoji(&self, text: &str, px: f32) -> Option<(Image, f32, f32)> {
        let r = self.jvm.with(|env, _| {
            let paint = new(env, "android/graphics/Paint", "(I)V", &[JValue::Int(3)])?;
            call(env, &paint, "setTextSize", "(F)V", &[JValue::Float(px)])?;
            let t = str(env, text)?;
            let w = call(env, &paint, "measureText", "(Ljava/lang/String;)F", &[(&t).into()])?.f()?;
            ensure!(w > 0.0 && w < 4096.0, "nothing to draw");
            let base = (px * 1.1).ceil();
            let n = str(env, "ARGB_8888")?;
            let c = sobj(env, "android/graphics/Bitmap$Config", "valueOf", "(Ljava/lang/String;)Landroid/graphics/Bitmap$Config;", &[(&n).into()])?;
            let b = sobj(env, "android/graphics/Bitmap", "createBitmap", "(IILandroid/graphics/Bitmap$Config;)Landroid/graphics/Bitmap;", &[JValue::Int(w.ceil() as i32 + 4), JValue::Int((px * 1.45).ceil() as i32), (&c).into()])?;
            let cv = new(env, "android/graphics/Canvas", "(Landroid/graphics/Bitmap;)V", &[(&b).into()])?;
            call(env, &cv, "drawText", "(Ljava/lang/String;FFLandroid/graphics/Paint;)V", &[(&t).into(), JValue::Float(2.0), JValue::Float(base), (&paint).into()])?;
            Ok((pixels(env, &b).context("no picture")?, -2.0, base))
        });
        r.map_err(|e| log::warn!("emoji: {e:#}")).ok()
    }
    fn copy(&self, text: &str) {
        self.jvm.quiet("clipboard", |env, act| {
            let c = service(env, act, "clipboard")?;
            let (n, t) = (str(env, "Lumina")?, str(env, text)?);
            let d = sobj(env, "android/content/ClipData", "newPlainText", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/ClipData;", &[(&n).into(), (&t).into()])?;
            call(env, &c, "setPrimaryClip", "(Landroid/content/ClipData;)V", &[(&d).into()])?;
            Ok(())
        });
    }
    fn open_url(&self, url: &str) {
        self.jvm.quiet("link", |env, act| {
            let i = intent(env, "android.intent.action.VIEW")?;
            let u = parse(env, url)?;
            call(env, &i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[(&u).into()])?;
            start(env, act, &i, None)
        });
    }
    fn send_text(&self, text: &str) {
        self.jvm.quiet("share", |env, act| {
            let i = intent(env, "android.intent.action.SEND")?;
            let (t, k, v) = (str(env, "text/plain")?, str(env, "android.intent.extra.TEXT")?, str(env, text)?);
            call(env, &i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&t).into()])?;
            call(env, &i, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[(&k).into(), (&v).into()])?;
            start(env, act, &i, Some(tr("Send Link", "Kirim Tautan")))
        });
    }
    fn share(&self, items: &[Media]) {
        if items.is_empty() {
            return;
        }
        self.jvm.quiet("share", |env, act| {
            let one = items.len() == 1;
            let i = intent(env, if one { "android.intent.action.SEND" } else { "android.intent.action.SEND_MULTIPLE" })?;
            let t = str(env, if one && !items[0].mime.is_empty() { &items[0].mime } else { common_type(items) })?;
            call(env, &i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&t).into()])?;
            let k = str(env, "android.intent.extra.STREAM")?;
            if one {
                let u = uri(env, &items[0])?;
                call(env, &i, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[(&k).into(), (&u).into()])?;
            } else {
                let list = new(env, "java/util/ArrayList", "()V", &[])?;
                // An intent has to stay well below one megabyte.
                for m in items.iter().take(500) {
                    let u = uri(env, m)?;
                    call(env, &list, "add", "(Ljava/lang/Object;)Z", &[(&u).into()])?;
                    env.delete_local_ref(u)?;
                }
                call(env, &i, "putParcelableArrayListExtra", "(Ljava/lang/String;Ljava/util/ArrayList;)Landroid/content/Intent;", &[(&k).into(), (&list).into()])?;
            }
            start(env, act, &i, Some(tr("Share", "Bagikan")))
        });
    }
    fn trash(&self, items: &[Media], on: bool) {
        self.change(items, "createTrashRequest", Some(on));
    }
    fn delete(&self, items: &[Media]) {
        self.change(items, "createDeleteRequest", None);
    }
    fn set_wallpaper(&self, m: &Media) {
        self.view("android.intent.action.ATTACH_DATA", m, tr("Use as Wallpaper", "Jadikan Wallpaper"));
    }
    fn open_with(&self, m: &Media) {
        self.view("android.intent.action.VIEW", m, tr("Open With", "Buka Dengan"));
    }
    fn keyboard(&self, t: Option<&str>) {
        self.typing.store(t.is_some(), Relaxed);
        *self.typed.lock().unwrap() = t.map(|t| (t.to_owned(), false));
        let field = self.field.clone();
        let Some(t) = t else {
            return self.on_main("hiding the keyboard", move |env, act| {
                let Some(f) = field.lock().unwrap().take() else { return Ok(()) };
                let imm = service(env, act, "input_method")?;
                let tok = obj(env, f.as_obj(), "getWindowToken", "()Landroid/os/IBinder;", &[])?;
                call(env, &imm, "hideSoftInputFromWindow", "(Landroid/os/IBinder;I)Z", &[(&tok).into(), JValue::Int(0)])?;
                let p = obj(env, f.as_obj(), "getParent", "()Landroid/view/ViewParent;", &[])?;
                if !p.is_null() {
                    call(env, &p, "removeView", "(Landroid/view/View;)V", &[f.as_obj().into()])?;
                }
                Ok(())
            });
        };
        let t = t.to_owned();
        // A real, invisible text field, so every keyboard, suggestion and language works.
        self.on_main("showing the keyboard", move |env, act| {
            let old = field.lock().unwrap().clone();
            let f = match old {
                Some(f) => f,
                None => {
                    let f = new(env, "android/widget/EditText", "(Landroid/content/Context;)V", &[act.into()])?;
                    call(env, &f, "setAlpha", "(F)V", &[JValue::Float(0.0)])?;
                    // Text, sentence capitals, several lines; no full-screen editor in landscape.
                    call(env, &f, "setInputType", "(I)V", &[JValue::Int(1 | 0x4000 | 0x20000)])?;
                    call(env, &f, "setImeOptions", "(I)V", &[JValue::Int(0x0200_0000 | 0x1000_0000)])?;
                    let lp = new(env, "android/view/ViewGroup$LayoutParams", "(II)V", &[JValue::Int(2), JValue::Int(2)])?;
                    call(env, act, "addContentView", "(Landroid/view/View;Landroid/view/ViewGroup$LayoutParams;)V", &[(&f).into(), (&lp).into()])?;
                    let f = env.new_global_ref(f)?;
                    *field.lock().unwrap() = Some(f.clone());
                    f
                }
            };
            let s = str(env, &t)?;
            call(env, f.as_obj(), "setText", "(Ljava/lang/CharSequence;)V", &[(&s).into()])?;
            let n = call(env, f.as_obj(), "length", "()I", &[])?.i()?;
            call(env, f.as_obj(), "setSelection", "(I)V", &[JValue::Int(n)])?;
            call(env, f.as_obj(), "requestFocus", "()Z", &[])?;
            let imm = service(env, act, "input_method")?;
            call(env, &imm, "showSoftInput", "(Landroid/view/View;I)Z", &[f.as_obj().into(), JValue::Int(0)])?;
            Ok(())
        });
    }
    fn typed(&self) -> Option<(String, bool)> {
        self.typed.lock().unwrap().clone()
    }
    fn haptic(&self, h: Haptic) {
        let c = match h {
            Haptic::Tick => 4,
            Haptic::Tap => 6,
            Haptic::Success => 16,
        };
        self.on_main("haptics", move |env, act| {
            let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
            let v = obj(env, &w, "getDecorView", "()Landroid/view/View;", &[])?;
            call(env, &v, "performHapticFeedback", "(I)Z", &[JValue::Int(c)])?;
            Ok(())
        });
    }
    fn unlock(&self) {
        self.jvm.quiet("device lock", |env, act| {
            let k = service(env, act, "keyguard")?;
            let (t, d) = (str(env, tr("Private Photos", "Foto Pribadi"))?, str(env, tr("Unlock to view", "Buka kunci untuk melihat"))?);
            let i = obj(env, &k, "createConfirmDeviceCredentialIntent", "(Ljava/lang/CharSequence;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[(&t).into(), (&d).into()])?;
            ensure!(!i.is_null(), "the phone has no screen lock");
            call(env, act, "startActivityForResult", "(Landroid/content/Intent;I)V", &[(&i).into(), JValue::Int(9)])?;
            Ok(())
        });
    }
    fn unlocked(&self) -> bool {
        // A phone without a screen lock has nothing to check against.
        !self.secure() || self.gate().map_err(|e| log::info!("private pages stay locked: {e}")).is_ok()
    }
    fn video(&self, m: &Media) -> Option<Box<dyn Video>> {
        Some(Box::new(Clip::open(self.jvm.clone(), self.waker.clone(), Track::Video(m.id), m.dur)))
    }
    fn clip(&self, f: &std::path::Path, dur: u32) -> Option<Box<dyn Video>> {
        Some(Box::new(Clip::open(self.jvm.clone(), self.waker.clone(), Track::File(f.to_owned()), dur)))
    }
    fn still(&self, m: &Media, ms: u32, max: u32, exact: bool) -> Option<Image> {
        // Asking for more than there is would only blow the picture up.
        let px = Some(max).filter(|p| *p < m.w.max(m.h) || m.w == 0);
        let get = || self.frame_at(m, ms as i64 * 1000, if exact { 3 } else { 2 }, px);
        // Phones have few decoders, and the one needed may just be busy.
        get().or_else(|_| {
            std::thread::sleep(std::time::Duration::from_millis(250));
            get()
        }).inspect_err(|e| log::warn!("frame of {}: {e}", m.id)).ok()
    }
    fn frames(&self, t: &Track, ms: u32, max: u32) -> Result<Box<dyn Frames>> {
        Ok(Box::new(film::frames(film::open_track(&self.jvm, t)?, ms, max)?))
    }
    fn video_place(&self, m: &Media) -> Option<(f32, f32)> {
        self.jvm.with(|env, act| {
            let mut u = uri(env, m)?;
            if granted(env, act, PERMS[3])? {
                u = sobj(env, "android/provider/MediaStore", "setRequireOriginal", "(Landroid/net/Uri;)Landroid/net/Uri;", &[(&u).into()])?;
            }
            let r = new(env, "android/media/MediaMetadataRetriever", "()V", &[])?;
            let s = call(env, &r, "setDataSource", "(Landroid/content/Context;Landroid/net/Uri;)V", &[act.into(), (&u).into()]).and_then(|_| obj(env, &r, "extractMetadata", "(I)Ljava/lang/String;", &[JValue::Int(23)]));
            clear(env);
            let s = s.ok().and_then(|s| text(env, &s)).unwrap_or_default();
            let _ = call(env, &r, "release", "()V", &[]);
            clear(env);
            // Like "-06.2000+106.8166/".
            let cut = s.get(1..).and_then(|t| t.find(['+', '-'])).map(|i| i + 1);
            Ok(cut.and_then(|i| Some((s[..i].parse().ok()?, s[i..].trim_end_matches('/').split(['+', '-']).nth(1)?.parse::<f32>().ok()? * if s[i..].starts_with('-') { -1.0 } else { 1.0 }))))
        }).ok()?
    }
    fn sound(&self, t: &Track, ms: u32) -> Result<Option<Box<dyn Sound>>> {
        Ok(film::sound(film::open_track(&self.jvm, t)?, ms)?.map(|p| Box::new(p) as Box<dyn Sound>))
    }
    fn movie(&self, spec: &MovieSpec) -> Result<Box<dyn Movie>> {
        Ok(Box::new(film::Writer::new(self.jvm.clone(), spec)?))
    }
    fn tune(&self, t: &Track) -> Option<Box<dyn Tune>> {
        Some(Box::new(Clip::open(self.jvm.clone(), self.waker.clone(), t.clone(), 0)))
    }
    fn songs(&self) -> Option<Vec<Song>> {
        self.jvm.with(|env, act| if granted(env, act, self.songs_perm())? { self.list_songs(env, act).map(Some) } else { Ok(None) }).inspect_err(|e| log::error!("songs: {e}")).ok()?
    }
    fn ask_songs(&self) {
        let p = self.songs_perm();
        self.on_main("permissions", move |env, act| {
            let a = strings(env, &[p])?;
            call(env, act, "requestPermissions", "([Ljava/lang/String;I)V", &[(&a).into(), JValue::Int(2)])?;
            Ok(())
        });
    }
    fn data_dir(&self) -> std::path::PathBuf {
        self.app.internal_data_path().unwrap_or_else(|| "/data/local/tmp".into())
    }
    fn utc_offset(&self) -> i64 {
        let now = self.now();
        self.jvm.with(|env, _| {
            let z = sobj(env, "java/util/TimeZone", "getDefault", "()Ljava/util/TimeZone;", &[])?;
            Ok(call(env, &z, "getOffset", "(J)I", &[JValue::Long(now)])?.i()? as i64)
        }).unwrap_or(0)
    }
    fn now(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64)
    }
    fn keep_awake(&self, on: bool) {
        if self.awake.swap(on, Relaxed) != on {
            let f = WindowManagerFlags::KEEP_SCREEN_ON;
            if on { self.app.set_window_flags(f, WindowManagerFlags::empty()) } else { self.app.set_window_flags(WindowManagerFlags::empty(), f) }
        }
    }
    fn dark(&self) -> bool {
        self.app.config().ui_mode_night() == ndk::configuration::UiModeNight::Yes
    }
    fn open_map(&self, lat: f32, lon: f32, name: &str) {
        self.jvm.quiet("map", |env, act| {
            let i = intent(env, "android.intent.action.VIEW")?;
            let n = str(env, name)?;
            let n = sobj(env, "android/net/Uri", "encode", "(Ljava/lang/String;)Ljava/lang/String;", &[(&n).into()])?;
            let u = format!("geo:{lat},{lon}?q={lat},{lon}({})", text(env, &n).unwrap_or_default());
            let u = parse(env, &u)?;
            call(env, &i, "setData", "(Landroid/net/Uri;)Landroid/content/Intent;", &[(&u).into()])?;
            start(env, act, &i, None)
        });
    }
}
impl System {
    fn songs_perm(&self) -> &'static str {
        if self.sdk < 33 { "android.permission.READ_EXTERNAL_STORAGE" } else { "android.permission.READ_MEDIA_AUDIO" }
    }
    fn list_songs(&self, env: &mut Env, act: &Obj) -> Result<Vec<Song>> {
        let (r, u) = (resolver(env, act)?, parse(env, "content://media/external/audio/media")?);
        let p = strings(env, &["_id", "title", "artist", "duration"])?;
        let (w, o) = (str(env, "is_music != 0 AND duration > 20000")?, str(env, "title COLLATE NOCASE")?);
        let c = obj(env, &r, "query", "(Landroid/net/Uri;[Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;Ljava/lang/String;)Landroid/database/Cursor;", &[(&u).into(), (&p).into(), (&w).into(), (&JObject::null()).into(), (&o).into()])?;
        ensure!(!c.is_null(), "MediaStore gave no cursor");
        let mut v = vec![];
        while v.len() < 5000 && call(env, &c, "moveToNext", "()Z", &[])?.z()? {
            v.push(env.with_local_frame(8, |env| -> Result<Song> {
                let mut s = |i| { let o = obj(env, &c, "getString", "(I)Ljava/lang/String;", &[JValue::Int(i)])?; anyhow::Ok(text(env, &o).unwrap_or_default()) };
                let (title, artist) = (s(1)?, s(2)?);
                Ok(Song { id: call(env, &c, "getLong", "(I)J", &[JValue::Int(0)])?.j()? as u64, title, artist: if artist == "<unknown>" { String::new() } else { artist }, dur: call(env, &c, "getInt", "(I)I", &[JValue::Int(3)])?.i()?.max(0) as u32 })
            })?);
        }
        call(env, &c, "close", "()V", &[])?;
        Ok(v)
    }
    fn view(&self, action: &str, m: &Media, title: &str) {
        self.jvm.quiet(title, |env, act| {
            let i = intent(env, action)?;
            let (u, t) = (uri(env, m)?, str(env, if m.mime.is_empty() { "image/*" } else { &m.mime })?);
            call(env, &i, "setDataAndType", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/content/Intent;", &[(&u).into(), (&t).into()])?;
            let k = str(env, "mimeType")?;
            call(env, &i, "putExtra", "(Ljava/lang/String;Ljava/lang/String;)Landroid/content/Intent;", &[(&k).into(), (&t).into()])?;
            start(env, act, &i, Some(title))
        });
    }
}
