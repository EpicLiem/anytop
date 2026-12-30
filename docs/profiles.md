# Creating dashboards

`anytop watch` reads the files a task already writes. Quitting the dashboard
leaves the task running. Both `anytop watch` and `anytop run` need `python3`
3.9 or newer on your `PATH`.

Run `anytop files` to unpack the scripts, templates and guides and print
their directory. Copy files you want to edit into your project. For example,
`cp "$(anytop files)/templates/reporter.py" .` copies the Python reporter.

## Create one

```sh
anytop watch --new training my-profile.json   # map existing data to panels, no code
anytop watch --new dashboard my_dash.py       # full control in Python
```

For calculations or custom panels, edit the Python starter's `collect()`.
Lead with one `status` for state, progress and a few labeled values. Use a
`table` for comparisons, a `metric` for a trend or a `log` for events.
In `dashboard.py`, have `alert(state)` return a short warning when something
needs attention and an empty string otherwise.

Profiles and the Python starters default to `cpu,mem,net,proc,disks,gpu`.
Shorten the list to keep fewer panels. The `remote` template gives the task
the whole screen with `"panels": "none"` because system readings are local.

In Python, `table("Workers", ["Name", "Jobs"], [["East", 42], ["West", 84]], meters=[1])`
draws bars scaled to the largest count. Percentage strings like `"42%"` use 100.
When the table empties, return `remove("Workers")` in the list of updates.
Use the same [ordering prefix](telemetry.md#event-format) in both names, if any.

`--preview [WxH]` prints one frame as plain text. Previews and `--once` on either
Python starter send `REVIEW` suggestions to stderr without changing the exit code.
The review flags a status `message` at level `ok` or `info`. Use `warn` or `error` for alerts.

## Pick a starting point

`anytop watch --list-templates` shows each bundled profile's top-level
`description` and lists the Python starters, available with `--new` only.

| Situation | Use |
| --- | --- |
| You can edit a Python task | Copy [`templates/reporter.py`](https://github.com/EpicLiem/anytop/blob/main/templates/reporter.py), then `anytop watch RUN_DIR` |
| You are about to start any other command | `anytop run RUN_DIR -- command…`, then `anytop watch -t command RUN_DIR` |
| It appends JSON lines (training metrics) | `anytop watch -t training RUN_DIR` |
| It writes trials to `status.json` | `anytop watch -t sweep RUN_DIR` |
| It scores variants on the same items | [Compare variants](#compare-variants) with `anytop watch --new experiment dash.py` |
| It writes one summary row per method | [Keep the rows in a table](#keep-rows-in-a-table) |
| It only produces files | `anytop watch -t files --total 5000 OUTPUT_DIR` |
| It runs on another machine | `anytop watch --new remote remote.json`, then edit the host and path and use `-p` |
| It is already running with its own format | Copy the closest template and edit it, use `-p` |

The `sweep` template lists trials by score, highest first (`"sort": "-score"`).
Use `"sort": "score"` when lower scores are better.

`--check` prints the state, progress and panels. Exit 0 means a nonempty record
loaded without source errors. Check for `MISSING` even then. Entries in `metrics`,
`tables` and `facts` accept `"optional": true`. This changes `MISSING` to `OPTIONAL`
for absent metrics and tables. Missing facts are never reported.

Use `--once` for one batch of JSON events or `--json` for a stream.
Run the dashboard in tmux to keep it across disconnects.

```sh
tmux new -s mytask 'anytop watch -t training runs/exp1'
```

`anytop run` stays attached to its command, so start it in tmux or with `nohup`
if it must outlive the shell. It refuses a directory that already holds a run.

## Compare variants

Create the [experiment starter](https://github.com/EpicLiem/anytop/blob/main/templates/experiment.py) beside the `run`
directory. It reads `run/results.jsonl` and, if present, `run/status.json`.

```sh
anytop watch --new experiment dash.py
python3 dash.py --preview 160x48
python3 dash.py
```

Each line records one variant on one item. For CSV, set `RESULTS = "results.csv"`
and use a header such as `variant,item,score,tokens,trial,error`.

```jsonl
{"variant":"base","item":"a","score":0.91,"tokens":500,"stages":{"first":300,"last":200}}
{"variant":"small","item":"a","score":0.92,"tokens":400,"stages":{"first":250,"last":150}}
{"variant":"small","item":"b","error":"timed out"}
```

Set `BASELINE = "base"` to keep the reference fixed. Otherwise the first variant
in the file becomes the baseline. Edit `RUN`, the field names and units to match
the data. Set `HIGHER_IS_BETTER = False` for a score such as elapsed time.

Choose the independent unit for `ITEM`. For repeated measurements of one
sample, give each a different `trial`. They count separately toward progress
but their scores are averaged per item. A later line with the same variant,
item and trial replaces the earlier one. Include retry costs in that line.

In the Variants table, `6 of 7` means the variant scored six of the seven
items the baseline scored. The baseline score averages all seven. The variant's
score and change use only the six shared items. Change is the mean of the
paired differences, always variant minus baseline. When coverage differs,
subtracting the displayed scores can give a different answer.

The header pairs `Top variant` with its result, for example `lean (unclear)`.
It also shows the score change, cost change when available and how many
items got worse. The top variant is the one being compared in detail.
Check the result before calling it a winner. An `unclear` result leaves room
for a loss. If you pick a winner from many variants, confirm it on fresh items.

By default, the starter needs six shared scores (`MIN_ITEMS`) for an
approximate 95% paired t interval. Until then, the result is `too few items`.
Worst regressions lists up to eight items for the top variant.

The baseline's cost per item averages its scored items with a known cost.
For other rows, the mean cost and percentage change use only items where
both variants report a score and a cost. If fewer items qualify for cost
than for score, the change includes the count, for example `−50%, 1 item`.
A saving can determine the top variant only when at least `MIN_ITEMS`
qualify for both. Include a `stages` object on both sides in JSONL to
compare mean cost per step on items both scored.

Use a nonempty `error` for failures. An item with a failed trial still
contributes its successful scores and counts once toward failures. The
starter alerts on failed items or when results arrive without the named
baseline. Add an `updated` timestamp to each row to estimate speed from
past results.

## Profile

```json
{
  "title": "Protein folding",
  "sources": [
    {"type": "json", "path": "state.json"},
    {"type": "log", "path": "worker.log", "patterns": ["rmsd=(?P<rmsd>[\\d.]+)"]}
  ],
  "fields": {"done": "progress.step", "total": 50000, "updated": "time", "pid": "pid",
             "message": "progress.error"},
  "metrics": [{"field": "rmsd", "label": "RMSD", "unit": "Å"}],
  "tables": [{"title": "Workers", "field": "workers", "sort": "-done",
              "columns": [{"field": "name", "label": "Worker"},
                          {"field": "done", "of": "total", "label": "Progress", "meter": true}]}],
  "facts": [{"field": "seed", "label": "Seed"}],
  "unit": "steps"
}
```

Unknown keys are errors, so typos surface at once.

### Sources

Sources merge into one record in order. Later values win. Relative paths start
at the run directory. A source that fails is reported, and its last values stay.

| Type | Keys | Reads |
| --- | --- | --- |
| `json` | `path` | A whole JSON object. The writer should replace the file atomically |
| `jsonl` | `path`, `rows`, `key` | One JSON object per line. Other lines are skipped |
| `csv` | `path`, `rows`, `key` | Header plus appended rows |
| `log` | `path`, `patterns`, `show`, `key_values` | Named regex groups, plus the lines themselves unless `show` is false |
| `command` | `argv`, `patterns`, `timeout_seconds` | JSON on stdout, or regex matches when `patterns` is set |
| `files` | `glob` | `files`, `bytes` and `mebibytes` for matching files. Modification times seed the graphs and rate at startup |

Any source accepts `"optional": true`. Use it for a file that may be absent.
If the file disappears, its values clear without a source error. Invalid JSON
in a `json` source still raises a source error.

Each `json` or `command` snapshot replaces that source's values, facts and
tables. Graphs stay visible even for omitted metrics. A change in a mapped
`pid` or `started` resets graphs and the log. Tables built with `rows` keep
the results already in the file when a run resumes.

Map `updated` to avoid graphing the same reading twice. Without `updated` or
metric history, AnyTop uses the JSON file's modification time and counts
every command poll as a new reading.

For `log`, `"key_values": true` collects `name=number` pairs such as `loss=0.4`
into `values` on lines where a pattern captured a named group. The `command`
template graphs these with `"metrics_from": "values"`. For JSONL, CSV and logs
over 9 MiB, the initial read uses the first 1 MiB and last 8 MiB unless
you set `rows`.

`files` skips dotfiles and files in hidden directories unless a part of the
glob starts with a dot. To skip metadata beside each output, use
`anytop watch -t files --glob '*.png' OUTPUT_DIR`. Use `'**/*.png'` to
include subdirectories. Quote the pattern so the shell leaves it intact.
`--glob` overrides every `files` source in the profile.

`command` runs a program every refresh with your permissions, without a shell.
Use trusted profiles and raise `refresh_seconds` for slow or remote commands.

### Keep rows in a table

If each method already has a score and a range, display them directly.
Save this profile as `methods.json` and run
`anytop watch -p methods.json RUN_DIR --check`.

```json
{
  "sources": [{"type": "csv", "path": "results.csv", "rows": "methods", "key": "method"}],
  "fields": {"done": "methods_count"},
  "unit": "methods",
  "tables": [{"title": "Methods", "field": "methods", "sort": "-score",
              "columns": [{"field": "method"}, {"field": "score"}, {"field": "gain"},
                          {"field": "gain_low"}, {"field": "gain_high"}]}]
}
```

For CSV or JSONL, `"rows": "methods"` reads the whole file, keeps the rows in
memory at `methods` and puts their count in `methods_count`. The table shows
up to 200 rows after sorting. End each record with a newline. When the file
size or modification time changes, the watcher checks earlier rows for edits.
An empty file resets the count to zero.

Without `key`, every row counts. With `"key": "method"`, a later row for the
same method replaces its previous row. Use a list such as `["method", "item"]`
when both fields identify a result. Keys compare as text, so `7` and `"7"`
match. Check that each row supplies the key.

### Fields

A string is a dotted path (`workers.0.name`). A number is a constant.

| Field | Meaning |
| --- | --- |
| `done`, `total` | Progress. Without `total` there is no bar or ETA |
| `initial` | Work already finished when a resumed run began |
| `state` | `done`, `complete`, `success`… and `failed`, `error`, `killed`… are final |
| `updated`, `started` | Last update and start time in epoch seconds, epoch milliseconds or ISO 8601 |
| `elapsed` | Seconds, when there is no `started` |
| `pid`, `host` | Check a local process and its memory. If supplied, `host` must match `hostname`. Omit both for remote jobs, as the `remote` template does |
| `unit` | Unit of work for progress and throughput |
| `message` | Path to a failure reason or the last step, such as `progress.error` |

`updated` gives remote data its true age. Together with `started`, it preserves
the duration of a finished run in a copied file. For a running local job, a
newer file modification time also counts as activity.

Metric, fact and column labels default to readable field names (`val_loss`
becomes `Val loss`). Set `label` to override. Use `metrics` with optional `scale`
or `metrics_from` for numeric fields in an object. Up to 12 metrics are selected.
`history_from` supplies each metric's history at startup and between polls.

A table accepts a list of objects, an object of objects (each key becomes
`key`) or a plain object. Empty tables disappear. Without `columns`, a numeric
`done` and nonzero `total` become one Progress bar. In explicit columns,
`"meter": true` shows a 0–1 fraction as a percentage. For counts, set `of` to
the field holding the total.

Other keys include `title`, `theme`, `interval_ms`, `refresh_seconds` (default 2),
`stale_seconds` (default 60, 0 disables) and `rate_window_seconds` (default 300).
The command line overrides `run_directory`, which is relative to the profile.

## Reading the state

| State | Meaning |
| --- | --- |
| `COMPLETE` / `FAILED` | The task said so |
| `TARGET REACHED` | `done` reached `total`, but the task has not reported success |
| `EXITED AT TARGET` | As above, and its process has gone |
| `PROCESS NOT RUNNING` | The process disappeared before reporting a result |
| `WAITING FOR OUTPUT` | The `files` template has yet to see a matching file |
| `STALE` | Nothing has changed for `stale_seconds`. Set this above your slowest step |
| `SOURCE UNAVAILABLE` | All sources failed. The values shown are old |

The watcher reserves the line under the title for alerts. It ignores a
task's own `message` during normal progress and on success. Put routine
values in `facts`, graphs or tables.

- A source that can't be read raises an alert, even while others work. The
  error also appears in the log.
- `STALE` and `PROCESS NOT RUNNING` include the task's last message if available.
- On failure, the watcher shows the task's message. Without one, it includes
  the last output line if available.
- Otherwise, the first table with failed rows can raise an alert such as
  “1 of 8 trials failed.” The watcher checks each row's `state` or `status`
  and skips cancellations. An alert changes an `ok` level to `warn` and
  leaves the task state alone.

ETA uses recent throughput or the run average. The estimated local finish time
appears in parentheses when available. Memory shows summed RSS and process
count for a live local process tree. Shared pages count once per process.
