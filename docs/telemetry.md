# Send dashboard events

AnyTop accepts one UTF-8 JSON object per line. Write a newline and flush after
each event you want to see immediately. Send diagnostics to a separate stream.
Blank lines are ignored.

## Choose an input

Save the [sample producer](https://github.com/EpicLiem/anytop/blob/main/examples/telemetry.py)
as `telemetry.py` in your current directory. On Linux, pipe its output to AnyTop.

```sh
python3 telemetry.py | anytop --input -
```

The UI draws on stderr, which must be a terminal for interactive use.
With `--input -`, stdin carries events. Linux can read keys from the controlling
terminal while the pipe is open. On macOS, use a named pipe (FIFO) to leave
stdin available for keys, as the [Python watcher](https://github.com/EpicLiem/anytop/blob/main/scripts/anytop_watch.py) does.

```sh
run=$(mktemp -d)
mkfifo "$run/events"
python3 telemetry.py > "$run/events" &
anytop --input "$run/events"
```

Opening a FIFO waits for a writer before the UI starts. A regular file is
read once to the end. To follow a growing file, use a [profile](profiles.md).

By default the last values stay on screen after input ends and the system
monitor keeps running. Press `q` to quit or add `--exit-on-eof` for automatic
shutdown. For a plain-text frame on stdout, use `--preview WIDTHxHEIGHT`.
It buffers the input until EOF, so use a finite stream. Sizes range from
36 × 12 to 500 × 200. Dots mark the empty part of a bar.

## Event format

Save these examples as `telemetry.jsonl` to try them together.

```jsonl
{"type":"status","id":"Import","state":"RUNNING","level":"warn","message":"Two files need a retry.","current":120,"total":1000,"unit":"files","fields":[["ETA","4m 10s"]]}
{"type":"progress","id":"Download","current":120,"total":1000}
{"type":"metric","id":"Loss","value":0.031,"unit":""}
{"type":"log","id":"Events","message":"Shard 12 · done"}
{"type":"table","id":"Workers","columns":["Name","Jobs"],"rows":[["alpha","42"],["beta","38"]],"meters":[1]}
{"type":"table","id":"Stages","columns":["Stage","Done"],"rows":[["Parse","80%"]],"meters":[1]}
{"type":"remove","id":"Workers"}
```

```sh
anytop --input telemetry.jsonl --preview 160x48
anytop --input telemetry.jsonl
anytop --input telemetry.jsonl --exit-on-eof
```

Every event requires `type` and `id`. Reuse an ID to update a panel.
Changing its type replaces the old panel and its history.

| Type | Other required fields | Effect |
| --- | --- | --- |
| `status` | `state` | Replace a full-width header pinned above the other panels. |
| `progress` | `current`, `total` | Update a count, rate, elapsed time and ETA when available. |
| `metric` | `value` | Append a finite number to a graph scaled to the rolling minimum and maximum. Negative values are allowed. |
| `log` | `message` | Append a line, newest at the bottom. |
| `table` | `columns`, `rows` | Replace all column labels and rows. Use strings for labels and cells, including numbers. |
| `remove` | None | Delete the panel and its history. |

- **Status** accepts `level` (`info` by default, `ok`, `warn` or `error`),
  label/value string pairs in `fields`, and optional `current`, `total` and
  `unit`. Reserve `message` for a short alert at level `warn` or `error`.
  It wraps to two lines under the title. Send the next status without
  `message` to clear the alert. Direct events display whatever you send.
  [Profiles](profiles.md#reading-the-state) use a task's own message only
  when it fails, goes stale or stops unexpectedly.
- **Progress** also accepts `message`. Counts are nonnegative integers, with
  `total` set to `0` when unknown. Rate is measured from the first count
  received. Decreasing `current` restarts the timer.
- **Metric** accepts an optional `unit` such as `"ms"`.
- **Table** accepts `meters`, a list of zero-based column indexes. A cell
  like `"42%"` fills 42% of the bar. Plain numbers scale to the largest
  positive value in their column. Keep units in the heading. The live UI
  colors whole cells such as `passed`, `running`, `blocked` and `failed`.

IDs sort as strings. Use prefixes like `02 Workers` and `10 Events` to set
the order. The numeric prefix and separator are hidden. Panels fill rows
sized to their contents, up to four per row at about 45 columns each.
Earlier rows can have fewer, wider panels. Graphs and logs use spare height.
Use `[` and `]` to bring another panel to the front. See [controls](https://github.com/EpicLiem/anytop/blob/main/docs/configuration.md#controls).

## Limits and errors

| Resource | Limit |
| --- | --- |
| Input line, including its newline | 1 MiB |
| Panel ID | 1–128 bytes, no control characters |
| Each other text field, label or cell | 4,096 bytes |
| Status fields | 16 pairs |
| Table | 1–32 columns, up to 1,000 rows of equal width |
| Custom panels, including pinned headers | 64 |
| History per graph or log | 240 samples or messages |
| Live event queue | 1,024 events |

The live reader waits for queue space when a producer gets ahead. Malformed
JSON, unknown fields and invalid events stop the reader. The CLI tries to
log the error in `input errors` and reports it on exit. Preview returns
errors directly. If the live dashboard has reached its panel limit, it
displays a warning and skips new panels. Remove an old ID to free a slot.
