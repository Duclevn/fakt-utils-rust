//! The dates, times and durations of XML Schema, as the JDK's validator reads them.

use std::cmp::Ordering;

/// The digits of `text` as a number that fits Java's `int`.
fn int(text: &str) -> Option<i64> {
    let is_int = !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    text.parse().ok().filter(|n| is_int && *n <= i64::from(i32::MAX))
}

/// Takes the two digits that `text` starts with.
fn two(text: &str) -> Option<(i64, &str)> {
    Some((int(text.get(..2)?)?, &text[2..]))
}

fn year(text: &str) -> Option<i64> {
    let (sign, digits) = text.strip_prefix('-').map_or((1, text), |d| (-1, d));
    // One more is there below zero.
    let value = if text == "-2147483648" { Some(1 << 31) } else { int(digits) };
    value.filter(|y| *y != 0 && digits.len() >= 4 && (digits.len() == 4 || !digits.starts_with('0'))).map(|y| sign * y)
}

/// Nothing, "Z", or a difference of at most 14 hours.
fn is_zone(text: &str) -> bool {
    let difference = || {
        let (hours, rest) = two(text.strip_prefix(['+', '-'])?)?;
        let (minutes, rest) = two(rest.strip_prefix(':')?)?;
        Some(rest.is_empty() && minutes < 60 && hours * 60 + minutes <= 14 * 60)
    };
    matches!(text, "" | "Z") || difference().unwrap_or(false)
}

/// Takes a year and a month.
fn take_year_month(text: &str) -> Option<(i64, i64, &str)> {
    let end = 1 + text.get(1..)?.find('-')?;
    let (month, rest) = two(&text[end + 1..])?;
    let year = year(&text[..end])?;
    (1..=12).contains(&month).then_some((year, month, rest))
}

fn is_day(year: i64, month: i64, day: i64) -> bool {
    let last = match month {
        2 if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=last).contains(&day)
}

/// Takes a date.
fn take_date(text: &str) -> Option<&str> {
    let (year, month, rest) = take_year_month(text)?;
    let (day, rest) = two(rest.strip_prefix('-')?)?;
    is_day(year, month, day).then_some(rest)
}

/// The seconds since a fixed day, the digits of their fraction, and whether the time zone is known. `text` is a date, a
/// date with a time, or a year, and a right one.
fn instant(text: &str) -> Option<(i64, &str, bool)> {
    let (day, time) = text.split_once('T').unwrap_or((text, ""));
    let whole = take_year_month(day).and_then(|(year, month, rest)| Some((year, month, two(rest.strip_prefix('-')?)?)));
    let (year, month, day, zone) = match whole {
        Some((year, month, (day, zone))) => (year, month, day, zone),
        None => {
            let end = 1 + day.get(1..)?.find(['Z', '+', '-']).unwrap_or(day.len() - 1);
            (self::year(&day[..end])?, 1, 1, &day[end..])
        }
    };
    let (mut seconds, mut fraction, mut zone) = (0, "", zone);
    if !time.is_empty() {
        let clock = |at: usize| int(time.get(at..at + 2)?);
        seconds = clock(0)? * 3600 + clock(3)? * 60 + clock(6)?;
        zone = &time[8..];
        if let Some(after) = zone.strip_prefix('.') {
            let digits;
            (digits, zone) = after.split_at(after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len()));
            fraction = digits.trim_end_matches('0');
        }
    }
    if zone.len() == 6 {
        let difference = int(&zone[1..3])? * 3600 + int(&zone[4..])? * 60;
        seconds -= if zone.starts_with('-') { -difference } else { difference };
    }
    // The days of a calendar whose year begins in March, so that a leap day is its last.
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + (month * 153 + 2) / 5 + day;
    Some((days * 86_400 + seconds, fraction, !zone.is_empty()))
}

/// Which of two dates, dates with a time or years is the earlier one. When only one of them has a time zone, they can be
/// compared where they are more than 14 hours apart.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    const MARGIN: i64 = 14 * 3600;
    let (a, fraction, has_zone) = instant(a)?;
    let (b, other_fraction, other_has_zone) = instant(b)?;
    let order = |shift: i64| (a + shift, fraction).cmp(&(b, other_fraction));
    if has_zone == other_has_zone {
        return Some(order(0));
    }
    Some(order(MARGIN)).filter(|o| o.is_lt()).or(Some(order(-MARGIN)).filter(|o| o.is_gt()))
}

pub fn is_date(text: &str) -> bool {
    take_date(text).is_some_and(is_zone)
}

pub fn is_time(text: &str) -> bool {
    let time = || {
        let (hour, rest) = two(text)?;
        let (minute, rest) = two(rest.strip_prefix(':')?)?;
        let (second, mut rest) = two(rest.strip_prefix(':')?)?;
        let mut fraction = "";
        if let Some(after) = rest.strip_prefix('.') {
            (fraction, rest) = after.split_at(after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len()));
            if fraction.is_empty() {
                return None;
            }
        }
        let midnight = hour == 24 && minute == 0 && second == 0 && fraction.bytes().all(|b| b == b'0');
        Some((hour < 24 && minute < 60 && second < 60 || midnight) && is_zone(rest))
    };
    time().unwrap_or(false)
}

pub fn is_date_time(text: &str) -> bool {
    text.split_once('T').is_some_and(|(date, time)| take_date(date) == Some("") && is_time(time))
}

pub fn is_year(text: &str) -> bool {
    let from = usize::from(text.starts_with('-'));
    let end = text[from..].find(['Z', '+', '-']).map_or(text.len(), |at| from + at);
    year(&text[..end]).is_some() && is_zone(&text[end..])
}

pub fn is_year_month(text: &str) -> bool {
    take_year_month(text).is_some_and(|(_, _, rest)| is_zone(rest))
}

pub fn is_month(text: &str) -> bool {
    // An older edition of the standard has two more hyphens.
    text.strip_prefix("--").and_then(two).is_some_and(|(month, rest)| (1..=12).contains(&month) && is_zone(rest.strip_prefix("--").unwrap_or(rest)))
}

pub fn is_month_day(text: &str) -> bool {
    let date = || {
        let (month, rest) = two(text.strip_prefix("--")?)?;
        let (day, rest) = two(rest.strip_prefix('-')?)?;
        Some((1..=12).contains(&month) && is_day(2000, month, day) && is_zone(rest))
    };
    date().unwrap_or(false)
}

pub fn is_day_of_month(text: &str) -> bool {
    text.strip_prefix("---").and_then(two).is_some_and(|(day, rest)| (1..=31).contains(&day) && is_zone(rest))
}

pub fn is_duration(text: &str) -> bool {
    let parts = |mut text: &str, units: &str| {
        for unit in units.chars() {
            let Some((number, rest)) = text.split_once(unit) else { continue };
            let (whole, fraction) = if unit == 'S' { number.split_once('.').unwrap_or((number, "0")) } else { (number, "0") };
            let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
            if if unit == 'S' { !digits(whole) || fraction.is_empty() || !digits(fraction) || number.is_empty() } else { int(whole).is_none() } {
                return false;
            }
            text = rest;
        }
        text.is_empty()
    };
    let Some(rest) = text.strip_prefix('-').unwrap_or(text).strip_prefix('P') else { return false };
    match rest.split_once('T') {
        Some((date, time)) => !time.is_empty() && parts(date, "YMD") && parts(time, "HMS"),
        None => !rest.is_empty() && parts(rest, "YMD"),
    }
}
