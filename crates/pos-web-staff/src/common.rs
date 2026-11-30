//! Shared helpers of the staff pages and API: the page variant of `RequireRole` (a 403 renders
//! the staff error page instead of a JSON body), response helpers with the staff page headers,
//! path parameter parsing (a malformed id is a 404 before any service call, 5.1), asset URLs,
//! the icon templates the page modules clone, and the JSON island parts shared by Kasir and
//! Antrean (labels from `pos_ui::copy`, catalogue texts from `pos_core::error`).

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::{RequireRole, RoleSet, route_permission};
use pos_core::error::ErrorSurface;
use pos_core::{
    AppError, AppState, CancelReason, Channel, ErrorCode, MenuItemId, OptionId, OrderId,
    OrderStatus, PaymentMethod, PaymentStatus, Role, ServiceMode,
};
use pos_ui::components::Audience;
use pos_ui::copy as ui_copy;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{PermissionsSet, page_response};
use pos_ui::{PageError, Surface};
use serde_json::{Value, json};

/// `RequireRole<R>` for page routes (all `GET`): a missing, expired or locked session redirects
/// to the login page (the extractor's own rejection) and a wrong role renders the staff
/// FORBIDDEN page with status 403 (03 S1.4), naming the action of the page.
pub(crate) struct PageRole<R: RoleSet>(pub(crate) RequireRole<R>);

impl<R: RoleSet> std::ops::Deref for PageRole<R> {
    type Target = pos_core::auth::StaffSession;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<R: RoleSet> FromRequestParts<AppState> for PageRole<R> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        match RequireRole::<R>::from_request_parts(parts, state).await {
            Ok(role) => Ok(Self(role)),
            Err(res) if res.status() == StatusCode::FORBIDDEN => {
                // the 06 2.6 permission of the page (`details.permission`, core-contract 7.3):
                // pos-ui names the action with `copy::action_label`
                let mut error = AppError::coded(ErrorCode::Forbidden);
                if let Some(permission) = route_permission(parts.uri.path()) {
                    error = error.with_details(json!({ "permission": permission }));
                }
                Err(staff_error_page(error))
            }
            Err(res) => Err(res),
        }
    }
}

/// A staff error page (bare staff shell) with the code's status and `no-store`.
pub(crate) fn staff_error_page(error: AppError) -> Response {
    let mut res = PageError::from(error).on(Surface::Staff).into_response();
    staff_headers(&mut res);
    res
}

/// `X-Robots-Tag: noindex, nofollow` and `Cache-Control: no-store` (5.1, 8.G staff pages).
pub(crate) fn staff_headers(res: &mut Response) {
    let headers = res.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static("noindex, nofollow"),
    );
}

/// A staff HTML page: `pos_ui::layout::page_response` (content type and the `Permissions-Policy`
/// of the set) plus the staff page headers.
pub(crate) fn staff_page(markup: Markup, permissions: PermissionsSet) -> Response {
    let mut res = page_response(markup, permissions);
    staff_headers(&mut res);
    res
}

/// Same as [`staff_page`] with another status (a re-rendered login form after an error).
pub(crate) fn staff_page_with_status(
    status: StatusCode,
    markup: Markup,
    permissions: PermissionsSet,
) -> Response {
    let mut res = staff_page(markup, permissions);
    *res.status_mut() = status;
    res
}

/// A 200 JSON answer with `no-store` (`pos_core::http::json_response`).
pub(crate) fn ok_json<T: serde::Serialize>(body: &T) -> Response {
    pos_core::http::json_response(StatusCode::OK, body)
}

/// Parses an order id path parameter: lowercase hyphenated UUID, else 404 before any service
/// call (5.1).
pub(crate) fn order_id(raw: &str) -> Result<OrderId, AppError> {
    OrderId::parse(raw).ok_or_else(|| AppError::coded(ErrorCode::NotFound))
}

/// The single path parameter of a route as an order id: a malformed value is 404 before any body
/// is read or any service is called (5.1). Listed right after the staff extractor.
pub(crate) struct OrderPath(pub(crate) OrderId);

impl<S: Send + Sync> FromRequestParts<S> for OrderPath {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, AppError> {
        let raw = single_segment(parts, state).await?;
        order_id(&raw).map(Self)
    }
}

/// The single path parameter as a menu item id (404 when malformed).
pub(crate) struct ItemPath(pub(crate) MenuItemId);

impl<S: Send + Sync> FromRequestParts<S> for ItemPath {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, AppError> {
        let raw = single_segment(parts, state).await?;
        MenuItemId::parse(&raw)
            .map(Self)
            .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
    }
}

/// The single path parameter as an option id (404 when malformed).
pub(crate) struct OptionPath(pub(crate) OptionId);

impl<S: Send + Sync> FromRequestParts<S> for OptionPath {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, AppError> {
        let raw = single_segment(parts, state).await?;
        OptionId::parse(&raw)
            .map(Self)
            .ok_or_else(|| AppError::coded(ErrorCode::NotFound))
    }
}

/// The decoded single path parameter; an undecodable one is 404.
async fn single_segment<S: Send + Sync>(parts: &mut Parts, state: &S) -> Result<String, AppError> {
    axum::extract::Path::<String>::from_request_parts(parts, state)
        .await
        .map(|axum::extract::Path(v)| v)
        .map_err(|_| AppError::coded(ErrorCode::NotFound))
}

/// `/assets/{v}/staff/{path}` of the build-wide version.
pub(crate) fn staff_asset(s: &AppState, path: &str) -> String {
    pos_ui::assets::asset_url(s.asset_version(), crate::SURFACE, path)
}

/// One `<template id="i-{name}">` per icon the page modules build into dynamic markup, rendered
/// with the same pos-ui calls the server-side components use, so a JS-built kitchen ticket or
/// bill row looks exactly like a server-rendered one.
pub(crate) fn icon_templates(icons: &[(&str, Icon, IconWeight, IconSize)]) -> Markup {
    html! {
        div hidden data-icon-templates {
            @for (name, icon, weight, size) in icons {
                template id=(format!("i-{name}")) { (icon_with(*icon, *weight, *size, None)) }
            }
        }
    }
}

/// Labels of the 3.3 table for the page modules (one source: `pos_ui::copy`).
pub(crate) fn labels() -> Value {
    let statuses = [
        OrderStatus::PendingPayment,
        OrderStatus::Queued,
        OrderStatus::Preparing,
        OrderStatus::Ready,
        OrderStatus::Completed,
        OrderStatus::Cancelled,
        OrderStatus::Voided,
    ];
    let status: serde_json::Map<String, Value> = statuses
        .iter()
        .map(|s| {
            (
                s.as_str().to_owned(),
                Value::from(ui_copy::order_status_label(*s, Audience::Staff)),
            )
        })
        .collect();
    let payments = [
        PaymentStatus::Unpaid,
        PaymentStatus::Pending,
        PaymentStatus::Paid,
        PaymentStatus::Expired,
        PaymentStatus::Failed,
        PaymentStatus::Refunded,
    ];
    let payment_status: serde_json::Map<String, Value> = payments
        .iter()
        .map(|p| {
            (
                p.as_str().to_owned(),
                Value::from(ui_copy::payment_status_label(*p)),
            )
        })
        .collect();
    json!({
        "status": status,
        "expired": ui_copy::staff_order_status_label(OrderStatus::Cancelled, Some(CancelReason::Expired)),
        "payment_status": payment_status,
        "service_mode": {
            "dine_in": ui_copy::service_mode_label(ServiceMode::DineIn, Audience::Staff),
            "takeaway": ui_copy::service_mode_label(ServiceMode::Takeaway, Audience::Staff),
        },
        "channel": {
            "qr_table": ui_copy::channel_label(Channel::QrTable),
            "qr_counter": ui_copy::channel_label(Channel::QrCounter),
            "cashier": ui_copy::channel_label(Channel::Cashier),
        },
        "method": {
            "cash": ui_copy::payment_method_label(PaymentMethod::Cash),
            "qris": ui_copy::payment_method_label(PaymentMethod::Qris),
        },
        "role": {
            "owner": ui_copy::role_label(Role::Owner),
            "manager": ui_copy::role_label(Role::Manager),
            "cashier": ui_copy::role_label(Role::Cashier),
            "kitchen": ui_copy::role_label(Role::Kitchen),
        },
        "available": ui_copy::AVAILABLE,
        "sold_out": ui_copy::SOLD_OUT,
        "sold_out_today": ui_copy::SOLD_OUT_TODAY,
        "has_options": ui_copy::HAS_OPTIONS,
        "demo": ui_copy::DEMO_LABEL,
        "undo": ui_copy::UNDO,
        "kitchen": {
            "start": ui_copy::KITCHEN_START,
            "ready": ui_copy::KITCHEN_READY,
            "collected": ui_copy::KITCHEN_COLLECTED,
            "recall": ui_copy::KITCHEN_RECALL,
            "return": ui_copy::KITCHEN_RETURN,
            "new": ui_copy::KITCHEN_NEW,
            "note": ui_copy::KITCHEN_NOTE,
            "void": ui_copy::KITCHEN_VOID,
            "void_dismiss": ui_copy::KITCHEN_VOID_DISMISS,
            // the ticket's overflow menu (10.2 S4, `kitchen_ticket_overflow`)
            "more": ui_copy::MORE,
        },
        "retry": ui_copy::RETRY,
        "close": ui_copy::CLOSE,
        "view_receipt": ui_copy::VIEW_RECEIPT,
        "ticket_sound_off": ui_copy::TICKET_SOUND_OFF,
        "sound_unsupported": ui_copy::SOUND_UNSUPPORTED,
    })
}

/// [`labels`] plus the money labels of the cashier screens. The kitchen board gets [`labels`]
/// only: nothing on it names a price (03 S4, 06 SEC-36).
pub(crate) fn cashier_labels() -> Value {
    let mut l = labels();
    if let Some(map) = l.as_object_mut() {
        map.insert("subtotal".to_owned(), Value::from(ui_copy::SUBTOTAL));
        map.insert("total".to_owned(), Value::from(ui_copy::TOTAL));
        map.insert("qris_fee".to_owned(), Value::from(ui_copy::QRIS_FEE));
    }
    l
}

/// The staff wording of catalogue codes the page modules show for data outcomes (a bill that is
/// already paid, expired or cancelled is lookup data, not an error), with their placeholder-free
/// fallbacks. One owner for the strings: `pos_core::error` (D-74).
pub(crate) fn catalogue(codes: &[ErrorCode]) -> Value {
    let map: serde_json::Map<String, Value> = codes
        .iter()
        .map(|c| {
            (
                c.as_str().to_owned(),
                json!({
                    "message": c.message(ErrorSurface::Staff),
                    "fallback": c.fallback_message(ErrorSurface::Staff),
                }),
            )
        })
        .collect();
    Value::Object(map)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn page_permissions_name_the_page() {
        // the FORBIDDEN page sends these names; pos-ui words them with `action_label`
        assert_eq!(
            route_permission("/staff/antrean"),
            Some("kitchen.transition")
        );
        assert_eq!(route_permission("/staff/kasir"), Some("cash.confirm"));
        assert_eq!(
            route_permission("/staff/kasir/bungkus"),
            Some("cash.confirm")
        );
        assert_eq!(
            ui_copy::action_label("cash.confirm"),
            "mengonfirmasi pembayaran tunai"
        );
    }

    #[test]
    fn malformed_order_ids_are_not_found() {
        assert!(order_id("8d6f0f2e-2b51-4c79-9a8f-0d3e1b2c3d4e").is_ok());
        for bad in ["", "abc", "8D6F0F2E-2B51-4C79-9A8F-0D3E1B2C3D4E", "../x"] {
            let err = order_id(bad).err().map(|e| e.error_code());
            assert_eq!(err, Some(ErrorCode::NotFound), "{bad}");
        }
    }

    #[test]
    fn labels_and_catalogue_come_from_the_shared_sources() {
        let l = labels();
        assert_eq!(l["status"]["queued"], "Antre");
        assert_eq!(l["service_mode"]["dine_in"], "Makan di tempat");
        assert_eq!(l["method"]["cash"], "Tunai");
        assert_eq!(l["expired"], "Kedaluwarsa");
        assert_eq!(
            l["kitchen"]["more"],
            ui_copy::MORE,
            "the ticket menu summary"
        );
        assert!(l.get("total").is_none(), "the kitchen labels name no money");
        assert_eq!(cashier_labels()["total"], ui_copy::TOTAL);
        let c = catalogue(&[ErrorCode::OrderAlreadyPaid, ErrorCode::BillExpired]);
        let paid = c["ORDER_ALREADY_PAID"]["message"]
            .as_str()
            .unwrap_or_default();
        assert!(paid.starts_with("Tagihan {kode} sudah lunas"), "{paid}");
        assert!(
            c["BILL_EXPIRED"]["message"]
                .as_str()
                .unwrap_or_default()
                .contains("{jam}")
        );
    }
}
