//! ideaforge: an evidence-first lab that tries to kill business ideas before you build them.

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod config;
pub mod demo;
pub mod errors;
pub mod guardrail;
pub mod http;
pub mod ledger;
pub mod llm;
pub mod pipeline;
pub mod profile;
pub mod prompts;
pub mod report;
pub mod scoring;
pub mod search;
