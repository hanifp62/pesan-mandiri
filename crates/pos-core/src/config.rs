//! Configuration from environment variables (BUILD_SPEC 2.7). Startup fails closed on any
//! invalid value (06 SEC-70): the error names the variable and `pos-server` exits with code 2.
//!
//! Empty or whitespace-only values count as unset, so a `.env` line like `POS_BACKUP_DIR=`
//! keeps the default.

use std::fmt;
use std::net::{IpAddr, SocketAddr};
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use subtle::ConstantTimeEq;
use zeroize::Zeroize;

use crate::domain::GatewayMode;

/// Fixed development pepper used outside production when `POS_PIN_PEPPER` is unset (2.7:
/// demo, development and test). It is public, so PIN hashes are not protected by it;
/// `pos-server` logs the [`Config::startup_warnings`] line about it.
pub const DEV_PIN_PEPPER: &str = "pesan-mandiri-demo-pepper-bukan-rahasia-2026";
/// The same development pepper under its Phase 1 name.
pub const DEMO_PIN_PEPPER: &str = DEV_PIN_PEPPER;

/// `POS_DATA_LOCATION` outside production when unset (2.7, shown on `/privasi`).
pub const DEV_DATA_LOCATION: &str = "komputer demo ini";

/// Minimum pepper length in bytes (06 SEC-38).
pub const MIN_PEPPER_BYTES: usize = 32;

/// Demo seed PINs (3.9.1, fixed); printed on the login page in demo mode only.
pub const DEMO_OWNER_PIN: &str = "111111";
/// Demo cashier PIN.
pub const DEMO_CASHIER_PIN: &str = "222222";
/// Demo kitchen PIN.
pub const DEMO_KITCHEN_PIN: &str = "333333";

/// Validated runtime configuration (2.7). Built once at startup by `pos-server`.
#[derive(Clone, Debug)]
pub struct Config {
    /// `POS_ENV`, default `production`.
    pub env: AppEnv,
    /// `POS_BIND`, default `127.0.0.1:8080`.
    pub bind: SocketAddr,
    /// `POS_DATABASE_URL`, default `sqlite://data/pos.db`; never `:memory:`.
    pub database_url: String,
    /// `POS_PUBLIC_BASE_URL`: the only origin the CSRF guard accepts; base of every absolute URL.
    pub public_base_url: PublicOrigin,
    /// `POS_COOKIE_SECURE` (production default `true`, else `false`): `Secure` cookies with
    /// `__Host-` names, HSTS allowed, `upgrade-insecure-requests`.
    pub cookie_secure: bool,
    /// `POS_HSTS_MAX_AGE` seconds, default 0 (off); sent only with `cookie_secure` and above 0.
    pub hsts_max_age: u64,
    /// `POS_DEMO`: demo seed, `[Contoh Simulasi]` labels and demo settlement endpoints.
    pub demo: bool,
    /// `POS_PAYMENT_MODE` plus the Midtrans variables.
    pub payment: PaymentConfig,
    /// `POS_PIN_PEPPER`: argon2 secret parameter for every PIN (06 SEC-38).
    pub pin_pepper: SecretString,
    /// `POS_DATA_LOCATION`: shown on `/privasi` as "Data disimpan di server yang berlokasi di
    /// {lokasi}." (06 SEC-87); production requires it.
    pub data_location: String,
    /// `POS_UPLOAD_DIR`, default `data/uploads`; never equal to or containing the database directory.
    pub upload_dir: PathBuf,
    /// `POS_BACKUP_DIR`: nightly `VACUUM INTO` target when set.
    pub backup_dir: Option<PathBuf>,
    /// `POS_TRUSTED_PROXIES`, parsed CIDRs.
    pub trusted_proxies: Vec<TrustedProxy>,
    /// `POS_LOG`, an `EnvFilter` directive string.
    pub log_filter: String,
    /// `POS_SW_KILL`: serve the self-destructing service worker (06 SEC-62).
    pub sw_kill: bool,
    /// `POS_READ_POOL_SIZE`, 1 to 32, default 8.
    pub read_pool_size: u32,
    /// `POS_SHUTDOWN_GRACE_SECS`, 1 to 60, default 10.
    pub shutdown_grace: Duration,
    /// `POS_TEST_FIXTURES`: seed the two-outlet security fixture (3.9.3); only with `POS_ENV=test`.
    pub test_fixtures: bool,
}

/// Configuration for the CLI subcommands (2.11): only `POS_ENV`, `POS_DATABASE_URL` and, when
/// set, `POS_PIN_PEPPER`, so `pesan-mandiri init` can run before the server is configured.
#[derive(Clone, Debug)]
pub struct CliConfig {
    /// `POS_ENV`, default `production`.
    pub env: AppEnv,
    /// `POS_DATABASE_URL`, default `sqlite://data/pos.db`.
    pub database_url: String,
    /// `POS_PIN_PEPPER` when set (validated: at least 32 bytes).
    pub pin_pepper: Option<SecretString>,
}

/// Which payment gateway serves QRIS.
#[derive(Clone, Debug)]
pub enum PaymentConfig {
    /// Stateless simulator (default and demo).
    Simulator,
    /// Midtrans Core API (QRIS).
    Midtrans {
        /// `MIDTRANS_SERVER_KEY`; never logged, rendered or sent to a browser.
        server_key: SecretString,
        /// `MIDTRANS_IS_PRODUCTION`: selects the base URL.
        is_production: bool,
        /// `MIDTRANS_QRIS_ACQUIRER`: `gopay` or `airpay shopee`.
        acquirer: String,
        /// `MIDTRANS_BASE_URL_OVERRIDE`: a local mock server; honored only when `POS_ENV=test`,
        /// refused in every other environment (06 SEC-27).
        base_url_override: Option<String>,
    },
}

/// A secret value. `Debug` prints `***`; read it with [`SecretString::expose`] at the one call
/// site that needs it. Wiped on drop and compared in constant time.
#[derive(Clone)]
pub struct SecretString(String);

impl SecretString {
    /// Wraps a secret.
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The raw secret. Never log or render the result.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl PartialEq for SecretString {
    fn eq(&self, other: &Self) -> bool {
        bool::from(self.0.as_bytes().ct_eq(other.0.as_bytes()))
    }
}

impl Eq for SecretString {}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("***")
    }
}

/// Validated `scheme://host[:port]` without path or trailing slash, lowercase, default port
/// omitted: exactly what browsers send in the `Origin` header.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PublicOrigin(String);

impl PublicOrigin {
    /// Parses and normalizes an origin. The error is a short English reason.
    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.trim();
        let (scheme, rest) = raw
            .split_once("://")
            .ok_or_else(|| "expected scheme://host[:port]".to_owned())?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return Err("scheme must be http or https".to_owned());
        }
        if rest.is_empty() {
            return Err("missing host".to_owned());
        }
        if rest.contains(['/', '?', '#', '@', ' ']) {
            return Err("no path, query, user info or trailing slash allowed".to_owned());
        }
        let (host, port) = split_host_port(rest)?;
        let host = host.to_ascii_lowercase();
        let valid_host = if host.starts_with('[') {
            host.ends_with(']')
                && host
                    .get(1..host.len() - 1)
                    .and_then(|h| h.parse::<std::net::Ipv6Addr>().ok())
                    .is_some()
        } else {
            !host.is_empty()
                && host
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
        };
        if !valid_host {
            return Err("invalid host".to_owned());
        }
        let default_port = if scheme == "https" { 443 } else { 80 };
        let origin = match port {
            Some(p) if p != default_port => format!("{scheme}://{host}:{p}"),
            _ => format!("{scheme}://{host}"),
        };
        Ok(Self(origin))
    }

    /// The origin string, for example `https://pos.example.id`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// `true` for `https://` origins.
    pub fn is_https(&self) -> bool {
        self.0.starts_with("https://")
    }

    /// `host[:port]` as it appears in a `Host` header (default port omitted).
    pub fn authority(&self) -> &str {
        self.0
            .split_once("://")
            .map(|(_, authority)| authority)
            .unwrap_or(&self.0)
    }

    /// The host name without port (IPv6 keeps its brackets).
    pub fn host(&self) -> &str {
        let authority = self.authority();
        match split_host_port(authority) {
            Ok((host, _)) => host,
            Err(_) => authority,
        }
    }
}

fn split_host_port(authority: &str) -> Result<(&str, Option<u16>), String> {
    let (host, port) = if authority.starts_with('[') {
        match authority.find(']') {
            Some(end) => {
                let (host, rest) = authority.split_at(end + 1);
                match rest.strip_prefix(':') {
                    Some(p) => (host, Some(p)),
                    None if rest.is_empty() => (host, None),
                    None => return Err("invalid IPv6 authority".to_owned()),
                }
            }
            None => return Err("invalid IPv6 authority".to_owned()),
        }
    } else {
        match authority.rsplit_once(':') {
            Some((h, p)) => (h, Some(p)),
            None => (authority, None),
        }
    };
    let port = match port {
        Some(p) => Some(
            p.parse::<u16>()
                .ok()
                .filter(|p| *p > 0)
                .ok_or_else(|| "invalid port".to_owned())?,
        ),
        None => None,
    };
    Ok((host, port))
}

/// One entry of `POS_TRUSTED_PROXIES`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TrustedProxy {
    /// Network address (host bits cleared).
    pub network: IpAddr,
    /// Prefix length: at most 32 for IPv4, 128 for IPv6.
    pub prefix_len: u8,
}

impl TrustedProxy {
    /// Parses `a.b.c.d/nn`, `x::y/nn` or a bare address (full-length prefix).
    pub fn parse(raw: &str) -> Result<Self, String> {
        let raw = raw.trim();
        let (addr, prefix) = match raw.split_once('/') {
            Some((a, p)) => (a, Some(p)),
            None => (raw, None),
        };
        let ip: IpAddr = addr
            .parse()
            .map_err(|_| format!("invalid address {addr:?}"))?;
        let ip = ip.to_canonical();
        let max = if ip.is_ipv4() { 32 } else { 128 };
        let prefix_len = match prefix {
            Some(p) => p
                .parse::<u8>()
                .ok()
                .filter(|p| *p <= max)
                .ok_or_else(|| format!("invalid prefix length {p:?}"))?,
            None => max,
        };
        Ok(Self {
            network: mask(ip, prefix_len),
            prefix_len,
        })
    }

    /// `true` when `ip` lies inside this network. IPv4-mapped IPv6 peers match IPv4 networks.
    pub fn contains(&self, ip: IpAddr) -> bool {
        let ip = ip.to_canonical();
        ip.is_ipv4() == self.network.is_ipv4() && mask(ip, self.prefix_len) == self.network
    }
}

fn mask(ip: IpAddr, prefix_len: u8) -> IpAddr {
    match ip {
        IpAddr::V4(v4) => {
            let bits = u32::from(v4);
            let m = if prefix_len == 0 {
                0
            } else {
                u32::MAX << (32 - u32::from(prefix_len.min(32)))
            };
            IpAddr::V4((bits & m).into())
        }
        IpAddr::V6(v6) => {
            let bits = u128::from(v6);
            let m = if prefix_len == 0 {
                0
            } else {
                u128::MAX << (128 - u32::from(prefix_len.min(128)))
            };
            IpAddr::V6((bits & m).into())
        }
    }
}

/// `POS_ENV`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppEnv {
    /// Default. Fails closed on insecure settings (06 SEC-70).
    Production,
    /// Local development; localhost hosts allowed.
    Development,
    /// Automated tests; `/_test/*` hooks and the gateway override exist only here (06 SEC-91).
    Test,
}

impl AppEnv {
    /// The variable value: `production`, `development` or `test`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Development => "development",
            Self::Test => "test",
        }
    }
}

/// Invalid configuration; the message names the variable.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A variable is missing, malformed or contradicts another one.
    #[error("{var}: {reason}")]
    Invalid {
        /// The environment variable.
        var: &'static str,
        /// Why it was refused (English, for the operator console).
        reason: String,
    },
}

fn invalid(var: &'static str, reason: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        var,
        reason: reason.into(),
    }
}

fn parse_env(get: &impl Fn(&str) -> Option<String>) -> Result<AppEnv, ConfigError> {
    match get("POS_ENV").as_deref().map(str::trim) {
        None | Some("production") => Ok(AppEnv::Production),
        Some("development") => Ok(AppEnv::Development),
        Some("test") => Ok(AppEnv::Test),
        Some(other) => Err(invalid(
            "POS_ENV",
            format!("expected production, development or test, got {other:?}"),
        )),
    }
}

fn parse_database_url(get: &impl Fn(&str) -> Option<String>) -> Result<String, ConfigError> {
    let database_url = get("POS_DATABASE_URL")
        .map(|v| v.trim().to_owned())
        .unwrap_or_else(|| "sqlite://data/pos.db".to_owned());
    if !database_url.starts_with("sqlite:") {
        return Err(invalid("POS_DATABASE_URL", "must start with sqlite:"));
    }
    if database_url.contains(":memory:") || database_url.contains("mode=memory") {
        return Err(invalid(
            "POS_DATABASE_URL",
            "in-memory databases are not allowed (the two pools must share one file)",
        ));
    }
    if database_path(&database_url).is_none() {
        return Err(invalid("POS_DATABASE_URL", "missing file path"));
    }
    Ok(database_url)
}

fn parse_pepper(
    get: &impl Fn(&str) -> Option<String>,
) -> Result<Option<SecretString>, ConfigError> {
    match get("POS_PIN_PEPPER") {
        Some(v) if v.len() >= MIN_PEPPER_BYTES => Ok(Some(SecretString(v))),
        Some(_) => Err(invalid(
            "POS_PIN_PEPPER",
            format!("must be at least {MIN_PEPPER_BYTES} bytes"),
        )),
        None => Ok(None),
    }
}

impl Config {
    /// Reads the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// CLI subcommands (2.11): reads only `POS_ENV`, `POS_DATABASE_URL` and, when set,
    /// `POS_PIN_PEPPER` (validated: at least 32 bytes). No other fail-closed rule applies, so
    /// `init` can run first.
    pub fn for_cli(get: impl Fn(&str) -> Option<String>) -> Result<CliConfig, ConfigError> {
        let get = |k: &str| get(k).filter(|v| !v.trim().is_empty());
        Ok(CliConfig {
            env: parse_env(&get)?,
            database_url: parse_database_url(&get)?,
            pin_pepper: parse_pepper(&get)?,
        })
    }

    /// Testable form: `from_lookup(|k| map.get(k).cloned())`.
    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |k: &str| get(k).filter(|v| !v.trim().is_empty());

        let env = parse_env(&get)?;
        let production = env == AppEnv::Production;

        let bind = match get("POS_BIND") {
            Some(v) => v
                .trim()
                .parse::<SocketAddr>()
                .map_err(|_| invalid("POS_BIND", "expected host:port, for example 0.0.0.0:8080"))?,
            None => SocketAddr::from(([127, 0, 0, 1], 8080)),
        };

        let database_url = parse_database_url(&get)?;

        let demo = parse_bool(&get, "POS_DEMO", false)?;
        // production default true; only an explicit false is refused there (2.7)
        let cookie_secure = parse_bool(&get, "POS_COOKIE_SECURE", production)?;
        let sw_kill = parse_bool(&get, "POS_SW_KILL", false)?;
        let hsts_max_age = match get("POS_HSTS_MAX_AGE") {
            Some(v) => v
                .trim()
                .parse::<u64>()
                .map_err(|_| invalid("POS_HSTS_MAX_AGE", "expected whole seconds, 0 for off"))?,
            None => 0,
        };
        let test_fixtures = parse_bool(&get, "POS_TEST_FIXTURES", false)?;
        if test_fixtures && env != AppEnv::Test {
            return Err(invalid(
                "POS_TEST_FIXTURES",
                "accepted only when POS_ENV=test (06 SEC-91)",
            ));
        }
        // the gateway mock exists only in test; its presence anywhere else refuses to start
        let base_url_override = match get("MIDTRANS_BASE_URL_OVERRIDE") {
            Some(_) if env != AppEnv::Test => {
                return Err(invalid(
                    "MIDTRANS_BASE_URL_OVERRIDE",
                    "accepted only when POS_ENV=test (06 SEC-27)",
                ));
            }
            Some(v) => Some(
                PublicOrigin::parse(&v)
                    .map_err(|r| invalid("MIDTRANS_BASE_URL_OVERRIDE", r))?
                    .as_str()
                    .to_owned(),
            ),
            None => None,
        };

        let public_base_url = match get("POS_PUBLIC_BASE_URL") {
            Some(v) => PublicOrigin::parse(&v).map_err(|r| invalid("POS_PUBLIC_BASE_URL", r))?,
            None if production => {
                return Err(invalid(
                    "POS_PUBLIC_BASE_URL",
                    "required in production (the https origin customers open)",
                ));
            }
            None => PublicOrigin("http://localhost:8080".to_owned()),
        };

        let payment = match get("POS_PAYMENT_MODE").as_deref().map(str::trim) {
            None | Some("simulator") => PaymentConfig::Simulator,
            Some("midtrans") => {
                let server_key = get("MIDTRANS_SERVER_KEY").ok_or_else(|| {
                    invalid(
                        "MIDTRANS_SERVER_KEY",
                        "required when POS_PAYMENT_MODE=midtrans",
                    )
                })?;
                let server_key = server_key.trim().to_owned();
                let is_production = parse_bool(&get, "MIDTRANS_IS_PRODUCTION", false)?;
                if is_production && server_key.starts_with("SB-") {
                    return Err(invalid(
                        "MIDTRANS_SERVER_KEY",
                        "a sandbox key (SB-) cannot be used with MIDTRANS_IS_PRODUCTION=true",
                    ));
                }
                let acquirer = match get("MIDTRANS_QRIS_ACQUIRER").as_deref().map(str::trim) {
                    None | Some("gopay") => "gopay".to_owned(),
                    Some("airpay shopee") => "airpay shopee".to_owned(),
                    Some(other) => {
                        return Err(invalid(
                            "MIDTRANS_QRIS_ACQUIRER",
                            format!("expected gopay or airpay shopee, got {other:?}"),
                        ));
                    }
                };
                PaymentConfig::Midtrans {
                    server_key: SecretString(server_key),
                    is_production,
                    acquirer,
                    base_url_override,
                }
            }
            Some(other) => {
                return Err(invalid(
                    "POS_PAYMENT_MODE",
                    format!("expected simulator or midtrans, got {other:?}"),
                ));
            }
        };
        let midtrans = matches!(payment, PaymentConfig::Midtrans { .. });
        if demo && midtrans {
            return Err(invalid(
                "POS_DEMO",
                "demo mode runs only with POS_PAYMENT_MODE=simulator (06 SEC-70)",
            ));
        }
        if production && !public_base_url.is_https() {
            return Err(invalid(
                "POS_PUBLIC_BASE_URL",
                "must be https:// in production",
            ));
        }
        if production && !cookie_secure {
            return Err(invalid(
                "POS_COOKIE_SECURE",
                "false is refused in production (Secure cookies with __Host- names)",
            ));
        }

        let pin_pepper = match parse_pepper(&get)? {
            Some(p) => p,
            None if !production => SecretString(DEV_PIN_PEPPER.to_owned()),
            None => {
                return Err(invalid(
                    "POS_PIN_PEPPER",
                    format!(
                        "required in production (at least {MIN_PEPPER_BYTES} random bytes, set once per installation)"
                    ),
                ));
            }
        };

        let data_location = match get("POS_DATA_LOCATION") {
            Some(v) => {
                let v = v.trim().to_owned();
                if v.chars().count() > 120 || v.chars().any(char::is_control) {
                    return Err(invalid(
                        "POS_DATA_LOCATION",
                        "1 to 120 characters without control characters",
                    ));
                }
                v
            }
            None if production => {
                return Err(invalid(
                    "POS_DATA_LOCATION",
                    "required in production, for example \"Indonesia (Jakarta)\" (06 SEC-87)",
                ));
            }
            None => DEV_DATA_LOCATION.to_owned(),
        };

        let upload_dir = get("POS_UPLOAD_DIR")
            .map(|v| PathBuf::from(v.trim()))
            .unwrap_or_else(|| PathBuf::from("data/uploads"));
        if let Some(db_path) = database_path(&database_url) {
            let db_dir = db_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| PathBuf::from("."));
            if contains_or_equals(&upload_dir, &db_dir) {
                return Err(invalid(
                    "POS_UPLOAD_DIR",
                    "must not equal or contain the database directory",
                ));
            }
        }

        let log_filter = get("POS_LOG")
            .map(|v| v.trim().to_owned())
            .unwrap_or_else(|| "info,sqlx=warn,tower_http=info".to_owned());

        let trusted_proxies = match get("POS_TRUSTED_PROXIES") {
            Some(v) => v
                .split(',')
                .filter(|s| !s.trim().is_empty())
                .map(TrustedProxy::parse)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|r| invalid("POS_TRUSTED_PROXIES", r))?,
            None => Vec::new(),
        };

        let read_pool_size = parse_range(&get, "POS_READ_POOL_SIZE", 8, 1, 32)?;
        let shutdown_grace = Duration::from_secs(u64::from(parse_range(
            &get,
            "POS_SHUTDOWN_GRACE_SECS",
            10,
            1,
            60,
        )?));

        let backup_dir = get("POS_BACKUP_DIR").map(|v| PathBuf::from(v.trim()));

        Ok(Self {
            env,
            bind,
            database_url,
            public_base_url,
            cookie_secure,
            hsts_max_age,
            demo,
            payment,
            pin_pepper,
            data_location,
            upload_dir,
            backup_dir,
            trusted_proxies,
            log_filter,
            sw_kill,
            read_pool_size,
            shutdown_grace,
            test_fixtures,
        })
    }

    /// QRIS can work with this gateway mode (2.7, 7.1): Midtrans, or the simulator in demo
    /// mode. A production simulator without `POS_DEMO=true` is cash only (06 SEC-25).
    pub fn qris_supported(&self) -> bool {
        match self.payment {
            PaymentConfig::Midtrans { .. } => true,
            PaymentConfig::Simulator => self.demo,
        }
    }

    /// `true` when the fixed development pepper is in use (`POS_PIN_PEPPER` unset outside
    /// production); `pos-server` logs a startup warning.
    pub fn uses_dev_pepper(&self) -> bool {
        self.pin_pepper.expose() == DEV_PIN_PEPPER
    }

    /// Startup warnings `pos-server` logs at warn (2.7): the development pepper, a sandbox
    /// Midtrans key without the `SB-` prefix, a `debug` or `trace` directive for `pos_*`.
    pub fn startup_warnings(&self) -> Vec<&'static str> {
        let mut out = Vec::new();
        if self.uses_dev_pepper() {
            out.push("POS_PIN_PEPPER is unset: using the public development pepper");
        }
        if let PaymentConfig::Midtrans {
            server_key,
            is_production: false,
            ..
        } = &self.payment
            && !server_key.expose().starts_with("SB-")
        {
            out.push(
                "MIDTRANS_SERVER_KEY does not start with SB- while MIDTRANS_IS_PRODUCTION=false",
            );
        }
        if self
            .log_filter
            .split(',')
            .any(|d| d.trim().starts_with("pos") && (d.contains("=debug") || d.contains("=trace")))
            || matches!(self.log_filter.trim(), "debug" | "trace")
        {
            out.push("POS_LOG enables debug or trace logging for pos_*");
        }
        out
    }

    /// `"__Host-pm_sid"` when `cookie_secure`, else `"pm_sid"`.
    pub fn session_cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            "__Host-pm_sid"
        } else {
            "pm_sid"
        }
    }

    /// `"__Host-pm_kd"` when `cookie_secure`, else `"pm_kd"`: staff known-device cookie (8.1).
    pub fn known_device_cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            "__Host-pm_kd"
        } else {
            "pm_kd"
        }
    }

    /// `"pm_dev"`: customer device cookie used only as a rate-limit key (06 SEC-15).
    pub fn customer_device_cookie_name(&self) -> &'static str {
        "pm_dev"
    }

    /// `"__Host-pm_pre"` when `cookie_secure`, else `"pm_pre"`: pre-session CSRF cookie for the
    /// no-JS login form (8.3, 06 SEC-45).
    pub fn pre_session_cookie_name(&self) -> &'static str {
        if self.cookie_secure {
            "__Host-pm_pre"
        } else {
            "pm_pre"
        }
    }

    /// Which gateway implementation is configured.
    pub fn gateway_mode(&self) -> GatewayMode {
        match self.payment {
            PaymentConfig::Simulator => GatewayMode::Simulator,
            PaymentConfig::Midtrans { .. } => GatewayMode::Midtrans,
        }
    }

    /// The last 4 characters of the Midtrans server key for the settings page ("****abcd"),
    /// `None` for the simulator. The key itself never leaves the config.
    pub fn midtrans_key_hint(&self) -> Option<String> {
        match &self.payment {
            PaymentConfig::Simulator => None,
            PaymentConfig::Midtrans { server_key, .. } => {
                let key = server_key.expose();
                let tail: String = key
                    .chars()
                    .rev()
                    .take(4)
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();
                Some(format!("****{tail}"))
            }
        }
    }

    /// `"sandbox"` or `"production"` for Midtrans, `None` for the simulator (staff payment-mode view).
    pub fn payment_environment(&self) -> Option<&'static str> {
        match self.payment {
            PaymentConfig::Simulator => None,
            PaymentConfig::Midtrans { is_production, .. } => Some(if is_production {
                "production"
            } else {
                "sandbox"
            }),
        }
    }

    /// Demo payment endpoints exist only in demo mode with the simulator (06 SEC-25).
    pub fn demo_payments_enabled(&self) -> bool {
        self.demo && self.gateway_mode() == GatewayMode::Simulator
    }

    /// Path of the SQLite file named by `database_url`.
    pub fn database_path(&self) -> Option<PathBuf> {
        database_path(&self.database_url)
    }
}

impl CliConfig {
    /// Path of the SQLite file named by `database_url`, read exactly like
    /// [`Config::database_path`]: the CLI sets the 2.9 file modes on it before `Db::connect`.
    pub fn database_path(&self) -> Option<PathBuf> {
        database_path(&self.database_url)
    }
}

/// File path from a `sqlite:` URL (`sqlite://data/pos.db`, `sqlite:data/pos.db?mode=rwc`).
fn database_path(url: &str) -> Option<PathBuf> {
    let rest = url.strip_prefix("sqlite:")?;
    let rest = rest.strip_prefix("//").unwrap_or(rest);
    let path = rest.split('?').next().unwrap_or_default();
    if path.is_empty() {
        None
    } else {
        Some(PathBuf::from(path))
    }
}

/// Lexical containment check (directories may not exist yet at parse time).
fn contains_or_equals(outer: &Path, inner: &Path) -> bool {
    let outer = normalize(outer);
    let inner = normalize(inner);
    inner.starts_with(&outer)
}

fn normalize(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(path))
            .unwrap_or_else(|_| path.to_path_buf())
    };
    let mut out = PathBuf::new();
    for component in absolute.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Outlet slug rule shared with the DDL: 3 to 40 of `a-z`, `0-9`, `-`.
pub fn is_valid_slug(s: &str) -> bool {
    (3..=40).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn parse_bool(
    get: &impl Fn(&str) -> Option<String>,
    var: &'static str,
    default: bool,
) -> Result<bool, ConfigError> {
    match get(var) {
        None => Ok(default),
        Some(v) => match v.trim().to_ascii_lowercase().as_str() {
            "1" | "true" | "yes" | "on" => Ok(true),
            "0" | "false" | "no" | "off" => Ok(false),
            other => Err(invalid(var, format!("expected 1 or 0, got {other:?}"))),
        },
    }
}

fn parse_range(
    get: &impl Fn(&str) -> Option<String>,
    var: &'static str,
    default: u32,
    min: u32,
    max: u32,
) -> Result<u32, ConfigError> {
    match get(var) {
        None => Ok(default),
        Some(v) => v
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| invalid(var, format!("expected a whole number from {min} to {max}"))),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    const PEPPER: &str = "0123456789abcdef0123456789abcdef";

    /// Development defaults plus the given overrides.
    fn dev(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let mut map: HashMap<String, String> = HashMap::from([
            ("POS_ENV".to_owned(), "development".to_owned()),
            ("POS_PIN_PEPPER".to_owned(), PEPPER.to_owned()),
        ]);
        for (k, v) in pairs {
            map.insert((*k).to_owned(), (*v).to_owned());
        }
        Config::from_lookup(|k| map.get(k).cloned())
    }

    /// A valid production environment plus the given overrides.
    fn prod(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let mut map: HashMap<String, String> = HashMap::from([
            (
                "POS_PUBLIC_BASE_URL".to_owned(),
                "https://pos.example.id".to_owned(),
            ),
            ("POS_PIN_PEPPER".to_owned(), PEPPER.to_owned()),
            (
                "POS_DATA_LOCATION".to_owned(),
                "Indonesia (Jakarta)".to_owned(),
            ),
        ]);
        for (k, v) in pairs {
            map.insert((*k).to_owned(), (*v).to_owned());
        }
        Config::from_lookup(|k| map.get(k).cloned())
    }

    /// Exactly the given variables.
    fn only(pairs: &[(&str, &str)]) -> Result<Config, ConfigError> {
        let map: HashMap<&str, &str> = pairs.iter().copied().collect();
        Config::from_lookup(|k| map.get(k).map(|v| (*v).to_owned()))
    }

    fn var_of(err: ConfigError) -> &'static str {
        match err {
            ConfigError::Invalid { var, .. } => var,
        }
    }

    #[test]
    fn pos_bind() {
        assert_eq!(dev(&[]).unwrap().bind.to_string(), "127.0.0.1:8080");
        assert_eq!(
            dev(&[("POS_BIND", "0.0.0.0:9000")])
                .unwrap()
                .bind
                .to_string(),
            "0.0.0.0:9000"
        );
        assert_eq!(
            var_of(dev(&[("POS_BIND", "localhost")]).unwrap_err()),
            "POS_BIND"
        );
    }

    #[test]
    fn pos_database_url() {
        let c = dev(&[]).unwrap();
        assert_eq!(c.database_url, "sqlite://data/pos.db");
        assert_eq!(c.database_path(), Some(PathBuf::from("data/pos.db")));
        assert_eq!(
            dev(&[("POS_DATABASE_URL", "sqlite://x/y.db?mode=rwc")])
                .unwrap()
                .database_path(),
            Some(PathBuf::from("x/y.db"))
        );
        for bad in ["sqlite::memory:", "postgres://x", "sqlite://"] {
            assert_eq!(
                var_of(dev(&[("POS_DATABASE_URL", bad)]).unwrap_err()),
                "POS_DATABASE_URL",
                "{bad}"
            );
        }
    }

    #[test]
    fn pos_public_base_url() {
        assert_eq!(
            dev(&[]).unwrap().public_base_url.as_str(),
            "http://localhost:8080"
        );
        let c = dev(&[("POS_PUBLIC_BASE_URL", "HTTPS://Pos.Example.ID:443")]).unwrap();
        assert_eq!(c.public_base_url.as_str(), "https://pos.example.id");
        assert_eq!(c.public_base_url.authority(), "pos.example.id");
        let c = dev(&[("POS_PUBLIC_BASE_URL", "http://192.168.1.5:8080")]).unwrap();
        assert_eq!(c.public_base_url.host(), "192.168.1.5");
        assert_eq!(c.public_base_url.authority(), "192.168.1.5:8080");
        for bad in [
            "https://pos.example.id/",
            "https://pos.example.id/app",
            "pos.example.id",
            "ftp://x",
        ] {
            assert_eq!(
                var_of(dev(&[("POS_PUBLIC_BASE_URL", bad)]).unwrap_err()),
                "POS_PUBLIC_BASE_URL",
                "{bad}"
            );
        }
        // production requires it explicitly and requires https (06 SEC-70)
        assert_eq!(
            var_of(only(&[("POS_PIN_PEPPER", PEPPER), ("POS_DATA_LOCATION", "x y")]).unwrap_err()),
            "POS_PUBLIC_BASE_URL"
        );
        assert_eq!(
            var_of(prod(&[("POS_PUBLIC_BASE_URL", "http://pos.example.id")]).unwrap_err()),
            "POS_PUBLIC_BASE_URL"
        );
        // https is required in production only (2.7): test with the Midtrans mock on http works
        let c = dev(&[
            ("POS_ENV", "test"),
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "SB-Mid-server-x"),
            ("MIDTRANS_BASE_URL_OVERRIDE", "http://127.0.0.1:9999"),
        ])
        .unwrap();
        assert_eq!(c.public_base_url.as_str(), "http://localhost:8080");
    }

    #[test]
    fn pos_payment_mode() {
        assert_eq!(dev(&[]).unwrap().gateway_mode(), GatewayMode::Simulator);
        assert_eq!(dev(&[]).unwrap().payment_environment(), None);
        assert_eq!(
            var_of(dev(&[("POS_PAYMENT_MODE", "stripe")]).unwrap_err()),
            "POS_PAYMENT_MODE"
        );
        // midtrans needs https and a key
        assert_eq!(
            var_of(prod(&[("POS_PAYMENT_MODE", "midtrans")]).unwrap_err()),
            "MIDTRANS_SERVER_KEY"
        );
        let c = prod(&[
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "SB-Mid-server-x"),
        ])
        .unwrap();
        assert_eq!(c.gateway_mode(), GatewayMode::Midtrans);
        assert_eq!(c.payment_environment(), Some("sandbox"));
        // development may use Midtrans on http (https is a production rule)
        assert!(
            dev(&[
                ("POS_PAYMENT_MODE", "midtrans"),
                ("MIDTRANS_SERVER_KEY", "SB-Mid-server-x")
            ])
            .is_ok()
        );
    }

    #[test]
    fn qris_supported_follows_the_gateway_mode() {
        // 2.7, 06 SEC-25: the simulator offers QRIS only in demo mode
        assert!(!prod(&[]).unwrap().qris_supported());
        assert!(!dev(&[]).unwrap().qris_supported());
        assert!(dev(&[("POS_DEMO", "1")]).unwrap().qris_supported());
        let midtrans = prod(&[
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "SB-Mid-server-x"),
        ])
        .unwrap();
        assert!(midtrans.qris_supported());
    }

    #[test]
    fn midtrans_server_key() {
        let c = prod(&[
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", " SB-Mid-server-abc "),
        ])
        .unwrap();
        match &c.payment {
            PaymentConfig::Midtrans { server_key, .. } => {
                assert_eq!(server_key.expose(), "SB-Mid-server-abc");
                assert_eq!(format!("{server_key:?}"), "***");
            }
            PaymentConfig::Simulator => panic!("expected midtrans"),
        }
        assert!(
            !format!("{c:?}").contains("SB-Mid-server-abc"),
            "Debug must redact the key"
        );
    }

    #[test]
    fn midtrans_is_production() {
        let c = prod(&[
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "Mid-server-live"),
            ("MIDTRANS_IS_PRODUCTION", "true"),
        ])
        .unwrap();
        assert_eq!(c.payment_environment(), Some("production"));
        // a sandbox key is refused in production (06 SEC-26)
        assert_eq!(
            var_of(
                prod(&[
                    ("POS_PAYMENT_MODE", "midtrans"),
                    ("MIDTRANS_SERVER_KEY", "SB-Mid-server-x"),
                    ("MIDTRANS_IS_PRODUCTION", "1"),
                ])
                .unwrap_err()
            ),
            "MIDTRANS_SERVER_KEY"
        );
        assert_eq!(
            var_of(
                prod(&[
                    ("POS_PAYMENT_MODE", "midtrans"),
                    ("MIDTRANS_SERVER_KEY", "x"),
                    ("MIDTRANS_IS_PRODUCTION", "maybe"),
                ])
                .unwrap_err()
            ),
            "MIDTRANS_IS_PRODUCTION"
        );
    }

    #[test]
    fn midtrans_qris_acquirer() {
        let acquirer = |c: &Config| match &c.payment {
            PaymentConfig::Midtrans { acquirer, .. } => acquirer.clone(),
            PaymentConfig::Simulator => String::new(),
        };
        let base = [
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "SB-x"),
        ];
        assert_eq!(acquirer(&prod(&base).unwrap()), "gopay");
        let mut with = base.to_vec();
        with.push(("MIDTRANS_QRIS_ACQUIRER", "airpay shopee"));
        assert_eq!(acquirer(&prod(&with).unwrap()), "airpay shopee");
        with.pop();
        with.push(("MIDTRANS_QRIS_ACQUIRER", "ovo"));
        assert_eq!(var_of(prod(&with).unwrap_err()), "MIDTRANS_QRIS_ACQUIRER");
    }

    #[test]
    fn midtrans_base_url_override() {
        let base = [
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "SB-x"),
            ("MIDTRANS_BASE_URL_OVERRIDE", "http://127.0.0.1:9999"),
        ];
        // refused outside test, in any payment mode (06 SEC-27)
        assert_eq!(
            var_of(prod(&base).unwrap_err()),
            "MIDTRANS_BASE_URL_OVERRIDE"
        );
        assert_eq!(
            var_of(dev(&base).unwrap_err()),
            "MIDTRANS_BASE_URL_OVERRIDE"
        );
        assert_eq!(
            var_of(prod(&[("MIDTRANS_BASE_URL_OVERRIDE", "http://127.0.0.1:9999")]).unwrap_err()),
            "MIDTRANS_BASE_URL_OVERRIDE",
            "simulator mode too"
        );
        let mut test_env = base.to_vec();
        test_env.push(("POS_ENV", "test"));
        let c = dev(&test_env).unwrap();
        match &c.payment {
            PaymentConfig::Midtrans {
                base_url_override, ..
            } => assert_eq!(base_url_override.as_deref(), Some("http://127.0.0.1:9999")),
            PaymentConfig::Simulator => panic!("expected midtrans"),
        }
        // the Phase 1 name is not read any more
        assert!(prod(&[("POS_MIDTRANS_BASE_URL_OVERRIDE", "http://127.0.0.1:1")]).is_ok());
    }

    #[test]
    fn pos_cookie_secure() {
        let c = dev(&[]).unwrap();
        assert!(!c.cookie_secure);
        assert_eq!(c.session_cookie_name(), "pm_sid");
        assert_eq!(c.known_device_cookie_name(), "pm_kd");
        assert_eq!(c.pre_session_cookie_name(), "pm_pre");
        assert_eq!(c.customer_device_cookie_name(), "pm_dev");
        // production defaults to secure cookies when the variable is unset (2.7)
        let c = prod(&[]).unwrap();
        assert!(c.cookie_secure);
        assert_eq!(c.session_cookie_name(), "__Host-pm_sid");
        assert_eq!(c.known_device_cookie_name(), "__Host-pm_kd");
        assert_eq!(c.pre_session_cookie_name(), "__Host-pm_pre");
        assert!(prod(&[("POS_COOKIE_SECURE", "1")]).unwrap().cookie_secure);
        // only an explicit false is refused in production (06 SEC-70)
        assert_eq!(
            var_of(prod(&[("POS_COOKIE_SECURE", "0")]).unwrap_err()),
            "POS_COOKIE_SECURE"
        );
        assert!(dev(&[("POS_COOKIE_SECURE", "1")]).unwrap().cookie_secure);
    }

    #[test]
    fn pos_hsts_max_age() {
        assert_eq!(prod(&[]).unwrap().hsts_max_age, 0);
        assert_eq!(
            prod(&[("POS_HSTS_MAX_AGE", "300")]).unwrap().hsts_max_age,
            300
        );
        assert_eq!(
            var_of(prod(&[("POS_HSTS_MAX_AGE", "-1")]).unwrap_err()),
            "POS_HSTS_MAX_AGE"
        );
    }

    #[test]
    fn pos_data_location() {
        assert_eq!(dev(&[]).unwrap().data_location, DEV_DATA_LOCATION);
        assert_eq!(dev(&[]).unwrap().data_location, "komputer demo ini");
        assert_eq!(prod(&[]).unwrap().data_location, "Indonesia (Jakarta)");
        // production requires it (06 SEC-87)
        assert_eq!(
            var_of(
                only(&[
                    ("POS_PUBLIC_BASE_URL", "https://pos.example.id"),
                    ("POS_PIN_PEPPER", PEPPER)
                ])
                .unwrap_err()
            ),
            "POS_DATA_LOCATION"
        );
    }

    #[test]
    fn pos_test_fixtures() {
        assert!(!dev(&[]).unwrap().test_fixtures);
        assert!(
            dev(&[("POS_ENV", "test"), ("POS_TEST_FIXTURES", "true")])
                .unwrap()
                .test_fixtures
        );
        // refused outside POS_ENV=test (06 SEC-91)
        assert_eq!(
            var_of(dev(&[("POS_TEST_FIXTURES", "true")]).unwrap_err()),
            "POS_TEST_FIXTURES"
        );
        assert_eq!(
            var_of(prod(&[("POS_TEST_FIXTURES", "1")]).unwrap_err()),
            "POS_TEST_FIXTURES"
        );
    }

    #[test]
    fn pos_demo() {
        let c = dev(&[("POS_DEMO", "1")]).unwrap();
        assert!(c.demo);
        assert!(c.demo_payments_enabled());
        assert!(!dev(&[]).unwrap().demo_payments_enabled());
        // demo together with Midtrans is refused (06 SEC-70)
        assert_eq!(
            var_of(
                prod(&[
                    ("POS_DEMO", "1"),
                    ("POS_PAYMENT_MODE", "midtrans"),
                    ("MIDTRANS_SERVER_KEY", "SB-x"),
                ])
                .unwrap_err()
            ),
            "POS_DEMO"
        );
        assert_eq!(var_of(dev(&[("POS_DEMO", "ya")]).unwrap_err()), "POS_DEMO");
    }

    #[test]
    fn pos_pin_pepper() {
        assert_eq!(dev(&[]).unwrap().pin_pepper.expose(), PEPPER);
        assert!(!dev(&[]).unwrap().uses_dev_pepper());
        assert_eq!(
            var_of(dev(&[("POS_PIN_PEPPER", "short")]).unwrap_err()),
            "POS_PIN_PEPPER"
        );
        // unset outside production: the fixed development pepper with a startup warning (2.7)
        for env in ["development", "test"] {
            let c = only(&[("POS_ENV", env)]).unwrap();
            assert_eq!(c.pin_pepper.expose(), DEV_PIN_PEPPER, "{env}");
            assert!(c.uses_dev_pepper());
            assert!(
                c.startup_warnings()
                    .iter()
                    .any(|w| w.contains("POS_PIN_PEPPER"))
            );
        }
        let demo = only(&[("POS_ENV", "development"), ("POS_DEMO", "1")]).unwrap();
        assert_eq!(demo.pin_pepper.expose(), DEMO_PIN_PEPPER);
        // production always requires one of at least 32 bytes
        assert_eq!(
            var_of(
                only(&[
                    ("POS_DEMO", "1"),
                    ("POS_PUBLIC_BASE_URL", "https://demo.example.id"),
                    ("POS_DATA_LOCATION", "Indonesia"),
                ])
                .unwrap_err()
            ),
            "POS_PIN_PEPPER"
        );
        assert!(prod(&[]).unwrap().startup_warnings().is_empty());
    }

    #[test]
    fn startup_warnings_name_sandbox_keys_and_debug_logs() {
        let c = prod(&[
            ("POS_PAYMENT_MODE", "midtrans"),
            ("MIDTRANS_SERVER_KEY", "Mid-server-live-key"),
        ])
        .unwrap();
        assert!(c.startup_warnings().iter().any(|w| w.contains("SB-")));
        let c = dev(&[("POS_LOG", "info,pos_core=debug")]).unwrap();
        assert!(c.startup_warnings().iter().any(|w| w.contains("POS_LOG")));
    }

    #[test]
    fn for_cli_reads_only_three_variables() {
        // production without the server variables still works for `init` (2.11)
        let map: HashMap<&str, &str> = HashMap::from([("POS_COOKIE_SECURE", "0")]);
        let c = Config::for_cli(|k| map.get(k).map(|v| (*v).to_owned())).unwrap();
        assert_eq!(c.env, AppEnv::Production);
        assert_eq!(c.database_url, "sqlite://data/pos.db");
        assert!(c.pin_pepper.is_none());
        let map: HashMap<&str, &str> = HashMap::from([
            ("POS_ENV", "development"),
            ("POS_DATABASE_URL", "sqlite://x/y.db"),
            ("POS_PIN_PEPPER", PEPPER),
        ]);
        let c = Config::for_cli(|k| map.get(k).map(|v| (*v).to_owned())).unwrap();
        assert_eq!(c.env, AppEnv::Development);
        assert_eq!(c.database_url, "sqlite://x/y.db");
        assert_eq!(c.database_path(), Some(PathBuf::from("x/y.db")));
        assert_eq!(c.pin_pepper.unwrap().expose(), PEPPER);
        for (url, path) in [
            ("sqlite:///var/lib/pm/pos.db?mode=rwc", "/var/lib/pm/pos.db"),
            ("sqlite:pos.db", "pos.db"),
        ] {
            let map: HashMap<&str, &str> = HashMap::from([("POS_DATABASE_URL", url)]);
            let cli = Config::for_cli(|k| map.get(k).map(|v| (*v).to_owned())).unwrap();
            let server = dev(&[("POS_DATABASE_URL", url)]).unwrap();
            assert_eq!(cli.database_path(), Some(PathBuf::from(path)), "{url}");
            assert_eq!(
                cli.database_path(),
                server.database_path(),
                "same reading: {url}"
            );
        }
        let short: HashMap<&str, &str> = HashMap::from([("POS_PIN_PEPPER", "short")]);
        match Config::for_cli(|k| short.get(k).map(|v| (*v).to_owned())) {
            Err(ConfigError::Invalid { var, .. }) => assert_eq!(var, "POS_PIN_PEPPER"),
            Ok(_) => panic!("a short pepper is refused"),
        }
        let memory: HashMap<&str, &str> = HashMap::from([("POS_DATABASE_URL", "sqlite::memory:")]);
        assert!(Config::for_cli(|k| memory.get(k).map(|v| (*v).to_owned())).is_err());
    }

    #[test]
    fn pos_env() {
        assert_eq!(prod(&[]).unwrap().env, AppEnv::Production);
        assert_eq!(dev(&[]).unwrap().env, AppEnv::Development);
        assert_eq!(dev(&[("POS_ENV", "test")]).unwrap().env, AppEnv::Test);
        assert_eq!(AppEnv::Test.as_str(), "test");
        assert_eq!(
            var_of(dev(&[("POS_ENV", "staging")]).unwrap_err()),
            "POS_ENV"
        );
    }

    #[test]
    fn pos_seed_variables_are_not_read() {
        // 3.9.1 fixes the demo seed values and `init` takes CLI flags (2.11): the Phase 1
        // POS_SEED_* variables are ignored, even with values that used to be refused
        for var in [
            "POS_SEED_OWNER_PIN",
            "POS_SEED_CASHIER_PIN",
            "POS_SEED_KITCHEN_PIN",
            "POS_SEED_OUTLET_NAME",
            "POS_SEED_OUTLET_SLUG",
        ] {
            assert!(dev(&[(var, "x")]).is_ok(), "{var}");
        }
    }

    #[test]
    fn pos_upload_dir() {
        assert_eq!(dev(&[]).unwrap().upload_dir, PathBuf::from("data/uploads"));
        assert_eq!(
            dev(&[("POS_UPLOAD_DIR", "/srv/pos/uploads")])
                .unwrap()
                .upload_dir,
            PathBuf::from("/srv/pos/uploads")
        );
        // equal to or containing the database directory is refused (8.6)
        for bad in ["data", "./data", ".", "data/.."] {
            assert_eq!(
                var_of(dev(&[("POS_UPLOAD_DIR", bad)]).unwrap_err()),
                "POS_UPLOAD_DIR",
                "{bad}"
            );
        }
    }

    #[test]
    fn pos_log() {
        assert_eq!(
            dev(&[]).unwrap().log_filter,
            "info,sqlx=warn,tower_http=info"
        );
        assert_eq!(dev(&[("POS_LOG", "debug")]).unwrap().log_filter, "debug");
    }

    #[test]
    fn pos_trusted_proxies() {
        assert!(dev(&[]).unwrap().trusted_proxies.is_empty());
        let c = dev(&[("POS_TRUSTED_PROXIES", "127.0.0.1/32, ::1/128,10.0.0.0/8")]).unwrap();
        assert_eq!(c.trusted_proxies.len(), 3);
        let ten = c.trusted_proxies[2];
        assert!(ten.contains("10.20.30.40".parse().unwrap()));
        assert!(!ten.contains("11.0.0.1".parse().unwrap()));
        assert!(c.trusted_proxies[0].contains("::ffff:127.0.0.1".parse().unwrap()));
        assert!(c.trusted_proxies[1].contains("::1".parse().unwrap()));
        let bare = TrustedProxy::parse("192.168.1.10").unwrap();
        assert_eq!(bare.prefix_len, 32);
        for bad in ["10.0.0.0/33", "localhost", "::1/129"] {
            assert_eq!(
                var_of(dev(&[("POS_TRUSTED_PROXIES", bad)]).unwrap_err()),
                "POS_TRUSTED_PROXIES",
                "{bad}"
            );
        }
    }

    #[test]
    fn pos_sw_kill() {
        assert!(!dev(&[]).unwrap().sw_kill);
        assert!(dev(&[("POS_SW_KILL", "1")]).unwrap().sw_kill);
        assert_eq!(
            var_of(dev(&[("POS_SW_KILL", "2")]).unwrap_err()),
            "POS_SW_KILL"
        );
    }

    #[test]
    fn pos_read_pool_size() {
        assert_eq!(dev(&[]).unwrap().read_pool_size, 8);
        assert_eq!(
            dev(&[("POS_READ_POOL_SIZE", "32")]).unwrap().read_pool_size,
            32
        );
        for bad in ["0", "33", "x"] {
            assert_eq!(
                var_of(dev(&[("POS_READ_POOL_SIZE", bad)]).unwrap_err()),
                "POS_READ_POOL_SIZE"
            );
        }
    }

    #[test]
    fn pos_shutdown_grace_secs() {
        assert_eq!(dev(&[]).unwrap().shutdown_grace, Duration::from_secs(10));
        assert_eq!(
            dev(&[("POS_SHUTDOWN_GRACE_SECS", "60")])
                .unwrap()
                .shutdown_grace,
            Duration::from_secs(60)
        );
        assert_eq!(
            var_of(dev(&[("POS_SHUTDOWN_GRACE_SECS", "61")]).unwrap_err()),
            "POS_SHUTDOWN_GRACE_SECS"
        );
    }

    #[test]
    fn pos_backup_dir() {
        assert!(dev(&[]).unwrap().backup_dir.is_none());
        assert!(
            dev(&[("POS_BACKUP_DIR", "   ")])
                .unwrap()
                .backup_dir
                .is_none()
        );
        assert_eq!(
            dev(&[("POS_BACKUP_DIR", "/srv/backup")])
                .unwrap()
                .backup_dir,
            Some(PathBuf::from("/srv/backup"))
        );
    }

    #[test]
    fn production_defaults_are_valid_when_secure() {
        let c = prod(&[]).unwrap();
        assert_eq!(c.env, AppEnv::Production);
        assert!(!c.demo);
        assert_eq!(c.gateway_mode(), GatewayMode::Simulator);
        assert!(
            !format!("{c:?}").contains(PEPPER),
            "Debug must redact the pepper"
        );
    }
}
