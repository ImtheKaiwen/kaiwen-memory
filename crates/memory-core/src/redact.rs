//! Deterministic secret redaction applied BEFORE anything is stored. Pattern-based and
//! therefore imperfect (SECURITY-AND-PRIVACY.md: "filtering is not perfect"): it reduces risk,
//! it does not prove absence of secrets. No regex dependency; ASCII triggers only, so Turkish
//! and other UTF-8 text passes through untouched.

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}
fn tail_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

/// Replace `[start, end)` byte ranges (sorted, non-overlapping) with `marker`.
fn splice(s: &str, ranges: &[(usize, usize)], marker: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last = 0;
    for &(a, b) in ranges {
        out.push_str(&s[last..a]);
        out.push_str(marker);
        last = b;
    }
    out.push_str(&s[last..]);
    out
}

fn private_keys(s: &str) -> (String, bool) {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(a) = s[from..].find("-----BEGIN ").map(|i| i + from) {
        let Some(hdr_end) = s[a..]
            .find("PRIVATE KEY-----")
            .map(|i| i + a + "PRIVATE KEY-----".len())
        else {
            from = a + 11;
            continue;
        };
        let end = s[hdr_end..]
            .find("-----END ")
            .and_then(|i| {
                s[hdr_end + i..]
                    .find("PRIVATE KEY-----")
                    .map(|j| hdr_end + i + j + "PRIVATE KEY-----".len())
            })
            .unwrap_or(s.len());
        ranges.push((a, end));
        from = end;
    }
    (
        splice(s, &ranges, "[REDACTED:private_key]"),
        !ranges.is_empty(),
    )
}

/// Tokens that start with a well-known prefix followed by a long run of token characters.
fn prefixed(
    s: &str,
    prefix: &str,
    min_tail: usize,
    upper_only: bool,
    marker: &str,
) -> (String, bool) {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(a) = s[from..].find(prefix).map(|i| i + from) {
        let boundary = s[..a].chars().next_back().is_none_or(|c| !is_word(c));
        let tail_start = a + prefix.len();
        let tail: usize = s[tail_start..]
            .chars()
            .take_while(|c| {
                if upper_only {
                    c.is_ascii_uppercase() || c.is_ascii_digit()
                } else {
                    tail_char(*c)
                }
            })
            .map(char::len_utf8)
            .sum();
        if boundary && s[tail_start..tail_start + tail].chars().count() >= min_tail {
            ranges.push((a, tail_start + tail));
            from = tail_start + tail;
        } else {
            from = tail_start;
        }
    }
    (splice(s, &ranges, marker), !ranges.is_empty())
}

fn jwt(s: &str) -> (String, bool) {
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(a) = s[from..].find("eyJ").map(|i| i + from) {
        let seg = |start: usize| {
            s[start..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
                .map(char::len_utf8)
                .sum::<usize>()
        };
        let l1 = seg(a);
        let p1 = a + l1;
        if l1 >= 10 && s[p1..].starts_with('.') && s[p1 + 1..].starts_with("eyJ") {
            let l2 = seg(p1 + 1);
            let p2 = p1 + 1 + l2;
            if s[p2..].starts_with('.') {
                let l3 = seg(p2 + 1);
                if l3 >= 8 {
                    ranges.push((a, p2 + 1 + l3));
                    from = p2 + 1 + l3;
                    continue;
                }
            }
        }
        from = a + 3;
    }
    (splice(s, &ranges, "[REDACTED:jwt]"), !ranges.is_empty())
}

fn bearer(s: &str) -> (String, bool) {
    let lower = s.to_ascii_lowercase();
    let mut ranges = Vec::new();
    let mut from = 0;
    while let Some(a) = lower[from..].find("bearer ").map(|i| i + from) {
        let start = a + 7;
        let len: usize = s[start..]
            .chars()
            .take_while(|c| tail_char(*c) || matches!(c, '.' | '~' | '+' | '/' | '='))
            .map(char::len_utf8)
            .sum();
        if len >= 16 {
            ranges.push((start, start + len));
        }
        from = start + len.max(1);
    }
    (splice(s, &ranges, "[REDACTED:bearer]"), !ranges.is_empty())
}

/// `key = value` / `"key": "value"` assignments for secret-looking keys.
fn assignments(s: &str) -> (String, bool) {
    // (key, minimum value length)
    const KEYS: [(&str, usize); 11] = [
        ("password", 1),
        ("passwd", 1),
        ("pwd", 3),
        ("secret", 3),
        ("client_secret", 3),
        ("api_key", 6),
        ("apikey", 6),
        ("api-key", 6),
        ("access_token", 8),
        ("token", 8),
        ("auth", 8),
    ];
    let lower = s.to_ascii_lowercase();
    let mut ranges: Vec<(usize, usize)> = Vec::new();
    for (key, min) in KEYS {
        let mut from = 0;
        while let Some(a) = lower[from..].find(key).map(|i| i + from) {
            from = a + key.len();
            if s[..a].chars().next_back().is_some_and(is_word) {
                continue;
            }
            let rest = &s[from..];
            let skip = |t: &str, set: &[char]| {
                t.chars()
                    .take_while(|c| set.contains(c))
                    .map(char::len_utf8)
                    .sum::<usize>()
            };
            let mut i = skip(rest, &['"', '\'']);
            i += skip(&rest[i..], &[' ', '\t']);
            let Some(sep) = rest[i..].chars().next().filter(|c| *c == ':' || *c == '=') else {
                continue;
            };
            i += sep.len_utf8();
            i += skip(&rest[i..], &[' ', '\t']);
            i += skip(&rest[i..], &['"', '\'']);
            let vlen: usize = rest[i..]
                .chars()
                .take_while(|c| {
                    !c.is_whitespace() && !matches!(c, '"' | '\'' | ',' | ';' | '&' | '}' | ')')
                })
                .map(char::len_utf8)
                .sum();
            if rest[i..i + vlen].chars().count() >= min
                && !rest[i..i + vlen].starts_with("[REDACTED:")
            {
                ranges.push((from + i, from + i + vlen));
            }
        }
    }
    ranges.sort_unstable();
    ranges.dedup();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for r in ranges {
        match merged.last_mut() {
            Some(l) if r.0 <= l.1 => l.1 = l.1.max(r.1),
            _ => merged.push(r),
        }
    }
    (
        splice(s, &merged, "[REDACTED:assignment]"),
        !merged.is_empty(),
    )
}

/// Returns the redacted text and the kinds of secrets that were removed.
pub fn redact(text: &str) -> (String, Vec<&'static str>) {
    let mut kinds: Vec<&'static str> = Vec::new();
    let mut s = text.to_string();
    macro_rules! pass {
        ($f:expr, $kind:expr) => {{
            let (next, hit) = $f(s.as_str());
            s = next;
            if hit {
                kinds.push($kind);
            }
        }};
    }
    pass!(private_keys, "private_key");
    for (prefix, min, upper, marker, kind) in [
        ("AKIA", 16, true, "[REDACTED:aws_key]", "aws_key"),
        ("ASIA", 16, true, "[REDACTED:aws_key]", "aws_key"),
        ("sk-", 20, false, "[REDACTED:api_key]", "api_key"),
        ("ghp_", 30, false, "[REDACTED:github_token]", "github_token"),
        ("gho_", 30, false, "[REDACTED:github_token]", "github_token"),
        ("ghs_", 30, false, "[REDACTED:github_token]", "github_token"),
        (
            "github_pat_",
            30,
            false,
            "[REDACTED:github_token]",
            "github_token",
        ),
        ("xoxb-", 10, false, "[REDACTED:slack_token]", "slack_token"),
        ("xoxp-", 10, false, "[REDACTED:slack_token]", "slack_token"),
        ("AIza", 30, false, "[REDACTED:google_key]", "google_key"),
        (
            "glpat-",
            15,
            false,
            "[REDACTED:gitlab_token]",
            "gitlab_token",
        ),
    ] {
        pass!(|t: &str| prefixed(t, prefix, min, upper, marker), kind);
    }
    pass!(jwt, "jwt");
    pass!(bearer, "bearer");
    pass!(assignments, "assignment");
    kinds.sort_unstable();
    kinds.dedup();
    (s, kinds)
}

/// Redact every string inside a JSON value (keys are left as they are). Bounded by the caller's
/// payload size limit.
pub fn redact_json(v: &mut serde_json::Value) {
    use serde_json::Value;
    match v {
        Value::String(s) => *s = redact(s).0,
        Value::Array(a) => a.iter_mut().for_each(redact_json),
        Value::Object(m) => {
            for (k, v) in m.iter_mut() {
                // a secret-looking key with a plain string value
                let k = k.to_ascii_lowercase();
                if v.is_string()
                    && [
                        "password",
                        "secret",
                        "api_key",
                        "apikey",
                        "access_token",
                        "token",
                    ]
                    .iter()
                    .any(|n| k == *n || k.ends_with(&format!("_{n}")))
                {
                    *v = Value::String("[REDACTED:assignment]".into());
                } else {
                    redact_json(v);
                }
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_known_shapes_and_keeps_turkish_text() {
        let tr = "Şişli'de çalışan ağ geçidi: İğne ve ıspanak";
        assert_eq!(redact(tr).0, tr);
        let key = format!("sk-{}", "a1".repeat(15));
        assert!(!redact(&format!("use {key} now")).0.contains(&key));
        let mut v = serde_json::json!({"a": ["password=hunter22"], "client_secret": "zzzzzz"});
        redact_json(&mut v);
        let s = v.to_string();
        assert!(!s.contains("hunter22") && !s.contains("zzzzzz"), "{s}");
    }
}
