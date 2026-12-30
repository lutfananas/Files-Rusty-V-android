//! Video: the system's MediaPlayer decodes and plays the sound, its pictures come back as pixels.
use crate::jvm::{Jvm, Obj, call, new, obj, service, sobj, str};
use android_activity::AndroidAppWaker;
use anyhow::{Result, ensure};
use jni::objects::{JObject, JValue};
use lumina::platform::{Frame, Media, Video};
use ndk::media::image_reader::{AcquireResult, Image, ImageFormat, ImageReader};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

enum Cmd {
    Play(bool),
    Seek(u32),
    Mute(bool),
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
    pub fn open(jvm: Arc<Jvm>, waker: AndroidAppWaker, m: &Media) -> Self {
        let (tx, rx) = mpsc::channel();
        let shared = Arc::new(Shared::default());
        let (s, id, dur) = (shared.clone(), m.id, m.dur);
        std::thread::spawn(move || {
            if let Err(e) = run(&jvm, &waker, id, &s, &rx) {
                log::error!("video {id}: {e}");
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
}

/// Runs until the `Clip` is dropped, which closes the channel.
fn run(jvm: &Jvm, waker: &AndroidAppWaker, id: u64, shared: &Arc<Shared>, rx: &mpsc::Receiver<Cmd>) -> Result<()> {
    let (w, h, turn) = jvm.with(|env, act| {
        let r = obj(env, act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?;
        let u = uri(env, id)?;
        let p = crate::jvm::strings(env, &["width", "height", "orientation"])?;
        let null = JObject::null();
        let c = obj(env, &r, "query", "(Landroid/net/Uri;[Ljava/lang/String;Landroid/os/Bundle;Landroid/os/CancellationSignal;)Landroid/database/Cursor;", &[(&u).into(), (&p).into(), (&null).into(), (&null).into()])?;
        ensure!(!c.is_null() && call(env, &c, "moveToFirst", "()Z", &[])?.z()?, "gone");
        let mut v = [0; 3];
        for (i, v) in v.iter_mut().enumerate() {
            *v = call(env, &c, "getInt", "(I)I", &[JValue::Int(i as i32)])?.i()?;
        }
        call(env, &c, "close", "()V", &[])?;
        Ok((v[0].max(16), v[1].max(16), v[2]))
    })?;
    let mut reader = ImageReader::new(w, h, ImageFormat::YUV_420_888, 3)?;
    let (s, wk) = (shared.clone(), waker.clone());
    reader.set_image_listener(Box::new(move |r| {
        if let Ok(AcquireResult::Image(i)) = r.acquire_latest_image() {
            if let Some(f) = convert(&i, turn) {
                *s.frame.lock().unwrap() = Some(f);
                crate::wake(&wk);
            }
        }
    }))?;
    let window = reader.window()?;
    let player = jvm.with(|env, act| {
        let p = new(env, "android/media/MediaPlayer", "()V", &[])?;
        let u = uri(env, id)?;
        call(env, &p, "setDataSource", "(Landroid/content/Context;Landroid/net/Uri;)V", &[act.into(), (&u).into()])?;
        // SAFETY: the window belongs to `reader`, which outlives the player.
        let surf = unsafe { JObject::from_raw(window.to_surface(env.get_raw()).cast()) };
        call(env, &p, "setSurface", "(Landroid/view/Surface;)V", &[(&surf).into()])?;
        call(env, &p, "setLooping", "(Z)V", &[JValue::Bool(1)])?;
        call(env, &p, "prepare", "()V", &[])?;
        Ok(env.new_global_ref(p)?)
    })?;
    let (mut playing, mut focus) = (false, false);
    loop {
        match rx.recv_timeout(Duration::from_millis(if playing { 30 } else { 60_000 })) {
            Ok(c) => jvm.quiet("video", |env, act| {
                let p = player.as_obj();
                match c {
                    Cmd::Play(on) => {
                        playing = on;
                        call(env, p, if on { "start" } else { "pause" }, "()V", &[])?;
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
                            let a = service(env, act, "audio")?;
                            call(env, &a, "requestAudioFocus", "(Landroid/media/AudioManager$OnAudioFocusChangeListener;II)I", &[(&JObject::null()).into(), JValue::Int(3), JValue::Int(2)])?;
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
fn uri<'a>(env: &mut crate::jvm::Env<'a>, id: u64) -> Result<Obj<'a>> {
    let s = str(env, &format!("content://media/external/video/media/{id}"))?;
    sobj(env, "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])
}

/// YUV to RGB, turned upright, at most 1080p.
fn convert(i: &Image, turn: i32) -> Option<Frame> {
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
    let step = sw.max(sh).div_ceil(1920);
    let (w, h) = (sw / step, sh / step);
    let (ow, oh) = if turn % 180 == 90 { (h, w) } else { (w, h) };
    let mut px = vec![255u8; ow * oh * 4];
    // BT.709 for HD, BT.601 below, both limited range, in 1/1024.
    let (rv, gu, gv, bu) = if sh.min(sw) >= 720 { (1836, 218, 546, 2163) } else { (1634, 401, 832, 2066) };
    for r in 0..h {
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
            let q = &mut px[o as usize * 4..o as usize * 4 + 3];
            q[0] = ((a + rv * e) >> 10).clamp(0, 255) as u8;
            q[1] = ((a - gu * b - gv * e) >> 10).clamp(0, 255) as u8;
            q[2] = ((a + bu * b) >> 10).clamp(0, 255) as u8;
            o += d;
        }
    }
    Some(Frame { w: ow as u32, h: oh as u32, px })
}
