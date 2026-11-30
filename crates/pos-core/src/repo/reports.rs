//! Daily report aggregates and the CSV export rows (05 7.4, 8.7; 06 SEC-65, SEC-66).

use sqlx::SqliteExecutor;

use crate::domain::{
    Channel, MenuItemId, OrderId, OrderStatus, OutletId, PaymentMethod, PaymentStatus, ServiceMode,
    StaffId,
};

/// Aggregates of one business date, as SQL returns them (the service shapes `DailyReport`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DailyReportRows {
    /// Orders paid that day (voided ones included).
    pub paid_orders: i64,
    /// Sum of their totals.
    pub gross_sales: i64,
    /// Voided orders.
    pub voided_orders: i64,
    /// Sum of voided totals.
    pub voided_amount: i64,
    /// Unpaid orders cancelled that day.
    pub cancelled_unpaid: i64,
    /// Quantity sold on paid, non-voided orders.
    pub items_sold: i64,
    /// `(method, orders, amount)` of paid, non-voided orders.
    pub by_method: Vec<(PaymentMethod, i64, i64)>,
    /// `(channel, orders, amount)`.
    pub by_channel: Vec<(Channel, i64, i64)>,
    /// `(service mode, orders, amount)`.
    pub by_service_mode: Vec<(ServiceMode, i64, i64)>,
    /// `(local hour, orders, amount)`.
    pub by_hour: Vec<(i64, i64, i64)>,
    /// `(item, name, quantity, amount)`, most sold first.
    pub top_items: Vec<(Option<MenuItemId>, String, i64, i64)>,
    /// `ready_at - paid_at` in seconds for orders that became ready.
    pub paid_to_ready_s: Vec<i64>,
}

/// One paid or voided order of a business date with its applied payment (5.10): the S7 orders
/// table and the CSV export read the same rows. No nickname, note, token, bill code or gateway
/// reference (06 SEC-65).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct ReportOrderDbRow {
    /// Order.
    pub order_id: OrderId,
    /// Paid at (ms).
    pub paid_at: i64,
    /// Queue code.
    pub queue_code: Option<String>,
    /// Channel.
    pub channel: Channel,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table label snapshot.
    pub table_label: Option<String>,
    /// `payments.method` of the applied payment (`paid` or `refunded`), the order's own method
    /// only when no such row exists.
    pub payment_method: PaymentMethod,
    /// Item count.
    pub item_count: i64,
    /// Subtotal.
    pub subtotal: i64,
    /// Tax.
    pub tax_amount: i64,
    /// Service.
    pub service_amount: i64,
    /// Total.
    pub total: i64,
    /// Order status.
    pub status: OrderStatus,
    /// Order payment status.
    pub payment_status: PaymentStatus,
    /// Cash tendered (cash only).
    pub cash_received: Option<i64>,
    /// Change (cash only).
    pub change_due: Option<i64>,
    /// Display name of the staff member who confirmed the cash.
    pub confirmed_by_name: Option<String>,
}

/// The applied payment of each paid order of `?1` on business date `?2` (5.10): its `paid`
/// payment, or, after a cash refund, the `refunded` one settled together with the order. A late
/// or double payment (`paid_unapplied`, later `refunded`) settles at another time.
macro_rules! applied_cte {
    () => {
        "applied AS (
             SELECT order_id, method, cash_received, change_due, confirmed_by_staff_id FROM (
                 SELECT p.order_id, p.method, p.cash_received, p.change_due,
                        p.confirmed_by_staff_id,
                        row_number() OVER (
                            PARTITION BY p.order_id
                            ORDER BY (p.status = 'paid') DESC, (p.paid_at = o.paid_at) DESC,
                                     p.paid_at, p.created_at, p.id) AS rn
                 FROM payments p JOIN orders o ON o.id = p.order_id
                 WHERE o.outlet_id = ?1 AND o.business_date = ?2 AND o.paid_at IS NOT NULL
                   AND p.status IN ('paid', 'refunded'))
             WHERE rn = 1)"
    };
}

#[derive(sqlx::FromRow)]
struct DailyRaw {
    paid_orders: i64,
    gross_sales: i64,
    voided_orders: i64,
    voided_amount: i64,
    cancelled_unpaid: i64,
    items_sold: i64,
    by_method: String,
    by_channel: String,
    by_service_mode: String,
    by_hour: String,
    top_items: String,
    paid_to_ready: String,
}

fn json_rows<T: serde::de::DeserializeOwned>(raw: &str) -> sqlx::Result<Vec<T>> {
    serde_json::from_str(raw).map_err(|e| sqlx::Error::Decode(Box::new(e)))
}

/// Aggregates for `business_date` in one statement (one consistent read). Hour buckets use
/// the outlet's local hour (`utc_offset_minutes`).
pub async fn daily<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    business_date: &str,
    utc_offset_minutes: i32,
) -> sqlx::Result<DailyReportRows> {
    let raw: DailyRaw = sqlx::query_as(concat!(
        "WITH ",
        applied_cte!(),
        ",
         paid AS (
             SELECT o.id AS id, COALESCE(a.method, o.payment_method) AS payment_method,
                    o.channel AS channel, o.service_mode AS service_mode, o.total AS total,
                    o.item_count AS item_count, o.status AS status, o.paid_at AS paid_at,
                    o.ready_at AS ready_at
             FROM orders o LEFT JOIN applied a ON a.order_id = o.id
             WHERE o.outlet_id = ?1 AND o.business_date = ?2 AND o.paid_at IS NOT NULL),
         kept AS (
             SELECT id, payment_method, channel, service_mode, total, item_count, status, paid_at,
                    ready_at
             FROM paid WHERE status <> 'voided')
         SELECT
             (SELECT count(*) FROM paid) AS paid_orders,
             (SELECT COALESCE(sum(total), 0) FROM paid) AS gross_sales,
             (SELECT count(*) FROM paid WHERE status = 'voided') AS voided_orders,
             (SELECT COALESCE(sum(total), 0) FROM paid WHERE status = 'voided') AS voided_amount,
             (SELECT count(*) FROM orders
              WHERE outlet_id = ?1 AND business_date = ?2 AND status = 'cancelled') AS cancelled_unpaid,
             (SELECT COALESCE(sum(item_count), 0) FROM kept) AS items_sold,
             (SELECT json_group_array(json_array(k, n, a)) FROM (
                  SELECT payment_method AS k, count(*) AS n, sum(total) AS a FROM kept
                  GROUP BY payment_method ORDER BY payment_method)) AS by_method,
             (SELECT json_group_array(json_array(k, n, a)) FROM (
                  SELECT channel AS k, count(*) AS n, sum(total) AS a FROM kept
                  GROUP BY channel ORDER BY channel)) AS by_channel,
             (SELECT json_group_array(json_array(k, n, a)) FROM (
                  SELECT service_mode AS k, count(*) AS n, sum(total) AS a FROM kept
                  GROUP BY service_mode ORDER BY service_mode)) AS by_service_mode,
             (SELECT json_group_array(json_array(h, n, a)) FROM (
                  SELECT ((paid_at + ?3) / 3600000) % 24 AS h, count(*) AS n, sum(total) AS a
                  FROM kept GROUP BY h ORDER BY h)) AS by_hour,
             (SELECT json_group_array(json_array(i, nm, q, a)) FROM (
                  SELECT oi.menu_item_id AS i, oi.name AS nm, sum(oi.quantity) AS q,
                         sum(oi.line_total) AS a
                  FROM order_items oi JOIN kept k ON k.id = oi.order_id
                  GROUP BY oi.menu_item_id, oi.name ORDER BY q DESC, a DESC, nm LIMIT 10)) AS top_items,
             (SELECT json_group_array(s) FROM (
                  SELECT (ready_at - paid_at) / 1000 AS s FROM kept
                  WHERE ready_at IS NOT NULL AND ready_at >= paid_at ORDER BY s)) AS paid_to_ready",
    ))
    .bind(outlet)
    .bind(business_date)
    .bind(i64::from(utc_offset_minutes) * 60_000)
    .fetch_one(exec)
    .await?;
    let keyed = |raw: &str| -> sqlx::Result<Vec<(String, i64, i64)>> { json_rows(raw) };
    let by_method = keyed(&raw.by_method)?
        .into_iter()
        .filter_map(|(k, n, a)| PaymentMethod::parse(&k).map(|m| (m, n, a)))
        .collect();
    let by_channel = keyed(&raw.by_channel)?
        .into_iter()
        .filter_map(|(k, n, a)| Channel::parse(&k).map(|c| (c, n, a)))
        .collect();
    let by_service_mode = keyed(&raw.by_service_mode)?
        .into_iter()
        .filter_map(|(k, n, a)| ServiceMode::parse(&k).map(|m| (m, n, a)))
        .collect();
    let by_hour: Vec<(i64, i64, i64)> = json_rows(&raw.by_hour)?;
    let top: Vec<(Option<String>, String, i64, i64)> = json_rows(&raw.top_items)?;
    let mut paid_to_ready_s: Vec<i64> = json_rows(&raw.paid_to_ready)?;
    paid_to_ready_s.sort_unstable();
    Ok(DailyReportRows {
        paid_orders: raw.paid_orders,
        gross_sales: raw.gross_sales,
        voided_orders: raw.voided_orders,
        voided_amount: raw.voided_amount,
        cancelled_unpaid: raw.cancelled_unpaid,
        items_sold: raw.items_sold,
        by_method,
        by_channel,
        by_service_mode,
        by_hour,
        top_items: top
            .into_iter()
            .map(|(id, name, qty, amount)| (id.map(MenuItemId), name, qty, amount))
            .collect(),
        paid_to_ready_s,
    })
}

/// Every paid or voided order of `business_date` with its applied payment, by payment time
/// (5.10; the S7 table and the CSV).
pub async fn order_rows<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    business_date: &str,
) -> sqlx::Result<Vec<ReportOrderDbRow>> {
    sqlx::query_as(concat!(
        "WITH ",
        applied_cte!(),
        "
         SELECT o.id AS order_id, o.paid_at AS paid_at, o.queue_code AS queue_code,
                o.channel AS channel, o.service_mode AS service_mode,
                o.table_label AS table_label,
                COALESCE(a.method, o.payment_method) AS payment_method,
                o.item_count AS item_count, o.subtotal AS subtotal,
                o.tax_amount AS tax_amount, o.service_amount AS service_amount,
                o.total AS total, o.status AS status, o.payment_status AS payment_status,
                a.cash_received AS cash_received, a.change_due AS change_due,
                s.display_name AS confirmed_by_name
         FROM orders o
         LEFT JOIN applied a ON a.order_id = o.id
         LEFT JOIN staff s ON s.id = a.confirmed_by_staff_id AND s.outlet_id = o.outlet_id
         WHERE o.outlet_id = ?1 AND o.business_date = ?2 AND o.paid_at IS NOT NULL
         ORDER BY o.paid_at, o.queue_no, o.id"
    ))
    .bind(outlet)
    .bind(business_date)
    .fetch_all(exec)
    .await
}

/// Unpaid cancellations of a business date by reason: `(reason, count)`.
pub async fn cancelled_by_reason<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    business_date: &str,
) -> sqlx::Result<Vec<(String, i64)>> {
    sqlx::query_as(
        "SELECT cancel_reason, COUNT(*) FROM orders
         WHERE outlet_id = ?1 AND business_date = ?2 AND status = 'cancelled'
           AND cancel_reason IS NOT NULL
         GROUP BY cancel_reason",
    )
    .bind(outlet)
    .bind(business_date)
    .fetch_all(exec)
    .await
}

/// Cash confirmations of a business date per confirming staff member:
/// `(staff_id, display_name, confirmations, amount)`, largest amount first.
pub async fn cash_by_staff<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    business_date: &str,
) -> sqlx::Result<Vec<(StaffId, String, i64, i64)>> {
    sqlx::query_as(
        "SELECT p.confirmed_by_staff_id, s.display_name, COUNT(*), SUM(p.amount)
         FROM payments p
         JOIN orders o ON o.id = p.order_id
         JOIN staff s ON s.id = p.confirmed_by_staff_id
         WHERE o.outlet_id = ?1 AND o.business_date = ?2 AND p.method = 'cash'
           AND p.status IN ('paid', 'refunded') AND p.confirmed_by_staff_id IS NOT NULL
         GROUP BY p.confirmed_by_staff_id, s.display_name
         ORDER BY SUM(p.amount) DESC, s.display_name",
    )
    .bind(outlet)
    .bind(business_date)
    .fetch_all(exec)
    .await
}
