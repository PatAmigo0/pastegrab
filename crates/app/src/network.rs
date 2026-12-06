//! Shared runtime network configuration read by resolvers, fetchers and update downloads.

use std::fmt;
use std::io;
use std::path::PathBuf;
use std::sync::{Arc, PoisonError, RwLock};

use pastegrab_domain::network::{
    BrowserChoice, ConnectedBrowser, DetectedBrowser, NetworkConfig, ProxyMode, ProxyUrl,
};

/// Resolved proxy routing for a single network operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EffectiveProxy {
    /// Follow system defaults, carrying a detected OS proxy when one is enabled.
    System(Option<ProxyUrl>),
    /// Ignore system proxy settings and connect directly.
    Direct,
    /// Use the user's explicit proxy.
    Manual(ProxyUrl),
}

impl EffectiveProxy {
    /// Active proxy URL when one should be passed explicitly.
    #[must_use]
    pub const fn url(&self) -> Option<&ProxyUrl> {
        match self {
            Self::System(url) => url.as_ref(),
            Self::Direct => None,
            Self::Manual(url) => Some(url),
        }
    }

    /// Whether the user forced direct connections, bypassing any OS proxy.
    #[must_use]
    pub const fn is_direct(&self) -> bool {
        matches!(self, Self::Direct)
    }

    /// Whether the active proxy uses SOCKS.
    #[must_use]
    pub fn is_socks(&self) -> bool {
        self.url().is_some_and(ProxyUrl::is_socks)
    }

    /// Whether the active proxy uses HTTP or HTTPS CONNECT.
    #[must_use]
    pub fn is_http(&self) -> bool {
        self.url().is_some_and(ProxyUrl::is_http)
    }
}

/// Snapshot of resolved network settings for one step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveNetwork {
    /// Resolved proxy routing.
    pub proxy: EffectiveProxy,
    /// Resolved `--cookies-from-browser` argument, when enabled and available.
    pub cookies_from_browser: Option<String>,
}

/// Where yt-dlp reaches the running browser bridge.
#[derive(Clone, PartialEq, Eq)]
pub struct BridgeEndpoint {
    /// `http://127.0.0.1:<port>`.
    pub url: String,
    /// The session token the bridge checks.
    pub token: String,
    /// The folder yt-dlp's `--plugin-dirs` searches for the bridge plugin.
    pub plugin_dir: PathBuf,
}

impl fmt::Debug for BridgeEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BridgeEndpoint")
            .field("url", &self.url)
            .field("token", &"<redacted>")
            .field("plugin_dir", &self.plugin_dir)
            .finish()
    }
}

type SystemProxyProbe = Arc<dyn Fn() -> Option<ProxyUrl> + Send + Sync>;
type BrowserProbe = Arc<dyn Fn() -> Vec<DetectedBrowser> + Send + Sync>;
type ConnectedProbe = Arc<dyn Fn() -> Vec<ConnectedBrowser> + Send + Sync>;
/// Writes the browser extension where the person can load it from and returns that folder.
pub type ExtensionExport = Arc<dyn Fn() -> io::Result<PathBuf> + Send + Sync>;

struct BridgeLink {
    endpoint: BridgeEndpoint,
    connected: ConnectedProbe,
    export: ExtensionExport,
}

/// Thread-safe handle to live network preferences plus OS proxy and browser probes.
#[derive(Clone)]
pub struct SharedNetwork {
    config: Arc<RwLock<NetworkConfig>>,
    system_proxy: SystemProxyProbe,
    browsers: BrowserProbe,
    bridge: Option<Arc<BridgeLink>>,
}

impl Default for SharedNetwork {
    fn default() -> Self {
        Self::fixed(NetworkConfig::default())
    }
}

impl SharedNetwork {
    /// Live network config using OS probes for system proxy and installed browsers.
    #[must_use]
    pub fn new(
        initial: NetworkConfig,
        system_proxy: SystemProxyProbe,
        browsers: BrowserProbe,
    ) -> Self {
        Self {
            config: Arc::new(RwLock::new(initial)),
            system_proxy,
            browsers,
            bridge: None,
        }
    }

    /// Network config with no OS lookups, for tests.
    #[must_use]
    pub fn fixed(initial: NetworkConfig) -> Self {
        Self::new(initial, Arc::new(|| None), Arc::new(Vec::new))
    }

    /// Adds the running browser bridge: where yt-dlp reaches it, which browsers are connected
    /// right now, and how to save the extension for a browser to load.
    #[must_use]
    pub fn with_bridge(
        mut self,
        endpoint: BridgeEndpoint,
        connected: ConnectedProbe,
        export: ExtensionExport,
    ) -> Self {
        self.bridge = Some(Arc::new(BridgeLink {
            endpoint,
            connected,
            export,
        }));
        self
    }

    /// Replaces the active preferences for subsequent steps.
    pub fn set(&self, next: NetworkConfig) {
        *self.config.write().unwrap_or_else(PoisonError::into_inner) = next;
    }

    /// Current user preferences without resolving OS probes.
    #[must_use]
    pub fn config(&self) -> NetworkConfig {
        self.config
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Currently active OS proxy, regardless of user override.
    #[must_use]
    pub fn system_proxy(&self) -> Option<ProxyUrl> {
        (self.system_proxy)()
    }

    /// Browsers currently installed on this machine, default browser first.
    #[must_use]
    pub fn detected_browsers(&self) -> Vec<DetectedBrowser> {
        (self.browsers)()
    }

    /// Effective proxy and browser cookies for a network operation starting now.
    #[must_use]
    pub fn effective(&self) -> EffectiveNetwork {
        let cfg = self.config();
        let proxy = match cfg.proxy {
            ProxyMode::System => EffectiveProxy::System((self.system_proxy)()),
            ProxyMode::Direct => EffectiveProxy::Direct,
            ProxyMode::Manual(url) => EffectiveProxy::Manual(url),
        };
        let detected = (self.browsers)();
        let cookies_from_browser = cfg.browser.resolve(&detected).map(str::to_owned);
        EffectiveNetwork {
            proxy,
            cookies_from_browser,
        }
    }

    /// The running browser bridge, when this run has one.
    #[must_use]
    pub fn bridge(&self) -> Option<&BridgeEndpoint> {
        self.bridge.as_deref().map(|link| &link.endpoint)
    }

    /// Browsers whose extension is connected to the bridge now, most recently active first.
    #[must_use]
    pub fn connected_browsers(&self) -> Vec<ConnectedBrowser> {
        self.bridge
            .as_deref()
            .map_or_else(Vec::new, |link| (link.connected)())
    }

    /// Whether any browser's extension is connected to the bridge now.
    #[must_use]
    pub fn has_connected_browser(&self) -> bool {
        !self.connected_browsers().is_empty()
    }

    /// Saves the browser extension for a browser to load and returns its folder, when this run
    /// has a bridge.
    #[must_use]
    pub fn export_extension(&self) -> Option<io::Result<PathBuf>> {
        self.bridge.as_deref().map(|link| (link.export)())
    }

    /// The browser that bridge fetches prefer: the one chosen for login, else none.
    #[must_use]
    pub fn preferred_browser_id(&self) -> Option<String> {
        match self.config().browser {
            BrowserChoice::None => None,
            BrowserChoice::Id(id) => Some(id),
            BrowserChoice::Auto => self
                .detected_browsers()
                .into_iter()
                .find(|b| b.is_default)
                .map(|b| b.id),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use pastegrab_domain::network::{
        BridgeMode, BrowserChoice, ConnectedBrowser, DetectedBrowser, NetworkConfig, ProxyMode,
        ProxyUrl,
    };

    use super::{BridgeEndpoint, EffectiveProxy, SharedNetwork};

    #[test]
    fn resolves_system_direct_manual_and_detected_browsers() {
        let sys = ProxyUrl::parse("http://127.0.0.1:10809").expect("proxy");
        let manual = ProxyUrl::parse("socks5://127.0.0.1:10808").expect("socks");
        let browsers = vec![DetectedBrowser {
            id: "yandex".into(),
            label: "Яндекс Браузер".into(),
            ytdlp_arg: "chromium:C:\\Yandex\\Default".into(),
            is_default: true,
        }];
        let net = SharedNetwork::new(
            NetworkConfig::default(),
            Arc::new({
                let sys = sys.clone();
                move || Some(sys.clone())
            }),
            Arc::new(move || browsers.clone()),
        );
        assert_eq!(net.effective().proxy, EffectiveProxy::System(Some(sys)));
        assert_eq!(net.effective().cookies_from_browser, None);

        net.set(NetworkConfig {
            proxy: ProxyMode::Direct,
            browser: BrowserChoice::Auto,
            bridge: BridgeMode::Auto,
        });
        let eff = net.effective();
        assert!(eff.proxy.is_direct());
        assert_eq!(
            eff.cookies_from_browser.as_deref(),
            Some("chromium:C:\\Yandex\\Default")
        );
        assert_eq!(net.preferred_browser_id().as_deref(), Some("yandex"));

        net.set(NetworkConfig {
            proxy: ProxyMode::Manual(manual.clone()),
            browser: BrowserChoice::None,
            bridge: BridgeMode::Off,
        });
        let eff = net.effective();
        assert!(eff.proxy.is_socks());
        assert_eq!(eff.proxy.url(), Some(&manual));
        assert_eq!(net.preferred_browser_id(), None);
    }

    #[test]
    fn the_bridge_reports_its_browsers_and_keeps_its_token_out_of_debug_output() {
        let plain = SharedNetwork::default();
        assert_eq!(plain.bridge(), None);
        assert!(!plain.has_connected_browser());
        assert!(plain.export_extension().is_none());

        let edge = ConnectedBrowser {
            peer_id: "p1".into(),
            browser_id: "edge".into(),
            browser_name: "Microsoft Edge".into(),
            version: "0.5.0".into(),
        };
        let endpoint = BridgeEndpoint {
            url: "http://127.0.0.1:50123".into(),
            token: "0123456789abcdef".into(),
            plugin_dir: PathBuf::from("C:\\data\\bridge\\plugins"),
        };
        let saved = PathBuf::from("C:\\Users\\me\\Downloads\\Расширение pastegrab");
        let net = SharedNetwork::default().with_bridge(
            endpoint.clone(),
            Arc::new(move || vec![edge.clone()]),
            Arc::new({
                let saved = saved.clone();
                move || Ok(saved.clone())
            }),
        );
        assert_eq!(net.bridge(), Some(&endpoint));
        assert!(net.has_connected_browser());
        assert_eq!(net.connected_browsers()[0].browser_id, "edge");
        assert_eq!(net.export_extension().and_then(Result::ok), Some(saved));
        let shown = format!("{endpoint:?}");
        assert!(!shown.contains("0123456789abcdef"), "{shown}");
    }
}
