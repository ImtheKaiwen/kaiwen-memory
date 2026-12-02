//! Safe command-line construction for hook configuration on Windows and POSIX.
//!
//! Windows rules follow the documented `CommandLineToArgvW` / MSVC argv convention. A reference
//! parser is included so tests prove `parse(quote(args)) == args`. Characters that `cmd.exe`
//! interprets (`& | < > ^ %` and newlines) cannot be made safe by this quoting, so string-form
//! commands containing them are REJECTED (fail closed) instead of escaped.

#[derive(Debug, PartialEq, Eq)]
pub enum QuoteError {
    ShellMetacharacter(char),
    ControlCharacter,
    Empty,
}

pub fn quote_windows_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '"')) {
        return arg.to_string();
    }
    let mut out = String::from("\"");
    let mut backslashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => backslashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(backslashes * 2 + 1));
                out.push('"');
                backslashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(backslashes));
                backslashes = 0;
                out.push(c);
            }
        }
    }
    out.push_str(&"\\".repeat(backslashes * 2));
    out.push('"');
    out
}

/// Reference parser for the same convention (what the target process receives as argv).
pub fn parse_windows_cmdline(s: &str) -> Vec<String> {
    let chars: Vec<char> = s.chars().collect();
    let (mut args, mut i) = (Vec::new(), 0usize);
    while i < chars.len() {
        while i < chars.len() && matches!(chars[i], ' ' | '\t') {
            i += 1;
        }
        if i >= chars.len() {
            break;
        }
        let (mut cur, mut in_q) = (String::new(), false);
        while i < chars.len() {
            let mut bs = 0usize;
            while i < chars.len() && chars[i] == '\\' {
                bs += 1;
                i += 1;
            }
            if i < chars.len() && chars[i] == '"' {
                cur.push_str(&"\\".repeat(bs / 2));
                if bs % 2 == 1 {
                    cur.push('"');
                } else {
                    in_q = !in_q;
                }
                i += 1;
            } else {
                cur.push_str(&"\\".repeat(bs));
                if i >= chars.len() {
                    break;
                }
                if !in_q && matches!(chars[i], ' ' | '\t') {
                    break;
                }
                cur.push(chars[i]);
                i += 1;
            }
        }
        args.push(cur);
    }
    args
}

fn check(arg: &str) -> Result<(), QuoteError> {
    if arg.chars().any(|c| c.is_control()) {
        return Err(QuoteError::ControlCharacter);
    }
    if let Some(c) = arg
        .chars()
        .find(|c| matches!(c, '&' | '|' | '<' | '>' | '^' | '%' | '!'))
    {
        return Err(QuoteError::ShellMetacharacter(c));
    }
    Ok(())
}

/// Single command string for clients whose hook config takes one string (Codex, Antigravity).
pub fn windows_command_string(exe: &str, args: &[String]) -> Result<String, QuoteError> {
    if exe.is_empty() {
        return Err(QuoteError::Empty);
    }
    check(exe)?;
    let mut parts = vec![quote_windows_arg(exe)];
    for a in args {
        check(a)?;
        parts.push(quote_windows_arg(a));
    }
    Ok(parts.join(" "))
}

pub fn quote_posix_arg(arg: &str) -> String {
    if !arg.is_empty()
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | ':' | '=' | '@')
        })
    {
        return arg.to_string();
    }
    format!("'{}'", arg.replace('\'', "'\\''"))
}

pub fn posix_command_string(exe: &str, args: &[String]) -> Result<String, QuoteError> {
    if exe.is_empty() {
        return Err(QuoteError::Empty);
    }
    for a in std::iter::once(exe).chain(args.iter().map(String::as_str)) {
        if a.chars().any(|c| c.is_control()) {
            return Err(QuoteError::ControlCharacter);
        }
    }
    Ok(std::iter::once(exe)
        .chain(args.iter().map(String::as_str))
        .map(quote_posix_arg)
        .collect::<Vec<_>>()
        .join(" "))
}
