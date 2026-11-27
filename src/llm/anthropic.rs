//! Anthropic API backend over plain HTTPS (there is no official Rust SDK).
//!
//! Credentials: `ANTHROPIC_API_KEY`, or, if that is unset and the `ant` CLI is
//! logged in, a short-lived OAuth token from `ant auth print-credentials`.
//!
//! Server-side refusal fallbacks are on (`fallbacks: "default"`): if a safety
//! classifier declines a request, the API retries it on a fallback model in
//! the same call. A refusal that survives the fallback is a fatal error.

use std::process::Command;

use serde_json::{Value, json};

use super::Llm;
use super::claude_cli::which;
use crate::config::env;
use crate::errors::LlmError;
use crate::http::Http;

pub const API_VERSION: &str = "2026-10-21";
pub const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";
const OAUTH_BETA: &str = "oauth-2025-04-20";

pub struct AnthropicApi {
    pub model: String,
    pub effort: Option<String>,
    pub max_tokens: u32,
    pub base_url: String,
    pub api_key: Option<String>,
    http: Box<dyn Http>,
}

enum Credential {
    Key(String),
    Bearer(String),
}

impl AnthropicApi {
    pub fn new(model: &str, effort: Option<String>, http: Box<dyn Http>) -> AnthropicApi {
        AnthropicApi {
            model: model.into(),
            effort,
            max_tokens: 16000,
            base_url: env("ANTHROPIC_BASE_URL").unwrap_or_else(|| "https://api.anthropic.com".into()),
            api_key: env("ANTHROPIC_API_KEY"),
            http,
        }
    }

    fn credential(&self) -> Result<Credential, LlmError> {
        if let Some(k) = &self.api_key {
            return Ok(Credential::Key(k.clone()));
        }
        if which("ant")
            && let Ok(out) = Command::new("ant").args(["auth", "print-credentials", "--access-token"]).output()
            && out.status.success()
        {
            let token = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !token.is_empty() {
                return Ok(Credential::Bearer(token));
            }
        }
        Err(LlmError::Fatal("no Anthropic credentials: export ANTHROPIC_API_KEY or run `ant auth login`".into()))
    }

    pub fn body(&self, system: &str, prompt: &str) -> Value {
        let mut body = json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "system": system,
            "messages": [{"role": "user", "content": prompt}],
            "fallbacks": "default",
        });
        if let Some(e) = &self.effort {
            body["output_config"] = json!({"effort": e});
        }
        body
    }
}

impl Llm for AnthropicApi {
    fn name(&self) -> &str {
        "anthropic"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn complete(&self, system: &str, prompt: &str) -> Result<String, LlmError> {
        let mut headers: Vec<(&str, String)> = vec![("content-type", "application/json".into()), ("anthropic-version", API_VERSION.into())];
        match self.credential()? {
            Credential::Key(k) => {
                headers.push(("x-api-key", k));
                headers.push(("anthropic-beta", FALLBACK_BETA.into()));
            }
            Credential::Bearer(t) => {
                headers.push(("authorization", format!("Bearer {t}")));
                headers.push(("anthropic-beta", format!("{FALLBACK_BETA},{OAUTH_BETA}")));
            }
        }
        let url = format!("{}/v1/messages", self.base_url.trim_end_matches('/'));
        let body = self.body(system, prompt).to_string();
        let resp =
            self.http.send("POST", &url, &headers, Some(&body), 600).map_err(|e| LlmError::Transient(format!("network error: {e}")))?;
        let data: Value = serde_json::from_str(&resp.body).unwrap_or(Value::Null);
        let message = data["error"]["message"].as_str().unwrap_or(&resp.body).chars().take(300).collect::<String>();
        match resp.status {
            200 => {}
            401 => return Err(LlmError::Fatal(format!("Anthropic API key rejected: {message}"))),
            403 => return Err(LlmError::Fatal(format!("permission denied: {message}"))),
            404 => return Err(LlmError::Fatal(format!("unknown model {:?}: {message}", self.model))),
            400 | 413 | 422 => return Err(LlmError::Fatal(format!("bad request: {message}"))),
            429 => return Err(LlmError::UsageLimit(format!("rate limited: {message}"))),
            s => return Err(LlmError::Transient(format!("API error {s}: {message}"))),
        }
        let stop = data["stop_reason"].as_str().unwrap_or("");
        if stop == "refusal" {
            return Err(LlmError::Fatal("the model declined this request (stop_reason=refusal)".into()));
        }
        let text: String =
            data["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).collect();
        if stop == "max_tokens" && text.trim().is_empty() {
            return Err(LlmError::Transient("reply hit max_tokens before any text".into()));
        }
        Ok(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{FnHttp, Response};
    use std::sync::{Arc, Mutex};

    fn api(status: u16, body: &'static str, seen: Arc<Mutex<Vec<String>>>) -> AnthropicApi {
        let http = FnHttp(move |_m: &str, url: &str, headers: &[(&str, String)], body_in: Option<&str>| {
            let mut s = seen.lock().unwrap();
            s.push(url.to_string());
            s.extend(headers.iter().map(|(k, v)| format!("{k}: {v}")));
            s.push(body_in.unwrap_or("").to_string());
            Ok(Response { status, body: body.to_string() })
        });
        let mut a = AnthropicApi::new("claude-sonnet-5-5", None, Box::new(http));
        a.api_key = Some("test-key".into());
        a.base_url = "https://api.anthropic.com".into();
        a
    }

    #[test]
    fn sends_version_fallbacks_and_reads_text() {
        let seen = Arc::new(Mutex::new(vec![]));
        let a = api(200, r#"{"stop_reason": "end_turn", "content": [{"type": "text", "text": "{\"a\": 1}"}]}"#, seen.clone());
        assert_eq!(a.complete("sys", "hi").unwrap(), "{\"a\": 1}");
        let s = seen.lock().unwrap().join("\n");
        assert!(s.contains("https://api.anthropic.com/v1/messages"));
        assert!(s.contains("anthropic-version: 2026-10-21"));
        assert!(s.contains("anthropic-beta: server-side-fallback-2026-07-01"));
        assert!(s.contains("x-api-key: test-key"));
        assert!(s.contains(r#""fallbacks":"default""#));
        assert!(s.contains(r#""model":"claude-sonnet-5-5""#));
    }

    #[test]
    fn refusal_is_fatal() {
        let a = api(200, r#"{"stop_reason": "refusal", "content": []}"#, Arc::default());
        assert!(matches!(a.complete("s", "p"), Err(LlmError::Fatal(_))));
    }

    #[test]
    fn status_codes_map_to_error_kinds() {
        assert!(matches!(api(429, r#"{"error": {"message": "slow"}}"#, Arc::default()).complete("s", "p"), Err(LlmError::UsageLimit(_))));
        assert!(matches!(api(401, "{}", Arc::default()).complete("s", "p"), Err(LlmError::Fatal(_))));
        assert!(matches!(api(529, "{}", Arc::default()).complete("s", "p"), Err(LlmError::Transient(_))));
    }

    #[test]
    fn effort_goes_in_output_config() {
        let mut a = api(200, "{}", Arc::default());
        a.effort = Some("low".into());
        assert_eq!(a.body("s", "p")["output_config"]["effort"], "low");
    }
}
