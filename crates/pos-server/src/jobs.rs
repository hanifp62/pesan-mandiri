//! The 2.11 job table (05 10.1): the bodies live in `pos_core::jobs`, this module only
//! schedules them.
//!
//! | Job | When |
//! |---|---|
//! | `announce_held` | every 1 s |
//! | `process_payment_events` | on `AppState::payment_wakeup`, otherwise every 10 s, once at start |
//! | `sweep_expired` | every 15 s |
//! | `day_rollover` | every 30 s |
//! | `purge_pii` | 1 min after start, then daily at 02:30 outlet time |
//! | `housekeeping` | hourly (and at start); the rate limiter is pruned every 60 s |
//! | `maintenance` | daily at 03:00 outlet time |
//!
//! Every loop is one task of the server's `JoinSet`: `tokio::time::interval` with
//! `MissedTickBehavior::Delay` inside `tokio::select!` with the shutdown watch, which wins over
//! a tick that is ready at the same moment (`biased`). Each run is its own task, so a failing
//! run is logged and a panicking one is logged without its payload; the loop always goes on.
//! "Outlet time" is the offset of the first active outlet (the one `jobs::maintenance` names
//! its backup by), 420 (WIB) without an outlet. With `POS_ENV=test` one more loop keeps the
//! fixed business clock in step with the wall clock, so `/_test/advance-clock` can move it.

use std::time::{Duration, Instant};

use pos_core::config::AppEnv;
use pos_core::jobs::{self as core_jobs, SweepReport};
use pos_core::services::menu_query;
use pos_core::{AppError, AppState};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Interval, MissedTickBehavior};

/// The jobs of 2.11 by their names (also the names `/_test/run-jobs` accepts).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Job {
    AnnounceHeld,
    ProcessPaymentEvents,
    SweepExpired,
    DayRollover,
    PurgePii,
    Housekeeping,
    Maintenance,
}

impl Job {
    /// Every job of the 2.11 table.
    pub(crate) const ALL: [Self; 7] = [
        Self::AnnounceHeld,
        Self::ProcessPaymentEvents,
        Self::SweepExpired,
        Self::DayRollover,
        Self::PurgePii,
        Self::Housekeeping,
        Self::Maintenance,
    ];

    /// `/_test/run-jobs` with `{}`: the order of `pos_core::testing::TestApp::run_jobs` (5.7).
    pub(crate) const CYCLE: [Self; 4] = [
        Self::AnnounceHeld,
        Self::ProcessPaymentEvents,
        Self::SweepExpired,
        Self::DayRollover,
    ];

    /// The 2.11 name.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::AnnounceHeld => "announce_held",
            Self::ProcessPaymentEvents => "process_payment_events",
            Self::SweepExpired => "sweep_expired",
            Self::DayRollover => "day_rollover",
            Self::PurgePii => "purge_pii",
            Self::Housekeeping => "housekeeping",
            Self::Maintenance => "maintenance",
        }
    }

    /// The job with this 2.11 name.
    pub(crate) fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|job| job.name() == name)
    }

    /// One run of the pos-core body. A sweep that changed something is logged at info with
    /// its counts (ids never).
    pub(crate) async fn run(self, s: &AppState) -> Result<(), AppError> {
        match self {
            Self::AnnounceHeld => core_jobs::announce_held(s).await.map(drop),
            Self::ProcessPaymentEvents => core_jobs::process_payment_events(s).await.map(drop),
            Self::SweepExpired => {
                let r = core_jobs::sweep_expired(s).await?;
                if r != SweepReport::default() {
                    tracing::info!(
                        event = "sweep",
                        qris_settled = r.qris_settled,
                        qris_expired = r.qris_expired,
                        cash_expired = r.cash_expired,
                        attempts_failed = r.attempts_failed,
                        keys_deleted = r.keys_deleted,
                        expire_retried = r.expire_retried,
                        gateway_unreachable = r.gateway_unreachable,
                        "sweep done"
                    );
                }
                Ok(())
            }
            Self::DayRollover => core_jobs::day_rollover(s).await.map(drop),
            Self::PurgePii => core_jobs::purge_pii(s).await.map(drop),
            Self::Housekeeping => core_jobs::housekeeping(s).await,
            Self::Maintenance => core_jobs::maintenance(s).await,
        }
    }
}

/// 02:30 outlet time (minutes after midnight).
const PURGE_AT_MINUTE: i64 = 2 * 60 + 30;
/// 03:00 outlet time.
const MAINTENANCE_AT_MINUTE: i64 = 3 * 60;
/// "and 1 min after start" (2.11).
const PURGE_AFTER_START: Duration = Duration::from_secs(60);
/// How often the daily jobs look at the business clock.
const DAILY_CHECK: Duration = Duration::from_secs(60);
/// WIB, the outlet default (0.3).
const DEFAULT_OFFSET_MINUTES: i32 = 420;
/// How often the test clock catches up with the wall clock.
const TEST_CLOCK_STEP: Duration = Duration::from_millis(50);

/// Spawns every loop of the job table into `set`; each ends when the shutdown watch flips.
/// `clock_origin` is the moment the test clock was read from the wall clock (`POS_ENV=test`).
pub(crate) fn spawn(set: &mut JoinSet<()>, s: &AppState, clock_origin: Instant) {
    set.spawn(every(s.clone(), Job::AnnounceHeld, Duration::from_secs(1)));
    set.spawn(payment_events(s.clone()));
    set.spawn(every(s.clone(), Job::SweepExpired, Duration::from_secs(15)));
    set.spawn(every(s.clone(), Job::DayRollover, Duration::from_secs(30)));
    set.spawn(every(
        s.clone(),
        Job::Housekeeping,
        Duration::from_secs(3600),
    ));
    set.spawn(prune_limiter(s.clone()));
    set.spawn(daily(
        s.clone(),
        Job::PurgePii,
        PURGE_AT_MINUTE,
        Some(PURGE_AFTER_START),
    ));
    set.spawn(daily(
        s.clone(),
        Job::Maintenance,
        MAINTENANCE_AT_MINUTE,
        None,
    ));
    if s.config.env == AppEnv::Test {
        set.spawn(follow_wall_clock(s.clone(), clock_origin));
    }
}

/// What a `select!` round resolved to (2.4: resolve into a small enum).
enum Step {
    Run,
    Stop,
}

fn ticker(period: Duration) -> Interval {
    let mut tick = tokio::time::interval(period);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    tick
}

/// The next tick, or `Stop` once shutdown started (also when the sender is gone).
async fn next_tick(shutdown: &mut watch::Receiver<bool>, tick: &mut Interval) -> Step {
    tokio::select! {
        biased;
        _ = shutdown.wait_for(|stopping| *stopping) => Step::Stop,
        _ = tick.tick() => Step::Run,
    }
}

/// One run in its own task: errors are logged and the loop continues; a panic is logged
/// without its payload (it may hold data) and the loop continues too.
async fn run_logged(s: &AppState, job: Job) {
    let state = s.clone();
    match tokio::spawn(async move { job.run(&state).await }).await {
        Ok(Ok(())) => {}
        Ok(Err(e)) => {
            tracing::error!(event = "job_failed", job = job.name(), error = %e, "job failed");
        }
        Err(e) if e.is_panic() => {
            tracing::error!(event = "job_panicked", job = job.name(), "job panicked");
        }
        Err(_) => {}
    }
}

async fn every(s: AppState, job: Job, period: Duration) {
    let mut shutdown = s.shutdown.clone();
    let mut tick = ticker(period);
    while let Step::Run = next_tick(&mut shutdown, &mut tick).await {
        run_logged(&s, job).await;
    }
}

/// `process_payment_events`: woken by a stored notification (`payment_wakeup.notify_one`
/// keeps a permit, so a wake-up during a run is not lost), otherwise every 10 s; the first
/// tick is immediate, which is the run at startup.
async fn payment_events(s: AppState) {
    let mut shutdown = s.shutdown.clone();
    let mut tick = ticker(Duration::from_secs(10));
    loop {
        let step = tokio::select! {
            biased;
            _ = shutdown.wait_for(|stopping| *stopping) => Step::Stop,
            () = s.payment_wakeup.notified() => Step::Run,
            _ = tick.tick() => Step::Run,
        };
        match step {
            Step::Stop => break,
            Step::Run => run_logged(&s, Job::ProcessPaymentEvents).await,
        }
    }
}

/// `RateLimiter::prune` every 60 s (2.11 housekeeping row).
async fn prune_limiter(s: AppState) {
    let mut shutdown = s.shutdown.clone();
    let mut tick = ticker(Duration::from_secs(60));
    while let Step::Run = next_tick(&mut shutdown, &mut tick).await {
        s.limiter.prune(s.now_ms());
    }
}

/// A daily job at `at_minute` outlet time, checked every minute against the business clock
/// (so a test clock that jumps days runs it once), optionally once `first_run_after` start.
async fn daily(s: AppState, job: Job, at_minute: i64, first_run_after: Option<Duration>) {
    let mut shutdown = s.shutdown.clone();
    if let Some(delay) = first_run_after {
        let step = tokio::select! {
            biased;
            _ = shutdown.wait_for(|stopping| *stopping) => Step::Stop,
            () = tokio::time::sleep(delay) => Step::Run,
        };
        match step {
            Step::Stop => return,
            Step::Run => run_logged(&s, job).await,
        }
    }
    let mut schedule = DailySchedule::new(at_minute);
    let mut tick = ticker(DAILY_CHECK);
    while let Step::Run = next_tick(&mut shutdown, &mut tick).await {
        let offset = outlet_offset(&s).await;
        if schedule.due(s.now_ms(), offset) {
            run_logged(&s, job).await;
        }
    }
}

/// The offset of the first active outlet (`menu_query::landing` keeps the order of
/// `jobs::maintenance`), 420 without one or when the read fails.
async fn outlet_offset(s: &AppState) -> i32 {
    match menu_query::landing(s).await {
        Ok(outlets) => outlets
            .first()
            .map_or(DEFAULT_OFFSET_MINUTES, |o| o.utc_offset_minutes),
        Err(_) => DEFAULT_OFFSET_MINUTES,
    }
}

/// `POS_ENV=test`: adds the wall time elapsed since `origin` (when the clock was set, so the
/// startup time is caught up at the first tick) to the fixed business clock every 50 ms.
/// `Clock::advance` adds atomically, so a concurrent `/_test/advance-clock` is never lost and
/// the clock never goes back.
async fn follow_wall_clock(s: AppState, origin: Instant) {
    let mut shutdown = s.shutdown.clone();
    let start = origin;
    let mut applied: i64 = 0;
    let mut tick = ticker(TEST_CLOCK_STEP);
    while let Step::Run = next_tick(&mut shutdown, &mut tick).await {
        let elapsed = i64::try_from(start.elapsed().as_millis()).unwrap_or(i64::MAX);
        if elapsed > applied {
            s.clock.advance(elapsed - applied);
            applied = elapsed;
        }
    }
}

/// Once per local day at or after a minute of the day.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DailySchedule {
    at_minute: i64,
    last_day: Option<i64>,
}

impl DailySchedule {
    /// A schedule for `at_minute` minutes after local midnight.
    pub(crate) fn new(at_minute: i64) -> Self {
        Self {
            at_minute,
            last_day: None,
        }
    }

    /// `true` at the first check of a new local day at or after the time. The first check
    /// only records where the day stands: a time already passed today waits for tomorrow
    /// (a restart at 10:00 does not back up or purge at once).
    pub(crate) fn due(&mut self, now_ms: i64, offset_minutes: i32) -> bool {
        let local_minute = now_ms.div_euclid(60_000) + i64::from(offset_minutes);
        let day = local_minute.div_euclid(1440);
        let minute = local_minute.rem_euclid(1440);
        match self.last_day {
            None => {
                self.last_day = Some(if minute >= self.at_minute {
                    day
                } else {
                    day - 1
                });
                false
            }
            Some(last) if day > last && minute >= self.at_minute => {
                self.last_day = Some(day);
                true
            }
            Some(_) => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2026-11-27 00:00 WIB in Unix ms (17:00 UTC the day before).
    const MIDNIGHT_WIB: i64 = 1_795_712_400_000;
    const MINUTE: i64 = 60_000;

    #[test]
    fn job_names_round_trip() {
        for job in Job::ALL {
            assert_eq!(Job::parse(job.name()), Some(job));
        }
        assert_eq!(
            Job::parse("pii_purge"),
            None,
            "the 06 name is renamed (5.8)"
        );
        assert!(Job::CYCLE.iter().all(|j| Job::ALL.contains(j)));
    }

    #[test]
    fn a_daily_job_runs_once_per_local_day_at_its_minute() {
        let mut s = DailySchedule::new(PURGE_AT_MINUTE);
        // first look at 01:00 WIB: today's 02:30 is still ahead
        assert!(!s.due(MIDNIGHT_WIB + 60 * MINUTE, 420));
        assert!(!s.due(MIDNIGHT_WIB + 149 * MINUTE, 420));
        assert!(s.due(MIDNIGHT_WIB + 150 * MINUTE, 420), "02:30");
        assert!(!s.due(MIDNIGHT_WIB + 151 * MINUTE, 420), "once");
        assert!(!s.due(MIDNIGHT_WIB + 23 * 60 * MINUTE, 420));
        let next_day = MIDNIGHT_WIB + 1440 * MINUTE;
        assert!(!s.due(next_day + 60 * MINUTE, 420));
        assert!(
            s.due(next_day + 151 * MINUTE, 420),
            "a late check still runs it"
        );
    }

    #[test]
    fn a_start_after_the_minute_waits_for_tomorrow_and_jumps_run_once() {
        let mut s = DailySchedule::new(MAINTENANCE_AT_MINUTE);
        assert!(!s.due(MIDNIGHT_WIB + 600 * MINUTE, 420), "started at 10:00");
        assert!(!s.due(MIDNIGHT_WIB + 700 * MINUTE, 420));
        // a test clock that jumps three days lands at 10:00: one run, not three
        let later = MIDNIGHT_WIB + 3 * 1440 * MINUTE + 600 * MINUTE;
        assert!(s.due(later, 420));
        assert!(!s.due(later + MINUTE, 420));
    }

    #[test]
    fn outlet_time_follows_the_offset() {
        // 02:30 WITA (UTC+8) is 01:30 WIB
        let mut wita = DailySchedule::new(PURGE_AT_MINUTE);
        assert!(!wita.due(MIDNIGHT_WIB + 60 * MINUTE, 480), "02:00 WITA");
        assert!(wita.due(MIDNIGHT_WIB + 90 * MINUTE, 480), "02:30 WITA");
    }
}
