#![cfg(test)]
//! The 2.11 CLI against the real binary: `init` once (with the one-time PIN and pepper), the
//! server accepting that PIN with that pepper, `staff reset-pin --owner` from stdin, `audit
//! verify`, and the refusals with their exit codes.

use std::path::Path;
use std::time::Duration;

use serde_json::json;

use crate::common::{Finished, Server, binary, client, data_env, run_to_end};

const PEPPER: &str = "0123456789abcdef0123456789abcdef-pepper";

fn cli(dir: &Path, extra: &[(&'static str, &str)], args: &[&str], stdin: Option<&str>) -> Finished {
    let mut env = data_env(dir);
    for (k, v) in extra {
        env.push((*k, (*v).to_owned()));
    }
    let mut cmd = binary(dir, &env);
    cmd.args(args);
    run_to_end(cmd, stdin, Duration::from_secs(60))
}

/// The value after `prefix` on the stdout line that starts with it.
fn line_value<'a>(stdout: &'a str, prefix: &str) -> Option<&'a str> {
    stdout
        .lines()
        .find_map(|l| l.strip_prefix(prefix))
        .map(str::trim)
}

async fn login(http: &reqwest::Client, server: &Server, pin: &str) -> u16 {
    http.post(format!("{}/api/staff/login", server.base()))
        .header("host", "pos.example")
        .header("origin", "https://pos.example")
        .header("content-type", "application/json")
        .body(json!({"staff_code": "PEMILIK", "pin": pin}).to_string())
        .send()
        .await
        .unwrap()
        .status()
        .as_u16()
}

fn production_server(dir: tempfile::TempDir, pepper: &str) -> Server {
    Server::start_in(
        dir,
        &[
            ("POS_PUBLIC_BASE_URL", "https://pos.example"),
            ("POS_PIN_PEPPER", pepper),
            ("POS_DATA_LOCATION", "Indonesia (Jakarta)"),
        ],
    )
}

#[tokio::test]
async fn init_once_then_the_server_accepts_the_pin_and_reset_pin_replaces_it() {
    let http = client();
    let dir = tempfile::tempdir().unwrap();
    let init = [
        "init",
        "--outlet-name",
        "Warung Uji",
        "--outlet-slug",
        "warung-uji",
        "--generate-pin",
    ];
    let out = cli(dir.path(), &[], &init, None);
    assert_eq!(
        out.status.code(),
        Some(0),
        "init: {} {}",
        out.stdout,
        out.stderr
    );
    let pin = line_value(
        &out.stdout,
        "PIN pemilik (hanya ditampilkan sekali ini, catat sekarang):",
    )
    .expect("the generated PIN is printed once")
    .to_owned();
    assert!(
        pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit()),
        "{pin}"
    );
    let pepper = line_value(
        &out.stdout,
        "POS_PIN_PEPPER baru (hanya ditampilkan sekali ini):",
    )
    .expect("a fresh pepper when POS_PIN_PEPPER is unset")
    .to_owned();
    assert_eq!(pepper.len(), 44, "32 random bytes in base64");
    assert!(
        out.stdout
            .contains("Simpan nilai itu sebagai POS_PIN_PEPPER"),
        "{}",
        out.stdout
    );
    assert!(out.stderr.is_empty(), "nothing on stderr: {}", out.stderr);

    let again = cli(dir.path(), &[], &init, None);
    assert_eq!(
        again.status.code(),
        Some(1),
        "an installation exists (06 SEC-72)"
    );
    assert!(
        again.stderr.contains("sudah punya organisasi"),
        "{}",
        again.stderr
    );
    assert!(
        !again.stdout.contains("PIN pemilik"),
        "no second one-time value"
    );

    let verify = cli(dir.path(), &[], &["audit", "verify"], None);
    assert_eq!(verify.status.code(), Some(0));
    assert_eq!(verify.stdout.trim(), "OK 1 rows", "staff.created");

    let mut server = production_server(dir, &pepper);
    server.wait_healthy(&http).await;
    assert_eq!(
        login(&http, &server, &pin).await,
        200,
        "the CLI and the server hash with the same pepper bytes"
    );
    let dir = server.stop_keep_dir().await;

    let mismatch = cli(
        dir.path(),
        &[("POS_PIN_PEPPER", &pepper)],
        &["staff", "reset-pin", "--owner", "--code", "PEMILIK"],
        Some("582014\n582015\n"),
    );
    assert_eq!(mismatch.status.code(), Some(2));
    assert!(
        mismatch.stderr.contains("PIN tidak sama"),
        "{}",
        mismatch.stderr
    );
    let weak = cli(
        dir.path(),
        &[("POS_PIN_PEPPER", &pepper)],
        &["staff", "reset-pin", "--owner", "--code", "PEMILIK"],
        Some("123456\n123456\n"),
    );
    assert_eq!(
        weak.status.code(),
        Some(2),
        "a weak PIN is refused: {}",
        weak.stderr
    );
    let unknown = cli(
        dir.path(),
        &[("POS_PIN_PEPPER", &pepper)],
        &["staff", "reset-pin", "--owner", "--code", "BUKAN"],
        Some("582014\n582014\n"),
    );
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        unknown.stderr.contains("Tidak ada pemilik"),
        "{}",
        unknown.stderr
    );
    let no_pepper = cli(
        dir.path(),
        &[],
        &["staff", "reset-pin", "--owner", "--code", "PEMILIK"],
        Some("582014\n582014\n"),
    );
    assert_eq!(
        no_pepper.status.code(),
        Some(2),
        "production needs the server's pepper"
    );
    assert!(
        no_pepper.stderr.contains("POS_PIN_PEPPER"),
        "{}",
        no_pepper.stderr
    );
    let reset = cli(
        dir.path(),
        &[("POS_PIN_PEPPER", &pepper)],
        &["staff", "reset-pin", "--owner", "--code", "PEMILIK"],
        Some("582014\n582014\n"),
    );
    assert_eq!(
        reset.status.code(),
        Some(0),
        "{} {}",
        reset.stdout,
        reset.stderr
    );
    assert!(reset.stdout.contains("sudah diganti"), "{}", reset.stdout);
    assert!(
        !reset.stdout.contains("582014"),
        "the PIN is never printed back"
    );

    let mut server = production_server(dir, &pepper);
    server.wait_healthy(&http).await;
    assert_ne!(
        login(&http, &server, &pin).await,
        200,
        "the old PIN no longer works"
    );
    assert_eq!(
        login(&http, &server, "582014").await,
        200,
        "the new PIN works"
    );
    let dir = server.stop_keep_dir().await;
    let verify = cli(dir.path(), &[], &["audit", "verify"], None);
    assert_eq!(verify.status.code(), Some(0), "{}", verify.stderr);
    assert!(
        verify.stdout.starts_with("OK "),
        "the chain still verifies: {}",
        verify.stdout
    );
}

#[test]
fn init_with_a_given_pin_prints_no_secret_and_refuses_bad_input() {
    let dir = tempfile::tempdir().unwrap();
    let weak = cli(
        dir.path(),
        &[("POS_ENV", "development")],
        &[
            "init",
            "--outlet-name",
            "Warung Uji",
            "--outlet-slug",
            "warung-uji",
        ],
        Some("111111\n111111\n"),
    );
    assert_eq!(weak.status.code(), Some(2), "a weak PIN: {}", weak.stderr);
    let slug = cli(
        dir.path(),
        &[("POS_ENV", "development")],
        &[
            "init",
            "--outlet-name",
            "Warung Uji",
            "--outlet-slug",
            "Warung Uji",
        ],
        Some("482913\n482913\n"),
    );
    assert_eq!(
        slug.status.code(),
        Some(2),
        "an invalid slug: {}",
        slug.stderr
    );
    let empty_stdin = cli(
        dir.path(),
        &[("POS_ENV", "development")],
        &[
            "init",
            "--outlet-name",
            "Warung Uji",
            "--outlet-slug",
            "warung-uji",
        ],
        Some(""),
    );
    assert_eq!(empty_stdin.status.code(), Some(2), "no PIN on stdin");
    let ok = cli(
        dir.path(),
        &[("POS_ENV", "development"), ("POS_PIN_PEPPER", PEPPER)],
        &[
            "init",
            "--outlet-name",
            "Warung Uji",
            "--outlet-slug",
            "warung-uji",
        ],
        Some("482913\n482913\n"),
    );
    assert_eq!(ok.status.code(), Some(0), "{} {}", ok.stdout, ok.stderr);
    assert!(
        ok.stdout.contains("warung-uji") && ok.stdout.contains("PEMILIK"),
        "{}",
        ok.stdout
    );
    for secret in ["482913", PEPPER, "POS_PIN_PEPPER baru"] {
        assert!(
            !ok.stdout.contains(secret) && !ok.stderr.contains(secret),
            "{secret} not printed"
        );
    }
}

/// 2.11 and 2.9: a subcommand prepares the database directory (0700) and file (0600) on
/// `CliConfig::database_path` before `Db::connect`, so the first command on a new host never
/// leaves a world-readable database.
#[cfg(unix)]
#[test]
fn a_subcommand_creates_the_database_with_the_2_9_modes() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let verify = cli(dir.path(), &[], &["audit", "verify"], None);
    assert_eq!(verify.status.code(), Some(0), "{}", verify.stderr);
    assert_eq!(verify.stdout.trim(), "OK 0 rows", "an empty audit log");
    let data = dir.path().join("data");
    let mode = |p: &Path| {
        std::fs::metadata(p)
            .map(|m| m.permissions().mode() & 0o777)
            .ok()
    };
    assert_eq!(mode(&data), Some(0o700), "database directory");
    assert_eq!(mode(&data.join("pos.db")), Some(0o600), "database file");
}
