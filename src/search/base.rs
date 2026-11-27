//! Shared pieces of the search layer: the result type, JSON-over-HTTP helper,
//! text cleaning and the privacy filter.

use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::SourceError;
use crate::http::Http;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub source: String,
    pub query: String,
    pub url: String,
    pub title: String,
    pub snippet: String,
}

/// Fetch JSON. 403/429 and CAPTCHA pages count as "blocked".
pub fn http_json(http: &dyn Http, method: &str, url: &str, headers: &[(&str, String)], body: Option<&str>) -> Result<Value, SourceError> {
    let mut all = vec![("Accept", "application/json".to_string())];
    all.extend(headers.iter().cloned());
    let resp = http.send(method, url, &all, body, 20).map_err(|e| SourceError::new(format!("network error: {e}")))?;
    if resp.status == 403 || resp.status == 429 {
        return Err(SourceError::blocked(format!("HTTP {}", resp.status)));
    }
    if !(200..300).contains(&resp.status) {
        return Err(SourceError::new(format!("HTTP {}", resp.status)));
    }
    let trimmed = resp.body.trim_start();
    let head: String = resp.body.chars().take(2000).collect::<String>().to_lowercase();
    if head.contains("captcha") && !trimmed.starts_with(['{', '[']) {
        return Err(SourceError::blocked("CAPTCHA page"));
    }
    serde_json::from_str(&resp.body).map_err(|_| SourceError::new("response was not JSON"))
}

pub fn query_string(params: &[(&str, String)]) -> String {
    params.iter().map(|(k, v)| format!("{k}={}", encode(v))).collect::<Vec<_>>().join("&")
}

/// Percent-encode a query value.
pub fn encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]+>").unwrap());
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s+").unwrap());

fn unescape(s: &str) -> String {
    s.replace("&quot;", "\"")
        .replace("&#x27;", "'")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&#x2F;", "/")
        .replace("&amp;", "&")
}

/// Strip tags, unescape entities, squeeze spaces and cut to `limit` characters.
pub fn clean(text: &str, limit: usize) -> String {
    let t = unescape(&TAG.replace_all(text, " "));
    let t = SPACE.replace_all(&t, " ").trim().to_string();
    if t.chars().count() > limit { t.chars().take(limit - 1).collect::<String>() + "…" } else { t }
}

// Guardrail: ideaforge never stores contact details, so it can't be used to
// build a cold-outreach list. Emails and phone numbers in evidence are masked.
static EMAIL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.-]+").unwrap());
static PHONE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\+?\d[\d ().-]{7,}\d").unwrap());
static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\d{4}-\d{2}-\d{2}$").unwrap());

fn word_char(c: Option<char>) -> bool {
    c.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-')
}

pub fn redact(text: &str) -> String {
    let text = EMAIL.replace_all(text, "[email removed]").into_owned();
    let mut out = String::new();
    let mut last = 0;
    for m in PHONE.find_iter(&text) {
        let before = text[..m.start()].chars().next_back();
        let after = text[m.end()..].chars().next();
        let value = m.as_str();
        let digits = value.chars().filter(char::is_ascii_digit).count();
        if word_char(before) || word_char(after) || DATE.is_match(value.trim()) || digits < 9 {
            continue;
        }
        out.push_str(&text[last..m.start()]);
        out.push_str("[phone removed]");
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

static WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\w{3,}").unwrap());
const STOP: &[&str] = &["the", "and", "for", "with", "that", "this", "from", "how", "what", "are", "you", "your"];

/// Lower-cased words of 3+ letters, minus a few stop words.
pub fn terms(text: &str) -> BTreeSet<String> {
    WORD.find_iter(text).map(|m| m.as_str().to_lowercase()).filter(|w| !STOP.contains(&w.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{FnHttp, Response};

    #[test]
    fn redacts_contacts_but_not_dates_or_prices() {
        let r = redact("Call +82 10-1234-5678 or mail jo@shop.example on 2026-04-01");
        assert!(r.contains("[phone removed]") && !r.contains("1234"));
        assert!(r.contains("[email removed]") && r.contains("2026-04-01"));
        assert_eq!(redact("costs 79 EUR since 2019, 1-2 hours"), "costs 79 EUR since 2019, 1-2 hours");
    }

    #[test]
    fn clean_strips_tags_and_cuts() {
        assert_eq!(clean("<p>a &amp; b</p>\n\n c", 100), "a & b c");
        assert_eq!(clean("abcdef", 4), "abc…");
    }

    #[test]
    fn blocked_and_captcha_are_flagged() {
        let h429 = FnHttp(|_: &str, _: &str, _: &[(&str, String)], _: Option<&str>| Ok(Response { status: 429, body: String::new() }));
        assert!(http_json(&h429, "GET", "u", &[], None).unwrap_err().blocked);
        let cap = FnHttp(|_: &str, _: &str, _: &[(&str, String)], _: Option<&str>| {
            Ok(Response { status: 200, body: "<html>captcha</html>".into() })
        });
        assert!(http_json(&cap, "GET", "u", &[], None).unwrap_err().blocked);
        let down = FnHttp(|_: &str, _: &str, _: &[(&str, String)], _: Option<&str>| Err("dns".to_string()));
        assert!(!http_json(&down, "GET", "u", &[], None).unwrap_err().blocked);
    }

    #[test]
    fn encodes_queries() {
        assert_eq!(query_string(&[("q", "a b&c".into()), ("n", "5".into())]), "q=a+b%26c&n=5");
    }

    #[test]
    fn terms_skip_short_and_stop_words() {
        let t = terms("How to fix the bike repair queue");
        assert!(t.contains("bike") && t.contains("repair") && !t.contains("the") && !t.contains("to"));
    }
}
