# Contributing

Thanks for helping. Keep changes small and tested.

```bash
cargo fmt
cargo clippy --all-targets -- -D warnings
cargo test
cargo run -- --home /tmp/ideaforge-demo demo
```

Ground rules:

- Tests never touch the network or a real model. Use `FakeLlm` (`src/llm/fake.rs`), `FakeSource` (`src/search/mod.rs`, `testing` module) and `FnHttp` (`src/http.rs`).
- Scoring rules live in `src/scoring.rs` and must stay pure functions with tests.
- New search sources implement the `Source` trait in `src/search/sources.rs`, return `SourceError` on failure (`SourceError::blocked` for 403/429/CAPTCHA), take an `&dyn Http` so they can be faked, and get a parsing test.
- No feature may collect contact details or send messages. Customer discovery stops at drafts the user sends by hand. Pull requests that add scraping of contacts or automated outreach will be closed.
- This is a clean-room project. Don't paste code, prompts or text from unlicensed projects, including the one that inspired it.
