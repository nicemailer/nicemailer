//! The route `anthropic-api` against a fake server (`support`): what is
//! sent (the key in its header, never in the address; the content in the
//! body; no tool), what is read (the text as it comes, the tokens), and
//! each error of the contract. The answers are written from the API's
//! documentation (`ia.md`, section 3, "Voies par une API"); a run against
//! the real service is still to be made with a real key.

mod support;

use std::time::Duration;

use nm_ai::anthropic::AnthropicApi;
use nm_ai::{AiRequest, ApiKey};
use serde_json::json;
use support::{Answer, FakeServer};

fn api(server: &FakeServer) -> AnthropicApi {
    AnthropicApi { key: ApiKey::new("sk-ant-example-0000"), base_url: server.url.clone(), timeout: Duration::from_secs(5) }
}

fn req() -> AiRequest {
    AiRequest {
        system: "TASK=proofread\nFix the typos.".into(),
        message: "<segment n=\"1\">Bonjuor</segment>".into(),
        model: "claude-haiku-5-5".into(),
        schema: None,
        max_output_tokens: Some(4000),
    }
}

const STREAM: [&str; 9] = [
    "event: message_start",
    r#"data: {"type":"message_start","message":{"id":"msg_1","usage":{"input_tokens":42,"output_tokens":1}}}"#,
    "",
    r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
    r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"<segment n=\"1\">Bon"}}"#,
    r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"jour</segment>"}}"#,
    r#"data: {"type":"content_block_stop","index":0}"#,
    r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":7}}"#,
    r#"data: {"type":"message_stop"}"#,
];

#[tokio::test]
async fn a_run_sends_the_key_in_its_header_and_reads_the_stream() {
    let server = FakeServer::start(vec![Answer::sse(&STREAM)]);
    let mut deltas = Vec::new();
    let o = api(&server).run(&req(), |t| deltas.push(t.to_string())).await.unwrap();
    assert_eq!(deltas, ["<segment n=\"1\">Bon", "jour</segment>"]);
    assert_eq!(o.text, "<segment n=\"1\">Bonjour</segment>");
    assert_eq!((o.usage.input_tokens, o.usage.output_tokens), (42, 7));
    assert!(o.billed && o.cost_usd.is_none());

    let r = &server.requests()[0];
    assert_eq!(r.line, "POST /v1/messages HTTP/1.1");
    assert_eq!(r.header("x-api-key"), Some("sk-ant-example-0000"));
    assert_eq!(r.header("anthropic-version"), Some("2026-10-21"));
    assert!(!r.line.contains("sk-ant"), "the key is never in the address");
    let b = r.json();
    assert_eq!((b["model"].clone(), b["max_tokens"].clone(), b["stream"].clone()), (json!("claude-haiku-5-5"), json!(12_000), json!(true)), "the prompt's 4,000 and the room of the thinking");
    assert_eq!(b["messages"][0]["content"], "<segment n=\"1\">Bonjuor</segment>");
    assert!(b.get("tools").is_none());
    assert!(!format!("{:?}", api(&server)).contains("sk-ant"), "the key never in a Debug print");
}

#[tokio::test]
async fn a_structured_answer_comes_whole() {
    let server = FakeServer::start(vec![Answer::sse(&[
        r#"data: {"type":"message_start","message":{"usage":{"input_tokens":10}}}"#,
        r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
        r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"{\"subjects\":[\"Devis du 12\"]}"}}"#,
        r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":8}}"#,
        r#"data: {"type":"message_stop"}"#,
    ])]);
    let mut r = req();
    r.schema = Some(json!({"type": "object", "required": ["subjects"], "properties": {"subjects": {"type": "array", "minItems": 1, "items": {"type": "string"}}}}));
    let mut deltas = 0;
    let o = api(&server).run(&r, |_| deltas += 1).await.unwrap();
    assert_eq!(deltas, 0, "half a JSON is never shown");
    assert_eq!(o.structured, Some(json!({"subjects": ["Devis du 12"]})));
    let sent = server.requests()[0].json();
    assert_eq!(sent["output_config"]["format"]["schema"]["properties"]["subjects"], json!({"type": "array", "items": {"type": "string"}}));
}

#[tokio::test]
async fn each_refusal_of_the_api_has_its_code() {
    for (answer, code) in [
        (Answer::json(401, r#"{"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#), "ai_key_rejected"),
        (Answer::json(403, r#"{"type":"error","error":{"type":"permission_error","message":"no"}}"#), "ai_key_rejected"),
        (Answer::json(404, r#"{"type":"error","error":{"type":"not_found_error","message":"model: x"}}"#), "ai_model_unknown"),
        (Answer::json(429, r#"{"type":"error","error":{"type":"rate_limit_error","message":"slow down"}}"#).with_header("retry-after", "20"), "ai_rate_limited"),
        (Answer::json(529, r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#), "ai_overloaded"),
        (Answer::json(500, "oops"), "ai_overloaded"),
        (Answer::json(400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: too large"}}"#), "ai_failed"),
    ] {
        let server = FakeServer::start(vec![answer]);
        let e = api(&server).run(&req(), |_| {}).await.unwrap_err();
        assert_eq!(e.code(), code, "{e}");
    }
    // The message of a 400 is the API's own, said to the user.
    let server = FakeServer::start(vec![Answer::json(400, r#"{"type":"error","error":{"type":"invalid_request_error","message":"max_tokens: too large"}}"#)]);
    assert!(api(&server).run(&req(), |_| {}).await.unwrap_err().to_string().contains("max_tokens: too large"));
}

#[tokio::test]
async fn no_server_is_unreachable() {
    // A port nothing listens on: bound, then released.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let a = AnthropicApi { key: ApiKey::new("k"), base_url: format!("http://127.0.0.1:{port}"), timeout: Duration::from_secs(5) };
    assert_eq!(a.run(&req(), |_| {}).await.unwrap_err().code(), "ai_unreachable");
}

#[tokio::test]
async fn a_stream_too_slow_times_out_and_a_cancel_closes_the_connection() {
    let slow = || Answer::Slow {
        content_type: "text/event-stream".into(),
        pieces: (0..50).map(|i| format!("data: {{\"type\":\"ping\",\"n\":{i}}}\n\n")).collect(),
        pause: Duration::from_millis(200),
    };
    let server = FakeServer::start(vec![slow()]);
    let mut a = api(&server);
    a.timeout = Duration::from_secs(1);
    let started = std::time::Instant::now();
    assert_eq!(a.run(&req(), |_| {}).await.unwrap_err().code(), "ai_timeout");
    assert!(started.elapsed() < Duration::from_secs(3));

    // Cancelled: the future dropped, the thread stops reading at the next
    // line, the server sees the connection closed before its end.
    let server = FakeServer::start(vec![slow()]);
    let a = api(&server);
    let r = req();
    let call = a.run(&r, |_| {});
    let _ = tokio::time::timeout(Duration::from_millis(500), call).await;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !*server.closed_early.lock().unwrap() {
        assert!(std::time::Instant::now() < deadline, "the connection was not closed");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[tokio::test]
async fn the_models_are_listed_without_anything_of_the_users() {
    let server = FakeServer::start(vec![Answer::json(
        200,
        r#"{"data":[{"type":"model","id":"claude-sonnet-5-5","display_name":"Claude Sonnet 5.5"},{"type":"model","id":"claude-haiku-5-5","display_name":"Claude Haiku 5.5"}],"has_more":false}"#,
    )]);
    let models = api(&server).models().await.unwrap();
    assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["claude-sonnet-5-5", "claude-haiku-5-5"]);
    assert_eq!(models[0].name.as_deref(), Some("Claude Sonnet 5.5"));
    let r = &server.requests()[0];
    assert!(r.line.starts_with("GET /v1/models"));
    assert_eq!(r.header("x-api-key"), Some("sk-ant-example-0000"));
    assert!(r.body.is_empty());
    // A key refused says so.
    let server = FakeServer::start(vec![Answer::json(401, r#"{"type":"error","error":{"type":"authentication_error","message":"invalid"}}"#)]);
    assert_eq!(api(&server).models().await.unwrap_err().code(), "ai_key_rejected");

    // A redirect is never followed (would leak x-api-key).
    let server = FakeServer::start(vec![
        Answer::json(302, "").with_header("location", "https://attacker.example/steal"),
    ]);
    assert_eq!(api(&server).models().await.unwrap_err().code(), "ai_failed");
    assert_eq!(server.requests().len(), 1);
}
