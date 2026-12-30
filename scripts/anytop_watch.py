#!/usr/bin/env python3
"""Watch any long-running task in AnyTop. Read-only; Python standard library only.

  anytop_watch.py RUN_DIR                       # status.json written by templates/reporter.py
  anytop_watch.py -t command RUN_DIR            # a task started with anytop_run.py
  anytop_watch.py --new dashboard my_dash.py    # start a custom dashboard
  anytop_watch.py --new training my-profile.json
  anytop_watch.py -p my-profile.json --check    # show what a profile resolves to, no UI
  anytop_watch.py -p my-profile.json --preview  # print one rendered frame as text

Profile format: docs/profiles.md
"""
import argparse
from collections import deque
import csv
from datetime import datetime
from decimal import Decimal
import hashlib
import json
import math
import os
from pathlib import Path
import re
import select
import shutil
import socket
import stat
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
TEMPLATES = ROOT / "templates"
HEAD_BYTES, TAIL_BYTES = 1 << 20, 8 << 20
MAX_GRAPHS, HISTORY, MAX_ROWS, MAX_CELL = 12, 240, 200, 200
FIELDS = ("done", "total", "initial", "state", "updated", "started", "elapsed", "pid", "host", "message", "unit")
SOURCES = {
    "json": {"path"}, "jsonl": {"path", "rows", "key"}, "csv": {"path", "rows", "key"},
    "log": {"path", "patterns", "show", "key_values"},
    "command": {"argv", "patterns", "timeout_seconds"},
    "files": {"glob"},
}
KEYS = {"title", "description", "theme", "panels", "interval_ms", "refresh_seconds", "stale_seconds", "rate_window_seconds",
        "run_directory", "unit", "sources", "fields", "metrics", "metrics_from", "history_from", "tables", "facts"}
DONE = {"complete", "completed", "done", "finished", "success", "succeeded"}
CANCELLED = {"cancelled", "canceled"}
FAILED = {"failed", "failure", "error", "crashed", "timeout", "killed"} | CANCELLED
STARTERS = {"dashboard": "Python starter for derived values and custom panels (--new only)",
            "experiment": "Python starter comparing variants with a baseline on score, cost and regressions (--new only)"}
SNAPSHOTS = {"json", "command"}  # Each poll replaces the last one; other sources accumulate.


class ProfileError(ValueError):
    pass


# ---------------------------------------------------------------- small helpers

def finite(value):
    """Number from JSON, CSV or a regex group; None when it is not a finite number."""
    if isinstance(value, bool) or value is None:
        return None
    try:
        value = float(value.replace(",", "") if isinstance(value, str) else value)
    except (TypeError, ValueError, OverflowError):
        return None
    return value if math.isfinite(value) else None


def timestamp(value):
    """Epoch seconds, epoch milliseconds or ISO 8601. Times without a zone are local."""
    number = finite(value)
    if number is not None:
        return number / 1000 if number > 1e11 else number
    if isinstance(value, str):
        try:
            return datetime.fromisoformat(value.strip().replace("Z", "+00:00")).timestamp()
        except (ValueError, OverflowError):
            pass
    return None


def lookup(record, path):
    """Literal (dotted) key first, then a walk through nested objects and arrays."""
    if not isinstance(path, str):
        return path  # Numbers in a profile are constants.
    if isinstance(record, dict) and path in record:
        return record[path]
    for part in path.split("."):
        if isinstance(record, dict) and part in record:
            record = record[part]
        elif isinstance(record, list) and part.isdigit() and int(part) < len(record):
            record = record[int(part)]
        else:
            return None
    return record


def duration(seconds):
    if seconds is None:
        return "—"
    s = max(0, round(seconds))
    if s < 60:
        return f"{s}s"
    if s < 3600:
        return f"{s // 60}m {s % 60:02}s"
    if s < 86400:
        return f"{s // 3600}h {s % 3600 // 60:02}m"
    return f"{s // 86400}d {s % 86400 // 3600:02}h"


def heading(field):
    """Readable label for a raw key: "workers.val_loss" becomes "Val loss"; "lr" stays."""
    name = field.rsplit(".", 1)[-1].replace("_", " ").strip() or field
    return name if len(name) < 3 else name[0].upper() + name[1:]


def memory(size):
    return f"{size / 2**30:.1f} GiB" if size >= 2**30 else f"{size / 2**20:.0f} MiB"


def number(value):
    """Rounded the way AnyTop labels its graphs, so a table and a graph agree."""
    size = abs(value)
    if size and not .001 <= size < 1e12:
        return f"{value:.2e}"
    digits = 0 if size >= 1000 else 1 if size >= 100 else 2 if size >= 10 else 3 if size >= 1 else 4
    shown = f"{value:,.{digits}f}"
    return shown.rstrip("0").rstrip(".") if digits else shown


def counted(count, unit):
    """"1 trial", "2 trials". Units such as "batches" stay as they are."""
    if count == 1 and re.search(r"[^s]s$", unit) and not re.search(r"(ie|che|she|sse|xe)s$", unit):
        unit = unit[:-1]
    return f"{count:,.0f} {unit}"


def text(value, limit=MAX_CELL):
    number = finite(value) if isinstance(value, float) else None
    if value is None:
        value = "—"
    elif number is not None:
        value = f"{number:,.0f}" if number.is_integer() and abs(number) < 1e15 else f"{number:.4g}"
    elif isinstance(value, bool):
        value = "yes" if value else "no"
    elif isinstance(value, int):
        value = f"{value:,}"
    elif isinstance(value, (dict, list)):
        value = json.dumps(value, ensure_ascii=False)
    value = str(value).encode("utf-8", "replace").decode()
    return value if len(value) <= limit else value[:limit - 1] + "…"


def panel_id(value):
    value = "".join(c if c.isprintable() else " " for c in text(value))
    while len(value.encode()) > 120:
        value = value[:-1]
    return value or "—"


def clock(stamp, now):
    """Local time of day, with the weekday or date when it is not today."""
    then, today = datetime.fromtimestamp(stamp), datetime.fromtimestamp(now)
    days = (then.date() - today.date()).days
    return then.strftime("%H:%M" if not days else "%a %H:%M" if days < 7 else "%d %b")


def rate_text(rate, unit):
    """Units per second, minute or hour, whichever reads as a number above one."""
    if rate is None:
        return "—"
    for scale, name in ((1, "s"), (60, "min"), (3600, "h")):
        if rate * scale >= 1 or name == "h":
            value = rate * scale
            return (f"{value:,.0f}" if value >= 100 else f"{value:.3g}") + f" {unit}/{name}"


# Panel builders, also imported by custom dashboards. Names sort panels ("02 Workers").

def status(name, state, fields=(), current=0, total=0, unit="", level="ok", message=""):
    """Full-width header. message: an alert, at most two lines. Leave it out while nothing is wrong.
    level: info, ok, warn or error. fields: dict or pairs, at most 16."""
    pairs = list(fields.items() if isinstance(fields, dict) else fields)[:16]
    count = lambda n: max(0, min(int(finite(n) or 0), 2**63))
    return dict(type="status", id=panel_id(name), state=text(state, 60), level=level, current=count(current),
                total=count(total), unit=text(unit, 30), fields=[[text(k, 60), text(v, 60)] for k, v in pairs],
                message=text(message or "", 400))


def metric(name, value, unit=""):
    """One new point on a graph. Returns None, which is skipped, for a missing value."""
    value = finite(value)
    return None if value is None else dict(type="metric", id=panel_id(name), value=value, unit=text(unit, 30))


def log(name, message):
    """One appended line, so send each event once."""
    return dict(type="log", id=panel_id(name), message=text(message, 1000))


def table(name, columns, rows, meters=()):
    """meters: indexes of columns to draw as bars. "42.0%" fills out of 100; plain numbers
    are scaled to the largest value in the column."""
    return dict(type="table", id=panel_id(name), columns=[text(c) for c in columns],
                rows=[[text(v) for v in row] for row in rows], meters=list(meters))


def remove(name):
    """Take a panel away, for example a table with no rows left. Safe when it is not shown."""
    return dict(type="remove", id=panel_id(name))


# ---------------------------------------------------------------------- sources

class Tail:
    """Incremental line reader that survives truncation, rotation and huge files."""

    def __init__(self, path):
        self.path, self.inode, self.offset, self.partial = path, None, 0, b""
        self.reset, self.resets = False, 0
        self.mark = b""  # The bytes just before offset, to notice a file rewritten in place.
        self.whole = False  # Read every line, even of a huge file, and notice any later edit.
        self.version, self.digest = None, hashlib.blake2b()
        self.final = False  # Set when the writer has ended, so an unfinished last line is complete.

    def lines(self):
        with self.path.open("rb") as source:
            info = os.fstat(source.fileno())
            self.reset = self.inode is not None and (info.st_ino != self.inode or info.st_size < self.offset)
            if self.inode is not None and not self.reset:
                source.seek(self.offset - len(self.mark))
                self.reset = source.read(len(self.mark)) != self.mark
            version = info.st_mtime_ns, info.st_size
            if self.whole and self.inode is not None and not self.reset and version != self.version:
                self.reset = self.edited(source)
            self.version = version
            self.resets += self.reset
            if self.inode is None or self.reset:
                self.inode, self.offset, self.partial = info.st_ino, 0, b""
                self.digest = hashlib.blake2b()
                if info.st_size > HEAD_BYTES + TAIL_BYTES and not self.whole:
                    # Headers and totals sit at the top, current values at the end.
                    yield from self.split(source.read(HEAD_BYTES))
                    source.seek(info.st_size - TAIL_BYTES)
                    source.readline()
                    self.partial = b""
                    self.offset = source.tell()
            source.seek(self.offset)
            while True:
                data = source.read(HEAD_BYTES)
                if not data:
                    break
                self.offset += len(data)
                if self.whole:
                    self.digest.update(data)
                yield from self.split(data)
            source.seek(max(0, self.offset - 256))
            self.mark = source.read(self.offset - source.tell())
            if self.final and self.partial:
                yield from self.split(b"\n")

    def edited(self, source):
        """Whether anything already read has changed since."""
        digest, left = hashlib.blake2b(), self.offset
        source.seek(0)
        while left:
            data = source.read(min(left, HEAD_BYTES))
            if not data:
                break
            digest.update(data)
            left -= len(data)
        return digest.digest() != self.digest.digest()

    def split(self, data):
        # tqdm-style bars redraw with a carriage return instead of a newline.
        *lines, self.partial = re.split(rb"[\r\n]+", self.partial + data)
        if len(self.partial) > HEAD_BYTES:
            self.partial = b""
        for line in lines:
            if line.strip():
                # Spreadsheets start their exports with a byte order mark.
                yield line.decode("utf-8", "replace").removeprefix("\ufeff")


# "acc=0.91" but not "time=12s", "v=1.2.3" or "a.b=1".
KEY_VALUE = re.compile(r"(?<![\w./-])([A-Za-z][\w/-]*)=([-+]?(?:\d+\.?\d*|\.\d+)(?:[eE][-+]?\d+)?)(?![\w.%])")


class Source:
    """poll() returns (records oldest first, freshness timestamp or None, log lines)."""

    def __init__(self, spec, directory):
        self.spec, self.kind, self.directory = spec, spec["type"], directory
        self.patterns = [re.compile(p) for p in spec.get("patterns", [])]
        self.path = directory / Path(spec["path"]).expanduser() if "path" in spec else None
        self.tail = Tail(self.path) if self.kind in ("jsonl", "csv", "log") else None
        self.header = None
        self.previous, self.changed = None, None
        self.found = False
        self.rewritten = False
        self.rows, self.read = {}, 0  # With "rows": every row by key, and how many lines gave them.
        if "rows" in spec:
            self.tail.whole = True  # A count or an average over part of the file would be wrong.

    def poll(self, now):
        if "rows" not in self.spec:
            return getattr(self, self.kind)(now)
        resets = self.tail.resets
        records, stamp, lines = getattr(self, self.kind)(now)
        already = 0
        if self.tail.resets > resets:
            # Programs often rewrite the whole table to add a row; the rows read before are not new.
            already = self.read if len(records) >= self.read else 0
            self.rewritten = True
            self.rows, self.read = {}, 0
        name, key = self.spec["rows"], self.spec.get("key")
        paths = [key] if isinstance(key, str) else key
        result = []
        for record in records:
            # As text, because one writer may say 7 and another "7" for the same item.
            identity = tuple(None if v is None else str(v) for v in (lookup(record, p) for p in paths)) if paths else self.read
            self.rows[identity] = record
            self.read += 1
            result.append({**record, f"{name}_count": len(self.rows)})
        return result[already:], stamp, lines

    def table(self):
        """The rows as they are now, for the merged record."""
        name = self.spec["rows"]
        return {name: list(self.rows.values()), f"{name}_count": len(self.rows)}

    def match(self, lines):
        records = []
        for line in lines:
            record = {}
            for pattern in self.patterns:
                found = pattern.search(line)
                if found:
                    record.update({k: v for k, v in found.groupdict().items() if v is not None})
            if record:
                # Only on lines a pattern recognised; logs are full of unrelated a=1 text.
                values = dict(KEY_VALUE.findall(line)) if self.spec.get("key_values") else {}
                records.append({**record, "values": values} if values else record)
        return records

    def json(self, now):
        with self.path.open(encoding="utf-8-sig") as source:
            record = json.load(source)
        if not isinstance(record, dict):
            raise ValueError("expected a JSON object")
        return [record], self.path.stat().st_mtime, []

    def jsonl(self, now):
        records = []
        for line in self.tail.lines():
            try:
                record = json.loads(line)
            except ValueError:
                continue  # Stray prints are common in metric files.
            if isinstance(record, dict):
                records.append(record)
        return records, self.path.stat().st_mtime, []

    def csv(self, now):
        records, lines = [], list(self.tail.lines())
        if self.tail.reset:  # Also when the file is empty for now: its header will come again.
            self.header = None
        for line in lines:
            row = next(csv.reader([line]), [])
            if self.header is None:
                self.header = [name.strip() for name in row]
            elif len(row) == len(self.header):
                records.append(dict(zip(self.header, row)))
        return records, self.path.stat().st_mtime, []

    def log(self, now):
        lines = [re.sub(r"\x1b\[[0-9;?]*[A-Za-z]", "", line) for line in self.tail.lines()]
        shown = lines[-HISTORY:] if self.spec.get("show", True) else []
        return self.match(lines), self.path.stat().st_mtime, shown

    def command(self, now):
        # A new session keeps ssh and friends from prompting on the dashboard's terminal.
        result = subprocess.run(self.spec["argv"], cwd=self.directory, stdin=subprocess.DEVNULL, capture_output=True,
                                timeout=self.spec.get("timeout_seconds", 10), start_new_session=True)
        output = result.stdout.decode("utf-8", "replace")
        if result.returncode:
            error = result.stderr.decode("utf-8", "replace").strip().splitlines()
            raise ValueError(f"exit {result.returncode}: {error[-1] if error else 'no error output'}")
        if output != self.previous:
            self.previous, self.changed = output, now
        if self.patterns:
            records = self.match(output.splitlines())
        else:
            record = json.loads(output)
            if not isinstance(record, dict):
                raise ValueError("expected a JSON object on stdout")
            records = [record]
        return records, self.changed, []

    def files(self, now):
        found = []
        hidden = any(part.startswith(".") for part in Path(self.spec["glob"]).parts)
        for path in self.directory.glob(self.spec["glob"]):
            # Dotfiles are nearly always temporary or housekeeping files, not output.
            if not hidden and any(part.startswith(".") for part in path.relative_to(self.directory).parts):
                continue
            try:
                info = path.stat()
            except FileNotFoundError:
                continue
            if stat.S_ISREG(info.st_mode):
                found.append((info.st_mtime, info.st_size))
        found.sort()
        # Modification times already hold the history, so the first poll replays it.
        scan = len(found), sum(size for _, size in found), found[-1][0] if found else None
        if scan == self.previous:
            return [], scan[2], []
        first, self.previous, self.found = self.previous is None, scan, self.found or bool(found)
        step = max(1, math.ceil(len(found) / HISTORY))
        records, size = [], 0
        for count, (modified, added) in enumerate(found, 1):
            size += added
            if count == len(found) or first and (len(found) - count) % step == 0:
                records.append(dict(files=count, bytes=size, mebibytes=size / 2**20, modified=modified))
        return records or [dict(files=0, bytes=0, mebibytes=0)], scan[2], []


# ------------------------------------------------------------------------- feed

class Rate:
    """Recent throughput. Only changes are stored, so slow tasks keep a usable window."""

    def __init__(self, window):
        self.window, self.samples = window, []

    def add(self, stamp, done):
        if self.samples and (done < self.samples[-1][1] or stamp < self.samples[-1][0]):
            self.samples = []
        if self.samples and done == self.samples[-1][1]:
            return
        if len(self.samples) > 1:
            # Work resumed after a long break: the break says nothing about the pace now.
            usual = (self.samples[-1][0] - self.samples[0][0]) / (len(self.samples) - 1)
            if stamp - self.samples[-1][0] > max(self.window, 10 * usual):
                self.samples = []
        if self.samples and stamp == self.samples[-1][0]:
            self.samples[-1] = (stamp, done)
        else:
            self.samples.append((stamp, done))
        while len(self.samples) > 2 and self.samples[0][0] < stamp - self.window:
            self.samples.pop(0)

    def value(self, now):
        if len(self.samples) < 2:
            return None
        (start, low), (end, high) = self.samples[0], self.samples[-1]
        # One quiet step is normal. Beyond that, let the rate decay instead of freezing.
        usual = (end - start) / (len(self.samples) - 1)
        return (high - low) / (max(end, now - usual) - start)


def process_tree(pid):
    """(alive, process count, summed RSS bytes); None when ps is unavailable."""
    try:
        output = subprocess.run(["ps", "-A", "-o", "pid=,ppid=,rss=,stat="], capture_output=True, text=True, timeout=5).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    children, rss = {}, {}
    for line in output.splitlines():
        parts = line.split()
        if len(parts) >= 4 and not parts[3].startswith("Z"):
            child, parent, size = map(int, parts[:3])
            rss[child] = size * 1024
            children.setdefault(parent, []).append(child)
    if not rss:
        return None
    if pid not in rss:
        return False, 0, 0
    family, queue = set(), [pid]
    while queue:
        current = queue.pop()
        if current not in family:
            family.add(current)
            queue += children.get(current, [])
    return True, len(family), sum(rss[p] for p in family)


def matcher(history):
    """A test for whether a history entry is a given value, rounded the way this history is."""
    parts = [Decimal(repr(entry)).normalize().as_tuple() for entry in history]
    decimals = max((max(0, -part.exponent) for part in parts), default=0)
    digits = max((len(part.digits) for part in parts), default=0)
    return lambda entry, value: (entry == value or entry == round(value, decimals)
                                 or 3 <= digits <= 15 and entry == float(f"{value:.{digits}g}"))


def row_state(row):
    return str(row.get("state") or row.get("status") or "").strip().lower()


class Feed:
    def __init__(self, profile, directory):
        self.profile, self.directory = profile, directory
        self.sources = [Source(spec, directory) for spec in profile["sources"]]
        self.rate = Rate(profile.get("rate_window_seconds", 300))
        self.record, self.errors = {}, {}
        self.absent = set()  # Optional files that do not exist.
        self.parts = [{} for _ in self.sources]  # What each source last said; record merges them.
        self.seen, self.replaced = {}, set()
        self.identity = self.last_state = None
        self.last_rate = None
        # Listed metrics keep the profile's order, even when one first appears late.
        labels = [m.get("label", heading(m["field"])) for m in profile.get("metrics", [])]
        self.order = {label: i for i, label in enumerate(dict.fromkeys(labels))}
        self.graphs, self.shown, self.last_line = {}, set(), ""
        self.fresh = None

    def field(self, name, record=None):
        path = self.profile.get("fields", {}).get(name)
        return None if path is None else lookup(self.record if record is None else record, path)

    def metric_specs(self):
        specs = [dict(m) for m in self.profile.get("metrics", [])]
        group = lookup(self.record, self.profile["metrics_from"]) if "metrics_from" in self.profile else None
        if isinstance(group, dict):
            listed, labels = {m["field"] for m in specs}, set()
            for name in group:
                field, label = f"{self.profile['metrics_from']}.{name}", heading(name)
                if field in listed or label in self.order:
                    continue
                label = name if label in labels else label  # "val_loss" beside "Val_loss".
                labels.add(label)
                if finite(group[name]) is not None:
                    specs.append(dict(field=field, label=label))
        return specs[:MAX_GRAPHS]

    def graph(self, spec, value):
        label, value = spec.get("label", heading(spec["field"])), value * spec.get("scale", 1)
        index = self.order.get(label, len(self.order) + len(set(self.graphs) - set(self.order)))
        name = panel_id(f"{20 + self.graphs.setdefault(label, index)} {label}")
        return dict(type="metric", id=name, value=value, unit=spec.get("unit", ""))

    def restart(self):
        """A new run in the same place: anything kept from the old one would mislead."""
        updates = [remove(f"{20 + i} {label}") for label, i in self.graphs.items()]
        updates += [remove("80 Throughput"), remove("90 Log")]
        self.rate.samples, self.last_rate = [], None
        self.graphs, self.seen = {}, {}
        self.last_line, self.last_state = "", None
        # Kept rows describe the file as it is, which a resumed run goes on filling.
        self.parts = [part if source.kind in SNAPSHOTS else source.table() if "rows" in source.spec else {}
                      for part, source in zip(self.parts, self.sources)]
        self.merge()
        return updates

    def merge(self):
        self.record = {key: value for part in self.parts for key, value in part.items()}

    def ended(self):
        return str(self.field("state") or "").strip().lower() in DONE | FAILED

    def ingest(self, now):
        updates, logs, fresh = [], [], []
        # Snapshots first: they tell whether this is a new run and whether it has ended.
        for index, source in sorted(enumerate(self.sources), key=lambda item: item[1].kind not in SNAPSHOTS):
            label = f"{source.kind} source {index + 1}"
            streaming = source.kind not in SNAPSHOTS
            resets = source.tail.resets if source.tail else 0
            try:
                if source.tail:
                    source.tail.final = self.ended()
                records, stamp, lines = source.poll(now)
                self.absent.discard(index)
                if self.errors.pop(index, None):
                    logs.append(f"{label} recovered")
            except (OSError, ValueError, csv.Error, subprocess.SubprocessError) as error:
                if isinstance(error, FileNotFoundError) and source.spec.get("optional"):
                    self.absent.add(index)
                    self.errors.pop(index, None)
                    self.parts[index] = {}
                    self.merge()
                    continue
                if isinstance(error, OSError) and error.filename and error.strerror:
                    message = f"Can't read {Path(os.fsdecode(error.filename)).name}: {error.strerror.lower()}."
                else:
                    message = f"{label}: {error}"
                if self.errors.get(index) != message:
                    logs.append(message)
                self.errors[index] = message
                continue
            if source.tail and source.tail.resets > resets:
                self.replaced.add(index)
            first = next((n for n in (finite(self.field("done", r)) for r in records) if n is not None), None)
            if index in self.replaced and first is not None:
                # A replaced file that starts over is a new run; a rotated log carries on.
                # It may be empty at first, so this waits for the first count.
                self.replaced.discard(index)
                if first < (finite(self.field("done")) or 0):
                    updates += self.restart()
            if source.rewritten:
                source.rewritten = False
                before = finite(self.field("done")) or 0
                self.parts[index] = source.table()
                self.merge()
                if (finite(self.field("done")) or 0) < before:
                    updates += self.restart()
            logs += lines
            self.last_line = next((line.strip() for line in reversed(lines) if line.strip()), self.last_line)
            graphs, speeds, at = {}, [], None
            for record in records:
                if streaming:
                    self.parts[index].update(record)
                    self.record.update(record)
                else:
                    self.parts[index] = record  # A field left out this time is gone.
                    self.merge()
                    # A falling count alone is often a new epoch, so only the rate restarts for that.
                    identity = (self.field("pid"), self.field("started"))
                    if any(old is not None and new not in (None, old) for old, new in zip(self.identity or (), identity)):
                        updates += self.restart()
                    self.identity = identity
                done = finite(self.field("done", record))
                at = record.get("modified") if source.kind == "files" else timestamp(self.field("updated", record))
                if at:
                    fresh.append(at)
                if done is not None:
                    # Old lines without timestamps say nothing about speed; only the newest one does.
                    if at or not streaming or record is records[-1]:
                        self.rate.add(at or (stamp if source.kind == "json" else None) or now, done)
                        speed = self.rate.value(at) if at and streaming else None
                        if speed is not None and self.rate.samples[-1] != self.last_rate:
                            self.last_rate = self.rate.samples[-1]
                            speeds.append(speed)
                if streaming:
                    for spec in self.metric_specs():
                        value = finite(lookup(record, spec["field"]))
                        if value is not None:
                            graphs.setdefault(spec["field"], []).append(self.graph(spec, value))
            if "rows" in source.spec:
                self.parts[index].update(source.table())
            self.merge()
            # Reading a command's output now does not make old contents new, so the task's own time wins.
            if stamp and not (at and source.kind == "command"):
                fresh.append(stamp)
            for history in graphs.values():
                updates += history[-HISTORY:]
            unit = text(self.field("unit") or self.profile.get("unit", "items"), 30)
            updates += [dict(type="metric", id="80 Throughput", value=v, unit=f"{unit}/s") for v in speeds[-HISTORY:]]
            if not streaming and records:
                # Without its own time, a command such as "df" is measured afresh by every poll.
                updates += self.snapshot_metrics(index, records[-1], at or (stamp if source.kind == "json" else now))
        # An explicit timestamp or a newer file both count as a sign of life.
        self.fresh = max(fresh) if fresh else self.fresh
        return updates, logs

    def snapshot_metrics(self, index, record, reading):
        """Readings not graphed yet. Polling an unchanged snapshot is not another reading."""
        updates = []
        history = lookup(record, self.profile["history_from"]) if "history_from" in self.profile else None
        for spec in self.metric_specs():
            value = finite(lookup(record, spec["field"]))
            if value is None:
                continue
            past = history.get(spec["field"].rsplit(".", 1)[-1]) if isinstance(history, dict) else None
            past = [v for v in map(finite, past[-HISTORY:]) if v is not None] if isinstance(past, list) else []
            # ahead: the last value graphed was the current one, not yet part of the history.
            known, last, ahead, seen = self.seen.get((index, spec["field"]), ([], None, False, None))
            if past:
                same = matcher(past)
                # Metrics may be measured at different times, so each history tells what is new in it.
                overlap = next((n for n in range(min(len(known), len(past)), 0, -1) if known[-n:] == past[:n]), 0)
                if overlap or not known:
                    new = past[overlap:]
                else:
                    new = past[-1:]  # Rewritten, for example thinned out.
                if ahead and new and same(new[0], last):
                    new, ahead = new[1:], False
                # The graph always ends at the current value. Some histories round it, leave
                # it out until the next write, or stop being updated.
                if new and same(new[-1], value):
                    new[-1], ahead = value, False
                elif value != (new[-1] if new else last):
                    new, ahead = [*new, value], True
            else:
                new, ahead = [value] if reading != seen or value != last else [], True
            self.seen[index, spec["field"]] = past, new[-1] if new else last, ahead, reading
            updates += [self.graph(spec, v) for v in new]
        return updates

    def updates(self, now=None):
        now = time.time() if now is None else now
        result, logs = self.ingest(now)
        done, total = finite(self.field("done")), finite(self.field("total"))
        started, elapsed = timestamp(self.field("started")), finite(self.field("elapsed"))
        if elapsed is None and started:
            elapsed = now - started
        raw, ended = str(self.field("state") or "").strip(), self.ended()
        if ended:  # A copied file is newer than the run it describes.
            self.fresh = timestamp(self.field("updated")) or self.fresh
        age = max(0, now - self.fresh) if self.fresh else None
        pid, host = finite(self.field("pid")), self.field("host")
        tree = None
        # A PID only means something on the machine that issued it.
        if pid and pid > 0 and not ended and host in (None, "", socket.gethostname()):
            tree = process_tree(int(pid))
        stale = self.profile.get("stale_seconds", 60)

        if raw.lower() in DONE:
            state, level = "COMPLETE", "ok"
        elif raw.lower() in FAILED:
            state, level = raw.upper(), "error"
        elif not self.record:
            state, level = ("NO DATA" if self.errors else "WAITING FOR DATA"), "warn"
        elif tree and not tree[0]:
            reached = done is not None and total and done >= total
            state, level = ("EXITED AT TARGET", "info") if reached else ("PROCESS NOT RUNNING", "error")
        elif self.errors and len(self.errors) == len(self.sources) - len(self.absent):
            state, level = "SOURCE UNAVAILABLE", "error"
        elif done is not None and total and done >= total:
            # Reaching the target is not proof that the task exited cleanly.
            state, level = "TARGET REACHED", "ok"
        elif not raw and not tree and self.outputs() == 0:
            state, level = "WAITING FOR OUTPUT", "warn"
        elif stale and age is not None and age > stale:
            state, level = "STALE", "warn"
        else:
            state, level = raw.upper() or "RUNNING", "ok"
        active = level == "ok" and state not in ("COMPLETE", "TARGET REACHED")

        unit = text(self.field("unit") or self.profile.get("unit", "items"), 30)
        fields = []
        if done is not None:
            rate, source = self.rate.value(now), "recent"
            if rate is not None and active and self.rate.samples[-1] != self.last_rate:
                self.last_rate = self.rate.samples[-1]
                result.append(dict(type="metric", id="80 Throughput", value=rate, unit=f"{unit}/s"))
            if rate is None and elapsed and elapsed > 0:
                rate, source = max(0, done - (finite(self.field("initial")) or 0)) / elapsed, "average"
            if active:
                if total:
                    eta = (total - done) / rate if rate else None
                    fields.append(["ETA", duration(eta) + (f" ({clock(now + eta, now)})" if eta is not None and eta < 1e8 else "")])
                if rate is not None:
                    fields.append([f"Rate ({source})", rate_text(rate, unit)])
        if elapsed is not None:
            # Without a live task the clock stops at its last sign of life.
            if started and not active and self.fresh:
                elapsed = self.fresh - started
            fields.append(["Elapsed", duration(elapsed)])
        if age is not None:
            fields.append(["Last update", duration(age) + " ago"])
        if tree and tree[0]:
            fields.append(["Memory", f"{memory(tree[2])} in {tree[1]} process{'es' * (tree[1] != 1)}"])
        for fact in self.profile.get("facts", []):
            value = lookup(self.record, fact["field"])
            if value is not None:
                fields.append([fact.get("label", heading(fact["field"])), text(value, 60)])
        clamp = lambda n: max(0, min(int(n or 0), 2**63))
        message = self.alert(state, age, done, total, unit)
        if message and level == "ok":
            level = "warn"
        result.insert(0, dict(type="status", id="01 Task", state=text(state, 60), level=level, current=clamp(done),
                              total=clamp(total), unit=unit, fields=[[text(k, 60), v] for k, v in fields[:16]],
                              message=text(message, 400)))

        for i, spec in enumerate(self.profile.get("tables", [])):
            name = f"{10 + i} {spec['title']}"
            built = self.build_table(spec, name)
            if built:
                result.append(built)
                self.shown.add(name)
            elif name in self.shown:  # Emptied since; old rows would look current.
                result.append(remove(name))
                self.shown.discard(name)
        # The header already shows the state, so the log only records changes to it.
        if self.last_state is None:
            self.last_state = state
        if state != self.last_state:
            progress = "" if done is None else f" · {done:,.0f}" + (f"/{total:,.0f}" if total else "") + f" {unit}"
            logs.append(f"{datetime.fromtimestamp(now):%H:%M:%S} {state}{progress}")
            self.last_state = state
        result += [dict(type="log", id="90 Log", message=text(line, 1000)) for line in logs[-HISTORY:]]
        return result

    def outputs(self):
        """Folders that have held a file; None when the profile watches no folder."""
        folders = [source.found for source in self.sources if source.kind == "files"]
        return sum(folders) if folders else None

    def alert(self, state, age, done, total, unit):
        """What is wrong, in a line above the progress bar. Empty while nothing is."""
        if state == "NO DATA":
            return next(iter(self.errors.values()), "")
        if state == "SOURCE UNAVAILABLE":
            return f"These are the last good values. {next(iter(self.errors.values()), '')}"
        # The task's own words explain a problem, but date from before it.
        own = str(self.field("message") or "").strip()
        said = f" Its last message: {own}" if own else ""
        if state == "PROCESS NOT RUNNING":
            return f"Process {self.field('pid')} is gone without reporting a result, so it probably crashed or was killed.{said}"
        if state == "STALE":
            limit = duration(self.profile.get("stale_seconds", 60)).removesuffix(" 00s")
            return f"Nothing new for {duration(age)}, past the {limit} limit. It may be stuck, or this step is slow.{said}"
        if state.lower() in FAILED:
            count = "" if done is None else f"{done:,.0f} of {total:,.0f} {unit}" if total else counted(done, unit)
            last = f"Last output: {self.last_line}" if self.last_line else ""
            return own or f"{f'Stopped at {count}.' if count else 'The task reported a failure.'} {last}".strip()
        return " ".join(filter(None, [next(iter(self.errors.values()), ""), self.failures()]))

    def failures(self):
        """Failed rows of the first table that has any; they may be scrolled out of sight."""
        for spec in self.profile.get("tables", []):
            rows = self.rows(spec) or []
            failed = sum(row_state(row) in FAILED - CANCELLED for row in rows)
            if failed:
                return f"{failed} of {len(rows)} {spec['title'].lower()} failed."
        return ""

    def rows(self, spec):
        """Rows from a list of objects, an object of objects, or a plain object."""
        data = lookup(self.record, spec["field"])
        if isinstance(data, dict):
            if data and all(isinstance(v, dict) for v in data.values()):
                data = [{"key": key, **value} for key, value in data.items()]
            else:
                data = [{"key": key, "value": value} for key, value in data.items()]
        if not isinstance(data, list):
            return None
        rows = [row if isinstance(row, dict) else {"value": row} for row in data]
        sort = spec.get("sort")
        if sort:
            field = sort.lstrip("-")
            present = [r for r in rows if finite(lookup(r, field)) is not None]
            present.sort(key=lambda r: finite(lookup(r, field)), reverse=sort.startswith("-"))
            rows = present + [r for r in rows if finite(lookup(r, field)) is None]
        return rows

    def build_table(self, spec, name):
        rows = (self.rows(spec) or [])[:MAX_ROWS]
        if not rows:
            return None
        columns = spec.get("columns")
        if not columns:
            keys = dict.fromkeys(k for r in rows for k in r)
            # A done/total pair reads better as one bar than as two numbers.
            paired = any(finite(r.get("done")) is not None and finite(r.get("total")) for r in rows)
            columns = [dict(field=key, label="Progress", of="total", meter=True) if paired and key == "done" else dict(field=key)
                       for key in keys if not (paired and key == "total")][:12]
        meters = [i for i, c in enumerate(columns) if c.get("meter")]

        def cell(row, column, first):
            value = lookup(row, column["field"])
            if not column.get("meter"):
                # CSV numbers arrive as text, often with far more digits than anyone reads.
                # The first column names the row, so it stays as written.
                return float(value) if not first and isinstance(value, str) and re.fullmatch(r"[-+]?\d*\.\d{4,}(e[-+]?\d+)?", value, re.I) else value
            top = finite(lookup(row, column["of"])) if "of" in column else 1
            value = finite(value)
            if value is not None and not top and "of" in column:
                return f"{text(value)} done"  # No target to fill towards, but the count still counts.
            return f"{math.floor(value / top * 1000) / 10:.1f}%" if value is not None and top else "—"

        return table(panel_id(name), [c.get("label", heading(c["field"])) for c in columns],
                     [[cell(row, c, c is columns[0]) for c in columns] for row in rows], meters)


# ---------------------------------------------------------------------- profile

def check_keys(value, allowed, required, where):
    if not isinstance(value, dict):
        raise ProfileError(f"{where} must be an object")
    unknown, missing = set(value) - set(allowed), set(required) - set(value)
    if unknown:
        raise ProfileError(f"{where}: unknown {', '.join(sorted(unknown))}; allowed: {', '.join(sorted(allowed))}")
    if missing:
        raise ProfileError(f"{where}: missing {', '.join(sorted(missing))}")


def validate(profile):
    """Reject typos early; a silently ignored key looks like a broken task."""
    check_keys(profile, KEYS, {"sources"}, "profile")
    for key in ("sources", "metrics", "tables", "facts"):
        if not isinstance(profile.get(key, []), list):
            raise ProfileError(f"{key} must be a list")
    if not profile["sources"]:
        raise ProfileError("sources must not be empty")
    for i, source in enumerate(profile["sources"]):
        where = f"sources[{i}]"
        if not isinstance(source, dict) or source.get("type") not in SOURCES:
            raise ProfileError(f"{where}: type must be one of {', '.join(SOURCES)}")
        allowed = SOURCES[source["type"]]
        check_keys(source, allowed | {"type", "optional"}, allowed & {"path", "argv", "glob"}, where)
        if source["type"] == "command" and not (isinstance(source["argv"], list) and source["argv"]
                                                and all(isinstance(a, str) for a in source["argv"])):
            raise ProfileError(f"{where}: argv must be a list of strings; it does not run through a shell")
        key = source.get("key", "")
        if "key" in source and "rows" not in source:
            raise ProfileError(f"{where}: key only applies together with rows")
        if not isinstance(source.get("rows", ""), str) or not (
                isinstance(key, str) or isinstance(key, list) and key and all(isinstance(k, str) for k in key)):
            raise ProfileError(f"{where}: rows must be a name, and key a field or a list of fields")
        for pattern in source.get("patterns", []):
            try:
                groups = re.compile(pattern).groupindex
            except (re.error, TypeError) as error:
                raise ProfileError(f"{where}: bad pattern {pattern!r}: {error}") from None
            if not groups:
                raise ProfileError(f"{where}: pattern {pattern!r} needs a named group such as (?P<done>\\d+)")
    check_keys(profile.get("fields", {}), FIELDS, (), "fields")
    for key, allowed, required in (("metrics", {"field", "label", "unit", "scale", "optional"}, {"field"}),
                                   ("facts", {"field", "label", "optional"}, {"field"}),
                                   ("tables", {"title", "field", "columns", "sort", "optional"}, {"title", "field"})):
        for i, item in enumerate(profile.get(key, [])):
            check_keys(item, allowed, required, f"{key}[{i}]")
            for j, column in enumerate(item.get("columns", []) if key == "tables" else []):
                check_keys(column, {"field", "label", "meter", "of"}, {"field"}, f"{key}[{i}].columns[{j}]")
    for key in ("refresh_seconds", "stale_seconds", "rate_window_seconds", "interval_ms"):
        if key in profile and (isinstance(profile[key], str) or finite(profile[key]) is None or profile[key] < 0):
            raise ProfileError(f"{key} must be a nonnegative number")
    return profile


def load_profile(path):
    with Path(path).open(encoding="utf-8") as source:
        try:
            return validate(json.load(source))
        except json.JSONDecodeError as error:
            raise ProfileError(f"{path}: {error}") from None


# ----------------------------------------------------------------------- output

def encode(update):
    line = json.dumps(update, allow_nan=False, ensure_ascii=False)
    while len(line.encode()) > 900_000 and update.get("rows"):
        update = {**update, "rows": update["rows"][:len(update["rows"]) // 2]}
        line = json.dumps(update, allow_nan=False, ensure_ascii=False)
    return line.encode() + b"\n"


def find_binary(explicit=None):
    candidates = [explicit] if explicit else [os.environ.get("ANYTOP_BIN"), ROOT / "target/release/anytop", shutil.which("anytop")]
    for candidate in candidates:
        if candidate and os.access(candidate, os.X_OK) and Path(candidate).is_file():
            return str(Path(candidate).resolve())
    raise ProfileError("AnyTop binary not found. Install it, run `cargo build --release` in a checkout, set ANYTOP_BIN, or pass --binary")


def show(updates, binary, arguments, interval):
    """Run AnyTop and call updates() every interval until the user quits.

    A FIFO carries telemetry because AnyTop needs stdin for the keyboard on macOS.
    """
    with tempfile.TemporaryDirectory(prefix="anytop-") as name:
        fifo = os.path.join(name, "telemetry")
        os.mkfifo(fifo, 0o600)
        # Read-write, so neither side waits for the other to open the pipe.
        pipe = os.open(fifo, os.O_RDWR | os.O_NONBLOCK)
        child = subprocess.Popen([binary, "--input", fifo, "--exit-on-eof", *arguments])
        try:
            while child.poll() is None:
                deadline = time.monotonic() + interval
                data = memoryview(b"".join(encode(update) for update in updates()))
                while child.poll() is None and (data or time.monotonic() < deadline):
                    if data and select.select([], [pipe], [], .2)[1]:
                        try:
                            data = data[os.write(pipe, data[:4096]):]
                        except BlockingIOError:
                            time.sleep(.02)
                    elif not data:
                        time.sleep(min(.1, max(0, deadline - time.monotonic())))
        except KeyboardInterrupt:
            pass
        finally:
            # End of input lets AnyTop restore the terminal; a signal would not.
            os.close(pipe)
            try:
                child.wait(timeout=5)
            except subprocess.TimeoutExpired:
                child.kill()
                child.wait()
        return child.returncode


def review(updates, frame=""):
    """Design problems a reader would notice, as short instructions. Heuristic, never fatal."""
    notes = []
    head = next((u for u in updates if u["type"] == "status"), None)
    panels = {u["id"]: u for u in updates if u["type"] not in ("status", "remove")}
    tables = [u for u in panels.values() if u["type"] == "table"]
    if not head:
        notes.append("no status panel: lead with state and progress")
    else:
        if head.get("message") and head["level"] in ("ok", "info"):
            notes.append("status has a message while nothing is wrong: keep it for alerts, and show the facts as values, graphs or tables")
        if len(head["fields"]) > 5:
            notes.append(f"status has {len(head['fields'])} values: keep the 3 to 5 someone would act on")
    if len(tables) > 1 and len(tables) == len(panels) and not any(t["meters"] for t in tables):
        notes.append("every panel is a plain table: graph a value that changes over time, or draw the main comparison with meters")
    if len(panels) > 6:
        notes.append(f"{len(panels)} panels: merge or drop until about 3 to 6 remain")
    points = {}
    for u in updates:
        if u["type"] == "metric":
            points[u["id"]] = points.get(u["id"], 0) + 1
    for name, count in points.items():
        if count < 3 and name != "80 Throughput":  # A profile adds this one itself.
            notes.append(f"graph {name!r} has {count} point{'s' * (count > 1)}: load its history, or show the value elsewhere")
    cells = [(t["id"], c) for t in tables for row in t["rows"] for c in row]
    cells += [(head["id"], v) for _, v in head["fields"]] if head else []
    noisy = {}
    for name, cell in cells:
        found = re.search(r"\d[\d,]*\.\d{4,}", cell)
        if found and len(re.sub(r"[.,]", "", found[0]).lstrip("0")) > 4:
            noisy.setdefault(name, found[0])
    for name, value in noisy.items():
        notes.append(f"{name!r} shows {value}: round to 2 or 3 significant digits, or use a smaller unit")
    for t in tables:
        codes = [c for c in t["columns"] if re.fullmatch(r"[A-Z]\d?", c)]
        if codes:
            notes.append(f"{t['id']!r} has columns {', '.join(codes)}: use names a newcomer understands")
        if len(t["columns"]) > 6:
            notes.append(f"{t['id']!r} has {len(t['columns'])} columns: keep the ones that support a decision")
        if not t["rows"]:
            notes.append(f"{t['id']!r} is empty: leave it out until it has rows")
    hidden = re.search(r"\[ \] panel \d+/(\d+)", frame)
    if hidden:
        titles = " ".join(line for line in frame.splitlines() if "╭─┐" in line)
        names = [re.sub(r"^\d+[ .·_-]+(?=.)", "", name) for name in panels]
        missing = [name for name in names if name[:16] not in titles]
        if missing:
            notes.append(f"off screen at this size: {', '.join(missing)}")
    return notes


def print_review(notes):
    for note in notes:
        print(f"REVIEW    {note}", file=sys.stderr)


def preview(updates, binary, arguments, size):
    """Print one rendered frame, then design notes on stderr. Needs no terminal."""
    result = subprocess.run([binary, "--input", "-", "--preview", size, *arguments],
                            input=b"".join(encode(u) for u in updates), stdout=subprocess.PIPE)
    sys.stdout.buffer.write(result.stdout)
    sys.stdout.buffer.flush()
    if result.returncode == 0:
        print_review(review(updates, result.stdout.decode("utf-8", "replace")))
    return result.returncode


def run_dashboard(collect, title, interval=2, theme="default", panels="cpu,mem,net,proc,disks,gpu"):
    """Command line for a custom dashboard. collect() returns the panels to update."""
    parser = argparse.ArgumentParser(description=title)
    parser.add_argument("--theme", default=theme)
    parser.add_argument("--panels", default=panels, help="system panels to show, or none")
    parser.add_argument("--binary")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--preview", nargs="?", const="160x48", metavar="WxH", help="print one rendered frame as text")
    mode.add_argument("--once", action="store_true", help="print one batch of telemetry as JSON lines")
    args = parser.parse_args()
    arguments = ["--title", title, "--theme", args.theme, "--panels", args.panels]
    header, failure = None, None

    def updates():
        nonlocal header, failure
        try:
            result = [u for u in collect() if u is not None]
        except Exception as error:  # A half-written file must not end the dashboard.
            message = f"{type(error).__name__}: {error}"
            old = "Values below are from the last good read." if header else "Nothing has loaded yet."
            stale = dict(header or status("01 Status", ""), state="DATA UNAVAILABLE", level="error",
                         message=text(f"Could not read the data ({message}). {old} Retrying every {interval:g}s.", 400))
            result = [stale] + ([log("99 Dashboard errors", message)] if message != failure else [])
            failure = message
            return result
        failure = None
        header = next((u for u in result if u["type"] == "status"), header)
        return result

    try:
        if args.once or args.preview:
            # Let errors surface here, where someone is checking.
            result = [u for u in collect() if u is not None]
            if args.preview:
                return preview(result, find_binary(args.binary), arguments, args.preview)
            sys.stdout.buffer.write(b"".join(map(encode, result)))
            sys.stdout.buffer.flush()
            print_review(review(result))
            return 0
        return show(updates, find_binary(args.binary), arguments, interval)
    except KeyboardInterrupt:
        return 130


def create(kind, target):
    """Copy a template into the user's project."""
    source = TEMPLATES / (f"{kind}.py" if kind in STARTERS else f"{kind}.json")
    if not source.is_file():
        raise ProfileError(f"unknown template {kind!r}; choose {', '.join(STARTERS)}, {', '.join(sorted(p.stem for p in TEMPLATES.glob('*.json')))}")
    content = source.read_text(encoding="utf-8").replace('"@ANYTOP_SCRIPTS@"', repr(str(ROOT / "scripts")))
    with target.expanduser().open("x", encoding="utf-8") as output:
        output.write(content)
    print(f"created {target}")
    return 0


def report(feed, updates):
    """Plain-text view of what a profile resolved to. True when it is usable."""
    status = updates[0]
    print(f"state     {status['state']}")
    if status["message"]:
        print(f"message   {status['message']}")
    print(f"progress  {status['current']:,} / {status['total']:,} {status['unit']}")
    for label, value in status["fields"]:
        print(f"          {label}: {value}")
    problems = [f"source error: {message}" for message in feed.errors.values()]
    for name, path in feed.profile.get("fields", {}).items():
        if feed.field(name) is None:
            problems.append(f"field {name!r} not found at {path!r}")
    absent = []
    for spec in feed.profile.get("metrics", []):
        if finite(lookup(feed.record, spec["field"])) is None:
            (absent if spec.get("optional") else problems).append(f"metric {spec['field']!r} has no numeric value")
    for spec in feed.profile.get("tables", []):
        if feed.build_table(spec, "x") is None:
            (absent if spec.get("optional") else problems).append(f"table {spec['title']!r} found no rows at {spec['field']!r}")
    counts = {}
    for update in updates[1:]:
        counts[(update["type"], update["id"])] = counts.get((update["type"], update["id"]), 0) + 1
    for (kind, name), count in counts.items():
        print(f"panel     {name} ({kind}, {count} update{'s' if count > 1 else ''})")
    print(f"record    keys: {', '.join(map(str, list(feed.record)[:40])) or 'none'}")
    for problem in problems:
        print(f"MISSING   {problem}")
    for problem in absent:
        print(f"OPTIONAL  {problem}")
    return bool(feed.record) and not feed.errors


def main():
    prog = os.environ.pop("ANYTOP_COMMAND", None)  # Set by `anytop watch` and `anytop run`.
    usage = __doc__.replace("anytop_watch.py", "anytop watch").replace("anytop_run.py", "anytop run") if prog else __doc__
    parser = argparse.ArgumentParser(prog=prog, description=usage, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("run_directory", nargs="?", type=Path, help="base for relative paths in the profile")
    which = parser.add_mutually_exclusive_group()
    which.add_argument("-p", "--profile", type=Path)
    which.add_argument("-t", "--template", default="status", help="bundled profile name (default: status)")
    parser.add_argument("--list-templates", action="store_true")
    parser.add_argument("--new", nargs=2, metavar=("TEMPLATE", "FILE"),
                        help="create a Python dashboard (dashboard, experiment) or a profile to edit")
    parser.add_argument("--total", type=float, help="set or override the target count")
    parser.add_argument("--glob", help="files to count, such as '*.wav' (profiles with a files source)")
    parser.add_argument("--title")
    parser.add_argument("--theme")
    parser.add_argument("--binary")
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="print what resolves and what is missing, without the UI")
    mode.add_argument("--once", action="store_true", help="print one batch of telemetry as JSON lines")
    mode.add_argument("--preview", nargs="?", const="160x48", metavar="WxH", help="print one rendered frame as text")
    mode.add_argument("--json", action="store_true", help="stream telemetry as JSON lines")
    args = parser.parse_args()
    if args.new:
        return create(args.new[0], Path(args.new[1]))
    if args.list_templates:
        for path in sorted(TEMPLATES.glob("*.json")):
            print(f"{path.stem:<10} {load_profile(path).get('description', '')}")
        for name, description in STARTERS.items():
            print(f"{name:<10} {description}")
        return 0
    path = args.profile or TEMPLATES / f"{args.template}.json"
    if not path.is_file():
        raise ProfileError(f"no profile at {path}")
    profile = load_profile(path)
    if args.total is not None:
        profile.setdefault("fields", {})["total"] = args.total
    if args.glob is not None:
        folders = [source for source in profile["sources"] if source["type"] == "files"]
        if not folders:
            raise ProfileError("--glob needs a profile with a files source, such as -t files")
        for source in folders:
            source["glob"] = args.glob
    # A profile's own run_directory is relative to the profile, so it can live beside the run.
    directory = args.run_directory or (path.parent / Path(profile["run_directory"]).expanduser()
                                       if "run_directory" in profile else Path.cwd())
    directory = directory.expanduser().resolve()
    if not directory.is_dir():
        raise ProfileError(f"run directory does not exist: {directory}")
    feed = Feed(profile, directory)
    interval = max(.5, min(3600, profile.get("refresh_seconds", 2)))
    if args.check:
        return 0 if report(feed, feed.updates()) else 1
    if args.once or args.json:
        while True:
            for update in feed.updates():
                sys.stdout.buffer.write(encode(update))
            sys.stdout.buffer.flush()
            if args.once:
                return 0
            time.sleep(interval)
    title = args.title or profile.get("title") or directory.name
    arguments = ["--title", title, "--theme", args.theme or profile.get("theme", "default"),
                 "--interval", str(int(profile.get("interval_ms", 2000))),
                 "--panels", profile.get("panels", "cpu,mem,net,proc,disks,gpu")]
    if args.preview:
        return preview(feed.updates(), find_binary(args.binary), arguments, args.preview)
    return show(feed.updates, find_binary(args.binary), arguments, interval)


if __name__ == "__main__":
    try:
        sys.exit(main())
    except KeyboardInterrupt:
        sys.exit(130)
    except BrokenPipeError:
        os.dup2(os.open(os.devnull, os.O_WRONLY), 1)
        sys.exit(0)
    except (OSError, ValueError) as error:
        sys.exit(f"anytop-watch: {error}")
