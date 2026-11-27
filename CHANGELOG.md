# Changelog

## 0.2.0 (2026-11-28)

Rewritten in Rust. Same features, commands, files and scoring rules as 0.1.0.

- One self-contained binary: `cargo install --git https://github.com/munhkuu/ideaforge`. SQLite is bundled; HTTPS uses rustls. No Python needed.
- The Anthropic backend talks to the Messages API over plain HTTPS (no SDK), with the same refusal fallback, and can use an `ant` CLI login when `ANTHROPIC_API_KEY` is unset.
- The demo profile and evidence are compiled into the binary.
- Workspaces from 0.1.0 (`config.json`, `profiles/`, `paste/`, `ledger.db`) keep working.
- 85 offline tests (unit tests plus end-to-end tests of the binary); CI runs fmt, clippy and the demo.

## 0.1.0 (2026-11-27)

First release.

- Kill-first scoring: 6 kill criteria, a 6-criterion weighted score card (100 points), citations required, uncited scores count as guesses at half weight. Verdicts: alive, parked, killed.
- Adversarial critic pass that may only lower scores or add an evidence-backed kill.
- Three modes: `invent`, `dig "<niche>"`, `validate "<idea>"`.
- Guided start: `ideaforge init` saves a founder profile (place, niche, budget, hours, skills, languages, hard constraints).
- Search sources: paste mode, Hacker News (Algolia), Reddit, SearXNG, Brave, Tavily, Google Trends CSV. On-disk cache, per-source rate limits, a source that refuses twice is switched off for the run, failures shown in the report.
- Resumable runs: a checkpoint per step in a SQLite ledger, retry with exponential backoff, usage limits pause the run, `ideaforge resume`.
- Backends: Claude Code CLI (`claude -p`), Anthropic API (`claude-sonnet-5-5` by default, server-side refusal fallback on), OpenAI-compatible endpoints (including local models), and a scripted fake.
- Outputs: a self-contained HTML dashboard, a one-page brief per alive idea, and a 7-day cheapest-test plan for the top idea.
- Outreach guardrail: contact details are masked in evidence; plan steps suggesting scraping, bought lists or cold messages are removed.
- Offline demo: `ideaforge demo`.
