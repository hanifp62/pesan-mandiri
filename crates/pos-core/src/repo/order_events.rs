//! `order_status_events`: one row per status change (append-only; only announcement and undo
//! bookkeeping may change). The row id is the `transition_id` staff clients use for undo.

use sqlx::{SqliteConnection, SqliteExecutor};

use crate::domain::{
    LatestStep, OrderId, OrderStatus, OrganizationId, OutletId, StaffId, TransitionKind,
};

/// `order_status_events` row.
#[derive(Debug, Clone, PartialEq, Eq, sqlx::FromRow)]
pub struct OrderStatusEventRow {
    /// Transition id.
    pub id: i64,
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Order.
    pub order_id: OrderId,
    /// Before.
    pub from_status: OrderStatus,
    /// After.
    pub to_status: OrderStatus,
    /// Kind.
    pub kind: TransitionKind,
    /// Actor.
    pub staff_id: Option<StaffId>,
    /// When it happened.
    pub at: i64,
    /// When public audiences may be told (`at + 5000` for forward steps).
    pub announce_at: i64,
    /// When public audiences were told; NULL while held. A held step that a later event
    /// superseded before its announcement is handled with `announced_at = at`, below its
    /// `announce_at`, so it never counts as told ([`mark_superseded`] and
    /// [`mark_earlier_superseded`]; 3.4.6 rule 3 as ruled by BUILD_SPEC 20 OA-08 (a) and OA-10
    /// (a)).
    pub announced_at: Option<i64>,
    /// When it was undone.
    pub undone_at: Option<i64>,
    /// The undo event.
    pub undone_by_event_id: Option<i64>,
}

impl OrderStatusEventRow {
    /// The fields the public-status rule needs.
    pub fn latest_step(&self) -> LatestStep {
        LatestStep {
            kind: self.kind,
            from: self.from_status,
            to: self.to_status,
            announce_at: self.announce_at,
            announced: self.announced_at.is_some(),
            undone: self.undone_at.is_some(),
        }
    }
}

/// Values for a new event.
#[derive(Debug, Clone)]
pub struct NewStatusEvent {
    /// Tenant.
    pub organization_id: OrganizationId,
    /// Outlet.
    pub outlet_id: OutletId,
    /// Order.
    pub order_id: OrderId,
    /// Before.
    pub from_status: OrderStatus,
    /// After.
    pub to_status: OrderStatus,
    /// Kind.
    pub kind: TransitionKind,
    /// Actor.
    pub staff_id: Option<StaffId>,
    /// When.
    pub at: i64,
    /// Public announcement due.
    pub announce_at: i64,
    /// Already announced (`Some(at)` for immediate kinds, `None` while held).
    pub announced_at: Option<i64>,
}

macro_rules! event_select {
    ($tail:literal) => {
        concat!(
            "SELECT id, organization_id, outlet_id, order_id, from_status, to_status, kind, staff_id, at,
                    announce_at, announced_at, undone_at, undone_by_event_id
             FROM order_status_events ",
            $tail
        )
    };
}

/// Inserts an event and returns its id.
pub async fn insert(conn: &mut SqliteConnection, e: &NewStatusEvent) -> sqlx::Result<i64> {
    sqlx::query_scalar(
        "INSERT INTO order_status_events (organization_id, outlet_id, order_id, from_status, to_status,
                                          kind, staff_id, at, announce_at, announced_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) RETURNING id",
    )
    .bind(&e.organization_id)
    .bind(&e.outlet_id)
    .bind(&e.order_id)
    .bind(e.from_status)
    .bind(e.to_status)
    .bind(e.kind)
    .bind(&e.staff_id)
    .bind(e.at)
    .bind(e.announce_at)
    .bind(e.announced_at)
    .fetch_one(conn)
    .await
}

/// Event by id.
pub async fn get<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: i64,
) -> sqlx::Result<Option<OrderStatusEventRow>> {
    sqlx::query_as(event_select!("WHERE id = ?1"))
        .bind(id)
        .fetch_optional(exec)
        .await
}

/// The latest event of an order, whatever its kind (an undo event included): the step staff
/// views name as the last transition, and the step an undo must name.
pub async fn latest_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 ORDER BY id DESC LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// The latest event of an order that an undo did not cancel: neither an undo event nor an
/// undone step. BUILD_SPEC 20 OA-10 (a): an undone step, and the undo event that undid it, do
/// not supersede an earlier step, so this is the step a recall waits for (`kitchen::announce`).
/// The public projection reads [`held_run_for_order`] instead, which also sees earlier held
/// steps below a held latest step. Without any undo it is [`latest_for_order`].
pub async fn latest_effective_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 AND kind <> 'undo' AND undone_at IS NULL ORDER BY id DESC LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// The held run of an order, newest first: its held forward steps (neither announced nor
/// undone) after the latest event that an undo did not cancel and that is not such a step.
/// Undo events and undone steps are skipped (BUILD_SPEC 20 OA-10 (a)), and a step a later
/// event superseded is never held (its `announced_at` is set, [`mark_superseded`]). Empty when
/// nothing is held. The public projection reads it (`domain::public_projection`, 3.4.6 rule 4
/// over a run of held steps; RT-01): after "Tandai Siap" then "Tandai Diambil" inside their
/// holds it holds both steps, so public views show the `from` of "Tandai Siap".
pub async fn held_run_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Vec<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 AND kind = 'forward' AND announced_at IS NULL AND undone_at IS NULL
           AND id > COALESCE((SELECT max(id) FROM order_status_events
                              WHERE order_id = ?1 AND kind <> 'undo' AND undone_at IS NULL
                                AND (kind <> 'forward' OR announced_at IS NOT NULL)), 0)
         ORDER BY id DESC"
    ))
    .bind(order)
    .fetch_all(exec)
    .await
}

/// The events of an order after the event `after_id` that an undo did not cancel (neither an
/// undo event nor an undone step), oldest first: the events that can supersede the held step
/// `after_id` (BUILD_SPEC 20 OA-10 (a), read by `jobs::announce_held`).
pub async fn effective_after<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
    after_id: i64,
) -> sqlx::Result<Vec<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 AND id > ?2 AND kind <> 'undo' AND undone_at IS NULL ORDER BY id"
    ))
    .bind(order)
    .bind(after_id)
    .fetch_all(exec)
    .await
}

/// Held events whose hold has ended and that were not undone (05 5.6 step 3).
pub async fn held_due<'e, E: SqliteExecutor<'e>>(
    exec: E,
    now: i64,
    limit: i64,
) -> sqlx::Result<Vec<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE announced_at IS NULL AND undone_at IS NULL AND announce_at <= ?1
         ORDER BY id LIMIT ?2"
    ))
    .bind(now)
    .bind(limit)
    .fetch_all(exec)
    .await
}

/// Marks one held event as announced (3.4.6 rule 3), only while it is still held: neither
/// announced nor undone, and due (`announce_at <= now`). Returns rows affected; 0 means an
/// undo or another run got there first and nothing may be published.
pub async fn mark_announced<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE order_status_events SET announced_at = ?2
         WHERE id = ?1 AND announced_at IS NULL AND undone_at IS NULL AND announce_at <= ?2",
    )
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Marks one held event as handled without telling anyone (3.4.6 rule 3 as ruled by BUILD_SPEC
/// 20 OA-08 (a) and OA-10 (a): a later event of the same order that an undo did not cancel
/// superseded it before its announcement), under the same guard as [`mark_announced`]. `announced_at` becomes the step's own `at`, which is below
/// its `announce_at` (`at + 5000`), while a published step always has `announced_at >=
/// announce_at`; so the step leaves the held queue and [`latest_announced_for_order`] never
/// takes it for a call. Returns rows affected; 0 means an undo or another run got there first.
pub async fn mark_superseded<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE order_status_events SET announced_at = at
         WHERE id = ?1 AND announced_at IS NULL AND undone_at IS NULL AND announce_at <= ?2
           AND announce_at > at",
    )
    .bind(id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Marks every held step of an order before the event `before_id` as handled without telling
/// anyone, under the guard of [`mark_superseded`]: the earlier steps that waited, unmarked,
/// while the later step `before_id` was still held, now that `jobs::announce_held` announces
/// that step (BUILD_SPEC 20 OA-10 (a)); it runs in the announcing transaction. Returns rows
/// affected.
pub async fn mark_earlier_superseded<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
    before_id: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE order_status_events SET announced_at = at
         WHERE order_id = ?1 AND id < ?2 AND announced_at IS NULL AND undone_at IS NULL
           AND announce_at <= ?3 AND announce_at > at",
    )
    .bind(order)
    .bind(before_id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// Marks a step as undone by `undo_event_id`, only while it was never announced (3.4.6 rule
/// 5); 0 rows means it was already undone or already announced.
pub async fn mark_undone<'e, E: SqliteExecutor<'e>>(
    exec: E,
    id: i64,
    undo_event_id: i64,
    now: i64,
) -> sqlx::Result<u64> {
    let res = sqlx::query(
        "UPDATE order_status_events SET undone_at = ?3, undone_by_event_id = ?2
         WHERE id = ?1 AND undone_at IS NULL AND announced_at IS NULL",
    )
    .bind(id)
    .bind(undo_event_id)
    .bind(now)
    .execute(exec)
    .await?;
    Ok(res.rows_affected())
}

/// The latest event of an order that public audiences were told about (not undone, not an
/// undo, not a step superseded before its announcement, see [`mark_superseded`]): the TV and
/// phone stream describe this step (05 5.6, 3.4.6 rule 4).
pub async fn latest_announced_for_order<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
) -> sqlx::Result<Option<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 AND announced_at IS NOT NULL AND undone_at IS NULL AND kind <> 'undo'
           AND announced_at >= announce_at
         ORDER BY id DESC LIMIT 1"
    ))
    .bind(order)
    .fetch_optional(exec)
    .await
}

/// The latest step of an order that moved it into `status` and was not undone (the step a
/// "Kembalikan" reverts, 05 5.1).
pub async fn latest_into_status<'e, E: SqliteExecutor<'e>>(
    exec: E,
    order: &OrderId,
    status: OrderStatus,
) -> sqlx::Result<Option<OrderStatusEventRow>> {
    sqlx::query_as(event_select!(
        "WHERE order_id = ?1 AND to_status = ?2 AND undone_at IS NULL AND kind <> 'undo'
         ORDER BY id DESC LIMIT 1"
    ))
    .bind(order)
    .bind(status)
    .fetch_optional(exec)
    .await
}
