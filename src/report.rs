//! Outputs: a self-contained HTML dashboard, one-page briefs and the 7-day test plan.
//!
//! Everything is generated from the ledger, so it can be rebuilt any time with
//! `ideaforge report`. The HTML needs no server, no JavaScript and no network.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::VERSION;
use crate::errors::RunError;
use crate::ledger::{Evidence, IdeaRow, Ledger, now};
use crate::scoring::{ALIVE_AT, CRITERIA, Card, Ref, ScoreItem, ScoreResult, fmt_score};

pub const VERDICTS: &[&str] = &["alive", "parked", "killed"];

fn verdict_text(v: &str) -> &'static str {
    match v {
        "alive" => "Alive: worth a real-world test",
        "parked" => "Parked: not proven yet",
        _ => "Killed: with the reason kept",
    }
}

pub fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#x27;"),
            c => out.push(c),
        }
    }
    out
}

fn link(url: &str, text: &str) -> String {
    if url.starts_with("http://") || url.starts_with("https://") {
        format!(r#"<a href="{}" rel="noopener noreferrer">{}</a>"#, esc(url), esc(text))
    } else {
        esc(text)
    }
}

/// A JSON field as display text ("" for missing).
fn txt(v: &Value, key: &str) -> String {
    match &v[key] {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn strings(v: &Value, key: &str) -> Vec<String> {
    v[key].as_array().into_iter().flatten().map(|x| x.as_str().map(String::from).unwrap_or_else(|| x.to_string())).collect()
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// The parsed card and result of an idea, if it was scored.
fn scored(idea: &IdeaRow) -> (Option<Card>, Option<ScoreResult>) {
    (serde_json::from_value(idea.data["card"].clone()).ok(), serde_json::from_value(idea.data["result"].clone()).ok())
}

fn all_evidence(ledger: &Ledger, ideas: &[IdeaRow]) -> Result<BTreeMap<i64, Evidence>, RunError> {
    let runs: BTreeSet<&str> = ideas.iter().map(|i| i.run_id.as_str()).collect();
    let mut out = BTreeMap::new();
    for rid in runs {
        for e in ledger.evidence(rid)? {
            out.insert(e.id, e);
        }
    }
    Ok(out)
}

/// The newest run's plan and the idea it is for.
fn latest_plan(ledger: &Ledger, ideas: &[IdeaRow]) -> Result<Option<(Value, Option<IdeaRow>)>, RunError> {
    for run in ledger.runs()? {
        if let Some(p) = ledger.checkpoint(&run.id, "plan")? {
            let slug = txt(&p, "slug");
            let idea = ideas.iter().find(|i| i.slug == slug).cloned();
            return Ok(Some((p, idea)));
        }
    }
    Ok(None)
}

fn title(idea: &IdeaRow) -> String {
    txt(&idea.data, "title")
}

// ----------------------------------------------------------------- markdown

pub fn plan_markdown(idea: &IdeaRow, plan: &Value) -> String {
    let mut l = vec![format!("# 7-day cheapest test: {}", title(idea)), String::new()];
    if plan["for_parked_idea"] == true {
        l.push("> No idea is alive yet. This plan tests the best parked idea, to get the evidence it lacks.".into());
        l.push(String::new());
    }
    for (label, key) in [
        ("Central assumption", "central_assumption"),
        ("Decision rule (fixed before you start)", "decision_rule"),
        ("Budget", "budget"),
        ("Stop early if", "stop_if"),
    ] {
        l.push(format!("**{label}:** {}", txt(plan, key)));
        l.push(String::new());
    }
    l.push("| Day | Task | Output |".into());
    l.push("|---|---|---|".into());
    for d in plan["days"].as_array().into_iter().flatten() {
        l.push(format!("| {} | {} | {} |", txt(d, "day"), txt(d, "task").replace('|', "/"), txt(d, "output").replace('|', "/")));
    }
    let qs = strings(plan, "interview_questions");
    if !qs.is_empty() {
        l.extend(["".into(), "## Interview questions".into(), "".into()]);
        l.extend(qs.iter().map(|q| format!("- {q}")));
    }
    let post = txt(plan, "community_post");
    if !post.is_empty() {
        l.extend(["".into(), "## Draft post (you edit it and post it yourself, where the rules allow)".into(), "".into(), post]);
    }
    let warns = strings(plan, "guardrail_warnings");
    if !warns.is_empty() {
        l.extend(["".into(), "## Removed by the guardrail".into(), "".into()]);
        l.extend(warns.iter().map(|w| format!("- {w}")));
    }
    l.extend([
        "".into(),
        "_ideaforge never sends messages or collects contact details. You decide what to send, by hand._".into(),
        "".into(),
    ]);
    l.join("\n")
}

fn basis(item: &ScoreItem) -> String {
    if item.guess { "guess (half weight)".into() } else { item.evidence.iter().map(Ref::label).collect::<Vec<_>>().join(", ") }
}

pub fn brief_markdown(idea: &IdeaRow, card: &Card, result: &ScoreResult, evidence: &BTreeMap<i64, Evidence>) -> String {
    let d = &idea.data;
    let mut cited: Vec<i64> = vec![];
    for c in CRITERIA {
        if let Some(item) = card.scores.get(c.key) {
            for r in &item.evidence {
                if let Ref::Id(i) = r
                    && !cited.contains(i)
                {
                    cited.push(*i);
                }
            }
        }
    }
    let mut l = vec![
        format!("# {}", title(idea)),
        String::new(),
        format!(
            "**{} · {}/100** (alive needs {} and cited demand)",
            result.verdict.to_uppercase(),
            fmt_score(result.total),
            fmt_score(ALIVE_AT)
        ),
        String::new(),
        txt(d, "pitch"),
        String::new(),
        format!("- **Buyer:** {}", txt(d, "buyer")),
        format!("- **Problem:** {}", txt(d, "problem")),
        format!("- **First offer:** {}", txt(d, "offer")),
        format!("- **Price (guess):** {}", txt(d, "price_guess")),
        String::new(),
        "## Score card".into(),
        String::new(),
        "| Criterion | Score | Points | Based on |".into(),
        "|---|---|---|---|".into(),
    ];
    for c in CRITERIA {
        let Some(item) = card.scores.get(c.key) else { continue };
        let pts = result.points.get(c.key).copied().unwrap_or(0.0);
        l.push(format!("| {} | {}/5 | {}/{} | {} |", c.label, item.score, fmt_score(pts), c.weight, basis(item)));
    }
    if let Some(cr) = &card.critique
        && !cr.objection.is_empty()
    {
        l.extend(["".into(), "## Strongest objection (critic)".into(), "".into(), cr.objection.clone()]);
    }
    if !cited.is_empty() {
        l.extend(["".into(), "## Evidence cited".into(), "".into()]);
        for id in cited.iter().take(8) {
            if let Some(e) = evidence.get(id) {
                l.push(format!("- **E{id}** [{}] [{}]({}): {}", e.source, e.title, e.url, cut(&e.snippet, 200)));
            }
        }
    }
    if !result.guesses.is_empty() {
        l.extend(["".into(), "## Still guesses".into(), "".into(), result.guesses.join(", ")]);
    }
    l.extend(["".into(), format!("_Generated by ideaforge {VERSION} on {}._", now()), "".into()]);
    l.join("\n")
}

// --------------------------------------------------------------------- html

const CSS: &str = r#"
:root{--bg:#f7f6f2;--card:#fff;--ink:#1d1d1b;--muted:#5f5e58;--line:#e2e0d8;
--alive:#17703a;--alive-bg:#e3f3e8;--parked:#8a5a00;--parked-bg:#fbf0d9;--killed:#a12a2a;--killed-bg:#f8e3e1;
--accent:#2f4fa8;--bar:#d8d5cb}
@media (prefers-color-scheme:dark){:root{--bg:#161614;--card:#201f1c;--ink:#ecebe6;--muted:#a8a69d;--line:#36342f;
--alive:#6fd394;--alive-bg:#17301f;--parked:#f0c06a;--parked-bg:#33280f;--killed:#f08f86;--killed-bg:#3a1a18;
--accent:#9db4ff;--bar:#3b3933}}
*{box-sizing:border-box}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.5 system-ui,-apple-system,"Segoe UI",Roboto,sans-serif}
main{max-width:980px;margin:0 auto;padding:20px 16px 48px}
h1{font-size:1.6rem;margin:0 0 4px}h2{font-size:1.2rem;margin:32px 0 12px}h3{font-size:1.05rem;margin:0}
p{margin:6px 0}.muted{color:var(--muted)}a{color:var(--accent)}
.chips{display:flex;flex-wrap:wrap;gap:8px;margin:14px 0}
.chip{display:inline-flex;align-items:center;gap:6px;min-height:44px;padding:8px 14px;border-radius:999px;
background:var(--card);border:1px solid var(--line);font-weight:600;text-decoration:none;color:var(--ink)}
.chip b{font-size:1.15rem}
.badge{display:inline-block;padding:2px 10px;border-radius:999px;font-size:.8rem;font-weight:700;letter-spacing:.02em}
.alive{color:var(--alive);background:var(--alive-bg)}.parked{color:var(--parked);background:var(--parked-bg)}
.killed{color:var(--killed);background:var(--killed-bg)}
.card{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:16px;margin:12px 0}
.card header{display:flex;justify-content:space-between;align-items:flex-start;gap:12px;flex-wrap:wrap}
.score{font-weight:800;font-size:1.3rem;white-space:nowrap}
.bar{position:relative;height:10px;border-radius:6px;background:var(--bar);margin:10px 0 4px;overflow:visible}
.bar i{position:absolute;left:0;top:0;bottom:0;border-radius:6px}
.bar .alive{background:var(--alive)}.bar .parked{background:var(--parked)}.bar .killed{background:var(--killed)}
.bar s{position:absolute;top:-4px;bottom:-4px;width:2px;background:var(--ink);opacity:.55}
dl{display:grid;grid-template-columns:max-content 1fr;gap:2px 12px;margin:10px 0}dt{color:var(--muted)}dd{margin:0}
ul.why{margin:8px 0;padding-left:20px}
details{margin-top:10px;border-top:1px solid var(--line);padding-top:8px}
summary{cursor:pointer;min-height:44px;display:flex;align-items:center;font-weight:600}
.scroll{overflow-x:auto;-webkit-overflow-scrolling:touch}
table{border-collapse:collapse;width:100%;font-size:.92rem}
th,td{text-align:left;padding:8px 10px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--muted);font-weight:600}
.guess{color:var(--parked);font-weight:600}
.next{border:2px solid var(--accent)}
ol.days{list-style:none;padding:0;margin:12px 0}
ol.days li{display:grid;grid-template-columns:4.2em 1fr;gap:10px;padding:10px 0;border-bottom:1px solid var(--line)}
ol.days b{white-space:nowrap}
.empty{color:var(--muted);font-style:italic}
footer{margin-top:40px;color:var(--muted);font-size:.9rem}
@media (max-width:480px){main{padding:14px 12px 40px}h1{font-size:1.35rem}dl{grid-template-columns:1fr}dt{margin-top:6px}}
"#;

fn bar(verdict: &str, total: f64) -> String {
    format!(
        r#"<div class="bar" role="img" aria-label="score {} of 100, alive needs {}"><i class="{verdict}" style="width:{:.0}%"></i><s style="left:{:.0}%"></s></div>"#,
        fmt_score(total),
        fmt_score(ALIVE_AT),
        total.clamp(0.0, 100.0),
        ALIVE_AT
    )
}

fn evidence_cell(item: &ScoreItem, evidence: &BTreeMap<i64, Evidence>) -> String {
    if item.guess {
        return r#"<span class="guess">guess · half weight</span>"#.into();
    }
    item.evidence
        .iter()
        .map(|r| match r {
            Ref::Id(i) if evidence.contains_key(i) => {
                let e = &evidence[i];
                format!(r#"{} <span class="muted">({})</span>"#, link(&e.url, &format!("E{i}")), esc(&e.source))
            }
            r if r.is_profile() => "profile".into(),
            r => esc(&r.label()),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn idea_card(idea: &IdeaRow, evidence: &BTreeMap<i64, Evidence>, plan_slug: Option<&str>) -> String {
    let d = &idea.data;
    let verdict = if idea.verdict.is_empty() { "parked" } else { idea.verdict.as_str() };
    let (card, result) = scored(idea);
    let reasons = result.as_ref().map(|r| r.reasons.clone()).unwrap_or_else(|| strings(&d["result"], "reasons"));
    let total = result.as_ref().map(|r| r.total).unwrap_or(0.0);
    let mut o = vec![
        format!(r#"<article class="card" id="idea-{}">"#, esc(&idea.slug)),
        "<header>".into(),
        format!(r#"<div><h3>{}</h3><span class="badge {verdict}">{}</span></div>"#, esc(&title(idea)), verdict.to_uppercase()),
        format!(r#"<div class="score">{}<span class="muted" style="font-size:.9rem">/100</span></div>"#, fmt_score(total)),
        "</header>".into(),
        bar(verdict, total),
    ];
    let pitch = txt(d, "pitch");
    if !pitch.is_empty() {
        o.push(format!("<p>{}</p>", esc(&pitch)));
    }
    o.push("<dl>".into());
    for (label, key) in [("Buyer", "buyer"), ("Problem", "problem"), ("Offer", "offer"), ("Price", "price_guess")] {
        let v = txt(d, key);
        if !v.is_empty() {
            o.push(format!("<dt>{label}</dt><dd>{}</dd>", esc(&v)));
        }
    }
    o.push("</dl>".into());
    if !reasons.is_empty() {
        let head = if verdict == "killed" { "Why it was killed" } else { "What's missing" };
        let items: String = reasons.iter().map(|r| format!("<li>{}</li>", esc(r))).collect();
        o.push(format!(r#"<p><strong>{head}</strong></p><ul class="why">{items}</ul>"#));
    }
    if let Some(cr) = card.as_ref().and_then(|c| c.critique.as_ref())
        && !cr.objection.is_empty()
    {
        o.push(format!("<p><strong>Critic:</strong> {}</p>", esc(&cr.objection)));
    }
    if plan_slug == Some(idea.slug.as_str()) {
        o.push(r##"<p><a href="#plan">See the 7-day test plan ↓</a></p>"##.into());
    }
    if let (Some(card), Some(result)) = (&card, &result) {
        let mut rows = String::new();
        for c in CRITERIA {
            let Some(item) = card.scores.get(c.key) else { continue };
            let _ = write!(
                rows,
                "<tr><td>{}</td><td>{}/5</td><td>{}/{}</td><td>{}</td><td>{}</td></tr>",
                esc(c.label),
                item.score,
                fmt_score(result.points.get(c.key).copied().unwrap_or(0.0)),
                c.weight,
                evidence_cell(item, evidence),
                esc(&item.reason)
            );
        }
        o.push(format!(
            r#"<details><summary>Score card</summary><div class="scroll"><table><tr><th>Criterion</th><th>Score</th><th>Points</th><th>Evidence</th><th>Reason</th></tr>{rows}</table></div></details>"#
        ));
    }
    let own: Vec<&Evidence> = evidence.values().filter(|e| e.slug == idea.slug && e.run_id == idea.run_id).collect();
    if !own.is_empty() {
        let items: String = own
            .iter()
            .map(|e| {
                format!(
                    r#"<tr><td>E{}</td><td>{}</td><td>{}<br><span class="muted">{}</span></td></tr>"#,
                    e.id,
                    esc(&e.source),
                    link(&e.url, &e.title),
                    esc(&cut(&e.snippet, 260))
                )
            })
            .collect();
        o.push(format!(
            r#"<details><summary>Evidence ({})</summary><div class="scroll"><table><tr><th>Id</th><th>Source</th><th>Result</th></tr>{items}</table></div></details>"#,
            own.len()
        ));
    }
    o.push("</article>".into());
    o.join("\n")
}

fn plan_html(idea: &IdeaRow, plan: &Value) -> String {
    let days: String = plan["days"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| {
            let out = txt(d, "output");
            let out = if out.is_empty() { String::new() } else { format!(r#"<br><span class="muted">→ {}</span>"#, esc(&out)) };
            format!("<li><b>Day {}</b><span>{}{out}</span></li>", esc(&txt(d, "day")), esc(&txt(d, "task")))
        })
        .collect();
    let mut p =
        vec![r#"<section class="card next" id="plan">"#.to_string(), format!("<h3>Cheapest 7-day test: {}</h3>", esc(&title(idea)))];
    if plan["for_parked_idea"] == true {
        p.push(r#"<p class="muted">No idea is alive yet, so this tests the best parked idea to get the evidence it lacks.</p>"#.into());
    }
    p.push("<dl>".into());
    for (label, key) in
        [("Assumption", "central_assumption"), ("Decision rule", "decision_rule"), ("Budget", "budget"), ("Stop if", "stop_if")]
    {
        p.push(format!("<dt>{label}</dt><dd>{}</dd>", esc(&txt(plan, key))));
    }
    p.push("</dl>".into());
    p.push(format!(r#"<ol class="days">{days}</ol>"#));
    let qs = strings(plan, "interview_questions");
    if !qs.is_empty() {
        let items: String = qs.iter().map(|q| format!("<li>{}</li>", esc(q))).collect();
        p.push(format!("<details><summary>Interview questions</summary><ul>{items}</ul></details>"));
    }
    let post = txt(plan, "community_post");
    if !post.is_empty() {
        p.push(format!(
            r#"<details><summary>Draft post (you post it yourself)</summary><p style="white-space:pre-wrap">{}</p></details>"#,
            esc(&post)
        ));
    }
    let warns = strings(plan, "guardrail_warnings");
    if !warns.is_empty() {
        p.push(format!("<p><strong>Removed by the guardrail:</strong> {}</p>", esc(&warns.join("; "))));
    }
    p.push("</section>".into());
    p.join("\n")
}

pub fn build_dashboard(ledger: &Ledger, profile_text: &str) -> Result<String, RunError> {
    let ideas = ledger.ideas(None)?;
    let runs = ledger.runs()?;
    let latest = runs.first();
    let evidence = all_evidence(ledger, &ideas)?;
    let plan = latest_plan(ledger, &ideas)?;
    let plan_slug = plan.as_ref().map(|(p, _)| txt(p, "slug"));
    let count = |v: &str| ideas.iter().filter(|i| i.verdict == v).count();

    let mut b = vec![
        "<main>".to_string(),
        "<h1>ideaforge</h1>".into(),
        r#"<p class="muted">Ideas are guilty until proven innocent. Every score cites evidence or is marked a guess.</p>"#.into(),
    ];
    if !profile_text.is_empty() {
        let items: String = profile_text.split(" · ").map(|p| format!("<li>{}</li>", esc(p))).collect();
        b.push(format!(r#"<details><summary>Founder profile</summary><ul class="muted">{items}</ul></details>"#));
    }
    b.push(r#"<nav class="chips" aria-label="Jump to">"#.into());
    for v in VERDICTS {
        b.push(format!(r##"<a class="chip" href="#{v}"><span class="badge {v}">{}</span><b>{}</b></a>"##, v.to_uppercase(), count(v)));
    }
    if plan.is_some() {
        b.push(r##"<a class="chip" href="#plan">Next step: 7-day test</a>"##.into());
    }
    b.push("</nav>".into());

    if let Some(r) = latest {
        let seed = if r.seed.is_empty() { String::new() } else { format!(": {}", esc(&r.seed)) };
        b.push(format!(
            r#"<p class="muted">Latest run <b>{}</b>: {}{seed} · status {} · {} LLM calls · {} web searches · {}/{}</p>"#,
            esc(&r.id),
            esc(&r.mode),
            esc(&r.status),
            r.llm_calls,
            r.searches,
            esc(&r.backend),
            esc(&r.model)
        ));
        if r.status != "done" && !r.note.is_empty() {
            b.push(format!(r#"<p class="card"><strong>Run not finished:</strong> {}</p>"#, esc(&r.note)));
        }
    }

    if let Some((p, Some(idea))) = &plan {
        b.push("<h2>Next step</h2>".into());
        b.push(plan_html(idea, p));
    }

    for v in VERDICTS {
        let mut group: Vec<&IdeaRow> = ideas.iter().filter(|i| i.verdict == *v).collect();
        group.sort_by(|a, b| b.score.unwrap_or(0.0).total_cmp(&a.score.unwrap_or(0.0)));
        b.push(format!(r#"<h2 id="{v}">{} ({})</h2>"#, verdict_text(v), group.len()));
        if group.is_empty() {
            b.push(r#"<p class="empty">None.</p>"#.into());
        }
        for idea in group {
            b.push(idea_card(idea, &evidence, plan_slug.as_deref()));
        }
    }

    if let Some(r) = latest {
        let sources = ledger.checkpoint(&r.id, "~sources")?.unwrap_or(Value::Null);
        let sources = sources.as_array().cloned().unwrap_or_default();
        if !sources.is_empty() {
            let rows: String = sources
                .iter()
                .map(|s| {
                    format!(
                        "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                        esc(&txt(s, "source")),
                        esc(&txt(s, "status")),
                        txt(s, "ok"),
                        txt(s, "cached"),
                        txt(s, "failed"),
                        txt(s, "results")
                    )
                })
                .collect();
            b.push(format!(
                r#"<h2 id="sources">Search sources (latest run)</h2><div class="scroll"><table><tr><th>Source</th><th>Status</th><th>Live</th><th>Cached</th><th>Failed</th><th>Results</th></tr>{rows}</table></div>"#
            ));
        }
        let warns: Vec<_> = ledger.events(&r.id)?.into_iter().filter(|e| e.level == "warn" || e.level == "error").collect();
        if !warns.is_empty() {
            let items: String = warns.iter().take(50).map(|w| format!("<li>{}</li>", esc(&w.message))).collect();
            b.push(format!("<details><summary>Warnings ({})</summary><ul>{items}</ul></details>", warns.len()));
        }
    }

    if !runs.is_empty() {
        let rows: String = runs
            .iter()
            .take(30)
            .map(|r| {
                format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    esc(&r.id),
                    esc(&r.mode),
                    esc(&cut(&r.seed, 60)),
                    esc(&r.status),
                    r.llm_calls,
                    r.searches
                )
            })
            .collect();
        b.push(format!(
            r#"<h2>Run history</h2><div class="scroll"><table><tr><th>Run</th><th>Mode</th><th>Input</th><th>Status</th><th>LLM calls</th><th>Searches</th></tr>{rows}</table></div>"#
        ));
    }

    b.push(format!(
        "<footer>Generated {} by ideaforge {VERSION}. ideaforge never sends messages and never collects contact details; it only drafts questions and posts for you to send by hand.</footer></main>",
        esc(&now())
    ));
    Ok(format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>ideaforge dashboard</title><style>{CSS}</style></head><body>{}</body></html>"#,
        b.join("\n")
    ))
}

/// Write dashboard.html, briefs/<slug>.md for alive ideas and plan-<slug>.md.
pub fn write_outputs(ledger: &Ledger, out_dir: &Path, profile_text: &str) -> Result<BTreeMap<String, PathBuf>, RunError> {
    fs::create_dir_all(out_dir)?;
    let mut written = BTreeMap::new();
    let dash = out_dir.join("dashboard.html");
    fs::write(&dash, build_dashboard(ledger, profile_text)?)?;
    written.insert("dashboard".to_string(), dash);
    let ideas = ledger.ideas(None)?;
    let evidence = all_evidence(ledger, &ideas)?;
    for idea in &ideas {
        if idea.verdict != "alive" {
            continue;
        }
        if let (Some(card), Some(result)) = scored(idea) {
            let dir = out_dir.join("briefs");
            fs::create_dir_all(&dir)?;
            let path = dir.join(format!("{}.md", idea.slug));
            fs::write(&path, brief_markdown(idea, &card, &result, &evidence))?;
            written.insert(format!("brief:{}", idea.slug), path);
        }
    }
    if let Some((plan, Some(idea))) = latest_plan(ledger, &ideas)? {
        let path = out_dir.join(format!("plan-{}.md", idea.slug));
        fs::write(&path, plan_markdown(&idea, &plan))?;
        written.insert("plan".to_string(), path);
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn escapes_html() {
        assert_eq!(esc(r#"<a href="x">&'"#), "&lt;a href=&quot;x&quot;&gt;&amp;&#x27;");
        assert_eq!(link("javascript:alert(1)", "x"), "x");
        assert!(link("https://e.example", "x").starts_with("<a href"));
    }

    #[test]
    fn dashboard_escapes_model_text_and_shows_empty_groups() {
        let l = Ledger::in_memory();
        l.create_run("r", "dig", "p", "s", "fake", "fake").unwrap();
        l.upsert_idea("r", &json!({"slug": "x", "title": "<script>alert(1)</script>"}), "parked", Some(0.0)).unwrap();
        let html = build_dashboard(&l, "").unwrap();
        assert!(!html.contains("<script>alert"));
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("None."));
        assert!(!html.contains("<script"));
    }
}
