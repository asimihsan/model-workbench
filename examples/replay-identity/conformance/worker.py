"""Run the SQLite server through bounded process and command barriers."""

import multiprocessing
import signal
from pathlib import Path

from replay_receiver import serve


class Worker:
    """Own one spawned process and its synchronous command channel."""

    def __init__(self, path: Path, variant: str, deadline: float = 5) -> None:
        context = multiprocessing.get_context("spawn")
        self.channel, remote = context.Pipe()
        self.process = context.Process(target=serve, args=(path, variant, remote))
        self.deadline = deadline
        self.exitcode = None
        try:
            try:
                self.process.start()
            finally:
                remote.close()
            self.pid = self.process.pid
            if self.receive() != ("ready", self.pid):
                raise ValueError("Wrong ready barrier")
        except BaseException:
            self.close()
            raise

    def receive(self) -> object:
        if not self.channel.poll(self.deadline):
            raise TimeoutError("SQLite receiver did not reach its barrier")
        return self.channel.recv()

    def call(self, *message: str | int) -> object:
        if not self.process.is_alive() or self.channel.poll(0):
            raise ValueError("SQLite receiver is not waiting for a command")
        self.channel.send(message)
        return self.receive()

    def crash(self) -> None:
        if not self.process.is_alive() or self.channel.poll(0):
            raise ValueError("SQLite receiver is not parked at the crash boundary")
        self.process.kill()
        self.process.join(self.deadline)
        if self.process.exitcode is None:
            raise TimeoutError("SQLite receiver did not exit after SIGKILL")
        if self.process.exitcode != -signal.SIGKILL:
            raise ValueError("The operating system did not confirm SIGKILL")
        self.exitcode = self.process.exitcode

    def close(self) -> None:
        try:
            if self.process.is_alive():
                self.process.kill()
                self.process.join(self.deadline)
                if self.process.is_alive():
                    raise TimeoutError("SQLite receiver did not exit")
        finally:
            self.channel.close()
            if not self.process.is_alive():
                self.process.close()

    def stop(self) -> None:
        if self.exitcode is not None:
            return
        if self.call("stop") != ("stopped",):
            raise ValueError("Wrong stop barrier")
        self.process.join(self.deadline)
        if self.process.exitcode is None:
            raise TimeoutError("SQLite receiver did not finish before the deadline")
        if self.process.exitcode != 0:
            raise ValueError("SQLite receiver did not finish cleanly")
