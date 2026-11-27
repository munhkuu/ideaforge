# Credits

## Inspiration

- [rcgeorge23/business-idea-lab](https://github.com/rcgeorge23/business-idea-lab): an evidence-driven loop for discovering and killing business ideas. ideaforge is a clean-room rewrite. That repository has no license, so none of its code, prompts, templates or documentation were copied or adapted. Only the general method (evidence ledger, hard filters, adversarial review) inspired this one.

## Third-party software

Direct dependencies (Rust crates, compiled into the binary):

| Crate | Used for | License | Source |
|---|---|---|---|
| `clap` | command line | MIT OR Apache-2.0 | https://github.com/clap-rs/clap |
| `rusqlite` (bundled SQLite) | the ledger | MIT (SQLite: public domain) | https://github.com/rusqlite/rusqlite |
| `ureq` (with `rustls`) | HTTPS | MIT OR Apache-2.0 | https://github.com/algesten/ureq |
| `serde`, `serde_json` | JSON | MIT OR Apache-2.0 | https://github.com/serde-rs |
| `regex` | text matching | MIT OR Apache-2.0 | https://github.com/rust-lang/regex |
| `chrono` | timestamps | MIT OR Apache-2.0 | https://github.com/chronotope/chrono |
| `csv` | Google Trends exports | Unlicense OR MIT | https://github.com/BurntSushi/rust-csv |
| `sha2` | cache keys | MIT OR Apache-2.0 | https://github.com/RustCrypto/hashes |
| `tempfile` (tests only) | temporary folders | MIT OR Apache-2.0 | https://github.com/Stebalien/tempfile |

All transitive dependencies use permissive licenses (MIT, Apache-2.0, ISC, BSD-3-Clause, Zlib, Unicode-3.0, CDLA-Permissive-2.0 for the bundled web PKI root list). Run `cargo metadata` to see the full list.

## Services you may connect (your account, their terms)

Hacker News Search API by Algolia, Reddit's public JSON, SearXNG, Brave Search API, Tavily, Google Trends exports, Claude Code, the Anthropic API, and OpenAI-compatible servers. ideaforge ships no data from any of them.

## Assets

- No fonts, images, icons or datasets are bundled. The dashboard uses the system font.
- `docs/dashboard.png` and `docs/dashboard-mobile.png` are screenshots of ideaforge's own demo output.
- The demo profile and evidence in `demo/` are invented. The URLs use reserved `example.*` domains.
