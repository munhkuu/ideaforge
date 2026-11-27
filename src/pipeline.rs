//! The run pipeline: signals -> generate -> research -> score -> critique -> plan.
//!
//! Every finished unit of work is saved as a checkpoint in the ledger. If a
//! run stops (usage limit, network, Ctrl-C, a crash), `resume` skips
//! everything that already has a checkpoint and carries on from there.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::config::Settings;
use crate::errors::{LlmError, RunError};
use crate::guardrail::clean_plan;
use crate::ledger::{Evidence, Ledger};
use crate::llm::{Llm, Retry, call_json};
use crate::profile::{Profile, load_profile};
use crate::prompts;
use crate::scoring::{self, Card, ScoreResult, fmt_score};
use crate::search::SearchHub;

pub const MODES: &[&str] = &["invent", "dig", "validate"];
pub const SIGNALS_SLUG: &str = "_signals";

/// Why a step stopped.
#[derive(Debug)]
pub enum StepError {
    Llm(LlmError),
    Limit(String),
    Run(RunError),
}

impl From<LlmError> for StepError {
    fn from(e: LlmError) -> Self {
        StepError::Llm(e)
    }
}

impl From<RunError> for StepError {
    fn from(e: RunError) -> Self {
        StepError::Run(e)
    }
}

impl From<serde_json::Error> for StepError {
    fn from(e: serde_json::Error) -> Self {
        StepError::Run(e.into())
    }
}

static NON_SLUG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^a-z0-9]+").unwrap());

pub fn slugify(text: &str) -> String {
    let s = NON_SLUG.replace_all(&text.to_lowercase(), "-").trim_matches('-').to_string();
    let s: String = s.chars().take(48).collect();
    let s = s.trim_matches('-').to_string();
    if s.is_empty() { "idea".into() } else { s }
}

pub fn new_run_id(mode: &str) -> String {
    format!("{}Z-{mode}", chrono::Utc::now().format("%Y%m%dT%H%M%S%.3f").to_string().replace('.', ""))
}

fn field(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Clean the model's idea list: titles required, unique slugs, at most `max`.
pub fn validate_ideas(data: &Value, max: usize) -> Result<Vec<Value>, String> {
    let items = data.get("ideas").unwrap_or(data).as_array().filter(|a| !a.is_empty()).ok_or("expected a non-empty 'ideas' list")?;
    let mut out = vec![];
    let mut seen = HashSet::new();
    for raw in items {
        let title = field(raw, "title");
        if !raw.is_object() || title.is_empty() {
            continue;
        }
        let given = field(raw, "slug");
        let base = slugify(if given.is_empty() { &title } else { &given });
        let (mut slug, mut n) = (base.clone(), 2);
        while seen.contains(&slug) || slug == SIGNALS_SLUG {
            slug = format!("{base}-{n}");
            n += 1;
        }
        seen.insert(slug.clone());
        let mut queries: Vec<String> =
            raw["queries"].as_array().into_iter().flatten().map(|q| field(&json!({"q": q}), "q")).filter(|q| !q.is_empty()).collect();
        if queries.is_empty() {
            let problem = field(raw, "problem");
            queries = vec![title.clone(), if problem.is_empty() { title.clone() } else { problem }];
        }
        out.push(json!({
            "slug": slug, "title": title, "pitch": field(raw, "pitch"), "buyer": field(raw, "buyer"),
            "problem": field(raw, "problem"), "offer": field(raw, "offer"), "price_guess": field(raw, "price_guess"),
            "queries": queries,
        }));
        if out.len() >= max {
            break;
        }
    }
    if out.is_empty() {
        return Err("no usable ideas in reply".into());
    }
    Ok(out)
}

pub fn validate_plan(data: &Value) -> Result<Value, String> {
    match data.get("days").and_then(Value::as_array) {
        Some(d) if !d.is_empty() => Ok(data.clone()),
        _ => Err("plan needs a 'days' list".into()),
    }
}

pub struct Lab<'a> {
    pub home: PathBuf,
    pub settings: Settings,
    pub llm: Box<dyn Llm + 'a>,
    pub hub: SearchHub<'a>,
    pub ledger: Ledger,
    pub sleep: Box<dyn Fn(f64) + 'a>,
    pub say: Box<dyn Fn(&str) + 'a>,
    run_id: String,
}

impl<'a> Lab<'a> {
    pub fn new(home: PathBuf, settings: Settings, llm: Box<dyn Llm + 'a>, hub: SearchHub<'a>, ledger: Ledger) -> Lab<'a> {
        Lab {
            home,
            settings,
            llm,
            hub,
            ledger,
            sleep: Box::new(crate::search::real_sleep),
            say: Box::new(|m| println!("{m}")),
            run_id: String::new(),
        }
    }

    // public API ---------------------------------------------------------
    pub fn start(&mut self, mode: &str, profile: &Profile, seed: &str, run_id: Option<&str>) -> Result<String, RunError> {
        if !MODES.contains(&mode) {
            return Err(RunError::Invalid(format!("mode must be one of {}", MODES.join(", "))));
        }
        let mut seed = seed.trim().to_string();
        if mode == "dig" && seed.is_empty() && !profile.wants_surprise() {
            seed = profile.niche.clone();
        }
        if (mode == "dig" || mode == "validate") && seed.is_empty() {
            return Err(RunError::Invalid(format!("'{mode}' needs text: the niche to dig or the idea to validate")));
        }
        let id = run_id.map(String::from).unwrap_or_else(|| new_run_id(mode));
        self.ledger.create_run(&id, mode, &profile.name, &seed, self.llm.name(), self.llm.model())?;
        (self.say)(&format!("Run {id} started ({mode})."));
        self.execute(&id, profile)
    }

    pub fn resume(&mut self, run_id: Option<&str>) -> Result<String, RunError> {
        let run = match run_id {
            Some(id) => self.ledger.get_run(id)?.ok_or_else(|| RunError::Invalid(format!("no run {id}")))?,
            None => self.ledger.latest_unfinished()?.ok_or_else(|| RunError::Invalid("nothing to resume".into()))?,
        };
        if run.status == "done" {
            (self.say)(&format!("Run {} already finished.", run.id));
            return Ok(run.id);
        }
        let profile = load_profile(&self.home, &run.profile)?;
        self.ledger.set_status(&run.id, "running", "")?;
        let done = self.ledger.checkpoints(&run.id)?.len();
        (self.say)(&format!("Resuming run {} (done so far: {done} steps).", run.id));
        self.execute(&run.id, &profile)
    }

    // internals ----------------------------------------------------------
    fn execute(&mut self, run_id: &str, profile: &Profile) -> Result<String, RunError> {
        self.run_id = run_id.to_string();
        let outcome = self.pipeline(profile);
        let (status, note) = match outcome {
            Ok(()) => {
                self.save_sources()?;
                self.ledger.set_status(run_id, "done", "")?;
                (self.say)(&format!("Run {run_id} done."));
                return Ok(run_id.to_string());
            }
            Err(StepError::Run(e)) => return Err(e),
            Err(StepError::Llm(LlmError::UsageLimit(m))) => ("paused", format!("usage limit: {m}. Run `ideaforge resume {run_id}` later.")),
            Err(StepError::Limit(m)) => ("paused", format!("{m}. Raise the limit in config.json and resume.")),
            Err(StepError::Llm(e)) => ("failed", format!("{e}. Fix it, then `ideaforge resume {run_id}`.")),
        };
        self.save_sources()?;
        self.ledger.set_status(run_id, status, &note)?;
        self.ledger.log(run_id, if status == "failed" { "error" } else { "warn" }, &note)?;
        (self.say)(&note);
        Err(RunError::Paused { run_id: run_id.into(), reason: note })
    }

    fn ask<T>(&self, prompt: &str, validate: &dyn Fn(&Value) -> Result<T, String>) -> Result<T, StepError> {
        let retry = Retry { retries: self.settings.retries, backoff: self.settings.backoff_seconds, sleep: &*self.sleep };
        let max = self.settings.limits.max_llm_calls;
        let mut count = || -> Result<(), StepError> {
            let used = self.ledger.bump(&self.run_id, "llm_calls")?;
            if used > max {
                return Err(StepError::Limit(format!("LLM call limit ({max}) reached")));
            }
            Ok(())
        };
        call_json(&*self.llm, prompts::SYSTEM, prompt, validate, &retry, &mut count)
    }

    /// Run `work` once per run; later calls (and resumes) return the saved result.
    fn step(&mut self, key: &str, work: impl FnOnce(&mut Self) -> Result<Value, StepError>) -> Result<Value, StepError> {
        if let Some(saved) = self.ledger.checkpoint(&self.run_id, key)? {
            return Ok(saved);
        }
        let out = work(self)?;
        self.ledger.save_checkpoint(&self.run_id, key, &out)?;
        Ok(out)
    }

    fn save_sources(&self) -> Result<(), RunError> {
        self.ledger.save_checkpoint(&self.run_id, "~sources", &serde_json::to_value(self.hub.report())?)
    }

    fn research(&mut self, slug: &str, queries: &[String]) -> Result<Vec<i64>, StepError> {
        let mut ids = vec![];
        let n = self.settings.limits.results_per_query;
        for query in queries.iter().take(self.settings.limits.queries_per_idea) {
            let run = self.ledger.get_run(&self.run_id)?.ok_or_else(|| RunError::Io("run vanished".into()))?;
            if run.searches >= self.settings.limits.max_searches {
                self.ledger.log(&self.run_id, "warn", &format!("search limit reached; skipped '{query}'"))?;
                continue;
            }
            let before = self.hub.failures.len();
            let ledger = &self.ledger;
            let run_id = self.run_id.clone();
            let results = self.hub.search(query, n, &mut || {
                let _ = ledger.bump(&run_id, "searches");
            });
            for r in results {
                ids.push(self.ledger.add_evidence(&self.run_id, slug, &r.source, &r.query, &r.url, &r.title, &r.snippet)?);
            }
            for f in &self.hub.failures[before..] {
                self.ledger.log(&self.run_id, "warn", &format!("source {} failed on '{}': {}", f.source, f.query, f.error))?;
            }
        }
        self.save_sources()?;
        ids.sort();
        ids.dedup();
        Ok(ids)
    }

    fn evidence_for(&self, ids: &Value) -> Result<(Vec<Evidence>, HashSet<i64>), StepError> {
        let ids: Vec<i64> = serde_json::from_value(ids.clone())?;
        Ok((self.ledger.evidence_by_id(&ids)?, ids.into_iter().collect()))
    }

    fn pipeline(&mut self, profile: &Profile) -> Result<(), StepError> {
        let run = self.ledger.get_run(&self.run_id)?.ok_or_else(|| RunError::Io("run vanished".into()))?;
        let (mode, seed, run_id) = (run.mode.clone(), run.seed.clone(), run.id.clone());

        // 1. signals: a few searches to ground idea generation
        let signal_ids = self.step("signals", |lab| {
            if mode == "validate" {
                return Ok(json!([]));
            }
            let mut topic = if mode == "dig" {
                seed.clone()
            } else if profile.wants_surprise() {
                String::new()
            } else {
                profile.niche.clone()
            };
            if topic.is_empty() {
                topic = profile.skills.iter().take(2).cloned().collect::<Vec<_>>().join(" ");
            }
            if topic.is_empty() {
                topic = "small business".into();
            }
            let place = if profile.city.is_empty() { &profile.country } else { &profile.city };
            let queries = vec![format!("{topic} problem"), format!("{topic} {place}").trim().to_string()];
            Ok(json!(lab.research(SIGNALS_SLUG, &queries)?))
        })?;
        let (signals, _) = self.evidence_for(&signal_ids)?;

        // 2. generate candidate ideas
        let max_ideas = if mode == "validate" { 1 } else { self.settings.limits.max_ideas };
        let ideas = self.step("generate", |lab| {
            let prompt = prompts::generate(profile, &mode, &seed, max_ideas, &signals);
            Ok(json!(lab.ask(&prompt, &|d| validate_ideas(d, max_ideas))?))
        })?;
        let ideas: Vec<Value> = serde_json::from_value(ideas)?;
        let existing: HashSet<String> = self.ledger.ideas(Some(&run_id))?.into_iter().map(|i| i.slug).collect();
        for idea in &ideas {
            if !existing.contains(idea["slug"].as_str().unwrap_or("")) {
                self.ledger.upsert_idea(&run_id, idea, "pending", None)?;
            }
        }
        let titles: Vec<&str> = ideas.iter().filter_map(|i| i["title"].as_str()).collect();
        (self.say)(&format!("{} idea(s): {}", ideas.len(), titles.join(", ")));

        // 3-5. research, score, critique each idea
        for idea in &ideas {
            let slug = idea["slug"].as_str().unwrap_or("").to_string();
            let queries: Vec<String> = serde_json::from_value(idea["queries"].clone()).unwrap_or_default();
            let ev_ids = self.step(&format!("research:{slug}"), |lab| Ok(json!(lab.research(&slug, &queries)?)))?;
            let (evidence, known) = self.evidence_for(&ev_ids)?;
            let scored = (|| -> Result<Card, StepError> {
                let card = self.step(&format!("score:{slug}"), |lab| {
                    let prompt = prompts::score(profile, idea, &evidence);
                    Ok(serde_json::to_value(lab.ask(&prompt, &|d| scoring::normalise_card(d, &known))?)?)
                })?;
                let mut card: Card = serde_json::from_value(card)?;
                if scoring::score(&card).verdict != "killed" {
                    let attacked = self.step(&format!("critique:{slug}"), |lab| {
                        let prompt = prompts::critique(profile, idea, &card, &evidence);
                        Ok(serde_json::to_value(lab.ask(&prompt, &|d| scoring::apply_critique(&card, d, &known))?)?)
                    })?;
                    card = serde_json::from_value(attacked)?;
                }
                Ok(card)
            })();
            let card = match scored {
                Ok(c) => c,
                Err(StepError::Llm(LlmError::BadOutput(m))) => {
                    self.ledger.log(&run_id, "warn", &format!("{slug}: model output unusable ({m}); idea parked"))?;
                    let mut parked = idea.clone();
                    parked["card"] = Value::Null;
                    parked["result"] = json!({"verdict": "parked", "total": 0.0, "points": {}, "guesses": [],
                        "reasons": ["the model's answer could not be read"]});
                    self.ledger.upsert_idea(&run_id, &parked, "parked", Some(0.0))?;
                    continue;
                }
                Err(e) => return Err(e),
            };
            let result = scoring::score(&card);
            let mut done = idea.clone();
            done["card"] = serde_json::to_value(&card)?;
            done["result"] = serde_json::to_value(&result)?;
            self.ledger.upsert_idea(&run_id, &done, &result.verdict, Some(result.total))?;
            (self.say)(&format!("  {}: {} ({}/100)", idea["title"].as_str().unwrap_or(""), result.verdict, fmt_score(result.total)));
        }

        // 6. cheapest 7-day test for the top idea
        let rows: Vec<_> = self.ledger.ideas(Some(&run_id))?.into_iter().filter(|i| !i.data["card"].is_null()).collect();
        let best = |verdict: &str| {
            rows.iter().filter(|i| i.verdict == verdict).max_by(|a, b| a.score.unwrap_or(0.0).total_cmp(&b.score.unwrap_or(0.0))).cloned()
        };
        let alive = best("alive");
        let top = alive.clone().or_else(|| best("parked"));
        if let Some(top) = top {
            let for_parked = alive.is_none();
            self.step("plan", |lab| {
                let card: Card = serde_json::from_value(top.data["card"].clone())?;
                let result: ScoreResult = serde_json::from_value(top.data["result"].clone())?;
                let prompt = prompts::plan(profile, &top.data, &card, &result);
                let raw = lab.ask(&prompt, &validate_plan)?;
                let (mut plan, warnings) = clean_plan(&raw);
                plan["slug"] = json!(top.slug);
                plan["for_parked_idea"] = json!(for_parked);
                plan["guardrail_warnings"] = json!(warnings);
                Ok(plan)
            })?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::errors::SourceError;
    use crate::llm::{Answer, CallLog, FakeLlm, Script};
    use crate::profile::save_profile;
    use crate::search::sources::Source;
    use crate::search::testing::FakeSource;
    use std::collections::BTreeMap;

    fn profile() -> Profile {
        Profile {
            name: "test".into(),
            country: "Testland".into(),
            city: "Sample City".into(),
            niche: "dog groomers".into(),
            budget: "200 EUR".into(),
            hours_per_week: 5,
            skills: vec!["Rust".into()],
            languages: vec!["English".into()],
            constraints: vec!["no physical inventory".into()],
            notes: String::new(),
        }
    }

    fn idea() -> Value {
        json!({"slug": "groom-booking", "title": "Booking page for dog groomers", "pitch": "p", "buyer": "solo dog groomers",
               "problem": "no-shows", "offer": "booking page", "price_guess": "9 EUR", "queries": ["dog groomer no shows"]})
    }

    fn card(score: u8) -> Value {
        let s: serde_json::Map<String, Value> = scoring::CRITERIA
            .iter()
            .map(|c| (c.key.to_string(), json!({"score": score, "evidence": ["E1", "E2", "E3", "E4"], "reason": "r"})))
            .collect();
        json!({"kills": [], "scores": s})
    }

    fn plan() -> Value {
        let days: Vec<Value> = (1..=7).map(|d| json!({"day": d, "task": format!("task {d}"), "output": "o"})).collect();
        json!({"central_assumption": "a", "decision_rule": "3 of 10", "budget": "10 EUR", "days": days,
               "interview_questions": ["q1"], "community_post": "post", "stop_if": "s"})
    }

    fn script(extra: Vec<(&str, Answer)>) -> Script {
        let mut s: Script = [
            ("generate".to_string(), Answer::json(json!({"ideas": [idea()]}))),
            ("score".to_string(), Answer::json(card(4))),
            ("critique".to_string(), Answer::json(json!({"strongest_objection": "x"}))),
            ("plan".to_string(), Answer::json(plan())),
        ]
        .into_iter()
        .collect();
        for (k, v) in extra {
            s.insert(k.to_string(), v);
        }
        s
    }

    fn good_source() -> Box<dyn Source> {
        Box::new(FakeSource::ok("fakesearch", &[("https://e.example/1", "Groomers hate no-shows", "three a week")]))
    }

    fn lab(dir: &std::path::Path, s: Script, sources: Vec<Box<dyn Source>>) -> (Lab<'static>, CallLog) {
        save_profile(dir, &profile()).unwrap();
        let settings = Settings { backend: "fake".into(), sources: vec![], backoff_seconds: 0.0, retries: 1, ..Settings::default() };
        let mut hub = SearchHub::new(sources, dir.join("cache"), BTreeMap::new(), 14);
        hub.sleep = Box::new(|_| {});
        let fake = FakeLlm::new(s);
        let log = fake.call_log();
        let mut l = Lab::new(dir.to_path_buf(), settings, Box::new(fake), hub, Ledger::open(&dir.join("ledger.db")).unwrap());
        l.sleep = Box::new(|_| {});
        l.say = Box::new(|_| {});
        (l, log)
    }

    fn tasks(log: &CallLog) -> Vec<String> {
        log.borrow().iter().map(|c| c.0.clone()).collect()
    }

    #[test]
    fn dig_run_end_to_end() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, log) = lab(dir.path(), script(vec![]), vec![good_source()]);
        let id = l.start("dig", &profile(), "dog groomers", None).unwrap();
        assert_eq!(l.ledger.get_run(&id).unwrap().unwrap().status, "done");
        let ideas = l.ledger.ideas(Some(&id)).unwrap();
        assert_eq!(ideas[0].verdict, "alive");
        assert_eq!(ideas[0].score, Some(80.0));
        assert_eq!(l.ledger.checkpoint(&id, "plan").unwrap().unwrap()["slug"], "groom-booking");
        assert_eq!(tasks(&log), vec!["generate", "score", "critique", "plan"]);
    }

    #[test]
    fn validate_keeps_one_idea_and_skips_signals() {
        let dir = tempfile::tempdir().unwrap();
        let two = json!({"ideas": [idea(), {"slug": "other", "title": "Other"}]});
        let (mut l, _log) = lab(dir.path(), script(vec![("generate", Answer::json(two))]), vec![good_source()]);
        let id = l.start("validate", &profile(), "booking page for groomers", None).unwrap();
        assert_eq!(l.ledger.ideas(Some(&id)).unwrap().len(), 1);
        assert_eq!(l.ledger.checkpoint(&id, "signals").unwrap(), Some(json!([])));
    }

    #[test]
    fn dig_and_validate_need_text() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _log) = lab(dir.path(), script(vec![]), vec![]);
        assert!(matches!(l.start("validate", &profile(), "", None), Err(RunError::Invalid(_))));
        let p = Profile { niche: "surprise me".into(), ..profile() };
        assert!(matches!(l.start("dig", &p, "", None), Err(RunError::Invalid(_))));
        assert!(matches!(l.start("dream", &p, "x", None), Err(RunError::Invalid(_))));
    }

    #[test]
    fn usage_limit_pauses_and_resume_skips_finished_steps() {
        let dir = tempfile::tempdir().unwrap();
        let s = script(vec![(
            "score",
            Answer::seq(vec![Answer::err(LlmError::UsageLimit("usage limit reached".into())), Answer::json(card(4))]),
        )]);
        let (mut l, log) = lab(dir.path(), s, vec![good_source()]);
        let err = l.start("dig", &profile(), "dog groomers", Some("r1")).unwrap_err();
        assert!(matches!(err, RunError::Paused { ref run_id, .. } if run_id == "r1"));
        let run = l.ledger.get_run("r1").unwrap().unwrap();
        assert_eq!(run.status, "paused");
        assert!(run.note.contains("resume r1"));
        l.resume(None).unwrap();
        assert_eq!(l.ledger.get_run("r1").unwrap().unwrap().status, "done");
        let t = tasks(&log);
        assert_eq!(t.iter().filter(|x| *x == "generate").count(), 1);
        assert_eq!(t.iter().filter(|x| *x == "score").count(), 2);
    }

    #[test]
    fn network_failure_marks_failed_and_is_resumable() {
        let dir = tempfile::tempdir().unwrap();
        let down = || Answer::err(LlmError::Transient("down".into()));
        let s = script(vec![("generate", Answer::seq(vec![down(), down(), Answer::json(json!({"ideas": [idea()]}))]))]);
        let (mut l, _log) = lab(dir.path(), s, vec![good_source()]);
        assert!(l.start("dig", &profile(), "dog groomers", Some("r2")).is_err());
        assert_eq!(l.ledger.get_run("r2").unwrap().unwrap().status, "failed");
        l.resume(Some("r2")).unwrap();
        assert_eq!(l.ledger.get_run("r2").unwrap().unwrap().status, "done");
    }

    #[test]
    fn llm_call_limit_pauses() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _log) = lab(dir.path(), script(vec![]), vec![good_source()]);
        l.settings.limits.max_llm_calls = 2;
        assert!(l.start("dig", &profile(), "dog groomers", Some("r3")).is_err());
        assert!(l.ledger.get_run("r3").unwrap().unwrap().note.contains("limit"));
        l.settings.limits.max_llm_calls = 50;
        l.resume(Some("r3")).unwrap();
        assert_eq!(l.ledger.get_run("r3").unwrap().unwrap().status, "done");
    }

    #[test]
    fn search_limit_skips_queries_but_run_finishes() {
        let dir = tempfile::tempdir().unwrap();
        let (mut l, _log) = lab(dir.path(), script(vec![]), vec![good_source()]);
        l.settings.limits.max_searches = 1;
        let id = l.start("dig", &profile(), "dog groomers", None).unwrap();
        assert_eq!(l.ledger.get_run(&id).unwrap().unwrap().status, "done");
        assert!(l.ledger.events(&id).unwrap().iter().any(|e| e.message.contains("search limit")));
    }

    #[test]
    fn all_sources_blocked_still_scores_with_guesses() {
        let dir = tempfile::tempdir().unwrap();
        let blocked: Box<dyn Source> = Box::new(FakeSource::failing("fakesearch", SourceError::blocked("HTTP 403")));
        let (mut l, _log) = lab(dir.path(), script(vec![("score", Answer::json(card(5)))]), vec![blocked]);
        let id = l.start("dig", &profile(), "dog groomers", None).unwrap();
        let i = &l.ledger.ideas(Some(&id)).unwrap()[0];
        assert_eq!(i.verdict, "parked");
        assert_eq!(i.score, Some(50.0));
        let sources = l.ledger.checkpoint(&id, "~sources").unwrap().unwrap();
        assert!(sources[0]["status"].as_str().unwrap().starts_with("switched off"));
        assert_eq!(l.ledger.checkpoint(&id, "plan").unwrap().unwrap()["for_parked_idea"], true);
    }

    #[test]
    fn unreadable_score_parks_one_idea_only() {
        let dir = tempfile::tempdir().unwrap();
        let two = json!({"ideas": [idea(), {"slug": "good", "title": "Good"}]});
        let s = script(vec![
            ("generate", Answer::json(two)),
            ("score:groom-booking", Answer::text("not json")),
            ("score:good", Answer::json(card(4))),
        ]);
        let (mut l, _log) = lab(dir.path(), s, vec![good_source()]);
        let id = l.start("invent", &profile(), "", None).unwrap();
        let v: BTreeMap<String, String> = l.ledger.ideas(Some(&id)).unwrap().into_iter().map(|i| (i.slug, i.verdict)).collect();
        assert_eq!(v["groom-booking"], "parked");
        assert_eq!(v["good"], "alive");
    }

    #[test]
    fn killed_idea_skips_critic_and_no_plan_when_all_killed() {
        let dir = tempfile::tempdir().unwrap();
        let mut c = card(5);
        c["kills"] = json!([{"criterion": "breaks_constraint", "reason": "inventory", "evidence": ["PROFILE"]}]);
        let (mut l, log) = lab(dir.path(), script(vec![("score", Answer::json(c))]), vec![good_source()]);
        let id = l.start("dig", &profile(), "dog groomers", None).unwrap();
        assert_eq!(l.ledger.ideas(Some(&id)).unwrap()[0].verdict, "killed");
        assert!(!tasks(&log).contains(&"critique".to_string()));
        assert!(l.ledger.checkpoint(&id, "plan").unwrap().is_none());
    }

    #[test]
    fn guardrail_strips_cold_outreach_from_plan() {
        let dir = tempfile::tempdir().unwrap();
        let mut bad = plan();
        bad["days"][0]["task"] = json!("Scrape emails of every groomer and send a cold email");
        let (mut l, _log) = lab(dir.path(), script(vec![("plan", Answer::json(bad))]), vec![good_source()]);
        let id = l.start("dig", &profile(), "dog groomers", None).unwrap();
        let p = l.ledger.checkpoint(&id, "plan").unwrap().unwrap();
        assert!(p["days"][0]["task"].as_str().unwrap().starts_with("[Removed by ideaforge"));
        assert!(!p["guardrail_warnings"].as_array().unwrap().is_empty());
    }

    #[test]
    fn validate_ideas_cleans_and_dedupes() {
        let out = validate_ideas(&json!({"ideas": [{"title": "Same Thing"}, {"title": "Same Thing"}, {"nope": 1}]}), 5).unwrap();
        let slugs: Vec<&str> = out.iter().map(|i| i["slug"].as_str().unwrap()).collect();
        assert_eq!(slugs, vec!["same-thing", "same-thing-2"]);
        assert!(!out[0]["queries"].as_array().unwrap().is_empty());
        assert!(validate_ideas(&json!({"ideas": []}), 5).is_err());
    }

    #[test]
    fn slugify_works() {
        assert_eq!(slugify("Repair Status: Link!"), "repair-status-link");
        assert_eq!(slugify("***"), "idea");
    }
}
