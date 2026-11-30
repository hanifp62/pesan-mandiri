//! JSON contract shared by handlers, services, SSE payloads and tests (05 3.7 with the
//! BUILD_SPEC 5.2 replacements and additions).
//!
//! Conventions: responses derive `Serialize` (and `Deserialize`, so route tests can parse
//! them); requests derive `Deserialize` with `deny_unknown_fields` (06 SEC-06) and
//! `Serialize` for test fixtures. `Option` fields serialize as `null` (never omitted) so
//! clients can rely on the key. Money is `i64` rupiah, times are `i64` ms.
//! `Option<Option<T>>` patch fields: absent = unchanged, `null` = clear.

mod admin;
mod menu;
mod order;
mod privacy;
mod report;
mod staff;
mod tv;

pub use admin::*;
pub use menu::*;
pub use order::*;
pub use privacy::*;
pub use report::*;
pub use staff::*;
pub use tv::*;

/// Deserializes a present field (including `null`) as `Some(value)`, so `Option<Option<T>>`
/// distinguishes "absent" (`None`, via `#[serde(default)]`) from "null" (`Some(None)`).
pub(crate) fn double_option<'de, T, D>(de: D) -> Result<Option<Option<T>>, D::Error>
where
    T: serde::Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    <Option<T> as serde::Deserialize>::deserialize(de).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_reject_unknown_fields() {
        let ok: CreateOrderRequest = serde_json::from_value(serde_json::json!({
            "context": {"kind": "table", "table_token": "AAAAAAAAAAAAAAAA"},
            "service_mode": "dine_in",
            "nickname": null,
            "payment_method": "qris",
            "lines": [{"key": "a", "item_id": "x", "qty": 1, "note": null, "seen_unit_price": null}],
            "menu_version": null,
            "expected_total": 15000
        }))
        .unwrap();
        assert!(matches!(ok.context, OrderContextInput::Table { .. }));
        assert!(
            ok.lines[0].option_ids.is_empty(),
            "option_ids defaults to []"
        );
        let err = serde_json::from_value::<CreateOrderRequest>(serde_json::json!({
            "context": {"kind": "counter", "outlet_slug": "demo"},
            "service_mode": "takeaway", "payment_method": "cash", "lines": [],
            "expected_total": 0, "status": "queued"
        }));
        assert!(err.is_err(), "status is an unknown field (06 SEC-11)");
    }

    #[test]
    fn qris_view_without_qr_shown_assumes_a_qr_was_shown() {
        // C-06: a payload written before `qr_shown` existed (for example a web crate's test
        // vector) must never let a page claim that no balance was deducted
        let base = serde_json::json!({
            "status": "failed", "image_url": "/pesanan/AAAAAAAAAAAAAAAAAAAAAA/qris.png",
            "amount": 12000, "expires_at": 1_900_000, "merchant_name": null
        });
        let old: QrisView = serde_json::from_value(base.clone()).unwrap();
        assert!(old.qr_shown, "absent reads as true");
        let mut never = base;
        never["qr_shown"] = serde_json::json!(false);
        let never: QrisView = serde_json::from_value(never).unwrap();
        assert!(!never.qr_shown);
        assert_eq!(
            serde_json::to_value(&never).unwrap()["qr_shown"],
            serde_json::json!(false),
            "always serialized"
        );
    }

    #[test]
    fn patch_fields_distinguish_absent_and_null() {
        let p: MenuItemPatch = serde_json::from_value(serde_json::json!({
            "description": null, "price": 17000, "expected_updated_at": 7
        }))
        .unwrap();
        assert_eq!(p.expected_updated_at, 7);
        assert_eq!(p.description, Some(None));
        assert_eq!(p.prep_minutes, None);
        assert_eq!(p.price, Some(17_000));
        let s: OutletSettingsPatch = serde_json::from_value(serde_json::json!({
            "expected_updated_at": 5, "address": null, "tax_rate_bp": 1000
        }))
        .unwrap();
        assert_eq!(s.address, Some(None));
        assert_eq!(s.qris_merchant_name, None);
        assert_eq!(s.tax_rate_bp, Some(1000));
    }

    #[test]
    fn options_serialize_as_null_and_flatten_works() {
        let line = OrderLine {
            item_id: None,
            name: "Es Teh Manis".into(),
            qty: 2,
            unit_price: 5_000,
            options: vec![],
            option_labels: vec!["Dingin".into()],
            options_price: 0,
            line_total: 10_000,
            note: None,
        };
        let v = serde_json::to_value(BillLine {
            line,
            available_now: true,
        })
        .unwrap();
        assert_eq!(v["name"], "Es Teh Manis");
        assert_eq!(v["note"], serde_json::Value::Null);
        assert_eq!(v["available_now"], true);
        let tagged = serde_json::to_value(CounterPayment::Cash {
            amount_received: 20_000,
        })
        .unwrap();
        assert_eq!(
            tagged,
            serde_json::json!({"method": "cash", "amount_received": 20000})
        );
    }

    /// Parses `sample`, serializes it back (must equal `sample`: every field, `null` kept),
    /// and refuses the same object with one unknown key (06 SEC-06, SEC-75).
    fn round_trip<T: serde::de::DeserializeOwned + serde::Serialize>(
        name: &str,
        sample: serde_json::Value,
    ) {
        let parsed: T = serde_json::from_value(sample.clone())
            .unwrap_or_else(|e| panic!("{name} does not parse its sample: {e}"));
        assert_eq!(
            serde_json::to_value(&parsed).unwrap(),
            sample,
            "{name} round-trips"
        );
        let mut extra = sample;
        if let Some(obj) = extra.as_object_mut() {
            obj.insert("zz_unknown".into(), serde_json::json!(1));
        }
        assert!(
            serde_json::from_value::<T>(extra).is_err(),
            "{name} refuses unknown fields"
        );
    }

    #[test]
    fn every_5_2_request_round_trips_and_refuses_unknown_fields() {
        use serde_json::json;
        let line = json!({"key": "a", "item_id": "x", "qty": 1, "option_ids": [], "note": null,
                          "seen_unit_price": null});
        round_trip::<CreateOrderRequest>(
            "CreateOrderRequest",
            json!({
                "context": {"kind": "table", "table_token": "AAAAAAAAAAAAAAAA"},
                "service_mode": "dine_in", "nickname": null, "payment_method": "qris",
                "lines": [line.clone()], "menu_version": null, "expected_total": 15000
            }),
        );
        round_trip::<ReorderRequest>(
            "ReorderRequest",
            json!({
                "payment_method": "cash", "expected_total": 17000
            }),
        );
        round_trip::<ConfirmCashRequest>(
            "ConfirmCashRequest",
            json!({
                "amount_received": 20000, "expected_total": 15000, "ack_unavailable_items": false
            }),
        );
        assert!(
            serde_json::from_value::<ConfirmCashRequest>(json!({"amount_received": 20000}))
                .is_err(),
            "no serde default on money (06 SEC-30)"
        );
        assert!(
            serde_json::from_value::<ConfirmCashRequest>(json!({
                "amount_received": 1, "expected_total": 1, "version": 3
            }))
            .is_err(),
            "05's version field is gone (D-70)"
        );
        round_trip::<CounterOrderRequest>(
            "CounterOrderRequest",
            json!({
                "lines": [line], "nickname": null, "expected_total": 4000,
                "payment": {"method": "qris"}
            }),
        );
        assert!(
            serde_json::from_value::<CounterOrderRequest>(json!({
                "lines": [], "nickname": null, "expected_total": 0,
                "payment": {"method": "qris"}, "service_mode": "dine_in"
            }))
            .is_err(),
            "counter orders are always takeaway (06 SEC-33)"
        );
        round_trip::<SwitchToCashRequest>(
            "SwitchToCashRequest",
            json!({
                "amount_received": 5000, "expected_total": 4000
            }),
        );
        round_trip::<UndoRequest>("UndoRequest", json!({"transition_id": 7}));
        round_trip::<VoidRequest>(
            "VoidRequest",
            json!({
                "reason": null, "approver_staff_id": null, "step_up_pin": null, "refund": null
            }),
        );
        let v: VoidRequest = serde_json::from_value(json!({})).unwrap();
        assert!(
            v.step_up_pin.is_none(),
            "every void field is optional (7.6 order of checks)"
        );
        round_trip::<LoginRequest>(
            "LoginRequest",
            json!({
                "staff_code": "KASIR", "outlet_slug": null, "pin": "222222"
            }),
        );
        round_trip::<LoginForm>(
            "LoginForm",
            json!({
                "staff_code": "KASIR", "outlet_slug": "demo", "pin": "222222", "next": null,
                "_csrf": "abc"
            }),
        );
        round_trip::<LogoutForm>("LogoutForm", json!({"_csrf": "abc"}));
        round_trip::<UnlockRequest>("UnlockRequest", json!({"pin": "222222"}));
        round_trip::<RevokeAllRequest>("RevokeAllRequest", json!({"step_up_pin": null}));
        round_trip::<OwnPinChangeRequest>(
            "OwnPinChangeRequest",
            json!({
                "current_pin": "222222", "new_pin": "582047"
            }),
        );
        round_trip::<CancelBillRequest>("CancelBillRequest", json!({"reason": null}));
        round_trip::<TransitionRequest>(
            "TransitionRequest",
            json!({
                "expected": "queued", "to": "preparing"
            }),
        );
        round_trip::<MarkRefundedRequest>(
            "MarkRefundedRequest",
            json!({
                "method": "cash_returned"
            }),
        );
        round_trip::<AvailabilityRequest>("AvailabilityRequest", json!({"available": false}));
        round_trip::<TableRangeInput>("TableRangeInput", json!({"from": 1, "to": 12}));
        round_trip::<TablePatch>("TablePatch", json!({"label": "Teras", "is_active": null}));
        assert!(
            serde_json::from_value::<TablePatch>(json!({"number": 3})).is_err(),
            "a table number never changes (5.2)"
        );
        round_trip::<PauseRequest>("PauseRequest", json!({"paused": true, "minutes": 30}));
        round_trip::<StatusBatchRequest>("StatusBatchRequest", json!({"tokens": []}));
        round_trip::<PaymentRequest>("PaymentRequest", json!({"method": "cash"}));
        let form = LoginForm {
            staff_code: "KASIR".into(),
            outlet_slug: None,
            pin: "222222".into(),
            next: None,
            _csrf: "tok".into(),
        };
        assert_eq!(crate::http::FormCsrf::csrf(&form), "tok");
    }
}
