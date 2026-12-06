//! Chrome and Firefox Native Messaging stdio host (`u32` little-endian length-prefixed JSON).

use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::server::{EndpointInfo, EnqueueRequest, read_endpoint};

const MAX_FRAME_BYTES: usize = 1024 * 1024;
const LAUNCH_WAIT: Duration = Duration::from_secs(6);
/// Chrome 109 stops an extension's idle worker after 30 s, and a message from its native host
/// counts as activity, so the host speaks up while the browser keeps it open.
const PING_EVERY: Duration = Duration::from_secs(20);

/// Reads one Native Messaging JSON frame from `reader`. Returns `Ok(None)` on clean EOF.
///
/// # Errors
///
/// I/O, framing, or JSON parse errors.
pub(crate) fn read_frame(reader: &mut impl Read) -> io::Result<Option<Value>> {
    let mut len_buf = [0_u8; 4];
    match reader.read_exact(&mut len_buf) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
        Err(e) => return Err(e),
    }
    let len = usize::try_from(u32::from_le_bytes(len_buf))
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "frame length overflow"))?;
    if len == 0 || len > MAX_FRAME_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid native messaging frame length",
        ));
    }
    let mut body = vec![0_u8; len];
    reader.read_exact(&mut body)?;
    serde_json::from_slice(&body)
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

/// Writes one Native Messaging JSON frame to `writer`.
///
/// # Errors
///
/// Serialization or I/O errors.
pub(crate) fn write_frame(writer: &mut impl Write, value: &Value) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    let len = u32::try_from(bytes.len())
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "frame too large"))?;
    writer.write_all(&len.to_le_bytes())?;
    writer.write_all(&bytes)?;
    writer.flush()
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum HostCommand {
    Discover,
    Enqueue {
        url: String,
        #[serde(default)]
        title: String,
        #[serde(default)]
        peer_id: Option<String>,
    },
}

/// Runs the Native Messaging stdio loop until the browser closes the port.
///
/// # Errors
///
/// Fatal stdio errors.
pub fn run_host(bridge_dir: &Path, launcher_exe: Option<&Path>) -> io::Result<()> {
    let mut stdin = io::stdin().lock();
    let out = Arc::new(Mutex::new(io::stdout()));
    {
        let out = Arc::clone(&out);
        thread::spawn(move || ping_until_closed(&out, PING_EVERY));
    }

    while let Some(raw) = read_frame(&mut stdin)? {
        let Ok(cmd) = serde_json::from_value::<HostCommand>(raw) else {
            continue;
        };
        match cmd {
            HostCommand::Discover => {
                if let Some(ep) = active_endpoint(bridge_dir) {
                    send(
                        &out,
                        &json!({ "type": "bridge_info", "port": ep.port, "token": ep.token }),
                    )?;
                } else {
                    send(&out, &json!({ "type": "no_app" }))?;
                }
            }
            HostCommand::Enqueue {
                url,
                title,
                peer_id,
            } => {
                let ep = match active_endpoint(bridge_dir) {
                    Some(ep) => Some(ep),
                    None => launch_and_wait(bridge_dir, launcher_exe),
                };
                let Some(ep) = ep else {
                    send(
                        &out,
                        &json!({ "type": "error", "message": "pastegrab did not start" }),
                    )?;
                    continue;
                };
                // Hand bridge credentials to the extension first so it registers before fetch starts.
                send(
                    &out,
                    &json!({ "type": "bridge_info", "port": ep.port, "token": ep.token }),
                )?;
                let body = EnqueueRequest {
                    url,
                    title,
                    peer_id,
                };
                if post_enqueue(&ep, &body).is_ok() {
                    send(&out, &json!({ "type": "enqueued" }))?;
                } else {
                    send(
                        &out,
                        &json!({ "type": "error", "message": "failed to queue url" }),
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn send(out: &Mutex<impl Write>, value: &Value) -> io::Result<()> {
    let mut writer = out.lock().unwrap_or_else(PoisonError::into_inner);
    write_frame(&mut *writer, value)
}

fn ping_until_closed(out: &Mutex<impl Write>, every: Duration) {
    loop {
        thread::sleep(every);
        if send(out, &json!({ "type": "ping" })).is_err() {
            return;
        }
    }
}

/// Checks whether CLI args indicate Chrome or Firefox invoked this process as a Native Messaging host.
#[must_use]
pub fn is_native_host_invocation(args: &[String]) -> bool {
    args.iter().skip(1).any(|arg| {
        arg == "--native-host"
            || arg.starts_with("chrome-extension://")
            || arg.ends_with("firefox-host.json")
            || arg.ends_with("chromium-host.json")
            || arg == crate::FIREFOX_EXTENSION_ID
    })
}

fn active_endpoint(bridge_dir: &Path) -> Option<EndpointInfo> {
    let ep = read_endpoint(bridge_dir)?;
    health_check(&ep).then_some(ep)
}

fn health_check(ep: &EndpointInfo) -> bool {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port));
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, Duration::from_millis(500)) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
    let req = format!(
        "GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pastegrab-Token: {}\r\nConnection: close\r\n\r\n",
        ep.token
    );
    stream.write_all(req.as_bytes()).is_ok() && replied_ok(&stream)
}

/// Whether the reply's status line says 200; the line may arrive over several reads.
fn replied_ok(reader: impl Read) -> bool {
    let mut line = Vec::with_capacity(32);
    BufReader::new(reader.take(64))
        .read_until(b'\n', &mut line)
        .is_ok()
        && line.starts_with(b"HTTP/1.1 200")
}

fn launch_and_wait(bridge_dir: &Path, launcher_exe: Option<&Path>) -> Option<EndpointInfo> {
    let exe = launcher_exe?;
    // Inherited stdio would tie the browser's native port to the window's lifetime.
    Command::new(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + LAUNCH_WAIT;
    while Instant::now() < deadline {
        if let Some(ep) = active_endpoint(bridge_dir) {
            return Some(ep);
        }
        thread::sleep(Duration::from_millis(120));
    }
    None
}

fn post_enqueue(ep: &EndpointInfo, payload: &EnqueueRequest) -> io::Result<()> {
    let body = serde_json::to_vec(payload).map_err(io::Error::other)?;
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, ep.port));
    let mut stream = TcpStream::connect_timeout(&addr, Duration::from_secs(2))?;
    stream.set_read_timeout(Some(Duration::from_secs(5)))?;
    stream.set_write_timeout(Some(Duration::from_secs(5)))?;
    let mut request = format!(
        "POST /enqueue HTTP/1.1\r\nHost: 127.0.0.1\r\nX-Pastegrab-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        ep.token,
        body.len()
    )
    .into_bytes();
    request.extend_from_slice(&body);
    stream.write_all(&request)?;
    if replied_ok(&stream) {
        Ok(())
    } else {
        Err(io::Error::other("enqueue rejected"))
    }
}

#[cfg(test)]
mod tests {
    use std::io::{self, Read, Write};
    use std::sync::Mutex;
    use std::time::Duration;

    use super::{HostCommand, ping_until_closed, read_frame, replied_ok};

    /// Takes `writes_left` writes, then fails like a pipe whose reader went away.
    struct Closing {
        written: Vec<u8>,
        writes_left: usize,
    }

    impl Write for Closing {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.writes_left == 0 {
                return Err(io::ErrorKind::BrokenPipe.into());
            }
            self.writes_left -= 1;
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_host_pings_until_the_browser_closes_its_pipe() {
        // Each frame is two writes: its length, then its JSON.
        let out = Mutex::new(Closing {
            written: Vec::new(),
            writes_left: 4,
        });
        ping_until_closed(&out, Duration::from_millis(1));
        let written = out.into_inner().unwrap().written;
        let mut frames = written.as_slice();
        let pings = std::iter::from_fn(|| read_frame(&mut frames).unwrap()).collect::<Vec<_>>();
        let ping = serde_json::json!({ "type": "ping" });
        assert_eq!(pings, [ping.clone(), ping]);
    }

    /// Hands out one byte per read, the way a reply can trickle in over a socket.
    struct Trickle<'a>(&'a [u8]);

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some((&first, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            match buf.first_mut() {
                Some(slot) => {
                    *slot = first;
                    self.0 = rest;
                    Ok(1)
                }
                None => Ok(0),
            }
        }
    }

    #[test]
    fn a_status_line_split_over_reads_still_counts() {
        assert!(replied_ok(Trickle(
            b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok"
        )));
        assert!(!replied_ok(Trickle(b"HTTP/1.1 401 Unauthorized\r\n")));
        assert!(!replied_ok(Trickle(b"HTTP/1.1 ")));
    }

    #[test]
    fn the_extensions_messages_parse_with_their_extra_fields() {
        let discover = r#"{"type":"discover","peer_id":"p","browser_id":"chrome",
                           "browser_name":"Google Chrome","version":"0.5.0"}"#;
        assert!(matches!(
            serde_json::from_str::<HostCommand>(discover),
            Ok(HostCommand::Discover)
        ));
        let enqueue = r#"{"type":"enqueue","url":"https://olympics.com/ru/video/x","title":"Run",
                          "peer_id":"p","browser_id":"edge","browser_name":"Microsoft Edge",
                          "version":"0.5.0"}"#;
        let parsed = serde_json::from_str::<HostCommand>(enqueue).expect("an enqueue");
        assert!(matches!(
            parsed,
            HostCommand::Enqueue { ref url, ref peer_id, .. }
                if url == "https://olympics.com/ru/video/x" && peer_id.as_deref() == Some("p")
        ));
    }
}
