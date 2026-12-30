//! Reading and writing videos with the phone's own codecs.
use crate::jvm::{Env, Jvm, Obj, call, new, obj, sobj, str};
use crate::system::{clear, insert_row, open_fd, parse, publish, resolver};
use crate::video::convert;
use anyhow::{Context, Result, anyhow, ensure};
use jni::objects::{GlobalRef, JByteBuffer, JObject, JObjectArray, JValue};
use lumina::gfx::Image;
use lumina::movie::Convert;
use lumina::platform::{Frame, Frames, Movie, MovieSpec, Sound, Track};
use ndk::media::image_reader::{AcquireResult, ImageFormat, ImageReader};
use ndk::media::media_codec::{DequeuedInputBufferResult as In, DequeuedOutputBufferInfoResult as Out, MediaCodec, MediaCodecDirection};
use ndk::media::media_format::MediaFormat;
use ndk_sys as sys;
use std::fs::File;
use std::os::fd::AsRawFd;
use std::ptr::NonNull;
use std::sync::Arc;
use std::time::{Duration, Instant};

const EOS: u32 = 4;
/// A codec that stays silent this long will not come back.
const PATIENCE: Duration = Duration::from_secs(25);
const VIDEOS: &str = "content://media/external/video/media";
const SONGS: &str = "content://media/external/audio/media";

pub fn open_track(jvm: &Jvm, t: &Track) -> Result<File> {
    let uri = match t {
        Track::Video(id) => format!("{VIDEOS}/{id}"),
        Track::Song(id) => format!("{SONGS}/{id}"),
        Track::File(p) => return Ok(File::open(p)?),
    };
    jvm.with(|env, act| {
        let u = parse(env, &uri)?;
        open_fd(env, act, &u, "r")
    })
}

/// One track of a file, sample by sample.
pub struct Extractor {
    ex: NonNull<sys::AMediaExtractor>,
    pub format: MediaFormat,
    pub mime: String,
    ended: bool,
    _file: File,
}
// SAFETY: an extractor may be used from any thread, one at a time.
unsafe impl Send for Extractor {}
impl Extractor {
    /// `None` when the file has no track of that kind ("video/", "audio/").
    pub fn open(file: File, kind: &str) -> Result<Option<Self>> {
        let len = file.metadata()?.len() as i64;
        // SAFETY: the extractor is freed by `Drop`, also on the early returns below.
        unsafe {
            let ex = NonNull::new(sys::AMediaExtractor_new()).context("no extractor")?;
            let mut me = Extractor { ex, format: MediaFormat::new(), mime: String::new(), ended: false, _file: file };
            let r = sys::AMediaExtractor_setDataSourceFd(ex.as_ptr(), me._file.as_raw_fd(), 0, len);
            ensure!(r.0 == 0, "unreadable file ({})", r.0);
            for i in 0..sys::AMediaExtractor_getTrackCount(ex.as_ptr()) {
                let Some(f) = NonNull::new(sys::AMediaExtractor_getTrackFormat(ex.as_ptr(), i)) else { continue };
                let mut f = MediaFormat::from_ptr(f);
                let mime = f.str("mime").unwrap_or_default().to_owned();
                if mime.starts_with(kind) {
                    sys::AMediaExtractor_selectTrack(ex.as_ptr(), i);
                    (me.format, me.mime) = (f, mime);
                    return Ok(Some(me));
                }
            }
        }
        Ok(None)
    }
    /// To the last point before `us` where decoding can start.
    fn seek(&mut self, us: i64) {
        // SAFETY: plain call on a live extractor.
        unsafe { sys::AMediaExtractor_seekTo(self.ex.as_ptr(), us, sys::SeekMode(0)) };
        self.ended = false;
    }
    /// Hands as much to the decoder as it takes.
    fn feed(&mut self, codec: &MediaCodec) -> Result<()> {
        while !self.ended {
            let In::Buffer(mut b) = codec.dequeue_input_buffer(Duration::ZERO)? else { return Ok(()) };
            let to = b.buffer_mut();
            // SAFETY: the extractor writes at most `len` bytes into the codec's own buffer.
            let (n, t) = unsafe { (sys::AMediaExtractor_readSampleData(self.ex.as_ptr(), to.as_mut_ptr().cast(), to.len()), sys::AMediaExtractor_getSampleTime(self.ex.as_ptr())) };
            if n < 0 {
                self.ended = true;
                codec.queue_input_buffer(b, 0, 0, 0, EOS)?;
            } else {
                codec.queue_input_buffer(b, 0, n as usize, t.max(0) as u64, 0)?;
                // SAFETY: as above.
                unsafe { sys::AMediaExtractor_advance(self.ex.as_ptr()) };
            }
        }
        Ok(())
    }
}
impl Drop for Extractor {
    fn drop(&mut self) {
        // SAFETY: created in `open`, freed once.
        unsafe { sys::AMediaExtractor_delete(self.ex.as_ptr()) };
    }
}

/// Decodes onto an image reader, which copes with every layout a phone's decoder may use.
pub struct Reel {
    codec: MediaCodec,
    reader: ImageReader,
    ex: Extractor,
    from: i64,
    turn: i32,
    most: usize,
    rate: f32,
    first: Option<(i64, Frame)>,
    ended: bool,
}
/// The phone's decoder, or with `plain` the one that comes with Android: slower, but it works
/// where a phone's own one refuses.
pub fn decoder(mime: &str, plain: bool) -> Result<MediaCodec> {
    let c = if plain {
        MediaCodec::from_codec_name(match mime {
            "video/avc" => "c2.android.avc.decoder",
            "video/hevc" => "c2.android.hevc.decoder",
            "video/x-vnd.on2.vp9" => "c2.android.vp9.decoder",
            "video/x-vnd.on2.vp8" => "c2.android.vp8.decoder",
            "video/av01" => "c2.android.av1-dav1d.decoder",
            "video/mp4v-es" => "c2.android.mpeg4.decoder",
            "video/3gpp" => "c2.android.h263.decoder",
            _ => "none",
        })
    } else {
        MediaCodec::from_decoder_type(mime)
    };
    c.with_context(|| format!("this phone cannot decode {mime}"))
}
// SAFETY: codec and reader are thread-safe objects of the media framework.
unsafe impl Send for Reel {}
pub fn frames(file: File, ms: u32, most: u32) -> Result<Reel> {
    // Whether a decoder works is only certain once it has given a picture.
    let begin = |f: File, plain: bool| -> Result<Reel> {
        let mut r = open_reel(f, ms, most, plain)?;
        r.first = r.pull()?;
        Ok(r)
    };
    begin(file.try_clone()?, false).or_else(|e| {
        log::warn!("the phone's decoder: {e:#}");
        begin(file, true)
    })
}
fn open_reel(file: File, ms: u32, most: u32, plain: bool) -> Result<Reel> {
    let mut ex = Extractor::open(file, "video/")?.context("no pictures in this file")?;
    let (w, h) = (ex.format.i32("width").unwrap_or(16), ex.format.i32("height").unwrap_or(16));
    let reader = ImageReader::new(w.max(16), h.max(16), ImageFormat::YUV_420_888, 3)?;
    let codec = decoder(&ex.mime, plain)?;
    // Bright HDR footage is brought into the ordinary range where the decoder can.
    ex.format.set_i32("color-transfer-request", 3);
    codec.configure(&ex.format, Some(&reader.window()?), MediaCodecDirection::Decoder)?;
    codec.start()?;
    let from = ms as i64 * 1000;
    ex.seek(from);
    let rate = ex.format.i32("frame-rate").map(|v| v as f32).or(ex.format.f32("frame-rate")).filter(|v| *v > 1.0).unwrap_or(30.0);
    Ok(Reel { codec, reader, from, turn: ex.format.i32("rotation-degrees").unwrap_or(0), most: most as usize, rate, ex, first: None, ended: false })
}
impl Frames for Reel {
    fn rate(&self) -> f32 {
        self.rate
    }
    fn next(&mut self) -> Result<Option<(i64, Frame)>> {
        match self.first.take() {
            Some(f) => Ok(Some(f)),
            None => self.pull(),
        }
    }
}
impl Reel {
    fn pull(&mut self) -> Result<Option<(i64, Frame)>> {
        let mut since = Instant::now();
        while !self.ended {
            self.ex.feed(&self.codec)?;
            match self.codec.dequeue_output_buffer(Duration::from_millis(10))? {
                Out::Buffer(b) => {
                    since = Instant::now();
                    let i = b.info();
                    let (t, end) = (i.presentation_time_us(), i.flags() & EOS != 0);
                    self.ended = end;
                    let show = t >= self.from && (i.size() > 0 || !end);
                    self.codec.release_output_buffer(b, show)?;
                    if show {
                        return Ok(Some((t, self.take()?)));
                    }
                }
                _ => ensure!(since.elapsed() < PATIENCE, "the decoder stopped answering"),
            }
        }
        Ok(None)
    }
    fn take(&self) -> Result<Frame> {
        let t = Instant::now();
        loop {
            if let AcquireResult::Image(i) = self.reader.acquire_next_image()? {
                return convert(&i, self.turn, self.most).context("unusual picture layout");
            }
            ensure!(t.elapsed() < PATIENCE, "the decoder gave no picture");
            std::thread::sleep(Duration::from_micros(500));
        }
    }
}
impl Drop for Reel {
    fn drop(&mut self) {
        let _ = self.codec.stop();
    }
}

pub struct Pcm {
    codec: MediaCodec,
    ex: Extractor,
    rate: u32,
    ch: usize,
    float: bool,
    from: i64,
    first: Option<Vec<i16>>,
    /// Unusual rates and surround sound become 48 kHz stereo.
    conv: Option<Convert>,
    ended: bool,
}
// SAFETY: see `Reel`.
unsafe impl Send for Pcm {}
pub fn sound(file: File, ms: u32) -> Result<Option<Pcm>> {
    let Some(mut ex) = Extractor::open(file, "audio/")? else { return Ok(None) };
    let codec = MediaCodec::from_decoder_type(&ex.mime).with_context(|| format!("this phone cannot decode {}", ex.mime))?;
    codec.configure(&ex.format, None, MediaCodecDirection::Decoder)?;
    codec.start()?;
    let from = ms as i64 * 1000;
    ex.seek(from);
    let (rate, ch) = (ex.format.i32("sample-rate").unwrap_or(48_000) as u32, ex.format.i32("channel-count").unwrap_or(2) as usize);
    let mut p = Pcm { codec, ex, rate, ch, float: false, from, first: None, conv: None, ended: false };
    // What really comes out is only known with the first piece.
    p.first = p.pull()?;
    if p.rate > 48_000 || p.ch > 2 {
        p.conv = Some(Convert::new((p.rate, p.ch), (48_000, 2)));
        p.first = p.first.take().map(|v| p.converted(v));
    }
    Ok(Some(p))
}
impl Pcm {
    fn converted(&mut self, v: Vec<i16>) -> Vec<i16> {
        let Some(c) = &mut self.conv else { return v };
        let mut out = vec![];
        c.push(&v, &mut out);
        out
    }
    fn pull(&mut self) -> Result<Option<Vec<i16>>> {
        let mut since = Instant::now();
        while !self.ended {
            self.ex.feed(&self.codec)?;
            match self.codec.dequeue_output_buffer(Duration::from_millis(10))? {
                Out::Buffer(b) => {
                    since = Instant::now();
                    let i = b.info();
                    let (t, off, n) = (i.presentation_time_us(), i.offset() as usize, i.size() as usize);
                    self.ended = i.flags() & EOS != 0;
                    let raw = b.buffer().get(off..off + n).unwrap_or_default();
                    let mut v: Vec<i16> = if self.float {
                        raw.chunks_exact(4).map(|c| (f32::from_le_bytes([c[0], c[1], c[2], c[3]]) * 32767.0) as i16).collect()
                    } else {
                        raw.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()
                    };
                    self.codec.release_output_buffer(b, false)?;
                    if t < self.from {
                        let skip = ((self.from - t) as f64 * 1e-6 * self.rate as f64) as usize * self.ch;
                        v.drain(..skip.min(v.len()));
                    }
                    if !v.is_empty() {
                        return Ok(Some(v));
                    }
                }
                Out::OutputFormatChanged => {
                    let f = self.codec.output_format();
                    self.rate = f.i32("sample-rate").unwrap_or(self.rate as i32) as u32;
                    self.ch = f.i32("channel-count").unwrap_or(self.ch as i32).max(1) as usize;
                    self.float = f.i32("pcm-encoding") == Some(4);
                }
                _ => ensure!(since.elapsed() < PATIENCE, "the sound decoder stopped answering"),
            }
        }
        Ok(None)
    }
}
impl Sound for Pcm {
    fn rate(&self) -> u32 {
        if self.conv.is_some() { 48_000 } else { self.rate }
    }
    fn channels(&self) -> usize {
        if self.conv.is_some() { 2 } else { self.ch }
    }
    fn next(&mut self) -> Result<Option<Vec<i16>>> {
        if let Some(v) = self.first.take() {
            return Ok(Some(v));
        }
        Ok(self.pull()?.map(|v| self.converted(v)))
    }
}
impl Drop for Pcm {
    fn drop(&mut self) {
        let _ = self.codec.stop();
    }
}

// ------------------------------------------------------------------------- writing
struct Enc {
    codec: GlobalRef,
    track: i32,
    ended: bool,
}
struct Sample {
    video: bool,
    data: Vec<u8>,
    us: i64,
    flags: i32,
}
/// H.264 or HEVC with AAC in an MP4 file. The encoders are used through Java's classes, the
/// only ones that tell where in a buffer the pixels have to go.
pub struct Writer {
    jvm: Arc<Jvm>,
    spec: MovieSpec,
    video: Enc,
    audio: Option<Enc>,
    info: GlobalRef,
    muxer: GlobalRef,
    /// The item in the library and its open file; `None` when it goes into a file of our own.
    row: Option<(GlobalRef, GlobalRef)>,
    running: bool,
    /// Encoded before the file could start: all tracks have to be known first.
    waiting: Vec<Sample>,
    pcm: Vec<i16>,
    given: u64,
    last: i64,
    done: bool,
}
fn release(env: &mut Env, o: &Obj) {
    let _ = call(env, o, "release", "()V", &[]);
    clear(env);
}
fn put_int(env: &mut Env, f: &Obj, k: &str, v: i32) -> Result<()> {
    let k = str(env, k)?;
    call(env, f, "setInteger", "(Ljava/lang/String;I)V", &[(&k).into(), JValue::Int(v)])?;
    Ok(())
}
fn encoder<'a>(env: &mut Env<'a>, mime: &str, f: &Obj) -> Result<Obj<'a>> {
    let m = str(env, mime)?;
    let c = sobj(env, "android/media/MediaCodec", "createEncoderByType", "(Ljava/lang/String;)Landroid/media/MediaCodec;", &[(&m).into()])?;
    let r = call(env, &c, "configure", "(Landroid/media/MediaFormat;Landroid/view/Surface;Landroid/media/MediaCrypto;I)V", &[f.into(), (&JObject::null()).into(), (&JObject::null()).into(), JValue::Int(1)]).and_then(|_| call(env, &c, "start", "()V", &[]));
    if let Err(e) = r {
        clear(env);
        release(env, &c);
        return Err(e);
    }
    Ok(c)
}
fn video_encoder<'a>(env: &mut Env<'a>, s: &MovieSpec) -> Result<Obj<'a>> {
    let area = s.w as f32 * s.h as f32 * s.fps;
    // HEVC saves half the room on large pictures; not every phone encodes it.
    let kinds: &[(&str, f32)] = if s.w.max(s.h) > 1920 { &[("video/hevc", 0.08), ("video/avc", 0.13)] } else { &[("video/avc", 0.17)] };
    let mut last = anyhow!("no encoder");
    for (mime, bits) in kinds {
        let m = str(env, mime)?;
        let f = sobj(env, "android/media/MediaFormat", "createVideoFormat", "(Ljava/lang/String;II)Landroid/media/MediaFormat;", &[(&m).into(), JValue::Int(s.w as i32), JValue::Int(s.h as i32)])?;
        let hd = s.w.min(s.h) >= 720;
        // Flexible 4:2:0, a key frame per second, BT.709 or BT.601 in limited range.
        for (k, v) in [("color-format", 0x7F42_0888), ("bitrate", (area * bits).clamp(1.2e6, 6.0e7) as i32), ("frame-rate", s.fps.round() as i32), ("i-frame-interval", 1), ("color-standard", if hd { 1 } else { 4 }), ("color-range", 2), ("color-transfer", 3)] {
            put_int(env, &f, k, v)?;
        }
        match encoder(env, mime, &f) {
            Ok(c) => return Ok(c),
            Err(e) => last = e,
        }
    }
    Err(last)
}
fn audio_encoder<'a>(env: &mut Env<'a>, rate: u32, ch: usize) -> Result<Obj<'a>> {
    let mime = "audio/mp4a-latm";
    let m = str(env, mime)?;
    let f = sobj(env, "android/media/MediaFormat", "createAudioFormat", "(Ljava/lang/String;II)Landroid/media/MediaFormat;", &[(&m).into(), JValue::Int(rate as i32), JValue::Int(ch as i32)])?;
    for (k, v) in [("aac-profile", 2), ("bitrate", 96_000 * ch as i32), ("max-input-size", 16_384)] {
        put_int(env, &f, k, v)?;
    }
    encoder(env, mime, &f)
}

impl Writer {
    pub fn new(jvm: Arc<Jvm>, spec: &MovieSpec) -> Result<Self> {
        let j = jvm.clone();
        let (video, audio) = jvm.with(|env, _| {
            let v = video_encoder(env, spec)?;
            let a = match spec.sound.map(|(r, c)| audio_encoder(env, r, c)).transpose() {
                Ok(a) => a,
                Err(e) => {
                    release(env, &v);
                    return Err(e);
                }
            };
            Ok((env.new_global_ref(v)?, a.map(|a| env.new_global_ref(a)).transpose()?))
        })?;
        let rest = jvm.with(|env, act| {
            if let Some(to) = &spec.to {
                let p = str(env, to.to_str().context("odd path")?)?;
                let m = new(env, "android/media/MediaMuxer", "(Ljava/lang/String;I)V", &[(&p).into(), JValue::Int(0)])?;
                let i = new(env, "android/media/MediaCodec$BufferInfo", "()V", &[])?;
                return Ok((env.new_global_ref(m)?, env.new_global_ref(i)?, None));
            }
            let u = insert_row(env, act, true, &spec.name, "video/mp4", spec.taken)?;
            let made = (|| -> Result<(GlobalRef, GlobalRef, GlobalRef)> {
                let r = resolver(env, act)?;
                let mode = str(env, "rw")?;
                let p = obj(env, &r, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[(&u).into(), (&mode).into()])?;
                let fd = obj(env, &p, "getFileDescriptor", "()Ljava/io/FileDescriptor;", &[])?;
                let m = new(env, "android/media/MediaMuxer", "(Ljava/io/FileDescriptor;I)V", &[(&fd).into(), JValue::Int(0)])?;
                if let Some((lat, lon)) = spec.geo {
                    call(env, &m, "setLocation", "(FF)V", &[JValue::Float(lat), JValue::Float(lon)])?;
                }
                let i = new(env, "android/media/MediaCodec$BufferInfo", "()V", &[])?;
                Ok((env.new_global_ref(m)?, env.new_global_ref(p)?, env.new_global_ref(i)?))
            })();
            if made.is_err() {
                clear(env);
                discard(env, act, &u);
            }
            let (m, p, i) = made?;
            Ok((m, i, Some((env.new_global_ref(&u)?, p))))
        });
        let (muxer, info, row) = match rest {
            Ok(r) => r,
            Err(e) => {
                j.quiet("encoders", |env, _| {
                    release(env, video.as_obj());
                    audio.iter().for_each(|a| release(env, a.as_obj()));
                    Ok(())
                });
                return Err(e);
            }
        };
        let enc = |codec| Enc { codec, track: -1, ended: false };
        Ok(Writer { jvm: j, spec: spec.clone(), video: enc(video), audio: audio.map(enc), info, muxer, row, running: false, waiting: vec![], pcm: vec![], given: 0, last: 0, done: false })
    }
    fn write(&self, env: &mut Env, mut s: Sample) -> Result<()> {
        let track = if s.video { self.video.track } else { self.audio.as_ref().map_or(-1, |a| a.track) };
        // SAFETY: `s.data` outlives the call; the muxer copies it.
        let b = unsafe { env.new_direct_byte_buffer(s.data.as_mut_ptr(), s.data.len()) }?;
        let i = self.info.as_obj();
        call(env, i, "set", "(IIJI)V", &[JValue::Int(0), JValue::Int(s.data.len() as i32), JValue::Long(s.us), JValue::Int(s.flags)])?;
        call(env, self.muxer.as_obj(), "writeSampleData", "(ILjava/nio/ByteBuffer;Landroid/media/MediaCodec$BufferInfo;)V", &[JValue::Int(track), (&b).into(), i.into()])?;
        Ok(())
    }
    /// Moves what the encoder has finished into the file. False when nothing was there.
    fn drain(&mut self, video: bool, wait_us: i64) -> Result<bool> {
        let Some(enc) = (if video { Some(&self.video) } else { self.audio.as_ref() }) else { return Ok(false) };
        if enc.ended {
            return Ok(false);
        }
        let (codec, jvm) = (enc.codec.clone(), self.jvm.clone());
        jvm.with(|env, _| {
            let c = codec.as_obj();
            let i = call(env, c, "dequeueOutputBuffer", "(Landroid/media/MediaCodec$BufferInfo;J)I", &[self.info.as_obj().into(), JValue::Long(wait_us)])?.i()?;
            if i == -2 {
                let f = obj(env, c, "getOutputFormat", "()Landroid/media/MediaFormat;", &[])?;
                let t = call(env, self.muxer.as_obj(), "addTrack", "(Landroid/media/MediaFormat;)I", &[(&f).into()])?.i()?;
                if video { self.video.track = t } else if let Some(a) = &mut self.audio { a.track = t }
                if self.video.track >= 0 && self.audio.as_ref().is_none_or(|a| a.track >= 0) {
                    call(env, self.muxer.as_obj(), "start", "()V", &[])?;
                    self.running = true;
                    for s in std::mem::take(&mut self.waiting) {
                        env.with_local_frame(8, |env| self.write(env, s))?;
                    }
                }
                return Ok(true);
            }
            if i < 0 {
                return Ok(i == -3);
            }
            let info = self.info.as_obj();
            let (off, size, flags) = (env.get_field(info, "offset", "I")?.i()?, env.get_field(info, "size", "I")?.i()?, env.get_field(info, "flags", "I")?.i()?);
            let us = env.get_field(info, "presentationTimeUs", "J")?.j()?;
            // Flag 2: codec settings, which the format already told the file.
            if size > 0 && flags & 2 == 0 {
                let b: JByteBuffer = obj(env, c, "getOutputBuffer", "(I)Ljava/nio/ByteBuffer;", &[JValue::Int(i)])?.into();
                let (p, cap) = (env.get_direct_buffer_address(&b)?, env.get_direct_buffer_capacity(&b)?);
                ensure!(off >= 0 && (off + size) as usize <= cap, "bad output buffer");
                // SAFETY: checked against the buffer's capacity.
                let data = unsafe { std::slice::from_raw_parts(p.add(off as usize), size as usize) }.to_vec();
                let s = Sample { video, data, us, flags };
                if self.running { self.write(env, s)? } else { self.waiting.push(s) }
            }
            call(env, c, "releaseOutputBuffer", "(IZ)V", &[JValue::Int(i), JValue::Bool(0)])?;
            if flags & EOS as i32 != 0 {
                if video { self.video.ended = true } else if let Some(a) = &mut self.audio { a.ended = true }
            }
            Ok(true)
        })
    }
    /// A free input buffer of the encoder.
    fn input(&mut self, video: bool) -> Result<i32> {
        let t = Instant::now();
        loop {
            while self.drain(video, 0)? {}
            let c = if video { &self.video } else { self.audio.as_ref().context("no sound track")? }.codec.clone();
            let i = self.jvm.with(|env, _| Ok(call(env, c.as_obj(), "dequeueInputBuffer", "(J)I", &[JValue::Long(8000)])?.i()?))?;
            if i >= 0 {
                return Ok(i);
            }
            ensure!(t.elapsed() < PATIENCE, "the encoder stopped answering");
        }
    }
    fn queue(&self, video: bool, i: i32, size: usize, us: i64, flags: u32) -> Result<()> {
        let c = if video { &self.video } else { self.audio.as_ref().context("no sound track")? }.codec.clone();
        self.jvm.with(|env, _| {
            call(env, c.as_obj(), "queueInputBuffer", "(IIIJI)V", &[JValue::Int(i), JValue::Int(0), JValue::Int(size as i32), JValue::Long(us), JValue::Int(flags as i32)])?;
            Ok(())
        })
    }
    fn push_pcm(&mut self, all: bool) -> Result<()> {
        let Some((rate, ch)) = self.spec.sound else { return Ok(()) };
        let want = 1024 * ch;
        while self.pcm.len() >= want || (all && !self.pcm.is_empty()) {
            let i = self.input(false)?;
            let c = self.audio.as_ref().context("no sound track")?.codec.clone();
            let n = self.jvm.with(|env, _| {
                let b: JByteBuffer = obj(env, c.as_obj(), "getInputBuffer", "(I)Ljava/nio/ByteBuffer;", &[JValue::Int(i)])?.into();
                let (p, cap) = (env.get_direct_buffer_address(&b)?, env.get_direct_buffer_capacity(&b)?);
                let n = (cap / 2 / ch * ch).min(self.pcm.len());
                // SAFETY: `n` samples fit both sides; the platform is little-endian like the format.
                unsafe { std::ptr::copy_nonoverlapping(self.pcm.as_ptr().cast::<u8>(), p, n * 2) };
                Ok(n)
            })?;
            ensure!(n > 0, "the sound encoder takes nothing");
            let us = (self.given * 1_000_000 / rate as u64) as i64;
            self.queue(false, i, n * 2, us, 0)?;
            self.given += (n / ch) as u64;
            self.pcm.drain(..n);
        }
        Ok(())
    }
}
fn discard(env: &mut Env, act: &Obj, u: &Obj) {
    if let Ok(r) = resolver(env, act) {
        let _ = call(env, &r, "delete", "(Landroid/net/Uri;Landroid/os/Bundle;)I", &[u.into(), (&JObject::null()).into()]);
    }
    clear(env);
}

impl Movie for Writer {
    fn picture(&mut self, us: i64, f: &Image) -> Result<()> {
        ensure!((f.w, f.h) == (self.spec.w, self.spec.h), "wrong size");
        let i = self.input(true)?;
        let c = self.video.codec.clone();
        self.jvm.with(|env, _| {
            let img = obj(env, c.as_obj(), "getInputImage", "(I)Landroid/media/Image;", &[JValue::Int(i)])?;
            ensure!(!img.is_null(), "the encoder hides its buffers");
            let planes: JObjectArray = obj(env, &img, "getPlanes", "()[Landroid/media/Image$Plane;", &[])?.into();
            let mut p = vec![];
            for k in 0..3 {
                let o = env.get_object_array_element(&planes, k)?;
                let b: JByteBuffer = obj(env, &o, "getBuffer", "()Ljava/nio/ByteBuffer;", &[])?.into();
                let (row, px) = (call(env, &o, "getRowStride", "()I", &[])?.i()? as usize, call(env, &o, "getPixelStride", "()I", &[])?.i()? as usize);
                p.push(Plane { at: env.get_direct_buffer_address(&b)? as usize, len: env.get_direct_buffer_capacity(&b)?, row, px });
            }
            fill(f, &p)
        })?;
        self.last = us;
        self.queue(true, i, (f.w * f.h * 3 / 2) as usize, us, 0)
    }
    fn sound(&mut self, pcm: &[i16]) -> Result<()> {
        self.pcm.extend_from_slice(pcm);
        self.push_pcm(false)
    }
    fn finish(mut self: Box<Self>) -> Result<u64> {
        self.push_pcm(true)?;
        for video in [true, false] {
            if video || self.audio.is_some() {
                let i = self.input(video)?;
                self.queue(video, i, 0, self.last + 1, EOS)?;
            }
        }
        let mut since = Instant::now();
        while !(self.video.ended && self.audio.as_ref().is_none_or(|a| a.ended)) {
            if self.drain(true, 5000)? | self.drain(false, 5000)? {
                since = Instant::now();
            }
            ensure!(since.elapsed() < PATIENCE, "the encoder did not finish");
        }
        ensure!(self.running, "nothing was recorded");
        let jvm = self.jvm.clone();
        let id = jvm.with(|env, act| {
            call(env, self.muxer.as_obj(), "stop", "()V", &[])?;
            // The file remembers when the original was taken.
            let file = match (&self.row, &self.spec.to) {
                (Some(r), _) => open_fd(env, act, r.0.as_obj(), "rw"),
                (_, Some(p)) => std::fs::File::options().read(true).write(true).open(p).map_err(Into::into),
                _ => Err(anyhow!("nowhere")),
            };
            match file.and_then(|mut f| lumina::movie::set_date(&mut f, self.spec.taken)) {
                Ok(true) => {}
                r => {
                    clear(env);
                    log::warn!("date of the new video: {r:?}");
                }
            }
            self.row.as_ref().map_or(Ok(0), |r| publish(env, act, r.0.as_obj()))
        })?;
        self.done = true;
        Ok(id)
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        self.jvm.quiet("closing the encoder", |env, act| {
            for o in [Some(&self.video.codec), self.audio.as_ref().map(|a| &a.codec), Some(&self.muxer)].into_iter().flatten() {
                release(env, o.as_obj());
            }
            if let Some((uri, pfd)) = &self.row {
                let _ = call(env, pfd.as_obj(), "close", "()V", &[]);
                clear(env);
                if !self.done {
                    discard(env, act, uri.as_obj());
                }
            } else if let Some(p) = self.spec.to.as_ref().filter(|_| !self.done) {
                let _ = std::fs::remove_file(p);
            }
            Ok(())
        });
    }
}

#[derive(Clone, Copy)]
struct Plane {
    at: usize,
    len: usize,
    row: usize,
    px: usize,
}
/// RGB into the encoder's planes, colour averaged over 2×2 pixels, four rows of cores at a time.
fn fill(f: &Image, p: &[Plane]) -> Result<()> {
    let (w, h) = (f.w as usize, f.h as usize);
    for (k, q) in p.iter().enumerate() {
        let (pw, ph) = if k == 0 { (w, h) } else { (w / 2, h / 2) };
        ensure!(q.px > 0 && q.row * (ph - 1) + q.px * (pw - 1) < q.len, "the encoder's buffer is too small");
    }
    let c: [[i32; 3]; 3] = if w.min(h) >= 720 { [[187, 629, 63], [-103, -347, 450], [450, -409, -41]] } else { [[263, 516, 100], [-152, -298, 450], [450, -377, -73]] };
    let band = (h / 2).div_ceil(4) * 2;
    std::thread::scope(|s| {
        for t in 0..4 {
            s.spawn(move || {
                for y in (t * band..((t + 1) * band).min(h)).step_by(2) {
                    let rows = [&f.px[y * w * 4..(y + 1) * w * 4], &f.px[(y + 1) * w * 4..(y + 2) * w * 4]];
                    for x in (0..w).step_by(2) {
                        let mut sum = [0i32; 3];
                        for (dy, row) in rows.iter().enumerate() {
                            for dx in 0..2 {
                                let q = &row[(x + dx) * 4..(x + dx) * 4 + 3];
                                let v = [q[0] as i32, q[1] as i32, q[2] as i32];
                                (0..3).for_each(|i| sum[i] += v[i]);
                                let l = (c[0][0] * v[0] + c[0][1] * v[1] + c[0][2] * v[2] + 512 >> 10) + 16;
                                // SAFETY: inside the plane as checked above, and every byte belongs to one thread.
                                unsafe { *((p[0].at + (y + dy) * p[0].row + (x + dx) * p[0].px) as *mut u8) = l as u8 };
                            }
                        }
                        for k in 1..3 {
                            let v = (c[k][0] * sum[0] + c[k][1] * sum[1] + c[k][2] * sum[2] + 2048 >> 12) + 128;
                            // SAFETY: as above.
                            unsafe { *((p[k].at + y / 2 * p[k].row + x / 2 * p[k].px) as *mut u8) = v.clamp(0, 255) as u8 };
                        }
                    }
                }
            });
        }
    });
    Ok(())
}
