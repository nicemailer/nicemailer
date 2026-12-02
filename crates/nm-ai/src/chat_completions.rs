//! The routes `openai-api`, `mistral-api` and `openai-compatible`: one
//! client for OpenAI's Chat Completions format, which OpenAI, Mistral and
//! the compatible servers (LM Studio, vLLM, OpenRouter…) all speak
//! (`specifications/ia.md`, section 3, "Voies par une API"). They differ by
//! their address, their key, the name of the length field and the filter
//! of their list of models: [`Flavor`].
//!
//! One `POST <base>/chat/completions` per run, answered as Server-Sent
//! Events, ended by `data: [DONE]`:
//!
//! ```text
//! data: {"choices": [{"delta": {"content": "Bon"}, "finish_reason": null}]}
//! data: {"choices": [{"delta": {}, "finish_reason": "stop"}]}
//! data: {"choices": [], "usage": {"prompt_tokens": 42, "completion_tokens": 7}}   ← stream_options.include_usage
//! data: [DONE]
//! ```
//!
//! A structured answer is asked with `response_format` of type
//! `json_schema`, strict. A compatible server that refuses that field
//! (a 400 that names it) is asked once more without it: the schema is then
//! only in the system prompt, and the core's check does the rest.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{self, ApiKey, ModelInfo};
use crate::provider::{AiError, AiOutcome, AiRequest, Usage};

pub const OPENAI_URL: &str = "https://api.openai.com/v1";
pub const MISTRAL_URL: &str = "https://api.mistral.ai/v1";
const DEFAULT_MAX_TOKENS: u32 = 16_000;
/// Smaller default for OpenAI-compatible servers (LM Studio, llama.cpp, vLLM),
/// many of which run 8K–16K context windows and reject huge `max_tokens`.
const COMPATIBLE_DEFAULT_MAX_TOKENS: u32 = 4_096;

/// Which server speaks the format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flavor {
    OpenAi,
    Mistral,
    /// A server the user names; it may need no key.
    Compatible,
}

#[derive(Debug, Clone)]
pub struct ChatCompletions {
    pub flavor: Flavor,
    /// The base address, with its `/v1`.
    pub base_url: String,
    /// `None`: no `Authorization` header (a local server).
    pub key: Option<ApiKey>,
    /// The provider's name in the messages: "ChatGPT", "Mistral", the name
    /// given to a compatible server.
    pub name: String,
    /// Whether a call is billed: OpenAI and Mistral; a compatible server
    /// unless it is on this Mac (`ia.md`, section 3).
    pub billed: bool,
    pub timeout: Duration,
}

impl ChatCompletions {
    /// The body of `POST /chat/completions` for `req`; `with_format`: the
    /// schema in `response_format` (when false, the schema is appended to
    /// the system message so the model still knows the expected JSON shape).
    pub fn body(&self, req: &AiRequest, with_format: bool, with_effort: bool) -> Value {
        self.body_with(req, with_format, with_effort, true, true)
    }

    fn body_with(
        &self,
        req: &AiRequest,
        with_format: bool,
        with_effort: bool,
        with_stream_options: bool,
        with_reasoning_room: bool,
    ) -> Value {
        // OpenAI renamed the length of an answer for its newer models;
        // Mistral and the compatible servers keep the old name.
        let length_field = if self.flavor == Flavor::OpenAi { "max_completion_tokens" } else { "max_tokens" };
        // When a compatible server refuses `response_format`, embed the JSON
        // Schema in the system prompt so the model still knows the exact keys.
        let system = match (&req.schema, with_format) {
            (Some(schema), false) => {
                format!("{}\n\nJSON Schema:\n{}", req.system, api::strict_schema(schema))
            }
            _ => req.system.clone(),
        };
        let mut body = json!({
            "model": req.model,
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": req.message},
            ],
            "stream": true,
        });
        if with_stream_options {
            body["stream_options"] = json!({"include_usage": true});
        }
        let default_max = if self.flavor == Flavor::Compatible { COMPATIBLE_DEFAULT_MAX_TOKENS } else { DEFAULT_MAX_TOKENS };
        let budget = if with_reasoning_room {
            api::output_budget(req.max_output_tokens, default_max)
        } else {
            req.max_output_tokens.unwrap_or(default_max)
        };
        body[length_field] = json!(budget);
        // As little reasoning as the model allows (`reasoning_effort`):
        // Mistral Large 4 always reasons, `high` by default, `low` at least;
        // Mistral Small 4 takes `none`. For a correction of a few words,
        // Large 4 reasoned 2,400 tokens at `high` (1 December 2026).
        if self.flavor == Flavor::Mistral && with_effort {
            let effort = if req.model.starts_with("mistral-small") { "none" } else { "low" };
            body["reasoning_effort"] = json!(effort);
        }
        if let (Some(schema), true) = (&req.schema, with_format) {
            body["response_format"] = json!({
                "type": "json_schema",
                "json_schema": {"name": "answer", "strict": true, "schema": api::strict_schema(schema)},
            });
        }
        body
    }

    fn auth(&self) -> Option<String> {
        self.key.as_ref().map(|k| format!("Bearer {}", k.expose()))
    }

    /// Runs one request; `on_delta` gets the text of a text answer as it
    /// comes. Dropping the future stops the call.
    pub async fn run(&self, req: &AiRequest, on_delta: impl FnMut(&str)) -> Result<AiOutcome, AiError> {
        let this = self.clone();
        let req = req.clone();
        api::run_blocking(self.timeout, on_delta, move |cancel, send| {
            let started = Instant::now();
            let url = format!("{}/chat/completions", this.base_url.trim_end_matches('/'));
            let auth = this.auth();
            // Rust note: `Option::iter()` yields 0 or 1 element, letting us
            // build the header slice cleanly without an `if let`.
            let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
            let mut with_format = req.schema.is_some();
            let mut with_effort = true;
            let mut with_stream_options = true;
            let mut with_reasoning_room = true;
            loop {
                if cancel.is_set() {
                    return Err(AiError::Failed("cancelled".into()));
                }
                let mut reader = StreamReader::new(req.schema.is_some());
                let body = this.body_with(&req, with_format, with_effort, with_stream_options, with_reasoning_room);
                let sent = api::post_lines(this.timeout, &url, &headers, &body, cancel, |line| reader.line(line, send))?;
                match sent {
                    Ok(()) => {
                        let mut outcome = reader.finish(this.billed)?;
                        outcome.duration_ms = Some(started.elapsed().as_millis() as u64);
                        return Ok(outcome);
                    }
                    // A compatible server that does not know `response_format`
                    // or `json_schema` (HTTP 400 or FastAPI/Pydantic 422): once
                    // more with the schema in the system prompt.
                    Err(r)
                        if with_format
                            && this.flavor == Flavor::Compatible
                            && matches!(r.status, 400 | 422)
                            && (r.body.contains("response_format") || r.body.contains("json_schema")) =>
                    {
                        with_format = false;
                    }
                    // A model that does not take `reasoning_effort` (HTTP 400
                    // or Mistral/FastAPI 422): once more without it.
                    Err(r)
                        if with_effort
                            && body.get("reasoning_effort").is_some()
                            && matches!(r.status, 400 | 422)
                            && r.body.contains("reasoning_effort") =>
                    {
                        with_effort = false;
                    }
                    // Older compatible servers that reject `stream_options`.
                    Err(r)
                        if with_stream_options
                            && this.flavor == Flavor::Compatible
                            && matches!(r.status, 400 | 422)
                            && r.body.contains("stream_options") =>
                    {
                        with_stream_options = false;
                    }
                    // A small-context compatible server that rejects the added
                    // reasoning room in `max_tokens`: retry with the prompt's own limit.
                    Err(r)
                        if with_reasoning_room
                            && this.flavor == Flavor::Compatible
                            && matches!(r.status, 400 | 422)
                            && r.body.contains("max_tokens") =>
                    {
                        with_reasoning_room = false;
                    }
                    Err(r) => return Err(r.error(&this.name, &req.model)),
                }
            }
        })
        .await
    }

    /// The models the server offers (`GET /models`), those that write text
    /// only. Also the test of a key.
    pub async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |cancel, _| {
            let url = format!("{}/models", this.base_url.trim_end_matches('/'));
            let auth = this.auth();
            let headers: Vec<(&str, &str)> = auth.iter().map(|a| ("authorization", a.as_str())).collect();
            match api::get_json(this.timeout, &url, &headers, cancel)? {
                Ok(v) => {
                    let mut models: Vec<ModelInfo> = v["data"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter(|m| writes_text(this.flavor, m))
                        .filter_map(|m| Some(ModelInfo { id: m["id"].as_str()?.to_string(), name: m["name"].as_str().map(str::to_string) }))
                        .collect();
                    models.sort_by(|a, b| a.id.cmp(&b.id));
                    models.dedup_by(|a, b| a.id == b.id);
                    Ok(models)
                }
                Err(refusal) => Err(refusal.error(&this.name, "")),
            }
        })
        .await
    }
}

/// Whether a model of a list writes text: OpenAI's list holds its models
/// of images, sound and embeddings too; Mistral says it of each
/// (`capabilities.completion_chat`). A compatible server's list is taken as
/// it is.
fn writes_text(flavor: Flavor, m: &Value) -> bool {
    let id = m["id"].as_str().unwrap_or("");
    const NOT_TEXT: [&str; 12] =
        ["embed", "audio", "realtime", "tts", "transcribe", "whisper", "dall-e", "image", "moderation", "search", "ocr", "computer-use"];
    match flavor {
        Flavor::OpenAi => {
            let o_series = id.as_bytes().first() == Some(&b'o')
                && id.as_bytes().get(1).is_some_and(u8::is_ascii_digit);
            let chat = o_series || id.starts_with("gpt-") || id.starts_with("chatgpt-");
            chat && !NOT_TEXT.iter().any(|n| id.contains(n))
        }
        Flavor::Mistral => {
            m["capabilities"]["completion_chat"].as_bool().unwrap_or(true) && !NOT_TEXT.iter().any(|n| id.contains(n))
        }
        Flavor::Compatible => true,
    }
}

/// The reading of the stream, one line at a time, with no I/O.
pub(crate) struct StreamReader {
    structured: bool,
    sse: api::SseBuffer,
    text: String,
    usage: Usage,
    finish_reason: Option<String>,
    done: bool,
}

impl StreamReader {
    pub(crate) fn new(structured: bool) -> StreamReader {
        StreamReader {
            structured,
            sse: api::SseBuffer::default(),
            text: String::new(),
            usage: Usage::default(),
            finish_reason: None,
            done: false,
        }
    }

    /// One line; `Ok(true)` at `[DONE]`.
    pub(crate) fn line(&mut self, line: &str, send: &dyn Fn(String)) -> Result<bool, AiError> {
        let Some(event) = self.sse.push(line)? else { return Ok(false) };
        let v = match event {
            api::SseEvent::Done => {
                self.done = true;
                return Ok(true);
            }
            api::SseEvent::Json(v) => v,
        };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            let message = e["message"].as_str().or_else(|| e.as_str()).unwrap_or("").to_string();
            return Err(AiError::Failed(message));
        }
        // Rust note: `as_array().into_iter().flatten()` iterates over the
        // array when present, and does nothing when `choices` is absent or null.
        for choice in v["choices"].as_array().into_iter().flatten() {
            // The content is text, or, for a model that reasons (Mistral
            // Large 4), a list of parts: its reasoning (`thinking`), skipped,
            // and its answer (`text`), kept. The first characters of the
            // answer come in such a list, the rest as text: read as text
            // only, the answer lost its start ("=\"1\">…</segment>").
            let delta = &choice["delta"]["content"];
            let texts: Vec<&str> = match delta {
                Value::String(t) => vec![t.as_str()],
                Value::Array(parts) => parts.iter().filter(|p| p["type"] == "text").filter_map(|p| p["text"].as_str()).collect(),
                _ => Vec::new(),
            };
            for t in texts {
                self.text.push_str(t);
                if !self.structured && !t.is_empty() {
                    send(t.to_string());
                }
            }
            if let Some(r) = choice["finish_reason"].as_str() {
                self.finish_reason = Some(r.to_string());
            }
        }
        let u = &v["usage"];
        if let (Some(i), Some(o)) = (u["prompt_tokens"].as_u64(), u["completion_tokens"].as_u64()) {
            self.usage = Usage { input_tokens: i, output_tokens: o };
        }
        Ok(false)
    }

    /// The outcome. A stream without `[DONE]` is accepted once an answer
    /// ended (`finish_reason`): some compatible servers leave it out.
    pub(crate) fn finish(mut self, billed: bool) -> Result<AiOutcome, AiError> {
        let _ = self.sse.flush()?;
        if !self.done && self.finish_reason.is_none() {
            return Err(AiError::Unreachable("the answer was cut before its end".into()));
        }
        match self.finish_reason.as_deref() {
            Some("content_filter") => return Err(AiError::Failed("the model declined to answer".into())),
            Some("length") if self.structured => return Err(AiError::InvalidOutput("the answer was cut at its length limit".into())),
            _ => {}
        }
        let structured = if self.structured { Some(api::parse_structured(&self.text)?) } else { None };
        Ok(AiOutcome { text: self.text, structured, usage: self.usage, cost_usd: None, billed, duration_ms: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn client(flavor: Flavor) -> ChatCompletions {
        ChatCompletions {
            flavor,
            base_url: OPENAI_URL.into(),
            key: Some(ApiKey::new("sk-example")),
            name: "ChatGPT".into(),
            billed: true,
            timeout: Duration::from_secs(5),
        }
    }

    fn req(schema: Option<Value>) -> AiRequest {
        AiRequest { system: "TASK=x".into(), message: "Bonjour".into(), model: "gpt-5".into(), schema, max_output_tokens: Some(900) }
    }

    #[test]
    fn the_body_names_the_length_as_each_server_does() {
        let b = client(Flavor::OpenAi).body(&req(None), true, true);
        assert_eq!(b["max_completion_tokens"], 8_900, "the answer's 900 and the room of the reasoning");
        assert!(b.get("max_tokens").is_none());
        assert_eq!(b["messages"][0], json!({"role": "system", "content": "TASK=x"}));
        assert_eq!(b["messages"][1], json!({"role": "user", "content": "Bonjour"}));
        assert_eq!((b["stream"].clone(), b["stream_options"]["include_usage"].clone()), (json!(true), json!(true)));
        assert!(b.get("tools").is_none() && b.get("response_format").is_none());
        let m = client(Flavor::Mistral).body(&req(None), true, true);
        assert_eq!(m["max_tokens"], 8_900);
        // As little reasoning as Mistral allows: `low` for Large, `none`
        // for Small, which can do without; nothing for the others.
        assert_eq!(m["reasoning_effort"], "low");
        let mut small = req(None);
        small.model = "mistral-small-latest".into();
        assert_eq!(client(Flavor::Mistral).body(&small, true, true)["reasoning_effort"], "none");
        assert!(client(Flavor::Mistral).body(&small, true, false).get("reasoning_effort").is_none());
        assert!(b.get("reasoning_effort").is_none());
        let s = client(Flavor::Compatible).body(&req(Some(json!({"type": "object", "properties": {}}))), true, true);
        assert_eq!(s["response_format"]["type"], "json_schema");
        assert_eq!(s["response_format"]["json_schema"]["strict"], true);
        assert_eq!(s["response_format"]["json_schema"]["schema"]["additionalProperties"], false);
        // Without `response_format`, the schema is appended to the system prompt.
        let fallback = client(Flavor::Compatible).body(&req(Some(json!({"type": "object", "properties": {"a": {"type": "string"}}}))), false, true);
        assert!(fallback.get("response_format").is_none());
        let sys = fallback["messages"][0]["content"].as_str().unwrap();
        assert!(sys.contains("JSON Schema:") && sys.contains("\"additionalProperties\":false"), "{sys}");
    }

    #[test]
    fn only_the_models_that_write_text_are_listed() {
        let o = |id: &str| writes_text(Flavor::OpenAi, &json!({"id": id}));
        assert!(o("gpt-5") && o("gpt-5-mini") && o("o4-mini") && o("o5-preview") && o("chatgpt-4o-latest"));
        assert!(!o("text-embedding-3-large") && !o("gpt-4o-realtime-preview") && !o("dall-e-3") && !o("whisper-1") && !o("gpt-image-1") && !o("tts-1") && !o("omni-moderation-latest"));
        let m = |v: Value| writes_text(Flavor::Mistral, &v);
        assert!(m(json!({"id": "mistral-small-latest", "capabilities": {"completion_chat": true}})));
        assert!(!m(json!({"id": "mistral-embed", "capabilities": {"completion_chat": false}})));
        assert!(!m(json!({"id": "mistral-ocr-latest"})));
        assert!(writes_text(Flavor::Compatible, &json!({"id": "anything"})));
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
        (r.finish(true), sent.into_inner())
    }

    #[test]
    fn the_stream_gives_the_text_then_the_tokens() {
        let (o, sent) = read(
            &[
                r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{"content":"Bon"},"finish_reason":null}]}"#,
                "",
                r#"data: {"choices":[{"index":0,"delta":{"content":"jour."},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{},"finish_reason":"stop"}]}"#,
                r#"data: {"choices":[],"usage":{"prompt_tokens":42,"completion_tokens":7,"total_tokens":49}}"#,
                "data: [DONE]",
            ],
            false,
        );
        let o = o.unwrap();
        assert_eq!(sent, ["Bon", "jour."]);
        assert_eq!((o.text.as_str(), o.usage), ("Bonjour.", Usage { input_tokens: 42, output_tokens: 7 }));
    }

    /// Mistral Large 4's stream, as recorded on 1 December 2026: its
    /// reasoning in parts `thinking`, then the first character of the
    /// answer in a part `text`, then the rest as text.
    #[test]
    fn a_reasoning_model_gives_its_answer_in_parts_and_text() {
        let (o, sent) = read(
            &[
                r#"data: {"choices":[{"index":0,"delta":{"role":"assistant","content":""},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":"The user wants me"}],"closed":true}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{"content":[{"type":"thinking","thinking":[{"type":"text","text":" to proofread."}],"closed":true},{"type":"text","text":"<"}]},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{"content":"segment n=\"1\">Ceci est un essai."},"finish_reason":null}]}"#,
                r#"data: {"choices":[{"index":0,"delta":{"content":"</segment>"},"finish_reason":"stop"}]}"#,
                r#"data: {"choices":[],"usage":{"prompt_tokens":258,"completion_tokens":2417,"completion_tokens_details":{"reasoning_tokens":2400}}}"#,
                "data: [DONE]",
            ],
            false,
        );
        let o = o.unwrap();
        assert_eq!(o.text, "<segment n=\"1\">Ceci est un essai.</segment>");
        assert_eq!(sent.concat(), o.text, "the reasoning is never shown");
        assert_eq!(o.usage.output_tokens, 2417);
    }

    #[test]
    fn what_goes_wrong_is_typed() {
        let stop = |r: &str| format!(r#"data: {{"choices":[{{"delta":{{}},"finish_reason":"{r}"}}]}}"#);
        assert_eq!(read(&[&stop("content_filter"), "data: [DONE]"], false).0.unwrap_err().code(), "ai_failed");
        assert_eq!(read(&[&stop("length"), "data: [DONE]"], true).0.unwrap_err().code(), "ai_invalid_output");
        assert_eq!(read(&[r#"data: {"choices":[{"delta":{"content":"Bon"}}]}"#], false).0.unwrap_err().code(), "ai_unreachable");
        assert_eq!(read(&[r#"data: {"error":{"message":"server busy"}}"#], false).0.unwrap_err(), AiError::Failed("server busy".into()));
        // No [DONE], but an answer that ended: accepted.
        assert!(read(&[r#"data: {"choices":[{"delta":{"content":"x"},"finish_reason":"stop"}]}"#], false).0.is_ok());
    }
}
