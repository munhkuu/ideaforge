# Publishing ideaforge

Nothing has been pushed. Run these yourself when you're ready.

The name `munhkuu/ideaforge` was free when checked on 2026-11-27 (`gh repo view munhkuu/ideaforge` returned "Could not resolve to a Repository").

**Description** (GitHub "About"):

> An evidence-first lab that tries to kill your business ideas before you build them: kill criteria, cited score cards, a critic pass and a 7-day test plan. Runs on Claude Code, the Anthropic API or local models.

**Topics:** business-ideas, startup, market-research, llm, ai-agents, claude, validation, entrepreneurship, idea-validation, python

```bash
cd ~/Projects/ideaforge
gh repo create munhkuu/ideaforge --public --source . --remote origin --description "An evidence-first lab that tries to kill your business ideas before you build them: kill criteria, cited score cards, a critic pass and a 7-day test plan. Runs on Claude Code, the Anthropic API or local models." --push
gh repo edit munhkuu/ideaforge --add-topic business-ideas,startup,market-research,llm,ai-agents,claude,validation,entrepreneurship,idea-validation,python
git tag -a v0.1.0 -m "v0.1.0" && git push origin v0.1.0
gh release create v0.1.0 --title "v0.1.0" --notes-file CHANGELOG.md
```

Optional: `ASK-AUTHOR.md` is a polite issue asking rcgeorge23 to add a license to business-idea-lab. Post it on that repo by hand if you want to.
