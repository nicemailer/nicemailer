//! The routes `openai-api`, `mistral-api`, `openai-compatible`,
//! `gemini-api` and `ollama` against a fake server (`support`): what is
//! sent, what is read, the refusals. The answers are written from each
//! API's documentation (`ia.md`, section 3, "Voies par une API"); a run
//! against each real service is still to be made.

mod support;

use std::time::Duration;

use nm_ai::chat_completions::{ChatCompletions, Flavor};
use nm_ai::gemini::GeminiApi;
use nm_ai::ollama::Ollama;
use nm_ai::{AiRequest, ApiKey};
use serde_json::json;
use support::{Answer, FakeServer};

fn req(model: &str) -> AiRequest {
    AiRequest { system: "TASK=summarize-thread\nSummarize.".into(), message: "<mail>Bonjour</mail>".into(), model: model.into(), schema: None, max_output_tokens: Some(800) }
}

fn chat(server: &FakeServer, flavor: Flavor, key: Option<&str>) -> ChatCompletions {
    ChatCompletions {
        flavor,
        base_url: format!("{}/v1", server.url),
        key: key.map(ApiKey::new),
        name: "ChatGPT".into(),
        billed: flavor != Flavor::Compatible,
        timeout: Duration::from_secs(5),
    }
}

const CHAT_STREAM: [&str; 5] = [
    r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":"Un "},"finish_reason":null}]}"#,
    r#"data: {"choices":[{"index":0,"delta":{"content":"devis."},"finish_reason":null}]}"#,
    r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
    r#"data: {"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":3}}"#,
    "data: [DONE]",
];

#[tokio::test]
async fn openai_gets_its_key_as_a_bearer_and_streams() {
    let server = FakeServer::start(vec![Answer::sse(&CHAT_STREAM)]);
    let mut deltas = Vec::new();
    let o = chat(&server, Flavor::OpenAi, Some("sk-example-0000")).run(&req("gpt-5"), |t| deltas.push(t.to_string())).await.unwrap();
    assert_eq!((deltas, o.text.as_str(), o.usage.output_tokens, o.billed), (vec!["Un ".to_string(), "devis.".to_string()], "Un devis.", 3, true));
    let r = &server.requests()[0];
    assert_eq!(r.line, "POST /v1/chat/completions HTTP/1.1");
    assert_eq!(r.header("authorization"), Some("Bearer sk-example-0000"));
    assert!(!r.line.contains("sk-example"));
    assert_eq!(r.json()["max_completion_tokens"], 8_800);
}

#[tokio::test]
async fn a_compatible_server_without_key_gets_no_authorization_and_a_second_try_without_the_schema() {
    let server = FakeServer::start(vec![
        Answer::json(400, r#"{"error":{"message":"Unknown field: response_format"}}"#),
        Answer::sse(&[
            r#"data: {"choices":[{"delta":{"content":"{\"summary\":\"Un devis.\",\"actions\":[]}"},"finish_reason":"stop"}]}"#,
            "data: [DONE]",
        ]),
    ]);
    let mut r = req("mistral-small");
    r.schema = Some(json!({"type": "object", "required": ["summary"], "properties": {"summary": {"type": "string"}, "actions": {"type": "array", "items": {"type": "string"}}}}));
    let o = chat(&server, Flavor::Compatible, None).run(&r, |_| {}).await.unwrap();
    assert_eq!(o.structured, Some(json!({"summary": "Un devis.", "actions": []})));
    assert!(!o.billed);
    let sent = server.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|s| s.header("authorization").is_none()));
    assert!(sent[0].json().get("response_format").is_some());
    assert!(sent[1].json().get("response_format").is_none());
    let retry_sys = sent[1].json()["messages"][0]["content"].as_str().unwrap().to_string();
    assert!(retry_sys.contains("JSON Schema:") && retry_sys.contains("\"summary\""), "retry must include the schema: {retry_sys}");
    assert_eq!(sent[1].json()["max_tokens"], 8_800);
}

#[tokio::test]
async fn mistral_and_compatible_retry_on_http_422_and_unsupported_options() {
    // Mistral returns 422 when a model refuses `reasoning_effort`.
    let server = FakeServer::start(vec![
        Answer::json(422, r#"{"detail":"Unknown field: reasoning_effort"}"#),
        Answer::sse(&CHAT_STREAM),
    ]);
    let o = chat(&server, Flavor::Mistral, Some("k")).run(&req("mistral-small-latest"), |_| {}).await.unwrap();
    assert_eq!(o.text, "Un devis.");
    let sent = server.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent[0].json().get("reasoning_effort").is_some());
    assert!(sent[1].json().get("reasoning_effort").is_none());

    // Compatible server rejecting `stream_options` and oversized `max_tokens` (422).
    let server = FakeServer::start(vec![
        Answer::json(422, r#"{"error":{"message":"Unknown field stream_options"}}"#),
        Answer::json(400, r#"{"error":{"message":"max_tokens exceeds context length"}}"#),
        Answer::sse(&CHAT_STREAM),
    ]);
    let o = chat(&server, Flavor::Compatible, None).run(&req("local-model"), |_| {}).await.unwrap();
    assert_eq!(o.text, "Un devis.");
    let sent = server.requests();
    assert_eq!(sent.len(), 3);
    assert!(sent[1].json().get("stream_options").is_none());
    assert_eq!(sent[2].json()["max_tokens"], 800, "retried without reasoning room");

    // 404 on /models (wrong base URL) is ai_failed, not ai_model_unknown.
    let server = FakeServer::start(vec![Answer::json(404, r#"{"error":"not found"}"#)]);
    assert_eq!(chat(&server, Flavor::Compatible, None).models().await.unwrap_err().code(), "ai_failed");
}

#[tokio::test]
async fn openai_refusals_have_their_codes_and_its_list_keeps_the_text_models() {
    for (status, code) in [(401, "ai_key_rejected"), (404, "ai_model_unknown"), (429, "ai_rate_limited"), (503, "ai_overloaded")] {
        let server = FakeServer::start(vec![Answer::json(status, r#"{"error":{"message":"x"}}"#)]);
        assert_eq!(chat(&server, Flavor::OpenAi, Some("k")).run(&req("gpt-5"), |_| {}).await.unwrap_err().code(), code);
    }
    // OpenAI's refusal of the schema is not retried: only a compatible
    // server is asked twice.
    let server = FakeServer::start(vec![Answer::json(400, r#"{"error":{"message":"Invalid response_format"}}"#)]);
    let mut r = req("gpt-5");
    r.schema = Some(json!({"type": "object"}));
    assert_eq!(chat(&server, Flavor::OpenAi, Some("k")).run(&r, |_| {}).await.unwrap_err().code(), "ai_failed");
    assert_eq!(server.requests().len(), 1);

    let server = FakeServer::start(vec![Answer::json(200, r#"{"object":"list","data":[{"id":"gpt-5-mini"},{"id":"text-embedding-3-small"},{"id":"gpt-5"},{"id":"dall-e-3"}]}"#)]);
    let models = chat(&server, Flavor::OpenAi, Some("k")).models().await.unwrap();
    assert_eq!(models.iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["gpt-5", "gpt-5-mini"]);
    assert_eq!(server.requests()[0].line, "GET /v1/models HTTP/1.1");
}

fn gemini(server: &FakeServer) -> GeminiApi {
    GeminiApi { key: ApiKey::new("example-google-key-0000"), base_url: server.url.clone(), timeout: Duration::from_secs(5) }
}

#[tokio::test]
async fn gemini_names_the_model_in_the_path_and_the_key_in_a_header() {
    let server = FakeServer::start(vec![Answer::sse(&[
        r#"data: {"candidates":[{"content":{"parts":[{"text":"Un "}],"role":"model"}}],"usageMetadata":{"promptTokenCount":20,"candidatesTokenCount":1}}"#,
        "",
        r#"data: {"candidates":[{"content":{"parts":[{"text":"devis."}],"role":"model"},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":20,"candidatesTokenCount":3}}"#,
    ])]);
    let mut deltas = Vec::new();
    let o = gemini(&server).run(&req("gemini-2.5-flash"), |t| deltas.push(t.to_string())).await.unwrap();
    assert_eq!((deltas.len(), o.text.as_str(), o.usage.output_tokens), (2, "Un devis.", 3));
    let r = &server.requests()[0];
    assert_eq!(r.line, "POST /v1beta/models/gemini-2.5-flash:streamGenerateContent?alt=sse HTTP/1.1");
    assert_eq!(r.header("x-goog-api-key"), Some("example-google-key-0000"));
    assert!(!r.line.contains("key="), "the key is never in the address");
    assert_eq!(r.json()["generationConfig"]["maxOutputTokens"], 8_800);
    // A model whose name would change the address: refused, nothing sent.
    let server = FakeServer::start(vec![]);
    assert_eq!(gemini(&server).run(&req("x?key=1"), |_| {}).await.unwrap_err().code(), "ai_model_unknown");
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn gemini_says_a_bad_key_with_a_400_and_lists_its_text_models() {
    let server = FakeServer::start(vec![Answer::json(400, r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT","details":[{"reason":"API_KEY_INVALID"}]}}"#)]);
    assert_eq!(gemini(&server).run(&req("gemini-2.5-flash"), |_| {}).await.unwrap_err().code(), "ai_key_rejected");
    let server = FakeServer::start(vec![Answer::json(
        200,
        r#"{"models":[{"name":"models/gemini-2.5-pro","displayName":"Gemini 2.5 Pro","supportedGenerationMethods":["generateContent","countTokens"]},{"name":"models/text-embedding-004","supportedGenerationMethods":["embedContent"]},{"name":"models/gemini-2.5-flash-image","supportedGenerationMethods":["generateContent"]}]}"#,
    )]);
    let models = gemini(&server).models().await.unwrap();
    assert_eq!(models.len(), 1);
    assert_eq!((models[0].id.as_str(), models[0].name.as_deref()), ("gemini-2.5-pro", Some("Gemini 2.5 Pro")));
}

fn ollama(server: &FakeServer) -> Ollama {
    Ollama { base_url: server.url.clone(), max_context: 32_768, timeout: Duration::from_secs(5) }
}

#[tokio::test]
async fn ollama_sets_the_context_and_reads_its_lines() {
    let server = FakeServer::start(vec![Answer::ndjson(&[
        r#"{"model":"qwen3:14b","message":{"role":"assistant","content":"Un "},"done":false}"#,
        r#"{"model":"qwen3:14b","message":{"role":"assistant","content":"devis."},"done":false}"#,
        r#"{"model":"qwen3:14b","message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":25,"eval_count":3}"#,
    ])]);
    let mut deltas = Vec::new();
    let o = ollama(&server).run(&req("qwen3:14b"), |t| deltas.push(t.to_string())).await.unwrap();
    assert_eq!((deltas.len(), o.text.as_str(), o.usage.input_tokens, o.billed), (2, "Un devis.", 25, false));
    let r = &server.requests()[0];
    assert_eq!(r.line, "POST /api/chat HTTP/1.1");
    assert!(r.header("authorization").is_none());
    assert_eq!(r.json()["options"], json!({"num_ctx": 9216, "num_predict": 8800}));
}

#[tokio::test]
async fn ollama_refuses_a_text_too_long_before_sending_it_and_says_a_model_not_installed() {
    let server = FakeServer::start(vec![Answer::json(404, r#"{"error":"model \"qwen3:14b\" not found, try pulling it first"}"#)]);
    let mut o = ollama(&server);
    o.max_context = 4_096;
    let mut long = req("qwen3:14b");
    long.message = "x".repeat(20_000);
    assert_eq!(o.run(&long, |_| {}).await.unwrap_err().code(), "ai_input_too_long");
    assert!(server.requests().is_empty(), "nothing was sent");
    assert_eq!(ollama(&server).run(&req("qwen3:14b"), |_| {}).await.unwrap_err().code(), "ai_model_unknown");
}

#[tokio::test]
async fn ollama_lists_what_is_installed_and_gives_its_version() {
    let server = FakeServer::start(vec![
        Answer::json(200, r#"{"models":[{"name":"qwen3:14b","model":"qwen3:14b","size":9000000000},{"name":"llama3.2:3b","model":"llama3.2:3b"}]}"#),
        Answer::json(200, r#"{"version":"0.12.3"}"#),
    ]);
    let o = ollama(&server);
    assert_eq!(o.models().await.unwrap().iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), ["qwen3:14b", "llama3.2:3b"]);
    assert_eq!(o.version().await.unwrap(), "0.12.3");
    assert_eq!(server.requests()[0].line, "GET /api/tags HTTP/1.1");
    // Ollama not running.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let gone = Ollama { base_url: format!("http://127.0.0.1:{port}"), max_context: 32_768, timeout: Duration::from_secs(5) };
    assert_eq!(gone.version().await.unwrap_err().code(), "ai_unreachable");
}
