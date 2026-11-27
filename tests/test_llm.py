import json

import pytest

from ideaforge.errors import BadModelOutput, FatalLLMError, TransientLLMError, UsageLimitError
from ideaforge.llm import FakeLLM, Sequence, call_json, extract_json
from ideaforge.llm.claude_cli import ClaudeCLI, parse_cli_output


def test_extract_json_handles_fences_and_chatter():
    assert extract_json('Sure!\n```json\n{"a": 1}\n```') == {"a": 1}
    assert extract_json('Here you go: {"a": [1, 2]} hope it helps') == {"a": [1, 2]}
    assert extract_json("[1, 2]") == [1, 2]
    with pytest.raises(BadModelOutput):
        extract_json("no json here")


def test_call_json_retries_bad_output_then_succeeds():
    sleeps = []
    llm = FakeLLM({"x": Sequence("garbage", '{"ok": true}')})
    out = call_json(llm, "s", "TASK: x", retries=2, backoff=1, sleep=sleeps.append)
    assert out == {"ok": True}
    assert sleeps == [1]


def test_call_json_backoff_is_exponential_and_gives_up():
    sleeps = []
    llm = FakeLLM({"x": TransientLLMError("network")})
    with pytest.raises(TransientLLMError):
        call_json(llm, "s", "TASK: x", retries=3, backoff=2, sleep=sleeps.append)
    assert sleeps == [2, 4, 8]


def test_usage_limit_is_not_retried():
    llm = FakeLLM({"x": UsageLimitError("limit")})
    with pytest.raises(UsageLimitError):
        call_json(llm, "s", "TASK: x", retries=5, backoff=0, sleep=lambda _: None)
    assert len(llm.calls) == 1


def test_validator_errors_trigger_retry():
    llm = FakeLLM({"x": Sequence('{"n": 1}', '{"n": 2}')})

    def need_two(d):
        if d["n"] != 2:
            raise ValueError("want 2")
        return d

    assert call_json(llm, "s", "TASK: x", validate=need_two, retries=1, backoff=0, sleep=lambda _: None) == {"n": 2}


def test_cli_success():
    out = json.dumps({"type": "result", "subtype": "success", "is_error": False, "result": '{"a": 1}'})
    assert parse_cli_output(out, "", 0) == '{"a": 1}'


def test_cli_is_error_usage_limit_becomes_usage_limit_error():
    out = json.dumps({"type": "result", "subtype": "success", "is_error": True,
                      "result": "Claude AI usage limit reached|1764240000"})
    with pytest.raises(UsageLimitError):
        parse_cli_output(out, "", 1)


def test_cli_is_error_other_becomes_transient():
    out = json.dumps({"type": "result", "subtype": "error_during_execution", "is_error": True, "result": "API Error: socket hang up"})
    with pytest.raises(TransientLLMError):
        parse_cli_output(out, "", 1)


def test_cli_auth_error_is_fatal():
    out = json.dumps({"type": "result", "is_error": True, "result": "Invalid API key · Please run /login"})
    with pytest.raises(FatalLLMError):
        parse_cli_output(out, "", 1)


def test_cli_garbage_output_is_transient():
    with pytest.raises(TransientLLMError):
        parse_cli_output("segfault", "boom", 139)


def test_cli_event_list_output():
    out = json.dumps([{"type": "system"}, {"type": "result", "subtype": "success", "result": "hi"}])
    assert parse_cli_output(out, "", 0) == "hi"


def test_cli_command_disables_tools():
    cmd = ClaudeCLI(model="sonnet", effort="low").command("sys")
    assert cmd[cmd.index("--tools") + 1] == ""
    assert "--effort" in cmd and "--no-session-persistence" in cmd


def test_cli_missing_binary_is_fatal():
    with pytest.raises(FatalLLMError):
        ClaudeCLI(binary="definitely-not-a-real-binary-xyz").complete("s", "p")


def test_anthropic_backend_uses_fallbacks_and_handles_refusal():
    pytest.importorskip("anthropic")
    from types import SimpleNamespace

    from ideaforge.llm import AnthropicAPI

    seen = {}

    class Messages:
        def create(self, **kw):
            seen.update(kw)
            return SimpleNamespace(stop_reason=kw.pop("_stop", "end_turn"),
                                   content=[SimpleNamespace(type="text", text='{"a": 1}')])

    client = SimpleNamespace(beta=SimpleNamespace(messages=Messages()))
    api = AnthropicAPI(client=client)
    assert api.complete("sys", "hi") == '{"a": 1}'
    assert seen["model"] == "claude-sonnet-5-5"
    assert seen["fallbacks"] == "default"
    assert "server-side-fallback-2026-07-01" in seen["betas"]

    class Refusing:
        def create(self, **kw):
            return SimpleNamespace(stop_reason="refusal", content=[])

    api2 = AnthropicAPI(client=SimpleNamespace(beta=SimpleNamespace(messages=Refusing())))
    with pytest.raises(FatalLLMError):
        api2.complete("s", "p")


def test_openai_backend_maps_http_errors(monkeypatch):
    import io
    import urllib.error

    from ideaforge.llm import OpenAICompatible

    def fake_open(req, timeout):
        raise urllib.error.HTTPError(req.full_url, 429, "slow down", {}, io.BytesIO(b"rate"))

    monkeypatch.setattr("urllib.request.urlopen", fake_open)
    with pytest.raises(UsageLimitError):
        OpenAICompatible("m", "http://localhost:1/v1").complete("s", "p")

    class Resp(io.BytesIO):
        def __enter__(self):
            return self

        def __exit__(self, *a):
            return False

    monkeypatch.setattr("urllib.request.urlopen",
                        lambda req, timeout: Resp(b'{"choices": [{"message": {"content": "hey"}}]}'))
    assert OpenAICompatible("m", "http://localhost:1/v1").complete("s", "p") == "hey"
