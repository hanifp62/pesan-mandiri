//! Payment gateway abstraction (05 3.10): enum dispatch over the simulator and Midtrans, no
//! trait objects. Gateways never touch the database; services call them outside any write
//! transaction (05 3.5 rule 3, 06 SEC-69).

pub mod midtrans;
pub mod simulator;

pub use midtrans::{
    MIDTRANS_PRODUCTION_BASE, MIDTRANS_SANDBOX_BASE, MidtransGateway, MidtransNotification,
    QR_IMAGE_MAX_BYTES, QR_IMAGE_TIMEOUT, basic_auth_header, midtrans_signature,
    parse_gross_amount, verify_notification,
};
pub use simulator::{SIMULATOR_QR_PREFIX, SimulatorGateway};

use std::collections::HashMap;
use std::sync::Mutex;

use crate::config::{Config, PaymentConfig};
use crate::domain::{PaymentId, Provider};

/// Most QR images the PNG proxy keeps in memory (7.1).
pub const QR_CACHE_MAX: usize = 100;

/// The PNG proxy's per-attempt cache (7.1): at most [`QR_CACHE_MAX`] attempts, each dropped
/// at its `expires_at`; when full, the attempt expiring first is evicted.
#[derive(Debug, Default)]
pub struct QrPngCache {
    entries: Mutex<HashMap<PaymentId, (i64, Vec<u8>)>>,
}

impl QrPngCache {
    /// The cached PNG of an attempt that has not expired at `now_ms`.
    pub fn get(&self, attempt: &PaymentId, now_ms: i64) -> Option<Vec<u8>> {
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        match map.get(attempt) {
            Some((expires_at, png)) if *expires_at > now_ms => Some(png.clone()),
            Some(_) => {
                map.remove(attempt);
                None
            }
            None => None,
        }
    }

    /// Stores the PNG of an attempt until `expires_at` (ignored when already expired).
    pub fn put(&self, attempt: PaymentId, expires_at: i64, png: Vec<u8>, now_ms: i64) {
        if expires_at <= now_ms {
            return;
        }
        let mut map = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.retain(|_, (at, _)| *at > now_ms);
        while map.len() >= QR_CACHE_MAX && !map.contains_key(&attempt) {
            let Some(first) = map
                .iter()
                .min_by_key(|(id, (at, _))| (*at, id.as_str().to_owned()))
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            map.remove(&first);
        }
        map.insert(attempt, (expires_at, png));
    }

    /// Attempts currently cached.
    pub fn len(&self) -> usize {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .len()
    }

    /// `true` when nothing is cached.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The configured gateway.
#[derive(Clone, Debug)]
pub enum PaymentGateway {
    /// Stateless demo gateway (default).
    Simulator(SimulatorGateway),
    /// Midtrans Core API (QRIS).
    Midtrans(MidtransGateway),
}

impl PaymentGateway {
    /// Builds the gateway selected by `POS_PAYMENT_MODE`.
    pub fn from_config(cfg: &Config) -> Result<Self, GatewayError> {
        match &cfg.payment {
            PaymentConfig::Simulator => Ok(Self::Simulator(SimulatorGateway)),
            PaymentConfig::Midtrans {
                server_key,
                is_production,
                acquirer,
                base_url_override,
            } => Ok(Self::Midtrans(MidtransGateway::new(
                server_key.clone(),
                *is_production,
                acquirer.clone(),
                base_url_override.clone(),
            )?)),
        }
    }

    /// `payments.provider` for charges made through this gateway.
    pub fn provider(&self) -> Provider {
        match self {
            Self::Simulator(_) => Provider::Simulator,
            Self::Midtrans(_) => Provider::Midtrans,
        }
    }

    /// Creates a QRIS charge (10 s budget; never inside a write transaction).
    pub async fn create_qris(&self, req: &ChargeRequest) -> Result<ChargeResponse, GatewayError> {
        match self {
            Self::Simulator(g) => Ok(g.create_qris(req)),
            Self::Midtrans(g) => g.create_qris(req).await,
        }
    }

    /// `Ok(None)`: the provider has no record (Midtrans 404) or keeps no state (simulator).
    pub async fn status(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        match self {
            Self::Simulator(_) => Ok(None),
            Self::Midtrans(g) => g.status(provider_ref).await,
        }
    }

    /// Cancels a pending charge (Midtrans 412 means it already settled: re-check the status).
    pub async fn cancel(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        match self {
            Self::Simulator(_) => Ok(None),
            Self::Midtrans(g) => g.cancel(provider_ref).await,
        }
    }

    /// Expires a pending charge (used by the sweeper at our deadline, 06 SEC-22).
    pub async fn expire(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        match self {
            Self::Simulator(_) => Ok(None),
            Self::Midtrans(g) => g.expire(provider_ref).await,
        }
    }

    /// Downloads a charge's QR image (Midtrans only, 7.1). The simulator always has a
    /// `qr_string` and answers `NotConfigured`.
    pub async fn fetch_qr_image(&self, url: &str) -> Result<(String, Vec<u8>), GatewayError> {
        match self {
            Self::Simulator(_) => Err(GatewayError::NotConfigured),
            Self::Midtrans(g) => g.fetch_qr_image(url).await,
        }
    }

    /// Parses and verifies a raw notification body (Midtrans only; the simulator answers
    /// `NotConfigured`).
    pub fn verify_notification(&self, body: &[u8]) -> Result<VerifiedNotification, GatewayError> {
        match self {
            Self::Simulator(_) => Err(GatewayError::NotConfigured),
            Self::Midtrans(g) => g.verify_notification(body),
        }
    }
}

/// One QRIS charge attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeRequest {
    /// `payments.provider_ref`, sent as the Midtrans `order_id` (`codes::gateway_ref`).
    pub provider_ref: String,
    /// Whole rupiah; always the order total (the buyer surcharge is Rp0, 06 SEC-28).
    pub amount: i64,
    /// The outlet setting (06 SEC-22); the sweeper enforces it with `/expire`.
    pub expiry_minutes: i64,
    /// `"2026-11-27 11:54:12 +0700"` (`time::midtrans_order_time`).
    pub order_time: String,
}

/// A created charge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeResponse {
    /// Gateway transaction id (`SIM-...` for the simulator).
    pub transaction_id: String,
    /// Rendered by us (preferred).
    pub qr_string: Option<String>,
    /// `actions[generate-qr-code].url`, fallback only (05 Q2).
    pub qr_image_url: Option<String>,
    /// `"pending"`.
    pub gateway_status: String,
}

/// A status fetched from the gateway (never taken from a notification body, 05 5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatewayStatus {
    /// Our `provider_ref` (Midtrans `order_id`).
    pub provider_ref: String,
    /// Gateway transaction id.
    pub transaction_id: Option<String>,
    /// `transaction_status`.
    pub status: TxStatus,
    /// Parsed from `"275000.00"`; a non-zero fraction gives `None`.
    pub gross_amount: Option<i64>,
    /// `fraud_status`, when present.
    pub fraud_status: Option<String>,
}

impl GatewayStatus {
    /// Settlement or capture with `fraud_status` accept or absent (05 1.3, 06 SEC-17).
    pub fn is_success(&self) -> bool {
        matches!(self.status, TxStatus::Settlement | TxStatus::Capture)
            && self.fraud_status.as_deref().is_none_or(|f| f == "accept")
    }
}

/// Midtrans `transaction_status` values.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TxStatus {
    /// Waiting for the customer.
    Pending,
    /// Paid.
    Settlement,
    /// Paid (card flows; treated like settlement).
    Capture,
    /// Denied.
    Deny,
    /// Cancelled.
    Cancel,
    /// Expired.
    Expire,
    /// Failed.
    Failure,
    /// Refunded.
    Refund,
    /// Partially refunded.
    PartialRefund,
    /// Authorized only.
    Authorize,
    /// Anything else, kept verbatim.
    Other(String),
}

impl TxStatus {
    /// Parses a `transaction_status` string.
    pub fn parse(raw: &str) -> Self {
        match raw {
            "pending" => Self::Pending,
            "settlement" => Self::Settlement,
            "capture" => Self::Capture,
            "deny" => Self::Deny,
            "cancel" => Self::Cancel,
            "expire" => Self::Expire,
            "failure" => Self::Failure,
            "refund" => Self::Refund,
            "partial_refund" => Self::PartialRefund,
            "authorize" => Self::Authorize,
            other => Self::Other(other.to_owned()),
        }
    }

    /// The wire value.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Pending => "pending",
            Self::Settlement => "settlement",
            Self::Capture => "capture",
            Self::Deny => "deny",
            Self::Cancel => "cancel",
            Self::Expire => "expire",
            Self::Failure => "failure",
            Self::Refund => "refund",
            Self::PartialRefund => "partial_refund",
            Self::Authorize => "authorize",
            Self::Other(s) => s,
        }
    }
}

/// A notification whose signature was verified; stored in `payment_events` before the
/// webhook answers 200 (05 5.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedNotification {
    /// `order_id` (our `provider_ref`).
    pub provider_ref: String,
    /// `transaction_id`.
    pub transaction_id: String,
    /// `transaction_status`.
    pub transaction_status: String,
    /// `status_code`.
    pub status_code: String,
    /// `gross_amount` exactly as received (`"275000.00"`).
    pub gross_amount: String,
    /// `fraud_status`, when present.
    pub fraud_status: Option<String>,
    /// `currency`, when present (06 SEC-17 requires `IDR`).
    pub currency: Option<String>,
    /// The raw body (stored as evidence, never logged).
    pub raw_body: String,
}

/// Gateway failures; none of them carries the server key.
#[derive(Debug, thiserror::Error)]
pub enum GatewayError {
    /// No answer within the budget.
    #[error("gateway timed out")]
    Timeout,
    /// Connect error or 5xx.
    #[error("gateway unavailable: {0}")]
    Unavailable(String),
    /// The gateway answered with an error `status_code` in the body. The text (what every log
    /// line prints) carries the status class and the Midtrans `status_code` only, never the
    /// gateway's own `status_message` (2.12, 06 SEC-77).
    #[error("gateway rejected: {}", loggable_status(.status_code))]
    Rejected {
        /// Body `status_code`, for example `"412"`.
        status_code: String,
        /// Body `status_message` (kept for callers; never part of the text above).
        message: String,
    },
    /// HTTP 401 or body `status_code` 401.
    #[error("unauthorized: check MIDTRANS_SERVER_KEY")]
    Unauthorized,
    /// Notification signature mismatch.
    #[error("invalid signature")]
    InvalidSignature,
    /// Unparseable or incomplete body.
    #[error("invalid response: {0}")]
    InvalidResponse(String),
    /// Operation not available for the configured gateway.
    #[error("not configured")]
    NotConfigured,
}

/// A body `status_code` as the logs show it (2.12): the class and the code when the gateway sent
/// three digits (`"4xx 412"`), otherwise `"invalid status_code"`, so no gateway text reaches a
/// log line through [`GatewayError::Rejected`].
fn loggable_status(status_code: &str) -> String {
    match status_code.as_bytes() {
        [class @ b'1'..=b'5', b'0'..=b'9', b'0'..=b'9'] => {
            format!("{}xx {status_code}", char::from(*class))
        }
        _ => "invalid status_code".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// F-CR-06 (2.12, 06 SEC-77): a rejection prints the status class and `status_code` only.
    #[test]
    fn a_rejection_never_prints_the_gateway_message() {
        let rejected = |code: &str| GatewayError::Rejected {
            status_code: code.to_owned(),
            message: "Transaksi PM-1 ditolak untuk Budi".to_owned(),
        };
        assert_eq!(rejected("412").to_string(), "gateway rejected: 4xx 412");
        assert_eq!(rejected("500").to_string(), "gateway rejected: 5xx 500");
        for odd in ["", "4120", "41a", "Budi", " 412", "612"] {
            let text = rejected(odd).to_string();
            assert_eq!(text, "gateway rejected: invalid status_code", "{odd:?}");
        }
        let wrapped = crate::error::AppError::Gateway(rejected("406")).to_string();
        assert!(
            !wrapped.contains("Budi") && wrapped.ends_with("406"),
            "{wrapped}"
        );
    }

    #[test]
    fn tx_status_roundtrip_and_success_rule() {
        for raw in [
            "pending",
            "settlement",
            "capture",
            "deny",
            "cancel",
            "expire",
            "failure",
            "refund",
            "partial_refund",
            "authorize",
            "weird",
        ] {
            assert_eq!(TxStatus::parse(raw).as_str(), raw);
        }
        let mut s = GatewayStatus {
            provider_ref: "PM-X".into(),
            transaction_id: None,
            status: TxStatus::Settlement,
            gross_amount: Some(19_000),
            fraud_status: None,
        };
        assert!(s.is_success());
        s.fraud_status = Some("challenge".into());
        assert!(!s.is_success());
        s.fraud_status = Some("accept".into());
        s.status = TxStatus::Pending;
        assert!(!s.is_success());
    }
}
