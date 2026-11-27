//! Workspace settings: which backend, which search sources, and per-run limits.
//!
//! Settings live in `<home>/config.json`. API keys never go in that file; they
//! are read from environment variables at run time.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::errors::RunError;

pub const DEFAULT_HOME: &str = "ideaforge-data";
pub const BACKENDS: &[&str] = &["claude-cli", "anthropic", "openai", "fake"];
pub const SOURCES: &[&str] = &["paste", "hn", "reddit", "searxng", "brave", "tavily", "trends"];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Limits {
    pub max_ideas: usize,
    pub max_llm_calls: u32,
    pub max_searches: u32,
    pub queries_per_idea: usize,
    pub results_per_query: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { max_ideas: 5, max_llm_calls: 40, max_searches: 40, queries_per_idea: 4, results_per_query: 5 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub backend: String,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub sources: Vec<String>,
    pub searxng_url: Option<String>,
    pub openai_base_url: String,
    pub trends_files: Vec<String>,
    /// Minimum seconds between two requests to the same source.
    pub rate_limit_seconds: BTreeMap<String, f64>,
    pub cache_days: u32,
    pub retries: u32,
    pub backoff_seconds: f64,
    pub limits: Limits,
}

impl Default for Settings {
    fn default() -> Self {
        let rate = [("hn", 1.0), ("reddit", 2.0), ("searxng", 1.0), ("brave", 1.1), ("tavily", 1.0)]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
        Self {
            backend: "claude-cli".into(),
            model: None,
            effort: None,
            sources: vec!["paste".into(), "hn".into(), "reddit".into()],
            searxng_url: None,
            openai_base_url: "https://api.openai.com/v1".into(),
            trends_files: vec![],
            rate_limit_seconds: rate,
            cache_days: 14,
            retries: 4,
            backoff_seconds: 5.0,
            limits: Limits::default(),
        }
    }
}

impl Settings {
    pub fn check(&self) -> Result<(), RunError> {
        if !BACKENDS.contains(&self.backend.as_str()) {
            return Err(RunError::Invalid(format!("unknown backend {:?}; pick one of {}", self.backend, BACKENDS.join(", "))));
        }
        let bad: Vec<&str> = self.sources.iter().map(String::as_str).filter(|s| !SOURCES.contains(s)).collect();
        if !bad.is_empty() {
            return Err(RunError::Invalid(format!("unknown search source(s): {}", bad.join(", "))));
        }
        Ok(())
    }

    pub fn model_name(&self) -> String {
        if let Some(m) = &self.model {
            return m.clone();
        }
        match self.backend.as_str() {
            "claude-cli" => "sonnet",
            "anthropic" => "claude-sonnet-5-5",
            "openai" => "gpt-4o-mini",
            _ => "fake",
        }
        .into()
    }
}

pub fn config_path(home: &Path) -> PathBuf {
    home.join("config.json")
}

pub fn load_settings(home: &Path) -> Result<Settings, RunError> {
    let path = config_path(home);
    if !path.exists() {
        return Ok(Settings::default());
    }
    let s: Settings = serde_json::from_str(&fs::read_to_string(path)?).map_err(|e| RunError::Invalid(format!("bad config.json: {e}")))?;
    s.check()?;
    Ok(s)
}

pub fn save_settings(home: &Path, s: &Settings) -> Result<PathBuf, RunError> {
    s.check()?;
    fs::create_dir_all(home)?;
    let path = config_path(home);
    fs::write(&path, serde_json::to_string_pretty(s)? + "\n")?;
    Ok(path)
}

pub fn env(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_unknown_backend_and_source() {
        assert!(Settings { backend: "gpt".into(), ..Settings::default() }.check().is_err());
        assert!(Settings { sources: vec!["google".into()], ..Settings::default() }.check().is_err());
        assert!(Settings::default().check().is_ok());
    }

    #[test]
    fn default_models() {
        let s = Settings { backend: "anthropic".into(), ..Settings::default() };
        assert_eq!(s.model_name(), "claude-sonnet-5-5");
        assert_eq!(Settings { model: Some("x".into()), ..s }.model_name(), "x");
    }

    #[test]
    fn partial_config_fills_defaults() {
        let s: Settings = serde_json::from_str(r#"{"backend": "fake", "limits": {"max_ideas": 2}}"#).unwrap();
        assert_eq!(s.limits.max_ideas, 2);
        assert_eq!(s.limits.max_searches, 40);
        assert_eq!(s.sources, vec!["paste", "hn", "reddit"]);
    }
}
