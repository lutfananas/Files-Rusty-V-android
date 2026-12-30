//! Videos for the pretend phone, through the ffmpeg command.
use anyhow::{Context, Result, ensure};
use lumina::gfx::Image;
use lumina::platform::{Frame, Frames, Movie, MovieSpec, Sound, Video};
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

fn ffmpeg() -> Command {
    let mut c = Command::new("ffmpeg");
    c.args(["-v", "error", "-nostdin", "-y"]);
    c
}
pub struct Info {
    pub w: u32,
    pub h: u32,
    pub ms: u32,
    pub fps: f32,
    pub sound: bool,
}
pub fn probe(p: &Path) -> Result<Info> {
    let o = Command::new("ffprobe").args(["-v", "error", "-show_entries", "stream=codec_type,width,height,r_frame_rate:format=duration", "-of", "default=nw=1"]).arg(p).output()?;
    let t = String::from_utf8_lossy(&o.stdout).into_owned();
    let v = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(str::to_owned);
    let fps = v("r_frame_rate=").and_then(|f| { let (a, b) = f.split_once('/')?; Some(a.parse::<f32>().ok()? / b.parse::<f32>().ok()?) }).unwrap_or(30.0);
    Ok(Info { w: v("width=").context("no width")?.parse()?, h: v("height=").context("no height")?.parse()?, ms: (v("duration=").context("no length")?.parse::<f32>()? * 1000.0) as u32, fps, sound: t.contains("codec_type=audio") })
}
fn size(i: &Info, max: u32) -> (u32, u32) {
    lumina::movie::even(i.w, i.h, max)
}
pub fn still(p: &Path, ms: u32, max: u32) -> Option<Image> {
    let i = probe(p).ok()?;
    let (w, h) = size(&i, max);
    let o = ffmpeg().args(["-ss", &format!("{}", ms as f32 / 1000.0), "-i"]).arg(p).args(["-frames:v", "1", "-s", &format!("{w}x{h}"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).output().ok()?;
    (o.stdout.len() == (w * h * 4) as usize).then_some(Image { w, h, px: o.stdout })
}

struct Pipe {
    child: Child,
    out: BufReader<ChildStdout>,
}
impl Pipe {
    fn new(c: &mut Command) -> Result<Self> {
        let mut child = c.stdout(Stdio::piped()).spawn()?;
        let out = BufReader::with_capacity(1 << 20, child.stdout.take().unwrap());
        Ok(Pipe { child, out })
    }
}
impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
pub struct Reel {
    pipe: Pipe,
    w: u32,
    h: u32,
    fps: f32,
    at: f64,
}
pub fn frames(p: &Path, ms: u32, max: u32) -> Result<Reel> {
    let i = probe(p)?;
    let (w, h) = size(&i, max);
    let pipe = Pipe::new(ffmpeg().args(["-ss", &format!("{}", ms as f32 / 1000.0), "-i"]).arg(p).args(["-s", &format!("{w}x{h}"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]))?;
    Ok(Reel { pipe, w, h, fps: i.fps, at: ms as f64 * 1000.0 })
}
impl Frames for Reel {
    fn rate(&self) -> f32 { self.fps }
    fn next(&mut self) -> Result<Option<(i64, Frame)>> {
        let mut px = vec![0; (self.w * self.h * 4) as usize];
        if self.pipe.out.read_exact(&mut px).is_err() {
            return Ok(None);
        }
        let t = self.at as i64;
        self.at += 1e6 / self.fps as f64;
        Ok(Some((t, Frame { w: self.w, h: self.h, px })))
    }
}
pub struct Pcm(Pipe);
pub fn sound(p: &Path, ms: u32) -> Result<Option<Box<dyn Sound>>> {
    if p.extension().is_some_and(|e| e == "mp4") && !probe(p)?.sound {
        return Ok(None);
    }
    Ok(Some(Box::new(Pcm(Pipe::new(ffmpeg().args(["-ss", &format!("{}", ms as f32 / 1000.0), "-i"]).arg(p).args(["-vn", "-f", "s16le", "-ar", "48000", "-ac", "2", "-"]))?))))
}
impl Sound for Pcm {
    fn rate(&self) -> u32 { 48_000 }
    fn channels(&self) -> usize { 2 }
    fn next(&mut self) -> Result<Option<Vec<i16>>> {
        let mut b = vec![];
        (&mut self.0.out).take(8192).read_to_end(&mut b)?;
        Ok((!b.is_empty()).then(|| b.chunks_exact(2).map(|c| i16::from_le_bytes([c[0], c[1]])).collect()))
    }
}
/// Pictures go straight to ffmpeg, the sound is added at the end.
pub struct Writer {
    pub spec: MovieSpec,
    pub path: PathBuf,
    child: Child,
    pipe: Option<ChildStdin>,
    pcm: Vec<u8>,
    n: usize,
    last: i64,
    pub done: Box<dyn Fn(&MovieSpec, &Path) -> Result<u64> + Send>,
}
impl Writer {
    pub fn new(spec: &MovieSpec, path: PathBuf, done: Box<dyn Fn(&MovieSpec, &Path) -> Result<u64> + Send>) -> Result<Self> {
        let mut child = Command::new("ffmpeg").args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s", &format!("{}x{}", spec.w, spec.h), "-r", &spec.fps.to_string(), "-i", "-", "-pix_fmt", "yuv420p", "-c:v", "libx264", "-preset", "ultrafast"]).arg(path.with_extension("v.mp4")).stdin(Stdio::piped()).spawn()?;
        let pipe = child.stdin.take();
        Ok(Writer { spec: spec.clone(), path, child, pipe, pcm: vec![], n: 0, last: -1, done })
    }
}
impl Movie for Writer {
    fn picture(&mut self, us: i64, f: &Image) -> Result<()> {
        ensure!((f.w, f.h) == (self.spec.w, self.spec.h), "wrong size {}x{}", f.w, f.h);
        ensure!(us > self.last, "time runs backwards");
        self.last = us;
        self.n += 1;
        Ok(self.pipe.as_mut().unwrap().write_all(&f.px)?)
    }
    fn sound(&mut self, pcm: &[i16]) -> Result<()> {
        self.pcm.extend(pcm.iter().flat_map(|s| s.to_le_bytes()));
        Ok(())
    }
    fn finish(mut self: Box<Self>) -> Result<u64> {
        drop(self.pipe.take());
        ensure!(self.child.wait()?.success(), "ffmpeg failed");
        let v = self.path.with_extension("v.mp4");
        let raw = self.path.with_extension("pcm");
        std::fs::write(&raw, &self.pcm)?;
        let (rate, ch) = self.spec.sound.unwrap_or((48_000, 2));
        println!("movie {}x{} {:.1} fps: {} pictures to {:.2} s, sound {:.2} s", self.spec.w, self.spec.h, self.spec.fps, self.n, self.last as f64 * 1e-6, self.pcm.len() as f64 / (rate as f64 * ch as f64 * 2.0));
        let mut c = ffmpeg();
        c.arg("-i").arg(&v);
        if !self.pcm.is_empty() {
            c.args(["-f", "s16le", "-ar", &rate.to_string(), "-ac", &ch.to_string(), "-i"]).arg(&raw);
        }
        ensure!(c.args(["-c:v", "copy"]).arg(&self.path).status()?.success(), "ffmpeg failed");
        let _ = (std::fs::remove_file(v), std::fs::remove_file(raw));
        (self.done)(&self.spec, &self.path)
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        if self.pipe.take().is_some() {
            let _ = self.child.wait();
            let _ = std::fs::remove_file(self.path.with_extension("v.mp4"));
        }
    }
}

/// Plays from memory, small.
pub struct Player {
    all: Vec<Vec<u8>>,
    size: (u32, u32),
    ms: u32,
    at: f32,
    on: bool,
    speed: f32,
}
const FPS: f32 = 10.0;
impl Player {
    pub fn open(p: &Path) -> Result<Self> {
        let i = probe(p)?;
        let (w, h) = size(&i, 480);
        let o = ffmpeg().arg("-i").arg(p).args(["-r", &FPS.to_string(), "-s", &format!("{w}x{h}"), "-f", "rawvideo", "-pix_fmt", "rgba", "-"]).output()?;
        Ok(Player { all: o.stdout.chunks_exact((w * h * 4) as usize).map(<[u8]>::to_vec).collect(), size: (w, h), ms: i.ms, at: 0.0, on: false, speed: 1.0 })
    }
}
impl Video for Player {
    fn play(&mut self, on: bool) { self.on = on }
    fn seek(&mut self, ms: u32) { self.at = ms as f32 }
    fn mute(&mut self, _: bool) {}
    fn position(&self) -> u32 { self.at as u32 }
    fn duration(&self) -> u32 { self.ms }
    fn frame(&mut self) -> Option<Frame> {
        if self.on { self.at = (self.at + 8.33 * self.speed).min(self.ms as f32) }
        let i = ((self.at / 1000.0 * FPS) as usize).min(self.all.len().checked_sub(1)?);
        Some(Frame { w: self.size.0, h: self.size.1, px: self.all[i].clone() })
    }
    fn speed(&mut self, v: f32) { self.speed = v }
}
