//! One line of numbers for each interval.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write;
use std::fs::{self, File};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Clock ticks per second in /proc/PID/stat; Linux fixes this for user space.
const TICKS: f64 = 100.0;
const THERMAL_STATUS_EVERY: u32 = 5;

/// A file of the kernel that stays open: each read then costs one system call.
struct Probe(File);

impl Probe {
    fn open(path: PathBuf) -> Option<Self> {
        File::open(path).ok().map(Self)
    }

    /// The first number in the file.
    fn number(&self) -> Option<i64> {
        self.word()?.parse().ok()
    }

    fn word(&self) -> Option<String> {
        self.read(|text| text.split_whitespace().next().map(str::to_owned))
    }

    fn read<T>(&self, find: impl FnOnce(&str) -> Option<T>) -> Option<T> {
        // Longer than any file read here, except for lines that nobody needs.
        let mut buffer = [0; 4096];
        let n = self.0.read_at(&mut buffer, 0).ok()?;
        find(&String::from_utf8_lossy(&buffer[..n]))
    }
}

#[derive(Default, Debug, PartialEq)]
pub struct Layer {
    pub frames: u64,
    pub fps: f64,
    /// Refresh rate of the display while the layer was shown.
    pub hz: u32,
    /// The frame rate that the game asked Android for; 0 when it did not ask.
    pub wish: f64,
    /// Frame time in ms to number of frames.
    pub histogram: BTreeMap<u32, u64>,
}

/// Finds the game in the output of `SurfaceFlinger --timestats -dump`. A game has several layers;
/// the one that draws most is the picture. A layer is listed once for every refresh rate it ran at.
pub fn busiest_layer(dump: &[u8], game: &str) -> Layer {
    let text = String::from_utf8_lossy(dump);
    let mut layers: BTreeMap<&str, Layer> = BTreeMap::new();
    let mut current: Option<(&str, Layer)> = None;
    let mut in_histogram = false;
    // This line stands above the name of the layer.
    let mut hz = 0;
    for line in text.lines().map(str::trim) {
        if let Some(name) = line.strip_prefix("layerName = ") {
            add(&mut layers, current.take());
            current = belongs_to(name, game).then(|| (name, Layer { hz, ..Layer::default() }));
            in_histogram = false;
            continue;
        }
        if let Some(rate) = line.strip_prefix("displayRefreshRate = ") {
            hz = rate.trim_end_matches(" fps").parse().unwrap_or(0);
        }
        let Some((_, layer)) = &mut current else { continue };
        if in_histogram && line.starts_with(|c: char| c.is_ascii_digit()) {
            for pair in line.split_whitespace() {
                let Some((ms, n)) = pair.split_once("ms=") else { continue };
                if let (Ok(ms), Ok(n @ 1..)) = (ms.parse(), n.parse()) {
                    *layer.histogram.entry(ms).or_default() += n;
                }
            }
            continue;
        }
        // The documentation says presentToPresent, but Android 17 uses that only for the whole display.
        in_histogram = line.starts_with("present2present histogram") || line.starts_with("presentToPresent histogram");
        if let Some(n) = line.strip_prefix("totalFrames = ") {
            layer.frames = n.parse().unwrap_or(0);
        } else if let Some(n) = line.strip_prefix("averageFPS = ") {
            layer.fps = n.parse().unwrap_or(0.0);
        } else if let Some(n) = line.strip_prefix("frameRate = ") {
            layer.wish = n.parse().unwrap_or(0.0);
        }
    }
    add(&mut layers, current);
    layers.into_values().max_by_key(|l| l.frames).filter(|l| l.frames > 0).unwrap_or_default()
}

fn add<'a>(layers: &mut BTreeMap<&'a str, Layer>, part: Option<(&'a str, Layer)>) {
    let Some((name, part)) = part else { return };
    let layer = layers.entry(name).or_default();
    let seconds = |l: &Layer| if l.fps > 0.0 { l.frames as f64 / l.fps } else { 0.0 };
    let total = seconds(layer) + seconds(&part);
    if part.frames >= layer.frames {
        (layer.hz, layer.wish) = (part.hz, part.wish);
    }
    layer.frames += part.frames;
    layer.fps = if total > 0.0 { layer.frames as f64 / total } else { 0.0 };
    for (ms, n) in part.histogram {
        *layer.histogram.entry(ms).or_default() += n;
    }
}

/// True for `com.game/…` and `SurfaceView[com.game/…`, but not for `com.game2/…`.
fn belongs_to(layer: &str, game: &str) -> bool {
    let part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    layer.match_indices(game).any(|(at, _)| {
        !layer[..at].ends_with(part) && !layer[at + game.len()..].starts_with(part)
    })
}

/// The number in "Thermal Status: 2".
pub fn thermal_status(dump: &[u8]) -> Option<u32> {
    let text = String::from_utf8_lossy(dump);
    text.lines().find_map(|l| l.trim().strip_prefix("Thermal Status: ")?.parse().ok())
}

/// Finds the name and the used CPU ticks in /proc/PID/task/TID/stat. The name can hold any
/// character, also brackets and spaces.
fn thread_time(stat: &str) -> Option<(&str, u64)> {
    let (name, rest) = (stat.split_once('(')?.1).rsplit_once(')')?;
    let mut fields = rest.split_whitespace().skip(11);
    Some((name, fields.next()?.parse::<u64>().ok()? + fields.next()?.parse::<u64>().ok()?))
}

/// The first whole number after `label`, as in "LimitIndex: 31, Limiter:  3".
fn number_after(text: &str, label: &str) -> Option<u32> {
    let rest = text.split_once(label)?.1.trim_start();
    rest[..rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len())].parse().ok()
}

/// The clock of a MediaTek GPU, how high the system lets it go, and which part of the system decides that.
struct GpuClock {
    status: Probe,
    /// In kHz, highest first.
    steps: Vec<u32>,
    limiters: HashMap<u32, String>,
}

impl GpuClock {
    fn open(dir: &Path) -> Option<Self> {
        let steps = fs::read_to_string(dir.join("gpu_working_opp_table")).ok()?;
        let limiters = fs::read_to_string(dir.join("limit_table")).unwrap_or_default();
        Some(Self {
            status: Probe::open(dir.join("gpufreq_status"))?,
            steps: steps.lines().filter_map(|l| number_after(l, "freq:")).collect(),
            limiters: limiters
                .lines()
                .filter_map(|l| {
                    let mut fields = l.split_whitespace();
                    Some((fields.next()?.parse().ok()?, fields.next()?.to_owned()))
                })
                .collect(),
        })
    }

    fn write(&self, line: &mut String) -> Option<()> {
        let (now, limit, limiter) = self.status.read(|text| {
            let ceiling = text.lines().find(|l| l.starts_with("[PPM Ceiling]"))?;
            let now = text.lines().find(|l| l.starts_with("[GPU   OPP]"))?;
            Some((number_after(now, "Freq:")?, number_after(ceiling, "LimitIndex:")?, number_after(ceiling, "Limiter:")?))
        })?;
        let _ = write!(line, " gpu_mhz={}", now / 1000);
        let (highest, allowed) = (*self.steps.first()?, *self.steps.get(limit as usize)?);
        if highest > 0 {
            let _ = write!(line, " gpu_cap={:.3}", f64::from(allowed) / f64::from(highest));
        }
        if limit > 0 {
            let _ = write!(line, " gpu_by={}", self.limiters.get(&limiter)?);
        }
        Some(())
    }
}

/// The time in µs that every task waited for memory, from /proc/pressure/memory.
fn stalled(pressure: &str) -> Option<u64> {
    pressure.lines().find(|l| l.starts_with("full "))?.split_once("total=")?.1.trim().parse().ok()
}

pub struct Sampler {
    proc: PathBuf,
    game: String,
    /// The allowed clock of each CPU cluster, and what the hardware can do.
    clocks: Vec<(Probe, f64)>,
    temperatures: Vec<(&'static str, Probe)>,
    gpu: Option<Probe>,
    gpu_clock: Option<GpuClock>,
    memory: Option<Probe>,
    pressure: Option<Probe>,
    stalled: Option<u64>,
    battery: PathBuf,
    battery_temperature: Option<Probe>,
    current: Option<Probe>,
    voltage: Option<Probe>,
    pid: Option<u32>,
    /// No thread of `pid` did any work in the last interval.
    idle: bool,
    threads: HashMap<u32, u64>,
    last: Duration,
    count: u32,
}

impl Sampler {
    pub fn new(root: &Path, game: &str) -> Self {
        let sys = root.join("sys");
        let battery = sys.join("class/power_supply/battery");
        let clocks = numbered(&sys.join("devices/system/cpu/cpufreq"), "policy")
            .filter_map(|dir| {
                let max = Probe::open(dir.join("cpuinfo_max_freq"))?.number().filter(|n| *n > 0)?;
                Some((Probe::open(dir.join("scaling_max_freq"))?, max as f64))
            })
            .collect();
        // Every zone is a question to a sensor, so only those that end up in the result are read.
        let mut temperatures: Vec<_> = numbered(&sys.join("class/thermal"), "thermal_zone")
            .filter_map(|dir| {
                let name = fs::read_to_string(dir.join("type")).ok()?.to_lowercase();
                let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
                let kind = if has(&["gpu", "mali"]) {
                    "gpu_c"
                } else if has(&["cpu", "soc"]) {
                    "cpu_c"
                } else if has(&["skin", "shell", "quiet"]) {
                    "skin_c"
                } else {
                    return None;
                };
                Some((kind, name.trim() == "soc_max", Probe::open(dir.join("temp"))?))
            })
            .collect();
        // The kernel already keeps the highest of all cores there.
        if temperatures.iter().any(|(_, is_max, _)| *is_max) {
            temperatures.retain(|(kind, is_max, _)| *is_max || *kind != "cpu_c");
        }
        let temperatures = temperatures.into_iter().map(|(kind, _, probe)| (kind, probe)).collect();
        Self {
            proc: root.join("proc"),
            game: game.to_owned(),
            clocks,
            temperatures,
            gpu: Probe::open(sys.join("kernel/ged/hal/gpu_utilization")),
            gpu_clock: GpuClock::open(&root.join("proc/gpufreqv2")),
            memory: Probe::open(root.join("proc/meminfo")),
            pressure: Probe::open(root.join("proc/pressure/memory")),
            stalled: None,
            battery_temperature: Probe::open(battery.join("temp")),
            current: Probe::open(battery.join("current_now")),
            voltage: Probe::open(battery.join("voltage_now")),
            battery,
            pid: None,
            idle: false,
            threads: HashMap::new(),
            last: Duration::ZERO,
            count: 0,
        }
    }

    pub fn wants_thermal_status(&self) -> bool {
        self.count.is_multiple_of(THERMAL_STATUS_EVERY)
    }

    pub fn game_is_running(&self) -> bool {
        self.pid.is_some()
    }

    /// `t=10 n=120 fps=59.9 ms=16:118,33:2 …`; what the phone does not offer is left out.
    pub fn line(&mut self, now: Duration, layer: &Layer, thermal_status: Option<u32>) -> String {
        self.count += 1;
        let seconds = (now - self.last).as_secs_f64();
        self.last = now;
        let mut line = format!("t={} n={} fps={:.2}", now.as_secs(), layer.frames, layer.fps);
        for (i, (ms, n)) in layer.histogram.iter().enumerate() {
            let _ = write!(line, "{}{ms}:{n}", if i == 0 { " ms=" } else { "," });
        }

        if layer.hz > 0 {
            let _ = write!(line, " hz={}", layer.hz);
        }
        if layer.wish > 0.0 {
            let _ = write!(line, " wish={:.0}", layer.wish);
        }

        let cap = self.clocks.iter().filter_map(|(now, max)| Some(now.number()? as f64 / max)).reduce(f64::min);
        if let Some(cap) = cap {
            let _ = write!(line, " cap={cap:.3}");
        }
        if let Some(load @ 0..=100) = self.gpu.as_ref().and_then(Probe::number) {
            let _ = write!(line, " gpu={load}");
        }
        if let Some(clock) = &self.gpu_clock {
            clock.write(&mut line);
        }
        self.memory(&mut line, seconds);
        let mut hottest = BTreeMap::new();
        for (kind, probe) in &self.temperatures {
            // Unused zones report 0 or impossible values.
            if let Some(t @ 1_000..=130_000) = probe.number() {
                let highest = hottest.entry(kind).or_insert(t);
                *highest = t.max(*highest);
            }
        }
        for (kind, t) in hottest {
            let _ = write!(line, " {kind}={:.1}", t as f64 / 1000.0);
        }
        self.battery(&mut line);
        if let Some(status) = thermal_status {
            let _ = write!(line, " hot={status}");
        }
        if let Some((name, load)) = self.busiest_thread(seconds) {
            // The name closes the line, because it can hold spaces.
            let _ = write!(line, " thread={load:.0} name={}", name.replace(char::is_control, "?"));
        }
        line.push('\n');
        line
    }

    fn memory(&mut self, line: &mut String, seconds: f64) {
        let free = self.memory.as_ref().and_then(|m| m.read(|text| number_after(text, "MemAvailable:")));
        if let Some(kb) = free {
            let _ = write!(line, " free_mb={}", kb / 1024);
        }
        let stalled = self.pressure.as_ref().and_then(|p| p.read(stalled));
        if let (Some(before), Some(now)) = (self.stalled, stalled) {
            let _ = write!(line, " stall={:.1}", now.saturating_sub(before) as f64 / 1e4 / seconds);
        }
        self.stalled = stalled;
    }

    fn battery(&self, line: &mut String) {
        if let Some(t @ 10..=1000) = self.battery_temperature.as_ref().and_then(Probe::number) {
            let _ = write!(line, " bat_c={:.1}", t as f64 / 10.0);
        }
        // "Not charging" is what a full battery on a cable says.
        let status = fs::read_to_string(self.battery.join("status")).unwrap_or_default();
        if status.trim() != "Discharging" {
            let _ = write!(line, " plugged=1");
            return;
        }
        let read = |p: &Option<Probe>| p.as_ref().and_then(Probe::number);
        if let (Some(current), Some(voltage)) = (read(&self.current), read(&self.voltage)) {
            // Micro units, by the rules of the kernel; vendors that use others fall outside the range.
            let watts = current.unsigned_abs() as f64 * voltage as f64 / 1e12;
            if (0.05..40.0).contains(&watts) {
                let _ = write!(line, " watt={watts:.2}");
            }
        }
    }

    /// The thread of the game that used most of a core since the last call, in percent.
    fn busiest_thread(&mut self, seconds: f64) -> Option<(String, f64)> {
        // A game that did nothing at all may be the wrong process.
        let known = self.pid.filter(|pid| !self.idle && self.is_game(*pid));
        self.pid = known.or_else(|| self.find_game());
        let mut threads = HashMap::with_capacity(self.threads.len());
        let mut busiest: Option<(String, u64)> = None;
        if let Some(pid) = self.pid {
            for task in fs::read_dir(self.proc.join(format!("{pid}/task"))).ok()?.flatten() {
                let Some(tid) = task.file_name().to_str().and_then(|n| n.parse().ok()) else { continue };
                // A thread can end between listing and reading.
                let Ok(stat) = fs::read(task.path().join("stat")) else { continue };
                let stat = String::from_utf8_lossy(&stat);
                let Some((name, ticks)) = thread_time(&stat) else { continue };
                if let Some(before) = self.threads.get(&tid) {
                    let used = ticks.saturating_sub(*before);
                    if busiest.as_ref().is_none_or(|(_, most)| used > *most) {
                        busiest = Some((name.to_owned(), used));
                    }
                }
                threads.insert(tid, ticks);
            }
        }
        self.threads = threads;
        self.idle = busiest.as_ref().is_some_and(|(_, used)| *used == 0);
        busiest.map(|(name, used)| (name, (100.0 * used as f64 / TICKS / seconds).min(100.0)))
    }

    fn is_game(&self, pid: u32) -> bool {
        fs::read(self.proc.join(format!("{pid}/cmdline")))
            .is_ok_and(|c| c.split(|b| *b == 0).next() == Some(self.game.as_bytes()))
    }

    /// Some games start a second process under the same name to watch over the first. The one that
    /// used the most time is the game.
    fn find_game(&self) -> Option<u32> {
        let entries = fs::read_dir(&self.proc).ok()?.flatten();
        entries
            .filter_map(|e| e.file_name().to_str()?.parse().ok())
            .filter(|pid| self.is_game(*pid))
            .max_by_key(|pid| {
                let stat = fs::read(self.proc.join(format!("{pid}/stat"))).unwrap_or_default();
                thread_time(&String::from_utf8_lossy(&stat)).map(|(_, ticks)| ticks)
            })
    }
}

/// The folders PREFIX0, PREFIX1, … in `dir`.
fn numbered(dir: &Path, prefix: &'static str) -> impl Iterator<Item = PathBuf> {
    let entries = fs::read_dir(dir).into_iter().flatten().flatten();
    entries.map(|e| e.path()).filter(move |p| {
        p.file_name().and_then(|n| n.to_str()?.strip_prefix(prefix)).is_some_and(|n| n.parse::<u32>().is_ok())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_layer_that_draws_most() {
        let dump = b"totalFrames = 7\nlayerName = StatusBar#77\ntotalFrames = 9999\naverageFPS = 120.000\n\
            layerName = SurfaceView[com.game/com.game.Main]@0(BLAST)#132833\npackageName = com.game\n\
            totalFrames = 60\npresentToPresent histogram is as below:\n0ms=0 16ms=57\n33ms=3 34ms=0\n\
            latchToPresent histogram is as below:\n5ms=60\naverageFPS = 57.100\n\
            layerName = com.game/com.game.Main#5\ntotalFrames = 2\naverageFPS = 1.0\n\
            layerName = com.game2/x#5\ntotalFrames = 500\n";
        let expected = BTreeMap::from([(16, 57), (33, 3)]);
        let found = busiest_layer(dump, "com.game");
        assert_eq!((found.frames, &found.histogram), (60, &expected));
        assert!((found.fps - 57.1).abs() < 1e-9);
        assert_eq!(busiest_layer(dump, "com.other"), Layer::default());
        assert_eq!(busiest_layer(b"", "com.game"), Layer::default());
        assert_eq!(busiest_layer(b"layerName = com.game\ntotalFrames = x\n\xff\xfe", "com.game"), Layer::default());
    }

    /// What SurfaceFlinger of Android 17 (API 37) printed for a small test game.
    #[test]
    fn reads_the_output_of_android_17() {
        let found = busiest_layer(include_bytes!("../tests/timestats-android17.txt"), "com.toy.game");
        assert_eq!((found.frames, found.fps, found.hz, found.wish), (160, 8.475, 60, 0.0));
        assert_eq!(found.histogram.values().sum::<u64>(), 160);
        assert_eq!(found.histogram[&0], 20);
    }

    #[test]
    fn adds_up_the_refresh_rates_of_a_layer() {
        let dump = b"displayRefreshRate = 120 fps\nlayerName = com.game/x#1\nframeRate = 90.00\ntotalFrames = 120\naverageFPS = 120.0\n\
            presentToPresent histogram is as below:\n8ms=120\ndisplayRefreshRate = 60 fps\nlayerName = com.game/x#1\ntotalFrames = 60\n\
            averageFPS = 60.0\npresentToPresent histogram is as below:\n8ms=1 16ms=59\n";
        let expected = Layer { frames: 180, fps: 90.0, hz: 120, wish: 90.0, histogram: BTreeMap::from([(8, 121), (16, 59)]) };
        assert_eq!(busiest_layer(dump, "com.game"), expected);
    }

    #[test]
    fn thread_names_can_hold_brackets() {
        let stat = "12 (Job (1) x) S 1 1 0 0 -1 0 0 0 0 0 250 50 0 0 20";
        assert_eq!(thread_time(stat), Some(("Job (1) x", 300)));
        assert_eq!(thread_time("12 (cut"), None);
        assert_eq!(thread_time(""), None);
    }

    #[test]
    fn numbers_and_pressure() {
        assert_eq!(number_after("LimitIndex: 31, Limiter:  3, P", "Limiter:"), Some(3));
        assert_eq!(number_after("[31] freq:  702000, volt", "freq:"), Some(702_000));
        assert_eq!(number_after("Freq: -1", "Freq:"), None);
        assert_eq!(number_after("", "Freq:"), None);
        assert_eq!(stalled("some avg10=0.55 total=48641776\nfull avg10=0.53 total=39941389\n"), Some(39_941_389));
        assert_eq!(stalled("some avg10=0.55 total=1"), None);
    }

    #[test]
    fn reads_the_thermal_status() {
        assert_eq!(thermal_status(b"IsStatusOverride: false\nThermal Status: 3\nCached"), Some(3));
        assert_eq!(thermal_status(b""), None);
    }
}
