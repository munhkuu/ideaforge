# ideaforge

**An evidence-first lab that tries to kill your business ideas before you spend money on them.**

You tell ideaforge where you live, what you're good at and what you can't do. It finds or takes ideas, searches for evidence, scores each idea against hard kill criteria and a weighted score card, sends a critic after the survivors, and gives you a 7-day test for the best one. Every score cites a source or is marked as a guess.

<p align="center"><img src="docs/dashboard.png" width="720" alt="ideaforge dashboard: counts of alive, parked and killed ideas, a 7-day test plan, and idea cards with score bars"><br>
<sub>Real output of <code>ideaforge demo</code>. The demo runs offline with a scripted model and <b>made-up</b> evidence (a fictional bike-repair niche in Porto), so you can see every part of the report without an account.</sub></p>

## Why this exists

Most idea generators are optimistic: ask for ideas, get ten exciting ones. The useful question is the opposite one: *what would make this fail, and is there evidence for it?* A run that kills every idea is a good run. It just saved you a month.

ideaforge is a clean-room rewrite inspired by [rcgeorge23/business-idea-lab](https://github.com/rcgeorge23/business-idea-lab). It keeps that project's core idea (kill ideas with evidence, keep a ledger, attack survivors with a critic) and fixes the problems we hit using it: search engines blocking the agent, runs lost to usage limits, hand commits between runs, market rules hard-coded into prompts. The details are in [docs/WEAKNESSES-AND-FEATURES.md](docs/WEAKNESSES-AND-FEATURES.md).

## Features

- **Kill-first scoring.** Six kill criteria (no clear buyer, breaks your constraints, over budget, already solved for free, illegal, reachable only by ads or cold outreach). Then a 100-point card: demand evidence 25, willingness to pay 20, competition gap 15, reach 15, your unfair advantage 15, legal and constraint fit 10.
- **Citations or it's a guess.** Each score must cite an evidence id (`E12`) or your profile. An uncited score counts for half. An uncited kill doesn't kill; it parks the idea and says what to check.
- **A critic that can only make things worse.** A second pass looks for the strongest objection. It may lower scores or add an evidence-backed kill, never raise anything.
- **Three ways in:** `invent` (new ideas from your profile), `dig "<niche>"` (pains inside a niche), `validate "<your idea>"` (the lab tries to kill yours).
- **Search that doesn't depend on one engine.** Hacker News and Reddit public APIs, your own SearXNG, Brave or Tavily with your key, Google Trends CSV exports, and **paste mode**: paste results from your own browser when a market blocks automated search. Results are cached, sources are rate-limited, and a source that refuses twice is switched off for the run instead of hammered.
- **Runs survive interruptions.** Every step is checkpointed in a local SQLite ledger. A usage limit pauses the run; `ideaforge resume` continues where it stopped. Nothing to commit by hand.
- **Your choice of model.** Claude Code CLI on your Claude subscription, the Anthropic API, or any OpenAI-compatible endpoint, including local models through Ollama or LM Studio.
- **Outputs you can act on:** an HTML dashboard (no JavaScript, works offline and on a phone), a one-page brief per alive idea, and a 7-day cheapest-test plan with a decision rule fixed in advance.
- **No spam, by design.** Emails and phone numbers are masked in stored evidence. Plan steps that suggest scraping contacts, buying lists or cold messages are removed. ideaforge drafts interview questions and posts; you decide what to send, by hand. (Unsolicited commercial email is illegal in South Korea, the EU, Canada and many other places.)

## Install

ideaforge is a single Rust binary. You need Rust 1.88 or newer ([rustup.rs](https://rustup.rs)).

```bash
cargo install --git https://github.com/munhkuu/ideaforge
```

Or build from a clone:

```bash
git clone https://github.com/munhkuu/ideaforge.git
cd ideaforge
cargo build --release          # binary at target/release/ideaforge
```

Try the offline demo first:

```bash
ideaforge demo
# open ideaforge-demo/out/dashboard.html in a browser
```

SQLite is compiled in, and HTTPS uses rustls, so there's nothing else to install. The demo profile and evidence are built into the binary.

## Usage

### 1. Guided start

```bash
ideaforge init                       # asks: country, city, niche or "surprise me", budget,
                                     # hours per week, skills, languages, hard constraints
ideaforge init --backend anthropic --sources paste,hn,reddit,brave
```

This creates `ideaforge-data/` in the current folder (or `$IDEAFORGE_HOME`) with your profile, `config.json`, a `paste/` folder and, later, the ledger. Keep it private: it's in `.gitignore`.

### 2. Pick a backend

| Backend | Set up | Default model |
|---|---|---|
| `claude-cli` (default) | Install [Claude Code](https://claude.com/claude-code) and log in. Uses your subscription's limits. Tools are switched off; the model only answers. | `sonnet` |
| `anthropic` | `export ANTHROPIC_API_KEY=...` (or log in with `ant auth login`). Plain HTTPS to the Messages API; server-side refusal fallback is on. | `claude-sonnet-5-5` |
| `openai` | Set `openai_base_url` in `config.json` (e.g. `http://localhost:11434/v1` for Ollama) and `OPENAI_API_KEY` if your server needs one. | `gpt-4o-mini` |
| `fake` | Nothing. Used by the tests and the demo. | |

Change `backend`, `model` or `effort` in `ideaforge-data/config.json`, or pass `--backend` for one run.

### 3. Run

```bash
ideaforge invent
ideaforge dig "independent bike repair shops"
ideaforge validate "a booking page for dog groomers with no-show deposits"
```

A run prints each verdict and writes `ideaforge-data/out/dashboard.html`, `briefs/<idea>.md` and `plan-<idea>.md`.

### 4. When a run stops

```bash
ideaforge resume              # newest unfinished run
ideaforge resume <run-id>
ideaforge status              # runs and ideas
ideaforge report              # rebuild the dashboard
```

A usage limit, a network outage or Ctrl-C pauses the run (exit code 3). Resume skips every finished step.

### Search sources

```bash
ideaforge sources             # which sources are on and ready
```

| Source | Needs |
|---|---|
| `paste` | `.md`/`.txt` files in `ideaforge-data/paste/`. One entry per paragraph; the first URL in an entry is its link; an optional first line `query: ...` ties a file to the search you typed. Lines starting with `%` are comments. |
| `hn` | Nothing (public Algolia API). |
| `reddit` | Nothing, but Reddit often refuses anonymous clients. That's reported, not fatal. |
| `searxng` | Your own instance with JSON output on; set `searxng_url`. |
| `brave` | `BRAVE_API_KEY` |
| `tavily` | `TAVILY_API_KEY` |
| `trends` | Download "Interest over time" CSVs from Google Trends and list them in `trends_files`. |

Per-run limits (`max_ideas`, `max_llm_calls`, `max_searches`, `queries_per_idea`, `results_per_query`) are in `config.json`. Limits count calls, not dollars, so they work the same on a subscription and an API key.

## How a run works

```
profile ─► signals (a few searches) ─► generate ideas ─► per idea: research ─► score ─► critic
                                                                                     │
          dashboard + briefs ◄── 7-day plan for the top idea ◄── verdict: alive / parked / killed
```

The model only ever returns JSON. ideaforge validates it, drops citations to evidence that doesn't exist, applies the rules in `src/scoring.rs` and writes the ledger itself. An idea is **alive** at 60+ points with cited demand and no open kill; **killed** when a kill criterion is backed by evidence (or, for constraint and budget kills, by your profile); **parked** otherwise.

## Results and limits, honestly

- The tests (85, all offline with a fake model, fake search and a fake HTTP client) and the demo show that the machinery works: scoring, checkpoints, resume, source failures, the guardrail, the reports. They don't show that the verdicts are *right*. That depends on the model and on the evidence you can get.
- The `claude-cli` backend was smoke-tested with one real `validate` run on a small model (no web sources, so the idea was parked, as it should be). No numbers about idea quality are claimed.
- The model reads only titles and snippets from search results, not whole pages. Thin evidence gives thin scores; that's by design, but it means "parked" is common.
- Evidence can be wrong, old or written to sell something. Check every cited link before you act.
- Reddit and some engines block anonymous automated clients. Paste mode is the fallback for any market.
- The guardrail catches common phrasings of scraping and cold outreach. It's a safety net, not a legal review.

## Roadmap

Re-check a killed idea with fresh evidence · record the 7-day test's real results and re-score · automatic trend feeds for `invent` · compare one idea across two markets.

## Credits

Inspired by rcgeorge23/business-idea-lab. No code, prompts or text were copied; see [CREDITS.md](CREDITS.md).

MIT licensed. See [LICENSE](LICENSE).
