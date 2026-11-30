#![cfg(test)]
//! The startup fail-closed matrix of BUILD_SPEC 2.7 (06 SEC-70) against the real binary: every
//! refusal exits with code 2 before anything listens, and its message names the variable.

use std::time::Duration;

use crate::common::{binary, data_env, run_to_end};

const PEPPER: &str = "0123456789abcdef0123456789abcdef-pepper";

/// One variable set (`Some`) or removed (`None`).
type Change<'a> = (&'static str, Option<&'a str>);
/// One row of the matrix: what, the changes to the valid production set, the variable named.
type Case = (&'static str, Vec<Change<'static>>, &'static str);

/// A production configuration that would start (the matrix breaks one rule at a time).
fn production(dir: &std::path::Path) -> Vec<(&'static str, String)> {
    let mut env = data_env(dir);
    env.extend([
        ("POS_PUBLIC_BASE_URL", "https://pos.example".to_owned()),
        ("POS_PIN_PEPPER", PEPPER.to_owned()),
        ("POS_DATA_LOCATION", "Indonesia (Jakarta)".to_owned()),
        ("POS_BIND", "127.0.0.1:0".to_owned()),
    ]);
    env
}

fn with(
    mut env: Vec<(&'static str, String)>,
    changes: &[Change<'_>],
) -> Vec<(&'static str, String)> {
    for (key, value) in changes {
        env.retain(|(k, _)| k != key);
        if let Some(v) = value {
            env.push((key, (*v).to_owned()));
        }
    }
    env
}

fn assert_refused(
    what: &str,
    env: &[(&'static str, String)],
    dir: &std::path::Path,
    variable: &str,
) {
    let out = run_to_end(binary(dir, env), None, Duration::from_secs(30));
    assert_eq!(
        out.status.code(),
        Some(2),
        "{what}: exit 2, stderr {:?}, stdout {:?}",
        out.stderr,
        out.stdout
    );
    assert!(
        out.stderr.contains(variable),
        "{what}: the message names {variable}: {:?}",
        out.stderr
    );
    assert!(
        out.stderr.contains("konfigurasi ditolak"),
        "{what}: {:?}",
        out.stderr
    );
    assert!(
        !out.stderr.contains(PEPPER),
        "{what}: no secret in the message"
    );
    assert!(
        !out.stdout.contains("\"listening\""),
        "{what}: refused before binding: {}",
        out.stdout
    );
}

#[test]
fn every_2_7_refusal_exits_2_and_names_its_variable() {
    let dir = tempfile::tempdir().unwrap();
    let base = production(dir.path());
    let db_dir = dir.path().join("data").display().to_string();
    let cases: Vec<Case> = vec![
        (
            "production without a base URL",
            vec![("POS_PUBLIC_BASE_URL", None)],
            "POS_PUBLIC_BASE_URL",
        ),
        (
            "production over plain http",
            vec![("POS_PUBLIC_BASE_URL", Some("http://pos.example"))],
            "POS_PUBLIC_BASE_URL",
        ),
        (
            "a base URL with a path",
            vec![("POS_PUBLIC_BASE_URL", Some("https://pos.example/app"))],
            "POS_PUBLIC_BASE_URL",
        ),
        (
            "insecure cookies in production",
            vec![("POS_COOKIE_SECURE", Some("false"))],
            "POS_COOKIE_SECURE",
        ),
        (
            "production without a pepper",
            vec![("POS_PIN_PEPPER", None)],
            "POS_PIN_PEPPER",
        ),
        (
            "a short pepper",
            vec![("POS_PIN_PEPPER", Some("short-pepper"))],
            "POS_PIN_PEPPER",
        ),
        (
            "production without a data location",
            vec![("POS_DATA_LOCATION", None)],
            "POS_DATA_LOCATION",
        ),
        (
            "demo with Midtrans",
            vec![
                ("POS_DEMO", Some("true")),
                ("POS_PAYMENT_MODE", Some("midtrans")),
                ("MIDTRANS_SERVER_KEY", Some("SB-Mid-server-TESTKEY")),
            ],
            "POS_DEMO",
        ),
        (
            "a sandbox key with MIDTRANS_IS_PRODUCTION",
            vec![
                ("POS_PAYMENT_MODE", Some("midtrans")),
                ("MIDTRANS_SERVER_KEY", Some("SB-Mid-server-TESTKEY")),
                ("MIDTRANS_IS_PRODUCTION", Some("true")),
            ],
            "MIDTRANS_SERVER_KEY",
        ),
        (
            "Midtrans without a key",
            vec![("POS_PAYMENT_MODE", Some("midtrans"))],
            "MIDTRANS_SERVER_KEY",
        ),
        (
            "the gateway override outside test",
            vec![("MIDTRANS_BASE_URL_OVERRIDE", Some("http://127.0.0.1:9999"))],
            "MIDTRANS_BASE_URL_OVERRIDE",
        ),
        (
            "test fixtures in production",
            vec![("POS_TEST_FIXTURES", Some("true"))],
            "POS_TEST_FIXTURES",
        ),
        (
            "test fixtures in development",
            vec![
                ("POS_ENV", Some("development")),
                ("POS_TEST_FIXTURES", Some("true")),
            ],
            "POS_TEST_FIXTURES",
        ),
        (
            "an unknown POS_ENV",
            vec![("POS_ENV", Some("staging"))],
            "POS_ENV",
        ),
        (
            "an in-memory database",
            vec![("POS_DATABASE_URL", Some("sqlite::memory:"))],
            "POS_DATABASE_URL",
        ),
        (
            "an unknown payment mode",
            vec![("POS_PAYMENT_MODE", Some("cash-only"))],
            "POS_PAYMENT_MODE",
        ),
        (
            "a bind address without a port",
            vec![("POS_BIND", Some("localhost"))],
            "POS_BIND",
        ),
        (
            "a read pool of 0",
            vec![("POS_READ_POOL_SIZE", Some("0"))],
            "POS_READ_POOL_SIZE",
        ),
        (
            "a grace of 61 s",
            vec![("POS_SHUTDOWN_GRACE_SECS", Some("61"))],
            "POS_SHUTDOWN_GRACE_SECS",
        ),
    ];
    for (what, changes, variable) in cases {
        assert_refused(what, &with(base.clone(), &changes), dir.path(), variable);
    }
    let upload_is_db_dir = with(base.clone(), &[("POS_UPLOAD_DIR", Some(db_dir.as_str()))]);
    assert_refused(
        "uploads in the database directory",
        &upload_is_db_dir,
        dir.path(),
        "POS_UPLOAD_DIR",
    );
    let parent = dir.path().display().to_string();
    let upload_contains_db = with(base, &[("POS_UPLOAD_DIR", Some(parent.as_str()))]);
    assert_refused(
        "uploads above the database directory",
        &upload_contains_db,
        dir.path(),
        "POS_UPLOAD_DIR",
    );
    assert!(
        !dir.path().join("data").join("pos.db").exists(),
        "a refused start creates no database"
    );
}

#[test]
fn usage_errors_exit_2_and_help_exits_0() {
    let dir = tempfile::tempdir().unwrap();
    let mut cmd = binary(dir.path(), &[]);
    cmd.arg("frobnicate");
    let out = run_to_end(cmd, None, Duration::from_secs(20));
    assert_eq!(out.status.code(), Some(2));
    assert!(
        out.stderr.contains("Perintah tidak dikenal") && out.stderr.contains("Pemakaian"),
        "{}",
        out.stderr
    );
    let mut cmd = binary(dir.path(), &[]);
    cmd.args(["serve", "--now"]);
    assert_eq!(
        run_to_end(cmd, None, Duration::from_secs(20)).status.code(),
        Some(2)
    );
    let mut cmd = binary(dir.path(), &[]);
    cmd.arg("help");
    let out = run_to_end(cmd, None, Duration::from_secs(20));
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stdout.contains("pesan-mandiri init"), "{}", out.stdout);
}
