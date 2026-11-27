"""Workspace settings: which backend, which search sources, and per-run limits.

Settings live in `<home>/config.json`. API keys never go in that file; they
are read from environment variables at run time.
"""

from __future__ import annotations

import json
import os
from dataclasses import asdict, dataclass, field
from pathlib import Path

DEFAULT_HOME = Path("ideaforge-data")

BACKENDS = ("claude-cli", "anthropic", "openai", "fake")
SOURCES = ("paste", "hn", "reddit", "searxng", "brave", "tavily", "trends")

DEFAULT_MODELS = {
    "claude-cli": "sonnet",
    "anthropic": "claude-sonnet-5-5",
    "openai": "gpt-4o-mini",
    "fake": "fake",
}


@dataclass
class Limits:
    max_ideas: int = 5
    max_llm_calls: int = 40
    max_searches: int = 40
    queries_per_idea: int = 4
    results_per_query: int = 5


@dataclass
class Settings:
    backend: str = "claude-cli"
    model: str | None = None
    effort: str | None = None
    sources: list[str] = field(default_factory=lambda: ["paste", "hn", "reddit"])
    searxng_url: str | None = None
    openai_base_url: str = "https://api.openai.com/v1"
    trends_files: list[str] = field(default_factory=list)
    # Minimum seconds between two requests to the same source.
    rate_limit_seconds: dict[str, float] = field(
        default_factory=lambda: {
            "hn": 1.0,
            "reddit": 2.0,
            "searxng": 1.0,
            "brave": 1.1,
            "tavily": 1.0,
        }
    )
    cache_days: int = 14
    retries: int = 4
    backoff_seconds: float = 5.0
    limits: Limits = field(default_factory=Limits)

    def __post_init__(self) -> None:
        if self.backend not in BACKENDS:
            raise ValueError(f"unknown backend {self.backend!r}; pick one of {', '.join(BACKENDS)}")
        bad = [s for s in self.sources if s not in SOURCES]
        if bad:
            raise ValueError(f"unknown search source(s): {', '.join(bad)}")
        if isinstance(self.limits, dict):
            self.limits = Limits(**self.limits)

    @property
    def model_name(self) -> str:
        return self.model or DEFAULT_MODELS[self.backend]

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> Settings:
        known = {k: v for k, v in data.items() if k in cls.__dataclass_fields__}
        return cls(**known)


def config_path(home: Path) -> Path:
    return home / "config.json"


def load_settings(home: Path) -> Settings:
    path = config_path(home)
    if not path.exists():
        return Settings()
    return Settings.from_dict(json.loads(path.read_text("utf-8")))


def save_settings(home: Path, settings: Settings) -> Path:
    home.mkdir(parents=True, exist_ok=True)
    path = config_path(home)
    path.write_text(json.dumps(settings.to_dict(), indent=2) + "\n", "utf-8")
    return path


def env(name: str) -> str | None:
    value = os.environ.get(name, "").strip()
    return value or None
