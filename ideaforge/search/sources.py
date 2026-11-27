"""Search sources. Each one turns a query into a list of `Result`s or raises SourceError."""

from __future__ import annotations

import csv
import json
import re
from datetime import datetime, timezone
from pathlib import Path

from .base import HTTP, Result, SourceError, clean, default_http, qs, terms


class Source:
    name = "base"
    needs = ""  # human hint shown by `ideaforge sources` when a source isn't usable

    def __init__(self, http: HTTP = default_http):
        self.http = http

    def available(self) -> bool:
        return True

    def search(self, query: str, n: int) -> list[Result]:  # pragma: no cover - interface
        raise NotImplementedError


class HackerNews(Source):
    """Hacker News via the public Algolia API. Stories and comments, no key."""

    name = "hn"

    def search(self, query: str, n: int) -> list[Result]:
        url = "https://hn.algolia.com/api/v1/search?" + qs(
            {"query": query, "tags": "(story,comment)", "hitsPerPage": n}
        )
        data = self.http("GET", url, {}, None)
        out = []
        for hit in data.get("hits", [])[:n]:
            item = f"https://news.ycombinator.com/item?id={hit.get('objectID')}"
            text = hit.get("comment_text") or hit.get("story_text") or ""
            title = hit.get("title") or hit.get("story_title") or "HN comment"
            when = (hit.get("created_at") or "")[:10]
            meta = f"[{when}, {hit.get('points') or 0} points, {hit.get('num_comments') or 0} comments] "
            out.append(Result(self.name, query, hit.get("url") or item, clean(title, 160), clean(meta + text)))
        return out


class Reddit(Source):
    """Reddit's public search JSON. No key, but Reddit may refuse anonymous clients."""

    name = "reddit"

    def search(self, query: str, n: int) -> list[Result]:
        url = "https://www.reddit.com/search.json?" + qs({"q": query, "limit": n, "sort": "relevance"})
        data = self.http("GET", url, {}, None)
        out = []
        for child in (data.get("data") or {}).get("children", [])[:n]:
            post = child.get("data", {})
            when = ""
            if post.get("created_utc"):
                when = datetime.fromtimestamp(post["created_utc"], timezone.utc).strftime("%Y-%m-%d")
            meta = f"[r/{post.get('subreddit', '?')}, {when}, {post.get('num_comments', 0)} comments] "
            out.append(
                Result(
                    self.name,
                    query,
                    "https://www.reddit.com" + post.get("permalink", ""),
                    clean(post.get("title"), 160),
                    clean(meta + (post.get("selftext") or "")),
                )
            )
        return out


class SearXNG(Source):
    """A SearXNG instance you run yourself (JSON output must be enabled)."""

    name = "searxng"
    needs = "set searxng_url in config.json (e.g. http://localhost:8888)"

    def __init__(self, base_url: str | None, http: HTTP = default_http):
        super().__init__(http)
        self.base_url = (base_url or "").rstrip("/")

    def available(self) -> bool:
        return bool(self.base_url)

    def search(self, query: str, n: int) -> list[Result]:
        data = self.http("GET", f"{self.base_url}/search?" + qs({"q": query, "format": "json"}), {}, None)
        return [
            Result(self.name, query, r.get("url", ""), clean(r.get("title"), 160), clean(r.get("content")))
            for r in data.get("results", [])[:n]
        ]


class Brave(Source):
    """Brave Search API with your key in BRAVE_API_KEY."""

    name = "brave"
    needs = "export BRAVE_API_KEY"

    def __init__(self, key: str | None, http: HTTP = default_http):
        super().__init__(http)
        self.key = key

    def available(self) -> bool:
        return bool(self.key)

    def search(self, query: str, n: int) -> list[Result]:
        url = "https://api.search.brave.com/res/v1/web/search?" + qs({"q": query, "count": n})
        data = self.http("GET", url, {"X-Subscription-Token": self.key}, None)
        return [
            Result(self.name, query, r.get("url", ""), clean(r.get("title"), 160), clean(r.get("description")))
            for r in (data.get("web") or {}).get("results", [])[:n]
        ]


class Tavily(Source):
    """Tavily search API with your key in TAVILY_API_KEY."""

    name = "tavily"
    needs = "export TAVILY_API_KEY"

    def __init__(self, key: str | None, http: HTTP = default_http):
        super().__init__(http)
        self.key = key

    def available(self) -> bool:
        return bool(self.key)

    def search(self, query: str, n: int) -> list[Result]:
        body = json.dumps({"query": query, "max_results": n}).encode()
        data = self.http(
            "POST",
            "https://api.tavily.com/search",
            {"Authorization": f"Bearer {self.key}", "Content-Type": "application/json"},
            body,
        )
        return [
            Result(self.name, query, r.get("url", ""), clean(r.get("title"), 160), clean(r.get("content")))
            for r in data.get("results", [])[:n]
        ]


class Paste(Source):
    """Notes you paste yourself, for markets where every engine blocks automated search.

    Put .md or .txt files in `<home>/paste/`. Separate entries with a blank
    line. Each entry's first URL (if any) is its link. An optional first line
    `query: ...` ties a whole file to the query you typed into your browser.
    Lines starting with `%` are comments and are ignored.
    """

    name = "paste"
    needs = "add .md/.txt files to <home>/paste/"

    def __init__(self, folder: Path):
        super().__init__()
        self.folder = folder

    def available(self) -> bool:
        return self.folder.exists() and any(self._files())

    def _files(self):
        return sorted(p for p in self.folder.glob("*") if p.suffix in (".md", ".txt"))

    def entries(self) -> list[tuple[str, str, str, str]]:
        """(file query, url, title, text) for every pasted entry."""
        out = []
        for path in self._files():
            text = path.read_text("utf-8", "replace")
            file_query = ""
            first, _, rest = text.partition("\n")
            if first.lower().startswith("query:"):
                file_query = first.split(":", 1)[1].strip()
                text = rest
            text = "\n".join(ln for ln in text.splitlines() if not ln.lstrip().startswith("%"))
            for block in re.split(r"\n\s*\n|\n-{3,}\n", text):
                block = block.strip()
                if not block:
                    continue
                url_m = re.search(r"https?://\S+", block)
                url = url_m.group(0).rstrip(").,") if url_m else f"paste:{path.name}"
                lines = [ln.strip("#*- ").strip() for ln in block.splitlines()]
                title = next((ln for ln in lines if ln and not ln.startswith("http")), path.stem)
                body = [ln for ln in lines if ln and ln != title and not re.fullmatch(r"https?://\S+", ln)]
                out.append((file_query, url, clean(title, 160), clean(" ".join(body) or title)))
        return out

    def search(self, query: str, n: int) -> list[Result]:
        wanted = terms(query)
        scored = []
        for file_query, url, title, text in self.entries():
            if file_query and terms(file_query) == wanted:
                overlap = len(wanted) + 1
            else:
                overlap = len(wanted & terms(f"{title} {text} {file_query}"))
            if wanted and overlap >= max(1, (len(wanted) + 1) // 2):
                scored.append((overlap, Result(self.name, query, url, title, text)))
        scored.sort(key=lambda pair: -pair[0])
        return [r for _, r in scored[:n]]


class Trends(Source):
    """Google Trends CSV exports (the 'Interest over time' download)."""

    name = "trends"
    needs = "download a Google Trends CSV and list it in trends_files in config.json"

    def __init__(self, files: list[Path]):
        super().__init__()
        self.files = [Path(f) for f in files]

    def available(self) -> bool:
        return any(f.exists() for f in self.files)

    @staticmethod
    def read(path: Path) -> dict[str, list[tuple[str, float]]]:
        rows = list(csv.reader(path.read_text("utf-8-sig").splitlines()))
        header_i = next((i for i, r in enumerate(rows) if len(r) >= 2 and r[0].strip() in ("Week", "Month", "Day", "Time")), None)
        if header_i is None:
            raise SourceError(f"{path.name}: not a Google Trends 'interest over time' CSV")
        header = rows[header_i]
        series: dict[str, list[tuple[str, float]]] = {}
        for col, name in enumerate(header[1:], start=1):
            term = name.split(":")[0].strip()
            points = []
            for row in rows[header_i + 1:]:
                if len(row) > col and row[0]:
                    raw = row[col].strip()
                    value = 0.5 if raw == "<1" else float(raw or 0)
                    points.append((row[0], value))
            series[term] = points
        return series

    def search(self, query: str, n: int) -> list[Result]:
        out = []
        for path in self.files:
            if not path.exists():
                continue
            for term, points in self.read(path).items():
                words = set(term.lower().split())
                if not points or not words or not words <= set(query.lower().split()):
                    continue
                values = [v for _, v in points]
                k = max(1, len(values) // 4)
                first, last = sum(values[:k]) / k, sum(values[-k:]) / k
                change = "n/a" if first == 0 else f"{(last - first) / first:+.0%}"
                snippet = (
                    f"Google Trends interest for '{term}' from {points[0][0]} to {points[-1][0]}: "
                    f"average {sum(values) / len(values):.0f}/100, first quarter {first:.0f}, "
                    f"last quarter {last:.0f} ({change})."
                )
                out.append(Result(self.name, query, f"file:{path.name}", f"Trends: {term}", snippet))
        return out[:n]
