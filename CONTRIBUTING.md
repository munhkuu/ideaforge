# Contributing

Thanks for helping. Keep changes small and tested.

```bash
python3 -m venv .venv
.venv/bin/pip install -e ".[dev]"
.venv/bin/ruff check .
.venv/bin/pytest -q
```

Ground rules:

- Tests never touch the network or a real model. Use `FakeLLM` and the fake sources in `tests/conftest.py`.
- Scoring rules live in `ideaforge/scoring.py` and must stay pure functions with tests.
- New search sources subclass `Source` in `ideaforge/search/sources.py`, raise `SourceError` on failure (`blocked=True` for 403/429/CAPTCHA), and get a parsing test with a fake HTTP function.
- No feature may collect contact details or send messages. Customer discovery stops at drafts the user sends by hand. Pull requests that add scraping of contacts or automated outreach will be closed.
- This is a clean-room project. Don't paste code, prompts or text from unlicensed projects, including the one that inspired it.
