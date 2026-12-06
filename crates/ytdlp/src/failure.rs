//! yt-dlp's error text turned into a failure kind; `app` decides what each kind means.

use pastegrab_domain::job::{FailureKind, Step};

/// "DLL not found" and "entry point not found", from a tool that needs a newer Windows.
const DLL_EXIT_CODES: [u32; 2] = [0xC000_0135, 0xC000_0139];

/// Lowercase patterns; first match wins, so narrow patterns go above wider ones.
const PATTERNS: &[(&str, FailureKind)] = &[
    (
        "pastegrab-bridge-unavailable",
        FailureKind::BridgeUnavailable,
    ),
    ("no space left on device", FailureKind::DiskFull),
    ("not enough space on the disk", FailureKind::DiskFull),
    ("[errno 28]", FailureKind::DiskFull),
    ("no module named", FailureKind::ToolBroken),
    ("ffmpeg not found", FailureKind::ToolBroken),
    ("impersonate target", FailureKind::BotWall),
    ("drm protected", FailureKind::DrmProtected),
    ("this video is drm", FailureKind::DrmProtected),
    ("widevine", FailureKind::DrmProtected),
    ("playready", FailureKind::DrmProtected),
    ("fairplay", FailureKind::DrmProtected),
    ("geo restriction", FailureKind::GeoBlocked),
    ("geo-restricted", FailureKind::GeoBlocked),
    ("georestricted", FailureKind::GeoBlocked),
    ("geoblocked", FailureKind::GeoBlocked),
    ("blocked it in your country", FailureKind::GeoBlocked),
    ("blocked in your country", FailureKind::GeoBlocked),
    ("available in your country", FailureKind::GeoBlocked),
    ("not available in your country", FailureKind::GeoBlocked),
    ("not available in your region", FailureKind::GeoBlocked),
    ("not available from your location", FailureKind::GeoBlocked),
    ("not available in your location", FailureKind::GeoBlocked),
    ("use a vpn or a proxy", FailureKind::GeoBlocked),
    ("http error 451", FailureKind::GeoBlocked),
    ("unable to connect to proxy", FailureKind::ProxyError),
    ("cannot connect to proxy", FailureKind::ProxyError),
    ("tunnel connection failed", FailureKind::ProxyError),
    ("proxyerror", FailureKind::ProxyError),
    ("proxy error", FailureKind::ProxyError),
    ("proxyconnect", FailureKind::ProxyError),
    ("http error 407", FailureKind::ProxyError),
    ("socks", FailureKind::ProxyError),
    ("unsupported url", FailureKind::Unsupported),
    ("this live event will begin", FailureKind::NotStarted),
    ("premieres in", FailureKind::NotStarted),
    ("the channel is not currently live", FailureKind::NotStarted),
    ("not a bot", FailureKind::BotCheck),
    ("http error 429", FailureKind::BotCheck),
    ("too many requests", FailureKind::BotCheck),
    ("private video", FailureKind::NeedsLogin),
    ("sign in to confirm your age", FailureKind::NeedsLogin),
    (
        "only available for registered users",
        FailureKind::NeedsLogin,
    ),
    ("login required", FailureKind::NeedsLogin),
    ("members-only", FailureKind::NeedsLogin),
    ("http error 401", FailureKind::NeedsLogin),
    ("could not copy chrome cookie", FailureKind::NeedsLogin),
    ("could not copy edge cookie", FailureKind::NeedsLogin),
    ("could not copy opera cookie", FailureKind::NeedsLogin),
    ("could not copy brave cookie", FailureKind::NeedsLogin),
    ("could not find firefox cookies", FailureKind::NeedsLogin),
    ("failed to decrypt with dpapi", FailureKind::NeedsLogin),
    ("--cookies-from-browser", FailureKind::NeedsLogin),
    ("video unavailable", FailureKind::Unavailable),
    ("this video is unavailable", FailureKind::Unavailable),
    ("this video has been removed", FailureKind::Unavailable),
    (
        "account associated with this video has been terminated",
        FailureKind::Unavailable,
    ),
    ("http error 404", FailureKind::Unavailable),
    ("http error 410", FailureKind::Unavailable),
    ("not found.", FailureKind::Unavailable),
    ("cloudflare anti-bot challenge", FailureKind::BotWall),
    ("unable to extract", FailureKind::EngineOutdated),
    ("signature extraction failed", FailureKind::EngineOutdated),
    ("signature solving failed", FailureKind::EngineOutdated),
    ("n challenge solving failed", FailureKind::EngineOutdated),
    ("only images are available", FailureKind::EngineOutdated),
    ("please report this issue", FailureKind::EngineOutdated),
    ("timed out", FailureKind::Network),
    ("connection reset", FailureKind::Network),
    ("connection was reset", FailureKind::Network),
    ("connection refused", FailureKind::Network),
    ("connection aborted", FailureKind::Network),
    ("connection failed", FailureKind::Network),
    ("network is unreachable", FailureKind::Network),
    ("temporary failure in name resolution", FailureKind::Network),
    ("name or service not known", FailureKind::Network),
    ("getaddrinfo failed", FailureKind::Network),
    ("could not resolve host", FailureKind::Network),
    ("remote end closed connection", FailureKind::Network),
    ("empty reply from server", FailureKind::Network),
    ("recv failure", FailureKind::Network),
    ("failed to perform", FailureKind::Network),
    ("incompleteread", FailureKind::Network),
    (
        "eof occurred in violation of protocol",
        FailureKind::Network,
    ),
    ("unexpected_eof_while_reading", FailureKind::Network),
    ("wrong_version_number", FailureKind::Network),
    ("certificate_verify_failed", FailureKind::Network),
    ("sslerror", FailureKind::Network),
    ("[winerror 10051]", FailureKind::Network),
    ("[winerror 10053]", FailureKind::Network),
    ("[winerror 10054]", FailureKind::Network),
    ("[winerror 10060]", FailureKind::Network),
    ("[winerror 10061]", FailureKind::Network),
    ("[winerror 11001]", FailureKind::Network),
    ("http error 408", FailureKind::Network),
    ("http error 500", FailureKind::Network),
    ("http error 502", FailureKind::Network),
    ("http error 503", FailureKind::Network),
    ("http error 504", FailureKind::Network),
    ("http error 520", FailureKind::Network),
    ("http error 521", FailureKind::Network),
    ("http error 522", FailureKind::Network),
    ("http error 523", FailureKind::Network),
    ("http error 524", FailureKind::Network),
    ("pastegrab-bridge-error", FailureKind::Network),
];

pub(crate) fn classify(lines: &[String], code: Option<i32>, step: Step) -> FailureKind {
    if code.is_some_and(|code| DLL_EXIT_CODES.contains(&code.cast_unsigned())) {
        return FailureKind::ToolBroken;
    }
    // The ERROR line (and any continuation lines under it) outranks warnings before it.
    let errors = lines.iter().filter(|line| line.starts_with("ERROR:"));
    let rest = lines.iter().filter(|line| !line.starts_with("ERROR:"));
    errors
        .rev()
        .chain(rest.rev())
        .find_map(|line| kind_of(line, step))
        .unwrap_or(FailureKind::Internal)
}

fn kind_of(line: &str, step: Step) -> Option<FailureKind> {
    let lower = line.to_ascii_lowercase();
    if let Some(&(_, kind)) = PATTERNS.iter().find(|(pattern, _)| lower.contains(pattern)) {
        return Some(kind);
    }
    // Refused while extracting, it's a bot filter; while downloading, the links went stale.
    if lower.contains("http error 403") || (lower.contains("access denied") && step == Step::Probe)
    {
        return Some(match step {
            Step::Probe => FailureKind::BotWall,
            Step::Fetch | Step::Convert => FailureKind::Expired,
        });
    }
    let unavailable_format = lower.contains("requested format is not available");
    (unavailable_format && step == Step::Probe).then_some(FailureKind::EngineOutdated)
}

#[cfg(test)]
mod tests {
    use pastegrab_domain::job::{FailureKind, Step};

    use super::classify;

    fn kind(lines: &[&str], step: Step) -> FailureKind {
        let lines: Vec<String> = lines.iter().map(|&line| line.to_owned()).collect();
        classify(&lines, Some(1), step)
    }

    #[test]
    fn recorded_messages() {
        let cases = [
            (
                "ERROR: [youtube] BaW_jenozKc: This video is unavailable",
                FailureKind::Unavailable,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Sign in to confirm you\u{2019}re not a bot. \
                 Use --cookies-from-browser or --cookies for the authentication.",
                FailureKind::BotCheck,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Private video. Sign in if you've been granted \
                 access to this video",
                FailureKind::NeedsLogin,
            ),
            (
                "ERROR: [generic] Unable to download webpage: HTTP Error 403: Forbidden \
                 (caused by <HTTPError 403: Forbidden>)",
                FailureKind::BotWall,
            ),
            (
                "ERROR: [generic] Got HTTP Error 403 caused by Cloudflare anti-bot challenge; \
                 try again with --extractor-args \"generic:impersonate\"",
                FailureKind::BotWall,
            ),
            (
                "ERROR: Unsupported URL: https://example.org/news/some-article",
                FailureKind::Unsupported,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Requested format is not available. Use \
                 --list-formats for a list of available formats",
                FailureKind::EngineOutdated,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Unable to download API page: <urlopen error \
                 [Errno -3] Temporary failure in name resolution> (caused by \
                 TransportError('<urlopen error [Errno -3] Temporary failure in name \
                 resolution>'))",
                FailureKind::Network,
            ),
            (
                "ERROR: [dailymotion] x2iuewm: Not found.",
                FailureKind::Unavailable,
            ),
            (
                "ERROR: [vimeo] 56015672: The web client only works when logged-in. Use \
                 --cookies, --cookies-from-browser, --username and --password, --netrc-cmd, or \
                 --netrc (vimeo) to provide account credentials.",
                FailureKind::NeedsLogin,
            ),
            (
                "ERROR: [smotrim] 1539617: Failed to parse JSON (caused by \
                 JSONDecodeError(\"Expecting value in '': line 1 column 1 (char 0)\")); please \
                 report this issue on  https://github.com/yt-dlp/yt-dlp/issues?q= , filling out \
                 the appropriate issue template.",
                FailureKind::EngineOutdated,
            ),
            (
                "ERROR: ffmpeg not found. Please install or provide the path using \
                 --ffmpeg-location",
                FailureKind::ToolBroken,
            ),
            ("ERROR: something new", FailureKind::Internal),
        ];
        for (line, expected) in cases {
            assert_eq!(kind(&[line], Step::Probe), expected, "{line}");
        }
    }

    #[test]
    fn geo_drm_proxy_cookie_and_dpi_messages() {
        let cases = [
            (
                "ERROR: [youtube] AAAAAAAAAAA: Video unavailable. The uploader has not made this \
                 video available in your country",
                FailureKind::GeoBlocked,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: This video contains content from IOC, who has \
                 blocked it in your country on copyright grounds",
                FailureKind::GeoBlocked,
            ),
            (
                "ERROR: [OlympicsReplay] best-of-slavomir-knazovicky: This video is not available \
                 from your location due to geo restriction",
                FailureKind::GeoBlocked,
            ),
            (
                "ERROR: [generic] Unable to download webpage: HTTP Error 451: Unavailable For \
                 Legal Reasons",
                FailureKind::GeoBlocked,
            ),
            (
                "ERROR: [netflix] 12345: This video is DRM protected",
                FailureKind::DrmProtected,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Unable to download API page: Tunnel connection \
                 failed: 407 Proxy Authentication Required",
                FailureKind::ProxyError,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: Unable to download webpage: Unable to connect to \
                 proxy: [WinError 10061]",
                FailureKind::ProxyError,
            ),
            (
                "ERROR: Could not copy Chrome cookie database. See https://github.com/yt-dlp/yt-dlp/issues/7271",
                FailureKind::NeedsLogin,
            ),
            (
                "ERROR: [OlympicsReplay] clip: CurlError: Failed to perform, curl: (35) Recv \
                 failure: Connection was reset",
                FailureKind::Network,
            ),
            (
                "ERROR: [youtube] AAAAAAAAAAA: SSLError(SSLEOFError(8, 'EOF: UNEXPECTED_EOF_WHILE_READING'))",
                FailureKind::Network,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(kind(&[line], Step::Probe), expected, "{line}");
        }
    }

    #[test]
    fn multiline_geo_error_matches_even_with_custom_first_line() {
        let lines = [
            "ERROR: [OlympicsReplay] clip: Custom region message",
            "This video is available in Germany, France.",
            "You might want to use a VPN or a proxy server (with --proxy) to workaround.",
        ];
        assert_eq!(kind(&lines, Step::Probe), FailureKind::GeoBlocked);
    }

    #[test]
    fn the_bridge_says_when_no_browser_takes_the_request() {
        let cases = [
            (
                "ERROR: [generic] clip: Unable to download webpage: pastegrab-bridge-unavailable: \
                 no browser extension connected (caused by TransportError('pastegrab-bridge-\
                 unavailable: no browser extension connected'))",
                FailureKind::BridgeUnavailable,
            ),
            (
                "ERROR: unable to download video data: pastegrab-bridge-error: Failed to fetch",
                FailureKind::Network,
            ),
            (
                "ERROR: [generic] clip: Unable to download webpage: pastegrab-bridge-error: \
                 browser extension timed out",
                FailureKind::Network,
            ),
        ];
        for (line, expected) in cases {
            assert_eq!(kind(&[line], Step::Fetch), expected, "{line}");
        }
    }

    #[test]
    fn a_403_while_downloading_means_stale_links() {
        let line = "ERROR: unable to download video data: HTTP Error 403: Forbidden";
        assert_eq!(kind(&[line], Step::Fetch), FailureKind::Expired);
    }

    #[test]
    fn the_error_line_outranks_the_warnings_before_it() {
        let lines = [
            "WARNING: [youtube] AAAAAAAAAAA: n challenge solving failed: Some formats may be \
             missing.",
            "ERROR: [youtube] AAAAAAAAAAA: Private video. Sign in if you've been granted access",
        ];
        assert_eq!(kind(&lines, Step::Probe), FailureKind::NeedsLogin);
        assert_eq!(kind(&lines[..1], Step::Probe), FailureKind::EngineOutdated);
    }

    #[test]
    fn a_missing_dll_breaks_the_tool_whatever_it_printed() {
        let lines = vec!["ERROR: Video unavailable".to_owned()];
        let code = Some(0xC000_0135_u32.cast_signed());
        assert_eq!(classify(&lines, code, Step::Probe), FailureKind::ToolBroken);
    }
}
