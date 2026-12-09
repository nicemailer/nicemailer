//! The route `gemini-api`: Gemini through Google's own API, with a key of
//! Google AI Studio (`specifications/ia.md`, section 3, "Voies par une
//! API").
//!
//! One `POST /v1beta/models/<model>:streamGenerateContent?alt=sse` per run,
//! the key in the `x-goog-api-key` header (the API also takes it in the
//! address, `?key=`, which is never used: an address ends up in logs).
//! Each event is a whole chunk of the answer:
//!
//! ```text
//! data: {"candidates": [{"content": {"parts": [{"text": "Bon"}]}}], "usageMetadata": {…}}
//! data: {"candidates": [{"content": {"parts": [{"text": "jour."}]}, "finishReason": "STOP"}], "usageMetadata": {…}}
//! ```
//!
//! The stream ends with the connection; the last `finishReason` says how.
//! A structured answer is asked with `responseMimeType` and
//! `responseJsonSchema`. Parts marked `thought` (summaries of the model's
//! reasoning) are not the answer: skipped.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{self, ApiKey, ModelInfo};
use crate::provider::{AiError, AiOutcome, AiRequest, Usage};

pub const BASE_URL: &str = "https://generativelanguage.googleapis.com";
const DEFAULT_MAX_TOKENS: u32 = 16_000;

#[derive(Debug, Clone)]
pub struct GeminiApi {
    pub key: ApiKey,
    pub base_url: String,
    pub timeout: Duration,
}

/// Whether `model` can be put in the address as it is: Gemini names the
/// model in the path (`/v1beta/models/{model}:streamGenerateContent`), so
/// `/`, `?`, `#`, `:` (the custom-method separator) or `..` would alter the request.
fn path_safe(model: &str) -> bool {
    !model.is_empty()
        && model != "."
        && !model.contains("..")
        && model.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'))
}

impl GeminiApi {
    pub fn body(req: &AiRequest) -> Value {
        let mut config = json!({"maxOutputTokens": api::output_budget(req.max_output_tokens, DEFAULT_MAX_TOKENS)});
        if let Some(schema) = &req.schema {
            config["responseMimeType"] = json!("application/json");
            config["responseJsonSchema"] = api::strict_schema(schema);
        }
        json!({
            "systemInstruction": {"parts": [{"text": req.system}]},
            "contents": [{"role": "user", "parts": [{"text": req.message}]}],
            "generationConfig": config,
        })
    }

    pub async fn run(&self, req: &AiRequest, on_delta: impl FnMut(&str)) -> Result<AiOutcome, AiError> {
        if !path_safe(&req.model) {
            return Err(AiError::ModelUnknown { model: req.model.clone() });
        }
        let this = self.clone();
        let req = req.clone();
        api::run_blocking(self.timeout, on_delta, move |cancel, send| {
            let started = Instant::now();
            let url = format!("{}/v1beta/models/{}:streamGenerateContent?alt=sse", this.base_url.trim_end_matches('/'), req.model);
            let mut reader = StreamReader::new(req.schema.is_some());
            let headers = [("x-goog-api-key", this.key.expose())];
            let sent = api::post_lines(this.timeout, &url, &headers, &Self::body(&req), cancel, |line| reader.line(line, send))?;
            if let Err(refusal) = sent {
                return Err(error_of(&refusal, &req.model));
            }
            let mut outcome = reader.finish()?;
            outcome.duration_ms = Some(started.elapsed().as_millis() as u64);
            Ok(outcome)
        })
        .await
    }

    /// The models that generate text (`GET /v1beta/models`), without the
    /// `models/` of their names.
    pub async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |cancel, _| {
            let url = format!("{}/v1beta/models?pageSize=1000", this.base_url.trim_end_matches('/'));
            let headers = [("x-goog-api-key", this.key.expose())];
            match api::get_json(this.timeout, &url, &headers, cancel)? {
                Ok(v) => Ok(v["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|m| {
                        let generates = m["supportedGenerationMethods"].as_array().is_some_and(|a| a.iter().any(|x| x == "generateContent"));
                        let name = m["name"].as_str().unwrap_or("");
                        generates && !["embedding", "aqa", "imagen", "veo", "tts", "image"].iter().any(|n| name.contains(n))
                    })
                    .filter_map(|m| {
                        // Rust note: `strip_prefix` removes the prefix at most
                        // once, unlike `trim_start_matches` which repeats.
                        let raw = m["name"].as_str()?;
                        let id = raw.strip_prefix("models/").unwrap_or(raw).to_string();
                        Some(ModelInfo { id, name: m["displayName"].as_str().map(str::to_string) })
                    })
                    .collect()),
                Err(refusal) => Err(error_of(&refusal, "")),
            }
        })
        .await
    }
}

/// Gemini says a wrong key with a 400 (`API_KEY_INVALID`), not a 401.
fn error_of(r: &api::Refusal, model: &str) -> AiError {
    if r.status == 400 && (r.body.contains("API_KEY_INVALID") || r.body.contains("API key not valid")) {
        return AiError::KeyRejected { provider: "Gemini".into() };
    }
    r.error("Gemini", model)
}

pub(crate) struct StreamReader {
    structured: bool,
    sse: api::SseBuffer,
    text: String,
    usage: Usage,
    finish_reason: Option<String>,
    blocked: bool,
}

impl StreamReader {
    pub(crate) fn new(structured: bool) -> StreamReader {
        StreamReader {
            structured,
            sse: api::SseBuffer::default(),
            text: String::new(),
            usage: Usage::default(),
            finish_reason: None,
            blocked: false,
        }
    }

    /// One line; never complete before the connection ends (Gemini sends
    /// no end marker), so always `Ok(false)`.
    pub(crate) fn line(&mut self, line: &str, send: &dyn Fn(String)) -> Result<bool, AiError> {
        let Some(event) = self.sse.push(line)? else { return Ok(false) };
        let api::SseEvent::Json(v) = event else { return Ok(false) };
        if let Some(e) = v.get("error").filter(|e| !e.is_null()) {
            let msg = e["message"].as_str().unwrap_or("").to_string();
            return Err(match e["status"].as_str().unwrap_or("") {
                "RESOURCE_EXHAUSTED" => AiError::RateLimited { resets_at: None },
                "UNAVAILABLE" => AiError::Overloaded(msg),
                _ => AiError::Failed(msg),
            });
        }
        if v["promptFeedback"]["blockReason"].is_string() {
            self.blocked = true;
        }
        if let Some(c) = v["candidates"].get(0) {
            for part in c["content"]["parts"].as_array().into_iter().flatten() {
                if part["thought"] == true {
                    continue;
                }
                if let Some(t) = part["text"].as_str() {
                    self.text.push_str(t);
                    if !self.structured && !t.is_empty() {
                        send(t.to_string());
                    }
                }
            }
            if let Some(r) = c["finishReason"].as_str() {
                self.finish_reason = Some(r.to_string());
            }
        }
        let u = &v["usageMetadata"];
        if let Some(i) = u["promptTokenCount"].as_u64() {
            // The tokens of the reasoning are billed as output.
            let o = u["candidatesTokenCount"].as_u64().unwrap_or(0) + u["thoughtsTokenCount"].as_u64().unwrap_or(0);
            self.usage = Usage { input_tokens: i, output_tokens: o };
        }
        Ok(false)
    }

    pub(crate) fn finish(mut self) -> Result<AiOutcome, AiError> {
        let _ = self.sse.flush()?;
        if self.blocked {
            return Err(AiError::Failed("the model declined to answer".into()));
        }
        // Rust note: `Option::as_deref()` turns `&Option<String>` into
        // `Option<&str>`, letting `match` compare string literals directly.
        match self.finish_reason.as_deref() {
            None => return Err(AiError::Unreachable("the answer was cut before its end".into())),
            Some("SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII") => {
                return Err(AiError::Failed("the model declined to answer".into()));
            }
            Some("MAX_TOKENS") if self.structured => {
                return Err(AiError::InvalidOutput("the answer was cut at its length limit".into()));
            }
            _ => {}
        }
        let structured = if self.structured { Some(api::parse_structured(&self.text)?) } else { None };
        Ok(AiOutcome { text: self.text, structured, usage: self.usage, cost_usd: None, billed: true, duration_ms: None })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_body_puts_the_system_prompt_apart_and_the_schema_in_the_config() {
        let r = AiRequest { system: "TASK=x".into(), message: "Bonjour".into(), model: "gemini-2.5-flash".into(), schema: Some(json!({"type": "object"})), max_output_tokens: None };
        let b = GeminiApi::body(&r);
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "TASK=x");
        assert_eq!(b["contents"], json!([{"role": "user", "parts": [{"text": "Bonjour"}]}]));
        assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
        assert_eq!(b["generationConfig"]["responseJsonSchema"]["additionalProperties"], false);
        assert!(b.get("tools").is_none());
    }

    #[test]
    fn a_model_is_put_in_the_address_only_when_safe() {
        assert!(path_safe("gemini-2.5-pro") && path_safe("gemini-2.0-flash-001"));
        assert!(
            !path_safe("../files")
                && !path_safe("..")
                && !path_safe(".")
                && !path_safe("a..b")
                && !path_safe("gemini:predict")
                && !path_safe("x?key=1")
                && !path_safe("a/b")
                && !path_safe("")
        );
    }

    fn read(lines: &[&str], structured: bool) -> (Result<AiOutcome, AiError>, Vec<String>) {
        let mut r = StreamReader::new(structured);
        let sent = std::cell::RefCell::new(Vec::new());
        for l in lines {
            if let Err(e) = r.line(l, &|s| sent.borrow_mut().push(s)) {
                return (Err(e), sent.into_inner());
            }
        }
        (r.finish(), sent.into_inner())
    }

    #[test]
    fn the_chunks_give_the_text_without_the_thoughts() {
        let (o, sent) = read(
            &[
                r#"data: {"candidates":[{"content":{"parts":[{"text":"thinking...","thought":true}],"role":"model"}}]}"#,
                r#"data: {"candidates":[{"content":{"parts":[{"text":"Bon"}],"role":"model"}}],"usageMetadata":{"promptTokenCount":30,"candidatesTokenCount":1}}"#,
                "",
                r#"data: {"candidates":[{"content":{"parts":[{"text":"jour."}],"role":"model"},"finishReason":"STOP"}],"usageMetadata":{"promptTokenCount":30,"candidatesTokenCount":4,"thoughtsTokenCount":10}}"#,
            ],
            false,
        );
        let o = o.unwrap();
        assert_eq!(sent, ["Bon", "jour."]);
        assert_eq!((o.text.as_str(), o.usage), ("Bonjour.", Usage { input_tokens: 30, output_tokens: 14 }));
    }

    #[test]
    fn a_block_or_a_cut_is_typed() {
        let stop = |r: &str| format!(r#"data: {{"candidates":[{{"content":{{"parts":[{{"text":"x"}}]}},"finishReason":"{r}"}}]}}"#);
        assert_eq!(read(&[&stop("SAFETY")], false).0.unwrap_err().code(), "ai_failed");
        assert_eq!(read(&[&stop("MAX_TOKENS")], true).0.unwrap_err().code(), "ai_invalid_output");
        assert_eq!(read(&[r#"data: {"promptFeedback":{"blockReason":"SAFETY"}}"#], false).0.unwrap_err().code(), "ai_failed");
        assert_eq!(read(&[r#"data: {"candidates":[{"content":{"parts":[{"text":"x"}]}}]}"#], false).0.unwrap_err().code(), "ai_unreachable");
        let bad_key = api::Refusal { status: 400, retry_after: None, body: r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#.into() };
        assert_eq!(error_of(&bad_key, "m").code(), "ai_key_rejected");
    }
}
