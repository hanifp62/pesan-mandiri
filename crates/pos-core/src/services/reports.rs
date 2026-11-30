//! Daily report and CSV export (05 7.4, 8.7; 06 SEC-65, SEC-66).

use super::admin_menu::require_role;
use super::flow::audit_entry;
use super::{outlet_brief, outlet_of};
use crate::api::{
    Breakdown, CashByStaff, DailyReport, HourBucket, PrepStats, ReportOrderRow, ReportTotals,
    SdgCard, TopItem,
};
use crate::auth::{StaffSession, permission};
use crate::domain::{ActorKind, Channel, OrderStatus, PaymentMethod, PaymentStatus, Role};
use crate::error::AppError;
use crate::repo;
use crate::state::AppState;
use crate::text::{csv_number, csv_text};

const MANAGERS: &[Role] = &[Role::Owner, Role::Manager];

/// The CSV header row of 5.10, in order.
pub const CSV_HEADER: [&str; 16] = [
    "tanggal_operasional",
    "waktu_lunas",
    "nomor_antrean",
    "kanal",
    "mode_layanan",
    "meja",
    "metode_bayar",
    "jumlah_item",
    "subtotal",
    "pajak",
    "biaya_layanan",
    "total",
    "uang_diterima",
    "kembalian",
    "status",
    "dikonfirmasi_oleh",
];

/// Nearest-rank percentile of sorted seconds.
fn percentile(sorted: &[i64], pct: usize) -> Option<i64> {
    if sorted.is_empty() {
        return None;
    }
    let rank = (pct * sorted.len()).div_ceil(100).max(1);
    sorted.get(rank - 1).copied()
}

/// `ReportTotals.avg_ticket`: omzet divided by the kept orders, rounded half up to the nearest
/// rupiah (03 AC-S7-03 and "Cara Hitung": "dibulatkan ke rupiah terdekat"; Rp1.132.000 over 41
/// orders is Rp27.610, not the truncated Rp27.609). 0 without orders (the tile then shows
/// "Belum ada"). Both inputs are counts and sums of the date's paid orders, so they are never
/// negative; an overflow, far beyond any real omzet, gives 0 rather than a wrapped figure.
fn avg_ticket(omzet: i64, kept_orders: i64) -> i64 {
    if kept_orders <= 0 {
        return 0;
    }
    omzet
        .checked_add(kept_orders / 2)
        .map_or(0, |n| n / kept_orders)
}

/// `GET /api/admin/reports/daily?date=YYYY-MM-DD` (422 REPORT_DATE_INVALID via
/// `time::parse_business_date`).
pub async fn daily_report(
    s: &AppState,
    who: &StaffSession,
    business_date: &str,
) -> Result<DailyReport, AppError> {
    require_role(who, MANAGERS, permission::REPORT_VIEW)?;
    let date = crate::time::parse_business_date(business_date)?;
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let rows =
        repo::reports::daily(s.db.read(), &outlet.id, &date, outlet.utc_offset_minutes).await?;
    let (from, to) = crate::time::business_day_bounds(&date, outlet.utc_offset_minutes)
        .map_err(|e| AppError::Internal(e.to_string()))?;
    let mut conn = s.db.read().acquire().await?;
    let unapplied = repo::payments::refunds_needed(&mut *conn, &outlet.id, from, to).await?;
    let names = super::views::staff_names(&mut conn, &outlet.id).await?;
    let mut refunds_needed = Vec::with_capacity(unapplied.len());
    for p in &unapplied {
        let order = repo::orders::get_in_outlet(&mut *conn, &outlet.id, &p.order_id).await?;
        refunds_needed.push(super::refunds::refund_row(p, order.as_ref(), &names));
    }
    let cancelled = repo::reports::cancelled_by_reason(&mut *conn, &outlet.id, &date).await?;
    let cancelled_count = |reason: &str| {
        cancelled
            .iter()
            .filter(|(r, _)| r == reason)
            .map(|(_, n)| *n)
            .sum::<i64>()
    };
    let cash_by_staff = repo::reports::cash_by_staff(&mut *conn, &outlet.id, &date)
        .await?
        .into_iter()
        .map(
            |(staff_id, display_name, confirmations, amount)| CashByStaff {
                staff_id,
                display_name,
                confirmations,
                amount,
            },
        )
        .collect();
    drop(conn);
    let kept_orders = rows.paid_orders - rows.voided_orders;
    let omzet = rows.gross_sales - rows.voided_amount;
    let self_order: i64 = rows
        .by_channel
        .iter()
        .filter(|(c, _, _)| matches!(c, Channel::QrTable | Channel::QrCounter))
        .map(|(_, n, _)| *n)
        .sum();
    let sdg = outlet.sdg_card_enabled.then(|| SdgCard {
        orders_total: kept_orders,
        self_order_orders: self_order,
        self_order_ratio_bp: if kept_orders > 0 {
            self_order * 10_000 / kept_orders
        } else {
            0
        },
        paper_slips_avoided_estimate: self_order,
        paper_grams_avoided_estimate: outlet
            .sdg_grams_per_100_sheets
            .map(|g| self_order * g / 100),
        median_paid_to_ready_s: percentile(&rows.paid_to_ready_s, 50),
    });
    Ok(DailyReport {
        business_date: date,
        generated_at: s.now_ms(),
        outlet: outlet_brief(s, &outlet),
        totals: ReportTotals {
            paid_orders: rows.paid_orders,
            kept_orders,
            gross_sales: rows.gross_sales,
            voided_orders: rows.voided_orders,
            voided_amount: rows.voided_amount,
            omzet,
            cancelled_unpaid: rows.cancelled_unpaid,
            avg_ticket: avg_ticket(omzet, kept_orders),
            items_sold: rows.items_sold,
        },
        by_method: rows
            .by_method
            .iter()
            .map(|(k, n, a)| Breakdown {
                key: k.as_str().to_owned(),
                orders: *n,
                amount: *a,
            })
            .collect(),
        by_channel: rows
            .by_channel
            .iter()
            .map(|(k, n, a)| Breakdown {
                key: k.as_str().to_owned(),
                orders: *n,
                amount: *a,
            })
            .collect(),
        by_service_mode: rows
            .by_service_mode
            .iter()
            .map(|(k, n, a)| Breakdown {
                key: k.as_str().to_owned(),
                orders: *n,
                amount: *a,
            })
            .collect(),
        by_hour: rows
            .by_hour
            .iter()
            .map(|(h, n, a)| HourBucket {
                hour: u8::try_from(*h).unwrap_or(0),
                orders: *n,
                amount: *a,
            })
            .collect(),
        top_items: rows
            .top_items
            .iter()
            .map(|(id, name, qty, amount)| TopItem {
                item_id: id.clone(),
                name: name.clone(),
                qty: *qty,
                amount: *amount,
            })
            .collect(),
        prep: PrepStats {
            ready_count: i64::try_from(rows.paid_to_ready_s.len()).unwrap_or(0),
            median_paid_to_ready_s: percentile(&rows.paid_to_ready_s, 50),
            p90_paid_to_ready_s: percentile(&rows.paid_to_ready_s, 90),
        },
        refunds_needed,
        sdg,
        cash_by_staff,
        cancelled_by_customer: cancelled_count("customer"),
        cancelled_by_cashier: cancelled_count("cashier"),
        expired_unpaid: cancelled_count("expired"),
    })
}

/// `GET /api/admin/reports/daily/orders?date=` (ManagerOps): one row per paid or voided order
/// of the business date, by payment time, for the S7 table and the void action (`voidable`:
/// paid and queued, preparing, ready or completed, the `void_order` precondition).
pub async fn daily_orders(
    s: &AppState,
    who: &StaffSession,
    business_date: &str,
) -> Result<Vec<ReportOrderRow>, AppError> {
    require_role(who, MANAGERS, permission::REPORT_VIEW)?;
    let date = crate::time::parse_business_date(business_date)?;
    let rows = repo::reports::order_rows(s.db.read(), &who.outlet_id, &date).await?;
    Ok(rows
        .into_iter()
        .map(|r| ReportOrderRow {
            voidable: r.payment_status == PaymentStatus::Paid
                && matches!(
                    r.status,
                    OrderStatus::Queued
                        | OrderStatus::Preparing
                        | OrderStatus::Ready
                        | OrderStatus::Completed
                ),
            confirmed_by_name: r
                .confirmed_by_name
                .filter(|_| r.payment_method == PaymentMethod::Cash),
            order_id: r.order_id,
            queue_code: r.queue_code.unwrap_or_default(),
            paid_at: r.paid_at,
            channel: r.channel,
            service_mode: r.service_mode,
            table_label: r.table_label,
            payment_method: r.payment_method,
            item_count: r.item_count,
            total: r.total,
            status: r.status,
        })
        .collect())
}

fn channel_label(c: Channel) -> &'static str {
    match c {
        Channel::QrTable => "QR Meja",
        Channel::QrCounter => "QR Konter",
        Channel::Cashier => "Kasir",
    }
}

/// `GET /staff/laporan/{file}` (5.10): `(filename, body)` with `filename` built from the
/// validated date (`laporan-YYYY-MM-DD.csv`); RFC 4180 with a UTF-8 BOM, formula-safe cells, no
/// nickname or note columns; audit `report.exported`.
pub async fn daily_csv(
    s: &AppState,
    who: &StaffSession,
    business_date: &str,
) -> Result<(String, String), AppError> {
    require_role(who, MANAGERS, permission::REPORT_EXPORT)?;
    let date = crate::time::parse_business_date(business_date)?;
    let outlet = outlet_of(s, &who.outlet_id).await?;
    let rows = repo::reports::order_rows(s.db.read(), &outlet.id, &date).await?;
    let mut out = String::from("\u{feff}");
    let header = CSV_HEADER.map(csv_text);
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    let blank = || csv_text("");
    for r in &rows {
        let jam = crate::time::local_hhmm(r.paid_at, outlet.utc_offset_minutes)
            .map_err(|e| AppError::Internal(e.to_string()))?;
        let cash = r.payment_method == PaymentMethod::Cash;
        let cash_cell = |v: Option<i64>| match v {
            Some(n) if cash => csv_number(n),
            _ => blank(),
        };
        let cells = [
            csv_text(&date),
            csv_text(&jam),
            csv_text(r.queue_code.as_deref().unwrap_or_default()),
            csv_text(channel_label(r.channel)),
            csv_text(r.service_mode.label_id()),
            csv_text(r.table_label.as_deref().unwrap_or_default()),
            csv_text(r.payment_method.label_id()),
            csv_number(r.item_count),
            csv_number(r.subtotal),
            csv_number(r.tax_amount),
            csv_number(r.service_amount),
            csv_number(r.total),
            cash_cell(r.cash_received),
            cash_cell(r.change_due),
            csv_text(r.status.staff_label()),
            match (&r.confirmed_by_name, cash) {
                (Some(name), true) => csv_text(name),
                _ => blank(),
            },
        ];
        out.push_str(&cells.join(","));
        out.push_str("\r\n");
    }
    let now = s.now_ms();
    let mut e = audit_entry(
        &who.organization_id,
        Some(&who.outlet_id),
        now,
        (ActorKind::Staff, Some(&who.staff_id)),
        "report.exported",
        ("report", Some(date.clone())),
    );
    e.after = Some(serde_json::json!({ "date": date, "rows": rows.len() }));
    let mut tx = s.db.begin_write().await?;
    repo::audit::append(&mut tx, &e).await?;
    tx.commit().await?;
    Ok((format!("laporan-{date}.csv"), out))
}

#[cfg(test)]
mod tests {
    use super::avg_ticket;

    #[test]
    fn the_average_ticket_rounds_to_the_nearest_rupiah() {
        // 03 AC-S7-03 (UX-20): Rp1.132.000 over 41 orders is Rp27.609,75..., shown Rp27.610
        assert_eq!(avg_ticket(1_132_000, 41), 27_610);
        assert_eq!(avg_ticket(8_000, 2), 4_000, "an exact average stays");
        assert_eq!(avg_ticket(10_000, 3), 3_333, "below the half rounds down");
        assert_eq!(avg_ticket(20_000, 3), 6_667, "above the half rounds up");
        assert_eq!(avg_ticket(3, 2), 2, "exactly half rounds up");
        assert_eq!(avg_ticket(5_000, 4), 1_250);
        assert_eq!(avg_ticket(0, 0), 0, "no orders: the tile shows Belum ada");
        assert_eq!(avg_ticket(4_000, 0), 0);
        assert_eq!(avg_ticket(i64::MAX, 3), 0, "an overflow never wraps");
    }
}
