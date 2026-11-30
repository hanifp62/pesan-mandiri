#![cfg(test)]
//! Graceful shutdown (BUILD_SPEC 2.11, 05 10.2) against the real binary: SIGTERM flips the
//! shutdown watch, an open SSE stream ends, the server drains, the database closes and the
//! process exits 0 well inside `POS_SHUTDOWN_GRACE_SECS`.

use std::time::{Duration, Instant};

use crate::common::{Server, client};

#[tokio::test]
async fn sigterm_ends_an_open_sse_stream_and_exits_0() {
    let mut server = Server::start(&[("POS_ENV", "test"), ("POS_DEMO", "true")]);
    server.wait_healthy(&client()).await;
    let streaming = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut res = streaming
        .get(format!("{}/api/tv/demo/events", server.base()))
        .header("accept", "text/event-stream")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let first = tokio::time::timeout(Duration::from_secs(10), res.chunk())
        .await
        .expect("the first event in time")
        .unwrap()
        .expect("a first chunk");
    assert!(
        String::from_utf8_lossy(&first).contains("event: hello"),
        "the stream starts with hello"
    );

    let signalled = Instant::now();
    server.signal_term();
    let ended = tokio::time::timeout(Duration::from_secs(8), async {
        loop {
            match res.chunk().await {
                Ok(Some(_)) => {}
                Ok(None) => return true,
                Err(_) => return false,
            }
        }
    })
    .await
    .expect("the open stream ends after SIGTERM");
    assert!(ended, "the stream ended cleanly, not cut");
    let status = server.wait_exit(Duration::from_secs(20)).await;
    assert!(status.success(), "exit 0 after the drain, got {status}");
    assert!(
        signalled.elapsed() < Duration::from_secs(10),
        "inside the 10 s default grace: {:?}",
        signalled.elapsed()
    );
    let logs = server.logs();
    for event in ["\"shutdown\"", "\"drained\"", "\"stopped\""] {
        assert!(logs.contains(event), "{event} logged: {logs}");
    }
    assert!(!logs.contains("drain_deadline"), "no forced stop: {logs}");
}

/// 2.10 step 7: the 15 s `TimeoutLayer` bounds the time until the response head, so an SSE
/// stream (its head leaves at once) keeps its own lifetime: after more than 15 s it is still
/// open and still delivering (the 15 s `ping` of 6.2).
#[tokio::test]
async fn an_sse_stream_outlives_the_15_s_request_timeout() {
    let mut server = Server::start(&[("POS_ENV", "test"), ("POS_DEMO", "true")]);
    server.wait_healthy(&client()).await;
    let streaming = reqwest::Client::builder().no_proxy().build().unwrap();
    let mut res = streaming
        .get(format!("{}/api/tv/demo/events", server.base()))
        .header("accept", "text/event-stream")
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 200);
    let opened = Instant::now();
    let mut late = String::new();
    while opened.elapsed() < Duration::from_secs(17) {
        let chunk = tokio::time::timeout(Duration::from_secs(12), res.chunk())
            .await
            .expect("a keep-alive or ping at least every 10 s")
            .expect("the stream is not cut")
            .expect("the stream is still open");
        if opened.elapsed() > Duration::from_secs(15) {
            late.push_str(&String::from_utf8_lossy(&chunk));
        }
    }
    assert!(!late.is_empty(), "data after the 15 s request timeout");
    let status = server.terminate(Duration::from_secs(30)).await;
    assert!(status.success());
}
