<p align="center">
  <img src="https://raw.githubusercontent.com/EpicLiem/anytop/main/assets/icon.svg" width="72" height="72" alt="">
</p>
<h1 align="center">AnyTop</h1>
<p align="center">
  A btop-style terminal monitor for your machine and the job it’s running.
</p>
<p align="center">
  <a href="#quick-start">Quick start</a> ·
  <a href="docs/profiles.md">Dashboards</a> ·
  <a href="docs/telemetry.md">JSON events</a> ·
  <a href="docs/rust.md">Rust API</a> ·
  <a href="docs/configuration.md#controls">Controls</a>
</p>

If your job already writes logs, metrics or output files, you can watch it
**without changing its code**. You can also send JSON events from any
language or embed AnyTop in a Rust program.

![Training dashboard with an orange status indicator and the alert “gpu-3 stopped reporting 24 minutes ago.”](https://raw.githubusercontent.com/EpicLiem/anytop/main/assets/dashboard.png)

<p align="center"><em>Model training with one unresponsive worker. All values are sample data.</em></p>

The worker table shows the load on each GPU. The graph tracks validation
loss. The alert above the progress bar identifies the silent worker and
shows how long it’s been since its last update.

## Quick start

Install with Homebrew, which builds from source and supplies Rust.

```sh
brew install epicliem/tap/anytop
```

Or use Cargo with Rust 1.88 or newer.

```sh
cargo install anytop --locked
```

In a Unicode terminal, try a simulated batch job alongside live system readings.

```sh
anytop --demo
```

Press `1` through `4` to toggle system panels, `?` for help and `q` to quit.
Run `anytop` on its own for the system monitor, or `anytop --snapshot` for
a single JSON reading.

To build from a checkout, see [Contributing](CONTRIBUTING.md).

## Install the agent skill

```sh
anytop skill
```

Then ask your coding agent, “Make an AnyTop dashboard for this job.”

Run `anytop skill` again after upgrading. It installs or updates the
[skill](skills/anytop-dashboard/SKILL.md) in `~/.agents/skills` and, if
`~/.claude` exists, in `~/.claude/skills`. It leaves symlinks alone.
With AnyTop installed, you can also use `npx skills add EpicLiem/anytop`.

## Watch a job that’s already running

`anytop watch` and `anytop run` need Python 3.9 or newer on your `PATH` as `python3`.

Suppose a renderer writes one file per frame to `frames/` and you expect
2,400 frames. In another terminal, point the watcher at that directory.

```sh
anytop watch -t files --total 2400 frames/
```

The watcher shows `WAITING FOR OUTPUT` until the first file arrives. It counts
files recursively, tracks output size and estimates time remaining. To count only
frames alongside metadata, add `--glob '**/*.png'`. Omit `--total 2400`
if the final count is unknown. Quitting the watcher leaves the renderer running.

Start with the [profile](docs/profiles.md) that matches what your job writes.

| What you have | Where to start |
| --- | --- |
| A `status.json` file with progress, metrics or workers | [Status profile](templates/status.json) |
| A training loop appending to `metrics.jsonl` | [Training profile](templates/training.json) |
| Trials ranked by score in `status.json` | [Sweep profile](templates/sweep.json) |
| Variants scored on shared items | [Compare variants with a baseline](docs/profiles.md#compare-variants) |
| CSV, logs or a different JSON format | [Map your fields](docs/profiles.md#profile) |
| A job on another machine | [Remote profile](templates/remote.json) |
| A command you’re about to start | [Capture its output and exit status](scripts/anytop_run.py) |

If a command only prints to the terminal, start it through the wrapper in
a fresh run directory. For example, run the first line in one terminal and
the second in another. You can still inspect the log after the tests finish.

```sh
anytop run runs/checks -- cargo test --locked
anytop watch -t command runs/checks
```

## Build a dashboard for your job

![Order import with an orange status indicator and the alert “The Lisbon feed has slowed to 90 orders/min.”](https://raw.githubusercontent.com/EpicLiem/anytop/main/assets/custom.png)

<p align="center"><em>Regional queues during a nightly order import. Sample data, system panels hidden.</em></p>

The bars show which region has the most orders waiting. The graph tracks
orders processed per minute. The alert names the slow feed.

Use a [profile](docs/profiles.md) for values your task already writes. A
[Python dashboard](docs/profiles.md#create-one) can join files, calculate
rates and raise an alert when a feed slows down.

For example, to adapt the training profile, copy it into your project and
edit the field names to match your records. Here `runs/exp1` is the directory
containing `metrics.jsonl`.

```sh
anytop watch --new training dashboard.json
anytop watch -p dashboard.json runs/exp1 --check
anytop watch -p dashboard.json runs/exp1 --preview 160x48
```

Check any `MISSING` fields and read the rendered frame. A `REVIEW` note is
a design suggestion. Keep the most useful values in the header and leave
the message empty until something needs attention. Remove `--preview 160x48`
to open the live dashboard.

Run `anytop files` to unpack the scripts, templates and dashboard guides.
It prints their directory, normally `~/.local/share/anytop` or
`$XDG_DATA_HOME/anytop` if you set an absolute data path.

## Send events from any language

Each line is one JSON object. Here’s a complete dashboard you can preview
without a terminal or a running job.

```sh
anytop --input - --panels none --preview 80x12 <<'JSON'
{"type":"status","id":"Import","state":"RUNNING","level":"warn","message":"Two files need a retry.","current":48,"total":60,"unit":"files"}
{"type":"table","id":"Workers","columns":["Worker","Files"],"rows":[["East","30"],["West","18"]],"meters":[1]}
JSON
```

Reuse a panel’s `id` to update it. See the [event reference](docs/telemetry.md)
for graphs, logs and streaming input, or [embed AnyTop in Rust](docs/rust.md).

## More

- [Controls, themes and configuration](docs/configuration.md)

AnyTop is an independent Rust project licensed under [Apache 2.0](LICENSE).
Its renderer and menus adapt work by [btop](https://github.com/aristocratos/btop)
contributors. The [visual reference is btop 1.3.0](docs/btop.md), and the two
are not pixel-identical. See [NOTICE](NOTICE) and the [theme credits](themes/NOTICE).
