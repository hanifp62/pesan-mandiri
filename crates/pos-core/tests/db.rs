//! Concurrency and constraint proofs on a temp SQLite file (writer pool + BEGIN IMMEDIATE).
#![cfg(test)]

use std::collections::BTreeSet;

use pos_core::codes::{public_token, queue_code};
use pos_core::db::Db;
use pos_core::domain::{OrderStatus, OutletId, PaymentStatus};
use pos_core::login_guard::{self, LOCK_MS};
use pos_core::repo::queue::next_queue_no;

/// The row shape of the proven 05 1.2 test (`repo::OrderRow` now mirrors every DDL column).
#[derive(Debug, sqlx::FromRow)]
#[expect(
    dead_code,
    reason = "mirrors the proven 05 1.2 row shape; only some fields are read"
)]
struct OrderRow {
    id: String,
    outlet_id: OutletId,
    status: OrderStatus,
    payment_status: PaymentStatus,
    total: i64,
    bill_code: Option<String>,
    queue_no: Option<i64>,
    queue_code: Option<String>,
}

const ORG: &str = "00000000-0000-4000-8000-000000000001";
const OUTLET: &str = "00000000-0000-4000-8000-000000000002";
const CASHIER: &str = "00000000-0000-4000-8000-000000000003";
const DAY: &str = "2026-11-27";

async fn setup() -> (Db, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(
        &format!("sqlite://{}", dir.path().join("t.db").display()),
        4,
    )
    .await
    .unwrap();
    let mut tx = db.begin_write().await.unwrap();
    sqlx::query("INSERT INTO organizations (id, name, created_at, updated_at) VALUES (?1, 'Organisasi Demo', 0, 0)")
        .bind(ORG)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO outlets (id, organization_id, slug, name, created_at, updated_at)
         VALUES (?1, ?2, 'demo', 'Kantin Demo', 0, 0)",
    )
    .bind(OUTLET)
    .bind(ORG)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO staff (id, organization_id, outlet_id, display_name, staff_code, role, pin_hash, pin_changed_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'Kasir Demo', 'KASIR', 'cashier', '$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA', 0, 0, 0)",
    )
    .bind(CASHIER)
    .bind(ORG)
    .bind(OUTLET)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    (db, dir)
}

async fn insert_pending_cash_order(db: &Db, bill_code: &str) -> Result<String, sqlx::Error> {
    let id = uuid::Uuid::new_v4().to_string();
    let mut tx = db.begin_write().await?;
    sqlx::query(
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode, payment_method,
                             subtotal, total, item_count, bill_code, payment_expires_at, business_date, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'qr_counter', 'takeaway', 'cash', 19000, 19000, 1, ?5, 1800000, ?6, 0, 0)",
    )
    .bind(&id)
    .bind(ORG)
    .bind(OUTLET)
    .bind(public_token().unwrap())
    .bind(bill_code)
    .bind(DAY)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(id)
}

#[derive(Debug, PartialEq)]
enum ConfirmError {
    AlreadyPaid,
    Db(String),
}

/// Same shape as the real `services::payments::confirm_cash`.
async fn confirm_cash(db: &Db, order_id: &str, received: i64) -> Result<String, ConfirmError> {
    let db_err = |e: sqlx::Error| ConfirmError::Db(e.to_string());
    let mut tx = db.begin_write().await.map_err(db_err)?;
    let row: OrderRow = sqlx::query_as(
        "SELECT id, outlet_id, status, payment_status, total, bill_code, queue_no, queue_code FROM orders WHERE id = ?1",
    )
    .bind(order_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(db_err)?;
    if row.status != OrderStatus::PendingPayment || row.payment_status == PaymentStatus::Paid {
        return Err(ConfirmError::AlreadyPaid);
    }
    let no = next_queue_no(&mut tx, ORG, OUTLET, DAY)
        .await
        .map_err(db_err)?;
    let code = queue_code('Q', no);
    let changed = sqlx::query(
        "UPDATE orders SET status = 'queued', payment_status = 'paid', paid_at = 1, queue_no = ?2, queue_code = ?3,
                cash_received = ?4, change_due = ?4 - total, paid_confirmed_by_staff_id = ?5, updated_at = 1
         WHERE id = ?1 AND status = 'pending_payment'",
    )
    .bind(order_id)
    .bind(no)
    .bind(&code)
    .bind(received)
    .bind(CASHIER)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?
    .rows_affected();
    if changed != 1 {
        return Err(ConfirmError::AlreadyPaid);
    }
    sqlx::query(
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, status, amount, paid_at,
                               cash_received, change_due, confirmed_by_staff_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'cash', 'cash', 'paid', ?5, 1, ?6, ?6 - ?5, ?7, 1, 1)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(ORG)
    .bind(OUTLET)
    .bind(order_id)
    .bind(row.total)
    .bind(received)
    .bind(CASHIER)
    .execute(&mut *tx)
    .await
    .map_err(db_err)?;
    tx.commit().await.map_err(db_err)?;
    Ok(code)
}

fn is_unique_violation(e: &sqlx::Error) -> bool {
    matches!(e, sqlx::Error::Database(d) if d.is_unique_violation())
}

#[tokio::test]
async fn double_cash_confirmation_is_applied_once() {
    let (db, _dir) = setup().await;
    let order = insert_pending_cash_order(&db, "ABC234").await.unwrap();
    let (a, b) = tokio::join!(
        tokio::spawn({
            let (db, order) = (db.clone(), order.clone());
            async move { confirm_cash(&db, &order, 20_000).await }
        }),
        tokio::spawn({
            let (db, order) = (db.clone(), order.clone());
            async move { confirm_cash(&db, &order, 50_000).await }
        }),
    );
    let results = [a.unwrap(), b.unwrap()];
    assert_eq!(
        results.iter().filter(|r| r.is_ok()).count(),
        1,
        "{results:?}"
    );
    assert!(results.contains(&Err(ConfirmError::AlreadyPaid)));
    let paid: i64 =
        sqlx::query_scalar("SELECT count(*) FROM payments WHERE order_id = ?1 AND status = 'paid'")
            .bind(&order)
            .fetch_one(db.read())
            .await
            .unwrap();
    assert_eq!(paid, 1);
}

#[tokio::test]
async fn queue_numbers_are_unique_and_gapless_under_concurrency() {
    let (db, _dir) = setup().await;
    let mut orders = Vec::new();
    for _ in 0..40 {
        orders.push(
            insert_pending_cash_order(&db, &pos_core::codes::bill_code().unwrap())
                .await
                .unwrap(),
        );
    }
    let mut set = tokio::task::JoinSet::new();
    for order in orders {
        let db = db.clone();
        set.spawn(async move { confirm_cash(&db, &order, 19_000).await });
    }
    let mut numbers = BTreeSet::new();
    while let Some(res) = set.join_next().await {
        let code = res.unwrap().unwrap();
        let n: i64 = code.trim_start_matches("Q-").parse().unwrap();
        assert!(numbers.insert(n), "duplicate queue number {n}");
    }
    assert_eq!(
        numbers.into_iter().collect::<Vec<_>>(),
        (1..=40).collect::<Vec<i64>>()
    );
}

#[tokio::test]
async fn a_second_paid_payment_for_one_order_is_rejected_by_the_database() {
    let (db, _dir) = setup().await;
    let order = insert_pending_cash_order(&db, "XYZ789").await.unwrap();
    confirm_cash(&db, &order, 19_000).await.unwrap();
    let err = sqlx::query(
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, provider_ref, status, amount, paid_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'qris', 'simulator', ?5, 'paid', 19000, 2, 2, 2)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .bind(ORG)
    .bind(OUTLET)
    .bind(&order)
    .bind(pos_core::codes::gateway_ref().unwrap())
    .execute(db.write())
    .await
    .unwrap_err();
    assert!(is_unique_violation(&err), "{err}");
}

#[tokio::test]
async fn bill_codes_are_unique_only_among_unpaid_orders() {
    let (db, _dir) = setup().await;
    let first = insert_pending_cash_order(&db, "KMN456").await.unwrap();
    let dup = insert_pending_cash_order(&db, "KMN456").await.unwrap_err();
    assert!(is_unique_violation(&dup), "{dup}");
    confirm_cash(&db, &first, 19_000).await.unwrap();
    insert_pending_cash_order(&db, "KMN456").await.unwrap();
}

#[tokio::test]
async fn audit_log_is_append_only() {
    let (db, _dir) = setup().await;
    sqlx::query("INSERT INTO audit_log (organization_id, outlet_id, at_ms, actor_kind, action, target_type, hash) VALUES (?1, ?2, 1, 'system', 'test.insert', 'order', ?3)")
        .bind(ORG)
        .bind(OUTLET)
        .bind(pos_core::auth::token_hash("first audit row"))
        .execute(db.write())
        .await
        .unwrap();
    let upd = sqlx::query("UPDATE audit_log SET action = 'x.y.z'")
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(upd.to_string().contains("append-only"), "{upd}");
    let del = sqlx::query("DELETE FROM audit_log")
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(del.to_string().contains("append-only"), "{del}");
}

#[tokio::test]
async fn money_is_immutable_and_terminal_states_are_final() {
    let (db, _dir) = setup().await;
    let order = insert_pending_cash_order(&db, "PQR234").await.unwrap();
    let err = sqlx::query("UPDATE orders SET total = 1 WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("immutable"), "{err}");
    sqlx::query("UPDATE orders SET status = 'cancelled', cancel_reason = 'customer', cancelled_at = 5 WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap();
    let err = sqlx::query("UPDATE orders SET status = 'pending_payment' WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("terminal"), "{err}");
    let err = sqlx::query("DELETE FROM orders")
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("never deleted"), "{err}");
}

#[tokio::test]
async fn prepaid_invariant_blocks_queueing_an_unpaid_order() {
    let (db, _dir) = setup().await;
    let order = insert_pending_cash_order(&db, "RST567").await.unwrap();
    let err = sqlx::query("UPDATE orders SET status = 'queued' WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(
        err.to_string().to_lowercase().contains("check constraint"),
        "{err}"
    );
}

#[tokio::test]
async fn read_pool_cannot_write_and_migrations_rerun_cleanly() {
    let (db, dir) = setup().await;
    let err = sqlx::query(
        "INSERT INTO organizations (id, name, created_at, updated_at) VALUES (?1, 'x', 0, 0)",
    )
    .bind(uuid::Uuid::new_v4().to_string())
    .execute(db.read())
    .await
    .unwrap_err();
    assert!(err.to_string().to_lowercase().contains("readonly"), "{err}");
    let mode: String = sqlx::query_scalar("PRAGMA journal_mode")
        .fetch_one(db.read())
        .await
        .unwrap();
    assert_eq!(mode, "wal");
    let fk: i64 = sqlx::query_scalar("PRAGMA foreign_keys")
        .fetch_one(db.read())
        .await
        .unwrap();
    assert_eq!(fk, 1);
    db.close().await;
    let again = Db::connect(
        &format!("sqlite://{}", dir.path().join("t.db").display()),
        2,
    )
    .await;
    assert!(again.is_ok());
}

#[tokio::test]
async fn order_version_bumps_and_status_log_is_append_only() {
    let (db, _dir) = setup().await;
    let order = insert_pending_cash_order(&db, "VWX234").await.unwrap();
    let version = |db: Db, id: String| async move {
        sqlx::query_scalar::<_, i64>("SELECT version FROM orders WHERE id = ?1")
            .bind(id)
            .fetch_one(db.read())
            .await
            .unwrap()
    };
    assert_eq!(version(db.clone(), order.clone()).await, 1);
    sqlx::query("UPDATE orders SET updated_at = 7 WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap();
    assert_eq!(version(db.clone(), order.clone()).await, 2);
    sqlx::query("UPDATE orders SET extensions_used = 1, payment_expires_at = 99 WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap();
    assert_eq!(version(db.clone(), order.clone()).await, 3);
    sqlx::query(
        "INSERT INTO order_status_events (organization_id, outlet_id, order_id, from_status, to_status, kind, at, announce_at)
         VALUES (?1, ?2, ?3, 'queued', 'preparing', 'forward', 10, 5010)",
    )
    .bind(ORG)
    .bind(OUTLET)
    .bind(&order)
    .execute(db.write())
    .await
    .unwrap();
    let err = sqlx::query("UPDATE order_status_events SET to_status = 'ready'")
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(err.to_string().contains("append-only"), "{err}");
    sqlx::query("UPDATE order_status_events SET undone_at = 12")
        .execute(db.write())
        .await
        .unwrap();
}

#[tokio::test]
async fn parallel_wrong_pins_reserve_at_most_three_evaluations() {
    let (db, _dir) = setup().await;
    let client = "a".repeat(64);
    let other = "b".repeat(64);
    let t0 = 1_000_000_i64;
    let mut set = tokio::task::JoinSet::new();
    for _ in 0..10 {
        let db = db.clone();
        let client = client.clone();
        set.spawn(async move {
            let mut conn = db.write().acquire().await.unwrap();
            login_guard::reserve(&mut conn, CASHIER, &client, ORG, OUTLET, t0)
                .await
                .unwrap()
        });
    }
    let mut granted = Vec::new();
    while let Some(res) = set.join_next().await {
        if let Some(n) = res.unwrap() {
            granted.push(n);
        }
    }
    granted.sort_unstable();
    assert_eq!(granted, vec![1, 2, 3]);
    let (failures, locked_until): (i64, Option<i64>) =
        sqlx::query_as("SELECT failures, locked_until FROM login_guard WHERE client_key = ?1")
            .bind(&client)
            .fetch_one(db.read())
            .await
            .unwrap();
    assert_eq!((failures, locked_until), (3, Some(t0 + LOCK_MS)));
    let mut conn = db.write().acquire().await.unwrap();
    // another device is not affected by this device's lock
    let reserve = login_guard::reserve(&mut conn, CASHIER, &other, ORG, OUTLET, t0);
    assert_eq!(reserve.await.unwrap(), Some(1));
    // still locked one millisecond before expiry, then the counter starts again
    let reserve = login_guard::reserve(&mut conn, CASHIER, &client, ORG, OUTLET, t0 + LOCK_MS - 1);
    assert_eq!(reserve.await.unwrap(), None);
    let reserve = login_guard::reserve(&mut conn, CASHIER, &client, ORG, OUTLET, t0 + LOCK_MS);
    assert_eq!(reserve.await.unwrap(), Some(1));
    // a correct PIN clears the pair
    login_guard::clear(&mut conn, CASHIER, &client)
        .await
        .unwrap();
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM login_guard WHERE client_key = ?1")
        .bind(&client)
        .fetch_one(&mut *conn)
        .await
        .unwrap();
    assert_eq!(left, 0);
}
