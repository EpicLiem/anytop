#!/usr/bin/env python3
"""Compare variants with a baseline in AnyTop: is one better, what does it cost, what did it break?

  python3 this_file.py --preview   # print one frame as text
  python3 this_file.py             # open it in a terminal

Reads run/results.jsonl (or a .csv), one line per result, in any order:
  {"variant": "baseline", "item": "doc-01", "score": 0.91, "tokens": 5120}
  {"variant": "compact", "item": "doc-01", "score": 0.92, "tokens": 3900, "stages": {"draft": 2700, "review": 1200}}
  {"variant": "compact", "item": "doc-02", "error": "timed out"}
Add "updated" (a timestamp) to get the speed of the results already in the file. Repeat an item with a different "trial". Otherwise its latest line replaces the earlier one,
so that line should include what the retries cost. A run/status.json is optional; reporter.py
or `anytop run` writes one, and it adds the task's real state.
"""
from collections import defaultdict
import math
from pathlib import Path
import sys

sys.path.insert(0, "@ANYTOP_SCRIPTS@")
from anytop_watch import Feed, finite, lookup, number, remove, run_dashboard, table, validate  # noqa: E402

RUN = Path(__file__).resolve().parent / "run"
RESULTS = "results.jsonl"
TOTAL = 0  # Results expected over all variants, or 0 to use "total" from status.json.
BASELINE = ""  # Name of the variant to compare with. Empty takes the first one in the file.
# Field names, dotted when nested. The item is what gets sampled: if several results share a
# document or a speaker, use that, or the ranges below will look surer than they are.
VARIANT, ITEM, TRIAL, ERROR = "variant", "item", "trial", "error"
SCORE, SCORE_NAME, HIGHER_IS_BETTER = "score", "score", True
COST, COST_NAME = "tokens", "tokens"
STAGES = "stages"  # Optional object with the cost of each step.
# Each range covers one comparison. With many variants, or a run stopped as soon as one looks
# good, the best will look better than it is, so confirm it on items not used to choose it.
MIN_ITEMS = 6  # Shared items needed before any claim.
STAGE_PANEL = f"04 {COST_NAME.capitalize()} per item by stage"

feed = Feed(validate({
    "sources": [
        {"type": "json", "path": "status.json", "optional": True},
        {"type": "csv" if RESULTS.endswith(".csv") else "jsonl", "path": RESULTS,
         "rows": "results", "key": [VARIANT, ITEM, TRIAL]},
    ],
    "fields": {"done": "results_count", "total": TOTAL or "total", "initial": "initial", "state": "state", "updated": "updated",
               "started": "started", "pid": "pid", "host": "host", "message": "message"},
    "unit": "results",
    "stale_seconds": 600,  # Longer than the slowest single result.
    "rate_window_seconds": 1800,
}), RUN)


def mean(values):
    return sum(values) / len(values)


def signed(value):
    return ("+" if value > 0 else "−" if value < 0 else "") + number(abs(value))


def percent(ratio):
    """A signed change such as −12%. Only an exact 100% is shown as one."""
    size = f"{abs(ratio):.0%}"
    if size == "0%":
        return "0%" if not ratio else "<1%"
    if size == "100%" and abs(ratio) < 1:
        size = ">99%"
    return ("+" if ratio > 0 else "−") + size


def margin(values):
    """Half the width of the 95% range of a mean, from Student's t, so few items give a wide range."""
    n, center = len(values), mean(values)
    z, d = 1.95996, n - 1
    t = z + (z**3 + z) / (4 * d) + (5 * z**5 + 16 * z**3 + 3 * z) / (96 * d**2) \
        + (3 * z**7 + 19 * z**5 + 17 * z**3 - 15 * z) / (384 * d**3)
    return t * (sum((v - center)**2 for v in values) / d / n) ** .5


class Variant:
    def __init__(self, name):
        self.name, self.items = name, set()
        self.failures = {}  # Item to last error.
        self.scores, self.costs, self.stages = {}, {}, {}
        self.change = self.low = self.high = self.saving = None
        self.score = self.cost = None  # Means over the items compared, so they fit the change beside them.
        self.drops, self.shared, self.paid, self.result, self.flaky = [], 0, 0, "", False

    def compare(self, base):
        """Judge only the items both have scored; other items may be easier or harder."""
        better = 1 if HIGHER_IS_BETTER else -1
        both = [i for i in base.scores if i in self.scores]
        self.shared = len(both)
        if both:
            pairs = [(self.scores[i], base.scores[i]) for i in both]
            gaps = [0 if math.isclose(a, b, rel_tol=1e-9, abs_tol=1e-12) else a - b for a, b in pairs]
            self.change, self.score = mean(gaps), mean([a for a, _ in pairs])
            self.drops = sorted((gap * better, item) for gap, item in zip(gaps, both) if gap * better < 0)
        if len(both) < MIN_ITEMS:
            self.result = "too few items"
        else:
            spread = margin(gaps)
            self.low, self.high = self.change - spread, self.change + spread
            low, high = sorted((self.low * better, self.high * better))
            self.result = "better" if low > 0 else "worse" if high < 0 else "same" if low == high else "unclear"
        # A score that leaves out failed items flatters whoever failed them.
        self.flaky = len(self.failures) > len(base.failures)
        if self.flaky and self.result in ("better", "same", "unclear"):
            self.result = "fails more"
        # The same items again, so a saving and a score change always describe the same work.
        paid = [i for i in both if i in base.costs and i in self.costs]
        self.paid = len(paid)
        self.cost = mean([self.costs[i] for i in paid]) if paid else None
        before = sum(base.costs[i] for i in paid)
        self.saving = 1 - sum(self.costs[i] for i in paid) / before if before > 0 else None


def load():
    """Variants in file order, with repeat trials of an item averaged."""
    grouped = defaultdict(lambda: defaultdict(list))
    for row in lookup(feed.record, "results") or []:
        name, item = lookup(row, VARIANT), lookup(row, ITEM)
        if name not in (None, "") and item not in (None, ""):
            grouped[str(name)][str(item)].append(row)
    variants = []
    for name, items in grouped.items():
        variant = Variant(name)
        variant.items = set(items)
        for item, rows in items.items():
            errors = [lookup(row, ERROR) for row in rows if lookup(row, ERROR)]
            scores = [finite(lookup(row, SCORE)) for row in rows if not lookup(row, ERROR)]
            costs = [finite(lookup(row, COST)) for row in rows]
            if errors:
                variant.failures[item] = str(errors[-1])
            scores = [score for score in scores if score is not None]
            if scores:
                variant.scores[item] = mean(scores)
            if None not in costs:
                variant.costs[item] = mean(costs)
            stages = [s for s in (lookup(row, STAGES) for row in rows) if isinstance(s, dict)]
            if len(stages) == len(rows):
                variant.stages[item] = {k: sum(finite(s.get(k)) or 0 for s in stages) / len(rows)
                                        for k in dict.fromkeys(k for s in stages for k in s)}
        variants.append(variant)
    base = next((v for v in variants if v.name == BASELINE), None) if BASELINE else variants[0] if variants else None
    others = [v for v in variants if v is not base]
    if base:
        paid = [cost for item, cost in base.costs.items() if item in base.scores]
        base.score, base.cost = mean(base.scores.values()) if base.scores else None, mean(paid) if paid else None
    for variant in others if base else ():
        variant.compare(base)
    return base, others


def pick(base, others):
    """The variant worth reading about: a clear gain, else the cheapest that is not worse."""
    better = 1 if HIGHER_IS_BETTER else -1
    ready = [v for v in others if v.shared >= MIN_ITEMS]
    sound = [v for v in ready if v.result != "worse" and not v.flaky]
    gains = [v for v in sound if v.result == "better"]
    if gains:
        return max(gains, key=lambda v: v.change * better)
    cheaper = [v for v in sound if v.paid >= MIN_ITEMS and v.saving is not None and v.saving >= .01]
    if cheaper:
        return max(cheaper, key=lambda v: v.saving)
    return max(sound or ready or [v for v in others if v.shared], key=lambda v: v.change * better, default=None)


def summary(best):
    """The comparison in a few values for the header."""
    if best is None:
        return []
    values = [["Top variant", f"{best.name} ({best.result})"], [f"{SCORE_NAME.capitalize()} change", signed(best.change)]]
    if best.saving is not None:
        values.append([f"{COST_NAME.capitalize()} change", cost_change(best)])
    return [*values, ["Items that got worse", f"{len(best.drops)} of {best.shared}"]]


def cost_change(variant):
    """Says so when it rests on fewer items than the score change."""
    count = "" if variant.paid == variant.shared else f", {variant.paid} item{'s' * (variant.paid != 1)}"
    return percent(-variant.saving) + count


def alert():
    """Shown above the progress bar, so only for what needs attention."""
    base, others = load()
    if base is None:
        return f"No results for the baseline {BASELINE}." if BASELINE and others else ""
    failed = [f"{v.name} failed {len(v.failures)} of {len(v.items)} items" for v in (base, *others) if v.failures]
    return ". ".join(failed) + "." if failed else ""


def comparison(base, others):
    better = 1 if HIGHER_IS_BETTER else -1
    ranked = sorted(others, key=lambda v: -v.change * better if v.change is not None else float("inf"))
    rows = []
    for v in [base, *ranked]:
        change = "" if v is base else "—" if v.change is None else signed(v.change)
        if v.low is not None:
            change += f" ({signed(v.low)} to {signed(v.high)})"
        cost = "—" if v.cost is None else number(v.cost)
        if v.saving is not None:
            cost += f" ({cost_change(v)})"
        items = (f"{len(v.scores):,}" if v is base else f"{v.shared:,} of {len(base.scores):,}") + (f", {len(v.failures)} failed" if v.failures else "")
        rows.append([v.name, items, "—" if v.score is None else number(v.score), change, cost,
                     "baseline" if v is base else v.result])
    keep = [i for i in range(6) if i != 4 or any(v.cost is not None for v in (base, *others))]
    labels = ["Variant", "Items", SCORE_NAME.capitalize(), "Change (95% range)",
              f"{COST_NAME.capitalize()}/item", "Result"]
    return table("02 Variants", [labels[i] for i in keep], [[row[i] for i in keep] for row in rows])


def collect():
    updates = feed.updates()
    base, others = load()
    if base is None:  # Nothing to compare with, so nothing old may stay on screen.
        names = ("02 Variants", "03 Worst regressions", STAGE_PANEL, "05 Failures")
        return updates + [remove(name) for name in names]
    best = pick(base, others)
    updates[0]["fields"] = summary(best) + updates[0]["fields"]
    updates.append(comparison(base, others))

    drops = [[item, number(base.scores[item]), number(best.scores[item]), signed(best.scores[item] - base.scores[item])]
             for _, item in best.drops[:8]] if best else []
    updates.append(table("03 Worst regressions", ["Item", base.name, best.name, "Change"], drops) if drops
                   else remove("03 Worst regressions"))

    shared = [i for i in base.stages if i in best.stages and i in base.scores and i in best.scores] if best else []
    stages = []
    for stage in dict.fromkeys(k for i in shared for v in (base, best) for k in v.stages[i]):
        before, after = (mean([v.stages[i].get(stage, 0) for i in shared]) for v in (base, best))
        stages.append([stage, f"{before:,.0f}", f"{after:,.0f}", signed(round(after - before))])
    updates.append(table(STAGE_PANEL, ["Stage", base.name, best.name, "Change"], stages, meters=[2]) if stages else remove(STAGE_PANEL))

    failed = [[v.name, item, error] for v in (base, *others) for item, error in v.failures.items()]
    updates.append(table("05 Failures", ["Variant", "Item", "Error"], failed[-8:]) if failed else remove("05 Failures"))
    return updates


feed.failures = alert

if __name__ == "__main__":
    # panels="none" gives the experiment the whole screen; "cpu,mem" keeps only those two.
    sys.exit(run_dashboard(collect, title="Experiment", interval=2, panels="cpu,mem,net,proc,disks,gpu"))
