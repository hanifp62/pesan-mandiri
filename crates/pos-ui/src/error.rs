//! HTML error pages for page handlers (05 3.19 `PageError`).
//!
//! JSON handlers return `pos_core::AppError`; page handlers return [`PageResult`] and map
//! service errors with `?` (customer surface) or `.map_err(|e| PageError::from(e).on(Surface::Staff))`.
//! The response has the code's HTTP status, `Cache-Control: no-store`, `Retry-After` when the
//! code carries one, and an Indonesian page that says what happened, the money or order status
//! (the catalogue message) and the next step. The message is `AppError::message()`: the 5.8 text
//! in the wording the error was created with (`AppError::for_staff` in the cashier and counter
//! services, D-74) with `{x}` filled from its details; [`PageError::on`] changes the shell and the
//! exits, never the wording. On staff pages UNAUTHENTICATED and SESSION_LOCKED
//! become `303 See Other` to `/staff/login?next=<path>` (the path from
//! [`PageError::unauthenticated`], accepted only when it passes `pos_core::auth::is_safe_next`).

use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::error::ErrorSurface;
use pos_core::{AppError, ErrorCode};

use crate::components::{ButtonKind, ButtonSize, error_page_message, link_button};
use crate::copy;
use crate::layout::{PageMeta, bare_shell_on, logo_mark};
use crate::theme::Theme;

/// The surface a page belongs to: picks the shell, the copy and the recovery actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Surface {
    /// Customer PWA (light storefront).
    #[default]
    Customer,
    /// Staff and admin pages.
    Staff,
    /// Queue TV.
    Display,
}

impl Surface {
    /// The tier-3 token class on `<body>` (`tokens.css`).
    pub fn body_class(self) -> &'static str {
        match self {
            Self::Customer => "surface-customer",
            Self::Staff => "surface-staff",
            Self::Display => "surface-display",
        }
    }
}

impl From<Surface> for ErrorSurface {
    /// The 5.8 wording a surface reads (9.3): staff pages the cashier variant, customer and TV
    /// pages the customer text.
    fn from(surface: Surface) -> Self {
        match surface {
            Surface::Staff => Self::Staff,
            Surface::Customer | Surface::Display => Self::Customer,
        }
    }
}

/// An error rendered as an HTML page (05 3.19).
#[derive(Debug)]
pub struct PageError {
    /// The service or extractor error.
    pub error: AppError,
    /// Where it happened.
    pub surface: Surface,
}

impl From<AppError> for PageError {
    /// Customer surface by default; use [`PageError::on`] for staff and TV pages.
    fn from(error: AppError) -> Self {
        Self {
            error,
            surface: Surface::Customer,
        }
    }
}

impl PageError {
    /// Moves the error to another surface (shell, theme and recovery actions). The wording stays
    /// the one the error was created with (D-74).
    pub fn on(self, surface: Surface) -> Self {
        Self { surface, ..self }
    }

    /// A staff-page error that redirects to the login page and back to `next` afterwards.
    pub fn unauthenticated(next: &str) -> Self {
        Self {
            error: AppError::coded(ErrorCode::Unauthenticated)
                .with_details(serde_json::json!({ "next": next })),
            surface: Surface::Staff,
        }
    }

    /// The `Location` of a staff login redirect.
    fn login_location(&self) -> String {
        let next = self
            .error
            .details()
            .and_then(|d| d.get("next").and_then(|v| v.as_str()).map(str::to_owned))
            .filter(|n| pos_core::auth::is_safe_next(n));
        match next {
            Some(n) => format!("/staff/login?next={n}"),
            None => "/staff/login".to_owned(),
        }
    }

    /// The error page markup (status and headers are added by `into_response`).
    pub fn render(&self) -> Markup {
        let code = self.error.error_code();
        // Heading and body come from the error's own pos-core message (D-74: its surface and its
        // details), as in `components::error_state_for`; an unknown TV address uses 04 3.10.
        let (title, message) = copy::error_texts(&self.error, self.surface);
        let retry_soon = code.retryable() || code.status().is_server_error();
        let actions = match self.surface {
            Surface::Customer => html! {
                @if retry_soon {
                    (link_button(copy::RELOAD_PAGE, "", ButtonKind::Primary, ButtonSize::Large))
                }
                (link_button(copy::MY_ORDERS, "/riwayat",
                    if retry_soon { ButtonKind::Secondary } else { ButtonKind::Primary }, ButtonSize::Large))
            },
            Surface::Staff => html! {
                @if retry_soon {
                    (link_button(copy::RELOAD, "", ButtonKind::Primary, ButtonSize::Standard))
                }
                (link_button(copy::STAFF_HOME, "/staff",
                    if retry_soon { ButtonKind::Secondary } else { ButtonKind::Primary }, ButtonSize::Standard))
            },
            Surface::Display => html! {
                (link_button(copy::RELOAD_DISPLAY, "", ButtonKind::Secondary, ButtonSize::Large))
            },
        };
        let page_title = format!("{title} \u{b7} Pesan Mandiri");
        let theme = match self.surface {
            Surface::Display => Theme::Dark,
            Surface::Customer | Surface::Staff => Theme::Light,
        };
        let meta = PageMeta::new(&page_title).with_theme(theme);
        // The error title is the page's one `h1` (BUILD_SPEC 10.0): the bare shell has none.
        let body = html! {
            div class="bare-card stack stack-lg" {
                (logo_mark(Some("Pesan Mandiri")))
                (error_page_message(&title, &message, Some(code), Some(actions)))
                @match self.surface {
                    Surface::Customer => p class="text-muted text-caption" { (copy::ASK_CASHIER) },
                    Surface::Display => p class="text-muted" { (copy::DISPLAY_ERROR_NOTE) },
                    Surface::Staff => {}
                }
            }
        };
        bare_shell_on(self.surface, &meta, body)
    }
}

impl IntoResponse for PageError {
    fn into_response(self) -> Response {
        let code = self.error.error_code();
        // BUILD_SPEC 2.12 `event`: the page twin of pos-core's JSON error lines
        // (`request_failed` there, `database_busy` and `payment_gateway_error` in both)
        match &self.error {
            AppError::Db(_) | AppError::Internal(_) if code == ErrorCode::Internal => {
                tracing::error!(
                    event = "page_failed",
                    error = %self.error,
                    code = code.as_str(),
                    "page failed"
                );
            }
            AppError::Db(_) => {
                tracing::warn!(
                    event = "database_busy",
                    error = %self.error,
                    code = code.as_str(),
                    "database busy"
                );
            }
            AppError::Gateway(_) => {
                tracing::warn!(
                    event = "payment_gateway_error",
                    error = %self.error,
                    code = code.as_str(),
                    "payment gateway error"
                );
            }
            AppError::Coded { .. }
            | AppError::Validation(_)
            | AppError::RateLimited { .. }
            | AppError::Internal(_) => {}
        }
        if self.surface == Surface::Staff
            && matches!(code, ErrorCode::Unauthenticated | ErrorCode::SessionLocked)
        {
            let mut res = StatusCode::SEE_OTHER.into_response();
            if let Ok(v) = HeaderValue::from_str(&self.login_location()) {
                res.headers_mut().insert(header::LOCATION, v);
            }
            res.headers_mut()
                .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
            return res;
        }
        let mut res = (code.status(), self.render()).into_response();
        let headers = res.headers_mut();
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        if let Some(secs) = self.error.retry_after_s()
            && let Ok(v) = HeaderValue::from_str(&secs.to_string())
        {
            headers.insert(header::RETRY_AFTER, v);
        }
        if self.surface == Surface::Display && code.status().is_server_error() {
            // An unattended TV reloads itself after 30 s (04 3.10: it keeps trying).
            headers.insert(header::REFRESH, HeaderValue::from_static("30"));
        }
        res
    }
}

/// Result type of page handlers (05 3.19).
pub type PageResult<T = Markup> = Result<T, PageError>;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    async fn body(res: Response) -> String {
        String::from_utf8(to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec()).unwrap()
    }

    #[tokio::test]
    async fn customer_error_page_has_status_copy_and_exits() {
        let res = PageError::from(AppError::coded(ErrorCode::OrderNotFound)).into_response();
        assert_eq!(res.status(), StatusCode::NOT_FOUND);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let html = body(res).await;
        assert!(html.starts_with("<!DOCTYPE html>"));
        assert!(html.contains(r#"<html lang="id" data-theme="light">"#));
        // The catalogue message, split into its first sentence (heading) and the rest (D-74);
        // the words come from pos-core, so they are read from it rather than repeated here.
        let message = copy::error_message(ErrorCode::OrderNotFound, Surface::Customer);
        let (first, rest) = copy::split_message(&message);
        assert!(
            html.contains(first.trim_end_matches('.')) && html.contains(rest),
            "{message}"
        );
        assert!(html.contains(r#"href="/riwayat""#) && html.contains("Tanyakan ke kasir"));
        assert!(html.contains("surface-customer"));
        assert!(!html.contains(crate::STYLE_ATTR));
        assert!(!html.contains('\u{2014}'));
    }

    /// BUILD_SPEC 10.0 (one `h1` per view; pos-web-display UX-DISP-09): every bare error page
    /// has exactly one `h1`, the error title, and no `h2` heading of its own.
    #[tokio::test]
    async fn every_error_page_has_exactly_one_h1() {
        for (surface, code) in [
            (Surface::Customer, ErrorCode::OrderNotFound),
            (Surface::Staff, ErrorCode::Internal),
            (Surface::Display, ErrorCode::OutletNotFound),
        ] {
            let err = PageError::from(AppError::coded(code)).on(surface);
            let (title, _) = copy::error_texts(&err.error, surface);
            let html = body(err.into_response()).await;
            assert_eq!(html.matches("<h1").count(), 1, "{surface:?}: {html}");
            assert!(
                html.contains(&format!(r#"<h1 class="state-title">{title}</h1>"#)),
                "{surface:?}: the error title is the h1"
            );
            assert!(
                !html.contains("<h2"),
                "{surface:?}: no second heading level"
            );
        }
    }

    #[tokio::test]
    async fn staff_unauthenticated_redirects_to_login_with_a_safe_next() {
        let res = PageError::unauthenticated("/staff/laporan").into_response();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(
            res.headers()[header::LOCATION],
            "/staff/login?next=/staff/laporan"
        );
        let res = PageError::unauthenticated("//evil.example").into_response();
        assert_eq!(res.headers()[header::LOCATION], "/staff/login");
        let res = PageError::from(AppError::coded(ErrorCode::SessionLocked))
            .on(Surface::Staff)
            .into_response();
        assert_eq!(res.status(), StatusCode::SEE_OTHER);
        assert_eq!(res.headers()[header::LOCATION], "/staff/login");
        // the same code on the customer surface is an ordinary page
        let res = PageError::from(AppError::coded(ErrorCode::Unauthenticated)).into_response();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn retry_after_and_surface_copy() {
        let limited = AppError::RateLimited { retry_after_s: 12 };
        let message = limited.message();
        let res = PageError::from(limited).on(Surface::Staff).into_response();
        assert_eq!(res.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(res.headers()[header::RETRY_AFTER], "12");
        let html = body(res).await;
        let (_, rest) = copy::split_message(&message);
        assert!(
            html.contains("surface-staff") && html.contains(rest),
            "{message}"
        );
        assert!(html.contains(r#"href="/staff""#) && html.contains(copy::RELOAD));
        let tv = PageError::from(AppError::coded(ErrorCode::OutletNotFound))
            .on(Surface::Display)
            .into_response();
        assert_eq!(tv.status(), StatusCode::NOT_FOUND);
        let html = body(tv).await;
        assert!(
            html.contains(r#"data-theme="dark""#)
                && html.contains("Alamat layar antrean tidak dikenali")
        );
        let busy = PageError::from(AppError::coded(ErrorCode::ServiceBusy))
            .on(Surface::Display)
            .into_response();
        assert_eq!(busy.headers()[header::REFRESH], "30");
        let internal =
            PageError::from(AppError::Internal("secret sql detail".into())).into_response();
        assert_eq!(internal.status(), StatusCode::INTERNAL_SERVER_ERROR);
        let html = body(internal).await;
        assert!(
            !html.contains("secret sql detail"),
            "internal text is logged, never sent"
        );
        assert!(html.contains(copy::RELOAD_PAGE));
    }

    #[tokio::test]
    async fn staff_pages_show_the_wording_and_details_the_error_carries() {
        // A cashier service creates ORDER_ALREADY_PAID with `for_staff` and its details (D-74).
        let paid = AppError::coded(ErrorCode::OrderAlreadyPaid)
            .with_details(serde_json::json!({
                "kode": "K7P-4Q2",
                "metode": "QRIS",
                "jam": "13.05",
                "queue_code": "A-023",
            }))
            .for_staff();
        let message = paid.message();
        assert_eq!(
            message,
            "Tagihan K7P-4Q2 sudah lunas lewat QRIS pukul 13.05. Jangan terima uang lagi. Nomor antreannya A-023."
        );
        let res = PageError::from(paid).on(Surface::Staff).into_response();
        assert_eq!(res.status(), StatusCode::CONFLICT);
        let html = body(res).await;
        assert!(
            html.contains("Tagihan K7P-4Q2 sudah lunas lewat QRIS pukul 13.05"),
            "heading from the filled staff text"
        );
        assert!(html.contains("Nomor antreannya A-023."));
        // Without details the placeholder-free staff variant is used, never a raw `{x}`.
        let bare = PageError::from(AppError::coded(ErrorCode::TotalChanged).for_staff())
            .on(Surface::Staff)
            .render()
            .into_string();
        assert!(bare.contains("Total tagihan ini tidak sama") && !bare.contains('{'));
        // The customer wording of the same code differs; `on` never rewrites it.
        let customer = PageError::from(AppError::coded(ErrorCode::TotalChanged))
            .on(Surface::Staff)
            .render()
            .into_string();
        let customer_text = copy::error_message(ErrorCode::TotalChanged, Surface::Customer);
        assert!(customer.contains(copy::split_message(&customer_text).1));
        assert_ne!(
            customer_text,
            copy::error_message(ErrorCode::TotalChanged, Surface::Staff)
        );
    }

    /// NEW-U2-02 (5.8 C-20): the FORBIDDEN page names the action through
    /// `copy::action_label(details.permission)`, the 06 2.6 permission name pos-core sets; a
    /// page without a permission reads the default "melakukan aksi ini".
    #[tokio::test]
    async fn forbidden_page_names_the_action_of_its_permission() {
        let err = AppError::coded(ErrorCode::Forbidden)
            .with_details(serde_json::json!({ "permission": "report.export" }))
            .for_staff();
        let res = PageError::from(err).on(Surface::Staff).into_response();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store");
        let html = body(res).await;
        assert!(
            html.contains("Akun ini tidak punya izin untuk mengunduh laporan"),
            "{html}"
        );
        assert!(
            html.contains("Tidak ada data yang berubah. Minta pemilik atau manajer melakukannya.")
        );
        assert!(html.contains(
            "<title>Akun ini tidak punya izin untuk mengunduh laporan \u{b7} Pesan Mandiri</title>"
        ));
        let plain = PageError::from(AppError::coded(ErrorCode::Forbidden))
            .on(Surface::Staff)
            .render()
            .into_string();
        assert!(plain.contains("tidak punya izin untuk melakukan aksi ini"));
    }

    #[test]
    fn every_code_renders_a_page_on_every_surface() {
        for code in ErrorCode::ALL {
            for surface in [Surface::Customer, Surface::Staff, Surface::Display] {
                // Staff services create their errors with `for_staff` (D-74).
                let error = if surface == Surface::Staff {
                    AppError::coded(code).for_staff()
                } else {
                    AppError::coded(code)
                };
                let html = PageError { error, surface }.render().into_string();
                assert!(
                    html.contains(&copy::page_error_title(code, surface)),
                    "{code} {surface:?}"
                );
                assert!(!html.contains('{'), "unfilled placeholder for {code}");
            }
        }
    }

    /// One event as (level, `event` field).
    type EventLine = (tracing::Level, Option<String>);

    /// The events of one thread.
    #[derive(Clone, Default)]
    struct Events(std::sync::Arc<std::sync::Mutex<Vec<EventLine>>>);

    struct EventField<'a>(&'a mut Option<String>);

    impl tracing::field::Visit for EventField<'_> {
        fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
            if field.name() == "event" {
                *self.0 = Some(value.to_owned());
            }
        }

        fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
    }

    impl tracing::Subscriber for Events {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let mut name = None;
            event.record(&mut EventField(&mut name));
            self.0
                .lock()
                .unwrap()
                .push((*event.metadata().level(), name));
        }

        fn enter(&self, _: &tracing::span::Id) {}

        fn exit(&self, _: &tracing::span::Id) {}
    }

    /// BUILD_SPEC 2.12 and 06 SEC-77 (verifier finding V2-03): the server-side failures of a
    /// page name their event, like pos-core's JSON error lines; a client error writes no line.
    #[test]
    fn page_failures_name_their_event() {
        let events = Events::default();
        let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
        let _guard = tracing::subscriber::set_default(events.clone());
        // Force multi-dispatcher interest so parallel test threads cannot cache callsites as disabled.
        tracing::callsite::rebuild_interest_cache();
        for (error, expected) in [
            (
                AppError::internal("broken invariant"),
                (tracing::Level::ERROR, "page_failed"),
            ),
            (
                AppError::Gateway(pos_core::payments::GatewayError::Timeout),
                (tracing::Level::WARN, "payment_gateway_error"),
            ),
        ] {
            let before = events.0.lock().unwrap().len();
            let _ = PageError::from(error).on(Surface::Staff).into_response();
            let lines = events.0.lock().unwrap();
            assert_eq!(
                lines[before..],
                [(expected.0, Some(expected.1.to_owned()))],
                "{expected:?}"
            );
        }
        let before = events.0.lock().unwrap().len();
        let _ = PageError::from(AppError::coded(ErrorCode::OrderNotFound)).into_response();
        assert_eq!(events.0.lock().unwrap().len(), before);
    }
}
