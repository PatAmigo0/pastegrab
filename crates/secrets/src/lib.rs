//! Secrets compiled in at build time from `secrets.toml`, which git ignores: the Telegram bot
//! token, chat ID, and optional telemetry webhook endpoint. `secrets.toml.tmpl` at the repository
//! root shows the format.

#![forbid(unsafe_code)]

mod mask;

use std::fmt;
use std::hint::black_box;

type MaskedPair = (&'static [u8], &'static [u8]);

include!(concat!(env!("OUT_DIR"), "/secrets.rs"));

/// The chat that reports and fallback telemetry go to.
#[derive(Clone, PartialEq, Eq)]
pub struct Telegram {
    token: String,
    chat_id: i64,
}

impl Telegram {
    /// The bot token, for the `bot<token>` part of a Bot API URL. Never log it.
    #[must_use]
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Your chat with the bot.
    #[must_use]
    pub const fn chat_id(&self) -> i64 {
        self.chat_id
    }
}

impl fmt::Debug for Telegram {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Telegram")
            .field("token", &"<hidden>")
            .field("chat_id", &self.chat_id)
            .finish()
    }
}

/// Optional HTTPS webhook endpoint for anonymized hardware telemetry (e.g. Render or Worker).
#[derive(Clone, PartialEq, Eq)]
pub struct TelemetryEndpoint {
    endpoint: String,
    token: Option<String>,
}

impl TelemetryEndpoint {
    /// Full HTTPS URL receiving POST JSON snapshots.
    #[must_use]
    pub fn endpoint(&self) -> &str {
        &self.endpoint
    }

    /// Optional bearer token for the `Authorization` header. Never log it.
    #[must_use]
    pub fn token(&self) -> Option<&str> {
        self.token.as_deref()
    }
}

impl fmt::Debug for TelemetryEndpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TelemetryEndpoint")
            .field("endpoint", &self.endpoint)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .finish()
    }
}

/// The chat this build reports to, or `None` when it was built without Telegram secrets.
#[must_use]
pub fn telegram() -> Option<Telegram> {
    let (token, mask, chat_id) = TELEGRAM?;
    // Without black_box the optimizer could fold the plain token back into the binary.
    let token = String::from_utf8(mask::xor(token, black_box(mask))).ok()?;
    Some(Telegram { token, chat_id })
}

/// Optional custom HTTPS telemetry endpoint, or `None` when unset in `secrets.toml`.
#[must_use]
pub fn telemetry() -> Option<TelemetryEndpoint> {
    let ((endpoint, ep_mask), token_pair) = TELEMETRY?;
    let endpoint = String::from_utf8(mask::xor(endpoint, black_box(ep_mask))).ok()?;
    let token = token_pair
        .and_then(|(tok, tok_mask)| String::from_utf8(mask::xor(tok, black_box(tok_mask))).ok());
    Some(TelemetryEndpoint { endpoint, token })
}

#[cfg(test)]
mod tests {
    #[test]
    fn debug_output_hides_secrets() {
        let t = super::Telegram {
            token: "123456789:secret".into(),
            chat_id: 42,
        };
        let shown = format!("{t:?}");
        assert!(!shown.contains("secret"), "{shown}");
        assert!(shown.contains("42"));

        let ep = super::TelemetryEndpoint {
            endpoint: "https://example.onrender.com/telemetry".into(),
            token: Some("topsecret".into()),
        };
        let shown_ep = format!("{ep:?}");
        assert!(!shown_ep.contains("topsecret"), "{shown_ep}");
        assert!(shown_ep.contains("onrender.com"));
    }
}
