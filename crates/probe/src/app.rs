use crate::scan::{self, Counts, Report, STEPS, Step};
use crate::shell::Shell;
use anyhow::{Context, Result, ensure};
use droid::android_activity::AndroidApp;
use droid::cams::{Cam, Manager};
use droid::jvm::{Jvm, call, new, obj, sobj, str};
use droid::shell::{Env, Host, Key, Slot, run, setup};
use jni::objects::{JObject, JValue};
use lumina::gfx::*;
use lumina::ui::{Phase, Spring};
use lumina::util::tr;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
struct State {
    step: Option<Step>,
    c: Counts,
    done: bool,
    error: Option<String>,
    /// Address of the finished report and its size.
    uri: Option<String>,
    name: String,
    size: usize,
    cams: Vec<String>,
}
type Shared = Arc<Mutex<State>>;

/// What Android's own camera interface tells, also for cameras it does not list.
fn cameras() -> (String, Vec<String>) {
    let (mut t, mut short) = (String::new(), vec![]);
    let Some(m) = Manager::new() else { return (t, short) };
    let listed = m.ids();
    let _ = writeln!(t, "listed: {listed:?}");
    let mut ids = listed.clone();
    // Makers keep single lenses behind other numbers.
    ids.extend((0..130).map(|i| i.to_string()).filter(|i| !listed.contains(i)));
    for id in ids {
        let Ok(meta) = m.traits(&id) else { continue };
        let c = Cam::read(&id, &meta);
        let shown = listed.contains(&id);
        short.push(format!(
            "{id}{}  {}  {:.0} mm  f/{:.1}  {:.1} MP  zoom {:.1}–{:.0}×{}",
            if shown { "" } else { "*" },
            ["front", "back", "ext"].get(c.facing as usize).unwrap_or(&"?"),
            c.mm,
            c.aperture,
            c.array.0 as f32 * c.array.1 as f32 / 1e6,
            c.zoom.0,
            c.zoom.1,
            if c.has(droid::cams::PRIVATE, 3840, 2160) { format!("  4K{:.0}", c.rate(droid::cams::PRIVATE, 3840, 2160)) } else { String::new() }
        ));
        let _ = writeln!(t, "\n== camera {id} listed {shown}\n{c:#?}");
        for tag in meta.tags() {
            let v = format!("{:?}", meta.get(tag));
            let cut = v.char_indices().nth(6000).map_or(v.len(), |c| c.0);
            let _ = writeln!(t, "{tag:#010x} {}", &v[..cut]);
        }
    }
    (t, short)
}

fn save(jvm: &Jvm, name: &str, data: &[u8]) -> Result<String> {
    jvm.with(|env, act| {
        let r = obj(env, act, "getContentResolver", "()Landroid/content/ContentResolver;", &[])?;
        let row = |env: &mut droid::jvm::Env, pairs: &[(&str, &str)]| -> Result<jni::objects::GlobalRef> {
            let v = new(env, "android/content/ContentValues", "()V", &[])?;
            for (k, s) in pairs {
                let (k, s) = (str(env, k)?, str(env, s)?);
                call(env, &v, "put", "(Ljava/lang/String;Ljava/lang/String;)V", &[(&k).into(), (&s).into()])?;
            }
            Ok(env.new_global_ref(v)?)
        };
        let v = row(env, &[("_display_name", name), ("mime_type", "application/zip"), ("relative_path", "Download/"), ("is_pending", "1")])?;
        let base = env.get_static_field("android/provider/MediaStore$Downloads", "EXTERNAL_CONTENT_URI", "Landroid/net/Uri;")?.l()?;
        let u = obj(env, &r, "insert", "(Landroid/net/Uri;Landroid/content/ContentValues;)Landroid/net/Uri;", &[(&base).into(), v.as_obj().into()])?;
        ensure!(!u.is_null(), "Downloads refused the file");
        let mode = str(env, "w")?;
        let p = obj(env, &r, "openFileDescriptor", "(Landroid/net/Uri;Ljava/lang/String;)Landroid/os/ParcelFileDescriptor;", &[(&u).into(), (&mode).into()])?;
        ensure!(!p.is_null(), "no file");
        let fd = call(env, &p, "detachFd", "()I", &[])?.i()?;
        // SAFETY: detached, so it is ours alone.
        let mut f = unsafe { <std::fs::File as std::os::fd::FromRawFd>::from_raw_fd(fd) };
        std::io::Write::write_all(&mut f, data)?;
        f.sync_all()?;
        drop(f);
        let v = row(env, &[("is_pending", "0")])?;
        call(env, &r, "update", "(Landroid/net/Uri;Landroid/content/ContentValues;Landroid/os/Bundle;)I", &[(&u).into(), v.as_obj().into(), (&JObject::null()).into()])?;
        let s = obj(env, &u, "toString", "()Ljava/lang/String;", &[])?;
        droid::jvm::text(env, &s).context("no address")
    })
}
fn share(e: &Env, uri: String) {
    e.on_main("share", move |env, act| {
        let (a, s) = (str(env, "android.intent.action.SEND")?, str(env, &uri)?);
        let i = new(env, "android/content/Intent", "(Ljava/lang/String;)V", &[(&a).into()])?;
        let u = sobj(env, "android/net/Uri", "parse", "(Ljava/lang/String;)Landroid/net/Uri;", &[(&s).into()])?;
        let (t, k) = (str(env, "application/zip")?, str(env, "android.intent.extra.STREAM")?);
        call(env, &i, "setType", "(Ljava/lang/String;)Landroid/content/Intent;", &[(&t).into()])?;
        call(env, &i, "putExtra", "(Ljava/lang/String;Landroid/os/Parcelable;)Landroid/content/Intent;", &[(&k).into(), (&u).into()])?;
        call(env, &i, "addFlags", "(I)Landroid/content/Intent;", &[JValue::Int(1)])?;
        let c = sobj(env, "android/content/Intent", "createChooser", "(Landroid/content/Intent;Ljava/lang/CharSequence;)Landroid/content/Intent;", &[(&i).into(), (&JObject::null()).into()])?;
        call(env, act, "startActivity", "(Landroid/content/Intent;)V", &[(&c).into()])?;
        Ok(())
    });
}

fn work(e: &Env, st: &Shared) -> Result<()> {
    let dir = e.droid.internal_data_path().context("no folder")?;
    st.lock().unwrap().step = Some(Step::Root);
    e.wake();
    let mut sh = Shell::open(&dir)?;
    let (t, short) = cameras();
    st.lock().unwrap().cams = short;
    let mut r = Report::new(std::io::Cursor::new(vec![]));
    let back = e.jvm.with(|env, act| {
        let s = obj(env, act, "getPackageName", "()Ljava/lang/String;", &[])?;
        Ok(droid::jvm::text(env, &s).unwrap_or_default())
    })?;
    // The one already open comes to the front again.
    let back = format!("am start --activity-reorder-to-front -n {back}/android.app.NativeActivity");
    let c = scan::run(&mut sh, &mut r, Some(t), Some(&back), &mut |s, c| {
        let mut st = st.lock().unwrap();
        (st.step, st.c) = (Some(s), c.clone());
        e.wake();
    })?;
    let data = r.finish()?.into_inner();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let name = format!("lumina-probe-{now}.zip");
    let uri = save(&e.jvm, &name, &data)?;
    let mut st = st.lock().unwrap();
    (st.c, st.uri, st.name, st.size, st.done) = (c, Some(uri), name, data.len(), true);
    Ok(())
}

struct App {
    gpu: Renderer,
    cv: Canvas,
    env: Env,
    st: Shared,
    running: bool,
    last: f64,
    bar: Spring,
    press: Spring,
    scroll: f32,
    span: f32,
    from: Option<(f32, f32, bool)>,
    button: Rect,
}
const INK: Color = Color::hex(0x101114);
const SOFT: Color = Color::hex(0x7A7C85);
const BLUE: Color = Color::hex(0x0A7AFF);
const GREEN: Color = Color::hex(0x30B858);

fn title(s: Step) -> &'static str {
    match s {
        Step::Root => tr("Root access", "Akses root"),
        Step::Maker => tr("Xiaomi's camera at 50 MP", "Kamera Xiaomi di 50 MP"),
        Step::System => tr("System and services", "Sistem dan layanan"),
        Step::Cameras => tr("Cameras", "Kamera"),
        Step::Files => tr("System files", "Berkas sistem"),
        Step::Libs => tr("HAL and native libraries", "HAL dan pustaka native"),
        Step::Jars => tr("JAR files", "Berkas JAR"),
        Step::Configs => tr("Vendor settings", "Pengaturan vendor"),
        Step::Sensors => tr("Image sensors", "Sensor gambar"),
    }
}
impl App {
    fn start(&mut self) {
        if self.running {
            return;
        }
        self.running = true;
        *self.st.lock().unwrap() = State::default();
        let (e, st) = (self.env.clone(), self.st.clone());
        std::thread::spawn(move || {
            if let Err(x) = work(&e, &st) {
                log::error!("scan: {x:#}");
                let mut s = st.lock().unwrap();
                (s.error, s.done) = (Some(format!("{x:#}")), true);
            }
            e.wake();
        });
    }
    fn detail(&self, s: Step, st: &State) -> String {
        let c = &st.c;
        match s {
            Step::Root => if c.root { tr("granted", "diizinkan") } else { tr("not granted", "tidak diizinkan") }.into(),
            Step::Maker => if c.states > 0 { format!("{}", c.states) } else { String::new() },
            Step::System => String::new(),
            Step::Cameras => format!("{}", st.cams.len()),
            Step::Files => format!("{}", c.files),
            Step::Libs => format!("{}  ·  HAL {}", c.libs, c.hals),
            Step::Jars => format!("{}", c.jars),
            Step::Configs => format!("{}", c.configs),
            Step::Sensors => c.sensors.iter().take(4).cloned().collect::<Vec<_>>().join(", "),
        }
    }
}
impl Host for App {
    fn gpu(&self) -> &Renderer {
        &self.gpu
    }
    fn frame(&mut self, s: Slot) -> bool {
        let dt = (s.time - self.last).clamp(0.0, 0.05) as f32;
        self.last = s.time;
        let st = self.st.lock().unwrap().clone();
        self.running &= !st.done;
        let at = if st.done { STEPS.len() } else { st.step.and_then(|s| STEPS.iter().position(|x| *x == s)).unwrap_or(0) };
        self.bar.to = at as f32 / STEPS.len() as f32;
        let mut moving = self.bar.step(dt) | self.press.step(dt) | self.running;
        self.cv.begin(s.w, s.h, s.scale);
        let (w, h) = (self.cv.w, self.cv.h);
        let mut y = s.top + 26.0 - self.scroll;
        let cv = &mut self.cv;
        cv.label(tr("Camera Probe", "Pengenal Kamera"), 20.0, y + 20.0, 33.0, 700, INK, Align::Left);
        y += 50.0;
        let about = tr("Reads which camera drivers, HAL and JAR files this ROM has, and packs a report without serial numbers, phone numbers or accounts.", "Membaca driver kamera, HAL, dan JAR yang ada di ROM ini, lalu membuat laporan tanpa nomor seri, nomor telepon, atau akun.");
        y += cv.paragraph(about, rect(20.0, y, w - 40.0, 100.0), 15.0, 400, SOFT, Align::Left, 4) + 18.0;
        // One card with all steps.
        let row = 46.0;
        let card = rect(16.0, y, w - 32.0, row * STEPS.len() as f32);
        cv.rrect(card, 24.0, Color::WHITE);
        let started = st.step.is_some();
        for (i, p) in STEPS.into_iter().enumerate() {
            let cy = card.y + row * (i as f32 + 0.5);
            let (past, now) = (started && (i < at || st.done), started && i == at && !st.done);
            if past {
                let bad = p == Step::Root && !st.c.root;
                cv.icon(if bad { "xmark_circle_fill" } else { "checkmark_circle_fill" }, card.x + 27.0, cy, 21.0, if bad { Color::hex(0xFF9500) } else { GREEN });
            } else if now {
                let a = (s.time * 1.1).fract() as f32;
                cv.ring(card.x + 27.0, cy, 8.5, 2.4, 1.0, SOFT.a(0.25));
                let q = a * std::f32::consts::TAU;
                cv.rrect(rect(card.x + 27.0 + q.sin() * 8.5 - 2.2, cy - q.cos() * 8.5 - 2.2, 4.4, 4.4), 2.2, BLUE);
            } else {
                cv.ring(card.x + 27.0, cy, 8.5, 1.6, 1.0, SOFT.a(0.35));
            }
            cv.label(title(p), card.x + 50.0, cy, 16.0, if now { 600 } else { 450 }, INK, Align::Left);
            if i > 0 {
                cv.fill(rect(card.x + 50.0, card.y + row * i as f32, card.w - 66.0, 0.6), INK.a(0.1));
            }
        }
        for (i, p) in STEPS.into_iter().enumerate() {
            if started && (i <= at || st.done) {
                let t = self.detail(p, &st);
                self.cv.label_max(&t, card.right() - 18.0, card.y + row * (i as f32 + 0.5), 14.5, 450, SOFT, Align::Right, 150.0);
            }
        }
        let cv = &mut self.cv;
        y = card.bottom() + 16.0;
        if started && !st.done {
            cv.rrect(rect(20.0, y, w - 40.0, 5.0), 2.5, INK.a(0.08));
            cv.rrect(rect(20.0, y, (w - 40.0) * self.bar.t().max(0.02), 5.0), 2.5, BLUE);
            y += 21.0;
        }
        if !st.cams.is_empty() {
            let c = rect(16.0, y, w - 32.0, 20.0 + 24.0 * st.cams.len() as f32);
            cv.rrect(c, 24.0, Color::WHITE);
            for (i, l) in st.cams.iter().enumerate() {
                cv.label_max(l, c.x + 18.0, c.y + 22.0 + 24.0 * i as f32, 13.5, 450, INK, Align::Left, c.w - 36.0);
            }
            y = c.bottom() + 16.0;
        }
        if !started || !st.done && st.step.is_some_and(|s| matches!(s, Step::Root | Step::Maker)) {
            let t = tr(
                "If the phone has Xiaomi's camera app, it opens by itself in a moment. Choose 50 MP there and take one picture. Then this app comes back by itself.",
                "Jika HP ini punya aplikasi kamera Xiaomi, aplikasi itu terbuka sendiri sebentar lagi. Pilih 50 MP di sana lalu ambil satu foto. Setelah itu aplikasi ini kembali sendiri.",
            );
            y += cv.paragraph(t, rect(20.0, y, w - 40.0, 110.0), 14.5, 500, Color::hex(0xC86400), Align::Left, 6) + 12.0;
        }
        if let Some(e) = &st.error {
            y += cv.paragraph(e, rect(20.0, y, w - 40.0, 90.0), 14.0, 450, Color::hex(0xE0352B), Align::Left, 4) + 12.0;
        }
        if st.uri.is_some() {
            let t = format!("{} {}\n{:.1} MB", tr("Saved in Downloads:", "Tersimpan di Download:"), st.name, st.size as f32 / 1e6);
            y += cv.paragraph(&t, rect(20.0, y, w - 40.0, 60.0), 14.5, 500, INK, Align::Left, 3) + 12.0;
        }
        if st.done && !st.c.root {
            let t = tr(
                "Root was not granted, so most is missing. Magisk: press Again and allow it. KernelSU or APatch: switch root on for this app in the manager, close the app fully, open it and start again.",
                "Root belum diizinkan, jadi sebagian besar data belum terbaca. Magisk: tekan Ulangi lalu izinkan. KernelSU atau APatch: aktifkan root untuk aplikasi ini di manajernya, tutup penuh aplikasi ini, buka lagi, lalu mulai.",
            );
            y += cv.paragraph(t, rect(20.0, y, w - 40.0, 130.0), 14.5, 500, Color::hex(0xC86400), Align::Left, 7) + 12.0;
        }
        self.span = (y + self.scroll + 110.0 + s.bottom - h).max(0.0);
        if self.scroll > self.span && self.from.is_none() {
            self.scroll = self.span;
            moving = true;
        }
        cv.backdrop();
        let label = if self.running {
            tr("Reading…", "Membaca…")
        } else if st.done && !st.c.root {
            tr("Again", "Ulangi")
        } else if st.uri.is_some() {
            tr("Share report", "Bagikan laporan")
        } else {
            tr("Start", "Mulai")
        };
        let r = rect(24.0, h - s.bottom - 78.0, w - 48.0, 56.0);
        self.button = r;
        let k = self.press.x;
        cv.save();
        cv.zoom(r.cx(), r.cy(), 1.0 + 0.025 * k);
        cv.glass(Glass { touch: Some((r.cx(), r.cy(), k.max(0.0))), ..Glass::new(r, 28.0, BLUE.a(if self.running { 0.35 } else { 0.86 })) });
        cv.label(label, r.cx(), r.cy(), 18.0, 600, Color::WHITE, Align::Center);
        cv.restore();
        self.gpu.render(&mut self.cv, s.w, s.h, Color::hex(0xF2F2F7), [0.0, -1.0, 0.0], Some(s.out));
        moving
    }
    fn touch(&mut self, _: i32, ph: Phase, x: f32, y: f32, _: f64) {
        match ph {
            Phase::Down => {
                let on = self.button.contains(x, y);
                self.press.to = on as u8 as f32;
                self.from = Some((y, self.scroll, on));
            }
            Phase::Move => {
                if let Some((y0, s, false)) = self.from {
                    self.scroll = (s + y0 - y).clamp(0.0, self.span);
                }
            }
            Phase::Up | Phase::Cancel => {
                self.press.to = 0.0;
                if ph == Phase::Up && self.from.is_some_and(|f| f.2) && self.button.contains(x, y) && !self.running {
                    let u = Some(self.st.lock().unwrap()).filter(|s| s.c.root).and_then(|s| s.uri.clone());
                    match u {
                        Some(u) => share(&self.env, u),
                        None => self.start(),
                    }
                }
                self.from = None;
            }
        }
    }
    fn key(&mut self, _: Key, _: bool) -> bool {
        false
    }
}

#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    setup(c"probe");
    let r = run(app, |gpu, env| App {
        cv: Canvas::new(&["/system/fonts"]),
        gpu,
        env,
        st: Shared::default(),
        running: false,
        last: 0.0,
        bar: Spring::new(0.0, 0.5, 1.0),
        press: Spring::new(0.0, 0.3, 0.7),
        scroll: 0.0,
        span: 0.0,
        from: None,
        button: Rect::default(),
    });
    if let Err(e) = r {
        log::error!("{e:#}");
    }
}
