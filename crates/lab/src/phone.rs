//! A pretend phone: the real app over a folder of photos, driven by a script.
//!
//! Script lines: size W H SCALE | dark | id | tap X Y | hold X Y | drag X0 Y0 X1 Y1 MS | fling X0 Y0 X1 Y1
//! | pinch CX CY D0 D1 MS [stay] | release | type TEXT | back | wait MS | idle | index | shot NAME | time MS
use anyhow::{Context, Result};
use lumina::gfx::{Image, Renderer};
use super::film;
use lumina::platform::{Access, Frame, Frames, Haptic, Media, Movie, MovieSpec, Platform, Song, Sound, Track, Tune, Video};
use std::path::Path;
use lumina::ui::{App, Insets, Phase};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

const NOW: i64 = 1_798_588_800_000 + 9 * 3_600_000; // 30 Dec 2026, afternoon in Jakarta
const DAY: i64 = 86_400_000;

struct Lab {
    all: Arc<Mutex<Vec<Media>>>,
    trash: Mutex<Vec<Media>>,
    dir: PathBuf,
    text: Mutex<Option<(String, bool)>>,
    next: Arc<AtomicU64>,
    dark: AtomicBool,
}
fn file(m: &Media) -> &Path {
    Path::new(&m.path[m.path.find('|').map_or(0, |i| i + 1)..])
}
fn film(m: &Media) -> bool {
    file(m).extension().is_some_and(|e| e == "mp4")
}
impl Lab {
    fn track(&self, t: &Track) -> Option<PathBuf> {
        match t {
            Track::Video(id) | Track::Song(id) => self.all.lock().unwrap().iter().find(|m| m.id == *id).map(|m| file(m).to_owned()),
            Track::File(p) => Some(p.clone()),
        }
    }
}
struct Quiet;
impl Tune for Quiet {
    fn play(&mut self, on: bool) { println!("music {}", if on { "on" } else { "off" }) }
    fn volume(&mut self, _: f32) {}
}
impl Platform for Lab {
    fn access(&self) -> Access { Access::Full }
    fn request_access(&self) {}
    fn media(&self, trashed: bool) -> Vec<Media> {
        if trashed { self.trash.lock().unwrap().clone() } else { self.all.lock().unwrap().clone() }
    }
    fn decode(&self, m: &Media, max: u32) -> Option<Image> {
        if film(m) {
            return film::still(file(m), 0, max);
        }
        // Like a system that only knows the small preview inside a raw file.
        if lumina::raw::known(&m.mime, &m.name) {
            return lumina::raw::open(self.file(m).ok()?, max.min(1024)).ok().map(|p| p.plain().img);
        }
        super::open(file(m).to_str()?).ok().map(|i| i.fit_within(max))
    }
    fn thumbnail(&self, m: &Media, px: u32) -> Option<Image> {
        self.decode(m, px.max(256) * 2)
    }
    fn head(&self, m: &Media, bytes: usize) -> Option<Vec<u8>> {
        let mut d = std::fs::read(file(m)).ok()?;
        d.truncate(bytes);
        Some(d)
    }
    fn save_jpeg(&self, data: &[u8], name: &str, taken: i64) -> Result<u64> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let p = self.dir.join(format!("{id}_{name}"));
        std::fs::write(&p, data)?;
        let i = super::open(p.to_str().unwrap())?;
        self.all.lock().unwrap().push(Media { id, taken, added: NOW, w: i.w, h: i.h, size: data.len() as u64, name: name.into(), folder: "Camera".into(), path: format!("DCIM/Camera/|{}", p.display()), mime: "image/jpeg".into(), ..Default::default() });
        println!("saved {} {}x{} {} bytes", p.display(), i.w, i.h, data.len());
        Ok(id)
    }
    fn add_file(&self, f: &Path, name: &str, mime: &str) -> Result<u64> {
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let p = self.dir.join(format!("{id}_{name}"));
        std::fs::copy(f, &p)?;
        let video = mime.starts_with("video/");
        let (w, h, dur) = if video { film::probe(&p).map(|i| (i.w, i.h, i.ms))? } else { image::image_dimensions(&p).map(|d| (d.0, d.1, 0))? };
        self.all.lock().unwrap().push(Media { id, video, taken: NOW, added: NOW, w, h, dur, size: std::fs::metadata(&p)?.len(), name: name.into(), folder: "Lumina".into(), path: format!("DCIM/Lumina/|{}", p.display()), mime: mime.into(), ..Default::default() });
        println!("added {name} {mime}");
        Ok(id)
    }
    fn file(&self, m: &Media) -> Result<std::fs::File> { Ok(std::fs::File::open(file(m))?) }
    fn address(&self) -> Option<std::net::Ipv4Addr> { Some(std::net::Ipv4Addr::LOCALHOST) }
    fn save_png(&self, data: &[u8], name: &str) -> Result<u64> {
        std::fs::write(self.dir.join(name), data)?;
        println!("saved {name}");
        Ok(0)
    }
    fn share(&self, items: &[Media]) { println!("share {}", items.len()) }
    fn copy(&self, t: &str) { println!("copied {t:?}") }
    fn open_url(&self, u: &str) { println!("open {u}") }
    fn send_text(&self, t: &str) { println!("text {t}") }
    fn trash(&self, items: &[Media], on: bool) {
        let (mut a, mut b) = (self.all.lock().unwrap(), self.trash.lock().unwrap());
        let (from, to) = if on { (&mut *a, &mut *b) } else { (&mut *b, &mut *a) };
        for m in items {
            from.retain(|x| x.id != m.id);
            to.push(m.clone());
        }
    }
    fn delete(&self, items: &[Media]) {
        for l in [&self.all, &self.trash] {
            l.lock().unwrap().retain(|x| !items.iter().any(|m| m.id == x.id));
        }
    }
    fn set_wallpaper(&self, _: &Media) {}
    fn open_with(&self, _: &Media) {}
    fn keyboard(&self, text: Option<&str>) { *self.text.lock().unwrap() = text.map(|t| (t.to_owned(), false)) }
    fn typed(&self) -> Option<(String, bool)> { self.text.lock().unwrap().clone() }
    fn haptic(&self, _: Haptic) {}
    fn unlock(&self) {}
    fn unlocked(&self) -> bool { true }
    fn video(&self, m: &Media) -> Option<Box<dyn Video>> {
        if film(m) {
            return film::Player::open(file(m)).ok().map(|p| Box::new(p) as Box<dyn Video>);
        }
        Some(Box::new(Clip { img: self.decode(m, 900)?, at: 0, on: false }))
    }
    fn clip(&self, f: &Path, _: u32) -> Option<Box<dyn Video>> { film::Player::open(f).ok().map(|p| Box::new(p) as Box<dyn Video>) }
    fn still(&self, m: &Media, ms: u32, max: u32, _: bool) -> Option<Image> {
        if film(m) { film::still(file(m), ms, max) } else { self.decode(m, max) }
    }
    fn frames(&self, t: &Track, ms: u32, max: u32) -> Result<Box<dyn Frames>> {
        Ok(Box::new(film::frames(&self.track(t).context("gone")?, ms, max)?))
    }
    fn sound(&self, t: &Track, ms: u32) -> Result<Option<Box<dyn Sound>>> {
        film::sound(&self.track(t).context("gone")?, ms)
    }
    fn movie(&self, spec: &MovieSpec) -> Result<Box<dyn Movie>> {
        if let Some(p) = &spec.to {
            return Ok(Box::new(film::Writer::new(spec, p.clone(), Box::new(|_, _| Ok(0)))?));
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        let all = self.all.clone();
        let done = move |s: &MovieSpec, p: &Path| {
            let i = film::probe(p)?;
            println!("saved {} {}x{} {} ms", p.display(), i.w, i.h, i.ms);
            all.lock().unwrap().push(Media { id, video: true, taken: s.taken, added: NOW, w: i.w, h: i.h, dur: i.ms, size: std::fs::metadata(p)?.len(), name: s.name.clone(), folder: "Camera".into(), path: format!("DCIM/Camera/|{}", p.display()), mime: "video/mp4".into(), ..Default::default() });
            Ok(id)
        };
        Ok(Box::new(film::Writer::new(spec, self.dir.join(format!("{id}_{}", spec.name)), Box::new(done))?))
    }
    fn tune(&self, t: &Track) -> Option<Box<dyn Tune>> {
        println!("music {:?}", self.track(t)?.file_name()?);
        Some(Box::new(Quiet))
    }
    fn songs(&self) -> Option<Vec<Song>> {
        Some((1..9).map(|i| Song { id: i, title: format!("Song {i}"), artist: "Artist".into(), dur: 180_000 + i as u32 * 7000 }).collect())
    }
    fn ask_songs(&self) {}
    fn data_dir(&self) -> PathBuf { self.dir.clone() }
    fn utc_offset(&self) -> i64 { 7 * 3_600_000 }
    fn now(&self) -> i64 { NOW }
    fn keep_awake(&self, _: bool) {}
    fn dark(&self) -> bool { self.dark.load(Ordering::Relaxed) }
    fn open_map(&self, _: f32, _: f32, _: &str) {}
}
struct Clip { img: Image, at: u32, on: bool }
impl Video for Clip {
    fn play(&mut self, on: bool) { self.on = on }
    fn seek(&mut self, ms: u32) { self.at = ms }
    fn mute(&mut self, _: bool) {}
    fn position(&self) -> u32 { self.at }
    fn duration(&self) -> u32 { 15_000 }
    fn frame(&mut self) -> Option<Frame> {
        if self.on { self.at += 8 }
        Some(Frame { w: self.img.w, h: self.img.h, px: self.img.px.clone() })
    }
}

/// Writes a slideshow of these files without the app around it.
pub fn show(gpu: Renderer, out: &str, style: u8, pace: u8, files: &[String]) -> Result<()> {
    let mut all = vec![];
    for (k, f) in files.iter().enumerate() {
        let video = f.ends_with(".mp4");
        let (w, h, dur) = if video { film::probe(Path::new(f)).map(|i| (i.w, i.h, i.ms))? } else { image::image_dimensions(f).map(|d| (d.0, d.1, 0))? };
        all.push(Media { id: k as u64 + 1, video, w, h, dur, path: format!("|{f}"), ..Default::default() });
    }
    let lab: Arc<dyn Platform> = Arc::new(Lab { all: Arc::new(Mutex::new(all.clone())), trash: Mutex::default(), dir: out.into(), text: Mutex::default(), next: Arc::new(AtomicU64::new(1)), dark: AtomicBool::new(false) });
    let t = std::time::Instant::now();
    let c = lumina::ui::Choice { style, pace, music: Some(lumina::ui::Music::Mood(style as usize % 6)), once: true };
    lumina::ui::film_items(&lab, gpu, "Our Summer", all, &c, &Default::default(), 360)?;
    println!("{:.1} s", t.elapsed().as_secs_f32());
    Ok(())
}

/// Edits one video without the app around it, for speed and accuracy.
pub fn edit(gpu: &Renderer, video: &str, out: &str, recipe: &lumina::edit::Recipe) -> Result<()> {
    let i = film::probe(Path::new(video))?;
    let m = Media { id: 1, video: true, w: i.w, h: i.h, dur: i.ms, path: format!("|{video}"), ..Default::default() };
    let lab: Arc<dyn Platform> = Arc::new(Lab { all: Arc::new(Mutex::new(vec![m.clone()])), trash: Mutex::default(), dir: out.into(), text: Mutex::default(), next: Arc::new(AtomicU64::new(1)), dark: AtomicBool::new(false) });
    let t = std::time::Instant::now();
    lumina::movie::edit_video(&lab, &gpu.dev, &m, recipe, "edit.mp4", &Default::default())?;
    println!("{:.1} s", t.elapsed().as_secs_f32());
    Ok(())
}

pub fn run(gpu: Renderer, photos: &str, script: &str) -> Result<()> {
    let out = PathBuf::from(std::env::var("LAB_OUT").unwrap_or_else(|_| "shots".into()));
    let data = out.join("data");
    std::fs::create_dir_all(&data)?;
    let mut files: Vec<_> = std::fs::read_dir(photos)?.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "jpg" || e == "dng")).collect();
    files.sort();
    let mut films: Vec<_> = std::fs::read_dir(photos)?.filter_map(|e| Some(e.ok()?.path())).filter(|p| p.extension().is_some_and(|e| e == "mp4")).collect();
    films.sort();
    let films: Vec<_> = films.into_iter().filter_map(|p| Some((film::probe(&p).ok()?, p))).collect();
    let copies: usize = std::env::var("LAB_COPIES").ok().and_then(|v| v.parse().ok()).unwrap_or(4);
    let n = files.len() * copies;
    let mut all = vec![];
    for i in 0..n {
        let mut p = &files[(i * 7) % files.len()];
        let (mut w, mut h) = image::image_dimensions(p).or_else(|_| lumina::raw::open(std::fs::File::open(p).unwrap(), 9000).map(|p| (p.w, p.h))).ok().context("size")?;
        // Uneven dates: dense recently, thinning out over three years.
        let back = ((n - 1 - i) as f64 / n as f64).powf(2.2) * 1100.0;
        let taken = NOW - (back * DAY as f64) as i64 - (i as i64 % 9) * 1_700_000;
        let video = i % 23 == 11;
        let mut dur = if video { 15_000 } else { 0 };
        if let Some((f, q)) = films.get(i / 23 % films.len().max(1)).filter(|_| video) {
            (p, w, h, dur) = (q, f.w, f.h, f.ms);
        }
        let folder = ["Camera", "Camera", "Camera", "Instagram", "WhatsApp Images", "Camera"][i % 6];
        let dir = if folder == "Camera" { "DCIM/Camera/" } else { "Pictures/" };
        all.push(Media { id: i as u64 + 1, video, taken, added: taken + 1000, w, h, dur, size: 2_400_000 + (i as u64 * 7919) % 3_000_000, name: format!("IMG_{:04}.{}", i + 1, p.extension().unwrap().display()), folder: folder.into(), path: format!("{dir}|{}", p.display()), mime: if video { "video/mp4" } else if p.extension().is_some_and(|e| e == "dng") { "image/x-adobe-dng" } else { "image/jpeg" }.into(), owner: String::new(), fav: i % 17 == 3, ..Default::default() });
    }
    let lab = Arc::new(Lab { all: Arc::new(Mutex::new(all)), trash: Mutex::default(), dir: data, text: Mutex::default(), next: Arc::new(AtomicU64::new(100_000)), dark: AtomicBool::new(false) });
    let wake = Arc::new(AtomicBool::new(false));
    let w2 = wake.clone();
    let mut app = App::new(gpu, lab.clone(), Arc::new(move || w2.store(true, Ordering::Relaxed)), &["/usr/share/fonts/truetype/noto"]);
    let (mut w, mut h, mut k) = (804u32, 1748u32, 2.0f32);
    let mut t = 1.0f64;
    let cost = std::cell::RefCell::new(Vec::<f64>::new());
    // Settling runs at a third of the size and coarser steps: only screenshots and timing need the full picture.
    let full = std::cell::Cell::new(true);
    let wide = std::cell::RefCell::new(None::<wgpu::Texture>);
    let step = |app: &mut App, t: &mut f64, w: u32, h: u32, k: f32| {
        let (w, h, k) = if full.get() { (w, h, k) } else { (w / 3, h / 3, k / 3.0) };
        *t += if full.get() { 1.0 / 120.0 } else { 1.0 / 40.0 };
        app.ui.inset = Insets { top: 50.0, bottom: 20.0, keyboard: if lab.text.lock().unwrap().is_some() { 300.0 } else { 0.0 } };
        let s = std::time::Instant::now();
        // hdr: a screen with room above white; its last picture is kept for `shot`.
        let more = if app.ui.hdr.can && full.get() && app.ui.gpu.widen() {
            let t2 = app.ui.gpu.dev.texture(w, h, lumina::gfx::WIDE, 1, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
            let v = t2.create_view(&Default::default());
            let more = app.frame(w, h, k, *t, Some((&v, lumina::gfx::WIDE)));
            *wide.borrow_mut() = Some(t2);
            more
        } else {
            app.frame(w, h, k, *t, None)
        };
        if full.get() { cost.borrow_mut().push(s.elapsed().as_secs_f64() * 1000.0); }
        more
    };
    let begin = std::time::Instant::now();
    for line in std::fs::read_to_string(script)?.lines() {
        eprintln!("{:6.1} {line}", begin.elapsed().as_secs_f32());
        let a: Vec<&str> = line.split_whitespace().collect();
        let f = |i: usize| a.get(i).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        match a.first().copied().unwrap_or("#") {
            "size" => (w, h, k) = (f(1) as u32, f(2) as u32, f(3)),
            "dark" => { lab.dark.store(true, Ordering::Relaxed); app.set_theme() }
            "id" => lumina::util::set_indonesian(true),
            "tap" | "hold" => {
                step(&mut app, &mut t, w, h, k);
                app.touch(0, Phase::Down, f(1), f(2), t);
                for _ in 0..if a[0] == "hold" { 60 } else { 5 } { step(&mut app, &mut t, w, h, k); }
                app.touch(0, Phase::Up, f(1), f(2), t);
                step(&mut app, &mut t, w, h, k);
            }
            "drag" | "fling" => {
                let ms = if a[0] == "fling" { 110.0 } else { f(5).max(50.0) };
                let n = (ms / 8.33) as usize;
                app.touch(0, Phase::Down, f(1), f(2), t);
                for i in 1..=n {
                    step(&mut app, &mut t, w, h, k);
                    let q = i as f32 / n as f32;
                    app.touch(0, Phase::Move, f(1) + (f(3) - f(1)) * q, f(2) + (f(4) - f(2)) * q, t);
                }
                if a.get(6) != Some(&"stay") {
                    if a[0] == "drag" { for _ in 0..12 { step(&mut app, &mut t, w, h, k); } }
                    app.touch(0, Phase::Up, f(3), f(4), t);
                }
            }
            "release" => { app.touch(0, Phase::Up, f(1), f(2), t); app.touch(1, Phase::Up, f(1), f(2), t) }
            "pinch" => {
                let n = (f(5) / 8.33).max(4.0) as usize;
                for i in 0..=n {
                    let d = (f(3) + (f(4) - f(3)) * i as f32 / n as f32) / 2.0;
                    let ph = if i == 0 { Phase::Down } else { Phase::Move };
                    app.touch(0, ph, f(1), f(2) - d, t);
                    app.touch(1, ph, f(1), f(2) + d, t);
                    step(&mut app, &mut t, w, h, k);
                }
                if a.get(6) != Some(&"stay") {
                    app.touch(1, Phase::Up, f(1), f(2), t);
                    app.touch(0, Phase::Up, f(1), f(2), t);
                }
            }
            "type" => { *lab.text.lock().unwrap() = Some((line[5..].to_owned(), false)); step(&mut app, &mut t, w, h, k); }
            "back" => { println!("back -> {}", app.back()); }
            "resume" => app.resumed(),
            "speed" => for _ in 0..60 { step(&mut app, &mut t, w, h, k); },
            "wait" => for _ in 0..(f(1) / 8.33) as usize { step(&mut app, &mut t, w, h, k); std::thread::sleep(std::time::Duration::from_millis(1)); },
            "idle" => {
                // Until nothing moves and no background result arrives for a while.
                full.set(false);
                let mut quiet = 0;
                let end = std::time::Instant::now() + std::time::Duration::from_secs(if f(1) > 0.0 { f(1) as u64 } else { 6 });
                while quiet < 12 && std::time::Instant::now() < end {
                    wake.store(false, Ordering::Relaxed);
                    let more = step(&mut app, &mut t, w, h, k);
                    std::thread::sleep(std::time::Duration::from_millis(if more { 2 } else { 25 }));
                    if std::time::Instant::now() >= end { println!("never idle: {line} before {:?}", app.ui.time) }
                    quiet = if more || wake.load(Ordering::Relaxed) { 0 } else { quiet + 1 };
                }
                full.set(true);
            }
            "index" => {
                // Waits for recognition to finish, then keeps its result for the next run.
                full.set(false);
                let end = std::time::Instant::now() + std::time::Duration::from_secs(600);
                while app.unseen() > 0 && std::time::Instant::now() < end {
                    step(&mut app, &mut t, w, h, k);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                println!("{} not recognised", app.unseen());
                app.paused();
                full.set(true);
            }
            "open" => app.act(lumina::ui::Act::Open(f(1) as u64)),
            // show TITLE ID…: a slideshow of these
            "openshared" => app.act(lumina::ui::Act::Go(Box::new(lumina::ui::Go::Grid(lumina::library::Source::Shared(1, Default::default()))))),
            // real SECONDS: lets time pass with few frames, for what happens outside the app.
            "real" => for _ in 0..(f(1) * 10.0) as usize { step(&mut app, &mut t, w, h, k); std::thread::sleep(std::time::Duration::from_millis(100)); },
            "live" => app.act(lumina::ui::Act::Live(match a[1] {
                "long" => lumina::ui::Lv::Long,
                "bounce" => lumina::ui::Lv::Bounce,
                "video" => lumina::ui::Lv::Video,
                v => lumina::ui::Lv::Loop(v == "loop"),
            })),
            // share TITLE ID…: a new shared album and its invitation.
            "share" => {
                let ids = a[2..].iter().filter_map(|v| v.parse().ok()).collect();
                app.act(lumina::ui::Act::Sh(lumina::ui::Sh::New(a[1].replace('_', " "), ids)));
                step(&mut app, &mut t, w, h, k);
                println!("link {:?}", app.invitation());
            }
            "show" => {
                let ids: Vec<u64> = a[2..].iter().filter_map(|v| v.parse().ok()).collect();
                app.act(lumina::ui::Act::Show(lumina::ui::ShowAct::Start(Box::new(lumina::library::Moment { title: a[1].replace('_', " "), sub: "2026".into(), cover: ids[0], ids }))))
            }
            "noindex" => app.lib.user.no_index = true,
            // export ID RECIPE: saves an edit, as Done in the editor does.
            "export" => {
                let m = app.lib.get(f(1) as u64).cloned().context("no such photo")?;
                app.export(m, serde_json::from_str(line.splitn(3, ' ').nth(2).unwrap_or("{}"))?);
            }
            // hdr ROOM: the screen can be this many times brighter than white.
            "hdr" => (app.ui.hdr.can, app.ui.hdr.room) = (true, f(1)),
            "shot" if app.ui.hdr.can => {
                (0..40).for_each(|_| { step(&mut app, &mut t, w, h, k); });
                let t2 = wide.take().context("not wide yet")?;
                let b = app.ui.gpu.dev.read_raw(&t2, 8)?;
                let v: Vec<f32> = b.chunks_exact(2).map(|b| lumina::gfx::unhalf(u16::from_le_bytes([b[0], b[1]]))).collect();
                let top = v.iter().copied().fold(0.0, f32::max);
                println!("brightest {top:.2}");
                // Scaled, so white is not the brightest there is.
                super::save(out.join(format!("{}.jpg", a[1])).to_str().unwrap(), &Image { w, h, px: v.iter().map(|v| (v / top.max(1.0) * 255.0) as u8).collect() })?;
            }
            "shot" => {
                step(&mut app, &mut t, w, h, k);
                super::save(out.join(format!("{}.jpg", a[1])).to_str().unwrap(), &app.ui.gpu.screenshot()?)?;
            }
            "time" => {
                let mut c = cost.take();
                c.sort_by(f64::total_cmp);
                if !c.is_empty() { println!("{} frames: median {:.2} ms, 95% {:.2} ms, worst {:.2} ms", c.len(), c[c.len() / 2], c[c.len() * 95 / 100], c[c.len() - 1]); }
            }
            _ => {}
        }
    }
    app.paused();
    app.lock();
    Ok(())
}
