//! Domain vocabulary: id newtypes, status enums stored as TEXT, the state machines and the public
//! changes of BUILD_SPEC 3.3 and 3.4, and the timers and bounds every service shares.
//!
//! Matches on these enums are exhaustive: a `_ =>` arm on a business enum fails review, so a
//! new status forces every match to be revisited.

macro_rules! id_type {
    ($($(#[$meta:meta])* $name:ident),* $(,)?) => {$(
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord,
                 serde::Serialize, serde::Deserialize, sqlx::Type)]
        #[sqlx(transparent)]
        #[serde(transparent)]
        pub struct $name(pub String);

        impl $name {
            /// New lowercase hyphenated uuid v4. (Named `generate`, not `new`, to avoid
            /// clippy's `new_without_default`.)
            pub fn generate() -> Self {
                Self(uuid::Uuid::new_v4().to_string())
            }

            /// The id as text.
            pub fn as_str(&self) -> &str {
                &self.0
            }

            /// Accepts only a canonical lowercase hyphenated UUID (path parameters: anything
            /// else is a 404, 05 7.1).
            pub fn parse(raw: &str) -> Option<Self> {
                let parsed = uuid::Uuid::try_parse(raw).ok()?;
                let canonical = parsed.hyphenated().to_string();
                (canonical == raw).then(|| Self(canonical))
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl From<String> for $name {
            fn from(value: String) -> Self {
                Self(value)
            }
        }
    )*};
}

id_type!(
    /// `organizations.id`.
    OrganizationId,
    /// `outlets.id`.
    OutletId,
    /// `dining_tables.id`.
    TableId,
    /// `categories.id`.
    CategoryId,
    /// `menu_items.id`.
    MenuItemId,
    /// `option_groups.id`.
    OptionGroupId,
    /// `options.id`.
    OptionId,
    /// `staff.id`.
    StaffId,
    /// `orders.id` (internal; never the only key in a public URL).
    OrderId,
    /// `order_items.id`.
    OrderItemId,
    /// `payments.id` (one per payment attempt).
    PaymentId,
    /// Known-device identifier (reserved; `known_devices` is keyed by token hash).
    DeviceId,
);

macro_rules! text_enum {
    ($(#[$meta:meta])* $name:ident { $($(#[$vmeta:meta])* $variant:ident = $text:literal),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord,
                 serde::Serialize, serde::Deserialize, sqlx::Type)]
        #[sqlx(rename_all = "snake_case")]
        #[serde(rename_all = "snake_case")]
        pub enum $name {
            $($(#[$vmeta])* $variant),*
        }

        impl $name {
            /// Every variant, in declaration order.
            pub const ALL: &'static [Self] = &[$(Self::$variant),*];

            /// The TEXT value stored in SQLite and sent in JSON.
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $text),*
                }
            }

            /// Inverse of [`Self::as_str`].
            pub fn parse(raw: &str) -> Option<Self> {
                match raw {
                    $($text => Some(Self::$variant),)*
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.as_str())
            }
        }
    };
}

text_enum!(
    /// `orders.status` (05 5.1).
    OrderStatus {
        /// Created, waiting for QRIS settlement or cash confirmation.
        PendingPayment = "pending_payment",
        /// Paid, waiting for the kitchen.
        Queued = "queued",
        /// Kitchen started ("Mulai Masak").
        Preparing = "preparing",
        /// Ready for pickup; called on the TV.
        Ready = "ready",
        /// Picked up.
        Completed = "completed",
        /// Unpaid and cancelled (customer, cashier or expiry). Terminal.
        Cancelled = "cancelled",
        /// Paid and voided by an owner with a reason. Terminal.
        Voided = "voided",
    }
);

text_enum!(
    /// `orders.payment_status` (05 5.2).
    PaymentStatus {
        /// No live charge (cash bills, or before the first QRIS charge).
        Unpaid = "unpaid",
        /// A QRIS charge is live at the gateway.
        Pending = "pending",
        /// Settled or cash confirmed.
        Paid = "paid",
        /// The QRIS deadline passed without settlement.
        Expired = "expired",
        /// The charge could not be created or was denied.
        Failed = "failed",
        /// Voided after payment.
        Refunded = "refunded",
    }
);

text_enum!(
    /// `payments.status`: one payment attempt (05 5.3).
    AttemptStatus {
        /// Transaction 1 committed; the gateway call is in flight.
        Creating = "creating",
        /// The gateway accepted the charge.
        Pending = "pending",
        /// Applied to the order.
        Paid = "paid",
        /// Expired at the gateway or by our sweeper.
        Expired = "expired",
        /// Gateway error, denial or crash between the two transactions.
        Failed = "failed",
        /// Cancelled (switch to cash, customer or cashier cancel).
        Cancelled = "cancelled",
        /// Voided after payment.
        Refunded = "refunded",
        /// Money arrived but the order was already paid or cancelled; needs a refund.
        PaidUnapplied = "paid_unapplied",
    }
);

text_enum!(
    /// How the customer pays.
    PaymentMethod {
        /// QRIS through the configured gateway.
        Qris = "qris",
        /// Cash at the cashier with a bill code.
        Cash = "cash",
    }
);

text_enum!(
    /// `payments.provider` and `payment_events.provider`.
    Provider {
        /// Stateless demo gateway.
        Simulator = "simulator",
        /// Midtrans Core API.
        Midtrans = "midtrans",
        /// Cash confirmed by staff.
        Cash = "cash",
    }
);

text_enum!(
    /// `orders.channel`: where the order was placed.
    Channel {
        /// Table QR (`/q/{token}`).
        QrTable = "qr_table",
        /// Counter QR or menu (`/o/{slug}`).
        QrCounter = "qr_counter",
        /// Entered by a cashier (takeaway counter).
        Cashier = "cashier",
    }
);

text_enum!(
    /// `orders.service_mode`.
    ServiceMode {
        /// Makan di tempat (queue prefix `A` by default).
        DineIn = "dine_in",
        /// Bungkus (queue prefix `Q` by default).
        Takeaway = "takeaway",
    }
);

text_enum!(
    /// `orders.table_source`: how the table was known.
    TableSource {
        /// From the table QR token.
        Qr = "qr",
        /// Chosen by the buyer; never written in P0 (Decision D-66: the manual table pick is P1).
        Manual = "manual",
    }
);

text_enum!(
    /// `staff.role` (05 8.2).
    Role {
        /// Everything, approves voids and privilege changes.
        Owner = "owner",
        /// Menu, tables, reports and settings.
        Manager = "manager",
        /// Cash bills, takeaway, kitchen board.
        Cashier = "cashier",
        /// Kitchen board and availability only.
        Kitchen = "kitchen",
    }
);

text_enum!(
    /// `orders.cancel_reason` (stored); shown to clients as [`CancelledBy`].
    CancelReason {
        /// Cancelled by the token holder.
        Customer = "customer",
        /// Cancelled by a cashier.
        Cashier = "cashier",
        /// Cancelled by the sweeper at the deadline.
        Expired = "expired",
    }
);

text_enum!(
    /// Who cancelled, as the API reports it (`expired` becomes `system`).
    CancelledBy {
        /// The customer.
        Customer = "customer",
        /// A cashier.
        Cashier = "cashier",
        /// The server (deadline passed).
        System = "system",
    }
);

text_enum!(
    /// `order_status_events.kind`.
    TransitionKind {
        /// `pending_payment` to `queued`.
        Paid = "paid",
        /// A kitchen step forward (held for 5 s before public announcement).
        Forward = "forward",
        /// Undo of the latest forward step within 5 s.
        Undo = "undo",
        /// "Kembalikan": a step back within 30 minutes.
        Return = "return",
        /// "Panggil Ulang" of a ready order (Decision D-21: "recall" means "Kembalikan" in
        /// DESIGN 7.5, so the call is `announce`).
        Announce = "announce",
        /// Unpaid order cancelled.
        Cancelled = "cancelled",
        /// Paid order voided.
        Voided = "voided",
    }
);

text_enum!(
    /// Configured gateway (JSON only).
    GatewayMode {
        /// Simulator.
        Simulator = "simulator",
        /// Midtrans.
        Midtrans = "midtrans",
    }
);

text_enum!(
    /// How a voided payment is returned (05 Q2).
    RefundMethod {
        /// Cash handed back at the counter.
        CashReturned = "cash_returned",
        /// Refund through the Midtrans dashboard or support.
        GatewayDashboard = "gateway_dashboard",
    }
);

text_enum!(
    /// Menu context of a customer page.
    ContextKind {
        /// Ordered from a table.
        Table = "table",
        /// Ordered at the counter.
        Counter = "counter",
    }
);

text_enum!(
    /// What changed in the menu (`DomainEvent::MenuChanged`).
    MenuChangeKind {
        /// A menu item.
        Item = "item",
        /// A category.
        Category = "category",
        /// An option group.
        OptionGroup = "option_group",
    }
);

text_enum!(
    /// `audit_log.actor_kind`.
    ActorKind {
        /// A staff session.
        Staff = "staff",
        /// A token holder.
        Customer = "customer",
        /// A job or the server itself.
        System = "system",
        /// A verified gateway notification.
        Gateway = "gateway",
    }
);

text_enum!(
    /// `idempotency_keys.state`.
    IdempotencyState {
        /// The first request is still running (gateway calls, 05 5.3).
        InProgress = "in_progress",
        /// The response is stored; replays return it.
        Completed = "completed",
    }
);

text_enum!(
    /// `payment_events.outcome`.
    EventOutcome {
        /// The fetched status changed the payment.
        Applied = "applied",
        /// Nothing to change.
        NoChange = "no_change",
        /// Older than the current state.
        Stale = "stale",
        /// `gross_amount` differs from the payment amount; not applied.
        AmountMismatch = "amount_mismatch",
        /// Settled after the order was paid otherwise or cancelled.
        PaidUnapplied = "paid_unapplied",
        /// No payment with that `provider_ref`.
        UnknownPayment = "unknown_payment",
    }
);

text_enum!(
    /// Public TV state of an order (05 6.3).
    TvState {
        /// Public status queued or preparing (left column).
        Preparing = "preparing",
        /// Ready (right column, called).
        Ready = "ready",
        /// Completed, cancelled or voided: removed from the TV.
        Gone = "gone",
    }
);

text_enum!(
    /// Kind of TV call: which sentence the TV speaks (04 3.11, BUILD_SPEC 11.4).
    CallKind {
        /// First call when the order becomes ready.
        First = "first",
        /// Staff "Panggil Ulang", or a ticket brought back from completed to ready.
        Recall = "recall",
    }
);

text_enum!(
    /// `outlets.tv_theme` (04 3.7).
    TvTheme {
        /// Dark stage (default).
        Dark = "dark",
        /// Light stage.
        Light = "light",
    }
);

text_enum!(
    /// `outlets.tv_reduce_motion` (04 7).
    ReduceMotion {
        /// Follow the TV browser's `prefers-reduced-motion`.
        Auto = "auto",
        /// Always reduce motion.
        On = "on",
        /// Never reduce motion.
        Off = "off",
    }
);

impl CancelReason {
    /// API view: `expired` is reported as `system`.
    pub fn cancelled_by(self) -> CancelledBy {
        match self {
            Self::Customer => CancelledBy::Customer,
            Self::Cashier => CancelledBy::Cashier,
            Self::Expired => CancelledBy::System,
        }
    }
}

impl OrderStatus {
    /// `cancelled` and `voided` never change again (trigger `orders_terminal_status`).
    pub fn is_terminal(self) -> bool {
        match self {
            Self::Cancelled | Self::Voided => true,
            Self::PendingPayment
            | Self::Queued
            | Self::Preparing
            | Self::Ready
            | Self::Completed => false,
        }
    }

    /// Statuses that require `payment_status = 'paid'` (prepaid invariant, DDL CHECK).
    pub fn requires_payment(self) -> bool {
        match self {
            Self::Queued | Self::Preparing | Self::Ready | Self::Completed => true,
            Self::PendingPayment | Self::Cancelled | Self::Voided => false,
        }
    }
}

impl Role {
    /// Sessions of these roles idle-lock after 15 minutes (06 SEC-40); kitchen is exempt.
    pub fn idle_locks(self) -> bool {
        match self {
            Self::Owner | Self::Manager | Self::Cashier => true,
            Self::Kitchen => false,
        }
    }

    /// Indonesian label for staff screens.
    pub fn label_id(self) -> &'static str {
        match self {
            Self::Owner => "Pemilik",
            Self::Manager => "Manajer",
            Self::Cashier => "Kasir",
            Self::Kitchen => "Dapur",
        }
    }
}

impl OrderStatus {
    /// The staff label of 3.3 ("Menunggu Bayar", "Antre", ..., "Void"); `pos_ui::copy`
    /// re-exports it. Cancelled bills with reason `expired` read "Kedaluwarsa" on staff screens
    /// (the caller knows the reason).
    pub fn staff_label(self) -> &'static str {
        match self {
            Self::PendingPayment => "Menunggu Bayar",
            Self::Queued => "Antre",
            Self::Preparing => "Disiapkan",
            Self::Ready => "Siap Diambil",
            Self::Completed => "Selesai",
            Self::Cancelled => "Dibatalkan",
            Self::Voided => "Void",
        }
    }

    /// The customer label of 3.3 ("Menunggu Bayar", "Menunggu Dapur", ...).
    pub fn customer_label(self) -> &'static str {
        match self {
            Self::PendingPayment => "Menunggu Bayar",
            Self::Queued => "Menunggu Dapur",
            Self::Preparing => "Disiapkan",
            Self::Ready => "Siap Diambil",
            Self::Completed => "Selesai",
            Self::Cancelled => "Dibatalkan",
            Self::Voided => "Dibatalkan Outlet",
        }
    }
}

impl PaymentMethod {
    /// Indonesian label ("QRIS", "Tunai").
    pub fn label_id(self) -> &'static str {
        match self {
            Self::Qris => "QRIS",
            Self::Cash => "Tunai",
        }
    }
}

impl ServiceMode {
    /// Indonesian label ("Makan di tempat", "Bungkus").
    pub fn label_id(self) -> &'static str {
        match self {
            Self::DineIn => "Makan di tempat",
            Self::Takeaway => "Bungkus",
        }
    }
}

/// What public audiences (customer order page, TV) are told about an order (3.4.5). Carried by
/// `DomainEvent::PublicOrderChanged`; the only order event public audiences use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicChange {
    /// Paid: enters "Sedang Disiapkan".
    Queued,
    /// `queued -> preparing` (TV: no visible change).
    Preparing,
    /// `preparing -> queued` by Kembalikan (TV: no visible change).
    Requeued,
    /// Forward to ready (`First`) or completed back to ready (`Recall`).
    Ready {
        /// Which sentence the TV speaks.
        call: CallKind,
    },
    /// Panggil Ulang.
    Recalled,
    /// `ready -> preparing` by Kembalikan.
    Unready,
    /// Completed (after the hold) or voided.
    Removed,
    /// Unpaid order cancelled (customer audience only).
    Cancelled,
    /// Paid order voided (customer audience; the TV gets `Removed`).
    Voided,
    /// Expired cash bill replaced by "Buat Ulang Tagihan" (customer audience only; TV none).
    Replaced,
}

impl PublicChange {
    /// The change a held forward kitchen step announces once its 5 s hold ends (3.4.6), or
    /// that a Kembalikan step announces at once (3.4.1 return row).
    pub fn of_step(kind: TransitionKind, to: OrderStatus) -> Option<Self> {
        match (kind, to) {
            (TransitionKind::Forward, OrderStatus::Preparing) => Some(Self::Preparing),
            (TransitionKind::Forward, OrderStatus::Ready) => Some(Self::Ready {
                call: CallKind::First,
            }),
            (TransitionKind::Forward, OrderStatus::Completed) => Some(Self::Removed),
            (TransitionKind::Return, OrderStatus::Queued) => Some(Self::Requeued),
            (TransitionKind::Return, OrderStatus::Preparing) => Some(Self::Unready),
            (TransitionKind::Return, OrderStatus::Ready) => Some(Self::Ready {
                call: CallKind::Recall,
            }),
            (TransitionKind::Paid, _) => Some(Self::Queued),
            (TransitionKind::Announce, _) => Some(Self::Recalled),
            (TransitionKind::Cancelled, _) => Some(Self::Cancelled),
            (TransitionKind::Voided, _) => Some(Self::Voided),
            (
                TransitionKind::Forward,
                OrderStatus::PendingPayment
                | OrderStatus::Queued
                | OrderStatus::Cancelled
                | OrderStatus::Voided,
            )
            | (
                TransitionKind::Return,
                OrderStatus::PendingPayment
                | OrderStatus::Completed
                | OrderStatus::Cancelled
                | OrderStatus::Voided,
            )
            | (TransitionKind::Undo, _) => None,
        }
    }
}

/// Kitchen-board transitions only; payment, cancel, announce and void have their own services
/// (3.4.1, proven over all 49 pairs).
pub fn kitchen_step(from: OrderStatus, to: OrderStatus) -> Option<TransitionKind> {
    use OrderStatus::*;
    match (from, to) {
        (Queued, Preparing) | (Queued, Ready) | (Preparing, Ready) | (Ready, Completed) => {
            Some(TransitionKind::Forward)
        }
        (Preparing, Queued) | (Ready, Preparing) | (Completed, Ready) => {
            Some(TransitionKind::Return)
        }
        (PendingPayment | Queued | Preparing | Ready | Completed | Cancelled | Voided, _) => None,
    }
}

/// Every allowed `orders.status` change and the event kind it writes (05 5.1). Undo is the
/// reverse of the order's latest forward step and is validated against that step instead.
pub fn order_transition(from: OrderStatus, to: OrderStatus) -> Option<TransitionKind> {
    use OrderStatus::*;
    match (from, to) {
        (PendingPayment, Queued) => Some(TransitionKind::Paid),
        (PendingPayment, Cancelled) => Some(TransitionKind::Cancelled),
        (PendingPayment, PendingPayment | Preparing | Ready | Completed | Voided) => None,
        (Queued | Preparing | Ready | Completed, Voided) => Some(TransitionKind::Voided),
        (Ready, Ready) => Some(TransitionKind::Announce),
        (
            Queued | Preparing | Ready | Completed,
            PendingPayment | Queued | Preparing | Ready | Completed | Cancelled,
        ) => kitchen_step(from, to),
        (Cancelled | Voided, _) => None,
    }
}

/// `orders.payment_status` changes (05 5.2), plus `failed -> unpaid` (switch to cash after a
/// failed charge) and `unpaid -> expired` (cash bill deadline), which 5.1 implies.
pub fn payment_status_transition(from: PaymentStatus, to: PaymentStatus) -> bool {
    use PaymentStatus::*;
    match (from, to) {
        (Unpaid, Pending | Paid | Failed | Expired)
        | (Pending, Paid | Failed | Unpaid | Expired)
        | (Failed, Pending | Unpaid)
        | (Paid, Refunded) => true,
        (Unpaid, Unpaid | Refunded)
        | (Pending, Pending | Refunded)
        | (Failed, Failed | Paid | Expired | Refunded)
        | (Paid, Unpaid | Pending | Paid | Expired | Failed)
        | (Expired | Refunded, _) => false,
    }
}

/// `payments.status` changes (3.4.3). `None` as `from` means "new row". A verified settlement
/// pays the order also from a locally `expired` or `cancelled` attempt while the order is still
/// unpaid (7.3 step 3, D-69).
pub fn attempt_transition(from: Option<AttemptStatus>, to: AttemptStatus) -> bool {
    use AttemptStatus::*;
    match (from, to) {
        (None, Creating | Paid) => true,
        (None, Pending | Expired | Failed | Cancelled | Refunded | PaidUnapplied) => false,
        (Some(Creating), Pending | Failed) => true,
        (Some(Creating), Creating | Paid | Expired | Cancelled | Refunded | PaidUnapplied) => false,
        (Some(Pending), Paid | Expired | Cancelled | Failed | PaidUnapplied) => true,
        (Some(Pending), Creating | Pending | Refunded) => false,
        (Some(Expired | Cancelled), Paid | PaidUnapplied) => true,
        (
            Some(Expired | Cancelled),
            Creating | Pending | Expired | Failed | Cancelled | Refunded,
        ) => false,
        (Some(Failed), PaidUnapplied) => true,
        (Some(Failed), Creating | Pending | Paid | Expired | Failed | Cancelled | Refunded) => {
            false
        }
        (Some(Paid | PaidUnapplied), Refunded) => true,
        (Some(Paid), Creating | Pending | Paid | Expired | Failed | Cancelled | PaidUnapplied) => {
            false
        }
        (
            Some(PaidUnapplied),
            Creating | Pending | Paid | Expired | Failed | Cancelled | PaidUnapplied,
        ) => false,
        (Some(Refunded), _) => false,
    }
}

/// The latest status event of an order, as needed for the public status (3.4.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LatestStep {
    /// Event kind.
    pub kind: TransitionKind,
    /// Status before the step.
    pub from: OrderStatus,
    /// Status after the step.
    pub to: OrderStatus,
    /// When the public announcement is due (`at + 5000` for forward steps).
    pub announce_at: i64,
    /// `true` once public audiences were told (`announced_at` set by `announce_held`).
    pub announced: bool,
    /// `true` once undone.
    pub undone: bool,
}

impl LatestStep {
    /// A forward step that is neither announced nor undone (3.4.6 rule 4).
    pub fn is_held(&self) -> bool {
        self.kind == TransitionKind::Forward && !self.announced && !self.undone
    }
}

/// Public status from the latest event alone: [`public_projection`] over that one event, so
/// one held step shows its `from`. Kept for callers that hold only the latest event that an
/// undo did not cancel (`repo::order_events::latest_effective_for_order`); it cannot see an
/// earlier held step under a held latest step ("Tandai Siap" then "Tandai Diambil" inside their
/// holds), so the public views read the whole held run
/// (`repo::order_events::held_run_for_order`) with [`public_projection`]. `_now_ms` is kept for
/// callers; the hold ends when `announce_held` sets `announced_at`, not at `announce_at`.
pub fn public_status(real: OrderStatus, latest: Option<&LatestStep>, _now_ms: i64) -> OrderStatus {
    public_projection(real, latest.copied().as_slice()).status
}

/// What public audiences see of an order (3.4.6 rule 4): its public status and which step times
/// they do not see yet (shown as `null`). Built by [`public_projection`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PublicProjection {
    /// The public status (customer snapshot and stream, status batch, `ahead_count`, TV).
    pub status: OrderStatus,
    /// `preparing_at` is hidden: a held step into `preparing` set it.
    pub hides_preparing_at: bool,
    /// `ready_at` and `last_called_at` are hidden: a held step into `ready` set them.
    pub hides_ready_at: bool,
    /// `completed_at` is hidden: a held step into `completed` set it.
    pub hides_completed_at: bool,
}

impl PublicProjection {
    /// The public `preparing_at`: `None` while a held step into `preparing` set it.
    pub fn preparing_at(&self, ts: Option<i64>) -> Option<i64> {
        ts.filter(|_| !self.hides_preparing_at)
    }

    /// The public `ready_at`: `None` while a held step into `ready` set it.
    pub fn ready_at(&self, ts: Option<i64>) -> Option<i64> {
        ts.filter(|_| !self.hides_ready_at)
    }

    /// The public `last_called_at`: `None` while a held step into `ready` set it.
    pub fn last_called_at(&self, ts: Option<i64>) -> Option<i64> {
        ts.filter(|_| !self.hides_ready_at)
    }

    /// The public `completed_at`: `None` while a held step into `completed` set it.
    pub fn completed_at(&self, ts: Option<i64>) -> Option<i64> {
        ts.filter(|_| !self.hides_completed_at)
    }
}

/// The public projection of 3.4.6 rule 4 over a run of held steps (BUILD_SPEC 20 OA-08 (a) and
/// OA-10 (a); RT-01). `newest_first` are the order's latest events, newest first; undo events
/// and undone steps are skipped (an undone step and its undo event supersede nothing, OA-10
/// (a)). The run is the held forward steps (neither announced nor undone) at the top of that
/// list, each one following the previous one (`to` of the earlier step equals `from` of the
/// later, and the newest `to` equals `real`); it ends at the first other event. Public
/// audiences see the `from` of the earliest step of the run, because none of its steps was
/// announced: an earlier step waits while a later one is held, and is never published when the
/// later one is (OA-10 (a)). Every time those steps set is hidden: `preparing_at` for a step
/// into `preparing`, `ready_at` and `last_called_at` for a step into `ready`, `completed_at`
/// for a step into `completed`. Without a held step at the top the projection is the real
/// status with every time shown.
pub fn public_projection(real: OrderStatus, newest_first: &[LatestStep]) -> PublicProjection {
    let mut projection = PublicProjection {
        status: real,
        hides_preparing_at: false,
        hides_ready_at: false,
        hides_completed_at: false,
    };
    let effective = newest_first
        .iter()
        .filter(|step| step.kind != TransitionKind::Undo && !step.undone);
    for step in effective {
        if !step.is_held() || step.to != projection.status {
            break;
        }
        projection.status = step.from;
        match step.to {
            OrderStatus::Preparing => projection.hides_preparing_at = true,
            OrderStatus::Ready => projection.hides_ready_at = true,
            OrderStatus::Completed => projection.hides_completed_at = true,
            // no forward step ends here (`kitchen_step`); nothing to hide
            OrderStatus::PendingPayment
            | OrderStatus::Queued
            | OrderStatus::Cancelled
            | OrderStatus::Voided => {}
        }
    }
    projection
}

/// TV column of a public status; `None` for unpaid orders, which never reach the TV.
pub fn tv_state(public: OrderStatus) -> Option<TvState> {
    match public {
        OrderStatus::Queued | OrderStatus::Preparing => Some(TvState::Preparing),
        OrderStatus::Ready => Some(TvState::Ready),
        OrderStatus::Completed | OrderStatus::Cancelled | OrderStatus::Voided => {
            Some(TvState::Gone)
        }
        OrderStatus::PendingPayment => None,
    }
}

/// Timers and bounds (05 5.5, 3.14, 8.1; 06 SEC-08, SEC-14). Milliseconds unless noted.
pub mod limits {
    /// Undo window of a forward kitchen step.
    pub const UNDO_WINDOW_MS: i64 = 5_000;
    /// Public announcement hold of a forward kitchen step (same as the undo window).
    pub const ANNOUNCE_HOLD_MS: i64 = 5_000;
    /// "Kembalikan" window.
    pub const RETURN_WINDOW_MS: i64 = 30 * 60_000;
    /// Completed orders shown on the board for "Kembalikan" ("Baru Selesai", 3.4.4).
    pub const BOARD_RECENT_COMPLETED_MS: i64 = 30 * 60_000;
    /// Voided orders shown on the board with the void banner (3.4.4).
    pub const BOARD_RECENT_VOIDED_MS: i64 = 60 * 60_000;
    /// One cash bill extension.
    pub const CASH_EXTENSION_MS: i64 = 15 * 60_000;
    /// Extensions are allowed only when this much time or less remains.
    pub const CASH_EXTEND_WHEN_REMAINING_MS: i64 = 5 * 60_000;
    /// Maximum cash bill extensions (`orders.extensions_used`).
    pub const MAX_CASH_EXTENSIONS: i64 = 10;
    /// Opening a bill keeps it valid for at least this long ("hold").
    pub const CASHIER_HOLD_MS: i64 = 5 * 60_000;
    /// The sweeper acts this long after a deadline.
    pub const EXPIRY_GRACE_MS: i64 = 30_000;
    /// A `creating` payment older than this is failed by the sweeper.
    pub const STALE_CREATING_MS: i64 = 2 * 60_000;
    /// An `in_progress` idempotency row older than this is deleted by the sweeper.
    pub const STALE_IDEMPOTENCY_MS: i64 = 2 * 60_000;
    /// Idempotency rows live this long.
    pub const IDEMPOTENCY_TTL_MS: i64 = 24 * 3_600_000;
    /// Nickname, notes and device hash are purged after this many days.
    pub const PII_RETENTION_DAYS: i64 = 30;
    /// Absolute staff session lifetime.
    pub const SESSION_ABSOLUTE_MS: i64 = 12 * 3_600_000;
    /// Idle lock for owner, manager and cashier sessions.
    pub const SESSION_IDLE_MS: i64 = 15 * 60_000;
    /// `staff_sessions.last_seen_at` is written at most this often.
    pub const SESSION_TOUCH_MS: i64 = 60_000;
    /// Known-device cookie lifetime (180 days).
    pub const KNOWN_DEVICE_MS: i64 = 180 * 86_400_000;
    /// Pre-session CSRF cookie lifetime (no-JS login form).
    pub const PRE_SESSION_MS: i64 = 30 * 60_000;
    /// Customer device cookie lifetime (30 days, 06 SEC-15).
    pub const CUSTOMER_DEVICE_MS: i64 = 30 * 86_400_000;
    /// Unknown-device PIN failures per staff member per window (06 SEC-39).
    pub const UNKNOWN_DEVICE_CEILING: i64 = 20;
    /// Window of the unknown-device ceiling.
    pub const UNKNOWN_DEVICE_WINDOW_MS: i64 = 24 * 3_600_000;
    /// `login_guard` rows are deleted this long after their last update (06 SEC-82).
    pub const LOGIN_GUARD_RETENTION_MS: i64 = 24 * 3_600_000;
    /// Gateway status calls per order at most this often (06 SEC-24).
    pub const GATEWAY_CHECK_INTERVAL_MS: i64 = 10_000;
    /// Maximum lines per cart (3.8; customer and counter).
    pub const MAX_LINES: usize = 30;
    /// Maximum quantity per customer line (3.8; `quote::LineLimits::CUSTOMER`).
    pub const MAX_QTY_PER_LINE: i64 = 20;
    /// Maximum portions per order at the counter (06 SEC-08; DDL `item_count`).
    pub const MAX_TOTAL_QTY: i64 = 100;
    /// Default `outlets.max_order_total` in rupiah (06 SEC-08; the per-outlet value applies).
    pub const MAX_ORDER_TOTAL: i64 = 5_000_000;
    /// Nickname length after normalization (3.8, DDL 1..20).
    pub const NICKNAME_MAX_CHARS: usize = 20;
    /// Line note length after trim (02 4.5; within the 06 SEC-08 ceiling of 140).
    pub const NOTE_MAX_CHARS: usize = 120;
    /// Staff note on a cancelled bill.
    pub const CANCEL_NOTE_MAX_CHARS: usize = 140;
    /// Void reason length range.
    pub const VOID_REASON_CHARS: std::ops::RangeInclusive<usize> = 3..=200;
    /// Tokens per status batch request.
    pub const STATUS_BATCH_MAX: usize = 30;
    /// Concurrent unpaid orders per customer device (06 SEC-14).
    pub const MAX_UNPAID_PER_DEVICE: i64 = 3;
    /// Concurrent unpaid orders per client IP (06 SEC-14, campus NAT).
    pub const MAX_UNPAID_PER_IP: i64 = 20;
    /// Concurrent unpaid orders per table (06 SEC-14).
    pub const MAX_UNPAID_PER_TABLE: i64 = 8;
    /// Admin item price ceiling in rupiah (06 SEC-09, DDL).
    pub const MAX_ITEM_PRICE: i64 = 10_000_000;
    /// Photo file ceiling in bytes: the "at most 3 MB" file of 5.5, 5.9 and 4.1
    /// (`StaffPhotoForm`), 06 SEC-56 and the C-24 copy "maksimal 3 MB"; a `photo` part over
    /// 3,000,000 bytes is 413 UPLOAD_TOO_LARGE (05 8.6). It is not the route's body limit: 2.10
    /// step 10 gives the photo route `DefaultBodyLimit::max(3 * 1024 * 1024)`, which fits a file
    /// of this size plus the multipart framing (05 8.6).
    pub const PHOTO_MAX_BYTES: usize = 3_000_000;
    /// Photo dimension ceiling in pixels.
    pub const PHOTO_MAX_PX: u32 = 4096;
}

#[cfg(test)]
mod tests {
    use super::*;
    use OrderStatus::*;

    #[test]
    fn kitchen_step_is_exactly_the_3_4_1_table_over_all_49_pairs() {
        use TransitionKind::{Forward as F, Return as R};
        let all = [
            PendingPayment,
            Queued,
            Preparing,
            Ready,
            Completed,
            Cancelled,
            Voided,
        ];
        // rows: from; columns: to, in the order of `all`
        let expected: [[Option<TransitionKind>; 7]; 7] = [
            [None, None, None, None, None, None, None],
            [None, None, Some(F), Some(F), None, None, None],
            [None, Some(R), None, Some(F), None, None, None],
            [None, None, Some(R), None, Some(F), None, None],
            [None, None, None, Some(R), None, None, None],
            [None, None, None, None, None, None, None],
            [None, None, None, None, None, None, None],
        ];
        let mut checked = 0;
        for (i, from) in all.iter().enumerate() {
            for (j, to) in all.iter().enumerate() {
                assert_eq!(kitchen_step(*from, *to), expected[i][j], "{from} -> {to}");
                checked += 1;
            }
        }
        assert_eq!(checked, 49);
        assert_eq!(all.len(), OrderStatus::ALL.len());
    }

    #[test]
    fn public_changes_of_steps() {
        assert_eq!(
            PublicChange::of_step(TransitionKind::Forward, Ready),
            Some(PublicChange::Ready {
                call: CallKind::First
            })
        );
        assert_eq!(
            PublicChange::of_step(TransitionKind::Return, Ready),
            Some(PublicChange::Ready {
                call: CallKind::Recall
            })
        );
        assert_eq!(
            PublicChange::of_step(TransitionKind::Forward, Completed),
            Some(PublicChange::Removed)
        );
        assert_eq!(
            PublicChange::of_step(TransitionKind::Return, Preparing),
            Some(PublicChange::Unready)
        );
        assert_eq!(
            PublicChange::of_step(TransitionKind::Return, Queued),
            Some(PublicChange::Requeued)
        );
        assert_eq!(
            PublicChange::of_step(TransitionKind::Announce, Ready),
            Some(PublicChange::Recalled)
        );
        assert_eq!(PublicChange::of_step(TransitionKind::Undo, Queued), None);
        assert_eq!(
            serde_json::to_value(PublicChange::Ready {
                call: CallKind::Recall
            })
            .unwrap(),
            serde_json::json!({"ready": {"call": "recall"}})
        );
        assert_eq!(
            serde_json::to_value(PublicChange::Replaced).unwrap(),
            "replaced"
        );
    }

    #[test]
    fn order_transitions_cover_section_5_1() {
        let mut counts = std::collections::BTreeMap::new();
        for from in OrderStatus::ALL {
            for to in OrderStatus::ALL {
                if let Some(kind) = order_transition(*from, *to) {
                    *counts.entry(kind).or_insert(0) += 1;
                }
            }
        }
        assert_eq!(counts.get(&TransitionKind::Paid), Some(&1));
        assert_eq!(counts.get(&TransitionKind::Cancelled), Some(&1));
        assert_eq!(counts.get(&TransitionKind::Voided), Some(&4));
        assert_eq!(counts.get(&TransitionKind::Announce), Some(&1));
        assert_eq!(counts.get(&TransitionKind::Forward), Some(&4));
        assert_eq!(counts.get(&TransitionKind::Return), Some(&3));
        assert_eq!(counts.get(&TransitionKind::Undo), None);
        // prepaid invariant: nothing unpaid reaches the kitchen except through payment
        for to in [Preparing, Ready, Completed] {
            assert_eq!(order_transition(PendingPayment, to), None);
        }
        for to in OrderStatus::ALL {
            assert_eq!(order_transition(Cancelled, *to), None);
            assert_eq!(order_transition(Voided, *to), None);
        }
        assert!(Cancelled.is_terminal() && Voided.is_terminal() && !Ready.is_terminal());
        assert!(Queued.requires_payment() && !PendingPayment.requires_payment());
    }

    #[test]
    fn payment_and_attempt_tables() {
        use PaymentStatus as P;
        assert!(payment_status_transition(P::Pending, P::Paid));
        assert!(payment_status_transition(P::Paid, P::Refunded));
        assert!(!payment_status_transition(P::Paid, P::Pending), "monotonic");
        assert!(!payment_status_transition(P::Expired, P::Paid));
        let allowed = P::ALL
            .iter()
            .flat_map(|f| P::ALL.iter().map(move |t| (*f, *t)))
            .filter(|(f, t)| payment_status_transition(*f, *t))
            .count();
        assert_eq!(allowed, 11);

        use AttemptStatus as A;
        // every row of 3.4.3, and nothing else
        let allowed: std::collections::BTreeSet<(Option<A>, A)> = [
            (None, A::Creating),
            (None, A::Paid),
            (Some(A::Creating), A::Pending),
            (Some(A::Creating), A::Failed),
            (Some(A::Pending), A::Paid),
            (Some(A::Expired), A::Paid),
            (Some(A::Cancelled), A::Paid),
            (Some(A::Pending), A::PaidUnapplied),
            (Some(A::Expired), A::PaidUnapplied),
            (Some(A::Cancelled), A::PaidUnapplied),
            (Some(A::Failed), A::PaidUnapplied),
            (Some(A::Pending), A::Expired),
            (Some(A::Pending), A::Cancelled),
            (Some(A::Pending), A::Failed),
            (Some(A::Paid), A::Refunded),
            (Some(A::PaidUnapplied), A::Refunded),
        ]
        .into_iter()
        .collect();
        let froms = std::iter::once(None).chain(A::ALL.iter().copied().map(Some));
        for from in froms {
            for to in A::ALL {
                assert_eq!(
                    attempt_transition(from, *to),
                    allowed.contains(&(from, *to)),
                    "{from:?} -> {to}"
                );
            }
        }
        assert!(
            !attempt_transition(Some(A::Refunded), A::Paid),
            "refunded is final"
        );
    }

    #[test]
    fn public_status_holds_forward_steps_until_announced() {
        let step = LatestStep {
            kind: TransitionKind::Forward,
            from: Preparing,
            to: Ready,
            announce_at: 10_000,
            announced: false,
            undone: false,
        };
        assert_eq!(public_status(Ready, Some(&step), 9_999), Preparing);
        assert_eq!(
            public_status(Ready, Some(&step), 10_001),
            Preparing,
            "past announce_at but not announced yet (3.4.6 rule 4)"
        );
        let announced = LatestStep {
            announced: true,
            ..step
        };
        assert_eq!(public_status(Ready, Some(&announced), 10_000), Ready);
        let undone = LatestStep {
            undone: true,
            ..step
        };
        assert_eq!(public_status(Ready, Some(&undone), 9_000), Ready);
        let recall = LatestStep {
            kind: TransitionKind::Announce,
            from: Ready,
            ..step
        };
        assert_eq!(public_status(Ready, Some(&recall), 0), Ready);
        assert_eq!(public_status(Queued, None, 0), Queued);
        assert_eq!(tv_state(Queued), Some(TvState::Preparing));
        assert_eq!(tv_state(Voided), Some(TvState::Gone));
        assert_eq!(tv_state(PendingPayment), None);
    }

    fn held(from: OrderStatus, to: OrderStatus) -> LatestStep {
        LatestStep {
            kind: TransitionKind::Forward,
            from,
            to,
            announce_at: 10_000,
            announced: false,
            undone: false,
        }
    }

    #[test]
    fn public_projection_starts_before_the_first_step_of_the_held_run() {
        // RT-01 (BUILD_SPEC 20 OA-10 (a); 3.4.6 rule 4 over a run of held steps)
        let shown = |status| PublicProjection {
            status,
            hides_preparing_at: false,
            hides_ready_at: false,
            hides_completed_at: false,
        };
        assert_eq!(public_projection(Completed, &[]), shown(Completed));
        let siap = held(Preparing, Ready);
        let diambil = held(Ready, Completed);
        // one held step: its `from`, its own times hidden
        let one = public_projection(Ready, &[siap]);
        assert_eq!(
            one,
            PublicProjection {
                hides_ready_at: true,
                ..shown(Preparing)
            }
        );
        assert_eq!(
            (one.ready_at(Some(5)), one.last_called_at(Some(5))),
            (None, None)
        );
        assert_eq!(one.preparing_at(Some(4)), Some(4));
        assert_eq!(one.completed_at(Some(6)), Some(6));
        // "Tandai Siap" then "Tandai Diambil", both held: before the first, every time hidden
        let two = public_projection(Completed, &[diambil, siap]);
        assert_eq!(
            two,
            PublicProjection {
                hides_ready_at: true,
                hides_completed_at: true,
                ..shown(Preparing)
            }
        );
        assert_eq!(two.completed_at(Some(6)), None);
        let three = public_projection(Completed, &[diambil, siap, held(Queued, Preparing)]);
        assert_eq!(
            three,
            PublicProjection {
                hides_preparing_at: true,
                hides_ready_at: true,
                hides_completed_at: true,
                ..shown(Queued)
            }
        );
        // the run ends at an announced step, a return or a superseded (announced) step
        let announced = LatestStep {
            announced: true,
            ..siap
        };
        assert_eq!(
            public_projection(Completed, &[diambil, announced]),
            PublicProjection {
                hides_completed_at: true,
                ..shown(Ready)
            }
        );
        let back = LatestStep {
            kind: TransitionKind::Return,
            from: Ready,
            to: Preparing,
            announced: true,
            ..siap
        };
        assert_eq!(
            public_projection(Preparing, &[back, siap]),
            shown(Preparing)
        );
        // an undone step and its undo event are skipped (OA-10 (a))
        let undone = LatestStep {
            undone: true,
            ..diambil
        };
        let undo = LatestStep {
            kind: TransitionKind::Undo,
            from: Completed,
            to: Ready,
            announced: true,
            ..diambil
        };
        assert_eq!(public_projection(Ready, &[undo, undone, siap]), one);
        // a run that does not lead to the real status is not trusted
        assert_eq!(public_projection(Ready, &[diambil, siap]), shown(Ready));
        assert_eq!(
            public_projection(Completed, &[diambil, held(Queued, Preparing)]),
            PublicProjection {
                hides_completed_at: true,
                ..shown(Ready)
            },
            "a gap in the chain ends the run"
        );
    }

    #[test]
    fn enum_text_matches_serde_and_sqlx_names() {
        for s in OrderStatus::ALL {
            assert_eq!(serde_json::to_value(s).unwrap(), s.as_str());
            assert_eq!(OrderStatus::parse(s.as_str()), Some(*s));
        }
        for a in AttemptStatus::ALL {
            assert_eq!(serde_json::to_value(a).unwrap(), a.as_str());
        }
        for c in Channel::ALL {
            assert_eq!(serde_json::to_value(c).unwrap(), c.as_str());
        }
        for e in EventOutcome::ALL {
            assert_eq!(serde_json::to_value(e).unwrap(), e.as_str());
        }
        for r in RefundMethod::ALL {
            assert_eq!(serde_json::to_value(r).unwrap(), r.as_str());
        }
        for k in MenuChangeKind::ALL {
            assert_eq!(serde_json::to_value(k).unwrap(), k.as_str());
        }
        assert_eq!(CancelReason::Expired.cancelled_by(), CancelledBy::System);
        assert!(!Role::Kitchen.idle_locks());
    }

    #[test]
    fn ids_parse_only_canonical_uuids() {
        let id = OrderId::generate();
        assert_eq!(id.as_str().len(), 36);
        assert_eq!(OrderId::parse(id.as_str()), Some(id.clone()));
        assert_eq!(OrderId::parse(&id.as_str().to_uppercase()), None);
        assert_eq!(OrderId::parse("A-023"), None);
        assert_eq!(OrderId::parse(""), None);
        assert_eq!(serde_json::to_value(&id).unwrap(), id.as_str());
    }
}
