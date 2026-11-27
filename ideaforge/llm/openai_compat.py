"""Any OpenAI-compatible chat endpoint: OpenAI, Ollama, LM Studio, vLLM, llama.cpp server.

Uses only the standard library. Set the base URL in config.json
(`openai_base_url`, e.g. http://localhost:11434/v1 for Ollama) and the key in
OPENAI_API_KEY (local servers usually accept any value).
"""

from __future__ import annotations

import json
import urllib.error
import urllib.request

from ..errors import FatalLLMError, TransientLLMError, UsageLimitError
from .base import LLM


class OpenAICompatible(LLM):
    name = "openai"

    def __init__(self, model: str, base_url: str, api_key: str | None = None, timeout: int = 600):
        super().__init__(model)
        self.base_url = base_url.rstrip("/")
        self.api_key = api_key
        self.timeout = timeout

    def complete(self, system: str, prompt: str) -> str:
        body = json.dumps(
            {
                "model": self.model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": prompt},
                ],
            }
        ).encode()
        headers = {"Content-Type": "application/json"}
        if self.api_key:
            headers["Authorization"] = f"Bearer {self.api_key}"
        req = urllib.request.Request(f"{self.base_url}/chat/completions", data=body, headers=headers)
        try:
            with urllib.request.urlopen(req, timeout=self.timeout) as resp:
                data = json.loads(resp.read().decode("utf-8"))
        except urllib.error.HTTPError as exc:
            detail = exc.read().decode("utf-8", "replace")[:300]
            if exc.code == 429:
                raise UsageLimitError(f"429 from {self.base_url}: {detail}") from exc
            if exc.code in (401, 403, 404, 400):
                raise FatalLLMError(f"{exc.code} from {self.base_url}: {detail}") from exc
            raise TransientLLMError(f"{exc.code} from {self.base_url}: {detail}") from exc
        except (urllib.error.URLError, TimeoutError, ConnectionError) as exc:
            raise TransientLLMError(f"can't reach {self.base_url}: {exc}") from exc
        try:
            return data["choices"][0]["message"]["content"] or ""
        except (KeyError, IndexError, TypeError) as exc:
            raise TransientLLMError(f"unexpected response shape: {str(data)[:200]}") from exc
