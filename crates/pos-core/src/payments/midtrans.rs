//! Midtrans Core API adapter for QRIS (05 1.3, 3.10): charge, status, cancel, expire and
//! notification verification, plus the proven signature and auth helpers.
//!
//! Fixed base URLs, TLS verification on, redirects not followed, connect timeout 3 s, total
//! 10 s (06 SEC-27). The charge body carries only `payment_type`, `transaction_details`,
//! `qris.acquirer` and `custom_expiry` (06 SEC-20).

use std::fmt;
use std::time::Duration;

use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE};
use serde::Deserialize;
use sha2::{Digest, Sha512};
use subtle::ConstantTimeEq;

use super::{
    ChargeRequest, ChargeResponse, GatewayError, GatewayStatus, TxStatus, VerifiedNotification,
};
use crate::config::SecretString;

/// Sandbox Core API base URL.
pub const MIDTRANS_SANDBOX_BASE: &str = "https://api.sandbox.midtrans.com";
/// Production Core API base URL.
pub const MIDTRANS_PRODUCTION_BASE: &str = "https://api.midtrans.com";

/// Largest QR image the PNG proxy accepts (7.1).
pub const QR_IMAGE_MAX_BYTES: usize = 512 * 1024;

/// Total time allowed for one QR image download (7.1).
pub const QR_IMAGE_TIMEOUT: Duration = Duration::from_secs(5);

/// HTTP notification body; unknown fields are ignored on purpose (Midtrans adds fields).
#[derive(Debug, Clone, Deserialize)]
pub struct MidtransNotification {
    /// Our `provider_ref`.
    pub order_id: String,
    /// `"200"`, `"201"`, `"202"`.
    pub status_code: String,
    /// `"275000.00"`, kept verbatim for the signature.
    pub gross_amount: String,
    /// SHA-512 hex of order_id + status_code + gross_amount + server key.
    pub signature_key: String,
    /// Gateway transaction id.
    pub transaction_id: String,
    /// `settlement`, `pending`, `expire`, ...
    pub transaction_status: String,
    /// `accept` when present.
    pub fraud_status: Option<String>,
    /// `qris`.
    pub payment_type: Option<String>,
}

/// `SHA512(order_id + status_code + gross_amount + ServerKey)` as lowercase hex.
pub fn midtrans_signature(
    order_id: &str,
    status_code: &str,
    gross_amount: &str,
    server_key: &str,
) -> String {
    let mut h = Sha512::new();
    h.update(order_id.as_bytes());
    h.update(status_code.as_bytes());
    h.update(gross_amount.as_bytes());
    h.update(server_key.as_bytes());
    hex::encode(h.finalize())
}

/// Constant-time comparison against the received `signature_key`.
pub fn verify_notification(n: &MidtransNotification, server_key: &str) -> bool {
    let expected = midtrans_signature(&n.order_id, &n.status_code, &n.gross_amount, server_key);
    let received = n.signature_key.to_ascii_lowercase();
    bool::from(expected.as_bytes().ct_eq(received.as_bytes()))
}

/// `"275000.00"` -> `275000`; rejects non-zero fractions (IDR has no minor unit in practice).
pub fn parse_gross_amount(s: &str) -> Option<i64> {
    let (whole, frac) = s.split_once('.').unwrap_or((s, "00"));
    if !frac.bytes().all(|b| b == b'0')
        || whole.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    whole.parse().ok()
}

/// `Authorization: Basic base64(server_key + ":")`.
pub fn basic_auth_header(server_key: &str) -> String {
    format!("Basic {}", STANDARD.encode(format!("{server_key}:")))
}

/// Outbound client: connect timeout 3 s, total 10 s, no redirects (06 SEC-27).
pub fn http_client() -> Result<reqwest::Client, reqwest::Error> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("pesan-mandiri/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// The Midtrans gateway. `Debug` never prints the server key.
#[derive(Clone)]
pub struct MidtransGateway {
    client: reqwest::Client,
    base_url: String,
    server_key: SecretString,
    acquirer: String,
    is_production: bool,
}

impl fmt::Debug for MidtransGateway {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MidtransGateway")
            .field("base_url", &self.base_url)
            .field("server_key", &self.server_key)
            .field("acquirer", &self.acquirer)
            .field("is_production", &self.is_production)
            .finish_non_exhaustive()
    }
}

impl MidtransGateway {
    /// `base_url_override` points at a local mock server (only accepted by `Config` when
    /// `POS_ENV=test`).
    pub fn new(
        server_key: SecretString,
        is_production: bool,
        acquirer: String,
        base_url_override: Option<String>,
    ) -> Result<Self, GatewayError> {
        let client = http_client().map_err(|e| GatewayError::Unavailable(e.to_string()))?;
        let base_url = base_url_override.unwrap_or_else(|| {
            if is_production {
                MIDTRANS_PRODUCTION_BASE.to_owned()
            } else {
                MIDTRANS_SANDBOX_BASE.to_owned()
            }
        });
        Ok(Self {
            client,
            base_url,
            server_key,
            acquirer,
            is_production,
        })
    }

    /// The base URL in use.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// `true` for the production environment.
    pub fn is_production(&self) -> bool {
        self.is_production
    }

    /// `POST /v2/charge` with `payment_type: qris`. Success only when the body says
    /// `status_code` 201 and `transaction_status` pending.
    pub async fn create_qris(&self, req: &ChargeRequest) -> Result<ChargeResponse, GatewayError> {
        let body = serde_json::json!({
            "payment_type": "qris",
            "transaction_details": { "order_id": req.provider_ref, "gross_amount": req.amount },
            "qris": { "acquirer": self.acquirer },
            "custom_expiry": {
                "order_time": req.order_time,
                "expiry_duration": req.expiry_minutes,
                "unit": "minute",
            },
        });
        let url = format!("{}/v2/charge", self.base_url);
        let json = self.send(self.client.post(url).json(&body)).await?;
        let status_code = str_field(&json, "status_code").unwrap_or_default();
        let tx_status = str_field(&json, "transaction_status").unwrap_or_default();
        if status_code == "401" {
            return Err(GatewayError::Unauthorized);
        }
        if status_code != "201" || tx_status != "pending" {
            return Err(GatewayError::Rejected {
                status_code,
                message: str_field(&json, "status_message").unwrap_or_default(),
            });
        }
        let transaction_id = str_field(&json, "transaction_id")
            .ok_or_else(|| GatewayError::InvalidResponse("missing transaction_id".into()))?;
        let qr_string = str_field(&json, "qr_string");
        let action_url = json
            .get("actions")
            .and_then(serde_json::Value::as_array)
            .and_then(|actions| {
                actions.iter().find(|a| {
                    a.get("name").and_then(serde_json::Value::as_str) == Some("generate-qr-code")
                })
            })
            .and_then(|a| str_field(a, "url"));
        // 7.1: `qr_string` is preferred; the image URL is kept only when it is an https URL on
        // `midtrans.com` (a foreign URL with no `qr_string` fails the attempt)
        let qr_image_url = match (&qr_string, action_url) {
            (_, Some(url)) if self.qr_url_allowed(&url) => Some(url),
            (Some(_), _) => None,
            (None, Some(_)) => {
                return Err(GatewayError::InvalidResponse(
                    "qr image url not allowed".into(),
                ));
            }
            (None, None) => {
                return Err(GatewayError::InvalidResponse(
                    "neither qr_string nor generate-qr-code action".into(),
                ));
            }
        };
        Ok(ChargeResponse {
            transaction_id,
            qr_string,
            qr_image_url,
            gateway_status: tx_status,
        })
    }

    /// `GET /v2/{order_id}/status`; `Ok(None)` when Midtrans has no record (404).
    pub async fn status(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        let url = format!(
            "{}/v2/{}/status",
            self.base_url,
            path_segment(provider_ref)?
        );
        let json = self.send(self.client.get(url)).await?;
        parse_status(provider_ref, &json)
    }

    /// `POST /v2/{order_id}/cancel` (pending only; 412 means it can no longer be modified).
    pub async fn cancel(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        let url = format!(
            "{}/v2/{}/cancel",
            self.base_url,
            path_segment(provider_ref)?
        );
        let json = self.send(self.client.post(url)).await?;
        parse_status(provider_ref, &json)
    }

    /// `POST /v2/{order_id}/expire`.
    pub async fn expire(&self, provider_ref: &str) -> Result<Option<GatewayStatus>, GatewayError> {
        let url = format!(
            "{}/v2/{}/expire",
            self.base_url,
            path_segment(provider_ref)?
        );
        let json = self.send(self.client.post(url)).await?;
        parse_status(provider_ref, &json)
    }

    /// Downloads the gateway's QR image when a charge carried no `qr_string` (7.1): only an
    /// allowed URL (https on `midtrans.com`, or the test override's scheme and host), no
    /// `Authorization` header, [`QR_IMAGE_TIMEOUT`] in total, at most [`QR_IMAGE_MAX_BYTES`],
    /// `Content-Type: image/png` required. Returns `(content_type, bytes)`.
    pub async fn fetch_qr_image(&self, url: &str) -> Result<(String, Vec<u8>), GatewayError> {
        if !self.qr_url_allowed(url) {
            return Err(GatewayError::InvalidResponse(
                "qr image url not allowed".into(),
            ));
        }
        let mut res = self
            .client
            .get(url)
            .timeout(QR_IMAGE_TIMEOUT)
            .send()
            .await
            .map_err(map_reqwest)?;
        if !res.status().is_success() {
            return Err(GatewayError::Unavailable(format!(
                "qr image http {}",
                res.status().as_u16()
            )));
        }
        let content_type = res
            .headers()
            .get(CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(|v| {
                v.split(';')
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_ascii_lowercase()
            })
            .unwrap_or_default();
        if content_type != "image/png" {
            return Err(GatewayError::InvalidResponse("qr image type".into()));
        }
        let too_large = || GatewayError::InvalidResponse("qr image too large".into());
        if res
            .content_length()
            .is_some_and(|n| n > QR_IMAGE_MAX_BYTES as u64)
        {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = res.chunk().await.map_err(map_reqwest)? {
            if bytes.len() + chunk.len() > QR_IMAGE_MAX_BYTES {
                return Err(too_large());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok((content_type, bytes))
    }

    fn qr_url_allowed(&self, url: &str) -> bool {
        let Ok(parsed) = reqwest::Url::parse(url) else {
            return false;
        };
        if !parsed.username().is_empty() || parsed.password().is_some() {
            return false;
        }
        let Some(host) = parsed.host_str() else {
            return false;
        };
        if let Ok(base) = reqwest::Url::parse(&self.base_url)
            && parsed.scheme() == base.scheme()
            && parsed.host_str() == base.host_str()
            && parsed.port_or_known_default() == base.port_or_known_default()
        {
            return true;
        }
        parsed.scheme() == "https"
            && parsed.port().is_none()
            && (host == "midtrans.com" || host.ends_with(".midtrans.com"))
    }

    /// Parses leniently (unknown fields ignored) and verifies `signature_key` in constant time.
    pub fn verify_notification(&self, body: &[u8]) -> Result<VerifiedNotification, GatewayError> {
        let value: serde_json::Value = serde_json::from_slice(body)
            .map_err(|_| GatewayError::InvalidResponse("notification is not JSON".into()))?;
        let n: MidtransNotification = serde_json::from_value(value.clone())
            .map_err(|_| GatewayError::InvalidResponse("notification misses fields".into()))?;
        if !verify_notification(&n, self.server_key.expose()) {
            return Err(GatewayError::InvalidSignature);
        }
        let raw_body = String::from_utf8(body.to_vec())
            .map_err(|_| GatewayError::InvalidResponse("notification is not UTF-8".into()))?;
        Ok(VerifiedNotification {
            provider_ref: n.order_id,
            transaction_id: n.transaction_id,
            transaction_status: n.transaction_status,
            status_code: n.status_code,
            gross_amount: n.gross_amount,
            fraud_status: n.fraud_status,
            currency: str_field(&value, "currency"),
            raw_body,
        })
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> Result<serde_json::Value, GatewayError> {
        let res = req
            .header(ACCEPT, "application/json")
            .header(CONTENT_TYPE, "application/json")
            .header(AUTHORIZATION, basic_auth_header(self.server_key.expose()))
            .send()
            .await
            .map_err(map_reqwest)?;
        let status = res.status();
        if status.as_u16() == StatusCode::UNAUTHORIZED.as_u16() {
            return Err(GatewayError::Unauthorized);
        }
        if status.is_server_error() {
            return Err(GatewayError::Unavailable(format!(
                "http {}",
                status.as_u16()
            )));
        }
        res.json::<serde_json::Value>().await.map_err(|e| {
            if e.is_timeout() {
                GatewayError::Timeout
            } else {
                GatewayError::InvalidResponse("body is not JSON".into())
            }
        })
    }
}

fn map_reqwest(e: reqwest::Error) -> GatewayError {
    if e.is_timeout() {
        GatewayError::Timeout
    } else {
        GatewayError::Unavailable(if e.is_connect() {
            "connect failed".into()
        } else {
            "request failed".into()
        })
    }
}

/// Our ids are `PM-` + base32 (or uuids): reject anything that could alter the URL path.
fn path_segment(provider_ref: &str) -> Result<&str, GatewayError> {
    let ok = !provider_ref.is_empty()
        && provider_ref.len() <= 50
        && provider_ref
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'~' | b'.'));
    if ok {
        Ok(provider_ref)
    } else {
        Err(GatewayError::InvalidResponse("invalid order_id".into()))
    }
}

fn str_field(v: &serde_json::Value, key: &str) -> Option<String> {
    match v.get(key)? {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn parse_status(
    provider_ref: &str,
    json: &serde_json::Value,
) -> Result<Option<GatewayStatus>, GatewayError> {
    let status_code = str_field(json, "status_code").unwrap_or_default();
    match status_code.as_str() {
        "404" => return Ok(None),
        "401" => return Err(GatewayError::Unauthorized),
        _ => {}
    }
    let Some(tx_status) = str_field(json, "transaction_status") else {
        return Err(GatewayError::Rejected {
            status_code,
            message: str_field(json, "status_message").unwrap_or_default(),
        });
    };
    Ok(Some(GatewayStatus {
        provider_ref: str_field(json, "order_id").unwrap_or_else(|| provider_ref.to_owned()),
        transaction_id: str_field(json, "transaction_id"),
        status: TxStatus::parse(&tx_status),
        gross_amount: str_field(json, "gross_amount").and_then(|g| parse_gross_amount(&g)),
        fraud_status: str_field(json, "fraud_status"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_matches_python_hashlib() {
        let expected = "2e089795dfdae2042ae15fbac3072b04ff21ddf4d59c78a01127fca703898f0536a87f458a885743de5cb0629b3d86e4bbaeb179a0e5622c0ddfd14f817d5ca7";
        assert_eq!(
            midtrans_signature("order03", "200", "275000.00", "SB-Mid-server-TEST-KEY"),
            expected
        );
        let n = MidtransNotification {
            order_id: "order03".into(),
            status_code: "200".into(),
            gross_amount: "275000.00".into(),
            signature_key: expected.to_uppercase(),
            transaction_id: "t".into(),
            transaction_status: "settlement".into(),
            fraud_status: Some("accept".into()),
            payment_type: Some("qris".into()),
        };
        assert!(verify_notification(&n, "SB-Mid-server-TEST-KEY"));
        assert!(!verify_notification(&n, "SB-Mid-server-OTHER"));
    }

    #[test]
    fn auth_header_matches_midtrans_docs_example() {
        assert_eq!(
            basic_auth_header("SB-Mid-server-abc123cde456"),
            "Basic U0ItTWlkLXNlcnZlci1hYmMxMjNjZGU0NTY6"
        );
    }

    #[test]
    fn gross_amount() {
        assert_eq!(parse_gross_amount("275000.00"), Some(275_000));
        assert_eq!(parse_gross_amount("5539"), Some(5_539));
        assert_eq!(parse_gross_amount("10.50"), None);
        assert_eq!(parse_gross_amount("-1.00"), None);
    }

    #[test]
    fn client_builds_with_rustls() {
        assert!(http_client().is_ok());
    }

    #[test]
    fn qr_image_urls_are_allowlisted() {
        let g = MidtransGateway::new(
            SecretString::new("SB-Mid-server-TEST-KEY"),
            false,
            "gopay".into(),
            Some("http://127.0.0.1:9999".into()),
        )
        .unwrap();
        assert!(g.qr_url_allowed("https://api.sandbox.midtrans.com/v2/qris/x/qr-code"));
        assert!(g.qr_url_allowed("http://127.0.0.1:9999/qr.png"));
        assert!(!g.qr_url_allowed("https://evil.example/qr.png"));
        assert!(!g.qr_url_allowed("https://midtrans.com.evil.example/qr.png"));
        assert!(!g.qr_url_allowed("http://api.midtrans.com/qr.png"));
        assert!(!g.qr_url_allowed("https://user@api.midtrans.com/qr.png"));
        assert!(!g.qr_url_allowed("file:///etc/passwd"));
    }

    /// Local mock of the four Core API endpoints used by the adapter.
    async fn mock() -> (String, tokio::task::JoinHandle<()>) {
        use axum::routing::{get, post};
        use axum::{Json, Router};
        let app = Router::new()
            .route(
                "/v2/charge",
                post(|Json(body): Json<serde_json::Value>| async move {
                    assert_eq!(body["payment_type"], "qris");
                    assert!(body.get("customer_details").is_none());
                    assert!(body.get("item_details").is_none());
                    let order_id = body["transaction_details"]["order_id"].clone();
                    Json(serde_json::json!({
                        "status_code": "201", "status_message": "QRIS transaction is created",
                        "transaction_id": "tx-1", "order_id": order_id, "gross_amount": "19000.00",
                        "transaction_status": "pending", "unknown_field": true,
                        "actions": [{"name": "generate-qr-code", "url": "https://example.test/qr.png"}],
                        "qr_string": "00020101021226"
                    }))
                }),
            )
            .route(
                "/v2/{id}/status",
                get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                    if id == "PM-MISSING" {
                        Json(serde_json::json!({"status_code": "404", "status_message": "Transaction doesn't exist."}))
                    } else {
                        Json(serde_json::json!({
                            "status_code": "200", "transaction_status": "settlement", "order_id": id,
                            "transaction_id": "tx-1", "gross_amount": "19000.00", "fraud_status": "accept"
                        }))
                    }
                }),
            )
            .route(
                "/v2/{id}/cancel",
                post(|| async {
                    Json(serde_json::json!({"status_code": "412", "status_message": "Merchant cannot modify the status of the transaction"}))
                }),
            )
            .route(
                "/v2/{id}/expire",
                post(|| async { (axum::http::StatusCode::UNAUTHORIZED, "no") }),
            );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        (format!("http://{addr}"), handle)
    }

    #[tokio::test]
    async fn adapter_against_a_local_mock() {
        let (base, server) = mock().await;
        let g = MidtransGateway::new(
            SecretString::new("SB-Mid-server-TEST-KEY"),
            false,
            "gopay".into(),
            Some(base),
        )
        .unwrap();
        assert!(
            !format!("{g:?}").contains("TEST-KEY"),
            "Debug redacts the key"
        );
        let res = g
            .create_qris(&ChargeRequest {
                provider_ref: "PM-ABCDEFGHIJKL".into(),
                amount: 19_000,
                expiry_minutes: 15,
                order_time: "2026-11-27 11:54:12 +0700".into(),
            })
            .await
            .unwrap();
        assert_eq!(res.transaction_id, "tx-1");
        assert_eq!(res.qr_string.as_deref(), Some("00020101021226"));
        assert_eq!(
            res.qr_image_url, None,
            "a foreign generate-qr-code url is never stored (7.1)"
        );
        let st = g.status("PM-ABCDEFGHIJKL").await.unwrap().unwrap();
        assert_eq!(st.status, TxStatus::Settlement);
        assert_eq!(st.gross_amount, Some(19_000));
        assert!(st.is_success());
        assert_eq!(g.status("PM-MISSING").await.unwrap(), None);
        assert!(matches!(
            g.cancel("PM-ABCDEFGHIJKL").await,
            Err(GatewayError::Rejected { status_code, .. }) if status_code == "412"
        ));
        assert!(matches!(
            g.expire("PM-ABCDEFGHIJKL").await,
            Err(GatewayError::Unauthorized)
        ));
        assert!(matches!(
            g.status("../../etc").await,
            Err(GatewayError::InvalidResponse(_))
        ));
        server.abort();
    }

    #[tokio::test]
    async fn unreachable_gateway_is_unavailable_not_a_panic() {
        let g = MidtransGateway::new(
            SecretString::new("SB-x"),
            false,
            "gopay".into(),
            Some("http://127.0.0.1:9".into()),
        )
        .unwrap();
        assert!(matches!(
            g.status("PM-ABCDEFGHIJKL").await,
            Err(GatewayError::Unavailable(_) | GatewayError::Timeout)
        ));
    }

    #[test]
    fn notification_verification() {
        let g = MidtransGateway::new(
            SecretString::new("SB-Mid-server-TEST-KEY"),
            false,
            "gopay".into(),
            None,
        )
        .unwrap();
        assert_eq!(g.base_url(), MIDTRANS_SANDBOX_BASE);
        let sig = midtrans_signature("order03", "200", "275000.00", "SB-Mid-server-TEST-KEY");
        let body = format!(
            r#"{{"order_id":"order03","status_code":"200","gross_amount":"275000.00","signature_key":"{sig}","transaction_id":"t","transaction_status":"settlement","currency":"IDR","extra":{{"x":1}}}}"#
        );
        let v = g.verify_notification(body.as_bytes()).unwrap();
        assert_eq!(v.provider_ref, "order03");
        assert_eq!(v.currency.as_deref(), Some("IDR"));
        assert_eq!(v.raw_body, body);
        let forged = body.replace("275000.00", "1.00");
        assert!(matches!(
            g.verify_notification(forged.as_bytes()),
            Err(GatewayError::InvalidSignature)
        ));
        assert!(matches!(
            g.verify_notification(br#"{"order_id":"x"}"#),
            Err(GatewayError::InvalidResponse(_))
        ));
    }

    #[test]
    fn qr_url_allowed_uses_whatwg_parser_and_rejects_differentials() {
        let g = MidtransGateway::new(
            SecretString::new("SB-Mid-server-TEST-KEY"),
            true,
            "gopay".into(),
            None,
        )
        .unwrap();
        assert!(g.qr_url_allowed("https://api.midtrans.com/v2/qris/abc/qr-code"));
        assert!(g.qr_url_allowed("https://api.sandbox.midtrans.com/v2/qris/abc/qr-code"));
        assert!(!g.qr_url_allowed(r"https://evil.com\.midtrans.com/qr.png"));
        assert!(!g.qr_url_allowed("https://user@api.midtrans.com/qr.png"));
        assert!(!g.qr_url_allowed("https://api.midtrans.com:8443/qr.png"));
        assert!(!g.qr_url_allowed("http://api.midtrans.com/qr.png"));
        assert!(!g.qr_url_allowed("https://evilmidtrans.com/qr.png"));
    }
}
