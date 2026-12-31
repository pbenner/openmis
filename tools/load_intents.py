"""Private disk-backed mutation journal; persist the exact retry before sending it."""

import json
import os
import sqlite3
import time
from pathlib import Path

TERMINAL = {"completed", "failed", "cancelled", "rejected"}


class Journal:
    def __init__(self, path, *, reopen=False):
        self.path = Path(path)
        if not self.path.is_absolute() or self.path.is_symlink():
            raise ValueError("An absolute private intent journal is required")
        if not reopen:
            fd = os.open(self.path, os.O_CREAT | os.O_EXCL | os.O_WRONLY, 0o600)
            os.close(fd)
        elif not self.path.is_file() or self.path.stat().st_mode & 0o077:
            raise ValueError("An existing private intent journal is required")
        self.db = sqlite3.connect(self.path)
        self.db.row_factory = sqlite3.Row
        self.db.execute("PRAGMA journal_mode=WAL")
        self.db.execute("PRAGMA synchronous=FULL")
        self.db.execute("PRAGMA cache_size=-4096")
        if not reopen:
            self.db.executescript("""
                CREATE TABLE intent (
                    key TEXT PRIMARY KEY, session INTEGER NOT NULL,
                    target TEXT NOT NULL, revision TEXT NOT NULL,
                    body TEXT NOT NULL, phase TEXT NOT NULL,
                    operation_id TEXT UNIQUE, state TEXT NOT NULL DEFAULT 'uncertain',
                    canonical_verified INTEGER NOT NULL DEFAULT 0,
                    began_ns INTEGER NOT NULL, acknowledged_ns INTEGER, finished_ns INTEGER);
                CREATE INDEX target_state ON intent(target,state);
            """)

    def begin(self, value):
        if self.reserved(value["target"]):
            raise ValueError("Load target remains reserved by unresolved work")
        with self.db:
            self.db.execute(
                "INSERT INTO intent(key,session,target,revision,body,phase,began_ns) VALUES(?,?,?,?,?,?,?)",
                (
                    value["key"],
                    value["session"],
                    value["target"],
                    value["revision"],
                    json.dumps(value["body"], sort_keys=True),
                    value["phase"],
                    time.monotonic_ns(),
                ),
            )

    def get(self, key):
        row = self.db.execute("SELECT * FROM intent WHERE key=?", (key,)).fetchone()
        if row is None:
            raise ValueError("Unknown load intent")
        value = dict(row)
        value["body"] = json.loads(value["body"])
        return value

    def reserved(self, target):
        return (
            self.db.execute(
                "SELECT 1 FROM intent WHERE target=? AND state IN ('uncertain','acknowledged') LIMIT 1",
                (target,),
            ).fetchone()
            is not None
        )

    def acknowledge(self, key, operation_id):
        row = self.get(key)
        if (
            not isinstance(operation_id, str)
            or not operation_id
            or row["operation_id"] not in (None, operation_id)
        ):
            raise ValueError("Mutation acknowledgement changed operation identity")
        try:
            with self.db:
                self.db.execute(
                    "UPDATE intent SET operation_id=?,state=CASE WHEN state='uncertain' THEN 'acknowledged' ELSE state END,"
                    "acknowledged_ns=coalesce(acknowledged_ns,?) WHERE key=?",
                    (operation_id, time.monotonic_ns(), key),
                )
        except sqlite3.IntegrityError:
            raise ValueError("Distinct mutation intents share one operation identity") from None

    def finish(self, key, state, *, canonical_verified):
        row = self.get(key)
        if state not in TERMINAL or type(canonical_verified) is not bool:
            raise ValueError("A terminal observed mutation state is required")
        if state == "completed" and (not canonical_verified or row["operation_id"] is None):
            raise ValueError(
                "Completed load mutations require acknowledgement and canonical readback"
            )
        if row["state"] in TERMINAL and (
            row["state"] != state or bool(row["canonical_verified"]) != canonical_verified
        ):
            raise ValueError("Terminal mutation outcome changed")
        with self.db:
            self.db.execute(
                "UPDATE intent SET state=?,canonical_verified=?,finished_ns=coalesce(finished_ns,?) WHERE key=?",
                (state, canonical_verified, time.monotonic_ns(), key),
            )

    def pending(self):
        # Iterate keys; callers update this connection between rows without
        # buffering an unbounded load run in process memory.
        for row in self.db.execute(
            "SELECT key FROM intent WHERE state IN ('uncertain','acknowledged') ORDER BY rowid"
        ):
            yield self.get(row["key"])

    def summary(self):
        value = dict.fromkeys(["uncertain", "acknowledged", *sorted(TERMINAL)], 0)
        value.update(
            {
                row["state"]: row["n"]
                for row in self.db.execute("SELECT state,count(*) AS n FROM intent GROUP BY state")
            }
        )
        value["total"] = sum(value.values())
        value["acknowledged_total"] = self.db.execute(
            "SELECT count(*) FROM intent WHERE operation_id IS NOT NULL"
        ).fetchone()[0]
        value["canonical_readbacks"] = self.db.execute(
            "SELECT count(*) FROM intent WHERE canonical_verified=1"
        ).fetchone()[0]
        return value

    def close(self, *, checkpoint=True):
        try:
            if checkpoint:
                self.db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
        finally:
            self.db.close()

    def __enter__(self):
        return self

    def __exit__(self, exc_type, *_args):
        # A verification traceback can retain a partially consumed cursor.
        # A forced checkpoint on that connection would mask the original
        # failure with SQLITE_LOCKED. Committed rows remain durable in the WAL.
        self.close(checkpoint=exc_type is None)
