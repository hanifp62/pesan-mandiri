//! S0 Masuk Staf (BUILD_SPEC 10.2 S0, 4.7; 03 S0 as corrected by 10.0): "Kode staf" plus PIN,
//! never a staff name; an outlet select (several active outlets) or a hidden `outlet_slug`
//! (`?outlet=`); the double-submit pre-session for the form fallback that works without
//! JavaScript; the `next` allowlist (06 SEC-50); the demo accounts only in demo mode. Also
//! `GET /staff` (the role home) and the `POST /staff/logout` form, which works from a locked
//! screen (`UnlockableSession`).

use axum::body::{Body, Bytes};
use axum::extract::{FromRequest, Query, State};
use axum::http::{HeaderMap, HeaderValue, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::api::{LoginContext, LoginForm, LoginPageData, LoginRequest, LogoutForm};
use pos_core::auth::{
    self, AnyStaff, KnownDevice, PreSession, RequireRole, UnlockableSession, is_safe_next,
};
use pos_core::http::{ClientIp, StaffForm};
use pos_core::services;
use pos_core::{AppError, AppState, ErrorCode, Role};
use pos_ui::components::{
    ChipKind, FieldExtras, FieldKind, FieldSpec, SelectOption, SelectSpec, banner, demo_panel,
    pin_pad_for, select_field, text_field_with,
};
use pos_ui::copy as ui_copy;
use pos_ui::icons::{Icon, IconSize, IconWeight};
use pos_ui::layout::{PageMeta, PermissionsSet, StaffNav, bare_shell_on, logo_mark};
use pos_ui::{Surface, Theme};
use serde::Deserialize;

use crate::common::{
    icon_templates, staff_asset, staff_error_page, staff_headers, staff_page_with_status,
};
use crate::copy;

/// The id of the login form's error banner (`#lg-error`), which the fields it names point at
/// with `aria-describedby` (login.js uses the same id).
const LOGIN_ERROR_ID: &str = "lg-error";

/// `GET /staff`: 303 to the role home (`/staff/kasir` or `/staff/antrean`); without a session
/// the extractor answers 303 to the login page.
pub(crate) async fn staff_home(who: RequireRole<AnyStaff>) -> Response {
    see_other(auth::role_home(who.role))
}

/// Query of `GET /staff/login`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct LoginQuery {
    outlet: Option<String>,
    next: Option<String>,
}

/// `next` after one percent-decode, accepted only on the `/staff` allowlist (06 SEC-50) and
/// never the login or logout path itself.
pub(crate) fn accepted_next(next: Option<&str>) -> Option<&str> {
    next.filter(|n| {
        is_safe_next(n) && !n.starts_with("/staff/login") && !n.starts_with("/staff/logout")
    })
}

/// Whether a role may open `next`: the six staff areas follow `StaffNav::allowed_for`; any
/// other `/staff` path is only accepted as `/staff` itself (which goes to the role home).
pub(crate) fn next_allowed_for(next: &str, role: Role) -> bool {
    let path = next.strip_suffix('/').unwrap_or(next);
    if path == "/staff" {
        return true;
    }
    StaffNav::ALL
        .into_iter()
        .find(|area| {
            path == area.href()
                || path
                    .strip_prefix(area.href())
                    .is_some_and(|rest| rest.starts_with('/'))
        })
        .is_some_and(|area| area.allowed_for(role))
}

/// Where a successful login goes: an accepted and permitted `next`, else the role home.
fn login_target(next: Option<&str>, role: Role) -> String {
    match accepted_next(next) {
        Some(n) if next_allowed_for(n, role) => n.to_owned(),
        _ => auth::role_home(role).to_owned(),
    }
}

/// `GET /staff/login?outlet=&next=` (S0): sets the pre-session cookie and renders the form.
pub(crate) async fn login_page(
    State(s): State<AppState>,
    query: Result<Query<LoginQuery>, axum::extract::rejection::QueryRejection>,
) -> Response {
    let Query(query) = query.unwrap_or_default();
    let slug = query
        .outlet
        .as_deref()
        .filter(|s| pos_core::config::is_valid_slug(s));
    let data = match page_data(&s, slug).await {
        Ok(d) => d,
        Err(e) => return staff_error_page(e),
    };
    // a known `?outlet=` renders as a hidden input; an unknown one is ignored (page_data)
    let hidden = slug.filter(|_| data.outlet.is_some() && data.outlets.is_empty());
    let view = LoginView {
        data: &data,
        next: accepted_next(query.next.as_deref()),
        staff_code: "",
        outlet_value: hidden,
        hidden_outlet: hidden,
        error: None,
        server_now: s.now_ms(),
    };
    render_with_pre_session(&s, &view, StatusCode::OK)
}

/// The login page data for `?outlet=`; an unknown outlet falls back to the page without one.
async fn page_data(s: &AppState, slug: Option<&str>) -> Result<LoginPageData, AppError> {
    match services::auth::login_page_data(s, slug).await {
        Ok(d) => Ok(d),
        Err(e) if slug.is_some() && e.error_code() == ErrorCode::OutletNotFound => {
            services::auth::login_page_data(s, None).await
        }
        Err(e) => Err(e),
    }
}

/// Renders the form with a fresh pre-session value (cookie and `_csrf`).
fn render_with_pre_session(s: &AppState, view: &LoginView<'_>, status: StatusCode) -> Response {
    let (token, cookie) = match PreSession::issue(&s.config) {
        Ok(v) => v,
        Err(e) => return staff_error_page(e),
    };
    let markup = login_markup(s, view, &token);
    let mut res = staff_page_with_status(status, markup, PermissionsSet::Default);
    res.headers_mut().append(header::SET_COOKIE, cookie);
    res
}

/// `POST /staff/login` (form fallback without JavaScript, 4.7): the pre-session `_csrf` first
/// (403 CSRF_REJECTED, the form is shown again), then the login service; success answers 303 to
/// the accepted `next` or the role home with the session and known-device cookies; 401, 422,
/// 423 and 429 re-render the form with the catalogue copy and the code kept (the PIN never).
pub(crate) async fn login_form(
    State(s): State<AppState>,
    pre: PreSession,
    ClientIp(client_ip): ClientIp,
    known_device: Option<KnownDevice>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let form = match read_login_form(&headers, &pre, body).await {
        Ok(f) => f,
        Err(e) => return form_error(&s, None, &e).await,
    };
    let outlet_slug = form
        .outlet_slug
        .clone()
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty());
    let ctx = LoginContext {
        client_ip,
        known_device,
        user_agent_class: auth::user_agent_class(&headers),
    };
    let req = LoginRequest {
        staff_code: form.staff_code.clone(),
        outlet_slug: outlet_slug.clone(),
        pin: form.pin.clone(),
    };
    match services::auth::login(&s, req, ctx).await {
        Ok(outcome) => {
            let target = login_target(form.next.as_deref(), outcome.response.staff.role);
            let mut res = see_other(&target);
            let h = res.headers_mut();
            h.append(
                header::SET_COOKIE,
                auth::session_cookie(&s.config, &outcome.session_token),
            );
            if let Some(device) = &outcome.known_device_token {
                h.append(
                    header::SET_COOKIE,
                    auth::known_device_cookie(&s.config, device),
                );
            }
            h.append(header::SET_COOKIE, auth::pre_session_cookie(&s.config, ""));
            res
        }
        Err(e) => {
            let kept = KeptForm {
                staff_code: form.staff_code.trim().to_ascii_uppercase(),
                outlet_slug,
                next: form.next.clone(),
            };
            form_error(&s, Some(&kept), &e).await
        }
    }
}

/// The values a failed form post shows again (never the PIN).
struct KeptForm {
    staff_code: String,
    outlet_slug: Option<String>,
    next: Option<String>,
}

/// Re-renders the login form with an error and the error's status.
async fn form_error(s: &AppState, kept: Option<&KeptForm>, error: &AppError) -> Response {
    let data = match page_data(s, None).await {
        Ok(d) => d,
        Err(e) => return staff_error_page(e),
    };
    let outlet_value = kept.and_then(|k| k.outlet_slug.as_deref());
    let view = LoginView {
        data: &data,
        next: accepted_next(kept.and_then(|k| k.next.as_deref())),
        staff_code: kept.map_or("", |k| k.staff_code.as_str()),
        outlet_value,
        hidden_outlet: None,
        error: Some(error),
        server_now: s.now_ms(),
    };
    let mut res = render_with_pre_session(s, &view, error.error_code().status());
    // every 429 and 503 carries Retry-After (4.5), the re-rendered form as much as the JSON body
    if let Some(secs) = error.retry_after_s()
        && let Ok(value) = HeaderValue::from_str(&secs.to_string())
    {
        res.headers_mut().insert(header::RETRY_AFTER, value);
    }
    res
}

/// `application/x-www-form-urlencoded` only (415); `_csrf` against the pre-session cookie first
/// (403, whatever else the body holds), then the whole form (400, never serde's text).
async fn read_login_form(
    headers: &HeaderMap,
    pre: &PreSession,
    body: Bytes,
) -> Result<LoginForm, AppError> {
    const URLENCODED: &str = "application/x-www-form-urlencoded";
    #[derive(Deserialize)]
    struct Probe {
        #[serde(rename = "_csrf", default)]
        csrf: String,
    }
    let urlencoded = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(';').next())
        .is_some_and(|m| m.trim().eq_ignore_ascii_case(URLENCODED));
    if !urlencoded {
        return Err(AppError::coded(ErrorCode::UnsupportedMediaType));
    }
    let replay = || {
        Request::post("/staff/login")
            .header(header::CONTENT_TYPE, URLENCODED)
            .body(Body::from(body.clone()))
            .map_err(|_| AppError::internal("login form replay"))
    };
    let axum::Form(probe) = axum::Form::<Probe>::from_request(replay()?, &())
        .await
        .map_err(|_| AppError::coded(ErrorCode::InvalidRequest))?;
    if let Err(e) = pre.verify(&probe.csrf) {
        tracing::warn!(
            security = true,
            event = "csrf_rejected",
            check = "login_form",
            "login _csrf missing or wrong"
        );
        return Err(e);
    }
    let axum::Form(form) = axum::Form::<LoginForm>::from_request(replay()?, &())
        .await
        .map_err(|_| AppError::coded(ErrorCode::InvalidRequest))?;
    pre.verify(&form._csrf)?;
    Ok(form)
}

/// `POST /staff/logout` (`UnlockableSession` + `StaffForm<LogoutForm>`): ends the session, also
/// from a locked screen; 303 to the login page with the session cookie expired and
/// `Clear-Site-Data: "cache"`. A missing or wrong `_csrf` is the 403 staff page.
pub(crate) async fn logout_form(
    State(s): State<AppState>,
    who: UnlockableSession,
    form: Result<StaffForm<LogoutForm>, AppError>,
) -> Response {
    if let Err(e) = form {
        return staff_error_page(e);
    }
    if let Err(e) = services::auth::logout(&s, &who).await {
        return staff_error_page(e);
    }
    let mut res = see_other("/staff/login");
    let h = res.headers_mut();
    h.append(header::SET_COOKIE, auth::clear_session_cookie(&s.config));
    h.insert("clear-site-data", HeaderValue::from_static("\"cache\""));
    res
}

/// A `303 See Other` with `no-store`.
pub(crate) fn see_other(location: &str) -> Response {
    let mut res = StatusCode::SEE_OTHER.into_response();
    if let Ok(v) = HeaderValue::from_str(location) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    staff_headers(&mut res);
    res
}

/// What the login page renders.
struct LoginView<'a> {
    data: &'a LoginPageData,
    next: Option<&'a str>,
    staff_code: &'a str,
    /// Selected outlet in the select, or the hidden value.
    outlet_value: Option<&'a str>,
    /// `?outlet=`: rendered as a hidden `outlet_slug`.
    hidden_outlet: Option<&'a str>,
    error: Option<&'a AppError>,
    server_now: i64,
}

/// The message of a field of a VALIDATION_FAILED error.
fn field_error<'e>(error: Option<&'e AppError>, field: &str) -> Option<&'e str> {
    match error {
        Some(AppError::Validation(fields)) => fields
            .iter()
            .find(|f| f.field == field)
            .map(|f| f.message.as_str()),
        _ => None,
    }
}

fn login_markup(s: &AppState, view: &LoginView<'_>, csrf: &str) -> Markup {
    let outlet_name = view.data.outlet.as_ref().map(|o| o.display_name.as_str());
    let title = format!(
        "{} \u{b7} {}",
        copy::LOGIN_TITLE,
        outlet_name.unwrap_or(copy::PRODUCT_NAME)
    );
    let styles = [staff_asset(s, "staff.css")];
    let scripts = [staff_asset(s, "js/login.js")];
    let meta = PageMeta::new(&title)
        .with_styles(&styles)
        .with_scripts(&scripts)
        .with_surface(Surface::Staff)
        .with_theme(Theme::Light)
        .with_body_class("lg-body");
    let select_outlets = !view.data.outlets.is_empty();
    let outlet_error = field_error(view.error, "outlet_slug");
    let pin_error = field_error(view.error, "pin");
    let banner_error = view.error.filter(|e| !matches!(e, AppError::Validation(_)));
    // The banner names a field: that field says so too, so the error is read with it (UX-16,
    // the no-JavaScript twin of login.js `markInvalid`).
    let (code_invalid, pin_invalid) = match banner_error.map(AppError::error_code) {
        Some(ErrorCode::StaffLocked) => (true, false),
        Some(ErrorCode::PinInvalid) => (false, true),
        Some(ErrorCode::LoginFailed) => (true, true),
        _ => (false, false),
    };
    let banner_ref = |invalid: bool| invalid.then_some(LOGIN_ERROR_ID);
    let options: Vec<SelectOption<'_>> = view
        .data
        .outlets
        .iter()
        .map(|o| SelectOption {
            value: o.slug.as_str(),
            label: o.display_name.as_str(),
            disabled: false,
        })
        .collect();
    let code = FieldSpec {
        id: "lg-code",
        name: "staff_code",
        label: copy::STAFF_CODE,
        value: (!view.staff_code.is_empty()).then_some(view.staff_code),
        help: Some(copy::STAFF_CODE_HELP),
        required: true,
        maxlength: Some(12),
        autocomplete: Some("username"),
        ..FieldSpec::default()
    };
    let pin = FieldSpec {
        id: "lg-pin",
        name: "pin",
        label: ui_copy::PIN_LABEL,
        kind: FieldKind::Pin,
        error: pin_error,
        required: true,
        maxlength: Some(6),
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    };
    let body = html! {
        div class="bare-card lg-card stack stack-lg" {
            div class="lg-brand" {
                (logo_mark(None))
                div {
                    p class="lg-outlet" { (outlet_name.unwrap_or(copy::PRODUCT_NAME)) }
                    h1 class="text-heading-lg" { (copy::LOGIN_TITLE) }
                }
            }
            div class="stack stack-sm" id=(LOGIN_ERROR_ID) data-login-error {
                @if let Some(e) = banner_error {
                    @let message = e.message();
                    @let (first, rest) = ui_copy::split_message(&message);
                    (banner(ChipKind::Danger, if e.error_code() == ErrorCode::StaffLocked { Icon::LockKey } else { Icon::WarningCircle },
                        first, (!rest.is_empty()).then_some(rest), None))
                    @if e.error_code() == ErrorCode::StaffLocked {
                        p class="text-caption text-muted" { (copy::LOCK_HELP) }
                    }
                }
            }
            form class="stack lg-form" id="lg-form" method="post" action="/staff/login" novalidate
                data-login-form data-server-now=(view.server_now) {
                input type="hidden" name="_csrf" value=(csrf);
                @if let Some(next) = view.next {
                    input type="hidden" name="next" value=(next);
                }
                @if select_outlets {
                    (select_field(&SelectSpec {
                        id: "lg-outlet",
                        name: "outlet_slug",
                        label: copy::OUTLET,
                        options: &options,
                        selected: view.outlet_value,
                        placeholder: Some(copy::OUTLET_PLACEHOLDER),
                        error: outlet_error,
                        required: true,
                        autofocus: true,
                        ..SelectSpec::default()
                    }))
                } @else if let Some(slug) = view.hidden_outlet {
                    input type="hidden" name="outlet_slug" value=(slug);
                }
                (text_field_with(&code, &FieldExtras {
                    autocapitalize: Some("characters"),
                    autofocus: !select_outlets,
                    enterkeyhint: Some("next"),
                    invalid: code_invalid,
                    described_by: banner_ref(code_invalid),
                    ..FieldExtras::default()
                }))
                (text_field_with(&pin, &FieldExtras {
                    invalid: pin_invalid,
                    described_by: banner_ref(pin_invalid),
                    ..FieldExtras::default()
                }))
                (pin_pad_for("lg-pin", ui_copy::PIN_SUBMIT))
                p class="field-help lg-submit-hint" id="lg-submit-hint" hidden { (copy::LOGIN_SUBMIT_HINT) }
            }
            @if !view.data.demo_accounts.is_empty() {
                (demo_panel(html! { p { (copy::demo_accounts_line(&view.data.demo_accounts)) } }))
            }
        }
        (icon_templates(&[
            ("warning-circle", Icon::WarningCircle, IconWeight::Regular, IconSize::Md),
            ("lock", Icon::LockKey, IconWeight::Regular, IconSize::Md),
        ]))
    };
    bare_shell_on(Surface::Staff, &meta, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_follows_the_allowlist() {
        assert_eq!(accepted_next(Some("/staff/kasir")), Some("/staff/kasir"));
        assert_eq!(accepted_next(Some("/staff")), Some("/staff"));
        for bad in [
            "https://evil.example/staff",
            "//evil.example",
            "/staff/../admin",
            "/staff/Kasir",
            "/staff/kasir?tab=x",
            "/staff/login",
            "/staff/logout",
            "/stafff",
        ] {
            assert_eq!(accepted_next(Some(bad)), None, "{bad}");
        }
        assert_eq!(accepted_next(None), None);
    }

    #[test]
    fn next_respects_the_role() {
        assert!(next_allowed_for("/staff/kasir", Role::Cashier));
        assert!(!next_allowed_for("/staff/kasir", Role::Kitchen));
        assert!(next_allowed_for("/staff/antrean", Role::Kitchen));
        assert!(!next_allowed_for("/staff/laporan", Role::Cashier));
        assert!(next_allowed_for("/staff/laporan", Role::Manager));
        assert!(next_allowed_for("/staff/menu/baru", Role::Owner));
        assert!(!next_allowed_for("/staff/orders/x", Role::Owner));
        assert_eq!(
            login_target(Some("/staff/kasir"), Role::Kitchen),
            "/staff/antrean"
        );
        assert_eq!(
            login_target(Some("/staff/antrean"), Role::Cashier),
            "/staff/antrean"
        );
        assert_eq!(login_target(None, Role::Owner), "/staff/kasir");
    }
}
