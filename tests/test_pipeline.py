import pytest
from conftest import IDEA, PLAN, FakeSource, full_card, make_lab

from ideaforge.errors import RunPaused, TransientLLMError, UsageLimitError
from ideaforge.llm import Sequence
from ideaforge.pipeline import validate_ideas


def script(**over):
    base = {"generate": {"ideas": [IDEA]}, "score": full_card(4), "critique": {"strongest_objection": "x"}, "plan": PLAN}
    base.update(over)
    return base


def src():
    return FakeSource(results={"*": [("https://e.example/1", "Groomers hate no-shows", "three a week")]})


def test_dig_run_end_to_end(home, profile):
    lab = make_lab(home, script(), sources=[src()])
    run_id = lab.start("dig", profile, "dog groomers")
    run = lab.ledger.get_run(run_id)
    assert run["status"] == "done"
    ideas = lab.ledger.ideas(run_id)
    assert ideas[0]["verdict"] == "alive" and ideas[0]["score"] == 80
    assert lab.ledger.checkpoint(run_id, "plan")["slug"] == "groom-booking"
    assert [c[0] for c in lab.llm.calls] == ["generate", "score", "critique", "plan"]


def test_validate_mode_keeps_one_idea(home, profile):
    two = {"ideas": [IDEA, {**IDEA, "slug": "other", "title": "Other"}]}
    lab = make_lab(home, script(generate=two), sources=[src()])
    run_id = lab.start("validate", profile, "booking page for groomers")
    assert len(lab.ledger.ideas(run_id)) == 1
    assert lab.ledger.checkpoint(run_id, "signals") == []  # validate skips signal search


def test_dig_and_validate_need_text(home, profile):
    lab = make_lab(home, script())
    with pytest.raises(ValueError):
        lab.start("validate", profile, "")
    profile.niche = "surprise me"
    with pytest.raises(ValueError):
        lab.start("dig", profile, "")


def test_usage_limit_pauses_and_resume_skips_finished_steps(home, profile):
    sc = script(score=Sequence(UsageLimitError("usage limit reached"), full_card(4)))
    lab = make_lab(home, sc, sources=[src()])
    with pytest.raises(RunPaused) as info:
        lab.start("dig", profile, "dog groomers", run_id="r1")
    assert info.value.run_id == "r1"
    run = lab.ledger.get_run("r1")
    assert run["status"] == "paused" and "resume r1" in run["note"]
    assert "generate" in lab.ledger.checkpoints("r1")

    lab.resume()  # newest unfinished run
    assert lab.ledger.get_run("r1")["status"] == "done"
    tasks = [c[0] for c in lab.llm.calls]
    assert tasks.count("generate") == 1  # not repeated on resume
    assert tasks.count("score") == 2


def test_network_failure_marks_failed_and_is_resumable(home, profile):
    sc = script(generate=Sequence(TransientLLMError("down"), TransientLLMError("down"), {"ideas": [IDEA]}))
    lab = make_lab(home, sc, sources=[src()])
    with pytest.raises(RunPaused):
        lab.start("dig", profile, "dog groomers", run_id="r2")
    assert lab.ledger.get_run("r2")["status"] == "failed"
    lab.resume("r2")
    assert lab.ledger.get_run("r2")["status"] == "done"


def test_llm_call_limit_pauses(home, profile):
    lab = make_lab(home, script(), sources=[src()])
    lab.settings.limits.max_llm_calls = 2
    with pytest.raises(RunPaused):
        lab.start("dig", profile, "dog groomers", run_id="r3")
    assert "limit" in lab.ledger.get_run("r3")["note"]
    lab.settings.limits.max_llm_calls = 50
    lab.resume("r3")
    assert lab.ledger.get_run("r3")["status"] == "done"


def test_search_limit_skips_queries_but_run_finishes(home, profile):
    lab = make_lab(home, script(), sources=[src()])
    lab.settings.limits.max_searches = 1
    run_id = lab.start("dig", profile, "dog groomers")
    assert lab.ledger.get_run(run_id)["status"] == "done"
    assert any("search limit" in e["message"] for e in lab.ledger.events(run_id))


def test_all_sources_blocked_still_scores_with_guesses(home, profile):
    from ideaforge.search import SourceError

    blocked = FakeSource(error=SourceError("HTTP 403", blocked=True))
    lab = make_lab(home, script(score=full_card(5)), sources=[blocked])
    run_id = lab.start("dig", profile, "dog groomers")
    idea = lab.ledger.ideas(run_id)[0]
    assert idea["verdict"] == "parked"  # E1 doesn't exist -> every score is a guess
    assert idea["score"] == 50
    sources = lab.ledger.checkpoint(run_id, "~sources")
    assert sources[0]["status"].startswith("switched off")
    plan = lab.ledger.checkpoint(run_id, "plan")
    assert plan["for_parked_idea"] is True


def test_unreadable_score_parks_one_idea_only(home, profile):
    two = {"ideas": [IDEA, {**IDEA, "slug": "good", "title": "Good"}]}
    sc = script(generate=two, **{"score:groom-booking": "not json", "score:good": full_card(4)})
    lab = make_lab(home, sc, sources=[src()])
    run_id = lab.start("invent", profile)
    verdicts = {i["slug"]: i["verdict"] for i in lab.ledger.ideas(run_id)}
    assert verdicts == {"groom-booking": "parked", "good": "alive"}


def test_killed_idea_skips_critic_and_no_plan_when_all_killed(home, profile):
    card = full_card(5)
    card["kills"] = [{"criterion": "breaks_constraint", "reason": "inventory", "evidence": ["PROFILE"]}]
    lab = make_lab(home, script(score=card), sources=[src()])
    run_id = lab.start("dig", profile, "dog groomers")
    assert lab.ledger.ideas(run_id)[0]["verdict"] == "killed"
    assert "critique" not in [c[0] for c in lab.llm.calls]
    assert lab.ledger.checkpoint(run_id, "plan") is None


def test_guardrail_strips_cold_outreach_from_plan(home, profile):
    bad = {**PLAN, "days": [{"day": 1, "task": "Scrape emails of every groomer and send a cold email", "output": "list"}]
           + PLAN["days"][1:]}
    lab = make_lab(home, script(plan=bad), sources=[src()])
    run_id = lab.start("dig", profile, "dog groomers")
    plan = lab.ledger.checkpoint(run_id, "plan")
    assert plan["days"][0]["task"].startswith("[Removed by ideaforge")
    assert plan["guardrail_warnings"]


def test_validate_ideas_cleans_and_dedupes():
    out = validate_ideas({"ideas": [{"title": "Same Thing"}, {"title": "Same Thing"}, {"nope": 1}]}, 5)
    assert [i["slug"] for i in out] == ["same-thing", "same-thing-2"]
    assert out[0]["queries"]
    with pytest.raises(ValueError):
        validate_ideas({"ideas": []}, 5)
