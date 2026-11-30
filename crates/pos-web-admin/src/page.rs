//! Shared page plumbing of the admin surface: the role extractors that answer page routes with
//! HTML, the staff shell wrapper with the 8.G page headers, redirect-after-post, and the field
//! and banner errors of a re-rendered form (BUILD_SPEC 5.1, DESIGN 7.7).

use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::{ManagerOps, RequireRole, RoleSet, StaffSession};
use pos_core::{
    AppError, AppState, CategoryId, ErrorCode, MenuItemId, OptionGroupId, OrderId, PaymentId,
    StaffBrief, StaffId, StaffSummary, TableId,
};
use pos_ui::assets::asset_url;
use pos_ui::components::{ButtonKind, ButtonSize, ChipKind, banner, link_button};
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use pos_ui::layout::{PageMeta, PermissionsSet, StaffShellNav, page_response, staff_shell};
use pos_ui::theme::{COOKIE_ADMIN, Theme, theme_from_headers};
use pos_ui::{PageError, StaffNav, Surface};

use crate::SURFACE;

/// `X-Robots-Tag` of staff pages (8.G).
pub(crate) const ROBOTS: &str = "noindex, nofollow";

/// The staff 403 page (C-20) for a role that may not open the page: `details.permission` is
/// the 06 2.6 permission of the path (`pos_core::auth::route_permission`, the same name
/// `RequireRole` puts in its JSON 403), so `pos_ui::copy::action_label` names the action.
pub(crate) fn forbidden_page(path: &str) -> Response {
    let mut error = AppError::coded(ErrorCode::Forbidden);
    if let Some(permission) = pos_core::auth::route_permission(path) {
        error = error.with_details(serde_json::json!({ "permission": permission }));
    }
    PageError::from(error.for_staff())
        .on(Surface::Staff)
        .into_response()
}

/// `RequireRole<R>` for page routes: the same check, before any body is read (06 SEC-36), but a
/// 403 renders the staff error page instead of the JSON body; 401-class answers stay pos-core's
/// `303` to `/staff/login?next=...`.
pub(crate) struct PageRole<R: RoleSet>(pub StaffSession, std::marker::PhantomData<R>);

impl<R: RoleSet> std::ops::Deref for PageRole<R> {
    type Target = StaffSession;
    fn deref(&self) -> &StaffSession {
        &self.0
    }
}

impl<R: RoleSet> FromRequestParts<AppState> for PageRole<R> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        match RequireRole::<R>::from_request_parts(parts, state).await {
            Ok(r) => Ok(Self(r.into_session(), std::marker::PhantomData)),
            Err(res) if res.status() == StatusCode::FORBIDDEN => {
                Err(forbidden_page(parts.uri.path()))
            }
            Err(res) => Err(res),
        }
    }
}

/// Owner or manager page (BUILD_SPEC 5.5 "M"; every admin page route).
pub(crate) type Manager = PageRole<ManagerOps>;

/// A path id that must be a canonical lowercase UUID (5.1): anything else is a 404 before any
/// query, as a staff page on page routes and as JSON on `/api/**`.
pub(crate) struct Id<T>(pub T);

/// Id newtypes accepted by [`Id`].
pub(crate) trait ParseId: Sized {
    /// `T::parse`.
    fn parse_id(raw: &str) -> Option<Self>;
}

macro_rules! parse_id {
    ($($t:ty),*) => {$(
        impl ParseId for $t {
            fn parse_id(raw: &str) -> Option<Self> {
                <$t>::parse(raw)
            }
        }
    )*};
}
parse_id!(
    MenuItemId,
    CategoryId,
    OptionGroupId,
    TableId,
    OrderId,
    PaymentId,
    StaffId
);

/// The 404 of a malformed or unknown id (JSON on `/api/**`, the staff page elsewhere).
pub(crate) fn not_found(path: &str) -> Response {
    let error = AppError::coded(ErrorCode::NotFound);
    if path.starts_with("/api/") {
        error.into_response()
    } else {
        PageError::from(error).on(Surface::Staff).into_response()
    }
}

impl<T: ParseId + Send> FromRequestParts<AppState> for Id<T> {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Response> {
        let path = parts.uri.path().to_owned();
        let Ok(Path(raw)) = Path::<String>::from_request_parts(parts, state).await else {
            return Err(not_found(&path));
        };
        T::parse_id(&raw).map(Self).ok_or_else(|| not_found(&path))
    }
}

/// What a page needs from the session besides its own data: the shell's staff brief and header
/// counts, the admin theme cookie and the asset version.
pub(crate) struct PageCtx {
    /// Who is signed in, with the outlet.
    pub(crate) brief: StaffBrief,
    /// Header badges and the "Pesanan QR Ditutup" chip (absent when it could not be read).
    pub(crate) summary: Option<StaffSummary>,
    /// `pm_theme_admin`, light by default (DESIGN 2.1).
    pub(crate) theme: Theme,
    /// The session's synchronizer token for `_csrf` and `api.js`.
    pub(crate) csrf: String,
    /// The build-wide asset version (9.8).
    pub(crate) version: String,
    /// The session's server clock.
    pub(crate) now: i64,
}

/// One page render: area, `<title>`, optional heading override, entry module and data island.
pub(crate) struct View<'a> {
    /// Navigation area.
    pub(crate) area: StaffNav,
    /// `<title>` before " · {outlet}".
    pub(crate) title: &'a str,
    /// `<h1>` override (defaults to the area title).
    pub(crate) heading: Option<&'a str>,
    /// Entry module under `assets/js/`.
    pub(crate) script: Option<&'a str>,
    /// JSON island `#pm-admin`.
    pub(crate) data: Option<&'a serde_json::Value>,
    /// Status of the response (422 and 409 re-renders).
    pub(crate) status: StatusCode,
}

impl<'a> View<'a> {
    /// A 200 page of `area` titled `title`.
    pub(crate) fn new(area: StaffNav, title: &'a str) -> Self {
        Self {
            area,
            title,
            heading: None,
            script: None,
            data: None,
            status: StatusCode::OK,
        }
    }

    /// Sets the entry module.
    pub(crate) fn script(mut self, path: &'a str) -> Self {
        self.script = Some(path);
        self
    }

    /// Sets the `<h1>`.
    pub(crate) fn heading(mut self, heading: &'a str) -> Self {
        self.heading = Some(heading);
        self
    }

    /// Sets the data island.
    pub(crate) fn data(mut self, data: &'a serde_json::Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Sets the status.
    pub(crate) fn status(mut self, status: StatusCode) -> Self {
        self.status = status;
        self
    }
}

/// A service error on a page: the staff error page in the error's own wording.
pub(crate) fn page_error(e: AppError) -> PageError {
    PageError::from(e).on(Surface::Staff)
}

impl PageCtx {
    /// Reads the brief (`services::auth::me`), the header counts
    /// (`services::cashier::staff_summary`) and the theme cookie.
    pub(crate) async fn load(
        s: &AppState,
        who: &StaffSession,
        headers: &HeaderMap,
    ) -> Result<Self, PageError> {
        let brief = pos_core::services::auth::me(s, who)
            .await
            .map_err(page_error)?;
        let summary = match pos_core::services::cashier::staff_summary(s, who).await {
            Ok(v) => Some(v),
            Err(e) => {
                tracing::warn!(
                    event = "staff_summary_unavailable",
                    code = e.error_code().as_str(),
                    "staff summary unavailable"
                );
                None
            }
        };
        Ok(Self {
            brief,
            summary,
            theme: theme_from_headers(headers, COOKIE_ADMIN, Theme::Light),
            csrf: who.csrf_token.clone(),
            version: s.asset_version().to_owned(),
            now: s.now_ms(),
        })
    }

    /// The outlet's UTC offset (minutes).
    pub(crate) fn offset(&self) -> i32 {
        self.brief.outlet.utc_offset_minutes
    }

    /// `true` when the session is an owner.
    pub(crate) fn is_owner(&self) -> bool {
        self.brief.role == pos_core::Role::Owner
    }

    /// The hidden `_csrf` field of a page form (4.7).
    pub(crate) fn csrf_field(&self) -> Markup {
        html! { input type="hidden" name="_csrf" value=(self.csrf); }
    }

    /// The page inside the staff shell (10.2 S1) with the admin stylesheet, as a response with
    /// the 8.G page headers that belong to the page: `Permissions-Policy` (default set),
    /// `Cache-Control: no-store` (5.1) and `X-Robots-Tag: noindex, nofollow`.
    pub(crate) fn render(&self, view: View<'_>, body: Markup) -> Response {
        let styles = [asset_url(&self.version, SURFACE, "admin.css")];
        let scripts: Vec<String> = view
            .script
            .map(|p| asset_url(&self.version, SURFACE, p))
            .into_iter()
            .collect();
        let title = format!("{} \u{b7} {}", view.title, self.brief.outlet.display_name);
        let mut meta = PageMeta::new(&title)
            .with_theme(self.theme)
            .with_styles(&styles)
            .with_scripts(&scripts)
            .with_csrf(&self.csrf)
            .with_surface(Surface::Staff)
            .with_body_class("adm");
        if let Some(data) = view.data {
            meta = meta.with_data("pm-admin", data);
        }
        let mut nav = match &self.summary {
            Some(sum) => StaffShellNav::new(view.area).with_summary(sum),
            None => StaffShellNav::new(view.area),
        };
        if let Some(h) = view.heading {
            nav = nav.with_heading(h);
        }
        let html = staff_shell(&meta, &self.brief, nav, body);
        let mut res = page_response(html, PermissionsSet::Default);
        *res.status_mut() = view.status;
        private_headers(res.headers_mut());
        res
    }
}

/// `Cache-Control: no-store` and `X-Robots-Tag` on a private response.
pub(crate) fn private_headers(headers: &mut HeaderMap) {
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        HeaderName::from_static("x-robots-tag"),
        HeaderValue::from_static(ROBOTS),
    );
}

/// Redirect-after-post (5.1): `303` to a same-origin path, `no-store`.
pub(crate) fn see_other(location: &str) -> Response {
    let mut res = StatusCode::SEE_OTHER.into_response();
    if let Ok(v) = HeaderValue::from_str(location) {
        res.headers_mut().insert(header::LOCATION, v);
    }
    private_headers(res.headers_mut());
    res
}

/// A page path with a flash key and an optional anchor: `/staff/menu?ok=menu-saved#id`.
pub(crate) fn with_flash(path: &str, key: &str, anchor: Option<&str>) -> String {
    let sep = if path.contains('?') { '&' } else { '?' };
    match anchor {
        Some(a) => format!("{path}{sep}ok={key}#{a}"),
        None => format!("{path}{sep}ok={key}"),
    }
}

/// The errors of a re-rendered form: field messages by form field name, plus a banner for a
/// coded error (conflicts, step-up, taken names). Values the user typed are kept by the page.
#[derive(Debug, Default)]
pub(crate) struct Problems {
    /// `(form field name, message)`.
    pub(crate) fields: Vec<(String, String)>,
    /// A coded error shown above the form.
    pub(crate) banner: Option<AppError>,
    /// HTTP status of the re-render.
    pub(crate) status: Option<StatusCode>,
    /// Which form failed (`intent` and target), so the page opens the right editor.
    pub(crate) scope: String,
}

impl Problems {
    /// Splits a service error: `VALIDATION_FAILED` becomes field messages under the form names
    /// that `map` returns for the service's JSON paths (unknown paths go to the banner), any
    /// other code becomes the banner.
    pub(crate) fn from_error(e: AppError, scope: &str, map: impl Fn(&str) -> String) -> Self {
        let status = e.error_code().status();
        match e {
            AppError::Validation(list) => Self {
                fields: list
                    .into_iter()
                    .map(|f| (map(&f.field), f.message))
                    .collect(),
                banner: None,
                status: Some(status),
                scope: scope.to_owned(),
            },
            other => Self {
                fields: Vec::new(),
                banner: Some(other),
                status: Some(status),
                scope: scope.to_owned(),
            },
        }
    }

    /// One field message (a check the page makes before calling the service, such as an
    /// unreadable number).
    pub(crate) fn field(scope: &str, name: &str, message: &str) -> Self {
        Self {
            fields: vec![(name.to_owned(), message.to_owned())],
            banner: None,
            status: Some(StatusCode::UNPROCESSABLE_ENTITY),
            scope: scope.to_owned(),
        }
    }

    /// The message of form field `name`.
    pub(crate) fn of(&self, name: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, m)| m.as_str())
    }

    /// `true` when the failed form is `scope`.
    pub(crate) fn is(&self, scope: &str) -> bool {
        self.scope == scope
    }

    /// The status of the re-render (200 when nothing failed).
    pub(crate) fn status(&self) -> StatusCode {
        self.status.unwrap_or(StatusCode::OK)
    }
}

/// The error banner of a coded error: the message pos-ui renders for it
/// (`pos_ui::copy::app_error_message`: the error's own wording and details, `{aksi}` of a 403
/// from `details.permission`) split into heading and next step; EDIT_CONFLICT adds "Muat Ulang"
/// (BUILD_SPEC 10.2 S5, S8).
pub(crate) fn error_banner(e: &AppError, reload: &str) -> Markup {
    let message = pos_ui::copy::app_error_message(e);
    let (first, rest) = pos_ui::copy::split_message(&message);
    let action = (e.error_code() == ErrorCode::EditConflict).then(|| {
        link_button(
            pos_ui::copy::RELOAD,
            reload,
            ButtonKind::Secondary,
            ButtonSize::Standard,
        )
    });
    html! {
        div class="adm-alert" data-error-code=(e.error_code().as_str()) {
            (banner(ChipKind::Danger, Icon::WarningCircle, first, (!rest.is_empty()).then_some(rest), action))
        }
    }
}

/// The error summary at the top of a failed form (03 S5.5, form-design): focusable, one link
/// per invalid field; `role="alert"` announces it without JavaScript, the page module moves
/// focus to it.
pub(crate) fn error_summary(heading: &str, items: &[(String, String)]) -> Markup {
    html! {
        div class="banner banner-danger adm-summary" role="alert" tabindex="-1" id="error-summary" data-error-summary {
            (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (heading) }
            div class="banner-body" {
                ul class="adm-summary-list" {
                    @for (id, message) in items {
                        li { a href=(format!("#{id}")) { (message) } }
                    }
                }
            }
        }
    }
}

/// A `?ok=` flash banner from `pos_ui::copy::flash` (an unknown key renders nothing).
pub(crate) fn flash(key: Option<&str>) -> Markup {
    pos_ui::components::flash_banner(key)
}

/// A success banner with the markup of [`flash`] for a fixed admin sentence filled with a
/// number the page read itself ("Terkirim ke 2 layar antrean."), never echoed query text.
pub(crate) fn flash_text(message: &str) -> Markup {
    html! {
        div class="banner banner-success" role="status" data-flash {
            (icon_with(Icon::CheckCircle, IconWeight::Regular, IconSize::Md, None))
            p class="banner-title" { (message) }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_paths_and_actions() {
        assert_eq!(
            with_flash("/staff/menu", "menu-saved", None),
            "/staff/menu?ok=menu-saved"
        );
        assert_eq!(
            with_flash(
                "/staff/laporan?tanggal=2026-11-27",
                "order-voided",
                Some("pesanan")
            ),
            "/staff/laporan?tanggal=2026-11-27&ok=order-voided#pesanan"
        );
    }

    #[test]
    fn problems_split_validation_from_coded_errors() {
        let v = Problems::from_error(
            AppError::field("name", "required", "Isi nama menu."),
            "save",
            |f| format!("item-{f}"),
        );
        assert_eq!(v.of("item-name"), Some("Isi nama menu."));
        assert!(v.banner.is_none());
        assert_eq!(v.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let c = Problems::from_error(AppError::coded(ErrorCode::EditConflict), "save", |f| {
            f.to_owned()
        });
        assert_eq!(
            c.banner.as_ref().map(AppError::error_code),
            Some(ErrorCode::EditConflict)
        );
        assert_eq!(c.status(), StatusCode::CONFLICT);
        let html = error_banner(c.banner.as_ref().unwrap(), "/staff/menu").into_string();
        assert!(html.contains("Muat Ulang") && html.contains(r#"href="/staff/menu""#));
    }
}
