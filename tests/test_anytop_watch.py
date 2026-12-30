"""Universal feed, runner and template checks. ANYTOP_BIN also enables the terminal test."""
import fcntl
import importlib.util
import json
import os
from pathlib import Path
import pty
import random
import select
import signal
import socket
import struct
import subprocess
import sys
import tempfile
import termios
import time
import unittest

ROOT = Path(__file__).resolve().parent.parent
sys.path[:0] = [str(ROOT / "scripts"), str(ROOT / "templates")]
import anytop_watch as watch  # noqa: E402
from reporter import Reporter  # noqa: E402

NOW = 1_800_000_000
WATCH, RUN = str(ROOT / "scripts/anytop_watch.py"), str(ROOT / "scripts/anytop_run.py")


def template(name):
    return watch.load_profile(ROOT / f"templates/{name}.json")


def fields(updates):
    return dict(updates[0]["fields"])


class WatchTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.dir = Path(temporary.name).resolve()

    def write(self, stamp=NOW, **status):
        path = self.dir / "status.json"
        path.write_text(json.dumps(dict(updated=stamp, **status)))
        os.utime(path, (stamp, stamp))

    def test_templates_validate_and_typos_are_rejected(self):
        for path in ROOT.glob("templates/*.json"):
            watch.load_profile(path)
        source = dict(type="json", path="x")
        for bad in (dict(sources=[]), dict(sources=[source], feilds={}), dict(sources=[dict(type="json")]),
                    dict(sources=[source], fields=dict(doen="x")),
                    dict(sources=[dict(type="command", argv="rm x")]),
                    dict(sources=[dict(type="log", path="x", patterns=["no groups"])])):
            with self.assertRaises(watch.ProfileError, msg=bad):
                watch.validate(bad)

    def test_rate_eta_stale_and_restart(self):
        feed = watch.Feed(template("status"), self.dir)
        self.write(done=10, total=100, state="running", started=NOW - 10, metrics=dict(loss=1))
        self.assertEqual(fields(feed.updates(NOW))["Rate (average)"], "1 items/s")
        self.write(NOW + 10, done=30, total=100, state="running", started=NOW - 10, metrics=dict(loss=.5))
        result = feed.updates(NOW + 10)
        self.assertEqual(fields(result)["Rate (recent)"], "2 items/s")
        self.assertRegex(fields(result)["ETA"], r"^35s \(\d\d:\d\d\)$")
        stale = feed.updates(NOW + 500)
        self.assertEqual((stale[0]["state"], stale[0]["level"]), ("STALE", "warn"))
        self.assertNotIn("ETA", fields(stale))
        self.write(NOW + 600, done=1, total=100, state="running", started=NOW + 590, metrics=dict(loss=3))
        self.assertIn("remove", [u["type"] for u in feed.updates(NOW + 600)])

    def test_resumed_runs_do_not_inflate_the_average_rate(self):
        feed = watch.Feed(template("status"), self.dir)
        self.write(done=910, initial=900, total=1000, state="running", started=NOW - 10)
        self.assertEqual(fields(feed.updates(NOW))["Rate (average)"], "1 items/s")

    def test_finished_failed_and_dead(self):
        dead = subprocess.Popen([sys.executable, "-c", ""])
        dead.wait()
        for status, state, level in (
                (dict(state="done", done=5, total=5), "COMPLETE", "ok"),
                (dict(state="failed", done=5, total=9), "FAILED", "error"),
                (dict(done=9, total=9), "TARGET REACHED", "ok"),
                (dict(state="running", done=1, total=9, pid=dead.pid, host=socket.gethostname()), "PROCESS NOT RUNNING", "error"),
                (dict(state="running", done=1, total=9, pid=dead.pid, host="elsewhere"), "RUNNING", "ok")):
            self.write(**status)
            result = watch.Feed(template("status"), self.dir).updates(NOW)[0]
            self.assertEqual((result["state"], result["level"]), (state, level), status)

    def test_broken_source_keeps_last_values_and_recovers(self):
        feed = watch.Feed(template("status"), self.dir)
        self.assertEqual(feed.updates(NOW)[0]["state"], "NO DATA")
        self.write(done=4, total=9, state="running")
        feed.updates(NOW)
        (self.dir / "status.json").write_text("{partial")
        broken = feed.updates(NOW)
        self.assertEqual((broken[0]["state"], broken[0]["current"]), ("SOURCE UNAVAILABLE", 4))
        self.assertFalse([u for u in feed.updates(NOW) if u["type"] == "log"], "error logged twice")
        self.write(done=5, total=9, state="running")
        self.assertEqual(feed.updates(NOW)[0]["state"], "RUNNING")

    def test_jsonl_history_partial_lines_and_truncation(self):
        path = self.dir / "metrics.jsonl"
        lines = [json.dumps(dict(step=i, total_steps=100, loss=1 / i, time=NOW + i)) for i in range(1, 11)]
        path.write_text("noise\n" + "\n".join(lines) + '\n{"step": 11')
        feed = watch.Feed(template("training"), self.dir)
        result = feed.updates(NOW + 10)
        self.assertEqual(result[0]["current"], 10)
        self.assertEqual(len([u for u in result if u["id"].endswith("Loss")]), 10)
        self.assertEqual(fields(result)["Rate (recent)"], "1 steps/s")
        with path.open("a") as output:
            output.write(f', "time": {NOW + 11}}}\n')
        self.assertEqual(feed.updates(NOW + 11)[0]["current"], 11)
        path.write_text('{"step": 2}\n')
        self.assertEqual(feed.updates(NOW + 12)[0]["current"], 2)

    def test_csv_and_progress_bars(self):
        (self.dir / "m.csv").write_text("step,loss\n1,0.5\n2,0.25\n")
        feed = watch.Feed(watch.validate(dict(sources=[dict(type="csv", path="m.csv")], fields=dict(done="step", total=4),
                                              metrics=[dict(field="loss")])), self.dir)
        result = feed.updates()
        self.assertEqual((result[0]["current"], result[0]["total"]), (2, 4))
        self.assertEqual([u["value"] for u in result if u["id"] == "20 Loss"], [.5, .25])
        patterns = template("command")["sources"][1]["patterns"]
        for line, expected in (("progress 3/10", "3"), (" 45%|████▌  | 45/100 [00:01<00:02]", "45"),
                               ("[7/9] building", "7"), ("Progress: 8 / 9", "8")):
            source = watch.Source(dict(type="log", path="x", patterns=patterns), self.dir)
            self.assertEqual(source.match([line])[0]["done"], expected, line)

    def test_files_and_command(self):
        for i in range(3):
            (self.dir / f"{i}.png").write_bytes(b"x")
        profile = dict(sources=[dict(type="files", glob="*.png"),
                                dict(type="command", argv=[sys.executable, "-c", "print('{\"total\": 6}')"])],
                       fields=dict(done="files", total="total"))
        status = watch.Feed(watch.validate(profile), self.dir).updates()[0]
        self.assertEqual((status["current"], status["total"]), (3, 6))
        profile["sources"][1]["argv"] = [sys.executable, "-c", "raise SystemExit('no route')"]
        feed = watch.Feed(profile, self.dir)
        feed.updates()
        self.assertIn("no route", feed.errors[1])

    def test_tables_sort_and_meter(self):
        self.write(trials=[dict(name="a", score=1, step=1, steps=3), dict(name="b", score=None), dict(name="c", score=5)])
        result = {u["id"]: u for u in watch.Feed(template("sweep"), self.dir).updates(NOW)}
        self.assertEqual([r[0] for r in result["10 Trials"]["rows"]], ["c", "a", "b"])
        self.assertEqual(result["10 Trials"]["rows"][1][:3], ["a", "1", "33.3%"])
        self.assertEqual(result["10 Trials"]["meters"], [2])

    def test_emptied_table_is_removed(self):
        feed = watch.Feed(template("status"), self.dir)
        self.write(done=1, total=4, state="running", workers=[dict(name="w", done=1, total=4)])
        shown = next(u for u in feed.updates(NOW) if u["type"] == "table")
        self.assertEqual((shown["columns"], shown["rows"], shown["meters"]), (["Name", "Progress"], [["w", "25.0%"]], [1]))
        self.write(done=1, total=4, state="running", workers=[])
        self.assertIn(dict(type="remove", id="10 Workers"), feed.updates(NOW))
        self.assertNotIn("remove", [u["type"] for u in feed.updates(NOW)])

    def test_header_line_is_only_for_alerts(self):
        def header(name="status", now=NOW, **data):
            self.write(**{"state": "running", "done": 6, "total": 10, **data})
            head = watch.Feed(template(name), self.dir).updates(now)[0]
            return head["message"], head["level"]

        for quiet in (dict(), dict(message="Encoding"), dict(done=10), dict(state="done", done=10, message="Saved it")):
            self.assertEqual(header(**quiet), ("", "ok"), quiet)
        stale, _ = header(now=NOW + 900, message="Encoding")
        self.assertIn("Nothing new for 15m 00s, past the 5m limit.", stale)
        self.assertIn("Its last message: Encoding", stale)
        self.assertEqual(header(state="failed", done=2, total=9), ("Stopped at 2 of 9 items.", "error"))
        self.assertEqual(header(state="failed", message="Bad input"), ("Bad input", "error"))
        trials = [dict(name="broken", score=.99, state="failed"), dict(name="ok", score=.9, state="complete")]
        self.assertEqual(header("sweep", trials=trials), ("1 of 2 trials failed.", "warn"))
        # One unreadable source leaves old values on screen, even while the others work.
        profile = template("status")
        profile["sources"].append(dict(type="json", path="gone.json"))
        head = watch.Feed(profile, self.dir).updates(NOW)[0]
        self.assertEqual((head["message"], head["level"]), ("Can't read gone.json: no such file or directory.", "warn"))

    def test_command_reads_values_only_from_progress_lines(self):
        self.write(state="running")
        (self.dir / "run.log").write_text("port=8080 seed=1\nprogress 1/9 loss=0.5 acc=0.25 time=12s v=1.2.3 mem=40%\n")
        result = watch.Feed(template("command"), self.dir).updates()
        self.assertEqual([(u["id"], u["value"]) for u in result if u["type"] == "metric"], [("20 Loss", .5), ("21 Acc", .25)])

    def test_files_replay_history_and_skip_hidden(self):
        for i in range(10):
            path = self.dir / f"{i}.png"
            path.write_bytes(b"x")
            os.utime(path, (NOW + i * 10,) * 2)
        (self.dir / ".DS_Store").write_bytes(b"x")
        feed = watch.Feed(template("files"), self.dir)
        result = feed.updates(NOW + 95)
        self.assertEqual((result[0]["current"], fields(result)["Rate (recent)"]), (10, "6 files/min"))
        self.assertEqual(len([u for u in result if u["id"] == "20 Output size"]), 10)
        self.assertEqual(len([u for u in feed.updates(NOW + 96) if u["type"] == "metric"]), 0)

    def test_training_graphs_keep_profile_order(self):
        (self.dir / "metrics.jsonl").write_text('{"step": 1, "loss": 1, "lr": 1}\n{"step": 2, "loss": 1, "val_loss": 1}\n')
        result = watch.Feed(template("training"), self.dir).updates()
        self.assertEqual({u["id"] for u in result if u["type"] == "metric"}, {"20 Loss", "21 Validation loss", "22 Learning rate"})

    def test_templates_meet_the_design_review(self):
        for i in range(12):
            (self.dir / f"{i}.bin").write_bytes(b"x" * 1000)
            os.utime(self.dir / f"{i}.bin", (NOW - 120 + i * 10,) * 2)
        history = [2 - i / 20 for i in range(20)]
        self.write(state="running", done=6, total=10, started=NOW - 60, pid=os.getpid(), host=socket.gethostname(),
                   metrics=dict(loss=1), history=dict(loss=history), workers=[dict(name="a", state="running", done=1, total=2)],
                   trials=[dict(name=n, score=s, state="complete", step=9, steps=9) for n, s in (("a", .8812), ("b", .8733))])
        (self.dir / "run.log").write_text("".join(f"progress {i}/20 loss={2 - i / 10:.1f}\n" for i in range(1, 13)))
        (self.dir / "metrics.jsonl").write_text("".join(json.dumps(dict(
            step=i, total_steps=40, epoch=1, loss=v, val_loss=v, lr=v, grad_norm=v, time=NOW - 200 + 10 * i)) + "\n"
            for i, v in enumerate(history)))
        self.assertTrue({"command", "files", "remote", "status", "sweep", "training"} <= {p.stem for p in ROOT.glob("templates/*.json")})
        for path in ROOT.glob("templates/*.json"):
            profile = watch.load_profile(path)
            self.assertTrue(profile["description"], path.name)
            if path.stem == "remote":
                profile["sources"][0]["argv"] = ["cat", "status.json"]
            updates = watch.Feed(profile, self.dir).updates(NOW)
            for size in ("160x48", "120x40", "100x48") if os.environ.get("ANYTOP_BIN") else ():
                frame = subprocess.run([os.environ["ANYTOP_BIN"], "--input", "-", "--preview", size, "--panels", profile["panels"]],
                                       input=b"".join(map(watch.encode, updates)), capture_output=True, check=True).stdout.decode()
                self.assertEqual(watch.review(updates, frame), [], f"{path.stem} at {size}")
            self.assertEqual(watch.review(updates), [], path.stem)

    def test_remote_age_comes_from_the_task_not_the_poll(self):
        profile = template("remote")
        profile["sources"][0]["argv"] = ["cat", "status.json"]
        self.write(NOW - 7200, state="running", done=3, total=10, started=NOW - 8000)
        result = watch.Feed(profile, self.dir).updates(NOW)
        self.assertEqual((result[0]["state"], fields(result)["Last update"]), ("STALE", "2h 00m ago"))
        self.write(NOW - 7200, state="complete", done=3, total=10, started=NOW - 8000)
        self.assertEqual(watch.Feed(profile, self.dir).updates(NOW)[0]["fields"][0], ["Elapsed", "13m 20s"])
        os.utime(self.dir / "status.json", (NOW, NOW))  # Copied here after the run ended.
        self.assertEqual(fields(watch.Feed(template("status"), self.dir).updates(NOW))["Elapsed"], "13m 20s")
        profile["sources"][0]["argv"] = ["echo", '{"done": 1}']
        self.assertEqual(fields(watch.Feed(profile, self.dir).updates(NOW))["Last update"], "0s ago")

    def test_a_long_break_does_not_slow_the_recent_rate(self):
        for i in range(100):
            path = self.dir / f"{i}.png"
            path.write_bytes(b"x")
            os.utime(path, (NOW - (7200 + 10 * (98 - i) if i < 98 else 100 if i == 98 else 10),) * 2)
        self.assertEqual(fields(watch.Feed(template("files"), self.dir).updates(NOW))["Rate (recent)"], "40 files/h")
        (self.dir / "99.png").unlink()  # One file after the break is not a pace yet.
        feed = watch.Feed({**template("files"), "fields": dict(done="files", total=120)}, self.dir)
        self.assertEqual(fields(feed.updates(NOW))["ETA"], "—")
        rate = watch.Rate(600)
        for stamp, done in ((0, 0), (1, 1), (7200, 2)):
            rate.add(stamp, done)
        self.assertIsNone(rate.value(7200))
        # Slow but steady work outlasts the window and still has a rate.
        rate = watch.Rate(300)
        for i in range(6):
            rate.add(NOW + i * 1000, i)
        self.assertAlmostEqual(rate.value(NOW + 5000), .001)
        (self.dir / "metrics.jsonl").write_text("".join(json.dumps(dict(step=i, total_steps=200, loss=1, time=NOW + i + 9000 * (i > 50))) + "\n"
                                                        for i in range(60)))
        self.assertEqual(fields(watch.Feed(template("training"), self.dir).updates(NOW + 9059))["Rate (recent)"], "1 steps/s")

    def test_graphs_hold_each_reading_once(self):
        def graphed(values):
            feed = watch.Feed(template("status"), self.dir)
            self.write(state="running", metrics=dict(loss=values[-1]), history=dict(loss=values))
            result = [u["value"] for u in feed.updates(NOW) if u["type"] == "metric"]
            for i in range(5):  # Polling an unchanged file adds no readings.
                self.assertEqual([u for u in feed.updates(NOW + i) if u["type"] == "metric"], [])
            return result

        for values in ([1, 1] + [100] * 16 + [1, 1], [1.0] * 20, [2.31, 2, .3486]):
            self.assertEqual(graphed(values), values)
        feed = watch.Feed(template("status"), self.dir)
        for i in range(3):  # New writes with an equal value are readings.
            self.write(NOW + i, state="running", metrics=dict(loss=1))
            self.assertEqual(len([u for u in feed.updates(NOW + i) if u["type"] == "metric"]), 1)

    def test_each_metric_keeps_its_own_readings(self):
        feed = watch.Feed(template("status"), self.dir)
        points = {}

        def poll():
            for update in feed.updates():
                if update["type"] == "metric":
                    points.setdefault(update["id"], []).append(update["value"])

        with Reporter(self.dir, every=0) as report:
            report.update(val_loss=3)
            for i in range(10):
                report.update(loss=10 - i)
                if i % 3 == 0:  # Readings written between two polls are not lost.
                    poll()
        poll()
        self.assertEqual(points, {"20 Val loss": [3], "21 Loss": list(range(10, 0, -1))})
        self.assertEqual({k: len(v) for k, v in json.loads((self.dir / "status.json").read_text())["history"].items()}, dict(val_loss=1, loss=10))
        # A producer that never extends its history still graphs new values.
        feed, points = watch.Feed(template("status"), self.dir), {}
        for i, value in enumerate((2, 1, 1)):
            self.write(NOW + i, metrics=dict(loss=value), history=dict(loss=[3, 2]))
            poll()
        self.assertEqual(points, {"20 Loss": [3, 2, 1]})
        # Nor does a history that holds only the earlier values lose or repeat any.
        feed, points = watch.Feed(template("status"), self.dir), {}
        for i in range(1, 5):
            self.write(NOW + i, metrics=dict(loss=5 - i), history=dict(loss=[5 - n for n in range(i)]))
            poll()
        self.assertEqual(points, {"20 Loss": [5, 4, 3, 2, 1]})
        # However a producer writes its history, the graph holds each reading once and ends at the current one.
        chance = random.Random(4)
        for inclusive in (True, False):
            for scale, digits in ((1, None), (1, 3), (1e-5, 8), (1e6, -3)):  # Losses, learning rates, tokens.
                feed, points = watch.Feed(template("status"), self.dir), {}
                values = [(.5 + i / 100 + chance.random() / 200) * scale for i in range(300)]
                done = 0
                while done < len(values):
                    done = min(len(values), done + (chance.randint(1, 4) if done else 1))
                    past = [v if digits is None else round(v, digits) for v in values[:done if inclusive else done - 1]]
                    self.write(NOW + done, metrics=dict(loss=values[done - 1]), history=dict(loss=past[-240:]))
                    poll()
                    self.assertEqual(points["20 Loss"][-1], values[done - 1])
                self.assertEqual(len(points["20 Loss"]), len(values), (inclusive, scale, digits))
                for shown, value in zip(points["20 Loss"], values):
                    self.assertAlmostEqual(shown, value, delta=0 if digits is None else .51 * 10 ** -digits)
        # Two different values within one second are two readings.
        feed, points = watch.Feed(template("status"), self.dir), {}
        for value in (1, .1, .1):
            self.write(NOW, metrics=dict(loss=value))
            poll()
        self.assertEqual(points, {"20 Loss": [1, .1]})

    def test_replaced_metrics_file_may_start_empty(self):
        path = self.dir / "metrics.jsonl"
        path.write_text('{"step": 100, "total_steps": 200, "epoch": 7, "loss": 4}\n')
        feed = watch.Feed(template("training"), self.dir)
        feed.updates()
        path.write_text("")
        feed.updates()
        path.write_text('{"step": 1, "loss": 1}\n')
        result = feed.updates()
        self.assertEqual((result[0]["current"], result[0]["total"], "Epoch" in fields(result)), (1, 0, False))
        self.assertIn(dict(type="remove", id="20 Loss"), result)
        # Overwritten in place with a longer file: same inode, never seen shorter.
        path.write_text("".join(f'{{"step": {i}, "total_steps": 200, "loss": {i}}}\n' for i in range(50, 60)))
        feed = watch.Feed(template("training"), self.dir)
        feed.updates()
        with path.open("a") as output:
            output.write('{"step": 60, "loss": 60}\n')
        result = feed.updates()
        self.assertEqual((result[0]["current"], [u["value"] for u in result if u["id"] == "20 Loss"]), (60, [60]))
        inode = path.stat().st_ino
        path.write_text("".join(f'{{"step": {i}, "total_steps": 900, "loss": {i}}}\n' for i in range(1, 40)))
        self.assertEqual(path.stat().st_ino, inode)
        result = feed.updates()
        self.assertEqual((result[0]["current"], result[0]["total"]), (39, 900))
        self.assertEqual([u["value"] for u in result if u["id"] == "20 Loss" and u["type"] == "metric"], list(range(1, 40)))

    def test_copied_and_remote_runs_are_not_judged_by_this_computer(self):
        profile = template("remote")
        profile["sources"][0]["argv"] = ["cat", "status.json"]
        dead = subprocess.Popen([sys.executable, "-c", ""])
        dead.wait()
        self.write(state="running", done=1, total=9, pid=dead.pid)
        self.assertEqual(watch.Feed(profile, self.dir).updates(NOW)[0]["state"], "RUNNING")
        self.write(NOW - 7200, state="complete", started=NOW - 7300, exit_code=0)
        (self.dir / "run.log").write_text("progress 9/9\n")
        for name in ("run.log", "status.json"):
            os.utime(self.dir / name, (NOW, NOW))
        self.assertEqual(watch.Feed(template("command"), self.dir).updates(NOW)[0]["fields"][0], ["Elapsed", "1m 40s"])

    def test_a_new_run_keeps_nothing_from_the_old_one(self):
        feed = watch.Feed(template("status"), self.dir)
        self.write(done=8, total=10, state="running", started=NOW, message="Encoding", metrics=dict(loss=1), workers=[dict(name="old")])
        feed.updates(NOW)
        self.write(NOW + 9, done=0, total=50, state="running", started=NOW + 5)
        result = feed.updates(NOW + 9)
        self.assertEqual(result[0]["message"], "")
        self.assertLessEqual({"10 Workers", "20 Loss", "90 Log"}, {u["id"] for u in result if u["type"] == "remove"})
        # A separate log keeps its progress while the status file is rewritten.
        self.write(state="running", started=NOW)
        (self.dir / "run.log").write_text("progress 4/9 loss=1\n")
        feed = watch.Feed(template("command"), self.dir)
        feed.updates(NOW)
        self.write(NOW + 1, state="running", started=NOW)
        self.assertEqual(feed.updates(NOW + 1)[0]["current"], 4)
        self.write(NOW + 2, state="running", started=NOW + 2)
        self.assertEqual(feed.updates(NOW + 2)[0]["current"], 0)

    def test_unterminated_last_line_counts_once_the_task_ends(self):
        log = self.dir / "run.log"
        log.write_text("progress 1/9 loss=0.2\nfatal disk full")
        self.write(state="running", started=NOW)
        feed = watch.Feed(template("command"), self.dir)
        self.assertNotIn("fatal disk full", [u.get("message") for u in feed.updates(NOW)])
        self.write(state="failed", started=NOW, exit_code=1)
        result = feed.updates(NOW)
        self.assertEqual(result[0]["message"], "Stopped at 1 of 9 items. Last output: fatal disk full")
        self.assertEqual([u.get("message") for u in result + feed.updates(NOW)].count("fatal disk full"), 1)

    def test_empty_folder_waits_for_output(self):
        feed = watch.Feed(template("files"), self.dir)
        results = [feed.updates(NOW + i) for i in range(12)]
        self.assertEqual((results[-1][0]["state"], results[-1][0]["level"]), ("WAITING FOR OUTPUT", "warn"))
        self.assertEqual(sum(u["type"] == "metric" for result in results for u in result), 1)
        (self.dir / "a.png").write_bytes(b"x")
        self.assertEqual(feed.updates(time.time())[0]["state"], "RUNNING")

    def test_uneven_workers_and_similar_metric_names(self):
        self.write(state="running", metrics=dict(val_loss=1, Val_loss=2), workers=[dict(name="a", done=1, total=2), dict(name="b", done=30)])
        result = {u["id"]: u for u in watch.Feed(template("status"), self.dir).updates(NOW)}
        self.assertEqual(result["10 Workers"]["rows"], [["a", "50.0%"], ["b", "30 done"]])
        self.assertLessEqual({"20 Val loss", "21 Val_loss"}, set(result))

    def test_review_flags_unreadable_dashboards_only(self):
        bad = [watch.status("01 Study", "R6", {str(i): i for i in range(6)}, message="All is well."),
               watch.table("02 Exposed", ["Measure", "C", "T"], [["Open", 29, 28]]),
               watch.table("03 Cost", ["Batch", "USD"], [["linked", "0.000404925"]])]
        notes = " | ".join(watch.review(bad))
        for expected in ("nothing is wrong", "6 values", "plain table", "columns C, T", "0.000404925"):
            self.assertIn(expected, notes)
        good = [watch.status("01 Study", "WAITING", {"Cost": "$0.12"}, level="warn", message="27 facts still exposed."),
                watch.table("02 Exposed facts", ["Prompt", "Facts"], [["Original", 31], ["With evidence", 27]], meters=[1]),
                *(watch.metric("03 Cost per page", v, "USD") for v in (.1, .2, .3))]
        self.assertEqual(watch.review(good), [])
        frame = "╭─┐cpu┌──╮\n╭─┐Exposed facts┌──╮\n╰─┘[ ] panel 1/2└──╯"
        self.assertEqual(watch.review(good, frame), ["off screen at this size: Cost per page"])

    def test_reporter_history_and_failure(self):
        with self.assertRaises(RuntimeError), Reporter(self.dir, total=3, unit="steps", every=0) as report:
            report.update(1, loss=3)
            report.update(2, loss=2, bad=float("nan"), workers=[dict(name="w1", jobs=4)])
            raise RuntimeError("out of memory")
        result = watch.Feed(template("status"), self.dir).updates()
        self.assertEqual((result[0]["state"], result[0]["unit"]), ("FAILED", "steps"))
        self.assertIn("out of memory", result[0]["message"])
        self.assertEqual([u["value"] for u in result if u["id"] == "20 Loss"], [3, 2])
        self.assertIn("10 Workers", [u["id"] for u in result])
        for error, state in ((SystemExit(0), "complete"), (SystemExit(2), "failed"), (KeyboardInterrupt(), "cancelled")):
            with self.assertRaises(type(error)), Reporter(self.dir):
                raise error
            self.assertEqual(json.loads((self.dir / "status.json").read_text())["state"], state)

    def test_runner_records_result_and_refuses_reuse(self):
        run = self.dir / "run"
        script = "print('progress 2/4'); print('loss=0.5'); raise SystemExit(3)"
        command = [sys.executable, RUN, str(run), "--", sys.executable, "-c", script]
        self.assertEqual(subprocess.run(command).returncode, 3)
        status = watch.Feed(template("command"), run).updates()[0]
        self.assertEqual((status["state"], status["current"], status["total"]), ("FAILED", 2, 4))
        self.assertEqual(dict(status["fields"])["Exit code"], "3")
        self.assertEqual(subprocess.run(command, capture_output=True).returncode, 2)

    def test_runner_forwards_termination(self):
        run = self.dir / "run"
        process = subprocess.Popen([sys.executable, RUN, str(run), "--", "sleep", "30"])
        deadline = time.monotonic() + 10
        while not (run / "run.log").exists() and time.monotonic() < deadline:
            time.sleep(.02)
        process.send_signal(signal.SIGTERM)
        self.assertEqual(process.wait(timeout=10), 128 + signal.SIGTERM)
        self.assertEqual(json.loads((run / "status.json").read_text())["state"], "failed")

    def test_rows_keep_every_record_and_survive_rewrites(self):
        path = self.dir / "scores.csv"
        profile = watch.validate(dict(
            sources=[dict(type="json", path="status.json", optional=True), dict(type="csv", path="scores.csv", rows="methods", key="method")],
            fields=dict(done="methods_count"), stale_seconds=0,
            tables=[dict(title="Methods", field="methods", sort="-score", columns=[dict(field="method"), dict(field="score")])]))
        feed = watch.Feed(profile, self.dir)
        path.write_text("method,score\na,0.14554207\nb,0.2100\n")
        result = feed.updates(NOW)
        self.assertFalse(feed.errors, "an optional file that is missing is not an error")
        self.assertEqual((result[0]["current"], result[-1]["rows"]), (2, [["b", "0.21"], ["a", "0.1455"]]))
        path.write_text("method,score\na,0.3\nb,0.2\nc,0.1\n")  # Rewritten with one more row.
        result = feed.updates(NOW + 1)
        self.assertEqual((result[0]["current"], [r[0] for r in result[-1]["rows"]]), (3, ["a", "b", "c"]))
        self.assertFalse([u for u in result if u["type"] == "remove"], "a longer copy is not a new run")
        with path.open("a") as output:
            output.write("b,0.9\n")  # A repeated key replaces its row.
        result = feed.updates(NOW + 2)
        self.assertEqual((result[0]["current"], result[-1]["rows"][0]), (3, ["b", "0.9"]))
        for content, count in (("\ufeffmethod,score\na,1\nb,2\n", 2), ("", 0), ("method,score\nz,2\n", 1)):  # Emptied, then a header and one row.
            path.write_text(content)
            self.assertEqual(feed.updates(NOW + 3)[0]["current"], count)
        for bad in (dict(key="a"), dict(rows=1), dict(rows="r", key=[])):
            with self.assertRaises(watch.ProfileError, msg=bad):
                watch.validate(dict(sources=[dict(type="csv", path="x", **bad)]))

    def test_rows_count_every_line_of_a_huge_file(self):
        with (self.dir / "big.jsonl").open("w") as output:
            for i in range(1100):
                output.write(json.dumps(dict(item=i, pad="x" * 10_000)) + "\n")
        feed = watch.Feed(watch.validate(dict(sources=[dict(type="jsonl", path="big.jsonl", rows="r")], fields=dict(done="r_count"))), self.dir)
        self.assertEqual(feed.updates(NOW)[0]["current"], 1100)

    def experiment(self, rows, baseline=""):
        """The experiment starter's verdict and panels for these results."""
        folder = self.dir / f"experiment{len(list(self.dir.iterdir()))}"
        (folder / "run").mkdir(parents=True)
        (folder / "run/results.jsonl").write_text("".join(json.dumps(row) + "\n" for row in rows))
        subprocess.run([sys.executable, WATCH, "--new", "experiment", str(folder / "dash.py")], check=True, capture_output=True)
        if baseline:
            source = (folder / "dash.py").read_text().replace('BASELINE = ""', f"BASELINE = {baseline!r}")
            (folder / "dash.py").write_text(source)
        spec = importlib.util.spec_from_file_location("dash", folder / "dash.py")
        self.dash = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(self.dash)
        return self.poll()

    def poll(self):
        """(summary values, panels), after a refresh."""
        updates = {u["id"]: u for u in self.dash.collect() if u["type"] != "remove"}
        return dict(updates["01 Task"]["fields"]), updates

    def test_experiment_claims_only_what_the_shared_items_show(self):
        def rows(name, scores, tokens=100, **extra):
            return [dict(variant=name, item=i, score=s, tokens=tokens, **extra) for i, s in enumerate(scores) if s is not None]

        def top(*parts, baseline=""):
            return self.experiment([row for part in parts for row in part], baseline)[0].get("Top variant")

        base = [.80, .90, .70, .85, .95, .75, .88, .79]
        noise = [.01, -.01, .02, -.02, .01, -.01, .02, -.02]
        plus = lambda change: [b + change + n / 4 for b, n in zip(base, noise)]
        values, panels = self.experiment(rows("base", base) + rows("lean", [b + n for b, n in zip(base, noise)], 60))
        self.assertEqual((values["Top variant"], values["Tokens change"], values["Items that got worse"]), ("lean (unclear)", "−40%", "4 of 8"))
        self.assertEqual(panels["01 Task"]["message"], "")
        self.assertEqual([r[0] for r in panels["03 Worst regressions"]["rows"]], ["3", "7", "1", "5"])
        self.assertEqual(top(rows("base", base), rows("up", plus(.05))), "up (better)")
        self.assertEqual(top(rows("base", base), rows("down", plus(-.05), 10)), "down (worse)", "cheap but worse is not a win")
        self.assertEqual(top(rows("base", base), rows("few", base[:3])), "few (too few items)")
        self.assertIsNone(top(rows("base", base)))
        # Scores on different items are not comparable, whatever their averages say.
        self.assertIsNone(top(rows("base", base), [dict(variant="easy", item=f"other{i}", score=1) for i in range(9)]))
        # Failing the hard items must not look like an improvement.
        flaky = rows("flaky", plus(.05)[:7]) + [dict(variant="flaky", item=7, error="timed out")]
        values, panels = self.experiment(rows("base", base) + flaky)
        self.assertEqual(values["Top variant"], "flaky (fails more)")
        self.assertEqual((panels["01 Task"]["message"], panels["01 Task"]["level"]), ("flaky failed 1 of 8 items.", "warn"))
        self.assertEqual(panels["05 Failures"]["rows"], [["flaky", "7", "timed out"]])
        # A rerun replaces its earlier failure; trials of one item count as one item.
        self.assertEqual(top(rows("base", base), flaky, rows("flaky", [None] * 7 + [.84])), "flaky (better)")
        trials = [r for t in range(5) for r in rows("base", base[:2], trial=t) + rows("lucky", [1, 1], trial=t)]
        self.assertEqual(top(trials), "lucky (too few items)")
        # Averaging three trials of 0.1 is off by a rounding error, which is not a win.
        self.assertEqual(top(rows("base", [.1] * 8), *(rows("same", [.1] * 8, 50, trial=t) for t in range(3))), "same (same)")
        # A saving seen on one item is not a saving on all of them.
        values, panels = self.experiment(rows("base", base) + [dict(r, tokens=50 if r["item"] == 0 else None) for r in rows("new", base)])
        self.assertEqual(values["Tokens change"], "−50%, 1 item")
        self.assertEqual(panels["02 Variants"]["rows"][1][4], "50 (−50%, 1 item)")
        # A free baseline has no percentage, and costs of other items say nothing about these.
        self.assertNotIn("Tokens change", self.experiment(rows("base", base, 0) + rows("new", base, 50))[0])
        split = [dict(variant=v, item=i, **{k: n}) for v, n in (("base", 100), ("new", 50)) for i, k in enumerate(["score"] * 6 + ["tokens"] * 6)]
        self.assertNotIn("Tokens change", self.experiment(split)[0])
        # Unscored items must not make the panels disagree.
        extra = [dict(variant=v, item=9, tokens=t, stages=dict(a=t)) for v, t in (("base", 100), ("new", 2000))]
        values, panels = self.experiment(rows("base", base, stages=dict(a=100)) + rows("new", base, 50, stages=dict(a=50)) + extra)
        self.assertEqual(values["Tokens change"], "−50%")
        self.assertEqual([r[4] for r in panels["02 Variants"]["rows"]], ["100", "50 (−50%)"])
        self.assertEqual(panels["04 Tokens per item by stage"]["rows"], [["a", "100", "50", "−50"]])
        # Lower can be better.
        self.experiment(rows("base", base) + rows("down", plus(-.05)))
        self.dash.HIGHER_IS_BETTER = False
        self.assertEqual(self.poll()[0]["Top variant"], "down (better)")
        self.assertEqual(top(rows("lean", base, 50), rows("old", base), baseline="old"), "lean (same)")

    def test_experiment_follows_edits_and_resumed_runs(self):
        rows = lambda name, score, items=range(8): [dict(variant=name, item=i, score=score, tokens=100) for i in items]
        base, up = rows("base", .5), rows("up", .6)
        self.assertEqual(self.experiment(base + up, "base")[0]["Top variant"], "up (better)")
        results, state = self.dash.RUN / "results.jsonl", self.dash.RUN / "status.json"
        def write(lines):
            results.write_text("".join(json.dumps(line) + "\n" for line in lines))
            os.utime(results, (NOW, next(clock)))
        clock = iter(range(NOW, NOW + 99))
        write([dict(base[0], score=.9)] + base[1:] + up)  # Same size, and the end is unchanged.
        self.assertEqual(self.poll()[0]["Top variant"], "up (unclear)")
        # One writer's 0 is another's "0".
        write(base + up + [dict(up[0], item="0", score=.7)])
        self.assertEqual(self.poll()[1]["01 Task"]["current"], 16)
        # A resumed run goes on filling the same file.
        for started in (1, 2):
            state.write_text(json.dumps(dict(state="running", started=NOW + started)))
            self.assertEqual(self.poll()[1]["01 Task"]["current"], 16)
        state.write_text('{"state": "complete"}')
        self.assertEqual(self.poll()[1]["01 Task"]["state"], "COMPLETE")
        state.unlink()
        self.assertEqual(self.poll()[1]["01 Task"]["state"], "RUNNING")
        write(up)
        panels = self.poll()[1]
        self.assertEqual(panels["01 Task"]["message"], "No results for the baseline base.")
        self.assertNotIn("02 Variants", panels)
        write([])
        self.assertEqual(self.poll()[1]["01 Task"]["current"], 0)
        write(base + up)
        self.dash.feed.profile["fields"]["total"] = 16
        self.assertEqual(self.poll()[1]["01 Task"]["state"], "TARGET REACHED")
        results.unlink()
        self.assertEqual(self.poll()[1]["01 Task"]["state"], "SOURCE UNAVAILABLE")

    def test_glob_counts_only_matching_files(self):
        for name in ("a.wav", "a.json", "b.wav"):
            (self.dir / name).write_text("x")
        check = lambda *extra: subprocess.run([sys.executable, WATCH, *extra, "--glob", "*.wav", str(self.dir), "--check"], capture_output=True, text=True)
        self.assertIn("progress  2 / 0 files", check("-t", "files").stdout)
        self.assertIn("--glob needs", check("-t", "status").stderr)

    @unittest.skipUnless(os.environ.get("ANYTOP_BIN"), "set ANYTOP_BIN")
    def test_an_installed_binary_needs_no_checkout(self):
        binary, home, project = Path(os.environ["ANYTOP_BIN"]).resolve(), self.dir / "home", self.dir / "project"
        for folder in (home / ".claude", project):
            folder.mkdir(parents=True)
        env = {k: v for k, v in os.environ.items() if not k.startswith(("ANYTOP", "XDG"))} | {"HOME": str(home)}
        call = lambda *args, code=0: self.assertEqual((out := subprocess.run(
            [str(a) for a in args], cwd=project, env=env, capture_output=True, text=True)).returncode, code, out.stderr) or out.stdout
        self.assertIn("usage: anytop watch", call(binary, "watch", "--help"))
        call(binary, "run", "job", "--", sys.executable, "-c", "print('progress 3/4 loss=0.5'); raise SystemExit(3)", code=3)
        self.assertIn("FAILED", call(binary, "watch", "-t", "command", "job", "--preview", "100x32"))
        call(binary, "watch", "--new", "experiment", "dash.py")
        (project / "run").mkdir()
        (project / "run/results.jsonl").write_text('{"variant": "a", "item": 1, "score": 1}\n')
        env["ANYTOP_BIN"] = str(binary)
        self.assertIn("Variants", call(sys.executable, "dash.py", "--preview", "100x32"))
        # The skill lands where agents look, updates itself and leaves a developer's link alone.
        skill = home / ".claude/skills/anytop-dashboard"
        self.assertEqual(call(binary, "skill").count("installed"), 2)
        (skill / "SKILL.md").write_text("old")
        self.assertIn("up to date", call(binary, "skill"))
        self.assertEqual((skill / "SKILL.md").read_text(), (ROOT / "skills/anytop-dashboard/SKILL.md").read_text())
        (skill / "SKILL.md").unlink()
        skill.rmdir()
        skill.symlink_to(project)
        self.assertIn("(a link)", call(binary, "skill"))
        self.assertFalse((project / "SKILL.md").exists())
        self.assertEqual(Path(call(binary, "files").strip()), home / ".local/share/anytop")

    def test_new_dashboard_runs_and_never_overwrites(self):
        target = self.dir / "dash.py"
        command = [sys.executable, WATCH, "--new", "dashboard", str(target)]
        subprocess.run(command, check=True, capture_output=True)
        self.assertNotEqual(subprocess.run(command, capture_output=True).returncode, 0)
        (self.dir / "run").mkdir()
        (self.dir / "run/state.json").write_text(json.dumps(dict(
            state="running", done=3, total=9, failed=0, workers=[dict(name="w1", jobs=3, state="running")])))
        run = [sys.executable, str(target)]
        lines = subprocess.run([*run, "--once"], check=True, capture_output=True, text=True).stdout.splitlines()
        self.assertEqual([json.loads(line)["type"] for line in lines], ["status", "table"])
        (self.dir / "run/samples.jsonl").write_text('{"queue": 9}\nbroken\n{"queue": 7}\n{"queue": 6, "event": "w1 joined"}\n')
        result = subprocess.run([*run, "--once"], check=True, capture_output=True, text=True)
        updates = [json.loads(line) for line in result.stdout.splitlines()]
        self.assertEqual([u["type"] for u in updates], ["status", "table", "metric", "metric", "metric", "log"])
        self.assertEqual(updates[0]["message"], "")
        self.assertNotIn("REVIEW", result.stderr)
        if os.environ.get("ANYTOP_BIN"):
            frame = subprocess.run([*run, "--preview", "140x40"], check=True, capture_output=True, text=True).stdout
            self.assertEqual(len(frame.splitlines()), 40)
            for expected in ("● RUNNING", "■·", "33.3%", "Workers", "Queue", "Events"):
                self.assertIn(expected, frame)
        (self.dir / "run/state.json").write_text('{"state": "running", "done": 3, "total": 0, "failed": 2, "workers": []}')
        (self.dir / "run/samples.jsonl").write_text('{"queue": 2}\n{"queue": "unknown"}\n{"queue": 3}\n')
        result = subprocess.run([*run, "--once"], check=True, capture_output=True, text=True)
        updates = [json.loads(line) for line in result.stdout.splitlines()]
        self.assertEqual(updates[0]["message"], "2 jobs failed.")
        self.assertEqual([u["type"] for u in updates], ["status", "remove", "metric", "metric"])
        (self.dir / "run/state.json").unlink()
        self.assertNotEqual(subprocess.run([*run, "--once"], capture_output=True).returncode, 0)

    @unittest.skipUnless(os.environ.get("ANYTOP_BIN"), "set ANYTOP_BIN")
    def test_terminal_accepts_keys_and_is_restored(self):
        self.write(time.time(), done=4, total=9, state="running", metrics=dict(loss=1))
        # A shell leads the session, as in real use, and compares settings before and after.
        script = 'old=$(stty -g); "$@"; sleep 1; [ "$old" = "$(stty -g)" ] && echo SETTINGS-RESTORED'
        for interrupt in (False, True):
            master, slave = pty.openpty()
            fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 40, 120, 0, 0))

            def setup():
                os.setsid()
                fcntl.ioctl(0, termios.TIOCSCTTY, 0)

            shell = subprocess.Popen(["sh", "-c", script, "sh", sys.executable, WATCH, str(self.dir)], stdin=slave,
                                     stdout=slave, stderr=slave, preexec_fn=setup, env={**os.environ, "TERM": "xterm-256color"})
            output, sent = b"", False
            deadline = time.monotonic() + 15
            while b"SETTINGS-RESTORED" not in output and time.monotonic() < deadline:
                if select.select([master], [], [], .05)[0]:
                    output += os.read(master, 65536)
                elif shell.poll() is not None:
                    break
                if not sent and b"RUNNING" in output:
                    sent = True
                    if interrupt:
                        # Killing only the feeder must still let AnyTop leave the alternate screen.
                        feeder = subprocess.check_output(["pgrep", "-P", str(shell.pid)], text=True).split()[0]
                        os.kill(int(feeder), signal.SIGTERM)
                    else:
                        os.write(master, b"q")
            shell.kill()
            shell.wait()
            os.close(master)
            os.close(slave)
            self.assertTrue(sent, output[-500:])
            self.assertIn(b"\x1b[?1049l", output)
            self.assertIn(b"SETTINGS-RESTORED", output)


if __name__ == "__main__":
    unittest.main()
