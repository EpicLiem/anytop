---
name: anytop-dashboard
description: Create an AnyTop terminal dashboard for a task. Use only when the user explicitly asks for AnyTop by name, such as "make an anytop dashboard for this". Never use or suggest it otherwise, including for long-running tasks, monitoring, progress, or other dashboards and charts.
---

If `anytop` is missing, ask before installing it with `brew install epicliem/tap/anytop` or `cargo install anytop --locked`.

Stay in the user's project. Resolve the loaded skill's symlink or find it here.

```sh
root=$(unset CDPATH; cd -P "$HOME/.agents/skills/anytop-dashboard" 2>/dev/null && cd ../.. && pwd -P)
[ -f "$root/scripts/anytop_watch.py" ] || root=$(anytop files)
watch="$root/scripts/anytop_watch.py"
echo "$root" && python3 "$watch" --list-templates
```

Reuse the printed path if shell variables don't persist.

## Decide what the reader needs to know

Start with the reader's question. Is the queue draining? Is the extra accuracy
worth the wait? Read recent records, a log tail or a sample of outputs.

Answer with values, graphs, bars and table order. Leave explanatory sentences,
captions and summaries off the dashboard. Keep the status `message` empty
unless something needs action. Make alerts short and specific, such as
“Worker 3 stopped reporting 12 minutes ago.”

**Before** “The queue grew by 120 jobs in 10 minutes.”\
**After** `Waiting 820 jobs | Arrivals 52/min | Finished 40/min` with a
queue length graph for the last 10 minutes.

- Count real work in the progress bar. Leave your checklist off the dashboard.
- Graph changes over time. Use labeled bars to compare workers.
- Sort tables by what matters. Put costs beside outcomes for the same work.
  Show individual regressions even when the average improves.
- Keep event logs terse, such as `14:12  Worker 3  Restarted`.

Replace run IDs and initials with names the reader uses. Put units in headings.
Round estimates to two or three significant digits or change units to preserve
meaningful differences. Replace outdated panels as the work moves on.

Keep running jobs read-only. Never restart, signal or edit them unless asked.
Use only trusted read-only `command` sources, even for checks. For a new job
without telemetry, see `$root/scripts/anytop_run.py` and the `command` template.
Never invent values. Omit unknown totals. A count at target means `TARGET REACHED`.
Reserve `COMPLETE` for reported success. Set the stale timeout above the slowest step.

For a file that hasn't arrived, check the writer's code or an earlier output.
If neither defines the format, report only its arrival until you can inspect it.
Handle missing or unexpected fields in optional sections separately so other
panels keep working. Never infer pass or fail from an unrecognized verdict.

## Create one file in the user's project

**Experiment** when variants are scored on the same items against a baseline.

```sh
python3 "$watch" --new experiment dashboard.py
```

Edit `RUN`, `RESULTS`, `BASELINE`, field names, units and `HIGHER_IS_BETTER`.
Choose the independent sample as `ITEM`. Give repeats distinct `TRIAL` values
so they average within an item. A later row for the same variant, item and
trial replaces the earlier row. Inspect failures and individual drops.
Read `Change` for the paired difference. The baseline row can cover more
items. Cost comparisons use only items both variants scored and priced.
Keep the count when fewer items have costs. Check the result beside `Top variant`
before claiming a win. `unclear` leaves room for a loss. Confirm a winner
picked from many variants on fresh items.

**Profile** when the data already contains the values. Use the template descriptions
from `--list-templates` to pick a match. Set `run` to the absolute data directory.

```sh
python3 "$watch" --new training dashboard.json
```

Edit the title, sources (paths relative to `run`), fields, units and `stale_seconds`.
Map `started` and `updated` when available, especially for remote or copied data.
Use `facts` for header values. Map `fields.message` to a failure reason or
last step for alerts. Remove unused entries. Mark metrics or
tables that may appear later with `"optional": true`. A column with `"meter": true`
takes a 0–1 fraction or a count with `of` naming its total. See `$root/docs/profiles.md`.

For one summary per method, use a CSV or JSONL source with `"rows": "methods"`,
`"key": "method"`, a table on `methods` and `fields.done` set to `methods_count`.
Use a list of key fields for composite keys. Mark a source `"optional": true`
if its file may be absent. With `-t files`, use `--glob '**/*.png'` to skip sidecars.

**Python** for derived values, joins, custom alerts or layout.

```sh
python3 "$watch" --new dashboard dashboard.py
```

Keep the generated absolute scripts path. Set the data path, title and refresh
interval. Replace `collect()` with a read-only function returning a list of updates.

- `status(name, state, fields=(), current=0, total=0, unit="", level="ok", message="")`
  replaces the header. Use a dict or up to 16 label/value pairs for fields.
  Have `alert(state)` return a warning or `""`. Set `warn` or `error` for alerts.
  Leave `message` empty at `ok` or `info`.
- `table(name, columns, rows, meters=())` replaces a table. Pass labels and rows
  of cells. For `["Worker", "Jobs"]`, use `meters=[1]` (zero-based). Plain numbers
  scale to the largest in that column. A string like `"42%"` fills out of 100.
  The live UI colors whole cells like `running`, `passed`, `blocked` and `failed`.
- `metric(name, value, unit="")` appends a numeric point.
- `log(name, message)` appends a line.
- `remove(name)` clears a panel and its history. Use it when a table empties.

Order panels with stable names and hidden prefixes like `02 Workers`. Seed graphs
oldest first (240 points kept). The `dashboard` starter uses `Tail` to read history
once, then only new lines. Above 9 MiB it skips the middle on startup. For other
sources, track IDs or offsets to avoid duplicate points and log lines.

## Render and refine

Check every `MISSING` even on exit 0. Verify values against the input before previewing.
Only in a checkout (`$root/Cargo.toml` exists), rebuild a missing or stale
binary with `(cd "$root" && cargo build --release --locked)`. Otherwise use
`anytop` on `PATH`. `ANYTOP_BIN` overrides either. Run the matching group below.

```sh
python3 "$watch" -p dashboard.json "$run" --check
python3 "$watch" -p dashboard.json "$run" --preview 160x48
python3 "$watch" -p dashboard.json "$run" --preview 100x32

python3 dashboard.py --once
python3 dashboard.py --preview 160x48
python3 dashboard.py --preview 100x32
```

Render running, finished and failed states using real records or the format
defined by the producer. Never invent test fields. Read each frame for five
seconds without context. Can you answer the question and tell what needs attention
without decoding labels, doing arithmetic or paging? Revise and render again.

Treat `REVIEW` notes on stderr from previews and Python dashboards' `--once` as hints.
Check for missing values and clipping. Preview shows one batch in plain text.

Panels pack into rows sized to their contents, up to four per row at about
45 columns each. Earlier rows can be wider. Graphs and logs take spare height.
Keep the answer visible before paging with `[` and `]`. Only `remote` hides local
system panels by default. Shorten the list or give the task the whole screen
with `"panels": "none"` in a profile or `panels="none"` in `run_dashboard()`.

Give the user the file and the tested command without `--preview WxH`.
For an installed profile, use `anytop watch -p dashboard.json RUN_DIR`.
Use absolute shell-quoted paths and include any required `ANYTOP_BIN`.
The live UI needs a real terminal. Never open it in the agent's tool shell.
