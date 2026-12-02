//! Minimal RFC 3339 (UTC, `Z`) helpers without a date/time dependency.

use std::time::{SystemTime, UNIX_EPOCH};

/// Days since 1970-01-01 to (year, month, day), proleptic Gregorian (Howard Hinnant's algorithm).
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

pub fn rfc3339_from_unix(secs: i64) -> String {
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    rfc3339_from_unix(secs)
}

/// Strict check of `YYYY-MM-DDTHH:MM:SS[.fraction]Z`.
pub fn is_rfc3339_utc(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() < 20 || !s.is_ascii() || *b.last().unwrap() != b'Z' {
        return false;
    }
    let digit = |i: usize| b[i].is_ascii_digit();
    let num = |a: usize, z: usize| s[a..z].parse::<u32>().unwrap_or(99);
    let fixed = [(4, b'-'), (7, b'-'), (10, b'T'), (13, b':'), (16, b':')];
    if !(0..4).all(digit) || !fixed.iter().all(|(i, c)| b[*i] == *c) {
        return false;
    }
    if ![5, 6, 8, 9, 11, 12, 14, 15, 17, 18]
        .iter()
        .all(|i| digit(*i))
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn formats_known_instants() {
        assert_eq!(rfc3339_from_unix(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339_from_unix(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(rfc3339_from_unix(1_796_259_200), "2026-12-03T00:53:20Z");
        assert!(
            is_rfc3339_utc("2026-12-03T00:53:20Z") && is_rfc3339_utc("2026-12-03T00:53:20.123Z")
        );
        assert!(
            !is_rfc3339_utc("2026-12-03 00:53:20Z")
                && !is_rfc3339_utc("2026-13-03T00:53:20Z")
                && !is_rfc3339_utc("2026-12-03T00:53:20+03:00")
        );
    }
}
