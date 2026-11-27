"""Shared pieces of the search layer: the result type, HTTP helper and privacy filter."""

from __future__ import annotations

import html
import json
import re
import urllib.error
import urllib.parse
import urllib.request
from collections.abc import Callable
from dataclasses import asdict, dataclass
from typing import Any

from .. import __version__

USER_AGENT = f"ideaforge/{__version__} (+https://github.com/munhkuu/ideaforge)"


@dataclass
class Result:
    source: str
    query: str
    url: str
    title: str
    snippet: str

    def to_dict(self) -> dict:
        return asdict(self)


class SourceError(Exception):
    """A source could not answer. `blocked` means it refused us (429/403/CAPTCHA)."""

    def __init__(self, message: str, blocked: bool = False):
        super().__init__(message)
        self.blocked = blocked


# An HTTP function takes (method, url, headers, body) and returns parsed JSON.
HTTP = Callable[[str, str, dict, "bytes | None"], Any]


def default_http(method: str, url: str, headers: dict, body: bytes | None = None, timeout: int = 20) -> Any:
    headers = {"User-Agent": USER_AGENT, "Accept": "application/json", **headers}
    req = urllib.request.Request(url, data=body, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            raw = resp.read().decode("utf-8", "replace")
    except urllib.error.HTTPError as exc:
        blocked = exc.code in (403, 429)
        raise SourceError(f"HTTP {exc.code}", blocked=blocked) from exc
    except (urllib.error.URLError, TimeoutError, ConnectionError, OSError) as exc:
        raise SourceError(f"network error: {exc}") from exc
    if "captcha" in raw[:2000].lower() and not raw.lstrip().startswith(("{", "[")):
        raise SourceError("CAPTCHA page", blocked=True)
    try:
        return json.loads(raw)
    except json.JSONDecodeError as exc:
        raise SourceError("response was not JSON") from exc


def qs(params: dict) -> str:
    return urllib.parse.urlencode({k: v for k, v in params.items() if v is not None})


_TAG = re.compile(r"<[^>]+>")
_SPACE = re.compile(r"\s+")


def clean(text: str | None, limit: int = 400) -> str:
    text = html.unescape(_TAG.sub(" ", text or ""))
    text = _SPACE.sub(" ", text).strip()
    return text[: limit - 1] + "…" if len(text) > limit else text


# Guardrail: ideaforge never stores contact details, so it can't be used to
# build a cold-outreach list. Emails and phone numbers in evidence are masked.
_EMAIL = re.compile(r"[\w.+-]+@[\w-]+\.[\w.-]+")
_PHONE = re.compile(r"(?<![\w-])\+?\d[\d ().-]{7,}\d(?![\w-])")
_DATE = re.compile(r"\d{4}-\d{2}-\d{2}")


def redact(text: str) -> str:
    text = _EMAIL.sub("[email removed]", text)

    def phone(m: re.Match) -> str:
        # Leave dates and ranges of plain numbers alone; mask digit runs that look dialable.
        value = m.group(0)
        if _DATE.fullmatch(value.strip()) or sum(c.isdigit() for c in value) < 9:
            return value
        return "[phone removed]"

    return _PHONE.sub(phone, text)


_WORD = re.compile(r"\w{3,}", re.UNICODE)
_STOP = {"the", "and", "for", "with", "that", "this", "from", "how", "what", "are", "you", "your"}


def terms(text: str) -> set[str]:
    return {w.lower() for w in _WORD.findall(text or "")} - _STOP
