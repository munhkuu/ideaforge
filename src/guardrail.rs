//! The outreach guardrail.
//!
//! ideaforge drafts interview questions and posts; it never sends anything and
//! never collects contact details. If a model suggests scraping, bought lists
//! or cold commercial messages anyway, that step is removed and the report says so.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

static FORBIDDEN: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    [
        (r"(?i)\bscrap\w*\b.{0,40}\b(e-?mails?|contacts?|leads?|phone|numbers?|profiles?)", "scraping contact details"),
        (r"(?i)\b(buy|purchase|rent)\w*\b.{0,20}\b(e-?mail|contact|lead)s?\s*lists?", "bought contact lists"),
        (r"(?i)\bcold[- ](e-?mails?|dms?|messages?|messaging|outreach|calls?|calling)", "cold outreach"),
        (r"(?i)\b(mass|bulk|blast)[- ]?(e-?mails?|dms?|messages?|sms)", "bulk messaging"),
        (r"(?i)\b(e-?mail|sms|dm)[- ]blast", "bulk messaging"),
        (r"(?i)\bharvest\w*\b.{0,30}\b(e-?mails?|contacts?|numbers?)", "harvesting contacts"),
    ]
    .into_iter()
    .map(|(p, l)| (Regex::new(p).unwrap(), l))
    .collect()
});

static NEGATION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(no|not|never|don't|do not|avoid|without|instead of)\b[^.;:!?]*$").unwrap());

/// Forbidden practices the text recommends. "No cold email" is not a violation.
pub fn violations(text: &str) -> Vec<String> {
    let mut found = BTreeSet::new();
    for (pattern, label) in FORBIDDEN.iter() {
        for m in pattern.find_iter(text) {
            let before: String = {
                let head = &text[..m.start()];
                let chars: Vec<char> = head.chars().collect();
                chars[chars.len().saturating_sub(30)..].iter().collect()
            };
            if !NEGATION.is_match(&before) {
                found.insert(label.to_string());
            }
        }
    }
    found.into_iter().collect()
}

fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// Remove forbidden steps from a 7-day plan. Returns (plan, warnings).
pub fn clean_plan(plan: &Value) -> (Value, Vec<String>) {
    let mut plan = plan.clone();
    let mut warnings = vec![];
    if let Some(days) = plan.get_mut("days").and_then(Value::as_array_mut) {
        for day in days.iter_mut() {
            let found = violations(&format!("{} {}", text(&day["task"]), text(&day["output"])));
            if !found.is_empty() {
                let n = day.get("day").map(text).unwrap_or_else(|| "?".into());
                warnings.push(format!("day {n}: removed a step suggesting {}", found.join(", ")));
                day["task"] = json!(format!(
                    "[Removed by ideaforge: this step suggested {}. Talk to people in your own network or in communities that allow it instead.]",
                    found.join(", ")
                ));
                day["output"] = json!("");
            }
        }
    }
    for key in ["community_post", "central_assumption", "decision_rule", "stop_if"] {
        let found = violations(&text(&plan[key]));
        if !found.is_empty() {
            warnings.push(format!("{key}: removed text suggesting {}", found.join(", ")));
            plan[key] = json!("[Removed by ideaforge guardrail.]");
        }
    }
    let questions: Vec<Value> = plan["interview_questions"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|q| {
            let bad = !violations(&text(q)).is_empty();
            if bad {
                warnings.push("removed an interview question that suggested outreach abuse".into());
            }
            !bad
        })
        .map(|q| json!(text(&q)))
        .collect();
    plan["interview_questions"] = json!(questions);
    (plan, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_and_ignores_negations() {
        assert_eq!(violations("Send a cold email to 200 shops"), vec!["cold outreach"]);
        assert_eq!(violations("scrape the emails from the directory"), vec!["scraping contact details"]);
        assert!(violations("Do not send cold emails; post in the forum instead").is_empty());
        assert_eq!(violations("buy an email list"), vec!["bought contact lists"]);
        assert!(violations("Talk to five owners you know").is_empty());
    }

    #[test]
    fn strips_bad_steps() {
        let plan = json!({
            "days": [{"day": 1, "task": "Scrape emails of every groomer and send a cold email", "output": "list"},
                     {"day": 2, "task": "Visit shops", "output": "notes"}],
            "community_post": "fine", "interview_questions": ["How often?", "Can we cold call you?"],
        });
        let (out, w) = clean_plan(&plan);
        assert!(out["days"][0]["task"].as_str().unwrap().starts_with("[Removed by ideaforge"));
        assert_eq!(out["days"][1]["task"], "Visit shops");
        assert_eq!(out["interview_questions"], json!(["How often?"]));
        assert_eq!(w.len(), 2);
    }
}
