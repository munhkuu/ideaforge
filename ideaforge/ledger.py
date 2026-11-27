"""SQLite ledger. The program writes it, never the model, and every write is committed at once.

Tables:
  runs      one row per run (mode, status, counters)
  stages    checkpoints: one row per finished unit of work, keyed per run
  ideas     candidate ideas with their latest verdict and score card
  evidence  search results and pasted notes, cited by id (E<n>)
  events    a log of what happened during a run, including source failures
"""

from __future__ import annotations

import json
import sqlite3
from datetime import datetime, timezone
from pathlib import Path
from typing import Any

SCHEMA = """
CREATE TABLE IF NOT EXISTS runs (
    id TEXT PRIMARY KEY,
    mode TEXT NOT NULL,
    profile TEXT NOT NULL,
    seed TEXT NOT NULL DEFAULT '',
    status TEXT NOT NULL,
    backend TEXT NOT NULL,
    model TEXT NOT NULL,
    started TEXT NOT NULL,
    updated TEXT NOT NULL,
    llm_calls INTEGER NOT NULL DEFAULT 0,
    searches INTEGER NOT NULL DEFAULT 0,
    note TEXT NOT NULL DEFAULT ''
);
CREATE TABLE IF NOT EXISTS stages (
    run_id TEXT NOT NULL,
    key TEXT NOT NULL,
    output TEXT NOT NULL,
    updated TEXT NOT NULL,
    PRIMARY KEY (run_id, key)
);
CREATE TABLE IF NOT EXISTS ideas (
    run_id TEXT NOT NULL,
    slug TEXT NOT NULL,
    title TEXT NOT NULL,
    data TEXT NOT NULL,
    verdict TEXT NOT NULL DEFAULT 'pending',
    score REAL,
    updated TEXT NOT NULL,
    PRIMARY KEY (run_id, slug)
);
CREATE TABLE IF NOT EXISTS evidence (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    run_id TEXT NOT NULL,
    slug TEXT NOT NULL,
    source TEXT NOT NULL,
    query TEXT NOT NULL,
    url TEXT NOT NULL,
    title TEXT NOT NULL,
    snippet TEXT NOT NULL,
    added TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS events (
    run_id TEXT NOT NULL,
    ts TEXT NOT NULL,
    level TEXT NOT NULL,
    message TEXT NOT NULL
);
"""


def now() -> str:
    return datetime.now(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


class Ledger:
    def __init__(self, path: Path):
        path.parent.mkdir(parents=True, exist_ok=True)
        self.path = path
        self.db = sqlite3.connect(str(path))
        self.db.row_factory = sqlite3.Row
        self.db.executescript(SCHEMA)
        self.db.commit()

    def close(self) -> None:
        self.db.close()

    def _write(self, sql: str, args: tuple = ()) -> sqlite3.Cursor:
        cur = self.db.execute(sql, args)
        self.db.commit()
        return cur

    # runs ---------------------------------------------------------------
    def create_run(self, run_id: str, mode: str, profile: str, seed: str, backend: str, model: str) -> None:
        stamp = now()
        self._write(
            "INSERT INTO runs (id, mode, profile, seed, status, backend, model, started, updated)"
            " VALUES (?, ?, ?, ?, 'running', ?, ?, ?, ?)",
            (run_id, mode, profile, seed, backend, model, stamp, stamp),
        )

    def get_run(self, run_id: str) -> dict | None:
        row = self.db.execute("SELECT * FROM runs WHERE id = ?", (run_id,)).fetchone()
        return dict(row) if row else None

    def runs(self) -> list[dict]:
        return [dict(r) for r in self.db.execute("SELECT * FROM runs ORDER BY started DESC, id DESC")]

    def latest_unfinished(self) -> dict | None:
        row = self.db.execute(
            "SELECT * FROM runs WHERE status IN ('running', 'paused', 'failed')"
            " ORDER BY started DESC, id DESC LIMIT 1"
        ).fetchone()
        return dict(row) if row else None

    def set_status(self, run_id: str, status: str, note: str = "") -> None:
        self._write(
            "UPDATE runs SET status = ?, note = ?, updated = ? WHERE id = ?",
            (status, note, now(), run_id),
        )

    def bump(self, run_id: str, column: str) -> int:
        if column not in ("llm_calls", "searches"):
            raise ValueError(column)
        self._write(f"UPDATE runs SET {column} = {column} + 1, updated = ? WHERE id = ?", (now(), run_id))
        row = self.db.execute(f"SELECT {column} FROM runs WHERE id = ?", (run_id,)).fetchone()
        return int(row[0])

    # checkpoints --------------------------------------------------------
    def checkpoint(self, run_id: str, key: str) -> Any | None:
        row = self.db.execute(
            "SELECT output FROM stages WHERE run_id = ? AND key = ?", (run_id, key)
        ).fetchone()
        return json.loads(row["output"]) if row else None

    def save_checkpoint(self, run_id: str, key: str, output: Any) -> None:
        self._write(
            "INSERT OR REPLACE INTO stages (run_id, key, output, updated) VALUES (?, ?, ?, ?)",
            (run_id, key, json.dumps(output, ensure_ascii=False), now()),
        )

    def checkpoints(self, run_id: str) -> list[str]:
        return [r["key"] for r in self.db.execute(
            "SELECT key FROM stages WHERE run_id = ? ORDER BY updated, key", (run_id,)
        )]

    # ideas --------------------------------------------------------------
    def upsert_idea(self, run_id: str, idea: dict, verdict: str = "pending", score: float | None = None) -> None:
        self._write(
            "INSERT OR REPLACE INTO ideas (run_id, slug, title, data, verdict, score, updated)"
            " VALUES (?, ?, ?, ?, ?, ?, ?)",
            (run_id, idea["slug"], idea["title"], json.dumps(idea, ensure_ascii=False), verdict, score, now()),
        )

    def ideas(self, run_id: str | None = None) -> list[dict]:
        """Ideas of one run, or the newest version of every idea across all runs."""
        if run_id:
            rows = self.db.execute(
                "SELECT * FROM ideas WHERE run_id = ? ORDER BY rowid", (run_id,)
            ).fetchall()
        else:
            rows = self.db.execute("SELECT * FROM ideas ORDER BY updated, rowid").fetchall()
        newest: dict[str, dict] = {}
        for row in rows:
            item = json.loads(row["data"])
            item.update(run_id=row["run_id"], verdict=row["verdict"], score=row["score"])
            newest.pop(row["slug"], None)  # keep insertion order = newest last
            newest[row["slug"]] = item
        return list(newest.values())

    # evidence -----------------------------------------------------------
    def add_evidence(self, run_id: str, slug: str, source: str, query: str, url: str, title: str, snippet: str) -> int:
        existing = self.db.execute(
            "SELECT id FROM evidence WHERE run_id = ? AND slug = ? AND url = ? AND snippet = ?",
            (run_id, slug, url, snippet),
        ).fetchone()
        if existing:
            return int(existing["id"])
        cur = self._write(
            "INSERT INTO evidence (run_id, slug, source, query, url, title, snippet, added)"
            " VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            (run_id, slug, source, query, url, title, snippet, now()),
        )
        return int(cur.lastrowid)

    def evidence(self, run_id: str, slug: str | None = None) -> list[dict]:
        if slug is None:
            rows = self.db.execute("SELECT * FROM evidence WHERE run_id = ? ORDER BY id", (run_id,))
        else:
            rows = self.db.execute(
                "SELECT * FROM evidence WHERE run_id = ? AND slug = ? ORDER BY id", (run_id, slug)
            )
        return [dict(r) for r in rows]

    def evidence_by_id(self, ids: list[int]) -> dict[int, dict]:
        if not ids:
            return {}
        marks = ",".join("?" for _ in ids)
        rows = self.db.execute(f"SELECT * FROM evidence WHERE id IN ({marks})", tuple(ids))
        return {int(r["id"]): dict(r) for r in rows}

    # events -------------------------------------------------------------
    def log(self, run_id: str, level: str, message: str) -> None:
        self._write(
            "INSERT INTO events (run_id, ts, level, message) VALUES (?, ?, ?, ?)",
            (run_id, now(), level, message),
        )

    def events(self, run_id: str) -> list[dict]:
        return [dict(r) for r in self.db.execute(
            "SELECT * FROM events WHERE run_id = ? ORDER BY rowid", (run_id,)
        )]
