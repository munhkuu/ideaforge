from ideaforge import scoring


def card_with(score=4, refs=("E1",), kills=None):
    keys = [c.key for c in scoring.CRITERIA]
    raw = {"scores": {k: {"score": score, "evidence": list(refs), "reason": "r"} for k in keys}, "kills": kills or []}
    return scoring.normalise_card(raw, known={1, 2, 3})


def test_weights_sum_to_100():
    assert sum(scoring.WEIGHTS.values()) == 100


def test_fully_cited_strong_idea_is_alive():
    result = scoring.score(card_with(4))
    assert result["total"] == 80
    assert result["verdict"] == "alive"
    assert result["guesses"] == []


def test_uncited_scores_are_guesses_at_half_weight():
    result = scoring.score(card_with(5, refs=()))
    assert result["total"] == 50
    assert set(result["guesses"]) == set(scoring.WEIGHTS)
    assert result["verdict"] == "parked"
    assert any("demand is a guess" in r for r in result["reasons"])


def test_unknown_evidence_ids_are_rejected_and_become_guesses():
    card = card_with(4, refs=("E99", "made-up"))
    assert card["rejected_refs"].count("E99") == 6
    assert card["scores"]["demand"]["guess"] is True


def test_profile_ref_only_counts_for_advantage_and_fit():
    card = card_with(4, refs=("PROFILE",))
    assert card["scores"]["advantage"]["guess"] is False
    assert card["scores"]["fit"]["guess"] is False
    assert card["scores"]["demand"]["guess"] is True


def test_cited_kill_kills_even_a_high_score():
    card = card_with(5, kills=[{"criterion": "solved_free", "reason": "free tool", "evidence": ["E2"]}])
    result = scoring.score(card)
    assert result["verdict"] == "killed"
    assert "free tool" in result["reasons"][0]


def test_uncited_kill_parks_instead_of_killing():
    card = card_with(5, kills=[{"criterion": "solved_free", "reason": "maybe", "evidence": []}])
    result = scoring.score(card)
    assert result["verdict"] == "parked"
    assert any("not yet backed" in r for r in result["reasons"])


def test_profile_can_confirm_constraint_kills_only():
    c1 = card_with(5, kills=[{"criterion": "breaks_constraint", "reason": "inventory", "evidence": ["PROFILE"]}])
    assert scoring.score(c1)["verdict"] == "killed"
    c2 = card_with(5, kills=[{"criterion": "no_buyer", "reason": "x", "evidence": ["PROFILE"]}])
    assert scoring.score(c2)["verdict"] == "parked"


def test_unknown_kill_keys_are_ignored():
    card = card_with(4, kills=[{"criterion": "vibes", "reason": "bad", "evidence": ["E1"]}])
    assert card["kills"] == []


def test_scores_are_clamped():
    raw = {"scores": {"demand": {"score": 9, "evidence": ["E1"]}, "pay": {"score": "-3"}}}
    card = scoring.normalise_card(raw, {1})
    assert card["scores"]["demand"]["score"] == 5
    assert card["scores"]["pay"]["score"] == 0
    assert card["scores"]["fit"]["reason"] == "not scored by the model"


def test_critic_can_only_lower_scores():
    card = card_with(3)
    out = scoring.apply_critique(card, {"strongest_objection": "x", "adjust": {
        "demand": {"score": 1, "reason": "thin"}, "pay": {"score": 5, "reason": "up"}}}, {1})
    assert out["scores"]["demand"]["score"] == 1
    assert out["scores"]["pay"]["score"] == 3
    assert out["critique"]["changes"] == ["demand 3->1"]
    assert card["scores"]["demand"]["score"] == 3  # original untouched


def test_critic_kill_needs_evidence():
    card = card_with(4)
    out = scoring.apply_critique(card, {"kill": {"criterion": "unreachable", "reason": "r", "evidence": ["E3"]}}, {3})
    assert scoring.score(out)["verdict"] == "killed"
    out2 = scoring.apply_critique(card, {"kill": {"criterion": "unreachable", "reason": "r", "evidence": []}}, {3})
    assert scoring.score(out2)["verdict"] == "parked"


def test_score_card_must_be_an_object():
    import pytest

    with pytest.raises(ValueError):
        scoring.normalise_card({"scores": []}, set())
