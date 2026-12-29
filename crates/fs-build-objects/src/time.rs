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
    let (y, m, d) = civil_from_days(days);
    let (h, mi, s, milli) = (
        rest / 3_600_000,
        rest / 60_000 % 60,
        rest / 1000 % 60,
        rest % 1000,
    );
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}.{milli:03}Z")
}

/// The moment of a text written by [`to_text`]; `None` for any other text.
#[must_use]
pub fn from_text(text: &str) -> Option<u128> {
    let b = text.as_bytes();
    if b.len() != 24
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'.'
        || b[23] != b'Z'
    {
        return None;
    }
    let num = |a: usize, z: usize| text.get(a..z)?.parse::<i64>().ok();
    let (y, m, d) = (num(0, 4)?, num(5, 7)?, num(8, 10)?);
    let (h, mi, s, milli) = (num(11, 13)?, num(14, 16)?, num(17, 19)?, num(20, 23)?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || h > 23 || mi > 59 || s > 59 {
        return None;
    }
    let days = days_from_civil(y, m, d);
    // the round trip refuses a day that does not exist (31 February)
    if civil_from_days(days) != (y, m, d) {
        return None;
    }
    let ms = i128::from(days) * MS_DAY + i128::from(((h * 60 + mi) * 60 + s) * 1000 + milli);
    u128::try_from(ms).ok()
}
