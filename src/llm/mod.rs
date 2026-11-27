//! LLM backends, JSON extraction, and retry with backoff.

pub mod anthropic;
pub mod claude_cli;
pub mod fake;
pub mod openai;

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use crate::config::{Settings, env};
use crate::errors::LlmError;
use crate::http::Ureq;

pub use fake::{Answer, CallLog, FakeLlm, Script};

/// A backend turns (system, prompt) into text.
pub trait Llm {
    fn name(&self) -> &str;
    fn model(&self) -> &str;
    fn complete(&self, system: &str, prompt: &str) -> Result<String, LlmError>;
}

static FENCE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)```(?:json)?\s*(.*?)```").unwrap());

/// Pull the first JSON object or array out of a model reply.
/// Models sometimes wrap JSON in ``` fences or add a sentence before it.
pub fn extract_json(text: &str) -> Result<Value, LlmError> {
    if text.trim().is_empty() {
        return Err(LlmError::BadOutput("empty reply".into()));
    }
    let mut chunks: Vec<&str> = FENCE.captures_iter(text).map(|c| c.get(1).unwrap().as_str()).collect();
    chunks.push(text);
    for chunk in chunks {
        for (i, ch) in chunk.char_indices() {
            if ch == '{' || ch == '[' {
                let mut stream = serde_json::Deserializer::from_str(&chunk[i..]).into_iter::<Value>();
                if let Some(Ok(v)) = stream.next() {
                    return Ok(v);
                }
            }
        }
    }
    let head: String = text.chars().take(200).collect();
    Err(LlmError::BadOutput(format!("no JSON found in reply: {head:?}")))
}

pub struct Retry<'a> {
    pub retries: u32,
    pub backoff: f64,
    pub sleep: &'a dyn Fn(f64),
}

/// Call the model and return validated JSON.
///
/// - Transient errors, bad JSON and validation failures are retried with
///   exponential backoff.
/// - Usage limits and fatal errors are returned at once: retrying a usage
///   limit every few seconds only burns time, so the pipeline pauses instead.
/// - `on_attempt` runs before every attempt (the pipeline counts calls there
///   and may stop the run).
pub fn call_json<T, E: From<LlmError>>(
    llm: &dyn Llm,
    system: &str,
    prompt: &str,
    validate: &dyn Fn(&Value) -> Result<T, String>,
    retry: &Retry,
    on_attempt: &mut dyn FnMut() -> Result<(), E>,
) -> Result<T, E> {
    let mut last = LlmError::BadOutput("no attempt made".into());
    for attempt in 0..=retry.retries {
        on_attempt()?;
        let outcome =
            llm.complete(system, prompt).and_then(|text| extract_json(&text)).and_then(|v| validate(&v).map_err(LlmError::BadOutput));
        match outcome {
            Ok(v) => return Ok(v),
            Err(e @ (LlmError::UsageLimit(_) | LlmError::Fatal(_))) => return Err(e.into()),
            Err(e) => {
                last = e;
                if attempt < retry.retries {
                    (retry.sleep)(retry.backoff * 2f64.powi(attempt as i32));
                }
            }
        }
    }
    Err(match last {
        LlmError::Transient(m) => LlmError::Transient(m),
        other => LlmError::BadOutput(format!("gave up after {} attempts: {other}", retry.retries + 1)),
    }
    .into())
}

static LIMIT_WORDS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)usage limit|rate limit|limit reached|quota|too many requests|\b429\b|credit balance|resets? at").unwrap()
});

pub fn looks_like_usage_limit(message: &str) -> bool {
    LIMIT_WORDS.is_match(message)
}

/// Build the backend named in the settings. `script` feeds the fake backend.
pub fn make_llm(settings: &Settings, script: Option<Script>) -> Box<dyn Llm> {
    let model = settings.model_name();
    match settings.backend.as_str() {
        "claude-cli" => Box::new(claude_cli::ClaudeCli::new(&model, settings.effort.clone())),
        "anthropic" => Box::new(anthropic::AnthropicApi::new(&model, settings.effort.clone(), Box::new(Ureq))),
        "openai" => Box::new(openai::OpenAiCompatible::new(
            &model,
            &env("IDEAFORGE_OPENAI_BASE_URL").unwrap_or_else(|| settings.openai_base_url.clone()),
            env("OPENAI_API_KEY"),
            Box::new(Ureq),
        )),
        _ => Box::new(FakeLlm::new(script.unwrap_or_default())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::RefCell;

    fn ident(v: &Value) -> Result<Value, String> {
        Ok(v.clone())
    }

    fn one(key: &str, a: Answer) -> Script {
        [(key.to_string(), a)].into_iter().collect()
    }

    fn run(llm: &FakeLlm, retries: u32, sleeps: &RefCell<Vec<f64>>) -> Result<Value, LlmError> {
        let sleep = |s: f64| sleeps.borrow_mut().push(s);
        let retry = Retry { retries, backoff: 2.0, sleep: &sleep };
        call_json::<Value, LlmError>(llm, "s", "TASK: x", &ident, &retry, &mut || Ok(()))
    }

    #[test]
    fn extract_handles_fences_and_chatter() {
        assert_eq!(extract_json("Sure!\n```json\n{\"a\": 1}\n```").unwrap(), json!({"a": 1}));
        assert_eq!(extract_json("Here: {\"a\": [1, 2]} hope it helps").unwrap(), json!({"a": [1, 2]}));
        assert_eq!(extract_json("[1, 2]").unwrap(), json!([1, 2]));
        assert!(extract_json("no json").is_err());
        assert!(extract_json("  ").is_err());
    }

    #[test]
    fn retries_bad_output_then_succeeds() {
        let llm = FakeLlm::new(one("x", Answer::seq(vec![Answer::text("garbage"), Answer::json(json!({"ok": true}))])));
        let sleeps = RefCell::new(vec![]);
        assert_eq!(run(&llm, 2, &sleeps).unwrap(), json!({"ok": true}));
        assert_eq!(*sleeps.borrow(), vec![2.0]);
    }

    #[test]
    fn backoff_is_exponential_and_gives_up() {
        let llm = FakeLlm::new(one("x", Answer::err(LlmError::Transient("down".into()))));
        let sleeps = RefCell::new(vec![]);
        assert!(matches!(run(&llm, 3, &sleeps), Err(LlmError::Transient(_))));
        assert_eq!(*sleeps.borrow(), vec![2.0, 4.0, 8.0]);
    }

    #[test]
    fn usage_limit_is_not_retried() {
        let llm = FakeLlm::new(one("x", Answer::err(LlmError::UsageLimit("limit".into()))));
        let sleeps = RefCell::new(vec![]);
        assert!(matches!(run(&llm, 5, &sleeps), Err(LlmError::UsageLimit(_))));
        assert_eq!(llm.calls().len(), 1);
    }

    #[test]
    fn validator_errors_trigger_retry() {
        let llm = FakeLlm::new(one("x", Answer::seq(vec![Answer::json(json!({"n": 1})), Answer::json(json!({"n": 2}))])));
        let sleep = |_: f64| {};
        let retry = Retry { retries: 1, backoff: 0.0, sleep: &sleep };
        let need_two = |v: &Value| if v["n"] == 2 { Ok(v.clone()) } else { Err("want 2".to_string()) };
        let out: Result<Value, LlmError> = call_json(&llm, "s", "TASK: x", &need_two, &retry, &mut || Ok(()));
        assert_eq!(out.unwrap(), json!({"n": 2}));
    }

    #[test]
    fn on_attempt_can_stop_the_call() {
        let llm = FakeLlm::new(one("x", Answer::json(json!({}))));
        let sleep = |_: f64| {};
        let retry = Retry { retries: 0, backoff: 0.0, sleep: &sleep };
        let out: Result<Value, LlmError> = call_json(&llm, "s", "TASK: x", &ident, &retry, &mut || Err(LlmError::Fatal("budget".into())));
        assert!(out.is_err());
        assert!(llm.calls().is_empty());
    }

    #[test]
    fn usage_limit_words() {
        assert!(looks_like_usage_limit("Claude AI usage limit reached|1764240000"));
        assert!(looks_like_usage_limit("HTTP 429"));
        assert!(!looks_like_usage_limit("socket hang up"));
    }
}
