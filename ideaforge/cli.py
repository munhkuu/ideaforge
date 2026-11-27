"""Command-line interface: `ideaforge <command>`."""

from __future__ import annotations

import argparse
import json
import os
import shutil
import sys
from pathlib import Path

from . import __version__
from .config import BACKENDS, DEFAULT_HOME, SOURCES, load_settings, save_settings
from .errors import RunPaused
from .ledger import Ledger
from .llm import make_llm
from .pipeline import Lab
from .profile import Profile, ask_profile, list_profiles, load_profile, save_profile
from .report import write_outputs
from .search import SearchHub, build_sources

EXIT_PAUSED = 3


def home_dir(args) -> Path:
    return Path(args.home or os.environ.get("IDEAFORGE_HOME") or DEFAULT_HOME).expanduser()


def open_lab(home: Path, script: dict | None = None, backend: str | None = None) -> Lab:
    settings = load_settings(home)
    if backend:
        settings.backend = backend
    hub = SearchHub(
        build_sources(settings, home),
        home / "cache",
        rate_limits=settings.rate_limit_seconds,
        cache_days=settings.cache_days,
    )
    return Lab(home=home, settings=settings, llm=make_llm(settings, script), hub=hub, ledger=Ledger(home / "ledger.db"))


def finish(lab: Lab, profile: Profile | None) -> None:
    written = write_outputs(lab.ledger, lab.home / "out", profile.describe().replace("\n", " · ") if profile else "")
    print("\nOutputs:")
    for key, path in written.items():
        print(f"  {key:<10} {path}")


# ------------------------------------------------------------------ commands

def cmd_init(args) -> int:
    home = home_dir(args)
    if args.from_file:
        profile = Profile.from_dict({**json.loads(Path(args.from_file).read_text("utf-8")), "name": args.profile})
    else:
        profile = ask_profile(args.profile)
    path = save_profile(home, profile)
    settings = load_settings(home)
    if args.backend:
        settings.backend = args.backend
    if args.model:
        settings.model = args.model
    if args.sources:
        settings.sources = [s.strip() for s in args.sources.split(",") if s.strip()]
        settings.__post_init__()
    save_settings(home, settings)
    (home / "paste").mkdir(parents=True, exist_ok=True)
    print(f"Saved profile '{profile.name}' to {path}")
    print(f"Settings: backend={settings.backend} model={settings.model_name} sources={','.join(settings.sources)}")
    print(f"Paste search results you collect by hand into {home / 'paste'} (one entry per paragraph).")
    print("Next: ideaforge invent | ideaforge dig \"<niche>\" | ideaforge validate \"<your idea>\"")
    return 0


def cmd_run(args) -> int:
    home = home_dir(args)
    profile = load_profile(home, args.profile)
    lab = open_lab(home, backend=args.backend)
    if args.max_ideas:
        lab.settings.limits.max_ideas = args.max_ideas
    seed = " ".join(args.text) if getattr(args, "text", None) else ""
    try:
        lab.start(args.command, profile, seed)
    except RunPaused as exc:
        finish(lab, profile)
        print(f"\nRun paused: {exc.reason}\nContinue later with: ideaforge resume {exc.run_id}", file=sys.stderr)
        return EXIT_PAUSED
    finish(lab, profile)
    return 0


def cmd_resume(args) -> int:
    home = home_dir(args)
    lab = open_lab(home, backend=args.backend)
    try:
        run_id = lab.resume(args.run_id)
    except RunPaused as exc:
        finish(lab, None)
        print(f"\nRun paused again: {exc.reason}", file=sys.stderr)
        return EXIT_PAUSED
    except ValueError as exc:
        print(exc, file=sys.stderr)
        return 2
    run = lab.ledger.get_run(run_id)
    finish(lab, load_profile(home, run["profile"]))
    return 0


def cmd_status(args) -> int:
    ledger = Ledger(home_dir(args) / "ledger.db")
    runs = ledger.runs()
    if not runs:
        print("No runs yet.")
        return 0
    print("Runs (newest first):")
    for r in runs[:10]:
        print(f"  {r['id']:<34} {r['status']:<8} {r['mode']:<9} llm={r['llm_calls']:<3} search={r['searches']:<3} {r['note'][:60]}")
    print("\nIdeas:")
    for i in sorted(ledger.ideas(), key=lambda i: (i["verdict"], -(i["score"] or 0))):
        score = f"{i['score']:g}" if i["score"] is not None else "-"
        print(f"  {i['verdict']:<8} {score:>5}  {i['title']}")
    return 0


def cmd_report(args) -> int:
    home = home_dir(args)
    ledger = Ledger(home / "ledger.db")
    names = list_profiles(home)
    profile = load_profile(home, names[0]) if len(names) == 1 else None
    written = write_outputs(ledger, home / "out", profile.describe().replace("\n", " · ") if profile else "")
    for key, path in written.items():
        print(f"{key:<10} {path}")
    return 0


def cmd_sources(args) -> int:
    home = home_dir(args)
    settings = load_settings(home)
    enabled = set(settings.sources)
    print(f"Enabled in {home / 'config.json'}: {', '.join(settings.sources)}\n")
    for s in build_sources(settings.__class__(**{**settings.to_dict(), "sources": list(SOURCES)}), home):
        mark = "on " if s.name in enabled else "off"
        state = "ready" if s.available() else f"needs setup: {s.needs}"
        print(f"  [{mark}] {s.name:<8} {state}")
    return 0


def cmd_demo(args) -> int:
    """Offline demo: made-up profile, pasted evidence and a scripted model."""
    from .demo import load_script

    home = Path(args.home or "ideaforge-demo").expanduser()
    if home.exists() and (home / "ledger.db").exists():
        if not args.force:
            print(f"{home} already holds a demo. Use --force to rebuild it.", file=sys.stderr)
            return 2
        shutil.rmtree(home)
    demo_dir = Path(__file__).parent / "demo"
    profile = Profile.from_dict(json.loads((demo_dir / "profile.json").read_text("utf-8")))
    save_profile(home, profile)
    shutil.copytree(demo_dir / "paste", home / "paste", dirs_exist_ok=True)
    settings = load_settings(home)
    settings.backend, settings.sources, settings.backoff_seconds = "fake", ["paste"], 0
    save_settings(home, settings)
    lab = open_lab(home, script=load_script())
    lab.start("dig", profile, profile.niche, run_id="20261127T000000Z-demo")
    finish(lab, profile)
    print("\nThis was a scripted offline demo (fake model, made-up evidence). Open the dashboard in a browser.")
    return 0


# ------------------------------------------------------------------ parser

def build_parser() -> argparse.ArgumentParser:
    p = argparse.ArgumentParser(
        prog="ideaforge",
        description="An evidence-first lab that tries to kill business ideas before you build them.",
    )
    p.add_argument("--version", action="version", version=f"ideaforge {__version__}")
    p.add_argument("--home", help=f"workspace folder (default: $IDEAFORGE_HOME or ./{DEFAULT_HOME})")
    sub = p.add_subparsers(dest="command", required=True)

    s = sub.add_parser("init", help="guided start: create your founder profile and settings")
    s.add_argument("--profile", default="default", help="profile name (default: default)")
    s.add_argument("--from-file", help="read the profile from a JSON file instead of asking")
    s.add_argument("--backend", choices=BACKENDS)
    s.add_argument("--model", help="model name for the backend")
    s.add_argument("--sources", help=f"comma-separated search sources from: {', '.join(SOURCES)}")
    s.set_defaults(func=cmd_init)

    for name, helptext, needs_text in (
        ("invent", "invent new ideas from trends and your profile", False),
        ("dig", "dig for pains inside a niche you name", True),
        ("validate", "bring your own idea and let the lab try to kill it", True),
    ):
        s = sub.add_parser(name, help=helptext)
        if needs_text:
            s.add_argument("text", nargs="+" if name == "validate" else "*", help="the niche" if name == "dig" else "your idea")
        s.add_argument("--profile", default="default")
        s.add_argument("--backend", choices=BACKENDS, help="override the backend for this run")
        s.add_argument("--max-ideas", type=int)
        s.set_defaults(func=cmd_run)

    s = sub.add_parser("resume", help="continue a paused or failed run")
    s.add_argument("run_id", nargs="?", help="run id (default: the newest unfinished run)")
    s.add_argument("--backend", choices=BACKENDS)
    s.set_defaults(func=cmd_resume)

    sub.add_parser("status", help="list runs and ideas").set_defaults(func=cmd_status)
    sub.add_parser("report", help="rebuild the dashboard, briefs and plan").set_defaults(func=cmd_report)
    sub.add_parser("sources", help="show which search sources are ready").set_defaults(func=cmd_sources)

    s = sub.add_parser("demo", help="run an offline demo with made-up data")
    s.add_argument("--force", action="store_true", help="rebuild an existing demo folder")
    s.set_defaults(func=cmd_demo)
    return p


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except (FileNotFoundError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    except KeyboardInterrupt:
        print("\nStopped. `ideaforge resume` continues where it left off.", file=sys.stderr)
        return EXIT_PAUSED


if __name__ == "__main__":  # pragma: no cover
    sys.exit(main())
