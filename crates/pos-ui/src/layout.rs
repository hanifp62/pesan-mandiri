//! Page shells (BUILD_SPEC 9.7, 05 3.19): customer, staff, TV display and bare (login, offline,
//! errors), plus [`PageMeta`], [`PermissionsSet`], [`page_response`], [`json_island`] and
//! [`StaffNav`].
//!
//! Every shell renders `<!DOCTYPE html><html lang="id" data-theme=...>`, the pos-ui stylesheets
//! (fonts, tokens, base, components; staff and TV pages also ops) under the build version
//! `/assets/{v}/ui/` (9.8; pos-server calls `assets::set_asset_version` once at startup with
//! `AppState::asset_version()`), then the surface CSS in [`PageMeta::styles`], ES modules only
//! (`type="module"`, no inline script), the skip link, the two live regions (`#sr-status`,
//! `#sr-alert`), the toast region and an optional JSON data island. Pages put their content in
//! `body`; the shell wraps it in `<main id="main">`. No `style` attribute anywhere (CSP).

use axum::http::{HeaderName, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{DOCTYPE, Markup, PreEscaped, html};
use pos_core::{GatewayMode, OutletBrief, Role, StaffBrief, StaffSummary};

use crate::Surface;
use crate::assets::{FONT_BODY, LOGO_MARK, ui_stylesheets_for, ui_url};
use crate::components::{
    ButtonExtras, ButtonKind, ButtonSize, ButtonSpec, FieldKind, FieldSpec, button, button_with,
    connection_banner, demo_banner, dialog, live_regions, locked_dialog, monogram, text_field,
    toast_region,
};
use crate::copy;
use crate::icons::{Icon, IconSize, IconWeight, icon, icon_with};
use crate::theme::{COOKIE_ADMIN, COOKIE_ANTREAN, COOKIE_KASIR, Theme};

/// Everything a shell needs to know about a page besides its body (05 3.19).
#[derive(Debug, Clone, Default)]
pub struct PageMeta<'a> {
    /// Document title, `"<page> · <outlet>"` (02 2.5, 03 2.10).
    pub title: &'a str,
    /// Optional `<meta name="description">`.
    pub description: Option<&'a str>,
    /// Surface stylesheets from `asset_url`, linked after the pos-ui CSS.
    pub styles: &'a [String],
    /// ES module URLs loaded with `type="module"` (no inline JS).
    pub scripts: &'a [String],
    /// Staff pages: rendered as `<meta name="csrf-token">` for `api.js`, and as the hidden
    /// `_csrf` field of the logout form.
    pub csrf_token: Option<&'a str>,
    /// `"/api/outlets/{slug}/theme.css?v={updated_at}"` (tenant action color, DESIGN 2.3).
    pub theme_css_url: Option<String>,
    /// `(id, value)` rendered as `<script type="application/json" id=...>` with `<`, `>`, `&`,
    /// U+2028 and U+2029 escaped (06 SEC-54).
    pub data_json: Option<(&'a str, &'a serde_json::Value)>,
    /// Extra classes on `<body>` (the shell adds the surface class itself).
    pub body_class: &'a str,
    /// Theme of staff and display pages; customer pages are always light (02 2.1).
    pub theme: Theme,
    /// Surface of the page (sets `body class="surface-..."`). The customer, staff and display
    /// shells always use their own surface; [`bare_shell`] uses this one.
    pub surface: Surface,
    /// `Permissions-Policy` set the handler passes to [`page_response`] (8.G).
    pub permissions: PermissionsSet,
    /// `<meta name="robots" content=...>` of a customer-surface page ([`customer_shell`],
    /// [`customer_page`], [`bare_shell`]), for example `"noindex"` on the token pages
    /// `/q/{table_token}`, `/pesanan/{token}` and `/r/{token}` (5.3), so a copy the browser or
    /// the service worker keeps stays private too. Staff and display pages are always
    /// `noindex, nofollow` and ignore it.
    pub robots: Option<&'a str>,
}

impl<'a> PageMeta<'a> {
    /// A page with only a title (light theme, no extra assets).
    pub fn new(title: &'a str) -> Self {
        Self {
            title,
            ..Self::default()
        }
    }

    /// Sets the theme (builder style).
    pub fn with_theme(mut self, theme: Theme) -> Self {
        self.theme = theme;
        self
    }

    /// Sets the surface stylesheets.
    pub fn with_styles(mut self, styles: &'a [String]) -> Self {
        self.styles = styles;
        self
    }

    /// Sets the page modules.
    pub fn with_scripts(mut self, scripts: &'a [String]) -> Self {
        self.scripts = scripts;
        self
    }

    /// Sets the CSRF token (staff pages).
    pub fn with_csrf(mut self, token: &'a str) -> Self {
        self.csrf_token = Some(token);
        self
    }

    /// Sets the JSON data island.
    pub fn with_data(mut self, id: &'a str, value: &'a serde_json::Value) -> Self {
        self.data_json = Some((id, value));
        self
    }

    /// Sets extra body classes.
    pub fn with_body_class(mut self, class: &'a str) -> Self {
        self.body_class = class;
        self
    }

    /// Sets the surface (used by [`bare_shell`]).
    pub fn with_surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    /// Sets the `Permissions-Policy` set.
    pub fn with_permissions(mut self, permissions: PermissionsSet) -> Self {
        self.permissions = permissions;
        self
    }

    /// Sets the robots meta of a customer-surface page (see [`PageMeta::robots`]).
    pub fn with_robots(mut self, content: &'a str) -> Self {
        self.robots = Some(content);
        self
    }

    /// [`page_response`] with this page's permission set.
    pub fn response(&self, markup: Markup) -> Response {
        page_response(markup, self.permissions)
    }
}

/// `Permissions-Policy` sets of BUILD_SPEC 8.G. [`page_response`] sends the set a page names;
/// the 2.10 layer adds [`PermissionsSet::Default`] only when the header is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PermissionsSet {
    /// Customer, admin, login and `/staff/antrean` pages: no powerful features.
    #[default]
    Default,
    /// `/staff/kasir`: the camera may scan bill QR codes.
    Kasir,
    /// `/tv/{slug}`: the default set plus full screen and screen wake lock.
    Tv,
}

impl PermissionsSet {
    /// The header value.
    pub fn header_value(self) -> &'static str {
        match self {
            Self::Default => "camera=(), microphone=(), geolocation=(), payment=(), usb=()",
            Self::Kasir => "camera=(self), microphone=(), geolocation=(), payment=(), usb=()",
            Self::Tv => {
                "camera=(), microphone=(), geolocation=(), payment=(), usb=(), fullscreen=(self), screen-wake-lock=(self)"
            }
        }
    }

    /// The set for a request path (`/staff/kasir`, `/tv/{slug}`, everything else).
    pub fn for_path(path: &str) -> Self {
        if path == "/staff/kasir" || path.starts_with("/staff/kasir/") {
            Self::Kasir
        } else if path.starts_with("/tv/") {
            Self::Tv
        } else {
            Self::Default
        }
    }
}

/// An HTML page response (BUILD_SPEC 9.7): `Content-Type: text/html; charset=utf-8` and the
/// set's `Permissions-Policy`. Security headers and the CSP come from the pos-server layer.
pub fn page_response(markup: Markup, permissions: PermissionsSet) -> Response {
    let mut res = (StatusCode::OK, markup.into_string()).into_response();
    let headers = res.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/html; charset=utf-8"),
    );
    headers.insert(
        HeaderName::from_static("permissions-policy"),
        HeaderValue::from_static(permissions.header_value()),
    );
    res
}

/// Escapes serialized JSON for a `<script type="application/json">` block (06 SEC-54): `<`, `>`,
/// `&`, U+2028 and U+2029 become the JSON escapes backslash-u003c, -u003e, -u0026, -u2028 and -u2029. These
/// characters only occur inside JSON strings, so the result stays valid JSON.
pub fn escape_json_for_html(json: &str) -> String {
    let mut out = String::with_capacity(json.len() + 16);
    for ch in json.chars() {
        match ch {
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c => out.push(c),
        }
    }
    out
}

/// A non-executable JSON data island (`JSON.parse(document.getElementById(id).textContent)`).
pub fn json_island(id: &str, value: &serde_json::Value) -> Markup {
    let json = serde_json::to_string(value).unwrap_or_else(|_| "null".to_owned());
    html! {
        script type="application/json" id=(id) { (PreEscaped(escape_json_for_html(&json))) }
    }
}

fn html_theme(surface: Surface, theme: Theme) -> &'static str {
    match surface {
        Surface::Customer => Theme::Light.as_str(),
        Surface::Staff | Surface::Display => theme.as_str(),
    }
}

pub(crate) fn head(meta: &PageMeta<'_>, surface: Surface, ui_scripts: &[&str]) -> Markup {
    let theme = html_theme(surface, meta.theme);
    html! {
        head {
            meta charset="utf-8";
            meta name="viewport" content="width=device-width, initial-scale=1, viewport-fit=cover";
            title { (meta.title) }
            @if let Some(description) = meta.description {
                meta name="description" content=(description);
            }
            @match surface {
                Surface::Customer => {
                    meta name="color-scheme" content="only light";
                    meta name="theme-color" content="#FFF8F0";
                    meta name="apple-mobile-web-app-title" content="Pesan";
                    @if let Some(robots) = meta.robots {
                        meta name="robots" content=(robots);
                    }
                    link rel="manifest" href="/manifest.webmanifest";
                    link rel="apple-touch-icon" href=(ui_url("pwa/apple-touch-icon.png"));
                }
                Surface::Staff => {
                    meta name="color-scheme" content=(theme);
                    meta name="robots" content="noindex, nofollow";
                }
                Surface::Display => {
                    meta name="color-scheme" content=(theme);
                    meta name="robots" content="noindex, nofollow";
                    meta name="google" content="notranslate";
                }
            }
            @if let Some(token) = meta.csrf_token {
                meta name="csrf-token" content=(token);
            }
            link rel="preload" href=(ui_url(FONT_BODY)) as="font" type="font/woff2" crossorigin;
            @for href in ui_stylesheets_for(surface) {
                link rel="stylesheet" href=(href);
            }
            @for href in meta.styles {
                link rel="stylesheet" href=(href);
            }
            @if let Some(href) = &meta.theme_css_url {
                link rel="stylesheet" href=(href);
            }
            link rel="icon" href=(ui_url(LOGO_MARK)) type="image/svg+xml";
            link rel="icon" href=(ui_url("pwa/icon-192.png")) type="image/png" sizes="192x192";
            @for name in ui_scripts {
                script type="module" src=(ui_url(&format!("js/{name}"))) {}
            }
            @for src in meta.scripts {
                script type="module" src=(src) {}
            }
        }
    }
}

pub(crate) fn tail(meta: &PageMeta<'_>, toasts: bool) -> Markup {
    html! {
        (live_regions())
        @if toasts { (toast_region()) }
        @if let Some((id, value)) = meta.data_json { (json_island(id, value)) }
    }
}

fn body_class(surface: Surface, extra: &str, own: &str) -> String {
    [surface.body_class(), own, extra]
        .iter()
        .filter(|s| !s.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Optional chrome of a customer page (the defaults are what [`customer_shell`] renders).
#[derive(Debug, Clone, Default)]
pub struct CustomerChrome<'a> {
    /// Extra header content after the outlet identity, for example the table
    /// `identifier_badge` "Meja 5" at first paint (02 C1) or a cart button.
    pub header_extra: Option<Markup>,
    /// Text of the skip link (02 2.5: "Lewati ke daftar menu", "Lewati ke status pesanan").
    pub skip_label: Option<&'a str>,
    /// Hide the footer links (for full-screen states such as the QRIS page).
    pub hide_footer: bool,
}

/// The customer PWA shell (light only, 02 2.1): demo banner for demo outlets, sticky header
/// with the outlet logo or monogram and name, `<main id="main">`, footer with the local history
/// link and the outlet's privacy notice (`OutletBrief.privacy_url`, 06 SEC-81), live regions and
/// the toast region. Loads `ui.js` and `sw-register.js`.
pub fn customer_shell(meta: &PageMeta<'_>, outlet: &OutletBrief, body: Markup) -> Markup {
    customer_page(meta, outlet, &CustomerChrome::default(), body)
}

/// [`customer_shell`] with optional header content, skip-link text or no footer.
pub fn customer_page(
    meta: &PageMeta<'_>,
    outlet: &OutletBrief,
    chrome: &CustomerChrome<'_>,
    body: Markup,
) -> Markup {
    html! {
        (DOCTYPE)
        html lang="id" data-theme=(html_theme(Surface::Customer, meta.theme)) {
            (head(meta, Surface::Customer, &["ui.js", "sw-register.js"]))
            body class=(body_class(Surface::Customer, meta.body_class, "cs-body")) {
                a class="skip-link" href="#main" { (chrome.skip_label.unwrap_or(copy::SKIP_TO_CONTENT)) }
                @if outlet.is_demo { (demo_banner()) }
                header class="cs-header" {
                    div class="cs-brand" {
                        @if let Some(logo) = &outlet.logo_url {
                            img class="cs-logo" src=(logo) alt="" width="36" height="36";
                        } @else {
                            (monogram(&outlet.display_name))
                        }
                        span class="cs-outlet" { (outlet.display_name) }
                    }
                    @if let Some(extra) = &chrome.header_extra { (extra) }
                }
                main id="main" class="cs-main" tabindex="-1" { (body) }
                @if !chrome.hide_footer {
                    footer class="cs-footer" {
                        a href="/riwayat" { "Riwayat Pesanan di HP Ini" }
                        a href=(outlet.privacy_url) { "Pemberitahuan Privasi" }
                    }
                }
                (tail(meta, true))
            }
        }
    }
}

/// A destination of the staff navigation (03 S1), in fixed order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StaffNav {
    /// `/staff/kasir`: cash bills and counter takeaway.
    Kasir,
    /// `/staff/antrean`: kitchen and queue board.
    Antrean,
    /// `/staff/menu`: menu, categories, options.
    Menu,
    /// `/staff/meja`: tables and QR cards.
    Meja,
    /// `/staff/laporan`: daily report.
    Laporan,
    /// `/staff/pengaturan`: outlet settings and staff.
    Pengaturan,
}

impl StaffNav {
    /// Every area in navigation order.
    pub const ALL: [StaffNav; 6] = [
        Self::Kasir,
        Self::Antrean,
        Self::Menu,
        Self::Meja,
        Self::Laporan,
        Self::Pengaturan,
    ];

    /// Short navigation label (fits the 88 px rail).
    pub fn label(self) -> &'static str {
        match self {
            Self::Kasir => "Kasir",
            Self::Antrean => "Antrean",
            Self::Menu => "Menu",
            Self::Meja => "Meja",
            Self::Laporan => "Laporan",
            Self::Pengaturan => "Pengaturan",
        }
    }

    /// Page title (the `<h1>` of the shell header, 03 S1.5).
    pub fn title(self) -> &'static str {
        match self {
            Self::Kasir => "Kasir",
            Self::Antrean => "Antrean Dapur",
            Self::Menu => "Menu",
            Self::Meja => "Meja & QR",
            Self::Laporan => "Laporan Harian",
            Self::Pengaturan => "Pengaturan",
        }
    }

    /// Route of the area.
    pub fn href(self) -> &'static str {
        match self {
            Self::Kasir => "/staff/kasir",
            Self::Antrean => "/staff/antrean",
            Self::Menu => "/staff/menu",
            Self::Meja => "/staff/meja",
            Self::Laporan => "/staff/laporan",
            Self::Pengaturan => "/staff/pengaturan",
        }
    }

    /// Navigation icon (03 2.3).
    pub fn icon(self) -> Icon {
        match self {
            Self::Kasir => Icon::CashRegister,
            Self::Antrean => Icon::CookingPot,
            Self::Menu => Icon::ForkKnife,
            Self::Meja => Icon::QrCode,
            Self::Laporan => Icon::ChartBar,
            Self::Pengaturan => Icon::Gear,
        }
    }

    /// Theme cookie of the area (03 2.1).
    pub fn theme_cookie(self) -> &'static str {
        match self {
            Self::Kasir => COOKIE_KASIR,
            Self::Antrean => COOKIE_ANTREAN,
            Self::Menu | Self::Meja | Self::Laporan | Self::Pengaturan => COOKIE_ADMIN,
        }
    }

    /// Default theme of the area: the kitchen board is dark, everything else light (DESIGN 2.1).
    pub fn default_theme(self) -> Theme {
        match self {
            Self::Antrean => Theme::Dark,
            Self::Kasir | Self::Menu | Self::Meja | Self::Laporan | Self::Pengaturan => {
                Theme::Light
            }
        }
    }

    /// `true` for the back-office areas that use the 240 px sidebar on wide screens.
    pub fn is_admin(self) -> bool {
        matches!(
            self,
            Self::Menu | Self::Meja | Self::Laporan | Self::Pengaturan
        )
    }

    /// Whether `role` may use the area (05 8.2; the server enforces it, the nav only mirrors it).
    pub fn allowed_for(self, role: Role) -> bool {
        match role {
            Role::Owner | Role::Manager => true,
            Role::Cashier => matches!(self, Self::Kasir | Self::Antrean),
            Role::Kitchen => matches!(self, Self::Antrean),
        }
    }
}

/// The areas shown in the navigation for a role. Kitchen staff have one destination, so no
/// navigation is rendered for them (03 AC-S1-01).
pub fn nav_areas(role: Role) -> Vec<StaffNav> {
    match role {
        Role::Kitchen => Vec::new(),
        Role::Owner | Role::Manager | Role::Cashier => StaffNav::ALL
            .into_iter()
            .filter(|a| a.allowed_for(role))
            .collect(),
    }
}

/// Navigation state of a staff page: current area, header counts and modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StaffShellNav<'a> {
    /// Current area (`None` for pages outside the six areas, such as "Ganti PIN").
    pub current: Option<StaffNav>,
    /// `<h1>` text; defaults to the area title.
    pub heading: Option<&'a str>,
    /// Unpaid cash bills (Kasir badge; hidden at 0).
    pub pending_cash_bills: i64,
    /// Queued tickets (Antrean badge; hidden at 0).
    pub queued_tickets: i64,
    /// `false` shows the "Pesanan QR Ditutup" chip.
    pub accepting_orders: bool,
    /// Server clock for the header clock at first paint.
    pub server_now: Option<i64>,
}

impl<'a> StaffShellNav<'a> {
    /// Navigation for an area with zero counts and ordering open.
    pub fn new(current: StaffNav) -> Self {
        Self {
            current: Some(current),
            heading: None,
            pending_cash_bills: 0,
            queued_tickets: 0,
            accepting_orders: true,
            server_now: None,
        }
    }

    /// Navigation for a page outside the six areas, with its own heading.
    pub fn page(heading: &'a str) -> Self {
        Self {
            current: None,
            heading: Some(heading),
            ..Self::new(StaffNav::Kasir)
        }
    }

    /// Takes the header counts, mode and clock from `GET /api/staff/summary` data.
    pub fn with_summary(mut self, summary: &StaffSummary) -> Self {
        self.pending_cash_bills = summary.pending_cash_bills;
        self.queued_tickets = summary.queued_tickets;
        self.accepting_orders = summary.accepting_orders;
        self.server_now = Some(summary.server_now);
        self
    }

    /// Overrides the `<h1>` text.
    pub fn with_heading(mut self, heading: &'a str) -> Self {
        self.heading = Some(heading);
        self
    }

    fn badge(&self, area: StaffNav) -> Option<(i64, String)> {
        match area {
            StaffNav::Kasir if self.pending_cash_bills > 0 => Some((
                self.pending_cash_bills,
                format!("Kasir, {} tagihan tunai menunggu", self.pending_cash_bills),
            )),
            StaffNav::Antrean if self.queued_tickets > 0 => Some((
                self.queued_tickets,
                format!("Antrean, {} pesanan antre", self.queued_tickets),
            )),
            _ => None,
        }
    }
}

impl From<StaffNav> for StaffShellNav<'_> {
    fn from(area: StaffNav) -> Self {
        Self::new(area)
    }
}

fn nav_link(area: StaffNav, nav: &StaffShellNav<'_>) -> Markup {
    let current = nav.current == Some(area);
    let badge = nav.badge(area);
    let weight = if current {
        IconWeight::Fill
    } else {
        IconWeight::Regular
    };
    html! {
        a class="ss-nav-link" href=(area.href())
            aria-current=[current.then_some("page")]
            aria-label=[badge.as_ref().map(|(_, name)| name.as_str())]
            data-area=(area.label().to_lowercase()) {
            span class="ss-nav-icon" { (icon_with(area.icon(), weight, IconSize::Md, None)) }
            span class="ss-nav-label" { (area.label()) }
            @if let Some((count, _)) = &badge {
                // The space keeps the visible text "Kasir 3" inside the aria-label
                // "Kasir, 3 tagihan tunai menunggu" (WCAG 2.5.3, axe label-content-name-mismatch);
                // the grid layout does not render it.
                " "
                span class="count-badge" aria-hidden="true" data-badge=(area.label().to_lowercase()) { (count) }
            }
        }
    }
}

/// The staff shell (03 S1, BUILD_SPEC 10.2 S1): role-based navigation (rail at 640 px and up, a
/// 240 px sidebar for admin pages at 1024 px and up, a bottom bar with "Lainnya" on phones), a
/// header with the page title, outlet, "Mode Simulasi" and "Pesanan QR Ditutup" chips, clock,
/// connection chip and the user menu ("Mode Gelap", "Preferensi Perangkat", "Pintasan Keyboard",
/// "Ganti PIN", "Keluar"), the connection banner, and the idle-lock, session-ended, shortcuts,
/// device-preference and PIN dialogs driven by `staff-shell.js`. Below 640 px the sticky part of
/// the header is one row of 56 px (DESIGN 4.1): the title, the connection chip as an icon with
/// its text visually hidden and the account menu; the context row (`.ss-context`: the "Mode
/// Simulasi" and "Pesanan QR Ditutup" chips and the clock) sits above it and scrolls away, and
/// the outlet name is read in the account menu. `meta.csrf_token` must be set:
/// it feeds `api.js` and the `_csrf` of both logout forms (user menu and lock overlay).
pub fn staff_shell<'n>(
    meta: &PageMeta<'_>,
    staff: &StaffBrief,
    nav: impl Into<StaffShellNav<'n>>,
    body: Markup,
) -> Markup {
    let nav: StaffShellNav<'n> = nav.into();
    let areas = nav_areas(staff.role);
    let has_nav = !areas.is_empty();
    let admin = nav.current.is_some_and(StaffNav::is_admin);
    let layout_class = match (has_nav, admin) {
        (true, true) => "ss-layout has-nav has-sidebar",
        (true, false) => "ss-layout has-nav",
        (false, _) => "ss-layout",
    };
    let heading = nav
        .heading
        .or(nav.current.map(StaffNav::title))
        .unwrap_or("Staf");
    let area_key = nav
        .current
        .map(|a| a.label().to_lowercase())
        .unwrap_or_default();
    let theme_cookie = nav.current.unwrap_or(StaffNav::Kasir).theme_cookie();
    let simulator = staff.outlet.gateway_mode == GatewayMode::Simulator;
    let clock = nav
        .server_now
        .map(|ms| crate::format::hhmm(ms, staff.outlet.utc_offset_minutes))
        .unwrap_or_default();
    let (bottom_main, bottom_more): (Vec<StaffNav>, Vec<StaffNav>) = if areas.len() <= 4 {
        (areas.clone(), Vec::new())
    } else {
        areas
            .iter()
            .copied()
            .partition(|a| matches!(a, StaffNav::Kasir | StaffNav::Antrean | StaffNav::Laporan))
    };
    let dark = meta.theme == Theme::Dark;
    html! {
        (DOCTYPE)
        html lang="id" data-theme=(html_theme(Surface::Staff, meta.theme)) {
            (head(meta, Surface::Staff, &["ui.js", "staff-shell.js"]))
            body class=(body_class(Surface::Staff, meta.body_class, "ss-body"))
                data-area=(area_key) data-theme-cookie=(theme_cookie)
                data-utc-offset=(staff.outlet.utc_offset_minutes) {
                a class="skip-link" href="#main" { (copy::SKIP_TO_CONTENT) }
                @if staff.outlet.is_demo { (demo_banner()) }
                div class=(layout_class) {
                    @if has_nav {
                        nav class="ss-rail" aria-label=(copy::STAFF_NAV_LABEL) {
                            ul class="ss-nav-list" role="list" {
                                @for area in &areas { li { (nav_link(*area, &nav)) } }
                            }
                        }
                    }
                    div class="ss-col" {
                        header class="ss-header" {
                            div class="ss-heading" {
                                h1 class="ss-title" tabindex="-1" { (heading) }
                                span class="ss-outlet" { (staff.outlet.display_name) }
                            }
                            // DESIGN 4.1: below 640 px this context row sits above the title row
                            // and scrolls away (ops.css, staff-shell.js), so only the title, the
                            // connection chip and the account menu stay: one row of 56 px.
                            div class="ss-context" {
                                @if simulator {
                                    span class="chip chip-warning" data-chip="simulation" {
                                        (icon_with(Icon::Flask, IconWeight::Regular, IconSize::Xs, None))
                                        (copy::MODE_SIMULATION)
                                    }
                                }
                                span class="chip chip-warning" data-chip="qr-closed" hidden[nav.accepting_orders] {
                                    (icon_with(Icon::Prohibit, IconWeight::Regular, IconSize::Xs, None))
                                    (copy::QR_ORDERS_CLOSED)
                                }
                                time class="ss-clock" data-clock { (clock) }
                            }
                            div class="ss-status" {
                                span class="chip chip-success conn-chip is-pending" data-conn-chip data-state="pending" {
                                    span data-conn-icon="on" { (icon_with(Icon::WifiHigh, IconWeight::Regular, IconSize::Xs, None)) }
                                    span data-conn-icon="off" hidden { (icon_with(Icon::WifiSlash, IconWeight::Regular, IconSize::Xs, None)) }
                                    span data-conn-text { (copy::CONNECTED) }
                                }
                                details class="ss-user" data-user-menu {
                                    summary class="btn btn-ghost" aria-label=(format!("Menu akun {}", staff.display_name)) {
                                        (icon(Icon::UserCircle, None))
                                        span class="ss-user-short truncate" { (staff.display_name) }
                                        (icon_with(Icon::CaretDown, IconWeight::Regular, IconSize::Xs, None))
                                    }
                                    div class="ss-user-panel" {
                                        div class="ss-user-who" {
                                            span class="ss-user-name" { (staff.display_name) }
                                            span class="ss-user-role" { (copy::role_label(staff.role)) " · " (staff.outlet.display_name) }
                                        }
                                        label class="switch ss-menu-link" {
                                            input class="switch-input" type="checkbox" role="switch" data-theme-toggle checked[dark];
                                            span class="switch-label" { (copy::DARK_MODE) }
                                        }
                                        button class="ss-menu-link" type="button" data-dialog-open="pm-prefs" {
                                            (icon(Icon::SlidersHorizontal, None)) (copy::DEVICE_PREFS)
                                        }
                                        button class="ss-menu-link" type="button" data-dialog-open="pm-shortcuts" {
                                            (icon(Icon::Keyboard, None)) (copy::SHORTCUTS)
                                        }
                                        button class="ss-menu-link" type="button" data-dialog-open="pm-pin" {
                                            (icon(Icon::LockKey, None)) (copy::CHANGE_PIN)
                                        }
                                        form method="post" action="/staff/logout" data-logout-form {
                                            @if let Some(token) = meta.csrf_token {
                                                input type="hidden" name="_csrf" value=(token);
                                            }
                                            button class="ss-menu-link" type="submit" {
                                                (icon(Icon::SignOut, None)) (copy::LOGOUT)
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        (connection_banner())
                        main id="main" class="ss-main" tabindex="-1" { (body) }
                    }
                }
                @if has_nav {
                    nav class="ss-bottom" aria-label=(copy::STAFF_NAV_LABEL) {
                        @for area in &bottom_main { (nav_link(*area, &nav)) }
                        @if !bottom_more.is_empty() {
                            details class="ss-more" {
                                summary class="ss-nav-link" {
                                    span class="ss-nav-icon" { (icon(Icon::List, None)) }
                                    span class="ss-nav-label" { (copy::MORE) }
                                }
                                div class="ss-more-panel" {
                                    @for area in &bottom_more {
                                        a class="ss-menu-link" href=(area.href())
                                            aria-current=[(nav.current == Some(*area)).then_some("page")] {
                                            (icon(area.icon(), None)) (area.title())
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                (lock_dialog(meta.csrf_token))
                (session_ended_dialog())
                (shortcuts_dialog())
                (prefs_dialog())
                (pin_dialog())
                (tail(meta, true))
            }
        }
    }
}

/// Idle-lock overlay (06 C-18, 10.2 S1): keeps the page underneath and traps focus (a locked
/// dialog: no close button; `ui.js` cancels Escape and reopens it after any close that is not its
/// own `closeDialog`); its text is the 5.8 SESSION_LOCKED message from pos-core
/// ([`copy::lock_body`]). Unlock with the same staff's PIN, or end the session
/// with `POST /staff/logout` (`_csrf` from the page, works on a locked session through
/// `UnlockableSession`, answers `Clear-Site-Data`). "Keluar" and "Masuk Sebagai Staf Lain"
/// submit the same form: both leave the locked session and open the login page.
pub(crate) fn lock_dialog(csrf_token: Option<&str>) -> Markup {
    let pin = FieldSpec {
        id: "pm-lock-pin",
        name: "pin",
        label: copy::PIN_LABEL,
        kind: FieldKind::Pin,
        required: true,
        maxlength: Some(6),
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    };
    let body = html! {
        div class="stack" {
            p { (copy::lock_body()) }
            form class="stack" data-unlock-form novalidate {
                (text_field(&pin))
                p class="field-error" id="pm-lock-error" role="alert" hidden {}
                (button_with(&ButtonSpec::new(copy::LOCK_UNLOCK).kind(ButtonKind::Primary).submit().size(ButtonSize::Large).busy_label(copy::LOCK_BUSY), &ButtonExtras::BLOCK))
            }
        }
    };
    let actions = html! {
        form method="post" action="/staff/logout" data-lock-logout {
            @if let Some(token) = csrf_token {
                input type="hidden" name="_csrf" value=(token);
            }
            (button(&ButtonSpec::new(copy::LOGOUT).submit().icon(Icon::SignOut)))
            (button(&ButtonSpec::new(copy::LOCK_SWITCH_USER).kind(ButtonKind::Ghost).submit()))
        }
    };
    locked_dialog("pm-lock", copy::LOCK_TITLE, body, actions)
}

/// Session ended (06 C-19): `staff-shell.js` shows the text for the cause from the attributes
/// rendered here, so no catalogue string lives in JavaScript (D-74): `data-text-expired` (5.8
/// SESSION_EXPIRED, the 12-hour end), `data-text-unauthenticated` (5.8 UNAUTHENTICATED, no live
/// session) and `data-text-revoked` (the stream's `session.ended` reason `revoked`). Locked: the
/// session is gone, so the only way on is the login page.
pub(crate) fn session_ended_dialog() -> Markup {
    let body = html! {
        p data-session-ended-text
            data-text-expired=(copy::session_expired_body())
            data-text-unauthenticated=(copy::session_unauthenticated_body())
            data-text-revoked=(copy::SESSION_REVOKED_BODY) {
            (copy::session_expired_body())
        }
    };
    let actions = html! {
        a class="btn btn-primary btn-lg" href="/staff/login" data-login-again { (copy::LOGIN_AGAIN) }
    };
    locked_dialog("pm-session-ended", copy::SESSION_ENDED_TITLE, body, actions)
}

/// A device-preference switch bound to a `pm_staff_prefs` key through `data-pref`.
fn pref_switch(key: &str, label: &str, help: &str) -> Markup {
    html! {
        label class="switch switch-row" {
            input class="switch-input" type="checkbox" role="switch" data-pref=(key) checked;
            span class="switch-text" {
                span class="switch-label" { (label) }
                span class="field-help" { (help) }
            }
        }
    }
}

/// Shortcuts dialog (03 2.7): the page lists its shortcuts in `[data-shortcuts-list]`; the
/// single-key switch is a device preference (WCAG 2.1.4), mirrored in "Preferensi Perangkat".
pub(crate) fn shortcuts_dialog() -> Markup {
    let body = html! {
        ul class="stack stack-sm" role="list" data-shortcuts-list {
            li { kbd { "Tab" } " berpindah antar tombol, " kbd { "Enter" } " atau " kbd { "Spasi" } " menekan tombol." }
            li { kbd { "Esc" } " menutup dialog atau menu." }
        }
        (pref_switch("shortcuts", copy::SINGLE_KEY_SHORTCUTS, "Tombol satu huruf hanya aktif saat tiket atau daftar sedang dipilih, tidak saat mengetik."))
    };
    let actions = button(
        &ButtonSpec::new(copy::CLOSE)
            .kind(ButtonKind::Secondary)
            .data(&[("dialog-close", "")]),
    );
    dialog("pm-shortcuts", copy::SHORTCUTS, body, actions)
}

/// "Preferensi Perangkat" (10.2 S1, 8.F, 11.7): receipt paper width, ticket sound with its
/// 5-step volume and a test sound, and single-key shortcuts. `staff-shell.js` reads and writes
/// `pm_staff_prefs` through the `data-pref` controls (saved on change, toast "Disimpan untuk
/// perangkat ini."); the theme stays the "Mode Gelap" switch of the menu (a cookie, 8.F).
pub(crate) fn prefs_dialog() -> Markup {
    let paper = [
        ("58", copy::PAPER_58),
        ("80", copy::PAPER_80),
        ("auto", copy::PAPER_AUTO),
    ];
    let body = html! {
        div class="stack" {
            p class="text-muted" { (copy::DEVICE_PREFS_NOTE) }
            fieldset class="fieldset pref-group" {
                legend { (copy::PAPER_WIDTH) }
                div class="pref-options" {
                    @for (value, label) in paper {
                        label class="pref-option" {
                            input type="radio" name="pm-paper-width" value=(value) data-pref="paper_width" checked[value == "auto"];
                            (label)
                        }
                    }
                }
            }
            (pref_switch("ticket_sound", copy::TICKET_SOUND, copy::TICKET_SOUND_HELP))
            div class="field" {
                label class="field-label" for="pm-pref-volume" { (copy::TICKET_VOLUME) }
                div class="pref-range" {
                    input id="pm-pref-volume" type="range" min="1" max="5" step="1" value="5"
                        data-pref="ticket_volume" aria-valuetext="100%";
                    output for="pm-pref-volume" data-pref-output="ticket_volume" { "100%" }
                }
            }
            div {
                button class="btn btn-secondary" type="button" data-pref-test {
                    span class="btn-icon-slot" { (icon_with(Icon::SpeakerHigh, IconWeight::Regular, IconSize::Sm, None)) }
                    span class="btn-label" { (copy::TEST_TICKET_SOUND) }
                }
            }
            (pref_switch("shortcuts", copy::SINGLE_KEY_SHORTCUTS, copy::SINGLE_KEY_SHORTCUTS_HELP))
        }
    };
    let actions = button(
        &ButtonSpec::new(copy::CLOSE)
            .kind(ButtonKind::Secondary)
            .data(&[("dialog-close", "")]),
    );
    dialog("pm-prefs", copy::DEVICE_PREFS, body, actions)
}

/// "Ganti PIN" (10.2 S1, 4.7, 5.4): current PIN, new PIN and its repeat; `staff-shell.js` posts
/// `OwnPinChangeRequest` to `POST /api/staff/me/pin` and shows `PIN_INVALID` and `PIN_TOO_WEAK`
/// inline in `#pm-pin-error` (204: the account's other sessions are signed out).
pub(crate) fn pin_dialog() -> Markup {
    let pin = |id: &'static str,
               name: &'static str,
               label: &'static str,
               help: Option<&'static str>| FieldSpec {
        id,
        name,
        label,
        kind: FieldKind::Pin,
        help,
        required: true,
        maxlength: Some(6),
        inputmode: Some("numeric"),
        autocomplete: Some("off"),
        ..FieldSpec::default()
    };
    let body = html! {
        form class="stack" data-pin-form novalidate {
            (text_field(&pin("pm-pin-current", "current_pin", copy::PIN_CURRENT, None)))
            (text_field(&pin("pm-pin-new", "new_pin", copy::PIN_NEW, Some(copy::PIN_NEW_HELP))))
            (text_field(&pin("pm-pin-again", "new_pin_again", copy::PIN_AGAIN, None)))
            p class="field-error" id="pm-pin-error" role="alert" hidden {}
            (button_with(&ButtonSpec::new(copy::PIN_SAVE).kind(ButtonKind::Primary).submit().size(ButtonSize::Large).busy_label(copy::PIN_SAVE_BUSY), &ButtonExtras::BLOCK))
        }
    };
    let actions = button(
        &ButtonSpec::new(copy::CLOSE)
            .kind(ButtonKind::Secondary)
            .data(&[("dialog-close", "")]),
    );
    dialog("pm-pin", copy::CHANGE_PIN, body, actions)
}

/// The queue TV shell (04): dark by default (pass [`Theme::Dark`] unless the outlet chose the
/// light TV theme), `translate="no"`, no service worker, no navigation. The page owns its
/// 16:9 stage; pos-ui only provides tokens, the live regions and the data island.
pub fn display_shell(meta: &PageMeta<'_>, body: Markup) -> Markup {
    html! {
        (DOCTYPE)
        html lang="id" translate="no" data-theme=(html_theme(Surface::Display, meta.theme)) {
            (head(meta, Surface::Display, &[]))
            body class=(body_class(Surface::Display, meta.body_class, "ds-body")) {
                (body)
                (tail(meta, false))
            }
        }
    }
}

/// A minimal shell (login, offline, error pages) on `meta.surface`; when that is the default
/// customer surface, a `surface-staff` or `surface-display` class in `meta.body_class` still
/// selects that surface.
pub fn bare_shell(meta: &PageMeta<'_>, body: Markup) -> Markup {
    let named = |name: &str| meta.body_class.split_whitespace().any(|c| c == name);
    let surface = match meta.surface {
        Surface::Customer if named("surface-staff") => Surface::Staff,
        Surface::Customer if named("surface-display") => Surface::Display,
        other => other,
    };
    bare_shell_on(surface, meta, body)
}

/// [`bare_shell`] for an explicit surface.
pub fn bare_shell_on(surface: Surface, meta: &PageMeta<'_>, body: Markup) -> Markup {
    let extra: String = meta
        .body_class
        .split_whitespace()
        .filter(|c| !c.starts_with("surface-"))
        .collect::<Vec<_>>()
        .join(" ");
    let scripts: &[&str] = match surface {
        Surface::Display => &[],
        Surface::Customer => &["ui.js"],
        Surface::Staff => &["ui.js", "ops.js"],
    };
    html! {
        (DOCTYPE)
        html lang="id" data-theme=(html_theme(surface, meta.theme)) {
            (head(meta, surface, scripts))
            body class=(body_class(surface, &extra, "bare-body")) {
                a class="skip-link" href="#main" { (copy::SKIP_TO_CONTENT) }
                main id="main" class="bare-main" tabindex="-1" { (body) }
                (tail(meta, surface != Surface::Display))
            }
        }
    }
}

/// The Pesan Mandiri mark as inline SVG: the Phosphor `bowl-food` glyph in white on the
/// platform navy, the same artwork as the PWA icons and `icons/logo-mark.svg` (9.5). Used on
/// login and error pages; tenants show their own logo or monogram instead.
pub fn logo_mark(label: Option<&str>) -> Markup {
    let glyph = Icon::BowlFood.path(IconWeight::Regular).unwrap_or_default();
    html! {
        svg class="logo-mark" viewBox="0 0 256 256" width="48" height="48" focusable="false"
            role=[label.map(|_| "img")] aria-label=[label] aria-hidden=[label.is_none().then_some("true")] {
            rect width="256" height="256" rx="56" fill="#26345E" {}
            path d=(glyph) fill="#FFFFFF" transform="translate(128 128) scale(0.76) translate(-128 -124)" {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UI-04 and NEW-U1-02 (5.8, D-74): the lock and session-ended dialogs carry pos-core's
    /// texts, and `staff-shell.js` reads exactly the attributes rendered here (its node test,
    /// `tests-js/staff-shell.test.mjs`, checks which text each code and reason shows).
    #[test]
    fn session_dialogs_render_the_pos_core_texts() {
        use pos_core::ErrorCode;
        use pos_core::error::ErrorSurface;
        let lock = lock_dialog(Some("tok")).into_string();
        let locked = ErrorCode::SessionLocked.message(ErrorSurface::Staff);
        assert!(lock.contains(&format!("<p>{locked}</p>")), "{lock}");
        let ended = session_ended_dialog().into_string();
        let shell_js = crate::assets::UiAssets::get("js/staff-shell.js").unwrap();
        let shell_js = std::str::from_utf8(&shell_js.data).unwrap();
        for (attribute, text) in [
            (
                "data-text-expired",
                ErrorCode::SessionExpired.message(ErrorSurface::Staff),
            ),
            (
                "data-text-unauthenticated",
                ErrorCode::Unauthenticated.message(ErrorSurface::Staff),
            ),
            ("data-text-revoked", copy::SESSION_REVOKED_BODY),
        ] {
            assert!(
                ended.contains(&format!(r#"{attribute}="{text}""#)),
                "{attribute} in {ended}"
            );
            assert!(
                shell_js.contains(&format!("\"{attribute}\"")),
                "staff-shell.js reads {attribute}"
            );
        }
        assert!(ended.contains("data-session-ended-text") && ended.contains("data-locked"));
        assert!(shell_js.contains("[data-session-ended-text]"));
    }

    #[test]
    fn json_island_escapes_markup_characters() {
        let v = serde_json::json!({"note": "</script><b>&\u{2028}x"});
        let s = json_island("initial-data", &v).into_string();
        assert!(s.starts_with(r#"<script type="application/json" id="initial-data">"#));
        assert!(!s.contains("</script><b>"));
        assert!(s.contains("\\u003c/script\\u003e\\u003cb\\u003e\\u0026\\u2028x"));
        let inner = s
            .trim_start_matches(r#"<script type="application/json" id="initial-data">"#)
            .trim_end_matches("</script>");
        let back: serde_json::Value = serde_json::from_str(inner).unwrap();
        assert_eq!(back, v, "still valid JSON with the same value");
    }

    #[test]
    fn permissions_follow_the_path() {
        assert_eq!(
            PermissionsSet::for_path("/staff/kasir"),
            PermissionsSet::Kasir
        );
        assert_eq!(
            PermissionsSet::for_path("/staff/kasir/bungkus"),
            PermissionsSet::Kasir
        );
        assert_eq!(
            PermissionsSet::for_path("/staff/kasirx"),
            PermissionsSet::Default
        );
        assert_eq!(PermissionsSet::for_path("/tv/demo"), PermissionsSet::Tv);
        assert!(
            PermissionsSet::Tv
                .header_value()
                .contains("screen-wake-lock=(self)")
        );
        assert!(
            PermissionsSet::Default
                .header_value()
                .starts_with("camera=()")
        );
    }

    #[test]
    fn customer_shell_links_the_history_and_the_outlet_privacy_notice() {
        let outlet = OutletBrief {
            id: pos_core::OutletId("o-1".into()),
            slug: "demo".into(),
            display_name: "Warung Contoh".into(),
            logo_url: None,
            is_demo: true,
            utc_offset_minutes: 420,
            gateway_mode: GatewayMode::Simulator,
            pickup_instruction: String::new(),
            privacy_url: "/privasi?outlet=demo".into(),
        };
        let meta = PageMeta::new("Menu");
        let html = customer_shell(&meta, &outlet, html! { p { "x" } }).into_string();
        assert!(html.contains(r#"<html lang="id" data-theme="light">"#));
        assert!(html.contains(r#"<a href="/privasi?outlet=demo">Pemberitahuan Privasi</a>"#));
        assert!(html.contains(r#"<a href="/riwayat">Riwayat Pesanan di HP Ini</a>"#));
        assert!(
            html.contains("[Contoh Simulasi]"),
            "demo outlets show the demo banner"
        );
        assert!(html.contains(copy::SKIP_TO_CONTENT));
        let bare = customer_page(
            &meta,
            &outlet,
            &CustomerChrome {
                hide_footer: true,
                ..CustomerChrome::default()
            },
            html! {},
        )
        .into_string();
        assert!(!bare.contains("cs-footer") && !bare.contains("/privasi"));
    }

    #[test]
    fn staff_shell_has_device_preferences_pin_change_and_a_real_lock_exit() {
        let staff = StaffBrief {
            staff_id: pos_core::StaffId("st-1".into()),
            display_name: "Sari".into(),
            role: Role::Cashier,
            outlet: OutletBrief {
                id: pos_core::OutletId("o-1".into()),
                slug: "demo".into(),
                display_name: "Warung Contoh".into(),
                logo_url: None,
                is_demo: false,
                utc_offset_minutes: 420,
                gateway_mode: GatewayMode::Simulator,
                pickup_instruction: String::new(),
                privacy_url: "/privasi?outlet=demo".into(),
            },
        };
        let meta = PageMeta::new("Kasir").with_csrf("tok-123");
        let html = staff_shell(&meta, &staff, StaffNav::Kasir, html! { p { "x" } }).into_string();
        for marker in [
            r#"data-dialog-open="pm-prefs""#,
            r#"data-dialog-open="pm-pin""#,
            r#"id="pm-prefs""#,
            r#"id="pm-pin""#,
            r#"data-pref="paper_width""#,
            r#"data-pref="ticket_sound""#,
            r#"data-pref="ticket_volume""#,
            r#"data-pref="shortcuts""#,
            "data-pref-test",
            "data-pin-form",
            copy::CHANGE_PIN,
            copy::DEVICE_PREFS,
            "/js/staff-shell.js",
        ] {
            assert!(html.contains(marker), "missing {marker}");
        }
        // The lock overlay: locked (no close button), and a logout form with the page's CSRF.
        let lock = &html[html.find(r#"<dialog id="pm-lock""#).unwrap()..];
        let lock = &lock[..lock.find("</dialog>").unwrap()];
        assert!(lock.contains("data-locked") && !lock.contains("data-dialog-close"));
        assert!(lock.contains(r#"<form method="post" action="/staff/logout""#));
        assert!(lock.contains(r#"name="_csrf" value="tok-123""#));
        assert!(lock.contains(copy::LOGOUT) && lock.contains("Masuk Sebagai Staf Lain"));
        assert!(
            !lock.contains(r#"href="/staff/login""#),
            "no GET that leaves the session alive"
        );
        let ended = &html[html.find(r#"<dialog id="pm-session-ended""#).unwrap()..];
        assert!(ended[..ended.find("</dialog>").unwrap()].contains("data-locked"));
        assert!(!html.contains(crate::STYLE_ATTR));
        let bare = bare_shell(
            &PageMeta::new("Masuk").with_surface(Surface::Staff),
            html! {},
        )
        .into_string();
        assert!(bare.contains("/js/ops.js") && bare.contains("/css/ops.css"));
        let customer = bare_shell(&PageMeta::new("Offline"), html! {}).into_string();
        assert!(!customer.contains("ops.js") && !customer.contains("ops.css"));
    }

    fn demo_outlet() -> OutletBrief {
        OutletBrief {
            id: pos_core::OutletId("o-1".into()),
            slug: "demo".into(),
            display_name: "Warung Contoh".into(),
            logo_url: None,
            is_demo: false,
            utc_offset_minutes: 420,
            gateway_mode: GatewayMode::Simulator,
            pickup_instruction: String::new(),
            privacy_url: "/privasi?outlet=demo".into(),
        }
    }

    /// 5.3: the token pages carry `<meta name="robots" content="noindex">` from the shell
    /// (pos-web-customer request); staff and display pages stay `noindex, nofollow`, once.
    #[test]
    fn robots_meta_follows_the_page_meta_on_customer_pages() {
        let outlet = demo_outlet();
        let robots = r#"<meta name="robots" content="noindex">"#;
        let token_page = PageMeta::new("Pesanan").with_robots("noindex");
        let order = customer_shell(&token_page, &outlet, html! {}).into_string();
        assert_eq!(order.matches(robots).count(), 1, "{order}");
        assert_eq!(order.matches(r#"name="robots""#).count(), 1);
        let chrome = CustomerChrome {
            hide_footer: true,
            ..CustomerChrome::default()
        };
        let receipt = customer_page(&token_page, &outlet, &chrome, html! {}).into_string();
        assert!(receipt.contains(robots));
        let bare = bare_shell(&token_page, html! {}).into_string();
        assert!(bare.contains(robots) && bare.contains("surface-customer"));
        let menu = customer_shell(&PageMeta::new("Menu"), &outlet, html! {}).into_string();
        assert!(!menu.contains(r#"name="robots""#), "public pages set none");
        let staff = bare_shell(
            &PageMeta::new("Masuk")
                .with_surface(Surface::Staff)
                .with_robots("index"),
            html! {},
        )
        .into_string();
        assert_eq!(staff.matches(r#"name="robots""#).count(), 1);
        assert!(staff.contains(r#"<meta name="robots" content="noindex, nofollow">"#));
        let tv = display_shell(&PageMeta::new("TV").with_robots("index"), html! {}).into_string();
        assert!(tv.contains(r#"<meta name="robots" content="noindex, nofollow">"#));
        assert!(!tv.contains(r#"content="index""#));
    }

    /// WCAG 2.5.3 (pos-web-staff request, axe label-content-name-mismatch): the visible text of a
    /// rail or bottom-bar link with a count reads "Kasir 3", which its aria-label
    /// "Kasir, 3 tagihan tunai menunggu" contains; without a count there is no label and no badge.
    #[test]
    fn nav_badges_are_separated_from_their_label() {
        let staff = StaffBrief {
            staff_id: pos_core::StaffId("st-1".into()),
            display_name: "Sari".into(),
            role: Role::Manager,
            outlet: demo_outlet(),
        };
        let mut nav = StaffShellNav::new(StaffNav::Antrean);
        nav.pending_cash_bills = 3;
        let html = staff_shell(
            &PageMeta::new("Antrean").with_csrf("t"),
            &staff,
            nav,
            html! {},
        )
        .into_string();
        let link = r#"<span class="ss-nav-label">Kasir</span> <span class="count-badge" aria-hidden="true" data-badge="kasir">3</span>"#;
        assert_eq!(html.matches(link).count(), 2, "rail and bottom bar");
        assert_eq!(
            html.matches(r#"aria-label="Kasir, 3 tagihan tunai menunggu""#)
                .count(),
            2
        );
        assert!(html.contains(r#"<span class="ss-nav-label">Antrean</span></a>"#));
        assert!(!html.contains(r#"data-badge="antrean""#));
    }

    /// DESIGN 4.1 (pos-web-staff UX-10, pos-web-admin UX-14): the header groups what may scroll
    /// away on a phone (`.ss-context`: chips and clock) apart from what stays (`.ss-status`:
    /// connection chip and account menu); each element exists once (`kasir.js` toggles the QR
    /// chip, `staff-shell.js` the connection chip), and the outlet name is in the account menu.
    #[test]
    fn staff_header_separates_the_scrolling_context_from_the_sticky_row() {
        let staff = StaffBrief {
            staff_id: pos_core::StaffId("st-1".into()),
            display_name: "Sari".into(),
            role: Role::Manager,
            outlet: demo_outlet(),
        };
        let html = staff_shell(
            &PageMeta::new("Kasir").with_csrf("t"),
            &staff,
            StaffNav::Kasir,
            html! {},
        )
        .into_string();
        let header = &html[html.find(r#"<header class="ss-header">"#).unwrap()..];
        let header = &header[..header.find("</header>").unwrap()];
        let context = &header[header.find(r#"<div class="ss-context">"#).unwrap()..];
        let status_at = context.find(r#"<div class="ss-status">"#).unwrap();
        let (context, status) = context.split_at(status_at);
        for marker in [
            r#"data-chip="simulation""#,
            r#"data-chip="qr-closed""#,
            "data-clock",
        ] {
            assert!(context.contains(marker), "{marker} scrolls away on phones");
            assert!(!status.contains(marker));
            assert_eq!(html.matches(marker).count(), 1, "{marker} is rendered once");
        }
        assert!(status.contains("data-conn-chip") && status.contains("data-user-menu"));
        assert!(header.find("ss-heading").unwrap() < header.find("ss-context").unwrap());
        assert!(html.contains(r#"<span class="ss-user-role">Manajer · Warung Contoh</span>"#));
        let read = |path: &str| {
            let file = crate::assets::UiAssets::get(path).unwrap();
            String::from_utf8(file.data.into_owned()).unwrap()
        };
        let ops = read(crate::assets::OPS_CSS);
        let phone = &ops[ops.find("@media (max-width: 639px)").unwrap()..];
        for rule in [
            r#"grid-template-areas: "ctx ctx" "head status""#,
            "top: calc(-1 * var(--ss-ctx-h, 0px))",
        ] {
            assert!(phone.contains(rule), "ops.css phone header lacks {rule}");
        }
        let shell_js = read(crate::assets::STAFF_SHELL_JS);
        assert!(shell_js.contains(r#""--ss-ctx-h""#) && shell_js.contains(".ss-context"));
    }

    /// pos-web-customer UX-19 (axe `region`): the demo banner is a labelled region landmark, so
    /// it is inside a landmark above the customer and staff headers as well.
    #[test]
    fn the_demo_banner_is_its_own_landmark_on_every_shell() {
        let region =
            r#"<div class="demo-banner" role="region" aria-label="Mode demo" data-demo-banner>"#;
        let outlet = OutletBrief {
            is_demo: true,
            ..demo_outlet()
        };
        let customer = customer_shell(&PageMeta::new("Menu"), &outlet, html! {}).into_string();
        assert_eq!(customer.matches(region).count(), 1, "{customer}");
        let staff = StaffBrief {
            staff_id: pos_core::StaffId("st-1".into()),
            display_name: "Sari".into(),
            role: Role::Cashier,
            outlet,
        };
        let staff = staff_shell(
            &PageMeta::new("Kasir").with_csrf("t"),
            &staff,
            StaffNav::Kasir,
            html! {},
        )
        .into_string();
        assert_eq!(staff.matches(region).count(), 1);
    }

    #[test]
    fn navigation_follows_the_role_matrix() {
        assert_eq!(nav_areas(Role::Owner), StaffNav::ALL.to_vec());
        assert_eq!(nav_areas(Role::Manager), StaffNav::ALL.to_vec());
        assert_eq!(
            nav_areas(Role::Cashier),
            vec![StaffNav::Kasir, StaffNav::Antrean]
        );
        assert!(nav_areas(Role::Kitchen).is_empty());
        assert_eq!(StaffNav::Antrean.default_theme(), Theme::Dark);
        assert_eq!(StaffNav::Meja.title(), "Meja & QR");
    }
}
