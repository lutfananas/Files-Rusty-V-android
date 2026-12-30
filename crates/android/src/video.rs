//! Video: the system's MediaPlayer decodes and plays the sound, its pictures come back as pixels.
use crate::film::{Extractor, open_track};
use crate::jvm::{Env, Jvm, Obj, call, new, obj, service, str};
use crate::system::parse;
use android_activity::AndroidAppWaker;
use anyhow::Result;
use jni::objects::{JObject, JValue};
use lumina::platform::{Frame, Track, Tune, Video};
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

enum Cmd {
    Play(bool),
    Seek(u32),
    Mute(bool),
    Speed(f32),
    Volume(f32),
}
#[derive(Default)]
struct Shared {
    pos: AtomicU32,
    frame: Mutex<Option<Frame>>,
}
/// The player lives on its own thread: preparing a file can take a while.
pub struct Clip {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Shared>,
    dur: u32,
}

impl Clip {
    pub fn open(jvm: Arc<Jvm>, waker: AndroidAppWaker, t: Track, dur: u32) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        std::thread::spawn(move || {
            if let Err(e) = run(&jvm, &waker, &t, &s, &rx) {
                log::error!("playing {t:?}: {e}");
            }
        });
        Clip { tx, shared, dur }
    }
}
impl Video for Clip {
    fn play(&mut self, on: bool) {
        let _ = self.tx.send(Cmd::Play(on));
    }
    fn seek(&mut self, ms: u32) {
        self.shared.pos.store(ms, Relaxed);
        let _ = self.tx.send(Cmd::Seek(ms));
    }
    fn mute(&mut self, on: bool) {
        let _ = self.tx.send(Cmd::Mute(on));
    }
    fn position(&self) -> u32 {
        self.shared.pos.load(Relaxed)
    }
    fn duration(&self) -> u32 {
        self.dur
    }
    fn frame(&mut self) -> Option<Frame> {
        self.shared.frame.lock().unwrap().take()
    }
    fn speed(&mut self, v: f32) {
        let _ = self.tx.send(Cmd::Speed(v));
    }
    fn volume(&mut self, v: f32) {
        let _ = self.tx.send(Cmd::Volume(v));
    }
}
impl Tune for Clip {
    fn play(&mut self, on: bool) {
        let _ = self.tx.send(Cmd::Play(on));
    }
    fn volume(&mut self, v: f32) {
        let _ = self.tx.send(Cmd::Volume(v));
    }
}

/// Runs until the `Clip` is dropped, which closes the channel.
fn run(jvm: &Jvm, waker: &AndroidAppWaker, track: &Track, shared: &Arc<Shared>, rx: &mpsc::Receiver<Cmd>) -> Result<()> {
    let reader = match Extractor::open(open_track(jvm, track)?, "video/")? {
        Some(e) => {
            let n = |k: &str| e.format.i32(k);
            let (w, h, turn) = (n("width").unwrap_or(16).max(16), n("height").unwrap_or(16).max(16), n("rotation-degrees").unwrap_or(0));
            let mut reader = ImageReader::new(w, h, ImageFormat::YUV_420_888, 3)?;
            let (s, wk) = (shared.clone(), waker.clone());
            reader.set_image_listener(Box::new(move |r| {
                if let Ok(AcquireResult::Image(i)) = r.acquire_latest_image() {
                    if let Some(f) = convert(&i, turn, 1920) {
                        *s.frame.lock().unwrap() = Some(f);
                        crate::wake(&wk);
                    }
                }
            }))?;
            Some(reader)
        }
        // A song.
        None => None,
    };
    let window = reader.as_ref().map(|r| r.window()).transpose()?;
    let player = jvm.with(|env, act| {
        let p = new(env, "android/media/MediaPlayer", "()V", &[])?;
        match track {
            Track::File(f) => {
                let f = str(env, &f.to_string_lossy())?;
                call(env, &p, "setDataSource", "(Ljava/lang/String;)V", &[(&f).into()])?;
            }
            Track::Video(id) | Track::Song(id) => {
                let u = parse(env, &format!("content://media/external/{}/media/{id}", if matches!(track, Track::Song(_)) { "audio" } else { "video" }))?;
                call(env, &p, "setDataSource", "(Landroid/content/Context;Landroid/net/Uri;)V", &[act.into(), (&u).into()])?;
            }
        }
        if let Some(w) = &window {
            // SAFETY: the window belongs to `reader`, which outlives the player.
            let surf = unsafe { JObject::from_raw(w.to_surface(env.get_raw()).cast()) };
            call(env, &p, "setSurface", "(Landroid/view/Surface;)V", &[(&surf).into()])?;
        }
        call(env, &p, "setLooping", "(Z)V", &[JValue::Bool(1)])?;
        call(env, &p, "prepare", "()V", &[])?;
        Ok(env.new_global_ref(p)?)
    })?;
    let (mut playing, mut focus, mut speed) = (false, false, 1.0f32);
    let song = reader.is_none();
    loop {
        match rx.recv_timeout(Duration::from_millis(if playing { 30 } else { 60_000 })) {
            Ok(c) => jvm.quiet("video", |env, act| {
                let p = player.as_obj();
                match c {
                    Cmd::Play(on) => {
                        playing = on;
                        call(env, p, if on { "start" } else { "pause" }, "()V", &[])?;
                        if on && speed != 1.0 {
                            pace(env, p, speed)?;
                        }
                        if on && song && !focus {
                            focus = true;
                            hush(env, act)?;
                        }
                    }
                    Cmd::Speed(v) => {
                        speed = v;
                        // A paused player would start.
                        if playing {
                            pace(env, p, v)?;
                        }
                    }
                    Cmd::Volume(v) => {
                        call(env, p, "setVolume", "(FF)V", &[JValue::Float(v), JValue::Float(v)])?;
                    }
                    // Exact seeking (SEEK_CLOSEST), as when scrubbing frame by frame.
                    Cmd::Seek(ms) => {
                        call(env, p, "seekTo", "(JI)V", &[JValue::Long(ms as i64), JValue::Int(3)])?;
                    }
                    Cmd::Mute(on) => {
                        let v = JValue::Float(if on { 0.0 } else { 1.0 });
                        call(env, p, "setVolume", "(FF)V", &[v, v])?;
                        if !on && !focus {
                            // Music pauses once the sound of the video is switched on.
                            focus = true;
                            hush(env, act)?;
                        }
                    }
                }
                Ok(())
            }),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        if playing {
            if let Ok(p) = jvm.with(|env, _| Ok(call(env, player.as_obj(), "getCurrentPosition", "()I", &[])?.i()?)) {
                shared.pos.store(p.max(0) as u32, Relaxed);
            }
        }
    }
    jvm.quiet("closing video", |env, act| {
        call(env, player.as_obj(), "release", "()V", &[])?;
        if focus {
            let a = service(env, act, "audio")?;
            call(env, &a, "abandonAudioFocus", "(Landroid/media/AudioManager$OnAudioFocusChangeListener;)I", &[(&JObject::null()).into()])?;
        }
        Ok(())
    });
    Ok(())
}
/// Other apps' music pauses while ours plays.
fn hush(env: &mut Env, act: &Obj) -> Result<()> {
    let a = service(env, act, "audio")?;
    call(env, &a, "requestAudioFocus", "(Landroid/media/AudioManager$OnAudioFocusChangeListener;II)I", &[(&JObject::null()).into(), JValue::Int(3), JValue::Int(2)])?;
    Ok(())
}
/// Faster or slower without a change of pitch.
fn pace(env: &mut Env, player: &Obj, v: f32) -> Result<()> {
    let p = new(env, "android/media/PlaybackParams", "()V", &[])?;
    let p = obj(env, &p, "setSpeed", "(F)Landroid/media/PlaybackParams;", &[JValue::Float(v)])?;
    let p = obj(env, &p, "setPitch", "(F)Landroid/media/PlaybackParams;", &[JValue::Float(1.0)])?;
    call(env, player, "setPlaybackParams", "(Landroid/media/PlaybackParams;)V", &[(&p).into()])?;
    Ok(())
}

/// YUV to RGB, turned upright, at most `most` pixels on the long side.
pub fn convert(i: &Image, turn: i32, most: usize) -> Option<Frame> {
    let c = i.crop_rect().ok()?;
    let (x0, y0) = (c.left.max(0) as usize, c.top.max(0) as usize);
    let (sw, sh) = ((c.right - c.left) as usize, (c.bottom - c.top) as usize);
    if sw < 2 || sh < 2 {
        return None;
    }
    let plane = |n: i32| -> Option<(&[u8], usize, usize)> { Some((i.plane_data(n).ok()?, i.plane_row_stride(n).ok()? as usize, i.plane_pixel_stride(n).ok()? as usize)) };
    let (y, ys, yp) = plane(0)?;
    let (u, us, up) = plane(1)?;
    let (v, vs, vp) = plane(2)?;
    // Ten-bit video keeps the significant byte second.
    let hi = (yp == 2) as usize;
    let step = sw.max(sh).div_ceil(most);
    let (w, h) = (sw / step, sh / step);
    let (ow, oh) = if turn % 180 == 90 { (h, w) } else { (w, h) };
    let mut px = vec![255u8; ow * oh * 4];
    // BT.709 for HD, BT.601 below, both limited range, in 1/1024.
    let (rv, gu, gv, bu) = if sh.min(sw) >= 720 { (1836, 218, 546, 2163) } else { (1634, 401, 832, 2066) };
    let out = px.as_mut_ptr() as usize;
    let row = |r: usize| -> Option<()> {
        let sy = y0 + r * step;
        let (yl, ul, vl) = (y.get(sy * ys..)?, u.get(sy / 2 * us..)?, v.get(sy / 2 * vs..)?);
        // Where this source row lands, and which way it runs.
        let (mut o, d): (isize, isize) = match turn.rem_euclid(360) {
            90 => ((ow - 1 - r) as isize, ow as isize),
            180 => ((ow * oh - 1 - r * ow) as isize, -1),
            270 => (((oh - 1) * ow + r) as isize, -(ow as isize)),
            _ => ((r * ow) as isize, 1),
        };
        for k in 0..w {
            let sx = x0 + k * step;
            let (Some(a), Some(b), Some(e)) = (yl.get(sx * yp + hi), ul.get(sx / 2 * up + hi), vl.get(sx / 2 * vp + hi)) else { break };
            let (a, b, e) = ((*a as i32 - 16) * 1192, *b as i32 - 128, *e as i32 - 128);
            debug_assert!((o as usize) < ow * oh);
            // SAFETY: each source row writes its own `w` pixels, all inside the `ow * oh` of `px`.
            let q = unsafe { &mut *((out + o as usize * 4) as *mut [u8; 3]) };
            q[0] = ((a + rv * e) >> 10).clamp(0, 255) as u8;
            q[1] = ((a - gu * b - gv * e) >> 10).clamp(0, 255) as u8;
            q[2] = ((a + bu * b) >> 10).clamp(0, 255) as u8;
            o += d;
        }
        Some(())
    };
    let row = &row;
    let band = h.div_ceil(4);
    std::thread::scope(|s| {
        for t in 0..4 {
            s.spawn(move || (t * band..((t + 1) * band).min(h)).try_for_each(row));
        }
    });
    Some(Frame { w: ow as u32, h: oh as u32, px })
}
