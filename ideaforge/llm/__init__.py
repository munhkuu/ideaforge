"""LLM backends. `make_llm` builds one from the workspace settings."""

from __future__ import annotations

from ..config import Settings, env
from .anthropic_api import AnthropicAPI
from .base import LLM, call_json, extract_json
from .claude_cli import ClaudeCLI
from .fake import FakeLLM, Sequence
from .openai_compat import OpenAICompatible

__all__ = [
    "LLM",
    "AnthropicAPI",
    "ClaudeCLI",
    "FakeLLM",
    "OpenAICompatible",
    "Sequence",
    "call_json",
    "extract_json",
    "make_llm",
]


def make_llm(settings: Settings, script: dict | None = None) -> LLM:
    model = settings.model_name
    if settings.backend == "claude-cli":
        return ClaudeCLI(model=model, effort=settings.effort)
    if settings.backend == "anthropic":
        return AnthropicAPI(model=model, effort=settings.effort)
    if settings.backend == "openai":
        return OpenAICompatible(
            model=model,
            base_url=env("IDEAFORGE_OPENAI_BASE_URL") or settings.openai_base_url,
            api_key=env("OPENAI_API_KEY"),
        )
    return FakeLLM(script or {}, model=model)
