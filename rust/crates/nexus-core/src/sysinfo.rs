//! Readings an unprivileged Android app may take. Total CPU load is not among them:
//! /proc/stat has been closed to apps since Android 8, so clock speeds are reported instead.

use serde::Serialize;
use std::{fs, path::Path};

#[derive(Debug, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Core {
    pub current_khz: u64,
    pub max_khz: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    /// Empty when the device does not expose clock speeds.
    pub cores: Vec<Core>,
    /// CPU time used by this process so far, in milliseconds.
    pub process_cpu_ms: u64,
}

pub fn snapshot() -> Snapshot {
    Snapshot { cores: cores(Path::new("/sys/devices/system/cpu")), process_cpu_ms: process_cpu_ms().unwrap_or(0) }
}

fn cores(base: &Path) -> Vec<Core> {
    let read = |i: u32, f: &str| -> Option<u64> {
        fs::read_to_string(base.join(format!("cpu{i}/cpufreq/{f}"))).ok()?.trim().parse().ok()
    };
    (0..64)
        .take_while(|i| base.join(format!("cpu{i}")).is_dir())
        .filter_map(|i| {
            let max_khz = read(i, "cpuinfo_max_freq").filter(|&m| m > 0)?;
            // A core that is switched off has no current speed.
            Some(Core { current_khz: read(i, "scaling_cur_freq").unwrap_or(0), max_khz })
        })
        .collect()
}

#[cfg(unix)]
fn process_cpu_ms() -> Option<u64> {
    // SAFETY: all-zero bytes are a valid rusage.
    let mut u: libc::rusage = unsafe { std::mem::zeroed() };
    // SAFETY: `u` is a valid, writable rusage for the duration of the call.
    if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) } != 0 {
        return None;
    }
    let ms = |t: libc::timeval| t.tv_sec as u64 * 1000 + t.tv_usec as u64 / 1000;
    Some(ms(u.ru_utime) + ms(u.ru_stime))
}

#[cfg(not(unix))]
fn process_cpu_ms() -> Option<u64> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_cores_and_tolerates_gaps() {
        let d = tempfile::tempdir().unwrap();
        for i in 0..3 {
            fs::create_dir_all(d.path().join(format!("cpu{i}/cpufreq"))).unwrap();
        }
        let put = |f: &str, v: &str| fs::write(d.path().join(f), v).unwrap();
        put("cpu0/cpufreq/cpuinfo_max_freq", "3000000\n");
        put("cpu0/cpufreq/scaling_cur_freq", "1200000\n");
        put("cpu2/cpufreq/cpuinfo_max_freq", "2000000\n");
        assert_eq!(
            cores(d.path()),
            [Core { current_khz: 1_200_000, max_khz: 3_000_000 }, Core { current_khz: 0, max_khz: 2_000_000 }]
        );
        assert!(cores(&d.path().join("gone")).is_empty());
    }
}
