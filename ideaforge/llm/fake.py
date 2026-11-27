"""A scripted backend for tests and the offline demo. It never calls a network.

Every ideaforge prompt carries a `TASK: <name>` line and, for per-idea tasks,
a `SLUG: <slug>` line. The fake looks up `"<task>:<slug>"` first, then
`"<task>"`, in its script. A value can be:

- a dict or list (returned as JSON text),
- a str (returned as is),
- an Exception instance (raised),
- a callable taking the prompt,
- a `Sequence` wrapper, whose items are used one per call.
"""

from __future__ import annotations

import json
import re
from typing import Any

from .base import LLM

_TASK = re.compile(r"^TASK: (\S+)", re.MULTILINE)
_SLUG = re.compile(r"^SLUG: (\S+)", re.MULTILINE)


class Sequence:
    """Give a different answer on each call (last one repeats)."""

    def __init__(self, *items: Any):
        self.items = list(items)
        self.i = 0

    def next(self) -> Any:
        item = self.items[min(self.i, len(self.items) - 1)]
        self.i += 1
        return item


class FakeLLM(LLM):
    name = "fake"

    def __init__(self, script: dict[str, Any] | None = None, model: str = "fake"):
        super().__init__(model)
        self.script = script or {}
        self.calls: list[tuple[str, str]] = []

    def complete(self, system: str, prompt: str) -> str:
        task_m = _TASK.search(prompt)
        slug_m = _SLUG.search(prompt)
        task = task_m.group(1) if task_m else "unknown"
        slug = slug_m.group(1) if slug_m else ""
        self.calls.append((task, slug))
        for key in (f"{task}:{slug}", task):
            if key in self.script:
                return self._render(self.script[key], prompt)
        raise KeyError(f"fake LLM has no answer for task {task!r} slug {slug!r}")

    def _render(self, value: Any, prompt: str) -> str:
        if isinstance(value, Sequence):
            value = value.next()
        if isinstance(value, BaseException):
            raise value
        if callable(value):
            value = value(prompt)
        if isinstance(value, str):
            return value
        return json.dumps(value, ensure_ascii=False)
