//! SQLite ledger. The program writes it, never the model, and every write is committed at once.
//!
//! Tables:
//!   runs      one row per run (mode, status, counters)
//!   stages    checkpoints: one row per finished unit of work, keyed per run
//!   ideas     candidate ideas with their latest verdict and score card
//!   evidence  search results and pasted notes, cited by id (E<n>)
//!   events    a log of what happened during a run, including source failures

use std::collections::BTreeMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::errors::RunError;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY, mode TEXT NOT NULL, profile TEXT NOT NULL, seed TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL, backend TEXT NOT NULL, model TEXT NOT NULL, started TEXT NOT NULL,
    updated TEXT NOT NULL, llm_calls INTEGER NOT NULL DEFAULT 0, searches INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT '');
CREATE TABLE IF NOT EXISTS stages (
    run_id TEXT NOT NULL, key TEXT NOT NULL, output TEXT NOT NULL, updated TEXT NOT NULL,
    PRIMARY KEY (run_id, key));
CREATE TABLE IF NOT EXISTS ideas (
    run_id TEXT NOT NULL, slug TEXT NOT NULL, title TEXT NOT NULL, data TEXT NOT NULL,
    verdict TEXT NOT NULL DEFAULT 'pending', score REAL, updated TEXT NOT NULL,
    PRIMARY KEY (run_id, slug));
CREATE TABLE IF NOT EXISTS evidence (
    id INTEGER PRIMARY KEY AUTOINCREMENT, run_id TEXT NOT NULL, slug TEXT NOT NULL, source TEXT NOT NULL,
    query TEXT NOT NULL, url TEXT NOT NULL, title TEXT NOT NULL, snippet TEXT NOT NULL, added TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS events (
    run_id TEXT NOT NULL, ts TEXT NOT NULL, level TEXT NOT NULL, message TEXT NOT NULL);
";

pub fn now() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%SZ").to_string()
}

/// Timestamps with sub-second precision, so ordering by `updated` is stable.
fn stamp() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.6fZ").to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Run {
    pub id: String,
    pub mode: String,
    pub profile: String,
    pub seed: String,
    pub status: String,
    pub backend: String,
    pub model: String,
    pub started: String,
    pub updated: String,
    pub llm_calls: u32,
    pub searches: u32,
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Evidence {
    pub id: i64,
    pub run_id: String,
    pub slug: String,
    pub source: String,
    pub query: String,
    pub url: String,
    pub title: String,
    pub snippet: String,
}

#[derive(Debug, Clone)]
pub struct Event {
    pub level: String,
    pub message: String,
}

/// An idea row: the stored JSON plus the run, verdict and score columns.
#[derive(Debug, Clone)]
pub struct IdeaRow {
    pub run_id: String,
    pub slug: String,
    pub verdict: String,
    pub score: Option<f64>,
    pub data: Value,
}

pub struct Ledger {
    db: Connection,
}

fn run_from(row: &rusqlite::Row) -> rusqlite::Result<Run> {
    Ok(Run {
        id: row.get("id")?,
        mode: row.get("mode")?,
        profile: row.get("profile")?,
        seed: row.get("seed")?,
        status: row.get("status")?,
        backend: row.get("backend")?,
        model: row.get("model")?,
        started: row.get("started")?,
        updated: row.get("updated")?,
        llm_calls: row.get("llm_calls")?,
        searches: row.get("searches")?,
        note: row.get("note")?,
    })
}

fn evidence_from(row: &rusqlite::Row) -> rusqlite::Result<Evidence> {
    Ok(Evidence {
        id: row.get("id")?,
        run_id: row.get("run_id")?,
        slug: row.get("slug")?,
        source: row.get("source")?,
        query: row.get("query")?,
        url: row.get("url")?,
        title: row.get("title")?,
        snippet: row.get("snippet")?,
    })
}

impl Ledger {
    pub fn open(path: &Path) -> Result<Ledger, RunError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let db = Connection::open(path)?;
        db.execute_batch(SCHEMA)?;
        Ok(Ledger { db })
    }

    pub fn in_memory() -> Ledger {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(SCHEMA).unwrap();
        Ledger { db }
    }

    // runs ---------------------------------------------------------------
    pub fn create_run(&self, id: &str, mode: &str, profile: &str, seed: &str, backend: &str, model: &str) -> Result<(), RunError> {
        let t = stamp();
        self.db.execute(
            "INSERT INTO runs (id, mode, profile, seed, status, backend, model, started, updated)
             VALUES (?1, ?2, ?3, ?4, 'running', ?5, ?6, ?7, ?7)",
            params![id, mode, profile, seed, backend, model, t],
        )?;
        Ok(())
    }

    pub fn get_run(&self, id: &str) -> Result<Option<Run>, RunError> {
        Ok(self.db.query_row("SELECT * FROM runs WHERE id = ?1", [id], run_from).optional()?)
    }

    pub fn runs(&self) -> Result<Vec<Run>, RunError> {
        let mut st = self.db.prepare("SELECT * FROM runs ORDER BY started DESC, id DESC")?;
        let rows = st.query_map([], run_from)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn latest_unfinished(&self) -> Result<Option<Run>, RunError> {
        Ok(self
            .db
            .query_row(
                "SELECT * FROM runs WHERE status IN ('running', 'paused', 'failed') ORDER BY started DESC, id DESC LIMIT 1",
                [],
                run_from,
            )
            .optional()?)
    }

    pub fn set_status(&self, id: &str, status: &str, note: &str) -> Result<(), RunError> {
        self.db.execute("UPDATE runs SET status = ?1, note = ?2, updated = ?3 WHERE id = ?4", params![status, note, stamp(), id])?;
        Ok(())
    }

    /// Add one to `llm_calls` or `searches` and return the new count.
    pub fn bump(&self, id: &str, column: &str) -> Result<u32, RunError> {
        let col = match column {
            "llm_calls" => "llm_calls",
            "searches" => "searches",
            other => return Err(RunError::Invalid(format!("unknown counter {other}"))),
        };
        self.db.execute(&format!("UPDATE runs SET {col} = {col} + 1, updated = ?1 WHERE id = ?2"), params![stamp(), id])?;
        Ok(self.db.query_row(&format!("SELECT {col} FROM runs WHERE id = ?1"), [id], |r| r.get(0))?)
    }

    // checkpoints --------------------------------------------------------
    pub fn checkpoint(&self, run_id: &str, key: &str) -> Result<Option<Value>, RunError> {
        let text: Option<String> =
            self.db.query_row("SELECT output FROM stages WHERE run_id = ?1 AND key = ?2", [run_id, key], |r| r.get(0)).optional()?;
        Ok(match text {
            Some(t) => Some(serde_json::from_str(&t)?),
            None => None,
        })
    }

    pub fn save_checkpoint(&self, run_id: &str, key: &str, output: &Value) -> Result<(), RunError> {
        self.db.execute(
            "INSERT OR REPLACE INTO stages (run_id, key, output, updated) VALUES (?1, ?2, ?3, ?4)",
            params![run_id, key, output.to_string(), stamp()],
        )?;
        Ok(())
    }

    pub fn checkpoints(&self, run_id: &str) -> Result<Vec<String>, RunError> {
        let mut st = self.db.prepare("SELECT key FROM stages WHERE run_id = ?1 ORDER BY updated, key")?;
        let rows = st.query_map([run_id], |r| r.get(0))?.collect::<Result<Vec<String>, _>>()?;
        Ok(rows)
    }

    // ideas --------------------------------------------------------------
    pub fn upsert_idea(&self, run_id: &str, idea: &Value, verdict: &str, score: Option<f64>) -> Result<(), RunError> {
        let slug = idea["slug"].as_str().unwrap_or_default();
        let title = idea["title"].as_str().unwrap_or_default();
        self.db.execute(
            "INSERT OR REPLACE INTO ideas (run_id, slug, title, data, verdict, score, updated) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![run_id, slug, title, idea.to_string(), verdict, score, stamp()],
        )?;
        Ok(())
    }

    /// Ideas of one run, or the newest version of every idea across all runs.
    pub fn ideas(&self, run_id: Option<&str>) -> Result<Vec<IdeaRow>, RunError> {
        let map = |r: &rusqlite::Row| -> rusqlite::Result<(String, String, String, Option<f64>, String)> {
            Ok((r.get("run_id")?, r.get("slug")?, r.get("verdict")?, r.get("score")?, r.get("data")?))
        };
        let rows: Vec<_> = match run_id {
            Some(id) => {
                let mut st = self.db.prepare("SELECT * FROM ideas WHERE run_id = ?1 ORDER BY rowid")?;
                st.query_map([id], map)?.collect::<Result<_, _>>()?
            }
            None => {
                let mut st = self.db.prepare("SELECT * FROM ideas ORDER BY updated, rowid")?;
                st.query_map([], map)?.collect::<Result<_, _>>()?
            }
        };
        let mut order: Vec<String> = vec![];
        let mut newest: BTreeMap<String, IdeaRow> = BTreeMap::new();
        for (run_id, slug, verdict, score, data) in rows {
            order.retain(|s| s != &slug);
            order.push(slug.clone());
            let data: Value = serde_json::from_str(&data)?;
            newest.insert(slug.clone(), IdeaRow { run_id, slug, verdict, score, data });
        }
        Ok(order.into_iter().filter_map(|s| newest.remove(&s)).collect())
    }

    // evidence -----------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    pub fn add_evidence(
        &self,
        run_id: &str,
        slug: &str,
        source: &str,
        query: &str,
        url: &str,
        title: &str,
        snippet: &str,
    ) -> Result<i64, RunError> {
        let existing: Option<i64> = self
            .db
            .query_row(
                "SELECT id FROM evidence WHERE run_id = ?1 AND slug = ?2 AND url = ?3 AND snippet = ?4",
                [run_id, slug, url, snippet],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok(id);
        }
        self.db.execute(
            "INSERT INTO evidence (run_id, slug, source, query, url, title, snippet, added) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![run_id, slug, source, query, url, title, snippet, now()],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn evidence(&self, run_id: &str) -> Result<Vec<Evidence>, RunError> {
        let mut st = self.db.prepare("SELECT * FROM evidence WHERE run_id = ?1 ORDER BY id")?;
        let rows = st.query_map([run_id], evidence_from)?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }

    pub fn evidence_by_id(&self, ids: &[i64]) -> Result<Vec<Evidence>, RunError> {
        let mut out = vec![];
        let mut st = self.db.prepare("SELECT * FROM evidence WHERE id = ?1")?;
        for id in ids {
            if let Some(e) = st.query_row([id], evidence_from).optional()? {
                out.push(e);
            }
        }
        Ok(out)
    }

    // events -------------------------------------------------------------
    pub fn log(&self, run_id: &str, level: &str, message: &str) -> Result<(), RunError> {
        self.db
            .execute("INSERT INTO events (run_id, ts, level, message) VALUES (?1, ?2, ?3, ?4)", params![run_id, now(), level, message])?;
        Ok(())
    }

    pub fn events(&self, run_id: &str) -> Result<Vec<Event>, RunError> {
        let mut st = self.db.prepare("SELECT level, message FROM events WHERE run_id = ?1 ORDER BY rowid")?;
        let rows = st.query_map([run_id], |r| Ok(Event { level: r.get(0)?, message: r.get(1)? }))?.collect::<Result<Vec<_>, _>>()?;
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn runs_checkpoints_and_counters() {
        let l = Ledger::in_memory();
        l.create_run("r1", "dig", "p", "s", "fake", "fake").unwrap();
        assert_eq!(l.bump("r1", "llm_calls").unwrap(), 1);
        assert_eq!(l.bump("r1", "llm_calls").unwrap(), 2);
        assert!(l.bump("r1", "x; DROP TABLE runs").is_err());
        assert!(l.checkpoint("r1", "a").unwrap().is_none());
        l.save_checkpoint("r1", "a", &json!([1, 2])).unwrap();
        assert_eq!(l.checkpoint("r1", "a").unwrap(), Some(json!([1, 2])));
        assert_eq!(l.latest_unfinished().unwrap().unwrap().id, "r1");
        l.set_status("r1", "done", "").unwrap();
        assert!(l.latest_unfinished().unwrap().is_none());
    }

    #[test]
    fn evidence_is_deduplicated() {
        let l = Ledger::in_memory();
        let a = l.add_evidence("r", "s", "hn", "q", "https://x", "t", "snip").unwrap();
        let b = l.add_evidence("r", "s", "hn", "q", "https://x", "t", "snip").unwrap();
        assert_eq!(a, b);
        assert_eq!(l.evidence_by_id(&[a, 999]).unwrap().len(), 1);
    }

    #[test]
    fn ideas_newest_version_wins() {
        let l = Ledger::in_memory();
        l.upsert_idea("r1", &json!({"slug": "a", "title": "A"}), "parked", Some(40.0)).unwrap();
        l.upsert_idea("r2", &json!({"slug": "a", "title": "A"}), "alive", Some(70.0)).unwrap();
        let all = l.ideas(None).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].verdict, "alive");
        assert_eq!(l.ideas(Some("r1")).unwrap()[0].verdict, "parked");
    }
}
