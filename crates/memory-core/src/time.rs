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
    }
}
