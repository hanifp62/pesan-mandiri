//! In-memory rate limits (05 3.14, 06 SEC-02, SEC-14, SEC-24, SEC-29, SEC-44, SEC-57,
//! SEC-67): one generic cell rate algorithm (GCRA) per `(Bucket, key)`. A `std::sync::Mutex`
//! is held only for the check, never across `.await`; `prune` runs every 60 s. The limiter
//! resets on restart, which is acceptable for one instance.

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};

use crate::error::AppError;

/// What is being limited. Keys are chosen by the caller (device hash, client IP, order id,
/// session, staff id).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Bucket {
    /// Orders per customer device: 5 per 10 min.
    OrderCreateDevice,
    /// Orders per client IP: 60 per 10 min (campus NAT).
    OrderCreateIp,
    /// Unknown-token 404s per client IP: 30 per 10 min, then blocked for 10 min.
    TokenProbe,
    /// Payment method changes per order: burst 3, refill 1 per 60 s.
    PaymentChange,
    /// "Cek Status Pembayaran" per order: 1 per 5 s.
    PaymentCheck,
    /// Gateway status calls per order: 1 per 10 s (otherwise answer from local state).
    GatewayCheck,
    /// Status batch per client IP: burst 10, refill 1 per 6 s.
    StatusBatch,
    /// Staff logins per client IP: 30 per 10 min across all staff codes.
    StaffLogin,
    /// Bill lookups per session: 30 per minute.
    BillLookup,
    /// Photo uploads per staff member: 30 per hour.
    Upload,
    /// Webhook calls per client IP: burst 120, refill 2 per s.
    Webhook,
    /// "Panggil Ulang" per order: 1 per 15 s (429 ANNOUNCE_TOO_SOON).
    Announce,
    /// "Tes Suara di TV" per outlet: 1 per 10 s.
    TvTest,
    /// A stored notification whose status fetch failed: retried at most every 30 s while
    /// unprocessed (7.3 worker; keyed by `payment_events.id`).
    PaymentEventRetry,
}

/// Burst size, refill interval per token, and an optional block once empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limit {
    /// Tokens available at once.
    pub burst: i64,
    /// One token returns every this many ms.
    pub refill_ms: i64,
    /// When the bucket runs dry, refuse everything for this long (TokenProbe only).
    pub block_ms: Option<i64>,
}

impl Bucket {
    /// The numbers of 05 3.14.
    pub fn limit(self) -> Limit {
        let l = |burst, refill_ms| Limit {
            burst,
            refill_ms,
            block_ms: None,
        };
        match self {
            Self::OrderCreateDevice => l(5, 120_000),
            Self::OrderCreateIp => l(60, 10_000),
            Self::TokenProbe => Limit {
                burst: 30,
                refill_ms: 20_000,
                block_ms: Some(600_000),
            },
            Self::PaymentChange => l(3, 60_000),
            Self::PaymentCheck => l(1, 5_000),
            Self::GatewayCheck => l(1, 10_000),
            Self::StatusBatch => l(10, 6_000),
            Self::StaffLogin => l(30, 20_000),
            Self::BillLookup => l(30, 2_000),
            Self::Upload => l(30, 120_000),
            Self::Webhook => l(120, 500),
            Self::Announce => l(1, 15_000),
            Self::TvTest => l(1, 10_000),
            Self::PaymentEventRetry => l(1, 30_000),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Cell {
    /// Theoretical arrival time of the next request (GCRA).
    tat: i64,
    /// Refuse everything until then (TokenProbe).
    blocked_until: i64,
}

/// Upper bound on tracked `(Bucket, key)` cells to bound memory between 60 s prune cycles.
const MAX_CELLS: usize = 50_000;

#[derive(Debug, Default)]
struct Inner {
    cells: HashMap<(Bucket, String), Cell>,
    /// Unpaid orders per client IP (06 SEC-14): key -> order ids.
    unpaid: HashMap<String, HashSet<String>>,
}

/// Ensures `cells` has room for at least one new entry while preferring to retain active blocks.
/// Returns `false` only if every slot is occupied by an active block (caller fails closed).
fn ensure_cell_capacity(
    cells: &mut HashMap<(Bucket, String), Cell>,
    now_ms: i64,
    max_cells: usize,
) -> bool {
    if cells.len() < max_cells {
        return true;
    }
    cells.retain(|_, cell| cell.tat > now_ms || cell.blocked_until > now_ms);
    if cells.len() < max_cells {
        return true;
    }
    let drop_target = (max_cells / 10).max(1);
    let mut unblocked: Vec<(i64, (Bucket, String))> = cells
        .iter()
        .filter(|(_, cell)| cell.blocked_until <= now_ms)
        .map(|(k, cell)| (cell.tat, k.clone()))
        .collect();
    if unblocked.is_empty() {
        return false;
    }
    unblocked.sort_unstable_by_key(|(tat, _)| *tat);
    for (_, k) in unblocked.into_iter().take(drop_target) {
        cells.remove(&k);
    }
    cells.len() < max_cells
}

/// The process-wide limiter (lives in `AppState`).
#[derive(Debug, Default)]
pub struct RateLimiter {
    inner: Mutex<Inner>,
}

/// The 2.12 security log line of a refused bucket (internal throttles are not security events).
fn log_refusal(bucket: Bucket) {
    match bucket {
        Bucket::TokenProbe => tracing::warn!(
            security = true,
            event = "token_probe_throttled",
            bucket = ?bucket,
            "unknown-token probes throttled"
        ),
        Bucket::GatewayCheck | Bucket::PaymentEventRetry => {}
        Bucket::OrderCreateDevice
        | Bucket::OrderCreateIp
        | Bucket::PaymentChange
        | Bucket::PaymentCheck
        | Bucket::StatusBatch
        | Bucket::StaffLogin
        | Bucket::BillLookup
        | Bucket::Upload
        | Bucket::Webhook
        | Bucket::Announce
        | Bucket::TvTest => tracing::info!(
            security = true,
            event = "rate_limited",
            bucket = ?bucket,
            "rate limit reached"
        ),
    }
}

fn secs_ceil(ms: i64) -> u64 {
    u64::try_from((ms.max(0) + 999) / 1000)
        .unwrap_or(u64::MAX)
        .max(1)
}

impl RateLimiter {
    /// An empty limiter.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Takes one token. `Err(retry_after_s)` when empty (at least 1 s). Every refusal of a
    /// client-facing bucket is logged as the 2.12 security event `rate_limited` with the bucket
    /// name (`token_probe_throttled` for the TokenProbe block); the key is never logged.
    pub fn check(&self, bucket: Bucket, key: &str, now_ms: i64) -> Result<(), u64> {
        let res = self.check_inner(bucket, key, now_ms);
        if res.is_err() {
            log_refusal(bucket);
        }
        res
    }

    fn check_inner(&self, bucket: Bucket, key: &str, now_ms: i64) -> Result<(), u64> {
        let limit = bucket.limit();
        let tau = limit.refill_ms * (limit.burst - 1);
        let mut inner = self.lock();
        let map_key = (bucket, key.to_owned());
        if !inner.cells.contains_key(&map_key)
            && !ensure_cell_capacity(&mut inner.cells, now_ms, MAX_CELLS)
        {
            return Err(60);
        }
        let cell = inner.cells.entry(map_key).or_insert(Cell {
            tat: now_ms,
            blocked_until: 0,
        });
        if cell.blocked_until > now_ms {
            return Err(secs_ceil(cell.blocked_until - now_ms));
        }
        let tat = cell.tat.max(now_ms);
        if tat - now_ms > tau {
            if let Some(block) = limit.block_ms {
                cell.blocked_until = now_ms + block;
                return Err(secs_ceil(block));
            }
            return Err(secs_ceil(tat - now_ms - tau));
        }
        cell.tat = tat + limit.refill_ms;
        Ok(())
    }

    /// Like [`check`](Self::check) but takes no token: `Err(retry_after_s)` while the key is
    /// empty or blocked (for example a TokenProbe block before serving a token route).
    pub fn peek(&self, bucket: Bucket, key: &str, now_ms: i64) -> Result<(), u64> {
        let limit = bucket.limit();
        let tau = limit.refill_ms * (limit.burst - 1);
        let inner = self.lock();
        match inner.cells.get(&(bucket, key.to_owned())) {
            None => Ok(()),
            Some(cell) if cell.blocked_until > now_ms => {
                Err(secs_ceil(cell.blocked_until - now_ms))
            }
            Some(cell) => {
                let tat = cell.tat.max(now_ms);
                if tat - now_ms > tau {
                    Err(secs_ceil(tat - now_ms - tau))
                } else {
                    Ok(())
                }
            }
        }
    }

    /// `Err(seconds left)` while `key` is in the block of a `block_ms` bucket (TokenProbe).
    /// An empty but unblocked bucket is `Ok`: the block starts only when a [`check`](Self::check)
    /// finds the bucket empty (the 31st probe), so the 30 probes before it never refuse a route.
    fn blocked(&self, bucket: Bucket, key: &str, now_ms: i64) -> Result<(), u64> {
        let inner = self.lock();
        match inner.cells.get(&(bucket, key.to_owned())) {
            Some(cell) if cell.blocked_until > now_ms => {
                Err(secs_ceil(cell.blocked_until - now_ms))
            }
            Some(_) | None => Ok(()),
        }
    }

    /// 4.5 `TokenProbe` (06 SEC-02 MUST, 5.1), first half: called before a token route touches
    /// the database. `Err` is 429 RATE_LIMITED with `Retry-After` and `details.retry_after_s`
    /// while `client_ip` is blocked, that is for 10 min after its 31st unknown or malformed
    /// token 404 within 10 min. Takes no token. Web routes use `services::token_route`, which
    /// calls this and [`token_probe_miss`](Self::token_probe_miss).
    pub fn token_probe_guard(&self, client_ip: IpAddr, now_ms: i64) -> Result<(), AppError> {
        self.blocked(Bucket::TokenProbe, &client_ip.to_string(), now_ms)
            .map_err(|retry_after_s| {
                log_refusal(Bucket::TokenProbe);
                AppError::RateLimited { retry_after_s }
            })
    }

    /// 4.5 `TokenProbe`, second half: counts one unknown or malformed token 404 of
    /// `client_ip` (30 per 10 min). `Err` (429 RATE_LIMITED, `Retry-After: 600`) for the probe
    /// that exceeds them, which also starts the 10 min block; the route answers that 429
    /// instead of its 404.
    pub fn token_probe_miss(&self, client_ip: IpAddr, now_ms: i64) -> Result<(), AppError> {
        self.check(Bucket::TokenProbe, &client_ip.to_string(), now_ms)
            .map_err(|retry_after_s| AppError::RateLimited { retry_after_s })
    }

    /// Per-device companion to [`token_probe_guard`](Self::token_probe_guard) so a prober that
    /// presents its own `pm_dev` cookie is blocked on its device hash as well as its IP.
    pub fn token_probe_device_guard(&self, device_hash: &str, now_ms: i64) -> Result<(), AppError> {
        self.blocked(Bucket::TokenProbe, &format!("dev:{device_hash}"), now_ms)
            .map_err(|retry_after_s| {
                log_refusal(Bucket::TokenProbe);
                AppError::RateLimited { retry_after_s }
            })
    }

    /// Per-device companion to [`token_probe_miss`](Self::token_probe_miss).
    pub fn token_probe_device_miss(&self, device_hash: &str, now_ms: i64) -> Result<(), AppError> {
        self.check(Bucket::TokenProbe, &format!("dev:{device_hash}"), now_ms)
            .map_err(|retry_after_s| AppError::RateLimited { retry_after_s })
    }

    /// 4.5 `StatusBatch` for `POST /api/orders/status` (burst 10, refill 1 per 6 s per client
    /// IP): call before `services::ordering::status_batch`. `Err` is 429 RATE_LIMITED with
    /// `Retry-After` and `details.retry_after_s`.
    pub fn status_batch_check(&self, client_ip: IpAddr, now_ms: i64) -> Result<(), AppError> {
        self.check(Bucket::StatusBatch, &client_ip.to_string(), now_ms)
            .map_err(|retry_after_s| AppError::RateLimited { retry_after_s })
    }

    /// Drops fully refilled, unblocked cells (every 60 s).
    pub fn prune(&self, now_ms: i64) {
        let mut inner = self.lock();
        inner
            .cells
            .retain(|_, cell| cell.tat > now_ms || cell.blocked_until > now_ms);
        inner.unpaid.retain(|_, orders| !orders.is_empty());
    }

    /// Clears everything (`/_test/reset-limits`, test env only).
    pub fn reset(&self) {
        let mut inner = self.lock();
        inner.cells.clear();
        inner.unpaid.clear();
    }

    /// Records an unpaid order for a client IP key (06 SEC-14, at most 20 at once).
    pub fn track_unpaid(&self, key: &str, order_id: &str) {
        self.lock()
            .unpaid
            .entry(key.to_owned())
            .or_default()
            .insert(order_id.to_owned());
    }

    /// Forgets an order on payment, cancel or expiry.
    pub fn release_unpaid(&self, order_id: &str) {
        let mut inner = self.lock();
        for orders in inner.unpaid.values_mut() {
            orders.remove(order_id);
        }
    }

    /// Unpaid orders tracked for a client IP key.
    pub fn unpaid_count(&self, key: &str) -> usize {
        self.lock().unpaid.get(key).map_or(0, HashSet::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn burst_then_refill() {
        let rl = RateLimiter::new();
        let t0 = 1_000_000;
        for _ in 0..5 {
            assert!(rl.check(Bucket::OrderCreateDevice, "dev", t0).is_ok());
        }
        let wait = rl.check(Bucket::OrderCreateDevice, "dev", t0).unwrap_err();
        assert_eq!(wait, 120, "one token returns after 2 minutes");
        assert!(
            rl.check(Bucket::OrderCreateDevice, "other", t0).is_ok(),
            "keys are independent"
        );
        assert!(
            rl.check(Bucket::OrderCreateDevice, "dev", t0 + 119_999)
                .is_err()
        );
        assert!(
            rl.check(Bucket::OrderCreateDevice, "dev", t0 + 120_000)
                .is_ok()
        );
    }

    #[test]
    fn single_token_buckets() {
        let rl = RateLimiter::new();
        assert!(rl.check(Bucket::PaymentCheck, "o1", 0).is_ok());
        assert_eq!(rl.check(Bucket::PaymentCheck, "o1", 1).unwrap_err(), 5);
        assert!(rl.check(Bucket::PaymentCheck, "o1", 5_000).is_ok());
        assert!(rl.check(Bucket::Announce, "o1", 0).is_ok());
        assert_eq!(rl.check(Bucket::Announce, "o1", 14_000).unwrap_err(), 1);
        assert!(rl.check(Bucket::Announce, "o1", 15_000).is_ok());
        assert!(rl.check(Bucket::TvTest, "outlet", 0).is_ok());
        assert_eq!(rl.check(Bucket::TvTest, "outlet", 9_500).unwrap_err(), 1);
    }

    #[test]
    fn token_probe_blocks_for_ten_minutes() {
        let rl = RateLimiter::new();
        for i in 0..30 {
            assert!(rl.check(Bucket::TokenProbe, "ip", i).is_ok(), "{i}");
        }
        assert_eq!(rl.check(Bucket::TokenProbe, "ip", 31).unwrap_err(), 600);
        assert_eq!(rl.peek(Bucket::TokenProbe, "ip", 300_000).unwrap_err(), 301);
        assert!(rl.check(Bucket::TokenProbe, "ip", 600_031).is_ok());
        assert!(rl.peek(Bucket::TokenProbe, "fresh", 0).is_ok());
    }

    #[test]
    fn token_probe_guard_miss_and_status_batch_answer_rate_limited() {
        use crate::error::ErrorCode;
        let rl = RateLimiter::new();
        let ip = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 9));
        let other = IpAddr::V4(std::net::Ipv4Addr::new(10, 0, 0, 10));
        for i in 0..30 {
            assert!(rl.token_probe_guard(ip, i).is_ok(), "{i}");
            assert!(rl.token_probe_miss(ip, i).is_ok(), "{i}");
        }
        assert!(
            rl.token_probe_guard(ip, 30).is_ok(),
            "30 probes never refuse a route (06 SEC-02: more than 30)"
        );
        let blocked = rl.token_probe_miss(ip, 31).unwrap_err();
        assert_eq!(blocked.error_code(), ErrorCode::RateLimited);
        assert_eq!(blocked.retry_after_s(), Some(600));
        let guard = rl.token_probe_guard(ip, 300_031).unwrap_err();
        assert_eq!(guard.error_code(), ErrorCode::RateLimited);
        assert_eq!(guard.retry_after_s(), Some(300));
        assert_eq!(guard.details().unwrap()["retry_after_s"], 300);
        assert!(
            rl.token_probe_miss(ip, 300_032).is_err(),
            "probes during the block are refused too"
        );
        assert!(
            rl.token_probe_guard(other, 300_031).is_ok(),
            "per client IP"
        );
        assert!(
            rl.token_probe_guard(ip, 600_031).is_ok(),
            "the block lasts 10 min"
        );
        for _ in 0..10 {
            assert!(rl.status_batch_check(ip, 0).is_ok());
        }
        let limited = rl.status_batch_check(ip, 0).unwrap_err();
        assert_eq!(limited.error_code(), ErrorCode::RateLimited);
        assert_eq!(limited.retry_after_s(), Some(6));
        assert!(rl.status_batch_check(other, 0).is_ok(), "per client IP");
        assert!(rl.status_batch_check(ip, 6_000).is_ok(), "one per 6 s");
    }

    #[test]
    fn prune_reset_and_unpaid_tracker() {
        let rl = RateLimiter::new();
        rl.check(Bucket::Webhook, "ip", 0).unwrap();
        rl.prune(10_000);
        assert!(rl.lock().cells.is_empty(), "refilled cells are dropped");
        rl.track_unpaid("ip", "o1");
        rl.track_unpaid("ip", "o2");
        rl.track_unpaid("ip", "o2");
        assert_eq!(rl.unpaid_count("ip"), 2);
        rl.release_unpaid("o1");
        assert_eq!(rl.unpaid_count("ip"), 1);
        rl.check(Bucket::StaffLogin, "ip", 0).unwrap();
        rl.reset();
        assert_eq!(rl.unpaid_count("ip"), 0);
        assert!(rl.lock().cells.is_empty());
    }

    #[test]
    fn cell_capacity_evicts_oldest_unblocked_and_preserves_blocks() {
        let mut cells = HashMap::new();
        cells.insert(
            (Bucket::TokenProbe, "blocked".into()),
            Cell {
                tat: 500,
                blocked_until: 100_000,
            },
        );
        for i in 0..9_i64 {
            cells.insert(
                (Bucket::OrderCreateIp, format!("ip-{i}")),
                Cell {
                    tat: 1_000 + i,
                    blocked_until: 0,
                },
            );
        }
        assert!(ensure_cell_capacity(&mut cells, 500, 10));
        assert!(cells.len() < 10);
        assert!(
            cells.contains_key(&(Bucket::TokenProbe, "blocked".into())),
            "active block must survive capacity eviction"
        );
        assert!(
            !cells.contains_key(&(Bucket::OrderCreateIp, "ip-0".into())),
            "oldest unblocked entry is evicted first"
        );

        let mut all_blocked = HashMap::new();
        for i in 0..4 {
            all_blocked.insert(
                (Bucket::TokenProbe, format!("b-{i}")),
                Cell {
                    tat: 100,
                    blocked_until: 600_000,
                },
            );
        }
        assert!(!ensure_cell_capacity(&mut all_blocked, 500, 4));
    }
}
