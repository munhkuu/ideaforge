"""Kill-first scoring. Pure functions, no I/O, fully unit-tested.

An idea is checked against hard kill criteria first. Any confirmed kill ends
it. Survivors get a weighted score card. Every score must cite evidence; a
score without a citation is a guess and counts for half.

Verdicts:
  killed  a kill criterion fired and was backed by evidence (or by the profile)
  alive   score >= ALIVE_AT, demand is backed by evidence, no open kill
  parked  everything else: maybe good, not proven
"""

from __future__ import annotations

import re
from dataclasses import dataclass

ALIVE_AT = 60.0
GUESS_FACTOR = 0.5
PROFILE_REF = "PROFILE"


@dataclass(frozen=True)
class Criterion:
    key: str
    label: str
    weight: int
    question: str


CRITERIA: tuple[Criterion, ...] = (
    Criterion("demand", "Demand evidence", 25,
              "Do real people search for, ask about or complain about this problem, recently?"),
    Criterion("pay", "Willingness to pay", 20,
              "Is money already being spent on this problem (prices, paid tools, hired help)?"),
    Criterion("competition", "Competition gap", 15,
              "Do existing options leave a gap a newcomer can fill? 5 = clear gap, 0 = solved well."),
    Criterion("reach", "Reach", 15,
              "Can the founder reach the first 10 buyers without paid ads or cold outreach?"),
    Criterion("advantage", "Unfair advantage", 15,
              "Do the founder's skills, languages or location give a real edge?"),
    Criterion("fit", "Legal and constraint fit", 10,
              "Does it fit the budget, the hours, the law and the founder's hard constraints?"),
)
WEIGHTS = {c.key: c.weight for c in CRITERIA}
assert sum(WEIGHTS.values()) == 100


@dataclass(frozen=True)
class Kill:
    key: str
    label: str
    profile_ok: bool  # True if the profile alone can prove this kill


KILLS: tuple[Kill, ...] = (
    Kill("no_buyer", "No clear buyer who would pay", False),
    Kill("breaks_constraint", "Breaks one of the founder's hard constraints", True),
    Kill("over_budget", "Needs more money or time than the founder has", True),
    Kill("solved_free", "A free or bundled option already solves it well", False),
    Kill("illegal", "Illegal, or needs a licence the founder can't get", False),
    Kill("unreachable", "Buyers can only be reached with paid ads or cold outreach", False),
)
KILL_KEYS = {k.key: k for k in KILLS}

_REF = re.compile(r"^E?(\d+)$", re.IGNORECASE)


def parse_refs(raw, known: set[int]) -> tuple[list, list[str]]:
    """Normalise citations. Returns (valid refs, rejected refs).

    Valid refs are evidence ids that exist for this idea, or PROFILE.
    """
    if raw is None:
        return [], []
    if not isinstance(raw, (list, tuple)):
        raw = [raw]
    good: list = []
    bad: list[str] = []
    for item in raw:
        text = str(item).strip()
        if text.upper() == PROFILE_REF:
            if PROFILE_REF not in good:
                good.append(PROFILE_REF)
            continue
        m = _REF.match(text)
        if m and int(m.group(1)) in known:
            ref = int(m.group(1))
            if ref not in good:
                good.append(ref)
        elif text:
            bad.append(text)
    return good, bad


def _clamp(value) -> int:
    try:
        return max(0, min(5, int(round(float(value)))))
    except (TypeError, ValueError):
        return 0


def normalise_card(raw: dict, known: set[int]) -> dict:
    """Validate a model's score card into ideaforge's shape. Raises ValueError if unusable."""
    if not isinstance(raw, dict) or not isinstance(raw.get("scores"), dict):
        raise ValueError("score card must be an object with a 'scores' object")
    scores = {}
    rejected: list[str] = []
    for c in CRITERIA:
        item = raw["scores"].get(c.key)
        if not isinstance(item, dict):
            item = {"score": 0, "reason": "not scored by the model"}
        refs, bad = parse_refs(item.get("evidence"), known)
        refs = [r for r in refs if r != PROFILE_REF or c.key in ("advantage", "fit")]
        rejected += bad
        scores[c.key] = {
            "score": _clamp(item.get("score")),
            "evidence": refs,
            "guess": not refs,
            "reason": str(item.get("reason", "")).strip(),
        }
    kills = []
    for item in raw.get("kills") or []:
        if not isinstance(item, dict) or item.get("criterion") not in KILL_KEYS:
            continue
        refs, bad = parse_refs(item.get("evidence"), known)
        rejected += bad
        kills.append(_kill(item["criterion"], str(item.get("reason", "")).strip(), refs, "scorer"))
    return {"scores": scores, "kills": kills, "rejected_refs": rejected, "critique": None}


def _kill(key: str, reason: str, refs: list, by: str) -> dict:
    spec = KILL_KEYS[key]
    real = [r for r in refs if r != PROFILE_REF]
    confirmed = bool(real) or (spec.profile_ok and PROFILE_REF in refs)
    return {"criterion": key, "label": spec.label, "reason": reason, "evidence": refs,
            "confirmed": confirmed, "by": by}


def apply_critique(card: dict, raw: dict, known: set[int]) -> dict:
    """Apply the critic's attack. The critic may only lower scores or add a kill."""
    if not isinstance(raw, dict):
        raise ValueError("critique must be an object")
    card = {**card, "scores": {k: dict(v) for k, v in card["scores"].items()}, "kills": list(card["kills"])}
    changes = []
    for key, item in (raw.get("adjust") or {}).items():
        if key not in card["scores"] or not isinstance(item, dict):
            continue
        new = _clamp(item.get("score"))
        old = card["scores"][key]["score"]
        if new < old:
            card["scores"][key]["score"] = new
            card["scores"][key]["reason"] += f" | Critic: {str(item.get('reason', '')).strip()}"
            changes.append(f"{key} {old}->{new}")
    kill = raw.get("kill")
    if isinstance(kill, dict) and kill.get("criterion") in KILL_KEYS:
        refs, _ = parse_refs(kill.get("evidence"), known)
        card["kills"].append(_kill(kill["criterion"], str(kill.get("reason", "")).strip(), refs, "critic"))
    card["critique"] = {
        "objection": str(raw.get("strongest_objection", "")).strip(),
        "changes": changes,
    }
    return card


def score(card: dict) -> dict:
    """Total points and the verdict, with plain-language reasons."""
    points = {}
    for c in CRITERIA:
        item = card["scores"][c.key]
        factor = GUESS_FACTOR if item["guess"] else 1.0
        points[c.key] = round(c.weight * item["score"] / 5 * factor, 1)
    total = round(sum(points.values()), 1)
    confirmed = [k for k in card["kills"] if k["confirmed"]]
    open_kills = [k for k in card["kills"] if not k["confirmed"]]
    reasons: list[str] = []
    if confirmed:
        verdict = "killed"
        reasons = [f"{k['label']}: {k['reason']}" for k in confirmed]
    else:
        if total < ALIVE_AT:
            reasons.append(f"score {total:g} is below {ALIVE_AT:g}")
        if card["scores"]["demand"]["guess"]:
            reasons.append("demand is a guess: no cited evidence that people want this")
        for k in open_kills:
            reasons.append(f"possible kill, not yet backed by evidence: {k['label']} ({k['reason']})")
        verdict = "parked" if reasons else "alive"
    guesses = [c.key for c in CRITERIA if card["scores"][c.key]["guess"]]
    return {"total": total, "points": points, "verdict": verdict, "reasons": reasons, "guesses": guesses}
