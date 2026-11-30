//! Cashier alerts (4.2 `alerts.rs`; 06 SEC-23, C-09): late or double QRIS payments of the last
//! 7 days that are not yet refunded.

use sqlx::SqliteConnection;

use crate::api::{AlertKind, StaffAlert, StaffAlerts};
use crate::auth::StaffSession;
use crate::codes::display_bill_code;
use crate::domain::OutletId;
use crate::error::AppError;
use crate::repo::{self, PaymentRow};
use crate::state::AppState;

/// How far back the alerts look.
pub const ALERT_WINDOW_MS: i64 = 7 * 24 * 3_600_000;

async fn open_unapplied(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    now: i64,
) -> Result<Vec<PaymentRow>, AppError> {
    Ok(repo::payments::refunds_needed(&mut *conn, outlet, now - ALERT_WINDOW_MS, now + 1).await?)
}

/// Number of open alerts (`StaffSummary.open_alerts`).
pub(crate) async fn open_alert_count(
    conn: &mut SqliteConnection,
    outlet: &OutletId,
    now: i64,
) -> Result<i64, AppError> {
    let n = open_unapplied(conn, outlet, now).await?.len();
    Ok(i64::try_from(n).unwrap_or(i64::MAX))
}

/// The 5.2 `StaffAlert` of a late or double payment (also the `alert.created` stream data).
pub(crate) fn alert_of(p: &PaymentRow, order: &crate::repo::OrderRow) -> StaffAlert {
    StaffAlert {
        kind: if order.paid_at.is_some() {
            AlertKind::DoublePayment
        } else {
            AlertKind::LatePayment
        },
        payment_id: p.id.clone(),
        order_id: order.id.clone(),
        queue_code: order.queue_code.clone(),
        bill_display_code: order.bill_code.as_deref().map(display_bill_code),
        amount: p.amount,
        at: p.paid_at.unwrap_or(p.updated_at),
        payment_ref: p.provider_ref.clone(),
    }
}

/// `GET /api/staff/alerts` (CashierOps): newest first.
pub async fn staff_alerts(s: &AppState, who: &StaffSession) -> Result<StaffAlerts, AppError> {
    let now = s.now_ms();
    let mut conn = s.db.read().acquire().await?;
    let payments = open_unapplied(&mut conn, &who.outlet_id, now).await?;
    let mut alerts = Vec::with_capacity(payments.len());
    for p in payments.iter().rev() {
        let Some(order) =
            repo::orders::get_in_outlet(&mut *conn, &who.outlet_id, &p.order_id).await?
        else {
            continue;
        };
        alerts.push(alert_of(p, &order));
    }
    Ok(StaffAlerts {
        server_now: now,
        alerts,
    })
}
