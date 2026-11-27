//! Any OpenAI-compatible chat endpoint: OpenAI, Ollama, LM Studio, vLLM, llama.cpp server.
//!
//! Set `openai_base_url` in config.json (e.g. http://localhost:11434/v1 for
//! Ollama) and the key in OPENAI_API_KEY (local servers usually accept any value).

use serde_json::{Value, json};

use super::Llm;
use crate::errors::LlmError;
use crate::http::Http;

pub struct OpenAiCompatible {
    pub model: String,
    pub base_url: String,
    pub api_key: Option<String>,
    http: Box<dyn Http>,
}

impl OpenAiCompatible {
    pub fn new(model: &str, base_url: &str, api_key: Option<String>, http: Box<dyn Http>) -> OpenAiCompatible {
        OpenAiCompatible { model: model.into(), base_url: base_url.trim_end_matches('/').into(), api_key, http }
    }
}

impl Llm for OpenAiCompatible {
    fn name(&self) -> &str {
        "openai"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn complete(&self, system: &str, prompt: &str) -> Result<String, LlmError> {
        let body = json!({
            "model": self.model,
            "messages": [{"role": "system", "content": system}, {"role": "user", "content": prompt}],
        })
        .to_string();
        let mut headers: Vec<(&str, String)> = vec![("Content-Type", "application/json".into())];
        if let Some(k) = &self.api_key {
            headers.push(("Authorization", format!("Bearer {k}")));
        }
        let url = format!("{}/chat/completions", self.base_url);
        let resp = self
            .http
            .send("POST", &url, &headers, Some(&body), 600)
            .map_err(|e| LlmError::Transient(format!("can't reach {}: {e}", self.base_url)))?;
        let detail: String = resp.body.chars().take(300).collect();
        match resp.status {
            200 => {}
            429 => return Err(LlmError::UsageLimit(format!("429 from {}: {detail}", self.base_url))),
            400 | 401 | 403 | 404 => return Err(LlmError::Fatal(format!("{} from {}: {detail}", resp.status, self.base_url))),
            s => return Err(LlmError::Transient(format!("{s} from {}: {detail}", self.base_url))),
        }
        let data: Value = serde_json::from_str(&resp.body).map_err(|_| LlmError::Transient(format!("unexpected response: {detail}")))?;
        data["choices"][0]["message"]["content"]
            .as_str()
            .map(String::from)
            .ok_or_else(|| LlmError::Transient(format!("unexpected response shape: {detail}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{FnHttp, Response};

    fn backend(status: u16, body: &'static str) -> OpenAiCompatible {
        let http = FnHttp(move |_: &str, _: &str, _: &[(&str, String)], _: Option<&str>| Ok(Response { status, body: body.into() }));
        OpenAiCompatible::new("m", "http://localhost:1/v1/", None, Box::new(http))
    }

    #[test]
    fn maps_status_codes_and_reads_content() {
        assert!(matches!(backend(429, "rate").complete("s", "p"), Err(LlmError::UsageLimit(_))));
        assert!(matches!(backend(401, "no").complete("s", "p"), Err(LlmError::Fatal(_))));
        assert!(matches!(backend(503, "busy").complete("s", "p"), Err(LlmError::Transient(_))));
        assert_eq!(backend(200, r#"{"choices": [{"message": {"content": "hey"}}]}"#).complete("s", "p").unwrap(), "hey");
    }

    #[test]
    fn network_failure_is_transient() {
        let http = FnHttp(|_: &str, _: &str, _: &[(&str, String)], _: Option<&str>| Err("refused".to_string()));
        let b = OpenAiCompatible::new("m", "http://localhost:1/v1", None, Box::new(http));
        assert!(matches!(b.complete("s", "p"), Err(LlmError::Transient(_))));
    }
}
