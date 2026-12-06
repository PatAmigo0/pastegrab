//! Minimal HTTP/1.1 framing over loopback TCP sockets, with token auth and Origin rejection.

use std::io::{self, BufRead, Read, Write};

const MAX_HEADER_BYTES: usize = 64 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024 * 1024;

/// One parsed loopback HTTP/1.1 request.
#[derive(Debug)]
pub(crate) struct Request {
    pub method: String,
    pub path: String,
    pub http10: bool,
    pub query: Vec<(String, String)>,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rev()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    pub(crate) fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .rev()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// True when the client asked to close the connection or used HTTP/1.0 without keep-alive.
    pub(crate) fn wants_close(&self) -> bool {
        let mut keep_alive = false;
        for (name, value) in &self.headers {
            if !name.eq_ignore_ascii_case("connection") {
                continue;
            }
            for token in value.split(',').map(str::trim) {
                if token.eq_ignore_ascii_case("close") {
                    return true;
                }
                if token.eq_ignore_ascii_case("keep-alive") {
                    keep_alive = true;
                }
            }
        }
        self.http10 && !keep_alive
    }
}

/// Reads the request line and headers; the body waits for [`read_body`], so an unauthorized
/// caller never gets to send one.
pub(crate) fn read_head(
    reader: &mut impl BufRead,
    line_buf: &mut Vec<u8>,
) -> io::Result<Option<Request>> {
    let n = read_bounded_line(reader, line_buf, MAX_HEADER_BYTES)?;
    if n == 0 {
        return Ok(None);
    }
    let request_line = std::str::from_utf8(line_buf).map_err(|_| invalid("non-utf8 header"))?;
    let mut parts = request_line
        .trim_end_matches(['\r', '\n'])
        .split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| invalid("missing method"))?
        .to_ascii_uppercase();
    let raw_target = parts.next().ok_or_else(|| invalid("missing target"))?;
    let http10 = parts
        .next()
        .is_some_and(|v| v.eq_ignore_ascii_case("HTTP/1.0"));
    let (path, query) = split_target(raw_target);

    let mut headers = Vec::with_capacity(8);
    let mut header_bytes = n;
    loop {
        let read = read_bounded_line(reader, line_buf, MAX_HEADER_BYTES - header_bytes)?;
        if read == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated headers",
            ));
        }
        header_bytes += read;
        let line = std::str::from_utf8(line_buf).map_err(|_| invalid("non-utf8 header"))?;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, value)) = trimmed.split_once(':') {
            headers.push((name.trim().to_owned(), value.trim().to_owned()));
        }
    }
    Ok(Some(Request {
        method,
        path,
        http10,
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
    if len == 0 {
        request.body.clear();
        return Ok(());
    }
    let mut body = Vec::with_capacity(len);
    let limit = u64::try_from(len).map_err(|_| invalid("request body exceeds limit"))?;
    reader.take(limit).read_to_end(&mut body)?;
    if body.len() < len {
        return Err(io::Error::new(
            io::ErrorKind::UnexpectedEof,
            "truncated body",
        ));
    }
    request.body = body;
    Ok(())
}

/// Constant-time check for the per-session token plus rejection of web page Origins.
pub(crate) fn is_authorized(req: &Request, expected_token: &str) -> bool {
    if let Some(origin) = req.header("origin") {
        let allowed = starts_with_ignore_ascii_case(origin, "chrome-extension://")
            || starts_with_ignore_ascii_case(origin, "moz-extension://")
            || starts_with_ignore_ascii_case(origin, "extension://");
        if !allowed {
            return false;
        }
    }
    let Some(provided) = req.header("x-pastegrab-token") else {
        return false;
    };
    constant_time_eq(provided.as_bytes(), expected_token.as_bytes())
}

fn starts_with_ignore_ascii_case(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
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
    keep_alive: bool,
) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        out,
        "HTTP/1.1 {status} {reason}\r\nConnection: {conn}\r\nContent-Length: {}\r\n",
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
    keep_alive: bool,
) -> io::Result<()> {
    let conn = if keep_alive { "keep-alive" } else { "close" };
    write!(
        out,
        "HTTP/1.1 200 OK\r\nConnection: {conn}\r\nTransfer-Encoding: chunked\r\n"
    )?;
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
    buf: &mut Vec<u8>,
    limit: usize,
) -> io::Result<usize> {
    buf.clear();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return Ok(buf.len());
        }
        let found = available.iter().position(|&b| b == b'\n');
        let take = found.map_or(available.len(), |idx| idx + 1);
        if buf.len() + take > limit {
            return Err(invalid("header line too long"));
        }
        buf.extend_from_slice(&available[..take]);
        reader.consume(take);
        if found.is_some() {
            return Ok(buf.len());
        }
    }
}

fn split_target(target: &str) -> (String, Vec<(String, String)>) {
    let Some((path, raw_query)) = target.split_once('?') else {
        return (target.to_owned(), Vec::new());
    };
    let mut query = Vec::with_capacity(2);
    for pair in raw_query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        query.push((percent_decode(k), percent_decode(v)));
    }
    (path.to_owned(), query)
}

fn percent_decode(raw: &str) -> String {
    if !raw.as_bytes().iter().any(|&b| b == b'%' || b == b'+') {
        return raw.to_owned();
    }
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
    use std::io::{BufReader, Cursor, ErrorKind};

    use super::{read_body, read_head};

    #[test]
    fn the_body_waits_until_asked_for() {
        let raw = b"POST /peer/chunk?job_id=j%201&seq=2 HTTP/1.1\r\nContent-Length: 5\r\n\
                    X-Pastegrab-Token: t\r\n\r\nhello";
        let mut reader = Cursor::new(&raw[..]);
        let mut line = Vec::new();
        let mut req = read_head(&mut reader, &mut line)
            .expect("a head")
            .expect("a request");
        assert_eq!(req.path, "/peer/chunk");
        assert_eq!(req.query("job_id"), Some("j 1"));
        assert_eq!(req.body, b"");
        read_body(&mut reader, &mut req).expect("a body");
        assert_eq!(req.body, b"hello");
    }

    #[test]
    fn an_oversized_or_garbled_length_is_refused() {
        let mut line = Vec::new();
        for length in ["17000000", "-1", "lots"] {
            let raw = format!("POST / HTTP/1.1\r\nContent-Length: {length}\r\n\r\n");
            let mut reader = Cursor::new(raw.into_bytes());
            let mut req = read_head(&mut reader, &mut line)
                .expect("a head")
                .expect("a request");
            assert!(read_body(&mut reader, &mut req).is_err(), "{length}");
        }
    }

    #[test]
    fn short_body_returns_unexpected_eof() {
        let raw = b"POST / HTTP/1.1\r\nContent-Length: 10\r\n\r\nabcd";
        let mut reader = Cursor::new(&raw[..]);
        let mut line = Vec::new();
        let mut req = read_head(&mut reader, &mut line)
            .expect("a head")
            .expect("a request");
        let err = read_body(&mut reader, &mut req).expect_err("truncated");
        assert_eq!(err.kind(), ErrorKind::UnexpectedEof);
    }

    #[test]
    fn multibyte_utf8_header_crossing_buffer_boundary_parses() {
        let raw = "GET /health HTTP/1.1\r\nX-Title: Забег\r\n\r\n".as_bytes();
        let mut reader = BufReader::with_capacity(1, Cursor::new(raw));
        let mut line = Vec::new();
        let req = read_head(&mut reader, &mut line)
            .expect("a head")
            .expect("a request");
        assert_eq!(req.header("x-title"), Some("Забег"));
    }

    #[test]
    fn keep_alive_honors_http_version_and_connection_header() {
        let cases = [
            ("GET / HTTP/1.1\r\n\r\n", false),
            ("GET / HTTP/1.1\r\nConnection: close\r\n\r\n", true),
            ("GET / HTTP/1.1\r\nConnection: keep-alive\r\n\r\n", false),
            ("GET / HTTP/1.0\r\n\r\n", true),
            ("GET / HTTP/1.0\r\nConnection: Keep-Alive\r\n\r\n", false),
        ];
        let mut line = Vec::new();
        for (raw, want_close) in cases {
            let mut reader = Cursor::new(raw.as_bytes());
            let req = read_head(&mut reader, &mut line)
                .expect("a head")
                .expect("a request");
            assert_eq!(req.wants_close(), want_close, "{raw}");
        }
    }
}
