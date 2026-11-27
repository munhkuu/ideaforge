"""The scripted offline demo. Everything here is made up.

The fake model's answers cite evidence by looking up the ids that the
pipeline assigned to the pasted demo notes, so the citations are real links
into the demo ledger, not hard-coded numbers.
"""

from __future__ import annotations

import re

_LINE = re.compile(r"^E(\d+) \[[^\]]+\] (.*)$", re.MULTILINE)


def cite(prompt: str, *words: str) -> list[str]:
    """Evidence ids from the prompt whose line mentions any of `words`."""
    out = []
    for m in _LINE.finditer(prompt):
        if any(w.lower() in m.group(2).lower() for w in words):
            out.append(f"E{m.group(1)}")
    return out


IDEAS = {
    "ideas": [
        {
            "slug": "repair-status-link",
            "title": "Repair status link for small bike shops",
            "pitch": "Small repair shops send each customer a link that shows 'waiting for parts' or 'ready', so the phone stops ringing.",
            "buyer": "Owners of 1-3 person bike repair shops in Porto",
            "problem": "Customers phone again and again to ask if their bike is ready",
            "offer": "A web page per repair, updated with one tap by the mechanic",
            "price_guess": "8-12 EUR per month (guess)",
            "queries": ["bike repair shop customers calling is my bike ready",
                        "bike repair shop software repair status price"],
        },
        {
            "slug": "used-bike-price-check",
            "title": "Fair price check for used bikes",
            "pitch": "Private sellers get a fair asking price for a used bike in two minutes.",
            "buyer": "People selling a used bike online",
            "problem": "They don't know what to ask for their bike",
            "offer": "A paid valuation report",
            "price_guess": "3 EUR per report (guess)",
            "queries": ["used bike price how much is my bike worth"],
        },
        {
            "slug": "parts-restock-alerts",
            "title": "Back-in-stock alerts for bike parts",
            "pitch": "Mechanics get one alert when a part they wait for is back at any regional supplier.",
            "buyer": "Independent mechanics",
            "problem": "Checking supplier sites every morning for delayed parts",
            "offer": "A watch list that checks supplier stock pages",
            "price_guess": "5 EUR per month (guess)",
            "queries": ["bike parts back in stock alert mechanic"],
        },
        {
            "slug": "e-bike-subscription",
            "title": "Monthly e-bike subscription",
            "pitch": "Rent an e-bike by the month, servicing included.",
            "buyer": "Commuters in Porto",
            "problem": "E-bikes are expensive to buy",
            "offer": "A fleet of e-bikes rented monthly",
            "price_guess": "60 EUR per month (guess)",
            "queries": ["e-bike subscription porto"],
        },
    ]
}


def _score_status(prompt: str) -> dict:
    calls = cite(prompt, "phone calls", "customers calling", "ready")
    pay = cite(prompt, "pay 10", "79 EUR", "pricing")
    gap = cite(prompt, "Review of workshop tools")
    return {
        "kills": [],
        "scores": {
            "demand": {"score": 4, "evidence": calls, "reason": "Owners describe 1-2 hours a day of status calls."},
            "pay": {"score": 3, "evidence": pay, "reason": "One mechanic names 10 EUR/month; full suites charge 79 EUR."},
            "competition": {"score": 4, "evidence": gap, "reason": "Big tools target larger shops; small shops use paper and chat."},
            "reach": {"score": 3, "evidence": calls[:1], "reason": "Owners gather in an open forum; the founder can visit shops in person."},
            "advantage": {"score": 4, "evidence": ["PROFILE"], "reason": "Hobby mechanic who can build simple web apps, speaks Portuguese."},
            "fit": {"score": 5, "evidence": ["PROFILE"], "reason": "No inventory, no ads, small enough for 6 hours a week."},
        },
    }


def _critique_status(prompt: str) -> dict:
    return {
        "strongest_objection": "Shops may just keep using WhatsApp for free; a status link must be faster than typing one message.",
        "adjust": {"pay": {"score": 3, "reason": "Only one person named a price."},
                   "reach": {"score": 2, "reason": "One forum is a thin channel; walking into shops is slow."}},
        "kill": None,
    }


def _score_used(prompt: str) -> dict:
    asks = cite(prompt, "How much should I ask")
    free = cite(prompt, "Free used bike price guide")
    return {
        "kills": [{"criterion": "solved_free", "reason": "A free, ad-funded valuation site already covers most brands.", "evidence": free}],
        "scores": {
            "demand": {"score": 4, "evidence": asks, "reason": "Many sellers ask what to charge."},
            "pay": {"score": 1, "evidence": [], "reason": "No sign anyone pays for a valuation."},
            "competition": {"score": 0, "evidence": free, "reason": "Free tool exists."},
            "reach": {"score": 3, "evidence": asks, "reason": "Sellers ask in public classifieds Q&A."},
            "advantage": {"score": 2, "evidence": ["PROFILE"], "reason": "Some bike knowledge, no data advantage."},
            "fit": {"score": 4, "evidence": ["PROFILE"], "reason": "Fits budget and hours."},
        },
    }


def _score_parts(prompt: str) -> dict:
    wait = cite(prompt, "Waiting 3 weeks")
    supplier = cite(prompt, "stock notifications")
    return {
        "kills": [{"criterion": "solved_free", "reason": "The main supplier says it will add free alerts, but it is not live.", "evidence": []}],
        "scores": {
            "demand": {"score": 3, "evidence": wait, "reason": "Mechanics complain about delays and check sites daily."},
            "pay": {"score": 1, "evidence": [], "reason": "No price signal at all."},
            "competition": {"score": 2, "evidence": supplier, "reason": "The biggest supplier plans the same feature for free."},
            "reach": {"score": 3, "evidence": wait, "reason": "Mechanics' groups exist."},
            "advantage": {"score": 3, "evidence": ["PROFILE"], "reason": "Can build a checker of public stock pages."},
            "fit": {"score": 4, "evidence": ["PROFILE"], "reason": "Software only."},
        },
    }


def _critique_parts(prompt: str) -> dict:
    return {
        "strongest_objection": "If the supplier ships free alerts this year, the product is dead on arrival.",
        "adjust": {"competition": {"score": 1, "reason": "A free built-in version is announced."}},
        "kill": None,
    }


def _score_ebike(prompt: str) -> dict:
    return {
        "kills": [{"criterion": "breaks_constraint", "reason": "Needs a fleet of e-bikes: physical inventory.", "evidence": ["PROFILE"]},
                  {"criterion": "over_budget", "reason": "One e-bike costs more than the 300 EUR budget.", "evidence": ["PROFILE"]}],
        "scores": {c: {"score": 1, "evidence": [], "reason": "Not scored further: killed."}
                   for c in ("demand", "pay", "competition", "reach", "advantage", "fit")},
    }


PLAN = {
    "central_assumption": "Small shop owners will pay about 10 EUR a month to stop status calls.",
    "decision_rule": "Go on if at least 3 of 12 shop owners I talk to agree to a 10 EUR pre-order or a paid pilot.",
    "budget": "About 20 EUR: domain and a week of hosting.",
    "days": [
        {"day": 1, "task": "List 12 repair shops I can walk into in Porto; draft the interview questions.", "output": "A list of 12 shops and 5 questions."},
        {"day": 2, "task": "Build a one-page mock-up: a repair with 'waiting for parts' and 'ready' states.", "output": "A clickable mock-up on my phone."},
        {"day": 3, "task": "Visit 4 shops at quiet hours. Ask about the last week of status calls, then show the mock-up.", "output": "Notes from 4 conversations."},
        {"day": 4, "task": "Visit 4 more shops. Offer a 3-month pilot at 10 EUR/month, paid up front.", "output": "Notes and any pre-orders."},
        {"day": 5, "task": "Post the draft in the open bike-shop forum thread (allowed there) asking how others handle status calls.", "output": "Replies in the thread."},
        {"day": 6, "task": "Visit the last 4 shops. Count pre-orders against the rule.", "output": "A tally."},
        {"day": 7, "task": "Decide: build the pilot, change the offer, or kill the idea. Write down why.", "output": "A decision note."},
    ],
    "interview_questions": [
        "How many customers asked about their repair status last week?",
        "How did you answer them, and how long did it take?",
        "What have you tried to cut those calls down?",
        "What do you pay for shop software today, if anything?",
        "Would you pay 10 EUR a month, up front for 3 months, for this mock-up?",
    ],
    "community_post": "Small shop owners: how do you handle 'is my bike ready?' calls? I'm a hobby mechanic testing a simple status link and would love to hear what works for you.",
    "stop_if": "The first 6 owners all say WhatsApp is good enough.",
}


def load_script() -> dict:
    return {
        "generate": IDEAS,
        "score:repair-status-link": _score_status,
        "critique:repair-status-link": _critique_status,
        "score:used-bike-price-check": _score_used,
        "score:parts-restock-alerts": _score_parts,
        "critique:parts-restock-alerts": _critique_parts,
        "score:e-bike-subscription": _score_ebike,
        "plan": PLAN,
    }
