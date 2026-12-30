#!/usr/bin/env python3
"""Custom AnyTop dashboard. Replace collect() with your own data.

  python3 this_file.py --preview   # print one frame as text
  python3 this_file.py             # open it in a terminal

The example reads two files in run/:
  state.json     {"state": "running", "done": 52, "total": 120, "failed": 3,
                  "workers": [{"name": "east", "jobs": 30, "state": "running"}]}
  samples.jsonl  {"queue": 14, "event": "east restarted"}   one line per sample, event optional
"""
import json
from pathlib import Path
import sys

sys.path.insert(0, "@ANYTOP_SCRIPTS@")
from anytop_watch import Tail, finite, log, metric, remove, run_dashboard, status, table  # noqa: E402

RUN = Path(__file__).resolve().parent / "run"
LEVELS = {"running": "ok", "complete": "ok", "failed": "error"}
samples = Tail(RUN / "samples.jsonl")  # Yields the whole file once, then only new lines.


def new_samples():
    """Optional data: if it is missing or a line is broken, the other panels still work."""
    try:
        lines = list(samples.lines())
    except FileNotFoundError:
        return
    for line in lines:
        try:
            sample = json.loads(line)
        except ValueError:
            continue
        if isinstance(sample, dict):
            yield sample


def alert(state):
    """Shown above the progress bar, so only for what needs attention."""
    failed = state.get("failed", 0)
    if state["state"] == "failed":
        return f"Stopped after {state['done']:,} jobs, {failed:,} failed."
    return f"{failed:,} job{'s' * (failed != 1)} failed." if failed else ""


def collect():
    """Called every interval. Read the task's data; never change it.

    A status or table replaces the previous one. A metric adds a point and a log adds
    a line, so return those only for new data. Raising is safe: the last values stay
    on screen, marked unavailable.
    """
    state = json.loads((RUN / "state.json").read_text(encoding="utf-8"))
    trend = []
    for sample in new_samples():
        waiting = finite(sample.get("queue"))  # None unless it is a usable number.
        if waiting is not None:
            trend.append(metric("03 Queue", waiting, "jobs"))
        if sample.get("event"):
            trend.append(log("04 Events", sample["event"]))
    problem = alert(state)
    level = LEVELS.get(state["state"], "warn")
    workers = [[w.get("name"), w.get("jobs"), w.get("state")] for w in state.get("workers", [])]
    return [
        status("01 Status", state["state"].upper(), level="warn" if problem and level == "ok" else level,
               current=state["done"], total=state.get("total"), unit="jobs", message=problem),
        table("02 Workers", ["Worker", "Jobs finished", "State"], workers, meters=[1]) if workers else remove("02 Workers"),
        *trend,
    ]


if __name__ == "__main__":
    # panels="none" gives the task the whole screen; "cpu,mem" keeps only those two.
    sys.exit(run_dashboard(collect, title="My task", interval=2, panels="cpu,mem,net,proc,disks,gpu"))
