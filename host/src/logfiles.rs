//! The app's log as one file a day (host-YYYY-MM-DD.log), kept for a month; host.log points at today's.

/// A calendar day.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Day {
    pub y: i32,
    pub m: u32,
    pub d: u32,
}

/// The file of a day.
pub fn day_file(day: Day) -> String {
    format!("host-{:04}-{:02}-{:02}.log", day.y, day.m, day.d)
}

/// The day a log file belongs to (host-YYYY-MM-DD.log, or with a suffix before .log); None for other files.
pub fn day_of(name: &str) -> Option<Day> {
    let rest = name.strip_prefix("host-")?;
    if !rest.ends_with(".log") || rest.len() < 14 {
        return None;
    }
    let (date, _) = rest.split_at(10);
    let b = date.as_bytes();
    if b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let y = date[..4].parse().ok()?;
    let m = date[5..7].parse().ok()?;
    let d = date[8..10].parse().ok()?;
    ((1..=12).contains(&m) && (1..=31).contains(&d)).then_some(Day { y, m, d })
}

/// Days since 1970-01-01 (the proleptic Gregorian calendar).
fn days(day: Day) -> i64 {
    let y = day.y as i64 - if day.m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (day.m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day.d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The log files among `names` older than `keep` days before `today` (today's is day 0).
pub fn to_prune(names: &[String], today: Day, keep: i64) -> Vec<String> {
    names.iter().filter(|n| day_of(n).is_some_and(|d| days(today) - days(d) >= keep)).cloned().collect()
}

#[cfg(unix)]
fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Today on this computer's clock.
#[cfg(unix)]
pub fn local_today() -> Day {
    local_day(unix_now())
}

/// Hours, minutes and seconds on this computer's clock.
#[cfg(unix)]
pub fn local_clock() -> (u32, u32, u32) {
    let tm = local(unix_now());
    (tm.hour as u32, tm.min as u32, tm.sec as u32)
}

#[cfg(windows)]
pub fn local_today() -> Day {
    let t = system_time();
    Day { y: t[0] as i32, m: t[1] as u32, d: t[3] as u32 }
}

#[cfg(windows)]
pub fn local_clock() -> (u32, u32, u32) {
    let t = system_time();
    (t[4] as u32, t[5] as u32, t[6] as u32)
}

/// SYSTEMTIME: year, month, weekday, day, hour, minute, second, millisecond.
#[cfg(windows)]
fn system_time() -> [u16; 8] {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetLocalTime(out: *mut [u16; 8]);
    }
    let mut t = [0u16; 8];
    unsafe { GetLocalTime(&mut t) };
    t
}

/// The local day of a moment (seconds since 1970).
#[cfg(unix)]
pub fn local_day(secs: i64) -> Day {
    let tm = local(secs);
    Day { y: tm.year + 1900, m: tm.mon as u32 + 1, d: tm.mday as u32 }
}

#[cfg(unix)]
#[repr(C)]
struct Tm {
    sec: i32,
    min: i32,
    hour: i32,
    mday: i32,
    mon: i32,
    year: i32,
    wday: i32,
    yday: i32,
    isdst: i32,
    gmtoff: std::ffi::c_long,
    zone: *const std::ffi::c_char,
}

#[cfg(unix)]
fn local(secs: i64) -> Tm {
    extern "C" {
        fn localtime_r(t: *const i64, out: *mut Tm) -> *mut Tm;
    }
    let mut tm: Tm = unsafe { std::mem::zeroed() };
    unsafe { localtime_r(&secs, &mut tm) };
    tm
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEC20: Day = Day { y: 2026, m: 12, d: 20 };

    #[test]
    fn the_clock_is_plausible() {
        let (h, m, s) = local_clock();
        assert!(h < 24 && m < 60 && s <= 60, "{h}:{m}:{s}"); // 60: a leap second
        // the local day is the UTC day or one beside it
        let utc = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 / 86_400;
        assert!((days(local_today()) - utc).abs() <= 1);
    }

    #[test]
    fn one_file_a_day() {
        assert_eq!(day_file(DEC20), "host-2026-12-20.log");
        assert_eq!(day_file(Day { y: 2027, m: 1, d: 5 }), "host-2027-01-05.log");
        assert_eq!(day_of("host-2026-12-20.log"), Some(DEC20));
        assert_eq!(day_of("host-2026-12-19-old.log"), Some(Day { y: 2026, m: 12, d: 19 })); // a migrated one
        for other in ["host.log", "host.log.1", "host-2026-13-01.log", "host-2026-12.log", "notes.txt", "host-20261220.log"] {
            assert_eq!(day_of(other), None, "{other}");
        }
    }

    #[test]
    fn a_month_is_kept() {
        let names: Vec<String> = ["host-2026-12-20.log", "host-2026-11-21.log", "host-2026-11-20.log", "host-2026-10-01.log", "host.log", "other.txt"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        // 29 days back stays, 30 and more go; files that are not day logs are never touched
        assert_eq!(to_prune(&names, DEC20, 30), vec!["host-2026-11-20.log".to_string(), "host-2026-10-01.log".to_string()]);
        // across a year and a leap day
        assert_eq!(days(Day { y: 2028, m: 3, d: 1 }) - days(Day { y: 2028, m: 2, d: 28 }), 2);
        assert_eq!(days(Day { y: 2027, m: 1, d: 1 }) - days(DEC20), 12);
        assert_eq!(days(Day { y: 1970, m: 1, d: 1 }), 0);
    }
}
