//! The route `anthropic-api`: Claude through the Messages API of Anthropic,
//! with an API key (`specifications/ia.md`, section 3, "Voies par une
//! API"). Billed per use.
//!
//! One `POST /v1/messages` per run, answered as Server-Sent Events:
//!
//! ```text
//! message_start        {"message": {"usage": {"input_tokens": …}}}
//! content_block_start  {"index": 0, "content_block": {"type": "text"}}
//! content_block_delta  {"delta": {"type": "text_delta", "text": "…"}}   ← the text, as it comes
//! message_delta        {"delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": …}}
//! message_stop
//! ```
//!
//! A structured answer is asked with `output_config.format`, a JSON Schema
//! (`api::strict_schema`), and comes as text deltas too, read whole at the
//! end. Thinking blocks, which current models stream with empty text, and
//! the blocks of a fallback model are not text: they are skipped. No tool is
//! declared.
//!
//! The request fields follow the API version `2026-10-21` (the
//! `anthropic-version` header): no sampling parameters.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{self, ApiKey, ModelInfo};
use crate::provider::{AiError, AiOutcome, AiRequest, Usage};

/// Where the API is, unless a test says otherwise.
pub const BASE_URL: &str = "https://api.anthropic.com";
const VERSION: &str = "2026-10-21";
/// The length of an answer when the prompt gives none: room for a long
/// mail, well within what every current model writes.
const DEFAULT_MAX_TOKENS: u32 = 16_000;
/// The models that, declining a request on a safety ground, may hand it to
/// another model server-side (`fallbacks: "default"`): a summary of a
/// phishing mail should not fail for that. Only these accept the parameter.
const FALLBACK_MODELS: [&str; 5] = ["claude-fable-5-2", "claude-fable-5-1", "claude-opus-5-5", "claude-opus-5", "claude-sonnet-5-5"];
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Whether `model` accepts `fallbacks: "default"` and its beta header: matches
/// both the alias (`claude-sonnet-5-5`) and dated snapshots returned by
/// `GET /v1/models` (`claude-sonnet-5-5-20261001`).
fn supports_fallback(model: &str) -> bool {
    FALLBACK_MODELS.iter().any(|id| {
        model.strip_prefix(id).is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    })
}

#[derive(Debug, Clone)]
pub struct AnthropicApi {
    pub key: ApiKey,
    /// `https://api.anthropic.com`, or a test server.
    pub base_url: String,
    /// `ai.timeout_secs`.
    pub timeout: Duration,
}

impl AnthropicApi {
    /// The body of `POST /v1/messages` for `req`.
    pub fn body(req: &AiRequest) -> Value {
        let mut body = json!({
            "model": req.model,
            "max_tokens": api::output_budget(req.max_output_tokens, DEFAULT_MAX_TOKENS),
            "system": req.system,
            "messages": [{"role": "user", "content": req.message}],
            "stream": true,
        });
        if let Some(schema) = &req.schema {
            body["output_config"] = json!({"format": {"type": "json_schema", "schema": api::strict_schema(schema)}});
        }
        if supports_fallback(&req.model) {
            body["fallbacks"] = json!("default");
        }
        body
    }

    /// Rust note: the explicit lifetime `'a` ties the returned header slices
    /// to `&'a self` so they can borrow `self.key.expose()` without copying
    /// the API key into a new `String`.
    fn headers<'a>(&'a self, model: &str) -> Vec<(&'a str, &'a str)> {
        let mut h = vec![("x-api-key", self.key.expose()), ("anthropic-version", VERSION)];
        if supports_fallback(model) {
            h.push(("anthropic-beta", FALLBACK_BETA));
        }
        h
    }

    /// Runs one request; `on_delta` gets the text of a text answer as it
    /// comes. Dropping the future stops the call (`api::run_blocking`).
    pub async fn run(&self, req: &AiRequest, on_delta: impl FnMut(&str)) -> Result<AiOutcome, AiError> {
        let this = self.clone();
        let req = req.clone();
        api::run_blocking(self.timeout, on_delta, move |cancel, send| {
            let started = Instant::now();
            let url = format!("{}/v1/messages", this.base_url.trim_end_matches('/'));
            let mut reader = StreamReader::new(req.schema.is_some());
            let headers = this.headers(&req.model);
            let sent = api::post_lines(this.timeout, &url, &headers, &Self::body(&req), cancel, |line| reader.line(line, send))?;
            if let Err(refusal) = sent {
                return Err(refusal.error("Claude", &req.model));
            }
            let mut outcome = reader.finish()?;
            outcome.duration_ms = Some(started.elapsed().as_millis() as u64);
            Ok(outcome)
        })
        .await
    }

    /// The models the key may use (`GET /v1/models`), newest first as the
    /// API lists them. Also the test of a key: it costs nothing and sends
    /// nothing of the user's.
    pub async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |cancel, _| {
            let url = format!("{}/v1/models?limit=1000", this.base_url.trim_end_matches('/'));
            let headers = [("x-api-key", this.key.expose()), ("anthropic-version", VERSION)];
            match api::get_json(this.timeout, &url, &headers, cancel)? {
                Ok(v) => Ok(v["data"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| {
                        let id = m["id"].as_str()?.to_string();
                        Some(ModelInfo { id, name: m["display_name"].as_str().map(str::to_string) })
                    })
                    .collect()),
                Err(refusal) => Err(refusal.error("Claude", "")),
            }
        })
        .await
    }
}

/// The reading of the event stream: a state fed one line at a time, with
/// no I/O, tested on its own.
pub(crate) struct StreamReader {
    structured: bool,
    sse: api::SseBuffer,
    /// The kind of each content block, by index: only `text` blocks are the
    /// answer.
    text_blocks: Vec<usize>,
    text: String,
    usage: Usage,
    stop_reason: Option<String>,
    stopped: bool,
}

impl StreamReader {
    pub(crate) fn new(structured: bool) -> StreamReader {
        StreamReader {
            structured,
            sse: api::SseBuffer::default(),
            text_blocks: Vec::new(),
            text: String::new(),
            usage: Usage::default(),
            stop_reason: None,
            stopped: false,
        }
    }

    /// One line of the stream; `Ok(true)` once the message is complete.
    /// The `event:` lines are not needed: each `data:` says its `type`.
    pub(crate) fn line(&mut self, line: &str, send: &dyn Fn(String)) -> Result<bool, AiError> {
        let Some(event) = self.sse.push(line)? else { return Ok(false) };
        let api::SseEvent::Json(v) = event else { return Ok(false) };
        match v["type"].as_str().unwrap_or("") {
            "message_start" => {
                let u = &v["message"]["usage"];
                // Every input token, the cached ones included.
                self.usage.input_tokens = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens"]
                    .iter()
                    .filter_map(|k| u[*k].as_u64())
                    .sum();
            }
            "content_block_start" => {
                if v["content_block"]["type"] == "text"
                    && let Some(i) = v["index"].as_u64()
                {
                    self.text_blocks.push(i as usize);
                }
            }
            "content_block_delta" => {
                let is_text = v["index"].as_u64().is_some_and(|i| self.text_blocks.contains(&(i as usize)));
                if is_text && v["delta"]["type"] == "text_delta" {
                    let t = v["delta"]["text"].as_str().unwrap_or("");
                    self.text.push_str(t);
                    // A JSON answer is not shown as it comes: half of one
                    // means nothing to the user (`ia.md`, section 10).
                    if !self.structured && !t.is_empty() {
                        send(t.to_string());
                    }
                }
            }
            "message_delta" => {
                if let Some(r) = v["delta"]["stop_reason"].as_str() {
                    self.stop_reason = Some(r.to_string());
                }
                if let Some(n) = v["usage"]["output_tokens"].as_u64() {
                    self.usage.output_tokens = n;
                }
            }
            "message_stop" => {
                self.stopped = true;
                return Ok(true);
            }
            "error" => {
                let message = v["error"]["message"].as_str().unwrap_or("").to_string();
                return Err(match v["error"]["type"].as_str().unwrap_or("") {
                    "overloaded_error" | "api_error" => AiError::Overloaded(message),
                    "rate_limit_error" => AiError::RateLimited { resets_at: None },
                    "authentication_error" | "permission_error" => AiError::KeyRejected { provider: "Claude".into() },
                    _ => AiError::Failed(message),
                });
            }
            _ => {}
        }
        Ok(false)
    }

    /// The outcome, once the stream ended.
    pub(crate) fn finish(mut self) -> Result<AiOutcome, AiError> {
        let _ = self.sse.flush()?;
        if !self.stopped {
            return Err(AiError::Unreachable("the answer was cut before its end".into()));
        }
        match self.stop_reason.as_deref() {
            Some("refusal") => return Err(AiError::Failed("the model declined to answer".into())),
            Some("max_tokens") if self.structured => {
                return Err(AiError::InvalidOutput("the answer was cut at its length limit".into()));
            }
            _ => {}
        }
        let structured = if self.structured { Some(api::parse_structured(&self.text)?) } else { None };
        Ok(AiOutcome {
            text: self.text,
            structured,
            usage: self.usage,
            // The API gives tokens, not a price (`ia.md`, section 3, "Coût").
            cost_usd: None,
            billed: true,
            duration_ms: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(schema: Option<Value>, model: &str) -> AiRequest {
        AiRequest { system: "TASK=proofread\nFix.".into(), message: "Bonjour".into(), model: model.into(), schema, max_output_tokens: None }
    }

    #[test]
    fn the_body_asks_for_a_stream_and_the_schema_without_tools() {
        let b = AnthropicApi::body(&req(Some(json!({"type": "object", "properties": {}})), "claude-haiku-5-5"));
        assert_eq!(b["stream"], true);
        assert_eq!(b["max_tokens"], 24_000, "16,000 for the answer, 8,000 for the thinking");
        assert_eq!(b["system"], "TASK=proofread\nFix.");
        assert_eq!(b["messages"], json!([{"role": "user", "content": "Bonjour"}]));
        assert_eq!(b["output_config"]["format"]["type"], "json_schema");
        assert_eq!(b["output_config"]["format"]["schema"]["additionalProperties"], false);
        for absent in ["tools", "tool_choice", "temperature", "fallbacks"] {
            assert!(b.get(absent).is_none(), "{absent}");
        }
        // A model that can fall back on a safety refusal asks for it,
        // including dated snapshot IDs returned by `/v1/models`.
        assert_eq!(AnthropicApi::body(&req(None, "claude-sonnet-5-5"))["fallbacks"], "default");
        assert_eq!(AnthropicApi::body(&req(None, "claude-sonnet-5-5-20261001"))["fallbacks"], "default");
        assert!(AnthropicApi::body(&req(None, "claude-sonnet-5-5")).get("output_config").is_none());
    }

    fn read(lines: &[&str], structured: bool) -> (Result<AiOutcome, AiError>, Vec<String>) {
        let mut r = StreamReader::new(structured);
        let sent = std::cell::RefCell::new(Vec::new());
        for l in lines {
            match r.line(l, &|s| sent.borrow_mut().push(s)) {
                Ok(true) => break,
                Ok(false) => {}
                Err(e) => return (Err(e), sent.into_inner()),
            }
        }
        (r.finish(), sent.into_inner())
    }

    const START: &str = r#"data: {"type":"message_start","message":{"usage":{"input_tokens":120,"cache_read_input_tokens":30,"output_tokens":1}}}"#;

    #[test]
    fn a_text_answer_comes_as_it_is_written() {
        let (o, sent) = read(
            &[
                "event: message_start",
                START,
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"thinking","thinking":""}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"thinking_delta","thinking":""}}"#,
                r#"data: {"type":"content_block_start","index":1,"content_block":{"type":"text","text":""}}"#,
                "event: ping",
                r#"data: {"type":"ping"}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"Bon"}}"#,
                r#"data: {"type":"content_block_delta","index":1,"delta":{"type":"text_delta","text":"jour."}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":5}}"#,
                r#"data: {"type":"message_stop"}"#,
            ],
            false,
        );
        let o = o.unwrap();
        assert_eq!(sent, ["Bon", "jour."]);
        assert_eq!(o.text, "Bonjour.");
        assert_eq!(o.usage, Usage { input_tokens: 150, output_tokens: 5 });
        assert!(o.billed && o.cost_usd.is_none());
    }

    #[test]
    fn a_structured_answer_is_read_whole_and_not_shown() {
        let (o, sent) = read(
            &[
                START,
                r#"data: {"type":"content_block_start","index":0,"content_block":{"type":"text","text":""}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"{\"subjects\": [\"Dev"}}"#,
                r#"data: {"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"is\"]}"}}"#,
                r#"data: {"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":9}}"#,
                r#"data: {"type":"message_stop"}"#,
            ],
            true,
        );
        assert!(sent.is_empty());
        assert_eq!(o.unwrap().structured, Some(json!({"subjects": ["Devis"]})));
    }

    #[test]
    fn what_goes_wrong_in_the_stream_is_typed() {
        let overloaded = r#"data: {"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#;
        assert_eq!(read(&[START, overloaded], false).0.unwrap_err().code(), "ai_overloaded");
        // Cut before its end.
        assert_eq!(read(&[START], false).0.unwrap_err().code(), "ai_unreachable");
        // A refusal, and a JSON answer cut at its length.
        let stop = |r: &str| format!(r#"data: {{"type":"message_delta","delta":{{"stop_reason":"{r}"}},"usage":{{"output_tokens":1}}}}"#);
        let end = r#"data: {"type":"message_stop"}"#;
        assert_eq!(read(&[START, &stop("refusal"), end], false).0.unwrap_err().code(), "ai_failed");
        assert_eq!(read(&[START, &stop("max_tokens"), end], true).0.unwrap_err().code(), "ai_invalid_output");
        // A text answer cut at its length is still a text.
        assert!(read(&[START, &stop("max_tokens"), end], false).0.is_ok());
    }
}
