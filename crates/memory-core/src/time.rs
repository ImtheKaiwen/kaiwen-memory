//! UTC time helpers (microseconds since the Unix epoch, RFC 3339 rendering and validation).

use std::time::{SystemTime, UNIX_EPOCH};

pub fn now_us() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as i64)
}

fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `2026-12-03T10:00:00.123456Z`
pub fn rfc3339_from_us(us: i64) -> String {
    let secs = us.div_euclid(1_000_000);
    let micros = us.rem_euclid(1_000_000);
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{micros:06}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Strict check of `YYYY-MM-DDTHH:MM:SS[.fraction]Z` (UTC only).
pub fn is_rfc3339_utc(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() || b[b.len() - 1] != b'Z' {
        return false;
    }
    let digit = |i: usize| b[i].is_ascii_digit();
    let num = |a: usize, z: usize| s[a..z].parse::<u32>().unwrap_or(99);
    if ![0, 1, 2, 3, 5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
        .iter()
        .all(|i| digit(*i))
    {
        return false;
    }
    if ![(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')]
        .iter()
        .all(|(i, c)| b[*i] == *c)
    {
        return false;
    }
    let tail = &s[19..s.len() - 1];
    let frac_ok = tail.is_empty()
        || (tail.starts_with('.')
            && tail.len() > 1
            && tail[1..].bytes().all(|c| c.is_ascii_digit()));
    frac_ok
        && (1..=12).contains(&num(5, 7))
        && (1..=31).contains(&num(8, 10))
        && num(11, 13) < 24
        && num(14, 16) < 60
        && num(17, 19) < 61
}

fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = i64::from(if m > 2 { m - 3 } else { m + 9 });
    let doy = (153 * mp + 2) / 5 + i64::from(d) - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// The instant of `YYYY-MM-DDTHH:MM:SS[.fraction](Z|+HH:MM|-HH:MM)`, in nanoseconds since the Unix
/// epoch. `None` for anything else, including a missing offset, a day that does not exist, a leap
/// second or more than nine fraction digits.
pub fn instant_ns(s: &str) -> Option<i128> {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() {
        return None;
    }
    let num = |t: &str| -> Option<u32> {
        (!t.is_empty() && t.bytes().all(|c| c.is_ascii_digit()))
            .then(|| t.parse().ok())
            .flatten()
    };
    if [b[4], b[7], b[10], b[13], b[16]] != *b"--T::" {
        return None;
    }
    let (y, m, d) = (num(&s[..4])?, num(&s[5..7])?, num(&s[8..10])?);
    let (h, min, sec) = (num(&s[11..13])?, num(&s[14..16])?, num(&s[17..19])?);
    if !(1..=12).contains(&m) || h > 23 || min > 59 || sec > 59 {
        return None;
    }
    let days = days_from_civil(i64::from(y), m, d);
    // rejects 30 February and day zero
    if civil_from_days(days) != (i64::from(y), m, d) {
        return None;
    }
    let mut rest = &s[19..];
    let mut nanos = 0;
    if let Some(after) = rest.strip_prefix('.') {
        let end = after.find(|c: char| !c.is_ascii_digit())?;
        if end == 0 || end > 9 {
            return None;
        }
        nanos = num(&after[..end])? * 10u32.pow(9 - end as u32);
        rest = &after[end..];
    }
    let offset = match rest.as_bytes() {
        b"Z" => 0,
        [sign @ (b'+' | b'-'), _, _, b':', _, _] => {
            let (oh, om) = (num(&rest[1..3])?, num(&rest[4..6])?);
            if oh > 23 || om > 59 {
                return None;
            }
            let secs = i64::from(oh * 3600 + om * 60);
            if *sign == b'-' { -secs } else { secs }
        }
        _ => return None,
    };
    let secs = days * 86_400 + i64::from(h * 3600 + min * 60 + sec) - offset;
    Some(i128::from(secs) * 1_000_000_000 + i128::from(nanos))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_and_validates() {
        assert_eq!(rfc3339_from_us(0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(
            rfc3339_from_us(951_782_400_000_001),
            "2000-02-29T00:00:00.000001Z"
        );
        assert!(is_rfc3339_utc("2026-12-03T10:00:00Z") && is_rfc3339_utc("2026-12-03T10:00:00.5Z"));
        assert!(
            !is_rfc3339_utc("2026-12-03 10:00:00Z")
                && !is_rfc3339_utc("2026-13-03T10:00:00Z")
                && !is_rfc3339_utc("2026-12-03T10:00:00+03:00")
        );
        assert!(is_rfc3339_utc(&rfc3339_from_us(now_us())));
        assert_eq!(instant_ns("1970-01-01T00:00:00Z"), Some(0));
        let us = 951_782_400_000_001;
        assert_eq!(
            instant_ns(&rfc3339_from_us(us)),
            Some(i128::from(us) * 1000)
        );
        assert_eq!(instant_ns("1970-01-01T01:30:00.5+01:30"), Some(500_000_000));
    }
}
