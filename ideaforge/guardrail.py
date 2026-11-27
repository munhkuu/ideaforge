"""The outreach guardrail.

ideaforge drafts interview questions and posts; it never sends anything and
never collects contact details. If a model suggests scraping, bought lists or
cold commercial messages anyway, that step is removed and the report says so.
"""

from __future__ import annotations

import re

FORBIDDEN = [
    (re.compile(r"\bscrap\w*\b.{0,40}\b(e-?mails?|contacts?|leads?|phone|numbers?|profiles?)", re.I), "scraping contact details"),
    (re.compile(r"\b(buy|purchase|rent)\w*\b.{0,20}\b(e-?mail|contact|lead)s?\s*lists?", re.I), "bought contact lists"),
    (re.compile(r"\bcold[- ](e-?mails?|dms?|messages?|messaging|outreach|calls?|calling)", re.I), "cold outreach"),
    (re.compile(r"\b(mass|bulk|blast)[- ]?(e-?mails?|dms?|messages?|sms)", re.I), "bulk messaging"),
    (re.compile(r"\b(e-?mail|sms|dm)[- ]blast", re.I), "bulk messaging"),
    (re.compile(r"\bharvest\w*\b.{0,30}\b(e-?mails?|contacts?|numbers?)", re.I), "harvesting contacts"),
]


_NEGATION = re.compile(r"\b(no|not|never|don't|do not|avoid|without|instead of)\b[^.;:!?]*$", re.I)


def violations(text: str) -> list[str]:
    """Forbidden practices the text recommends. 'No cold email' is not a violation."""
    text = text or ""
    found = set()
    for pattern, label in FORBIDDEN:
        for m in pattern.finditer(text):
            before = text[max(0, m.start() - 30): m.start()]
            if not _NEGATION.search(before):
                found.add(label)
    return sorted(found)


def clean_plan(plan: dict) -> tuple[dict, list[str]]:
    """Remove forbidden steps from a 7-day plan. Returns (plan, warnings)."""
    warnings: list[str] = []
    plan = dict(plan)
    days = []
    for day in plan.get("days") or []:
        day = dict(day)
        found = violations(f"{day.get('task', '')} {day.get('output', '')}")
        if found:
            warnings.append(f"day {day.get('day', '?')}: removed a step suggesting {', '.join(found)}")
            day["task"] = (
                "[Removed by ideaforge: this step suggested " + ", ".join(found) + ". "
                "Talk to people in your own network or in communities that allow it instead.]"
            )
            day["output"] = ""
        days.append(day)
    plan["days"] = days
    for key in ("community_post", "central_assumption", "decision_rule", "stop_if"):
        found = violations(str(plan.get(key, "")))
        if found:
            warnings.append(f"{key}: removed text suggesting {', '.join(found)}")
            plan[key] = "[Removed by ideaforge guardrail.]"
    questions = []
    for q in plan.get("interview_questions") or []:
        if violations(str(q)):
            warnings.append("removed an interview question that suggested outreach abuse")
        else:
            questions.append(str(q))
    plan["interview_questions"] = questions
    return plan, warnings
