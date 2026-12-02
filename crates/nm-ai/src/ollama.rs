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
/// three Latin/Cyrillic characters (more than English or French need, ~4 per
/// token), and ~1.7 tokens per 3+ byte UTF-8 character (CJK, Hangul, Kana,
/// emoji) so non-Latin mails never get silently truncated by Ollama.
pub fn estimate_tokens(text: &str) -> u64 {
    let thirds: u64 = text.chars().map(|c| if c.len_utf8() >= 3 { 5 } else { 1 }).sum();
    thirds.div_ceil(3)
}

impl Ollama {
    /// Plans `(num_ctx, num_predict)` for `req`: ensures the input plus at
    /// least a minimal answer fits within `max_context`, leaves reasoning
    /// room (`api::output_budget`) clamped to the remaining context, and
    /// rounds `num_ctx` up to a multiple of 1024 without exceeding `max_context`.
    pub fn plan_for(&self, req: &AiRequest) -> Result<(u64, u32), AiError> {
        let input = estimate_tokens(&req.system) + estimate_tokens(&req.message) + 64;
        let prompt_answer = req.max_output_tokens.unwrap_or(DEFAULT_MAX_TOKENS) as u64;
        let min_answer = prompt_answer.min(512);
        if input + min_answer > self.max_context {
            return Err(AiError::InputTooLong { tokens: input, limit: self.max_context });
        }
        let desired_predict = api::output_budget(req.max_output_tokens, DEFAULT_MAX_TOKENS) as u64;
        let max_predict = self.max_context.saturating_sub(input);
        let num_predict = desired_predict.min(max_predict).min(u32::MAX as u64) as u32;
        let needed = (input + num_predict as u64).div_ceil(1024) * 1024;
        let num_ctx = needed.max(MIN_CONTEXT.min(self.max_context)).min(self.max_context);
        Ok((num_ctx, num_predict))
    }

    /// The context to ask for `req` (convenience wrapper over [`Self::plan_for`]).
    pub fn context_for(&self, req: &AiRequest) -> Result<u64, AiError> {
        self.plan_for(req).map(|(ctx, _)| ctx)
    }

    pub fn body(req: &AiRequest, num_ctx: u64, num_predict: u32) -> Value {
        let mut body = json!({
            "model": req.model,
            "messages": [
                {"role": "system", "content": req.system},
                {"role": "user", "content": req.message},
            ],
            "stream": true,
            "options": {"num_ctx": num_ctx, "num_predict": num_predict},
        });
        if let Some(schema) = &req.schema {
            body["format"] = api::strict_schema(schema);
        }
        body
    }

    pub async fn run(&self, req: &AiRequest, on_delta: impl FnMut(&str)) -> Result<AiOutcome, AiError> {
        // Refused before anything leaves the Mac.
        let (num_ctx, num_predict) = self.plan_for(req)?;
        let this = self.clone();
        let req = req.clone();
        api::run_blocking(self.timeout, on_delta, move |cancel, send| {
            let started = Instant::now();
            let url = format!("{}/api/chat", this.base_url.trim_end_matches('/'));
            let mut reader = StreamReader::new(req.schema.is_some(), req.model.clone());
            let sent = api::post_lines(this.timeout, &url, &[], &Self::body(&req, num_ctx, num_predict), cancel, |line| reader.line(line, send))?;
            if let Err(refusal) = sent {
                return Err(refusal.error("Ollama", &req.model));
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
        api::run_blocking(self.timeout, |_| {}, move |cancel, _| {
            let url = format!("{}/api/tags", this.base_url.trim_end_matches('/'));
            match api::get_json(this.timeout, &url, &[], cancel)? {
                Ok(v) => Ok(v["models"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|m| Some(ModelInfo { id: m["name"].as_str()?.to_string(), name: None }))
                    .collect()),
                Err(refusal) => Err(refusal.error("Ollama", "")),
            }
        })
        .await
    }

    /// Ollama's version (`GET /api/version`): the test that it answers.
    pub async fn version(&self) -> Result<String, AiError> {
        let this = self.clone();
        api::run_blocking(self.timeout, |_| {}, move |cancel, _| {
            let url = format!("{}/api/version", this.base_url.trim_end_matches('/'));
            match api::get_json(this.timeout, &url, &[], cancel)? {
                Ok(v) => Ok(v["version"].as_str().unwrap_or("").to_string()),
                Err(refusal) => Err(refusal.error("Ollama", "")),
            }
        })
        .await
    }
}

pub(crate) struct StreamReader {
    structured: bool,
    model: String,
    text: String,
    /// Cached byte offset where the answer starts once `<think>…</think>` is
    /// resolved (or ruled out), avoiding O(N²) rescans on every token.
    answer_start: Option<usize>,
    /// How much of `text` was given to `send`: the reasoning at its start
    /// is held back until it ends.
    shown: usize,
    usage: Usage,
    done_reason: Option<String>,
    done: bool,
}

impl StreamReader {
    pub(crate) fn new(structured: bool, model: String) -> StreamReader {
        StreamReader {
            structured,
            model,
            text: String::new(),
            answer_start: None,
            shown: 0,
            usage: Usage::default(),
            done_reason: None,
            done: false,
        }
    }

    pub(crate) fn line(&mut self, line: &str, send: &dyn Fn(String)) -> Result<bool, AiError> {
        if line.trim().is_empty() {
            return Ok(false);
        }
        // Ollama streams newline-delimited JSON: any non-JSON line is a protocol error.
        let v: Value = serde_json::from_str(line)
            .map_err(|_| AiError::InvalidOutput("the provider's stream contained invalid JSON".into()))?;
        if let Some(e) = v["error"].as_str() {
            return Err(if e.contains("not found") {
                AiError::ModelUnknown { model: self.model.clone() }
            } else {
                AiError::Failed(e.to_string())
            });
        }
        if let Some(t) = v["message"]["content"].as_str() {
            self.text.push_str(t);
            if !self.structured {
                // Rust note: `get_or_insert` isn't used here because `answer_start`
                // stays `None` while `<think>` is still open; once `Some`, we never rescan.
                if self.answer_start.is_none() {
                    self.answer_start = answer_start(&self.text);
                }
                if let Some(start) = self.answer_start {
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
        let start = self.answer_start.or_else(|| answer_start(&self.text));
        let text = match start {
            Some(i) => self.text[i..].to_string(),
            None => String::new(),
        };
        if self.done_reason.as_deref() == Some("length") && (self.structured || text.is_empty()) {
            return Err(AiError::InvalidOutput("the answer was cut at its length limit".into()));
        }
        let structured = if self.structured { Some(api::parse_structured(&text)?) } else { None };
        Ok(AiOutcome { text, structured, usage: self.usage, cost_usd: None, billed: false, duration_ms: None })
    }
}

/// Where the answer starts in `text`: after a `<think>…</think>` at its
/// start (spaces around it skipped); `None` while only leading whitespace
/// arrived or while that reasoning is not closed yet; 0 without one.
fn answer_start(text: &str) -> Option<usize> {
    let lead = text.len() - text.trim_start().len();
    let rest = &text[lead..];
    if rest.is_empty() {
        // Only whitespace so far: `<think>` may still follow on the next chunk.
        return None;
    }
    if !rest.starts_with("<think>") {
        // Not yet sure: "<thi" may be the start of the tag.
        return if "<think>".starts_with(rest) { None } else { Some(0) };
    }
    let end = rest.find("</think>")? + "</think>".len();
    let after = &rest[end..];
    if after.trim_start().is_empty() {
        // Wait until the first non-whitespace answer character arrives so
        // trailing newlines after `</think>` are skipped cleanly.
        return None;
    }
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
        // A short mail with reasoning room (4096 + 8000 = 12,096) rounded up to 1024: 12 * 1024.
        let (ctx, pred) = ollama(32_768).plan_for(&req("Bonjour", None)).unwrap();
        assert_eq!((ctx, pred), (12 * 1024, 12_096));
        // A small max_context (4096) still accepts a short mail and clamps num_predict to the room left.
        let (ctx4, pred4) = ollama(4_096).plan_for(&req("Bonjour", None)).unwrap();
        assert_eq!(ctx4, 4_096);
        assert_eq!(pred4, 4_096 - (2 + 3 + 64));
        // Non-multiple-of-1024 max_context is not rejected by rounding up.
        let (ctx6, _) = ollama(6_000).plan_for(&req("Bonjour", Some(4_000))).unwrap();
        assert_eq!(ctx6, 6_000);
        // A long mail: rounded up to 1024, reasoning room included (10_066 + 9_000 = 19_066 -> 19 * 1024).
        let long = "x".repeat(30_000);
        assert_eq!(ollama(32_768).context_for(&req(&long, Some(1_000))).unwrap(), 19 * 1024);
        // Beyond the limit: refused, with the estimate and the limit.
        let e = ollama(8_192).context_for(&req(&long, Some(1_000))).unwrap_err();
        assert_eq!(e, AiError::InputTooLong { tokens: 10_000 + 2 + 64, limit: 8_192 });
        assert_eq!(estimate_tokens("héhé"), 2, "accented Latin stays compact");
        // CJK text is estimated conservatively (~1.7 tokens/char) so Ollama never truncates silently.
        assert!(estimate_tokens(&"あ".repeat(3_000)) >= 4_500);
    }

    #[test]
    fn the_body_sets_the_context_and_the_schema() {
        let mut r = req("Bonjour", Some(500));
        r.schema = Some(json!({"type": "object", "properties": {}}));
        let b = Ollama::body(&r, 8_192, 500);
        assert_eq!(b["options"], json!({"num_ctx": 8_192, "num_predict": 500}));
        assert_eq!(b["format"]["additionalProperties"], false);
        assert_eq!(b["messages"][1], json!({"role": "user", "content": "Bonjour"}));
        assert!(b.get("tools").is_none());
    }

    fn read(lines: &[&str], structured: bool) -> (Result<AiOutcome, AiError>, Vec<String>) {
        let mut r = StreamReader::new(structured, "qwen3:14b".into());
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
                r#"{"message":{"role":"assistant","content":"\n"},"done":false}"#,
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
        assert_eq!(
            read(&[r#"{"error":"model \"qwen3:14b\" not found, try pulling it first"}"#], false).0.unwrap_err(),
            AiError::ModelUnknown { model: "qwen3:14b".into() }
        );
        assert_eq!(read(&[r#"{"message":{"content":"x"},"done":false}"#], false).0.unwrap_err().code(), "ai_unreachable");
        assert_eq!(read(&[r#"{"message":{"content":"{"},"done":false}"#, r#"{"done":true,"done_reason":"length"}"#], true).0.unwrap_err().code(), "ai_invalid_output");
        // Cut at length inside an unclosed `<think>` on a text prompt: invalid output, not empty Ok.
        assert_eq!(
            read(&[r#"{"message":{"content":"<think>still thinking"},"done":false}"#, r#"{"done":true,"done_reason":"length"}"#], false).0.unwrap_err().code(),
            "ai_invalid_output"
        );
        // Non-JSON line is a protocol error, not silently skipped.
        assert_eq!(read(&["<html>502</html>"], false).0.unwrap_err().code(), "ai_invalid_output");
        let (o, _) = read(&[r#"{"message":{"content":"{\"a\": 1}"},"done":false}"#, r#"{"done":true,"done_reason":"stop"}"#], true);
        assert_eq!(o.unwrap().structured, Some(json!({"a": 1})));
    }
}
