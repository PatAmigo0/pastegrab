//! Release files: small ones read whole, packages streamed to disk, each refused once it passes
//! the size its caller expects.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;
use std::time::Duration;

use pastegrab_app::network::SharedNetwork;
use ureq::{Agent, Proxy};

/// Plain downloads, for app updates.
#[derive(Clone)]
pub struct Downloads {
    agent: Agent,
    network: SharedNetwork,
}

impl Default for Downloads {
    fn default() -> Self {
        Self {
            agent: build_agent(None),
            network: SharedNetwork::default(),
        }
    }
}

impl Downloads {
    /// Uses live proxy settings from `network`.
    #[must_use]
    pub fn with_network(network: SharedNetwork) -> Self {
        Self {
            network,
            ..Self::default()
        }
    }

    fn agent(&self) -> io::Result<Agent> {
        let proxy = self.network.effective().proxy;
        if let Some(url) = proxy.url().filter(|u| u.is_http()) {
            let parsed = Proxy::new(url.as_str()).map_err(io::Error::other)?;
            return Ok(build_agent(Some(parsed)));
        }
        if proxy.is_direct() {
            return Ok(build_agent(None));
        }
        Ok(self.agent.clone())
    }

    /// The body of `url`.
    ///
    /// # Errors
    ///
    /// `NotFound` for a missing file, `FileTooLarge` past `limit` bytes, or the network's error.
    pub fn read(&self, url: &str, limit: u64) -> io::Result<Vec<u8>> {
        let mut response = self.agent()?.get(url).call().map_err(io_error)?;
        let mut body = Vec::new();
        response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1))
            .read_to_end(&mut body)?;
        if u64::try_from(body.len()).unwrap_or(u64::MAX) > limit {
            return Err(too_large(limit));
        }
        Ok(body)
    }

    /// Streams `url` into `dest`, which holds nothing after a failure.
    ///
    /// # Errors
    ///
    /// As `read`, plus the disk's.
    pub fn save(&self, url: &str, dest: &Path, limit: u64) -> io::Result<()> {
        let saved = self.stream(url, dest, limit);
        if saved.is_err() {
            let _ = fs::remove_file(dest);
        }
        saved
    }

    fn stream(&self, url: &str, dest: &Path, limit: u64) -> io::Result<()> {
        let mut response = self.agent()?.get(url).call().map_err(io_error)?;
        let mut file = File::create(dest)?;
        let mut body = response
            .body_mut()
            .as_reader()
            .take(limit.saturating_add(1));
        if io::copy(&mut body, &mut file)? > limit {
            return Err(too_large(limit));
        }
        file.sync_all()
    }

    /// Posts a small JSON payload (for optional telemetry or Telegram reports) with `timeout`.
    ///
    /// # Errors
    ///
    /// Network or non-2xx HTTP status errors.
    pub fn post_json(
        &self,
        url: &str,
        bearer: Option<&str>,
        body: &[u8],
        timeout: Duration,
    ) -> io::Result<()> {
        let agent = self.agent()?;
        let mut req = agent
            .post(url)
            .header("Content-Type", "application/json")
            .config()
            .timeout_global(Some(timeout))
            .timeout_recv_response(Some(timeout))
            .build();
        if let Some(token) = bearer {
            req = req.header("Authorization", &format!("Bearer {token}"));
        }
        let _ = req.send(body).map_err(io_error)?;
        Ok(())
    }
}

fn build_agent(proxy: Option<Proxy>) -> Agent {
    Agent::config_builder()
        .proxy(proxy)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .user_agent(concat!("pastegrab/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn io_error(e: ureq::Error) -> io::Error {
    match e {
        ureq::Error::Io(e) => e,
        ureq::Error::StatusCode(404 | 410) => {
            io::Error::new(io::ErrorKind::NotFound, e.to_string())
        }
        other => io::Error::other(other),
    }
}

fn too_large(limit: u64) -> io::Error {
    io::Error::new(
        io::ErrorKind::FileTooLarge,
        format!("longer than the {limit} bytes expected"),
    )
}
