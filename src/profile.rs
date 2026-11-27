//! The founder profile: who is looking for an idea, where, and under which limits.
//!
//! The profile replaces hard-coded market rules. Every prompt is built from
//! it, so the same lab works for a student in Busan and a retiree in Porto.

use std::fs;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::RunError;

pub const SURPRISE: &str = "surprise me";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub name: String,
    pub country: String,
    pub city: String,
    pub niche: String,
    pub budget: String,
    pub hours_per_week: u32,
    pub skills: Vec<String>,
    pub languages: Vec<String>,
    pub constraints: Vec<String>,
    pub notes: String,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            name: "default".into(),
            country: String::new(),
            city: String::new(),
            niche: SURPRISE.into(),
            budget: String::new(),
            hours_per_week: 5,
            skills: vec![],
            languages: vec![],
            constraints: vec![],
            notes: String::new(),
        }
    }
}

pub fn valid_name(name: &str) -> bool {
    Regex::new(r"^[a-z0-9][a-z0-9_-]{0,40}$").unwrap().is_match(name)
}

/// Split "a, b; c" into ["a", "b", "c"].
pub fn split_list(text: &str) -> Vec<String> {
    text.split([',', ';', '\n']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect()
}

impl Profile {
    pub fn wants_surprise(&self) -> bool {
        let n = self.niche.trim();
        n.is_empty() || n.eq_ignore_ascii_case(SURPRISE)
    }

    /// Build a profile from loose JSON: lists may also be given as "a, b" strings.
    pub fn from_value(mut v: Value) -> Result<Profile, RunError> {
        if let Value::Object(map) = &mut v {
            for key in ["skills", "languages", "constraints"] {
                if let Some(Value::String(s)) = map.get(key) {
                    let list = split_list(s);
                    map.insert(key.into(), serde_json::to_value(list)?);
                }
            }
            if let Some(Value::String(s)) = map.get("hours_per_week") {
                let n: u32 = s.trim().parse().map_err(|_| RunError::Invalid("hours_per_week must be a whole number".into()))?;
                map.insert("hours_per_week".into(), n.into());
            }
        }
        let p: Profile = serde_json::from_value(v).map_err(|e| RunError::Invalid(format!("bad profile: {e}")))?;
        p.check()?;
        Ok(p)
    }

    pub fn check(&self) -> Result<(), RunError> {
        if !valid_name(&self.name) {
            return Err(RunError::Invalid("profile name must be lowercase letters, digits, '-' or '_' (max 41 chars)".into()));
        }
        Ok(())
    }

    /// A compact, prompt-ready description of the founder.
    pub fn describe(&self) -> String {
        let place: Vec<&str> = [self.city.as_str(), self.country.as_str()].into_iter().filter(|s| !s.is_empty()).collect();
        let or = |s: String| if s.is_empty() { "not given".to_string() } else { s };
        let mut lines = vec![
            format!("Location (customers should be reachable here): {}", or(place.join(", "))),
            format!("Niche: {}", if self.wants_surprise() { "none, suggest one".to_string() } else { self.niche.clone() }),
            format!("Startup budget: {}", or(self.budget.clone())),
            format!("Time available: {} hours per week", self.hours_per_week),
            format!("Skills: {}", or(self.skills.join(", "))),
            format!("Languages: {}", or(self.languages.join(", "))),
            format!(
                "Hard constraints (breaking any one kills an idea): {}",
                if self.constraints.is_empty() { "none given".to_string() } else { self.constraints.join("; ") }
            ),
        ];
        if !self.notes.is_empty() {
            lines.push(format!("Other notes: {}", self.notes));
        }
        lines.join("\n")
    }
}

pub fn profile_path(home: &Path, name: &str) -> PathBuf {
    home.join("profiles").join(format!("{name}.json"))
}

pub fn save_profile(home: &Path, p: &Profile) -> Result<PathBuf, RunError> {
    p.check()?;
    let path = profile_path(home, &p.name);
    fs::create_dir_all(path.parent().unwrap())?;
    fs::write(&path, serde_json::to_string_pretty(p)? + "\n")?;
    Ok(path)
}

pub fn load_profile(home: &Path, name: &str) -> Result<Profile, RunError> {
    let path = profile_path(home, name);
    let text = fs::read_to_string(&path).map_err(|_| {
        RunError::Invalid(format!("no profile '{name}' in {}. Run `ideaforge init` first.", home.join("profiles").display()))
    })?;
    Profile::from_value(serde_json::from_str(&text)?)
}

pub fn list_profiles(home: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(home.join("profiles"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension()? != "json" {
                return None;
            }
            Some(p.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();
    names
}

const QUESTIONS: &[(&str, &str, &str)] = &[
    ("country", "Which country should your customers be in?", ""),
    ("city", "Which city (optional, Enter to skip)?", ""),
    ("niche", "A niche to dig into, or 'surprise me'?", SURPRISE),
    ("budget", "Startup budget, with currency (e.g. 300 EUR)?", ""),
    ("hours_per_week", "Hours per week you can spend?", "5"),
    ("skills", "Your skills, comma-separated?", ""),
    ("languages", "Languages you can sell in, comma-separated?", ""),
    ("constraints", "Hard constraints, comma-separated (e.g. no physical inventory, student visa: no client work)?", ""),
];

/// Interactive guided start. Reader and writer are generic so tests can drive it.
pub fn ask_profile(name: &str, input: &mut impl BufRead, out: &mut impl Write) -> Result<Profile, RunError> {
    writeln!(out, "Let's set up your founder profile. Press Enter to accept the [default].")?;
    let mut p = Profile { name: name.into(), ..Profile::default() };
    for (key, question, default) in QUESTIONS {
        loop {
            let suffix = if default.is_empty() { String::new() } else { format!(" [{default}]") };
            write!(out, "{question}{suffix} ")?;
            out.flush()?;
            let mut line = String::new();
            input.read_line(&mut line)?;
            let raw = match line.trim() {
                "" => default.to_string(),
                s => s.to_string(),
            };
            match *key {
                "hours_per_week" => match raw.parse::<u32>() {
                    Ok(n) => p.hours_per_week = n,
                    Err(_) => {
                        writeln!(out, "Please type a whole number, e.g. 6.")?;
                        continue;
                    }
                },
                "country" => p.country = raw,
                "city" => p.city = raw,
                "niche" => p.niche = raw,
                "budget" => p.budget = raw,
                "skills" => p.skills = split_list(&raw),
                "languages" => p.languages = split_list(&raw),
                "constraints" => p.constraints = split_list(&raw),
                _ => unreachable!(),
            }
            break;
        }
    }
    p.check()?;
    Ok(p)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn guided_start_asks_and_saves() {
        let mut input = Cursor::new("Korea\nBusan\n\n500000 KRW\nx\n6\nRust, Excel\nKorean; English\nno client work\n");
        let mut out = Vec::new();
        let p = ask_profile("me", &mut input, &mut out).unwrap();
        assert_eq!(p.country, "Korea");
        assert!(p.wants_surprise());
        assert_eq!(p.hours_per_week, 6);
        assert!(String::from_utf8(out).unwrap().contains("whole number"));
        assert_eq!(p.languages, vec!["Korean", "English"]);
        assert_eq!(p.constraints, vec!["no client work"]);
    }

    #[test]
    fn names_are_validated() {
        assert!(Profile { name: "../evil".into(), ..Profile::default() }.check().is_err());
        assert!(valid_name("demo_1"));
    }

    #[test]
    fn lists_can_be_strings() {
        let p = Profile::from_value(serde_json::json!({"country": "X", "skills": "a, b", "hours_per_week": "7"})).unwrap();
        assert_eq!(p.skills, vec!["a", "b"]);
        assert_eq!(p.hours_per_week, 7);
        assert_eq!(p.name, "default");
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let p = Profile { name: "t".into(), country: "X".into(), ..Profile::default() };
        save_profile(dir.path(), &p).unwrap();
        assert_eq!(load_profile(dir.path(), "t").unwrap(), p);
        assert_eq!(list_profiles(dir.path()), vec!["t"]);
        assert!(load_profile(dir.path(), "nope").is_err());
    }
}
