#![cfg(test)]
//! pos-server tests of BUILD_SPEC 12.8 and 8.C, one test binary:
//!
//! - in process (`pos_server::app` over `pos_core::testing::TestApp`, every request through the
//!   2.10 pipeline): headers per surface with the exact 8.G strings, the CSRF matrix, Host 421,
//!   body limits, uploads, the PWA files and their precache list, `/_test/*` gating, the
//!   full demo flow through the HTTP API and the README labels against the settings page;
//! - against the real binary (`CARGO_BIN_EXE_pesan-mandiri`, fresh data directory, ephemeral
//!   port): the startup fail-closed matrix, graceful shutdown ending an open SSE stream, the
//!   CLI, the asset version across restarts and the JSON logs.

mod binary;
mod cli;
mod common;
mod flow;
mod hooks;
mod pipeline;
#[path = "../common/png.rs"]
mod png;
mod readme;
mod shutdown;
mod startup;
