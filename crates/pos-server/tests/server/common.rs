#![cfg(test)]
//! Shared helpers: requests through `pos_server::app`, and the real binary on a fresh data
//! directory and an ephemeral port.

use std::io::{BufRead as _, BufReader};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, Response, header};
use pos_core::testing::TestApp;
use tower::ServiceExt as _;

/// `Host` of the `TestApp` origin.
pub const HOST: &str = "localhost:8080";
/// The `TestApp` origin (`POS_PUBLIC_BASE_URL`).
pub const ORIGIN: &str = pos_core::testing::TEST_ORIGIN;

/// 8.G HTML policy, exact.
pub const HTML_CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; font-src 'self'; connect-src 'self'; media-src 'self'; manifest-src 'self'; worker-src 'self'; form-action 'self'; frame-ancestors 'none'; base-uri 'none'; object-src 'none'; require-trusted-types-for 'script'; trusted-types pm-sw";
/// 8.G `Permissions-Policy` sets, exact.
pub const PERMISSIONS_DEFAULT: &str =
    "camera=(), microphone=(), geolocation=(), payment=(), usb=()";
pub const PERMISSIONS_KASIR: &str =
    "camera=(self), microphone=(), geolocation=(), payment=(), usb=()";
pub const PERMISSIONS_TV: &str = "camera=(), microphone=(), geolocation=(), payment=(), usb=(), fullscreen=(self), screen-wake-lock=(self)";

/// The full application router over a `TestApp` state.
pub fn router(app: &TestApp) -> Router {
    pos_server::app(app.state.clone()).expect("pos_server::app")
}

/// Sends one request through the router.
pub async fn send(router: &Router, req: Request<Body>) -> Response<Body> {
    router
        .clone()
        .oneshot(req)
        .await
        .expect("infallible router")
}

/// A request with the `TestApp` `Host` and the given extra headers.
pub fn request(method: &str, uri: &str, headers: &[(&str, &str)], body: Body) -> Request<Body> {
    let mut b = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, HOST);
    for (name, value) in headers {
        b = b.header(*name, *value);
    }
    b.body(body).expect("request")
}

/// A header value as text (`None` when absent).
pub fn header_of<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name).and_then(|v| v.to_str().ok())
}

/// Every 8.G header that applies to all responses, plus the absence of the never-sent ones.
pub fn assert_every_response_headers(h: &HeaderMap, what: &str) {
    assert_eq!(
        header_of(h, "x-content-type-options"),
        Some("nosniff"),
        "{what}"
    );
    assert_eq!(
        header_of(h, "referrer-policy"),
        Some("same-origin"),
        "{what}"
    );
    assert!(h.get("server").is_none(), "{what}: no Server");
    assert!(h.get("x-powered-by").is_none(), "{what}: no X-Powered-By");
    assert!(
        h.keys().all(|k| !k.as_str().starts_with("access-control-")),
        "{what}: no CORS header"
    );
    let rid = header_of(h, "x-request-id").unwrap_or_default();
    assert_eq!(rid.len(), 36, "{what}: x-request-id is a UUID, got {rid:?}");
}

/// The 8.G HTML set with a page's `Permissions-Policy`.
pub fn assert_html_headers(h: &HeaderMap, permissions: &str, what: &str) {
    assert_every_response_headers(h, what);
    assert!(
        header_of(h, "content-type").is_some_and(|v| v.starts_with("text/html")),
        "{what}: HTML"
    );
    assert_eq!(
        h.get_all("content-security-policy").iter().count(),
        1,
        "{what}: one CSP"
    );
    assert_eq!(
        header_of(h, "content-security-policy"),
        Some(HTML_CSP),
        "{what}"
    );
    assert_eq!(header_of(h, "x-frame-options"), Some("DENY"), "{what}");
    assert_eq!(
        header_of(h, "cross-origin-opener-policy"),
        Some("same-origin"),
        "{what}"
    );
    assert_eq!(h.get_all("permissions-policy").iter().count(), 1, "{what}");
    assert_eq!(
        header_of(h, "permissions-policy"),
        Some(permissions),
        "{what}"
    );
    assert!(
        h.get("strict-transport-security").is_none(),
        "{what}: HSTS is opt-in"
    );
}

/// The body as text.
pub async fn text(res: Response<Body>) -> String {
    let bytes = axum::body::to_bytes(res.into_body(), 16 * 1024 * 1024)
        .await
        .expect("body");
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The body as JSON.
pub async fn json(res: Response<Body>) -> serde_json::Value {
    let bytes = axum::body::to_bytes(res.into_body(), 16 * 1024 * 1024)
        .await
        .expect("body");
    serde_json::from_slice(&bytes).expect("json body")
}

/// A free TCP port on 127.0.0.1.
pub fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .and_then(|l| l.local_addr())
        .expect("free port")
        .port()
}

/// The binary with an empty environment plus `envs`, run inside `dir` (so no `.env` is near).
pub fn binary(dir: &Path, envs: &[(&str, String)]) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_pesan-mandiri"));
    cmd.env_clear()
        .current_dir(dir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    cmd
}

/// `POS_DATABASE_URL` and `POS_UPLOAD_DIR` inside `dir` (database directory `data/`).
pub fn data_env(dir: &Path) -> Vec<(&'static str, String)> {
    vec![
        (
            "POS_DATABASE_URL",
            format!("sqlite://{}", dir.join("data").join("pos.db").display()),
        ),
        ("POS_UPLOAD_DIR", dir.join("uploads").display().to_string()),
    ]
}

/// Collects a pipe into a shared string on a thread.
fn collect(pipe: impl std::io::Read + Send + 'static) -> Arc<Mutex<String>> {
    let out = Arc::new(Mutex::new(String::new()));
    let sink = Arc::clone(&out);
    std::thread::spawn(move || {
        for line in BufReader::new(pipe).lines().map_while(Result::ok) {
            if let Ok(mut s) = sink.lock() {
                s.push_str(&line);
                s.push('\n');
            }
        }
    });
    out
}

/// What a finished run of the binary left.
pub struct Finished {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Runs the command to its end (at most `limit`; a run that does not end is killed and fails
/// the test, so a configuration that should be refused can never hang the suite).
pub fn run_to_end(mut cmd: Command, stdin: Option<&str>, limit: Duration) -> Finished {
    if stdin.is_some() {
        cmd.stdin(Stdio::piped());
    }
    let mut child = cmd.spawn().expect("spawn pesan-mandiri");
    if let Some(input) = stdin {
        use std::io::Write as _;
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(input.as_bytes()).expect("write stdin");
    }
    let stdout = collect(child.stdout.take().expect("stdout"));
    let stderr = collect(child.stderr.take().expect("stderr"));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            break status;
        }
        if started.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            panic!(
                "pesan-mandiri did not exit within {limit:?}; stderr: {}",
                stderr.lock().map(|s| s.clone()).unwrap_or_default()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    // let the reader threads drain the pipes
    std::thread::sleep(Duration::from_millis(50));
    let read = |s: &Arc<Mutex<String>>| s.lock().map(|s| s.clone()).unwrap_or_default();
    Finished {
        status,
        stdout: read(&stdout),
        stderr: read(&stderr),
    }
}

/// A running server process; killed on drop (every server a test starts is stopped).
pub struct Server {
    child: Child,
    pub port: u16,
    pub dir: tempfile::TempDir,
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
}

impl Server {
    /// Starts the binary on a fresh data directory and a free port with `POS_BIND` and
    /// `POS_PUBLIC_BASE_URL` set to `http://127.0.0.1:<port>`; `envs` come on top.
    pub fn start(envs: &[(&str, &str)]) -> Self {
        Self::start_in(tempfile::tempdir().expect("tempdir"), envs)
    }

    /// As [`Server::start`] with a given data directory (a restart on the same database).
    pub fn start_in(dir: tempfile::TempDir, envs: &[(&str, &str)]) -> Self {
        let port = free_port();
        let mut all: Vec<(&str, String)> = data_env(dir.path());
        all.push(("POS_BIND", format!("127.0.0.1:{port}")));
        all.push(("POS_PUBLIC_BASE_URL", format!("http://127.0.0.1:{port}")));
        for (k, v) in envs {
            all.retain(|(name, _)| name != k);
            all.push((*k, (*v).to_owned()));
        }
        let mut child = binary(dir.path(), &all)
            .spawn()
            .expect("spawn pesan-mandiri");
        let stdout = collect(child.stdout.take().expect("stdout"));
        let stderr = collect(child.stderr.take().expect("stderr"));
        Self {
            child,
            port,
            dir,
            stdout,
            stderr,
        }
    }

    /// `http://127.0.0.1:<port>`.
    pub fn base(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The JSON log lines so far.
    pub fn logs(&self) -> String {
        self.stdout.lock().map(|s| s.clone()).unwrap_or_default()
    }

    /// Waits until `/healthz` answers 200 (at most 60 s; fails with the logs otherwise).
    pub async fn wait_healthy(&mut self, client: &reqwest::Client) {
        let started = Instant::now();
        loop {
            if let Ok(res) = client.get(format!("{}/healthz", self.base())).send().await
                && res.status() == 200
            {
                return;
            }
            if let Ok(Some(status)) = self.child.try_wait() {
                panic!(
                    "server exited early with {status}; stderr: {}; logs: {}",
                    self.stderr.lock().map(|s| s.clone()).unwrap_or_default(),
                    self.logs()
                );
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "server not healthy within 60 s; logs: {}",
                self.logs()
            );
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    /// Sends SIGTERM (the graceful shutdown of 2.11) without waiting.
    pub fn signal_term(&self) {
        let pid = self.child.id().to_string();
        let sent = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .expect("kill -TERM");
        assert!(sent.success(), "SIGTERM delivered");
    }

    /// Sends SIGTERM and waits for the exit (at most `limit`).
    pub async fn terminate(&mut self, limit: Duration) -> ExitStatus {
        self.signal_term();
        self.wait_exit(limit).await
    }

    /// Waits for the process to end on its own (at most `limit`).
    pub async fn wait_exit(&mut self, limit: Duration) -> ExitStatus {
        let started = Instant::now();
        loop {
            if let Some(status) = self.child.try_wait().expect("try_wait") {
                return status;
            }
            assert!(
                started.elapsed() < limit,
                "server did not exit within {limit:?}; logs: {}",
                self.logs()
            );
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Stops the process and hands back the data directory for a restart.
    pub async fn stop_keep_dir(mut self) -> tempfile::TempDir {
        let status = self.terminate(Duration::from_secs(30)).await;
        assert!(status.success(), "clean shutdown, got {status}");
        let dir = tempfile::tempdir().expect("tempdir");
        std::mem::replace(&mut self.dir, dir)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Ok(None) = self.child.try_wait() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

/// An HTTP client for the binary tests (no proxy, 10 s per request).
pub fn client() -> reqwest::Client {
    reqwest::Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(10))
        .build()
        .expect("client")
}
