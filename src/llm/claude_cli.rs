//! Claude Code CLI backend: `claude -p`, billed to your Claude subscription.
//!
//! Tools are switched off (`--tools ""`), so the model can only answer with
//! text. ideaforge does all searching and writing itself.

use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{Llm, looks_like_usage_limit};
use crate::errors::LlmError;

pub struct ClaudeCli {
    pub model: String,
    pub effort: Option<String>,
    pub binary: String,
    pub timeout: Duration,
}

impl ClaudeCli {
    pub fn new(model: &str, effort: Option<String>) -> ClaudeCli {
        ClaudeCli { model: model.into(), effort, binary: "claude".into(), timeout: Duration::from_secs(600) }
    }

    pub fn args(&self, system: &str) -> Vec<String> {
        let mut a: Vec<String> =
            ["-p", "--output-format", "json", "--model", &self.model, "--tools", "", "--no-session-persistence", "--system-prompt", system]
                .iter()
                .map(|s| s.to_string())
                .collect();
        if let Some(e) = &self.effort {
            a.push("--effort".into());
            a.push(e.clone());
        }
        a
    }
}

/// Find a program on PATH (or accept a path to it).
pub fn which(binary: &str) -> bool {
    if binary.contains('/') {
        return Path::new(binary).is_file();
    }
    std::env::var_os("PATH").is_some_and(|paths| std::env::split_paths(&paths).any(|dir| dir.join(binary).is_file()))
}

impl Llm for ClaudeCli {
    fn name(&self) -> &str {
        "claude-cli"
    }

    fn model(&self) -> &str {
        &self.model
    }

    fn complete(&self, system: &str, prompt: &str) -> Result<String, LlmError> {
        if !which(&self.binary) {
            return Err(LlmError::Fatal(format!("'{}' not found. Install Claude Code or pick another backend.", self.binary)));
        }
        let mut child = Command::new(&self.binary)
            .args(self.args(system))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| LlmError::Transient(format!("could not start claude: {e}")))?;
        let mut stdin = child.stdin.take().unwrap();
        let input = prompt.to_string();
        let writer = thread::spawn(move || {
            let _ = stdin.write_all(input.as_bytes());
        });
        let mut out_pipe = child.stdout.take().unwrap();
        let mut err_pipe = child.stderr.take().unwrap();
        let out_reader = thread::spawn(move || {
            let mut s = String::new();
            let _ = out_pipe.read_to_string(&mut s);
            s
        });
        let err_reader = thread::spawn(move || {
            let mut s = String::new();
            let _ = err_pipe.read_to_string(&mut s);
            s
        });
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break status,
                Ok(None) if start.elapsed() > self.timeout => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(LlmError::Transient(format!("claude -p timed out after {}s", self.timeout.as_secs())));
                }
                Ok(None) => thread::sleep(Duration::from_millis(100)),
                Err(e) => return Err(LlmError::Transient(e.to_string())),
            }
        };
        let _ = writer.join();
        let stdout = out_reader.join().unwrap_or_default();
        let stderr = err_reader.join().unwrap_or_default();
        parse_cli_output(&stdout, &stderr, status.code().unwrap_or(-1))
    }
}

/// Turn `claude -p --output-format json` output into text, or a typed error.
///
/// The CLI reports failures in the JSON (`is_error: true`) as well as through
/// the exit code. The old lab crashed on those; here each becomes an error the
/// pipeline knows how to handle.
pub fn parse_cli_output(stdout: &str, stderr: &str, code: i32) -> Result<String, LlmError> {
    let mut payload: Option<Value> = serde_json::from_str(stdout.trim()).ok();
    if let Some(Value::Array(events)) = &payload {
        // some versions print a list of events
        payload = events.iter().rev().find(|e| e["type"] == "result").cloned();
    }
    if let Some(p) = payload.filter(Value::is_object) {
        let msg = ["result", "error", "subtype"]
            .iter()
            .find_map(|k| p.get(*k).and_then(Value::as_str).filter(|s| !s.is_empty()))
            .unwrap_or("")
            .to_string();
        let subtype = p.get("subtype").and_then(Value::as_str).unwrap_or("success");
        if p.get("is_error").and_then(Value::as_bool).unwrap_or(false) || subtype != "success" {
            if looks_like_usage_limit(&msg) {
                return Err(LlmError::UsageLimit(msg));
            }
            let lower = msg.to_lowercase();
            if lower.contains("auth") || lower.contains("login") || lower.contains("api key") {
                return Err(LlmError::Fatal(msg));
            }
            return Err(LlmError::Transient(if msg.is_empty() { "claude -p reported an error".into() } else { msg }));
        }
        return Ok(p.get("result").and_then(Value::as_str).unwrap_or("").to_string());
    }
    let detail: String = if stderr.trim().is_empty() { stdout } else { stderr }.trim().chars().take(500).collect();
    if looks_like_usage_limit(&detail) {
        return Err(LlmError::UsageLimit(detail));
    }
    if code != 0 {
        return Err(LlmError::Transient(format!("claude -p exited {code}: {detail}")));
    }
    Err(LlmError::Transient(format!("unreadable output from claude -p: {detail}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn success() {
        let out = json!({"type": "result", "subtype": "success", "is_error": false, "result": "{\"a\": 1}"}).to_string();
        assert_eq!(parse_cli_output(&out, "", 0).unwrap(), "{\"a\": 1}");
    }

    #[test]
    fn is_error_usage_limit() {
        let out = json!({"type": "result", "subtype": "success", "is_error": true, "result": "Claude AI usage limit reached|1764240000"})
            .to_string();
        assert!(matches!(parse_cli_output(&out, "", 1), Err(LlmError::UsageLimit(_))));
    }

    #[test]
    fn is_error_other_is_transient() {
        let out = json!({"type": "result", "subtype": "error_during_execution", "is_error": true, "result": "API Error: socket hang up"})
            .to_string();
        assert!(matches!(parse_cli_output(&out, "", 1), Err(LlmError::Transient(_))));
    }

    #[test]
    fn auth_error_is_fatal() {
        let out = json!({"type": "result", "is_error": true, "result": "Invalid API key · Please run /login"}).to_string();
        assert!(matches!(parse_cli_output(&out, "", 1), Err(LlmError::Fatal(_))));
    }

    #[test]
    fn garbage_is_transient() {
        assert!(matches!(parse_cli_output("segfault", "boom", 139), Err(LlmError::Transient(_))));
    }

    #[test]
    fn event_list_output() {
        let out = json!([{"type": "system"}, {"type": "result", "subtype": "success", "result": "hi"}]).to_string();
        assert_eq!(parse_cli_output(&out, "", 0).unwrap(), "hi");
    }

    #[test]
    fn args_disable_tools() {
        let a = ClaudeCli::new("sonnet", Some("low".into())).args("sys");
        let i = a.iter().position(|x| x == "--tools").unwrap();
        assert_eq!(a[i + 1], "");
        assert!(a.contains(&"--effort".to_string()) && a.contains(&"--no-session-persistence".to_string()));
    }

    #[test]
    fn missing_binary_is_fatal() {
        let mut c = ClaudeCli::new("sonnet", None);
        c.binary = "definitely-not-a-real-binary-xyz".into();
        assert!(matches!(c.complete("s", "p"), Err(LlmError::Fatal(_))));
    }
}
