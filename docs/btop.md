# How AnyTop compares with btop

AnyTop is an independent Rust implementation. Its renderer and menus adapt
work by Aristocratos and the [btop 1.3.0 contributors](https://github.com/aristocratos/btop/tree/v1.3.0).
See the [project notice](../NOTICE) for the source revision and modifications.

## What the visual checks cover

The reference is btop 1.3.0. The [captured fixtures](../tests/fixtures)
cover 1,742 static terminal cells across three layouts.

| Theme | Terminal | Layout | Cells |
| --- | --- | --- | ---: |
| Default | 120 × 40 | Standard | 587 |
| Dracula | 80 × 24 | Standard | 390 |
| Nord | 160 × 50 | CPU at bottom, processes on left, memory below network, square corners | 765 |

Each check compares the character, foreground, background and bold attribute
at selected borders, titles and process column headings. The renderer uses
compact boxes, notched titles, superscript panel numbers, character meters,
two samples per graph cell, Braille, block or TTY symbols, color gradients
and compact numbers. [Visual tests](../CONTRIBUTING.md#visual-checks) also
compare selected menu cells at all three sizes.

AnyTop and btop are not pixel-identical. Newer btop versions have different
proportions and controls. Independent samplers also produce different values
and graph histories. The menus use an AnyTop banner, large Options, Help
and Quit labels, selection colors, a dimmed background, tabbed settings
and paginated help. Unavailable options are labeled.

## Themes

The binary embeds all 41 themes from the [pinned btop collection](https://github.com/aristocratos/btop/tree/fd1d2920e5442045f89b8991cca4c3c503ff48f6/themes)
plus a transcription of btop’s built-in Default palette. The authors retain
their original credits. See the [theme notice](../themes/NOTICE) and
[upstream license](../themes/LICENSE).

Theme files accept six-digit RGB hex, two-digit grayscale hex, decimal RGB
triples, empty values for transparency, and inline comments after quoted
colors. The selected palette applies to borders and meter gradients even
when `NO_COLOR` is set. AnyTop restores the previous crossterm color setting
on exit. See [configuration](configuration.md) for theme selection and import.

## Differences and hardware limits

- **Interaction.** Process details, signal dialogs and the GPU panel use
  AnyTop layouts. Mouse input is limited to menus. Imported presets, the
  built-in TTY palette, arbitrary CPU graph fields and some GPU options
  are unsupported. Settings changed in the UI last only for the session.
- **Processes.** AnyTop uses `sysinfo` for CPU, memory, processes, disks and
  network counters. The process list includes name, command, user, memory,
  CPU, mini-graphs and, when space allows, a thread count. CPU percentages
  default to a share of all cores. Press `c` for per-core values. The
  `cpu lazy` sort uses a rolling average and can differ from btop.
- **Network and disks.** The network panel shows one interface. `--snapshot`
  aggregates all interfaces. Sampling and auto-scaling can differ from
  btop. Disk capacity and read/write rates come from `sysinfo`. Linux
  block-device activity comes from sysfs where available.
- **GPUs.** NVIDIA metrics use NVML loaded at runtime. Linux DRM can expose
  utilization and VRAM, typically on AMD hardware. The panel shows the first
  detected device and stays hidden if none is supported. These paths have
  not been verified on physical NVIDIA or AMD hardware here. There are no
  dedicated Intel or Apple GPU backends.
- **Temperatures.** The CPU panel uses the hottest reported component.
  Sensor coverage varies by host. Per-core temperatures display as `n/a`.
- **Terminals.** The [smoke test](../tests/terminal_smoke.py) targets Linux.
  On macOS, use a [FIFO for live events](telemetry.md#choose-an-input) to keep
  the keyboard available. Windows terminal behavior remains unverified.
