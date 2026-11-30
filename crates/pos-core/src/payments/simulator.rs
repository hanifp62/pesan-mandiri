//! Stateless simulator gateway (05 3.10). Demo settlement inserts a `payment_events` row with
//! provider `simulator`, so the demo runs the real settlement pipeline.

use super::{ChargeRequest, ChargeResponse};

/// Prefix of the simulator QR payload: scannable, and rejected by any real e-wallet.
pub const SIMULATOR_QR_PREFIX: &str = "PESANMANDIRI-SIMULASI-";

/// The simulator keeps no state: `status`, `cancel` and `expire` answer `Ok(None)`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SimulatorGateway;

impl SimulatorGateway {
    /// `transaction_id = "SIM-" + provider_ref`, `qr_string = SIMULATOR_QR_PREFIX + provider_ref`.
    pub fn create_qris(&self, req: &ChargeRequest) -> ChargeResponse {
        ChargeResponse {
            transaction_id: format!("SIM-{}", req.provider_ref),
            qr_string: Some(format!("{SIMULATOR_QR_PREFIX}{}", req.provider_ref)),
            qr_image_url: None,
            gateway_status: "pending".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::payments::PaymentGateway;

    #[tokio::test]
    async fn simulator_is_stateless() {
        let g = PaymentGateway::Simulator(SimulatorGateway);
        let req = ChargeRequest {
            provider_ref: "PM-ABCDEFGHIJKL".into(),
            amount: 19_000,
            expiry_minutes: 15,
            order_time: "2026-11-27 11:54:12 +0700".into(),
        };
        let res = g.create_qris(&req).await.unwrap();
        assert_eq!(res.transaction_id, "SIM-PM-ABCDEFGHIJKL");
        assert_eq!(
            res.qr_string.as_deref(),
            Some("PESANMANDIRI-SIMULASI-PM-ABCDEFGHIJKL")
        );
        assert_eq!(res.gateway_status, "pending");
        assert_eq!(g.status("PM-ABCDEFGHIJKL").await.unwrap(), None);
        assert_eq!(g.cancel("PM-ABCDEFGHIJKL").await.unwrap(), None);
        assert_eq!(g.expire("PM-ABCDEFGHIJKL").await.unwrap(), None);
        assert!(g.verify_notification(b"{}").is_err());
        assert_eq!(g.provider(), crate::domain::Provider::Simulator);
    }
}
