//! Runs the camera with a pretend phone and draws what it shows:
//! shots PHOTO.jpg OUT_DIR   (the photo stands in for the world)
use camera::rig::*;
use camera::{Act, App, Tool, feed};
use lumina::gfx::{Image, Renderer, instance};
use lumina::platform::Haptic;
use lumina::ui::Phase;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Files(Mutex<HashMap<String, Vec<u8>>>);
impl Store for Files {
    fn save(&self, data: &[u8], name: &str, _: &str, _: i64) -> anyhow::Result<String> {
        println!("  saved {name}: {} kB, motion {:?}", data.len() / 1000, lumina::meta::motion(data));
        self.0.lock().unwrap().insert(name.into(), data.into());
        Ok(name.into())
    }
    fn load(&self, _: &str) -> Option<Vec<u8>> {
        None
    }
    fn keep(&self, _: &str, _: &[u8]) {}
    fn wake(&self) {}
    fn shelf(&self) -> Option<std::path::PathBuf> {
        std::env::var_os("SHELF").map(Into::into)
    }
}
struct World {
    img: Image,
    lenses: Vec<Lens>,
    want: Option<Want>,
    /// Zooms on their way through the camera, as in a real one.
    pipe: VecDeque<f32>,
    serial: u32,
    /// Frames until a new session gives pictures.
    dark: u32,
    n: u32,
    events: Vec<Event>,
    /// A series on its way, and when its last shot is over.
    late: Option<(i64, Shot)>,
    light: Light,
    gravity: [f32; 3],
    /// Which way it points: around, and up.
    point: (f32, f32),
    store: Arc<Files>,
    pan: f32,
    least: f32,
    /// How many pictures too early the zoom is said.
    early: usize,
    watch: camera::flow::Watch,
    /// When pictures were asked for and the shutter was heard.
    heard: Vec<(char, i64)>,
    calm: bool,
    /// Refreshes of the screen for one picture of the camera.
    every: u32,
    /// Nanoseconds between two of these refreshes, and since the start.
    tick: i64,
    time: i64,
}
struct Fake(Rc<RefCell<World>>);
/// What a lens sees: the middle of the world, cut by its zoom.
fn see(w: &World, zoom: f32, a: f32, tall: u32) -> Image {
    let base = w.lenses.iter().map(|l| l.range.0).fold(1.0, f32::min);
    let k = zoom / base;
    let (iw, ih) = (w.img.w as f32, w.img.h as f32);
    let (cw, ch) = if iw / ih > a { (ih * a / k, ih / k) } else { (iw / k, iw / a / k) };
    let x = ((iw - cw) / 2.0 + w.pan).clamp(0.0, iw - cw);
    w.img.crop(x as u32, ((ih - ch) / 2.0) as u32, cw as u32, ch as u32).resized((tall as f32 * a) as u32 & !1, tall)
}
impl Rig for Fake {
    fn lenses(&self) -> Vec<Lens> {
        self.0.borrow().lenses.clone()
    }
    fn want(&mut self, w: &Want) {
        let mut s = self.0.borrow_mut();
        let new = s.want.as_ref().is_none_or(|o| (o.lens, o.mode.films(), o.film) != (w.lens, w.mode.films(), w.film));
        if new {
            s.serial += 1;
            s.dark = 9;
            s.pipe.clear();
        }
        if w.whole && s.want.as_ref().is_none_or(|o| !o.whole) {
            s.events.push(Event::Whole(true));
        }
        s.want = Some(w.clone());
    }
    fn send(&mut self, c: Cmd) {
        let mut s = self.0.borrow_mut();
        match c {
            Cmd::Shoot(n) => {
                let t = s.time;
                s.heard.push(('p', t));
                s.events.push(Event::Exposed);
                let tall = if s.want.as_ref().unwrap().whole { 8192 } else { 1024 };
                let i = see(&s, s.want.as_ref().unwrap().zoom, 0.75, tall);
                let j = lumina::meta::jpeg(&i, 92, None).unwrap();
                let film = s.want.as_ref().unwrap().live.then(|| (b"\0\0\0\x18ftypisom0000".to_vec(), 1));
                s.events.push(Event::Shot(Shot { jpegs: vec![j; n as usize], film, taken: 1_798_650_902_123, ..Default::default() }));
            }
            // As a sensor would have seen it: in its own colours, noisy, held by a hand.
            Cmd::Series(x, _) => {
                println!("  series {x:?} long {:.1}", x.long());
                let t = s.time;
                s.heard.push(('p', t));
                s.events.push(Event::Exposed);
                let w = s.want.clone().unwrap();
                let l = &s.lenses[w.lens];
                let (base, turn) = (l.base, if l.front { 6 } else { 8 });
                let i = lumina::hdr::turned(see(&s, base, 0.75, 1536), turn);
                let (iw, ih) = (i.w as usize, i.h as usize);
                let neutral = [0.5f32, 1.0, 0.6];
                let light = 0.8 * x.iso * x.seconds / (s.light.iso * s.light.seconds);
                let line: Vec<f32> = (0..256).map(|v| (v as f32 / 255.0).powf(2.2) * light).collect();
                let noise = [x.iso * 3e-6, x.iso * x.iso * 1.5e-11 + 4e-7];
                let shots = (0..x.frames as usize).map(|n| {
                    use rayon::prelude::*;
                    // The hand, and something in the right third that runs by.
                    let hand = ([0i32, 1, 3, 2, -1, -2, 0, 2, 4, 3, 1, 0, -2, -1, 1, 2][n % 16], [0i32, -1, 0, 2, 3, 1, -1, -2, 0, 1, 2, 3, 1, 0, -1, 0][n % 16]);
                    (0..iw * ih).into_par_iter().map(|p| {
                        let (x, y) = ((p % iw) as i32, (p / iw) as i32);
                        let c = [0, 1, 1, 2][(y as usize & 1) * 2 + (x as usize & 1)];
                        let (u, v) = ((x + hand.0).clamp(0, iw as i32 - 1) as usize, (y + hand.1).clamp(0, ih as i32 - 1) as usize);
                        let lit = line[i.px[(v * iw + u) * 4 + c] as usize] * neutral[c];
                        // Twelve evenly spread numbers make a good bell.
                        let mut h = (p as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ (n as u64 + 7).wrapping_mul(0xD1B5_4A32_D192_ED03);
                        let mut g = -6.0f32;
                        for _ in 0..12 {
                            h ^= h << 13;
                            h ^= h >> 7;
                            h ^= h << 17;
                            g += (h >> 40) as f32 / 16_777_216.0;
                        }
                        (64.0 + 959.0 * (lit + g * (noise[0] * lit + noise[1]).sqrt())).round().clamp(0.0, 1023.0) as u16
                    }).collect()
                }).collect();
                let xyz = [[3.2406f32, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]];
                let color = xyz.iter().zip(neutral).flat_map(|(r, n)| r.map(|v| v * n)).collect();
                let about = camera::dng::Raw { w: iw, h: ih, black: [64.0; 4], white: 1023, color: [color, vec![]], light: [21, 21], neutral, turn: if turn == 6 { 8 } else { 6 }, iso: x.iso as u16, seconds: x.seconds, aperture: 1.5, focal: 5.5, make: "Lab".into(), model: "Lab".into(), taken: "2026:12:31 10:00:00".into(), ..Default::default() };
                let raws = camera::series::Raws { about, shots, noise, zoom: w.zoom / base, kind: x.kind, mirror: w.mirror };
                let j = lumina::meta::jpeg(&see(&s, w.zoom, 0.75, 1024), 92, None).unwrap();
                let taken = 1_798_650_902_123 + s.time / 1_000_000;
                s.late = Some((t + (x.long() * 1e9) as i64, Shot { jpegs: vec![j], raws: Some(raws), taken, ..Default::default() }));
            }
            Cmd::Stop => {
                if let Some((_, mut l)) = s.late.take() {
                    let r = l.raws.as_mut().unwrap();
                    r.shots.truncate(r.shots.len() / 2);
                    println!("  stopped, {} shots", r.shots.len());
                    s.events.push(Event::Shot(l));
                }
            }
            Cmd::Record(true) => s.events.push(Event::Recording),
            Cmd::Record(false) => s.events.push(Event::Filmed(None)),
            Cmd::Pause(_) => {}
        }
    }
    fn events(&mut self) -> Vec<Event> {
        let mut s = self.0.borrow_mut();
        if s.late.as_ref().is_some_and(|l| l.0 <= s.time)
            && let Some((_, l)) = s.late.take()
        {
            s.events.push(Event::Shot(l));
        }
        std::mem::take(&mut s.events)
    }
    fn frame(&mut self, show: &mut dyn FnMut(&Frame, Option<std::sync::Arc<lumina::gfx::Tex>>)) -> bool {
        let mut s = self.0.borrow_mut();
        s.n += 1;
        s.time += s.tick;
        let Some(w) = s.want.clone() else { return false };
        if s.dark > 0 {
            s.dark -= 1;
            return false;
        }
        // 30 pictures a second on a screen of 60.
        if s.n % s.every != 0 {
            return false;
        }
        s.pipe.push_back(w.zoom);
        // A driver may be ahead of its pictures with what it says.
        let (zoom, said) = (s.pipe[0], s.pipe[s.early.min(s.pipe.len() - 1)]);
        if s.pipe.len() > 4 {
            s.pipe.pop_front();
        }
        let front = s.lenses[w.lens].front;
        let (turn, mirror) = if front { (270, true) } else { (90, false) };
        let i = see(&s, zoom, if w.mode.films() { 0.5625 } else { 0.75 }, 960);
        let (fw, fh, y, c) = feed::nv12(&i, turn, mirror);
        s.least = s.least.min(zoom);
        let mut f = Frame { w: fw, h: fh, y: &y, y_row: fw as usize, u: &c, v: &c[1..], c_row: fw as usize, c_step: 2, turn, mirror, lens: w.lens, serial: s.serial, zoom, time: s.time, step: None };
        f.zoom = said;
        f.step = s.watch.see(&f);
        f.zoom = s.watch.zoom(said);
        if std::env::var_os("DBG").is_some() { eprintln!("DBG real {zoom:.3} said {said:.3} believed {:.3} {:?}", f.zoom, f.step.map(|m| (m.size, m.length()))); }
        show(&f, None);
        true
    }
    fn light(&self) -> Light {
        self.0.borrow().light
    }
    fn gravity(&self) -> [f32; 3] {
        self.0.borrow().gravity
    }
    fn held(&self) -> Option<[f32; 4]> {
        let (yaw, pitch) = self.0.borrow().point;
        let ((a, b), (c, d)) = ((-yaw / 2.0).sin_cos(), ((std::f32::consts::FRAC_PI_2 + pitch) / 2.0).sin_cos());
        Some([b * c, a * c, a * d, b * d])
    }
    fn haptic(&self, _: Haptic) {}
    fn sound(&self, which: u8) {
        if which == 0 {
            let mut s = self.0.borrow_mut();
            let t = s.time;
            s.heard.push(('s', t));
        }
    }
    fn calm(&self) -> bool {
        self.0.borrow().calm
    }
    fn store(&self) -> Arc<dyn Store> {
        self.0.borrow().store.clone()
    }
    fn open(&self, u: Option<&str>) {
        println!("  open {u:?}");
    }
    fn link(&self, t: &str) {
        println!("  link {t}");
    }
}

struct Phone {
    app: App,
    t: f64,
    out: String,
    world: Rc<RefCell<World>>,
}
const S: f32 = 2.0;
impl Phone {
    fn run(&mut self, secs: f64) {
        let end = self.t + secs;
        while self.t < end {
            self.t += 1.0 / 60.0;
            self.app.frame(402, 874, 1.0, self.t, 44.0, 24.0, None);
        }
    }
    fn at(&mut self, ph: Phase, x: f32, y: f32) {
        self.app.touch(0, ph, x, y, self.t);
    }
    fn tap(&mut self, x: f32, y: f32) {
        self.at(Phase::Down, x, y);
        self.run(0.05);
        self.at(Phase::Up, x, y);
        self.run(0.6);
    }
    fn drag(&mut self, a: (f32, f32), b: (f32, f32), secs: f64) {
        self.at(Phase::Down, a.0, a.1);
        let n = (secs * 60.0) as i32;
        for i in 1..=n {
            let t = i as f32 / n as f32;
            self.at(Phase::Move, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            self.run(1.0 / 60.0);
        }
    }
    fn shot(&mut self, name: &str) {
        // Only what is looked at is drawn at full size.
        self.app.frame((402.0 * S) as u32, (874.0 * S) as u32, S, self.t, 44.0, 24.0, None);
        let i = self.app.gpu.screenshot().unwrap();
        std::fs::write(format!("{}/{name}.png", self.out), lumina::meta::png(&i).unwrap()).unwrap();
        println!("{name}  zoom {:.2}", self.app.zoom.now());
    }
}
fn lens(id: &str, front: bool, base: f32, range: (f32, f32)) -> Lens {
    let f = |w, h, fps| Film { w, h, fps };
    Lens {
        id: id.into(),
        front,
        mm: 26.0 * base,
        base,
        range,
        flash: !front,
        ev: (-2.0, 2.0),
        raw: true,
        focus: true,
        close: false,
        films: vec![f(3840, 2160, 60), f(3840, 2160, 30), f(1920, 1080, 60), f(1920, 1080, 30)],
        fast: vec![f(1920, 1080, 120)],
        photos: vec![(4096, 3072)],
        whole: (!front && base == 1.0).then_some((8192, 6144)),
        steady: true,
        quick_from: base,
        sensor: Some(Sensor { size: (4096, 3072), iso: (72.0, 6400.0), seconds: (51e-6, 30.0) }),
    }
}
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let img = lumina::meta::unjpeg(&std::fs::read(&a[1]).unwrap()).unwrap();
    std::fs::create_dir_all(&a[2]).unwrap();
    let store = Arc::new(Files::default());
    let world = Rc::new(RefCell::new(World {
        img,
        lenses: vec![lens("0", false, 1.0, (1.0, 10.0)), lens("1", true, 1.0, (1.0, 4.0)), lens("2", false, 0.58, (0.58, 5.8))],
        want: None,
        pipe: VecDeque::new(),
        serial: 0,
        dark: 0,
        n: 0,
        events: vec![],
        late: None,
        light: Light { iso: 200.0, seconds: 0.01, focused: true },
        gravity: [0.0, 9.8, 0.0],
        point: (0.0, 0.0),
        store: store.clone(),
        pan: 0.0,
        least: 99.0,
        early: 0,
        watch: Default::default(),
        heard: vec![],
        calm: false,
        every: 2,
        tick: 16_666_667,
        time: 0,
    }));
    let gpu = Renderer::new(&instance(), None).unwrap();
    let app = App::new(gpu, Box::new(Fake(world.clone())), &["/usr/share/fonts"]);
    let mut p = Phone { app, t: 1.0, out: a[2].clone(), world };
    let want: Vec<&str> = a.iter().skip(3).map(String::as_str).collect();
    let go = |n: &str| want.is_empty() || want.contains(&n);
    p.run(1.2);
    if go("smooth") {
        // A screen of 120 and a camera of 30, panned steadily: how far does the screen move at each refresh?
        for (name, style) in [("plain", None), ("style", Some(24))] {
            if let Some(l) = style {
                p.app.act_for_tests(Act::Look(l));
                p.run(0.6);
            }
            let mut luma = None;
            let mut steps = vec![];
            (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (4, 8_333_333);
            for i in 0..150 {
                p.t += 1.0 / 120.0;
                p.world.borrow_mut().pan += 4.0;
                p.app.frame(402, 874, 1.0, p.t, 44.0, 24.0, None);
                if i < 110 {
                    continue;
                }
                let s = p.app.gpu.screenshot().unwrap().crop(0, 170, 400, 300);
                if i % 13 == 0 {
                    std::fs::write(format!("{}/smooth_{name}_{i}.png", p.out), lumina::meta::png(&s).unwrap()).unwrap();
                }
                let (w, h, y, c) = feed::nv12(&s, 0, false);
                let l = camera::flow::Luma::of(&Frame { w, h, y: &y, y_row: w as usize, u: &c, v: &c[1..], c_row: w as usize, c_step: 2, turn: 0, mirror: false, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None });
                if let Some(o) = luma.replace(l) {
                    steps.push(camera::flow::measure(&o, 1.0, luma.as_ref().unwrap(), 1.0, Default::default()).map_or(f32::NAN, |m| m.x * h as f32));
                }
            }
            println!("{name}: {}", steps.iter().map(|s| format!("{s:.2}")).collect::<Vec<_>>().join(" "));
            p.world.borrow_mut().pan = 0.0;
            (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (2, 16_666_667);
        }
    }
    if go("cost") {
        // Processor time of the drawing thread alone, at a phone's size: with and without a new picture.
        let own = || std::fs::read_to_string("/proc/thread-self/schedstat").ok().and_then(|s| s.split(' ').next()?.parse::<f64>().ok()).unwrap_or(0.0) / 1e6;
        (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (1 << 30, 8_333_333);
        let mut all: Vec<f64> = (0..60)
            .map(|_| {
                p.t += 1.0 / 120.0;
                let was = own();
                p.app.frame(1268, 2756, 3.154, p.t, 44.0, 24.0, None);
                own() - was
            })
            .collect();
        all.sort_by(f64::total_cmp);
        println!("processor for a frame: {:.2} ms, slowest {:.2} ms", all[all.len() / 2], all[all.len() - 2]);
        // Only good for comparing: here the processor plays the graphics chip.
        p.app.gpu.lean = true;
        let t = p.app.gpu.dev.texture(1268, 2756, wgpu::TextureFormat::Rgba8Unorm, 1, wgpu::TextureUsages::RENDER_ATTACHMENT);
        let v = t.create_view(&Default::default());
        for (name, shut) in [("", false), (" under closed blades", true)] {
            if shut {
                p.app.act_for_tests(Act::Tool(Tool::Classic));
                p.app.frame(1268, 2756, 3.154, p.t, 44.0, 24.0, None);
                std::thread::sleep(std::time::Duration::from_secs(1));
                p.app.frame(1268, 2756, 3.154, p.t, 44.0, 24.0, None);
                p.app.shoot();
                (0..18).for_each(|_| { p.t += 1.0 / 120.0; p.app.frame(1268, 2756, 3.154, p.t, 44.0, 24.0, None); });
            }
            let mut all: Vec<f64> = (0..if shut { 5 } else { 40 })
            .map(|_| {
                p.t += if shut { 0.001 } else { 1.0 / 120.0 };
                p.app.frame(1268, 2756, 3.154, p.t, 44.0, 24.0, Some((&v, t.format())));
                let from = std::time::Instant::now();
                p.app.gpu.dev.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
                from.elapsed().as_secs_f64() * 1e3
            })
            .collect();
            all.sort_by(f64::total_cmp);
            println!("graphics for a frame{name}: {:.1} ms", all[all.len() / 2]);
        }
        (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (2, 16_666_667);
    }
    if go("zoom") {
        // Two fingers in leaps, ten a second, first apart, then together again. How much larger do
        // things get from one refresh of the screen to the next, in thousandths?
        for early in [0, 3] {
            (p.world.borrow_mut().every, p.world.borrow_mut().tick, p.world.borrow_mut().early) = (4, 8_333_333, early);
            for (name, to) in [("in", 1.0f32), ("out", -1.0)] {
                let gap = |i: i32| 100.0 * (to * ((i / 12).min(5) as f32) * 0.3).exp2();
                p.app.touch(0, Phase::Down, 201.0, 300.0, p.t);
                p.app.touch(1, Phase::Down, 201.0, 400.0, p.t);
                let mut luma = None;
                let (mut steps, mut lost) = (vec![], 0);
                for i in 0..130 {
                    p.t += 1.0 / 120.0;
                    if i < 72 {
                        p.app.touch(1, Phase::Move, 201.0, 300.0 + gap(i), p.t);
                    } else if i == 72 {
                        p.app.touch(1, Phase::Up, 201.0, 300.0 + gap(i), p.t);
                    }
                    p.app.frame(402, 874, 1.0, p.t, 44.0, 24.0, None);
                    let s = p.app.gpu.screenshot().unwrap().crop(0, 170, 400, 300);
                    let (w, h, y, c) = feed::nv12(&s, 0, false);
                    let l = camera::flow::Luma::of(&Frame { w, h, y: &y, y_row: w as usize, u: &c, v: &c[1..], c_row: w as usize, c_step: 2, turn: 0, mirror: false, lens: 0, serial: 0, zoom: 1.0, time: 0, step: None });
                    if let Some(o) = luma.replace(l) {
                        match camera::flow::measure(&o, 1.0, luma.as_ref().unwrap(), 1.0, Default::default()) {
                            Some(m) => steps.push(m.size * 1000.0),
                            None => lost += 1,
                        }
                    }
                }
                let jolt = steps.windows(2).map(|s| (s[1] - s[0]).abs()).fold(0.0, f32::max);
                let most = steps.iter().map(|s| s.abs()).fold(0.0, f32::max);
                println!("{name}, {early} early: largest step {most:.1}, largest change of it {jolt:.1}, {lost} lost, ends at {:.2}", p.app.zoom.now());
                println!("  {}", steps.iter().map(|s| format!("{s:.0}")).collect::<Vec<_>>().join(" "));
                p.run(0.5);
            }
        }
        (p.world.borrow_mut().every, p.world.borrow_mut().tick, p.world.borrow_mut().early) = (2, 16_666_667, 0);
    }
    if go("photo") {
        p.shot("photo");
        // The wheel comes out of the lens button and turns with the finger.
        p.drag((201.0, 628.0), (150.0, 628.0), 0.25);
        p.shot("wheel");
        p.at(Phase::Move, 262.0, 628.0);
        p.run(0.1);
        p.shot("wheel_wide");
        p.run(0.5);
        p.shot("wheel_wide2");
        p.at(Phase::Up, 262.0, 628.0);
        p.run(1.6);
        p.tap(240.0, 628.0);
        p.shot("two");
    }
    if go("panel") {
        p.tap(344.0, 720.0);
        p.shot("panel");
        p.tap(44.0, 172.0);
        p.shot("panel_edit");
        p.tap(44.0, 172.0);
        p.app.act_for_tests(Act::Tool(Tool::Size));
        p.run(0.5);
        p.shot("panel_b");
        p.app.back();
        p.app.act_for_tests(Act::Tool(Tool::Styles));
        p.run(0.6);
        p.app.act_for_tests(Act::Look(24));
        p.run(0.5);
        p.shot("styles");
        p.app.back();
        p.app.back();
        p.app.act_for_tests(Act::Tool(Tool::Exposure));
        p.run(0.6);
        p.shot("exposure");
        // A flick that is over before a movement is told goes on to the right; no page is left behind.
        p.at(Phase::Down, 268.0, 813.0);
        p.t += 0.08;
        p.at(Phase::Up, 184.0, 813.0);
        p.run(1.2);
        p.shot("panel_flick");
        p.app.set_mode(Mode::Photo);
        p.run(1.0);
        p.app.back();
        p.app.back();
        p.app.act_for_tests(Act::Look(0));
        p.run(0.5);
    }
    if go("classic") {
        // The blades of the classic mode, frame by frame at 120 a second.
        (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (4, 8_333_333);
        p.app.act_for_tests(Act::Tool(Tool::Classic));
        for _ in 0..40 {
            p.run(0.1);
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for (name, calm) in [("iris", false), ("calm", true)] {
            p.world.borrow_mut().calm = calm;
            p.app.active(true);
            p.run(1.0);
            p.world.borrow_mut().heard.clear();
            let from = p.world.borrow().time;
            p.at(Phase::Down, 201.0, 720.0);
            for i in 1..=290 {
                p.t += 1.0 / 120.0;
                if i == 10 {
                    p.at(Phase::Up, 201.0, 720.0);
                }
                // Hammering at it changes nothing while it runs.
                if [14, 90, 270].contains(&i) && !calm {
                    p.at(Phase::Down, 201.0, 720.0);
                    p.at(Phase::Up, 201.0, 720.0);
                }
                let look = [1, 12, 24, 30, 36, 42, 46, 50, 120, 193, 196, 200, 206, 214, 226, 250].contains(&i) && (!calm || i == 12);
                let k = if look { S } else { 1.0 };
                p.app.frame((402.0 * k) as u32, (874.0 * k) as u32, k, p.t, 44.0, 24.0, None);
                if look {
                    std::fs::write(format!("{}/{name}_{i:02}.png", p.out), lumina::meta::png(&p.app.gpu.screenshot().unwrap()).unwrap()).unwrap();
                }
            }
            let heard: Vec<_> = p.world.borrow().heard.iter().map(|h| (h.0, (h.1 - from) / 1_000_000)).collect();
            println!("{name}: picture (p) and sound (s) after ms {heard:?}");
            assert_eq!(heard.len(), 2, "one picture and one sound for one press");
        }
        // Gone to the background midway: no picture, blades away.
        p.world.borrow_mut().calm = false;
        p.app.active(true);
        p.run(0.5);
        p.world.borrow_mut().heard.clear();
        p.at(Phase::Down, 201.0, 720.0);
        p.run(0.08);
        p.app.active(false);
        p.app.active(true);
        p.run(1.0);
        assert!(p.world.borrow().heard.is_empty());
        // Other modes do without.
        p.app.set_mode(Mode::Portrait);
        p.run(1.0);
        p.tap(201.0, 720.0);
        assert_eq!(p.world.borrow().heard.len(), 2);
        p.app.set_mode(Mode::Photo);
        p.app.act_for_tests(Act::Tool(Tool::Classic));
        p.run(4.0);
        (p.world.borrow_mut().every, p.world.borrow_mut().tick) = (2, 16_666_667);
    }
    if go("focus") {
        p.app.prefs.grid = true;
        p.world.borrow_mut().gravity = [0.6, 9.7, 0.0];
        p.tap(250.0, 300.0);
        p.shot("focus");
        p.world.borrow_mut().gravity = [-9.8, 0.0, 0.0];
        p.run(0.8);
        p.shot("sideways");
        p.world.borrow_mut().gravity = [0.0, 9.8, 0.0];
        p.app.prefs.grid = false;
        p.run(0.8);
    }
    if go("modes") {
        p.drag((201.0, 816.0), (240.0, 816.0), 0.2);
        p.shot("modes");
        p.at(Phase::Up, 240.0, 816.0);
        p.run(1.6);
        p.shot("video");
        p.tap(201.0, 720.0);
        p.run(2.0);
        p.shot("filming");
        p.tap(201.0, 720.0);
        p.app.set_mode(Mode::Pano);
        p.run(1.2);
        p.tap(201.0, 720.0);
        for _ in 0..90 {
            p.world.borrow_mut().pan += 5.0;
            p.run(1.0 / 60.0);
            std::thread::sleep(std::time::Duration::from_millis(12));
        }
        p.shot("pano");
        p.tap(201.0, 720.0);
        p.world.borrow_mut().pan = 0.0;
        p.app.set_mode(Mode::Portrait);
        p.run(1.0);
        std::thread::sleep(std::time::Duration::from_secs(4));
        p.run(1.0);
        p.shot("portrait");
        p.app.set_mode(Mode::Photo);
        p.run(1.0);
    }
    // Photos made of raw series, each as a person would take it; and what the screen says meanwhile.
    if go("plus") {
        let lit = |p: &Phone, iso, seconds| p.world.borrow_mut().light = Light { iso, seconds, focused: true };
        let take = |p: &mut Phone, name: &str, secs: f64| {
            let had: Vec<String> = store.0.lock().unwrap().keys().cloned().collect();
            p.tap(201.0, 720.0);
            if name != "stars" {
                p.shot(&format!("plus-{name}-ui"));
            }
            p.run(secs);
            for _ in 0..200 {
                std::thread::sleep(std::time::Duration::from_millis(50));
                p.run(0.02);
                let all = store.0.lock().unwrap();
                let new: Vec<_> = all.iter().filter(|(n, _)| !had.contains(n)).collect();
                if new.iter().any(|(n, _)| n.ends_with(".jpg")) {
                    for (n, d) in new {
                        std::fs::write(format!("{}/plus-{name}.{}", p.out, n.rsplit('.').next().unwrap()), d).unwrap();
                    }
                    return;
                }
            }
            panic!("{name}: nothing was saved");
        };
        lit(&p, 100.0, 0.002);
        p.run(0.5);
        p.app.prefs.raw = true;
        take(&mut p, "day", 0.3);
        p.app.prefs.raw = false;
        lit(&p, 800.0, 0.033);
        p.run(0.5);
        take(&mut p, "room", 0.3);
        // The 5 of the lens buttons: far more than the sensor has of its own.
        p.tap(260.0, 626.0);
        p.run(1.5);
        take(&mut p, "five", 0.3);
        p.tap(181.0, 626.0);
        p.run(1.5);
        p.app.act_for_tests(Act::Tool(Tool::Night));
        p.run(0.8);
        p.shot("plus-page-night");
        p.app.back();
        p.run(0.4);
        p.app.back();
        p.run(0.6);
        lit(&p, 6400.0, 0.066);
        p.run(0.5);
        p.shot("plus-night-before");
        take(&mut p, "night", 6.0);
        p.app.act_for_tests(Act::Choice(Tool::Night, 2));
        p.run(4.0);
        // Ended early, with the shutter.
        p.tap(201.0, 720.0);
        p.run(0.5);
        p.shot("plus-stars-ui");
        take(&mut p, "stars", 0.5);
        p.app.act_for_tests(Act::Choice(Tool::Night, 1));
        lit(&p, 100.0, 0.01);
        for (i, n) in [(1, "flow"), (2, "pan")] {
            p.run(0.8);
            p.app.act_for_tests(Act::Choice(Tool::Motion, i));
            p.run(0.5);
            take(&mut p, n, 1.0);
        }
        p.app.act_for_tests(Act::Choice(Tool::Motion, 0));
        p.app.act_for_tests(Act::Panel);
        p.run(1.0);
        p.shot("plus-panel");
        for (t, n) in [(Tool::Hdr, "hdr"), (Tool::Shadows, "shadows"), (Tool::Warmth, "warmth"), (Tool::Vivid, "vivid"), (Tool::Motion, "motion"), (Tool::Iso, "iso"), (Tool::Shutter, "shutter"), (Tool::Focus, "focus"), (Tool::Sharp, "sharp"), (Tool::Smooth, "smooth"), (Tool::Contrast, "contrast")] {
            p.app.act_for_tests(Act::Tool(t));
            p.run(0.8);
            if !matches!(t, Tool::Hdr | Tool::Motion) {
                p.drag((201.0, 610.0), (120.0, 610.0), 0.3);
                p.at(Phase::Up, 120.0, 610.0);
                p.run(0.6);
            }
            p.shot(&format!("plus-page-{n}"));
        }
        p.app.back();
        p.run(0.4);
        p.app.back();
        p.run(0.6);
        take(&mut p, "lifted", 0.3);
        println!("  by hand: {:?} focus {:?}", p.world.borrow().want.as_ref().unwrap().hand, p.world.borrow().want.as_ref().unwrap().focus);
    }
    // Every photosite: on, a photo, and off again by zooming.
    if go("whole") {
        p.app.act_for_tests(Act::Panel);
        p.run(1.0);
        p.shot("whole-panel");
        p.app.act_for_tests(Act::Tool(Tool::Whole));
        p.run(0.8);
        p.app.back();
        p.run(0.8);
        p.shot("whole-on");
        let asked = |p: &Phone| { let w = p.world.borrow(); let w = w.want.as_ref().unwrap(); (w.whole, w.raw, w.live, (w.ev * 10.0).round() as i32) };
        assert_eq!(asked(&p), (true, false, false, -5));
        let start = std::time::Instant::now();
        p.tap(201.0, 720.0);
        let d = loop {
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.run(0.02);
            if let Some(d) = store.0.lock().unwrap().iter().find(|(n, _)| n.ends_with(".jpg")) {
                break d.1.clone();
            }
            assert!(start.elapsed().as_secs() < 60, "nothing was saved");
        };
        println!("  saved {:?} in {:.1} s", camera::still::size(&d), start.elapsed().as_secs_f32());
        std::fs::write(format!("{}/whole.jpg", p.out), d).unwrap();
        p.app.act_for_tests(Act::Panel);
        p.run(0.6);
        p.app.act_for_tests(Act::Choice(Tool::Motion, 1));
        p.run(0.6);
        p.shot("whole-off");
        // As root only when the owner says so, and then 50 MP is on right away.
        let deep = |p: &Phone| { let w = p.world.borrow(); let w = w.want.as_ref().unwrap(); (w.whole, w.deep) };
        assert_eq!(deep(&p), (false, false));
        p.app.act_for_tests(Act::Settings(true));
        p.run(0.8);
        p.drag((201.0, 760.0), (201.0, 200.0), 0.3);
        p.run(1.0);
        p.shot("whole-root-off");
        p.app.act_for_tests(Act::Row(17));
        p.run(0.5);
        p.shot("whole-root-on");
        assert_eq!(deep(&p), (true, true));
        p.app.act_for_tests(Act::Row(17));
        p.run(0.3);
        assert!(!deep(&p).1);
        p.app.back();
        p.world.borrow_mut().events.push(Event::Whole(false));
        p.run(0.5);
        p.shot("whole-refused");
        assert!(!asked(&p).0);
    }
    if go("addme") {
        p.app.act_for_tests(Act::Tool(Tool::AddMe));
        p.run(0.8);
        p.shot("add-first");
        p.tap(201.0, 720.0);
        for _ in 0..60 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.run(0.03);
        }
        // Somebody new, and the hands of another.
        {
            let mut w = p.world.borrow_mut();
            let mut i = Image { w: w.img.w, h: w.img.h, px: w.img.px.clone() };
            let (cx, cy, r) = (i.w as f32 * 0.5, i.h as f32 * 0.6, i.h as f32 * 0.09);
            for y in 0..i.h {
                for x in 0..i.w {
                    let (dx, dy) = ((x as f32 - cx) / r, (y as f32 - cy) / r);
                    if dx * dx + dy * dy / 4.0 < 1.0 || dx.hypot(dy + 2.4) < 0.7 {
                        let k = ((y * i.w + x) * 4) as usize;
                        i.px[k..k + 3].copy_from_slice(&[200, 40, 120]);
                    }
                }
            }
            w.img = i.into();
            w.pan = 14.0;
        }
        p.run(0.6);
        p.shot("add-second");
        p.tap(201.0, 720.0);
        for _ in 0..80 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.run(0.03);
        }
        p.shot("add-done");
        let all = store.0.lock().unwrap();
        println!("  saved: {:?}", all.iter().map(|(n, d)| (n, d.len())).collect::<Vec<_>>());
        for (i, (_, d)) in all.iter().filter(|(n, _)| n.ends_with(".jpg")).enumerate() {
            std::fs::write(format!("{}/addme-{i}.jpg", p.out), d).unwrap();
        }
    }
    if go("sphere") {
        p.app.set_mode(Mode::Sphere);
        p.run(1.2);
        p.shot("sphere-before");
        p.tap(201.0, 720.0);
        p.run(0.5);
        for i in 1..12 {
            // From dot to dot around the horizon.
            let to = i as f32 / 10.0 * std::f32::consts::TAU;
            for k in 0..20 {
                p.world.borrow_mut().point.0 = to - (1.0 - k as f32 / 19.0) * 0.62;
                p.run(1.0 / 60.0);
                if i == 3 && k == 12 {
                    p.shot("sphere-aim");
                }
            }
            p.run(0.4);
        }
        p.world.borrow_mut().point.1 = 0.3;
        p.run(0.3);
        p.shot("sphere-ring");
        p.tap(201.0, 720.0);
        for _ in 0..200 {
            std::thread::sleep(std::time::Duration::from_millis(50));
            p.run(0.02);
            if let Some((_, d)) = store.0.lock().unwrap().iter().find(|(n, _)| n.contains("SPHERE")) {
                std::fs::write(format!("{}/sphere.jpg", p.out), d).unwrap();
                break;
            }
        }
        p.app.set_mode(Mode::Photo);
        p.run(1.0);
    }
    // A GCam config is found, taken, changes a photo and is switched off again.
    if go("config") && std::env::var_os("SHELF").is_some() {
        p.world.borrow_mut().light = Light { iso: 400.0, seconds: 0.02, focused: true };
        let take = |p: &mut Phone, name: &str| {
            let had = store.0.lock().unwrap().len();
            p.tap(201.0, 720.0);
            while store.0.lock().unwrap().keys().filter(|n| n.ends_with(".jpg")).count() == 0 || store.0.lock().unwrap().len() == had {
                std::thread::sleep(std::time::Duration::from_millis(50));
                p.run(0.05);
            }
            let mut all = store.0.lock().unwrap();
            let n = all.keys().find(|n| n.starts_with("IMG")).unwrap().clone();
            std::fs::write(format!("{}/config-{name}.jpg", p.out), all.remove(&n).unwrap()).unwrap();
        };
        take(&mut p, "without");
        p.app.act_for_tests(Act::Settings(true));
        p.run(0.8);
        p.shot("config-0");
        p.app.act_for_tests(Act::Row(7));
        std::thread::sleep(std::time::Duration::from_millis(300));
        p.run(0.5);
        p.shot("config-1");
        // The locked one says so, and nothing changes.
        for i in 1..5 {
            p.app.act_for_tests(Act::Row(i));
            p.run(0.3);
            if p.app.prefs.config.is_empty() {
                p.shot("config-locked");
            } else {
                break;
            }
        }
        while p.app.prefs.config != "SLR_AGC8.8_V5.1_POCOF5.agc" {
            // The first file comes after what is in use.
            for i in (6..11).rev() {
                p.app.act_for_tests(Act::Row(i));
                if p.app.prefs.config.starts_with("SLR") {
                    break;
                }
            }
        }
        p.run(2.5);
        p.shot("config-2");
        p.app.act_for_tests(Act::Row(2));
        p.run(0.3);
        println!("  profile {:?}", p.app.prefs.profile);
        p.app.back();
        p.app.back();
        p.run(1.0);
        p.shot("config-3");
        take(&mut p, "with");
        p.app.act_for_tests(Act::Settings(true));
        p.app.act_for_tests(Act::Row(7));
        p.app.act_for_tests(Act::Row(4));
        assert!(p.app.prefs.config.is_empty());
        p.app.back();
        p.app.back();
        p.run(1.0);
    }
    if go("save") {
        // Plain, square with a style, night, live.
        p.tap(201.0, 720.0);
        p.app.prefs.aspect = 2;
        p.app.prefs.look = "kyoto".into();
        p.run(0.5);
        p.shot("square");
        p.tap(201.0, 720.0);
        p.app.prefs.aspect = 0;
        p.app.prefs.look = String::new();
        p.app.prefs.live = true;
        p.tap(201.0, 720.0);
        p.world.borrow_mut().light = Light { iso: 3200.0, seconds: 0.05, focused: true };
        p.run(0.4);
        p.shot("night");
        p.tap(201.0, 720.0);
        p.app.act_for_tests(Act::Settings(true));
        p.run(0.8);
        p.shot("settings");
        p.app.back();
        p.app.act_for_tests(Act::Flip);
        p.run(1.2);
        p.shot("front");
        for _ in 0..60 {
            p.run(0.05);
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
        for (n, d) in store.0.lock().unwrap().iter() {
            std::fs::write(format!("{}/{n}", p.out), d).unwrap();
        }
    }
}

