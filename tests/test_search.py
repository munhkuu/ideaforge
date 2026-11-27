from pathlib import Path

from conftest import FakeSource

from ideaforge.search import SearchHub, SourceError
from ideaforge.search.base import redact
from ideaforge.search.sources import Brave, HackerNews, Paste, Reddit, SearXNG, Tavily, Trends


class Clock:
    def __init__(self):
        self.t = 1000.0
        self.slept = []

    def time(self):
        return self.t

    def sleep(self, s):
        self.slept.append(round(s, 3))
        self.t += s


def test_results_are_cached(tmp_path):
    src = FakeSource(results={"*": [("https://a.example", "A", "snip")]})
    hub = SearchHub([src], tmp_path)
    assert len(hub.search("q", 5)) == 1
    assert len(hub.search("q", 5)) == 1
    assert src.queries == ["q"]
    assert hub.report()[0]["cached"] == 1


def test_cache_expires(tmp_path):
    clock = Clock()
    src = FakeSource(results={"*": [("https://a.example", "A", "s")]})
    hub = SearchHub([src], tmp_path, cache_days=1, clock=clock.time, sleep=clock.sleep)
    hub.search("q", 5)
    clock.t += 2 * 86400
    hub.search("q", 5)
    assert src.queries == ["q", "q"]


def test_rate_limit_waits_between_calls(tmp_path):
    clock = Clock()
    src = FakeSource(results={"*": []})
    hub = SearchHub([src], tmp_path, rate_limits={"fakesearch": 2.0}, clock=clock.time, sleep=clock.sleep)
    hub.search("a", 5)
    hub.search("b", 5)
    assert clock.slept == [2.0]


def test_failing_source_does_not_stop_others_and_is_switched_off(tmp_path):
    bad = FakeSource("bad", error=SourceError("HTTP 429", blocked=True))
    good = FakeSource("good", results={"*": [("https://g.example", "G", "s")]})
    hub = SearchHub([bad, good], tmp_path)
    for q in ("a", "b", "c"):
        assert len(hub.search(q, 5)) == 1
    assert bad.queries == ["a", "b"]  # switched off after two refusals
    status = {r["source"]: r["status"] for r in hub.report()}
    assert status["bad"].startswith("switched off")
    assert status["good"] == "ok"
    assert len(hub.failures) == 2


def test_duplicate_urls_are_merged(tmp_path):
    a = FakeSource("a", results={"*": [("https://same.example", "A", "s")]})
    b = FakeSource("b", results={"*": [("https://same.example", "B", "s")]})
    assert len(SearchHub([a, b], tmp_path).search("q", 5)) == 1


def test_contact_details_are_redacted(tmp_path):
    src = FakeSource(results={"*": [("https://x.example", "Call +82 10-1234-5678", "mail me at jo@shop.example on 2026-04-01")]})
    r = SearchHub([src], tmp_path).search("q", 5)[0]
    assert "1234" not in r.title and "[phone removed]" in r.title
    assert "jo@shop" not in r.snippet and "2026-04-01" in r.snippet


def test_redact_keeps_prices_and_years():
    assert redact("costs 79 EUR since 2019, 1-2 hours") == "costs 79 EUR since 2019, 1-2 hours"


def test_paste_source(tmp_path: Path):
    folder = tmp_path / "paste"
    folder.mkdir()
    (folder / "a.md").write_text(
        "query: dog groomer no shows\n% comment line\n\nGroomers forum: no-shows cost me money\nhttps://f.example/t/1\nThree no-shows a week.\n\n"
        "Second entry without a link\n",
        "utf-8",
    )
    (folder / "b.txt").write_text("Cat cafes are popular\nhttps://c.example\n", "utf-8")
    src = Paste(folder)
    assert src.available()
    results = src.search("dog groomer no shows", 5)
    assert [r.url for r in results] == ["https://f.example/t/1", "paste:a.md"]
    assert results[0].title.startswith("Groomers forum")
    assert "https://" not in results[0].snippet and "comment" not in results[0].snippet
    assert src.search("cat cafes", 5)[0].url == "https://c.example"
    assert src.search("submarine repair", 5) == []
    assert not Paste(tmp_path / "missing").available()


def test_trends_csv(tmp_path: Path):
    csv_text = "Category: All categories\n\nWeek,bike repair: (Portugal),e-bike: (Portugal)\n" + "".join(
        f"2026-0{1 + i // 4}-0{1 + i % 4},{10 + i},<1\n" for i in range(8)
    )
    path = tmp_path / "multiTimeline.csv"
    path.write_text(csv_text, "utf-8")
    src = Trends([path])
    res = src.search("bike repair shop", 5)
    assert len(res) == 1 and "bike repair" in res[0].snippet
    assert "+" in res[0].snippet  # rising
    assert src.search("submarines", 5) == []


def test_http_sources_parse_responses():
    calls = []

    def http(method, url, headers, body):
        calls.append((method, url, headers))
        if "algolia" in url:
            return {"hits": [{"objectID": "1", "title": "Ask HN", "comment_text": "<p>pain</p>", "created_at": "2026-01-01T00"}]}
        if "reddit" in url:
            return {"data": {"children": [{"data": {"title": "T", "permalink": "/r/x/1", "subreddit": "x", "created_utc": 0}}]}}
        if "brave" in url:
            return {"web": {"results": [{"url": "https://b", "title": "B", "description": "d"}]}}
        if "tavily" in url:
            return {"results": [{"url": "https://t", "title": "T", "content": "c"}]}
        return {"results": [{"url": "https://s", "title": "S", "content": "c"}]}

    assert HackerNews(http).search("q", 3)[0].url == "https://news.ycombinator.com/item?id=1"
    assert Reddit(http).search("q", 3)[0].url == "https://www.reddit.com/r/x/1"
    assert Brave("k", http).search("q", 3)[0].url == "https://b"
    assert Tavily("k", http).search("q", 3)[0].url == "https://t"
    assert SearXNG("http://localhost:8888", http).search("q", 3)[0].url == "https://s"
    assert ("X-Subscription-Token", "k") in calls[2][2].items()
    assert not Brave(None).available() and not SearXNG(None).available()
