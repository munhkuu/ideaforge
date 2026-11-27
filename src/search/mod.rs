//! The search hub: runs a query across every enabled source, with caching and rate limits.
//!
//! One failing source never stops a run. Failures are collected and shown in
//! the report, and a source that refuses us twice is switched off for the
//! rest of the run so we don't keep knocking.

pub mod base;
pub mod sources;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub use base::SearchResult;
use base::redact;
use sources::{Brave, HackerNews, Paste, Reddit, SearXng, Source, Tavily, Trends};

use crate::config::{Settings, env};
use crate::http::Http;

/// Build the sources named in the settings.
pub fn build_sources<'a>(settings: &Settings, home: &Path, http: &'a dyn Http) -> Vec<Box<dyn Source + 'a>> {
    settings
        .sources
        .iter()
        .filter_map(|name| -> Option<Box<dyn Source + 'a>> {
            Some(match name.as_str() {
                "paste" => Box::new(Paste { folder: home.join("paste") }),
                "hn" => Box::new(HackerNews { http }),
                "reddit" => Box::new(Reddit { http }),
                "searxng" => Box::new(SearXng { base_url: settings.searxng_url.clone(), http }),
                "brave" => Box::new(Brave { key: env("BRAVE_API_KEY"), http }),
                "tavily" => Box::new(Tavily { key: env("TAVILY_API_KEY"), http }),
                "trends" => Box::new(Trends {
                    files: settings
                        .trends_files
                        .iter()
                        .map(|f| if Path::new(f).is_absolute() { PathBuf::from(f) } else { home.join(f) })
                        .collect(),
                }),
                _ => return None,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    pub ok: u32,
    pub cached: u32,
    pub failed: u32,
    pub results: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Failure {
    pub source: String,
    pub query: String,
    pub error: String,
    pub blocked: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SourceStatus {
    pub source: String,
    pub status: String,
    #[serde(flatten)]
    pub stats: Stats,
}

#[derive(Serialize, Deserialize)]
struct CacheEntry {
    time: f64,
    query: String,
    results: Vec<SearchResult>,
}

pub fn wall_clock() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn real_sleep(secs: f64) {
    if secs > 0.0 {
        std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    }
}

pub struct SearchHub<'a> {
    pub sources: Vec<Box<dyn Source + 'a>>,
    pub cache_dir: PathBuf,
    pub rate_limits: BTreeMap<String, f64>,
    pub cache_seconds: f64,
    pub clock: Box<dyn Fn() -> f64 + 'a>,
    pub sleep: Box<dyn Fn(f64) + 'a>,
    last_call: HashMap<String, f64>,
    strikes: HashMap<String, u32>,
    pub failures: Vec<Failure>,
    pub stats: BTreeMap<String, Stats>,
}

impl<'a> SearchHub<'a> {
    pub fn new(
        sources: Vec<Box<dyn Source + 'a>>,
        cache_dir: PathBuf,
        rate_limits: BTreeMap<String, f64>,
        cache_days: u32,
    ) -> SearchHub<'a> {
        SearchHub {
            sources,
            cache_dir,
            rate_limits,
            cache_seconds: cache_days as f64 * 86400.0,
            clock: Box::new(wall_clock),
            sleep: Box::new(real_sleep),
            last_call: HashMap::new(),
            strikes: HashMap::new(),
            failures: vec![],
            stats: BTreeMap::new(),
        }
    }

    fn switched_off(&self, name: &str) -> bool {
        self.strikes.get(name).copied().unwrap_or(0) >= 2
    }

    fn cache_file(&self, source: &str, query: &str, n: usize) -> PathBuf {
        let digest = Sha256::digest(format!("{source}\n{query}\n{n}").as_bytes());
        let hex: String = digest.iter().take(12).map(|b| format!("{b:02x}")).collect();
        self.cache_dir.join(source).join(format!("{hex}.json"))
    }

    fn stat(&mut self, source: &str) -> &mut Stats {
        self.stats.entry(source.to_string()).or_default()
    }

    fn wait_turn(&mut self, source: &str) {
        let gap = self.rate_limits.get(source).copied().unwrap_or(0.0);
        if gap > 0.0
            && let Some(last) = self.last_call.get(source)
        {
            let delay = last + gap - (self.clock)();
            if delay > 0.0 {
                (self.sleep)(delay);
            }
        }
        let t = (self.clock)();
        self.last_call.insert(source.to_string(), t);
    }

    /// Search every usable source. `on_network` runs once per live (uncached, non-local) request.
    pub fn search(&mut self, query: &str, n: usize, on_network: &mut dyn FnMut()) -> Vec<SearchResult> {
        let mut merged = vec![];
        let mut seen = HashSet::new();
        for i in 0..self.sources.len() {
            let (name, local, available) = {
                let s = &self.sources[i];
                (s.name().to_string(), s.local(), s.available())
            };
            if !available || self.switched_off(&name) {
                continue;
            }
            let cache = self.cache_file(&name, query, n);
            let mut cached: Option<Vec<SearchResult>> = None;
            if !local
                && let Ok(text) = fs::read_to_string(&cache)
                && let Ok(entry) = serde_json::from_str::<CacheEntry>(&text)
                && (self.clock)() - entry.time < self.cache_seconds
            {
                cached = Some(entry.results);
            }
            let results = match cached {
                Some(r) => {
                    self.stat(&name).cached += 1;
                    r
                }
                None => {
                    self.wait_turn(&name);
                    match self.sources[i].search(query, n) {
                        Ok(mut r) => {
                            for x in &mut r {
                                x.title = redact(&x.title);
                                x.snippet = redact(&x.snippet);
                            }
                            if !local {
                                let entry = CacheEntry { time: (self.clock)(), query: query.into(), results: r.clone() };
                                if let Some(dir) = cache.parent() {
                                    let _ = fs::create_dir_all(dir);
                                }
                                let _ = fs::write(&cache, serde_json::to_string(&entry).unwrap_or_default());
                                on_network();
                            }
                            self.stat(&name).ok += 1;
                            r
                        }
                        Err(e) => {
                            self.stat(&name).failed += 1;
                            if e.blocked {
                                *self.strikes.entry(name.clone()).or_default() += 1;
                            }
                            self.failures.push(Failure { source: name.clone(), query: query.into(), error: e.message, blocked: e.blocked });
                            continue;
                        }
                    }
                }
            };
            for r in results {
                let key = if r.url.starts_with("paste:") || r.url.starts_with("file:") {
                    format!("{}{}", r.url, r.snippet.chars().take(60).collect::<String>())
                } else {
                    r.url.clone()
                };
                if seen.insert(key) {
                    self.stat(&name).results += 1;
                    merged.push(r);
                }
            }
        }
        merged
    }

    /// Per-source status for the dashboard.
    pub fn report(&self) -> Vec<SourceStatus> {
        self.sources
            .iter()
            .map(|s| {
                let st = self.stats.get(s.name()).cloned().unwrap_or_default();
                let status = if !s.available() {
                    if s.needs().is_empty() { "not available".to_string() } else { format!("not set up ({})", s.needs()) }
                } else if self.switched_off(s.name()) {
                    "switched off: refused us twice".to_string()
                } else if st.failed > 0 && st.ok == 0 && st.cached == 0 {
                    "failing".to_string()
                } else {
                    "ok".to_string()
                };
                SourceStatus { source: s.name().to_string(), status, stats: st }
            })
            .collect()
    }
}

#[cfg(test)]
pub mod testing {
    use super::*;
    use crate::errors::SourceError;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// Answers every query with canned results; can be told to fail.
    pub struct FakeSource {
        pub name: String,
        pub results: Vec<(String, String, String)>,
        pub error: Option<SourceError>,
        pub queries: Rc<RefCell<Vec<String>>>,
    }

    impl FakeSource {
        pub fn ok(name: &str, rows: &[(&str, &str, &str)]) -> FakeSource {
            FakeSource {
                name: name.into(),
                results: rows.iter().map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).collect(),
                error: None,
                queries: Rc::default(),
            }
        }
        pub fn failing(name: &str, e: SourceError) -> FakeSource {
            FakeSource { name: name.into(), results: vec![], error: Some(e), queries: Rc::default() }
        }
    }

    impl Source for FakeSource {
        fn name(&self) -> &str {
            &self.name
        }
        fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
            self.queries.borrow_mut().push(query.into());
            if let Some(e) = &self.error {
                return Err(e.clone());
            }
            Ok(self
                .results
                .iter()
                .take(n)
                .map(|(u, t, s)| SearchResult {
                    source: self.name.clone(),
                    query: query.into(),
                    url: u.clone(),
                    title: t.clone(),
                    snippet: s.clone(),
                })
                .collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::FakeSource;
    use super::*;
    use crate::errors::SourceError;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    fn hub<'a>(sources: Vec<Box<dyn Source + 'a>>, dir: &Path) -> SearchHub<'a> {
        let mut h = SearchHub::new(sources, dir.to_path_buf(), BTreeMap::new(), 14);
        h.sleep = Box::new(|_| {});
        h
    }

    #[test]
    fn results_are_cached() {
        let dir = tempfile::tempdir().unwrap();
        let src = FakeSource::ok("fake", &[("https://a.example", "A", "snip")]);
        let q = src.queries.clone();
        let mut h = hub(vec![Box::new(src)], dir.path());
        let live = Cell::new(0);
        assert_eq!(h.search("q", 5, &mut || live.set(live.get() + 1)).len(), 1);
        assert_eq!(h.search("q", 5, &mut || live.set(live.get() + 1)).len(), 1);
        assert_eq!(*q.borrow(), vec!["q"]);
        assert_eq!(live.get(), 1);
        assert_eq!(h.report()[0].stats.cached, 1);
    }

    #[test]
    fn cache_expires_and_rate_limit_waits() {
        let dir = tempfile::tempdir().unwrap();
        let t = Rc::new(Cell::new(1000.0));
        let slept = Rc::new(RefCell::new(vec![]));
        let src = FakeSource::ok("fake", &[("https://a.example", "A", "s")]);
        let q = src.queries.clone();
        let mut h = SearchHub::new(vec![Box::new(src)], dir.path().into(), [("fake".to_string(), 2.0)].into(), 1);
        let (tc, ts, sl) = (t.clone(), t.clone(), slept.clone());
        h.clock = Box::new(move || tc.get());
        h.sleep = Box::new(move |s| {
            sl.borrow_mut().push(s);
            ts.set(ts.get() + s);
        });
        h.search("a", 5, &mut || {});
        h.search("b", 5, &mut || {});
        assert_eq!(*slept.borrow(), vec![2.0]);
        t.set(t.get() + 2.0 * 86400.0);
        h.search("a", 5, &mut || {});
        assert_eq!(*q.borrow(), vec!["a", "b", "a"]);
    }

    #[test]
    fn failing_source_is_switched_off_without_stopping_others() {
        let dir = tempfile::tempdir().unwrap();
        let bad = FakeSource::failing("bad", SourceError::blocked("HTTP 429"));
        let bq = bad.queries.clone();
        let good = FakeSource::ok("good", &[("https://g.example", "G", "s")]);
        let mut h = hub(vec![Box::new(bad), Box::new(good)], dir.path());
        for q in ["a", "b", "c"] {
            assert_eq!(h.search(q, 5, &mut || {}).len(), 1);
        }
        assert_eq!(*bq.borrow(), vec!["a", "b"]);
        let status: BTreeMap<String, String> = h.report().into_iter().map(|s| (s.source, s.status)).collect();
        assert!(status["bad"].starts_with("switched off"));
        assert_eq!(status["good"], "ok");
        assert_eq!(h.failures.len(), 2);
    }

    #[test]
    fn duplicates_merge_and_contacts_are_redacted() {
        let dir = tempfile::tempdir().unwrap();
        let a = FakeSource::ok("a", &[("https://same.example", "Call +82 10-1234-5678", "mail jo@shop.example")]);
        let b = FakeSource::ok("b", &[("https://same.example", "B", "s")]);
        let mut h = hub(vec![Box::new(a), Box::new(b)], dir.path());
        let r = h.search("q", 5, &mut || {});
        assert_eq!(r.len(), 1);
        assert!(r[0].title.contains("[phone removed]") && r[0].snippet.contains("[email removed]"));
    }
}
