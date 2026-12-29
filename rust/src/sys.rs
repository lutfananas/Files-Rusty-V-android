//! The few libc calls that std does not cover.

use std::ffi::c_int;
use std::sync::atomic::{AtomicBool, Ordering};

static STOP: AtomicBool = AtomicBool::new(false);

unsafe extern "C" {
    fn signal(number: c_int, handler: extern "C" fn(c_int)) -> usize;
    fn setpriority(which: c_int, who: u32, priority: c_int) -> c_int;
}

extern "C" fn on_signal(_: c_int) {
    STOP.store(true, Ordering::Relaxed);
}

/// HUP, INT and TERM end the loop, so that the FPS counter of the system is switched off again.
pub fn catch_stop_signals() {
    for number in [1, 2, 15] {
        // SAFETY: the handler only stores to an atomic, which is allowed in a signal handler.
        unsafe { signal(number, on_signal) };
    }
}

pub fn stop_requested() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub fn lower_priority() {
    // SAFETY: plain values; 0, 0 means this process.
    unsafe { setpriority(0, 0, 10) };
}
