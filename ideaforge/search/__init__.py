"""The search hub: runs a query across every enabled source, with caching and rate limits.

One failing source never stops a run. Failures are collected and shown in the
report, and a source that refuses us twice is switched off for the rest of the
run so we don't keep knocking.
"""

from __future__ import annotations

import hashlib
import json
import time
from collections.abc import Callable
from pathlib import Path

from ..config import Settings, env
from .base import HTTP, Result, SourceError, default_http, redact
from .sources import Brave, HackerNews, Paste, Reddit, SearXNG, Source, Tavily, Trends

__all__ = ["Result", "SearchHub", "SourceError", "build_sources"]


def build_sources(settings: Settings, home: Path, http: HTTP = default_http) -> list[Source]:
    makers = {
        "paste": lambda: Paste(home / "paste"),
        "hn": lambda: HackerNews(http),
        "reddit": lambda: Reddit(http),
        "searxng": lambda: SearXNG(settings.searxng_url, http),
        "brave": lambda: Brave(env("BRAVE_API_KEY"), http),
        "tavily": lambda: Tavily(env("TAVILY_API_KEY"), http),
        "trends": lambda: Trends([home / f if not Path(f).is_absolute() else Path(f) for f in settings.trends_files]),
    }
    return [makers[name]() for name in settings.sources]


class SearchHub:
    def __init__(
        self,
        sources: list[Source],
        cache_dir: Path,
        rate_limits: dict[str, float] | None = None,
        cache_days: int = 14,
        clock: Callable[[], float] = time.time,
        sleep: Callable[[float], None] = time.sleep,
    ):
        self.sources = sources
        self.cache_dir = cache_dir
        self.rate_limits = rate_limits or {}
        self.cache_seconds = cache_days * 86400
        self.clock = clock
        self.sleep = sleep
        self.last_call: dict[str, float] = {}
        self.strikes: dict[str, int] = {}
        self.failures: list[dict] = []
        self.stats: dict[str, dict[str, int]] = {}

    def usable(self) -> list[Source]:
        return [s for s in self.sources if s.available() and self.strikes.get(s.name, 0) < 2]

    def _cache_file(self, source: str, query: str, n: int) -> Path:
        digest = hashlib.sha256(f"{source}\n{query}\n{n}".encode()).hexdigest()[:24]
        return self.cache_dir / source / f"{digest}.json"

    def _stat(self, source: str, key: str) -> None:
        self.stats.setdefault(source, {"ok": 0, "cached": 0, "failed": 0, "results": 0})[key] += 1

    def _wait_turn(self, source: str) -> None:
        gap = self.rate_limits.get(source, 0.0)
        last = self.last_call.get(source)
        if gap and last is not None:
            delay = last + gap - self.clock()
            if delay > 0:
                self.sleep(delay)
        self.last_call[source] = self.clock()

    def search_source(self, source: Source, query: str, n: int) -> tuple[list[Result], bool]:
        """Returns (results, came_from_network)."""
        cache = self._cache_file(source.name, query, n)
        local = source.name in ("paste", "trends")  # always re-read local files
        if not local and cache.exists():
            saved = json.loads(cache.read_text("utf-8"))
            if self.clock() - saved["time"] < self.cache_seconds:
                self._stat(source.name, "cached")
                return [Result(**r) for r in saved["results"]], False
        self._wait_turn(source.name)
        results = source.search(query, n)
        for r in results:
            r.title, r.snippet = redact(r.title), redact(r.snippet)
        if not local:
            cache.parent.mkdir(parents=True, exist_ok=True)
            cache.write_text(
                json.dumps({"time": self.clock(), "query": query, "results": [r.to_dict() for r in results]},
                           ensure_ascii=False),
                "utf-8",
            )
        return results, True

    def search(self, query: str, n: int, on_network: Callable[[], None] | None = None) -> list[Result]:
        merged: list[Result] = []
        seen: set[str] = set()
        for source in self.usable():
            try:
                results, networked = self.search_source(source, query, n)
                if networked:
                    self._stat(source.name, "ok")
                    if on_network and source.name not in ("paste", "trends"):
                        on_network()
            except SourceError as exc:
                self._stat(source.name, "failed")
                if exc.blocked:
                    self.strikes[source.name] = self.strikes.get(source.name, 0) + 1
                self.failures.append({"source": source.name, "query": query, "error": str(exc), "blocked": exc.blocked})
                continue
            for r in results:
                key = r.url if not r.url.startswith(("paste:", "file:")) else r.url + r.snippet[:60]
                if key in seen:
                    continue
                seen.add(key)
                merged.append(r)
                self.stats[source.name]["results"] += 1
        return merged

    def report(self) -> list[dict]:
        """Per-source status for the dashboard."""
        rows = []
        for s in self.sources:
            st = self.stats.get(s.name, {"ok": 0, "cached": 0, "failed": 0, "results": 0})
            if not s.available():
                status = f"not set up ({s.needs})" if s.needs else "not available"
            elif self.strikes.get(s.name, 0) >= 2:
                status = "switched off: refused us twice"
            elif st["failed"] and not (st["ok"] or st["cached"]):
                status = "failing"
            else:
                status = "ok"
            rows.append({"source": s.name, "status": status, **st})
        return rows
