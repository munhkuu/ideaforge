"""Claude Code CLI backend: `claude -p`, billed to your Claude subscription.

Tools are switched off (`--tools ""`), so the model can only answer with
text. ideaforge does all searching and writing itself.
"""

from __future__ import annotations

import json
import shutil
import subprocess

from ..errors import FatalLLMError, TransientLLMError, UsageLimitError
from .base import LLM, looks_like_usage_limit


class ClaudeCLI(LLM):
    name = "claude-cli"

    def __init__(self, model: str = "sonnet", effort: str | None = None, binary: str = "claude", timeout: int = 600):
        super().__init__(model)
        self.effort = effort
        self.binary = binary
        self.timeout = timeout

    def command(self, system: str) -> list[str]:
        cmd = [
            self.binary,
            "-p",
            "--output-format", "json",
            "--model", self.model,
            "--tools", "",
            "--no-session-persistence",
            "--system-prompt", system,
        ]
        if self.effort:
            cmd += ["--effort", self.effort]
        return cmd

    def complete(self, system: str, prompt: str) -> str:
        if not shutil.which(self.binary):
            raise FatalLLMError(
                f"'{self.binary}' not found. Install Claude Code or pick another backend."
            )
        try:
            proc = subprocess.run(
                self.command(system),
                input=prompt,
                capture_output=True,
                text=True,
                timeout=self.timeout,
            )
        except subprocess.TimeoutExpired as exc:
            raise TransientLLMError(f"claude -p timed out after {self.timeout}s") from exc
        return parse_cli_output(proc.stdout, proc.stderr, proc.returncode)


def parse_cli_output(stdout: str, stderr: str, returncode: int) -> str:
    """Turn `claude -p --output-format json` output into text, or a typed error.

    The CLI reports failures in the JSON (`is_error: true`) as well as through
    the exit code. The old lab crashed on those; here each becomes an error the
    pipeline knows how to handle.
    """
    try:
        payload = json.loads(stdout) if stdout.strip() else None
    except json.JSONDecodeError:
        payload = None

    if isinstance(payload, list):  # some versions print a list of events
        results = [p for p in payload if isinstance(p, dict) and p.get("type") == "result"]
        payload = results[-1] if results else None

    if isinstance(payload, dict):
        message = str(payload.get("result") or payload.get("error") or payload.get("subtype") or "")
        if payload.get("is_error") or payload.get("subtype", "success") != "success":
            if looks_like_usage_limit(message):
                raise UsageLimitError(message or "usage limit")
            if "auth" in message.lower() or "login" in message.lower():
                raise FatalLLMError(message)
            raise TransientLLMError(message or "claude -p reported an error")
        return str(payload.get("result", ""))

    detail = (stderr or stdout or "").strip()[:500]
    if looks_like_usage_limit(detail):
        raise UsageLimitError(detail)
    if returncode != 0:
        raise TransientLLMError(f"claude -p exited {returncode}: {detail}")
    raise TransientLLMError(f"unreadable output from claude -p: {detail}")
