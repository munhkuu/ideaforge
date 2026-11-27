import json

from ideaforge.cli import main
from ideaforge.guardrail import violations
from ideaforge.profile import Profile, ask_profile, load_profile


def test_guided_start_asks_and_saves(tmp_path):
    answers = iter(["Korea", "Busan", "", "500000 KRW", "x", "6", "Python, Excel", "Korean; English", "no client work"])
    said = []
    p = ask_profile("me", ask=lambda q: next(answers), say=said.append)
    assert p.country == "Korea" and p.niche == "surprise me" and p.wants_surprise
    assert p.hours_per_week == 6 and any("whole number" in s for s in said)
    assert p.languages == ["Korean", "English"] and p.constraints == ["no client work"]


def test_profile_name_is_validated():
    import pytest

    with pytest.raises(ValueError):
        Profile(name="../evil")


def test_init_from_file_and_status(tmp_path, capsys):
    pf = tmp_path / "p.json"
    pf.write_text(json.dumps({"country": "Testland", "skills": "a, b"}), "utf-8")
    home = tmp_path / "ws"
    assert main(["--home", str(home), "init", "--from-file", str(pf), "--backend", "fake", "--sources", "paste,hn"]) == 0
    assert load_profile(home).skills == ["a", "b"]
    assert json.loads((home / "config.json").read_text())["sources"] == ["paste", "hn"]
    assert (home / "paste").is_dir()
    assert main(["--home", str(home), "status"]) == 0
    assert "No runs yet" in capsys.readouterr().out


def test_missing_profile_is_a_clean_error(tmp_path, capsys):
    assert main(["--home", str(tmp_path), "invent"]) == 2
    assert "ideaforge init" in capsys.readouterr().err


def test_bad_source_name_is_rejected(tmp_path, capsys):
    pf = tmp_path / "p.json"
    pf.write_text("{}", "utf-8")
    assert main(["--home", str(tmp_path / "w"), "init", "--from-file", str(pf), "--sources", "google"]) == 2


def test_demo_end_to_end(tmp_path, capsys):
    home = tmp_path / "demo"
    assert main(["--home", str(home), "demo"]) == 0
    out = capsys.readouterr().out
    assert "alive" in out and "killed" in out
    html = (home / "out" / "dashboard.html").read_text("utf-8")
    assert "Repair status link" in html and 'id="plan"' in html
    assert "<script" not in html  # no JavaScript needed
    assert (home / "out" / "briefs" / "repair-status-link.md").exists()
    plan = (home / "out" / "plan-repair-status-link.md").read_text("utf-8")
    assert "| 7 |" in plan and "never sends messages" in plan
    # demo refuses to overwrite without --force, then rebuilds with it
    assert main(["--home", str(home), "demo"]) == 2
    assert main(["--home", str(home), "demo", "--force"]) == 0
    assert main(["--home", str(home), "report"]) == 0
    assert main(["--home", str(home), "status"]) == 0
    assert main(["--home", str(home), "resume", "20261127T000000Z-demo"]) == 0


def test_dashboard_escapes_html(tmp_path):
    from conftest import IDEA, PLAN, full_card, make_lab

    from ideaforge.profile import save_profile
    from ideaforge.report import build_dashboard

    p = Profile(name="test")
    save_profile(tmp_path, p)
    evil = {**IDEA, "title": "<script>alert(1)</script>"}
    lab = make_lab(tmp_path, {"generate": {"ideas": [evil]}, "score": full_card(4), "critique": {}, "plan": PLAN})
    lab.start("invent", p)
    html = build_dashboard(lab.ledger)
    assert "<script>alert" not in html and "&lt;script&gt;" in html


def test_guardrail_violations():
    assert violations("Send a cold email to 200 shops") == ["cold outreach"]
    assert violations("scrape the emails from the directory") == ["scraping contact details"]
    assert violations("Do not send cold emails; post in the forum instead") == []
    assert violations("buy an email list") == ["bought contact lists"]
    assert violations("Talk to five owners you know") == []
