//! Minimal strict HTTP/1.1 transport for the loopback daemon (ADR-0020).
//!
//! Why not a general HTTP server: the daemon needs hard guarantees that the previously used
//! `tiny_http` cannot give (no socket read deadlines, one unbounded thread per connection). This
//! module provides exactly what the local JSON API needs and nothing else:
//!
//! * one request per connection (`Connection: close`), no keep-alive, no pipelining, no upgrades;
//! * a **real socket read deadline** for the whole header block and another for the body, enforced
//!   by re-arming `SO_RCVTIMEO` with the remaining time before every read (a slow-drip client cannot
//!   extend it);
//! * hard limits: header bytes, header count, body bytes (checked against `Content-Length` before
//!   any body byte is read), concurrent connections (excess connections get an immediate `503`);
//! * `Transfer-Encoding`, `Expect`, duplicate or malformed `Content-Length` are rejected, which
//!   removes the request-smuggling surface;
//! * graceful drain: the accept loop stops, in-flight requests finish, nothing is cut mid-response.

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub struct TransportLimits {
    pub max_header_bytes: usize,
    pub max_headers: usize,
    pub max_body_bytes: usize,
    /// Deadline for receiving the complete header block, measured from accept.
    pub header_deadline: Duration,
    /// Deadline for receiving the complete body, measured from the end of the headers.
    pub body_deadline: Duration,
    pub write_timeout: Duration,
}

#[derive(Debug)]
pub struct HttpRequest {
    pub method: String,
    /// Origin-form target (`/path?query`).
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// Why a request could not be read. Each maps to one HTTP status.
#[derive(Debug, PartialEq, Eq)]
pub enum ReadError {
    /// Peer closed without sending a request (not an error worth answering).
    Closed,
    Timeout,
    HeadersTooLarge,
    BodyTooLarge,
    Malformed(&'static str),
    Unsupported(&'static str),
}

impl ReadError {
    pub fn status(&self) -> u16 {
        match self {
            ReadError::Closed | ReadError::Malformed(_) => 400,
            ReadError::Timeout => 408,
            ReadError::HeadersTooLarge => 431,
            ReadError::BodyTooLarge => 413,
            ReadError::Unsupported(_) => 501,
        }
    }
    pub fn code(&self) -> &'static str {
        match self {
            ReadError::Timeout => "REQUEST_TIMEOUT",
            ReadError::BodyTooLarge => "PAYLOAD_TOO_LARGE",
            ReadError::HeadersTooLarge => "HEADERS_TOO_LARGE",
            ReadError::Unsupported(_) => "NOT_IMPLEMENTED",
            _ => "INVALID_ARGUMENT",
        }
    }
    pub fn message(&self) -> String {
        match self {
            ReadError::Closed => "empty request".into(),
            ReadError::Timeout => "the request was not received in time".into(),
            ReadError::HeadersTooLarge => "request headers too large".into(),
            ReadError::BodyTooLarge => "request body too large".into(),
            ReadError::Malformed(m) | ReadError::Unsupported(m) => (*m).into(),
        }
    }
}

fn is_timeout(e: &std::io::Error) -> bool {
    matches!(
        e.kind(),
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
    )
}

/// One `read` bounded by an absolute deadline. A zero remaining time is a timeout.
fn read_until_deadline(
    s: &mut TcpStream,
    buf: &mut [u8],
    deadline: Instant,
) -> Result<usize, ReadError> {
    let remaining = deadline.saturating_duration_since(Instant::now());
    if remaining.is_zero() {
        return Err(ReadError::Timeout);
    }
    s.set_read_timeout(Some(remaining)).ok();
    match s.read(buf) {
        Ok(n) => Ok(n),
        Err(e) if is_timeout(&e) => Err(ReadError::Timeout),
        Err(_) => Err(ReadError::Closed),
    }
}

fn find_header_end(b: &[u8]) -> Option<usize> {
    b.windows(4).position(|w| w == b"\r\n\r\n")
}

fn token_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&c)
}

pub fn read_request(s: &mut TcpStream, lim: &TransportLimits) -> Result<HttpRequest, ReadError> {
    let start = Instant::now();
    let header_deadline = start + lim.header_deadline;
    let mut buf: Vec<u8> = Vec::with_capacity(1024);
    let mut chunk = [0u8; 2048];
    let end = loop {
        if let Some(i) = find_header_end(&buf) {
            break i;
        }
        if buf.len() > lim.max_header_bytes {
            return Err(ReadError::HeadersTooLarge);
        }
        let n = read_until_deadline(s, &mut chunk, header_deadline)?;
        if n == 0 {
            return Err(if buf.is_empty() {
                ReadError::Closed
            } else {
                ReadError::Malformed("incomplete request")
            });
        }
        buf.extend_from_slice(&chunk[..n]);
    };
    if end > lim.max_header_bytes {
        return Err(ReadError::HeadersTooLarge);
    }
    let head = std::str::from_utf8(&buf[..end])
        .map_err(|_| ReadError::Malformed("request head is not UTF-8"))?;
    let mut lines = head.split("\r\n");
    let request_line = lines.next().unwrap_or("");
    let mut parts = request_line.split(' ');
    let (method, target, version) = (
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
        parts.next().unwrap_or(""),
    );
    if parts.next().is_some()
        || method.is_empty()
        || !method.bytes().all(token_char)
        || !target.starts_with('/')
        || target.len() > 2048
        || target.bytes().any(|c| c <= b' ' || c == 0x7f)
    {
        return Err(ReadError::Malformed("malformed request line"));
    }
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(ReadError::Malformed("unsupported HTTP version"));
    }
    let mut headers: Vec<(String, String)> = Vec::new();
    for l in lines {
        if headers.len() >= lim.max_headers {
            return Err(ReadError::HeadersTooLarge);
        }
        let (k, v) = l
            .split_once(':')
            .ok_or(ReadError::Malformed("malformed header"))?;
        if k.is_empty() || !k.bytes().all(token_char) {
            return Err(ReadError::Malformed("malformed header name"));
        }
        let v = v.trim_matches([' ', '\t']);
        if v.bytes().any(|c| c < b' ' && c != b'\t' || c == 0x7f) {
            return Err(ReadError::Malformed("control character in header"));
        }
        headers.push((k.to_string(), v.to_string()));
    }
    let find_all = |name: &str| -> Vec<&str> {
        headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
            .collect()
    };
    if !find_all("Transfer-Encoding").is_empty() {
        return Err(ReadError::Unsupported("Transfer-Encoding is not supported"));
    }
    if !find_all("Expect").is_empty() || !find_all("Upgrade").is_empty() {
        return Err(ReadError::Unsupported(
            "Expect and Upgrade are not supported",
        ));
    }
    let cl = find_all("Content-Length");
    let declared: Option<usize> = match cl.as_slice() {
        [] => None,
        [one] => Some(
            (!one.is_empty() && one.bytes().all(|c| c.is_ascii_digit()) && one.len() <= 10)
                .then(|| one.parse::<usize>().ok())
                .flatten()
                .ok_or(ReadError::Malformed("invalid Content-Length"))?,
        ),
        _ => return Err(ReadError::Malformed("duplicate Content-Length")),
    };
    let len = match declared {
        // no Content-Length and no Transfer-Encoding (rejected above) means no body (RFC 9112)
        None => 0,
        Some(n) => n,
    };
    if len > lim.max_body_bytes {
        return Err(ReadError::BodyTooLarge);
    }
    // bytes already received beyond the header block belong to the body
    let mut body: Vec<u8> = buf[end + 4..].to_vec();
    if body.len() > len {
        // pipelined or trailing bytes: not supported
        return Err(ReadError::Malformed("unexpected bytes after the request"));
    }
    let body_deadline = Instant::now() + lim.body_deadline;
    while body.len() < len {
        let want = (len - body.len()).min(chunk.len());
        let n = read_until_deadline(s, &mut chunk[..want], body_deadline)?;
        if n == 0 {
            return Err(ReadError::Malformed("body shorter than Content-Length"));
        }
        body.extend_from_slice(&chunk[..n]);
    }
    Ok(HttpRequest {
        method: method.to_string(),
        target: target.to_string(),
        headers,
        body,
    })
}

fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Payload Too Large",
        415 => "Unsupported Media Type",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        431 => "Request Header Fields Too Large",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        _ => "Status",
    }
}

/// Write a complete JSON response and shut the connection down. Errors are ignored: the peer may
/// already be gone.
pub fn write_response(
    s: &mut TcpStream,
    status: u16,
    extra: &[(&str, String)],
    body: &[u8],
    write_timeout: Duration,
) {
    s.set_write_timeout(Some(write_timeout)).ok();
    let mut head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n",
        reason(status),
        body.len()
    );
    for (k, v) in extra {
        // header values are generated by this program (ids, numbers); never reflect client input
        if !v.bytes().any(|c| c < b' ' || c == 0x7f) {
            head.push_str(&format!("{k}: {v}\r\n"));
        }
    }
    head.push_str("\r\n");
    let _ = s.write_all(head.as_bytes());
    let _ = s.write_all(body);
    let _ = s.flush();
    let _ = s.shutdown(std::net::Shutdown::Write);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn lim() -> TransportLimits {
        TransportLimits {
            max_header_bytes: 1024,
            max_headers: 8,
            max_body_bytes: 64,
            header_deadline: Duration::from_millis(300),
            body_deadline: Duration::from_millis(300),
            write_timeout: Duration::from_millis(300),
        }
    }

    fn roundtrip(
        send: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> Result<HttpRequest, ReadError> {
        roundtrip_timed(send).0
    }

    fn roundtrip_timed(
        send: impl FnOnce(&mut TcpStream) + Send + 'static,
    ) -> (Result<HttpRequest, ReadError>, Duration) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let t = std::thread::spawn(move || {
            let mut c = TcpStream::connect(addr).unwrap();
            send(&mut c);
            std::thread::sleep(Duration::from_millis(600));
        });
        let (mut s, _) = l.accept().unwrap();
        let t0 = Instant::now();
        let r = read_request(&mut s, &lim());
        let took = t0.elapsed();
        t.join().unwrap();
        (r, took)
    }

    #[test]
    fn parses_a_normal_request() {
        let r = roundtrip(|c| {
            c.write_all(b"POST /v1/x?a=b HTTP/1.1\r\nHost: h\r\nContent-Length: 2\r\n\r\n{}")
                .unwrap();
        })
        .unwrap();
        assert_eq!(
            (r.method.as_str(), r.target.as_str(), r.body.as_slice()),
            ("POST", "/v1/x?a=b", &b"{}"[..])
        );
        assert_eq!(r.header("host"), Some("h"));
    }

    #[test]
    fn rejects_smuggling_shapes_and_oversize() {
        let cases: Vec<(&'static [u8], ReadError)> = vec![
            (
                b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n",
                ReadError::Unsupported("Transfer-Encoding is not supported"),
            ),
            (
                b"POST / HTTP/1.1\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx",
                ReadError::Malformed("duplicate Content-Length"),
            ),
            (
                b"POST / HTTP/1.1\r\nContent-Length: +1\r\n\r\nx",
                ReadError::Malformed("invalid Content-Length"),
            ),
            (
                b"POST / HTTP/1.1\r\nContent-Length: 65\r\n\r\n",
                ReadError::BodyTooLarge,
            ),
            (
                b"GET / HTTP/1.1\r\nExpect: 100-continue\r\n\r\n",
                ReadError::Unsupported("Expect and Upgrade are not supported"),
            ),
            (
                b"GET http://evil/ HTTP/1.1\r\n\r\n",
                ReadError::Malformed("malformed request line"),
            ),
            (
                b"GET / HTTP/2\r\n\r\n",
                ReadError::Malformed("unsupported HTTP version"),
            ),
            (
                b"GET / HTTP/1.1\r\nBad Header: x\r\n\r\n",
                ReadError::Malformed("malformed header name"),
            ),
            (
                b"POST / HTTP/1.1\r\nContent-Length: 1\r\n\r\nxx",
                ReadError::Malformed("unexpected bytes after the request"),
            ),
        ];
        for (raw, want) in cases {
            assert_eq!(
                roundtrip(move |c| c.write_all(raw).unwrap()).unwrap_err(),
                want,
                "{}",
                String::from_utf8_lossy(raw)
            );
        }
        let big = roundtrip(|c| {
            let _ = c
                .write_all(format!("GET / HTTP/1.1\r\nX: {}\r\n\r\n", "a".repeat(2000)).as_bytes());
        });
        assert_eq!(big.unwrap_err(), ReadError::HeadersTooLarge);
    }

    #[test]
    fn slow_headers_and_slow_bodies_hit_a_real_deadline() {
        // never completes the header block, dripping one byte at a time faster than the deadline
        let (r, took) = roundtrip_timed(|c| {
            for b in b"GET / HTTP/1.1\r\nHost: h\r\nX-A: 1\r\nX-B: 2\r\nX-C: 3\r\n" {
                if c.write_all(&[*b]).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        assert_eq!(r.unwrap_err(), ReadError::Timeout);
        assert!(
            took < Duration::from_millis(600),
            "the deadline is absolute, not per read: {took:?}"
        );
        let r = roundtrip(|c| {
            c.write_all(b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabc")
                .unwrap();
        });
        assert_eq!(r.unwrap_err(), ReadError::Timeout);
    }
}
