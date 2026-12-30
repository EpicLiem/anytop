use anytop::{AnyTopConfig, Appearance, Dashboard, Handle, Theme, Update, system::Monitor};
use clap::{Parser, Subcommand};
use serde::Deserialize;
use std::{
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Read},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

mod bundle;

#[derive(Parser)]
#[command(
    version,
    about = "System monitoring and programmable dashboards in your terminal",
    args_conflicts_with_subcommands = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Tool>,
    /// Bundled theme name or path to an AnyTop .theme file
    #[arg(long)]
    theme: Option<String>,
    /// Print the bundled theme names
    #[arg(long)]
    list_themes: bool,
    /// JSON configuration file (theme, title, interval_ms, panels, appearance)
    #[arg(long)]
    config: Option<PathBuf>,
    /// Import appearance, theme, shown_boxes and update_ms from anytop.conf
    #[arg(long, alias = "btop-config")]
    anytop_config: Option<PathBuf>,
    /// Sampling interval in milliseconds (200–60000)
    #[arg(long, value_parser=clap::value_parser!(u64).range(200..=60000))]
    interval: Option<u64>,
    /// Name shown on the application telemetry
    #[arg(long)]
    title: Option<String>,
    /// Comma-separated panels: cpu,mem,net,proc,disks,gpu; or none
    #[arg(long)]
    panels: Option<String>,
    /// Read JSON-lines telemetry from a file, FIFO, or '-' for stdin
    #[arg(long)]
    input: Option<String>,
    /// Exit after the input reaches EOF (requires --input)
    #[arg(long, requires = "input")]
    exit_on_eof: bool,
    /// Add clearly labeled simulated application telemetry
    #[arg(long)]
    demo: bool,
    /// Print one frame as plain text once the input ends, e.g. 160x48 (requires --input)
    #[arg(long, value_name = "WIDTHxHEIGHT", value_parser = parse_size, requires = "input")]
    preview: Option<(u16, u16)>,
    /// Print one live system snapshot as JSON without a terminal
    #[arg(long, conflicts_with_all=["input","demo"])]
    snapshot: bool,
}
#[derive(Subcommand)]
enum Tool {
    /// Watch a job through the files it writes (needs python3)
    #[command(disable_help_flag = true)]
    Watch {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Start a command and record its output for `watch -t command` (needs python3)
    #[command(disable_help_flag = true)]
    Run {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
        args: Vec<OsString>,
    },
    /// Install or update the dashboard skill for coding agents
    Skill,
    /// Unpack the watcher, templates and docs, and print their folder
    Files,
}
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    appearance: Option<Appearance>,
    theme: Option<String>,
    title: Option<String>,
    interval_ms: Option<u64>,
    panels: Option<String>,
}
fn main() {
    if let Err(e) = run() {
        eprintln!("anytop: {e}");
        std::process::exit(1);
    }
}
fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    match args.command {
        Some(Tool::Watch { args }) => {
            return Ok(bundle::script("anytop_watch.py", "watch", args)?);
        }
        Some(Tool::Run { args }) => return Ok(bundle::script("anytop_run.py", "run", args)?),
        Some(Tool::Skill) => return Ok(bundle::skill()?),
        Some(Tool::Files) => {
            println!("{}", bundle::files()?.display());
            return Ok(());
        }
        None => {}
    }
    if args.list_themes {
        for name in Theme::names() {
            println!("{name}");
        }
        return Ok(());
    }
    let config: Config = if let Some(path) = args.config {
        serde_json::from_reader(File::open(path)?)?
    } else {
        Config::default()
    };
    let imported = args
        .anytop_config
        .as_ref()
        .map(AnyTopConfig::load)
        .transpose()?;
    let interval = args
        .interval
        .or(config.interval_ms)
        .or(imported.as_ref().and_then(|c| c.interval_ms))
        .unwrap_or(2000);
    if !(200..=60000).contains(&interval) {
        return Err("interval_ms must be between 200 and 60000".into());
    }
    if args.snapshot {
        let mut m = Monitor::new();
        std::thread::sleep(Duration::from_millis(250));
        m.refresh();
        let disks: Vec<_> = m.disks.iter().map(|d|serde_json::json!({"mount":d.mount_point(),"total_bytes":d.total_space(),"available_bytes":d.available_space()})).collect();
        println!(
            "{}",
            serde_json::to_string_pretty(
                &serde_json::json!({"cpu_percent":m.system.global_cpu_usage(),"cores":m.system.cpus().iter().map(|c|c.cpu_usage()).collect::<Vec<_>>(),"memory_used_bytes":m.system.used_memory(),"memory_total_bytes":m.system.total_memory(),"swap_used_bytes":m.system.used_swap(),"network_rx_bytes_per_second":m.rx,"network_tx_bytes_per_second":m.tx,"process_count":m.processes().count(),"disks":disks})
            )?
        );
        return Ok(());
    }
    let mut app = Dashboard::new()
        .title(
            args.title
                .or(config.title)
                .unwrap_or_else(|| "anytop".into()),
        )
        .interval(Duration::from_millis(interval));
    if let Some(ref imported) = imported {
        app = app.appearance(imported.appearance.clone())?;
        if let Some(panels) = imported.panels {
            app = app.system_panels(panels);
        }
        if !imported.unsupported.is_empty() {
            eprintln!(
                "anytop: settings not imported: {}",
                imported.unsupported.join(", ")
            );
        }
    }
    if let Some(appearance) = config.appearance {
        app = app.appearance(appearance)?;
    }
    if let Some(theme) = args
        .theme
        .or(config.theme)
        .or(imported.and_then(|c| c.theme))
    {
        app = app.theme(&theme)?;
    }
    if let Some(panels) = args.panels.or(config.panels) {
        app = app.system_panels(parse_panels(&panels)?);
    }
    // Open before terminal setup so path errors never leave the terminal in raw mode.
    let input: Option<Box<dyn Read + Send>> = match args.input.as_deref() {
        Some("-") => Some(Box::new(io::stdin())),
        Some(path) => Some(Box::new(File::open(path)?)),
        None => None,
    };
    if let Some((width, height)) = args.preview {
        let mut updates = Vec::new();
        read_updates(
            BufReader::new(input.ok_or("--preview needs --input")?),
            |u| {
                updates.push(u);
                Ok(true)
            },
        )?;
        print!("{}", app.preview(updates, width, height)?);
        return Ok(());
    }
    let errors = Arc::new(Mutex::new(None::<String>));
    let handle = app.handle();
    if let Some(input) = input {
        let handle = handle.clone();
        let errors = errors.clone();
        let exit = args.exit_on_eof;
        std::thread::spawn(move || {
            let result = read_input(BufReader::new(input), &handle);
            if let Err(e) = result {
                let _ = handle.log("input errors", e.to_string());
                *errors.lock().unwrap() = Some(e.to_string());
            }
            if exit {
                handle.stop();
            }
        });
    }
    if args.demo {
        std::thread::spawn(move || demo(handle));
    }
    app.run()?;
    if let Some(error) = errors.lock().unwrap().take() {
        return Err(error.into());
    }
    Ok(())
}
fn parse_panels(value: &str) -> Result<[bool; 6], String> {
    let mut result = [false; 6];
    if value == "none" {
        return Ok(result);
    }
    for name in value.split(',') {
        let i = ["cpu", "mem", "net", "proc", "disks", "gpu"]
            .iter()
            .position(|n| *n == name.trim())
            .ok_or_else(|| format!("unknown panel {name:?}"))?;
        result[i] = true;
        if i == 1 {
            result[4] = true;
        }
        if i == 4 {
            result[1] = true;
        }
    }
    Ok(result)
}
fn parse_size(value: &str) -> Result<(u16, u16), String> {
    value
        .split_once('x')
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .filter(|(w, h)| (36..=500).contains(w) && (12..=200).contains(h))
        .ok_or_else(|| "expected WIDTHxHEIGHT between 36x12 and 500x200".into())
}
fn read_input(reader: impl BufRead, handle: &Handle) -> io::Result<()> {
    read_updates(reader, |update| {
        loop {
            match handle.send(update.clone()) {
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && !handle.is_closed() => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                _ if handle.is_closed() => return Ok(false),
                result => return result.map(|()| true),
            }
        }
    })
}
/// Calls `apply` for each line until the input ends or it returns false.
fn read_updates(
    mut reader: impl BufRead,
    mut apply: impl FnMut(Update) -> io::Result<bool>,
) -> io::Result<()> {
    const MAX_LINE: usize = 1024 * 1024;
    let mut line = Vec::new();
    let mut number = 0;
    loop {
        line.clear();
        let n = reader
            .by_ref()
            .take((MAX_LINE + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        number += 1;
        if line.len() > MAX_LINE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("line {number} exceeds 1 MiB"),
            ));
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let update: Update = serde_json::from_slice(&line).map_err(|e| {
            io::Error::new(io::ErrorKind::InvalidData, format!("line {number}: {e}"))
        })?;
        if !apply(update)? {
            return Ok(());
        }
    }
}
fn demo(handle: Handle) {
    for i in 0..=1000 {
        if handle.is_closed() {
            break;
        }
        let _ = handle.send(Update::Progress {
            id: "demo · batch processing".into(),
            current: i,
            total: 1000,
            message: String::new(),
        });
        let _ = handle.metric("demo · loss", (-0.005 * i as f64).exp(), "");
        if i % 20 == 0 {
            let _ = handle.log("demo · events", format!("Processed batch {i}"));
        }
        let _ = handle.send(Update::Table {
            id: "demo · workers".into(),
            columns: vec!["Worker".into(), "Records".into(), "State".into()],
            rows: vec![
                vec!["alpha".into(), (i * 32).to_string(), "running".into()],
                vec!["beta".into(), (i * 24).to_string(), "running".into()],
            ],
            meters: vec![],
        });
        std::thread::sleep(Duration::from_millis(100));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn panels_are_validated() {
        assert_eq!(
            parse_panels("cpu,net").unwrap(),
            [true, false, true, false, false, false]
        );
        assert!(parse_panels("oops").is_err());
    }
    #[test]
    fn preview_sizes_are_bounded() {
        assert_eq!(parse_size("160x48"), Ok((160, 48)));
        for bad in ["160", "x", "1x1", "99999x20", "600x48"] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
    }
    #[test]
    fn input_reports_line_and_rejects_oversized_records() {
        let app = Dashboard::new();
        let err = read_input(io::Cursor::new(b"\n{bad}\n"), &app.handle()).unwrap_err();
        assert!(err.to_string().contains("line 2"));
        assert!(
            read_input(io::Cursor::new(vec![b'x'; 1024 * 1024 + 1]), &app.handle())
                .unwrap_err()
                .to_string()
                .contains("1 MiB")
        );
    }
}
