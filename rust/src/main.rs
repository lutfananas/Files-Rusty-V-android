//! `bridge record LOG PACKAGE SECONDS STEP` samples a game from outside, as root.
//!
//! Nothing is injected into the game and its memory is not read. The app creates LOG; it is only
//! appended to, so that it keeps the app's owner and SELinux label. Removing LOG.run stops the
//! recording. BRIDGE_ROOT is a path prefix used by the tests.

mod dump;
mod sample;
mod sys;

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread::sleep;
use std::time::{Duration, Instant};

const TIMESTATS: &str = "SurfaceFlinger";
/// Closed for this long: the session is over.
const GONE: Duration = Duration::from_secs(30);

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [mode, log, game, seconds, step] = args.as_slice() else {
        return usage();
    };
    let (Ok(seconds), Ok(step)) = (seconds.parse(), step.parse::<u64>()) else {
        return usage();
    };
    if mode != "record" || step == 0 {
        return usage();
    }
    match record(Path::new(log), game, Duration::from_secs(seconds), Duration::from_secs(step)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("bridge: {log}: {e}");
            ExitCode::FAILURE
        }
    }
}

fn usage() -> ExitCode {
    eprintln!("usage: bridge record LOG PACKAGE SECONDS STEP");
    ExitCode::from(2)
}

fn record(log: &Path, game: &str, length: Duration, step: Duration) -> std::io::Result<()> {
    let root = PathBuf::from(std::env::var_os("BRIDGE_ROOT").unwrap_or_else(|| "/".into()));
    let mut out = OpenOptions::new().append(true).open(log)?;
    let running = PathBuf::from(format!("{}.run", log.display()));

    sys::catch_stop_signals();
    step_aside(&root);

    let frames = dump::Service::find(TIMESTATS);
    let thermal = dump::Service::find("thermalservice");
    let mut text = Vec::new();
    let mut sampler = sample::Sampler::new(&root, game);
    let via = if frames.is_direct() { "binder" } else { "dumpsys" };
    writeln!(out, "bridge game={game} step={} via={via}", step.as_secs())?;

    let reset = |text: &mut Vec<u8>| frames.dump(&["--timestats", "-clear", "-enable"], text);
    reset(&mut text);
    let start = Instant::now();
    let mut next = start + step;
    let mut seen = start;
    let mut result = Ok(());
    while start.elapsed() < length && running.exists() && !sys::stop_requested() {
        sleep(next.saturating_duration_since(Instant::now()));
        // After a long pause, continue from now instead of catching up in a burst.
        next = (next + step).max(Instant::now());

        frames.dump(&["--timestats", "-dump"], &mut text);
        let layer = sample::busiest_layer(&text, game);
        reset(&mut text);
        // This one also asks the vendor's thermal service, so it is read less often.
        let status = sampler.wants_thermal_status().then(|| {
            thermal.dump(&[], &mut text);
            sample::thermal_status(&text)
        });
        let line = sampler.line(start.elapsed(), &layer, status.flatten());
        result = out.write_all(line.as_bytes());
        if result.is_err() {
            break;
        }
        if sampler.game_is_running() {
            seen = Instant::now();
        } else if seen.elapsed() >= GONE {
            break;
        }
    }
    frames.dump(&["--timestats", "-disable"], &mut text);
    let _ = fs::remove_file(&running);
    result?;
    writeln!(out, "end")
}

/// Leaves the resources of the phone to the game.
fn step_aside(root: &Path) {
    let me = std::process::id().to_string();
    // With KernelSU this process sits in the app's cgroup, which Android freezes behind the game.
    let _ = fs::write(root.join("sys/fs/cgroup/cgroup.procs"), &me);
    // The small cores.
    let _ = fs::write(root.join("dev/cpuset/background/cgroup.procs"), &me);
    sys::lower_priority();
}
