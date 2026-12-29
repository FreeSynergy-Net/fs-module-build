//! A moment as the text of a dateTime field and back.
//!
//! Pattern: Value conversion. The run keeps milliseconds since the epoch; the host stores a dateTime as RFC 3339 UTC with milliseconds
//! (`2026-12-29T00:00:00.000Z`). Only this one shape is written and read; anything else is not a moment.

const MS_DAY: i128 = 86_400_000;

/// The days since 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day count since 1970-01-01.
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Milliseconds since the epoch as `YYYY-MM-DDTHH:MM:SS.mmmZ` (years 0 to 9999; later moments are written as the last one).
#[must_use]
pub fn to_text(ms: u128) -> String {
    let ms = i128::try_from(ms)
        .unwrap_or(i128::MAX)
        .min(253_402_300_799_999);
    let days = i64::try_from(ms.div_euclid(MS_DAY)).unwrap_or(0);
    let rest = ms.rem_euclid(MS_DAY);
    let (year, month, day) = civil_from_days(days);
    let hour = rest / 3_600_000;
    let minute = rest / 60_000 % 60;
    let second = rest / 1000 % 60;
    let milli = rest % 1000;
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milli:03}Z")
}

/// The moment of a text written by [`to_text`]; `None` for any other text.
#[must_use]
pub fn from_text(text: &str) -> Option<u128> {
    let bytes = text.as_bytes();
    if bytes.len() != 24
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'.'
        || bytes[23] != b'Z'
    {
        return None;
    }
    let number = |from: usize, to: usize| text.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let hour = number(11, 13)?;
    let minute = number(14, 16)?;
    let second = number(17, 19)?;
    let milli = number(20, 23)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
    {
        return None;
    }
    let days = days_from_civil(year, month, day);
    // the round trip refuses a day that does not exist (31 February)
    if civil_from_days(days) != (year, month, day) {
        return None;
    }
    let ms =
        i128::from(days) * MS_DAY + i128::from(((hour * 60 + minute) * 60 + second) * 1000 + milli);
    u128::try_from(ms).ok()
}
