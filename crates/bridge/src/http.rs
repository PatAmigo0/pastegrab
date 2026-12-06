//! Minimal HTTP/1.1 framing over loopback TCP sockets, with token auth and Origin rejection.

use std::collections::HashMap;
use std::io::{self, BufRead, Read, Write};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// One parsed loopback HTTP/1.1 request.
#[derive(Debug)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub query: HashMap<String, String>,
    pub headers: HashMap<String, String>,
    pub body: Vec<u8>,
}

impl Request {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .get(&name.to_ascii_lowercase())
            .map(String::as_str)
    }

    pub(crate) fn query(&self, name: &str) -> Option<&str> {
        self.query.get(name).map(String::as_str)
    }
}

/// Reads the request line and headers; the body waits for [`read_body`], so an unauthorized
/// caller never gets to send one.
pub(crate) fn read_head(reader: &mut impl BufRead) -> io::Result<Option<Request>> {
    let mut request_line = String::new();
    let n = read_bounded_line(reader, &mut request_line, MAX_HEADER_BYTES)?;
    if n == 0 {
        return Ok(None);
    }
    let mut parts = request_line
        .trim_end_matches(['\r', '\n'])
        .split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| invalid("missing method"))?
        .to_ascii_uppercase();
    let raw_target = parts.next().ok_or_else(|| invalid("missing target"))?;
    let (path, query) = split_target(raw_target);

    let mut headers = HashMap::new();
    let mut header_bytes = n;
    let mut line = String::new();
    loop {
        line.clear();
        let read = read_bounded_line(reader, &mut line, MAX_HEADER_BYTES - header_bytes)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated headers",
            ));
        }
        header_bytes += read;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    Ok(Some(Request {
        method,
        path,
        query,
        headers,
        body: Vec::new(),
    }))
}

/// Reads the `Content-Length` body announced in `request`'s headers.
pub(crate) fn read_body(reader: &mut impl Read, request: &mut Request) -> io::Result<()> {
    let len = request
        .header("content-length")
        .map_or(Ok(0), str::parse::<usize>)
        .map_err(|_| invalid("bad content-length"))?;
    if len > MAX_BODY_BYTES {
        return Err(invalid("request body exceeds limit"));
    }
    request.body = vec![0_u8; len];
    reader.read_exact(&mut request.body)
}

/// Constant-time check for the per-session token plus rejection of web page Origins.
pub(crate) fn is_authorized(req: &Request, expected_token: &str) -> bool {
    if let Some(origin) = req.header("origin") {
        let lower = origin.to_ascii_lowercase();
        let allowed = lower.starts_with("chrome-extension://")
            || lower.starts_with("moz-extension://")
            || lower.starts_with("extension://");
        if !allowed {
            return false;
        }
    }
    let Some(provided) = req.header("x-pastegrab-token") else {
        return false;
    };
    constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0_u8;
    for (&x, &y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    diff == 0
}

pub(crate) fn write_response(
    out: &mut impl Write,
    status: u16,
    reason: &str,
    extra_headers: &[(&str, &str)],
    body: &[u8],
) -> io::Result<()> {
    write!(
        out,
        "HTTP/1.1 {status} {reason}\r\nConnection: close\r\nContent-Length: {}\r\n",
        body.len()
    )?;
    for (k, v) in extra_headers {
        write!(out, "{k}: {v}\r\n")?;
    }
    out.write_all(b"\r\n")?;
    out.write_all(body)?;
    out.flush()
}

pub(crate) fn write_chunked_head(
    out: &mut impl Write,
    extra_headers: &[(&str, &str)],
) -> io::Result<()> {
    out.write_all(b"HTTP/1.1 200 OK\r\nConnection: close\r\nTransfer-Encoding: chunked\r\n")?;
    for (k, v) in extra_headers {
        write!(out, "{k}: {v}\r\n")?;
    }
    out.write_all(b"\r\n")?;
    out.flush()
}

pub(crate) fn write_chunk(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if bytes.is_empty() {
        return Ok(());
    }
    write!(out, "{:x}\r\n", bytes.len())?;
    out.write_all(bytes)?;
    out.write_all(b"\r\n")?;
    out.flush()
}

pub(crate) fn write_chunk_end(out: &mut impl Write) -> io::Result<()> {
    out.write_all(b"0\r\n\r\n")?;
    out.flush()
}

fn invalid(what: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, what)
}

fn read_bounded_line(
    reader: &mut impl BufRead,
    buf: &mut String,
    limit: usize,
) -> io::Result<usize> {
    let mut total = 0;
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(total);
        }
        let found = available.iter().position(|&b| b == b'\n');
        let take = found.map_or(available.len(), |idx| idx + 1);
        if total + take > limit {
            return Err(invalid("header line too long"));
        }
        let chunk =
            std::str::from_utf8(&available[..take]).map_err(|_| invalid("non-utf8 header"))?;
        buf.push_str(chunk);
        reader.consume(take);
        total += take;
        if found.is_some() {
            return Ok(total);
        }
    }
}

fn split_target(target: &str) -> (String, HashMap<String, String>) {
    let Some((path, raw_query)) = target.split_once('?') else {
        return (target.to_owned(), HashMap::new());
    };
    let mut query = HashMap::new();
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.insert(percent_decode(k), percent_decode(v));
    }
    (path.to_owned(), query)
}

fn percent_decode(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

const fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::{read_body, read_head};

    #[test]
    fn the_body_waits_until_asked_for() {
        let raw = b"POST /peer/chunk?job_id=j%201&seq=2 HTTP/1.1\r\nContent-Length: 5\r\n\
                    X-Pastegrab-Token: t\r\n\r\nhello";
        let mut reader = Cursor::new(&raw[..]);
        let mut req = read_head(&mut reader).expect("a head").expect("a request");
        assert_eq!(req.path, "/peer/chunk");
        assert_eq!(req.query("job_id"), Some("j 1"));
        assert_eq!(req.body, b"");
        read_body(&mut reader, &mut req).expect("a body");
        assert_eq!(req.body, b"hello");
    }

    #[test]
    fn an_oversized_or_garbled_length_is_refused() {
        for length in ["17000000", "-1", "lots"] {
            let raw = format!("POST / HTTP/1.1\r\nContent-Length: {length}\r\n\r\n");
            let mut reader = Cursor::new(raw.into_bytes());
            let mut req = read_head(&mut reader).expect("a head").expect("a request");
            assert!(read_body(&mut reader, &mut req).is_err(), "{length}");
        }
    }
}
