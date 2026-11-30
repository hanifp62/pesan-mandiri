//! `/api/admin/**` (BUILD_SPEC 5.5): thin JSON handlers over `pos_core::services`. The role
//! extractor is always first, so a missing session or role answers 401 or 403 before any path,
//! query or body is read (06 SEC-36); unsafe methods need `X-CSRF-Token` (checked by the session
//! extractor); bodies are read with `ApiJson` (415, 400 without serde text) or, for the void,
//! `IdempotentJson` (`orders.void:{order}`, 4.6, with a digest that leaves the owner PIN out).

use axum::Router;
use axum::extract::multipart::{Multipart, MultipartError};
use axum::extract::{DefaultBodyLimit, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, patch, post, put};
use pos_core::auth::{KnownDevice, ManagerOps, OwnerOnly, RequireRole, user_agent_class};
use pos_core::http::{ApiJson, ClientIp, IdempotentJson, json_response};
use pos_core::services::{admin_menu, admin_staff, admin_tables, refunds, reports, settings};
use pos_core::{
    AppError, AppState, CategoryId, CategoryInput, ErrorCode, LoginContext, MarkRefundedRequest,
    MenuItemId, MenuItemInput, MenuItemPatch, OptionGroupId, OptionGroupInput, OutletSettingsPatch,
    PauseRequest, PaymentId, PinResetRequest, RevokeAllRequest, SortInput, StaffId, StaffInput,
    StaffPatch, TableId, TableInput, TablePatch, TableRangeInput, VoidRequest,
};
use serde::Deserialize;

use crate::page::Id;

type M = RequireRole<ManagerOps>;
type O = RequireRole<OwnerOnly>;

/// The `/api/admin/**` routes; the photo route gets `photo_limit` instead of the 64 KiB
/// default (2.10).
pub(crate) fn routes(photo_limit: usize) -> Router<AppState> {
    Router::new()
        .route(
            "/api/admin/categories",
            get(list_categories).post(create_category),
        )
        .route("/api/admin/categories/sort", post(sort_categories))
        .route(
            "/api/admin/categories/{id}",
            patch(update_category).delete(archive_category),
        )
        .route("/api/admin/categories/{id}/items/sort", post(sort_items))
        .route("/api/admin/menu-items", get(list_items).post(create_item))
        .route(
            "/api/admin/menu-items/{id}",
            get(get_item).patch(patch_item),
        )
        .route("/api/admin/menu-items/{id}/archive", post(archive_item))
        .route("/api/admin/menu-items/{id}/restore", post(restore_item))
        .route(
            "/api/admin/menu-items/{id}/photo",
            post(upload_photo)
                .delete(delete_photo)
                .layer(DefaultBodyLimit::max(photo_limit)),
        )
        .route(
            "/api/admin/option-groups",
            get(list_groups).post(create_group),
        )
        .route(
            "/api/admin/option-groups/{id}",
            put(replace_group).delete(archive_group),
        )
        .route("/api/admin/tables", get(list_tables).post(create_table))
        .route("/api/admin/tables/bulk", post(bulk_tables))
        .route("/api/admin/tables/{id}", patch(update_table))
        .route(
            "/api/admin/tables/{id}/regenerate-token",
            post(regenerate_token),
        )
        .route("/api/admin/outlet", get(get_outlet).patch(patch_outlet))
        .route("/api/admin/outlet/pause", post(pause))
        .route("/api/admin/tv/test-voice", post(tv_test))
        .route("/api/admin/reports/daily", get(daily_report))
        .route("/api/admin/reports/daily/orders", get(daily_orders))
        .route("/api/admin/orders/{id}/void", post(void_order))
        .route("/api/admin/approvers", get(approvers))
        .route("/api/admin/refunds", get(refunds_list))
        .route(
            "/api/admin/payments/{id}/mark-refunded",
            post(mark_refunded),
        )
        .route("/api/admin/staff", get(list_staff).post(create_staff))
        .route("/api/admin/staff/{id}", patch(patch_staff))
        .route("/api/admin/staff/{id}/reset-pin", post(reset_pin))
        .route("/api/admin/staff/{id}/unlock", post(unlock_staff))
        .route("/api/admin/sessions/revoke-all", post(revoke_all))
}

type ApiResult = Result<Response, AppError>;

fn ok<T: serde::Serialize>(body: &T) -> ApiResult {
    Ok(json_response(StatusCode::OK, body))
}

fn created<T: serde::Serialize>(body: &T) -> ApiResult {
    Ok(json_response(StatusCode::CREATED, body))
}

fn no_content() -> ApiResult {
    let mut res = StatusCode::NO_CONTENT.into_response();
    crate::page::private_headers(res.headers_mut());
    Ok(res)
}

/// The step-up context of 4.7 (client address, known-device cookie, user agent class).
fn login_context(ip: ClientIp, known: Option<KnownDevice>, headers: &HeaderMap) -> LoginContext {
    LoginContext {
        client_ip: ip.0,
        known_device: known,
        user_agent_class: user_agent_class(headers),
    }
}

// ---------------------------------------------------------------- categories

async fn list_categories(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&admin_menu::list_categories(&s, &who).await?)
}

async fn create_category(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<CategoryInput>,
) -> ApiResult {
    created(&admin_menu::create_category(&s, &who, req).await?)
}

async fn update_category(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<CategoryId>,
    ApiJson(req): ApiJson<CategoryInput>,
) -> ApiResult {
    ok(&admin_menu::update_category(&s, &who, &id, req).await?)
}

async fn archive_category(who: M, State(s): State<AppState>, Id(id): Id<CategoryId>) -> ApiResult {
    admin_menu::archive_category(&s, &who, &id).await?;
    no_content()
}

async fn sort_categories(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<SortInput>,
) -> ApiResult {
    admin_menu::sort_categories(&s, &who, req).await?;
    no_content()
}

async fn sort_items(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<CategoryId>,
    ApiJson(req): ApiJson<SortInput>,
) -> ApiResult {
    admin_menu::sort_menu_items(&s, &who, &id, req).await?;
    no_content()
}

// ---------------------------------------------------------------- menu items

async fn list_items(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&admin_menu::list_menu_items(&s, &who).await?)
}

async fn create_item(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<MenuItemInput>,
) -> ApiResult {
    created(&admin_menu::create_menu_item(&s, &who, req).await?)
}

async fn get_item(who: M, State(s): State<AppState>, Id(id): Id<MenuItemId>) -> ApiResult {
    ok(&admin_menu::get_menu_item(&s, &who, &id).await?)
}

async fn patch_item(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<MenuItemId>,
    ApiJson(req): ApiJson<MenuItemPatch>,
) -> ApiResult {
    ok(&admin_menu::patch_menu_item(&s, &who, &id, req).await?)
}

async fn archive_item(who: M, State(s): State<AppState>, Id(id): Id<MenuItemId>) -> ApiResult {
    ok(&admin_menu::archive_menu_item(&s, &who, &id).await?)
}

async fn restore_item(who: M, State(s): State<AppState>, Id(id): Id<MenuItemId>) -> ApiResult {
    ok(&admin_menu::restore_menu_item(&s, &who, &id).await?)
}

fn multipart_error(e: &MultipartError) -> AppError {
    if e.status() == StatusCode::PAYLOAD_TOO_LARGE {
        AppError::coded(ErrorCode::UploadTooLarge)
    } else {
        AppError::coded(ErrorCode::InvalidRequest)
    }
}

fn photo_field_error() -> AppError {
    AppError::field("photo", "invalid", pos_core::text::PHOTO_FIELD_MSG)
}

/// `POST /api/admin/menu-items/{id}/photo` (5.9): `multipart/form-data` with exactly one file
/// field `photo` (a `_csrf` text part, as the no-JS form sends, is ignored); at most 3 MB
/// (413 UPLOAD_TOO_LARGE); the upload service checks the magic bytes and re-encodes.
async fn upload_photo(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<MenuItemId>,
    headers: HeaderMap,
    form: Result<Multipart, axum::extract::multipart::MultipartRejection>,
) -> ApiResult {
    let is_multipart = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case("multipart/form-data"));
    if !is_multipart {
        return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
    }
    let mut form = form.map_err(|_| AppError::coded(ErrorCode::InvalidRequest))?;
    let mut photo: Option<Vec<u8>> = None;
    while let Some(mut field) = form.next_field().await.map_err(|e| multipart_error(&e))? {
        match field.name() {
            Some("_csrf") if field.file_name().is_none() => continue,
            Some("photo") if photo.is_none() => {
                let mut bytes = Vec::new();
                while let Some(chunk) = field.chunk().await.map_err(|e| multipart_error(&e))? {
                    if bytes.len() + chunk.len() > pos_core::domain::limits::PHOTO_MAX_BYTES {
                        return Err(AppError::coded(ErrorCode::UploadTooLarge));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                photo = Some(bytes);
            }
            _ => return Err(photo_field_error()),
        }
    }
    let bytes = photo
        .filter(|b| !b.is_empty())
        .ok_or_else(photo_field_error)?;
    ok(&admin_menu::upload_menu_photo(&s, &who, &id, bytes.into()).await?)
}

async fn delete_photo(who: M, State(s): State<AppState>, Id(id): Id<MenuItemId>) -> ApiResult {
    ok(&admin_menu::delete_menu_photo(&s, &who, &id).await?)
}

// ---------------------------------------------------------------- option groups

async fn list_groups(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&admin_menu::list_option_groups(&s, &who).await?)
}

async fn create_group(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<OptionGroupInput>,
) -> ApiResult {
    created(&admin_menu::create_option_group(&s, &who, req).await?)
}

async fn replace_group(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<OptionGroupId>,
    ApiJson(req): ApiJson<OptionGroupInput>,
) -> ApiResult {
    ok(&admin_menu::replace_option_group(&s, &who, &id, req).await?)
}

async fn archive_group(who: M, State(s): State<AppState>, Id(id): Id<OptionGroupId>) -> ApiResult {
    admin_menu::archive_option_group(&s, &who, &id).await?;
    no_content()
}

// ---------------------------------------------------------------- tables

async fn list_tables(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&admin_tables::list_tables(&s, &who).await?)
}

async fn create_table(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<TableInput>,
) -> ApiResult {
    created(&admin_tables::create_table(&s, &who, req).await?)
}

async fn bulk_tables(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<TableRangeInput>,
) -> ApiResult {
    created(&admin_tables::create_table_range(&s, &who, req).await?)
}

async fn update_table(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<TableId>,
    ApiJson(req): ApiJson<TablePatch>,
) -> ApiResult {
    ok(&admin_tables::update_table(&s, &who, &id, req).await?)
}

async fn regenerate_token(who: M, State(s): State<AppState>, Id(id): Id<TableId>) -> ApiResult {
    ok(&admin_tables::regenerate_table_token(&s, &who, &id).await?)
}

// ---------------------------------------------------------------- outlet settings

async fn get_outlet(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&settings::outlet_settings(&s, &who).await?)
}

async fn patch_outlet(
    who: O,
    State(s): State<AppState>,
    ip: ClientIp,
    known: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<OutletSettingsPatch>,
) -> ApiResult {
    let ctx = login_context(ip, known, &headers);
    ok(&settings::patch_outlet_settings(&s, &who, req, ctx).await?)
}

async fn pause(
    who: M,
    State(s): State<AppState>,
    ApiJson(req): ApiJson<PauseRequest>,
) -> ApiResult {
    ok(&settings::set_ordering_pause(&s, &who, req).await?)
}

async fn tv_test(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&settings::tv_test_voice(&s, &who).await?)
}

// ---------------------------------------------------------------- reports, void, refunds

/// `?date=YYYY-MM-DD` (a missing date is invalid: 422 REPORT_DATE_INVALID).
#[derive(Debug, Default, Deserialize)]
struct DateQuery {
    #[serde(default)]
    date: Option<String>,
}

fn date_of(q: Result<Query<DateQuery>, axum::extract::rejection::QueryRejection>) -> String {
    q.ok().and_then(|Query(q)| q.date).unwrap_or_default()
}

async fn daily_report(
    who: M,
    State(s): State<AppState>,
    q: Result<Query<DateQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult {
    ok(&reports::daily_report(&s, &who, &date_of(q)).await?)
}

async fn daily_orders(
    who: M,
    State(s): State<AppState>,
    q: Result<Query<DateQuery>, axum::extract::rejection::QueryRejection>,
) -> ApiResult {
    ok(&reports::daily_orders(&s, &who, &date_of(q)).await?)
}

async fn void_order(
    who: M,
    State(s): State<AppState>,
    Id(order): Id<pos_core::OrderId>,
    ip: ClientIp,
    known: Option<KnownDevice>,
    headers: HeaderMap,
    body: IdempotentJson<VoidRequest>,
) -> ApiResult {
    // the extractor's digest already leaves the owner PIN out of the body
    // (`http::request_hash_without_pin`, D24, 06 SEC-38)
    let (idem, req) = body.into_parts();
    let ctx = login_context(ip, known, &headers);
    Ok(refunds::void_order(&s, &who, &order, req, ctx, &idem)
        .await?
        .into_response())
}

async fn approvers(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&refunds::void_approvers(&s, &who).await?)
}

async fn refunds_list(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&refunds::refunds_needed(&s, &who).await?)
}

async fn mark_refunded(
    who: O,
    State(s): State<AppState>,
    Id(payment): Id<PaymentId>,
    ApiJson(req): ApiJson<MarkRefundedRequest>,
) -> ApiResult {
    ok(&refunds::mark_refunded(&s, &who, &payment, req).await?)
}

// ---------------------------------------------------------------- staff and sessions

async fn list_staff(who: M, State(s): State<AppState>) -> ApiResult {
    ok(&admin_staff::list_staff(&s, &who).await?)
}

async fn create_staff(
    who: M,
    State(s): State<AppState>,
    ip: ClientIp,
    known: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<StaffInput>,
) -> ApiResult {
    let ctx = login_context(ip, known, &headers);
    created(&admin_staff::create_staff(&s, &who, req, ctx).await?)
}

async fn patch_staff(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<StaffId>,
    ip: ClientIp,
    known: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<StaffPatch>,
) -> ApiResult {
    let ctx = login_context(ip, known, &headers);
    ok(&admin_staff::patch_staff(&s, &who, &id, req, ctx).await?)
}

async fn reset_pin(
    who: M,
    State(s): State<AppState>,
    Id(id): Id<StaffId>,
    ApiJson(req): ApiJson<PinResetRequest>,
) -> ApiResult {
    ok(&admin_staff::reset_staff_pin(&s, &who, &id, req).await?)
}

async fn unlock_staff(who: M, State(s): State<AppState>, Id(id): Id<StaffId>) -> ApiResult {
    ok(&admin_staff::unlock_staff(&s, &who, &id).await?)
}

async fn revoke_all(
    who: O,
    State(s): State<AppState>,
    ip: ClientIp,
    known: Option<KnownDevice>,
    headers: HeaderMap,
    ApiJson(req): ApiJson<RevokeAllRequest>,
) -> ApiResult {
    let ctx = login_context(ip, known, &headers);
    pos_core::services::auth::revoke_all_sessions(&s, &who, req, ctx).await?;
    no_content()
}
