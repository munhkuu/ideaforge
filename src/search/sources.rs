//! Search sources. Each one turns a query into results or a `SourceError`.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::base::{SearchResult, clean, http_json, query_string, terms};
use crate::errors::SourceError;
use crate::http::Http;

pub trait Source {
    fn name(&self) -> &str;
    /// A hint shown by `ideaforge sources` when the source isn't usable.
    fn needs(&self) -> &str {
        ""
    }
    fn available(&self) -> bool {
        true
    }
    /// Local sources (files) are re-read every time and never cached.
    fn local(&self) -> bool {
        false
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError>;
}

fn result(source: &str, query: &str, url: &str, title: &str, snippet: &str) -> SearchResult {
    SearchResult { source: source.into(), query: query.into(), url: url.into(), title: clean(title, 160), snippet: clean(snippet, 400) }
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// Hacker News via the public Algolia API. Stories and comments, no key.
pub struct HackerNews<'a> {
    pub http: &'a dyn Http,
}

impl Source for HackerNews<'_> {
    fn name(&self) -> &str {
        "hn"
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let url = format!(
            "https://hn.algolia.com/api/v1/search?{}",
            query_string(&[("query", query.into()), ("tags", "(story,comment)".into()), ("hitsPerPage", n.to_string())])
        );
        let data = http_json(self.http, "GET", &url, &[], None)?;
        Ok(data["hits"]
            .as_array()
            .into_iter()
            .flatten()
            .take(n)
            .map(|h| {
                let item = format!("https://news.ycombinator.com/item?id={}", s(&h["objectID"]));
                let text = [s(&h["comment_text"]), s(&h["story_text"])].into_iter().find(|t| !t.is_empty()).unwrap_or("");
                let title = [s(&h["title"]), s(&h["story_title"])].into_iter().find(|t| !t.is_empty()).unwrap_or("HN comment");
                let when: String = s(&h["created_at"]).chars().take(10).collect();
                let meta = format!(
                    "[{when}, {} points, {} comments] ",
                    h["points"].as_i64().unwrap_or(0),
                    h["num_comments"].as_i64().unwrap_or(0)
                );
                let url = if s(&h["url"]).is_empty() { item } else { s(&h["url"]).to_string() };
                result("hn", query, &url, title, &(meta + text))
            })
            .collect())
    }
}

/// Reddit's public search JSON. No key, but Reddit may refuse anonymous clients.
pub struct Reddit<'a> {
    pub http: &'a dyn Http,
}

impl Source for Reddit<'_> {
    fn name(&self) -> &str {
        "reddit"
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let url = format!(
            "https://www.reddit.com/search.json?{}",
            query_string(&[("q", query.into()), ("limit", n.to_string()), ("sort", "relevance".into())])
        );
        let data = http_json(self.http, "GET", &url, &[], None)?;
        Ok(data["data"]["children"]
            .as_array()
            .into_iter()
            .flatten()
            .take(n)
            .map(|c| {
                let p = &c["data"];
                let when = p["created_utc"]
                    .as_f64()
                    .and_then(|t| chrono::DateTime::from_timestamp(t as i64, 0))
                    .map(|d| d.format("%Y-%m-%d").to_string())
                    .unwrap_or_default();
                let sub = if s(&p["subreddit"]).is_empty() { "?" } else { s(&p["subreddit"]) };
                let meta = format!("[r/{sub}, {when}, {} comments] ", p["num_comments"].as_i64().unwrap_or(0));
                result(
                    "reddit",
                    query,
                    &format!("https://www.reddit.com{}", s(&p["permalink"])),
                    s(&p["title"]),
                    &(meta + s(&p["selftext"])),
                )
            })
            .collect())
    }
}

/// A SearXNG instance you run yourself (JSON output must be enabled).
pub struct SearXng<'a> {
    pub base_url: Option<String>,
    pub http: &'a dyn Http,
}

impl Source for SearXng<'_> {
    fn name(&self) -> &str {
        "searxng"
    }
    fn needs(&self) -> &str {
        "set searxng_url in config.json (e.g. http://localhost:8888)"
    }
    fn available(&self) -> bool {
        self.base_url.as_deref().is_some_and(|u| !u.is_empty())
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let base = self.base_url.as_deref().unwrap_or("").trim_end_matches('/');
        let url = format!("{base}/search?{}", query_string(&[("q", query.into()), ("format", "json".into())]));
        let data = http_json(self.http, "GET", &url, &[], None)?;
        Ok(rows(&data["results"], n, "content").into_iter().map(|(u, t, c)| result("searxng", query, &u, &t, &c)).collect())
    }
}

fn rows(list: &Value, n: usize, text_key: &str) -> Vec<(String, String, String)> {
    list.as_array()
        .into_iter()
        .flatten()
        .take(n)
        .map(|r| (s(&r["url"]).to_string(), s(&r["title"]).to_string(), s(&r[text_key]).to_string()))
        .collect()
}

/// Brave Search API with your key in BRAVE_API_KEY.
pub struct Brave<'a> {
    pub key: Option<String>,
    pub http: &'a dyn Http,
}

impl Source for Brave<'_> {
    fn name(&self) -> &str {
        "brave"
    }
    fn needs(&self) -> &str {
        "export BRAVE_API_KEY"
    }
    fn available(&self) -> bool {
        self.key.is_some()
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let url =
            format!("https://api.search.brave.com/res/v1/web/search?{}", query_string(&[("q", query.into()), ("count", n.to_string())]));
        let key = self.key.clone().unwrap_or_default();
        let data = http_json(self.http, "GET", &url, &[("X-Subscription-Token", key)], None)?;
        Ok(rows(&data["web"]["results"], n, "description").into_iter().map(|(u, t, c)| result("brave", query, &u, &t, &c)).collect())
    }
}

/// Tavily search API with your key in TAVILY_API_KEY.
pub struct Tavily<'a> {
    pub key: Option<String>,
    pub http: &'a dyn Http,
}

impl Source for Tavily<'_> {
    fn name(&self) -> &str {
        "tavily"
    }
    fn needs(&self) -> &str {
        "export TAVILY_API_KEY"
    }
    fn available(&self) -> bool {
        self.key.is_some()
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let body = json!({"query": query, "max_results": n}).to_string();
        let headers = [
            ("Authorization", format!("Bearer {}", self.key.clone().unwrap_or_default())),
            ("Content-Type", "application/json".to_string()),
        ];
        let data = http_json(self.http, "POST", "https://api.tavily.com/search", &headers, Some(&body))?;
        Ok(rows(&data["results"], n, "content").into_iter().map(|(u, t, c)| result("tavily", query, &u, &t, &c)).collect())
    }
}

/// Notes you paste yourself, for markets where every engine blocks automated search.
///
/// Put .md or .txt files in `<home>/paste/`. Separate entries with a blank
/// line. Each entry's first URL (if any) is its link. An optional first line
/// `query: ...` ties a whole file to the query you typed into your browser.
/// Lines starting with `%` are comments and are ignored.
pub struct Paste {
    pub folder: PathBuf,
}

pub struct PasteEntry {
    pub file_query: String,
    pub url: String,
    pub title: String,
    pub text: String,
}

static BLOCK_SPLIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\n\s*\n|\n-{3,}\n").unwrap());
static URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"https?://\S+").unwrap());
static ONLY_URL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^https?://\S+$").unwrap());

impl Paste {
    fn files(&self) -> Vec<PathBuf> {
        let mut files: Vec<PathBuf> = fs::read_dir(&self.folder)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("md" | "txt")))
            .collect();
        files.sort();
        files
    }

    pub fn entries(&self) -> Vec<PasteEntry> {
        let mut out = vec![];
        for path in self.files() {
            let Ok(raw) = fs::read_to_string(&path) else { continue };
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            let stem = path.file_stem().unwrap().to_string_lossy().to_string();
            let (mut file_query, mut text) = (String::new(), raw.as_str());
            let (first, rest) = raw.split_once('\n').unwrap_or((raw.as_str(), ""));
            if first.to_lowercase().starts_with("query:") {
                file_query = first.split_once(':').unwrap().1.trim().to_string();
                text = rest;
            }
            let text: String = text.lines().filter(|l| !l.trim_start().starts_with('%')).collect::<Vec<_>>().join("\n");
            for block in BLOCK_SPLIT.split(&text) {
                let block = block.trim();
                if block.is_empty() {
                    continue;
                }
                let url = URL
                    .find(block)
                    .map(|m| m.as_str().trim_end_matches([')', '.', ',']).to_string())
                    .unwrap_or_else(|| format!("paste:{name}"));
                let lines: Vec<String> = block.lines().map(|l| l.trim_matches(|c| "#*- ".contains(c)).trim().to_string()).collect();
                let title = lines.iter().find(|l| !l.is_empty() && !l.starts_with("http")).cloned().unwrap_or_else(|| stem.clone());
                let body: Vec<&str> =
                    lines.iter().map(String::as_str).filter(|l| !l.is_empty() && *l != title && !ONLY_URL.is_match(l)).collect();
                let body = if body.is_empty() { title.clone() } else { body.join(" ") };
                out.push(PasteEntry { file_query: file_query.clone(), url, title: clean(&title, 160), text: clean(&body, 400) });
            }
        }
        out
    }
}

impl Source for Paste {
    fn name(&self) -> &str {
        "paste"
    }
    fn needs(&self) -> &str {
        "add .md/.txt files to <home>/paste/"
    }
    fn local(&self) -> bool {
        true
    }
    fn available(&self) -> bool {
        !self.files().is_empty()
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let wanted = terms(query);
        let mut scored = vec![];
        for e in self.entries() {
            let overlap = if !e.file_query.is_empty() && terms(&e.file_query) == wanted {
                wanted.len() + 1
            } else {
                wanted.intersection(&terms(&format!("{} {} {}", e.title, e.text, e.file_query))).count()
            };
            if !wanted.is_empty() && overlap >= (wanted.len().div_ceil(2)).max(1) {
                scored.push((
                    overlap,
                    SearchResult { source: "paste".into(), query: query.into(), url: e.url, title: e.title, snippet: e.text },
                ));
            }
        }
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        Ok(scored.into_iter().take(n).map(|(_, r)| r).collect())
    }
}

/// Google Trends CSV exports (the "Interest over time" download).
pub struct Trends {
    pub files: Vec<PathBuf>,
}

pub type Series = Vec<(String, Vec<(String, f64)>)>;

impl Trends {
    pub fn read(path: &Path) -> Result<Series, SourceError> {
        let text = fs::read_to_string(path).map_err(|e| SourceError::new(e.to_string()))?;
        let text = text.trim_start_matches('\u{feff}');
        let mut reader = csv::ReaderBuilder::new().has_headers(false).flexible(true).from_reader(text.as_bytes());
        let rows: Vec<Vec<String>> = reader.records().flatten().map(|r| r.iter().map(String::from).collect()).collect();
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        let header_i = rows
            .iter()
            .position(|r| r.len() >= 2 && ["Week", "Month", "Day", "Time"].contains(&r[0].trim()))
            .ok_or_else(|| SourceError::new(format!("{name}: not a Google Trends 'interest over time' CSV")))?;
        let mut series = vec![];
        for (col, head) in rows[header_i].iter().enumerate().skip(1) {
            let term = head.split(':').next().unwrap_or("").trim().to_string();
            let points = rows[header_i + 1..]
                .iter()
                .filter(|r| r.len() > col && !r[0].is_empty())
                .map(|r| {
                    let raw = r[col].trim();
                    let v = if raw == "<1" { 0.5 } else { raw.parse().unwrap_or(0.0) };
                    (r[0].clone(), v)
                })
                .collect();
            series.push((term, points));
        }
        Ok(series)
    }
}

impl Source for Trends {
    fn name(&self) -> &str {
        "trends"
    }
    fn needs(&self) -> &str {
        "download a Google Trends CSV and list it in trends_files in config.json"
    }
    fn local(&self) -> bool {
        true
    }
    fn available(&self) -> bool {
        self.files.iter().any(|f| f.exists())
    }
    fn search(&self, query: &str, n: usize) -> Result<Vec<SearchResult>, SourceError> {
        let qwords: Vec<String> = query.to_lowercase().split_whitespace().map(String::from).collect();
        let mut out = vec![];
        for path in self.files.iter().filter(|p| p.exists()) {
            let name = path.file_name().unwrap().to_string_lossy().to_string();
            for (term, points) in Self::read(path)? {
                let words: Vec<String> = term.to_lowercase().split_whitespace().map(String::from).collect();
                if points.is_empty() || words.is_empty() || !words.iter().all(|w| qwords.contains(w)) {
                    continue;
                }
                let values: Vec<f64> = points.iter().map(|p| p.1).collect();
                let k = (values.len() / 4).max(1);
                let first = values[..k].iter().sum::<f64>() / k as f64;
                let last = values[values.len() - k..].iter().sum::<f64>() / k as f64;
                let change = if first == 0.0 { "n/a".to_string() } else { format!("{:+.0}%", (last - first) / first * 100.0) };
                let avg = values.iter().sum::<f64>() / values.len() as f64;
                let snippet = format!(
                    "Google Trends interest for '{term}' from {} to {}: average {avg:.0}/100, first quarter {first:.0}, last quarter {last:.0} ({change}).",
                    points[0].0,
                    points[points.len() - 1].0
                );
                out.push(SearchResult {
                    source: "trends".into(),
                    query: query.into(),
                    url: format!("file:{name}"),
                    title: format!("Trends: {term}"),
                    snippet,
                });
            }
        }
        out.truncate(n);
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::{FnHttp, ok};

    #[test]
    fn paste_source() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("paste");
        fs::create_dir(&folder).unwrap();
        fs::write(
            folder.join("a.md"),
            "query: dog groomer no shows\n% comment line\n\nGroomers forum: no-shows cost me money\nhttps://f.example/t/1\nThree no-shows a week.\n\nSecond entry without a link\n",
        )
        .unwrap();
        fs::write(folder.join("b.txt"), "Cat cafes are popular\nhttps://c.example\n").unwrap();
        let src = Paste { folder: folder.clone() };
        assert!(src.available());
        let res = src.search("dog groomer no shows", 5).unwrap();
        assert_eq!(res.iter().map(|r| r.url.as_str()).collect::<Vec<_>>(), vec!["https://f.example/t/1", "paste:a.md"]);
        assert!(res[0].title.starts_with("Groomers forum"));
        assert!(!res[0].snippet.contains("https://") && !res[0].snippet.contains("comment"));
        assert_eq!(src.search("cat cafes", 5).unwrap()[0].url, "https://c.example");
        assert!(src.search("submarine repair", 5).unwrap().is_empty());
        assert!(!Paste { folder: dir.path().join("missing") }.available());
    }

    #[test]
    fn trends_csv() {
        let dir = tempfile::tempdir().unwrap();
        let mut csv = String::from("Category: All categories\n\nWeek,bike repair: (Portugal),e-bike: (Portugal)\n");
        for i in 0..8 {
            csv.push_str(&format!("2026-0{}-0{},{},<1\n", 1 + i / 4, 1 + i % 4, 10 + i));
        }
        let path = dir.path().join("multiTimeline.csv");
        fs::write(&path, csv).unwrap();
        let src = Trends { files: vec![path] };
        let res = src.search("bike repair shop", 5).unwrap();
        assert_eq!(res.len(), 1);
        assert!(res[0].snippet.contains("bike repair") && res[0].snippet.contains('+'));
        assert!(src.search("submarines", 5).unwrap().is_empty());
    }

    #[test]
    fn http_sources_parse_responses() {
        let http = FnHttp(|_: &str, url: &str, headers: &[(&str, String)], _: Option<&str>| {
            if url.contains("algolia") {
                return ok(
                    r#"{"hits": [{"objectID": "1", "title": "Ask HN", "comment_text": "<p>pain</p>", "created_at": "2026-01-01T00"}]}"#,
                );
            }
            if url.contains("reddit") {
                return ok(
                    r#"{"data": {"children": [{"data": {"title": "T", "permalink": "/r/x/1", "subreddit": "x", "created_utc": 0}}]}}"#,
                );
            }
            if url.contains("brave") {
                assert!(headers.iter().any(|(k, v)| *k == "X-Subscription-Token" && v == "k"));
                return ok(r#"{"web": {"results": [{"url": "https://b", "title": "B", "description": "d"}]}}"#);
            }
            if url.contains("tavily") {
                return ok(r#"{"results": [{"url": "https://t", "title": "T", "content": "c"}]}"#);
            }
            ok(r#"{"results": [{"url": "https://s", "title": "S", "content": "c"}]}"#)
        });
        let hn = HackerNews { http: &http }.search("q", 3).unwrap();
        assert_eq!(hn[0].url, "https://news.ycombinator.com/item?id=1");
        assert!(hn[0].snippet.contains("pain") && !hn[0].snippet.contains("<p>"));
        assert_eq!(Reddit { http: &http }.search("q", 3).unwrap()[0].url, "https://www.reddit.com/r/x/1");
        assert_eq!(Brave { key: Some("k".into()), http: &http }.search("q", 3).unwrap()[0].url, "https://b");
        assert_eq!(Tavily { key: Some("k".into()), http: &http }.search("q", 3).unwrap()[0].url, "https://t");
        assert_eq!(SearXng { base_url: Some("http://localhost:8888".into()), http: &http }.search("q", 3).unwrap()[0].url, "https://s");
        assert!(!Brave { key: None, http: &http }.available());
        assert!(!SearXng { base_url: None, http: &http }.available());
    }
}
