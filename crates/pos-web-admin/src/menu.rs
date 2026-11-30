//! S5 Menu (BUILD_SPEC 10.2 S5, 03 S5): `/staff/menu` (categories with reorder, items with the
//! inline price edit and its interpretation line, the Ada or Habis switch, archive with undo),
//! `/staff/menu/baru` and `/staff/menu/{id}` (the item form, photo upload), and
//! `/staff/menu/opsi` (option groups). Every action has a no-JS form posting to the page path;
//! `menu-admin.js` turns them into instant updates over `/api/admin/**`.

use axum::extract::rejection::QueryRejection;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use maud::{Markup, html};
use pos_core::auth::StaffSession;
use pos_core::http::{StaffForm, StaffPhotoForm};
use pos_core::services::{admin_menu, kitchen};
use pos_core::{
    AppError, AppState, CategoryId, CategoryInput, CategoryView, ErrorCode, MenuItemAdminView,
    MenuItemId, MenuItemInput, MenuItemPatch, OptionGroupId, OptionGroupInput, OptionGroupView,
    OptionInput, SortInput,
};
use pos_ui::StaffNav;
use pos_ui::components::{
    ButtonKind, ButtonSize, ButtonSpec, ChipKind, FieldExtras, FieldKind, FieldSpec, SelectOption,
    SelectSpec, availability_switch, banner, button, dialog, empty_state, link_button,
    select_field, status_chip, text_field, text_field_with,
};
use pos_ui::copy as ui_copy;
use pos_ui::format::{PriceParseError, parse_rupiah_input};
use pos_ui::icons::{Icon, IconSize, IconWeight, icon_with};
use serde::Deserialize;

use crate::copy;
use crate::form::Fields;
use crate::page::{
    Id, Manager, PageCtx, Problems, View, error_banner, error_summary, flash, page_error,
    see_other, with_flash,
};
use crate::parts::{
    card, hidden, icon_submit, intent, primary, rupiah, submit, submit_busy, thumb,
};

const LIST: &str = "/staff/menu";
const OPTIONS: &str = "/staff/menu/opsi";
const SCRIPT: &str = "js/menu-admin.js";
/// Option rows a no-JS group form offers beyond the existing options.
const SPARE_OPTION_ROWS: usize = 3;
/// Highest option row index read from a group form (20 options of 3.8 plus blank rows).
const MAX_OPTION_ROWS: usize = 40;

/// The data island of the S5 pages: the script's copy.
fn island() -> serde_json::Value {
    serde_json::json!({ "copy": copy::js_menu() })
}

fn query<T: Default>(q: Result<Query<T>, QueryRejection>) -> T {
    q.map(|Query(v)| v).unwrap_or_default()
}

fn form_of(form: Result<StaffForm<Fields>, AppError>) -> Result<Fields, Box<Response>> {
    form.map(|StaffForm(f)| f)
        .map_err(|e| Box::new(page_error(e).into_response()))
}

/// The S5 price messages for a value `parse_rupiah_input` refuses (03 S5.5).
pub(crate) fn price_error(e: PriceParseError) -> &'static str {
    match e {
        PriceParseError::Empty => copy::PRICE_EMPTY,
        PriceParseError::Invalid => copy::PRICE_INVALID,
        PriceParseError::OutOfRange => copy::PRICE_RANGE,
    }
}

/// Query of `/staff/menu`: flash, category filter, search, availability filter, archive open.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct ListQuery {
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    kategori: Option<String>,
    #[serde(default)]
    q: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    arsip: Option<String>,
}

/// Query of the item and option pages.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct PageQuery {
    #[serde(default)]
    ok: Option<String>,
    #[serde(default)]
    foto: Option<String>,
    #[serde(default)]
    ubah: Option<String>,
}

struct MenuData {
    categories: Vec<CategoryView>,
    items: Vec<MenuItemAdminView>,
    groups: Vec<OptionGroupView>,
}

async fn load_menu(s: &AppState, who: &StaffSession) -> Result<MenuData, AppError> {
    Ok(MenuData {
        categories: admin_menu::list_categories(s, who).await?,
        items: admin_menu::list_menu_items(s, who).await?,
        groups: admin_menu::list_option_groups(s, who).await?,
    })
}

fn bad_request(scope: &str) -> Problems {
    Problems::from_error(AppError::coded(ErrorCode::InvalidRequest), scope, |f| {
        f.to_owned()
    })
}

fn not_found(scope: &str) -> Problems {
    Problems::from_error(AppError::coded(ErrorCode::NotFound), scope, |f| {
        f.to_owned()
    })
}

// ================================================================ /staff/menu

/// `GET /staff/menu` (S5 list).
pub(crate) async fn list_page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<ListQuery>, QueryRejection>,
) -> Response {
    let q = query(q);
    list_response(&s, &who, &headers, &q, &Problems::default(), None).await
}

async fn list_response(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    q: &ListQuery,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let data = match load_menu(s, who).await {
        Ok(d) => d,
        Err(e) => return page_error(e).into_response(),
    };
    let body = list_body(&ctx, &data, q, problems, draft);
    let island = island();
    ctx.render(
        View::new(StaffNav::Menu, StaffNav::Menu.title())
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

/// `POST /staff/menu`: the list's no-JS forms (`intent` = `price`, `availability`, `archive`,
/// `restore`, `category-create`, `category-rename`, `category-archive`, `category-move`).
pub(crate) async fn list_post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form_of(form) {
        Ok(f) => f,
        Err(r) => return *r,
    };
    let outcome = match f.intent() {
        "price" => post_price(&s, &who, &f).await,
        "availability" => post_availability(&s, &who, &f).await,
        "archive" => post_archive(&s, &who, &f).await,
        "restore" => post_restore(&s, &who, &f).await,
        "category-create" => post_category_create(&s, &who, &f).await,
        "category-rename" => post_category_rename(&s, &who, &f).await,
        "category-archive" => post_category_archive(&s, &who, &f).await,
        "category-move" => post_category_move(&s, &who, &f).await,
        _ => Err(bad_request("")),
    };
    match outcome {
        Ok(location) => see_other(&location),
        Err(problems) => {
            list_response(
                &s,
                &who,
                &headers,
                &ListQuery::default(),
                &problems,
                Some(&f),
            )
            .await
        }
    }
}

fn item_of(f: &Fields, scope: &str) -> Result<MenuItemId, Problems> {
    MenuItemId::parse(f.text("item_id")).ok_or_else(|| not_found(scope))
}

fn category_of(f: &Fields, scope: &str) -> Result<CategoryId, Problems> {
    CategoryId::parse(f.text("category_id")).ok_or_else(|| not_found(scope))
}

async fn post_price(s: &AppState, who: &StaffSession, f: &Fields) -> Result<String, Problems> {
    let id = item_of(f, "price")?;
    let scope = format!("price:{id}");
    let field = format!("price-{id}");
    let price = parse_rupiah_input(f.text("price"))
        .map_err(|e| Problems::field(&scope, &field, price_error(e)))?;
    let expected = f
        .int("expected_updated_at")
        .ok()
        .flatten()
        .ok_or_else(|| bad_request(&scope))?;
    let patch = MenuItemPatch {
        price: Some(price),
        expected_updated_at: expected,
        ..MenuItemPatch::default()
    };
    admin_menu::patch_menu_item(s, who, &id, patch)
        .await
        .map_err(|e| {
            Problems::from_error(e, &scope, |name| {
                if name == "price" {
                    field.clone()
                } else {
                    name.to_owned()
                }
            })
        })?;
    Ok(with_flash(
        LIST,
        ui_copy::flash::PRICE_SAVED,
        Some(&format!("item-{id}")),
    ))
}

async fn post_availability(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
) -> Result<String, Problems> {
    let id = item_of(f, "availability")?;
    let available = f.flag(&format!("avail-{id}"));
    kitchen::set_item_availability(s, who, &id, available)
        .await
        .map_err(|e| Problems::from_error(e, "availability", |n| n.to_owned()))?;
    Ok(with_flash(
        LIST,
        ui_copy::flash::AVAILABILITY_SAVED,
        Some(&format!("item-{id}")),
    ))
}

async fn post_archive(s: &AppState, who: &StaffSession, f: &Fields) -> Result<String, Problems> {
    let id = item_of(f, "archive")?;
    admin_menu::archive_menu_item(s, who, &id)
        .await
        .map_err(|e| Problems::from_error(e, "archive", |n| n.to_owned()))?;
    Ok(with_flash(
        "/staff/menu?arsip=1",
        ui_copy::flash::MENU_ARCHIVED,
        Some("arsip"),
    ))
}

async fn post_restore(s: &AppState, who: &StaffSession, f: &Fields) -> Result<String, Problems> {
    let id = item_of(f, "restore")?;
    admin_menu::restore_menu_item(s, who, &id)
        .await
        .map_err(|e| Problems::from_error(e, "restore", |n| n.to_owned()))?;
    Ok(with_flash(
        LIST,
        ui_copy::flash::MENU_RESTORED,
        Some(&format!("item-{id}")),
    ))
}

async fn post_category_create(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
) -> Result<String, Problems> {
    let req = CategoryInput {
        name: f.text("name").to_owned(),
        sort_order: None,
    };
    let view = admin_menu::create_category(s, who, req)
        .await
        .map_err(|e| Problems::from_error(e, "category-create", |_| "category-new".to_owned()))?;
    Ok(with_flash(
        LIST,
        ui_copy::flash::CATEGORY_SAVED,
        Some(&format!("cat-{}", view.id)),
    ))
}

async fn post_category_rename(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
) -> Result<String, Problems> {
    let id = category_of(f, "category-rename")?;
    let scope = format!("category-rename:{id}");
    let req = CategoryInput {
        name: f.text("name").to_owned(),
        sort_order: None,
    };
    admin_menu::update_category(s, who, &id, req)
        .await
        .map_err(|e| Problems::from_error(e, &scope, |_| format!("category-name-{id}")))?;
    Ok(with_flash(
        LIST,
        ui_copy::flash::CATEGORY_SAVED,
        Some(&format!("cat-{id}")),
    ))
}

async fn post_category_archive(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
) -> Result<String, Problems> {
    let id = category_of(f, "category-archive")?;
    admin_menu::archive_category(s, who, &id)
        .await
        .map_err(|e| Problems::from_error(e, &format!("category-rename:{id}"), |n| n.to_owned()))?;
    Ok(with_flash(LIST, ui_copy::flash::CATEGORY_ARCHIVED, None))
}

async fn post_category_move(
    s: &AppState,
    who: &StaffSession,
    f: &Fields,
) -> Result<String, Problems> {
    let id = category_of(f, "category-move")?;
    let up = f.text("direction") == "up";
    let mut ids: Vec<CategoryId> = admin_menu::list_categories(s, who)
        .await
        .map_err(|e| Problems::from_error(e, "category-move", |n| n.to_owned()))?
        .into_iter()
        .map(|c| c.id)
        .collect();
    let Some(pos) = ids.iter().position(|c| *c == id) else {
        return Err(not_found("category-move"));
    };
    let other = if up {
        pos.checked_sub(1)
    } else {
        Some(pos + 1).filter(|p| *p < ids.len())
    };
    if let Some(other) = other {
        ids.swap(pos, other);
        let req = SortInput {
            ids: ids.iter().map(|c| c.as_str().to_owned()).collect(),
        };
        admin_menu::sort_categories(s, who, req)
            .await
            .map_err(|e| Problems::from_error(e, "category-move", |n| n.to_owned()))?;
    }
    Ok(with_flash(
        LIST,
        ui_copy::flash::SORT_SAVED,
        Some(&format!("cat-{id}")),
    ))
}

fn list_body(
    ctx: &PageCtx,
    data: &MenuData,
    q: &ListQuery,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Markup {
    let live: Vec<&MenuItemAdminView> = data.items.iter().filter(|i| !i.archived).collect();
    let archived: Vec<&MenuItemAdminView> = data.items.iter().filter(|i| i.archived).collect();
    let sold_out = live.iter().filter(|i| !i.available).count();
    let category = q
        .kategori
        .as_deref()
        .and_then(CategoryId::parse)
        .filter(|id| data.categories.iter().any(|c| c.id == *id));
    let search = q.q.as_deref().map(str::trim).filter(|v| !v.is_empty());
    let status = match q.status.as_deref() {
        Some("ada") => "ada",
        Some("habis") => "habis",
        _ => "semua",
    };
    let needle = search.map(str::to_lowercase);
    let shown: Vec<&MenuItemAdminView> = live
        .iter()
        .copied()
        .filter(|i| category.as_ref().is_none_or(|c| i.category_id == *c))
        .filter(|i| match status {
            "ada" => i.available,
            "habis" => !i.available,
            _ => true,
        })
        .filter(|i| {
            needle
                .as_deref()
                .is_none_or(|n| i.name.to_lowercase().contains(n))
        })
        .collect();
    let category_name = |id: &CategoryId| {
        data.categories
            .iter()
            .find(|c| c.id == *id)
            .map_or("Kategori diarsipkan", |c| c.name.as_str())
    };
    let open_archive = q.arsip.is_some() || problems.is("restore");
    html! {
        div class="adm-page adm-menu" data-page="menu-list" {
            (flash(q.ok.as_deref()))
            @if let Some(e) = &problems.banner { (error_banner(e, LIST)) }
            div class="adm-toolbar" {
                p class="adm-lede" data-menu-summary { (copy::menu_summary(live.len(), sold_out)) }
                div class="cluster adm-actions" {
                    @if data.categories.is_empty() {
                        (button(&ButtonSpec::new(copy::ADD_MENU).kind(ButtonKind::Primary).size(ButtonSize::Large).disabled(true).described_by("need-category")))
                    } @else {
                        (link_button(copy::ADD_MENU, "/staff/menu/baru", ButtonKind::Primary, ButtonSize::Large))
                    }
                    (link_button(copy::MANAGE_OPTIONS, OPTIONS, ButtonKind::Secondary, ButtonSize::Standard))
                }
                @if data.categories.is_empty() {
                    p class="field-help" id="need-category" { (copy::NEED_CATEGORY) }
                }
            }
            div class="adm-split" {
                (category_pane(ctx, data, category.as_ref(), live.len(), problems, draft))
                section class="adm-pane adm-items" aria-labelledby="items-heading" {
                    h2 class="adm-pane-title" id="items-heading" {
                        @if let Some(c) = &category { (category_name(c)) } @else { (copy::ITEMS_CAPTION) }
                    }
                    (filter_bar(category.as_ref(), search, status))
                    @if live.is_empty() {
                        @if data.categories.is_empty() {
                            (empty_state(Icon::ForkKnife, copy::EMPTY_MENU_TITLE, copy::EMPTY_CATEGORIES_BODY, None))
                        } @else if !archived.is_empty() {
                            (empty_state(Icon::ForkKnife, copy::ALL_ARCHIVED_TITLE, &copy::all_archived_body(archived.len()),
                                Some(link_button(copy::SHOW_ARCHIVED, &format!("{LIST}?arsip=1#arsip"), ButtonKind::Secondary, ButtonSize::Standard))))
                        } @else {
                            (empty_state(Icon::ForkKnife, copy::EMPTY_MENU_TITLE, copy::EMPTY_MENU_BODY,
                                Some(link_button(copy::ADD_MENU, "/staff/menu/baru", ButtonKind::Secondary, ButtonSize::Standard))))
                        }
                    } @else {
                        ul class="adm-item-list" role="list" data-item-list {
                            @for item in &live {
                                (item_row(ctx, item, category_name(&item.category_id), problems, draft,
                                    !shown.iter().any(|s| s.id == item.id)))
                            }
                        }
                        p class="adm-empty-note" data-empty="search" hidden[!(shown.is_empty() && search.is_some())] {
                            span data-empty-text { (copy::no_result(search.unwrap_or_default())) }
                            " "
                            a href=(LIST) data-clear-search { (copy::CLEAR_SEARCH) }
                        }
                        p class="adm-empty-note" data-empty="habis" hidden[!(shown.is_empty() && status == "habis" && search.is_none())] {
                            (copy::NO_SOLD_OUT)
                        }
                        @if let Some(c) = &category {
                            @if shown.is_empty() && search.is_none() && status == "semua" {
                                div class="adm-empty-note" {
                                    p { (copy::empty_category(category_name(c))) }
                                    (link_button(&copy::add_menu_to(category_name(c)), &format!("/staff/menu/baru?kategori={c}"), ButtonKind::Secondary, ButtonSize::Standard))
                                }
                            }
                        }
                    }
                    @if !archived.is_empty() {
                        details class="adm-archived" id="arsip" open[open_archive] {
                            summary class="adm-archived-summary" {
                                span class="adm-caret" aria-hidden="true" { (icon_with(Icon::CaretRight, IconWeight::Regular, IconSize::Sm, None)) }
                                span { (copy::archived_heading(archived.len())) }
                            }
                            p class="text-muted" { (copy::ARCHIVED_NOTE) }
                            ul class="adm-item-list" role="list" data-archived-list {
                                @for item in &archived {
                                    li class="item-row adm-item is-archived" id=(format!("item-{}", item.id)) data-item-id=(item.id) {
                                        (thumb(item.thumb_url.as_deref(), &item.name, 44))
                                        div class="adm-item-main" {
                                            span class="item-row-name" { (item.name) }
                                            p class="text-caption text-muted" { (category_name(&item.category_id)) " \u{b7} " (rupiah(item.price)) }
                                        }
                                        div class="item-row-side adm-item-side" {
                                            form method="post" action=(LIST) data-restore-form {
                                                (ctx.csrf_field())
                                                (intent("restore"))
                                                (hidden("item_id", item.id.as_str()))
                                                (submit(copy::RESTORE_MENU, ButtonKind::Secondary))
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            template id="tpl-undo-label" { (ui_copy::UNDO) }
        }
    }
}

fn category_pane(
    ctx: &PageCtx,
    data: &MenuData,
    current: Option<&CategoryId>,
    total: usize,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Markup {
    let last = data.categories.len().saturating_sub(1);
    let new_value = draft
        .filter(|_| problems.is("category-create"))
        .map(|f| f.text("name"));
    html! {
        aside class="adm-pane adm-categories" aria-labelledby="cat-heading" {
            h2 class="adm-pane-title" id="cat-heading" { (copy::CATEGORIES) }
            ul class="adm-cat-list" role="list" data-category-list {
                li class="adm-cat" {
                    a class="adm-cat-link" href=(LIST) aria-current=[current.is_none().then_some("page")] data-count-all=(total) {
                        (copy::all_count(total))
                    }
                }
                @for (i, c) in data.categories.iter().enumerate() {
                    @let scope = format!("category-rename:{}", c.id);
                    @let failed = problems.is(&scope);
                    li class="adm-cat" id=(format!("cat-{}", c.id)) data-category-id=(c.id) {
                        a class="adm-cat-link" href=(format!("/staff/menu?kategori={}", c.id))
                            aria-current=[(current == Some(&c.id)).then_some("page")] {
                            span class="adm-cat-name" data-category-name { (c.name) }
                            span class="adm-count" data-count=(c.item_count) { "(" (c.item_count) ")" }
                        }
                        div class="adm-cat-tools" {
                            form method="post" action=(LIST) class="adm-inline" data-move-form {
                                (ctx.csrf_field())
                                (intent("category-move"))
                                (hidden("category_id", c.id.as_str()))
                                (hidden("direction", "up"))
                                @if i == 0 {
                                    button class="btn btn-icon btn-ghost" type="submit" disabled aria-label=(copy::move_up(&c.name)) title=(copy::move_up(&c.name)) data-move="up" {
                                        (icon_with(Icon::CaretUp, IconWeight::Regular, IconSize::Md, None))
                                    }
                                } @else {
                                    button class="btn btn-icon btn-ghost" type="submit" aria-label=(copy::move_up(&c.name)) title=(copy::move_up(&c.name)) data-move="up" {
                                        (icon_with(Icon::CaretUp, IconWeight::Regular, IconSize::Md, None))
                                    }
                                }
                            }
                            form method="post" action=(LIST) class="adm-inline" data-move-form {
                                (ctx.csrf_field())
                                (intent("category-move"))
                                (hidden("category_id", c.id.as_str()))
                                (hidden("direction", "down"))
                                button class="btn btn-icon btn-ghost" type="submit" disabled[i == last]
                                    aria-label=(copy::move_down(&c.name)) title=(copy::move_down(&c.name)) data-move="down" {
                                    (icon_with(Icon::CaretDown, IconWeight::Regular, IconSize::Md, None))
                                }
                            }
                            details class="adm-disclosure" open[failed] {
                                summary class="btn btn-ghost" aria-label=(format!("{} {}", copy::RENAME, c.name)) {
                                    (icon_with(Icon::PencilSimple, IconWeight::Regular, IconSize::Sm, None))
                                    span class="adm-hide-sm" { (copy::RENAME) }
                                }
                                div class="adm-disclosure-body stack stack-sm" {
                                    form method="post" action=(format!("{LIST}#cat-{}", c.id)) class="stack stack-sm" novalidate {
                                        (ctx.csrf_field())
                                        (intent("category-rename"))
                                        (hidden("category_id", c.id.as_str()))
                                        @let id = format!("category-name-{}", c.id);
                                        @let value = draft.filter(|_| failed).map_or(c.name.as_str(), |f| f.text("name"));
                                        (text_field(&FieldSpec {
                                            id: &id, name: "name", label: copy::CATEGORY_NAME, value: Some(value),
                                            required: true, maxlength: Some(30), error: problems.of(&id).filter(|_| failed),
                                            ..FieldSpec::default()
                                        }))
                                        (submit(copy::SAVE_CATEGORY, ButtonKind::Secondary))
                                    }
                                    @if c.item_count == 0 {
                                        form method="post" action=(format!("{LIST}#cat-{}", c.id)) {
                                            (ctx.csrf_field())
                                            (intent("category-archive"))
                                            (hidden("category_id", c.id.as_str()))
                                            (submit(copy::ARCHIVE_CATEGORY, ButtonKind::DangerGhost))
                                        }
                                    } @else {
                                        p class="field-help" { (copy::category_not_empty(&c.name, c.item_count)) }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            form method="post" action=(format!("{LIST}#kategori-baru")) class="adm-add-category stack stack-sm" novalidate data-category-create id="kategori-baru" {
                (ctx.csrf_field())
                (intent("category-create"))
                (text_field(&FieldSpec {
                    id: "category-new", name: "name", label: copy::CATEGORY_NAME, value: new_value,
                    help: Some(copy::CATEGORY_NAME_HELP), required: true, maxlength: Some(30),
                    error: problems.of("category-new"),
                    ..FieldSpec::default()
                }))
                (submit(copy::ADD_CATEGORY, ButtonKind::Secondary))
            }
        }
    }
}

fn filter_bar(category: Option<&CategoryId>, search: Option<&str>, status: &str) -> Markup {
    let href = |s: &str| {
        let mut params = Vec::new();
        if let Some(c) = category {
            params.push(format!("kategori={c}"));
        }
        if s != "semua" {
            params.push(format!("status={s}"));
        }
        if params.is_empty() {
            LIST.to_owned()
        } else {
            format!("{LIST}?{}", params.join("&"))
        }
    };
    html! {
        form class="adm-filter" method="get" action=(LIST) role="search" data-filter-form {
            @if let Some(c) = category { (hidden("kategori", c.as_str())) }
            @if status != "semua" { (hidden("status", status)) }
            div class="adm-filter-search" {
                (text_field(&FieldSpec {
                    id: "menu-search", name: "q", label: copy::SEARCH_MENU, value: search,
                    kind: FieldKind::Search, autocomplete: Some("off"),
                    ..FieldSpec::default()
                }))
                span data-js-hide { (submit(copy::SEARCH_SUBMIT, ButtonKind::Secondary)) }
            }
            div class="adm-pills" role="group" aria-label=(copy::FILTER_LABEL) {
                @for (key, label) in [("semua", copy::FILTER_ALL), ("ada", ui_copy::AVAILABLE), ("habis", ui_copy::SOLD_OUT)] {
                    a class="adm-pill" href=(href(key)) data-filter=(key)
                        aria-current=[(status == key).then_some("true")] { (label) }
                }
            }
        }
    }
}

fn item_row(
    ctx: &PageCtx,
    item: &MenuItemAdminView,
    category: &str,
    problems: &Problems,
    draft: Option<&Fields>,
    filtered_out: bool,
) -> Markup {
    let id = item.id.as_str();
    let price_scope = format!("price:{id}");
    let price_failed = problems.is(&price_scope);
    let price_id = format!("price-{id}");
    let price_text = rupiah(item.price);
    let price_value = draft
        .filter(|_| price_failed)
        .map(|f| f.text("price").to_owned())
        .unwrap_or_else(|| item.price.to_string());
    let groups = if item.option_group_ids.is_empty() {
        copy::NO_GROUPS.to_owned()
    } else {
        copy::group_count(item.option_group_ids.len())
    };
    let switch_name = format!("avail-{id}");
    html! {
        li class="item-row adm-item" id=(format!("item-{id}")) data-item-id=(id)
            data-name=(item.name.to_lowercase()) data-category-id=(item.category_id)
            data-available=(if item.available { "1" } else { "0" })
            data-updated-at=(item.updated_at) data-price=(item.price) hidden[filtered_out] {
            (thumb(item.thumb_url.as_deref(), &item.name, 44))
            div class="adm-item-main" {
                a class="item-row-name" href=(format!("/staff/menu/{id}")) { (item.name) }
                p class="text-caption text-muted" { (category) " \u{b7} " (groups) }
                span data-soldout-chip hidden[item.available] {
                    (status_chip(ChipKind::Warning, Icon::Prohibit, ui_copy::SOLD_OUT_TODAY))
                }
            }
            div class="item-row-side adm-item-side" {
                details class="adm-price" data-price-editor open[price_failed] {
                    summary class="adm-price-button" aria-label=(copy::price_button(&item.name, &price_text)) {
                        span class="price num" data-price-text { (price_text) }
                        (icon_with(Icon::PencilSimple, IconWeight::Regular, IconSize::Sm, None))
                    }
                    form class="adm-price-form stack stack-sm" method="post" action=(format!("{LIST}#item-{}", item.id)) novalidate data-price-form {
                        (ctx.csrf_field())
                        (intent("price"))
                        (hidden("item_id", id))
                        (hidden("expected_updated_at", &item.updated_at.to_string()))
                        (text_field_with(&FieldSpec {
                            id: &price_id, name: "price", label: copy::NEW_PRICE, value: Some(&price_value),
                            kind: FieldKind::Money, required: true, autocomplete: Some("off"),
                            error: problems.of(&price_id).filter(|_| price_failed),
                            ..FieldSpec::default()
                        }, &FieldExtras { enterkeyhint: Some("done"), ..FieldExtras::default() }))
                        p class="adm-read-as text-caption" data-price-preview aria-live="polite" {
                            (copy::price_read_as(&price_text))
                        }
                        p class="adm-caution" data-price-caution role="status" hidden {}
                        @if price_failed {
                            @if let Some(e) = &problems.banner { (error_banner(e, &format!("{LIST}#item-{id}"))) }
                        }
                        div class="cluster" {
                            (submit_busy(copy::SAVE_PRICE, ButtonKind::Primary, copy::SAVING))
                            button class="btn btn-ghost" type="button" data-price-cancel { (copy::CANCEL) }
                        }
                    }
                }
                form class="adm-avail" method="post" action=(format!("{LIST}#item-{}", item.id)) data-availability-form {
                    (ctx.csrf_field())
                    (intent("availability"))
                    (hidden("item_id", id))
                    (availability_switch(&switch_name, &item.name, item.available))
                    span data-js-hide { (submit(copy::SAVE_AVAILABILITY, ButtonKind::Secondary)) }
                }
                (link_button_named(ui_copy::EDIT, &format!("/staff/menu/{id}"), &copy::edit_item(&item.name)))
            }
            // its own grid cell: the destructive action keeps one place on every row (UX-21)
            div class="adm-item-archive" {
                form method="post" action=(LIST) class="adm-inline" data-archive-form {
                    (ctx.csrf_field())
                    (intent("archive"))
                    (hidden("item_id", id))
                    (icon_submit(Icon::Trash, &copy::archive_item(&item.name), ButtonKind::DangerGhost, "archive"))
                }
            }
        }
    }
}

/// A secondary link button whose accessible name adds context ("Ubah Es Teh Manis"; WCAG 2.5.3:
/// the name starts with the visible label).
fn link_button_named(label: &str, href: &str, name: &str) -> Markup {
    pos_ui::components::button_with(
        &ButtonSpec::new(label)
            .kind(ButtonKind::Secondary)
            .link(href),
        &pos_ui::components::ButtonExtras {
            block: false,
            aria_label: Some(name),
        },
    )
}

// ================================================================ item form

/// `GET /staff/menu/baru` (create form; `?kategori=` preselects a category).
pub(crate) async fn new_page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<NewQuery>, QueryRejection>,
) -> Response {
    let q = query(q);
    item_response(
        &s,
        &who,
        &headers,
        None,
        &Problems::default(),
        None,
        &ItemFlags {
            preselect: q.kategori.as_deref().and_then(CategoryId::parse),
            ..ItemFlags::default()
        },
    )
    .await
}

/// Query of the create page.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct NewQuery {
    #[serde(default)]
    kategori: Option<String>,
}

#[derive(Debug, Default)]
struct ItemFlags {
    flash: Option<String>,
    photo_failed: bool,
    preselect: Option<CategoryId>,
}

/// `POST /staff/menu/baru`: creates the item and opens its page, where the photo can be added
/// (no JS) or was uploaded right after (JS).
pub(crate) async fn new_post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form_of(form) {
        Ok(f) => f,
        Err(r) => return *r,
    };
    let outcome = async {
        let parsed = parse_item(&f)?;
        let category = parsed
            .category
            .ok_or_else(|| Problems::field("save", "item-category", copy::CHOOSE_CATEGORY_ERROR))?;
        let input = MenuItemInput {
            category_id: category,
            name: parsed.name,
            description: parsed.description,
            price: parsed.price,
            prep_minutes: parsed.prep,
            sort_order: None,
            option_group_ids: parsed.groups,
        };
        admin_menu::create_menu_item(&s, &who, input)
            .await
            .map_err(|e| Problems::from_error(e, "save", item_field))
    }
    .await;
    match outcome {
        Ok(view) => see_other(&with_flash(
            &format!("/staff/menu/{}", view.id),
            ui_copy::flash::MENU_CREATED,
            None,
        )),
        Err(p) => {
            item_response(
                &s,
                &who,
                &headers,
                None,
                &p,
                Some(&f),
                &ItemFlags::default(),
            )
            .await
        }
    }
}

/// `GET /staff/menu/{id}` (edit form).
pub(crate) async fn item_page(
    who: Manager,
    State(s): State<AppState>,
    Id(id): Id<MenuItemId>,
    headers: HeaderMap,
    q: Result<Query<PageQuery>, QueryRejection>,
) -> Response {
    let q = query(q);
    item_response(
        &s,
        &who,
        &headers,
        Some(&id),
        &Problems::default(),
        None,
        &ItemFlags {
            flash: q.ok,
            photo_failed: q.foto.as_deref() == Some("gagal"),
            preselect: None,
        },
    )
    .await
}

/// `POST /staff/menu/{id}`: `intent` = `save`, `archive`, `restore`, `photo-delete`,
/// `sold-out` ("Tandai Habis Saja").
pub(crate) async fn item_post(
    who: Manager,
    State(s): State<AppState>,
    Id(id): Id<MenuItemId>,
    headers: HeaderMap,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form_of(form) {
        Ok(f) => f,
        Err(r) => return *r,
    };
    let page = format!("/staff/menu/{id}");
    let outcome: Result<String, Problems> = match f.intent() {
        "save" => {
            async {
                let parsed = parse_item(&f)?;
                let expected = f
                    .int("expected_updated_at")
                    .ok()
                    .flatten()
                    .ok_or_else(|| bad_request("save"))?;
                let category = parsed.category.ok_or_else(|| {
                    Problems::field("save", "item-category", copy::CHOOSE_CATEGORY_ERROR)
                })?;
                let patch = MenuItemPatch {
                    category_id: Some(category),
                    name: Some(parsed.name),
                    description: Some(parsed.description),
                    price: Some(parsed.price),
                    prep_minutes: Some(parsed.prep),
                    sort_order: None,
                    option_group_ids: Some(parsed.groups),
                    expected_updated_at: expected,
                };
                admin_menu::patch_menu_item(&s, &who, &id, patch)
                    .await
                    .map_err(|e| Problems::from_error(e, "save", item_field))?;
                Ok(with_flash(
                    LIST,
                    ui_copy::flash::MENU_SAVED,
                    Some(&format!("item-{id}")),
                ))
            }
            .await
        }
        "archive" => admin_menu::archive_menu_item(&s, &who, &id)
            .await
            .map(|_| {
                with_flash(
                    "/staff/menu?arsip=1",
                    ui_copy::flash::MENU_ARCHIVED,
                    Some("arsip"),
                )
            })
            .map_err(|e| Problems::from_error(e, "archive", |n| n.to_owned())),
        "restore" => admin_menu::restore_menu_item(&s, &who, &id)
            .await
            .map(|_| with_flash(&page, ui_copy::flash::MENU_RESTORED, None))
            .map_err(|e| Problems::from_error(e, "restore", |n| n.to_owned())),
        "photo-delete" => admin_menu::delete_menu_photo(&s, &who, &id)
            .await
            .map(|_| with_flash(&page, ui_copy::flash::PHOTO_REMOVED, Some("foto")))
            .map_err(|e| Problems::from_error(e, "photo", |_| "item-photo".to_owned())),
        "sold-out" => kitchen::set_item_availability(&s, &who, &id, false)
            .await
            .map(|_| {
                with_flash(
                    LIST,
                    ui_copy::flash::AVAILABILITY_SAVED,
                    Some(&format!("item-{id}")),
                )
            })
            .map_err(|e| Problems::from_error(e, "archive", |n| n.to_owned())),
        _ => Err(bad_request("")),
    };
    match outcome {
        Ok(location) => see_other(&location),
        Err(p) => {
            item_response(
                &s,
                &who,
                &headers,
                Some(&id),
                &p,
                Some(&f),
                &ItemFlags::default(),
            )
            .await
        }
    }
}

/// `POST /staff/menu/{id}/foto`: the no-JS photo form (5.9; `_csrf` first, then `photo`),
/// `303` back to the item page, or the page again with the C-23 or C-24 message under the photo
/// field.
pub(crate) async fn photo_post(
    who: Manager,
    State(s): State<AppState>,
    Id(id): Id<MenuItemId>,
    headers: HeaderMap,
    form: Result<StaffPhotoForm, AppError>,
) -> Response {
    let outcome = match form {
        Ok(photo) => admin_menu::upload_menu_photo(&s, &who, &id, photo.bytes)
            .await
            .map(|_| ()),
        Err(e) => Err(e),
    };
    match outcome {
        Ok(()) => see_other(&with_flash(
            &format!("/staff/menu/{id}"),
            ui_copy::flash::PHOTO_SAVED,
            Some("foto"),
        )),
        Err(e)
            if matches!(
                e.error_code(),
                ErrorCode::CsrfRejected | ErrorCode::Forbidden | ErrorCode::NotFound
            ) =>
        {
            page_error(e).into_response()
        }
        Err(e) => {
            let status = e.error_code().status();
            let message = e.message();
            let mut p = Problems::from_error(e, "photo", |_| "item-photo".to_owned());
            if p.banner.is_some() {
                p.banner = None;
                p.fields = vec![("item-photo".to_owned(), message)];
            }
            p.status = Some(status);
            item_response(
                &s,
                &who,
                &headers,
                Some(&id),
                &p,
                None,
                &ItemFlags::default(),
            )
            .await
        }
    }
}

/// The service's JSON paths of an item request, as the form field ids.
fn item_field(name: &str) -> String {
    match name {
        "category_id" => "item-category",
        "price" => "item-price",
        "description" => "item-description",
        "prep_minutes" => "item-prep",
        "option_group_ids" => "item-groups",
        _ => "item-name",
    }
    .to_owned()
}

#[derive(Debug)]
struct ParsedItem {
    category: Option<CategoryId>,
    name: String,
    description: Option<String>,
    price: i64,
    prep: Option<i64>,
    groups: Vec<OptionGroupId>,
}

/// Reads the item form. Values the service cannot take (an unreadable price or number, no
/// category) are reported together with the pos-core field rules for name and description, so
/// one submit shows every message (03 AC-S5-05).
fn parse_item(f: &Fields) -> Result<ParsedItem, Problems> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let mut push = |id: &str, e: AppError| {
        if let AppError::Validation(list) = e {
            for item in list {
                fields.push((id.to_owned(), item.message));
            }
        }
    };
    let name = match pos_core::text::MENU_ITEM_NAME.required("name", f.text("name")) {
        Ok(n) => n,
        Err(e) => {
            push("item-name", e);
            String::new()
        }
    };
    let description =
        match pos_core::text::ITEM_DESCRIPTION.optional("description", f.opt("description")) {
            Ok(d) => d,
            Err(e) => {
                push("item-description", e);
                None
            }
        };
    let category = CategoryId::parse(f.text("category_id"));
    if category.is_none() {
        fields.push((
            "item-category".to_owned(),
            copy::CHOOSE_CATEGORY_ERROR.to_owned(),
        ));
    }
    let price = match parse_rupiah_input(f.text("price")) {
        Ok(p) => p,
        Err(e) => {
            fields.push(("item-price".to_owned(), price_error(e).to_owned()));
            0
        }
    };
    let prep = match f.int("prep_minutes") {
        Ok(p) => p,
        Err(()) => {
            fields.push(("item-prep".to_owned(), copy::WHOLE_NUMBER.to_owned()));
            None
        }
    };
    let mut groups = Vec::new();
    for raw in f.all("group") {
        match OptionGroupId::parse(raw) {
            Some(g) => groups.push(g),
            None => fields.push(("item-groups".to_owned(), copy::GROUPS_INVALID.to_owned())),
        }
    }
    if fields.is_empty() {
        Ok(ParsedItem {
            category,
            name,
            description,
            price,
            prep,
            groups,
        })
    } else {
        Err(Problems {
            fields,
            banner: None,
            status: Some(StatusCode::UNPROCESSABLE_ENTITY),
            scope: "save".to_owned(),
        })
    }
}

async fn item_response(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    id: Option<&MenuItemId>,
    problems: &Problems,
    draft: Option<&Fields>,
    flags: &ItemFlags,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let data = match load_menu(s, who).await {
        Ok(d) => d,
        Err(e) => return page_error(e).into_response(),
    };
    let item = match id {
        Some(id) => match admin_menu::get_menu_item(s, who, id).await {
            Ok(v) => Some(v),
            Err(e) => return page_error(e).into_response(),
        },
        None => None,
    };
    let heading = item.as_ref().map_or_else(
        || copy::ADD_MENU.to_owned(),
        |i| copy::edit_heading(&i.name),
    );
    let body = item_body(&ctx, &data, item.as_ref(), problems, draft, flags);
    let island = island();
    ctx.render(
        View::new(StaffNav::Menu, &heading)
            .heading(&heading)
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

fn item_body(
    ctx: &PageCtx,
    data: &MenuData,
    item: Option<&MenuItemAdminView>,
    problems: &Problems,
    draft: Option<&Fields>,
    flags: &ItemFlags,
) -> Markup {
    let editing = item.is_some();
    let action = item.map_or_else(
        || "/staff/menu/baru".to_owned(),
        |i| format!("/staff/menu/{}", i.id),
    );
    let saved_failed = problems.is("save");
    // what the inputs show: the draft after a failed save, else the stored item
    let value = |name: &str, stored: Option<String>| -> String {
        match draft.filter(|_| saved_failed) {
            Some(f) => f.text(name).to_owned(),
            None => stored.unwrap_or_default(),
        }
    };
    let name = value("name", item.map(|i| i.name.clone()));
    let price = value("price", item.map(|i| i.price.to_string()));
    let description = value("description", item.and_then(|i| i.description.clone()));
    let prep = value(
        "prep_minutes",
        item.and_then(|i| i.prep_minutes.map(|p| p.to_string())),
    );
    let category = match draft.filter(|_| saved_failed) {
        Some(f) => f.opt("category_id").map(str::to_owned),
        None => item
            .map(|i| i.category_id.to_string())
            .or_else(|| flags.preselect.as_ref().map(ToString::to_string)),
    };
    let chosen_groups: Vec<String> = match draft.filter(|_| saved_failed) {
        Some(f) => f.all("group").into_iter().map(str::to_owned).collect(),
        None => item
            .map(|i| i.option_group_ids.iter().map(ToString::to_string).collect())
            .unwrap_or_default(),
    };
    let options: Vec<SelectOption<'_>> = data
        .categories
        .iter()
        .map(|c| SelectOption {
            value: c.id.as_str(),
            label: &c.name,
            disabled: false,
        })
        .collect();
    let price_read = parse_rupiah_input(&price).map(rupiah).ok();
    let summary_items: Vec<(String, String)> = if saved_failed {
        problems.fields.clone()
    } else {
        Vec::new()
    };
    let photo_error = problems.of("item-photo").filter(|_| problems.is("photo"));
    html! {
        div class="adm-page adm-item-page" data-page=(if editing { "menu-item" } else { "menu-new" })
            data-item-id=[item.map(|i| i.id.as_str())] {
            a class="adm-back" href=(LIST) {
                (icon_with(Icon::ArrowLeft, IconWeight::Regular, IconSize::Sm, None)) (copy::BACK_TO_MENU)
            }
            (flash(flags.flash.as_deref()))
            @if flags.photo_failed {
                (banner(ChipKind::Warning, Icon::Warning, copy::PHOTO_FAILED_AFTER_CREATE, None, None))
            }
            @if let Some(i) = item.filter(|i| i.archived) {
                div class="adm-alert" {
                    (banner(ChipKind::Info, Icon::Info, copy::ARCHIVED_TITLE, Some(copy::ARCHIVED_BODY), Some(html! {
                        form method="post" action=(format!("/staff/menu/{}", i.id)) {
                            (ctx.csrf_field()) (intent("restore")) (submit(copy::RESTORE_MENU, ButtonKind::Secondary))
                        }
                    })))
                }
            }
            @if let Some(e) = &problems.banner { (error_banner(e, &action)) }
            @if !summary_items.is_empty() {
                (error_summary(&copy::error_summary_heading(summary_items.len(), copy::THE_MENU), &summary_items))
            }
            div class="adm-form-grid" {
                form class="adm-form adm-card stack" id="item-form" method="post" action=(action) novalidate data-item-form {
                    (ctx.csrf_field())
                    (intent("save"))
                    @if let Some(i) = item { (hidden("expected_updated_at", &i.updated_at.to_string())) }
                    (text_field(&FieldSpec {
                        id: "item-name", name: "name", label: copy::ITEM_NAME, value: Some(&name),
                        help: Some(copy::ITEM_NAME_HELP), required: true, maxlength: Some(60),
                        error: problems.of("item-name").filter(|_| saved_failed), autocomplete: Some("off"),
                        ..FieldSpec::default()
                    }))
                    div class="adm-two" {
                        (select_field(&SelectSpec {
                            id: "item-category", name: "category_id", label: copy::ITEM_CATEGORY,
                            options: &options, selected: category.as_deref(),
                            placeholder: Some(copy::CHOOSE_CATEGORY), required: true,
                            error: problems.of("item-category").filter(|_| saved_failed),
                            help: data.categories.is_empty().then_some(copy::NEED_CATEGORY),
                            ..SelectSpec::default()
                        }))
                        div class="stack stack-sm" {
                            (text_field_with(&FieldSpec {
                                id: "item-price", name: "price", label: copy::ITEM_PRICE, value: Some(&price),
                                kind: FieldKind::Money, help: Some(copy::PRICE_HELP), required: true,
                                error: problems.of("item-price").filter(|_| saved_failed), autocomplete: Some("off"),
                                ..FieldSpec::default()
                            }, &FieldExtras { enterkeyhint: Some("next"), ..FieldExtras::default() }))
                            p class="adm-read-as text-caption" data-price-preview aria-live="polite" hidden[price_read.is_none()] {
                                @if let Some(r) = &price_read { (copy::price_read_as(r)) }
                            }
                        }
                    }
                    (text_field(&FieldSpec {
                        id: "item-description", name: "description", label: copy::ITEM_DESCRIPTION,
                        value: Some(&description), kind: FieldKind::TextArea { rows: 3 }, maxlength: Some(140),
                        error: problems.of("item-description").filter(|_| saved_failed),
                        ..FieldSpec::default()
                    }))
                    (text_field(&FieldSpec {
                        id: "item-prep", name: "prep_minutes", label: copy::ITEM_PREP, value: Some(&prep),
                        kind: FieldKind::Number, help: Some(copy::ITEM_PREP_HELP), maxlength: Some(3),
                        error: problems.of("item-prep").filter(|_| saved_failed),
                        ..FieldSpec::default()
                    }))
                    fieldset class="fieldset adm-groups" id="item-groups" aria-describedby="item-groups-help" {
                        legend { (copy::ITEM_GROUPS) }
                        p class="field-help" id="item-groups-help" { (copy::ITEM_GROUPS_HELP) }
                        @if let Some(msg) = problems.of("item-groups").filter(|_| saved_failed) {
                            p class="field-error" { (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None)) span { (msg) } }
                        }
                        @if data.groups.is_empty() {
                            p class="text-muted" { (copy::NO_GROUPS_BODY) }
                        }
                        @for g in &data.groups {
                            @let checked = chosen_groups.iter().any(|c| c == g.id.as_str());
                            label class="adm-check" {
                                input type="checkbox" name="group" value=(g.id) checked[checked];
                                span {
                                    span class="adm-check-title" { (g.name) }
                                    span class="text-caption text-muted" { " \u{b7} " (copy::group_summary(&copy::rule(g.min_select, g.max_select), g.options.len())) }
                                }
                            }
                        }
                        (link_button(copy::MANAGE_OPTIONS, OPTIONS, ButtonKind::Ghost, ButtonSize::Standard))
                    }
                    div class="adm-form-footer" {
                        (primary(if editing { copy::SAVE_CHANGES } else { copy::SAVE_NEW_ITEM }, copy::SAVING))
                        (link_button(copy::CANCEL, LIST, ButtonKind::Secondary, ButtonSize::Standard))
                    }
                }
                div class="adm-side stack" {
                    (photo_section(ctx, item, photo_error))
                    (preview(item, &name, &price_read, &description))
                    @if let Some(i) = item.filter(|i| !i.archived) {
                        (card("arsip-menu", copy::ARCHIVE_MENU, html! {
                            p class="text-muted" { (copy::ARCHIVE_BODY) }
                            form method="post" action=(format!("/staff/menu/{}", i.id)) data-archive-open {
                                (ctx.csrf_field()) (intent("archive"))
                                (button(&ButtonSpec::new(copy::ARCHIVE_MENU).kind(ButtonKind::DangerGhost).submit().icon(Icon::Trash).data(&[("dialog-open", "archive-dialog")])))
                            }
                        }))
                    }
                }
            }
            @if let Some(i) = item.filter(|i| !i.archived) {
                (dialog("archive-dialog", &copy::archive_title(&i.name), html! { p { (copy::ARCHIVE_BODY) } }, html! {
                    button class="btn btn-secondary" type="button" data-dialog-close autofocus { (copy::CANCEL) }
                    form method="post" action=(format!("/staff/menu/{}", i.id)) class="adm-inline" {
                        (ctx.csrf_field()) (intent("sold-out")) (submit(copy::MARK_SOLD_OUT_ONLY, ButtonKind::Secondary))
                    }
                    form method="post" action=(format!("/staff/menu/{}", i.id)) class="adm-inline" {
                        (ctx.csrf_field()) (intent("archive")) (submit(copy::ARCHIVE_MENU, ButtonKind::Danger))
                    }
                }))
            }
        }
    }
}

/// The photo block (5.9): on the item page a multipart form with `_csrf` first and the
/// `photo` file second; on the create page the same picker without a form, revealed and
/// uploaded by `menu-admin.js` right after the item is created.
fn photo_section(ctx: &PageCtx, item: Option<&MenuItemAdminView>, error: Option<&str>) -> Markup {
    let field = FieldSpec {
        id: "item-photo",
        name: "photo",
        label: copy::PHOTO_LABEL,
        kind: FieldKind::File,
        help: Some(copy::PHOTO_HELP),
        error,
        ..FieldSpec::default()
    };
    let extras = FieldExtras {
        accept: Some("image/jpeg,image/png,image/webp"),
        ..FieldExtras::default()
    };
    html! {
        section class="adm-card stack stack-sm" id="foto" aria-labelledby="foto-title" data-photo-section {
            h2 class="adm-card-title" id="foto-title" { (copy::PHOTO_HEADING) }
            div class="adm-photo" {
                div class="adm-photo-preview" data-photo-preview {
                    @if let Some(src) = item.and_then(|i| i.photo_url.as_deref().or(i.thumb_url.as_deref())) {
                        img src=(src) alt="" width="96" height="96" decoding="async";
                    } @else {
                        (thumb(None, item.map_or("", |i| i.name.as_str()), 96))
                    }
                }
                @if item.is_some_and(|i| i.photo_url.is_none()) {
                    p class="text-muted text-caption" { (copy::NO_PHOTO) }
                }
            }
            @match item {
                Some(i) => {
                    form method="post" action=(format!("/staff/menu/{}/foto", i.id)) enctype="multipart/form-data"
                        class="stack stack-sm" data-photo-form {
                        (ctx.csrf_field())
                        (text_field_with(&field, &extras))
                        div class="adm-progress" data-photo-progress hidden {
                            progress max="100" value="0" aria-labelledby="foto-progress-text" {}
                            span class="text-caption" id="foto-progress-text" data-progress-text { (copy::UPLOADING) }
                        }
                        (submit_busy(copy::UPLOAD_PHOTO, ButtonKind::Secondary, copy::UPLOADING))
                    }
                    @if i.photo_url.is_some() {
                        form method="post" action=(format!("/staff/menu/{}", i.id)) {
                            (ctx.csrf_field()) (intent("photo-delete"))
                            (submit(copy::REMOVE_PHOTO, ButtonKind::DangerGhost))
                        }
                    }
                }
                None => {
                    div class="stack stack-sm" data-photo-later hidden {
                        (text_field_with(&field, &extras))
                        div class="adm-progress" data-photo-progress hidden {
                            progress max="100" value="0" aria-labelledby="foto-progress-text" {}
                            span class="text-caption" id="foto-progress-text" data-progress-text { (copy::UPLOADING) }
                        }
                    }
                    p class="text-muted text-caption" data-js-hide { (copy::PHOTO_AFTER_SAVE) }
                }
            }
        }
    }
}

/// "Pratinjau di HP pembeli": a decorative copy of the customer card (aria-hidden, 03 S5.3).
fn preview(
    item: Option<&MenuItemAdminView>,
    name: &str,
    price: &Option<String>,
    description: &str,
) -> Markup {
    let photo = item.and_then(|i| i.thumb_url.as_deref());
    html! {
        section class="adm-card adm-preview" aria-labelledby="preview-title" {
            h2 class="adm-card-title" id="preview-title" { (copy::PREVIEW) }
            div class="adm-preview-card" aria-hidden="true" data-preview {
                (thumb(photo, name, 72))
                div class="adm-preview-text" {
                    p class="adm-preview-name" data-preview-name { (name) }
                    p class="text-caption text-muted" data-preview-description { (description) }
                    p class="price num" data-preview-price { (price.clone().unwrap_or_default()) }
                }
            }
        }
    }
}

// ================================================================ option groups

/// `GET /staff/menu/opsi` (`?ubah={id}` opens a group in the form).
pub(crate) async fn options_page(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    q: Result<Query<PageQuery>, QueryRejection>,
) -> Response {
    let q = query(q);
    let editing = q.ubah.as_deref().and_then(OptionGroupId::parse);
    options_response(
        &s,
        &who,
        &headers,
        q.ok.as_deref(),
        editing.as_ref(),
        &Problems::default(),
        None,
    )
    .await
}

/// `POST /staff/menu/opsi`: `intent` = `group-save` (create, or replace with `group_id`) and
/// `group-archive`.
pub(crate) async fn options_post(
    who: Manager,
    State(s): State<AppState>,
    headers: HeaderMap,
    form: Result<StaffForm<Fields>, AppError>,
) -> Response {
    let f = match form_of(form) {
        Ok(f) => f,
        Err(r) => return *r,
    };
    let group = OptionGroupId::parse(f.text("group_id"));
    let outcome: Result<String, Problems> = match f.intent() {
        "group-save" => {
            async {
                let (input, rows) = parse_group(&f)?;
                // pos-core words a minimum above the maximum with the 10.2 S5 sentence
                // (`max_select`, `min_over_max`), the one the page script shows while typing
                let problems =
                    |e| Problems::from_error(e, "group", |name: &str| group_field(name, &rows));
                match &group {
                    Some(id) => admin_menu::replace_option_group(&s, &who, id, input)
                        .await
                        .map_err(problems)?,
                    None => admin_menu::create_option_group(&s, &who, input)
                        .await
                        .map_err(problems)?,
                };
                // the flash sits at the top of the page: an explicit anchor, or the browser
                // keeps the form's #grup-form on the redirect
                Ok(with_flash(
                    OPTIONS,
                    ui_copy::flash::OPTIONS_SAVED,
                    Some("main"),
                ))
            }
            .await
        }
        "group-archive" => match &group {
            Some(id) => admin_menu::archive_option_group(&s, &who, id)
                .await
                .map(|()| with_flash(OPTIONS, ui_copy::flash::OPTIONS_ARCHIVED, None))
                .map_err(|e| Problems::from_error(e, "group-archive", |n| n.to_owned())),
            None => Err(not_found("group-archive")),
        },
        _ => Err(bad_request("")),
    };
    match outcome {
        Ok(location) => see_other(&location),
        Err(p) => options_response(&s, &who, &headers, None, group.as_ref(), &p, Some(&f)).await,
    }
}

/// Maps the service's paths (`options[2].name`) to form ids (`opt-name-{row}`) through the row
/// indexes of the submitted options.
fn group_field(name: &str, rows: &[usize]) -> String {
    if let Some(rest) = name.strip_prefix("options[") {
        if let Some((n, tail)) = rest.split_once(']')
            && let Some(row) = n.parse::<usize>().ok().and_then(|k| rows.get(k))
        {
            match tail {
                ".name" => return format!("opt-name-{row}"),
                ".price_delta" => return format!("opt-price-{row}"),
                _ => {}
            }
        }
        return "group-options".to_owned();
    }
    match name {
        "min_select" => "group-min",
        "max_select" => "group-max",
        "options" => "group-options",
        _ => "group-name",
    }
    .to_owned()
}

/// Reads the group form: rows `opt_id_{i}`, `opt_name_{i}`, `opt_price_{i}`, `opt_default_{i}`;
/// a row with a blank name is dropped. Returns the input and, for each kept option, its row.
fn parse_group(f: &Fields) -> Result<(OptionGroupInput, Vec<usize>), Problems> {
    let mut fields: Vec<(String, String)> = Vec::new();
    let min = f.int("min_select");
    let max = f.int("max_select");
    if min.is_err() {
        fields.push(("group-min".to_owned(), copy::WHOLE_NUMBER.to_owned()));
    }
    if max.is_err() {
        fields.push(("group-max".to_owned(), copy::WHOLE_NUMBER.to_owned()));
    }
    let mut options = Vec::new();
    let mut rows = Vec::new();
    for i in 0..MAX_OPTION_ROWS {
        let Some(name) = f.opt(&format!("opt_name_{i}")) else {
            continue;
        };
        let price = match f.opt(&format!("opt_price_{i}")) {
            None => 0,
            Some(raw) => match parse_rupiah_input(raw) {
                Ok(p) => p,
                Err(e) => {
                    fields.push((format!("opt-price-{i}"), price_error(e).to_owned()));
                    0
                }
            },
        };
        options.push(OptionInput {
            id: pos_core::OptionId::parse(f.text(&format!("opt_id_{i}"))),
            name: name.to_owned(),
            price_delta: price,
            is_default: f.flag(&format!("opt_default_{i}")),
            sort_order: None,
        });
        rows.push(i);
    }
    if !fields.is_empty() {
        return Err(Problems {
            fields,
            banner: None,
            status: Some(StatusCode::UNPROCESSABLE_ENTITY),
            scope: "group".to_owned(),
        });
    }
    Ok((
        OptionGroupInput {
            name: f.text("name").to_owned(),
            min_select: min.ok().flatten().unwrap_or(0),
            max_select: max.ok().flatten().unwrap_or(1),
            sort_order: None,
            options,
        },
        rows,
    ))
}

async fn options_response(
    s: &AppState,
    who: &StaffSession,
    headers: &HeaderMap,
    ok: Option<&str>,
    editing: Option<&OptionGroupId>,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Response {
    let ctx = match PageCtx::load(s, who, headers).await {
        Ok(c) => c,
        Err(e) => return e.into_response(),
    };
    let groups = match admin_menu::list_option_groups(s, who).await {
        Ok(g) => g,
        Err(e) => return page_error(e).into_response(),
    };
    let editing = editing.and_then(|id| groups.iter().find(|g| g.id == *id));
    let body = options_body(&ctx, &groups, editing, ok, problems, draft);
    let island = island();
    ctx.render(
        View::new(StaffNav::Menu, copy::OPTIONS_HEADING)
            .heading(copy::OPTIONS_HEADING)
            .script(SCRIPT)
            .data(&island)
            .status(problems.status()),
        body,
    )
}

fn options_body(
    ctx: &PageCtx,
    groups: &[OptionGroupView],
    editing: Option<&OptionGroupView>,
    ok: Option<&str>,
    problems: &Problems,
    draft: Option<&Fields>,
) -> Markup {
    let failed = problems.is("group");
    let draft = draft.filter(|_| failed);
    let heading = editing.map_or_else(
        || copy::ADD_GROUP.to_owned(),
        |g| copy::edit_group_heading(&g.name),
    );
    let name = draft.map_or_else(
        || editing.map(|g| g.name.clone()).unwrap_or_default(),
        |f| f.text("name").to_owned(),
    );
    let min = draft.map_or_else(
        || editing.map_or("1".to_owned(), |g| g.min_select.to_string()),
        |f| f.text("min_select").to_owned(),
    );
    let max = draft.map_or_else(
        || editing.map_or("1".to_owned(), |g| g.max_select.to_string()),
        |f| f.text("max_select").to_owned(),
    );
    // rows: the draft's rows, else the stored options plus spare blank rows
    let mut rows: Vec<(String, String, String, bool)> = Vec::new();
    match draft {
        Some(f) => {
            for i in 0..MAX_OPTION_ROWS {
                let name = f.text(&format!("opt_name_{i}"));
                let price = f.text(&format!("opt_price_{i}"));
                let id = f.text(&format!("opt_id_{i}"));
                if f.get(&format!("opt_name_{i}")).is_some() || !id.is_empty() {
                    rows.push((
                        id.to_owned(),
                        name.to_owned(),
                        price.to_owned(),
                        f.flag(&format!("opt_default_{i}")),
                    ));
                }
            }
        }
        None => {
            if let Some(g) = editing {
                for o in &g.options {
                    rows.push((
                        o.id.to_string(),
                        o.name.clone(),
                        o.price_delta.to_string(),
                        o.is_default,
                    ));
                }
            }
        }
    }
    for _ in 0..SPARE_OPTION_ROWS {
        rows.push((String::new(), String::new(), String::new(), false));
    }
    let summary_items: Vec<(String, String)> = if failed {
        problems.fields.clone()
    } else {
        Vec::new()
    };
    html! {
        div class="adm-page adm-options" data-page="menu-options" {
            a class="adm-back" href=(LIST) {
                (icon_with(Icon::ArrowLeft, IconWeight::Regular, IconSize::Sm, None)) (copy::BACK_TO_MENU)
            }
            (flash(ok))
            @if let Some(e) = &problems.banner { (error_banner(e, OPTIONS)) }
            p class="adm-lede" { (copy::OPTIONS_INTRO) }
            div class="adm-form-grid" {
                section class="adm-card stack" aria-labelledby="groups-title" {
                    h2 class="adm-card-title" id="groups-title" { (copy::OPTIONS_HEADING) " (" (groups.len()) ")" }
                    @if groups.is_empty() {
                        (empty_state(Icon::ListPlus, copy::NO_GROUPS_TITLE, copy::NO_GROUPS_BODY, None))
                    } @else {
                        ul class="adm-group-list" role="list" {
                            @for g in groups {
                                li class="adm-group" id=(format!("group-{}", g.id)) {
                                    div class="stack stack-sm" {
                                        p class="adm-group-name" { (g.name) }
                                        p class="text-caption text-muted" {
                                            (copy::group_summary(&copy::rule(g.min_select, g.max_select), g.options.len()))
                                            " \u{b7} " (copy::used_by(g.used_by_item_count))
                                        }
                                        ul class="adm-option-chips" role="list" {
                                            @for o in &g.options {
                                                li class="adm-option-chip" {
                                                    (o.name)
                                                    @if o.price_delta > 0 { " +" (rupiah(o.price_delta)) }
                                                    @if o.is_default { span class="sr-only" { ", " } span class="adm-default" { (copy::OPTION_DEFAULT) } }
                                                }
                                            }
                                        }
                                    }
                                    div class="cluster adm-group-actions" {
                                        (link_button_named(copy::EDIT_GROUP, &format!("{OPTIONS}?ubah={}#grup-form", g.id), &format!("{} {}", copy::EDIT_GROUP, g.name)))
                                        form method="post" action=(OPTIONS) class="adm-inline" {
                                            (ctx.csrf_field()) (intent("group-archive")) (hidden("group_id", g.id.as_str()))
                                            (submit(copy::ARCHIVE_GROUP, ButtonKind::DangerGhost))
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                section class="adm-card stack" id="grup-form" aria-labelledby="grup-form-title" {
                    h2 class="adm-card-title" id="grup-form-title" tabindex="-1" { (heading) }
                    @if let Some(g) = editing.filter(|g| g.used_by_item_count > 0) {
                        (banner(ChipKind::Info, Icon::Info, &copy::group_usage(g.used_by_item_count), None, None))
                    }
                    @if !summary_items.is_empty() {
                        (error_summary(&copy::error_summary_heading(summary_items.len(), copy::THE_GROUP), &summary_items))
                    }
                    form class="stack" method="post" action=(format!("{OPTIONS}#grup-form")) novalidate data-group-form {
                        (ctx.csrf_field())
                        (intent("group-save"))
                        @if let Some(g) = editing { (hidden("group_id", g.id.as_str())) }
                        (text_field(&FieldSpec {
                            id: "group-name", name: "name", label: copy::GROUP_NAME, value: Some(&name),
                            help: Some(copy::GROUP_NAME_HELP), required: true, maxlength: Some(30),
                            error: problems.of("group-name").filter(|_| failed), autocomplete: Some("off"),
                            ..FieldSpec::default()
                        }))
                        div class="adm-two" {
                            (text_field(&FieldSpec {
                                id: "group-min", name: "min_select", label: copy::GROUP_MIN, value: Some(&min),
                                kind: FieldKind::Number, help: Some(copy::GROUP_MIN_HELP), maxlength: Some(2),
                                error: problems.of("group-min").filter(|_| failed),
                                ..FieldSpec::default()
                            }))
                            (text_field(&FieldSpec {
                                id: "group-max", name: "max_select", label: copy::GROUP_MAX, value: Some(&max),
                                kind: FieldKind::Number, help: Some(copy::GROUP_MAX_HELP), maxlength: Some(2),
                                error: problems.of("group-max").filter(|_| failed),
                                ..FieldSpec::default()
                            }))
                        }
                        p class="adm-read-as text-caption" data-rule-preview aria-live="polite" {}
                        fieldset class="fieldset stack stack-sm" id="group-options" aria-describedby="group-options-help" {
                            legend { (copy::OPTIONS_LEGEND) }
                            p class="field-help" id="group-options-help" { (copy::OPTIONS_HELP) }
                            @if let Some(msg) = problems.of("group-options").filter(|_| failed) {
                                p class="field-error" { (icon_with(Icon::WarningCircle, IconWeight::Regular, IconSize::Sm, None)) span { (msg) } }
                            }
                            div class="stack stack-sm" data-option-rows {
                                @for (i, row) in rows.iter().enumerate() {
                                    (option_row(i, row, problems, failed))
                                }
                            }
                            template id="tpl-option-row" {
                                (option_row(usize::MAX, &(String::new(), String::new(), String::new(), false), problems, false))
                            }
                            button class="btn btn-secondary" type="button" data-add-option hidden {
                                (icon_with(Icon::Plus, IconWeight::Regular, IconSize::Sm, None)) (copy::ADD_OPTION)
                            }
                        }
                        p class="adm-caution" data-group-warning role="status" hidden {}
                        div class="adm-form-footer" {
                            (primary(copy::SAVE_GROUP, copy::SAVING))
                            @if editing.is_some() {
                                (link_button(copy::CANCEL, OPTIONS, ButtonKind::Secondary, ButtonSize::Standard))
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One option row of the group form; `usize::MAX` renders the `<template>` row, whose
/// `__i__` markers `menu-admin.js` replaces with the next index.
fn option_row(
    i: usize,
    row: &(String, String, String, bool),
    problems: &Problems,
    failed: bool,
) -> Markup {
    let idx = if i == usize::MAX {
        "__i__".to_owned()
    } else {
        i.to_string()
    };
    let n = if i == usize::MAX { 0 } else { i + 1 };
    let name_id = format!("opt-name-{idx}");
    let price_id = format!("opt-price-{idx}");
    let label_name = if i == usize::MAX {
        copy::option_name_tpl()
    } else {
        copy::option_name(n)
    };
    let label_price = if i == usize::MAX {
        copy::option_price_tpl()
    } else {
        copy::option_price(n)
    };
    let (id, name, price, default) = row;
    html! {
        div class="adm-option-row" data-option-row data-index=(idx) {
            input type="hidden" name=(format!("opt_id_{idx}")) value=(id);
            (text_field(&FieldSpec {
                id: &name_id, name: &format!("opt_name_{idx}"), label: &label_name, value: Some(name),
                maxlength: Some(30), autocomplete: Some("off"),
                error: problems.of(&name_id).filter(|_| failed),
                ..FieldSpec::default()
            }))
            (text_field(&FieldSpec {
                id: &price_id, name: &format!("opt_price_{idx}"), label: &label_price, value: Some(price),
                kind: FieldKind::Money, autocomplete: Some("off"),
                error: problems.of(&price_id).filter(|_| failed),
                ..FieldSpec::default()
            }))
            label class="adm-check" {
                input type="checkbox" name=(format!("opt_default_{idx}")) value="1" checked[*default];
                span { (copy::OPTION_DEFAULT) }
            }
            button class="btn btn-ghost" type="button" data-remove-option hidden aria-label=(format!("{} {}", ui_copy::REMOVE, label_name)) {
                (icon_with(Icon::Trash, IconWeight::Regular, IconSize::Sm, None)) (ui_copy::REMOVE)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn group_paths_map_to_their_rows() {
        let rows = [0, 2, 5];
        assert_eq!(group_field("options[1].name", &rows), "opt-name-2");
        assert_eq!(group_field("options[2].price_delta", &rows), "opt-price-5");
        assert_eq!(group_field("options[9].name", &rows), "group-options");
        assert_eq!(group_field("options", &rows), "group-options");
        assert_eq!(group_field("max_select", &rows), "group-max");
        assert_eq!(group_field("name", &rows), "group-name");
    }

    #[test]
    fn group_rows_drop_blank_names_and_read_prices() {
        let f = Fields::from_pairs(&[
            ("name", "Tambahan"),
            ("min_select", "0"),
            ("max_select", "2"),
            ("opt_name_0", "Telur ceplok"),
            ("opt_price_0", "3rb"),
            ("opt_name_1", " "),
            ("opt_name_2", "Kerupuk"),
            ("opt_price_2", "2.000"),
            ("opt_default_2", "1"),
        ]);
        let (input, rows) = parse_group(&f).unwrap();
        assert_eq!(rows, vec![0, 2]);
        assert_eq!(input.options.len(), 2);
        assert_eq!(input.options[0].price_delta, 3_000);
        assert!(input.options[1].is_default && !input.options[0].is_default);
        assert_eq!((input.min_select, input.max_select), (0, 2));
        let bad = Fields::from_pairs(&[
            ("opt_name_0", "X"),
            ("opt_price_0", "1,5"),
            ("max_select", "x"),
        ]);
        let p = parse_group(&bad).unwrap_err();
        assert_eq!(p.of("opt-price-0"), Some(copy::PRICE_INVALID));
        assert_eq!(p.of("group-max"), Some(copy::WHOLE_NUMBER));
    }

    #[test]
    fn the_service_words_of_a_group_land_under_their_fields() {
        // pos-core's own sentences, as they come (10.2 S5 for a minimum above the maximum)
        let p = Problems::from_error(
            AppError::field("max_select", "min_over_max", copy::MIN_OVER_MAX),
            "group",
            |n| group_field(n, &[0, 2]),
        );
        assert_eq!(p.of("group-max"), Some(copy::MIN_OVER_MAX));
        assert_eq!(group_field("min_select", &[]), "group-min");
        assert_eq!(group_field("options[1].name", &[0, 2]), "opt-name-2");
        assert_eq!(
            group_field("options[1].price_delta", &[0, 2]),
            "opt-price-2"
        );
        assert_eq!(group_field("options[9].name", &[0, 2]), "group-options");
    }

    #[test]
    fn item_form_reports_every_problem_at_once() {
        let f = Fields::from_pairs(&[("name", ""), ("price", "15,5"), ("category_id", "")]);
        let p = parse_item(&f).unwrap_err();
        assert!(p.of("item-name").is_some(), "the pos-core name rule");
        assert_eq!(p.of("item-category"), Some(copy::CHOOSE_CATEGORY_ERROR));
        assert_eq!(p.of("item-price"), Some(copy::PRICE_INVALID));
        assert_eq!(p.status(), StatusCode::UNPROCESSABLE_ENTITY);
    }
}
