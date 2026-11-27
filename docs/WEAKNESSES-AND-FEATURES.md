# Weaknesses of the old lab, and what ideaforge does instead

ideaforge is a clean-room rewrite. It was inspired by
[rcgeorge23/business-idea-lab](https://github.com/rcgeorge23/business-idea-lab),
an evidence-first loop that tries to kill business ideas before you spend money
on them. That repo has no license, so ideaforge copies none of its code, prompts,
templates or text. It keeps the core idea (kill ideas with evidence, keep a
ledger, run an adversarial critic) and fixes the problems we hit while using it.

## Weaknesses we hit

| # | Weakness | Why it matters | Fix in ideaforge |
|---|---|---|---|
| W1 | **Search gets blocked.** The worker scraped search engines from inside the agent. Bing with a country filter returned nothing; other engines answered 429, 403 or a CAPTCHA. One run produced 0 candidates. | A run with no evidence is wasted time and usage. Some markets (small countries, non-English) are hit hardest. | Search is a pluggable layer in ideaforge itself, not the agent's browser. Sources: self-hosted SearXNG, Brave and Tavily APIs (your key), Reddit and Hacker News public JSON APIs, a Google Trends CSV export, and a **paste mode**: you paste page-1 results from your own browser into a text file. Every response is cached on disk and rate-limited per source. If one source fails, the run carries on with the rest and the report says which ones failed. |
| W2 | **The runner crashes on `is_error` results** (usage limit, network drop) and the whole run is lost. | On a subscription, hitting the 5-hour limit is normal. Losing 15 minutes of work each time is not. | Each stage writes a checkpoint. LLM calls retry with exponential backoff, and a usage-limit error pauses the run instead of failing it. `ideaforge resume` picks up at the first unfinished stage. |
| W3 | **Results must be committed by hand**, or the next run refuses to start (dirty-tree check). | Easy to forget, and the agent can't commit for you. | The ledger is a local SQLite file written by the program, not by the agent. Nothing depends on git. Every change is saved as it happens. |
| W4 | **Market rules are hard-coded** per country in the agent's instructions file. Switching to another country meant editing the instructions on a separate branch. | One user, one market, one branch. Nobody else can use it without editing prompts. | A **profile** (country, city, languages, budget, constraints) drives the prompts. Several profiles can live side by side. |
| W5 | **Needs OpenCode**, or a home-made wrapper to run on a Claude subscription. | Extra setup, and the wrapper was fragile. | Built-in backends: Claude Code CLI (`claude -p`, your subscription), Anthropic API, and any OpenAI-compatible endpoint (OpenAI, Ollama, LM Studio, vLLM). A `fake` backend runs the tests. |
| W6 | **One way in.** The loop only searched for its own ideas. Your own ideas had to be dropped into an intake folder as notes. | Most people already have an idea and want it attacked. | Three modes: *invent*, *niche dig*, *validate mine*. |
| W7 | **Heavy method.** Twelve dimensions, schema versions, legacy cards, many Markdown files the agent must read every run. | Costly in tokens and hard for a newcomer to follow. | One short scorecard with six weighted criteria, plus kill criteria. The rules live in code and are tested. |
| W8 | **The agent edits files directly**, and a validator checks them afterwards. | A model mistake can corrupt the ledger. | The model only returns JSON. The program validates it and writes the ledger. Bad JSON is retried, then the stage is marked failed. |
| W9 | **USD cost cap** is meaningless on a subscription ("cost: unknown"). | False sense of control. | Limits are counted in LLM calls and search requests, which work on every backend. |
| W10 | **No onboarding.** You read a 400-line README before the first run. | People give up. | `ideaforge init` asks the questions and saves the profile. |

## Features, ranked by value

Value = how much it helps a solo founder decide what to test next, divided by
build cost. The top seven make up v0.1.0.

| Rank | Feature | What it does |
|---|---|---|
| 1 | **Kill-first scoring** | Hard kill criteria (any one kills the idea) and a weighted score card: demand evidence 25, willingness to pay 20, competition gap 15, reach 15, your unfair advantage 15, legal/visa fit 10. Every score must cite evidence (a URL or a pasted note ID) or it is marked a **guess**, and guesses count for half. Threshold to stay *alive*: 60/100 and no kill. |
| 2 | **Evidence sources that don't get blocked** | Pluggable search (paste, Reddit, Hacker News, SearXNG, Brave, Tavily, Google Trends CSV) with an on-disk cache and per-source rate limits. Failures are reported, never fatal. |
| 3 | **Resumable runs** | Checkpoint per stage (generate → research → score → critique → report), retry with backoff, auto-saved SQLite ledger, `ideaforge resume`. |
| 4 | **Guided start** | `ideaforge init` asks country/city, niche or "surprise me", budget, hours per week, skills, languages and hard constraints (e.g. visa limits, no physical inventory). Saves a profile. |
| 5 | **Three idea modes** | `invent` (trends × profile), `dig "<niche>"` (pains inside a niche you name), `validate "<your idea>"` (the lab tries to kill it). |
| 6 | **Backends** | `claude-cli` (subscription), `anthropic` (API, default model `claude-sonnet-5-5`), `openai` (any OpenAI-compatible URL, including local models), `fake` (tests and demo). |
| 7 | **Outputs** | A self-contained HTML dashboard (alive / parked / killed, with reasons and evidence links), a one-page brief per surviving idea, and a 7-day cheapest-test plan for the top idea. |
| 8 | Adversarial critic as a separate call | A second prompt whose only job is to find the strongest reason the idea fails. It can lower scores or kill. (Built into v0.1.0 as part of the scoring stage.) |
| 9 | Re-check a killed idea | Re-run one killed idea with fresh evidence to catch false kills. *Roadmap.* |
| 10 | Record real-world results | Log the outcome of the 7-day test (signups, replies, pre-orders) and re-score. *Roadmap.* |
| 11 | Trend feeds | Pull Google Trends, Product Hunt and GitHub trending automatically for *invent* mode. *Roadmap.* |
| 12 | Multi-profile comparison | Compare the same idea across two cities or markets. *Roadmap.* |

## Guardrail (not optional)

ideaforge never harvests email addresses or phone numbers and never sends
messages. Cold commercial email is illegal in South Korea (Act on Promotion of
Information and Communications Network Utilization, Article 50) and in many
other places (EU GDPR/ePrivacy, Canada's CASL). Customer-discovery features stop
at **drafting** interview questions and community posts. You read them, edit
them and post them yourself, where the community rules allow it.
