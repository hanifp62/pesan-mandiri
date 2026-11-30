//! Request helpers shared by the route tests.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use pos_core::testing::{TEST_ORIGIN, TestApp, TestSession, read_json, read_text};
use serde_json::Value;
use tower::ServiceExt;

/// The staff router on the app's state, answering one request.
pub(crate) async fn send(app: &TestApp, req: Request<Body>) -> Response {
    pos_web_staff::router()
        .with_state(app.state.clone())
        .oneshot(req)
        .await
        .unwrap()
}

/// A same-origin request with any method, content type and body (no session).
pub(crate) fn raw(method: &str, uri: &str, content_type: &str, body: &str) -> Request<Body> {
    Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, content_type)
        .header("sec-fetch-site", "same-origin")
        .header(header::ORIGIN, TEST_ORIGIN)
        .header(header::HOST, "localhost:8080")
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// A same-origin form post (`application/x-www-form-urlencoded`).
pub(crate) fn form(uri: &str, body: &str) -> Request<Body> {
    raw("POST", uri, "application/x-www-form-urlencoded", body)
}

/// Adds a `Cookie` header (several pairs joined with `; `).
pub(crate) fn with_cookie(mut req: Request<Body>, cookie: &str) -> Request<Body> {
    req.headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    req
}

/// Adds only the session cookie (no `X-CSRF-Token`).
pub(crate) fn with_cookie_only(req: Request<Body>, s: &TestSession) -> Request<Body> {
    with_cookie(req, &s.cookie)
}

/// Adds any header.
pub(crate) fn with_header(
    mut req: Request<Body>,
    name: &'static str,
    value: &str,
) -> Request<Body> {
    req.headers_mut().insert(name, value.parse().unwrap());
    req
}

/// A JSON request with the session (cookie and `X-CSRF-Token`).
pub(crate) fn api(
    app: &TestApp,
    s: &TestSession,
    method: &str,
    uri: &str,
    body: Value,
) -> Request<Body> {
    TestApp::with_session(app.json(method, uri, body), s)
}

/// A JSON request with the session and a fresh `Idempotency-Key`.
pub(crate) fn api_idem(
    app: &TestApp,
    s: &TestSession,
    method: &str,
    uri: &str,
    body: Value,
) -> (Request<Body>, String) {
    TestApp::with_idempotency_key(api(app, s, method, uri, body), None)
}

/// A GET with the session.
pub(crate) fn get(app: &TestApp, s: &TestSession, uri: &str) -> Request<Body> {
    TestApp::with_session(app.get(uri), s)
}

/// A header value as text (empty when absent).
pub(crate) fn header_of(res: &Response, name: &str) -> String {
    res.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_owned()
}

/// Every `Set-Cookie` value.
pub(crate) fn set_cookies(res: &Response) -> Vec<String> {
    res.headers()
        .get_all(header::SET_COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::to_owned)
        .collect()
}

/// The `name=value` pair of the `Set-Cookie` header for `name` (attributes dropped).
pub(crate) fn cookie_pair(res: &Response, name: &str) -> Option<String> {
    set_cookies(res).into_iter().find_map(|c| {
        let pair = c.split(';').next().unwrap_or_default().trim().to_owned();
        pair.starts_with(&format!("{name}=")).then_some(pair)
    })
}

/// The value of the first `<input ... name="{name}" value="...">` in a page.
pub(crate) fn input_value(html: &str, name: &str) -> Option<String> {
    let marker = format!("name=\"{name}\"");
    let at = html.find(&marker)?;
    let tag_start = html[..at].rfind('<')?;
    let tag_end = at + html[at..].find('>')?;
    let tag = &html[tag_start..tag_end];
    let v = tag.find("value=\"")? + "value=\"".len();
    let len = tag[v..].find('"')?;
    Some(tag[v..v + len].to_owned())
}

/// The opening tag of the element whose `id` is `id` (`<input ... id="lg-pin" ...>`).
pub(crate) fn tag_with_id(html: &str, id: &str) -> Option<String> {
    let at = html.find(&format!(" id=\"{id}\""))?;
    let start = html[..at].rfind('<')?;
    let end = at + html[at..].find('>')?;
    Some(html[start..=end].to_owned())
}

/// Status and JSON body.
pub(crate) async fn json_of(res: Response) -> (StatusCode, Value) {
    let status = res.status();
    (status, read_json(res).await)
}

/// Status and text body.
pub(crate) async fn text_of(res: Response) -> (StatusCode, String) {
    let status = res.status();
    (status, read_text(res).await)
}

/// The `error.code` of a JSON error body.
pub(crate) fn code(body: &Value) -> &str {
    body["error"]["code"].as_str().unwrap_or_default()
}

/// Asserts a JSON error answer.
pub(crate) async fn assert_error(res: Response, status: StatusCode, error_code: &str) {
    let (got, body) = json_of(res).await;
    assert_eq!(got, status, "{body}");
    assert_eq!(code(&body), error_code, "{body}");
}

/// The keys of every object in a JSON value, recursively.
pub(crate) fn all_keys(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(map) => {
            for (k, child) in map {
                out.push(k.clone());
                all_keys(child, out);
            }
        }
        Value::Array(items) => {
            for child in items {
                all_keys(child, out);
            }
        }
        _ => {}
    }
}

/// Every string in a JSON value, recursively.
pub(crate) fn all_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Object(map) => map.values().for_each(|c| all_strings(c, out)),
        Value::Array(items) => items.iter().for_each(|c| all_strings(c, out)),
        _ => {}
    }
}

/// The JSON island `<script type="application/json" id="{id}">` of a page.
pub(crate) fn island(html: &str, id: &str) -> Value {
    let marker = format!("id=\"{id}\"");
    let at = html
        .find(&marker)
        .unwrap_or_else(|| panic!("island {id} missing"));
    let open = at + html[at..].find('>').unwrap() + 1;
    let close = open + html[open..].find("</script>").unwrap();
    serde_json::from_str(&html[open..close]).unwrap()
}
