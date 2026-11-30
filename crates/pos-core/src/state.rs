//! Shared application state and the business clock (05 3.3).

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use tokio::sync::{Notify, Semaphore, watch};

use crate::config::Config;
use crate::db::Db;
use crate::payments::PaymentGateway;
use crate::ratelimit::RateLimiter;
use crate::realtime::{RealtimeHub, SseLimits};

/// Broadcast channel capacity (05 6.2).
pub const HUB_CAPACITY: usize = 1024;

/// Concurrent argon2 evaluations (06 SEC-38).
pub const HASH_SLOTS: usize = 2;

/// Concurrent image decodes (06 SEC-56).
pub const UPLOAD_SLOTS: usize = 1;

/// The asset version `TestApp` uses (9.8).
pub const TEST_ASSET_VERSION: &str = "000000000000";

/// Cheap to clone; every handler and job receives one.
#[derive(Clone)]
pub struct AppState(Arc<AppInner>);

impl std::ops::Deref for AppState {
    type Target = AppInner;
    fn deref(&self) -> &AppInner {
        &self.0
    }
}

/// Everything a request or job can reach.
pub struct AppInner {
    /// Validated configuration.
    pub config: Config,
    /// Writer and reader pools.
    pub db: Db,
    /// Domain event broadcast.
    pub hub: RealtimeHub,
    /// Simulator or Midtrans.
    pub gateway: PaymentGateway,
    /// In-memory token buckets (05 3.14).
    pub limiter: RateLimiter,
    /// Business time; `Clock::Fixed` in tests.
    pub clock: Clock,
    /// Flips to `true` once on SIGINT/SIGTERM: ends SSE streams and job loops (10.2).
    pub shutdown: watch::Receiver<bool>,
    /// Stream caps (6.3): 1000 in total (503 SERVICE_BUSY, clients fall back to polling), 300
    /// per client IP and 5 per order token (429 RATE_LIMITED).
    pub sse: SseLimits,
    /// Nudges the payment-events worker right after a notification is stored.
    pub payment_wakeup: Arc<Notify>,
    /// Two permits: argon2 evaluations (2.8).
    pub hash_slots: Arc<Semaphore>,
    /// One permit: image decodes (2.8).
    pub upload_slots: Arc<Semaphore>,
    /// 12 hex chars of the asset digest (9.8), computed by pos-server.
    pub asset_version: String,
    /// QR images proxied for charges without `qr_string`, per attempt (7.1).
    pub(crate) qr_png_cache: crate::payments::QrPngCache,
    /// What `jobs::day_rollover` saw per outlet on its previous run (2.11, BS-26).
    pub(crate) day_seen:
        std::sync::Mutex<std::collections::HashMap<crate::domain::OutletId, crate::jobs::DaySeen>>,
}

impl AppState {
    /// Builds the state; the hub, limiter, SSE caps, slots and wake-up handle are created
    /// here. `asset_version` is the 12-hex asset digest pos-server computes (9.8);
    /// `TestApp` passes [`TEST_ASSET_VERSION`].
    pub fn new(
        config: Config,
        db: Db,
        gateway: PaymentGateway,
        clock: Clock,
        shutdown: watch::Receiver<bool>,
        asset_version: String,
    ) -> Self {
        Self(Arc::new(AppInner {
            config,
            db,
            hub: RealtimeHub::new(HUB_CAPACITY),
            gateway,
            limiter: RateLimiter::new(),
            clock,
            shutdown,
            sse: SseLimits::new(),
            payment_wakeup: Arc::new(Notify::new()),
            hash_slots: Arc::new(Semaphore::new(HASH_SLOTS)),
            upload_slots: Arc::new(Semaphore::new(UPLOAD_SLOTS)),
            asset_version,
            qr_png_cache: crate::payments::QrPngCache::default(),
            day_seen: std::sync::Mutex::new(std::collections::HashMap::new()),
        }))
    }

    /// The asset version of the running build (9.8).
    pub fn asset_version(&self) -> &str {
        &self.asset_version
    }

    /// Current business time in Unix milliseconds UTC.
    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// `true` once shutdown has started.
    pub fn is_shutting_down(&self) -> bool {
        *self.shutdown.borrow()
    }
}

/// All business time comes from here, so tests can move time without sleeping.
#[derive(Clone, Debug)]
pub enum Clock {
    /// Wall clock.
    System,
    /// Test clock: only moves through [`Clock::advance`] or [`Clock::set`].
    Fixed(Arc<AtomicI64>),
}

impl Clock {
    /// Current time in Unix milliseconds UTC.
    pub fn now_ms(&self) -> i64 {
        match self {
            Self::System => system_now_ms(),
            Self::Fixed(ms) => ms.load(Ordering::SeqCst),
        }
    }

    /// A fixed clock starting at `start_ms`.
    pub fn fixed(start_ms: i64) -> Self {
        Self::Fixed(Arc::new(AtomicI64::new(start_ms)))
    }

    /// Moves a fixed clock forward by `ms`. No-op for `System`.
    pub fn advance(&self, ms: i64) {
        if let Self::Fixed(now) = self {
            now.fetch_add(ms, Ordering::SeqCst);
        }
    }

    /// Sets a fixed clock to `ms`. No-op for `System`.
    pub fn set(&self, ms: i64) {
        if let Self::Fixed(now) = self {
            now.store(ms, Ordering::SeqCst);
        }
    }
}

fn system_now_ms() -> i64 {
    let since_epoch = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    i64::try_from(since_epoch.as_millis()).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_clock_moves_only_when_told() {
        let clock = Clock::fixed(1_000);
        assert_eq!(clock.now_ms(), 1_000);
        clock.advance(500);
        assert_eq!(clock.now_ms(), 1_500);
        let shared = clock.clone();
        shared.advance(1);
        assert_eq!(clock.now_ms(), 1_501, "clones share one instant");
        clock.set(42);
        assert_eq!(shared.now_ms(), 42);
    }

    #[test]
    fn system_clock_is_after_2026() {
        let clock = Clock::System;
        assert!(clock.now_ms() > 1_767_225_600_000, "2026-01-01T00:00:00Z");
        clock.advance(10);
        clock.set(0);
        assert!(
            clock.now_ms() > 1_767_225_600_000,
            "advance and set are no-ops"
        );
    }
}
