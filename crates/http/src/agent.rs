//! Cached `ureq::Agent` keyed by effective HTTP proxy URL so connections and TLS config are reused.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use pastegrab_app::network::EffectiveProxy;
use pastegrab_domain::network::ProxyUrl;
use ureq::{Agent, Proxy};

/// Reuses one `ureq::Agent` until the effective HTTP proxy URL changes.
#[derive(Clone)]
pub(crate) struct AgentCache {
    inner: Arc<Mutex<(Option<ProxyUrl>, Agent)>>,
    max_idle_per_host: Option<usize>,
}

impl AgentCache {
    pub(crate) fn new(max_idle_per_host: Option<usize>) -> Self {
        Self {
            inner: Arc::new(Mutex::new((None, build_agent(None, max_idle_per_host)))),
            max_idle_per_host,
        }
    }

    pub(crate) fn get(&self, proxy: &EffectiveProxy) -> Result<Agent, ureq::Error> {
        let wanted = proxy.url().filter(|u| u.is_http()).cloned();
        {
            let guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.0 == wanted {
                return Ok(guard.1.clone());
            }
        }
        let parsed = match &wanted {
            Some(url) => Some(Proxy::new(url.as_str())?),
            None => None,
        };
        let agent = build_agent(parsed, self.max_idle_per_host);
        let mut guard = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        guard.0 = wanted;
        guard.1 = agent.clone();
        Ok(agent)
    }
}

fn build_agent(proxy: Option<Proxy>, max_idle_per_host: Option<usize>) -> Agent {
    let mut builder = Agent::config_builder()
        .proxy(proxy)
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .user_agent(concat!("pastegrab/", env!("CARGO_PKG_VERSION")));
    if let Some(n) = max_idle_per_host {
        builder = builder.max_idle_connections_per_host(n);
    }
    builder.build().into()
}

#[cfg(test)]
mod tests {
    use pastegrab_app::network::EffectiveProxy;
    use pastegrab_domain::network::ProxyUrl;

    use super::AgentCache;

    #[test]
    fn reuses_agent_for_direct_and_same_proxy_and_rebuilds_on_change() {
        let cache = AgentCache::new(Some(4));
        let _direct1 = cache.get(&EffectiveProxy::Direct).expect("direct");
        assert_eq!(cache.inner.lock().expect("lock").0, None);

        let _sys_none = cache.get(&EffectiveProxy::System(None)).expect("sys none");
        assert_eq!(cache.inner.lock().expect("lock").0, None);

        let p1 = ProxyUrl::parse("http://127.0.0.1:8080").expect("p1");
        let _a1 = cache.get(&EffectiveProxy::Manual(p1.clone())).expect("p1");
        assert_eq!(cache.inner.lock().expect("lock").0.as_ref(), Some(&p1));

        let p2 = ProxyUrl::parse("http://127.0.0.1:9090").expect("p2");
        let _a2 = cache.get(&EffectiveProxy::Manual(p2.clone())).expect("p2");
        assert_eq!(cache.inner.lock().expect("lock").0.as_ref(), Some(&p2));

        let _direct2 = cache.get(&EffectiveProxy::Direct).expect("direct again");
        assert_eq!(cache.inner.lock().expect("lock").0, None);
    }
}
