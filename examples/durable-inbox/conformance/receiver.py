"""SQLite target for the lab. No model, step number, or expected result enters here."""

import sqlite3
from contextlib import closing
from multiprocessing.connection import Connection
from pathlib import Path

from inbox_records import Disposition


def deliver(db: sqlite3.Connection, request: str) -> Disposition:
    db.execute("BEGIN IMMEDIATE")
    try:
        added = db.execute(
            "INSERT INTO inbox(id) VALUES(?) ON CONFLICT(id) DO NOTHING", (request,)
        ).rowcount
        if added == 1:
            db.execute("INSERT INTO effects(request) VALUES(?)", (request,))
        db.execute("COMMIT")
    except BaseException:
        if db.in_transaction:
            db.execute("ROLLBACK")
        raise
    return "applied" if added == 1 else "deduplicated"


def deliver_split(db: sqlite3.Connection, request: str, port: Connection) -> Disposition | None:
    if db.execute("SELECT 1 FROM inbox WHERE id = ?", (request,)).fetchone():
        return "deduplicated"
    # The connection is in autocommit mode. Either insert becomes visible
    # to an independent reader before the next command is received.
    db.execute("INSERT INTO effects(request) VALUES(?)", (request,))
    port.send(("effect_committed", request))
    decision = port.recv()
    if decision == ("stop",):
        return None
    if decision != ("record_marker",):
        raise RuntimeError("expected record_marker")
    db.execute("INSERT INTO inbox(id) VALUES(?)", (request,))
    return "applied"


def serve(path: Path, variant: str, port: Connection) -> None:
    with closing(port), closing(sqlite3.connect(path, isolation_level=None, timeout=2)) as db:
        db.execute("PRAGMA synchronous=FULL")
        # The actual business operation appends one row, with no uniqueness
        # constraint on request.
        db.execute(
            "CREATE TABLE IF NOT EXISTS effects(seq INTEGER PRIMARY KEY, request TEXT NOT NULL)"
        )
        temp = {"durable": "", "volatile": "TEMP ", "split": ""}[variant]
        db.execute(f"CREATE {temp}TABLE IF NOT EXISTS inbox(id TEXT PRIMARY KEY NOT NULL)")
        port.send(("ready",))
        while True:
            command = port.recv()
            if command == ("stop",):
                return
            if len(command) != 2 or command[0] != "deliver":
                raise RuntimeError("expected deliver")
            request = command[1]
            result = (
                deliver_split(db, request, port) if variant == "split" else deliver(db, request)
            )
            if result is None:
                return
            # Only test instrumentation travels on this channel. No ACK has
            # been released. Delivering the same request uses the same handler.
            port.send(("parked", request, result))
            decision = port.recv()
            if decision == ("stop",):
                return
            if decision == ("discard",):
                continue  # no reply delivered, same connection remains live
            if decision != ("release",):
                raise RuntimeError("expected release")
            port.send(("ack", request))
