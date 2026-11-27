"""The run pipeline: signals -> generate -> research -> score -> critique -> plan -> report.

Every finished unit of work is saved as a checkpoint in the ledger. If a run
stops (usage limit, network, Ctrl-C, a crash), `resume` skips everything that
already has a checkpoint and carries on from there.
"""

from __future__ import annotations

import re
import time
from collections.abc import Callable
from dataclasses import dataclass, field
from datetime import datetime, timezone
from pathlib import Path

from . import prompts, scoring
from .config import Settings
from .errors import BadModelOutput, FatalLLMError, LimitReached, RunPaused, TransientLLMError, UsageLimitError
from .guardrail import clean_plan
from .ledger import Ledger
from .llm import LLM, call_json
from .profile import Profile, load_profile
from .search import SearchHub

MODES = ("invent", "dig", "validate")
SIGNALS_SLUG = "_signals"


def slugify(text: str) -> str:
    slug = re.sub(r"[^a-z0-9]+", "-", (text or "").lower()).strip("-")
    return slug[:48].strip("-") or "idea"


def new_run_id(mode: str) -> str:
    return datetime.now(timezone.utc).strftime("%Y%m%dT%H%M%S%fZ")[:-4] + "Z-" + mode


def validate_ideas(data, max_ideas: int) -> list[dict]:
    items = data.get("ideas") if isinstance(data, dict) else data
    if not isinstance(items, list) or not items:
        raise ValueError("expected a non-empty 'ideas' list")
    out, seen = [], set()
    for raw in items:
        if not isinstance(raw, dict) or not raw.get("title"):
            continue
        slug = slugify(raw.get("slug") or raw["title"])
        base, n = slug, 2
        while slug in seen or slug == SIGNALS_SLUG:
            slug, n = f"{base}-{n}", n + 1
        seen.add(slug)
        queries = [str(q).strip() for q in (raw.get("queries") or []) if str(q).strip()]
        if not queries:
            queries = [raw["title"], f"{raw.get('problem') or raw['title']}"]
        out.append(
            {
                "slug": slug,
                "title": str(raw["title"]).strip(),
                "pitch": str(raw.get("pitch", "")).strip(),
                "buyer": str(raw.get("buyer", "")).strip(),
                "problem": str(raw.get("problem", "")).strip(),
                "offer": str(raw.get("offer", "")).strip(),
                "price_guess": str(raw.get("price_guess", "")).strip(),
                "queries": queries,
            }
        )
        if len(out) >= max_ideas:
            break
    if not out:
        raise ValueError("no usable ideas in reply")
    return out


def validate_plan(data) -> dict:
    if not isinstance(data, dict) or not isinstance(data.get("days"), list) or not data["days"]:
        raise ValueError("plan needs a 'days' list")
    return data


@dataclass
class Lab:
    home: Path
    settings: Settings
    llm: LLM
    hub: SearchHub
    ledger: Ledger
    sleep: Callable[[float], None] = time.sleep
    say: Callable[[str], None] = print
    _run_id: str = field(default="", init=False)

    # public API ---------------------------------------------------------
    def start(self, mode: str, profile: Profile, seed: str = "", run_id: str | None = None) -> str:
        if mode not in MODES:
            raise ValueError(f"mode must be one of {', '.join(MODES)}")
        seed = seed.strip()
        if mode == "dig" and not seed and not profile.wants_surprise:
            seed = profile.niche
        if mode in ("dig", "validate") and not seed:
            raise ValueError(f"'{mode}' needs text: the niche to dig or the idea to validate")
        run_id = run_id or new_run_id(mode)
        self.ledger.create_run(run_id, mode, profile.name, seed, self.llm.name, self.llm.model)
        self.say(f"Run {run_id} started ({mode}).")
        return self._execute(run_id, profile)

    def resume(self, run_id: str | None = None) -> str:
        run = self.ledger.get_run(run_id) if run_id else self.ledger.latest_unfinished()
        if not run:
            raise ValueError("nothing to resume" if not run_id else f"no run {run_id}")
        if run["status"] == "done":
            self.say(f"Run {run['id']} already finished.")
            return run["id"]
        profile = load_profile(self.home, run["profile"])
        self.ledger.set_status(run["id"], "running")
        self.say(f"Resuming run {run['id']} (done so far: {len(self.ledger.checkpoints(run['id']))} steps).")
        return self._execute(run["id"], profile)

    # internals ----------------------------------------------------------
    def _execute(self, run_id: str, profile: Profile) -> str:
        self._run_id = run_id
        run = self.ledger.get_run(run_id)
        try:
            self._pipeline(run, profile)
        except UsageLimitError as exc:
            self._stop(run_id, "paused", f"usage limit: {exc}. Run `ideaforge resume {run_id}` later.")
            raise RunPaused(run_id, str(exc)) from exc
        except LimitReached as exc:
            self._stop(run_id, "paused", f"{exc}. Raise the limit in config.json and resume.")
            raise RunPaused(run_id, str(exc)) from exc
        except (TransientLLMError, FatalLLMError, BadModelOutput) as exc:
            self._stop(run_id, "failed", f"{type(exc).__name__}: {exc}. Fix it, then `ideaforge resume {run_id}`.")
            raise RunPaused(run_id, str(exc)) from exc
        except KeyboardInterrupt:
            self._stop(run_id, "paused", f"stopped by you. `ideaforge resume {run_id}` continues.")
            raise
        self.ledger.set_status(run_id, "done")
        self.say(f"Run {run_id} done.")
        return run_id

    def _stop(self, run_id: str, status: str, note: str) -> None:
        self._save_sources(run_id)
        self.ledger.set_status(run_id, status, note)
        self.ledger.log(run_id, "error" if status == "failed" else "warn", note)
        self.say(note)

    def _count_llm(self) -> None:
        used = self.ledger.bump(self._run_id, "llm_calls")
        if used > self.settings.limits.max_llm_calls:
            raise LimitReached(f"LLM call limit ({self.settings.limits.max_llm_calls}) reached")

    def _count_search(self) -> None:
        self.ledger.bump(self._run_id, "searches")

    def _searches_left(self) -> bool:
        return self.ledger.get_run(self._run_id)["searches"] < self.settings.limits.max_searches

    def _ask(self, prompt: str, validate=None):
        return call_json(
            self.llm,
            prompts.SYSTEM,
            prompt,
            validate=validate,
            retries=self.settings.retries,
            backoff=self.settings.backoff_seconds,
            sleep=self.sleep,
            on_attempt=self._count_llm,
        )

    def _step(self, key: str, work: Callable[[], object]):
        """Run `work` once per run; later calls (and resumes) return the saved result."""
        saved = self.ledger.checkpoint(self._run_id, key)
        if saved is not None:
            return saved
        result = work()
        self.ledger.save_checkpoint(self._run_id, key, result)
        return result

    def _research(self, slug: str, queries: list[str]) -> list[int]:
        ids: list[int] = []
        n = self.settings.limits.results_per_query
        for query in queries[: self.settings.limits.queries_per_idea]:
            if not self._searches_left():
                self.ledger.log(self._run_id, "warn", f"search limit reached; skipped '{query}'")
                continue
            before = len(self.hub.failures)
            for r in self.hub.search(query, n, on_network=self._count_search):
                ids.append(self.ledger.add_evidence(self._run_id, slug, r.source, r.query, r.url, r.title, r.snippet))
            for f in self.hub.failures[before:]:
                self.ledger.log(self._run_id, "warn", f"source {f['source']} failed on '{f['query']}': {f['error']}")
        self._save_sources(self._run_id)
        return sorted(set(ids))

    def _save_sources(self, run_id: str) -> None:
        self.ledger.save_checkpoint(run_id, "~sources", self.hub.report())

    def _pipeline(self, run: dict, profile: Profile) -> None:
        mode, seed, run_id = run["mode"], run["seed"], run["id"]
        limits = self.settings.limits

        # 1. signals: a few searches to ground idea generation
        def signals():
            if mode == "validate":
                return []
            topic = seed if mode == "dig" else ("" if profile.wants_surprise else profile.niche)
            if not topic:
                topic = " ".join(profile.skills[:2]) or "small business"
            where = profile.city or profile.country
            queries = [f"{topic} problem", f"{topic} {where}".strip()]
            return self._research(SIGNALS_SLUG, queries)

        signal_ids = self._step("signals", signals)
        signal_rows = list(self.ledger.evidence_by_id(signal_ids).values())

        # 2. generate candidate ideas
        max_ideas = 1 if mode == "validate" else limits.max_ideas
        ideas = self._step(
            "generate",
            lambda: self._ask(
                prompts.generate(profile, mode, seed, max_ideas, signal_rows),
                validate=lambda d: validate_ideas(d, max_ideas),
            ),
        )
        for idea in ideas:
            if not any(i["slug"] == idea["slug"] for i in self.ledger.ideas(run_id)):
                self.ledger.upsert_idea(run_id, idea)
        self.say(f"{len(ideas)} idea(s): " + ", ".join(i["title"] for i in ideas))

        # 3-5. research, score, critique each idea
        for idea in ideas:
            slug = idea["slug"]
            ev_ids = self._step(f"research:{slug}", lambda: self._research(slug, idea["queries"]))
            evidence = list(self.ledger.evidence_by_id(ev_ids).values())
            known = set(ev_ids)
            try:
                card = self._step(
                    f"score:{slug}",
                    lambda: self._ask(
                        prompts.score(profile, idea, evidence),
                        validate=lambda d: scoring.normalise_card(d, known),
                    ),
                )
                first = scoring.score(card)
                if first["verdict"] != "killed":
                    card = self._step(
                        f"critique:{slug}",
                        lambda: self._ask(
                            prompts.critique(profile, idea, card, evidence),
                            validate=lambda d: scoring.apply_critique(card, d, known),
                        ),
                    )
            except BadModelOutput as exc:
                self.ledger.log(run_id, "warn", f"{slug}: model output unusable ({exc}); idea parked")
                self.ledger.upsert_idea(
                    run_id, {**idea, "card": None, "result": {"verdict": "parked", "total": 0, "reasons": ["the model's answer could not be read"], "points": {}, "guesses": []}},
                    "parked", 0,
                )
                continue
            result = scoring.score(card)
            self.ledger.upsert_idea(run_id, {**idea, "card": card, "result": result}, result["verdict"], result["total"])
            self.say(f"  {idea['title']}: {result['verdict']} ({result['total']:g}/100)")

        # 6. cheapest 7-day test for the top idea
        scored = [i for i in self.ledger.ideas(run_id) if i.get("card")]
        alive = sorted((i for i in scored if i["verdict"] == "alive"), key=lambda i: -i["score"])
        parked = sorted((i for i in scored if i["verdict"] == "parked"), key=lambda i: -i["score"])
        top = (alive or parked or [None])[0]
        if top is not None:
            def make_plan():
                raw = self._ask(prompts.plan(profile, top, top["card"], top["result"]), validate=validate_plan)
                plan, warnings = clean_plan(raw)
                plan["slug"], plan["for_parked_idea"], plan["guardrail_warnings"] = top["slug"], not alive, warnings
                return plan

            self._step("plan", make_plan)
        self._save_sources(run_id)
