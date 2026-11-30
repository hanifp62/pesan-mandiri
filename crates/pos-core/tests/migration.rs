//! BUILD_SPEC 3.1 migration proofs (0.5 P2 and P9; 12.2 M2): the file is the 3.1 block byte for
//! byte, it applies, every one of the ten P2 negative checks fails on its intended CHECK or
//! trigger, the positive flows pass, a refunded payment is final, and the late settlement of a
//! switched cash bill needs `extensions_used = 0` in the same UPDATE. The repository row
//! structs are read back too, so a column the 3.1 DDL added or removed breaks a test here.
#![cfg(test)]

use pos_core::db::Db;
use pos_core::domain::{
    AttemptStatus, OrderId, OutletId, PaymentId, PaymentMethod, RefundMethod, StaffId,
};
use pos_core::repo;

const ORG: &str = "00000000-0000-4000-8000-000000000001";
const OUTLET: &str = "00000000-0000-4000-8000-000000000002";
const CASHIER: &str = "00000000-0000-4000-8000-000000000003";
const OWNER: &str = "00000000-0000-4000-8000-000000000004";
const DAY: &str = "2026-11-27";
const HASH: &str = "$argon2id$v=19$m=19456,t=2,p=1$c2FsdA$aGFzaA";

async fn setup() -> (Db, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let db = Db::connect(
        &format!("sqlite://{}", dir.path().join("m.db").display()),
        2,
    )
    .await
    .unwrap();
    let mut tx = db.begin_write().await.unwrap();
    sqlx::query(
        "INSERT INTO organizations (id, name, created_at, updated_at) VALUES (?1, 'Organisasi Demo', 0, 0)",
    )
    .bind(ORG)
    .execute(&mut *tx)
    .await
    .unwrap();
    // every outlet setting takes its DDL default
    sqlx::query(
        "INSERT INTO outlets (id, organization_id, slug, name, created_at, updated_at)
         VALUES (?1, ?2, 'demo', 'Kantin Demo', 0, 0)",
    )
    .bind(OUTLET)
    .bind(ORG)
    .execute(&mut *tx)
    .await
    .unwrap();
    for (id, name, code, role) in [
        (CASHIER, "Kasir Demo", "KASIR", "cashier"),
        (OWNER, "Pemilik Demo", "PEMILIK", "owner"),
    ] {
        sqlx::query(
            "INSERT INTO staff (id, organization_id, outlet_id, display_name, staff_code, role, pin_hash,
                                pin_changed_at, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 0, 0, 0)",
        )
        .bind(id)
        .bind(ORG)
        .bind(OUTLET)
        .bind(name)
        .bind(code)
        .bind(role)
        .bind(HASH)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    (db, dir)
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// A pending customer cash bill (`qr_counter`), `extensions` already used.
async fn pending_cash(db: &Db, bill_code: &str, extensions: i64) -> String {
    let id = uuid();
    sqlx::query(
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode,
                             payment_method, subtotal, total, item_count, bill_code, payment_expires_at,
                             extensions_used, business_date, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'qr_counter', 'takeaway', 'cash', 19000, 19000, 1, ?5, 1800000, ?6, ?7, 0, 0)",
    )
    .bind(&id)
    .bind(ORG)
    .bind(OUTLET)
    .bind(pos_core::codes::public_token().unwrap())
    .bind(bill_code)
    .bind(extensions)
    .bind(DAY)
    .execute(db.write())
    .await
    .unwrap();
    id
}

/// Cash confirmation in one transaction (the positive flow of P2): order paid and queued, one
/// `paid` cash payment row. Returns the payment id.
async fn confirm_cash(db: &Db, order: &str) -> String {
    let payment = uuid();
    let mut tx = db.begin_write().await.unwrap();
    let no = repo::queue::next_queue_no(&mut tx, ORG, OUTLET, DAY)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE orders SET status = 'queued', payment_status = 'paid', paid_at = 1, queue_no = ?2,
                queue_code = ?3, cash_received = 20000, change_due = 1000,
                paid_confirmed_by_staff_id = ?4, updated_at = 1
         WHERE id = ?1 AND status = 'pending_payment'",
    )
    .bind(order)
    .bind(no)
    .bind(pos_core::codes::queue_code('Q', no))
    .bind(CASHIER)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, status, amount,
                               paid_at, cash_received, change_due, confirmed_by_staff_id, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'cash', 'cash', 'paid', 19000, 1, 20000, 1000, ?5, 1, 1)",
    )
    .bind(&payment)
    .bind(ORG)
    .bind(OUTLET)
    .bind(order)
    .bind(CASHIER)
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    payment
}

/// A QRIS attempt of `order` in `status` with a valid gateway ref.
async fn qris_attempt(db: &Db, order: &str, status: &str) -> String {
    let id = uuid();
    sqlx::query(
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, provider_ref,
                               status, amount, paid_at, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'qris', 'simulator', ?5, ?6, 19000,
                 CASE WHEN ?6 IN ('paid', 'paid_unapplied', 'refunded') THEN 2 END, 2, 2)",
    )
    .bind(&id)
    .bind(ORG)
    .bind(OUTLET)
    .bind(order)
    .bind(pos_core::codes::gateway_ref().unwrap())
    .bind(status)
    .execute(db.write())
    .await
    .unwrap();
    id
}

/// Asserts that `sql` fails and that the error names `fragment` (the intended CHECK expression
/// or trigger message).
async fn rejects(db: &Db, what: &str, sql: &'static str, binds: &[&str], fragment: &str) {
    let mut q = sqlx::query(sql);
    for b in binds {
        q = q.bind(*b);
    }
    let err = q
        .execute(db.write())
        .await
        .expect_err(&format!("{what}: the database accepted it"));
    let text = err.to_string();
    assert!(
        text.contains(fragment),
        "{what}: failed on another constraint: {text}"
    );
}

async fn version(db: &Db, id: &str) -> i64 {
    sqlx::query_scalar("SELECT version FROM orders WHERE id = ?1")
        .bind(id)
        .fetch_one(db.read())
        .await
        .unwrap()
}

#[tokio::test]
async fn migration_is_the_3_1_block_byte_for_byte_and_creates_every_object() {
    let file = include_str!("../migrations/0001_init.sql");
    if let Ok(spec) = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/BUILD_SPEC.md"
    )) {
        let section = &spec[spec.find("### 3.1 Migration").unwrap()..];
        let start = section.find("```sql\n").unwrap() + "```sql\n".len();
        let end = section[start..].find("\n```\n").unwrap();
        let block = format!("{}\n", &section[start..start + end]);
        assert_eq!(file, block, "0001_init.sql must equal BUILD_SPEC 3.1");
    } else {
        assert!(file.contains("CREATE TABLE"));
    }

    let (db, _dir) = setup().await;
    let counts: Vec<(String, i64)> = sqlx::query_as(
        "SELECT type, count(*) FROM sqlite_master
         WHERE name NOT LIKE 'sqlite_%' AND name NOT LIKE '_sqlx_%' GROUP BY type ORDER BY type",
    )
    .fetch_all(db.read())
    .await
    .unwrap();
    assert_eq!(
        counts,
        vec![
            ("index".to_owned(), 40),
            ("table".to_owned(), 23),
            ("trigger".to_owned(), 17)
        ]
    );
}

#[tokio::test]
async fn the_ten_negative_checks_of_p2_fail_on_their_intended_constraint() {
    let (db, _dir) = setup().await;
    let order = pending_cash(&db, "K7P4Q2", 0).await;

    // 1. bad gateway ref (06 SEC-20)
    rejects(
        &db,
        "bad gateway ref",
        "INSERT INTO payments (id, organization_id, outlet_id, order_id, method, provider, provider_ref,
                               status, amount, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, 'qris', 'simulator', 'not-a-gateway-ref', 'creating', 19000, 1, 1)",
        &[&uuid(), ORG, OUTLET, &order],
        "provider_ref IS NULL OR (length(provider_ref) = 15",
    )
    .await;
    // 2. nickname over 20 chars
    rejects(
        &db,
        "nickname over 20",
        "UPDATE orders SET nickname = 'Nama Panggilan Sangat Panjang' WHERE id = ?1",
        &[&order],
        "length(nickname) BETWEEN 1 AND 20",
    )
    .await;
    // 3. the old `recall` kind (Decision D-21: Panggil Ulang is `announce`)
    rejects(
        &db,
        "recall kind",
        "INSERT INTO order_status_events (organization_id, outlet_id, order_id, from_status, to_status, kind,
                                          at, announce_at)
         VALUES (?1, ?2, ?3, 'ready', 'ready', 'recall', 1, 1)",
        &[ORG, OUTLET, &order],
        "kind IN ('paid', 'forward', 'undo', 'return', 'announce'",
    )
    .await;
    // 4. a refund without its method
    let paid_order = pending_cash(&db, "M2N3P4", 0).await;
    let cash_payment = confirm_cash(&db, &paid_order).await;
    rejects(
        &db,
        "refund without method",
        "UPDATE payments SET status = 'refunded', refunded_at = 5, refunded_by_staff_id = ?2 WHERE id = ?1",
        &[&cash_payment, OWNER],
        "status <> 'refunded' OR (refunded_at IS NOT NULL AND refund_method IS NOT NULL",
    )
    .await;
    // 5. an unpaid order in the kitchen (prepaid invariant)
    rejects(
        &db,
        "unpaid order in kitchen",
        "UPDATE orders SET status = 'queued' WHERE id = ?1",
        &[&order],
        "status = 'pending_payment' AND payment_status IN",
    )
    .await;
    // 6. a money update
    rejects(
        &db,
        "money update",
        "UPDATE orders SET total = 1 WHERE id = ?1",
        &[&order],
        "order amounts and identity are immutable",
    )
    .await;
    // 7. 101 portions (06 SEC-08: at most 100)
    rejects(
        &db,
        "101 portions",
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode, payment_method,
                             subtotal, total, item_count, business_date, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'AAAAAAAAAAAAAAAAAAAAAA', 'qr_counter', 'takeaway', 'cash', 19000, 19000, 101,
                 '2026-11-27', 0, 0)",
        &[&uuid(), ORG, OUTLET],
        "item_count BETWEEN 1 AND 100",
    )
    .await;
    // 8. a cashier order without the staff member who entered it
    rejects(
        &db,
        "cashier order without staff",
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode, payment_method,
                             subtotal, total, item_count, business_date, created_at, updated_at)
         VALUES (?1, ?2, ?3, 'BBBBBBBBBBBBBBBBBBBBBB', 'cashier', 'takeaway', 'cash', 19000, 19000, 1,
                 '2026-11-27', 0, 0)",
        &[&uuid(), ORG, OUTLET],
        "channel <> 'cashier' OR created_by_staff_id IS NOT NULL",
    )
    .await;
    // 9. a paid payment back to pending
    rejects(
        &db,
        "paid back to pending",
        "UPDATE payments SET status = 'pending' WHERE id = ?1",
        &[&cash_payment],
        "a paid payment can only become refunded",
    )
    .await;
    // 10. kitchen_show_nickname = 2
    rejects(
        &db,
        "kitchen_show_nickname = 2",
        "UPDATE outlets SET kitchen_show_nickname = 2 WHERE id = ?1",
        &[OUTLET],
        "kitchen_show_nickname IN (0, 1)",
    )
    .await;
    // and a bill code never belongs to an order the cashier entered
    rejects(
        &db,
        "bill code on a cashier order",
        "INSERT INTO orders (id, organization_id, outlet_id, public_token, channel, service_mode, payment_method,
                             subtotal, total, item_count, bill_code, business_date, created_by_staff_id,
                             created_at, updated_at)
         VALUES (?1, ?2, ?3, 'CCCCCCCCCCCCCCCCCCCCCC', 'cashier', 'takeaway', 'cash', 19000, 19000, 1,
                 'Q2W3E4', '2026-11-27', ?4, 0, 0)",
        &[&uuid(), ORG, OUTLET, CASHIER],
        "bill_code IS NULL OR (payment_method = 'cash' AND channel <> 'cashier')",
    )
    .await;
}

#[tokio::test]
async fn positive_flows_pass_and_rows_read_back_through_the_repositories() {
    let (db, _dir) = setup().await;
    // outlet defaults, read through OutletRow (typed TV columns included)
    let outlet = repo::outlets::get_by_id(db.read(), &OutletId(OUTLET.to_owned()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            outlet.qris_expiry_minutes,
            outlet.cash_bill_expiry_minutes,
            outlet.max_order_total,
            outlet.tv_ready_ttl_minutes,
            outlet.tv_safe_margin_permille,
        ),
        (15, 30, 5_000_000, 15, 0)
    );
    assert_eq!(
        outlet.pickup_instruction,
        "Ambil sendiri di konter saat nomormu dipanggil."
    );
    assert_eq!(outlet.tv_theme, pos_core::domain::TvTheme::Dark);
    assert_eq!(
        outlet.tv_reduce_motion,
        pos_core::domain::ReduceMotion::Auto
    );
    assert!(outlet.tv_new_order_chime && outlet.tv_adaptive_volume && outlet.collect_nickname);
    assert!(!outlet.kitchen_show_nickname && !outlet.is_demo);
    assert_eq!(outlet.privacy_contact, None);

    // a pending cash bill, then the cash confirmation in one transaction
    let order = pending_cash(&db, "H4J5K6", 0).await;
    let payment = confirm_cash(&db, &order).await;
    let row = repo::orders::get_by_id(db.read(), &OrderId(order.clone()))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.queue_code.as_deref(), Some("Q-001"));
    assert_eq!(row.payment_method, PaymentMethod::Cash);

    // an option snapshot keeps its position on the line
    let mut tx = db.begin_write().await.unwrap();
    let item = uuid();
    sqlx::query(
        "INSERT INTO order_items (id, organization_id, outlet_id, order_id, name, unit_price, options_price,
                                  quantity, line_total, sort_order)
         VALUES (?1, ?2, ?3, ?4, 'Es Teh Manis', 5000, 0, 1, 5000, 0)",
    )
    .bind(&item)
    .bind(ORG)
    .bind(OUTLET)
    .bind(&order)
    .execute(&mut *tx)
    .await
    .unwrap();
    for (pos, name) in [(1, "Hangat"), (0, "Dingin")] {
        sqlx::query(
            "INSERT INTO order_item_options (id, organization_id, outlet_id, order_item_id, group_name,
                                             option_name, price_delta, sort_order)
             VALUES (?1, ?2, ?3, ?4, 'Penyajian', ?5, 0, ?6)",
        )
        .bind(uuid())
        .bind(ORG)
        .bind(OUTLET)
        .bind(&item)
        .bind(name)
        .bind(pos)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    let lines = repo::orders::get_lines(&mut tx, &OrderId(order.clone()))
        .await
        .unwrap();
    tx.commit().await.unwrap();
    let names: Vec<&str> = lines[0].1.iter().map(|o| o.option_name.as_str()).collect();
    assert_eq!(names, ["Dingin", "Hangat"], "options read in sort_order");

    // a refund records its method and approver (repo::payments::mark_refunded)
    let refunded = repo::payments::mark_refunded(
        db.write(),
        &PaymentId(payment.clone()),
        AttemptStatus::Paid,
        RefundMethod::CashReturned,
        &StaffId(OWNER.to_owned()),
        9,
    )
    .await
    .unwrap();
    assert_eq!(refunded, 1);
    let p = repo::payments::get(db.read(), &PaymentId(payment))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            p.status,
            p.refund_method,
            p.refunded_by_staff_id,
            p.refunded_at
        ),
        (
            AttemptStatus::Refunded,
            Some(RefundMethod::CashReturned),
            Some(StaffId(OWNER.to_owned())),
            Some(9)
        )
    );
}

#[tokio::test]
async fn a_refunded_payment_is_final_and_an_unapplied_one_only_becomes_refunded() {
    let (db, _dir) = setup().await;
    let order = pending_cash(&db, "R5T6Y7", 0).await;
    let attempt = qris_attempt(&db, &order, "pending").await;
    let late = qris_attempt(&db, &order, "paid_unapplied").await;
    sqlx::query("UPDATE payments SET status = 'paid', paid_at = 3 WHERE id = ?1")
        .bind(&attempt)
        .execute(db.write())
        .await
        .unwrap();
    sqlx::query(
        "UPDATE payments SET status = 'refunded', refunded_at = 4, refund_method = 'gateway_dashboard',
                refunded_by_staff_id = ?2
         WHERE id = ?1",
    )
    .bind(&attempt)
    .bind(OWNER)
    .execute(db.write())
    .await
    .unwrap();
    for to in ["paid", "pending", "paid_unapplied"] {
        let err = sqlx::query("UPDATE payments SET status = ?2 WHERE id = ?1")
            .bind(&attempt)
            .bind(to)
            .execute(db.write())
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("a refunded payment is final"),
            "refunded -> {to}: {err}"
        );
    }
    let err = sqlx::query("UPDATE payments SET status = 'paid' WHERE id = ?1")
        .bind(&late)
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("an unapplied payment can only become refunded"),
        "{err}"
    );
}

#[tokio::test]
async fn p9_late_settlement_of_a_switched_cash_bill_needs_extensions_reset() {
    let (db, _dir) = setup().await;
    let order = pending_cash(&db, "U8J9N2", 1).await;
    assert_eq!(version(&db, &order).await, 1);
    let settle = "UPDATE orders SET status = 'queued', payment_status = 'paid', paid_at = 5, queue_no = 1,
                         queue_code = 'Q-001', payment_method = 'qris', bill_code = NULL, updated_at = 5
                  WHERE id = ?1";
    let err = sqlx::query(settle)
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap_err();
    assert!(
        err.to_string()
            .contains("extensions_used = 0 OR payment_method = 'cash'"),
        "{err}"
    );
    assert_eq!(version(&db, &order).await, 1, "nothing changed");
    sqlx::query(
        "UPDATE orders SET status = 'queued', payment_status = 'paid', paid_at = 5, queue_no = 1,
                queue_code = 'Q-001', payment_method = 'qris', bill_code = NULL, extensions_used = 0,
                updated_at = 5
         WHERE id = ?1",
    )
    .bind(&order)
    .execute(db.write())
    .await
    .unwrap();
    assert_eq!(version(&db, &order).await, 2);
    sqlx::query("UPDATE orders SET updated_at = 6 WHERE id = ?1")
        .bind(&order)
        .execute(db.write())
        .await
        .unwrap();
    assert_eq!(version(&db, &order).await, 3, "a touch bumps the version");

    // a cash to QRIS switch with extensions used fails the same CHECK (A-1)
    let extended = pending_cash(&db, "P2A3S4", 2).await;
    let err = sqlx::query(
        "UPDATE orders SET payment_method = 'qris', bill_code = NULL, updated_at = 7 WHERE id = ?1",
    )
    .bind(&extended)
    .execute(db.write())
    .await
    .unwrap_err();
    assert!(
        err.to_string()
            .contains("extensions_used = 0 OR payment_method = 'cash'"),
        "{err}"
    );
    sqlx::query(
        "UPDATE orders SET payment_method = 'qris', bill_code = NULL, extensions_used = 0, updated_at = 7
         WHERE id = ?1",
    )
    .bind(&extended)
    .execute(db.write())
    .await
    .unwrap();
}
