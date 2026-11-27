//! The scripted offline demo. Everything here is made up.
//!
//! The fake model's answers cite evidence by looking up the ids that the
//! pipeline assigned to the pasted demo notes, so the citations are real links
//! into the demo ledger, not hard-coded numbers.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use crate::llm::{Answer, Script};

pub const PROFILE_JSON: &str = include_str!("../demo/profile.json");
pub const PASTE_FILES: &[(&str, &str)] = &[
    ("competitors.md", include_str!("../demo/paste/competitors.md")),
    ("forum-notes.md", include_str!("../demo/paste/forum-notes.md")),
    ("parts.md", include_str!("../demo/paste/parts.md")),
    ("used-bikes.md", include_str!("../demo/paste/used-bikes.md")),
];
pub const RUN_ID: &str = "20261127T000000Z-demo";
pub const DEFAULT_HOME: &str = "ideaforge-demo";

static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?m)^E(\d+) \[[^\]]+\] (.*)$").unwrap());

/// Evidence ids from the prompt whose line mentions any of `words`.
pub fn cite(prompt: &str, words: &[&str]) -> Vec<String> {
    LINE.captures_iter(prompt)
        .filter(|c| {
            let line = c[2].to_lowercase();
            words.iter().any(|w| line.contains(&w.to_lowercase()))
        })
        .map(|c| format!("E{}", &c[1]))
        .collect()
}

fn s(score: u8, evidence: Value, reason: &str) -> Value {
    json!({"score": score, "evidence": evidence, "reason": reason})
}

fn ideas() -> Value {
    json!({"ideas": [
        {
            "slug": "repair-status-link",
            "title": "Repair status link for small bike shops",
            "pitch": "Small repair shops send each customer a link that shows 'waiting for parts' or 'ready', so the phone stops ringing.",
            "buyer": "Owners of 1-3 person bike repair shops in Porto",
            "problem": "Customers phone again and again to ask if their bike is ready",
            "offer": "A web page per repair, updated with one tap by the mechanic",
            "price_guess": "8-12 EUR per month (guess)",
            "queries": ["bike repair shop customers calling is my bike ready", "bike repair shop software repair status price"],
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
    ]})
}

fn score_status(prompt: &str) -> Value {
    let calls = cite(prompt, &["phone calls", "customers calling", "ready"]);
    let pay = cite(prompt, &["pay 10", "79 EUR", "pricing"]);
    let gap = cite(prompt, &["Review of workshop tools"]);
    let first: Vec<&String> = calls.iter().take(1).collect();
    json!({"kills": [], "scores": {
        "demand": s(4, json!(calls), "Owners describe 1-2 hours a day of status calls."),
        "pay": s(3, json!(pay), "One mechanic names 10 EUR/month; full suites charge 79 EUR."),
        "competition": s(4, json!(gap), "Big tools target larger shops; small shops use paper and chat."),
        "reach": s(3, json!(first), "Owners gather in an open forum; the founder can visit shops in person."),
        "advantage": s(4, json!(["PROFILE"]), "Hobby mechanic who can build simple web apps, speaks Portuguese."),
        "fit": s(5, json!(["PROFILE"]), "No inventory, no ads, small enough for 6 hours a week."),
    }})
}

fn score_used(prompt: &str) -> Value {
    let asks = cite(prompt, &["How much should I ask"]);
    let free = cite(prompt, &["Free used bike price guide"]);
    json!({
        "kills": [{"criterion": "solved_free", "reason": "A free, ad-funded valuation site already covers most brands.", "evidence": free}],
        "scores": {
            "demand": s(4, json!(asks), "Many sellers ask what to charge."),
            "pay": s(1, json!([]), "No sign anyone pays for a valuation."),
            "competition": s(0, json!(free), "Free tool exists."),
            "reach": s(3, json!(asks), "Sellers ask in public classifieds Q&A."),
            "advantage": s(2, json!(["PROFILE"]), "Some bike knowledge, no data advantage."),
            "fit": s(4, json!(["PROFILE"]), "Fits budget and hours."),
        },
    })
}

fn score_parts(prompt: &str) -> Value {
    let wait = cite(prompt, &["Waiting 3 weeks"]);
    let supplier = cite(prompt, &["stock notifications"]);
    json!({
        "kills": [{"criterion": "solved_free", "reason": "The main supplier says it will add free alerts, but it is not live.", "evidence": []}],
        "scores": {
            "demand": s(3, json!(wait), "Mechanics complain about delays and check sites daily."),
            "pay": s(1, json!([]), "No price signal at all."),
            "competition": s(2, json!(supplier), "The biggest supplier plans the same feature for free."),
            "reach": s(3, json!(wait), "Mechanics' groups exist."),
            "advantage": s(3, json!(["PROFILE"]), "Can build a checker of public stock pages."),
            "fit": s(4, json!(["PROFILE"]), "Software only."),
        },
    })
}

fn score_ebike() -> Value {
    let scores: serde_json::Map<String, Value> = ["demand", "pay", "competition", "reach", "advantage", "fit"]
        .iter()
        .map(|c| (c.to_string(), s(1, json!([]), "Not scored further: killed.")))
        .collect();
    json!({
        "kills": [
            {"criterion": "breaks_constraint", "reason": "Needs a fleet of e-bikes: physical inventory.", "evidence": ["PROFILE"]},
            {"criterion": "over_budget", "reason": "One e-bike costs more than the 300 EUR budget.", "evidence": ["PROFILE"]},
        ],
        "scores": scores,
    })
}

fn plan() -> Value {
    json!({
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
    })
}

/// The fake model's answers for the demo run.
pub fn script() -> Script {
    let mut s = Script::new();
    s.insert("generate".into(), Answer::json(ideas()));
    s.insert("score:repair-status-link".into(), Answer::func(score_status));
    s.insert(
        "critique:repair-status-link".into(),
        Answer::json(json!({
            "strongest_objection": "Shops may just keep using WhatsApp for free; a status link must be faster than typing one message.",
            "adjust": {"pay": {"score": 3, "reason": "Only one person named a price."},
                       "reach": {"score": 2, "reason": "One forum is a thin channel; walking into shops is slow."}},
            "kill": null,
        })),
    );
    s.insert("score:used-bike-price-check".into(), Answer::func(score_used));
    s.insert("score:parts-restock-alerts".into(), Answer::func(score_parts));
    s.insert(
        "critique:parts-restock-alerts".into(),
        Answer::json(json!({
            "strongest_objection": "If the supplier ships free alerts this year, the product is dead on arrival.",
            "adjust": {"competition": {"score": 1, "reason": "A free built-in version is announced."}},
            "kill": null,
        })),
    );
    s.insert("score:e-bike-subscription".into(), Answer::json(score_ebike()));
    s.insert("plan".into(), Answer::json(plan()));
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cite_finds_ids_by_keyword() {
        let p = "EVIDENCE\nE3 [paste] Customers calling all day | u\n    x\nE7 [hn] Other | u\n";
        assert_eq!(cite(p, &["calling"]), vec!["E3"]);
        assert!(cite(p, &["nothing"]).is_empty());
    }

    #[test]
    fn demo_profile_is_valid_and_marked_made_up() {
        let p = crate::profile::Profile::from_value(serde_json::from_str(PROFILE_JSON).unwrap()).unwrap();
        assert!(p.notes.contains("Made-up"));
        assert!(PASTE_FILES.iter().all(|(_, t)| t.contains("MADE-UP DEMO DATA")));
    }
}
