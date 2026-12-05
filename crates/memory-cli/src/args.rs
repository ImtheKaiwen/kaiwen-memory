//! Tiny strict argument parser (no dependencies). Unknown flags are errors, never ignored.
//! Secrets are never accepted as arguments: tokens come from a file or the environment.

use std::collections::HashMap;

#[derive(Debug, Default)]
pub struct Parsed {
    values: HashMap<String, Vec<String>>,
    flags: Vec<String>,
    pub positional: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct UsageError(pub String);

/// `spec`: `(name, takes_value)`. Names are given without the leading `--`.
pub fn parse(args: &[String], spec: &[(&str, bool)]) -> Result<Parsed, UsageError> {
    let mut p = Parsed::default();
    let mut i = 0;
    while i < args.len() {
        let a = &args[i];
        if a == "--" {
            p.positional.extend(args[i + 1..].iter().cloned());
            break;
        }
        if let Some(name) = a.strip_prefix("--") {
            let (name, inline) = match name.split_once('=') {
                Some((n, v)) => (n, Some(v.to_string())),
                None => (name, None),
            };
            let takes = spec
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, t)| *t)
                .ok_or_else(|| UsageError(format!("unknown option --{name}")))?;
            if takes {
                let v = match inline {
                    Some(v) => v,
                    None => {
                        i += 1;
                        args.get(i)
                            .cloned()
                            .ok_or_else(|| UsageError(format!("--{name} needs a value")))?
                    }
                };
                p.values.entry(name.to_string()).or_default().push(v);
            } else {
                if inline.is_some() {
                    return Err(UsageError(format!("--{name} does not take a value")));
                }
                p.flags.push(name.to_string());
            }
        } else if a.starts_with('-') && a.len() > 1 {
            return Err(UsageError(format!(
                "unknown option {a} (long options only)"
            )));
        } else {
            p.positional.push(a.clone());
        }
        i += 1;
    }
    Ok(p)
}

impl Parsed {
    pub fn flag(&self, name: &str) -> bool {
        self.flags.iter().any(|f| f == name)
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.values
            .get(name)
            .and_then(|v| v.last())
            .map(String::as_str)
    }

    /// Every value given for a repeatable option.
    pub fn all(&self, name: &str) -> Vec<String> {
        self.values.get(name).cloned().unwrap_or_default()
    }

    pub fn require(&self, name: &str) -> Result<&str, UsageError> {
        self.get(name)
            .ok_or_else(|| UsageError(format!("--{name} is required")))
    }

    pub fn num<T: std::str::FromStr>(&self, name: &str) -> Result<Option<T>, UsageError> {
        self.get(name)
            .map(|v| {
                v.parse::<T>()
                    .map_err(|_| UsageError(format!("--{name} must be a number")))
            })
            .transpose()
    }

    /// Exactly `n` positional arguments.
    pub fn exactly(&self, n: usize, what: &str) -> Result<&[String], UsageError> {
        if self.positional.len() == n {
            Ok(&self.positional)
        } else {
            Err(UsageError(format!(
                "expected {what} ({n} argument{})",
                if n == 1 { "" } else { "s" }
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_values_flags_and_positionals() {
        let p = parse(
            &v(&[
                "id1",
                "--title",
                "A b",
                "--pin",
                "--limit=5",
                "--",
                "--literal",
            ]),
            &[("title", true), ("pin", false), ("limit", true)],
        )
        .unwrap();
        assert_eq!(p.get("title"), Some("A b"));
        assert!(p.flag("pin") && !p.flag("other"));
        assert_eq!(p.num::<usize>("limit").unwrap(), Some(5));
        assert_eq!(p.positional, ["id1", "--literal"]);
    }

    #[test]
    fn rejects_unknown_missing_and_malformed_options() {
        let spec = [("title", true), ("pin", false)];
        assert!(parse(&v(&["--bogus"]), &spec).is_err());
        assert!(parse(&v(&["--title"]), &spec).is_err());
        assert!(parse(&v(&["--pin=1"]), &spec).is_err());
        assert!(parse(&v(&["-t", "x"]), &spec).is_err());
        let p = parse(&v(&["--title", "x"]), &spec).unwrap();
        assert!(p.require("missing").is_err());
        assert!(p.exactly(1, "an id").is_err());
        assert!(
            parse(&v(&["--title=x"]), &[("title", true)])
                .unwrap()
                .num::<u8>("title")
                .is_err()
        );
    }

    #[test]
    fn there_is_no_option_that_accepts_a_secret() {
        // guard against someone adding --token later: the parser spec lives in main.rs, this documents intent
        let src = include_str!("main.rs");
        assert!(
            !src.contains("(\"token\", true)"),
            "tokens must not be accepted on the command line"
        );
    }
}
