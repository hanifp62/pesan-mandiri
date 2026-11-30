#![forbid(unsafe_code)]
//! `pesan-mandiri` (BUILD_SPEC 2.2, 2.11): parses the command line, loads `.env` only when
//! `POS_ENV=development` (06 SEC-70), then either runs the server (`pesan-mandiri` or `serve`:
//! the configuration is read fail closed, 2.7, and `pos_server::run` follows the 2.11 order) or
//! a maintenance command of `pos_server::cli` (`init`, `staff reset-pin`, `audit verify`).
//!
//! Exit codes: 0 after a clean shutdown; 2 for a usage error or a fail-closed configuration
//! refusal, with a message that names the variable (06 SEC-70), demo data without `POS_DEMO`
//! included; 1 for any other startup failure; the CLI codes of 2.11 for the subcommands.

use std::process::ExitCode;

use pos_server::Refusal;
use pos_server::cli::{self, Command};

#[tokio::main]
async fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let command = match cli::parse(&args) {
        Ok(command) => command,
        Err(e) => {
            cli::report_error(&format!("{e}\n\n{}", cli::USAGE));
            return ExitCode::from(2);
        }
    };
    if std::env::var("POS_ENV").is_ok_and(|v| v.trim() == "development") {
        // A missing .env is fine; the environment then supplies everything.
        let _ = dotenvy::dotenv();
    }
    match command {
        Command::Serve => serve().await,
        Command::Subcommand(subcommand) => cli::execute(subcommand).await,
    }
}

async fn serve() -> ExitCode {
    let config = match pos_core::Config::from_env() {
        Ok(config) => config,
        Err(e) => {
            cli::report_error(&format!("konfigurasi ditolak: {e}"));
            return ExitCode::from(2);
        }
    };
    install_panic_hook();
    match pos_server::run(config).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) if e.downcast_ref::<Refusal>().is_some() => {
            cli::report_error(&format!("konfigurasi ditolak: {e}"));
            ExitCode::from(2)
        }
        Err(e) => {
            cli::report_error(&format!("{e:#}"));
            ExitCode::FAILURE
        }
    }
}

/// A panic is logged as one JSON line with its location only: the payload can hold request
/// data, which 06 SEC-77 keeps out of the logs (the response is the generic 500 of the
/// `CatchPanicLayer`). Before logging exists the location goes to stderr.
fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| {
        let location = info
            .location()
            .map(|l| format!("{}:{}", l.file(), l.line()))
            .unwrap_or_default();
        if tracing::dispatcher::has_been_set() {
            tracing::error!(event = "panic", location = %location, "panic (payload not logged)");
        } else {
            cli::report_error(&format!("panic at {location}"));
        }
    }));
}
