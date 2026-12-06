//! yt-dlp through the bridge, end to end: the materialized plugin, the loopback server and a
//! fake extension that fetches for it. Needs yt-dlp (`PASTEGRAB_YTDLP`, else `yt-dlp` on
//! `PATH`) and a non-loopback address, since the bridge refuses loopback targets.

#![allow(clippy::expect_used, clippy::panic, reason = "test harness")]

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use std::{env, fs};

use pastegrab_bridge::{BridgeServer, materialize};
use serde_json::{Value, json};

const CLIP_LEN: usize = 3 * 1024 * 1024 + 17;

fn clip() -> Vec<u8> {
    (0..CLIP_LEN)
        .map(|i| u8::try_from(i % 251).expect("a byte"))
        .collect()
}

/// An address other hosts could reach this machine at; no packet leaves.
fn lan_ip() -> Option<IpAddr> {
    let probe = UdpSocket::bind("0.0.0.0:0").ok()?;
    probe.connect("192.0.2.1:9").ok()?;
    let ip = probe.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then_some(ip)
}

struct Media {
    url: String,
    hits: Arc<AtomicUsize>,
}

/// Serves `/clip.mp4` with a length, counting every request it gets.
fn media_server(ip: IpAddr) -> Media {
    let listener = TcpListener::bind(SocketAddr::new(ip, 0)).expect("a media port");
    let url = format!(
        "http://{}/clip.mp4",
        listener.local_addr().expect("an address")
    );
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    thread::spawn(move || {
        let body = clip();
        for stream in listener.incoming().flatten() {
            counter.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            let _ = reader.read_line(&mut line);
            let head_only = line.starts_with("HEAD");
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).unwrap_or(0) <= 2 {
                    break;
                }
            }
            let mut out = &stream;
            let _ = write!(
                out,
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n",
                body.len()
            );
            if !head_only {
                let _ = out.write_all(&body);
            }
        }
    });
    Media { url, hits }
}

struct Reply {
    status: u16,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

fn call(addr: &str, method: &str, target: &str, headers: &[(&str, &str)], body: &[u8]) -> Reply {
    let mut stream = TcpStream::connect(addr).expect("connect");
    stream
        .set_read_timeout(Some(Duration::from_secs(40)))
        .expect("a timeout");
    write!(
        stream,
        "{method} {target} HTTP/1.1\r\nHost: {addr}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    )
    .expect("a request line");
    for (name, value) in headers {
        write!(stream, "{name}: {value}\r\n").expect("a header");
    }
    stream.write_all(b"\r\n").expect("the end of headers");
    stream.write_all(body).expect("a body");
    let mut raw = Vec::new();
    let _ = stream.read_to_end(&mut raw);
    let split = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .expect("a head");
    let head = String::from_utf8_lossy(&raw[..split]).into_owned();
    let mut lines = head.lines();
    let status = lines
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|c| c.parse().ok())
        .expect("a status");
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    Reply {
        status,
        headers,
        body: raw[split + 4..].to_vec(),
    }
}

#[derive(Clone, Copy)]
enum Behaviour {
    Whole,
    BreakAfter(usize),
}

/// What the extension does: register, long-poll, fetch each job and stream it back.
fn fake_extension(
    bridge: String,
    token: String,
    behaviour: Behaviour,
    stop: Arc<AtomicBool>,
    relayed: Arc<AtomicUsize>,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let auth = [("X-Pastegrab-Token", token.as_str())];
        let peer = json!({"peer_id": "p1", "browser_id": "chrome", "browser_name": "Chrome",
                          "version": "0.5.0"});
        let registered = call(
            &bridge,
            "POST",
            "/peer/register",
            &auth,
            peer.to_string().as_bytes(),
        );
        assert_eq!(registered.status, 200);
        while !stop.load(Ordering::SeqCst) {
            let polled = call(
                &bridge,
                "GET",
                "/peer/next?peer_id=p1&timeout=1",
                &auth,
                b"",
            );
            if polled.status != 200 {
                continue;
            }
            let job: Value = serde_json::from_slice(&polled.body).expect("a job");
            relayed.fetch_add(1, Ordering::SeqCst);
            let id = job["job_id"].as_str().expect("an id").to_owned();
            let url = job["url"].as_str().expect("a url");
            let (host, path) = url
                .strip_prefix("http://")
                .and_then(|rest| rest.split_once('/'))
                .expect("a plain http url");
            let method = job["method"].as_str().unwrap_or("GET");
            let fetched = call(host, method, &format!("/{path}"), &[], b"");
            let head = json!({
                "status": fetched.status,
                "url": url,
                "headers": fetched.headers.iter()
                    .map(|(k, v)| [k.as_str(), v.as_str()]).collect::<Vec<_>>(),
            });
            let head_path = format!("/peer/head?job_id={id}");
            call(
                &bridge,
                "POST",
                &head_path,
                &auth,
                head.to_string().as_bytes(),
            );
            let limit = match behaviour {
                Behaviour::Whole => fetched.body.len(),
                Behaviour::BreakAfter(n) => n.min(fetched.body.len()),
            };
            for (seq, piece) in fetched.body[..limit].chunks(256 * 1024).enumerate() {
                let chunk_path = format!("/peer/chunk?job_id={id}&seq={seq}");
                if call(&bridge, "POST", &chunk_path, &auth, piece).status != 200 {
                    break;
                }
            }
            let (end, body) = match behaviour {
                Behaviour::Whole => ("end", String::new()),
                Behaviour::BreakAfter(_) => {
                    ("error", json!({"error": "net::ERR_FAILED"}).to_string())
                }
            };
            call(
                &bridge,
                "POST",
                &format!("/peer/{end}?job_id={id}"),
                &auth,
                body.as_bytes(),
            );
        }
    })
}

fn ytdlp(plugins: &Path, server: &BridgeServer, out: &Path, url: &str) -> Output {
    let program = env::var_os("PASTEGRAB_YTDLP").unwrap_or_else(|| "yt-dlp".into());
    Command::new(program)
        .args(["--ignore-config", "--no-plugin-dirs", "--plugin-dirs"])
        .arg(plugins)
        .args(["--proxy", &server.url(), "--downloader", "native"])
        .args(["--retries", "1", "--extractor-retries", "0", "-v", "-P"])
        .arg(out)
        .args(["-o", "clip.%(ext)s", "--", url])
        .env("PASTEGRAB_BRIDGE_URL", server.url())
        .env("PASTEGRAB_BRIDGE_TOKEN", server.token())
        .output()
        .expect("yt-dlp runs")
}

struct Fixture {
    dir: PathBuf,
    plugins: PathBuf,
    server: BridgeServer,
    media: Media,
}

fn fixture(name: &str) -> Option<Fixture> {
    let ip = lan_ip()?;
    let dir = env::temp_dir().join(format!("pastegrab-bridge-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("a temp folder");
    let plugins = materialize(&dir, Path::new("/nonexistent/pastegrab-app"))
        .expect("the bridge files")
        .plugin_dir;
    let server = BridgeServer::start(None).expect("a bridge");
    Some(Fixture {
        dir,
        plugins,
        server,
        media: media_server(ip),
    })
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
#[ignore = "needs yt-dlp and a non-loopback address"]
fn every_request_goes_through_the_extension_and_the_file_arrives_whole() {
    let Some(fx) = fixture("whole") else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let relayed = Arc::new(AtomicUsize::new(0));
    let peer = fake_extension(
        format!("127.0.0.1:{}", fx.server.port()),
        fx.server.token().to_owned(),
        Behaviour::Whole,
        Arc::clone(&stop),
        Arc::clone(&relayed),
    );
    let output = ytdlp(&fx.plugins, &fx.server, &fx.dir, &fx.media.url);
    stop.store(true, Ordering::SeqCst);
    peer.join().expect("the extension");
    let log = text(&output);
    assert!(output.status.success(), "{log}");
    assert!(log.contains("pastegrab_browser"), "{log}");
    assert_eq!(fs::read(fx.dir.join("clip.mp4")).expect("the clip"), clip());
    let hits = fx.media.hits.load(Ordering::SeqCst);
    assert!(hits > 0);
    assert_eq!(
        hits,
        relayed.load(Ordering::SeqCst),
        "a request bypassed the bridge"
    );
    let _ = fs::remove_dir_all(&fx.dir);
}

#[test]
#[ignore = "needs yt-dlp and a non-loopback address"]
fn a_body_the_browser_breaks_off_never_lands_as_a_finished_file() {
    let Some(fx) = fixture("broken") else {
        return;
    };
    let stop = Arc::new(AtomicBool::new(false));
    let relayed = Arc::new(AtomicUsize::new(0));
    let peer = fake_extension(
        format!("127.0.0.1:{}", fx.server.port()),
        fx.server.token().to_owned(),
        Behaviour::BreakAfter(CLIP_LEN / 2),
        Arc::clone(&stop),
        Arc::clone(&relayed),
    );
    let output = ytdlp(&fx.plugins, &fx.server, &fx.dir, &fx.media.url);
    stop.store(true, Ordering::SeqCst);
    peer.join().expect("the extension");
    let log = text(&output);
    assert!(!output.status.success(), "{log}");
    assert!(!fx.dir.join("clip.mp4").exists(), "{log}");
    let _ = fs::remove_dir_all(&fx.dir);
}

#[test]
#[ignore = "needs yt-dlp and a non-loopback address"]
fn without_a_browser_yt_dlp_fails_with_the_unavailable_marker_and_sends_nothing() {
    let Some(fx) = fixture("absent") else {
        return;
    };
    let started = Instant::now();
    let output = ytdlp(&fx.plugins, &fx.server, &fx.dir, &fx.media.url);
    let log = text(&output);
    assert!(!output.status.success(), "{log}");
    assert!(log.contains("pastegrab-bridge-unavailable"), "{log}");
    assert_eq!(fx.media.hits.load(Ordering::SeqCst), 0, "{log}");
    assert!(
        started.elapsed() < Duration::from_secs(30),
        "{:?}",
        started.elapsed()
    );
    let _ = fs::remove_dir_all(&fx.dir);
}
