#![forbid(unsafe_code)]
//! Pesan Mandiri server (`pesan-mandiri`, BUILD_SPEC 2.1, 2.2, 12.8): one binary that serves
//! every surface from one origin.
//!
//! This crate holds no business rule. It parses the configuration (in `main.rs`), prepares the
//! data files, starts logging, connects the database, seeds, builds `AppState`, spawns the
//! background jobs, layers and merges the routers, serves, shuts down, and runs the CLI through
//! `pos_core::cli`:
//!
//! - [`app`]: the four web routers, the pos-ui assets, the 5.7 routes of this crate and the
//!   2.10 request pipeline with the 8.G headers;
//! - [`run`]: the 2.11 startup order, the job table and the graceful shutdown;
//! - [`cli`]: `init`, `staff reset-pin` and `audit verify`.

pub mod cli;
mod jobs;
mod layers;
mod routes;
mod seed_assets;
#[cfg(test)]
#[path = "../tests/common/png.rs"]
mod test_png;

use std::fmt;
use std::net::SocketAddr;
use std::path::Path;
use std::time::Duration;

use anyhow::Context as _;
use axum::Router;
use pos_core::config::AppEnv;
use pos_core::payments::PaymentGateway;
use pos_core::seed::{self, SeedOutcome};
use pos_core::{AppState, Clock, Config, Db};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::util::SubscriberInitExt as _;

/// The build-wide asset version `{v}` (BUILD_SPEC 9.8): the first 12 hex of SHA-256 over the
/// five crates' asset digests in the order ui, customer, staff, admin, tv. [`run`] computes it
/// once and stores it in `AppState` (`AppState::asset_version()`); the same build always gives
/// the same value, so a restart keeps every cached asset URL valid.
pub fn asset_version() -> String {
    pos_ui::assets::version_from_digests(&[
        pos_ui::asset_digest(),
        pos_web_customer::asset_digest(),
        pos_web_staff::asset_digest(),
        pos_web_admin::asset_digest(),
        pos_web_display::asset_digest(),
    ])
}

/// The application router (BUILD_SPEC 2.2, 5.7): the four web routers, `pos_ui::assets::routes()`
/// once, the routes of this crate (`/healthz`, `/readyz`, `robots.txt`, `/favicon.ico`,
/// `/uploads/{name}`, `/sw.js`, `/manifest.webmanifest`, the Midtrans webhook, the demo-only
/// styleguide and the test-only `/_test/*` hooks) and the 404 fallback, inside the 2.10 request
/// pipeline with the 8.G headers.
///
/// First registers `state.asset_version()` with `pos_ui::assets::set_asset_version`, so the
/// pos-ui shells print the same `{v}` the web crates build their URLs with; fails when the
/// value is not 12 lowercase hex or a different version is already registered in this process.
pub fn app(state: AppState) -> anyhow::Result<Router> {
    let version = state.asset_version();
    anyhow::ensure!(
        pos_ui::assets::set_asset_version(version),
        "asset version {version:?} is not 12 lowercase hex or differs from the version already registered"
    );
    let router = Router::new()
        .merge(pos_web_customer::router())
        .merge(pos_web_staff::router())
        .merge(pos_web_admin::router())
        .merge(pos_web_display::router())
        .merge(pos_ui::assets::routes())
        .merge(routes::router(&state))
        .fallback(routes::not_found);
    let router = layers::apply(router, &state.config);
    Ok(router.with_state(state))
}

/// A fail-closed startup refusal (BUILD_SPEC 2.7): the binary prints the message, which names
/// the variable (06 SEC-70), and exits with code 2. [`run`] returns it for a database that
/// holds demo data while `POS_DEMO=false`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Refusal {}

/// Runs the server until SIGINT or SIGTERM, in the 2.11 startup order after the configuration
/// was parsed: file modes (2.9), JSON logging (2.12), `Db::connect` (migrations), `AppState`,
/// the seed (3.9; it needs the state) and the embedded demo photos, the jobs, bind, then
/// `axum::serve` with the client address (`ConnectInfo<SocketAddr>`, read by
/// `pos_core::http::ClientIp`). In demo mode it logs the local links a person needs (no secret).
///
/// Shutdown (05 10.2): flip the shutdown watch (stops accepting, ends every SSE stream and every
/// job loop), wait for the server and the jobs at most `POS_SHUTDOWN_GRACE_SECS`, close the
/// database. The grace bounds that wait, not the exit: closing the database still waits for a
/// statement that is running (see `stop`). Returns [`Refusal`] for demo data without
/// `POS_DEMO` and an error for a startup failure; the database is closed in every case.
pub async fn run(config: Config) -> anyhow::Result<()> {
    let mut signals =
        Signals::install().context("cannot install the SIGINT and SIGTERM handlers")?;
    prepare_paths(&config)?;
    init_logging(&config.log_filter);
    for warning in config.startup_warnings() {
        tracing::warn!(event = "config_warning", "{warning}");
    }
    let db = Db::connect(&config.database_url, config.read_pool_size)
        .await
        .context("POS_DATABASE_URL: cannot open or migrate the database")?;
    let gateway = match PaymentGateway::from_config(&config) {
        Ok(g) => g,
        Err(e) => {
            db.close().await;
            return Err(anyhow::anyhow!(
                "POS_PAYMENT_MODE: payment gateway setup failed: {e}"
            ));
        }
    };
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let clock_origin = std::time::Instant::now();
    let clock = if config.env == AppEnv::Test {
        // 2.7: test hooks exist only in test; the business clock follows the wall clock and
        // `/_test/advance-clock` moves it forward (jobs.rs keeps it in step).
        Clock::fixed(Clock::System.now_ms())
    } else {
        Clock::System
    };
    let (bind, grace) = (config.bind, config.shutdown_grace);
    let state = AppState::new(
        config,
        db.clone(),
        gateway,
        clock,
        shutdown_rx.clone(),
        asset_version(),
    );
    let table_links = match seed_database(&state).await {
        Ok(links) => links,
        Err(e) => {
            db.close().await;
            return Err(e);
        }
    };
    let router = match app(state.clone()) {
        Ok(r) => r,
        Err(e) => {
            db.close().await;
            return Err(e);
        }
    };
    let mut jobs = JoinSet::new();
    jobs::spawn(&mut jobs, &state, clock_origin);
    let listener = match tokio::net::TcpListener::bind(bind).await {
        Ok(l) => l,
        Err(e) => {
            stop(&shutdown_tx, None, &mut jobs, grace).await;
            db.close().await;
            return Err(e).context("POS_BIND: cannot listen on the configured address");
        }
    };
    let addr = listener.local_addr().unwrap_or(bind);
    tracing::info!(event = "listening", addr = %addr, env = state.config.env.as_str(), "listening");
    if state.config.demo {
        log_demo_links(&state, &table_links);
    }
    let mut stop_rx = shutdown_rx;
    let mut server = tokio::spawn(async move {
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(async move {
            let _ = stop_rx.wait_for(|stopping| *stopping).await;
        })
        .await
    });
    let ended_early = tokio::select! {
        () = signals.wait() => None,
        result = &mut server => Some(result),
    };
    match ended_early {
        None => {
            tracing::info!(
                event = "shutdown",
                grace_secs = grace.as_secs(),
                "shutdown requested"
            );
            stop(&shutdown_tx, Some(&mut server), &mut jobs, grace).await;
            db.close().await;
            tracing::info!(event = "stopped", "database closed; exiting");
            Ok(())
        }
        Some(result) => {
            stop(&shutdown_tx, None, &mut jobs, grace).await;
            db.close().await;
            match result {
                Ok(Ok(())) => Err(anyhow::anyhow!(
                    "the server stopped without a shutdown signal"
                )),
                Ok(Err(e)) => Err(anyhow::Error::new(e).context("the server failed")),
                Err(e) => Err(anyhow::Error::new(e).context("the server task failed")),
            }
        }
    }
}

/// The 2.11 shutdown after the signal: flips the watch (axum stops accepting and drains, SSE
/// streams and job loops end), then waits for the server task and every job loop for at most
/// `grace`. At the deadline it logs `drain_deadline` and stops waiting (05 10.2: "continue
/// anyway"). Aborting the serve task and the job loops cancels nothing that runs on a task of
/// its own: axum serves each connection on its own task and `jobs::run_logged` runs each job
/// run on its own task, so a request or a job run that is still busy goes on in the
/// background, and `Db::close` then waits for the database statement it is running (for
/// example the `VACUUM INTO` of the daily backup) before the process exits. A write
/// transaction is atomic either way: it commits, or SQLite rolls it back at the next start.
/// The hard limit on the exit is the service manager's stop timeout (systemd
/// `TimeoutStopSec`, README).
async fn stop(
    shutdown_tx: &watch::Sender<bool>,
    mut server: Option<&mut tokio::task::JoinHandle<std::io::Result<()>>>,
    jobs: &mut JoinSet<()>,
    grace: Duration,
) {
    let _ = shutdown_tx.send(true);
    let drained = tokio::time::timeout(grace, async {
        if let Some(server) = server.as_deref_mut() {
            match server.await {
                Ok(Ok(())) => tracing::info!(event = "drained", "server drained"),
                Ok(Err(e)) => tracing::error!(event = "drain_failed", error = %e, "server error while draining"),
                Err(e) => tracing::error!(event = "drain_failed", error = %e, "server task failed while draining"),
            }
        }
        while let Some(joined) = jobs.join_next().await {
            if let Err(e) = joined
                && e.is_panic()
            {
                tracing::error!(event = "job_loop_panicked", "a job loop panicked");
            }
        }
    })
    .await;
    if drained.is_err() {
        tracing::warn!(
            event = "drain_deadline",
            grace_secs = grace.as_secs(),
            "drain deadline reached; stopping the rest"
        );
        if let Some(server) = server {
            server.abort();
        }
        jobs.abort_all();
    }
}

/// `pos_core::seed::ensure_seed` with the 2.11 outcomes: demo data without `POS_DEMO` is a
/// [`Refusal`]; an empty database outside demo mode logs the `init` hint and serves; in demo
/// mode the embedded photos are attached. Returns the demo table links (3.9.1): those of the
/// fresh seed on the first start, and on every later start `pos_core::seed::demo_table_urls`
/// (each active demo table with its current token; empty outside demo mode). A failed read
/// of those links is logged and leaves the list empty: the server still starts.
async fn seed_database(state: &AppState) -> anyhow::Result<Vec<(i64, String)>> {
    let outcome = seed::ensure_seed(state)
        .await
        .map_err(|e| anyhow::anyhow!("seed failed: {e}"))?;
    let links = match outcome {
        SeedOutcome::DemoDataWithoutDemo => {
            tracing::error!(event = "demo_data_refused", "{}", seed::DEMO_DATA_REFUSED);
            return Err(Refusal(seed::DEMO_DATA_REFUSED.to_owned()).into());
        }
        SeedOutcome::NeedsInit => {
            tracing::warn!(
                event = "needs_init",
                "Database kosong. Jalankan `pesan-mandiri init` untuk membuat outlet dan akun pemilik."
            );
            Vec::new()
        }
        SeedOutcome::Demo { table_urls } => {
            tracing::info!(
                event = "demo_seeded",
                tables = table_urls.len(),
                "demo outlet seeded"
            );
            table_urls
        }
        SeedOutcome::AlreadySeeded => match seed::demo_table_urls(state).await {
            Ok(links) => links,
            Err(e) => {
                tracing::warn!(event = "demo_links_unavailable", error = %e, "demo table links skipped");
                Vec::new()
            }
        },
    };
    if state.config.demo {
        match seed_assets::attach(state).await {
            Ok(0) => {}
            Ok(n) => tracing::info!(event = "demo_photos", attached = n, "demo photos attached"),
            Err(e) => {
                tracing::warn!(event = "demo_photos_skipped", error = %e, "demo photos skipped")
            }
        }
    }
    Ok(links)
}

/// The local links of the demo (3.9.1, 12.8), on every demo start: each table's QR link with
/// Meja 5 first (demo mode only, 3.9.1; the Meja page instead when the demo has no active
/// table), the counter menu, the staff login, Kasir, Antrean, Admin and the TV. PINs, the
/// pepper and other secrets are never logged; the demo PINs are printed on the demo login
/// page instead (3.9.1).
fn log_demo_links(state: &AppState, table_links: &[(i64, String)]) {
    let base = state.config.public_base_url.as_str();
    let slug = seed::DEMO_OUTLET_SLUG;
    if let Some((_, url)) = table_links.iter().find(|(n, _)| *n == 5) {
        tracing::info!(event = "demo_link", label = "Pelanggan Meja 5 (QR meja)", url = %url, "demo link");
    }
    for (number, url) in table_links.iter().filter(|(n, _)| *n != 5) {
        tracing::info!(event = "demo_link", label = "QR meja", table = number, url = %url, "demo link");
    }
    if table_links.is_empty() {
        tracing::info!(
            event = "demo_link",
            label = "QR meja (Admin, menu Meja)",
            url = %format!("{base}/staff/meja"),
            "demo link"
        );
    }
    let links = [
        ("Pelanggan di konter (bungkus)", format!("{base}/o/{slug}")),
        (
            "Masuk staf (PIN demo tertera di halaman ini)",
            format!("{base}/staff/login"),
        ),
        ("Kasir", format!("{base}/staff/kasir")),
        ("Antrean dapur", format!("{base}/staff/antrean")),
        ("Admin", format!("{base}/staff/menu")),
        ("Layar antrean TV", format!("{base}/tv/{slug}")),
    ];
    for (label, url) in links {
        tracing::info!(event = "demo_link", label, url = %url, "demo link");
    }
}

/// JSON lines to stdout ([`json_subscriber`]). An invalid `POS_LOG` falls back to `info` with a
/// warning. A second call (tests) keeps the first subscriber.
fn init_logging(filter: &str) {
    let (env_filter, invalid) = match EnvFilter::try_new(filter) {
        Ok(f) => (f, false),
        Err(_) => (EnvFilter::new("info"), true),
    };
    let installed = json_subscriber(env_filter, std::io::stdout)
        .try_init()
        .is_ok();
    if installed && invalid {
        tracing::warn!(
            event = "config_warning",
            "POS_LOG is not a valid filter; using info"
        );
    }
}

/// The 2.12 subscriber (proven P1): one JSON object per line, the event's fields at the top
/// level (`flatten_event(true)`), the current span under `span` on every event (the request
/// span of the 2.10 pipeline: method, route template, request id, client address, and
/// `outlet_id` and `staff_id` once recorded), no span list. The writer is a parameter so a
/// test can read what the binary would print.
pub(crate) fn json_subscriber<W>(
    filter: EnvFilter,
    writer: W,
) -> impl tracing::Subscriber + Send + Sync + 'static
where
    W: for<'w> tracing_subscriber::fmt::MakeWriter<'w> + Send + Sync + 'static,
{
    tracing_subscriber::fmt()
        .json()
        .flatten_event(true)
        .with_current_span(true)
        .with_span_list(false)
        .with_env_filter(filter)
        .with_writer(writer)
        .finish()
}

/// Creates the database directory and the upload directory with mode 0700 and an empty
/// database file with mode 0600 when missing, so SQLite creates `-wal` and `-shm` with the
/// file's mode (BUILD_SPEC 2.7, 2.9, 06 SEC-74). Runs before `Db::connect`.
fn prepare_paths(config: &Config) -> anyhow::Result<()> {
    if let Some(path) = config.database_path() {
        prepare_database_file(&path)?;
    }
    private_dir(&config.upload_dir)
        .context("POS_UPLOAD_DIR: cannot create the upload directory with mode 0700")
}

/// The 2.9 file modes of the database alone (server and CLI): directory 0700, file 0600.
pub(crate) fn prepare_database_file(path: &Path) -> anyhow::Result<()> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        private_dir(dir).context(
            "POS_DATABASE_URL: the database directory must be creatable and private (mode 0700) for this user",
        )?;
    }
    private_file(path).context("POS_DATABASE_URL: cannot create the database file with mode 0600")
}

#[cfg(unix)]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn private_dir(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)
}

/// Creates `path` with mode 0600 when it does not exist; an existing file is left as it is
/// (its mode is the operator's, `stat` in 13.4 checks it).
fn private_file(path: &Path) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    match options.open(path) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// SIGINT (Ctrl+C) and SIGTERM, installed at the start of [`run`] so a signal that arrives
/// during startup is kept and handled once the server is up (graceful-shutdown skill: register
/// early). A second signal during the drain changes nothing: the grace deadline bounds it.
struct Signals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
}

impl Signals {
    #[cfg(unix)]
    fn install() -> std::io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    #[cfg(not(unix))]
    fn install() -> std::io::Result<Self> {
        Ok(Self {})
    }

    #[cfg(unix)]
    async fn wait(&mut self) {
        tokio::select! {
            _ = self.interrupt.recv() => {}
            _ = self.terminate.recv() => {}
        }
    }

    #[cfg(not(unix))]
    async fn wait(&mut self) {
        if tokio::signal::ctrl_c().await.is_err() {
            never().await;
        }
    }
}

/// A future that never completes (a signal source that cannot be installed never fires).
pub(crate) async fn never() {
    std::future::pending().await
}
