//! The real Anthropic client against a local mock of the Messages API: success,
//! retry on overload, no retry on client errors, and timeouts.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use axum::{Json, Router, http::StatusCode, routing::post};
use pathfinder::llm::{Anthropic, Llm, LlmError, Prompt};
use serde_json::{Value, json};

/// Serve `handler` on a random local port; returns the Messages URL.
async fn mock(router: Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let addr = listener.local_addr().expect("addr");
    tokio::spawn(async move {
        axum::serve(listener, router).await.expect("mock server");
    });
    format!("http://{addr}/v1/messages")
}

fn client(url: String, timeout: Duration) -> Anthropic {
    Anthropic::new("test-key".into(), "test-model".into(), timeout)
        .expect("client")
        .with_url(url)
}

fn prompt() -> Prompt {
    Prompt {
        system: "system".into(),
        user: "user".into(),
        max_tokens: 50,
    }
}

fn reply(text: &str) -> Json<Value> {
    Json(json!({ "content": [{ "type": "text", "text": text }] }))
}

#[tokio::test]
async fn returns_the_text_of_a_successful_reply() {
    let url = mock(Router::new().route(
        "/v1/messages",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["model"], "test-model");
            assert_eq!(body["messages"][0]["content"], "user");
            reply("{\"ok\":true}")
        }),
    ))
    .await;
    let text = client(url, Duration::from_secs(5))
        .complete(&prompt())
        .await
        .expect("success");
    assert_eq!(text, "{\"ok\":true}");
}

#[tokio::test]
async fn retries_once_when_overloaded() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let url = mock(Router::new().route(
        "/v1/messages",
        post(move || {
            let counter = counter.clone();
            async move {
                if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err((StatusCode::from_u16(529).expect("status"), "overloaded"))
                } else {
                    Ok(reply("second time lucky"))
                }
            }
        }),
    ))
    .await;
    let text = client(url, Duration::from_secs(5))
        .complete(&prompt())
        .await
        .expect("success after retry");
    assert_eq!(text, "second time lucky");
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn does_not_retry_a_bad_request() {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = calls.clone();
    let url = mock(Router::new().route(
        "/v1/messages",
        post(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            async { (StatusCode::BAD_REQUEST, "invalid model") }
        }),
    ))
    .await;
    let err = client(url, Duration::from_secs(5))
        .complete(&prompt())
        .await
        .expect_err("client error");
    assert!(matches!(err, LlmError::Http { status: 400, .. }));
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn gives_up_after_timeouts() {
    let url = mock(Router::new().route(
        "/v1/messages",
        post(|| async {
            tokio::time::sleep(Duration::from_secs(2)).await;
            reply("too late")
        }),
    ))
    .await;
    let err = client(url, Duration::from_millis(100))
        .complete(&prompt())
        .await
        .expect_err("timeout");
    assert!(matches!(err, LlmError::Timeout(_)), "{err:?}");
}
