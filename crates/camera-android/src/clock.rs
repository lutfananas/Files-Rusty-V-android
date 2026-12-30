//! Android counts time in several ways; films and sound have to agree on one.
fn read(id: i32) -> i64 {
    let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: fills the struct it is given.
    unsafe { libc::clock_gettime(id, &mut t) };
    t.tv_sec as i64 * 1_000_000 + t.tv_nsec as i64 / 1000
}
/// Microseconds on the steady clock that stands still while the phone sleeps.
pub fn us() -> i64 {
    read(libc::CLOCK_MONOTONIC)
}
/// Some cameras count the time asleep too. Brings a stamp onto the clock of [`us`].
pub fn mono(t: i64) -> i64 {
    let (m, b) = (us(), read(libc::CLOCK_BOOTTIME));
    if (t - b).abs() < (t - m).abs() { t - (b - m) } else { t }
}
/// Milliseconds since 1970.
pub fn wall() -> i64 {
    read(libc::CLOCK_REALTIME) / 1000
}
/// "2026:12:30 17:15:02", as EXIF writes it.
pub fn text(ms: i64) -> String {
    let d = lumina::util::date(ms, 0);
    let s = ms.div_euclid(1000).rem_euclid(86_400);
    format!("{:04}:{:02}:{:02} {:02}:{:02}:{:02}", d.y, d.m, d.d, s / 3600, s / 60 % 60, s % 60)
}
