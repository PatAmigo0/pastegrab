//! Reads `secrets.toml` from the repository root, or the file `PASTEGRAB_SECRETS` names, and
//! writes its values into `secrets.rs` in `OUT_DIR` with tokens XOR-masked.

#![allow(
    clippy::print_stdout,
    reason = "Cargo reads build script directives from stdout"
)]

#[path = "src/mask.rs"]
mod mask;

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};
use std::{env, fs};

use serde::Deserialize;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Secrets {
    telegram: Option<Telegram>,
    telemetry: Option<Telemetry>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Telegram {
    token: String,
    chat_id: i64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Telemetry {
    endpoint: String,
    #[serde(default)]
    token: String,
}

const NONE_TELEGRAM: &str = "const TELEGRAM: Option<(&[u8], &[u8], i64)> = None;\n";
const NONE_TELEMETRY: &str = "const TELEMETRY: Option<(MaskedPair, Option<MaskedPair>)> = None;\n";

fn main() {
    println!("cargo::rerun-if-env-changed=PASTEGRAB_SECRETS");
    let Some(out) = env::var_os("OUT_DIR").map(PathBuf::from) else {
        println!("cargo::error=OUT_DIR is not set");
        return;
    };
    let path = env::var_os("PASTEGRAB_SECRETS").map_or_else(default_path, PathBuf::from);
    println!("cargo::rerun-if-changed={}", path.display());
    let code = match read(&path) {
        Ok((telegram, telemetry)) => {
            if telegram.is_none() && telemetry.is_none() {
                println!(
                    "cargo::warning=no secrets in {}; reports and telemetry stay local",
                    path.display()
                );
            }
            let tg = telegram.map_or_else(|| NONE_TELEGRAM.to_owned(), |t| masked_telegram(&t));
            let tm = telemetry.map_or_else(|| NONE_TELEMETRY.to_owned(), |t| masked_telemetry(&t));
            format!("{tg}{tm}")
        }
        Err(e) => {
            println!("cargo::error={e}");
            format!("{NONE_TELEGRAM}{NONE_TELEMETRY}")
        }
    };
    if let Err(e) = fs::write(out.join("secrets.rs"), code) {
        println!("cargo::error=writing secrets.rs: {e}");
    }
}

fn default_path() -> PathBuf {
    let crate_dir = env::var_os("CARGO_MANIFEST_DIR").map_or_else(PathBuf::new, PathBuf::from);
    let root = crate_dir
        .parent()
        .and_then(Path::parent)
        .unwrap_or(&crate_dir);
    root.join("secrets.toml")
}

/// Reads optional Telegram and telemetry settings. Errors never quote secret tokens.
fn read(path: &Path) -> Result<(Option<Telegram>, Option<Telemetry>), String> {
    if !path.exists() {
        return Ok((None, None));
    }
    let text = fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let secrets: Secrets = toml::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let telegram = match secrets.telegram.filter(|t| !t.token.is_empty()) {
        Some(t) => {
            if !looks_like_a_token(&t.token) {
                return Err(
                    "telegram.token is not a BotFather token: digits, a colon, then the secret"
                        .into(),
                );
            }
            if t.chat_id == 0 {
                return Err("telegram.chat_id is 0; take it from getUpdates".into());
            }
            Some(t)
        }
        None => None,
    };
    let telemetry = match secrets.telemetry.filter(|t| !t.endpoint.trim().is_empty()) {
        Some(t) => {
            let trimmed = t.endpoint.trim();
            if !trimmed.starts_with("https://") {
                return Err("telemetry.endpoint must start with https://".into());
            }
            Some(Telemetry {
                endpoint: trimmed.to_owned(),
                token: t.token.trim().to_owned(),
            })
        }
        None => None,
    };
    Ok((telegram, telemetry))
}

fn looks_like_a_token(token: &str) -> bool {
    let Some((bot, secret)) = token.split_once(':') else {
        return false;
    };
    (5..=12).contains(&bot.len())
        && bot.bytes().all(|b| b.is_ascii_digit())
        && (30..=64).contains(&secret.len())
        && secret
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn xor_pair(plain: &str) -> (Vec<u8>, Vec<u8>) {
    let state = RandomState::new();
    let mask: Vec<u8> = (0..plain.len())
        .map(|i| {
            let mut hasher = state.build_hasher();
            hasher.write_usize(i);
            hasher.finish().to_le_bytes()[0] | 0x80
        })
        .collect();
    let masked = mask::xor(plain.as_bytes(), &mask);
    (masked, mask)
}

fn masked_telegram(telegram: &Telegram) -> String {
    let (token, mask) = xor_pair(&telegram.token);
    format!(
        "#[allow(clippy::unreadable_literal, reason = \"a chat id is read whole\")]\n\
         const TELEGRAM: Option<(&[u8], &[u8], i64)> = Some((&{token:?}, &{mask:?}, {}));\n",
        telegram.chat_id
    )
}

fn masked_telemetry(telemetry: &Telemetry) -> String {
    let (ep, ep_mask) = xor_pair(&telemetry.endpoint);
    let token_code = if telemetry.token.is_empty() {
        "None".to_owned()
    } else {
        let (tok, tok_mask) = xor_pair(&telemetry.token);
        format!("Some((&{tok:?}, &{tok_mask:?}))")
    };
    format!(
        "const TELEMETRY: Option<(MaskedPair, Option<MaskedPair>)> = Some(((&{ep:?}, &{ep_mask:?}), {token_code}));\n"
    )
}
