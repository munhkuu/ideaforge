from __future__ import annotations

import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).parent))

from ideaforge.config import Settings  # noqa: E402
from ideaforge.ledger import Ledger  # noqa: E402
from ideaforge.llm import FakeLLM  # noqa: E402
from ideaforge.pipeline import Lab  # noqa: E402
from ideaforge.profile import Profile, save_profile  # noqa: E402
from ideaforge.search import Result, SearchHub  # noqa: E402
from ideaforge.search.sources import Source  # noqa: E402


class FakeSource(Source):
    """Answers every query with canned results; can be told to fail."""

    def __init__(self, name="fakesearch", results=None, error=None):
        super().__init__()
        self.name = name
        self.results = results if results is not None else {}
        self.error = error
        self.queries: list[str] = []

    def search(self, query, n):
        self.queries.append(query)
        if self.error:
            raise self.error
        rows = self.results.get(query, self.results.get("*", []))
        return [Result(self.name, query, url, title, snippet) for url, title, snippet in rows][:n]


@pytest.fixture
def profile() -> Profile:
    return Profile(
        name="test",
        country="Testland",
        city="Sample City",
        niche="dog groomers",
        budget="200 EUR",
        hours_per_week=5,
        skills=["Python"],
        languages=["English"],
        constraints=["no physical inventory"],
    )


@pytest.fixture
def home(tmp_path: Path, profile: Profile) -> Path:
    save_profile(tmp_path, profile)
    return tmp_path


def make_lab(home: Path, script: dict, sources=None, **settings) -> Lab:
    s = Settings(backend="fake", sources=[], backoff_seconds=0, retries=1, **settings)
    hub = SearchHub(sources if sources is not None else [FakeSource()], home / "cache", sleep=lambda _: None)
    return Lab(home=home, settings=s, llm=FakeLLM(script), hub=hub, ledger=Ledger(home / "ledger.db"),
               sleep=lambda _: None, say=lambda _: None)


IDEA = {
    "slug": "groom-booking",
    "title": "Booking page for dog groomers",
    "pitch": "p",
    "buyer": "solo dog groomers",
    "problem": "no-shows",
    "offer": "booking page",
    "price_guess": "9 EUR",
    "queries": ["dog groomer no shows"],
}


def full_card(score=4, evidence=("E1", "E2", "E3", "E4")):
    # Unknown ids are dropped by the scorer, so citing a range is safe.
    keys = ("demand", "pay", "competition", "reach", "advantage", "fit")
    return {"kills": [], "scores": {k: {"score": score, "evidence": list(evidence), "reason": "r"} for k in keys}}


PLAN = {
    "central_assumption": "a",
    "decision_rule": "3 of 10",
    "budget": "10 EUR",
    "days": [{"day": d, "task": f"task {d}", "output": "o"} for d in range(1, 8)],
    "interview_questions": ["q1"],
    "community_post": "post",
    "stop_if": "s",
}
