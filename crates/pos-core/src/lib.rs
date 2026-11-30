#![forbid(unsafe_code)]
//! Pesan Mandiri core: configuration, state, errors, domain types, the JSON contract,
//! SQLite access (repositories), services, payments, realtime, auth, idempotency, rate
//! limiting, codes and the test harness. Web crates depend on this crate and `pos-ui` only;
//! every rule and every SQL statement lives here (05 2.5, 3.1).

pub mod api;
pub mod auth;
pub mod cli;
pub mod codes;
pub mod config;
pub mod db;
pub mod domain;
pub mod error;
pub mod http;
pub mod jobs;
pub mod login_guard;
pub mod money;
pub mod payments;
pub mod ratelimit;
pub mod realtime;
pub mod repo;
pub mod seed;
pub mod services;
pub mod speech;
pub mod state;
pub mod text;
pub mod time;
pub mod upload;

#[cfg(any(test, feature = "test-util"))]
pub mod testing;

pub use api::*;
pub use config::Config;
pub use db::Db;
pub use domain::*;
pub use error::{AppError, ErrorCode, FieldError};
pub use state::{AppState, Clock};
