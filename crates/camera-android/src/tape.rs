//! Films: the phone's own encoder fed straight by the camera (for Live Photos by [`Feeder`]), sound from the microphone, an MP4 file.
//! The encoder runs as long as the session; what it gives is written, or kept for a moment for Live Photos.
use crate::clock;
use anyhow::{Context, Result, ensure};
use camera::rig::Frame;
use droid::log;
use ndk::media::media_codec::{DequeuedInputBufferResult as In, DequeuedOutputBufferInfoResult as Out, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk::native_window::NativeWindow;
use ndk_sys as sys;
use std::collections::VecDeque;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;

#[link(name = "aaudio")]
unsafe extern "C" {}

const KEY: u32 = 1;
const CONFIG: u32 = 2;
const EOS: u32 = 4;
const RATE: i64 = 48_000;
/// Brightness, then both colours by turns.
const NV12: i32 = 21;
/// How long a Live Photo looks back, and a little more to begin on a whole picture.
const MEMORY: i64 = 4_800_000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spec {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
}
impl Spec {
    /// Bits per second: what phones of this class use for HEVC.
    fn bits(&self) -> i32 {
        let per_second = self.w as f64 * self.h as f64 * (self.fps as f64 / 30.0).powf(0.75);
        ((per_second * 5.4) as i32).clamp(4_000_000, 90_000_000)
    }
}

/// Hands the pictures of the preview to the encoder of the Live Photos. The camera must not know of
/// that encoder: with one among its outputs MediaTek's driver takes the sensor for a film, 16:9,
/// and fills only three quarters of every raw picture.
pub struct Feeder {
    codec: Arc<Codec>,
    spec: Spec,
    row: usize,
    rows: usize,
}
impl Feeder {
    pub fn give(&self, f: &Frame) {
        if (f.w, f.h) != (self.spec.w, self.spec.h) {
            return;
        }
        // No room: this one is left out, the camera does not wait.
        let Ok(In::Buffer(mut b)) = self.codec.0.dequeue_input_buffer(Duration::ZERO) else { return };
        let to = b.buffer_mut();
        // SAFETY: bytes, and all that are handed on are written first.
        let to = unsafe { std::slice::from_raw_parts_mut(to.as_mut_ptr().cast::<u8>(), to.len()) };
        let n = f.nv12(to, self.row, self.rows);
        if let Err(e) = self.codec.0.queue_input_buffer(b, 0, n, (f.time / 1000).max(0) as u64, 0) {
            log::debug!("live: {e}");
        }
    }
}

struct Codec(MediaCodec);
// SAFETY: Android's codecs may be called from any thread; each is fed and emptied by one at a time.
unsafe impl Send for Codec {}
unsafe impl Sync for Codec {}
struct Format(MediaFormat);
// SAFETY: a plain table, handed over and then only read.
unsafe impl Send for Format {}

#[derive(Clone)]
struct Sample {
    video: bool,
    key: bool,
    us: i64,
    data: Arc<[u8]>,
}

struct Mux {
    ptr: *mut sys::AMediaMuxer,
    video: usize,
    audio: Option<usize>,
    last: [i64; 2],
    _file: File,
}
// SAFETY: used by one thread at a time, behind the lock of `Sink`.
unsafe impl Send for Mux {}
impl Mux {
    fn new(file: File, video: &MediaFormat, audio: Option<&MediaFormat>, turn: i32) -> Result<Self> {
        // SAFETY: the muxer lives until `Drop`; the file stays open longer.
        unsafe {
            let ptr = sys::AMediaMuxer_new(file.as_raw_fd(), sys::OutputFormat(0));
            ensure!(!ptr.is_null(), "no muxer");
            let mut m = Mux { ptr, video: 0, audio: None, last: [-1; 2], _file: file };
            sys::AMediaMuxer_setOrientationHint(ptr, turn);
            let v = sys::AMediaMuxer_addTrack(ptr, video.as_ptr());
            ensure!(v >= 0, "video track refused ({v})");
            m.video = v as usize;
            if let Some(a) = audio {
                let a = sys::AMediaMuxer_addTrack(ptr, a.as_ptr());
                m.audio = (a >= 0).then_some(a as usize);
            }
            let r = sys::AMediaMuxer_start(ptr);
            ensure!(r.0 == 0, "muxer does not start ({})", r.0);
            Ok(m)
        }
    }
    fn write(&mut self, s: &Sample, us: i64) -> Result<()> {
        let track = if s.video { self.video } else { let Some(a) = self.audio else { return Ok(()) }; a };
        let last = &mut self.last[s.video as usize];
        // Two pictures at the same instant confuse players.
        let us = us.max(*last + 1);
        *last = us;
        let i = sys::AMediaCodecBufferInfo { offset: 0, size: s.data.len() as i32, presentationTimeUs: us, flags: s.key as u32 };
        // SAFETY: data and info live through the call.
        let r = unsafe { sys::AMediaMuxer_writeSampleData(self.ptr, track, s.data.as_ptr(), &i) };
        ensure!(r.0 == 0, "writing failed ({})", r.0);
        Ok(())
    }
    fn finish(self) -> Result<()> {
        // SAFETY: started in `new`.
        let r = unsafe { sys::AMediaMuxer_stop(self.ptr) };
        ensure!(r.0 == 0 && self.last[1] >= 0, "the film could not be closed ({})", r.0);
        Ok(())
    }
}
impl Drop for Mux {
    fn drop(&mut self) {
        // SAFETY: created in `new`, freed once.
        unsafe { sys::AMediaMuxer_delete(self.ptr) };
    }
}

/// How the times of the camera become the times of the film.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pace {
    Real,
    /// So many times slower.
    Slow(f32),
    /// Every picture counts for a thirtieth of a second.
    Lapse,
}
/// A film being written.
struct Reel {
    file: Option<File>,
    mux: Option<Mux>,
    turn: i32,
    pace: Pace,
    sound: bool,
    /// Samples that wait until both tracks are known.
    wait: Vec<Sample>,
    start: Option<i64>,
    /// Nothing after this moment.
    end: i64,
    count: i64,
    hold: bool,
    /// Time taken out by pauses, and the last moment written.
    gap: i64,
    last: i64,
    /// The next picture has to be a whole one.
    fresh: bool,
    error: Option<anyhow::Error>,
}
impl Reel {
    fn time(&mut self, s: &Sample) -> i64 {
        let us = s.us - self.start.unwrap_or(s.us) - self.gap;
        match self.pace {
            Pace::Real => us,
            Pace::Slow(k) => (us as f64 * k as f64) as i64,
            Pace::Lapse => {
                self.count += 1;
                (self.count - 1) * 1_000_000 / 30
            }
        }
    }
    fn take(&mut self, s: Sample, video: Option<&Format>, audio: Option<&Format>) {
        if self.error.is_some() || self.hold || s.us > self.end || (!s.video && !self.sound) {
            return;
        }
        if s.video && self.fresh {
            if !s.key {
                return;
            }
            self.fresh = false;
            match self.start {
                None => self.start = Some(s.us),
                // After a pause the film goes on one picture later.
                Some(a) => self.gap = s.us - a - self.last - 33_333,
            }
        }
        if self.start.is_none_or(|a| s.us - a < self.gap) || self.fresh {
            return;
        }
        if s.video {
            self.last = s.us - self.start.unwrap_or(0) - self.gap;
        }
        if self.mux.is_none() {
            let late = self.wait.last().zip(self.wait.first()).is_some_and(|(b, a)| b.us - a.us > 1_500_000);
            self.wait.push(s);
            let Some(v) = video else { return };
            if self.sound && audio.is_none() && !late {
                return;
            }
            let Some(f) = self.file.take() else { return };
            match Mux::new(f, &v.0, audio.filter(|_| self.sound).map(|a| &a.0), self.turn) {
                Ok(m) => self.mux = Some(m),
                Err(e) => {
                    self.error = Some(e);
                    return;
                }
            }
            for s in std::mem::take(&mut self.wait) {
                self.put(&s);
            }
        } else {
            self.put(&s);
        }
    }
    fn put(&mut self, s: &Sample) {
        let us = self.time(s);
        if let Some(m) = &mut self.mux
            && us >= 0
            && let Err(e) = m.write(s, us)
        {
            self.error.get_or_insert(e);
        }
    }
}

#[derive(Default)]
struct Sink {
    video: Option<Format>,
    audio: Option<Format>,
    /// The last seconds, for Live Photos.
    ring: Option<VecDeque<Sample>>,
    reel: Option<Reel>,
    /// The latest picture that came out of the encoder.
    newest: i64,
}
impl Sink {
    fn push(&mut self, s: Sample) {
        if s.video {
            self.newest = s.us;
        }
        if let Some(r) = &mut self.ring {
            r.push_back(s.clone());
            // From a whole picture on: without one the rest is worth nothing, however late the next.
            if s.key && let Some(i) = r.iter().rposition(|f| f.video && f.key && s.us - f.us > MEMORY) {
                r.drain(..i);
            }
        }
        if let Some(r) = &mut self.reel {
            r.take(s, self.video.as_ref(), self.audio.as_ref());
        }
    }
}

pub struct Tape {
    codec: Arc<Codec>,
    /// Where the camera draws; none for Live Photos.
    pub window: Option<NativeWindow>,
    pub spec: Spec,
    pub mime: &'static str,
    sink: Arc<Mutex<Sink>>,
    stop: Arc<AtomicBool>,
    drain: Option<JoinHandle<()>>,
    mic: Option<Mic>,
}
impl Tape {
    /// `live` keeps the last seconds and has sound all the time.
    pub fn new(spec: Spec, live: bool) -> Result<Self> {
        let mut last = anyhow::anyhow!("no encoder");
        for (mime, plain) in [("video/hevc", false), ("video/hevc", true), ("video/avc", false), ("video/avc", true)] {
            match Self::encoder(spec, mime, plain, live) {
                Ok((codec, window)) => {
                    let sink = Arc::new(Mutex::new(Sink { ring: live.then(VecDeque::new), ..Default::default() }));
                    let (codec, stop) = (Arc::new(Codec(codec)), Arc::new(AtomicBool::new(false)));
                    let drain = { let (c, s, q) = (codec.clone(), sink.clone(), stop.clone()); std::thread::Builder::new().name("film".into()).spawn(move || drain(&c, &s, &q))? };
                    log::info!("encoder {} {spec:?} {} Mbit/s", codec.0.name().unwrap_or_default(), spec.bits() / 1_000_000);
                    let mut t = Tape { codec, window, spec, mime, sink, stop, drain: Some(drain), mic: None };
                    if live {
                        t.listen();
                    }
                    return Ok(t);
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }
    fn encoder(s: Spec, mime: &str, plain: bool, live: bool) -> Result<(MediaCodec, Option<NativeWindow>)> {
        let c = MediaCodec::from_encoder_type(mime).with_context(|| format!("this phone cannot encode {mime}"))?;
        // Without a chip for it, HEVC is far too slow to film with.
        ensure!(mime != "video/hevc" || !c.name().is_ok_and(|n| n.starts_with("c2.android.") || n.starts_with("OMX.google.")), "no chip for {mime}");
        let mut f = MediaFormat::new();
        f.set_str("mime", mime);
        for (k, v) in [("width", s.w as i32), ("height", s.h as i32), ("color-format", if live { NV12 } else { 0x7F00_0789 }), ("bitrate", s.bits()), ("frame-rate", s.fps as i32), ("i-frame-interval", 1)] {
            f.set_i32(k, v);
        }
        if !plain {
            // Real time at this speed, no pictures that wait for later ones, ordinary colours.
            for (k, v) in [("priority", 0), ("operating-rate", s.fps as i32), ("max-bframes", 0), ("bitrate-mode", 1), ("color-standard", if live { 4 } else { 1 }), ("color-range", if live { 1 } else { 2 }), ("color-transfer", 3)] {
                f.set_i32(k, v);
            }
        }
        c.configure(&f, None, MediaCodecDirection::Encoder)?;
        let w = if live { None } else { Some(c.create_input_surface()?) };
        c.start()?;
        Ok((c, w))
    }
    /// For [`Self::new`] with `live`.
    pub fn feeder(&self) -> Feeder {
        let f = self.codec.0.input_format();
        let (row, rows) = (f.i32("stride").unwrap_or(0) as usize, f.i32("slice-height").unwrap_or(0) as usize);
        Feeder { codec: self.codec.clone(), spec: self.spec, row: row.max(self.spec.w as usize), rows: rows.max(self.spec.h as usize) }
    }
    fn listen(&mut self) {
        if self.mic.is_none() {
            self.mic = Mic::new(self.sink.clone()).inspect_err(|e| log::warn!("microphone: {e:#}")).ok();
        }
    }
    /// The next picture is a whole one, so that a film can begin there.
    pub fn whole(&self) {
        let mut f = MediaFormat::new();
        f.set_i32("request-sync", 0);
        if let Err(e) = self.codec.0.set_parameters(f) {
            log::warn!("request-sync: {e}");
        }
    }
    pub fn record(&mut self, file: File, turn: i32, pace: Pace, sound: bool) {
        let sound = sound && pace == Pace::Real;
        if sound {
            self.listen();
        }
        let sound = sound && self.mic.is_some();
        self.sink.lock().unwrap().reel = Some(Reel { file: Some(file), mux: None, turn, pace, sound, wait: vec![], start: None, end: i64::MAX, count: 0, hold: false, gap: 0, last: 0, fresh: true, error: None });
        self.whole();
    }
    pub fn pause(&self, on: bool) {
        if let Some(r) = &mut self.sink.lock().unwrap().reel {
            r.hold = on;
            r.fresh = true;
        }
        if !on {
            self.whole();
        }
    }
    pub fn trouble(&self) -> bool {
        self.sink.lock().unwrap().reel.as_ref().is_some_and(|r| r.error.is_some())
    }
    /// Ends the film. What is still on its way through the encoder gets its time, on another thread.
    pub fn end(&mut self, done: impl FnOnce(Result<()>) + Send + 'static) {
        let live = self.sink.lock().unwrap().ring.is_some();
        let end = clock::us();
        if let Some(r) = &mut self.sink.lock().unwrap().reel {
            r.end = end;
        }
        let mic = if live { None } else { self.mic.take() };
        let (sink, stop) = (self.sink.clone(), self.stop.clone());
        std::thread::spawn(move || {
            // The camera and the encoder are a few pictures behind; a slow one more.
            for i in 0..80 {
                std::thread::sleep(Duration::from_millis(50));
                if i >= 6 && sink.lock().unwrap().newest > end || stop.load(Relaxed) {
                    break;
                }
            }
            drop(mic);
            let r = sink.lock().unwrap().reel.take();
            done(match r {
                Some(Reel { error: Some(e), .. }) => Err(e),
                Some(Reel { mux: Some(m), .. }) => m.finish(),
                Some(mut r) => {
                    // So short that the sound track never came: then without it.
                    let s = sink.lock().unwrap();
                    match (r.file.take(), &s.video) {
                        (Some(f), Some(v)) if !r.wait.is_empty() => Mux::new(f, &v.0, None, r.turn).and_then(|m| {
                            r.mux = Some(m);
                            for x in std::mem::take(&mut r.wait) {
                                r.put(&x);
                            }
                            r.mux.take().context("no muxer")?.finish()
                        }),
                        _ => Err(anyhow::anyhow!("nothing was filmed")),
                    }
                }
                None => Err(anyhow::anyhow!("no film was running")),
            });
        });
    }
    /// A short film from the memory, around `at`; also says where in it `at` lies.
    pub fn cut(&self, at: i64, before: i64, after: i64, turn: i32, tmp: &Path) -> Result<(Vec<u8>, i64)> {
        let s = self.sink.lock().unwrap();
        let (ring, v) = (s.ring.as_ref().context("no memory")?, s.video.as_ref().context("no picture yet")?);
        let keys = || ring.iter().filter(|s| s.video && s.key).map(|s| s.us);
        let from = keys().filter(|k| *k <= at - before).max().or(keys().min()).context("no whole picture")?;
        ensure!(from <= at, "the memory begins too late");
        let picked: Vec<Sample> = ring.iter().filter(|s| (from..=at + after).contains(&s.us)).cloned().collect();
        let audio = s.audio.as_ref().filter(|_| picked.iter().any(|s| !s.video));
        let file = File::create(tmp)?;
        let mut m = Mux::new(file, &v.0, audio.map(|a| &a.0), turn)?;
        drop(s);
        for s in &picked {
            m.write(s, s.us - from)?;
        }
        m.finish()?;
        Ok((std::fs::read(tmp)?, at - from))
    }
}
impl Drop for Tape {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        self.mic = None;
        if let Some(d) = self.drain.take() {
            let _ = d.join();
        }
        let _ = self.codec.0.stop();
    }
}

fn drain(c: &Codec, sink: &Mutex<Sink>, stop: &AtomicBool) {
    while !stop.load(Relaxed) {
        match c.0.dequeue_output_buffer(Duration::from_millis(50)) {
            Ok(Out::Buffer(b)) => {
                let i = *b.info();
                let (off, n) = (i.offset().max(0) as usize, i.size().max(0) as usize);
                if i.flags() & CONFIG == 0 && n > 0 {
                    let data = b.buffer().get(off..off + n).unwrap_or_default().into();
                    let s = Sample { video: true, key: i.flags() & KEY != 0, us: clock::mono(i.presentation_time_us()), data };
                    sink.lock().unwrap().push(s);
                }
                if c.0.release_output_buffer(b, false).is_err() || i.flags() & EOS != 0 {
                    return;
                }
            }
            Ok(Out::OutputFormatChanged) => sink.lock().unwrap().video = Some(Format(c.0.output_format())),
            Ok(_) => {}
            Err(e) => {
                log::error!("the film encoder: {e}");
                if let Some(r) = &mut sink.lock().unwrap().reel {
                    r.error.get_or_insert(anyhow::anyhow!("{e}"));
                }
                return;
            }
        }
    }
}

/// The microphone, straight into AAC.
struct Mic {
    stop: Arc<AtomicBool>,
    th: Option<JoinHandle<()>>,
}
struct Stream(*mut sys::AAudioStream, i32);
// SAFETY: opened here, then used by the sound thread alone.
unsafe impl Send for Stream {}
impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: open until here.
        unsafe {
            sys::AAudioStream_requestStop(self.0);
            sys::AAudioStream_close(self.0);
        }
    }
}
impl Stream {
    fn open(channels: i32) -> Result<Self> {
        // SAFETY: the builder is freed on both ways out, the stream is owned by the result.
        unsafe {
            let mut b = std::ptr::null_mut();
            ensure!(sys::AAudio_createStreamBuilder(&mut b) == 0, "no sound system");
            sys::AAudioStreamBuilder_setDirection(b, sys::AAUDIO_DIRECTION_INPUT as i32);
            sys::AAudioStreamBuilder_setSampleRate(b, RATE as i32);
            sys::AAudioStreamBuilder_setChannelCount(b, channels);
            sys::AAudioStreamBuilder_setFormat(b, sys::AAUDIO_FORMAT_PCM_I16 as i32);
            sys::AAudioStreamBuilder_setInputPreset(b, sys::AAUDIO_INPUT_PRESET_CAMCORDER as i32);
            sys::AAudioStreamBuilder_setBufferCapacityInFrames(b, RATE as i32 / 2);
            let mut s = std::ptr::null_mut();
            let r = sys::AAudioStreamBuilder_openStream(b, &mut s);
            sys::AAudioStreamBuilder_delete(b);
            ensure!(r == 0 && !s.is_null(), "not available ({r})");
            let me = Stream(s, sys::AAudioStream_getChannelCount(s));
            let (rate, form) = (sys::AAudioStream_getSampleRate(s), sys::AAudioStream_getFormat(s));
            ensure!(rate as i64 == RATE && form == sys::AAUDIO_FORMAT_PCM_I16 as i32, "gives {rate} Hz, format {form}");
            let r = sys::AAudioStream_requestStart(s);
            ensure!(r == 0, "does not start ({r})");
            Ok(me)
        }
    }
    fn read(&self, to: &mut [i16]) -> Result<usize> {
        // SAFETY: room for that many frames.
        let n = unsafe { sys::AAudioStream_read(self.0, to.as_mut_ptr().cast(), to.len() as i32 / self.1, 100_000_000) };
        ensure!(n >= 0, "stopped ({n})");
        Ok(n as usize)
    }
    /// When frame number `k` was heard, in microseconds.
    fn heard(&self, k: i64) -> i64 {
        let (mut pos, mut ns) = (0, 0);
        // SAFETY: two plain outputs.
        let r = unsafe { sys::AAudioStream_getTimestamp(self.0, libc::CLOCK_MONOTONIC, &mut pos, &mut ns) };
        if r == 0 && ns > 0 { ns / 1000 + (k - pos) * 1_000_000 / RATE } else { clock::us() - 40_000 }
    }
}
impl Mic {
    fn new(sink: Arc<Mutex<Sink>>) -> Result<Self> {
        let s = Stream::open(2).or_else(|_| Stream::open(1))?;
        let c = MediaCodec::from_encoder_type("audio/mp4a-latm").context("no AAC")?;
        let mut f = MediaFormat::new();
        f.set_str("mime", "audio/mp4a-latm");
        for (k, v) in [("sample-rate", RATE as i32), ("channel-count", s.1), ("bitrate", 96_000 * s.1), ("aac-profile", 2), ("max-input-size", 16_384)] {
            f.set_i32(k, v);
        }
        c.configure(&f, None, MediaCodecDirection::Encoder)?;
        c.start()?;
        let c = Codec(c);
        let stop = Arc::new(AtomicBool::new(false));
        let quit = stop.clone();
        let th = std::thread::Builder::new().name("sound".into()).spawn(move || {
            if let Err(e) = Self::run(&s, &c, &sink, &quit) {
                log::warn!("microphone: {e:#}");
            }
            let _ = c.0.stop();
        })?;
        Ok(Mic { stop, th: Some(th) })
    }
    fn run(s: &Stream, c: &Codec, sink: &Mutex<Sink>, quit: &AtomicBool) -> Result<()> {
        let mut pcm = vec![0i16; 1024 * s.1 as usize];
        let (mut n, mut base) = (0i64, None);
        while !quit.load(Relaxed) {
            let got = s.read(&mut pcm)?;
            if got > 0 {
                // One anchor and then counting: even, and right to the sample.
                let base = *base.get_or_insert_with(|| s.heard(0));
                if let In::Buffer(mut b) = c.0.dequeue_input_buffer(Duration::from_millis(20))? {
                    let bytes = &pcm[..got * s.1 as usize];
                    let to = b.buffer_mut();
                    let len = (bytes.len() * 2).min(to.len());
                    for (o, v) in to.chunks_exact_mut(2).zip(bytes) {
                        let v = v.to_le_bytes();
                        o[0].write(v[0]);
                        o[1].write(v[1]);
                    }
                    c.0.queue_input_buffer(b, 0, len, (base + n * 1_000_000 / RATE).max(0) as u64, 0)?;
                }
                n += got as i64;
            }
            loop {
                match c.0.dequeue_output_buffer(Duration::ZERO)? {
                    Out::Buffer(b) => {
                        let i = *b.info();
                        let (off, n) = (i.offset().max(0) as usize, i.size().max(0) as usize);
                        if i.flags() & CONFIG == 0 && n > 0 {
                            let data = b.buffer().get(off..off + n).unwrap_or_default().into();
                            sink.lock().unwrap().push(Sample { video: false, key: true, us: i.presentation_time_us(), data });
                        }
                        c.0.release_output_buffer(b, false)?;
                    }
                    Out::OutputFormatChanged => sink.lock().unwrap().audio = Some(Format(c.0.output_format())),
                    _ => break,
                }
            }
        }
        Ok(())
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(t) = self.th.take() {
            let _ = t.join();
        }
    }
}
