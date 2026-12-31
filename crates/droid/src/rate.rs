//! The ways to tell Android how fast the screen has to be, down to telling its own service as root.
//! When to use which is decided elsewhere (`camera::hold`).
use crate::jvm::{call, obj};
use crate::shell::Env;
use jni::objects::JValue;
use std::io::{BufRead, BufReader, Write};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

/// A root shell for as long as this lives. It gives the threads that asked for it their least clock,
/// and holds the screen, once told to.
pub struct Held {
    tx: Sender<u32>,
    granted: Arc<AtomicBool>,
    graphics: Arc<AtomicBool>,
}
impl Held {
    pub fn new() -> Self {
        log::info!("asking for root");
        let (tx, rx) = channel();
        let (granted, graphics) = (Arc::<AtomicBool>::default(), Arc::<AtomicBool>::default());
        let (best, g, f) = (crate::shell::best().1, granted.clone(), graphics.clone());
        if let Err(e) = std::thread::Builder::new().name("screen".into()).spawn(move || {
            if let Err(e) = hold(&rx, best, &g, &f) {
                log::warn!("screen as root: {e:#}");
            }
        }) {
            log::warn!("screen: {e}");
        }
        Held { tx, granted, graphics }
    }
    /// From now on the graphics chip stays above a middle clock.
    pub fn fast_graphics(&self) {
        self.graphics.store(true, Relaxed);
    }
    /// The owner has said yes.
    pub fn granted(&self) -> bool {
        self.granted.load(Relaxed)
    }
    /// The screen is slow, for the `n`th time in a row. False once this is over.
    pub fn again(&self, n: u32) -> bool {
        self.tx.send(n).is_ok()
    }
    /// Whether anybody is still there to ask.
    pub fn alive(&self) -> bool {
        self.again(0)
    }
}
impl Default for Held {
    fn default() -> Self {
        Self::new()
    }
}

/// Asks the window for the panel's fastest: 1 for a mode with least and most rate, 2 only for those
/// two, 3 only for a rate. The window manager only looks at a wish that differs from the last one,
/// so an odd `n` allows a little more to either side.
pub fn prefer(e: &Env, way: u8, n: u32) {
    e.on_main("screen rate", move |env, act| {
        let (id, best) = crate::shell::best();
        let w = obj(env, act, "getWindow", "()Landroid/view/Window;", &[])?;
        let a = obj(env, &w, "getAttributes", "()Landroid/view/WindowManager$LayoutParams;", &[])?;
        env.set_field(&a, "preferredDisplayModeId", "I", JValue::Int(if way > 1 { 0 } else { id }))?;
        env.set_field(&a, "preferredRefreshRate", "F", JValue::Float(if way == 3 { best } else { 0.0 }))?;
        let room = (n % 2) as f32 * 0.5;
        for (f, room) in [("preferredMinDisplayRefreshRate", -room), ("preferredMaxDisplayRefreshRate", room)] {
            if let Err(e) = env.set_field(&a, f, "F", JValue::Float(if way == 1 || way == 2 { best + room } else { 0.0 })) {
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
/// The part about the graphics chip is MediaTek's; elsewhere the files are missing and nothing happens.
const SCRIPT: &str = "floor=/sys/kernel/ged/hal/custom_boost_gpu_freq
table=/proc/gpufreqv2/gpu_working_opp_table
steps() { sed -n 's/^ *\\[0*\\([0-9][0-9]*\\)\\] *freq: *\\([0-9][0-9]*\\).*/\\1 \\2/p' $table 2>/dev/null; }
trap '' HUP INT TERM PIPE
id -u
dumpsys display | grep -o 'sfModeId=[^}]*'
echo end
while read -r a b c; do
case \"$a\" in
hold) service call SurfaceFlinger 1035 i32 \"$b\"; held=1;;
clock) uclampset -m \"$c\" -p \"$b\" 2>&1;;
graphics) if [ -w $floor ]; then
echo was $(cat $floor)
n=$(steps | while read -r i f; do [ $f -ge \"$b\" ] && echo $i; done | tail -n 1)
last=$(steps | tail -n 1 | cut -d' ' -f1)
[ -n \"$n\" ] && echo $n > $floor && lifted=1
echo step $n of $last, now $(cat $floor)
else echo no $floor; fi;;
load) echo $(cat /sys/kernel/ged/hal/gpu_utilization /sys/kernel/ged/hal/current_freqency 2>/dev/null)
grep -iE 'cur|limit|ceil|floor' /proc/gpufreqv2/gpufreq_status 2>/dev/null | head -n 6;;
look) dumpsys display | grep -E 'Vote|PRIORITY_|DesiredDisplayModeSpecs' | head -n 40
dumpsys SurfaceFlinger | grep -iE 'policy|backdoor|refresh-?rate' | head -n 25;;
esac
echo end
done
[ -n \"$lifted\" ] && echo $last > $floor
[ -n \"$held\" ] && service call SurfaceFlinger 1035 i32 -1 >/dev/null 2>&1";

/// The number the screen's service gives to the fastest mode up to `best`, out of lines like
/// `sfModeId=2, flags=, width=1268, height=2756, fps=120.00001, …`.
fn mode(lines: &[String], best: f32) -> Option<i32> {
    let field = |l: &str, n: &str| l.split(n).nth(1)?.split([',', '}']).next()?.trim().parse::<f32>().ok();
    lines.iter().filter_map(|l| Some((field(l, "sfModeId=")? as i32, field(l, "fps=")?))).find(|m| (m.1 - best).abs() < 1.0).map(|m| m.0)
}
fn hold(rx: &Receiver<u32>, best: f32, granted: &AtomicBool, graphics: &AtomicBool) -> anyhow::Result<()> {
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
        // What was sent while the owner thought about it.
        while rx.try_recv().is_ok() {}
        granted.store(true, Relaxed);
        let (mut looks, mut hurried, mut lifted, mut ticks) = (0, 0, false, 0);
        loop {
            // The camera brings new threads each time it is set up anew.
            let new = crate::shell::HURRIED.lock().unwrap().get(hurried..).unwrap_or_default().to_vec();
            for (thread, least) in new {
                hurried += 1;
                if !std::path::Path::new(&format!("/proc/self/task/{thread}")).exists() {
                    continue;
                }
                writeln!(to, "clock {thread} {least}")?;
                log::info!("clock of thread {thread} at least {least}: {:?}", answer().context("closed")?);
            }
            if !lifted && graphics.load(Relaxed) {
                lifted = true;
                writeln!(to, "graphics 650000")?;
                log::info!("graphics chip: {:?}", answer().context("closed")?);
            }
            ticks += 1;
            if ticks % 20 == 10 && ticks < 400 {
                writeln!(to, "load")?;
                log::info!("graphics chip: {:?}", answer().context("closed")?);
            }
            match rx.recv_timeout(Duration::from_millis(500)) {
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
                Err(RecvTimeoutError::Timeout) => {}
                Ok(0) => {}
                Ok(n) => {
                    ensure!(n < 15, "no effect");
                    writeln!(to, "hold {id}")?;
                    log::info!("screen: held in mode {id} as root: {}", answer().context("closed")?.join(" "));
                    if n > 2 && looks < 2 {
                        looks += 1;
                        writeln!(to, "look")?;
                        answer().context("closed")?.iter().for_each(|l| log::info!("screen? {}", l.trim()));
                    }
                }
            }
        }
    };
    let r = work();
    drop(to);
    let _ = child.wait();
    r
}
