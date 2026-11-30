//! S6 Meja & QR (BUILD_SPEC 10.2 S6, 03 S6): the table list with add, bulk add (at most 50,
//! with a confirmation that names the count), rename, deactivate, "Unduh QR" and "Ganti QR"
//! (acknowledgement first), the counter card, the printable A4 cards at `/staff/meja/cetak`
//! (`@page qr`, 6 or 8 per page) and the per-table QR image `/staff/meja/{id}/qr.svg`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::StaffSession;
use pos_core::http::StaffForm;
use pos_core::services::admin_tables;
use pos_core::{
    AppError, AppState, ErrorCode, TableId, TableInput, TablePatch, TableRangeInput, TableView,
};
use pos_ui::StaffNav;
use pos_ui::components::{
    ButtonKind, ButtonSize, ButtonSpec, ChipKind, FieldKind, FieldSpec, banner, button,
    empty_state, link_button, table_frame, text_field,
};
use pos_ui::copy as ui_copy;
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use serde::Deserialize;

use crate::copy;
use crate::form::Fields;
use crate::page::{
    Id, Manager, PageCtx, Problems, View, error_banner, flash, page_error, private_headers,
    see_other, with_flash,
};
use crate::parts::{active_chip, card, hidden, intent, long_date, primary, submit};

const PAGE: &str = "/staff/meja";
const PRINT: &str = "/staff/meja/cetak";
const SCRIPT: &str = "js/tables.js";
/// Most tables one bulk request adds (`admin_tables::MAX_TABLE_RANGE`).
const MAX_RANGE: i64 = 50;
/// Side of the inline print QR in CSS pixels (the card CSS sizes it to 42 mm on paper).
const CARD_QR_PX: u32 = 168;
/// Side of the downloadable QR image.
const FILE_QR_PX: u32 = 768;

fn form_of(form: Result<StaffForm<Fields>, AppError>) -> Result<Fields, Box<Response>> {
    form.map(|StaffForm(f)| f)
        .map_err(|e| Box::new(page_error(e).into_response()))
}

/// Query of `/staff/meja`: flash and, after "Ganti QR", the table whose card to print.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct TablesQuery {
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    meja: Option<String>,
}

/// The no-JS bulk add's confirmation step (`intent=bulk-check`).
struct RangeCheck {
    from: i64,
    to: i64,
    taken: Vec<i64>,
}

/// `GET /staff/meja` (S6 list).
pub(crate) async fn page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<TablesQuery>, QueryRejection>,
) -> Response {
    let q = q.map(|Query(v)| v).unwrap_or_default();
    respond(&s, &who, &headers, &q, &Problems::default(), None, None).await
}

async fn respond(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    q: &TablesQuery,
    problems: &Problems,
    draft: Option<&Fields>,
    range: Option<&RangeCheck>,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let tables = match admin_tables::list_tables(s, who).await {
        Ok(t) => t,
        Err(e) => return page_error(e).into_response(),
    };
    let body = body(&ctx, &tables, q, problems, draft, range);
    let numbers: Vec<i64> = tables.iter().map(|t| t.number).collect();
    let island = serde_json::json!({ "copy": copy::js_tables(), "numbers": numbers });
    ctx.render(
        View::new(StaffNav::Meja, StaffNav::Meja.title())
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

fn number_field(f: &Fields, name: &str, id: &str) -> Result<i64, Problems> {
    match f.int(name) {
        Ok(Some(n)) => Ok(n),
        Ok(None) => Err(Problems::field("", id, copy::TABLE_NUMBER_NEEDED)),
        Err(()) => Err(Problems::field("", id, copy::WHOLE_NUMBER)),
    }
}

fn scoped(mut p: Problems, scope: &str) -> Problems {
    p.scope = scope.to_owned();
    p
}

/// `POST /staff/meja`: `intent` = `create`, `bulk-check` (no-JS confirmation), `bulk`,
/// `rename`, `active`, `regenerate`.
pub(crate) async fn post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form_of(form) {
        Ok(f) => f,
        Err(r) => return *r,
    };
    let q = TablesQuery::default();
    let table = || TableId::parse(f.text("table_id"));
    let outcome: Result<String, Problems> = match f.intent() {
        "create" => {
            async {
                let number =
                    number_field(&f, "number", "table-number").map_err(|p| scoped(p, "create"))?;
                let req = TableInput {
                    number,
                    label: f.opt("label").map(str::to_owned),
                };
                let view = admin_tables::create_table(&s, &who, req)
                    .await
                    .map_err(|e| {
                        Problems::from_error(e, "create", |n| {
                            if n == "label" {
                                "table-label"
                            } else {
                                "table-number"
                            }
                            .to_owned()
                        })
                    })?;
                Ok(row_flash(ui_copy::flash::TABLE_CREATED, &view.id))
            }
            .await
        }
        "bulk-check" | "bulk" => {
            let range = async {
                let from = number_field(&f, "from", "bulk-from").map_err(|p| scoped(p, "bulk"))?;
                let to = number_field(&f, "to", "bulk-to").map_err(|p| scoped(p, "bulk"))?;
                if to < from {
                    return Err(Problems::field("bulk", "bulk-to", copy::RANGE_ORDER));
                }
                if to - from + 1 > MAX_RANGE {
                    return Err(Problems::field("bulk", "bulk-to", copy::RANGE_MAX));
                }
                Ok((from, to))
            }
            .await;
            match (f.intent(), range) {
                (_, Err(p)) => Err(p),
                ("bulk-check", Ok((from, to))) => {
                    let taken = match admin_tables::list_tables(&s, &who).await {
                        Ok(list) => list
                            .iter()
                            .map(|t| t.number)
                            .filter(|n| (from..=to).contains(n))
                            .collect(),
                        Err(e) => return page_error(e).into_response(),
                    };
                    let check = RangeCheck { from, to, taken };
                    return respond(
                        &s,
                        &who,
                        &headers,
                        &q,
                        &Problems::default(),
                        Some(&f),
                        Some(&check),
                    )
                    .await;
                }
                (_, Ok((from, to))) => {
                    admin_tables::create_table_range(&s, &who, TableRangeInput { from, to })
                        .await
                        .map(|_| with_flash(PAGE, ui_copy::flash::TABLES_CREATED, None))
                        .map_err(|e| {
                            Problems::from_error(e, "bulk", |n| {
                                if n == "from" { "bulk-from" } else { "bulk-to" }.to_owned()
                            })
                        })
                }
            }
        }
        "rename" => match table() {
            Some(id) => {
                let scope = format!("rename:{id}");
                admin_tables::update_table(
                    &s,
                    &who,
                    &id,
                    TablePatch {
                        label: Some(f.text("label").to_owned()),
                        is_active: None,
                    },
                )
                .await
                .map(|_| row_flash(ui_copy::flash::TABLE_SAVED, &id))
                .map_err(|e| Problems::from_error(e, &scope, |_| format!("table-label-{id}")))
            }
            None => Err(missing()),
        },
        "active" => match table() {
            Some(id) => admin_tables::update_table(
                &s,
                &who,
                &id,
                TablePatch {
                    label: None,
                    is_active: Some(f.flag("active")),
                },
            )
            .await
            .map(|_| row_flash(ui_copy::flash::TABLE_SAVED, &id))
            .map_err(|e| Problems::from_error(e, "active", |n| n.to_owned())),
            None => Err(missing()),
        },
        "regenerate" => match table() {
            Some(id) if !f.flag("ack") => Err(Problems::field(
                &format!("replace:{id}"),
                &format!("replace-ack-{id}"),
                copy::REPLACE_ACK_NEEDED,
            )),
            Some(id) => admin_tables::regenerate_table_token(&s, &who, &id)
                .await
                .map(|_| row_flash(ui_copy::flash::QR_REGENERATED, &id))
                .map_err(|e| Problems::from_error(e, &format!("replace:{id}"), |n| n.to_owned())),
            None => Err(missing()),
        },
        _ => Err(Problems::from_error(
            AppError::coded(ErrorCode::InvalidRequest),
            "",
            |n| n.to_owned(),
        )),
    };
    match outcome {
        Ok(location) => see_other(&location),
        Err(p) => respond(&s, &who, &headers, &q, &p, Some(&f), None).await,
    }
}

/// The redirect after a change of one table: its flash shows in a row under that table's row,
/// where the page opens (`#table-{id}`).
fn row_flash(key: &str, id: &TableId) -> String {
    format!("{PAGE}?ok={key}&meja={id}#table-{id}")
}

fn missing() -> Problems {
    Problems::from_error(AppError::coded(ErrorCode::NotFound), "", |n| n.to_owned())
}

fn body(
    ctx: &PageCtx,
    tables: &[TableView],
    q: &TablesQuery,
    problems: &Problems,
    draft: Option<&Fields>,
    range: Option<&RangeCheck>,
) -> Markup {
    let active = tables.iter().filter(|t| t.is_active).count();
    let flashed = q
        .meja
        .as_deref()
        .and_then(TableId::parse)
        .filter(|id| tables.iter().any(|t| t.id == *id));
    let bulk_flash = q.ok.as_deref() == Some(ui_copy::flash::TABLES_CREATED);
    // a banner shows next to the form that failed: the bulk card, a row, or the page top
    let in_place = problems.is("bulk")
        || problems.scope.starts_with("rename:")
        || problems.scope.starts_with("replace:");
    let draft_of = |scope: &str| draft.filter(|_| problems.is(scope));
    let row_flash = RowFlash {
        id: flashed.as_ref(),
        key: q.ok.as_deref(),
    };
    html! {
        div class="adm-page adm-tables" data-page="tables" {
            @if flashed.is_none() && !bulk_flash { (flash(q.ok.as_deref())) }
            @if let Some(e) = problems.banner.as_ref().filter(|_| !in_place) { (error_banner(e, PAGE)) }
            div class="adm-toolbar" {
                p class="adm-lede" { (copy::tables_summary(active, tables.len() - active)) }
                div class="cluster adm-actions" {
                    (link_button(copy::ADD_TABLE, "#tambah-meja", ButtonKind::Secondary, ButtonSize::Standard))
                    (link_button(copy::ADD_TABLES, "#tambah-beberapa", ButtonKind::Secondary, ButtonSize::Standard))
                    form id="cetak" method="get" action=(PRINT) class="adm-inline" data-print-form {
                        button class="btn btn-primary btn-lg" type="submit" data-print-count disabled[active == 0]
                            aria-describedby="print-reason" {
                            span class="btn-icon-slot" { (icon_with(Icon::Printer, IconWeight::Regular, IconSize::Sm, None)) }
                            span class="btn-label" data-print-label { (copy::print_cards(active)) }
                        }
                    }
                }
                p class="field-help" id="print-reason" data-print-reason hidden[active > 0] { (copy::PICK_AT_LEAST_ONE) }
            }
            section class="adm-card adm-counter" aria-labelledby="counter-title" {
                div class="stack stack-sm" {
                    h2 class="adm-card-title" id="counter-title" { (copy::COUNTER_QR) }
                    p class="text-muted" { (copy::COUNTER_QR_BODY) }
                }
                (link_button(copy::PRINT_COUNTER, &format!("{PRINT}?konter=1"), ButtonKind::Secondary, ButtonSize::Standard))
            }
            @if tables.is_empty() {
                (empty_state(Icon::QrCode, copy::NO_TABLES_TITLE, copy::NO_TABLES_BODY,
                    Some(link_button(copy::ADD_TABLE, "#tambah-meja", ButtonKind::Secondary, ButtonSize::Standard))))
            } @else {
                (table_frame(copy::TABLES_CAPTION, html! {
                    tr {
                        th scope="col" {
                            span class="sr-only" { (copy::PICK) }
                            label class="adm-pick" data-pick-all-label hidden {
                                input type="checkbox" class="adm-pick-all" data-pick-all aria-label=(copy::PICK_ALL);
                            }
                        }
                        th scope="col" class="num" { (copy::NUMBER) }
                        th scope="col" { (copy::TABLE_LABEL) }
                        th scope="col" { (copy::STATUS) }
                        th scope="col" { (copy::QR_ISSUED) }
                        th scope="col" { (copy::ACTION) }
                    }
                }, html! {
                    @for t in tables {
                        (row(ctx, t, problems, draft))
                        @if row_flash.id == Some(&t.id) { (row_flash.render(t)) }
                    }
                }))
            }
            div class="adm-form-grid" {
                (card("tambah-meja", copy::ADD_TABLE, html! {
                    form class="stack" method="post" action=(format!("{PAGE}#tambah-meja")) novalidate data-add-table {
                        (ctx.csrf_field())
                        (intent("create"))
                        (text_field(&FieldSpec {
                            id: "table-number", name: "number", label: copy::TABLE_NUMBER,
                            value: draft_of("create").map(|f| f.text("number")), kind: FieldKind::Number,
                            help: Some(copy::TABLE_NUMBER_HELP), required: true, maxlength: Some(3),
                            error: problems.of("table-number").filter(|_| problems.is("create")),
                            ..FieldSpec::default()
                        }))
                        (text_field(&FieldSpec {
                            id: "table-label", name: "label", label: copy::TABLE_LABEL_OPT,
                            value: draft_of("create").map(|f| f.text("label")),
                            help: Some(copy::TABLE_LABEL_HELP), maxlength: Some(20), autocomplete: Some("off"),
                            error: problems.of("table-label").filter(|_| problems.is("create")),
                            ..FieldSpec::default()
                        }))
                        (submit(copy::SAVE_TABLE, ButtonKind::Secondary))
                    }
                }))
                (card("tambah-beberapa", copy::ADD_TABLES, html! {
                    @if bulk_flash { (flash(q.ok.as_deref())) }
                    (bulk_form(ctx, problems, draft, range))
                }))
            }
        }
    }
}

/// The flash of a change to one table, as a full-width row under that table's row.
struct RowFlash<'a> {
    id: Option<&'a TableId>,
    key: Option<&'a str>,
}

impl RowFlash<'_> {
    fn render(&self, t: &TableView) -> Markup {
        let regenerated = self.key == Some(ui_copy::flash::QR_REGENERATED);
        html! {
            tr class="adm-row-flash" {
                td colspan="6" {
                    @if regenerated {
                        // a table cell has no gap of its own: the stack keeps the print action
                        // 8 px below the banner
                        div class="stack stack-sm" {
                            (crate::page::flash_text(&copy::regenerated(&t.label)))
                            p {
                                (link_button(&copy::print_card_of(&t.label), &format!("{PRINT}?ids={}", t.id), ButtonKind::Secondary, ButtonSize::Standard))
                            }
                        }
                    } @else {
                        (flash(self.key))
                    }
                }
            }
        }
    }
}

fn join(numbers: &[i64]) -> String {
    numbers
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

fn bulk_form(
    ctx: &PageCtx,
    problems: &Problems,
    draft: Option<&Fields>,
    range: Option<&RangeCheck>,
) -> Markup {
    let failed = problems.is("bulk");
    let value = |name: &str| {
        draft
            .filter(|_| failed || range.is_some())
            .map(|f| f.text(name).to_owned())
    };
    let from = value("from");
    let to = value("to");
    let banner_err = problems.banner.as_ref().filter(|_| failed);
    let taken = banner_err.and_then(|e| {
        (e.error_code() == ErrorCode::TableNumberTaken)
            .then(|| e.details())
            .flatten()
            .and_then(|d| d.get("numbers").cloned())
            .and_then(|n| serde_json::from_value::<Vec<i64>>(n).ok())
    });
    html! {
        @if let Some(e) = banner_err {
            div class="stack stack-sm" data-form-error {
                (error_banner(e, &format!("{PAGE}#tambah-beberapa")))
                @if let Some(numbers) = &taken {
                    p class="field-error adm-taken" { (copy::taken_numbers(&join(numbers))) }
                }
            }
        }
        form class="stack" method="post" action=(format!("{PAGE}#tambah-beberapa")) novalidate data-bulk-form {
            (ctx.csrf_field())
            input type="hidden" name="intent" value="bulk-check" data-bulk-intent;
            p class="field-help" { (copy::BULK_HELP) }
            div class="adm-two" {
                (text_field(&FieldSpec {
                    id: "bulk-from", name: "from", label: copy::FROM_NUMBER, value: from.as_deref(),
                    kind: FieldKind::Number, required: true, maxlength: Some(3),
                    error: problems.of("bulk-from").filter(|_| failed),
                    ..FieldSpec::default()
                }))
                (text_field(&FieldSpec {
                    id: "bulk-to", name: "to", label: copy::TO_NUMBER, value: to.as_deref(),
                    kind: FieldKind::Number, required: true, maxlength: Some(3),
                    error: problems.of("bulk-to").filter(|_| failed),
                    ..FieldSpec::default()
                }))
            }
            p class="adm-read-as" data-bulk-preview aria-live="polite" hidden {}
            span data-bulk-check { (submit(copy::CHECK_RANGE, ButtonKind::Secondary)) }
        }
        @if let Some(r) = range {
            @let n = r.to - r.from + 1;
            div class="adm-confirm stack stack-sm" data-bulk-confirm {
                @if r.taken.is_empty() {
                    p { (copy::bulk_preview(n, r.from, r.to)) }
                    form method="post" action=(PAGE) {
                        (ctx.csrf_field())
                        (intent("bulk"))
                        (hidden("from", &r.from.to_string()))
                        (hidden("to", &r.to.to_string()))
                        (primary(&copy::add_n_tables(n), copy::SAVING))
                    }
                } @else {
                    (banner(ChipKind::Warning, Icon::Warning, &copy::taken_numbers(&join(&r.taken)), Some(copy::RANGE_TAKEN), None))
                }
            }
        }
    }
}

fn row(ctx: &PageCtx, t: &TableView, problems: &Problems, draft: Option<&Fields>) -> Markup {
    let id = t.id.as_str();
    let rename_scope = format!("rename:{id}");
    let replace_scope = format!("replace:{id}");
    let label_id = format!("table-label-{id}");
    let ack_id = format!("replace-ack-{id}");
    let renaming = problems.is(&rename_scope);
    let replacing = problems.is(&replace_scope);
    let label_value = draft
        .filter(|_| renaming)
        .map_or(t.label.as_str(), |f| f.text("label"));
    html! {
        tr id=(format!("table-{id}")) data-table-id=(id) data-label=(t.label)
            data-active=(if t.is_active { "1" } else { "0" }) {
            td {
                label class="adm-pick" {
                    input type="checkbox" name="ids" value=(id) form="cetak" checked[t.is_active]
                        aria-label=(copy::pick_table(&t.label)) data-pick;
                }
            }
            td class="num" { (t.number) }
            td class="adm-strong" data-table-label { (t.label) }
            td data-table-status {
                span data-when="on" hidden[!t.is_active] { (active_chip(true)) }
                span data-when="off" hidden[t.is_active] { (active_chip(false)) }
            }
            td { time { (long_date(t.rotated_at, ctx.offset())) } }
            td {
                div class="adm-row-actions" {
                    details class="adm-disclosure" open[renaming] {
                        summary class="btn btn-ghost" aria-label=(format!("{} {}", copy::RENAME, t.label)) { (copy::RENAME) }
                        div class="adm-disclosure-body" {
                            @if let Some(e) = problems.banner.as_ref().filter(|_| renaming) {
                                (error_banner(e, &format!("{PAGE}#table-{id}")))
                            }
                            form class="stack stack-sm" method="post" action=(format!("{PAGE}#table-{id}")) novalidate {
                                (ctx.csrf_field()) (intent("rename")) (hidden("table_id", id))
                                (text_field(&FieldSpec {
                                    id: &label_id, name: "label", label: copy::TABLE_LABEL, value: Some(label_value),
                                    help: Some(copy::RENAME_NOTE), required: true, maxlength: Some(20),
                                    error: problems.of(&label_id).filter(|_| renaming), autocomplete: Some("off"),
                                    ..FieldSpec::default()
                                }))
                                div class="cluster" {
                                    (submit(copy::SAVE_NAME, ButtonKind::Secondary))
                                    button class="btn btn-ghost" type="button" data-disclosure-close hidden { (copy::CANCEL) }
                                }
                            }
                        }
                    }
                    form class="adm-inline" method="post" action=(format!("{PAGE}#table-{id}")) data-active-form {
                        (ctx.csrf_field()) (intent("active")) (hidden("table_id", id))
                        (hidden("active", if t.is_active { "0" } else { "1" }))
                        (button(&ButtonSpec::new(if t.is_active { copy::DEACTIVATE } else { copy::ACTIVATE })
                            .kind(ButtonKind::Secondary).submit().data(&[("action", "toggle-active")])))
                    }
                    a class="btn btn-ghost" href=(t.qr_svg_url) download=(format!("qr-meja-{}.svg", t.number))
                        aria-label=(format!("{} {}", copy::DOWNLOAD_QR, t.label)) {
                        span class="btn-icon-slot" { (icon_with(Icon::DownloadSimple, IconWeight::Regular, IconSize::Sm, None)) }
                        span class="btn-label" { (copy::DOWNLOAD_QR) }
                    }
                    details class="adm-disclosure" open[replacing] {
                        summary class="btn btn-ghost" aria-label=(format!("{} {}", copy::REPLACE_QR, t.label)) { (copy::REPLACE_QR) }
                        div class="adm-disclosure-body stack stack-sm" {
                            p class="adm-strong" { (copy::replace_title(&t.label)) }
                            p class="text-muted" { (copy::replace_body(&t.label)) }
                            @if let Some(e) = problems.banner.as_ref().filter(|_| replacing) {
                                (error_banner(e, &format!("{PAGE}#table-{id}")))
                            }
                            form class="stack stack-sm" method="post" action=(format!("{PAGE}#table-{id}")) data-replace-form {
                                (ctx.csrf_field()) (intent("regenerate")) (hidden("table_id", id))
                                label class="adm-check" for=(ack_id) {
                                    input type="checkbox" id=(ack_id) name="ack" value="1" required data-replace-ack
                                        aria-invalid=[problems.of(&ack_id).filter(|_| replacing).map(|_| "true")];
                                    span { (copy::replace_ack(&t.label)) }
                                }
                                @if let Some(msg) = problems.of(&ack_id).filter(|_| replacing) {
                                    p class="field-error" { (msg) }
                                }
                                div class="cluster" {
                                    button class="btn btn-ghost" type="button" data-disclosure-close data-initial-focus hidden { (copy::CANCEL) }
                                    (button(&ButtonSpec::new(&copy::replace_action(&t.label)).kind(ButtonKind::Danger).submit()))
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

// ================================================================ printable cards

/// `GET /staff/meja/cetak?ids={id}&ids={id}&per_page=6|8&konter=1`: A4 cards (`@page qr`);
/// without `ids` and `konter` every active table is printed.
pub(crate) async fn print_page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<Vec<(String, String)>>, QueryRejection>,
) -> Response {
    let pairs = q.map(|Query(v)| v).unwrap_or_default();
    let ctx = match PageCtx::load(&s, &who, &headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let tables = match admin_tables::list_tables(&s, &who).await {
        Ok(t) => t,
        Err(e) => return page_error(e).into_response(),
    };
    let ids: Vec<TableId> = pairs
        .iter()
        .filter(|(k, _)| k == "ids")
        .flat_map(|(_, v)| v.split(','))
        .filter_map(TableId::parse)
        .collect();
    let counter = pairs.iter().any(|(k, v)| k == "konter" && v == "1");
    let per_page = if pairs.iter().any(|(k, v)| k == "per_page" && v == "8") {
        8
    } else {
        6
    };
    let selected: Vec<&TableView> = if ids.is_empty() && !counter {
        tables.iter().filter(|t| t.is_active).collect()
    } else {
        tables.iter().filter(|t| ids.contains(&t.id)).collect()
    };
    let body = print_body(&ctx, &s, &selected, &ids, counter, per_page);
    let island = serde_json::json!({ "copy": copy::js_tables() });
    ctx.render(
        View::new(StaffNav::Meja, copy::PRINT_HEADING)
            .heading(copy::PRINT_HEADING)
            .script(SCRIPT)
            .data(&island),
        body,
    )
}

fn print_body(
    ctx: &PageCtx,
    s: &AppState,
    tables: &[&TableView],
    ids: &[TableId],
    counter: bool,
    per_page: u8,
) -> Markup {
    let host = s.config.public_base_url.host();
    let outlet = &ctx.brief.outlet;
    let counter_url = format!("{}/o/{}", s.config.public_base_url.as_str(), outlet.slug);
    let count = tables.len() + usize::from(counter);
    html! {
        div class="adm-page adm-print" data-page="tables-print" {
            div class="adm-print-toolbar no-print" {
                p class="adm-lede" { (copy::print_count(count)) }
                form class="cluster" method="get" action=(PRINT) data-layout-form {
                    @for id in ids { (hidden("ids", id.as_str())) }
                    @if counter { (hidden("konter", "1")) }
                    fieldset class="fieldset adm-per-page" {
                        legend { (copy::PER_PAGE) }
                        div class="cluster" {
                            @for n in [6u8, 8] {
                                label class="adm-check" {
                                    input type="radio" name="per_page" value=(n) checked[per_page == n] data-per-page;
                                    span { (n) }
                                }
                            }
                        }
                    }
                    span data-js-hide { (submit(copy::APPLY_LAYOUT, ButtonKind::Secondary)) }
                }
                div class="cluster" {
                    button class="btn btn-primary btn-lg" type="button" data-print hidden disabled[count == 0] {
                        span class="btn-icon-slot" { (icon_with(Icon::Printer, IconWeight::Regular, IconSize::Sm, None)) }
                        span class="btn-label" { (copy::PRINT) }
                    }
                    (link_button(copy::BACK_TO_TABLES, PAGE, ButtonKind::Secondary, ButtonSize::Standard))
                }
                p class="field-help" { (copy::PRINT_SCALE) }
            }
            @if count == 0 {
                (empty_state(Icon::Printer, copy::NOTHING_TO_PRINT, copy::NOTHING_TO_PRINT_BODY,
                    Some(link_button(copy::BACK_TO_TABLES, PAGE, ButtonKind::Secondary, ButtonSize::Standard))))
            } @else {
                div class=(format!("qr-print-sheet adm-sheet per-{per_page}")) data-sheet {
                    @if counter {
                        (qr_card(&outlet.display_name, copy::COUNTER_QR, copy::CARD_COUNTER_HEADLINE, &counter_url, copy::COUNTER_QR_ALT, host))
                    }
                    @for t in tables {
                        (qr_card(&outlet.display_name, &t.label, copy::CARD_TABLE_HEADLINE, &t.qr_url, &copy::card_qr_alt(&t.label), host))
                    }
                }
            }
        }
    }
}

fn qr_card(outlet: &str, label: &str, headline: &str, url: &str, alt: &str, host: &str) -> Markup {
    html! {
        article class="adm-qr-card" {
            div class="adm-qr-head" {
                p class="adm-qr-outlet" { (outlet) }
                p class="adm-qr-label" { (label) }
            }
            div class="adm-qr-body" {
                div class="adm-qr-text" {
                    p class="adm-qr-headline" { (headline) }
                    ol class="adm-qr-steps" {
                        @for step in copy::CARD_STEPS { li { (step) } }
                    }
                }
                div class="adm-qr-code" role="img" aria-label=(alt) {
                    @if let Some(svg) = pos_ui::qr::qr_svg(url, CARD_QR_PX) { (svg) }
                }
            }
            div class="adm-qr-foot" {
                p class="adm-qr-official" { (copy::card_official(host)) }
                p class="adm-qr-tamper" { (copy::CARD_TAMPER) }
            }
        }
    }
}

// ================================================================ QR image

/// `GET /staff/meja/{id}/qr.svg`: the QR of `{POS_PUBLIC_BASE_URL}/q/{token}` as an SVG file
/// (`no-store`, `nosniff`, a CSP that runs nothing).
pub(crate) async fn qr_svg(
    who: Manager,
    State(s): State<AppState>,
    Id(id): Id<TableId>,
) -> Response {
    let url = match admin_tables::table_qr_url(&s, &who, &id).await {
        Ok(u) => u,
        Err(e) => return page_error(e).into_response(),
    };
    let Some(svg) = pos_ui::qr::qr_svg(&url, FILE_QR_PX) else {
        return page_error(AppError::internal("table QR payload does not fit")).into_response();
    };
    let mut res = (StatusCode::OK, svg.into_string()).into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'none'; sandbox"),
    );
    private_headers(h);
    res
}
