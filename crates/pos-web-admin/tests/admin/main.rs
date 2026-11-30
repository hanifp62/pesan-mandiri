#![cfg(test)]
//! Route tests of the admin pages and the `/api/admin/**` routes (BUILD_SPEC 5.5, 12.6) on
//! `TestApp` (docs/impl/core-contract.md 2.8): every response comes from
//! `pos_web_admin::router()` through `tower::ServiceExt::oneshot`, with the demo outlet, the
//! fixed clock (2026-11-27 10:00 WIB) and the simulator gateway. No-JS forms are sent the way a
//! browser sends them: the session cookie only (no `X-CSRF-Token` header), `_csrf` as the first
//! field.

mod access;
mod forms;
mod pages;
mod photo;
mod report;
mod settings;
mod tables;

use std::fmt::Write as _;

use axum::Router;
use axum::body::Body;
use axum::http::{Request, header};
use axum::response::Response;
use pos_core::testing::{TEST_ORIGIN, TestApp, TestSession, read_json, read_text};
use serde_json::Value;
use tower::ServiceExt;

/// The business date of the fixed test clock.
pub(crate) const DATE: &str = "2026-11-27";

/// The demo router on a fresh `TestApp`.
pub(crate) struct Admin {
    pub(crate) app: TestApp,
    router: Router,
}

impl Admin {
    pub(crate) async fn new() -> Self {
        let app = TestApp::new().await;
        let router = pos_web_admin::router().with_state(app.state.clone());
        Self { app, router }
    }

    pub(crate) async fn send(&self, req: Request<Body>) -> Response {
        self.router.clone().oneshot(req).await.unwrap()
    }

    /// A same-origin GET, with the session cookie when `who` is given.
    pub(crate) async fn get(&self, uri: &str, who: Option<&TestSession>) -> Response {
        let req = self.app.get(uri);
        let req = match who {
            Some(s) => TestApp::with_session(req, s),
            None => req,
        };
        self.send(req).await
    }

    /// A JSON API call with the cookie and `X-CSRF-Token`.
    pub(crate) async fn api(
        &self,
        method: &str,
        uri: &str,
        body: Value,
        who: &TestSession,
    ) -> Response {
        self.send(TestApp::with_session(self.app.json(method, uri, body), who))
            .await
    }

    /// A JSON API call with an `Idempotency-Key`.
    pub(crate) async fn api_idem(
        &self,
        uri: &str,
        body: Value,
        who: &TestSession,
        key: &str,
    ) -> Response {
        let req = TestApp::with_session(self.app.json("POST", uri, body), who);
        let (req, _) = TestApp::with_idempotency_key(req, Some(key));
        self.send(req).await
    }

    /// JSON of a GET that must succeed.
    pub(crate) async fn read(&self, uri: &str, who: &TestSession) -> Value {
        let res = self.get(uri, Some(who)).await;
        assert_eq!(res.status(), 200, "GET {uri}");
        read_json(res).await
    }

    /// A no-JS form post: `_csrf` of the session first, then `pairs`.
    pub(crate) async fn form(
        &self,
        uri: &str,
        who: &TestSession,
        pairs: &[(&str, &str)],
    ) -> Response {
        let mut all = vec![("_csrf", who.csrf_token.as_str())];
        all.extend_from_slice(pairs);
        self.post_raw(
            uri,
            Some(who),
            "application/x-www-form-urlencoded",
            encode(&all).into_bytes(),
        )
        .await
    }

    /// A browser-style POST: cookie only (no CSRF header), same-origin headers.
    pub(crate) async fn post_raw(
        &self,
        uri: &str,
        who: Option<&TestSession>,
        content_type: &str,
        body: Vec<u8>,
    ) -> Response {
        let mut builder = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, content_type)
            .header("sec-fetch-site", "same-origin")
            .header(header::ORIGIN, TEST_ORIGIN)
            .header(header::HOST, "localhost:8080");
        if let Some(s) = who {
            builder = builder.header(header::COOKIE, s.cookie.as_str());
        }
        self.send(builder.body(Body::from(body)).unwrap()).await
    }

    /// A multipart POST; `api` adds the `X-CSRF-Token` header as `api.js` does.
    pub(crate) async fn multipart(
        &self,
        uri: &str,
        who: &TestSession,
        parts: &[Part<'_>],
        api: bool,
    ) -> Response {
        let (content_type, body) = multipart(parts);
        let mut builder = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::CONTENT_TYPE, content_type)
            .header("sec-fetch-site", "same-origin")
            .header(header::ORIGIN, TEST_ORIGIN)
            .header(header::HOST, "localhost:8080")
            .header(header::COOKIE, who.cookie.as_str());
        if api {
            builder = builder.header("x-csrf-token", who.csrf_token.as_str());
        }
        self.send(builder.body(Body::from(body)).unwrap()).await
    }
}

/// One part of a multipart body.
pub(crate) enum Part<'a> {
    Text(&'a str, &'a str),
    File(&'a str, &'a str, &'a str, &'a [u8]),
}

const BOUNDARY: &str = "pm-test-boundary-7MA4YWxkTrZu0gW";

/// `(content type, body)` of a `multipart/form-data` request with the parts in order.
pub(crate) fn multipart(parts: &[Part<'_>]) -> (String, Vec<u8>) {
    let mut body = Vec::new();
    for part in parts {
        body.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        match part {
            Part::Text(name, value) => {
                body.extend_from_slice(
                    format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n")
                        .as_bytes(),
                );
            }
            Part::File(name, filename, content_type, bytes) => {
                body.extend_from_slice(
                    format!(
                        "Content-Disposition: form-data; name=\"{name}\"; filename=\"{filename}\"\r\nContent-Type: {content_type}\r\n\r\n"
                    )
                    .as_bytes(),
                );
                body.extend_from_slice(bytes);
                body.extend_from_slice(b"\r\n");
            }
        }
    }
    body.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={BOUNDARY}"), body)
}

/// `application/x-www-form-urlencoded` of `pairs`, in order.
pub(crate) fn encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", escape(k), escape(v)))
        .collect::<Vec<_>>()
        .join("&")
}

fn escape(raw: &str) -> String {
    let mut out = String::new();
    for b in raw.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            _ => {
                let _ = write!(out, "%{b:02X}");
            }
        }
    }
    out
}

/// A response header as text ("" when absent).
pub(crate) fn header_of(res: &Response, name: &str) -> String {
    res.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// The `Location` of a redirect.
pub(crate) fn location(res: &Response) -> String {
    header_of(res, "location")
}

/// The `error.code` of a JSON error body.
pub(crate) async fn code(res: Response) -> String {
    read_json(res).await["error"]["code"]
        .as_str()
        .unwrap_or_default()
        .to_owned()
}

/// An HTML response: asserts the status and the content type, returns the body.
pub(crate) async fn html(res: Response, status: u16, what: &str) -> String {
    assert_eq!(res.status(), status, "{what}: status");
    assert!(
        header_of(&res, "content-type").starts_with("text/html"),
        "{what}: an HTML page, got {}",
        header_of(&res, "content-type")
    );
    read_text(res).await
}

/// The rows of a 5.10 CSV body (BOM dropped, every cell unquoted).
pub(crate) fn csv_rows(body: &str) -> Vec<Vec<String>> {
    let body = body.strip_prefix('\u{feff}').unwrap_or(body);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut chars = body.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    cell.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                cell.push(c);
            }
            continue;
        }
        match c {
            '"' => quoted = true,
            ',' => row.push(std::mem::take(&mut cell)),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            _ => cell.push(c),
        }
    }
    rows
}

/// A 2 x 2 RGB PNG (valid magic bytes, decodable).
pub(crate) const PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x08, 0x02, 0x00, 0x00, 0x00, 0xfd, 0xd4, 0x9a,
    0x73, 0x00, 0x00, 0x00, 0x10, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x38, 0x11, 0xa0, 0x01,
    0x44, 0x0c, 0x10, 0x0a, 0x00, 0x25, 0x8e, 0x05, 0x01, 0xa9, 0x33, 0x71, 0xc8, 0x00, 0x00, 0x00,
    0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

#[test]
fn helpers_encode_and_parse() {
    assert_eq!(
        encode(&[("_csrf", "a b"), ("price", "6.500"), ("x", "é&=")]),
        "_csrf=a+b&price=6.500&x=%C3%A9%26%3D"
    );
    let rows = csv_rows("\u{feff}\"a\",\"b \"\"c\"\", d\"\r\n\"1\",\"\"\r\n");
    assert_eq!(rows, vec![vec!["a", "b \"c\", d"], vec!["1", ""]]);
    let (content_type, body) = multipart(&[
        Part::Text("_csrf", "t"),
        Part::File("photo", "a.png", "image/png", PNG),
    ]);
    assert!(content_type.starts_with("multipart/form-data; boundary="));
    let text = String::from_utf8_lossy(&body);
    assert!(text.find("name=\"_csrf\"") < text.find("name=\"photo\""));
}
