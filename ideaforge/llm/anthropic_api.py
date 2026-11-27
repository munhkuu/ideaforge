"""Anthropic API backend, using the official `anthropic` SDK.

Install with `pip install "ideaforge[anthropic]"`. Credentials come from the
environment (ANTHROPIC_API_KEY, or an `ant auth login` profile).

Server-side refusal fallbacks are on (`fallbacks="default"`): if a safety
classifier declines a request, the API retries it on a fallback model in the
same call. A refusal that survives the fallback is reported as a fatal error.
"""

from __future__ import annotations

from ..errors import FatalLLMError, TransientLLMError, UsageLimitError
from .base import LLM

FALLBACK_BETA = "server-side-fallback-2026-07-01"


class AnthropicAPI(LLM):
    name = "anthropic"

    def __init__(self, model: str = "claude-sonnet-5-5", effort: str | None = None, max_tokens: int = 16000, client=None):
        super().__init__(model)
        self.effort = effort
        self.max_tokens = max_tokens
        self._client = client

    @property
    def client(self):
        if self._client is None:
            try:
                import anthropic
            except ImportError as exc:
                raise FatalLLMError(
                    'the anthropic package is missing: pip install "ideaforge[anthropic]"'
                ) from exc
            # The SDK already retries 429/5xx twice; ideaforge adds its own
            # backoff on top for longer outages.
            self._client = anthropic.Anthropic()
        return self._client

    def complete(self, system: str, prompt: str) -> str:
        import anthropic

        kwargs = dict(
            model=self.model,
            max_tokens=self.max_tokens,
            system=system,
            messages=[{"role": "user", "content": prompt}],
            betas=[FALLBACK_BETA],
            fallbacks="default",
        )
        if self.effort:
            kwargs["output_config"] = {"effort": self.effort}
        try:
            response = self.client.beta.messages.create(**kwargs)
        except anthropic.AuthenticationError as exc:
            raise FatalLLMError(f"Anthropic API key rejected: {exc}") from exc
        except anthropic.PermissionDeniedError as exc:
            raise FatalLLMError(f"permission denied: {exc}") from exc
        except anthropic.NotFoundError as exc:
            raise FatalLLMError(f"unknown model {self.model!r}: {exc}") from exc
        except anthropic.BadRequestError as exc:
            raise FatalLLMError(f"bad request: {exc}") from exc
        except anthropic.RateLimitError as exc:
            raise UsageLimitError(f"rate limited: {exc}") from exc
        except anthropic.APIStatusError as exc:
            raise TransientLLMError(f"API error {exc.status_code}: {exc}") from exc
        except anthropic.APIConnectionError as exc:
            raise TransientLLMError(f"network error: {exc}") from exc

        if response.stop_reason == "refusal":
            raise FatalLLMError("the model declined this request (stop_reason=refusal)")
        text = "".join(b.text for b in response.content if getattr(b, "type", "") == "text")
        if response.stop_reason == "max_tokens" and not text.strip():
            raise TransientLLMError("reply hit max_tokens before any text")
        return text
