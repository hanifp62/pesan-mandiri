//! The 2.11 command line: `pesan-mandiri` (or `serve`) runs the server; `init`, `staff
//! reset-pin --owner` and `audit verify` are maintenance commands that read the configuration
//! with `Config::for_cli` (only `POS_ENV`, `POS_DATABASE_URL` and `POS_PIN_PEPPER`), prepare the
//! database file modes (2.9), run the migrations through `Db::connect` and call `pos_core::cli`
//! or `services::audit_verify`. This module holds no business rule.
//!
//! PINs are read from stdin, never from argv. When stdin is a terminal (`IsTerminal`), echo is
//! switched off with an `stty -echo` child process that inherits stdin and switched back on with
//! `stty echo` afterwards, also on error and on Ctrl+C (BUILD_SPEC 18 A-4: no unsafe code and no
//! extra crate). Prompts and errors go to stderr; stdout carries only the results, including the
//! one-time values of `init` (a generated PIN, a fresh pepper). Exit codes: 0 done, 1
//! (`CliError::exit_code`, database failures, a broken audit chain), 2 (usage, configuration,
//! invalid input), 130 (interrupted).

use std::fmt;
use std::io::{BufRead as _, IsTerminal as _, Write as _};
use std::process::{ExitCode, Stdio};

use pos_core::cli::{CliError, InitPin, InitRequest, cli_init, cli_reset_owner_pin};
use pos_core::codes;
use pos_core::config::{AppEnv, CliConfig, DEV_PIN_PEPPER};
use pos_core::services::audit_verify::{AuditVerify, verify_audit_chain};
use pos_core::{Clock, Config, Db};

/// The command-line help, printed by `help` and after a usage error.
pub const USAGE: &str = "\
Pemakaian:
  pesan-mandiri [serve]
      Menjalankan server (konfigurasi dari variabel POS_*).
  pesan-mandiri init --outlet-name \"<nama>\" --outlet-slug <slug> [--owner-name \"<nama>\"] [--owner-code <KODE>] [--generate-pin]
      Membuat organisasi, outlet, dan akun pemilik di database yang masih kosong.
      PIN pemilik dibaca dua kali dari stdin, atau dibuat otomatis dengan --generate-pin.
  pesan-mandiri staff reset-pin --owner --code <KODE> [--outlet <slug>]
      Mengganti PIN pemilik (PIN baru dibaca dua kali dari stdin) dan mencabut semua sesinya.
  pesan-mandiri audit verify
      Memeriksa rantai hash log audit.";

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `pesan-mandiri` without arguments, or `pesan-mandiri serve`: run the server.
    Serve,
    /// A maintenance command (run with [`execute`]).
    Subcommand(Subcommand),
}

/// The maintenance commands of 2.11.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subcommand {
    /// `help`, `--help` or `-h`: prints [`USAGE`].
    Help,
    /// `init`: the first installation (06 SEC-72).
    Init(InitArgs),
    /// `staff reset-pin --owner`: a new owner PIN (06 SEC-42).
    ResetOwnerPin(ResetArgs),
    /// `audit verify`: the hash chain of the audit log (06 SEC-78).
    AuditVerify,
}

/// The arguments of `init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InitArgs {
    /// `--outlet-name` (required).
    pub outlet_name: String,
    /// `--outlet-slug` (required).
    pub outlet_slug: String,
    /// `--owner-name`, default `Pemilik`.
    pub owner_name: String,
    /// `--owner-code`, default `PEMILIK`.
    pub owner_code: String,
    /// `--generate-pin`: draw the owner PIN and print it once instead of reading stdin.
    pub generate_pin: bool,
}

/// The arguments of `staff reset-pin --owner`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResetArgs {
    /// `--code`: the owner's staff code.
    pub code: String,
    /// `--outlet`: required when owners of several outlets share the code.
    pub outlet: Option<String>,
}

/// A command line that does not parse; the binary prints it with [`USAGE`] and exits 2.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for UsageError {}

fn usage(message: impl Into<String>) -> UsageError {
    UsageError(message.into())
}

/// Parses the arguments after the program name. Flags take their value as the next argument
/// or after `=` (`--outlet-slug=warung`); a flag given twice, an unknown flag or a missing
/// value is a [`UsageError`].
pub fn parse(args: &[String]) -> Result<Command, UsageError> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["serve"] => Ok(Command::Serve),
        ["help" | "--help" | "-h"] => Ok(Command::Subcommand(Subcommand::Help)),
        ["init", rest @ ..] => parse_init(rest).map(|a| Command::Subcommand(Subcommand::Init(a))),
        ["staff", "reset-pin", rest @ ..] => {
            parse_reset(rest).map(|a| Command::Subcommand(Subcommand::ResetOwnerPin(a)))
        }
        ["audit", "verify"] => Ok(Command::Subcommand(Subcommand::AuditVerify)),
        ["serve", ..] => Err(usage("serve tidak menerima argumen.")),
        ["audit", ..] => Err(usage("Perintah audit yang tersedia: audit verify.")),
        ["staff", ..] => Err(usage(
            "Perintah staf yang tersedia: staff reset-pin --owner --code <KODE>.",
        )),
        [other, ..] => Err(usage(format!("Perintah tidak dikenal: {other}."))),
    }
}

/// `(flag, value)` pairs of the flags in `rest`; `valued` flags need a value, `switches` must
/// not have one.
fn parse_flags<'a>(
    rest: &[&'a str],
    valued: &[&'static str],
    switches: &[&'static str],
) -> Result<Vec<(&'static str, Option<&'a str>)>, UsageError> {
    let mut out: Vec<(&'static str, Option<&'a str>)> = Vec::new();
    let mut words = rest.iter().copied();
    while let Some(word) = words.next() {
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) if name.starts_with("--") => (name, Some(value)),
            _ => (word, None),
        };
        let entry = if let Some(flag) = valued.iter().copied().find(|f| *f == name) {
            let value = match inline {
                Some(v) => v,
                None => words
                    .next()
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| usage(format!("{flag} butuh nilai.")))?,
            };
            (flag, Some(value))
        } else if let Some(flag) = switches.iter().copied().find(|f| *f == name) {
            if inline.is_some() {
                return Err(usage(format!("{flag} tidak menerima nilai.")));
            }
            (flag, None)
        } else {
            return Err(usage(format!("Opsi tidak dikenal: {word}.")));
        };
        if out.iter().any(|(f, _)| *f == entry.0) {
            return Err(usage(format!("{} diberikan lebih dari sekali.", entry.0)));
        }
        out.push(entry);
    }
    Ok(out)
}

fn flag_value<'a>(flags: &[(&'static str, Option<&'a str>)], name: &str) -> Option<&'a str> {
    flags.iter().find(|(f, _)| *f == name).and_then(|(_, v)| *v)
}

fn has_flag(flags: &[(&'static str, Option<&str>)], name: &str) -> bool {
    flags.iter().any(|(f, _)| *f == name)
}

fn parse_init(rest: &[&str]) -> Result<InitArgs, UsageError> {
    let flags = parse_flags(
        rest,
        &[
            "--outlet-name",
            "--outlet-slug",
            "--owner-name",
            "--owner-code",
        ],
        &["--generate-pin"],
    )?;
    let required = |name: &str| {
        flag_value(&flags, name)
            .map(str::to_owned)
            .ok_or_else(|| usage(format!("init butuh {name}.")))
    };
    Ok(InitArgs {
        outlet_name: required("--outlet-name")?,
        outlet_slug: required("--outlet-slug")?,
        owner_name: flag_value(&flags, "--owner-name")
            .unwrap_or("Pemilik")
            .to_owned(),
        owner_code: flag_value(&flags, "--owner-code")
            .unwrap_or("PEMILIK")
            .to_owned(),
        generate_pin: has_flag(&flags, "--generate-pin"),
    })
}

fn parse_reset(rest: &[&str]) -> Result<ResetArgs, UsageError> {
    let flags = parse_flags(rest, &["--code", "--outlet"], &["--owner"])?;
    if !has_flag(&flags, "--owner") {
        return Err(usage(
            "Lewat CLI hanya PIN pemilik yang bisa diganti: tambahkan --owner. PIN staf lain diganti dari halaman Staf.",
        ));
    }
    Ok(ResetArgs {
        code: flag_value(&flags, "--code")
            .map(str::to_owned)
            .ok_or_else(|| usage("staff reset-pin butuh --code."))?,
        outlet: flag_value(&flags, "--outlet").map(str::to_owned),
    })
}

/// A failed command: its exit code and the stderr line (none when stdout already said it).
struct Failure {
    code: u8,
    message: Option<String>,
}

impl Failure {
    fn new(code: u8, message: impl Into<String>) -> Self {
        Self {
            code,
            message: Some(message.into()),
        }
    }

    fn quiet(code: u8) -> Self {
        Self {
            code,
            message: None,
        }
    }
}

impl From<CliError> for Failure {
    fn from(e: CliError) -> Self {
        let code = u8::try_from(e.exit_code()).unwrap_or(1);
        let message = match &e {
            CliError::AlreadyInitialized => {
                "Database ini sudah punya organisasi; init hanya untuk database kosong.".to_owned()
            }
            CliError::OwnerNotFound => "Tidak ada pemilik dengan kode staf itu.".to_owned(),
            CliError::AmbiguousOwner => {
                "Kode staf itu dipakai pemilik di beberapa outlet: tambahkan --outlet <slug>."
                    .to_owned()
            }
            CliError::Invalid(field) => field.clone(),
            CliError::Db(_) => format!("Database gagal: {e}"),
        };
        Self::new(code, message)
    }
}

/// Runs a maintenance command and returns the process exit code (2.11).
pub async fn execute(command: Subcommand) -> ExitCode {
    let result = match command {
        Subcommand::Help => print_out(USAGE),
        Subcommand::Init(args) => init(args).await,
        Subcommand::ResetOwnerPin(args) => reset_owner_pin(args).await,
        Subcommand::AuditVerify => audit_verify().await,
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            if let Some(message) = &failure.message {
                report_error(message);
            }
            ExitCode::from(failure.code)
        }
    }
}

/// Writes `pesan-mandiri: <message>` to stderr: configuration refusals (before logging exists,
/// 2.11 order) and CLI errors. The messages carry no secret.
pub fn report_error(message: &str) {
    let mut err = std::io::stderr().lock();
    let _ = writeln!(err, "pesan-mandiri: {message}");
}

fn print_out(text: &str) -> Result<(), Failure> {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{text}")
        .and_then(|()| out.flush())
        .map_err(|e| Failure::new(1, format!("Gagal menulis ke stdout: {e}")))
}

fn cli_config() -> Result<CliConfig, Failure> {
    Config::for_cli(|k| std::env::var(k).ok())
        .map_err(|e| Failure::new(2, format!("konfigurasi ditolak: {e}")))
}

/// The 2.9 file modes (on `CliConfig::database_path`, read exactly like the server's
/// `Config::database_path`), then `Db::connect` (migrations) with one reader.
async fn open(cfg: &CliConfig) -> Result<Db, Failure> {
    if let Some(path) = cfg.database_path() {
        crate::prepare_database_file(&path).map_err(|e| Failure::new(1, format!("{e:#}")))?;
    }
    Db::connect(&cfg.database_url, 1).await.map_err(|e| {
        Failure::new(
            1,
            format!("POS_DATABASE_URL: database tidak bisa dibuka: {e}"),
        )
    })
}

async fn init(args: InitArgs) -> Result<(), Failure> {
    let cfg = cli_config()?;
    let (pepper, fresh_pepper) = match &cfg.pin_pepper {
        Some(p) => (p.expose().to_owned(), false),
        None => (
            codes::new_pepper()
                .map_err(|e| Failure::new(1, format!("Pepper tidak bisa dibuat: {e}")))?,
            true,
        ),
    };
    let pin = if args.generate_pin {
        InitPin::Generate
    } else {
        InitPin::Given(read_new_pin().await?)
    };
    let db = open(&cfg).await?;
    let outcome = cli_init(
        &db,
        pepper.as_bytes(),
        InitRequest {
            outlet_name: args.outlet_name,
            outlet_slug: args.outlet_slug.clone(),
            owner_name: args.owner_name,
            owner_code: args.owner_code,
            pin,
        },
        Clock::System.now_ms(),
    )
    .await;
    db.close().await;
    let outcome = outcome?;
    let mut lines = vec![format!(
        "Instalasi dibuat: outlet {}, kode staf pemilik {}.",
        args.outlet_slug, outcome.owner_code
    )];
    if let Some(pin) = &outcome.generated_pin {
        lines.push(format!(
            "PIN pemilik (hanya ditampilkan sekali ini, catat sekarang): {pin}"
        ));
    }
    if fresh_pepper {
        lines.push(format!(
            "POS_PIN_PEPPER baru (hanya ditampilkan sekali ini): {pepper}"
        ));
        lines.push(
            "Simpan nilai itu sebagai POS_PIN_PEPPER sebelum menjalankan server. Tanpa nilai yang sama, PIN pemilik tidak bisa dipakai masuk."
                .to_owned(),
        );
    }
    print_out(&lines.join("\n"))
}

async fn reset_owner_pin(args: ResetArgs) -> Result<(), Failure> {
    let cfg = cli_config()?;
    let pepper = match &cfg.pin_pepper {
        Some(p) => p.expose().to_owned(),
        None if cfg.env != AppEnv::Production => DEV_PIN_PEPPER.to_owned(),
        None => {
            return Err(Failure::new(
                2,
                "konfigurasi ditolak: POS_PIN_PEPPER: wajib di production (nilai yang sama dengan server).",
            ));
        }
    };
    let pin = read_new_pin().await?;
    let db = open(&cfg).await?;
    let result = cli_reset_owner_pin(
        &db,
        pepper.as_bytes(),
        &args.code,
        args.outlet.as_deref(),
        &pin,
        Clock::System.now_ms(),
    )
    .await;
    db.close().await;
    result?;
    print_out(&format!(
        "PIN pemilik {} sudah diganti. Semua sesi dan perangkat yang dikenal untuk akun ini dicabut.",
        args.code.to_ascii_uppercase()
    ))
}

async fn audit_verify() -> Result<(), Failure> {
    let cfg = cli_config()?;
    let db = open(&cfg).await?;
    let result = verify_audit_chain(&db).await;
    db.close().await;
    match result {
        Ok(AuditVerify::Ok { rows }) => print_out(&format!("OK {rows} rows")),
        Ok(AuditVerify::Broken { id }) => {
            print_out(&format!("BROKEN {id}"))?;
            Err(Failure::quiet(1))
        }
        Err(e) => Err(Failure::new(1, format!("audit verify gagal: {e}"))),
    }
}

/// The new PIN, entered twice. A mismatch changes nothing (exit 2); the PIN rules themselves
/// are checked by pos-core (`auth::validate_new_pin`).
async fn read_new_pin() -> Result<String, Failure> {
    let first = read_secret("PIN pemilik baru (6 angka): ").await?;
    let second = read_secret("Ulangi PIN pemilik baru: ").await?;
    if first == second {
        Ok(first)
    } else {
        Err(Failure::new(2, "PIN tidak sama. Tidak ada yang diubah."))
    }
}

/// One line of stdin without echo on a terminal. The line is read on a plain thread, so a
/// Ctrl+C can restore the echo and end the command while the read still waits.
async fn read_secret(prompt: &str) -> Result<String, Failure> {
    let tty = std::io::stdin().is_terminal();
    if tty {
        let mut err = std::io::stderr().lock();
        let _ = write!(err, "{prompt}");
        let _ = err.flush();
    }
    let echo = tty.then(EchoOff::new);
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let mut line = String::new();
        let read = std::io::stdin()
            .lock()
            .read_line(&mut line)
            .map(|n| (n, line));
        let _ = tx.send(read);
    });
    let interrupted = async {
        if tokio::signal::ctrl_c().await.is_err() {
            // no SIGINT handler: wait for the line only
            crate::never().await;
        }
    };
    let read = tokio::select! {
        read = rx => Some(read),
        () = interrupted => None,
    };
    drop(echo);
    if tty {
        let _ = writeln!(std::io::stderr().lock());
    }
    match read {
        None => Err(Failure::new(130, "Dibatalkan. Tidak ada yang diubah.")),
        Some(Ok(Ok((n, line)))) if n > 0 => Ok(line.trim().to_owned()),
        Some(_) => Err(Failure::new(
            2,
            "PIN tidak terbaca dari stdin. Tidak ada yang diubah.",
        )),
    }
}

/// Echo off for the lifetime of the value (`stty -echo`, then `stty echo` on drop, which also
/// runs on every error path).
struct EchoOff {
    restore: bool,
}

impl EchoOff {
    fn new() -> Self {
        let off = stty("-echo");
        if !off {
            report_error("stty tidak bisa menyembunyikan input; PIN akan terlihat saat diketik.");
        }
        Self { restore: off }
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        if self.restore && !stty("echo") {
            report_error("stty echo gagal; jalankan `stty echo` untuk menampilkan input lagi.");
        }
    }
}

/// Runs `stty <arg>` on the inherited stdin (the terminal).
fn stty(arg: &str) -> bool {
    std::process::Command::new("stty")
        .arg(arg)
        .stdin(Stdio::inherit())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| (*w).to_owned()).collect()
    }

    #[test]
    fn serve_is_the_default_and_takes_no_arguments() {
        assert_eq!(parse(&[]).unwrap(), Command::Serve);
        assert_eq!(parse(&args(&["serve"])).unwrap(), Command::Serve);
        assert!(parse(&args(&["serve", "--port", "1"])).is_err());
        assert!(parse(&args(&["start"])).is_err());
        assert_eq!(
            parse(&args(&["--help"])).unwrap(),
            Command::Subcommand(Subcommand::Help)
        );
    }

    #[test]
    fn init_reads_its_flags_with_defaults() {
        let parsed = parse(&args(&[
            "init",
            "--outlet-name",
            "Warung Contoh",
            "--outlet-slug=warung-contoh",
            "--generate-pin",
        ]))
        .unwrap();
        assert_eq!(
            parsed,
            Command::Subcommand(Subcommand::Init(InitArgs {
                outlet_name: "Warung Contoh".to_owned(),
                outlet_slug: "warung-contoh".to_owned(),
                owner_name: "Pemilik".to_owned(),
                owner_code: "PEMILIK".to_owned(),
                generate_pin: true,
            }))
        );
        for bad in [
            &["init", "--outlet-slug", "x-y-z"][..],
            &["init", "--outlet-name", "A", "--outlet-slug"],
            &[
                "init",
                "--outlet-name",
                "A",
                "--outlet-name",
                "B",
                "--outlet-slug",
                "s",
            ],
            &[
                "init",
                "--outlet-name",
                "A",
                "--outlet-slug",
                "s",
                "--pin",
                "123456",
            ],
            &[
                "init",
                "--outlet-name",
                "A",
                "--outlet-slug",
                "s",
                "--generate-pin=yes",
            ],
        ] {
            assert!(parse(&args(bad)).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn reset_pin_is_for_owners_only_and_never_takes_the_pin_from_argv() {
        assert_eq!(
            parse(&args(&[
                "staff",
                "reset-pin",
                "--owner",
                "--code",
                "PEMILIK",
                "--outlet",
                "demo"
            ]))
            .unwrap(),
            Command::Subcommand(Subcommand::ResetOwnerPin(ResetArgs {
                code: "PEMILIK".to_owned(),
                outlet: Some("demo".to_owned()),
            }))
        );
        assert!(parse(&args(&["staff", "reset-pin", "--code", "KASIR"])).is_err());
        assert!(parse(&args(&["staff", "reset-pin", "--owner"])).is_err());
        assert!(
            parse(&args(&[
                "staff",
                "reset-pin",
                "--owner",
                "--code",
                "P",
                "--pin",
                "1"
            ]))
            .is_err()
        );
        assert_eq!(
            parse(&args(&["audit", "verify"])).unwrap(),
            Command::Subcommand(Subcommand::AuditVerify)
        );
        assert!(parse(&args(&["audit"])).is_err());
    }

    #[test]
    fn cli_errors_keep_the_2_11_exit_codes() {
        for (error, code) in [
            (CliError::AlreadyInitialized, 1),
            (CliError::OwnerNotFound, 1),
            (CliError::Db("x".to_owned()), 1),
            (CliError::Invalid("PIN terlalu mudah.".to_owned()), 2),
            (CliError::AmbiguousOwner, 2),
        ] {
            let expected = u8::try_from(error.exit_code()).unwrap();
            let failure = Failure::from(error);
            assert_eq!(failure.code, code);
            assert_eq!(failure.code, expected);
            assert!(failure.message.is_some_and(|m| !m.is_empty()));
        }
    }
}
