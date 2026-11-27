//! A scripted backend for tests and the offline demo. It never calls a network.
//!
//! Every ideaforge prompt carries a `TASK: <name>` line and, for per-idea
//! tasks, a `SLUG: <slug>` line. The fake looks up `"<task>:<slug>"` first,
//! then `"<task>"`, in its script.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::Llm;
use crate::errors::LlmError;

pub type Script = HashMap<String, Answer>;
/// Shared record of (task, slug) per call, readable after the fake is boxed.
pub type CallLog = Rc<RefCell<Vec<(String, String)>>>;

pub enum Answer {
    Json(Value),
    Text(String),
    Error(LlmError),
    /// Builds the answer from the prompt (the demo uses this to cite real evidence ids).
    Func(Box<dyn Fn(&str) -> Value>),
    /// A different answer on each call; the last one repeats.
    Seq(Vec<Answer>, Cell<usize>),
}

impl Answer {
    pub fn json(v: Value) -> Answer {
        Answer::Json(v)
    }
    pub fn text(s: &str) -> Answer {
        Answer::Text(s.into())
    }
    pub fn err(e: LlmError) -> Answer {
        Answer::Error(e)
    }
    pub fn func(f: impl Fn(&str) -> Value + 'static) -> Answer {
        Answer::Func(Box::new(f))
    }
    pub fn seq(items: Vec<Answer>) -> Answer {
        Answer::Seq(items, Cell::new(0))
    }

    fn render(&self, prompt: &str) -> Result<String, LlmError> {
        match self {
            Answer::Json(v) => Ok(v.to_string()),
            Answer::Text(s) => Ok(s.clone()),
            Answer::Error(e) => Err(e.clone()),
            Answer::Func(f) => Ok(f(prompt).to_string()),
            Answer::Seq(items, i) => {
                let n = i.get();
                i.set(n + 1);
                items[n.min(items.len() - 1)].render(prompt)
            }
        }
    }
}

static TASK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^TASK: (\S+)").unwrap());
static SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^SLUG: (\S+)").unwrap());

pub struct FakeLlm {
    script: Script,
    calls: CallLog,
}

impl FakeLlm {
    pub fn new(script: Script) -> FakeLlm {
        FakeLlm { script, calls: Rc::default() }
    }

    /// (task, slug) of every call so far.
    pub fn calls(&self) -> Vec<(String, String)> {
        self.calls.borrow().clone()
    }

    pub fn call_log(&self) -> CallLog {
        self.calls.clone()
    }
}

impl Llm for FakeLlm {
    fn name(&self) -> &str {
        "fake"
    }

    fn model(&self) -> &str {
        "fake"
    }

    fn complete(&self, _system: &str, prompt: &str) -> Result<String, LlmError> {
        let task = TASK.captures(prompt).map(|c| c[1].to_string()).unwrap_or_else(|| "unknown".into());
        let slug = SLUG.captures(prompt).map(|c| c[1].to_string()).unwrap_or_default();
        self.calls.borrow_mut().push((task.clone(), slug.clone()));
        for key in [format!("{task}:{slug}"), task.clone()] {
            if let Some(answer) = self.script.get(&key) {
                return answer.render(prompt);
            }
        }
        Err(LlmError::Fatal(format!("fake LLM has no answer for task {task:?} slug {slug:?}")))
    }
}
