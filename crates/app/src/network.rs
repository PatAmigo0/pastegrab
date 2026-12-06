//! Shared runtime network configuration read by resolvers, fetchers and update downloads.

use std::sync::{Arc, PoisonError, RwLock};

use pastegrab_domain::network::{DetectedBrowser, NetworkConfig, ProxyMode, ProxyUrl};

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

type SystemProxyProbe = Arc<dyn Fn() -> Option<ProxyUrl> + Send + Sync>;
type BrowserProbe = Arc<dyn Fn() -> Vec<DetectedBrowser> + Send + Sync>;

/// Thread-safe handle to live network preferences plus OS proxy and browser probes.
#[derive(Clone)]
pub struct SharedNetwork {
    config: Arc<RwLock<NetworkConfig>>,
    system_proxy: SystemProxyProbe,
    browsers: BrowserProbe,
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
        }
    }

    /// Network config with no OS lookups, for tests.
    #[must_use]
    pub fn fixed(initial: NetworkConfig) -> Self {
        Self::new(initial, Arc::new(|| None), Arc::new(Vec::new))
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
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pastegrab_domain::network::{
        BrowserChoice, DetectedBrowser, NetworkConfig, ProxyMode, ProxyUrl,
    };

    use super::{EffectiveProxy, SharedNetwork};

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
        });
        let eff = net.effective();
        assert!(eff.proxy.is_direct());
        assert_eq!(
            eff.cookies_from_browser.as_deref(),
            Some("chromium:C:\\Yandex\\Default")
        );

        net.set(NetworkConfig {
            proxy: ProxyMode::Manual(manual.clone()),
            browser: BrowserChoice::None,
        });
        let eff = net.effective();
        assert!(eff.proxy.is_socks());
        assert_eq!(eff.proxy.url(), Some(&manual));
    }
}
