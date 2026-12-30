# Contributing to AnyTop

Run commands from the repository root with Rust 1.88+ and Python 3.9+.
The watcher uses only the Python standard library.
Use a Unicode terminal for interactive work.

## Build and test

These are the checks in [Linux CI](.github/workflows/ci.yml).

```sh
cargo fmt --all -- --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked --all-targets
cargo test --locked --doc
cargo build --locked --bins --examples
python3 tests/terminal_smoke.py target/debug/anytop target/debug/examples/progress
ANYTOP_BIN=target/debug/anytop python3 tests/test_anytop_watch.py
```

The Rust tests exercise event validation, history bounds, themes, panel
combinations, rendering at different sizes and the captured btop fixtures.
The Linux pseudo-terminal test checks keyboard input, resizing, piped input,
EOF, error handling, terminal restoration and the embedded Rust example.

For a release build and an interactive check with simulated job data, run

```sh
cargo build --release --locked
./target/release/anytop --demo
```

## Visual checks

The Rust fixture tests don’t need btop or a terminal emulator. To compare
the running binary with the [captured cells](docs/btop.md), use a temporary
Python environment on Linux.

```sh
visual=$(mktemp -d)
python3 -m venv "$visual"
"$visual/bin/python" -m pip install pyte
"$visual/bin/python" tests/btop_visual.py target/debug/anytop
```

The reference host used `lo`. A longer network interface name can shift the
buttons by a cell at 80 × 24. A Linux container with only loopback reproduces
the reference layout. The Rust fixture test fixes the interface name itself.

For a live menu comparison, put btop **1.3.0** on `PATH`. Use a build with
GPU support so its Options menu has the same six tabs. No physical GPU is
required. In the same shell, run

```sh
"$visual/bin/python" tests/menu_visual.py target/debug/anytop
```

Only regenerate fixtures when deliberately updating the reference.
[The capture script](tests/btop_visual.py) requires btop 1.3.0 and an
explicit `--write-fixtures` flag to overwrite them. Review the diff for
static UI cells only. Keep hostnames, process data, commands and live
measurements out of the fixtures.

## Release

1. Raise `version` in `Cargo.toml` and run `cargo check` to update `Cargo.lock`.
2. Merge both files into `main`.

The [release workflow](.github/workflows/release.yml) runs the tests, publishes to
crates.io, creates the tag and GitHub release, then builds, tests and pushes the
[Homebrew formula](https://github.com/EpicLiem/homebrew-tap). If a step fails, fix
the cause and rerun the failed jobs. Published steps are skipped.
A crates.io version can't be replaced, so a broken release needs a new number.
