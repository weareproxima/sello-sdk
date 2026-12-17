//! The webhooks' signatures.
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::types::WebhookEvent;
use crate::{Error, Result};

/// `t=<unix>,v1=<hex>`: what [`verify`] checks.
pub const SIGNATURE_HEADER: &str = "Sello-Signature";
/// The event's `metadata.eid`, the same in every retry: deduplicate by it.
pub const EVENT_ID_HEADER: &str = "Sello-Event-Id";
pub const EVENT_TYPE_HEADER: &str = "Sello-Event-Type";
pub const DELIVERY_ID_HEADER: &str = "Sello-Delivery-Id";

/// How [`verify`] checks the time.
#[derive(Debug, Clone, Copy)]
pub struct VerifyOptions {
    /// How far, either way, the signature's time may be from now: 5 minutes by default.
    pub tolerance: Duration,
    /// Now; the system's by default.
    pub now: Option<SystemTime>,
}

impl Default for VerifyOptions {
    fn default() -> Self {
        Self {
            tolerance: Duration::from_secs(300),
            now: None,
        }
    }
}

/// The event of a webhook request, once its `Sello-Signature` verifies with one
/// of `secrets`: the HMAC-SHA256 of `<t>.<raw body>`, keyed by the webhook's
/// secret, with `t` within the tolerance of now. Pass the body as it came, and
/// every secret that may sign it (for 24 hours after a rotation, both).
pub fn verify(
    payload: &[u8],
    signature: &str,
    secrets: &[&str],
    options: VerifyOptions,
) -> Result<WebhookEvent> {
    let malformed = Error::WebhookVerification {
        reason: "malformed",
        message: "the signature isn't t=<unix>,v1=<hex>",
    };
    let mut t: Option<&str> = None;
    let mut sigs = Vec::new();
    for part in signature.split(',') {
        let Some((k, v)) = part.trim().split_once('=') else {
            return Err(malformed);
        };
        match k {
            "t" => t = Some(v),
            "v1" => sigs.push(v),
            _ => {}
        }
    }
    let (Some(t), false) = (t, sigs.is_empty()) else {
        return Err(malformed);
    };
    let Ok(unix) = t.parse::<i64>() else {
        return Err(malformed);
    };
    let now = options
        .now
        .unwrap_or_else(SystemTime::now)
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    if (now - unix).unsigned_abs() > options.tolerance.as_secs() {
        return Err(Error::WebhookVerification {
            reason: "expired",
            message: "the signature's time is outside the tolerance",
        });
    }
    for secret in secrets {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("HMAC takes any key");
        mac.update(t.as_bytes());
        mac.update(b".");
        mac.update(payload);
        let want: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if sigs
            .iter()
            .any(|s| constant_eq(s.as_bytes(), want.as_bytes()))
        {
            return serde_json::from_slice(payload).map_err(Error::Decode);
        }
    }
    Err(Error::WebhookVerification {
        reason: "mismatch",
        message: "no v1 signature matches the secret",
    })
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |d, (x, y)| d | (x ^ y)) == 0
}

impl WebhookEvent {
    /// The event's data as `T`, if its type starts with `prefix` and with none
    /// of `others`.
    pub(crate) fn data_as<T: serde::de::DeserializeOwned>(
        &self,
        prefix: &str,
        others: &[&str],
    ) -> Option<Result<T>> {
        let t = self.metadata.event_type.as_str();
        if !t.starts_with(prefix) || others.iter().any(|o| t.starts_with(o)) {
            return None;
        }
        Some(serde_json::from_value(self.data.clone()).map_err(Error::Decode))
    }
}
