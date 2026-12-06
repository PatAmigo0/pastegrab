//! Network preferences, validated proxy URLs, credential redaction and geo-restriction parsing.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use url::{Host, Url};

/// Why a proxy address string was rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProxyParseError {
    /// Empty or whitespace-only input.
    Empty,
    /// Scheme is not one of `http`, `https`, `socks4`, `socks4a`, `socks5`, `socks5h`.
    UnsupportedScheme,
    /// Malformed URL or missing host.
    Invalid,
}

impl fmt::Display for ProxyParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "empty proxy address",
            Self::UnsupportedScheme => "unsupported proxy scheme",
            Self::Invalid => "invalid proxy address",
        })
    }
}

impl std::error::Error for ProxyParseError {}

/// A validated proxy endpoint (`http://`, `https://`, `socks4://`, `socks4a://`, `socks5://` or
/// `socks5h://`). `Display` and `Debug` redact embedded credentials.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct ProxyUrl(String);

impl ProxyUrl {
    /// Validates `raw`; a bare `host:port` defaults to `http://`.
    ///
    /// # Errors
    ///
    /// [`ProxyParseError`] when empty, malformed, missing a host or using an unknown scheme.
    pub fn parse(raw: &str) -> Result<Self, ProxyParseError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(ProxyParseError::Empty);
        }
        if trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return Err(ProxyParseError::Invalid);
        }
        let candidate = if trimmed.contains("://") {
            trimmed.to_owned()
        } else {
            format!("http://{trimmed}")
        };
        let parsed = Url::parse(&candidate).map_err(|_| ProxyParseError::Invalid)?;
        if !is_supported_scheme(parsed.scheme()) {
            return Err(ProxyParseError::UnsupportedScheme);
        }
        if parsed.host_str().is_none_or(str::is_empty) {
            return Err(ProxyParseError::Invalid);
        }
        // Strip trailing slash from bare `http://host:port/` so tools see a clean proxy authority.
        let normalized =
            if parsed.path() == "/" && parsed.query().is_none() && parsed.fragment().is_none() {
                parsed.as_str().trim_end_matches('/').to_owned()
            } else {
                parsed.as_str().to_owned()
            };
        Ok(Self(normalized))
    }

    /// Raw proxy URL passed to network tools; never log this directly.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the proxy speaks a SOCKS protocol.
    #[must_use]
    pub fn is_socks(&self) -> bool {
        self.scheme().is_some_and(|s| s.starts_with("socks"))
    }

    /// Whether the proxy speaks HTTP or HTTPS CONNECT (supported by ffmpeg as well as yt-dlp).
    #[must_use]
    pub fn is_http(&self) -> bool {
        matches!(self.scheme(), Some("http" | "https"))
    }

    /// Proxy URL with any `user:pass@` replaced by `***@`.
    #[must_use]
    pub fn redacted(&self) -> String {
        redact_url_userinfo(&self.0)
    }

    fn scheme(&self) -> Option<&str> {
        self.0.split_once("://").map(|(scheme, _)| scheme)
    }
}

impl fmt::Display for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.redacted())
    }
}

impl fmt::Debug for ProxyUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ProxyUrl({:?})", self.redacted())
    }
}

/// How pastegrab routes network traffic.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum ProxyMode {
    /// Follow the active VPN and Windows system proxy settings.
    #[default]
    System,
    /// Ignore system proxy settings and connect directly.
    Direct,
    /// Route through a user-supplied local or remote proxy.
    Manual(ProxyUrl),
}

/// A browser installation detected on this PC.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DetectedBrowser {
    /// Stable identifier saved in `settings.json`, such as `"chrome"` or `"yandex"`.
    pub id: String,
    /// Human-readable browser name shown in Settings.
    pub label: String,
    /// Exact argument for yt-dlp's `--cookies-from-browser` (may include a `:profile` path).
    pub ytdlp_arg: String,
    /// Whether this browser is the OS default for `http` links.
    pub is_default: bool,
}

/// Which browser's cookies yt-dlp may read for logged-in or rate-limited sites.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum BrowserChoice {
    /// Do not read browser cookies.
    #[default]
    None,
    /// Automatically pick the PC's default detected browser.
    Auto,
    /// Use the detected browser matching this stable id.
    Id(String),
}

impl BrowserChoice {
    /// Stable string for `settings.json`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::None => "none",
            Self::Auto => "auto",
            Self::Id(id) => id,
        }
    }

    /// Parses a saved value from `settings.json`.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control() || b == b' ') {
            return None;
        }
        Some(match trimmed {
            "none" => Self::None,
            "auto" => Self::Auto,
            id => Self::Id(id.to_ascii_lowercase()),
        })
    }

    /// Resolves this choice against the browsers currently detected on the PC.
    #[must_use]
    pub fn resolve<'a>(&'a self, detected: &'a [DetectedBrowser]) -> Option<&'a str> {
        match self {
            Self::None => None,
            Self::Auto => detected
                .iter()
                .find(|b| b.is_default)
                .or_else(|| detected.first())
                .map(|b| b.ytdlp_arg.as_str()),
            Self::Id(id) => detected
                .iter()
                .find(|b| b.id == *id)
                .map(|b| b.ytdlp_arg.as_str()),
        }
    }
}

/// Maps a Windows `UserChoice\ProgId` value to a stable browser id.
#[must_use]
pub fn browser_id_from_progid(prog_id: &str) -> Option<&'static str> {
    let lower = prog_id.to_ascii_lowercase();
    if lower.starts_with("yandex") {
        Some("yandex")
    } else if lower.starts_with("chrome") {
        Some("chrome")
    } else if lower.starts_with("firefox") {
        Some("firefox")
    } else if lower.starts_with("msedge") {
        Some("edge")
    } else if lower.starts_with("opera") {
        Some("opera")
    } else if lower.starts_with("brave") {
        Some("brave")
    } else if lower.starts_with("vivaldi") {
        Some("vivaldi")
    } else if lower.starts_with("chromium") {
        Some("chromium")
    } else {
        None
    }
}

/// Whether pastegrab routes downloads through a connected browser extension.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub enum BridgeMode {
    /// Direct first; retry once through an active browser extension on block or login walls.
    #[default]
    Auto,
    /// Route every probe and download through a connected browser extension (privacy / VPN).
    Always,
    /// Never route downloads through browser extensions.
    Off,
}

impl BridgeMode {
    /// Stable string for `settings.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Always => "always",
            Self::Off => "off",
        }
    }

    /// Parses a saved value from `settings.json`.
    #[must_use]
    pub fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "auto" => Some(Self::Auto),
            "always" => Some(Self::Always),
            "off" => Some(Self::Off),
            _ => None,
        }
    }
}

/// One live browser extension currently connected to the local bridge.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConnectedBrowser {
    /// Ephemeral session identifier assigned by the extension.
    pub peer_id: String,
    /// Normalized browser identifier (e.g. `"chrome"`, `"edge"`, `"firefox"`, `"yandex"`).
    pub browser_id: String,
    /// Human-readable browser name reported by the extension.
    pub browser_name: String,
    /// Extension version string.
    pub version: String,
}

/// Network path chosen for a single probe or download attempt.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum DownloadRoute {
    /// Direct connection or configured Windows/manual proxy.
    #[default]
    Direct,
    /// Through a connected browser extension (explicit `peer_id` or automatic pick).
    Browser(Option<String>),
}

impl DownloadRoute {
    /// Whether this route uses the browser extension bridge.
    #[must_use]
    pub const fn is_browser(&self) -> bool {
        matches!(self, Self::Browser(_))
    }

    /// Explicit target peer identifier when pinned to a specific browser session.
    #[must_use]
    pub fn peer_id(&self) -> Option<&str> {
        match self {
            Self::Direct => None,
            Self::Browser(peer) => peer.as_deref(),
        }
    }
}

/// Why a URL was refused by the browser bridge SSRF guard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BridgeUrlError {
    /// URL could not be parsed.
    Invalid,
    /// Only `http` and `https` targets may be relayed.
    UnsupportedScheme,
    /// Loopback, unspecified or link-local target blocked to prevent SSRF.
    DisallowedHost,
}

impl fmt::Display for BridgeUrlError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Invalid => "invalid bridge target url",
            Self::UnsupportedScheme => "unsupported bridge url scheme",
            Self::DisallowedHost => "disallowed local bridge host",
        })
    }
}

impl std::error::Error for BridgeUrlError {}

/// Validates that a URL relayed through a browser extension is public `http(s)`.
///
/// # Errors
///
/// [`BridgeUrlError`] for malformed URLs, non-HTTP schemes, or loopback/link-local hosts.
pub fn validate_bridge_url(raw: &str) -> Result<Url, BridgeUrlError> {
    let parsed = Url::parse(raw.trim()).map_err(|_| BridgeUrlError::Invalid)?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(BridgeUrlError::UnsupportedScheme);
    }
    match parsed.host() {
        Some(Host::Domain(domain)) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty() || lower == "localhost" || lower.ends_with(".localhost") {
                return Err(BridgeUrlError::DisallowedHost);
            }
            if let Ok(ip) = lower.parse::<IpAddr>()
                && is_disallowed_ip(ip)
            {
                return Err(BridgeUrlError::DisallowedHost);
            }
        }
        Some(Host::Ipv4(ip)) if is_disallowed_v4(ip) => {
            return Err(BridgeUrlError::DisallowedHost);
        }
        Some(Host::Ipv6(ip)) if is_disallowed_v6(ip) => {
            return Err(BridgeUrlError::DisallowedHost);
        }
        Some(Host::Ipv4(_) | Host::Ipv6(_)) => {}
        None => return Err(BridgeUrlError::Invalid),
    }
    Ok(parsed)
}

const fn is_disallowed_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_disallowed_v4(v4),
        IpAddr::V6(v6) => is_disallowed_v6(v6),
    }
}

const fn is_disallowed_v4(ip: Ipv4Addr) -> bool {
    ip.is_loopback() || ip.is_unspecified() || ip.is_link_local()
}

const fn is_disallowed_v6(ip: Ipv6Addr) -> bool {
    if ip.is_loopback() || ip.is_unspecified() {
        return true;
    }
    let seg0 = ip.segments()[0];
    if (seg0 & 0xffc0) == 0xfe80 {
        return true;
    }
    match ip.to_ipv4_mapped() {
        Some(v4) => is_disallowed_v4(v4),
        None => false,
    }
}

/// Runtime network preferences shared by resolvers, fetchers and updates.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NetworkConfig {
    /// Proxy routing mode.
    pub proxy: ProxyMode,
    /// Optional browser cookie source for yt-dlp.
    pub browser: BrowserChoice,
    /// Browser extension bridge routing policy.
    pub bridge: BridgeMode,
}

/// Parses a Windows `Internet Settings\ProxyServer` registry string into a [`ProxyUrl`].
///
/// Accepts `host:port`, `scheme://host:port` or per-protocol pairs such as
/// `http=127.0.0.1:8080;https=127.0.0.1:8080;socks=127.0.0.1:1080`.
#[must_use]
pub fn parse_win_proxy_server(raw: &str) -> Option<ProxyUrl> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if !trimmed.contains('=') {
        return ProxyUrl::parse(trimmed).ok();
    }
    let mut https = None;
    let mut http = None;
    let mut socks = None;
    for entry in trimmed.split(';') {
        let Some((key, value)) = entry.split_once('=') else {
            continue;
        };
        let value = value.trim();
        if value.is_empty() {
            continue;
        }
        match key.trim().to_ascii_lowercase().as_str() {
            "https" => https = Some(value),
            "http" => http = Some(value),
            "socks" => socks = Some(value),
            _ => {}
        }
    }
    if let Some(addr) = https.or(http) {
        return ProxyUrl::parse(addr).ok();
    }
    let addr = socks?;
    if addr.contains("://") {
        ProxyUrl::parse(addr).ok()
    } else {
        ProxyUrl::parse(&format!("socks5://{addr}")).ok()
    }
}

/// Strips proxy credentials, `Proxy map` dumps and auth/cookie headers from text before display
/// or diagnostic export.
#[must_use]
pub fn redact_secrets(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let lower = line.to_ascii_lowercase();
        let trimmed = lower.trim_start();
        if lower.contains("proxy map") {
            out.push_str("[proxy details hidden]");
        } else if trimmed.starts_with("cookie:")
            || trimmed.starts_with("set-cookie:")
            || trimmed.starts_with("authorization:")
            || trimmed.starts_with("proxy-authorization:")
        {
            out.push_str("[header hidden]");
        } else {
            out.push_str(&redact_line_urls(line));
        }
    }
    out
}

/// Extracts the allowed-country list from yt-dlp's `GeoRestrictedError` message, if present.
#[must_use]
pub fn extract_geo_countries(detail: &str) -> Option<String> {
    const PREFIX: &str = "this video is available in ";
    for line in detail.lines() {
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();
        if let Some(pos) = lower.find(PREFIX) {
            let start = pos + PREFIX.len();
            let rest = trimmed.get(start..)?.trim().trim_end_matches('.');
            if !rest.is_empty() {
                return Some(rest.to_owned());
            }
        }
    }
    None
}

fn is_supported_scheme(scheme: &str) -> bool {
    matches!(
        scheme,
        "http" | "https" | "socks4" | "socks4a" | "socks5" | "socks5h"
    )
}

fn redact_line_urls(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(pos) = rest.find("://") {
        let after_scheme = pos + 3;
        let tail = &rest[after_scheme..];
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, '\'' | '"' | ')' | ']' | '>' | ','))
            .unwrap_or(tail.len());
        let url_tail = &tail[..end];
        let authority_end = url_tail.find(['/', '?', '#']).unwrap_or(url_tail.len());
        let authority = &url_tail[..authority_end];
        if let Some(at) = authority.rfind('@') {
            result.push_str(&rest[..after_scheme]);
            result.push_str("***@");
            result.push_str(&url_tail[at + 1..]);
        } else {
            result.push_str(&rest[..after_scheme + end]);
        }
        rest = &rest[after_scheme + end..];
    }
    result.push_str(rest);
    result
}

fn redact_url_userinfo(url: &str) -> String {
    redact_line_urls(url)
}

#[cfg(test)]
mod tests {
    use super::{
        BridgeMode, BridgeUrlError, BrowserChoice, DetectedBrowser, ProxyParseError, ProxyUrl,
        browser_id_from_progid, extract_geo_countries, parse_win_proxy_server, redact_secrets,
        validate_bridge_url,
    };

    #[test]
    fn proxy_url_normalizes_and_redacts_credentials() {
        let bare = ProxyUrl::parse("127.0.0.1:10809").expect("bare host:port");
        assert_eq!(bare.as_str(), "http://127.0.0.1:10809");
        assert!(bare.is_http());
        assert!(!bare.is_socks());

        let socks = ProxyUrl::parse("socks5://user:s3cr3t@127.0.0.1:10808").expect("socks5");
        assert!(socks.is_socks());
        assert!(!socks.is_http());
        assert_eq!(socks.to_string(), "socks5://***@127.0.0.1:10808");
        assert!(!format!("{socks:?}").contains("s3cr3t"));

        assert_eq!(ProxyUrl::parse("   "), Err(ProxyParseError::Empty));
        assert_eq!(
            ProxyUrl::parse("ftp://127.0.0.1:21"),
            Err(ProxyParseError::UnsupportedScheme)
        );
        assert_eq!(
            ProxyUrl::parse("http://bad host:8080"),
            Err(ProxyParseError::Invalid)
        );
    }

    #[test]
    fn windows_registry_proxy_formats_parse() {
        assert_eq!(
            parse_win_proxy_server("127.0.0.1:10809").map(|p| p.as_str().to_owned()),
            Some("http://127.0.0.1:10809".to_owned())
        );
        assert_eq!(
            parse_win_proxy_server("http=127.0.0.1:8080;https=127.0.0.1:8443")
                .map(|p| p.as_str().to_owned()),
            Some("http://127.0.0.1:8443".to_owned())
        );
        assert_eq!(
            parse_win_proxy_server("socks=127.0.0.1:1080").map(|p| p.as_str().to_owned()),
            Some("socks5://127.0.0.1:1080".to_owned())
        );
        assert_eq!(parse_win_proxy_server(""), None);
    }

    #[test]
    fn redact_secrets_strips_proxy_auth_and_headers() {
        let raw = "\
[debug] Proxy map: {'http': 'http://alice:pw@127.0.0.1:8080'}
ERROR: Unable to connect to proxy http://bob:secret@127.0.0.1:8080/test
Cookie: session=topsecret
Authorization: Bearer tok123
normal line https://example.org/video";
        let scrubbed = redact_secrets(raw);
        assert!(!scrubbed.contains("alice"));
        assert!(!scrubbed.contains("bob"));
        assert!(!scrubbed.contains("secret"));
        assert!(!scrubbed.contains("topsecret"));
        assert!(!scrubbed.contains("tok123"));
        assert!(scrubbed.contains("[proxy details hidden]"));
        assert!(scrubbed.contains("http://***@127.0.0.1:8080/test"));
        assert!(scrubbed.contains("normal line https://example.org/video"));
    }

    #[test]
    fn geo_countries_extracted_from_ytdlp_error() {
        let msg = "\
ERROR: [OlympicsReplay] clip: This video is not available from your location due to geo restriction
This video is available in United States, Germany, France.
You might want to use a VPN or a proxy server (with --proxy) to workaround.";
        assert_eq!(
            extract_geo_countries(msg).as_deref(),
            Some("United States, Germany, France")
        );
        assert_eq!(extract_geo_countries("ERROR: Video unavailable"), None);
    }

    #[test]
    fn browser_choice_resolves_against_detected_installs() {
        let detected = vec![
            DetectedBrowser {
                id: "chrome".into(),
                label: "Google Chrome".into(),
                ytdlp_arg: "chrome".into(),
                is_default: false,
            },
            DetectedBrowser {
                id: "yandex".into(),
                label: "Яндекс Браузер".into(),
                ytdlp_arg: "chromium:C:\\Users\\User\\AppData\\Local\\Yandex\\YandexBrowser\\User Data\\Default".into(),
                is_default: true,
            },
        ];
        assert_eq!(BrowserChoice::None.resolve(&detected), None);
        assert_eq!(
            BrowserChoice::Auto.resolve(&detected),
            Some(
                "chromium:C:\\Users\\User\\AppData\\Local\\Yandex\\YandexBrowser\\User Data\\Default"
            )
        );
        assert_eq!(
            BrowserChoice::Id("chrome".into()).resolve(&detected),
            Some("chrome")
        );
        assert_eq!(BrowserChoice::parse("auto"), Some(BrowserChoice::Auto));
        assert_eq!(
            BrowserChoice::parse("Yandex"),
            Some(BrowserChoice::Id("yandex".into()))
        );
        assert_eq!(browser_id_from_progid("YandexHTML.ABC"), Some("yandex"));
        assert_eq!(
            browser_id_from_progid("FirefoxURL-308046B0AF4A39CB"),
            Some("firefox")
        );
        assert_eq!(browser_id_from_progid("ChromeHTML"), Some("chrome"));
    }

    #[test]
    fn bridge_mode_and_url_ssrf_guard() {
        assert_eq!(BridgeMode::parse("auto"), Some(BridgeMode::Auto));
        assert_eq!(BridgeMode::parse("ALWAYS"), Some(BridgeMode::Always));
        assert_eq!(BridgeMode::parse("off"), Some(BridgeMode::Off));
        assert_eq!(BridgeMode::parse("chrome"), None);

        assert!(validate_bridge_url("https://olympics.com/ru/video/test").is_ok());
        assert!(validate_bridge_url("http://example.org/clip.mp4").is_ok());
        assert_eq!(
            validate_bridge_url("file:///C:/Windows/win.ini").err(),
            Some(BridgeUrlError::UnsupportedScheme)
        );
        assert_eq!(
            validate_bridge_url("chrome://extensions").err(),
            Some(BridgeUrlError::UnsupportedScheme)
        );
        assert_eq!(
            validate_bridge_url("http://127.0.0.1:8080/secret").err(),
            Some(BridgeUrlError::DisallowedHost)
        );
        assert_eq!(
            validate_bridge_url("http://localhost./api").err(),
            Some(BridgeUrlError::DisallowedHost)
        );
        assert_eq!(
            validate_bridge_url("http://169.254.169.254/latest/meta-data").err(),
            Some(BridgeUrlError::DisallowedHost)
        );
        assert_eq!(
            validate_bridge_url("http://[::1]:9000/x").err(),
            Some(BridgeUrlError::DisallowedHost)
        );
        assert_eq!(
            validate_bridge_url("http://[::ffff:127.0.0.1]/x").err(),
            Some(BridgeUrlError::DisallowedHost)
        );
    }
}
