# Publishing ideaforge

v0.1.0 (Python) is public at https://github.com/munhkuu/ideaforge. v0.2.0 (the Rust rewrite) is committed locally and **not pushed**. Run these yourself when you're ready:

```bash
cd ~/Projects/ideaforge
git push origin master
gh repo edit munhkuu/ideaforge --remove-topic python --add-topic rust,cli
git tag -a v0.2.0 -m "v0.2.0: Rust rewrite" && git push origin v0.2.0
gh release create v0.2.0 --title "v0.2.0: Rust rewrite" --notes "Rewritten in Rust: one self-contained binary, same features and workspace files as 0.1.0. See CHANGELOG.md."
```

**Description** (GitHub "About"):

> An evidence-first lab that tries to kill your business ideas before you build them: kill criteria, cited score cards, a critic pass and a 7-day test plan. Runs on Claude Code, the Anthropic API or local models.

Optional: `ASK-AUTHOR.md` is a polite issue asking rcgeorge23 to add a license to business-idea-lab. Post it on that repo by hand if you want to.
