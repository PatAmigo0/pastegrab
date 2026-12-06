//! Modular browser-extension bridge: loopback HTTP streaming server, multi-browser peer pool,
//! Native Messaging host, and bundled extension/plugin assets.

#![forbid(unsafe_code)]

mod assets;
mod http;
mod native;
mod pool;
mod server;

pub use assets::{Materialized, folder, materialize, write_chromium_extension};
pub use native::{is_native_host_invocation, run_host};
pub use pool::BridgePool;
pub use server::{BridgeServer, EndpointInfo, EnqueueRequest, read_endpoint};

/// Native Messaging host identifier shared across Chromium-family and Firefox browsers.
pub const HOST_NAME: &str = "io.pastegrab.bridge";

/// Deterministic Chromium extension ID derived from the public `"key"` in `chromium-mv3.json`.
pub const CHROMIUM_EXTENSION_ID: &str = "ldjakhhahhenfapblhiigcbglogokoin";

/// Fixed Firefox `WebExtension` gecko ID.
pub const FIREFOX_EXTENSION_ID: &str = "pastegrab@pastegrab.local";

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{Ipv4Addr, SocketAddr, TcpStream};
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;

    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use serde_json::{Value, json};

    use crate::native::{is_native_host_invocation, read_frame, write_frame};
    use crate::server::{BridgeServer, EnqueueRequest};

    fn http_call(
        port: u16,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> (u16, String) {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut s = TcpStream::connect(addr).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        write!(
            s,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Length: {}\r\nConnection: close\r\n",
            body.len()
        )
        .expect("write req");
        for (k, v) in headers {
            write!(s, "{k}: {v}\r\n").expect("write hdr");
        }
        s.write_all(b"\r\n").expect("write crlf");
        s.write_all(body).expect("write body");
        s.flush().expect("flush");
        let mut raw = String::new();
        s.read_to_string(&mut raw).expect("read resp");
        let status = raw
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|c| c.parse::<u16>().ok())
            .unwrap_or(0);
        (status, raw)
    }

    #[test]
    fn rejects_missing_token_web_origin_and_ssrf_targets() {
        let server = BridgeServer::start(None).expect("start server");
        let tok = server.token().to_owned();

        let (code, _) = http_call(server.port(), "GET", "/health", &[], b"");
        assert_eq!(code, 401);

        let (code, _) = http_call(
            server.port(),
            "GET",
            "/health",
            &[
                ("X-Pastegrab-Token", &tok),
                ("Origin", "https://evil.example"),
            ],
            b"",
        );
        assert_eq!(code, 401);

        let (code, _) = http_call(
            server.port(),
            "GET",
            "/health",
            &[
                ("X-Pastegrab-Token", &tok),
                (
                    "Origin",
                    "chrome-extension://ldjakhhahhenfapblhiigcbglogokoin",
                ),
            ],
            b"",
        );
        assert_eq!(code, 200);

        let meta = BASE64.encode(r#"{"url":"http://127.0.0.1:8080/admin","method":"GET"}"#);
        let (code, _) = http_call(
            server.port(),
            "POST",
            "/fetch",
            &[("X-Pastegrab-Token", &tok), ("X-Pastegrab-Meta", &meta)],
            b"",
        );
        assert_eq!(code, 403);
    }

    fn simulate_peer_stream(port: u16, tok: &str, peer_id: &str) {
        let (code, raw) = http_call(
            port,
            "GET",
            &format!("/peer/next?peer_id={peer_id}&timeout=5"),
            &[("X-Pastegrab-Token", tok)],
            b"",
        );
        assert_eq!(code, 200);
        let body = raw.split_once("\r\n\r\n").expect("split").1;
        let job: Value = serde_json::from_str(body).expect("job json");
        let jid = job["job_id"].as_str().expect("job_id");
        assert_eq!(
            job["url"].as_str(),
            Some("https://olympics.com/ru/video/test")
        );
        let head = serde_json::to_vec(&json!({
            "status": 200,
            "url": "https://olympics.com/ru/video/test",
            "headers": [["content-type", "text/plain"]]
        }))
        .expect("head");
        let hdr = [("X-Pastegrab-Token", tok)];
        assert_eq!(
            http_call(
                port,
                "POST",
                &format!("/peer/head?job_id={jid}"),
                &hdr,
                &head
            )
            .0,
            200
        );
        assert_eq!(
            http_call(
                port,
                "POST",
                &format!("/peer/chunk?job_id={jid}&seq=0"),
                &hdr,
                b"hello "
            )
            .0,
            200
        );
        assert_eq!(
            http_call(
                port,
                "POST",
                &format!("/peer/chunk?job_id={jid}&seq=1"),
                &hdr,
                b"browser"
            )
            .0,
            200
        );
        assert_eq!(
            http_call(port, "POST", &format!("/peer/end?job_id={jid}"), &hdr, b"").0,
            200
        );
    }

    #[test]
    fn multi_browser_streaming_fetch_and_toolbar_enqueue() {
        let server = BridgeServer::start(None).expect("start server");
        let port = server.port();
        let tok = server.token().to_owned();

        let enqueued: Arc<Mutex<Vec<EnqueueRequest>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&enqueued);
        server.set_enqueue_hook(Arc::new(move |req| {
            sink.lock().expect("lock").push(req);
        }));

        for (peer_id, browser_id, name) in [
            ("p-ff", "firefox", "Firefox"),
            ("p-ch", "chrome", "Google Chrome"),
        ] {
            let body = serde_json::to_vec(&json!({
                "peer_id": peer_id,
                "browser_id": browser_id,
                "browser_name": name,
                "version": "0.5.0"
            }))
            .expect("json");
            assert_eq!(
                http_call(
                    port,
                    "POST",
                    "/peer/register",
                    &[("X-Pastegrab-Token", &tok)],
                    &body
                )
                .0,
                200
            );
        }
        assert_eq!(server.connected_browsers().len(), 2);

        let eq_body = serde_json::to_vec(&json!({
            "url": "https://olympics.com/ru/video/test",
            "title": "Test",
            "peer_id": "p-ff"
        }))
        .expect("json");
        assert_eq!(
            http_call(
                port,
                "POST",
                "/enqueue",
                &[("X-Pastegrab-Token", &tok)],
                &eq_body
            )
            .0,
            200
        );
        assert_eq!(
            enqueued.lock().expect("lock")[0].peer_id.as_deref(),
            Some("p-ff")
        );

        let poll_tok = tok.clone();
        let worker = thread::spawn(move || simulate_peer_stream(port, &poll_tok, "p-ff"));

        let meta = BASE64.encode(r#"{"url":"https://olympics.com/ru/video/test","method":"GET"}"#);
        let (code, raw) = http_call(
            port,
            "POST",
            "/fetch",
            &[
                ("X-Pastegrab-Token", &tok),
                ("X-Pastegrab-Peer", "p-ff"),
                ("X-Pastegrab-Meta", &meta),
            ],
            b"",
        );
        worker.join().expect("worker");
        assert_eq!(code, 200);
        assert!(raw.contains("X-Pastegrab-Response:"));
        assert!(raw.contains("hello "));
        assert!(raw.contains("browser"));
    }

    #[test]
    fn native_framing_roundtrip_and_cli_detection() {
        let mut buf = Vec::new();
        let msg = json!({ "type": "discover" });
        write_frame(&mut buf, &msg).expect("write");
        let mut slice = buf.as_slice();
        assert_eq!(read_frame(&mut slice).expect("read"), Some(msg));
        assert_eq!(read_frame(&mut slice).expect("eof"), None);

        assert!(is_native_host_invocation(&[
            "pastegrab-app.exe".into(),
            "chrome-extension://ldjakhhahhenfapblhiigcbglogokoin/".into(),
        ]));
        assert!(is_native_host_invocation(&[
            "pastegrab-app.exe".into(),
            "C:\\Users\\u\\AppData\\Local\\pastegrab\\bridge\\firefox-host.json".into(),
            "pastegrab@pastegrab.local".into(),
        ]));
        assert!(!is_native_host_invocation(&[
            "pastegrab-app.exe".into(),
            "https://youtube.com/watch?v=abc".into(),
        ]));
    }

    #[test]
    fn reuses_a_keep_alive_connection_across_requests() {
        use std::io::{BufRead, BufReader};

        let server = BridgeServer::start(None).expect("start server");
        let tok = server.token().to_owned();
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, server.port()));
        let mut s = TcpStream::connect(addr).expect("connect");
        s.set_read_timeout(Some(Duration::from_secs(5))).ok();
        let mut reader = BufReader::new(s.try_clone().expect("clone"));

        let read_reply = |reader: &mut BufReader<TcpStream>| -> (u16, String, String) {
            let mut status_line = String::new();
            reader.read_line(&mut status_line).expect("status");
            let status = status_line
                .split_whitespace()
                .nth(1)
                .and_then(|c| c.parse::<u16>().ok())
                .unwrap_or(0);
            let mut content_len = 0_usize;
            let mut conn = String::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).expect("header");
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    break;
                }
                if let Some((k, v)) = trimmed.split_once(':') {
                    if k.eq_ignore_ascii_case("content-length") {
                        content_len = v.trim().parse().unwrap_or(0);
                    } else if k.eq_ignore_ascii_case("connection") {
                        conn = v.trim().to_ascii_lowercase();
                    }
                }
            }
            let mut body = vec![0_u8; content_len];
            reader.read_exact(&mut body).expect("body");
            (status, conn, String::from_utf8(body).expect("utf8"))
        };

        for _ in 0..3 {
            write!(
                s,
                "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pastegrab-Token: {tok}\r\n\r\n"
            )
            .expect("write");
            s.flush().expect("flush");
            let (status, conn, body) = read_reply(&mut reader);
            assert_eq!(status, 200);
            assert_eq!(conn, "keep-alive");
            assert_eq!(body, "ok");
        }

        write!(
            s,
            "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pastegrab-Token: {tok}\r\nConnection: close\r\n\r\n"
        )
        .expect("write close");
        s.flush().expect("flush close");
        let (status, conn, _) = read_reply(&mut reader);
        assert_eq!(status, 200);
        assert_eq!(conn, "close");
        let mut eof = [0_u8; 1];
        assert_eq!(reader.read(&mut eof).expect("eof"), 0);
    }
}
