"""The LLM interface, JSON extraction, and retry with backoff."""

from __future__ import annotations

import json
import re
import time
from collections.abc import Callable
from typing import Any

from ..errors import BadModelOutput, FatalLLMError, TransientLLMError, UsageLimitError


class LLM:
    """A backend turns (system, prompt) into text. Subclasses set `name`."""

    name = "base"

    def __init__(self, model: str):
        self.model = model

    def complete(self, system: str, prompt: str) -> str:  # pragma: no cover - interface
        raise NotImplementedError


_FENCE = re.compile(r"```(?:json)?\s*(.*?)```", re.DOTALL)


def extract_json(text: str) -> Any:
    """Pull the first JSON object or array out of a model reply.

    Models sometimes wrap JSON in ``` fences or add a sentence before it.
    """
    if not text or not text.strip():
        raise BadModelOutput("empty reply")
    candidates = [m.group(1) for m in _FENCE.finditer(text)] + [text]
    decoder = json.JSONDecoder()
    for chunk in candidates:
        for i, ch in enumerate(chunk):
            if ch in "{[":
                try:
                    value, _ = decoder.raw_decode(chunk[i:])
                    return value
                except json.JSONDecodeError:
                    continue
    raise BadModelOutput(f"no JSON found in reply: {text[:200]!r}")


def call_json(
    llm: LLM,
    system: str,
    prompt: str,
    validate: Callable[[Any], Any] | None = None,
    retries: int = 4,
    backoff: float = 5.0,
    sleep: Callable[[float], None] = time.sleep,
    on_attempt: Callable[[], None] | None = None,
) -> Any:
    """Call the model and return validated JSON.

    - Transient errors and bad JSON are retried with exponential backoff.
    - UsageLimitError and FatalLLMError are raised at once: retrying a usage
      limit every few seconds only burns time, so the pipeline pauses instead.
    """
    last: Exception | None = None
    for attempt in range(retries + 1):
        if on_attempt:
            on_attempt()
        try:
            data = extract_json(llm.complete(system, prompt))
            return validate(data) if validate else data
        except (UsageLimitError, FatalLLMError):
            raise
        except (TransientLLMError, BadModelOutput, ValueError, KeyError, TypeError) as exc:
            last = exc
            if attempt < retries:
                sleep(backoff * (2**attempt))
    if isinstance(last, TransientLLMError):
        raise last
    raise BadModelOutput(f"gave up after {retries + 1} attempts: {last}")


_LIMIT_WORDS = re.compile(
    r"usage limit|rate limit|limit reached|quota|too many requests|\b429\b|credit balance|resets? at",
    re.IGNORECASE,
)


def looks_like_usage_limit(message: str) -> bool:
    return bool(_LIMIT_WORDS.search(message or ""))
