//! SQL only: no rules, no events, no HTTP (05 3.8). Single-query readers are generic over
//! `E: sqlx::SqliteExecutor<'e>`; multi-statement helpers take `&mut SqliteConnection` (call
//! them with `&mut *tx`). Row structs mirror the DDL of `migrations/0001_init.sql`: one
//! `<Table>Row` per table, columns in DDL order, INTEGER 0/1 as `bool`, nullable columns as
//! `Option`, status columns as the enums of `domain`, ids as the newtypes. Every query string
//! is a literal (static SQL); lists bind one JSON array through `json_each`.

pub mod audit;
pub mod devices;
pub mod idempotency;
pub mod login_guard;
pub mod menu;
pub mod order_events;
pub mod orders;
pub mod outlets;
pub mod payment_events;
pub mod payments;
pub mod queue;
pub mod reports;
pub mod sessions;
pub mod staff;
pub mod tables;

pub use audit::{AuditEntry, AuditLogRow, AuditVerify};
pub use devices::{KnownDeviceRow, NewKnownDevice};
pub use idempotency::IdempotencyRow;
pub use menu::{
    CategoryRow, MenuItemOptionGroupRow, MenuItemRow, MenuRows, NewCategory, NewMenuItem,
    NewOption, NewOptionGroup, OptionGroupRow, OptionRow,
};
pub use order_events::{NewStatusEvent, OrderStatusEventRow};
pub use orders::{
    NewOrder, NewOrderLine, NewOrderLineOption, OrderItemOptionRow, OrderItemRow, OrderLineRows,
    OrderRow, OrderUpdate,
};
pub use outlets::{NewOpeningHours, NewOutlet, OpeningHoursRow, OrganizationRow, OutletRow};
pub use payment_events::{NewPaymentEvent, PaymentEventRow};
pub use payments::{NewPayment, PaymentRow};
pub use queue::QueueCounterRow;
pub use reports::{DailyReportRows, ReportOrderDbRow};
pub use sessions::{NewSession, SessionRow};
pub use staff::{LoginGuardRow, NewStaff, StaffRow};
pub use tables::{DiningTableRow, NewTable, TableTokenHistoryRow};

/// A three-way column update for nullable columns: keep the value, set it, or clear it to NULL.
/// Bound as two parameters (`mode`, `value`): `col = CASE mode WHEN 1 THEN value WHEN 2 THEN
/// NULL ELSE col END`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Patch<T> {
    /// Leave the column unchanged.
    #[default]
    Keep,
    /// Write this value.
    Set(T),
    /// Write NULL.
    Clear,
}

impl<T> Patch<T> {
    /// The bound mode: 0 keep, 1 set, 2 clear.
    pub fn mode(&self) -> i64 {
        match self {
            Self::Keep => 0,
            Self::Set(_) => 1,
            Self::Clear => 2,
        }
    }

    /// The bound value (`None` unless `Set`).
    pub fn value(&self) -> Option<&T> {
        match self {
            Self::Set(v) => Some(v),
            Self::Keep | Self::Clear => None,
        }
    }
}

/// `serde_json::to_string` of a list of ids, for `json_each(?)` binds.
pub fn json_list<T: serde::Serialize>(items: &[T]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".to_owned())
}
