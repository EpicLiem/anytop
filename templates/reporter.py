"""Drop-in progress reporter for Python tasks. Copy this file into your project.

    from reporter import Reporter

    with Reporter("runs/exp1", total=1000, unit="steps") as report:
        for step in range(1000):
            loss = work()
            report.update(step + 1, loss=loss)

Watch it with: anytop watch runs/exp1

Writes one small status.json, replaced atomically. Standard library only. Call it
from one process; workers should send their results to it.
"""
from collections import deque
import json
import math
import os
from pathlib import Path
import socket
import time


class Reporter:
    def __init__(self, run_directory, total=0, unit="items", initial=0, every=1.0):
        """initial: items already finished when resuming. every: seconds between writes."""
        self.path = Path(run_directory) / "status.json"
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.every, self.last_write = every, 0
        self.history, self.measured = {}, set()
        self.status = dict(state="running", done=initial, initial=initial, total=total, unit=unit, message="",
                           pid=os.getpid(), host=socket.gethostname(), started=time.time(), metrics={}, workers=[])
        self.write()

    def update(self, done=None, *, total=None, message=None, workers=None, **metrics):
        """message: the current step, shown if the task fails or stops updating. Keyword numbers become graphs.
        workers: list of dicts, one table row each; a done and total pair becomes a bar."""
        if done is not None:
            self.status["done"] = done
        if total is not None:
            self.status["total"] = total
        if message is not None:
            self.status["message"] = str(message)
        if workers is not None:
            self.status["workers"] = workers
        for name, value in metrics.items():
            value = float(value)  # Accepts NumPy scalars and one-element tensors.
            if math.isfinite(value):
                self.status["metrics"][name] = value
                self.measured.add(name)
        if time.monotonic() - self.last_write >= self.every:
            self.write()

    def write(self):
        # Only numbers reported since the last write are new readings.
        for name in self.measured:
            self.history.setdefault(name, deque(maxlen=240)).append(self.status["metrics"][name])
        self.measured.clear()
        self.last_write = time.monotonic()
        data = {**self.status, "updated": time.time(), "history": {k: list(v) for k, v in self.history.items()}}
        temporary = self.path.with_name(f".status.{os.getpid()}")
        try:
            temporary.write_text(json.dumps(data, default=str), encoding="utf-8")
            temporary.replace(self.path)
        except OSError:
            pass  # A full disk or a network blip must not end the task.

    def close(self, state="complete", message=None):
        """message: what went wrong, for a failed state."""
        self.status["state"] = state
        if message is not None:
            self.status["message"] = str(message)
        self.write()

    def __enter__(self):
        return self

    def __exit__(self, kind, error, _traceback):
        if kind is None or kind is SystemExit and error.code in (None, 0):
            if self.status["state"] == "running":  # Keep what an explicit close() reported.
                self.close()
        elif kind is KeyboardInterrupt:
            self.close("cancelled", "Interrupted from the keyboard.")
        else:
            self.close("failed", f"{kind.__name__}: {error}".removesuffix(": "))
        return False
