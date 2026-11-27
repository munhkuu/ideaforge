//! Kill-first scoring. Pure functions, no I/O, fully unit-tested.
//!
//! An idea is checked against hard kill criteria first. Any confirmed kill ends
//! it. Survivors get a weighted score card. Every score must cite evidence; a
//! score without a citation is a guess and counts for half.
//!
//! Verdicts:
//!   killed  a kill criterion fired and was backed by evidence (or by the profile)
//!   alive   score >= ALIVE_AT, demand is backed by evidence, no open kill
//!   parked  everything else: maybe good, not proven

use std::collections::{BTreeMap, HashSet};
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ALIVE_AT: f64 = 60.0;
pub const GUESS_FACTOR: f64 = 0.5;
pub const PROFILE_REF: &str = "PROFILE";

pub struct Criterion {
    pub key: &'static str,
    pub label: &'static str,
    pub weight: u32,
    pub question: &'static str,
}

pub const CRITERIA: &[Criterion] = &[
    Criterion {
        key: "demand",
        label: "Demand evidence",
        weight: 25,
        question: "Do real people search for, ask about or complain about this problem, recently?",
    },
    Criterion {
        key: "pay",
        label: "Willingness to pay",
        weight: 20,
        question: "Is money already being spent on this problem (prices, paid tools, hired help)?",
    },
    Criterion {
        key: "competition",
        label: "Competition gap",
        weight: 15,
        question: "Do existing options leave a gap a newcomer can fill? 5 = clear gap, 0 = solved well.",
    },
    Criterion {
        key: "reach",
        label: "Reach",
        weight: 15,
        question: "Can the founder reach the first 10 buyers without paid ads or cold outreach?",
    },
    Criterion {
        key: "advantage",
        label: "Unfair advantage",
        weight: 15,
        question: "Do the founder's skills, languages or location give a real edge?",
    },
    Criterion {
        key: "fit",
        label: "Legal and constraint fit",
        weight: 10,
        question: "Does it fit the budget, the hours, the law and the founder's hard constraints?",
    },
];

pub struct KillSpec {
    pub key: &'static str,
    pub label: &'static str,
    /// True if the profile alone can prove this kill.
    pub profile_ok: bool,
}

pub const KILLS: &[KillSpec] = &[
    KillSpec { key: "no_buyer", label: "No clear buyer who would pay", profile_ok: false },
    KillSpec { key: "breaks_constraint", label: "Breaks one of the founder's hard constraints", profile_ok: true },
    KillSpec { key: "over_budget", label: "Needs more money or time than the founder has", profile_ok: true },
    KillSpec { key: "solved_free", label: "A free or bundled option already solves it well", profile_ok: false },
    KillSpec { key: "illegal", label: "Illegal, or needs a licence the founder can't get", profile_ok: false },
    KillSpec { key: "unreachable", label: "Buyers can only be reached with paid ads or cold outreach", profile_ok: false },
];

fn kill_spec(key: &str) -> Option<&'static KillSpec> {
    KILLS.iter().find(|k| k.key == key)
}

/// A citation: an evidence id, or the founder profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Ref {
    Id(i64),
    Tag(String),
}

impl Ref {
    pub fn profile() -> Ref {
        Ref::Tag(PROFILE_REF.into())
    }
    pub fn is_profile(&self) -> bool {
        matches!(self, Ref::Tag(t) if t == PROFILE_REF)
    }
    pub fn label(&self) -> String {
        match self {
            Ref::Id(i) => format!("E{i}"),
            Ref::Tag(t) => t.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreItem {
    pub score: u8,
    pub evidence: Vec<Ref>,
    pub guess: bool,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kill {
    pub criterion: String,
    pub label: String,
    pub reason: String,
    pub evidence: Vec<Ref>,
    pub confirmed: bool,
    pub by: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Critique {
    pub objection: String,
    pub changes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Card {
    pub scores: BTreeMap<String, ScoreItem>,
    pub kills: Vec<Kill>,
    pub rejected_refs: Vec<String>,
    pub critique: Option<Critique>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreResult {
    pub total: f64,
    pub points: BTreeMap<String, f64>,
    pub verdict: String,
    pub reasons: Vec<String>,
    pub guesses: Vec<String>,
}

static REF_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^E?(\d+)$").unwrap());

fn text_of(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Normalise citations. Returns (valid refs, rejected refs).
/// Valid refs are evidence ids that exist for this idea, or PROFILE.
pub fn parse_refs(raw: &Value, known: &HashSet<i64>) -> (Vec<Ref>, Vec<String>) {
    let items: Vec<&Value> = match raw {
        Value::Null => vec![],
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    let mut good = vec![];
    let mut bad = vec![];
    for item in items {
        let text = text_of(item);
        if text.eq_ignore_ascii_case(PROFILE_REF) {
            if !good.iter().any(Ref::is_profile) {
                good.push(Ref::profile());
            }
            continue;
        }
        match REF_RE.captures(&text).and_then(|c| c[1].parse::<i64>().ok()) {
            Some(id) if known.contains(&id) => {
                if !good.contains(&Ref::Id(id)) {
                    good.push(Ref::Id(id));
                }
            }
            _ if !text.is_empty() => bad.push(text),
            _ => {}
        }
    }
    (good, bad)
}

fn clamp(v: &Value) -> u8 {
    let n = match v {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.trim().parse::<f64>().ok(),
        _ => None,
    };
    n.map(|f| f.round().clamp(0.0, 5.0) as u8).unwrap_or(0)
}

fn make_kill(key: &str, reason: String, refs: Vec<Ref>, by: &str) -> Kill {
    let spec = kill_spec(key).expect("known kill key");
    let has_real = refs.iter().any(|r| !r.is_profile());
    let confirmed = has_real || (spec.profile_ok && refs.iter().any(Ref::is_profile));
    Kill { criterion: key.into(), label: spec.label.into(), reason, evidence: refs, confirmed, by: by.into() }
}

/// Validate a model's score card into ideaforge's shape.
pub fn normalise_card(raw: &Value, known: &HashSet<i64>) -> Result<Card, String> {
    let scores_raw = raw.get("scores").and_then(Value::as_object).ok_or("score card must be an object with a 'scores' object")?;
    let mut scores = BTreeMap::new();
    let mut rejected = vec![];
    for c in CRITERIA {
        let item = scores_raw.get(c.key).filter(|v| v.is_object());
        let (score, refs_raw, reason) = match item {
            Some(it) => (clamp(&it["score"]), it.get("evidence").cloned().unwrap_or(Value::Null), text_of(&it["reason"])),
            None => (0, Value::Null, "not scored by the model".to_string()),
        };
        let (mut refs, bad) = parse_refs(&refs_raw, known);
        if !matches!(c.key, "advantage" | "fit") {
            refs.retain(|r| !r.is_profile());
        }
        rejected.extend(bad);
        let guess = refs.is_empty();
        scores.insert(c.key.to_string(), ScoreItem { score, evidence: refs, guess, reason });
    }
    let mut kills = vec![];
    for item in raw.get("kills").and_then(Value::as_array).into_iter().flatten() {
        let Some(key) = item.get("criterion").and_then(Value::as_str) else { continue };
        if kill_spec(key).is_none() {
            continue;
        }
        let (refs, bad) = parse_refs(item.get("evidence").unwrap_or(&Value::Null), known);
        rejected.extend(bad);
        kills.push(make_kill(key, text_of(&item["reason"]), refs, "scorer"));
    }
    Ok(Card { scores, kills, rejected_refs: rejected, critique: None })
}

/// Apply the critic's attack. The critic may only lower scores or add a kill.
pub fn apply_critique(card: &Card, raw: &Value, known: &HashSet<i64>) -> Result<Card, String> {
    if !raw.is_object() {
        return Err("critique must be an object".into());
    }
    let mut card = card.clone();
    let mut changes = vec![];
    if let Some(adjust) = raw.get("adjust").and_then(Value::as_object) {
        for c in CRITERIA {
            let Some(item) = adjust.get(c.key).filter(|v| v.is_object()) else { continue };
            let new = clamp(&item["score"]);
            let entry = card.scores.get_mut(c.key).unwrap();
            if new < entry.score {
                changes.push(format!("{} {}->{}", c.key, entry.score, new));
                entry.score = new;
                entry.reason.push_str(&format!(" | Critic: {}", text_of(&item["reason"])));
            }
        }
    }
    if let Some(kill) = raw.get("kill").filter(|v| v.is_object())
        && let Some(key) = kill.get("criterion").and_then(Value::as_str)
        && kill_spec(key).is_some()
    {
        let (refs, _) = parse_refs(kill.get("evidence").unwrap_or(&Value::Null), known);
        card.kills.push(make_kill(key, text_of(&kill["reason"]), refs, "critic"));
    }
    card.critique = Some(Critique { objection: text_of(raw.get("strongest_objection").unwrap_or(&Value::Null)), changes });
    Ok(card)
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

/// Format a score the way people write it: 72, not 72.0.
pub fn fmt_score(x: f64) -> String {
    if x.fract() == 0.0 { format!("{x:.0}") } else { format!("{x:.1}") }
}

/// Total points and the verdict, with plain-language reasons.
pub fn score(card: &Card) -> ScoreResult {
    let mut points = BTreeMap::new();
    for c in CRITERIA {
        let item = &card.scores[c.key];
        let factor = if item.guess { GUESS_FACTOR } else { 1.0 };
        points.insert(c.key.to_string(), round1(c.weight as f64 * item.score as f64 / 5.0 * factor));
    }
    let total = round1(points.values().sum());
    let confirmed: Vec<&Kill> = card.kills.iter().filter(|k| k.confirmed).collect();
    let mut reasons = vec![];
    let verdict = if !confirmed.is_empty() {
        reasons = confirmed.iter().map(|k| format!("{}: {}", k.label, k.reason)).collect();
        "killed"
    } else {
        if total < ALIVE_AT {
            reasons.push(format!("score {} is below {}", fmt_score(total), fmt_score(ALIVE_AT)));
        }
        if card.scores["demand"].guess {
            reasons.push("demand is a guess: no cited evidence that people want this".into());
        }
        for k in card.kills.iter().filter(|k| !k.confirmed) {
            reasons.push(format!("possible kill, not yet backed by evidence: {} ({})", k.label, k.reason));
        }
        if reasons.is_empty() { "alive" } else { "parked" }
    };
    let guesses = CRITERIA.iter().filter(|c| card.scores[c.key].guess).map(|c| c.key.to_string()).collect();
    ScoreResult { total, points, verdict: verdict.into(), reasons, guesses }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn known() -> HashSet<i64> {
        [1, 2, 3].into_iter().collect()
    }

    fn card_with(score: u8, refs: Value, kills: Value) -> Card {
        let scores: serde_json::Map<String, Value> =
            CRITERIA.iter().map(|c| (c.key.to_string(), json!({"score": score, "evidence": refs, "reason": "r"}))).collect();
        normalise_card(&json!({"scores": scores, "kills": kills}), &known()).unwrap()
    }

    #[test]
    fn weights_sum_to_100() {
        assert_eq!(CRITERIA.iter().map(|c| c.weight).sum::<u32>(), 100);
    }

    #[test]
    fn fully_cited_strong_idea_is_alive() {
        let r = score(&card_with(4, json!(["E1"]), json!([])));
        assert_eq!(r.total, 80.0);
        assert_eq!(r.verdict, "alive");
        assert!(r.guesses.is_empty());
    }

    #[test]
    fn uncited_scores_are_guesses_at_half_weight() {
        let r = score(&card_with(5, json!([]), json!([])));
        assert_eq!(r.total, 50.0);
        assert_eq!(r.guesses.len(), 6);
        assert_eq!(r.verdict, "parked");
        assert!(r.reasons.iter().any(|x| x.contains("demand is a guess")));
    }

    #[test]
    fn unknown_evidence_ids_are_rejected() {
        let c = card_with(4, json!(["E99", "made-up"]), json!([]));
        assert_eq!(c.rejected_refs.iter().filter(|r| *r == "E99").count(), 6);
        assert!(c.scores["demand"].guess);
    }

    #[test]
    fn numeric_and_lowercase_refs_are_accepted() {
        let (good, bad) = parse_refs(&json!([2, "e3", "E2", "profile"]), &known());
        assert_eq!(good, vec![Ref::Id(2), Ref::Id(3), Ref::profile()]);
        assert!(bad.is_empty());
    }

    #[test]
    fn profile_ref_only_counts_for_advantage_and_fit() {
        let c = card_with(4, json!(["PROFILE"]), json!([]));
        assert!(!c.scores["advantage"].guess);
        assert!(!c.scores["fit"].guess);
        assert!(c.scores["demand"].guess);
    }

    #[test]
    fn cited_kill_kills_even_a_high_score() {
        let c = card_with(5, json!(["E1"]), json!([{"criterion": "solved_free", "reason": "free tool", "evidence": ["E2"]}]));
        let r = score(&c);
        assert_eq!(r.verdict, "killed");
        assert!(r.reasons[0].contains("free tool"));
    }

    #[test]
    fn uncited_kill_parks_instead_of_killing() {
        let c = card_with(5, json!(["E1"]), json!([{"criterion": "solved_free", "reason": "maybe", "evidence": []}]));
        let r = score(&c);
        assert_eq!(r.verdict, "parked");
        assert!(r.reasons.iter().any(|x| x.contains("not yet backed")));
    }

    #[test]
    fn profile_confirms_constraint_kills_only() {
        let c1 = card_with(5, json!(["E1"]), json!([{"criterion": "breaks_constraint", "reason": "inventory", "evidence": ["PROFILE"]}]));
        assert_eq!(score(&c1).verdict, "killed");
        let c2 = card_with(5, json!(["E1"]), json!([{"criterion": "no_buyer", "reason": "x", "evidence": ["PROFILE"]}]));
        assert_eq!(score(&c2).verdict, "parked");
    }

    #[test]
    fn unknown_kill_keys_are_ignored() {
        assert!(card_with(4, json!(["E1"]), json!([{"criterion": "vibes", "evidence": ["E1"]}])).kills.is_empty());
    }

    #[test]
    fn scores_are_clamped_and_missing_ones_filled() {
        let c = normalise_card(&json!({"scores": {"demand": {"score": 9, "evidence": ["E1"]}, "pay": {"score": "-3"}}}), &known()).unwrap();
        assert_eq!(c.scores["demand"].score, 5);
        assert_eq!(c.scores["pay"].score, 0);
        assert_eq!(c.scores["fit"].reason, "not scored by the model");
    }

    #[test]
    fn critic_can_only_lower_scores() {
        let c = card_with(3, json!(["E1"]), json!([]));
        let out = apply_critique(
            &c,
            &json!({"strongest_objection": "x",
            "adjust": {"demand": {"score": 1, "reason": "thin"}, "pay": {"score": 5, "reason": "up"}}}),
            &known(),
        )
        .unwrap();
        assert_eq!(out.scores["demand"].score, 1);
        assert_eq!(out.scores["pay"].score, 3);
        assert_eq!(out.critique.unwrap().changes, vec!["demand 3->1"]);
        assert_eq!(c.scores["demand"].score, 3);
    }

    #[test]
    fn critic_kill_needs_evidence() {
        let c = card_with(4, json!(["E1"]), json!([]));
        let k = apply_critique(&c, &json!({"kill": {"criterion": "unreachable", "reason": "r", "evidence": ["E3"]}}), &known()).unwrap();
        assert_eq!(score(&k).verdict, "killed");
        let p = apply_critique(&c, &json!({"kill": {"criterion": "unreachable", "reason": "r", "evidence": []}}), &known()).unwrap();
        assert_eq!(score(&p).verdict, "parked");
        assert!(apply_critique(&c, &json!([]), &known()).is_err());
    }

    #[test]
    fn card_needs_scores_object() {
        assert!(normalise_card(&json!({"scores": []}), &HashSet::new()).is_err());
    }

    #[test]
    fn fmt_score_drops_trailing_zero() {
        assert_eq!(fmt_score(72.0), "72");
        assert_eq!(fmt_score(45.5), "45.5");
    }
}
