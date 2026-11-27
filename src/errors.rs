//! Error types shared by the LLM backends, the search layer and the pipeline.

use std::fmt;

/// An LLM call failed. The variant decides what the pipeline does next.
#[derive(Debug, Clone, PartialEq)]
pub enum LlmError {
    /// Worth retrying: network drop, timeout, overload, 5xx.
    Transient(String),
    /// A usage or rate limit. On a subscription this can last hours, so the
    /// run pauses instead of retrying every few seconds.
    UsageLimit(String),
    /// Retrying will not fix it: bad key, unknown model, refusal.
    Fatal(String),
    /// The model answered, but not with the JSON shape we asked for.
    BadOutput(String),
}

impl fmt::Display for LlmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            LlmError::Transient(m) => write!(f, "transient error: {m}"),
            LlmError::UsageLimit(m) => write!(f, "usage limit: {m}"),
            LlmError::Fatal(m) => write!(f, "fatal error: {m}"),
            LlmError::BadOutput(m) => write!(f, "bad model output: {m}"),
        }
    }
}

impl std::error::Error for LlmError {}

/// A search source could not answer. `blocked` means it refused us (403/429/CAPTCHA).
#[derive(Debug, Clone, PartialEq)]
pub struct SourceError {
    pub message: String,
    pub blocked: bool,
}

impl SourceError {
    pub fn new(message: impl Into<String>) -> Self {
        Self { message: message.into(), blocked: false }
    }
    pub fn blocked(message: impl Into<String>) -> Self {
        Self { message: message.into(), blocked: true }
    }
}

impl fmt::Display for SourceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for SourceError {}

/// Why a run stopped.
#[derive(Debug)]
pub enum RunError {
    /// The run stopped early and can be resumed with `ideaforge resume <run_id>`.
    Paused { run_id: String, reason: String },
    /// Bad input from the user (missing profile, unknown mode, ...).
    Invalid(String),
    /// Ledger or file system trouble.
    Io(String),
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunError::Paused { run_id, reason } => write!(f, "run {run_id} paused: {reason}"),
            RunError::Invalid(m) => f.write_str(m),
            RunError::Io(m) => write!(f, "storage error: {m}"),
        }
    }
}

impl std::error::Error for RunError {}

impl From<rusqlite::Error> for RunError {
    fn from(e: rusqlite::Error) -> Self {
        RunError::Io(e.to_string())
    }
}

impl From<std::io::Error> for RunError {
    fn from(e: std::io::Error) -> Self {
        RunError::Io(e.to_string())
    }
}

impl From<serde_json::Error> for RunError {
    fn from(e: serde_json::Error) -> Self {
        RunError::Io(e.to_string())
    }
}
