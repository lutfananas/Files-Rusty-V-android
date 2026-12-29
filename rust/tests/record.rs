//! Runs the real program on a made-up /sys, /proc and dumpsys.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::thread::sleep;
use std::time::{Duration, Instant};

struct Phone(PathBuf);

impl Phone {
    fn new(name: &str) -> Self {
        let phone = Self(std::env::temp_dir().join(format!("bridge-{name}-{}", std::process::id())));
        let files = [
            ("sys/fs/cgroup/cgroup.procs", ""),
            ("dev/cpuset/background/cgroup.procs", ""),
            ("sys/class/thermal/thermal_zone0/type", "soc_max\n"),
            ("sys/class/thermal/thermal_zone0/temp", "81500\n"),
            ("sys/class/thermal/thermal_zone1/type", "cpu-little\n"),
            ("sys/class/thermal/thermal_zone1/temp", "-274000\n"),
            ("sys/class/thermal/thermal_zone12/type", "mtk skin\n"),
            ("sys/class/thermal/thermal_zone12/temp", "42000\n"),
            ("sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "1700000\n"),
            ("sys/devices/system/cpu/cpufreq/policy0/cpuinfo_max_freq", "3400000\n"),
            ("sys/kernel/ged/hal/gpu_utilization", "93 5 7\n"),
            ("sys/class/power_supply/battery/temp", "391\n"),
            ("sys/class/power_supply/battery/status", "Discharging\n"),
            ("sys/class/power_supply/battery/current_now", "-1500000\n"),
            ("sys/class/power_supply/battery/voltage_now", "4000000\n"),
            ("proc/gpufreqv2/gpu_working_opp_table", "[00] freq: 1508000, volt: 100000\n[01] freq:  754000, volt:  76250\n"),
            ("proc/gpufreqv2/limit_table", "[id] [name] [priority]\n   0  SEGMENT  9  0\n   3  PEAK_POWER  7  1\n"),
            (
                "proc/gpufreqv2/gpufreq_status",
                "[GPUFREQ-DEBUG] Current Status of GPUFREQ\n[GPU   OPP]      Index: 1, Freq:  754000, Volt:  60000\n\
                 [GPU   REALOPP]  FmeterFreq:   26000, OutFreq:   26000\n\
                 [PPM Ceiling]    LimitIndex: 1, Limiter:  3, Priority:  7\n[PPM Floor]      LimitIndex: 48, Limiter:  0\n",
            ),
            ("proc/meminfo", "MemTotal:        7448612 kB\nMemAvailable:    1756184 kB\n"),
            ("proc/pressure/memory", "some avg10=0.55 total=5\nfull avg10=0.53 total=1000000\n"),
            ("proc/41/cmdline", "com.game2\0"),
            // A helper of the game under the same name, which does nothing.
            ("proc/40/cmdline", "com.game\0"),
            ("proc/40/stat", "40 (com.game) S 1 1 0 0 -1 0 0 0 0 0 1 0 0"),
            ("proc/40/task/40/stat", "40 (com.game) S 1 1 0 0 -1 0 0 0 0 0 1 0 0"),
            ("proc/42/cmdline", "com.game\0"),
            ("proc/42/stat", "42 (com.game) S 1 1 0 0 -1 0 0 0 0 0 105 5 0"),
            ("proc/42/task/42/stat", "42 (com.game) S 1 1 0 0 -1 0 0 0 0 0 5 5 0"),
            ("proc/42/task/43/stat", "43 (Unity Main) S 1 1 0 0 -1 0 0 0 0 0 100 0 0"),
            ("record.log", ""),
            ("record.log.run", "1"),
            (
                "bin/dumpsys",
                "#!/bin/sh\necho \"$*\" >> \"$BRIDGE_ROOT/calls\"\ncase \"$*\" in\n\
                 *-dump) printf 'displayRefreshRate = 120 fps\\nlayerName = SurfaceView[com.game/x]#1\\ntotalFrames = 60\\nframeRate = 60.00\\naverageFPS = 57.1\\n\
                 present2present histogram is as below:\\n16ms=57 33ms=3\\n' ;;\n\
                 thermalservice) echo 'Thermal Status: 1' ;;\nesac\n",
            ),
        ];
        for (path, text) in files {
            let path = phone.0.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        fs::set_permissions(phone.0.join("bin/dumpsys"), fs::Permissions::from_mode(0o755)).unwrap();
        phone
    }

    fn record(&self, seconds: &str) -> Child {
        let path = format!("{}:/usr/bin:/bin", self.0.join("bin").display());
        Command::new(env!("CARGO_BIN_EXE_bridge"))
            .args(["record", self.0.join("record.log").to_str().unwrap(), "com.game", seconds, "1"])
            .env("BRIDGE_ROOT", &self.0)
            .env("PATH", path)
            .spawn()
            .unwrap()
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.0.join(path)).unwrap()
    }
}

impl Drop for Phone {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn wait_for(mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < Duration::from_secs(8), "Timed out");
        sleep(Duration::from_millis(20));
    }
}

fn exists(path: &Path) -> bool {
    path.exists()
}

#[test]
fn records_until_the_app_says_stop() {
    let phone = Phone::new("stop");
    let mut child = phone.record("60");
    wait_for(|| phone.read("record.log").lines().count() >= 2);
    fs::write(phone.0.join("proc/42/task/43/stat"), "43 (Unity Main) R 1 1 0 0 -1 0 0 0 0 0 180 10 0").unwrap();
    fs::write(phone.0.join("proc/pressure/memory"), "full avg10=0.53 total=1100000\n").unwrap();
    wait_for(|| phone.read("record.log").lines().count() >= 3);
    fs::remove_file(phone.0.join("record.log.run")).unwrap();
    assert!(child.wait().unwrap().success());

    let log = phone.read("record.log");
    let lines: Vec<&str> = log.lines().collect();
    assert_eq!(lines[0], "bridge game=com.game step=1 via=dumpsys");
    // Kotlin's RecordingTest reads this same line.
    assert_eq!(
        lines[1],
        "t=1 n=60 fps=57.10 ms=16:57,33:3 hz=120 wish=60 cap=0.500 gpu=93 gpu_mhz=754 gpu_cap=0.500 gpu_by=PEAK_POWER free_mb=1715 cpu_c=81.5 skin_c=42.0 bat_c=39.1 watt=6.00 hot=1"
    );
    assert!(lines[2].starts_with("t=2 ") && lines[2].ends_with(" name=Unity Main"), "{}", lines[2]);
    assert!(!lines[2].contains("hot="));
    assert!(lines[2].contains(" stall=10.") || lines[2].contains(" stall=9."), "{}", lines[2]);
    assert_eq!(*lines.last().unwrap(), "end");
    assert_eq!(phone.read("calls").lines().last(), Some("SurfaceFlinger --timestats -disable"));
}

#[test]
fn ends_cleanly_when_the_time_is_over_or_it_is_terminated() {
    let phone = Phone::new("time");
    assert!(phone.record("2").wait().unwrap().success());
    assert!(phone.read("record.log").ends_with("\nend\n"));
    assert!(!exists(&phone.0.join("record.log.run")));

    let phone = Phone::new("term");
    let mut child = phone.record("60");
    wait_for(|| phone.read("record.log").lines().count() >= 2);
    Command::new("kill").arg(child.id().to_string()).status().unwrap();
    assert!(child.wait().unwrap().success());
    assert!(phone.read("record.log").ends_with("\nend\n"));
    assert_eq!(phone.read("calls").lines().last(), Some("SurfaceFlinger --timestats -disable"));
}
