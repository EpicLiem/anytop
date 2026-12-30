# Embed AnyTop in Rust

Add AnyTop to your Rust project from the directory containing `Cargo.toml`.

```sh
cargo add anytop
```

`Dashboard::spawn()` starts the terminal UI on a background thread. It waits
for terminal initialization and returns setup errors to the caller.

```rust
use anytop::Dashboard;
use std::{thread, time::Duration};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dashboard = Dashboard::new()
        .title("Import pipeline")
        .theme("dracula")?
        .spawn()?;
    let metrics = dashboard.handle();

    for record in metrics.track("Import", 0..100) {
        if metrics.is_closed() {
            break;
        }
        thread::sleep(Duration::from_millis(50)); // Your work goes here.
        let _ = metrics.metric("Last record", record as f64, "");
    }
    dashboard.finish()?;
    Ok(())
}
```

Run the [full example](../examples/progress.rs) from the AnyTop checkout.

```sh
cargo run --example progress
```

## Report work

Clone `Handle` for worker threads. Its `metric`, `progress`, `log` and
`send(Update)` methods are nonblocking. A full queue returns `WouldBlock`.
The example ignores missed samples. If delivery matters, handle the error
and retry while the dashboard is open. Use `send` for any of the
[event types](telemetry.md#event-format), including tables and status headers.

`track()` wraps an exact-size iterator. It counts items yielded, so a slow
final item can still be running when the count reaches the total. It sends
best-effort updates at the start and end and up to ten times per second
in between. Report progress explicitly after each item if completion matters.

For a blocking UI, obtain a handle before calling `Dashboard::run()`.
For tests, `Dashboard::preview(updates, width, height)` returns a single
plain-text frame without taking over the terminal.

## Shut down

Only one dashboard can own the terminal in a process. Keep stderr free for
the UI. Pressing `q` closes the dashboard. The example checks `is_closed()`
to stop the work as well. Omit that check if the work should continue.

`finish()` requests shutdown, joins the UI thread and returns its result.
Dropping the running dashboard also stops and joins it. Normal exits,
errors and Rust unwinding restore the terminal. Forced termination such as
SIGKILL can leave the terminal in raw mode.
