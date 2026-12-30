//! Keeps the screen at its fastest while the camera runs. Android, and some makers more so, slow
//! the screen to 60 pictures a second for an app that films. What helps differs from phone to
//! phone, so the ways are tried one after the other and the one that worked is kept:
//! 0 the plain wish for a display mode, 1 with least and most rate as well, 2 only those two,
//! 3 only the wish for a rate, 4 as root, by telling the screen's own service.
use crate::jvm::{call, obj};
use crate::shell::{Env, clock, rates};
use jni::objects::JValue;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const ROOT: u8 = 4;
/// Seconds a way gets to show its effect.
const PATIENCE: f64 = 1.5;

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum News {
    /// The owner is about to be asked for root.
    Asking,
    /// Nothing helped; the screen stays slow.
    Stuck,
}
pub struct Keeper {
    env: Env,
    file: Option<PathBuf>,
    way: u8,
    kept: u8,
    /// The screen has been fast before: only then is slow the doing of the system, not a setting
    /// of the owner.
    quick: bool,
    /// The state being judged, and since when it holds.
    state: (bool, bool),
    since: f64,
    root: Option<Sender<()>>,
    over: bool,
}
impl Keeper {
    pub fn new(env: Env) -> Self {
        let file = env.droid.internal_data_path().map(|d| d.join("screen"));
        let kept = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok()).and_then(|s| s.trim().parse().ok()).filter(|w| *w <= ROOT).unwrap_or(0);
        let me = Keeper { env, file, way: 0, kept, quick: false, state: (false, false), since: 0.0, root: None, over: false };
        if (1..ROOT).contains(&kept) {
            prefer(&me.env, kept);
        }
        Keeper { way: if kept < ROOT { kept } else { 0 }, ..me }
    }
    /// To be called with every picture drawn; `on` while the camera gives pictures.
    pub fn watch(&mut self, on: bool) -> Option<News> {
        let (now, best) = rates();
        if best < 100.0 || self.over {
            return None;
        }
        let (t, fast) = (clock(), now > best * 0.9);
        self.quick |= fast;
        if self.state != (on, fast) {
            (self.state, self.since) = ((on, fast), t);
        }
        if !on || !self.quick || t - self.since < PATIENCE * if self.root.is_some() { 3.0 } else { 1.0 } {
            return None;
        }
        if fast {
            if self.way != self.kept {
                self.kept = self.way;
                if let Some(f) = &self.file {
                    let _ = std::fs::write(f, self.way.to_string());
                }
                log::info!("screen: way {} keeps it at {now:.0}", self.way);
            }
            return None;
        }
        self.since = t;
        if let Some(r) = &self.root {
            // Still waiting for the owner, or without effect: the log tells which.
            if r.send(()).is_err() {
                (self.over, self.root) = (true, None);
                return Some(News::Stuck);
            }
            return None;
        }
        // A way that was good before is not left for good: only the next ones are tried from here.
        self.way = if self.kept == ROOT { ROOT } else { self.way + 1 };
        log::info!("screen: held at {now:.0} of {best:.0}, trying way {}", self.way);
        if self.way < ROOT {
            prefer(&self.env, self.way);
            return None;
        }
        let (tx, rx) = channel();
        if let Err(e) = std::thread::Builder::new().name("screen".into()).spawn(move || {
            if let Err(e) = hold(&rx, best) {
                log::warn!("screen as root: {e:#}");
            }
        }) {
            log::warn!("screen: {e}");
        }
        self.root = Some(tx);
        (self.kept != ROOT).then_some(News::Asking)
    }
    /// The app goes to the back: the system gets its screen back at once.
    pub fn rest(&mut self) {
        (self.root, self.state) = (None, (false, false));
        if self.way == ROOT {
            self.way = 0;
        }
    }
}

fn prefer(e: &Env, way: u8) {
    e.on_main("screen rate", move |env, act| {
        let (id, best) = crate::shell::best();
        let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
        let a = obj(env, &w, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", &[])?;
        env.set_field(&a, "preferredDisplayModeId", "I", JValue::Int(if way > 1 { 0 } else { id }))?;
        env.set_field(&a, "preferredRefreshRate", "F", JValue::Float(if way == 3 { best } else { 0.0 }))?;
        let rate = if way == 1 || way == 2 { best } else { 0.0 };
        for f in ["preferredMinDisplayRefreshRate", "preferredMaxDisplayRefreshRate"] {
            if let Err(e) = env.set_field(&a, f, "F", JValue::Float(rate)) {
                let _ = env.exception_clear();
                log::warn!("screen: no {f} here ({e})");
            }
        }
        call(env, &w, "setAttributes", "(Landroid/view/WindowManager$LayoutParams;)V", &[(&a).into()])?;
        Ok(())
    });
}

/// What runs as root. It ends, and gives the screen back, as soon as its input closes: when the
/// app says so, and also when the app is killed.
const SCRIPT: &str = "trap '' HUP INT TERM PIPE
id -u
dumpsys display | grep -o 'sfModeId=[^}]*'
echo end
while read -r a b; do
case \"$a\" in
hold) service call SurfaceFlinger 1035 i32 \"$b\";;
look) dumpsys display | grep -E 'Vote|PRIORITY_|DesiredDisplayModeSpecs' | head -n 40
dumpsys SurfaceFlinger | grep -iE 'policy|backdoor|refresh-?rate' | head -n 25;;
esac
echo end
done
service call SurfaceFlinger 1035 i32 -1 >/dev/null 2>&1";

/// The number the screen's service gives to the fastest mode up to `best`, out of lines like
/// `sfModeId=2, flags=, width=1268, height=2756, fps=120.00001, …`.
fn mode(lines: &[String], best: f32) -> Option<i32> {
    let field = |l: &str, n: &str| l.split(n).nth(1)?.split([',', '}']).next()?.trim().parse::<f32>().ok();
    lines.iter().filter_map(|l| Some((field(l, "sfModeId=")? as i32, field(l, "fps=")?))).find(|m| (m.1 - best).abs() < 1.0).map(|m| m.0)
}
fn hold(rx: &Receiver<()>, best: f32) -> anyhow::Result<()> {
    use anyhow::{Context, ensure};
    let mut child = ["su", "/system/bin/su", "/debug_ramdisk/su"].iter().find_map(|su| Command::new(su).args(["-c", SCRIPT]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()).context("no su")?;
    let (mut to, from) = (child.stdin.take().context("no input")?, child.stdout.take().context("no output")?);
    let mut from = BufReader::new(from).lines().map_while(|l| l.ok());
    let mut answer = || {
        let mut v = vec![];
        for l in from.by_ref() {
            if l == "end" {
                return Some(v);
            }
            v.push(l);
        }
        None
    };
    let mut work = || -> anyhow::Result<()> {
        let first = answer().context("root not granted")?;
        ensure!(first.first().is_some_and(|l| l.trim() == "0"), "not root");
        let id = mode(&first, best).with_context(|| format!("no mode in {first:?}"))?;
        writeln!(to, "hold {id}")?;
        log::info!("screen: held in mode {id} as root: {}", answer().context("closed")?.join(" "));
        // What was sent while the owner thought about it.
        while rx.try_recv().is_ok() {}
        let mut looks = 0;
        loop {
            match rx.recv_timeout(Duration::from_secs(3600)) {
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
                // Asked for because the screen is still slow.
                Ok(()) => {
                    ensure!(looks < 2, "no effect");
                    looks += 1;
                    writeln!(to, "look")?;
                    answer().context("closed")?.iter().for_each(|l| log::info!("screen? {}", l.trim()));
                    writeln!(to, "hold {id}")?;
                    answer().context("closed")?;
                }
            }
        }
    };
    let r = work();
    drop(to);
    let _ = child.wait();
    r
}
