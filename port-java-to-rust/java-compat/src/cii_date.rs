//! The dates of a CII invoice: `EEN16931DateFormatCode` of en16931-basics, which reads them with the JDK's
//! `DateTimeFormatter`.

use crate::Date;

pub const CODES: [&str; 8] = ["2", "3", "4", "101", "102", "103", "105", "208"];

fn num(t: &str) -> Option<i32> {
    t.bytes().all(|b| b.is_ascii_digit()).then(|| t.parse().ok()).flatten()
}

/// `ResolverStyle.SMART`: the 31st of a shorter month is its last day.
fn resolve(year: i32, month: i32, day: i32) -> Option<Date> {
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    (28..=31).rev().find_map(|last| Date::new(year, month as u32, last.min(day as u32)))
}

/// `uuuu`: four digits, or more after a sign.
fn year(t: &str) -> Option<i32> {
    let (sign, number) = match t.as_bytes().first()? {
        b'-' => (-1, &t[1..]),
        b'+' if t.len() > 5 => (1, &t[1..]),
        _ if t.len() == 4 => (1, t),
        _ => return None,
    };
    let year = num(number).filter(|y| number.len() >= 4 && (sign > 0 || *y != 0))?;
    (year <= 999_999_999).then_some(sign * year)
}

/// `uuuuMMdd`.
fn full(s: &str) -> Option<Date> {
    let at = s.len().checked_sub(4)?;
    resolve(year(&s[..at])?, num(&s[at..at + 2])?, num(&s[at + 2..])?)
}

/// `parseLocalDate`: the date of `s` in the format of this code (UNTDID 2379).
pub fn parse_local_date(s: &str, code: &str) -> Option<Date> {
    if !s.is_ascii() {
        return None;
    }
    let two = |i: usize| s.get(2 * i..2 * i + 2).and_then(num);
    match (code, s.len()) {
        ("102", _) => full(s),
        ("4", 8..) => resolve(year(&s[4..])?, two(1)?, two(0)?),
        ("2", 6) => resolve(2000 + two(2)?, two(1)?, two(0)?),
        ("3", 6) => resolve(2000 + two(2)?, two(0)?, two(1)?),
        ("101", 6) => resolve(2000 + two(0)?, two(1)?, two(2)?),
        ("103", 5) => {
            let (y, week, day) = (2000 + two(0)?, two(1)?, num(&s[4..])?);
            if !(1..=53).contains(&week) || !(1..=7).contains(&day) {
                return None;
            }
            // The week of 4 January is the first; 1970-01-01 was a Thursday.
            let fourth = Date::new(y, 1, 4)?;
            let weekday = (fourth.epoch_day() + 3).rem_euclid(7);
            Some(fourth.plus_days(i64::from(week - 1) * 7 + i64::from(day - 1) - weekday))
        }
        ("105", 5) => {
            let (y, day) = (2000 + two(0)?, num(&s[2..])?);
            let days = if Date::new(y, 2, 29).is_some() { 366 } else { 365 };
            (1..=days).contains(&day).then_some(Date::new(y, 1, 1)?.plus_days(i64::from(day) - 1))
        }
        ("208", _) => parse_date_time(s).map(|(date, _)| date),
        _ => None,
    }
}

/// `parseDateTime`: a value of format 208 (`uuuuMMddHHmmssZ`) as its date and the `toString ()` of its `OffsetTime`.
/// 24:00:00 is the midnight that starts the next day.
pub fn parse_date_time(s: &str) -> Option<(Date, String)> {
    if !s.is_ascii() || s.len() < 19 {
        return None;
    }
    let (rest, offset) = s.split_at(s.len() - 5);
    let (day, time) = rest.split_at(rest.len() - 6);
    let part = |i: usize| num(&time[2 * i..2 * i + 2]);
    let (hour, minute, second) = (part(0)?, part(1)?, part(2)?);
    let (zone_hour, zone_minute) = (num(&offset[1..3])?, num(&offset[3..])?);
    if !matches!(offset.as_bytes()[0], b'+' | b'-') || zone_minute > 59 || zone_hour * 60 + zone_minute > 18 * 60 {
        return None;
    }
    let is_midnight = (hour, minute, second) == (24, 0, 0);
    if !is_midnight && (hour > 23 || minute > 59 || second > 59) {
        return None;
    }
    let mut text = format!("{:02}:{minute:02}", hour % 24);
    if second > 0 {
        text += &format!(":{second:02}");
    }
    text += &if (zone_hour, zone_minute) == (0, 0) { "Z".to_string() } else { format!("{}{zone_hour:02}:{zone_minute:02}", &offset[..1]) };
    Some((full(day)?.plus_days(i64::from(is_midnight)), text))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// tools/rule-parity/Values.java writes the file: what Java reads each of the values as.
    #[test]
    fn reads_the_dates_java_reads() {
        let mut lines = 0;
        for line in include_str!("../tests/dates.tsv").lines() {
            let [code, text, expected] = line.split('\t').collect::<Vec<_>>()[..] else { panic!("{line}") };
            let time = if code == "208" { parse_date_time(text).map(|(_, t)| format!(" {t}")).unwrap_or_default() } else { String::new() };
            let date = parse_local_date(text, code).map_or("null".to_string(), |d| d.to_string());
            assert_eq!(date + &time, expected, "{code} {text}");
            lines += 1;
        }
        assert!(lines > 400);
    }
}
