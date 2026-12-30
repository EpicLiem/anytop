# Configure AnyTop

[Install AnyTop](../README.md#quick-start), then try these commands.

```sh
anytop --help
anytop --list-themes
anytop --theme gruvbox_dark
anytop --theme dracula
anytop --interval 500 --panels cpu,mem,net,proc,disks
```

To load a theme file, pass its path to `--theme`.

Use a Unicode terminal with true color for the bundled themes. Try 80 × 24
for the system monitor, 120 × 40 with a job or 160 × 48 for several graphs.
The minimum is 36 × 12.

The monitor fills the screen until job panels arrive. AnyTop sizes the job
area to fit its panels. When rows run short, it can hide memory, network,
processes and disks to keep the job in view. CPU and GPU stay if enabled
and available. Use `[` and `]` to reach other job panels or `--panels none`
to give the job the whole screen.

## JSON configuration

Save this as `anytop.json` and run `anytop --config anytop.json`.

```json
{
  "theme": "tokyo-night",
  "title": "Training host",
  "interval_ms": 500,
  "panels": "cpu,mem,net,proc",
  "appearance": {
    "cpu_bottom": false,
    "proc_left": false,
    "mem_below_net": false,
    "graph_symbol": "braille",
    "rounded_corners": true
  }
}
```

All keys are optional. Unknown keys are rejected.

| Key | Meaning |
| --- | --- |
| `theme` | Bundled name, with or without `.theme`, or a path to a theme file. The default palette is `default`. |
| `title` | Title of the first status panel, or a prefix on the first job panel when there’s no status. |
| `interval_ms` | System sampling interval, 200 to 60,000 ms. The default is 2,000. |
| `panels` | Comma-separated `cpu`, `mem`, `net`, `proc`, `disks`, `gpu` or just `none`. The default enables all except GPU. Memory and disks share a panel. |
| `appearance` | [Appearance fields and defaults](../src/appearance.rs), including layout, graphs, process sorting and network scales. |

## Import appearance settings

Use `--anytop-config` to read a text configuration file. The alias
`--btop-config` accepts the same syntax. For example, save this as
`anytop.conf` and run `anytop --anytop-config anytop.conf`.

```ini
color_theme = "Default"
shown_boxes = "cpu mem net proc"
update_ms = 1000
cpu_bottom = True
graph_symbol = "block"
```

The importer reads `color_theme`, `shown_boxes`, `update_ms` and the supported
[appearance settings](../src/appearance.rs). Use space-separated box names
here, including `gpu0` for the GPU. Settings cover panel placement, corners,
background transparency, graph symbols, split or mirrored CPU graphs, CPU
name, frequency, uptime, clock format, memory meters, swap placement, disk
I/O, process columns, colors, tree and sorting, and network interface and scales.

From lowest to highest priority, AnyTop applies defaults, imported settings,
JSON configuration, then command-line flags. A JSON `appearance` object
replaces the entire imported appearance object. Its missing keys take
their defaults. Unsupported import keys are listed on stderr before the
UI opens. Invalid values for supported settings can prevent startup.
Changes made in the UI last for the session only. Neither file is rewritten.

## Controls

### Dashboard

| Key | Action |
| --- | --- |
| `1` / `2` / `3` / `4` | Toggle CPU, memory and disks, network, or processes |
| `5` or `6` | Toggle the GPU panel on supported hardware |
| `d` / `i` | Show or hide disks / toggle disk I/O graphs |
| `p` | Cycle CPU at bottom, processes on left, memory below network, and normal layout |
| `t` / `T` | Next / previous theme with no process selected |
| `+` / `-` | Sample the system faster / slower in 200 ms steps |
| Space | Pause or resume system sampling. Job updates continue. |
| `[` / `]` | Bring the previous / next job panel to the front. Status headers stay pinned. |
| PgUp / PgDn | Scroll the first table up / down, or the first log toward newer / older entries |
| `m` / `o` / `h` | Main menu / options / help |
| F2 / F1 or `?` | Options / help |
| Esc | Deselect a process, clear the filter and status, or open the main menu when clear |
| `q` / Ctrl-C | Quit the dashboard. In a menu, `q` goes back. |

### Processes and network

| Key | Action |
| --- | --- |
| `f` or `/` | Edit the process name or PID filter. Enter or Esc ends editing. |
| ← / → | Previous / next sort column. With no selection, `s` also advances. |
| `r` / `e` / `c` | Reverse sort / toggle tree view / toggle per-core CPU usage |
| ↑ / ↓ | Select a process |
| Enter | Show or hide details for the selected process |
| `t` / `k` / `s` with a selection | Open the signal dialog. `k` starts on SIGKILL, the others on SIGTERM. |
| ← / → in the dialog | Choose SIGTERM, SIGKILL, SIGSTOP or SIGCONT. Enter sends it. Esc cancels. |
| `b` / `n` | Previous / next network interface |
| `a` / `y` / `z` | Toggle auto-scaling / synchronize scales / reset displayed totals for the current interface |

### Menus

Use arrows and Enter in the main menu. Tab and Shift-Tab cycle choices or
categories. In Options, `1` through `6` select a category, ↑ and ↓ select
a setting, and ← and → change its value. Enter edits text or numbers.
Use PgUp and PgDn to page through options or help. Esc returns to the
previous screen. Mouse clicks and scrolling work inside menus.
