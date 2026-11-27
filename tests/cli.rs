//! End-to-end tests of the `ideaforge` binary. No network: they use the
//! offline demo or fail before any model call.

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

fn ideaforge(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ideaforge"))
        .arg("--home")
        .arg(home)
        .args(args)
        .env_remove("IDEAFORGE_HOME")
        .output()
        .expect("binary runs")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

#[test]
fn demo_end_to_end() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("demo");
    let out = ideaforge(&home, &["demo"]);
    assert!(out.status.success(), "{}", text(&out));
    let html = fs::read_to_string(home.join("out/dashboard.html")).unwrap();
    for want in ["Repair status link", "ALIVE", "KILLED", "PARKED", "Cheapest 7-day test", "guess · half weight", "forum.example.org"] {
        assert!(html.contains(want), "dashboard is missing {want:?}");
    }
    assert!(!html.contains("<script"), "dashboard must not need JavaScript");
    let brief = fs::read_to_string(home.join("out/briefs/repair-status-link.md")).unwrap();
    assert!(brief.contains("ALIVE · 72/100"));
    let plan = fs::read_to_string(home.join("out/plan-repair-status-link.md")).unwrap();
    assert!(plan.contains("| 7 |") && plan.contains("never sends messages"));

    let status = text(&ideaforge(&home, &["status"]));
    assert!(status.contains("alive") && status.contains("72") && status.contains("20261127T000000Z-demo"));

    let again = ideaforge(&home, &["demo"]);
    assert_eq!(again.status.code(), Some(2));
    assert!(text(&again).contains("--force"));
    assert!(ideaforge(&home, &["demo", "--force"]).status.success());
    assert!(ideaforge(&home, &["report"]).status.success());
}

#[test]
fn init_from_file_then_status_and_sources() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("lab");
    let profile = dir.path().join("me.json");
    fs::write(&profile, r#"{"country": "Testland", "niche": "dog groomers", "skills": "Rust, cooking", "hours_per_week": "4"}"#).unwrap();
    let out = ideaforge(
        &home,
        &["init", "--profile", "me", "--from-file", profile.to_str().unwrap(), "--backend", "fake", "--sources", "paste,hn"],
    );
    assert!(out.status.success(), "{}", text(&out));
    let saved: serde_json::Value = serde_json::from_str(&fs::read_to_string(home.join("profiles/me.json")).unwrap()).unwrap();
    assert_eq!(saved["skills"], serde_json::json!(["Rust", "cooking"]));
    assert_eq!(saved["hours_per_week"], 4);
    assert!(home.join("paste").is_dir());
    assert!(text(&ideaforge(&home, &["status"])).contains("No runs yet"));
    let sources = text(&ideaforge(&home, &["sources"]));
    assert!(sources.contains("[on ] hn") && sources.contains("[off] brave"), "{sources}");
}

#[test]
fn missing_profile_is_a_clean_error() {
    let dir = tempfile::tempdir().unwrap();
    let out = ideaforge(dir.path(), &["invent", "--profile", "nobody"]);
    assert_eq!(out.status.code(), Some(2));
    let t = text(&out);
    assert!(t.contains("ideaforge init") && !t.contains("panicked"), "{t}");
}

#[test]
fn bad_source_name_is_rejected() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path().join("p.json");
    fs::write(&profile, r#"{"country": "X"}"#).unwrap();
    let out = ideaforge(dir.path(), &["init", "--from-file", profile.to_str().unwrap(), "--sources", "paste,google"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out).contains("google"));
}

#[test]
fn validate_needs_text_and_backend_is_checked() {
    let dir = tempfile::tempdir().unwrap();
    assert!(!ideaforge(dir.path(), &["validate"]).status.success());
    assert!(!ideaforge(dir.path(), &["invent", "--backend", "gpt"]).status.success());
}
