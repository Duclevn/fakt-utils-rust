//! A calendar date, as Java's `LocalDate` writes it (`2026-12-08`).

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

impl Date {
    /// A valid date, or `None`.
    pub fn new(year: i32, month: u32, day: u32) -> Option<Date> {
        let d = Date { year, month, day };
        ((1..=12).contains(&month) && day >= 1 && day <= days_in_month(year, month)).then_some(d)
    }

    /// Parses `yyyy-MM-dd`.
    pub fn parse(s: &str) -> Option<Date> {
        let mut p = s.splitn(3, '-');
        let (y, m, d) = (p.next()?, p.next()?, p.next()?);
        if y.len() != 4 || m.len() != 2 || d.len() != 2 {
            return None;
        }
        Date::new(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)
    }

    /// Days since 1970-01-01.
    pub fn epoch_day(&self) -> i64 {
        days_from_civil(self.year.into(), self.month.into(), self.day.into())
    }

    pub fn from_epoch_day(z: i64) -> Date {
        let z = z + 719468;
        let era = if z >= 0 { z } else { z - 146096 } / 146097;
        let doe = z - era * 146097;
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let y = yoe + era * 400 + if m <= 2 { 1 } else { 0 };
        Date { year: y as i32, month: m, day: d }
    }

    pub fn plus_days(&self, days: i64) -> Date {
        Date::from_epoch_day(self.epoch_day() + days)
    }

    /// Today in UTC.
    pub fn today_utc() -> Date {
        Date::from_epoch_day(unix_seconds(std::time::SystemTime::now()).div_euclid(86_400))
    }

    /// Today in the system's default time zone.
    pub fn today() -> Date {
        let now = std::time::SystemTime::now();
        Date::from_epoch_day((unix_seconds(now) + local_offset_seconds(now)).div_euclid(86_400))
    }
}

/// Days since 1970-01-01 of a proleptic Gregorian date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Seconds since 1970, less than none before.
pub fn unix_seconds(at: std::time::SystemTime) -> i64 {
    match at.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => -(e.duration().as_secs() as i64),
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

impl fmt::Display for Date {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let sign = if self.year < 0 {
            "-"
        } else if self.year > 9999 {
            "+"
        } else {
            ""
        };
        write!(f, "{sign}{:04}-{:02}-{:02}", self.year.abs(), self.month, self.day)
    }
}

/// The offset from UTC of the system's default time zone at `at`, in seconds, as
/// `ZoneId.systemDefault ()` gives it (`TZ`, else the system setting).
pub fn local_offset_seconds(at: std::time::SystemTime) -> i64 {
    platform_offset(unix_seconds(at))
}

/// `ZoneRules.getOffset (LocalDateTime)` of the system's default time zone, for a wall-clock time in seconds since
/// 1970-01-01T00:00: where the clocks change, a time that comes twice or never has the offset from before.
pub fn offset_of_local(local_seconds: i64) -> i64 {
    // No zone is a day from UTC, and none changes its clocks twice in two days.
    const DAY: i64 = 86_400;
    // The system's calendars start in 1601 and end before the year 10000.
    let at = |secs: i64| platform_offset(secs.clamp(-11_644_473_600, 253_402_300_799));
    let (before, after) = (at(local_seconds - DAY), at(local_seconds + DAY));
    if before != after && at(local_seconds - before) != before && at(local_seconds - after) == after { after } else { before }
}

#[cfg(unix)]
fn platform_offset(secs: i64) -> i64 {
    // SAFETY: localtime_r writes into the tm we own and reads only the time value we pass.
    unsafe {
        let t: libc::time_t = secs as libc::time_t;
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&t, &mut tm).is_null() {
            return 0;
        }
        tm.tm_gmtoff as i64
    }
}

#[cfg(windows)]
fn platform_offset(secs: i64) -> i64 {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};
    // FILETIME counts 100 ns since 1601-01-01.
    let ticks = (secs + 11_644_473_600) as u64 * 10_000_000;
    let ft = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: the calls only read and write the structs we own.
    unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&ft, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) == 0 {
            return 0;
        }
        let as_secs = |s: &SYSTEMTIME| -> i64 {
            Date { year: s.wYear as i32, month: s.wMonth as u32, day: s.wDay as u32 }.epoch_day() * 86_400
                + s.wHour as i64 * 3600
                + s.wMinute as i64 * 60
                + s.wSecond as i64
        };
        as_secs(&local) - as_secs(&utc)
    }
}

#[cfg(not(any(unix, windows)))]
fn platform_offset(_secs: i64) -> i64 {
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_days_across_months_and_years() {
        assert_eq!(Date::new(2026, 12, 8).unwrap().plus_days(30).to_string(), "2027-01-07");
        assert_eq!(Date::new(2028, 2, 28).unwrap().plus_days(1).to_string(), "2028-02-29");
        assert_eq!(Date::parse("1970-01-01").unwrap().epoch_day(), 0);
        assert!(Date::parse("2026-02-30").is_none());
        for day in [-719_528, -1, 0, 20_808, 2_932_896] {
            assert_eq!(Date::from_epoch_day(day).epoch_day(), day);
        }
        assert_eq!(Date::from_epoch_day(20_808).to_string(), "2026-12-21");
    }
}
