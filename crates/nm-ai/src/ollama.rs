//! The route `ollama`: a model run by Ollama, on this Mac or on the user's
//! network, through its native API (`specifications/ia.md`, section 3,
//! "Voies par une API"). No key; nothing billed.
//!
//! The native API rather than Ollama's OpenAI-compatible one, because it
//! alone lets the core set the size of the context. Ollama **cuts an input
//! longer than its context without a word** (a few thousand tokens by
//! default): the model would answer on half a mail. So the core estimates
//! the input's size, asks for a context that holds it and the answer
//! (`options.num_ctx`), and refuses, before sending anything, an input
//! beyond `ai.ollama.context` ([`AiError::InputTooLong`]).
//!
//! One `POST <url>/api/chat` per run, answered as one JSON object per line:
//!
//! ```text
//! {"message": {"role": "assistant", "content": "Bon"}, "done": false}
//! {"message": {"role": "assistant", "content": "jour."}, "done": false}
//! {"done": true, "done_reason": "stop", "prompt_eval_count": 42, "eval_count": 7}
//! ```
//!
//! A structured answer is asked with `format`, the JSON Schema. A model
//! that reasons first may write its reasoning between `<think>` and
//! `</think>` at the start of the answer: it is not shown, nor kept.

use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::api::{self, ModelInfo};
use crate::provider::{AiError, AiOutcome, AiRequest, Usage};

pub const BASE_URL: &str = "http://localhost:11434";
/// The length of an answer when the prompt gives none: what a local model
/// writes for a mail, and room left in a small context.
const DEFAULT_MAX_TOKENS: u32 = 4_096;
/// The smallest context asked for: below, some models misbehave.
const MIN_CONTEXT: u64 = 4_096;

#[derive(Debug, Clone)]
pub struct Ollama {
    pub base_url: String,
    /// `ai.ollama.context`: the largest context asked for, in tokens.
    pub max_context: u64,
    pub timeout: Duration,
}

/// The tokens of `text`, estimated without the model's tokenizer: one per
/// three characters, more than most languages need (about four for English
/// and French), so that the context asked for is never too small.
pub fn estimate_tokens(text: &str) -> u64 {
    (text.chars().count() as u64).div_ceil(3)
}

impl Ollama {
    /// The context to ask for `req`: its input and its answer, rounded up to
    /// a multiple of 1024; or the refusal when that is beyond the limit.
    pub fn context_for(&self, req: &AiRequest) -> Result<u64, AiError> {
        let input = estimate_tokens(&req.system) + estimate_tokens(&req.message) + 64;
        let output = req.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS) as u64;
        let needed = (input + output).div_ceil(1024) * 1024;
        if needed > self.max_context {
            return Err(AiError::InputTooLong { tokens: input, limit: self.max_context });
        }
        Ok(needed.max(MIN_CONTEXT).min(self.max_context))
    }

    pub fn body(req: &AiRequest, num_ctx: u64) -> Value {
        let mut body = json!({
            "model": req.model,
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.message},
            ],
            "stream": true,
            "options": {"num_ctx": num_ctx, "num_predict": req.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS)},
        });
        if let Some(schema) = &req.schema {
            body["format"] = api::strict_schema(schema);
        }
        body
    }

    pub async fn run(&self, req: &AiRequest, on_delta: impl FnMut(&str)) -> Result<AiOutcome, AiError> {
        // Refused before anything leaves the Mac.
        let num_ctx = self.context_for(req)?;
        let this = self.clone();
        let req = req.clone();
        api::run_blocking(self.timeout, on_delta, move |cancel, send| {
            let started = Instant::now();
            let agent = api::agent(this.timeout);
            let url = format!("{}/api/chat", this.base_url.trim_end_matches('/'));
            let mut reader = StreamReader::new(req.schema.is_some());
            let sent = api::post_lines(&agent, &url, &[], &Self::body(&req, num_ctx), cancel, |line| reader.line(line, send))?;
            if let Err(refusal) = sent {
                return Err(error_of(&refusal, &req.model));
            }
            let mut outcome = reader.finish()?;
            outcome.duration_ms = Some(started.elapsed().as_millis() as u64);
            Ok(outcome)
        })
        .await
    }

    /// The models installed (`GET /api/tags`).
    pub async fn models(&self) -> Result<Vec<ModelInfo>, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |_, _| {
            let agent = api::agent(this.timeout);
            let url = format!("{}/api/tags", this.base_url.trim_end_matches('/'));
            match api::get_json(&agent, &url, &[])? {
                Ok(v) => Ok(v["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| Some(ModelInfo { id: m["name"].as_str()?.to_string(), name: None }))
                    .collect()),
                Err(refusal) => Err(error_of(&refusal, "")),
            }
        })
        .await
    }

    /// Ollama's version (`GET /api/version`): the test that it answers.
    pub async fn version(&self) -> Result<String, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |_, _| {
            let agent = api::agent(this.timeout);
            let url = format!("{}/api/version", this.base_url.trim_end_matches('/'));
            match api::get_json(&agent, &url, &[])? {
                Ok(v) => Ok(v["version"].as_str().unwrap_or("").to_string()),
                Err(refusal) => Err(error_of(&refusal, "")),
            }
        })
        .await
    }
}

/// Ollama says a model not installed with a 404 whose message names it.
fn error_of(r: &api::Refusal, model: &str) -> AiError {
    match r.status {
        404 => AiError::ModelUnknown { model: model.to_string() },
        _ => r.error("Ollama", model),
    }
}

pub(crate) struct StreamReader {
    structured: bool,
    text: String,
    /// How much of `text` was given to `send`: the reasoning at its start
    /// is held back until it ends.
    shown: usize,
    usage: Usage,
    done_reason: Option<String>,
    done: bool,
}

impl StreamReader {
    pub(crate) fn new(structured: bool) -> StreamReader {
        StreamReader { structured, text: String::new(), shown: 0, usage: Usage::default(), done_reason: None, done: false }
    }

    pub(crate) fn line(&mut self, line: &str, send: &dyn Fn(String)) -> Result<bool, AiError> {
        if line.trim().is_empty() {
            return Ok(false);
        }
        let Ok(v) = serde_json::from_str::<Value>(line) else { return Ok(false) };
        if let Some(e) = v["error"].as_str() {
            return Err(if e.contains("not found") { AiError::ModelUnknown { model: String::new() } } else { AiError::Failed(e.to_string()) });
        }
        if let Some(t) = v["message"]["content"].as_str() {
            self.text.push_str(t);
            if !self.structured {
                let start = answer_start(&self.text);
                if let Some(start) = start {
                    let from = self.shown.max(start);
                    if from < self.text.len() {
                        send(self.text[from..].to_string());
                        self.shown = self.text.len();
                    }
                }
            }
        }
        if v["done"] == true {
            self.done = true;
            self.done_reason = v["done_reason"].as_str().map(str::to_string);
            self.usage = Usage { input_tokens: v["prompt_eval_count"].as_u64().unwrap_or(0), output_tokens: v["eval_count"].as_u64().unwrap_or(0) };
            return Ok(true);
        }
        Ok(false)
    }

    pub(crate) fn finish(self) -> Result<AiOutcome, AiError> {
        if !self.done {
            return Err(AiError::Unreachable("the answer was cut before its end".into()));
        }
        if self.done_reason.as_deref() == Some("length") && self.structured {
            return Err(AiError::InvalidOutput("the answer was cut at its length limit".into()));
        }
        let text = self.text[answer_start(&self.text).unwrap_or(self.text.len())..].to_string();
        let structured = if self.structured { Some(api::parse_structured(&text)?) } else { None };
        Ok(AiOutcome { text, structured, usage: self.usage, cost_usd: None, billed: false, duration_ms: None })
    }
}

/// Where the answer starts in `text`: after a `<think>…</think>` at its
/// start (spaces around it skipped); `None` while that reasoning is not
/// closed yet; 0 without one.
fn answer_start(text: &str) -> Option<usize> {
    let lead = text.len() - text.trim_start().len();
    let rest = &text[lead..];
    if !rest.starts_with("<think>") {
        // Not yet sure: "<thi" may be the start of the tag.
        return if "<think>".starts_with(rest) && !rest.is_empty() { None } else { Some(0) };
    }
    let end = rest.find("</think>")? + "</think>".len();
    let after = &rest[end..];
    Some(lead + end + (after.len() - after.trim_start().len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn req(message: &str, max: Option<u32>) -> AiRequest {
        AiRequest { system: "TASK=x".into(), message: message.into(), model: "qwen3:14b".into(), schema: None, max_output_tokens: max }
    }

    fn ollama(max_context: u64) -> Ollama {
        Ollama { base_url: BASE_URL.into(), max_context, timeout: Duration::from_secs(5) }
    }

    #[test]
    fn the_context_holds_the_input_and_the_answer_or_nothing_is_sent() {
        // A short mail: the smallest context.
        assert_eq!(ollama(32_768).context_for(&req("Bonjour", None)).unwrap(), 5_120);
        // A long one: rounded up to 1024, the answer's room included.
        let long = "x".repeat(30_000);
        // 10,000 + 2 ("TASK=x") + 64 tokens of input, 1,000 of answer: 11 blocks.
        assert_eq!(ollama(32_768).context_for(&req(&long, Some(1_000))).unwrap(), 11 * 1024);
        // Beyond the limit: refused, with the estimate and the limit.
        let e = ollama(8_192).context_for(&req(&long, Some(1_000))).unwrap_err();
        assert_eq!(e, AiError::InputTooLong { tokens: 10_000 + 2 + 64, limit: 8_192 });
        assert_eq!(estimate_tokens("héhé"), 2, "characters, not bytes");
    }

    #[test]
    fn the_body_sets_the_context_and_the_schema() {
        let mut r = req("Bonjour", Some(500));
        r.schema = Some(json!({"type": "object", "properties": {}}));
        let b = Ollama::body(&r, 8_192);
        assert_eq!(b["options"], json!({"num_ctx": 8_192, "num_predict": 500}));
        assert_eq!(b["format"]["additionalProperties"], false);
        assert_eq!(b["messages"][1], json!({"role": "user", "content": "Bonjour"}));
        assert!(b.get("tools").is_none());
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

    #[test]
    fn the_lines_give_the_text_without_the_reasoning() {
        let (o, sent) = read(
            &[
                r#"{"message":{"role":"assistant","content":"<thi"},"done":false}"#,
                r#"{"message":{"role":"assistant","content":"nk>Let me see.</think>\n\nBon"},"done":false}"#,
                r#"{"message":{"role":"assistant","content":"jour."},"done":false}"#,
                r#"{"message":{"role":"assistant","content":""},"done":true,"done_reason":"stop","prompt_eval_count":42,"eval_count":7}"#,
            ],
            false,
        );
        let o = o.unwrap();
        assert_eq!(sent, ["Bon", "jour."]);
        assert_eq!((o.text.as_str(), o.usage, o.billed), ("Bonjour.", Usage { input_tokens: 42, output_tokens: 7 }, false));
        // Without reasoning, from the first fragment.
        let (o, sent) = read(&[r#"{"message":{"content":"Oui"},"done":false}"#, r#"{"done":true,"done_reason":"stop"}"#], false);
        assert_eq!((sent, o.unwrap().text), (vec!["Oui".to_string()], "Oui".to_string()));
    }

    #[test]
    fn what_goes_wrong_is_typed() {
        assert_eq!(read(&[r#"{"error":"model \"qwen3:14b\" not found, try pulling it first"}"#], false).0.unwrap_err().code(), "ai_model_unknown");
        assert_eq!(read(&[r#"{"message":{"content":"x"},"done":false}"#], false).0.unwrap_err().code(), "ai_unreachable");
        assert_eq!(read(&[r#"{"message":{"content":"{"},"done":false}"#, r#"{"done":true,"done_reason":"length"}"#], true).0.unwrap_err().code(), "ai_invalid_output");
        let (o, _) = read(&[r#"{"message":{"content":"{\"a\": 1}"},"done":false}"#, r#"{"done":true,"done_reason":"stop"}"#], true);
        assert_eq!(o.unwrap().structured, Some(json!({"a": 1})));
    }
}
