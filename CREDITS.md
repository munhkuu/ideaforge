# Credits

## Inspiration

- [rcgeorge23/business-idea-lab](https://github.com/rcgeorge23/business-idea-lab): an evidence-driven loop for discovering and killing business ideas. ideaforge is a clean-room rewrite. That repository has no license, so none of its code, prompts, templates or documentation were copied or adapted. Only the general method (evidence ledger, hard filters, adversarial review) inspired this one.

## Third-party software

ideaforge's core uses only the Python standard library.

| Component | Used for | License | Source |
|---|---|---|---|
| `anthropic` (optional extra) | Anthropic API backend | MIT | https://github.com/anthropics/anthropic-sdk-python |
| `pytest` (dev only) | tests | MIT | https://github.com/pytest-dev/pytest |
| `ruff` (dev only) | lint | MIT | https://github.com/astral-sh/ruff |

## Services you may connect (your account, their terms)

Hacker News Search API by Algolia, Reddit's public JSON, SearXNG, Brave Search API, Tavily, Google Trends exports, Claude Code, the Anthropic API, and OpenAI-compatible servers. ideaforge ships no data from any of them.

## Assets

- No fonts, images, icons or datasets are bundled. The dashboard uses the system font.
- `docs/dashboard.png` and `docs/dashboard-mobile.png` are screenshots of ideaforge's own demo output.
- The demo profile and evidence in `ideaforge/demo/` are invented. The URLs use reserved `example.*` domains.
