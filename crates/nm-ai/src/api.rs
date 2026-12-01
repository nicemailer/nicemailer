//! What the providers reached over HTTP share (`specifications/ia.md`,
//! section 3, "Voies par une API"): one blocking call on a thread of its
//! own, bridged to the async core; the answer read line by line as it
//! comes; HTTP errors turned into the error codes of the contract; and the
//! JSON Schema of a structured answer reduced to what every API accepts.
//!
//! # Why blocking
//!
//! The workspace already has one HTTP client, `ureq`, small and blocking,
//! over rustls (`nm-proto`, `nm-engine/oauth2.rs`). A second, async client
//! would bring a large tree of dependencies for calls that are few and
//! long. So each call runs in `spawn_blocking`, and its text fragments
//! cross to the async side through a channel.
//!
//! # Cancelling
//!
//! The core cancels a run by dropping its future (`Provider::run`). The
//! thread cannot be killed; it is told instead: a guard sets a flag when the
//! future is dropped, and the reading loop checks it at each line, then
//! closes the connection by returning. A read stuck between two lines ends
//! at the agent's global timeout, never later.
//!
//! # Secrets
//!
//! A key goes in a header only, never in an address, where a proxy or a log
//! would keep it; it is never in an error message either. The content of a
//! mail is in the request's body only.

use std::io::{BufRead, BufReader};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use serde_json::Value;

use crate::provider::AiError;

/// Set when the future of a call is dropped: the thread stops reading.
#[derive(Clone, Default)]
pub(crate) struct Cancel(Arc<AtomicBool>);

impl Cancel {
    pub(crate) fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Sets the flag when dropped, which happens when the future that owns it
/// is dropped (a cancel, a timeout) or ends.
///
/// Rust note: `Drop` is the destructor; Rust calls it when the value goes
/// out of scope, whatever the way out (return, `?`, a dropped future).
struct CancelOnDrop(Cancel);

impl Drop for CancelOnDrop {
    fn drop(&mut self) {
        self.0.0.store(true, Ordering::Relaxed);
    }
}

/// Runs `work` on a blocking thread and gives `on_delta`, on the caller's
/// side, each fragment `work` sends; `timeout` bounds the whole call.
///
/// Rust note: `impl FnOnce(...) + Send + 'static` is a closure called once,
/// that may move to another thread (`Send`) and borrows nothing of the
/// caller (`'static`): it owns its request, its key and its channel.
pub(crate) async fn run_blocking<T: Send + 'static>(
    timeout: Duration,
    mut on_delta: impl FnMut(&str),
    work: impl FnOnce(&Cancel, &dyn Fn(String)) -> Result<T, AiError> + Send + 'static,
) -> Result<T, AiError> {
    let cancel = Cancel::default();
    let _guard = CancelOnDrop(cancel.clone());
    // Rust note: an unbounded channel never makes the sender wait; the
    // fragments are few and small.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    let thread_cancel = cancel.clone();
    let mut task = tokio::task::spawn_blocking(move || {
        let send = move |s: String| {
            let _ = tx.send(s);
        };
        work(&thread_cancel, &send)
    });
    let call = async {
        loop {
            // Rust note: `select!` waits for whichever comes first; the
            // fragments are given as they come, the end once the thread
            // returns (its last fragments are drained first).
            tokio::select! {
                Some(text) = rx.recv() => on_delta(&text),
                done = &mut task => {
                    while let Ok(text) = rx.try_recv() {
                        on_delta(&text);
                    }
                    return done.map_err(|e| AiError::Failed(format!("the call stopped: {e}")))?;
                }
            }
        }
    };
    match tokio::time::timeout(timeout, call).await {
        Ok(r) => r,
        Err(_) => Err(AiError::Timeout),
    }
}

/// The HTTP agent of one call: the call's timeout and a little more, no
/// redirect (an API that redirects is not followed, the key would go
/// along), and the status codes left to the caller.
pub(crate) fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout + Duration::from_secs(5)))
        .max_redirects(0)
        .user_agent("NiceMailer")
        .http_status_as_error(false)
        .build()
        .into()
}

/// A transport failure (no answer at all) as an error of the contract.
pub(crate) fn transport_error(e: ureq::Error) -> AiError {
    match e {
        ureq::Error::Timeout(_) => AiError::Timeout,
        ureq::Error::HostNotFound => AiError::Unreachable("the server's name is unknown".into()),
        ureq::Error::ConnectionFailed => AiError::Unreachable("the connection was refused".into()),
        other => AiError::Unreachable(other.to_string()),
    }
}

/// What a provider answered instead of a result: its HTTP status, its
/// `retry-after` in seconds when given, and its body (an error object).
pub(crate) struct Refusal {
    pub status: u16,
    pub retry_after: Option<u64>,
    pub body: String,
}

impl Refusal {
    /// The provider's own message, from the usual error objects
    /// (`{"error": {"message": …}}`, `{"message": …}`, `{"error": "…"}`), cut
    /// to a sentence's length: it is shown to the user.
    pub(crate) fn message(&self) -> String {
        let v: Value = serde_json::from_str(&self.body).unwrap_or(Value::Null);
        let m = v["error"]["message"]
            .as_str()
            .or_else(|| v["message"].as_str())
            .or_else(|| v["error"].as_str())
            .or_else(|| v["detail"].as_str())
            .unwrap_or("");
        let m = if m.is_empty() { format!("HTTP {}", self.status) } else { m.to_string() };
        m.chars().take(300).collect()
    }

    /// The error of the contract (`ia.md`, section 3, table of the errors).
    /// `provider` names the key that was refused; `model` the model asked
    /// for, whose absence a 404 says.
    pub(crate) fn error(&self, provider: &str, model: &str) -> AiError {
        match self.status {
            401 | 403 => AiError::KeyRejected { provider: provider.into() },
            404 => AiError::ModelUnknown { model: model.into() },
            429 => AiError::RateLimited { resets_at: self.retry_after.map(|s| now_secs() + s as i64) },
            500..=599 => AiError::Overloaded(self.message()),
            _ => AiError::Failed(self.message()),
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Sends `body` and gives each line of the answer to `on_line` as it comes,
/// until `on_line` says the answer is complete (`Ok(true)`), the stream
/// ends, or the call is cancelled. A status other than 2xx is returned as a
/// [`Refusal`], its body read whole.
///
/// The lines are those of Server-Sent Events (`event: …`, `data: …`) or of
/// newline-delimited JSON (Ollama): the caller reads them.
pub(crate) fn post_lines(
    agent: &ureq::Agent,
    url: &str,
    headers: &[(&str, &str)],
    body: &Value,
    cancel: &Cancel,
    mut on_line: impl FnMut(&str) -> Result<bool, AiError>,
) -> Result<Result<(), Refusal>, AiError> {
    let mut request = agent.post(url).header("content-type", "application/json");
    for (k, v) in headers {
        request = request.header(*k, *v);
    }
    let response = request.send(body.to_string()).map_err(transport_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Ok(Err(refusal(response)));
    }
    let reader = BufReader::new(response.into_body().into_reader());
    for line in reader.lines() {
        if cancel.is_set() {
            return Err(AiError::Failed("cancelled".into()));
        }
        let line = line.map_err(|e| match e.kind() {
            std::io::ErrorKind::TimedOut => AiError::Timeout,
            _ => AiError::Unreachable(format!("the answer was cut: {e}")),
        })?;
        if on_line(&line)? {
            return Ok(Ok(()));
        }
    }
    Ok(Ok(()))
}

/// A GET whose answer is JSON: the models of a provider, its version.
pub(crate) fn get_json(agent: &ureq::Agent, url: &str, headers: &[(&str, &str)]) -> Result<Result<Value, Refusal>, AiError> {
    let mut request = agent.get(url);
    for (k, v) in headers {
        request = request.header(*k, *v);
    }
    let response = request.call().map_err(transport_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Ok(Err(refusal(response)));
    }
    let text = response
        .into_body()
        .with_config()
        .limit(16 * 1024 * 1024)
        .read_to_string()
        .map_err(|e| AiError::Unreachable(format!("the answer was cut: {e}")))?;
    serde_json::from_str(&text).map(Ok).map_err(|_| AiError::InvalidOutput("the provider's answer is not JSON".into()))
}

/// The refusal of a provider: its status, its `retry-after`, and its body,
/// read whole (an error object is small; 1 MB at most).
fn refusal(response: ureq::http::Response<ureq::Body>) -> Refusal {
    let status = response.status().as_u16();
    let retry_after = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok());
    let body = response.into_body().with_config().limit(1024 * 1024).read_to_string().unwrap_or_default();
    Refusal { status, retry_after, body }
}

/// Room for the model's reasoning, on top of the answer's length: the
/// current models reason before they answer (Claude's adaptive thinking,
/// Gemini's thoughts, Mistral Large 4, which always reasons), and the APIs
/// count those tokens in the limit of the answer. Without this room, a
/// summary limited to 1,200 tokens was cut by Mistral's reasoning before a
/// word of it was written. A ceiling, not a cost: only the tokens written
/// are billed.
pub(crate) const REASONING_ROOM: u32 = 8_000;
/// The largest limit asked for, within what every current model writes.
pub(crate) const MAX_OUTPUT: u32 = 32_000;

/// The limit of the tokens a call may write: the answer's (the prompt's,
/// else `default`) and the room of the reasoning.
pub(crate) fn output_budget(prompt_max: Option<u32>, default: u32) -> u32 {
    (prompt_max.unwrap_or(default) + REASONING_ROOM).min(MAX_OUTPUT)
}

/// The `data:` of a Server-Sent Event line, if it is one.
pub(crate) fn sse_data(line: &str) -> Option<&str> {
    line.strip_prefix("data:").map(str::trim_start)
}

/// The schema of a structured answer as the APIs accept it in their strict
/// mode: every object closed (`additionalProperties: false`, which the
/// schemas of the prompts already say), and without the constraints of
/// numbers, lengths and list sizes, which the strict modes refuse. The core
/// checks the answer against the prompt's own rules anyway
/// (`answer::read`), so nothing is lost: a list too long is refused there.
pub(crate) fn strict_schema(schema: &Value) -> Value {
    const DROPPED: [&str; 9] =
        ["minimum", "maximum", "exclusiveMinimum", "exclusiveMaximum", "multipleOf", "minLength", "maxLength", "minItems", "maxItems"];
    match schema {
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if DROPPED.contains(&k.as_str()) {
                    continue;
                }
                out.insert(k.clone(), strict_schema(v));
            }
            if out.get("type").and_then(Value::as_str) == Some("object") {
                out.insert("additionalProperties".into(), Value::Bool(false));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(strict_schema).collect()),
        other => other.clone(),
    }
}

/// A structured answer: the text the model wrote, as JSON. A model asked
/// for JSON sometimes fences it (```` ```json ````): the fence is removed,
/// as for the `claude` binary (`answer::read` does the same).
pub(crate) fn parse_structured(text: &str) -> Result<Value, AiError> {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).map(|s| s.trim_end_matches("```").trim()).unwrap_or(t);
    serde_json::from_str(t).map_err(|_| AiError::InvalidOutput("the answer is not the JSON asked for".into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_strict_schema_closes_objects_and_drops_the_constraints() {
        let s = json!({"type": "object", "required": ["choices"], "properties": {
            "choices": {"type": "array", "minItems": 1, "maxItems": 5, "items": {"type": "string", "maxLength": 80}},
            "card": {"type": "object", "properties": {"n": {"type": "integer", "minimum": 0}}}
        }});
        assert_eq!(
            strict_schema(&s),
            json!({"type": "object", "additionalProperties": false, "required": ["choices"], "properties": {
                "choices": {"type": "array", "items": {"type": "string"}},
                "card": {"type": "object", "additionalProperties": false, "properties": {"n": {"type": "integer"}}}
            }})
        );
    }

    #[test]
    fn the_errors_of_a_provider_become_those_of_the_contract() {
        let r = |status, body: &str| Refusal { status, retry_after: Some(30), body: body.into() };
        assert_eq!(r(401, "{}").error("openai", "m").code(), "ai_key_rejected");
        assert_eq!(r(403, "{}").error("openai", "m").code(), "ai_key_rejected");
        assert_eq!(r(404, "{}").error("openai", "m"), AiError::ModelUnknown { model: "m".into() });
        let AiError::RateLimited { resets_at: Some(t) } = r(429, "{}").error("openai", "m") else { panic!() };
        assert!(t > now_secs() + 20);
        assert_eq!(r(529, r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#).error("claude", "m"), AiError::Overloaded("Overloaded".into()));
        assert_eq!(r(400, r#"{"message":"bad"}"#).error("x", "m"), AiError::Failed("bad".into()));
        assert_eq!(r(400, "").message(), "HTTP 400");
    }

    #[test]
    fn the_budget_leaves_room_for_the_reasoning() {
        assert_eq!(output_budget(Some(1_200), 16_000), 9_200);
        assert_eq!(output_budget(None, 16_000), 24_000);
        assert_eq!(output_budget(Some(30_000), 16_000), 32_000);
    }

    #[test]
    fn a_fenced_answer_is_read() {
        assert_eq!(parse_structured("```json\n{\"a\": 1}\n```").unwrap(), json!({"a": 1}));
        assert_eq!(parse_structured(" {\"a\": 1} ").unwrap(), json!({"a": 1}));
        assert!(parse_structured("Sure! {\"a\": 1}").is_err());
    }
}

/// An API key, kept out of every `Debug` print (a log, a panic message).
///
/// Rust note: `Debug` is written by hand rather than derived, so that the
/// key never shows; `expose` is the one way to read it, at the header.
#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn new(key: impl Into<String>) -> ApiKey {
        ApiKey(key.into())
    }

    pub(crate) fn expose(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ApiKey(***)")
    }
}

/// A model a provider offers (`ai_models`): its id, and the name it shows
/// when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelInfo {
    pub id: String,
    pub name: Option<String>,
}
