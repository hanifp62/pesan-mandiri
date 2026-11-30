//! Background job bodies (05 10.1). `pos-server` spawns each loop into one `JoinSet` with
//! `tokio::time::interval` (`MissedTickBehavior::Delay`) inside `tokio::select!` on shutdown;
//! a job logs its errors and continues, never panics.
//!
//! | Job | Interval |
//! |---|---|
//! | [`announce_held`] | 1 s |
//! | [`process_payment_events`] | woken by `payment_wakeup`, otherwise every 10 s; once at startup |
//! | [`sweep_expired`] | 15 s |
//! | [`day_rollover`] | 30 s |
//! | [`purge_pii`] | daily at 02:30 outlet time, and once 1 min after start |
//! | [`housekeeping`] | hourly (and `RateLimiter::prune` every 60 s) |
//! | [`maintenance`] | daily at 03:00 outlet time |

use crate::domain::limits::{
    EXPIRY_GRACE_MS, IDEMPOTENCY_TTL_MS, LOGIN_GUARD_RETENTION_MS, PII_RETENTION_DAYS,
    STALE_CREATING_MS, STALE_IDEMPOTENCY_MS,
};
use crate::domain::{
    ActorKind, AttemptStatus, CancelReason, OrderId, OrderStatus, PaymentMethod, PaymentStatus,
    PublicChange,
};
use crate::error::AppError;
use crate::payments::{GatewayError, TxStatus};
use crate::realtime::DomainEvent;
use crate::repo::{self, OrderUpdate};
use crate::services::flow::{
    EXPIRE_PENDING, Effects, TxView, apply_in_own_tx, audit_entry, cancel_order_in_tx, recheck,
};
use crate::state::AppState;

pub use crate::services::payments::process_payment_events;

/// What one sweep did (4.2; logged at info by the job).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// QRIS orders found settled by the deadline re-check (the settlement wins, 06 SEC-22).
    pub qris_settled: usize,
    /// QRIS orders cancelled at their deadline (+30 s grace) with the attempt expired.
    pub qris_expired: usize,
    /// Cash bills cancelled at their deadline.
    pub cash_expired: usize,
    /// `creating` attempts older than 2 min marked failed.
    pub attempts_failed: usize,
    /// `in_progress` idempotency rows older than 2 min deleted.
    pub keys_deleted: usize,
    /// Charges the gateway still reports live (or answered 412): retried next sweep.
    pub expire_retried: usize,
    /// Deadline checks that could not reach the gateway: retried next sweep.
    pub gateway_unreachable: usize,
}

/// Rows handled per sweep step.
const SWEEP_BATCH: i64 = 50;

/// The sweeper of 7.5 (every 15 s, batches of 50):
///
/// - stale work: `creating` attempts older than 2 min become `failed`, `in_progress`
///   idempotency rows older than 2 min are deleted;
/// - cash deadline: unpaid cash orders at `payment_expires_at` (no grace: no gateway, 3.4.4)
///   are cancelled with reason `expired` (staff `cash_bill.closed` `expired`);
/// - QRIS deadline: unpaid QRIS orders 30 s after their deadline get a status check (a
///   settlement wins, 06 SEC-22) and then the gateway `expire`; a confirmed non-paid state
///   cancels the order (`expired`) and audits `payment.expired_at_gateway`; an unreachable
///   gateway is retried next run;
/// - pending expiries: attempts closed with `gateway_status = 'expire_pending'` (7.4 step 4) get
///   their expire call again; a paid answer is applied exactly like a notification (7.3 steps 3
///   and 4), any other answer replaces the marker.
pub async fn sweep_expired(s: &AppState) -> Result<SweepReport, AppError> {
    let mut report = SweepReport::default();
    let now = s.now_ms();
    for p in
        repo::payments::stale_creating(s.db.read(), now - STALE_CREATING_MS, SWEEP_BATCH).await?
    {
        let mut tx = s.db.begin_write().await?;
        let rows = repo::payments::mark_failed(
            &mut *tx,
            &p.id,
            AttemptStatus::Creating,
            "charge_failed:unavailable",
            now,
        )
        .await?;
        if rows == 1
            && let Some(order) = repo::orders::get_by_id(&mut *tx, &p.order_id).await?
            && order.status == OrderStatus::PendingPayment
            && crate::domain::payment_status_transition(order.payment_status, PaymentStatus::Failed)
        {
            let mut u = OrderUpdate::to(OrderStatus::PendingPayment);
            u.payment_status = Some(PaymentStatus::Failed);
            repo::orders::set_status(
                &mut tx,
                &order.outlet_id,
                &order.id,
                OrderStatus::PendingPayment,
                &u,
                now,
            )
            .await?;
        }
        tx.commit().await?;
        if rows == 1 {
            report.attempts_failed += 1;
            s.hub.publish(
                &p.outlet_id,
                now,
                DomainEvent::PaymentChanged {
                    order_id: p.order_id.clone(),
                },
            );
        }
    }
    report.keys_deleted = usize::try_from(
        repo::idempotency::delete_stale_in_progress(s.db.write(), now - STALE_IDEMPOTENCY_MS)
            .await?,
    )
    .unwrap_or(usize::MAX);
    for order in
        repo::orders::expired_pending(s.db.read(), PaymentMethod::Cash, now, SWEEP_BATCH).await?
    {
        if expire_locally(s, &order.id, false).await? {
            report.cash_expired += 1;
        }
    }
    for order in repo::orders::expired_pending(
        s.db.read(),
        PaymentMethod::Qris,
        now - EXPIRY_GRACE_MS,
        SWEEP_BATCH,
    )
    .await?
    {
        sweep_qris_deadline(s, &order.id, &mut report).await?;
    }
    for attempt in repo::payments::expire_pending(s.db.read(), SWEEP_BATCH).await? {
        retry_expire(s, &attempt, &mut report).await?;
    }
    Ok(report)
}

/// The order's state after a gateway step: `Some(true)` paid, `Some(false)` cancelled, `None`
/// still unpaid.
async fn settled_or_cancelled(s: &AppState, order: &OrderId) -> Result<Option<bool>, AppError> {
    Ok(
        match repo::orders::get_by_id(s.db.read(), order)
            .await?
            .map(|o| o.status)
        {
            Some(OrderStatus::PendingPayment) => None,
            Some(OrderStatus::Cancelled) | None => Some(false),
            Some(
                OrderStatus::Queued
                | OrderStatus::Preparing
                | OrderStatus::Ready
                | OrderStatus::Completed
                | OrderStatus::Voided,
            ) => Some(true),
        },
    )
}

/// One QRIS order past its deadline plus grace (7.5 "QRIS deadline").
async fn sweep_qris_deadline(
    s: &AppState,
    order: &OrderId,
    report: &mut SweepReport,
) -> Result<(), AppError> {
    let open = repo::payments::open_for_order(s.db.read(), order).await?;
    let Some((attempt, provider_ref)) = open
        .filter(|p| p.status == AttemptStatus::Pending)
        .and_then(|p| p.provider_ref.clone().map(|r| (p, r)))
    else {
        // no live charge (failed or never created): nothing to ask the gateway
        if expire_locally(s, order, false).await? {
            report.qris_expired += 1;
        }
        return Ok(());
    };
    // 1. status check: a settlement found at the deadline wins (06 SEC-22)
    match s.gateway.status(&provider_ref).await {
        Ok(Some(st)) => {
            apply_in_own_tx(
                s,
                &attempt.id,
                &TxView::from_gateway(&st),
                ActorKind::Gateway,
            )
            .await?;
        }
        Ok(None) => {}
        Err(e) => {
            tracing::warn!(
                event = "deadline_status_check_failed",
                outlet_id = %attempt.outlet_id,
                error = %e,
                "deadline status check failed; retried next sweep"
            );
            report.gateway_unreachable += 1;
            return Ok(());
        }
    }
    match settled_or_cancelled(s, order).await? {
        Some(true) => {
            report.qris_settled += 1;
            return Ok(());
        }
        Some(false) => {
            report.qris_expired += 1;
            return Ok(());
        }
        None => {}
    }
    // 2. expire at the gateway; a confirmed non-paid state cancels the order
    match s.gateway.expire(&provider_ref).await {
        Ok(Some(st)) => {
            apply_in_own_tx(
                s,
                &attempt.id,
                &TxView::from_gateway(&st),
                ActorKind::Gateway,
            )
            .await?;
            match settled_or_cancelled(s, order).await? {
                Some(true) => report.qris_settled += 1,
                Some(false) => report.qris_expired += 1,
                None if st.status == TxStatus::Pending => report.expire_retried += 1,
                None => {
                    if expire_locally(s, order, true).await? {
                        report.qris_expired += 1;
                    }
                }
            }
        }
        // the simulator (and a Midtrans 404) keeps no record: not paid, expired (7.7)
        Ok(None) => {
            if expire_locally(s, order, true).await? {
                report.qris_expired += 1;
            }
        }
        Err(GatewayError::Rejected { status_code, .. }) if status_code == "412" => {
            if let Err(e) = recheck(s, &provider_ref).await {
                tracing::warn!(
                    event = "expire_recheck_failed",
                    outlet_id = %attempt.outlet_id,
                    error = %e,
                    "status re-check after a 412 failed"
                );
            }
            match settled_or_cancelled(s, order).await? {
                Some(true) => report.qris_settled += 1,
                Some(false) => report.qris_expired += 1,
                None => report.expire_retried += 1,
            }
        }
        Err(e) => {
            tracing::warn!(
                event = "gateway_expire_failed",
                outlet_id = %attempt.outlet_id,
                error = %e,
                "gateway expire failed; retried next sweep"
            );
            report.gateway_unreachable += 1;
        }
    }
    Ok(())
}

/// Cancels an unpaid order whose deadline passed (reason `expired`; the open attempt becomes
/// `expired`), in one transaction with `payment.expired_at_gateway` when the gateway confirmed
/// the expiry. Returns `false` when the order was paid, cancelled or extended meanwhile.
async fn expire_locally(s: &AppState, order: &OrderId, at_gateway: bool) -> Result<bool, AppError> {
    let now = s.now_ms();
    let mut effects = Effects::default();
    let mut tx = s.db.begin_write().await?;
    let Some(fresh) = repo::orders::get_by_id(&mut *tx, order).await? else {
        tx.rollback().await?;
        return Ok(false);
    };
    let grace = match fresh.payment_method {
        PaymentMethod::Cash => 0,
        PaymentMethod::Qris => EXPIRY_GRACE_MS,
    };
    let due = fresh.status == OrderStatus::PendingPayment
        && fresh.payment_expires_at.is_some_and(|e| e + grace <= now);
    if !due {
        tx.rollback().await?;
        return Ok(false);
    }
    let attempt = repo::payments::open_for_order(&mut *tx, &fresh.id).await?;
    cancel_order_in_tx(
        &mut tx,
        &fresh,
        now,
        CancelReason::Expired,
        None,
        &mut effects,
    )
    .await?;
    if at_gateway && let Some(p) = attempt {
        let mut e = audit_entry(
            &fresh.organization_id,
            Some(&fresh.outlet_id),
            now,
            (ActorKind::Gateway, None),
            "payment.expired_at_gateway",
            ("payment", Some(p.id.to_string())),
        );
        e.after = Some(serde_json::json!({ "order_id": fresh.id }));
        repo::audit::append(&mut tx, &e).await?;
    }
    tx.commit().await?;
    effects.run(s).await;
    Ok(true)
}

/// 7.5 "Pending expiries": one attempt closed while the gateway was unreachable.
async fn retry_expire(
    s: &AppState,
    attempt: &repo::PaymentRow,
    report: &mut SweepReport,
) -> Result<(), AppError> {
    let Some(provider_ref) = attempt.provider_ref.clone() else {
        return Ok(());
    };
    let answer = match s.gateway.expire(&provider_ref).await {
        Ok(answer) => Ok(answer),
        Err(GatewayError::Rejected { status_code, .. }) if status_code == "412" => {
            s.gateway.status(&provider_ref).await
        }
        Err(e) => Err(e),
    };
    let answer = match answer {
        Ok(a) => a,
        Err(e) => {
            tracing::warn!(
                event = "pending_expiry_unreachable",
                outlet_id = %attempt.outlet_id,
                error = %e,
                "pending expiry still unreachable; retried next sweep"
            );
            report.gateway_unreachable += 1;
            return Ok(());
        }
    };
    report.expire_retried += 1;
    let paid = answer
        .as_ref()
        .is_some_and(|st| TxView::from_gateway(st).is_success());
    if let (true, Some(st)) = (paid, answer.as_ref()) {
        // exactly as a notification: settles an unpaid bill, else paid_unapplied (7.3)
        apply_in_own_tx(
            s,
            &attempt.id,
            &TxView::from_gateway(st),
            ActorKind::Gateway,
        )
        .await?;
    }
    let status = answer
        .as_ref()
        .map_or("expire", |st| st.status.as_str())
        .to_owned();
    let now = s.now_ms();
    let mut tx = s.db.begin_write().await?;
    let rows =
        repo::payments::set_gateway_status(&mut *tx, &attempt.id, EXPIRE_PENDING, &status, now)
            .await?;
    tx.commit().await?;
    if rows == 1 && !paid {
        // the C5 "QRIS sebelumnya sudah dinonaktifkan" line disappears
        s.hub.publish(
            &attempt.outlet_id,
            now,
            DomainEvent::PaymentChanged {
                order_id: attempt.order_id.clone(),
            },
        );
    }
    Ok(())
}

/// What `day_rollover` saw for one outlet on its previous run: the effective states and the
/// stored inputs they derive from (`inputs` changes only when a settings write changed the
/// pause columns, the offset or the opening hours; that write published its own event).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DaySeen {
    business_date: String,
    is_open: bool,
    ordering_paused: bool,
    inputs: String,
}

/// The business-day job of 2.11 (every 30 s): per active outlet, publishes
/// `BusinessDayChanged { business_date }` when the local business date changed since the
/// previous run (TV `tv.reset`, board new-day reminder), and `OutletChanged { keys }` with
/// `is_open` and/or `ordering_paused` when the effective opening state (3.7) or the effective
/// pause (`ordering_paused = 1 AND (ordering_paused_until IS NULL OR ordering_paused_until >
/// now)`) changed without a settings write (an opening-hours boundary passed or a timed pause
/// ended; a settings write publishes its own event). The first run after start only records the
/// values (BS-26). Returns the number of outlets whose business date changed.
pub async fn day_rollover(s: &AppState) -> Result<usize, AppError> {
    let now = s.now_ms();
    let outlets = repo::outlets::list_active(s.db.read()).await?;
    let mut rolled = 0;
    for outlet in &outlets {
        let business_date = crate::time::business_date(now, outlet.utc_offset_minutes)
            .map_err(|e| AppError::internal(format!("business date: {e}")))?;
        let hours = {
            let mut conn = s.db.read().acquire().await?;
            crate::services::views::opening_hours(&mut conn, &outlet.id).await?
        };
        let inputs = format!(
            "{}|{:?}|{}|{}",
            outlet.ordering_paused,
            outlet.ordering_paused_until,
            outlet.utc_offset_minutes,
            hours
                .iter()
                .map(|h| format!("{}-{}-{}", h.weekday, h.open, h.close))
                .collect::<Vec<_>>()
                .join(",")
        );
        let seen = DaySeen {
            business_date,
            is_open: crate::time::is_open(&hours, now, outlet.utc_offset_minutes),
            ordering_paused: crate::services::views::pause_state(outlet, now).0,
            inputs,
        };
        let previous = {
            let mut map = s
                .day_seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            map.insert(outlet.id.clone(), seen.clone())
        };
        let Some(prev) = previous else { continue };
        if prev.business_date != seen.business_date {
            rolled += 1;
            s.hub.publish(
                &outlet.id,
                now,
                DomainEvent::BusinessDayChanged {
                    business_date: seen.business_date.clone(),
                },
            );
        }
        let settings_written = prev.inputs != seen.inputs;
        let mut keys = Vec::new();
        if prev.is_open != seen.is_open && !settings_written {
            keys.push("is_open");
        }
        if prev.ordering_paused != seen.ordering_paused && !settings_written {
            keys.push("ordering_paused");
        }
        if !keys.is_empty() {
            s.hub
                .publish(&outlet.id, now, DomainEvent::OutletChanged { keys });
        }
    }
    Ok(rolled)
}

/// Publishes public events whose 5 s hold ended and that were not undone (3.4.6 rule 3, 05 5.6
/// step 3): up to 100 due events per run, in id order, each in its own write transaction
/// (`announce_one`); restart-safe because the queue is the table. Returns events announced: an
/// event undone between the read and its transaction, a step that a later event of the same
/// order superseded (BUILD_SPEC 20 OA-08 (a)), and a step that waits for a later step still
/// inside its own hold (OA-10 (a)) are not counted and never published.
pub async fn announce_held(s: &AppState) -> Result<usize, AppError> {
    let due = repo::order_events::held_due(s.db.read(), s.now_ms(), 100).await?;
    let mut announced = 0;
    for ev in &due {
        if announce_one(s, ev).await? {
            announced += 1;
        }
    }
    Ok(announced)
}

/// One held event (3.4.6 rule 3) in its own write transaction: `now` is read inside it, the
/// event is marked announced only while it is neither announced nor undone (the single writer
/// makes this exclusive with `kitchen::undo_transition`, which refuses an announced step), the
/// order's `version` is bumped so a phone that fetched its snapshot during the hold refetches
/// (BS-03, P9), and only an event this call marked is published after commit. `false` when an
/// undo (or another run) got there first.
///
/// BUILD_SPEC 20 OA-08 (a), refined by OA-10 (a): the later events that count are the ones an
/// undo did not cancel ([`repo::order_events::effective_after`]); an undone step and the undo
/// event that undid it never supersede this step.
/// - Every such later event is a forward step still inside its own hold: this step waits,
///   unmarked (`false`). When that later step is announced, its transaction marks this step
///   handled ([`repo::order_events::mark_earlier_superseded`]), so it publishes nothing; when
///   that later step is undone, a later run finds no such event and publishes this step.
/// - No such later event and the order's status still equals the step's `to`: the step is
///   published to every audience (TV and order streams), exactly once.
/// - Otherwise (a "Kembalikan" return, a void, an announced later step, or a status that moved
///   away) the step is marked handled ([`repo::order_events::mark_superseded`], so it never
///   counts as told, 3.4.6 rule 4) and nothing is published, so no audience hears a call or a
///   removal that the public projection, the TV snapshot and the customer's order view no
///   longer show. The superseding transaction never touches the held step. `false`.
pub(crate) async fn announce_one(
    s: &AppState,
    ev: &repo::OrderStatusEventRow,
) -> Result<bool, AppError> {
    let mut tx = s.db.begin_write().await?;
    let now = s.now_ms();
    let later = repo::order_events::effective_after(&mut *tx, &ev.order_id, ev.id).await?;
    if !later.is_empty() && later.iter().all(|e| e.latest_step().is_held()) {
        // a later forward step of the order is still held: wait, unmarked (OA-10 (a))
        tx.rollback().await?;
        return Ok(false);
    }
    let order = repo::orders::get_in_outlet(&mut *tx, &ev.outlet_id, &ev.order_id).await?;
    let still_current =
        later.is_empty() && order.as_ref().is_some_and(|o| o.status == ev.to_status);
    if !still_current {
        // superseded: handled, never published (the public projection already follows the
        // later event, so nothing public changes and the version stays)
        repo::order_events::mark_superseded(&mut *tx, ev.id, now).await?;
        tx.commit().await?;
        return Ok(false);
    }
    if repo::order_events::mark_announced(&mut *tx, ev.id, now).await? != 1 {
        tx.rollback().await?;
        return Ok(false);
    }
    // the earlier steps that waited for this one are handled and never published (OA-10 (a))
    repo::order_events::mark_earlier_superseded(&mut *tx, &ev.order_id, ev.id, now).await?;
    repo::orders::touch(&mut tx, &ev.outlet_id, &ev.order_id, now).await?;
    tx.commit().await?;
    if let Some(change) = PublicChange::of_step(ev.kind, ev.to_status) {
        s.hub.publish(
            &ev.outlet_id,
            now,
            DomainEvent::PublicOrderChanged {
                order_id: ev.order_id.clone(),
                change,
            },
        );
    }
    Ok(true)
}

/// Erases nickname, line notes and device hash of every order whose `business_date` is more
/// than 30 days before its outlet's local today, in batches of 500, deletes idempotency and
/// login-guard rows older than 24 h, then `wal_checkpoint(TRUNCATE)` so `secure_delete`
/// overwrites the old bytes (3.8, 06 SEC-82). Returns orders purged.
pub async fn purge_pii(s: &AppState) -> Result<u64, AppError> {
    let now = s.now_ms();
    let outlets = repo::outlets::list_all(s.db.read()).await?;
    let mut purged = 0_u64;
    for outlet in &outlets {
        let cutoff = crate::time::business_date_days_before(
            now,
            outlet.utc_offset_minutes,
            PII_RETENTION_DAYS,
        )
        .map_err(|e| AppError::internal(format!("purge cut-off: {e}")))?;
        loop {
            let mut tx = s.db.begin_write().await?;
            let n = repo::orders::purge_pii(&mut tx, &outlet.id, &cutoff, now, 500).await?;
            tx.commit().await?;
            purged += n;
            if n < 500 {
                break;
            }
        }
    }
    let mut tx = s.db.begin_write().await?;
    repo::idempotency::purge_expired(&mut *tx, now).await?;
    crate::login_guard::delete_stale(&mut tx, now - LOGIN_GUARD_RETENTION_MS).await?;
    tx.commit().await?;
    s.db.checkpoint().await?;
    if purged > 0 {
        tracing::info!(event = "pii_purged", purged, "pii purge done");
    }
    Ok(purged)
}

/// Deletes expired idempotency rows, login-guard rows older than 24 h, and sessions and known
/// devices expired or revoked more than 24 h ago; prunes the rate limiter.
pub async fn housekeeping(s: &AppState) -> Result<(), AppError> {
    let now = s.now_ms();
    let day_ago = now - IDEMPOTENCY_TTL_MS;
    let mut tx = s.db.begin_write().await?;
    repo::idempotency::purge_expired(&mut *tx, now).await?;
    crate::login_guard::delete_stale(&mut tx, now - LOGIN_GUARD_RETENTION_MS).await?;
    repo::sessions::delete_expired(&mut *tx, day_ago).await?;
    repo::devices::delete_expired(&mut *tx, day_ago).await?;
    tx.commit().await?;
    s.limiter.prune(now);
    Ok(())
}

/// Backups kept by [`maintenance`].
pub const BACKUPS_KEPT: usize = 7;

/// `PRAGMA optimize`; with `POS_BACKUP_DIR`, `VACUUM INTO '{dir}/pos-YYYYMMDD.db'` keeping the
/// newest 7 copies (2.11). Backups hold PIN hashes and recent nicknames, so the directory is
/// 0700 and every copy 0600 (06 SEC-74): the copy is written under a temporary name inside the
/// directory, restricted, then renamed (SQLite refuses to `VACUUM INTO` an existing file).
pub async fn maintenance(s: &AppState) -> Result<(), AppError> {
    s.db.optimize().await?;
    let Some(dir) = s.config.backup_dir.clone() else {
        return Ok(());
    };
    let offset = repo::outlets::list_active(s.db.read())
        .await?
        .first()
        .map_or(420, |o| o.utc_offset_minutes);
    let date = crate::time::business_date(s.now_ms(), offset)
        .map_err(|e| AppError::Internal(e.to_string()))?
        .replace('-', "");
    let io = |e: std::io::Error| AppError::Internal(format!("backup: {e}"));
    private_dir(&dir).map_err(io)?;
    let path = dir.join(format!("pos-{date}.db"));
    if !tokio::fs::try_exists(&path).await.map_err(io)? {
        let partial = dir.join(format!(".pos-{date}.db.partial"));
        if tokio::fs::try_exists(&partial).await.map_err(io)? {
            tokio::fs::remove_file(&partial).await.map_err(io)?;
        }
        let target = partial
            .to_str()
            .ok_or_else(|| AppError::Internal("backup path is not UTF-8".into()))?
            .to_owned();
        s.db.vacuum_into(&target).await?;
        private_file(&partial).map_err(io)?;
        tokio::fs::rename(&partial, &path).await.map_err(io)?;
    }
    let mut backups = Vec::new();
    let mut entries = tokio::fs::read_dir(&dir).await.map_err(io)?;
    while let Some(entry) = entries.next_entry().await.map_err(io)? {
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_backup = name.len() == "pos-YYYYMMDD.db".len()
            && name.starts_with("pos-")
            && name.ends_with(".db")
            && name[4..12].bytes().all(|b| b.is_ascii_digit());
        if is_backup {
            backups.push(name);
        }
    }
    backups.sort_unstable_by(|a, b| b.cmp(a));
    for old in backups.iter().skip(BACKUPS_KEPT) {
        if let Err(e) = tokio::fs::remove_file(dir.join(old)).await {
            tracing::warn!(event = "backup_prune_failed", error = %e, "old backup not removed");
        }
    }
    Ok(())
}

/// Creates `dir` (and parents) with mode 0700 and tightens an existing one to 0700.
fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(dir)
    }
}

/// Mode 0600 on a file this process wrote.
fn private_file(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
