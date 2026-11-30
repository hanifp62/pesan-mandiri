//! `orders`, `order_items`, `order_item_options`.

use sqlx::{SqliteConnection, SqliteExecutor};

use super::Patch;
use crate::domain::{
    CancelReason, Channel, MenuItemId, OptionId, OrderId, OrderItemId, OrderStatus, OrganizationId,
    OutletId, PaymentMethod, PaymentStatus, ServiceMode, StaffId, TableId, TableSource,
};

/// `orders` row (DDL order).
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OrderRow {
    /// Internal id.
    pub id: OrderId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// 22-char capability token.
    pub public_token: String,
    /// Where it was placed.
    pub channel: Channel,
    /// Dine-in or takeaway.
    pub service_mode: ServiceMode,
    /// Table (only for `qr_table`).
    pub table_id: Option<TableId>,
    /// Table label snapshot.
    pub table_label: Option<String>,
    /// How the table was known.
    pub table_source: Option<TableSource>,
    /// Optional nickname, 1 to 20 chars (PII, purged at 30 days).
    pub nickname: Option<String>,
    /// SHA-256 of the `pm_dev` cookie (PII).
    pub device_hash: Option<String>,
    /// Order status.
    pub status: OrderStatus,
    /// Payment status.
    pub payment_status: PaymentStatus,
    /// Chosen method.
    pub payment_method: PaymentMethod,
    /// Sum of line totals.
    pub subtotal: i64,
    /// Tax rate snapshot.
    pub tax_rate_bp: i64,
    /// Tax amount.
    pub tax_amount: i64,
    /// Service rate snapshot.
    pub service_rate_bp: i64,
    /// Service amount.
    pub service_amount: i64,
    /// `subtotal + tax + service` (no QRIS surcharge, ever).
    pub total: i64,
    /// Total quantity.
    pub item_count: i64,
    /// Cash bill code (6 chars).
    pub bill_code: Option<String>,
    /// QRIS or cash deadline.
    pub payment_expires_at: Option<i64>,
    /// Cash bill extensions used.
    pub extensions_used: i64,
    /// Daily queue number (once paid).
    pub queue_no: Option<i64>,
    /// `A-023` (once paid).
    pub queue_code: Option<String>,
    /// `YYYY-MM-DD` in outlet time.
    pub business_date: String,
    /// Cash received.
    pub cash_received: Option<i64>,
    /// Change given.
    pub change_due: Option<i64>,
    /// Why it was cancelled.
    pub cancel_reason: Option<CancelReason>,
    /// Why it was voided.
    pub void_reason: Option<String>,
    /// Cashier who entered it.
    pub created_by_staff_id: Option<StaffId>,
    /// Cashier who confirmed cash.
    pub paid_confirmed_by_staff_id: Option<StaffId>,
    /// Owner who approved the void.
    pub voided_by_staff_id: Option<StaffId>,
    /// Cashier who cancelled.
    pub cancelled_by_staff_id: Option<StaffId>,
    /// Replacement order ("Buat QRIS Baru").
    pub replaced_by_order_id: Option<OrderId>,
    /// Bumped by trigger on every update.
    pub version: i64,
    /// Created (ms).
    pub created_at: i64,
    /// Updated (ms).
    pub updated_at: i64,
    /// Paid (ms).
    pub paid_at: Option<i64>,
    /// Preparing (ms).
    pub preparing_at: Option<i64>,
    /// Ready (ms).
    pub ready_at: Option<i64>,
    /// Completed (ms).
    pub completed_at: Option<i64>,
    /// Cancelled (ms).
    pub cancelled_at: Option<i64>,
    /// Voided (ms).
    pub voided_at: Option<i64>,
    /// Last TV call (ms).
    pub last_called_at: Option<i64>,
    /// PII purge time.
    pub pii_purged_at: Option<i64>,
}

macro_rules! order_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, public_token, channel, service_mode, table_id,
                    table_label, table_source, nickname, device_hash, status, payment_status,
                    payment_method, subtotal, tax_rate_bp, tax_amount, service_rate_bp, service_amount,
                    total, item_count, bill_code, payment_expires_at, extensions_used, queue_no, queue_code,
                    business_date, cash_received, change_due, cancel_reason, void_reason,
                    created_by_staff_id, paid_confirmed_by_staff_id, voided_by_staff_id,
                    cancelled_by_staff_id, replaced_by_order_id, version, created_at, updated_at, paid_at,
                    preparing_at, ready_at, completed_at, cancelled_at, voided_at, last_called_at,
                    pii_purged_at
             FROM orders ",
            $tail
        )
    };
}

/// `order_items` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OrderItemRow {
    /// Id.
    pub id: OrderItemId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Order.
    pub order_id: OrderId,
    /// Menu item (NULL if the item row is gone; the name is a snapshot).
    pub menu_item_id: Option<MenuItemId>,
    /// Name snapshot.
    pub name: String,
    /// Unit price snapshot.
    pub unit_price: i64,
    /// Sum of option deltas per unit.
    pub options_price: i64,
    /// Quantity.
    pub quantity: i64,
    /// `(unit_price + options_price) * quantity`.
    pub line_total: i64,
    /// Line note (PII).
    pub note: Option<String>,
    /// Position.
    pub sort_order: i64,
}

/// `order_item_options` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OrderItemOptionRow {
    /// Id.
    pub id: String,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Line.
    pub order_item_id: OrderItemId,
    /// Option (snapshot names below survive its deletion).
    pub option_id: Option<OptionId>,
    /// Group name snapshot.
    pub group_name: String,
    /// Option name snapshot.
    pub option_name: String,
    /// Delta snapshot.
    pub price_delta: i64,
    /// Position of the option on the line (stable order on tickets and receipts).
    pub sort_order: i64,
}

/// One order line with its options.
pub type OrderLineRows = (OrderItemRow, Vec<OrderItemOptionRow>);

/// Values for a new order (status `pending_payment`, payment status `unpaid`).
#[derive(Debug, Clone)]
pub struct NewOrder {
    /// Id.
    pub id: OrderId,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Capability token (`codes::public_token`).
    pub public_token: String,
    /// Channel.
    pub channel: Channel,
    /// Service mode.
    pub service_mode: ServiceMode,
    /// Table (qr_table only).
    pub table_id: Option<TableId>,
    /// Table label snapshot.
    pub table_label: Option<String>,
    /// Table source.
    pub table_source: Option<TableSource>,
    /// Nickname (already normalized; `None` when the outlet does not collect it).
    pub nickname: Option<String>,
    /// Device cookie hash.
    pub device_hash: Option<String>,
    /// Payment method.
    pub payment_method: PaymentMethod,
    /// Subtotal.
    pub subtotal: i64,
    /// Tax rate snapshot.
    pub tax_rate_bp: i64,
    /// Tax amount.
    pub tax_amount: i64,
    /// Service rate snapshot.
    pub service_rate_bp: i64,
    /// Service amount.
    pub service_amount: i64,
    /// Total.
    pub total: i64,
    /// Total quantity.
    pub item_count: i64,
    /// Cash bill code.
    pub bill_code: Option<String>,
    /// Deadline.
    pub payment_expires_at: Option<i64>,
    /// Business date at creation.
    pub business_date: String,
    /// Cashier who entered it.
    pub created_by_staff_id: Option<StaffId>,
    /// Created (ms).
    pub created_at: i64,
}

/// One option of a new line.
#[derive(Debug, Clone)]
pub struct NewOrderLineOption {
    /// Row id (`codes::new_id`).
    pub id: String,
    /// Option.
    pub option_id: Option<OptionId>,
    /// Group name snapshot.
    pub group_name: String,
    /// Option name snapshot.
    pub option_name: String,
    /// Delta snapshot.
    pub price_delta: i64,
    /// Position on the line.
    pub sort_order: i64,
}

/// One new line.
#[derive(Debug, Clone)]
pub struct NewOrderLine {
    /// Id.
    pub id: OrderItemId,
    /// Menu item.
    pub menu_item_id: Option<MenuItemId>,
    /// Name snapshot.
    pub name: String,
    /// Unit price snapshot.
    pub unit_price: i64,
    /// Options price per unit.
    pub options_price: i64,
    /// Quantity.
    pub quantity: i64,
    /// Line total.
    pub line_total: i64,
    /// Note.
    pub note: Option<String>,
    /// Position.
    pub sort_order: i64,
    /// Options.
    pub options: Vec<NewOrderLineOption>,
}

/// Every mutable column of a status change (05 5.1); `status` is the target and the update
/// applies only while the stored status equals the expected one.
#[derive(Debug, Clone)]
pub struct OrderUpdate {
    /// New status (equal to the expected one for updates that keep the status).
    pub status: OrderStatus,
    /// New payment status (`None` keeps it).
    pub payment_status: Option<PaymentStatus>,
    /// New payment method (`None` keeps it).
    pub payment_method: Option<PaymentMethod>,
    /// Bill code.
    pub bill_code: Patch<String>,
    /// Deadline.
    pub payment_expires_at: Patch<i64>,
    /// Extensions used (`None` keeps it).
    pub extensions_used: Option<i64>,
    /// Queue number.
    pub queue_no: Patch<i64>,
    /// Queue code.
    pub queue_code: Patch<String>,
    /// Business date (`None` keeps it; payment sets today's date).
    pub business_date: Option<String>,
    /// Cash received.
    pub cash_received: Patch<i64>,
    /// Change.
    pub change_due: Patch<i64>,
    /// Cancel reason.
    pub cancel_reason: Patch<CancelReason>,
    /// Void reason.
    pub void_reason: Patch<String>,
    /// Confirming cashier.
    pub paid_confirmed_by_staff_id: Patch<StaffId>,
    /// Approving owner.
    pub voided_by_staff_id: Patch<StaffId>,
    /// Cancelling cashier.
    pub cancelled_by_staff_id: Patch<StaffId>,
    /// Replacement order.
    pub replaced_by_order_id: Patch<OrderId>,
    /// Paid at.
    pub paid_at: Patch<i64>,
    /// Preparing at.
    pub preparing_at: Patch<i64>,
    /// Ready at.
    pub ready_at: Patch<i64>,
    /// Completed at.
    pub completed_at: Patch<i64>,
    /// Cancelled at.
    pub cancelled_at: Patch<i64>,
    /// Voided at.
    pub voided_at: Patch<i64>,
    /// Last call.
    pub last_called_at: Patch<i64>,
}

impl OrderUpdate {
    /// An update to `status` that keeps every other column.
    pub fn to(status: OrderStatus) -> Self {
        Self {
            status,
            payment_status: None,
            payment_method: None,
            bill_code: Patch::Keep,
            payment_expires_at: Patch::Keep,
            extensions_used: None,
            queue_no: Patch::Keep,
            queue_code: Patch::Keep,
            business_date: None,
            cash_received: Patch::Keep,
            change_due: Patch::Keep,
            cancel_reason: Patch::Keep,
            void_reason: Patch::Keep,
            paid_confirmed_by_staff_id: Patch::Keep,
            voided_by_staff_id: Patch::Keep,
            cancelled_by_staff_id: Patch::Keep,
            replaced_by_order_id: Patch::Keep,
            paid_at: Patch::Keep,
            preparing_at: Patch::Keep,
            ready_at: Patch::Keep,
            completed_at: Patch::Keep,
            cancelled_at: Patch::Keep,
            voided_at: Patch::Keep,
            last_called_at: Patch::Keep,
        }
    }
}

/// Inserts the order row (money columns are immutable afterwards, trigger).
pub async fn insert(conn: &mut SqliteConnection, o: &NewOrder) -> sqlx::Result<()> {
    sqlx::query(
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode, table_id,
                             table_label, table_source, nickname, device_hash, payment_method,
                             subtotal, tax_rate_bp, tax_amount, service_rate_bp, service_amount, total,
                             item_count, bill_code, payment_expires_at, business_date, created_by_staff_id,
                             created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
                 ?19, ?20, ?21, ?22, ?23, ?24, ?24)",
    )
    .bind(&o.id)
    .bind(&o.organization_id)
    .bind(&o.outlet_id)
    .bind(&o.public_token)
    .bind(o.channel)
    .bind(o.service_mode)
    .bind(&o.table_id)
    .bind(&o.table_label)
    .bind(o.table_source)
    .bind(&o.nickname)
    .bind(&o.device_hash)
    .bind(o.payment_method)
    .bind(o.subtotal)
    .bind(o.tax_rate_bp)
    .bind(o.tax_amount)
    .bind(o.service_rate_bp)
    .bind(o.service_amount)
    .bind(o.total)
    .bind(o.item_count)
    .bind(&o.bill_code)
    .bind(o.payment_expires_at)
    .bind(&o.business_date)
    .bind(&o.created_by_staff_id)
    .bind(o.created_at)
    .execute(conn)
    .await?;
    Ok(())
}

/// Inserts the lines and their options of an order.
pub async fn insert_lines(
    conn: &mut SqliteConnection,
    organization_id: &OrganizationId,
    outlet: &OutletId,
    order: &OrderId,
    lines: &[NewOrderLine],
) -> sqlx::Result<()> {
    for l in lines {
        sqlx::query(
            "INSERT INTO order_items (id, organization_id, outlet_id, order_id, menu_item_id, name,
                                      unit_price, options_price, quantity, line_total, note, sort_order)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )
        .bind(&l.id)
        .bind(organization_id)
        .bind(outlet)
        .bind(order)
        .bind(&l.menu_item_id)
        .bind(&l.name)
        .bind(l.unit_price)
        .bind(l.options_price)
        .bind(l.quantity)
        .bind(l.line_total)
        .bind(&l.note)
        .bind(l.sort_order)
        .execute(&mut *conn)
        .await?;
        for o in &l.options {
            sqlx::query(
                "INSERT INTO order_item_options (id, organization_id, outlet_id, order_item_id, option_id,
                                                 group_name, option_name, price_delta, sort_order)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            )
            .bind(&o.id)
            .bind(organization_id)
            .bind(outlet)
            .bind(&l.id)
            .bind(&o.option_id)
            .bind(&o.group_name)
            .bind(&o.option_name)
            .bind(o.price_delta)
            .bind(o.sort_order)
            .execute(&mut *conn)
            .await?;
        }
    }
    Ok(())
}

/// Order by public token.
pub async fn get_by_token<'e, E: SqliteExecutor<'e>>(
    exec: E,
    token: &str,
) -> sqlx::Result<Option<OrderRow>> {
    sqlx::query_as(order_select!("WHERE public_token = ?1"))
        .bind(token)
        .fetch_optional(exec)
        .await
}

/// Order by id (any outlet; customer and job paths).
pub async fn get_by_id<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &OrderId,
) -> sqlx::Result<Option<OrderRow>> {
    sqlx::query_as(order_select!("WHERE id = ?1"))
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Order by id within an outlet (staff scoping: another outlet's id is a 404, 06 SEC-37).
pub async fn get_in_outlet<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    id: &OrderId,
) -> sqlx::Result<Option<OrderRow>> {
    sqlx::query_as(order_select!("WHERE outlet_id = ?1 AND id = ?2"))
        .bind(outlet)
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Lines of an order with their options, in `sort_order`.
pub async fn get_lines(
    conn: &mut SqliteConnection,
    order: &OrderId,
) -> sqlx::Result<Vec<OrderLineRows>> {
    let items: Vec<OrderItemRow> = sqlx::query_as(
        "SELECT id, organization_id, outlet_id, order_id, menu_item_id, name, unit_price, options_price,
                quantity, line_total, note, sort_order
         FROM order_items WHERE order_id = ?1 ORDER BY sort_order, id",
    )
    .bind(order)
    .fetch_all(&mut *conn)
    .await?;
    let options: Vec<OrderItemOptionRow> = sqlx::query_as(
        "SELECT o.id, o.organization_id, o.outlet_id, o.order_item_id, o.option_id, o.group_name,
                o.option_name, o.price_delta, o.sort_order
         FROM order_item_options o JOIN order_items i ON i.id = o.order_item_id
         WHERE i.order_id = ?1 ORDER BY o.sort_order, o.rowid",
    )
    .bind(order)
    .fetch_all(&mut *conn)
    .await?;
    Ok(items
        .into_iter()
        .map(|item| {
            let opts = options
                .iter()
                .filter(|o| o.order_item_id == item.id)
                .cloned()
                .collect();
            (item, opts)
        })
        .collect())
}

/// The pending order with that bill code, else the latest order that had it (for outcome
/// messages: paid, expired, cancelled).
pub async fn find_by_bill_code<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    code: &str,
) -> sqlx::Result<Option<OrderRow>> {
    sqlx::query_as(order_select!(
        "WHERE outlet_id = ?1 AND bill_code = ?2
         ORDER BY (status = 'pending_payment') DESC, created_at DESC LIMIT 1"
    ))
    .bind(outlet)
    .bind(code)
    .fetch_optional(exec)
    .await
}

/// Unpaid cash bills of an outlet, newest first (10.2 S2 pending list; ties by id).
pub async fn list_pending_cash<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<Vec<OrderRow>> {
    sqlx::query_as(order_select!(
        "WHERE outlet_id = ?1 AND status = 'pending_payment' AND payment_method = 'cash'
           AND bill_code IS NOT NULL
         ORDER BY created_at DESC, id DESC"
    ))
    .bind(outlet)
    .fetch_all(exec)
    .await
}

/// Kitchen board: queued, preparing and ready orders, plus completed ones since
/// `completed_since` (for "Kembalikan") and orders voided since `voided_since` (a voided order
/// was paid, so it reached the kitchen; void banner, BUILD_SPEC 3.4.4), oldest payment first.
pub async fn list_board<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    completed_since: i64,
    voided_since: i64,
) -> sqlx::Result<Vec<OrderRow>> {
    sqlx::query_as(order_select!(
        "WHERE outlet_id = ?1 AND (status IN ('queued', 'preparing', 'ready')
                                   OR (status = 'completed' AND completed_at >= ?2)
                                   OR (status = 'voided' AND voided_at >= ?3))
         ORDER BY paid_at, queue_no"
    ))
    .bind(outlet)
    .bind(completed_since)
    .bind(voided_since)
    .fetch_all(exec)
    .await
}

/// Orders by a list of public tokens (`json_tokens` from `repo::json_list`).
pub async fn status_batch<'e, E: SqliteExecutor<'e>>(
    exec: E,
    json_tokens: &str,
) -> sqlx::Result<Vec<OrderRow>> {
    sqlx::query_as(order_select!(
        "WHERE public_token IN (SELECT value FROM json_each(?1))"
    ))
    .bind(json_tokens)
    .fetch_all(exec)
    .await
}

/// Paid orders of the same business day with a lower queue number that public audiences see
/// as not ready yet: `queued` or `preparing` in the public projection (3.4.6 rule 4 lists
/// `ahead_count` among the public views). An order whose held steps keep it behind its real
/// `ready` or `completed` counts by the `from` of the first step of its held run, as
/// `order_events::held_run_for_order` and `domain::public_projection` read it, so a "Tandai
/// Siap" undone inside its hold never changes the count on another phone (rule 5; RT-01).
pub async fn ahead_count<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    business_date: &str,
    queue_no: i64,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM orders o
         WHERE o.outlet_id = ?1 AND o.business_date = ?2 AND o.queue_no < ?3
           AND (o.status IN ('queued', 'preparing')
                OR (o.status IN ('ready', 'completed')
                    AND (SELECT e.from_status FROM order_status_events e
                         WHERE e.order_id = o.id AND e.kind = 'forward'
                           AND e.announced_at IS NULL AND e.undone_at IS NULL
                           AND e.id > COALESCE((SELECT max(x.id) FROM order_status_events x
                                                WHERE x.order_id = o.id AND x.kind <> 'undo'
                                                  AND x.undone_at IS NULL
                                                  AND (x.kind <> 'forward'
                                                       OR x.announced_at IS NOT NULL)), 0)
                         ORDER BY e.id LIMIT 1) IN ('queued', 'preparing')))",
    )
    .bind(outlet)
    .bind(business_date)
    .bind(queue_no)
    .fetch_one(exec)
    .await
}

/// Public token of an order (for `replaced_by`).
pub async fn public_token_of<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: &OrderId,
) -> sqlx::Result<Option<String>> {
    sqlx::query_scalar("SELECT public_token FROM orders WHERE id = ?1")
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// Applies `update` only while the stored status equals `expected` (05 5.1 concurrency
/// rule). Returns rows affected: 0 means reload and compare.
pub async fn set_status(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    id: &OrderId,
    expected: OrderStatus,
    u: &OrderUpdate,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE orders SET
             status = ?4,
             payment_status = COALESCE(?5, payment_status),
             payment_method = COALESCE(?6, payment_method),
             bill_code = CASE ?7 WHEN 1 THEN ?8 WHEN 2 THEN NULL ELSE bill_code END,
             payment_expires_at = CASE ?9 WHEN 1 THEN ?10 WHEN 2 THEN NULL ELSE payment_expires_at END,
             extensions_used = COALESCE(?11, extensions_used),
             queue_no = CASE ?12 WHEN 1 THEN ?13 WHEN 2 THEN NULL ELSE queue_no END,
             queue_code = CASE ?14 WHEN 1 THEN ?15 WHEN 2 THEN NULL ELSE queue_code END,
             business_date = COALESCE(?16, business_date),
             cash_received = CASE ?17 WHEN 1 THEN ?18 WHEN 2 THEN NULL ELSE cash_received END,
             change_due = CASE ?19 WHEN 1 THEN ?20 WHEN 2 THEN NULL ELSE change_due END,
             cancel_reason = CASE ?21 WHEN 1 THEN ?22 WHEN 2 THEN NULL ELSE cancel_reason END,
             void_reason = CASE ?23 WHEN 1 THEN ?24 WHEN 2 THEN NULL ELSE void_reason END,
             paid_confirmed_by_staff_id = CASE ?25 WHEN 1 THEN ?26 WHEN 2 THEN NULL
                                          ELSE paid_confirmed_by_staff_id END,
             voided_by_staff_id = CASE ?27 WHEN 1 THEN ?28 WHEN 2 THEN NULL ELSE voided_by_staff_id END,
             cancelled_by_staff_id = CASE ?29 WHEN 1 THEN ?30 WHEN 2 THEN NULL
                                     ELSE cancelled_by_staff_id END,
             replaced_by_order_id = CASE ?31 WHEN 1 THEN ?32 WHEN 2 THEN NULL ELSE replaced_by_order_id END,
             paid_at = CASE ?33 WHEN 1 THEN ?34 WHEN 2 THEN NULL ELSE paid_at END,
             preparing_at = CASE ?35 WHEN 1 THEN ?36 WHEN 2 THEN NULL ELSE preparing_at END,
             ready_at = CASE ?37 WHEN 1 THEN ?38 WHEN 2 THEN NULL ELSE ready_at END,
             completed_at = CASE ?39 WHEN 1 THEN ?40 WHEN 2 THEN NULL ELSE completed_at END,
             cancelled_at = CASE ?41 WHEN 1 THEN ?42 WHEN 2 THEN NULL ELSE cancelled_at END,
             voided_at = CASE ?43 WHEN 1 THEN ?44 WHEN 2 THEN NULL ELSE voided_at END,
             last_called_at = CASE ?45 WHEN 1 THEN ?46 WHEN 2 THEN NULL ELSE last_called_at END,
             updated_at = ?47
         WHERE id = ?1 AND outlet_id = ?2 AND status = ?3",
    )
    .bind(id)
    .bind(outlet)
    .bind(expected)
    .bind(u.status)
    .bind(u.payment_status)
    .bind(u.payment_method)
    .bind(u.bill_code.mode())
    .bind(u.bill_code.value())
    .bind(u.payment_expires_at.mode())
    .bind(u.payment_expires_at.value())
    .bind(u.extensions_used)
    .bind(u.queue_no.mode())
    .bind(u.queue_no.value())
    .bind(u.queue_code.mode())
    .bind(u.queue_code.value())
    .bind(&u.business_date)
    .bind(u.cash_received.mode())
    .bind(u.cash_received.value())
    .bind(u.change_due.mode())
    .bind(u.change_due.value())
    .bind(u.cancel_reason.mode())
    .bind(u.cancel_reason.value())
    .bind(u.void_reason.mode())
    .bind(u.void_reason.value())
    .bind(u.paid_confirmed_by_staff_id.mode())
    .bind(u.paid_confirmed_by_staff_id.value())
    .bind(u.voided_by_staff_id.mode())
    .bind(u.voided_by_staff_id.value())
    .bind(u.cancelled_by_staff_id.mode())
    .bind(u.cancelled_by_staff_id.value())
    .bind(u.replaced_by_order_id.mode())
    .bind(u.replaced_by_order_id.value())
    .bind(u.paid_at.mode())
    .bind(u.paid_at.value())
    .bind(u.preparing_at.mode())
    .bind(u.preparing_at.value())
    .bind(u.ready_at.mode())
    .bind(u.ready_at.value())
    .bind(u.completed_at.mode())
    .bind(u.completed_at.value())
    .bind(u.cancelled_at.mode())
    .bind(u.cancelled_at.value())
    .bind(u.voided_at.mode())
    .bind(u.voided_at.value())
    .bind(u.last_called_at.mode())
    .bind(u.last_called_at.value())
    .bind(now)
    .execute(conn)
    .await?;
    Ok(res.rows_affected())
}

/// Unpaid orders paid by `method` whose deadline is at or before `deadline_before`, oldest
/// deadline first. The sweeper passes `now` for cash bills (no grace: no gateway, 3.4.4) and
/// `now - 30 s` for QRIS orders (7.5).
pub async fn expired_pending<'e, E: SqliteExecutor<'e>>(
    exec: E,
    method: PaymentMethod,
    deadline_before: i64,
    limit: i64,
) -> sqlx::Result<Vec<OrderRow>> {
    sqlx::query_as(order_select!(
        "WHERE status = 'pending_payment' AND payment_method = ?1
           AND payment_expires_at IS NOT NULL AND payment_expires_at <= ?2
         ORDER BY payment_expires_at LIMIT ?3"
    ))
    .bind(method)
    .bind(deadline_before)
    .bind(limit)
    .fetch_all(exec)
    .await
}

/// Unpaid orders of a customer device (06 SEC-14).
pub async fn count_unpaid_by_device<'e, E: SqliteExecutor<'e>>(
    exec: E,
    device_hash: &str,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE device_hash = ?1 AND status = 'pending_payment'",
    )
    .bind(device_hash)
    .fetch_one(exec)
    .await
}

/// Unpaid orders of a table (06 SEC-14).
pub async fn count_unpaid_by_table<'e, E: SqliteExecutor<'e>>(
    exec: E,
    table: &TableId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM orders WHERE table_id = ?1 AND status = 'pending_payment'",
    )
    .bind(table)
    .fetch_one(exec)
    .await
}

/// Erases nickname, line notes and device hash of at most `limit` orders of `outlet` whose
/// `business_date` is before `business_date_before` (`YYYY-MM-DD`, the outlet's today minus 30
/// days; 3.8, 06 SEC-82); sales totals stay. Returns orders purged.
pub async fn purge_pii(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    business_date_before: &str,
    now: i64,
    limit: i64,
) -> sqlx::Result<u64> {
    sqlx::query(
        "UPDATE order_items SET note = NULL
         WHERE note IS NOT NULL AND order_id IN (
             SELECT id FROM orders
             WHERE outlet_id = ?1 AND pii_purged_at IS NULL AND business_date < ?2
             ORDER BY business_date, created_at LIMIT ?3)",
    )
    .bind(outlet)
    .bind(business_date_before)
    .bind(limit)
    .execute(&mut *conn)
    .await?;
    let res = sqlx::query(
        "UPDATE orders SET nickname = NULL, device_hash = NULL, pii_purged_at = ?4
         WHERE id IN (SELECT id FROM orders
                      WHERE outlet_id = ?1 AND pii_purged_at IS NULL AND business_date < ?2
                      ORDER BY business_date, created_at LIMIT ?3)",
    )
    .bind(outlet)
    .bind(business_date_before)
    .bind(limit)
    .bind(now)
    .execute(&mut *conn)
    .await?;
    Ok(res.rows_affected())
}

/// "Hapus Nama dari Pesanan Ini" (3.8, 06 SEC-85): clears the nickname of one order in any
/// state. Returns rows affected (0 when the nickname was already empty).
pub async fn forget_nickname(
    conn: &mut SqliteConnection,
    id: &OrderId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE orders SET nickname = NULL, updated_at = ?2 WHERE id = ?1 AND nickname IS NOT NULL",
    )
    .bind(id)
    .bind(now)
    .execute(conn)
    .await?;
    Ok(res.rows_affected())
}

/// Links a cancelled order to the order that replaces it ("Buat QRIS Baru", "Buat Ulang
/// Tagihan"), only while no replacement exists (`replaced_by_order_id IS NULL`, A-3): 0 rows
/// means another request replaced it first.
pub async fn set_replaced_by(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    old: &OrderId,
    new: &OrderId,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE orders SET replaced_by_order_id = ?3
         WHERE id = ?1 AND outlet_id = ?2 AND status = 'cancelled'
           AND replaced_by_order_id IS NULL",
    )
    .bind(old)
    .bind(outlet)
    .bind(new)
    .execute(conn)
    .await?;
    Ok(res.rows_affected())
}

/// Unpaid cash bills of an outlet (staff header counter).
pub async fn count_pending_cash<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "SELECT count(*) FROM orders
         WHERE outlet_id = ?1 AND status = 'pending_payment' AND payment_method = 'cash'
           AND bill_code IS NOT NULL",
    )
    .bind(outlet)
    .fetch_one(exec)
    .await
}

/// Orders of an outlet in one status (staff header counter).
pub async fn count_in_status<'e, E: SqliteExecutor<'e>>(
    exec: E,
    outlet: &OutletId,
    status: OrderStatus,
) -> sqlx::Result<i64> {
    sqlx::query_scalar("SELECT count(*) FROM orders WHERE outlet_id = ?1 AND status = ?2")
        .bind(outlet)
        .bind(status)
        .fetch_one(exec)
        .await
}

/// Bumps `version` (through the `orders_bump_version` trigger) and `updated_at` of one order of
/// an outlet (`UPDATE orders SET updated_at = :now WHERE id = :order_id AND outlet_id =
/// :outlet_id`, 3.4.6 rule 3). Used when a held step is announced so clients that cache by
/// version see the change (BUILD_SPEC BS-03, P9).
pub async fn touch(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    id: &OrderId,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query("UPDATE orders SET updated_at = ?3 WHERE id = ?1 AND outlet_id = ?2")
        .bind(id)
        .bind(outlet)
        .bind(now)
        .execute(conn)
        .await?;
    Ok(res.rows_affected())
}
