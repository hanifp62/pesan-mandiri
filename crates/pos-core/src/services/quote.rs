//! Pure price computation over a menu read; no writes (05 3.9 `quote.rs`, 5.1 checks). The
//! same engine prices customer orders, reorders and counter orders inside their write
//! transactions (06 SEC-06 to SEC-12, SEC-33): every price comes from the database.

use std::collections::{BTreeMap, HashMap, HashSet};

use sqlx::SqliteConnection;

use super::views::{opening_hours, pause_state};
use super::{active_outlet_by_slug, qris_available};
use crate::api::{
    LineInput, LineOption, OrderContextInput, OrderLine, OutletState, Quote, QuoteLine,
    QuoteRequest, RateLine, Substitute, Totals, UnavailableReason,
};
use crate::codes::{is_table_token, new_id};
use crate::domain::{Channel, MenuItemId, OptionGroupId, OptionId, OrderItemId, TableSource};
use crate::error::{AppError, ErrorCode, FieldError};
use crate::money::{apply_rate_bp, checked_sum, service_label, tax_label};
use crate::repo::{
    self, DiningTableRow, MenuItemRow, NewOrderLine, NewOrderLineOption, OptionGroupRow, OptionRow,
    OutletRow,
};
use crate::state::AppState;

/// Quantity bounds of one order (3.8; D-16, D-17). Violations answer 422 CART_TOO_LARGE or
/// VALIDATION_FAILED.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineLimits {
    /// Portions per line.
    pub max_qty_per_line: i64,
    /// Lines per order.
    pub max_lines: usize,
    /// Portions per order.
    pub max_portions: i64,
}

impl LineLimits {
    /// Customer orders, quotes, reorders and recreated bills: 20 per line, 30 lines, 50 portions.
    pub const CUSTOMER: Self = Self {
        max_qty_per_line: 20,
        max_lines: 30,
        max_portions: 50,
    };
    /// Counter orders entered by a cashier: 50 per line, 30 lines, 100 portions.
    pub const COUNTER: Self = Self {
        max_qty_per_line: 50,
        max_lines: 30,
        max_portions: 100,
    };
}

/// `POST /api/orders/quote`: unavailable lines are data, not errors. Errors: 404/410 context,
/// 422 CART_EMPTY, CART_TOO_LARGE, OPTION_SELECTION_INVALID, ORDER_TOTAL_TOO_LARGE,
/// VALIDATION_FAILED. Customer limits; money with checked arithmetic (06 SEC-09).
pub async fn quote(s: &AppState, req: &QuoteRequest) -> Result<Quote, AppError> {
    let ctx = resolve_context(s, &req.context).await?;
    let now = s.now_ms();
    let mut conn = s.db.read().acquire().await?;
    let priced = price_cart(&mut conn, &ctx.outlet, &req.lines, LineLimits::CUSTOMER).await?;
    check_max_total(&ctx.outlet, priced.totals.total)?;
    let state = outlet_state(s, &mut conn, &ctx.outlet, now).await?;
    Ok(priced.quote(state))
}

/// 422 ORDER_TOTAL_TOO_LARGE above the outlet's `max_order_total` (3.6, 06 SEC-08); checked
/// after `expected_total` when an order is placed (4.2 order of checks).
pub(crate) fn check_max_total(outlet: &OutletRow, total: i64) -> Result<(), AppError> {
    if total > outlet.max_order_total {
        return Err(total_too_large(outlet));
    }
    Ok(())
}

/// ORDER_TOTAL_TOO_LARGE with `details.max` (display rupiah without the `Rp` prefix).
fn total_too_large(outlet: &OutletRow) -> AppError {
    let max = crate::money::format_rupiah(outlet.max_order_total);
    AppError::coded(ErrorCode::OrderTotalTooLarge).with_details(serde_json::json!({
        "max": max.trim_start_matches("Rp"),
        "max_order_total": outlet.max_order_total,
    }))
}

/// Where an order is placed, derived from the token or slug only (06 SEC-11).
#[derive(Debug, Clone)]
pub(crate) struct OrderContext {
    /// The outlet (active).
    pub(crate) outlet: OutletRow,
    /// The table for table contexts.
    pub(crate) table: Option<DiningTableRow>,
    /// `qr_table` (table QR) or `qr_counter`.
    pub(crate) channel: Channel,
    /// How the table was known.
    pub(crate) table_source: Option<TableSource>,
}

/// Resolves a context: 404 TABLE_QR_INVALID, 410 TABLE_QR_REVOKED, 410 TABLE_INACTIVE, 404
/// OUTLET_NOT_FOUND. A table comes only from its QR token: there is no manual-table context
/// (D-66, 06 SEC-11).
pub(crate) async fn resolve_context(
    s: &AppState,
    input: &OrderContextInput,
) -> Result<OrderContext, AppError> {
    match input {
        OrderContextInput::Table { table_token } => {
            let (outlet, table) = table_by_token(s, table_token).await?;
            Ok(OrderContext {
                outlet,
                table: Some(table),
                channel: Channel::QrTable,
                table_source: Some(TableSource::Qr),
            })
        }
        OrderContextInput::Counter { outlet_slug } => Ok(OrderContext {
            outlet: active_outlet_by_slug(s, outlet_slug).await?,
            table: None,
            channel: Channel::QrCounter,
            table_source: None,
        }),
    }
}

/// Active table and outlet of a table QR token: 404 TABLE_QR_INVALID, 410 TABLE_QR_REVOKED,
/// 410 TABLE_INACTIVE (the current token of a deactivated table). The outlet of a token that
/// is or was a table's is recorded on the request span (`http::log_identity`, 2.12).
pub(crate) async fn table_by_token(
    s: &AppState,
    token: &str,
) -> Result<(OutletRow, DiningTableRow), AppError> {
    if !is_table_token(token) {
        return Err(AppError::coded(ErrorCode::TableQrInvalid));
    }
    match repo::tables::get_by_token(s.db.read(), token).await? {
        Some(table) => {
            crate::http::log_identity(&table.outlet_id, None);
            if !table.is_active {
                return Err(AppError::coded(ErrorCode::TableInactive));
            }
            let outlet = repo::outlets::get_by_id(s.db.read(), &table.outlet_id)
                .await?
                .filter(|o| o.is_active)
                .ok_or_else(|| AppError::coded(ErrorCode::OutletNotFound))?;
            Ok((outlet, table))
        }
        None => match repo::tables::revoked_token(s.db.read(), token).await? {
            Some((outlet_id, _)) => {
                crate::http::log_identity(&outlet_id, None);
                Err(AppError::coded(ErrorCode::TableQrRevoked))
            }
            None => Err(AppError::coded(ErrorCode::TableQrInvalid)),
        },
    }
}

/// Outlet flags attached to a quote.
pub(crate) async fn outlet_state(
    s: &AppState,
    conn: &mut SqliteConnection,
    outlet: &OutletRow,
    now: i64,
) -> Result<OutletState, AppError> {
    let hours = opening_hours(conn, &outlet.id).await?;
    Ok(OutletState {
        is_open: crate::time::is_open(&hours, now, outlet.utc_offset_minutes),
        ordering_paused: pause_state(outlet, now).0,
        qris_available: qris_available(s, outlet),
    })
}

/// A priced cart.
#[derive(Debug, Clone)]
pub(crate) struct Priced {
    /// Every line as the quote shows it.
    pub(crate) lines: Vec<QuoteLine>,
    /// The available lines as rows to insert, in cart order.
    pub(crate) new_lines: Vec<NewOrderLine>,
    /// Totals of the available lines.
    pub(crate) totals: Totals,
    /// Every line available.
    pub(crate) all_available: bool,
    /// Same-category substitutes per sold-out or removed item.
    pub(crate) substitutes: BTreeMap<MenuItemId, Vec<Substitute>>,
    /// Current menu version.
    pub(crate) menu_version: String,
    /// Items (or items with an option) that cannot be ordered now.
    pub(crate) unavailable_item_ids: Vec<MenuItemId>,
}

impl Priced {
    /// The menu name C-02 shows (5.8 `ITEM_SOLD_OUT`, `details["Nama menu"]`): set only when
    /// exactly one item of the cart cannot be ordered and the item itself is sold out or removed.
    /// Several items, or an item refused only for one of its options, keep the generic form
    /// ("Ada menu yang baru saja habis."), so the text never calls an orderable item sold out.
    pub(crate) fn single_unavailable_name(&self) -> Option<String> {
        let mut gone = self.lines.iter().filter(|l| !l.available);
        let first = gone.next()?;
        let item_level = |l: &QuoteLine| {
            matches!(
                l.unavailable_reason,
                Some(UnavailableReason::SoldOut | UnavailableReason::Removed)
            )
        };
        let same_item =
            |l: &QuoteLine| l.line.item_id.is_some() && l.line.item_id == first.line.item_id;
        (item_level(first) && gone.all(|l| same_item(l) && item_level(l)))
            .then(|| first.line.name.clone())
    }

    /// The quote response.
    pub(crate) fn quote(&self, outlet_state: OutletState) -> Quote {
        Quote {
            menu_version: self.menu_version.clone(),
            lines: self.lines.clone(),
            totals: self.totals.clone(),
            all_available: self.all_available,
            substitutes: self.substitutes.clone(),
            outlet_state,
        }
    }
}

/// CART_TOO_LARGE with the broken limit in `details.limit` (the message is the 5.8 text).
fn cart_too_large(limit: &str) -> AppError {
    AppError::coded(ErrorCode::CartTooLarge).with_details(serde_json::json!({ "limit": limit }))
}

/// OPTION_SELECTION_INVALID for line `i`; `reason` names the rule (`details.reason`).
fn option_invalid(i: usize, reason: &str) -> AppError {
    AppError::coded(ErrorCode::OptionSelectionInvalid)
        .with_details(serde_json::json!({ "line": i, "reason": reason }))
}

/// Structural checks before any read (06 SEC-08): line count, quantities, notes, keys and
/// duplicate options under `limits`. Returns the normalized notes.
pub(crate) fn validate_shape(
    lines: &[LineInput],
    limits: LineLimits,
) -> Result<Vec<Option<String>>, AppError> {
    if lines.is_empty() {
        return Err(AppError::coded(ErrorCode::CartEmpty));
    }
    if lines.len() > limits.max_lines {
        return Err(cart_too_large("max_lines"));
    }
    let mut fields = Vec::new();
    let mut notes = Vec::with_capacity(lines.len());
    let mut total_qty: i64 = 0;
    for (i, line) in lines.iter().enumerate() {
        if line.qty < 1 {
            fields.push(FieldError::new(
                format!("lines[{i}].qty"),
                "too_small",
                "Jumlah minimal 1 porsi.",
            ));
        } else if line.qty > limits.max_qty_per_line {
            fields.push(FieldError::new(
                format!("lines[{i}].qty"),
                "too_large",
                format!("Maksimal {} porsi per menu.", limits.max_qty_per_line),
            ));
        }
        total_qty = total_qty.saturating_add(line.qty.max(0));
        if line.key.as_ref().is_some_and(|k| k.len() > 64) {
            fields.push(FieldError::new(
                format!("lines[{i}].key"),
                "too_long",
                "Kunci baris terlalu panjang.",
            ));
        }
        match crate::text::LINE_NOTE.optional(&format!("lines[{i}].note"), line.note.as_deref()) {
            Ok(note) => notes.push(note),
            Err(AppError::Validation(mut f)) => {
                fields.append(&mut f);
                notes.push(None);
            }
            Err(e) => return Err(e),
        }
        let unique: HashSet<&OptionId> = line.option_ids.iter().collect();
        if unique.len() != line.option_ids.len() || line.option_ids.len() > 20 {
            return Err(option_invalid(i, "duplicate"));
        }
    }
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }
    if total_qty > limits.max_portions {
        return Err(cart_too_large("max_portions"));
    }
    Ok(notes)
}

/// Prices `lines` against the outlet's current menu on `conn` (a reader for quotes, the write
/// transaction for orders, so availability is checked atomically, 06 SEC-12) under `limits`
/// (BUILD_SPEC 4.2 `price_lines`; reads only the cart's rows, archived ones included, so a
/// removed item is reported as `removed`).
pub(crate) async fn price_cart(
    conn: &mut SqliteConnection,
    outlet: &OutletRow,
    lines: &[LineInput],
    limits: LineLimits,
) -> Result<Priced, AppError> {
    let notes = validate_shape(lines, limits)?;
    let item_ids: Vec<String> = unique_strings(lines.iter().map(|l| l.item_id.to_string()));
    let option_ids: Vec<String> = unique_strings(
        lines
            .iter()
            .flat_map(|l| l.option_ids.iter().map(ToString::to_string)),
    );
    let items: HashMap<MenuItemId, MenuItemRow> =
        repo::menu::items_by_ids(&mut *conn, &outlet.id, &repo::json_list(&item_ids))
            .await?
            .into_iter()
            .map(|m| (m.id.clone(), m))
            .collect();
    let options: HashMap<OptionId, OptionRow> =
        repo::menu::options_by_ids(&mut *conn, &outlet.id, &repo::json_list(&option_ids))
            .await?
            .into_iter()
            .map(|o| (o.id.clone(), o))
            .collect();
    let (links, _) =
        repo::menu::groups_for_items(conn, &outlet.id, &repo::json_list(&item_ids)).await?;
    let group_ids: Vec<String> = unique_strings(
        links
            .iter()
            .map(|l| l.option_group_id.to_string())
            .chain(options.values().map(|o| o.group_id.to_string())),
    );
    let groups: HashMap<OptionGroupId, OptionGroupRow> =
        repo::menu::option_groups_by_ids(&mut *conn, &outlet.id, &repo::json_list(&group_ids))
            .await?
            .into_iter()
            .map(|g| (g.id.clone(), g))
            .collect();

    let mut quote_lines = Vec::with_capacity(lines.len());
    let mut new_lines = Vec::new();
    let mut unavailable_item_ids = Vec::new();
    let mut fields = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some(item) = items.get(&line.item_id) else {
            fields.push(FieldError::new(
                format!("lines[{i}].item_id"),
                "unknown",
                "Menu ini tidak ada di outlet ini. Muat ulang menu lalu pilih lagi.",
            ));
            continue;
        };
        let item_links: Vec<&repo::MenuItemOptionGroupRow> =
            links.iter().filter(|l| l.menu_item_id == item.id).collect();
        let mut reason = if item.archived_at.is_some() {
            Some(UnavailableReason::Removed)
        } else if !item.is_available {
            Some(UnavailableReason::SoldOut)
        } else {
            None
        };
        let mut unavailable_option_ids = Vec::new();
        let mut chosen: Vec<(i64, &OptionRow, &OptionGroupRow)> = Vec::new();
        for id in &line.option_ids {
            let Some(opt) = options.get(id) else {
                return Err(option_invalid(i, "unknown_option"));
            };
            let Some(group) = groups.get(&opt.group_id) else {
                return Err(AppError::Internal("option without group".into()));
            };
            let link = item_links
                .iter()
                .find(|l| l.option_group_id == opt.group_id);
            if opt.archived_at.is_some() || group.archived_at.is_some() {
                unavailable_option_ids.push(opt.id.clone());
                reason = reason.or(Some(UnavailableReason::OptionRemoved));
                chosen.push((i64::MAX, opt, group));
                continue;
            }
            let Some(link) = link else {
                return Err(option_invalid(i, "not_for_item"));
            };
            if !opt.is_available {
                unavailable_option_ids.push(opt.id.clone());
                reason = reason.or(Some(UnavailableReason::OptionSoldOut));
            }
            chosen.push((link.sort_order, opt, group));
        }
        if reason.is_none() {
            for link in &item_links {
                let Some(group) = groups
                    .get(&link.option_group_id)
                    .filter(|g| g.archived_at.is_none())
                else {
                    continue;
                };
                let count = chosen.iter().filter(|(_, _, g)| g.id == group.id).count();
                let count = i64::try_from(count).unwrap_or(i64::MAX);
                if count < group.min_select || count > group.max_select {
                    return Err(
                        option_invalid(i, "group_count").with_details(serde_json::json!({
                            "key": line.key, "group_id": group.id, "group_name": group.name,
                            "min": group.min_select, "max": group.max_select,
                        })),
                    );
                }
            }
        }
        chosen.sort_by_key(|(pos, opt, _)| (*pos, opt.sort_order));
        let deltas = chosen.iter().map(|(_, o, _)| o.price_delta);
        let options_price = checked_sum(deltas).ok_or_else(|| total_too_large(outlet))?;
        let line_total = item
            .price
            .checked_add(options_price)
            .and_then(|unit| unit.checked_mul(line.qty))
            .ok_or_else(|| total_too_large(outlet))?;
        let note = notes.get(i).cloned().flatten();
        let line_options: Vec<LineOption> = chosen
            .iter()
            .map(|(_, o, g)| LineOption {
                option_id: Some(o.id.clone()),
                group_name: g.name.clone(),
                option_name: o.name.clone(),
                price_delta: o.price_delta,
            })
            .collect();
        let order_line = OrderLine {
            item_id: Some(item.id.clone()),
            name: item.name.clone(),
            qty: line.qty,
            unit_price: item.price,
            option_labels: chosen.iter().map(|(_, o, _)| o.name.clone()).collect(),
            options: line_options,
            options_price,
            line_total,
            note: note.clone(),
        };
        if reason.is_some() {
            unavailable_item_ids.push(item.id.clone());
        } else {
            new_lines.push(NewOrderLine {
                id: OrderItemId::generate(),
                menu_item_id: Some(item.id.clone()),
                name: item.name.clone(),
                unit_price: item.price,
                options_price,
                quantity: line.qty,
                line_total,
                note,
                sort_order: i64::try_from(i).unwrap_or(0),
                options: chosen
                    .iter()
                    .enumerate()
                    .map(|(pos, (_, o, g))| NewOrderLineOption {
                        id: new_id(),
                        option_id: Some(o.id.clone()),
                        group_name: g.name.clone(),
                        option_name: o.name.clone(),
                        price_delta: o.price_delta,
                        sort_order: i64::try_from(pos).unwrap_or(0),
                    })
                    .collect(),
            });
        }
        quote_lines.push(QuoteLine {
            key: line.key.clone(),
            line: order_line,
            available: reason.is_none(),
            unavailable_reason: reason,
            unavailable_option_ids,
            price_changed_from: line.seen_unit_price.filter(|p| *p != item.price),
        });
    }
    if !fields.is_empty() {
        return Err(AppError::Validation(fields));
    }
    let totals = totals_of(outlet, &new_lines)?;
    let all_available = unavailable_item_ids.is_empty();
    let substitutes = substitutes_for(conn, outlet, &quote_lines).await?;
    let menu_version = repo::menu::menu_version(&mut *conn, &outlet.id).await?;
    Ok(Priced {
        lines: quote_lines,
        new_lines,
        totals,
        all_available,
        substitutes,
        menu_version,
        unavailable_item_ids,
    })
}

/// Honest totals over the available lines: both rates on the subtotal, half-up rounding,
/// QRIS fee always 0 (06 SEC-28). Any overflow is 422 ORDER_TOTAL_TOO_LARGE (3.6); the
/// `max_order_total` cap is checked by the caller ([`check_max_total`]).
pub(crate) fn totals_of(outlet: &OutletRow, lines: &[NewOrderLine]) -> Result<Totals, AppError> {
    let overflow = || total_too_large(outlet);
    let subtotal = checked_sum(lines.iter().map(|l| l.line_total)).ok_or_else(overflow)?;
    let tax = apply_rate_bp(subtotal, outlet.tax_rate_bp).ok_or_else(overflow)?;
    let service = apply_rate_bp(subtotal, outlet.service_rate_bp).ok_or_else(overflow)?;
    let total = checked_sum([subtotal, tax, service]).ok_or_else(overflow)?;
    let item_count = checked_sum(lines.iter().map(|l| l.quantity)).ok_or_else(overflow)?;
    Ok(Totals {
        subtotal,
        tax: (outlet.tax_rate_bp > 0).then(|| RateLine {
            label: tax_label(outlet.tax_rate_bp),
            rate_bp: outlet.tax_rate_bp,
            amount: tax,
        }),
        service: (outlet.service_rate_bp > 0).then(|| RateLine {
            label: service_label(outlet.service_rate_bp),
            rate_bp: outlet.service_rate_bp,
            amount: service,
        }),
        qris_fee: 0,
        total,
        item_count,
    })
}

/// Up to three available items of the same category for each sold-out or removed item.
async fn substitutes_for(
    conn: &mut SqliteConnection,
    outlet: &OutletRow,
    lines: &[QuoteLine],
) -> Result<BTreeMap<MenuItemId, Vec<Substitute>>, AppError> {
    let mut out = BTreeMap::new();
    let wanted: Vec<&MenuItemId> = lines
        .iter()
        .filter(|l| {
            matches!(
                l.unavailable_reason,
                Some(UnavailableReason::SoldOut | UnavailableReason::Removed)
            )
        })
        .filter_map(|l| l.line.item_id.as_ref())
        .collect();
    if wanted.is_empty() {
        return Ok(out);
    }
    let links = repo::menu::links_for_outlet(&mut *conn, &outlet.id).await?;
    let in_cart: HashSet<&MenuItemId> = lines
        .iter()
        .filter_map(|l| l.line.item_id.as_ref())
        .collect();
    for id in wanted {
        let Some(item) = repo::menu::get_item(&mut *conn, &outlet.id, id).await? else {
            continue;
        };
        let peers =
            repo::menu::items_in_category(&mut *conn, &outlet.id, &item.category_id).await?;
        let list: Vec<Substitute> = peers
            .into_iter()
            .filter(|p| p.is_available && p.id != item.id && !in_cart.contains(&p.id))
            .take(3)
            .map(|p| Substitute {
                has_groups: links.iter().any(|l| l.menu_item_id == p.id),
                id: p.id,
                name: p.name,
                price: p.price,
            })
            .collect();
        out.insert(item.id.clone(), list);
    }
    Ok(out)
}

fn unique_strings(values: impl Iterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    values.filter(|v| seen.insert(v.clone())).collect()
}
