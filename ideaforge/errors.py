"""Error types shared by the LLM backends, the search layer and the pipeline."""


class IdeaforgeError(Exception):
    """Base class for every error ideaforge raises on purpose."""


class LLMError(IdeaforgeError):
    """An LLM call failed."""


class TransientLLMError(LLMError):
    """A failure worth retrying: network drop, timeout, overload, 5xx."""


class UsageLimitError(LLMError):
    """The backend says a usage or rate limit was reached.

    On a subscription this can last hours, so the pipeline pauses the run
    instead of failing it.
    """


class FatalLLMError(LLMError):
    """A failure that retrying will not fix: bad key, unknown model, refusal."""


class BadModelOutput(LLMError):
    """The model answered, but not with the JSON shape we asked for."""


class RunPaused(IdeaforgeError):
    """Raised by the pipeline when a run stops early but can be resumed."""

    def __init__(self, run_id: str, reason: str):
        super().__init__(f"run {run_id} paused: {reason}")
        self.run_id = run_id
        self.reason = reason


class LimitReached(IdeaforgeError):
    """A per-run budget (LLM calls or searches) was used up."""
