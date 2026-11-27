"""The founder profile: who is looking for an idea, where, and under which limits.

The profile replaces hard-coded market rules. Every prompt is built from it, so
the same lab works for a student in Busan and a retiree in Porto.
"""

from __future__ import annotations

import json
import re
from collections.abc import Callable
from dataclasses import asdict, dataclass, field
from pathlib import Path

SURPRISE = "surprise me"


@dataclass
class Profile:
    name: str = "default"
    country: str = ""
    city: str = ""
    niche: str = SURPRISE
    budget: str = ""
    hours_per_week: int = 5
    skills: list[str] = field(default_factory=list)
    languages: list[str] = field(default_factory=list)
    constraints: list[str] = field(default_factory=list)
    notes: str = ""

    def __post_init__(self) -> None:
        if not re.fullmatch(r"[a-z0-9][a-z0-9_-]{0,40}", self.name):
            raise ValueError(
                "profile name must be lowercase letters, digits, '-' or '_' (max 41 chars)"
            )
        if int(self.hours_per_week) < 0:
            raise ValueError("hours_per_week can't be negative")
        self.hours_per_week = int(self.hours_per_week)

    @property
    def wants_surprise(self) -> bool:
        return not self.niche.strip() or self.niche.strip().lower() == SURPRISE

    def describe(self) -> str:
        """A compact, prompt-ready description of the founder."""
        where = ", ".join(p for p in (self.city, self.country) if p) or "not given"
        lines = [
            f"Location (customers should be reachable here): {where}",
            f"Niche: {'none, suggest one' if self.wants_surprise else self.niche}",
            f"Startup budget: {self.budget or 'not given'}",
            f"Time available: {self.hours_per_week} hours per week",
            f"Skills: {', '.join(self.skills) or 'not given'}",
            f"Languages: {', '.join(self.languages) or 'not given'}",
            "Hard constraints (breaking any one kills an idea): "
            + ("; ".join(self.constraints) if self.constraints else "none given"),
        ]
        if self.notes:
            lines.append(f"Other notes: {self.notes}")
        return "\n".join(lines)

    def to_dict(self) -> dict:
        return asdict(self)

    @classmethod
    def from_dict(cls, data: dict) -> Profile:
        known = {k: v for k, v in data.items() if k in cls.__dataclass_fields__}
        for key in ("skills", "languages", "constraints"):
            value = known.get(key)
            if isinstance(value, str):
                known[key] = split_list(value)
        return cls(**known)


def split_list(text: str) -> list[str]:
    """Split 'a, b; c' into ['a', 'b', 'c']."""
    return [part.strip() for part in re.split(r"[;,\n]", text) if part.strip()]


def profile_path(home: Path, name: str) -> Path:
    return home / "profiles" / f"{name}.json"


def save_profile(home: Path, profile: Profile) -> Path:
    path = profile_path(home, profile.name)
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(profile.to_dict(), indent=2, ensure_ascii=False) + "\n", "utf-8")
    return path


def load_profile(home: Path, name: str = "default") -> Profile:
    path = profile_path(home, name)
    if not path.exists():
        raise FileNotFoundError(
            f"no profile '{name}' in {home / 'profiles'}. Run `ideaforge init` first."
        )
    return Profile.from_dict(json.loads(path.read_text("utf-8")))


def list_profiles(home: Path) -> list[str]:
    folder = home / "profiles"
    return sorted(p.stem for p in folder.glob("*.json")) if folder.exists() else []


QUESTIONS = [
    ("country", "Which country should your customers be in?", ""),
    ("city", "Which city (optional, Enter to skip)?", ""),
    ("niche", "A niche to dig into, or 'surprise me'?", SURPRISE),
    ("budget", "Startup budget, with currency (e.g. 300 EUR)?", ""),
    ("hours_per_week", "Hours per week you can spend?", "5"),
    ("skills", "Your skills, comma-separated?", ""),
    ("languages", "Languages you can sell in, comma-separated?", ""),
    (
        "constraints",
        "Hard constraints, comma-separated (e.g. no physical inventory, student visa: no client work)?",
        "",
    ),
]


def ask_profile(
    name: str = "default",
    ask: Callable[[str], str] = input,
    say: Callable[[str], None] = print,
) -> Profile:
    """Interactive guided start. `ask` and `say` are injectable for tests."""
    say("Let's set up your founder profile. Press Enter to accept the [default].")
    answers: dict[str, object] = {"name": name}
    for key, question, default in QUESTIONS:
        while True:
            suffix = f" [{default}]" if default else ""
            raw = ask(f"{question}{suffix} ").strip() or default
            if key == "hours_per_week":
                if raw.isdigit():
                    answers[key] = int(raw)
                    break
                say("Please type a whole number, e.g. 6.")
                continue
            if key in ("skills", "languages", "constraints"):
                answers[key] = split_list(raw)
            else:
                answers[key] = raw
            break
    return Profile.from_dict(answers)
