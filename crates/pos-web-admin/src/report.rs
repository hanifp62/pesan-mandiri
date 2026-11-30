//! S7 Laporan Harian (BUILD_SPEC 10.2 S7, 03 S7, 5.10): date navigation, KPI tiles (Omzet,
//! Pesanan lunas, Rata-rata per pesanan, Item terjual), the Tunai and QRIS split, channel and
//! service-mode lines, the hourly chart (drawn by `report.js` from the data island) with its
//! table twin, top items, cash per cashier (06 SEC-34), cancellations, prep times, the SDG card,
//! "Pesanan hari ini" with the owner-approved void, "Perlu Pengembalian Uang", and the CSV at
//! `/staff/laporan/{YYYY-MM-DD}.csv`.

use axum::extract::rejection::{PathRejection, QueryRejection};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::{KnownDevice, StaffSession, user_agent_class};
use pos_core::http::{ClientIp, Idempotency, IdempotencyKey, StaffForm, request_hash_without_pin};
use pos_core::services::{refunds, reports, settings};
use pos_core::{
    AppError, AppState, Approver, Breakdown, DailyReport, ErrorCode, GatewayMode, LoginContext,
    MarkRefundedRequest, OrderId, PaymentId, PaymentMethod, RefundMethod, RefundNeeded,
    RefundReason, RefundStatus, ReportOrderRow, StaffId, VoidRequest,
};
use pos_ui::StaffNav;
use pos_ui::components::{
    Audience, ButtonKind, ButtonSize, ButtonSpec, ChipKind, FieldKind, FieldSpec, SelectOption,
    SelectSpec, button, dialog, empty_state, link_button, select_field, staff_order_status_chip,
    status_chip, table_frame, text_field,
};
use pos_ui::copy as ui_copy;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use serde::Deserialize;

use crate::copy;
use crate::form::Fields;
use crate::page::{
    Manager, PageCtx, Problems, View, error_banner, flash, not_found, page_error, private_headers,
    see_other,
};
use crate::parts::{card, hhmm, hidden, intent, long_date, rupiah, submit, submit_busy};

const PAGE: &str = "/staff/laporan";
const SCRIPT: &str = "js/report.js";
/// Top items shown before "Tampilkan 10 Teratas".
const TOP_SHOWN: usize = 5;

/// Query of `/staff/laporan`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ReportQuery {
    #[serde(default)]
    tanggal: Option<String>,
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    void: Option<String>,
}

/// The dates around the shown one (outlet time).
struct Dates {
    today: String,
    yesterday: String,
    prev: Option<String>,
    next: Option<String>,
    start_ms: i64,
}

fn dates(date: &str, now: i64, offset: i32) -> Dates {
    let day = |ms: i64| pos_core::time::business_date(ms, offset).ok();
    let today = day(now).unwrap_or_default();
    let today_start = pos_core::time::business_day_bounds(&today, offset)
        .map(|(a, _)| a)
        .unwrap_or(now);
    let bounds = pos_core::time::business_day_bounds(date, offset).ok();
    Dates {
        yesterday: day(today_start - 1).unwrap_or_default(),
        prev: bounds.and_then(|(a, _)| day(a - 1)),
        next: bounds.and_then(|(_, b)| day(b)).filter(|n| *n <= today),
        start_ms: bounds.map_or(now, |(a, _)| a),
        today,
    }
}

/// `GET /staff/laporan?tanggal=YYYY-MM-DD` (default today in outlet time).
pub(crate) async fn page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<ReportQuery>, QueryRejection>,
) -> Response {
    let q = q.map(|Query(v)| v).unwrap_or_default();
    respond(&s, &who, &headers, &q, &Problems::default(), None).await
}

async fn respond(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    q: &ReportQuery,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let today = pos_core::time::business_date(ctx.now, ctx.offset()).unwrap_or_default();
    let date = match q
        .tanggal
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty())
    {
        None => today.clone(),
        Some(raw) => match pos_core::time::parse_business_date(raw) {
            Ok(d) => d,
            Err(e) => {
                let status = e.error_code().status();
                let body = invalid_body(&ctx, &e, &today);
                let island =
                    serde_json::json!({ "date": today, "today": false, "copy": copy::js_report() });
                return ctx.render(
                    View::new(StaffNav::Laporan, StaffNav::Laporan.title())
                        .script(SCRIPT)
                        .data(&island)
                        .status(status),
                    body,
                );
            }
        },
    };
    let d = dates(&date, ctx.now, ctx.offset());
    if date > d.today {
        let body = future_body(&ctx, &date, &d);
        let island = serde_json::json!({ "date": date, "today": false, "copy": copy::js_report() });
        return ctx.render(
            View::new(StaffNav::Laporan, StaffNav::Laporan.title())
                .script(SCRIPT)
                .data(&island),
            body,
        );
    }
    let loaded = async {
        Ok::<_, AppError>((
            reports::daily_report(s, who, &date).await?,
            reports::daily_orders(s, who, &date).await?,
            refunds::refunds_needed(s, who).await?,
            refunds::void_approvers(s, who).await?,
            settings::outlet_settings(s, who).await?,
        ))
    }
    .await;
    let (report, orders, refunds_list, approvers, outlet) = match loaded {
        Ok(v) => v,
        Err(e) => return page_error(e).into_response(),
    };
    let hours = hour_range(&report, &outlet.opening_hours, &d, ctx.offset());
    let island = serde_json::json!({
        "date": date,
        "today": date == d.today,
        "utc_offset_minutes": ctx.offset(),
        "hours": hours.iter().map(|(h, n, a)| serde_json::json!({"hour": h, "orders": n, "amount": a})).collect::<Vec<_>>(),
        "approvers": approvers,
        "is_owner": ctx.is_owner(),
        "server_now": ctx.now,
        "copy": copy::js_report(),
    });
    let view = ReportView {
        ctx: &ctx,
        date: &date,
        dates: &d,
        report: &report,
        orders: &orders,
        refunds: &refunds_list,
        approvers: &approvers,
        hours: &hours,
        void_for: q.void.as_deref().and_then(OrderId::parse).or_else(|| {
            draft
                .filter(|_| problems.scope.starts_with("void"))
                .and_then(|f| OrderId::parse(f.text("order_id")))
        }),
        ok: q.ok.as_deref(),
        problems,
        draft,
    };
    let body = view.body();
    ctx.render(
        View::new(StaffNav::Laporan, StaffNav::Laporan.title())
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

/// Hours shown on the chart: the opening hours of the date's weekday plus every hour with paid
/// orders (03 S7.3), as `(hour, orders, amount)`.
fn hour_range(
    report: &DailyReport,
    hours: &[pos_core::OpeningHours],
    d: &Dates,
    offset: i32,
) -> Vec<(u8, i64, i64)> {
    let weekday = pos_core::time::local_weekday_minute(d.start_ms, offset)
        .map(|(w, _)| w)
        .unwrap_or(0);
    let mut lo: Option<u8> = None;
    let mut hi: Option<u8> = None;
    let mut widen = |h: u8| {
        lo = Some(lo.map_or(h, |l| l.min(h)));
        hi = Some(hi.map_or(h, |x| x.max(h)));
    };
    for oh in hours.iter().filter(|h| h.weekday == weekday) {
        if let (Some(o), Some(c)) = (
            pos_core::time::parse_hhmm(&oh.open),
            pos_core::time::parse_hhmm(&oh.close),
        ) && c > o
        {
            widen(u8::try_from(o / 60).unwrap_or(0));
            widen(u8::try_from((c - 1) / 60).unwrap_or(23));
        }
    }
    for b in &report.by_hour {
        widen(b.hour);
    }
    let (Some(lo), Some(hi)) = (lo, hi) else {
        return Vec::new();
    };
    (lo..=hi.min(23))
        .map(|h| {
            let b = report.by_hour.iter().find(|b| b.hour == h);
            (h, b.map_or(0, |b| b.orders), b.map_or(0, |b| b.amount))
        })
        .collect()
}

fn date_controls(ctx: &PageCtx, date: &str, d: &Dates) -> Markup {
    let link = |day: &str| format!("{PAGE}?tanggal={day}");
    html! {
        div class="adm-report-head" {
            form class="adm-date" method="get" action=(PAGE) data-date-form {
                div class="adm-date-field" {
                    label class="field-label" for="report-date" { (copy::DATE) }
                    input class="input" type="date" id="report-date" name="tanggal" value=(date) max=(d.today) required data-date-input;
                }
                (submit(copy::SHOW_REPORT, ButtonKind::Secondary))
            }
            nav class="cluster adm-date-nav" aria-label=(copy::DATE) {
                @if let Some(p) = &d.prev {
                    a class="btn btn-icon btn-ghost" href=(link(p)) aria-label=(copy::PREV_DAY) title=(copy::PREV_DAY) {
                        (icon_with(Icon::CaretLeft, IconWeight::Regular, IconSize::Md, None))
                    }
                }
                @match &d.next {
                    Some(n) => {
                        a class="btn btn-icon btn-ghost" href=(link(n)) aria-label=(copy::NEXT_DAY) title=(copy::NEXT_DAY) {
                            (icon_with(Icon::CaretRight, IconWeight::Regular, IconSize::Md, None))
                        }
                    }
                    None => {
                        span class="btn btn-icon btn-ghost" aria-disabled="true" role="link" aria-label=(copy::NEXT_DAY) title=(copy::NEXT_DAY) {
                            (icon_with(Icon::CaretRight, IconWeight::Regular, IconSize::Md, None))
                        }
                    }
                }
                a class="btn btn-ghost" href=(link(&d.today)) aria-current=[(date == d.today).then_some("date")] { (copy::TODAY) }
                a class="btn btn-ghost" href=(link(&d.yesterday)) aria-current=[(date == d.yesterday).then_some("date")] { (copy::YESTERDAY) }
            }
            a class="btn btn-secondary adm-csv" href=(format!("{PAGE}/{date}.csv")) download data-csv {
                span class="btn-icon-slot" { (icon_with(Icon::DownloadSimple, IconWeight::Regular, IconSize::Sm, None)) }
                span class="btn-label" { (copy::DOWNLOAD_CSV) }
            }
        }
        p class="adm-date-line" {
            @if let Ok(ms) = pos_core::time::business_day_bounds(date, ctx.offset()).map(|(a, _)| a) {
                (long_date(ms, ctx.offset()))
            }
            " \u{b7} "
            span data-updated {
                @if date == d.today { (copy::live_as_of(&hhmm(ctx.now, ctx.offset()))) }
                @else { (copy::data_as_of(&hhmm(ctx.now, ctx.offset()))) }
            }
        }
        @if ctx.brief.outlet.gateway_mode == GatewayMode::Simulator {
            p class="adm-demo-line" { (copy::SIMULATED) }
        }
    }
}

fn invalid_body(ctx: &PageCtx, e: &AppError, today: &str) -> Markup {
    let d = dates(today, ctx.now, ctx.offset());
    html! {
        div class="adm-page adm-report" data-page="report" {
            (date_controls(ctx, today, &d))
            (error_banner(e, PAGE))
        }
    }
}

fn future_body(ctx: &PageCtx, date: &str, d: &Dates) -> Markup {
    let day = pos_core::time::business_day_bounds(date, ctx.offset())
        .map_or_else(|_| date.to_owned(), |(a, _)| long_date(a, ctx.offset()));
    html! {
        div class="adm-page adm-report" data-page="report" {
            (date_controls(ctx, date, d))
            (empty_state(Icon::CalendarBlank, copy::FUTURE_TITLE, &copy::future_body(&day),
                Some(link_button(copy::BACK_TO_TODAY, PAGE, ButtonKind::Secondary, ButtonSize::Standard))))
        }
    }
}

struct ReportView<'a> {
    ctx: &'a PageCtx,
    date: &'a str,
    dates: &'a Dates,
    report: &'a DailyReport,
    orders: &'a [ReportOrderRow],
    refunds: &'a [RefundNeeded],
    approvers: &'a [Approver],
    hours: &'a [(u8, i64, i64)],
    void_for: Option<OrderId>,
    ok: Option<&'a str>,
    problems: &'a Problems,
    draft: Option<&'a Fields>,
}

fn breakdown(list: &[Breakdown], key: &str) -> (i64, i64) {
    list.iter()
        .find(|b| b.key == key)
        .map_or((0, 0), |b| (b.orders, b.amount))
}

/// Whole percent of `part` in `whole`, half up.
fn percent(part: i64, whole: i64) -> i64 {
    if whole <= 0 {
        0
    } else {
        (part * 100 + whole / 2) / whole
    }
}

impl ReportView<'_> {
    fn kept(&self) -> i64 {
        self.report.totals.kept_orders
    }

    fn is_today(&self) -> bool {
        self.date == self.dates.today
    }

    /// The flash of the redirect after a void or a refund mark, shown inside the card the form
    /// belonged to (the page opens there); any other key above the date controls.
    fn flash_in(&self, card: &str) -> Markup {
        let key = self.ok.filter(|k| flash_card(k) == Some(card));
        flash(key)
    }

    fn body(&self) -> Markup {
        let t = &self.report.totals;
        let kept = self.kept();
        let today = self.is_today();
        let top_flash = self.ok.filter(|k| flash_card(k).is_none());
        html! {
            div class="adm-page adm-report" data-page="report" data-date=(self.date) data-today=[today.then_some("1")] {
                (flash(top_flash))
                @if let Some(e) = &self.problems.banner {
                    @if !self.problems.scope.starts_with("void") && !self.problems.is("refund") { (error_banner(e, &format!("{PAGE}?tanggal={}", self.date))) }
                }
                (date_controls(self.ctx, self.date, self.dates))
                div class="adm-report-body" data-report-body {
                    @if kept == 0 && t.voided_orders == 0 {
                        @if today {
                            div data-empty-today { (empty_state(Icon::ChartBar, copy::NOT_YET, copy::EMPTY_TODAY, None)) }
                        } @else {
                            (empty_state(Icon::ChartBar, &copy::empty_day(&self.long_date()), copy::NO_ORDERS,
                                Some(link_button(copy::BACK_TO_TODAY, PAGE, ButtonKind::Secondary, ButtonSize::Standard))))
                        }
                    }
                    (self.tiles())
                    (self.how_counted())
                    div class="adm-report-grid" {
                        (self.method_split())
                        (self.cancellations())
                    }
                    // today the section is always there (hidden until the first paid order), so the
                    // live refresh can draw the chart without a reload
                    @if (!self.hours.is_empty() && kept > 0) || today { (self.hourly(kept == 0)) }
                    div class="adm-report-grid" {
                        @if !self.report.top_items.is_empty() || today { (self.top_items()) }
                        (self.cash_by_staff())
                    }
                    div class="adm-report-grid" {
                        (self.prep())
                        @if let Some(sdg) = &self.report.sdg { (self.sdg(sdg)) }
                    }
                }
                (self.orders_table())
                @if let Some(row) = self.void_for.as_ref().and_then(|id| self.orders.iter().find(|r| r.order_id == *id && r.voidable)) {
                    (card("void-form", &copy::void_title(&row.queue_code, &rupiah(row.total)), self.void_form(Some(row), "void-inline")))
                }
                (self.refunds_list())
                @if self.orders.iter().any(|r| r.voidable) {
                    (dialog("void-dialog", copy::VOID_DIALOG_TITLE, self.void_form(None, "void-dialog-form"), html! {}))
                }
            }
        }
    }

    fn long_date(&self) -> String {
        pos_core::time::business_day_bounds(self.date, self.ctx.offset())
            .map(|(a, _)| long_date(a, self.ctx.offset()))
            .unwrap_or_else(|_| self.date.to_owned())
    }

    fn tiles(&self) -> Markup {
        let t = &self.report.totals;
        let kept = self.kept();
        let channel = |key: &str| breakdown(&self.report.by_channel, key).0.to_string();
        let channels = copy::fill(
            &copy::channels_template(),
            &[
                ("a", &channel("qr_table")),
                ("b", &channel("qr_counter")),
                ("c", &channel("cashier")),
            ],
        );
        let best = self.report.top_items.first();
        html! {
            div class="adm-tiles" {
                div class="adm-tile adm-tile-hero" {
                    p class="adm-tile-label" { (copy::OMZET) }
                    p class="figure-kpi" data-kpi="omzet" { (rupiah(t.omzet)) }
                    p class="text-caption text-muted" data-kpi="omzet-note" { (copy::omzet_note(kept)) }
                }
                div class="adm-tile" {
                    p class="adm-tile-label" { (copy::PAID_ORDERS) }
                    p class="figure-kpi" data-kpi="paid" { (kept) }
                    p class="text-caption text-muted" data-kpi="channels" { (channels) }
                }
                div class="adm-tile" {
                    p class="adm-tile-label" { (copy::AVG_ORDER) }
                    p class="figure-kpi" data-kpi="avg" {
                        @if kept > 0 { (rupiah(t.avg_ticket)) } @else { (copy::NOT_YET) }
                    }
                }
                div class="adm-tile" {
                    p class="adm-tile-label" { (copy::ITEMS_SOLD) }
                    p class="figure-kpi" data-kpi="items" { (t.items_sold) }
                    p class="text-caption text-muted" data-kpi="best" hidden[best.is_none()] {
                        @if let Some(top) = best { (copy::best_seller(&top.name, top.qty)) }
                    }
                }
            }
        }
    }

    /// "Cara Hitung" (03 S7.5): the written definition of every figure, one disclosure away.
    fn how_counted(&self) -> Markup {
        html! {
            details class="adm-how" {
                summary class="btn btn-ghost adm-how-summary" {
                    (icon_with(Icon::Info, IconWeight::Regular, IconSize::Sm, None))
                    span { (copy::HOW_COUNTED) }
                }
                dl class="adm-how-list" {
                    @for (term, definition) in copy::HOW_COUNTED_TERMS {
                        div {
                            dt { (term) }
                            dd { (definition) }
                        }
                    }
                }
            }
        }
    }

    fn method_split(&self) -> Markup {
        let omzet = self.report.totals.omzet;
        let (cash_n, cash) = breakdown(&self.report.by_method, PaymentMethod::Cash.as_str());
        let (qris_n, qris) = breakdown(&self.report.by_method, PaymentMethod::Qris.as_str());
        let cash_pct = percent(cash, omzet);
        let qris_pct = if omzet > 0 { 100 - cash_pct } else { 0 };
        let label = copy::fill(
            copy::SPLIT_LABEL,
            &[
                ("cash", &cash_pct.to_string()),
                ("qris", &qris_pct.to_string()),
            ],
        );
        let cash_w = (cash * 1000).checked_div(omzet).unwrap_or(0);
        let modes = copy::fill(
            &copy::modes_template(),
            &[
                (
                    "a",
                    &breakdown(&self.report.by_service_mode, "dine_in")
                        .0
                        .to_string(),
                ),
                (
                    "b",
                    &breakdown(&self.report.by_service_mode, "takeaway")
                        .0
                        .to_string(),
                ),
            ],
        );
        html! {
            (card("metode", copy::METHOD_SPLIT, html! {
                svg class="adm-seg" viewBox="0 0 1000 8" preserveAspectRatio="none" role="img" aria-label=(label) focusable="false"
                    data-seg hidden[omzet <= 0] {
                    rect class="seg-cash" x="0" y="0" width=(cash_w) height="8" data-seg-cash {}
                    rect class="seg-qris" x=(if cash > 0 { cash_w + 6 } else { 0 }) y="0"
                        width=(if qris > 0 { (1000 - cash_w - if cash > 0 { 6 } else { 0 }).max(0) } else { 0 }) height="8" data-seg-qris {}
                }
                ul class="adm-legend" role="list" {
                    li data-method="cash" {
                        span class="adm-swatch seg-cash" aria-hidden="true" {}
                        span class="adm-legend-name" { (ui_copy::payment_method_label(PaymentMethod::Cash)) }
                        span class="num" data-kpi="cash" { (copy::method_line(&rupiah(cash), &format!("{cash_pct}%"), cash_n)) }
                    }
                    li data-method="qris" {
                        span class="adm-swatch seg-qris" aria-hidden="true" {}
                        span class="adm-legend-name" { (ui_copy::payment_method_label(PaymentMethod::Qris)) }
                        span class="num" data-kpi="qris" { (copy::method_line(&rupiah(qris), &format!("{qris_pct}%"), qris_n)) }
                    }
                }
                p class="text-caption text-muted" data-kpi="modes" { (modes) }
            }))
        }
    }

    fn cancellations(&self) -> Markup {
        let r = self.report;
        let cancelled = r.cancelled_by_customer + r.cancelled_by_cashier;
        html! {
            (card("batal", copy::CANCELLED, html! {
                p class="adm-big num" data-kpi="cancelled" { (copy::cancelled_line(cancelled, r.expired_unpaid)) }
                p class="text-caption text-muted" data-kpi="cancelled-by" { (copy::cancelled_by(r.cancelled_by_customer, r.cancelled_by_cashier)) }
                p class="text-caption text-muted" { (copy::NOT_IN_OMZET) }
                p class="text-caption" data-kpi="voids" hidden[r.totals.voided_orders == 0] {
                    (copy::void_line(r.totals.voided_orders, &rupiah(r.totals.voided_amount)))
                }
            }))
        }
    }

    fn hourly(&self, hidden: bool) -> Markup {
        let peak = self
            .hours
            .iter()
            .filter(|(_, n, _)| *n > 0)
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)));
        html! {
            section class="adm-card" id="per-jam" aria-labelledby="per-jam-title" data-hourly hidden[hidden] {
                h2 class="adm-card-title" id="per-jam-title" { (copy::HOURLY) }
                figure class="adm-chart" {
                    figcaption class="text-muted" data-chart-summary {
                        @if let Some((h, n, _)) = peak { (copy::peak(*h, *n)) }
                    }
                    div class="adm-chart-plot" data-chart {}
                    p class="adm-chart-tip" data-chart-tip role="status" aria-live="polite" hidden {}
                }
                details class="adm-twin" open data-chart-twin {
                    summary class="btn btn-ghost" { (copy::SHOW_TABLE) }
                    div class="table-wrap" role="region" aria-label=(copy::HOURLY) tabindex="0" {
                        table class="table" {
                            caption { (copy::HOURLY) }
                            thead {
                                tr {
                                    th scope="col" { (copy::HOUR) }
                                    th scope="col" class="num" { (copy::PAID_ORDERS) }
                                    th scope="col" class="num" { (copy::REVENUE) }
                                }
                            }
                            tbody data-twin-body {
                                @for (h, n, a) in self.hours {
                                    tr {
                                        th scope="row" { (copy::hour_range(*h)) }
                                        td class="num" { (n) }
                                        td class="num" { (rupiah(*a)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    fn top_items(&self) -> Markup {
        let top = &self.report.top_items;
        html! {
            (card("terlaris", copy::TOP_ITEMS, html! {
                p class="text-muted" data-rank-empty hidden[!top.is_empty()] { (copy::NO_TOP_ITEMS) }
                ol class="adm-rank-list" role="list" data-rank="top" {
                    @for (i, t) in top.iter().take(TOP_SHOWN).enumerate() { (rank_item(i + 1, t, top_max(top))) }
                }
                details class="adm-more" data-rank-more hidden[top.len() <= TOP_SHOWN] {
                    summary class="btn btn-ghost" { (copy::SHOW_TOP_10) }
                    ol class="adm-rank-list" role="list" start=(TOP_SHOWN + 1) data-rank="rest" {
                        @for (i, t) in top.iter().enumerate().skip(TOP_SHOWN) { (rank_item(i + 1, t, top_max(top))) }
                    }
                }
            }))
        }
    }

    fn cash_by_staff(&self) -> Markup {
        let list = &self.report.cash_by_staff;
        let (cash_n, cash) = breakdown(&self.report.by_method, PaymentMethod::Cash.as_str());
        let staff_n: i64 = list.iter().map(|c| c.confirmations).sum();
        let staff_amount: i64 = list.iter().map(|c| c.amount).sum();
        let (diff_n, diff) = (staff_n - cash_n, staff_amount - cash);
        html! {
            (card("tunai-kasir", copy::CASH_BY_STAFF, html! {
                p class="text-muted" data-cash-empty hidden[!list.is_empty()] { (copy::NO_CASH) }
                div class="table-wrap" role="region" aria-label=(copy::CASH_BY_STAFF) tabindex="0" data-cash-table hidden[list.is_empty()] {
                    table class="table" {
                        caption { (copy::CASH_BY_STAFF) }
                        thead {
                            tr {
                                th scope="col" { (copy::CASHIER) }
                                th scope="col" class="num" { (copy::CONFIRMATIONS) }
                                th scope="col" class="num" { (copy::AMOUNT) }
                            }
                        }
                        tbody data-cash-body {
                            @for c in list {
                                tr {
                                    th scope="row" { (c.display_name) }
                                    td class="num" { (c.confirmations) }
                                    td class="num" { (rupiah(c.amount)) }
                                }
                            }
                        }
                    }
                }
                p class="text-caption text-muted" data-kpi="cash-void" hidden[diff_n <= 0 || diff <= 0] {
                    @if diff_n > 0 && diff > 0 { (copy::cash_void_note(diff_n, &rupiah(diff))) }
                }
            }))
        }
    }

    fn prep(&self) -> Markup {
        let prep = &self.report.prep;
        html! {
            (card("waktu", copy::PREP, html! {
                @match (prep.median_paid_to_ready_s, prep.p90_paid_to_ready_s) {
                    (Some(m), Some(n)) => p data-kpi="prep" { (copy::prep_line(&copy::duration(m), &copy::duration(n), prep.ready_count)) },
                    _ => p class="text-muted" data-kpi="prep" { (copy::NO_PREP) },
                }
            }))
        }
    }

    fn sdg(&self, sdg: &pos_core::SdgCard) -> Markup {
        let none = sdg.orders_total == 0;
        html! {
            section class="adm-card" id="sdg" aria-labelledby="sdg-title" data-sdg {
                div class="cluster-between" {
                    h2 class="adm-card-title" id="sdg-title" { (copy::SDG) }
                    (status_chip(ChipKind::Info, Icon::Info, copy::ESTIMATE))
                }
                dl class="adm-facts" {
                    dt { (copy::SDG_SELF_ORDER) }
                    dd {
                        span class="adm-strong num" data-kpi="sdg-ratio" {
                            @if none { (copy::NOT_YET) } @else { (pos_ui::format::percent_label(sdg.self_order_ratio_bp)) }
                        }
                        span class="text-caption text-muted" data-kpi="sdg-of" hidden[none] { " " (copy::sdg_of(sdg.self_order_orders, sdg.orders_total)) }
                    }
                    dt { (copy::SDG_SLIPS) }
                    dd {
                        span class="adm-strong num" data-kpi="sdg-slips" { (copy::sheets(sdg.paper_slips_avoided_estimate)) }
                        span class="text-caption text-muted" { " " (copy::SDG_SLIPS_NOTE) }
                    }
                    @if let Some(g) = sdg.paper_grams_avoided_estimate {
                        dt { (copy::SDG_GRAMS) }
                        dd { span class="adm-strong num" data-kpi="sdg-grams" { (copy::grams(g)) } }
                    }
                    @if let Some(m) = sdg.median_paid_to_ready_s {
                        dt { (copy::SDG_PREP) }
                        dd { span class="adm-strong num" data-kpi="sdg-prep" { (copy::duration(m)) } }
                    }
                }
                details class="adm-how" {
                    summary class="btn btn-ghost adm-how-summary" {
                        (icon_with(Icon::Info, IconWeight::Regular, IconSize::Sm, None))
                        span { (copy::HOW_COUNTED) }
                    }
                    dl class="adm-how-list" {
                        @for (term, definition) in copy::HOW_COUNTED_SDG {
                            div {
                                dt { (term) }
                                dd { (definition) }
                            }
                        }
                    }
                }
            }
        }
    }

    /// "Data per {time}" and the stale notice of a list the live refresh does not rebuild.
    fn stale(&self, list: &str) -> Markup {
        let at = hhmm(self.ctx.now, self.ctx.offset());
        html! {
            @if self.is_today() {
                p class="text-caption text-muted" { (copy::data_as_of(&at)) }
                div class="adm-stale" data-stale=(list) hidden {
                    p data-stale-text {}
                    (link_button(ui_copy::RELOAD, &format!("{PAGE}?tanggal={}#{list}", self.date), ButtonKind::Secondary, ButtonSize::Standard))
                }
            }
        }
    }

    fn orders_table(&self) -> Markup {
        let offset = self.ctx.offset();
        let today = self.is_today();
        let voids = self
            .orders
            .iter()
            .filter(|r| r.status == pos_core::OrderStatus::Voided)
            .count();
        html! {
            section class="adm-card adm-orders" id="pesanan" aria-labelledby="pesanan-title"
                data-orders-count=(self.orders.len()) data-voids-count=(voids) {
                h2 class="adm-card-title" id="pesanan-title" { (if today { copy::ORDERS_TODAY } else { copy::ORDERS_OF_DAY }) }
                (self.flash_in("pesanan"))
                (self.stale("pesanan"))
                @if self.orders.is_empty() {
                    p class="text-muted" { (copy::NO_ORDERS) }
                } @else {
                    (table_frame(if today { copy::ORDERS_TODAY } else { copy::ORDERS_OF_DAY }, html! {
                        tr {
                            th scope="col" { (copy::PAID_AT) }
                            th scope="col" { (copy::QUEUE_NO) }
                            th scope="col" { (copy::ORDER_SOURCE) }
                            th scope="col" { (copy::METHOD) }
                            th scope="col" class="num" { (copy::ITEMS) }
                            th scope="col" class="num" { (copy::TOTAL) }
                            th scope="col" { (copy::STATUS) }
                            th scope="col" { (copy::CASHIER) }
                            th scope="col" { (copy::ACTION) }
                        }
                    }, html! {
                        @for r in self.orders {
                            tr id=(format!("order-{}", r.order_id)) data-order-id=(r.order_id) data-code=(r.queue_code)
                                data-total=(r.total) data-method=(r.payment_method.as_str())
                                data-method-label=(ui_copy::payment_method_label(r.payment_method)) {
                                td { time { (hhmm(r.paid_at, offset)) } }
                                th scope="row" class="adm-code" { (r.queue_code) }
                                td {
                                    span class="adm-cell-main" {
                                        (ui_copy::channel_label(r.channel))
                                        @if let Some(t) = r.table_label.as_deref() { " \u{b7} " (t) }
                                    }
                                    span class="adm-cell-sub" { (ui_copy::service_mode_label(r.service_mode, Audience::Staff)) }
                                }
                                td { (ui_copy::payment_method_label(r.payment_method)) }
                                td class="num" { (r.item_count) }
                                td class="num" { (rupiah(r.total)) }
                                td { (staff_order_status_chip(r.status, None)) }
                                td {
                                    @match r.confirmed_by_name.as_deref() {
                                        Some(name) => (name),
                                        None => { span aria-hidden="true" { "\u{b7}" } span class="sr-only" { (copy::NONE) } },
                                    }
                                }
                                td {
                                    @if r.voidable {
                                        a class="btn btn-ghost adm-void-open" href=(format!("{PAGE}?tanggal={}&void={}#void-form", self.date, r.order_id))
                                            aria-label=(copy::void_order_of(&r.queue_code)) data-void-open {
                                            (copy::VOID_ORDER)
                                        }
                                    }
                                }
                            }
                        }
                    }))
                }
            }
        }
    }

    /// The void form (7.6): reason, refund method (dashboard only for QRIS), the approving owner
    /// (a manager session chooses or sees the single owner, D-73), the owner PIN; posts
    /// `intent=void` to the page (no JS) or `POST /api/admin/orders/{id}/void` (JS). In the
    /// dialog both actions sit together in the form's footer.
    fn void_form(&self, row: Option<&ReportOrderRow>, id: &str) -> Markup {
        let scope = row.map(|r| format!("void:{}", r.order_id));
        let failed = scope.as_deref().is_some_and(|s| self.problems.is(s));
        let draft = self.draft.filter(|_| failed);
        let banner_err = self.problems.banner.as_ref().filter(|_| failed);
        let qris = row.is_none_or(|r| r.payment_method == PaymentMethod::Qris);
        let refund = draft.map_or("cash_returned", |f| f.text("refund"));
        let owner = self.ctx.is_owner();
        let key = pos_core::codes::device_token().unwrap_or_default();
        let options: Vec<SelectOption<'_>> = self
            .approvers
            .iter()
            .map(|a| SelectOption {
                value: a.staff_id.as_str(),
                label: &a.display_name,
                disabled: false,
            })
            .collect();
        let reason_id = format!("{id}-reason");
        let pin_id = format!("{id}-pin");
        let approver_id = format!("{id}-approver");
        let approver_error = self.problems.of("void-approver").filter(|_| failed);
        // an empty choice stays on the placeholder: with no `selected` option the browser would
        // pick the first owner by itself
        let approver_choice = draft
            .map(|f| f.text("approver_staff_id"))
            .filter(|v| !v.is_empty());
        let blocked = !owner && self.approvers.is_empty();
        // a re-rendered no-JS form lands on its card, whose heading names the order
        let anchor = if row.is_some() { "void-form" } else { id };
        html! {
            form class="stack" method="post" action=(format!("{PAGE}#{anchor}")) novalidate data-void-form id=(id) {
                (self.ctx.csrf_field())
                (intent("void"))
                (hidden("tanggal", self.date))
                (hidden("idem", &key))
                input type="hidden" name="order_id" value=(row.map_or("", |r| r.order_id.as_str())) data-void-order;
                @if row.is_none() {
                    p class="adm-strong" data-void-title {}
                }
                p class="text-muted" { (copy::VOID_BODY) }
                @if let Some(e) = banner_err { (error_banner(e, &format!("{PAGE}?tanggal={}", self.date))) }
                p class="field-error" data-void-error role="alert" hidden {}
                (text_field(&FieldSpec {
                    id: &reason_id, name: "reason", label: copy::VOID_REASON,
                    value: draft.map(|f| f.text("reason")), kind: FieldKind::TextArea { rows: 2 },
                    help: Some(copy::VOID_REASON_HELP), required: true, maxlength: Some(200),
                    error: self.problems.of("void-reason").filter(|_| failed),
                    ..FieldSpec::default()
                }))
                fieldset class="fieldset stack stack-sm" data-void-refund {
                    legend { (copy::REFUND_HOW) }
                    label class="adm-check" {
                        input type="radio" name="refund" value="cash_returned" checked[refund != "gateway_dashboard"];
                        span { (copy::REFUND_CASH) }
                    }
                    @if qris {
                        label class="adm-check" data-refund-dashboard {
                            input type="radio" name="refund" value="gateway_dashboard" checked[refund == "gateway_dashboard"];
                            span class="adm-check-text" {
                                span { (copy::REFUND_DASHBOARD) }
                                span class="field-help" { (copy::REFUND_DASHBOARD_HELP) }
                            }
                        }
                    }
                    @if let Some(m) = self.problems.of("void-refund").filter(|_| failed) {
                        p class="field-error" { (m) }
                    }
                }
                @if !owner {
                    @match self.approvers {
                        [] => p class="field-error" { (copy::NO_APPROVER) },
                        [one] => {
                            p { (copy::approver_single(&one.display_name)) }
                            @if let Some(m) = approver_error {
                                p class="field-error" id=(format!("{approver_id}-error")) {
                                    (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None))
                                    span { (m) }
                                }
                            }
                            (hidden("approver_staff_id", one.staff_id.as_str()))
                        },
                        _ => {
                            (select_field(&SelectSpec {
                                id: &approver_id, name: "approver_staff_id", label: copy::APPROVER,
                                options: &options, selected: approver_choice,
                                placeholder: Some(copy::APPROVER), required: true,
                                error: approver_error,
                                ..SelectSpec::default()
                            }))
                        },
                    }
                }
                div data-void-pin {
                    (text_field(&FieldSpec {
                        id: &pin_id, name: "step_up_pin", label: copy::OWNER_PIN, kind: FieldKind::Pin,
                        required: true, maxlength: Some(6), inputmode: Some("numeric"), autocomplete: Some("off"),
                        error: self.problems.of("void-pin").filter(|_| failed),
                        ..FieldSpec::default()
                    }))
                }
                div class="adm-form-footer" {
                    (button(&ButtonSpec::new(copy::VOID_CONFIRM).kind(ButtonKind::Danger).size(ButtonSize::Large).submit().busy_label(copy::VOIDING).disabled(blocked)))
                    @if row.is_some() {
                        (link_button(copy::KEEP_ORDER, &format!("{PAGE}?tanggal={}#pesanan", self.date), ButtonKind::Secondary, ButtonSize::Standard))
                    } @else {
                        button class="btn btn-secondary" type="button" data-dialog-close { (copy::KEEP_ORDER) }
                    }
                }
            }
        }
    }

    fn refunds_list(&self) -> Markup {
        let offset = self.ctx.offset();
        let owner = self.ctx.is_owner();
        html! {
            section class="adm-card" id="refunds" aria-labelledby="refunds-title" {
                h2 class="adm-card-title" id="refunds-title" { (copy::REFUNDS) }
                (self.flash_in("refunds"))
                (self.stale("refunds"))
                @if let Some(e) = self.problems.banner.as_ref().filter(|_| self.problems.is("refund")) {
                    (error_banner(e, &format!("{PAGE}?tanggal={}#refunds", self.date)))
                }
                @if self.refunds.is_empty() {
                    p class="text-muted" { (copy::NO_REFUNDS) }
                } @else {
                    @if !owner { p class="text-caption text-muted" { (copy::OWNER_MARKS) } }
                    ul class="adm-refund-list" role="list" {
                        @for r in self.refunds {
                            li class="adm-refund" id=(format!("refund-{}", r.payment_id)) data-payment-id=(r.payment_id) {
                                div class="stack stack-sm" {
                                    p class="adm-refund-line" {
                                        span class="adm-code" { (r.queue_code.as_deref().unwrap_or("\u{b7}")) }
                                        span class="adm-strong num" { (rupiah(r.amount)) }
                                        span { (ui_copy::payment_method_label(r.method)) }
                                    }
                                    p class="text-caption text-muted" {
                                        (reason_label(r.reason)) " \u{b7} " (long_date(r.at, offset)) " " (hhmm(r.at, offset))
                                        @if let Some(p) = &r.payment_ref { " \u{b7} " (copy::payment_ref(p)) }
                                    }
                                    @match (r.status, r.refunded_at) {
                                        (RefundStatus::Refunded, Some(at)) => {
                                            (status_chip(ChipKind::Success, Icon::CheckCircle,
                                                &copy::refund_done(&hhmm(at, offset), r.refunded_by_name.as_deref().unwrap_or("\u{b7}"))))
                                        }
                                        (RefundStatus::Refunded, None) => {
                                            (status_chip(ChipKind::Success, Icon::CheckCircle, ui_copy::payment_status_label(pos_core::PaymentStatus::Refunded)))
                                        }
                                        (RefundStatus::Pending, _) => {
                                            (status_chip(ChipKind::Warning, Icon::HourglassMedium, copy::REFUND_PENDING))
                                        }
                                    }
                                }
                                @if owner && r.status == RefundStatus::Pending {
                                    form class="adm-refund-form stack stack-sm" method="post" action=(format!("{PAGE}#refunds")) {
                                        (self.ctx.csrf_field()) (intent("mark-refunded"))
                                        (hidden("tanggal", self.date)) (hidden("payment_id", r.payment_id.as_str()))
                                        fieldset class="fieldset" {
                                            legend class="text-caption" { (copy::MARKED_HOW) }
                                            div class="cluster" {
                                                label class="adm-check" {
                                                    input type="radio" name="method" value="cash_returned" checked[r.method == PaymentMethod::Cash];
                                                    span { (copy::MARKED_CASH) }
                                                }
                                                @if r.method == PaymentMethod::Qris {
                                                    label class="adm-check" {
                                                        input type="radio" name="method" value="gateway_dashboard" checked;
                                                        span { (copy::MARKED_DASHBOARD) }
                                                    }
                                                }
                                            }
                                        }
                                        (submit_busy(copy::MARK_REFUNDED, ButtonKind::Secondary, copy::SAVING))
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The card a flash key of this page belongs to (`?ok=` after a void or a refund mark).
fn flash_card(key: &str) -> Option<&'static str> {
    if key == ui_copy::flash::ORDER_VOIDED {
        Some("pesanan")
    } else if key == ui_copy::flash::REFUND_MARKED {
        Some("refunds")
    } else {
        None
    }
}

/// The largest quantity of the ranked list (at least 1).
fn top_max(top: &[pos_core::TopItem]) -> i64 {
    top.iter().map(|t| t.qty).max().unwrap_or(1).max(1)
}

/// One row of "Menu terlaris"; `report.js` builds the same markup on a live refresh.
fn rank_item(rank: usize, t: &pos_core::TopItem, max: i64) -> Markup {
    let w = t.qty * 1000 / max;
    html! {
        li class="adm-rank" {
            span class="adm-rank-no num" aria-hidden="true" { (rank) }
            div class="adm-rank-main" {
                p class="adm-rank-line" {
                    span class="adm-strong" { (t.name) }
                    span class="num" { (copy::portions(t.qty)) " \u{b7} " (rupiah(t.amount)) }
                }
                svg class="adm-rank-bar" viewBox="0 0 1000 12" preserveAspectRatio="none" aria-hidden="true" focusable="false" {
                    rect class="bar-series" x="0" y="0" width=(w.max(4)) height="12" {}
                }
            }
        }
    }
}

fn reason_label(r: RefundReason) -> &'static str {
    match r {
        RefundReason::Voided => copy::REASON_VOIDED,
        RefundReason::LatePayment => copy::REASON_LATE,
        RefundReason::DoublePayment => copy::REASON_DOUBLE,
    }
}

fn refund_method(raw: &str) -> Option<RefundMethod> {
    match raw {
        "cash_returned" => Some(RefundMethod::CashReturned),
        "gateway_dashboard" => Some(RefundMethod::GatewayDashboard),
        _ => None,
    }
}

/// `POST /staff/laporan`: `intent` = `void` (owner step-up, idempotent per order with the
/// form's key) and `mark-refunded` (owner only).
pub(crate) async fn post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    ip: ClientIp,
    known: Option<KnownDevice>,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form {
        Ok(StaffForm(f)) => f,
        Err(e) => return page_error(e).into_response(),
    };
    let date = f
        .opt("tanggal")
        .and_then(|d| pos_core::time::parse_business_date(d).ok());
    let back = |key: &str, anchor: &str| match &date {
        Some(d) => format!("{PAGE}?tanggal={d}&ok={key}#{anchor}"),
        None => format!("{PAGE}?ok={key}#{anchor}"),
    };
    let outcome: Result<String, Problems> = match f.intent() {
        "void" => match OrderId::parse(f.text("order_id")) {
            None => Err(Problems::from_error(
                AppError::coded(ErrorCode::NotFound),
                "void",
                |n| n.to_owned(),
            )),
            Some(order) => {
                let ctx = LoginContext {
                    client_ip: ip.0,
                    known_device: known,
                    user_agent_class: user_agent_class(&headers),
                };
                submit_void(&s, &who, ctx, &f, &order)
                    .await
                    .map(|()| back(ui_copy::flash::ORDER_VOIDED, "pesanan"))
            }
        },
        "mark-refunded" => match PaymentId::parse(f.text("payment_id")) {
            None => Err(Problems::from_error(
                AppError::coded(ErrorCode::NotFound),
                "refund",
                |n| n.to_owned(),
            )),
            Some(payment) => match refund_method(f.text("method")) {
                None => Err(Problems::from_error(
                    AppError::coded(ErrorCode::InvalidRequest),
                    "refund",
                    |n| n.to_owned(),
                )),
                Some(method) => {
                    refunds::mark_refunded(&s, &who, &payment, MarkRefundedRequest { method })
                        .await
                        .map(|_| back(ui_copy::flash::REFUND_MARKED, "refunds"))
                        .map_err(|e| Problems::from_error(e, "refund", |n| n.to_owned()))
                }
            },
        },
        _ => Err(Problems::from_error(
            AppError::coded(ErrorCode::InvalidRequest),
            "",
            |n| n.to_owned(),
        )),
    };
    match outcome {
        Ok(location) => see_other(&location),
        Err(p) => {
            let q = ReportQuery {
                tanggal: date,
                ok: None,
                void: None,
            };
            respond(&s, &who, &headers, &q, &p, Some(&f)).await
        }
    }
}

/// The void of the no-JS form: `refunds::void_order` with the form's idempotency key (one per
/// opened form, so a double submit replays) and [`void_form_digest`]. pos-core checks the
/// approving owner and the PIN (4.7, in that order after a missing PIN) and [`void_problems`]
/// puts its answer under the field it is about.
async fn submit_void(
    s: &AppState,
    who: &StaffSession,
    ctx: LoginContext,
    f: &Fields,
    order: &OrderId,
) -> Result<(), Problems> {
    let scope = format!("void:{order}");
    let req = VoidRequest {
        reason: f.opt("reason").map(str::to_owned),
        approver_staff_id: StaffId::parse(f.text("approver_staff_id")),
        step_up_pin: f.opt("step_up_pin").map(str::to_owned),
        refund: refund_method(f.text("refund")),
    };
    let key = IdempotencyKey::parse(f.text("idem")).ok().or_else(|| {
        pos_core::codes::device_token()
            .ok()
            .and_then(|k| IdempotencyKey::parse(&k).ok())
    });
    let Some(key) = key else {
        return Err(Problems::from_error(
            AppError::internal("idempotency key"),
            &scope,
            |n| n.to_owned(),
        ));
    };
    let idem = Idempotency {
        key: key.0,
        request_hash: void_form_digest(order, &req),
    };
    refunds::void_order(s, who, order, req, ctx, &idem)
        .await
        .map(|_| ())
        .map_err(|e| void_problems(e, &scope))
}

/// The idempotency digest of the no-JS void (4.6). The page path names no order, so the body is
/// the JSON that the dialog sends to `POST /api/admin/orders/{id}/void` plus `order_id`, hashed
/// with `http::request_hash_without_pin`, the rule `IdempotentJson` applies to that route: the
/// stored digest never carries the owner PIN (06 SEC-38, D24). A replay still needs the PIN:
/// `refunds::void_order` checks it before it reads the key.
fn void_form_digest(order: &OrderId, req: &VoidRequest) -> String {
    let body = serde_json::json!({
        "order_id": order,
        "reason": req.reason,
        "approver_staff_id": req.approver_staff_id,
        "step_up_pin": req.step_up_pin,
        "refund": req.refund,
    });
    request_hash_without_pin(&Method::POST, PAGE, body.to_string().as_bytes())
}

/// A void failure (DESIGN 7.7): field messages for the reason, the refund method and the
/// approving owner (pos-core's 422 on `approver_staff_id` when a manager names none of several
/// owners); an APPROVER_INVALID that names the approver (`details.field`: the chosen owner is no
/// longer an active owner, the PIN was not checked) goes under the owner as
/// [`copy::APPROVER_GONE`], without the catalogue banner, whose text is about a wrong PIN; a
/// missing PIN (STEP_UP_REQUIRED) puts C-22 under the PIN as [`copy::void_pin_needed`], the
/// dialog's text, without a banner that would say it twice; a wrong PIN and STAFF_LOCKED (lock
/// time) mark the PIN field with the catalogue text above.
fn void_problems(e: AppError, scope: &str) -> Problems {
    let code = e.error_code();
    let mut p = Problems::from_error(e, scope, |n| match n {
        "reason" => "void-reason".to_owned(),
        "refund" => "void-refund".to_owned(),
        "approver_staff_id" => "void-approver".to_owned(),
        _ => "void-pin".to_owned(),
    });
    if p.banner.as_ref().is_some_and(copy::names_the_approver) {
        p.banner = None;
        p.fields
            .push(("void-approver".to_owned(), copy::APPROVER_GONE.to_owned()));
    } else if code == ErrorCode::StepUpRequired {
        p.banner = None;
        p.fields
            .push(("void-pin".to_owned(), copy::void_pin_needed()));
    } else if let Some(message) = copy::pin_field_message(code, p.banner.as_ref()) {
        p.fields.push(("void-pin".to_owned(), message));
    }
    p
}

/// `GET /staff/laporan/{file}` (5.10, P7): `file` must be `YYYY-MM-DD.csv` (else 404, also
/// for a segment that is not UTF-8: 5.1 makes a malformed path value a 404, never axum's
/// `text/plain` 400); the date is validated by the service (422 REPORT_DATE_INVALID); UTF-8
/// with BOM, `attachment`, `nosniff`, `no-store`; audit `report.exported`.
pub(crate) async fn csv(
    who: Manager,
    State(s): State<AppState>,
    file: Result<Path<String>, PathRejection>,
) -> Response {
    let Ok(Path(file)) = file else {
        return not_found(PAGE);
    };
    let Some(date) = csv_date(&file) else {
        return not_found(PAGE);
    };
    match reports::daily_csv(&s, &who, date).await {
        Ok((filename, body)) => {
            let mut res = (StatusCode::OK, body).into_response();
            let h = res.headers_mut();
            h.insert(
                header::CONTENT_TYPE,
                HeaderValue::from_static("text/csv; charset=utf-8"),
            );
            if let Ok(v) = HeaderValue::from_str(&format!("attachment; filename=\"{filename}\"")) {
                h.insert(header::CONTENT_DISPOSITION, v);
            }
            h.insert(
                header::X_CONTENT_TYPE_OPTIONS,
                HeaderValue::from_static("nosniff"),
            );
            private_headers(h);
            res
        }
        Err(e) => page_error(e).into_response(),
    }
}

/// `^\d{4}-\d{2}-\d{2}\.csv$` (5.5): the date part, or `None`.
fn csv_date(file: &str) -> Option<&str> {
    let date = file.strip_suffix(".csv")?;
    let b = date.as_bytes();
    let shaped = b.len() == 10
        && b.iter().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                *c == b'-'
            } else {
                c.is_ascii_digit()
            }
        });
    shaped.then_some(date)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_names_follow_5_5() {
        assert_eq!(csv_date("2026-11-27.csv"), Some("2026-11-27"));
        assert_eq!(csv_date("2026-11-27.txt"), None);
        assert_eq!(csv_date("../pos.db"), None);
        assert_eq!(csv_date("2026-1-27.csv"), None);
        assert_eq!(csv_date("2026-11-27.csv.csv"), None);
        assert_eq!(csv_date("20261127.csv"), None);
    }

    #[test]
    fn percents_round_half_up() {
        assert_eq!(percent(1, 3), 33);
        assert_eq!(percent(2, 3), 67);
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(5, 10), 50);
    }

    #[test]
    fn neighbour_dates_stop_at_today() {
        // 2026-11-27 10:00 WIB
        let now = pos_core::testing::TEST_START_MS;
        let d = dates("2026-11-27", now, 420);
        assert_eq!(d.today, "2026-11-27");
        assert_eq!(d.yesterday, "2026-11-26");
        assert_eq!(d.prev.as_deref(), Some("2026-11-26"));
        assert_eq!(d.next, None, "no day after today");
        let past = dates("2026-11-25", now, 420);
        assert_eq!(past.next.as_deref(), Some("2026-11-26"));
    }
}
