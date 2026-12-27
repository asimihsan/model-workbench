"""A small SQLite delivery server for the replay identity conformance case."""

import os
import sqlite3
from contextlib import closing
from multiprocessing.connection import Connection
from pathlib import Path


def serve(path: Path, variant: str, channel: Connection) -> None:
    if variant not in {"bound", "unbound"}:
        raise ValueError("Unknown acknowledgment policy")
    with closing(channel), closing(sqlite3.connect(path, timeout=2)) as database:
        fresh = not database.execute(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'delivery'"
        ).fetchone()
        if fresh:
            with database:
                database.execute(
                    """CREATE TABLE delivery(
                        singleton INTEGER PRIMARY KEY CHECK(singleton = 1),
                        generation INTEGER NOT NULL,
                        cursor INTEGER NOT NULL,
                        reset TEXT NOT NULL
                    )"""
                )
                database.execute("INSERT INTO delivery VALUES (1, 0, 1, 'Unrequested')")
        connected = fresh
        channel.send(("ready", os.getpid()))
        while True:
            message = channel.recv()
            command, *args = message
            if command == "stop":
                channel.send(("stopped",))
                return
            if command == "connect":
                if connected or args:
                    raise ValueError("Unexpected reconnect")
                connected = True
                channel.send(("connected",))
                continue
            if not connected:
                raise ValueError("Delivery command requires a connection")

            generation, cursor, reset = database.execute(
                "SELECT generation, cursor, reset FROM delivery WHERE singleton = 1"
            ).fetchone()
            if command == "request_reset" and not args and reset == "Unrequested":
                with database:
                    database.execute("UPDATE delivery SET reset = 'Requested' WHERE singleton = 1")
                channel.send(("reset_requested",))
            elif command == "accept_reset" and not args and reset == "Requested":
                with database:
                    database.execute(
                        """UPDATE delivery SET generation = generation + 1,
                        cursor = 0, reset = 'Accepted' WHERE singleton = 1"""
                    )
                channel.send(("reset_persisted",))
            elif command == "next" and not args:
                if cursor >= 2:
                    channel.send(("end",))
                else:
                    channel.send(("event", generation, cursor + 1))
            elif command == "confirm" and len(args) == 2:
                reported_generation, position = args
                if position not in {1, 2}:
                    raise ValueError("Unknown confirmation position")
                if variant == "bound" and reported_generation != generation:
                    channel.send(("ack", "rejected"))
                    continue
                with database:
                    database.execute(
                        "UPDATE delivery SET cursor = MAX(cursor, ?) WHERE singleton = 1",
                        (position,),
                    )
                channel.send(("ack", "accepted"))
            else:
                raise ValueError(f"Unexpected delivery command: {command}")
