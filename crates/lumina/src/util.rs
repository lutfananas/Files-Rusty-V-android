//! Dates and the two interface languages.
use std::sync::atomic::{AtomicBool, Ordering};

static INDONESIAN: AtomicBool = AtomicBool::new(false);
pub fn set_indonesian(on: bool) {
    INDONESIAN.store(on, Ordering::Relaxed);
}
pub fn indonesian() -> bool {
    INDONESIAN.load(Ordering::Relaxed)
}
/// Picks the English or Indonesian text.
pub fn tr(en: &'static str, id: &'static str) -> &'static str {
    if indonesian() { id } else { en }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash, PartialOrd, Ord)]
pub struct Date {
    pub y: i32,
    pub m: u8,
    pub d: u8,
}
pub const DAY: i64 = 86_400_000;

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
pub fn date(ms: i64, offset: i64) -> Date {
    let z = (ms + offset).div_euclid(DAY) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    Date { y: (yoe + era * 400 + (m <= 2) as i64) as i32, m, d }
}
pub fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
/// (hour, minute)
pub fn clock(ms: i64, offset: i64) -> (u32, u32) {
    let s = (ms + offset).rem_euclid(DAY) / 60_000;
    ((s / 60) as u32, (s % 60) as u32)
}
/// 0 = Sunday
pub fn weekday(ms: i64, offset: i64) -> usize {
    ((ms + offset).div_euclid(DAY) + 4).rem_euclid(7) as usize
}

const M_EN: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const M_ID: [&str; 12] = ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];
const D_EN: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
const D_ID: [&str; 7] = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];

pub fn month(m: u8) -> &'static str {
    let i = (m as usize).clamp(1, 12) - 1;
    tr(M_EN[i], M_ID[i])
}
pub fn month_short(m: u8) -> &'static str {
    &month(m)[..3]
}
pub fn long_date(d: Date) -> String {
    format!("{} {} {}", d.d, month(d.m), d.y)
}
pub fn day_name(ms: i64, offset: i64) -> &'static str {
    let i = weekday(ms, offset);
    tr(D_EN[i], D_ID[i])
}
/// "Today", "Yesterday", a weekday within the last week, or a date.
pub fn friendly(ms: i64, now: i64, offset: i64) -> String {
    let diff = (now + offset).div_euclid(DAY) - (ms + offset).div_euclid(DAY);
    let d = date(ms, offset);
    match diff {
        0 => tr("Today", "Hari Ini").into(),
        1 => tr("Yesterday", "Kemarin").into(),
        2..=6 => day_name(ms, offset).into(),
        _ if d.y == date(now, offset).y => format!("{} {}", d.d, month(d.m)),
        _ => format!("{} {} {}", d.d, month_short(d.m), d.y),
    }
}
/// The span of a set of photos: "3 – 7 March 2026".
pub fn span(a: i64, b: i64, offset: i64) -> String {
    let (a, b) = (date(a.min(b), offset), date(a.max(b), offset));
    if a == b {
        long_date(a)
    } else if (a.y, a.m) == (b.y, b.m) {
        format!("{} – {} {} {}", a.d, b.d, month(a.m), a.y)
    } else if a.y == b.y {
        format!("{} {} – {} {} {}", a.d, month_short(a.m), b.d, month_short(b.m), a.y)
    } else {
        format!("{} {} – {} {}", month_short(a.m), a.y, month_short(b.m), b.y)
    }
}
/// Same with short month names, for tight headers.
pub fn span_short(a: i64, b: i64, offset: i64) -> String {
    let (x, y) = (date(a.min(b), offset), date(a.max(b), offset));
    if x == y {
        format!("{} {} {}", x.d, month_short(x.m), x.y)
    } else if (x.y, x.m) == (y.y, y.m) {
        format!("{} – {} {} {}", x.d, y.d, month_short(x.m), x.y)
    } else {
        span(a, b, offset)
    }
}
pub fn duration(ms: u32) -> String {
    let s = (ms + 500) / 1000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}
pub fn bytes(n: u64) -> String {
    match n {
        0..=999_999 => format!("{} KB", n.div_ceil(1000)),
        1_000_000..=999_999_999 => format!("{:.1} MB", n as f64 / 1e6),
        _ => format!("{:.2} GB", n as f64 / 1e9),
    }
}
pub fn count(n: usize) -> String {
    let s = n.to_string();
    let sep = if indonesian() { '.' } else { ',' };
    let mut o = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            o.push(sep);
        }
        o.push(c);
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates_round_trip() {
        for n in (-40_000..60_000).step_by(37) {
            let d = date(n * DAY, 0);
            assert_eq!(days(d.y as i64, d.m as i64, d.d as i64), n);
        }
        assert_eq!(date(1_798_588_800_000, 0), Date { y: 2026, m: 12, d: 30 });
        assert_eq!(weekday(1_798_588_800_000, 0), 3); // Wednesday
        // 20:00 UTC is already tomorrow in Jakarta.
        assert_eq!(date(1_798_588_800_000 + 20 * 3_600_000, 7 * 3_600_000).d, 31);
    }
    #[test]
    fn formats() {
        assert_eq!(duration(65_400), "1:05");
        assert_eq!(count(1234567), "1,234,567");
        assert_eq!(span(0, 3 * DAY, 0), "1 – 4 January 1970");
    }
}
