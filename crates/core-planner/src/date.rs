//! Civil-calendar helpers (no time-zone database): dates are `YYYY-MM-DD`, times `HH:MM`,
//! time zones are fixed minute offsets east of UTC supplied by the caller.

use core_domain::UnixMillis;

const MS_PER_MIN: i64 = 60_000;
const MS_PER_DAY: i64 = 86_400_000;

/// Days since 1970-01-01 of a proleptic Gregorian date (Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from((m + 9) % 12);
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of [`days_from_civil`].
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    // d is in 1..=31 and m in 1..=12 by construction, so the narrowing is lossless.
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let y = yoe + era * 400 + i64::from(m <= 2);
    (y, m, d)
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        _ => 28,
    }
}

/// True when `(y, m, d)` is a real calendar date.
pub fn valid_ymd(y: i64, m: u32, d: u32) -> bool {
    (1..=12).contains(&m) && d >= 1 && d <= days_in_month(y, m)
}

/// Strict `YYYY-MM-DD` parse; `None` for impossible dates.
pub fn parse_date(s: &str) -> Option<(i64, u32, u32)> {
    let b = s.as_bytes();
    if b.len() != 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    if !b
        .iter()
        .enumerate()
        .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit())
    {
        return None;
    }
    let y: i64 = s[0..4].parse().ok()?;
    let m: u32 = s[5..7].parse().ok()?;
    let d: u32 = s[8..10].parse().ok()?;
    valid_ymd(y, m, d).then_some((y, m, d))
}

pub fn is_valid_date(s: &str) -> bool {
    parse_date(s).is_some()
}

pub fn format_ymd(y: i64, m: u32, d: u32) -> String {
    format!("{y:04}-{m:02}-{d:02}")
}

/// Days since the epoch of a `YYYY-MM-DD` string.
pub fn days_of(date: &str) -> Option<i64> {
    parse_date(date).map(|(y, m, d)| days_from_civil(y, m, d))
}

pub fn date_of_days(days: i64) -> String {
    let (y, m, d) = civil_from_days(days);
    format_ymd(y, m, d)
}

/// `date` shifted by `n` days (negative allowed).
pub fn add_days(date: &str, n: i64) -> Option<String> {
    days_of(date).map(|z| date_of_days(z + n))
}

/// ISO weekday: 1 = Monday .. 7 = Sunday.
pub fn weekday(date: &str) -> Option<u8> {
    // 1970-01-01 was a Thursday (4).
    let z = days_of(date)?;
    u8::try_from((z + 3).rem_euclid(7) + 1).ok()
}

/// Strict `HH:MM` (24 h, zero padded) to minutes since midnight.
pub fn parse_time(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    if ![0, 1, 3, 4].iter().all(|&i| b[i].is_ascii_digit()) {
        return None;
    }
    let h: u32 = s[0..2].parse().ok()?;
    let m: u32 = s[3..5].parse().ok()?;
    (h < 24 && m < 60).then_some(h * 60 + m)
}

pub fn is_valid_time(s: &str) -> bool {
    parse_time(s).is_some()
}

pub fn format_time(minutes: u32) -> String {
    format!("{:02}:{:02}", minutes / 60 % 24, minutes % 60)
}

/// UTC milliseconds of local `date` + `minutes` in a zone `tz_offset_min` minutes east of UTC.
pub fn local_ms(date: &str, minutes: u32, tz_offset_min: i32) -> Option<UnixMillis> {
    let days = days_of(date)?;
    Some(days * MS_PER_DAY + (i64::from(minutes) - i64::from(tz_offset_min)) * MS_PER_MIN)
}

fn shifted(ms: UnixMillis, tz_offset_min: i32) -> i64 {
    ms + i64::from(tz_offset_min) * MS_PER_MIN
}

/// Local civil date of an instant.
pub fn local_date_of(ms: UnixMillis, tz_offset_min: i32) -> String {
    date_of_days(shifted(ms, tz_offset_min).div_euclid(MS_PER_DAY))
}

/// Local minutes since midnight of an instant.
pub fn local_minutes_of(ms: UnixMillis, tz_offset_min: i32) -> u32 {
    // The quotient is in 0..1440.
    (shifted(ms, tz_offset_min).rem_euclid(MS_PER_DAY) / MS_PER_MIN) as u32
}

/// `YYYYMMDDTHHMMSSZ` of an instant in UTC (iCalendar DTSTAMP).
pub fn utc_stamp(ms: UnixMillis) -> String {
    let date = local_date_of(ms, 0).replace('-', "");
    let secs = ms.rem_euclid(MS_PER_DAY) / 1000;
    format!(
        "{date}T{:02}{:02}{:02}Z",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// Monday of the ISO week containing `date`.
pub fn week_start(date: &str) -> Option<String> {
    let wd = i64::from(weekday(date)?);
    add_days(date, 1 - wd)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn civil_round_trips_and_weekdays() {
        assert_eq!(days_of("1970-01-01"), Some(0));
        assert_eq!(date_of_days(days_of("2026-11-22").unwrap()), "2026-11-22");
        assert_eq!(weekday("2026-11-22"), Some(7)); // Sunday
        assert_eq!(weekday("2026-11-23"), Some(1));
        assert_eq!(weekday("1970-01-01"), Some(4));
        assert_eq!(add_days("2026-12-31", 1).as_deref(), Some("2027-01-01"));
        assert_eq!(add_days("2024-03-01", -1).as_deref(), Some("2024-02-29"));
        assert_eq!(week_start("2026-11-22").as_deref(), Some("2026-11-16"));
    }

    #[test]
    fn strict_parsing() {
        assert!(is_valid_date("2024-02-29"));
        assert!(!is_valid_date("2023-02-29"));
        assert!(!is_valid_date("2026-1-05"));
        assert!(!is_valid_date("2026-13-01"));
        assert_eq!(parse_time("09:30"), Some(570));
        assert_eq!(parse_time("9:30"), None);
        assert_eq!(parse_time("24:00"), None);
        assert_eq!(parse_time("12:60"), None);
        assert_eq!(format_time(570), "09:30");
    }

    #[test]
    fn instants_and_offsets() {
        // 2026-11-22 10:30 at UTC+1 is 09:30Z.
        let ms = local_ms("2026-11-22", 630, 60).unwrap();
        assert_eq!(utc_stamp(ms), "20261122T093000Z");
        assert_eq!(local_date_of(ms, 60), "2026-11-22");
        assert_eq!(local_minutes_of(ms, 60), 630);
        // 23:30Z is already tomorrow at UTC+1.
        let late = local_ms("2026-11-22", 23 * 60 + 30, 0).unwrap();
        assert_eq!(local_date_of(late, 60), "2026-11-23");
        assert_eq!(local_date_of(late, -60), "2026-11-22");
        assert_eq!(local_minutes_of(late, 60), 30);
    }
}
