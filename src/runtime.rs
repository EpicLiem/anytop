use crate::{Dashboard, Theme, data::Store, system::Monitor, ui};
use crossterm::{
    cursor,
    event::{
        self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind, KeyModifiers,
    },
    execute,
    terminal::{self, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::{Terminal, backend::CrosstermBackend};
use std::{
    io::{self, IsTerminal},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
    time::{Duration, Instant},
};

static ACTIVE: AtomicBool = AtomicBool::new(false);
struct Session {
    colors_were_disabled: bool,
}
impl Session {
    fn enter() -> io::Result<Self> {
        if !io::stderr().is_terminal() {
            return Err(io::Error::other(
                "anytop needs a terminal on stderr; use --snapshot for noninteractive output",
            ));
        }
        if ACTIVE.swap(true, Ordering::SeqCst) {
            return Err(io::Error::other("only one dashboard may own the terminal"));
        }
        let guard = Self {
            colors_were_disabled: crossterm::style::Colored::ansi_color_disabled_memoized(),
        };
        // The explicit theme governs terminal colors, even when shell tools use NO_COLOR.
        crossterm::style::force_color_output(true);
        terminal::enable_raw_mode()?;
        execute!(
            io::stderr(),
            EnterAlternateScreen,
            EnableMouseCapture,
            cursor::Hide
        )?;
        Ok(guard)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        let _ = execute!(
            io::stderr(),
            DisableMouseCapture,
            LeaveAlternateScreen,
            cursor::Show
        );
        crossterm::style::force_color_output(!self.colors_were_disabled);
        ACTIVE.store(false, Ordering::SeqCst);
    }
}
#[derive(Default)]
pub(crate) struct View {
    pub preset: Option<usize>,
    pub selected: usize,
    pub selected_pid: Option<sysinfo::Pid>,
    pub details: bool,
    pub signal: Option<usize>,
    pub per_core: Option<bool>,
    pub tree: Option<bool>,
    pub net_iface: String,
    pub net_auto: Option<bool>,
    pub net_sync: Option<bool>,
    pub net_zero: (u64, u64),
    pub paused: bool,
    pub menu: crate::menu::State,
    pub filter: String,
    pub editing: bool,
    pub sort: usize,
    pub reverse: bool,
    pub process_offset: usize,
    pub custom: usize,
    pub custom_offset: usize,
    pub status: String,
}
pub(crate) fn preview(
    app: Dashboard,
    updates: impl IntoIterator<Item = crate::Update>,
    width: u16,
    height: u16,
) -> io::Result<String> {
    let mut store = Store::default();
    for update in updates {
        store
            .apply(update)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    }
    let mut monitor = Monitor::new();
    if app.panels.iter().any(|p| *p) {
        // CPU and network rates need two samples.
        std::thread::sleep(Duration::from_millis(250));
        monitor.refresh();
    }
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(width, height))
        .unwrap_or_else(|never| match never {});
    terminal
        .draw(|f| ui::draw(f, &app, &monitor, &store, &mut View::default()))
        .unwrap_or_else(|never| match never {});
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..height {
        let mut line = String::new();
        let mut x = 0;
        while x < width {
            let cell = &buffer[(x, y)];
            // On screen only color separates the filled and empty parts of a meter.
            let empty = cell.symbol() == "■" && cell.fg == app.theme.color("meter_bg");
            let symbol = if empty { "·" } else { cell.symbol() };
            line.push_str(symbol);
            // Wide characters occupy the following cell too.
            x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
        }
        text.push_str(line.trim_end());
        text.push('\n');
    }
    Ok(text)
}
pub(crate) fn run(
    mut app: Dashboard,
    ready: Option<SyncSender<Result<(), String>>>,
) -> io::Result<()> {
    let setup = (|| {
        let session = Session::enter()?;
        let terminal = Terminal::new(CrosstermBackend::new(io::stderr()))?;
        Ok::<_, io::Error>((session, terminal))
    })();
    let (_session, mut terminal) = match setup {
        Ok(pair) => {
            if let Some(tx) = ready {
                let _ = tx.send(Ok(()));
            }
            pair
        }
        Err(e) => {
            app.handle.stop();
            if let Some(tx) = ready {
                let _ = tx.send(Err(e.to_string()));
            }
            return Err(e);
        }
    };
    let result = (|| {
        let mut monitor = Monitor::new();
        let mut store = Store::default();
        let mut view = View {
            reverse: app.appearance.proc_reversed,
            sort: [
                "cpu lazy",
                "cpu direct",
                "memory",
                "pid",
                "name",
                "command",
                "threads",
                "user",
            ]
            .iter()
            .position(|s| *s == app.appearance.proc_sorting)
            .unwrap_or(0),
            ..View::default()
        };
        let mut sample = Instant::now();
        let mut clock_tick = Instant::now();
        let mut paint = Instant::now() - Duration::from_secs(1);
        let mut dirty = true;
        loop {
            if clock_tick.elapsed() >= Duration::from_secs(1) {
                dirty = true;
                clock_tick = Instant::now();
            }
            // A per-frame budget keeps keyboard handling responsive under a busy producer.
            for update in app.rx.try_iter().take(1024) {
                if let Err(e) = store.apply(update) {
                    view.status = e;
                }
                dirty = true;
            }
            if !view.paused && sample.elapsed() >= app.interval {
                monitor.refresh();
                sample = Instant::now();
                dirty = true;
            }
            let stopping = app.handle.is_closed();
            if stopping {
                // The producer can enqueue its last event between the drain and stop check.
                for update in app.rx.try_iter().take(1024) {
                    if let Err(e) = store.apply(update) {
                        view.status = e;
                    }
                }
            }
            if stopping || (dirty && paint.elapsed() >= Duration::from_millis(50)) {
                terminal.draw(|f| ui::draw(f, &app, &monitor, &store, &mut view))?;
                paint = Instant::now();
                dirty = false;
            }
            if stopping {
                break;
            }
            if event::poll(Duration::from_millis(25))? {
                dirty = true;
                let input = event::read()?;
                let size = terminal.size()?;
                let area = ratatui::layout::Rect::new(0, 0, size.width, size.height);
                if let Event::Mouse(mouse) = input {
                    if crate::menu::mouse(&mut app, &mut view, mouse, area)
                        == crate::menu::Action::Quit
                    {
                        break;
                    }
                    continue;
                }
                if let Event::Key(key) = input {
                    if key.kind == KeyEventKind::Release {
                        continue;
                    }
                    if key.code == KeyCode::Char('c')
                        && key.modifiers.contains(KeyModifiers::CONTROL)
                    {
                        break;
                    }
                    if view.menu.screen != crate::menu::Screen::Closed
                        || (!view.editing && view.signal.is_none())
                    {
                        match crate::menu::key(&mut app, &mut view, key, area) {
                            crate::menu::Action::Quit => break,
                            crate::menu::Action::Handled => continue,
                            crate::menu::Action::Unhandled => {}
                        }
                    }
                    if view.editing {
                        match key.code {
                            KeyCode::Esc | KeyCode::Enter => view.editing = false,
                            KeyCode::Backspace => {
                                view.filter.pop();
                            }
                            KeyCode::Char(c) if view.filter.len() < 128 => view.filter.push(c),
                            _ => {}
                        }
                        view.process_offset = 0;
                        continue;
                    }
                    if let Some(signal) = view.signal {
                        match key.code {
                            KeyCode::Esc => view.signal = None,
                            KeyCode::Left => view.signal = Some((signal + 3) % 4),
                            KeyCode::Right => view.signal = Some((signal + 1) % 4),
                            KeyCode::Enter => {
                                let result = view
                                    .selected_pid
                                    .and_then(|pid| monitor.system.process(pid))
                                    .and_then(|p| {
                                        p.kill_with(
                                            [
                                                sysinfo::Signal::Term,
                                                sysinfo::Signal::Kill,
                                                sysinfo::Signal::Stop,
                                                sysinfo::Signal::Continue,
                                            ][signal],
                                        )
                                    });
                                view.status = if result == Some(true) {
                                    "Signal sent".into()
                                } else {
                                    "Signal failed or process no longer exists".into()
                                };
                                view.signal = None;
                            }
                            _ => {}
                        }
                        continue;
                    }
                    match key.code {
                        KeyCode::Char('q') => break,
                        KeyCode::Enter => view.details = !view.details,
                        KeyCode::Esc => {
                            view.filter.clear();
                            view.status.clear();
                            view.selected = 0;
                            view.selected_pid = None;
                            view.details = false;
                        }
                        KeyCode::Char(' ') => view.paused = !view.paused,
                        KeyCode::Char('/' | 'f') => view.editing = true,
                        KeyCode::Char('t' | 'k' | 's') if view.selected_pid.is_some() => {
                            view.signal = Some(if key.code == KeyCode::Char('k') { 1 } else { 0 })
                        }
                        KeyCode::Char('s') | KeyCode::Right => {
                            view.sort = (view.sort + 1) % 8;
                            view.process_offset = 0;
                        }
                        KeyCode::Left => view.sort = (view.sort + 7) % 8,
                        KeyCode::Char('e') => {
                            view.tree = Some(!view.tree.unwrap_or(app.appearance.proc_tree))
                        }
                        KeyCode::Char('c') => {
                            view.per_core =
                                Some(!view.per_core.unwrap_or(app.appearance.proc_per_core))
                        }
                        KeyCode::Char('r') => view.reverse = !view.reverse,
                        KeyCode::Down | KeyCode::Char('j') => {
                            view.selected = view.selected.saturating_add(1)
                        }
                        KeyCode::Up | KeyCode::Char('k') => {
                            view.selected = view.selected.saturating_sub(1)
                        }
                        KeyCode::PageDown => {
                            view.custom_offset = view.custom_offset.saturating_add(5)
                        }
                        KeyCode::PageUp => {
                            view.custom_offset = view.custom_offset.saturating_sub(5)
                        }
                        KeyCode::Char(']') => {
                            view.custom = view.custom.saturating_add(1);
                            view.custom_offset = 0;
                        }
                        KeyCode::Char('[') => {
                            view.custom = if view.custom == 0 {
                                crate::telemetry::pageable(&store).saturating_sub(1)
                            } else {
                                view.custom - 1
                            };
                            view.custom_offset = 0;
                        }
                        KeyCode::Char(c @ '1'..='4') => {
                            let i = c as usize - '1' as usize;
                            app.panels[i] = !app.panels[i];
                            if i == 1 {
                                app.panels[4] = app.panels[1];
                            }
                        }
                        KeyCode::Char('5' | '6') => app.panels[5] = !app.panels[5],
                        KeyCode::Char('d') => {
                            app.appearance.show_disks = !app.appearance.show_disks
                        }
                        KeyCode::Char('i') => app.appearance.io_mode = !app.appearance.io_mode,
                        KeyCode::Char('p') => {
                            let preset = (view.preset.unwrap_or(0) + 1) % 4;
                            view.preset = Some(preset);
                            app.appearance.cpu_bottom = preset == 1;
                            app.appearance.proc_left = preset == 2;
                            app.appearance.mem_below_net = preset == 3;
                        }
                        KeyCode::Char('b' | 'n') => {
                            let mut names: Vec<_> = monitor.networks.keys().cloned().collect();
                            names.sort();
                            if !names.is_empty() {
                                let i =
                                    names.iter().position(|n| *n == view.net_iface).unwrap_or(0);
                                view.net_iface = names[(i + if key.code == KeyCode::Char('n') {
                                    1
                                } else {
                                    names.len() - 1
                                }) % names.len()]
                                .clone();
                                view.net_zero = (0, 0);
                            }
                        }
                        KeyCode::Char('a') => {
                            view.net_auto = Some(!view.net_auto.unwrap_or(app.appearance.net_auto))
                        }
                        KeyCode::Char('y') => {
                            view.net_sync = Some(!view.net_sync.unwrap_or(app.appearance.net_sync))
                        }
                        KeyCode::Char('z') => {
                            if let Some(n) = monitor.networks.get(&view.net_iface) {
                                view.net_zero = (n.total_received(), n.total_transmitted());
                            }
                        }
                        KeyCode::Char('t' | 'T') => {
                            let names = Theme::names();
                            let i = names.iter().position(|n| *n == app.theme.name).unwrap_or(0);
                            let next = if key.code == KeyCode::Char('T') {
                                (i + names.len() - 1) % names.len()
                            } else {
                                (i + 1) % names.len()
                            };
                            app.theme = Theme::load(names[next])?;
                        }
                        KeyCode::Char('+') => {
                            app.interval = app
                                .interval
                                .saturating_sub(Duration::from_millis(200))
                                .max(Duration::from_millis(200))
                        }
                        KeyCode::Char('-') => {
                            app.interval = (app.interval + Duration::from_millis(200))
                                .min(Duration::from_secs(60))
                        }
                        _ => {}
                    }
                }
            }
        }
        Ok(())
    })();
    app.handle.stop();
    result
}
