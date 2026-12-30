//! Menu geometry, lettering and option descriptions adapted from btop 1.3.0.
//! See NOTICE for upstream attribution.
use crate::{AnyTopConfig, Appearance, Dashboard, Theme, renderer::Canvas, runtime::View};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier},
};
use serde_json::Value;
use std::{sync::OnceLock, time::Duration};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Screen {
    #[default]
    Closed,
    Main,
    Options,
    Help,
}
#[derive(Debug, Default)]
pub(crate) struct State {
    pub screen: Screen,
    pub selected: usize,
    pub category: usize,
    pub option: usize,
    pub help_page: usize,
    pub parent: bool,
    pub editor: Option<String>,
    pub cursor: usize,
    pub error: String,
}
#[derive(PartialEq, Eq, Debug)]
pub(crate) enum Action {
    Unhandled,
    Handled,
    Quit,
}
fn categories() -> &'static Vec<Vec<Vec<String>>> {
    static DATA: OnceLock<Vec<Vec<Vec<String>>>> = OnceLock::new();
    DATA.get_or_init(|| {
        serde_json::from_str(include_str!("../assets/menu_options.json"))
            .expect("valid bundled menu descriptions")
    })
}
const CATEGORIES: [&str; 6] = ["general", "cpu", "gpu", "mem", "net", "proc"];
const NORMAL: [[&str; 3]; 3] = [
    [
        "┌─┐┌─┐┌┬┐┬┌─┐┌┐┌┌─┐",
        "│ │├─┘ │ ││ ││││└─┐",
        "└─┘┴   ┴ ┴└─┘┘└┘└─┘",
    ],
    ["┬ ┬┌─┐┬  ┌─┐", "├─┤├┤ │  ├─┘", "┴ ┴└─┘┴─┘┴  "],
    ["┌─┐ ┬ ┬ ┬┌┬┐", "│─┼┐│ │ │ │ ", "└─┘└└─┘ ┴ ┴ "],
];
const SELECTED: [[&str; 3]; 3] = [
    [
        "╔═╗╔═╗╔╦╗╦╔═╗╔╗╔╔═╗",
        "║ ║╠═╝ ║ ║║ ║║║║╚═╗",
        "╚═╝╩   ╩ ╩╚═╝╝╚╝╚═╝",
    ],
    ["╦ ╦╔═╗╦  ╔═╗", "╠═╣║╣ ║  ╠═╝", "╩ ╩╚═╝╩═╝╩  "],
    ["╔═╗ ╦ ╦ ╦╔╦╗ ", "║═╬╗║ ║ ║ ║  ", "╚═╝╚╚═╝ ╩ ╩  "],
];
const BANNER: [&str; 6] = [
    " █████╗  ███╗   ██╗ ██╗   ██╗ ████████╗  ██████╗  ██████╗",
    "██╔══██╗ ████╗  ██║ ╚██╗ ██╔╝ ╚══██╔══╝ ██╔═══██╗ ██╔══██╗",
    "███████║ ██╔██╗ ██║  ╚████╔╝     ██║    ██║   ██║ ██████╔╝",
    "██╔══██║ ██║╚██╗██║   ╚██╔╝      ██║    ██║   ██║ ██╔═══╝",
    "██║  ██║ ██║ ╚████║    ██║       ██║    ╚██████╔╝ ██║",
    "╚═╝  ╚═╝ ╚═╝  ╚═══╝    ╚═╝       ╚═╝     ╚═════╝  ╚═╝",
];
const RED: [Color; 6] = [
    Color::Rgb(230, 37, 37),
    Color::Rgb(205, 33, 33),
    Color::Rgb(179, 29, 29),
    Color::Rgb(154, 25, 25),
    Color::Rgb(128, 20, 20),
    Color::Black,
];
const HELP: &[(&str, &str)] = &[
    ("Mouse 1", "Clicks menu buttons and selects options."),
    ("Mouse scroll", "Scrolls options and help pages."),
    ("Esc, m", "Toggles main menu."),
    ("p", "Cycle view presets forwards."),
    ("1", "Toggle CPU box."),
    ("2", "Toggle MEM box."),
    ("3", "Toggle NET box."),
    ("4", "Toggle PROC box."),
    ("5", "Toggle GPU box."),
    ("d", "Toggle disks view in MEM box."),
    ("F2, o", "Shows options."),
    ("F1, ?, h", "Shows this window."),
    ("q, ctrl + c", "Quits program (q closes an open menu)."),
    ("+, -", "Change the system sampling interval."),
    ("Up, Down", "Select in process list."),
    ("Enter", "Show selected process information."),
    ("Spacebar", "Pause system sampling; telemetry stays live."),
    (
        "Left, Right",
        "Select previous/next process sorting column.",
    ),
    ("b, n", "Select previous/next network interface."),
    ("i", "Toggle disk I/O graphs."),
    ("z", "Reset totals for current network interface."),
    ("a", "Toggle auto scaling for network graphs."),
    ("y", "Toggle synced scaling for network graphs."),
    ("f, /", "Enter a process filter."),
    ("c", "Toggle per-core process CPU usage."),
    ("r", "Reverse process sorting order."),
    ("e", "Toggle process tree view."),
    ("Selected t", "Confirm SIGTERM for selected process."),
    ("Selected k", "Confirm SIGKILL for selected process."),
    ("Selected s", "Choose a signal, then confirm sending it."),
    ("t, T", "Cycle themes when no process is selected."),
    ("[, ]", "Switch application telemetry panels."),
    ("PgUp, PgDn", "Scroll first custom table or log."),
    ("", ""),
    ("", "AnyTop · Programmable Rust dashboard."),
    ("", "Options changes apply to this session."),
];

fn center(text: &str, width: usize) -> String {
    let mut s = String::new();
    let mut used = 0;
    for c in text.chars() {
        let w = c.width().unwrap_or(0);
        if used + w > width {
            break;
        }
        s.push(c);
        used += w;
    }
    let remaining = width - used;
    format!(
        "{}{}{}",
        " ".repeat(remaining.div_ceil(2)),
        s,
        " ".repeat(remaining / 2)
    )
}
#[derive(Clone, Copy)]
struct Geometry {
    x: i32,
    y: i32,
    height: i32,
    items: usize,
}
fn options_geometry(area: Rect) -> Geometry {
    let max = categories().iter().map(Vec::len).max().unwrap_or(16) as i32;
    let y = (area.height as i32 / 2 - 3 - max).max(1) - 1;
    let mut height = (area.height as i32 - 7).min(max * 2 + 4).max(6);
    height -= height % 2;
    Geometry {
        x: area.width as i32 / 2 - 40,
        y,
        height,
        items: ((height - 4) / 2).max(1) as usize,
    }
}
fn help_geometry(area: Rect) -> Geometry {
    let y = (area.height as i32 / 2 - 4 - HELP.len() as i32 / 2).max(1) - 1;
    let height = (area.height as i32 - 6).min(HELP.len() as i32 + 3).max(4);
    Geometry {
        x: area.width as i32 / 2 - 40,
        y,
        height,
        items: (height - 3) as usize,
    }
}
fn open(v: &mut View, screen: Screen, parent: bool) {
    v.menu = State {
        screen,
        parent,
        ..State::default()
    };
}
fn close(v: &mut View) {
    let parent = v.menu.parent;
    open(v, if parent { Screen::Main } else { Screen::Closed }, false);
}
fn selected_key(v: &View) -> &str {
    &categories()[v.menu.category][v.menu.option][0]
}
fn choices(key: &str, app: &Dashboard) -> Vec<String> {
    let values: Vec<&str> = match key {
        "color_theme" => {
            let mut themes = Theme::names();
            themes.sort_by_key(|name| (*name != "default", *name));
            let mut result: Vec<_> = themes
                .iter()
                .map(|s| {
                    if *s == "default" {
                        "Default".into()
                    } else {
                        s.to_string()
                    }
                })
                .collect();
            let current = theme_name(app);
            if !result.contains(&current) {
                result.push(current);
            }
            return result;
        }
        "graph_symbol" => vec!["braille", "block", "tty"],
        "graph_symbol_cpu" | "graph_symbol_mem" | "graph_symbol_net" | "graph_symbol_proc" => {
            vec!["default", "braille", "block", "tty"]
        }
        "proc_sorting" => vec![
            "cpu lazy",
            "cpu direct",
            "memory",
            "pid",
            "name",
            "command",
            "threads",
            "user",
        ],
        "cpu_graph_upper" | "cpu_graph_lower" => vec!["total", "Auto"],
        _ => vec![],
    };
    values.into_iter().map(str::to_string).collect()
}
fn theme_name(app: &Dashboard) -> String {
    if app.theme.name == "default" {
        "Default".into()
    } else {
        app.theme.name.clone()
    }
}
fn value(key: &str, app: &Dashboard, v: &View) -> Option<Value> {
    match key {
        "color_theme" => Some(Value::String(theme_name(app))),
        "update_ms" => Some(serde_json::json!(app.interval.as_millis() as u64)),
        "shown_boxes" => Some(Value::String(
            [
                ("cpu", app.panels[0]),
                ("mem", app.panels[1] || app.panels[4]),
                ("net", app.panels[2]),
                ("proc", app.panels[3]),
                ("gpu0", app.panels[5]),
            ]
            .into_iter()
            .filter(|(_, on)| *on)
            .map(|(s, _)| s)
            .collect::<Vec<_>>()
            .join(" "),
        )),
        "proc_per_core" => Some(Value::Bool(
            v.per_core.unwrap_or(app.appearance.proc_per_core),
        )),
        "proc_tree" => Some(Value::Bool(v.tree.unwrap_or(app.appearance.proc_tree))),
        "proc_reversed" => Some(Value::Bool(v.reverse)),
        "proc_sorting" => Some(Value::String(
            [
                "cpu lazy",
                "cpu direct",
                "memory",
                "pid",
                "name",
                "command",
                "threads",
                "user",
            ][v.sort]
                .into(),
        )),
        "net_auto" => Some(Value::Bool(v.net_auto.unwrap_or(app.appearance.net_auto))),
        "net_sync" => Some(Value::Bool(v.net_sync.unwrap_or(app.appearance.net_sync))),
        "net_iface" => Some(Value::String(if v.net_iface.is_empty() {
            app.appearance.net_iface.clone()
        } else {
            v.net_iface.clone()
        })),
        _ => serde_json::to_value(&app.appearance)
            .ok()?
            .get(key)
            .cloned(),
    }
}
fn display(value: Option<Value>) -> String {
    match value {
        Some(Value::Bool(b)) => if b { "True" } else { "False" }.into(),
        Some(Value::String(s)) => s,
        Some(v) => v.to_string(),
        None => "Not available".into(),
    }
}
fn apply(key: &str, input: &str, app: &mut Dashboard, v: &mut View) -> Result<(), String> {
    match key {
        "color_theme" => {
            app.theme = Theme::load(input).map_err(|e| e.to_string())?;
        }
        "update_ms" => {
            let n = input
                .parse::<u64>()
                .map_err(|_| "Enter an integer".to_string())?;
            if !(200..=60000).contains(&n) {
                return Err("Update interval must be 200–60000 ms".into());
            }
            app.interval = Duration::from_millis(n);
        }
        "shown_boxes" => {
            if input
                .split_whitespace()
                .any(|s| !matches!(s, "cpu" | "mem" | "net" | "proc" | "gpu0"))
            {
                return Err("Use cpu mem net proc gpu0".into());
            }
            let config = AnyTopConfig::parse(&format!("shown_boxes = \"{input}\"\n"))
                .map_err(|e| e.to_string())?;
            app.panels = config.panels.ok_or("No panels supplied")?;
        }
        _ => {
            let mut data = serde_json::to_value(&app.appearance).map_err(|e| e.to_string())?;
            let previous = data
                .get(key)
                .ok_or("This option is not implemented in AnyTop")?;
            data[key] = match previous {
                Value::Bool(_) => Value::Bool(match input.to_lowercase().as_str() {
                    "true" => true,
                    "false" => false,
                    _ => return Err("Enter True or False".into()),
                }),
                Value::Number(_) => serde_json::json!(
                    input
                        .parse::<u64>()
                        .map_err(|_| "Enter a positive integer")?
                ),
                _ => Value::String(input.into()),
            };
            let appearance: Appearance = serde_json::from_value(data).map_err(|e| e.to_string())?;
            appearance.validate().map_err(|e| e.to_string())?;
            app.appearance = appearance;
            match key {
                "proc_per_core" => v.per_core = None,
                "proc_tree" => v.tree = None,
                "proc_reversed" => v.reverse = app.appearance.proc_reversed,
                "proc_sorting" => {
                    v.sort = choices(key, app)
                        .iter()
                        .position(|s| s == input)
                        .unwrap_or(0)
                }
                "net_auto" => v.net_auto = None,
                "net_sync" => v.net_sync = None,
                "net_iface" => {
                    v.net_iface.clear();
                    v.net_zero = (0, 0);
                }
                _ => {}
            }
        }
    }
    Ok(())
}
fn change(app: &mut Dashboard, v: &mut View, right: bool) {
    let key = selected_key(v).to_owned();
    let current = value(&key, app, v);
    let list = choices(&key, app);
    let next = if !list.is_empty() {
        let pos = list
            .iter()
            .position(|s| *s == display(current.clone()))
            .unwrap_or(0);
        list[(pos + if right { 1 } else { list.len() - 1 }) % list.len()].clone()
    } else {
        match current {
            Some(Value::Bool(b)) => (!b).to_string(),
            Some(Value::Number(n)) => {
                let n = n.as_u64().unwrap_or(0);
                let delta = if key == "update_ms" { 100 } else { 1 };
                if right {
                    n.saturating_add(delta)
                } else {
                    n.saturating_sub(delta)
                }
                .to_string()
            }
            Some(_) => return,
            None => {
                v.menu.error = "This option is not implemented in AnyTop".into();
                return;
            }
        }
    };
    match apply(&key, &next, app, v) {
        Ok(()) => v.menu.error.clear(),
        Err(e) => v.menu.error = e,
    }
}
pub(crate) fn key(app: &mut Dashboard, v: &mut View, key: KeyEvent, area: Rect) -> Action {
    if v.menu.screen == Screen::Closed {
        let screen = match key.code {
            KeyCode::Char('m') => Screen::Main,
            KeyCode::Char('o') | KeyCode::F(2) => Screen::Options,
            KeyCode::Char('?' | 'h') | KeyCode::F(1) => Screen::Help,
            KeyCode::Esc
                if !v.details && v.selected == 0 && v.filter.is_empty() && v.status.is_empty() =>
            {
                Screen::Main
            }
            _ => return Action::Unhandled,
        };
        open(v, screen, false);
        return Action::Handled;
    }
    if area.width < 80 || area.height < 24 {
        if matches!(key.code, KeyCode::Esc | KeyCode::Char('q' | 'm')) {
            close(v);
        }
        return Action::Handled;
    }
    if let Some(mut text) = v.menu.editor.take() {
        match key.code {
            KeyCode::Esc => {
                v.menu.error.clear();
                return Action::Handled;
            }
            KeyCode::Enter => {
                let option = selected_key(v).to_owned();
                match apply(&option, &text, app, v) {
                    Ok(()) => {
                        v.menu.error.clear();
                        return Action::Handled;
                    }
                    Err(e) => v.menu.error = e,
                }
            }
            KeyCode::Left => {
                v.menu.cursor = text[..v.menu.cursor]
                    .char_indices()
                    .last()
                    .map(|(i, _)| i)
                    .unwrap_or(0);
            }
            KeyCode::Right => {
                if let Some(c) = text[v.menu.cursor..].chars().next() {
                    v.menu.cursor += c.len_utf8();
                }
            }
            KeyCode::Home => v.menu.cursor = 0,
            KeyCode::End => v.menu.cursor = text.len(),
            KeyCode::Backspace => {
                if let Some((i, _)) = text[..v.menu.cursor].char_indices().last() {
                    text.replace_range(i..v.menu.cursor, "");
                    v.menu.cursor = i;
                }
            }
            KeyCode::Delete => {
                if let Some(c) = text[v.menu.cursor..].chars().next() {
                    text.replace_range(v.menu.cursor..v.menu.cursor + c.len_utf8(), "");
                }
            }
            KeyCode::Char('a') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                text.clear();
                v.menu.cursor = 0;
            }
            KeyCode::Char(c) if !c.is_control() && text.len() < 4096 => {
                text.insert(v.menu.cursor, c);
                v.menu.cursor += c.len_utf8();
            }
            _ => {}
        }
        v.menu.editor = Some(text);
        return Action::Handled;
    }
    match v.menu.screen {
        Screen::Main => match key.code {
            KeyCode::Esc | KeyCode::Char('m' | 'q') => close(v),
            KeyCode::Down | KeyCode::Tab | KeyCode::Char('j') => {
                v.menu.selected = (v.menu.selected + 1) % 3
            }
            KeyCode::Up | KeyCode::BackTab | KeyCode::Char('k') => {
                v.menu.selected = (v.menu.selected + 2) % 3
            }
            KeyCode::Enter | KeyCode::Char(' ') => match v.menu.selected {
                0 => open(v, Screen::Options, true),
                1 => open(v, Screen::Help, true),
                _ => return Action::Quit,
            },
            _ => {}
        },
        Screen::Options => {
            let len = categories()[v.menu.category].len();
            let perpage = options_geometry(area).items;
            let pages = len.div_ceil(perpage);
            match key.code {
                KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q' | 'o') => close(v),
                KeyCode::Tab | KeyCode::BackTab => {
                    v.menu.category =
                        (v.menu.category + if key.code == KeyCode::Tab { 1 } else { 5 }) % 6;
                    v.menu.option = 0;
                    v.menu.error.clear();
                }
                KeyCode::Char(c @ '1'..='6') => {
                    v.menu.category = c as usize - '1' as usize;
                    v.menu.option = 0;
                    v.menu.error.clear();
                }
                KeyCode::Down => {
                    v.menu.option = (v.menu.option + 1) % len;
                    v.menu.error.clear();
                }
                KeyCode::Up => {
                    v.menu.option = (v.menu.option + len - 1) % len;
                    v.menu.error.clear();
                }
                KeyCode::PageDown | KeyCode::PageUp => {
                    let page = v.menu.option / perpage;
                    let page = (page
                        + if key.code == KeyCode::PageDown {
                            1
                        } else {
                            pages - 1
                        })
                        % pages;
                    v.menu.option = page * perpage;
                    v.menu.error.clear();
                }
                KeyCode::Left | KeyCode::Right => change(app, v, key.code == KeyCode::Right),
                KeyCode::Enter | KeyCode::Char('e' | 'E') => {
                    let name = selected_key(v);
                    let current = value(name, app, v);
                    if current.is_none() {
                        v.menu.error = "This option is not implemented in AnyTop".into();
                    } else if choices(name, app).is_empty()
                        && !matches!(current, Some(Value::Bool(_)))
                    {
                        let text = display(current);
                        v.menu.cursor = text.len();
                        v.menu.editor = Some(text);
                        v.menu.error.clear();
                    }
                }
                _ => {}
            }
        }
        Screen::Help => {
            let pages = HELP.len().div_ceil(help_geometry(area).items);
            match key.code {
                KeyCode::Esc
                | KeyCode::Backspace
                | KeyCode::Enter
                | KeyCode::Char('q' | 'h' | '?' | ' ') => close(v),
                KeyCode::Down | KeyCode::PageDown | KeyCode::Tab => {
                    v.menu.help_page = (v.menu.help_page + 1) % pages
                }
                KeyCode::Up | KeyCode::PageUp | KeyCode::BackTab => {
                    v.menu.help_page = (v.menu.help_page + pages - 1) % pages
                }
                _ => {}
            }
        }
        Screen::Closed => {}
    }
    Action::Handled
}

fn banner(c: &mut Canvas<'_>, y: i32) {
    let width = BANNER.iter().map(|s| s.width()).max().unwrap_or(0) as i32;
    let x = c.clip.width as i32 / 2 - width / 2 - 1;
    for (row, line) in BANNER.iter().enumerate() {
        for (col, ch) in line.chars().enumerate() {
            if ch == ' ' {
                continue;
            }
            let gray = 120 - row as u8 * 12;
            let color = if ch == '█' {
                RED[row]
            } else {
                Color::Rgb(gray, gray, gray)
            };
            c.text(
                x + col as i32,
                y + row as i32,
                &ch.to_string(),
                c.style("main_fg").fg(color).remove_modifier(Modifier::BOLD),
            );
        }
    }
    c.text(
        x + width + 1,
        y + 5,
        concat!("v", env!("CARGO_PKG_VERSION")),
        c.style("main_fg")
            .add_modifier(Modifier::BOLD | Modifier::ITALIC),
    );
}
fn page_label(c: &mut Canvas<'_>, x: i32, y: i32, page: usize, pages: usize) {
    if pages > 1 {
        c.label(x, y, "┘↑", "hi_fg", true);
        let label = format!(" page {}/{} ", page + 1, pages);
        c.label(x + 2, y, &label, "title", true);
        c.label(x + 2 + label.width() as i32, y, "↓", "hi_fg", true);
        c.text(
            x + 3 + label.width() as i32,
            y,
            "└",
            c.style("hi_fg").remove_modifier(Modifier::BOLD),
        );
    }
}
pub(crate) fn draw(f: &mut Frame<'_>, app: &Dashboard, v: &View) {
    if v.menu.screen == Screen::Closed {
        return;
    }
    let area = f.area();
    let mut c = Canvas {
        buf: f.buffer_mut(),
        clip: area,
        t: &app.theme,
        a: &app.appearance,
    };
    for cell in &mut c.buf.content {
        cell.set_fg(app.theme.color("inactive_fg"));
        cell.modifier = Modifier::empty();
    }
    if area.width < 80 || area.height < 24 {
        c.label(
            0,
            area.height as i32 / 2,
            "Menu requires 80×24. Esc to close.",
            "title",
            true,
        );
        return;
    }
    match v.menu.screen {
        Screen::Main => {
            let y = area.height as i32 / 2 - 11;
            banner(&mut c, y);
            for i in 0..3 {
                let lines = if i == v.menu.selected {
                    SELECTED[i]
                } else {
                    NORMAL[i]
                };
                let x = area.width as i32 / 2 - [19, 12, 12][i] / 2 - 1;
                for (row, line) in lines.iter().enumerate() {
                    let color = if i == v.menu.selected {
                        RED[row * 2]
                    } else {
                        [
                            Color::Rgb(204, 204, 204),
                            Color::Rgb(170, 170, 170),
                            Color::Rgb(128, 128, 128),
                        ][row]
                    };
                    c.text(
                        x,
                        y + 7 + i as i32 * 3 + row as i32,
                        line,
                        c.style("main_fg").fg(color).add_modifier(Modifier::BOLD),
                    );
                }
            }
        }
        Screen::Options => {
            let g = options_geometry(area);
            banner(&mut c, g.y);
            c.border(
                Rect::new(g.x as u16, (g.y + 6) as u16, 78, g.height as u16),
                "tab→",
                0,
                "hi_fg",
                false,
            );
            c.label(g.x, g.y + 8, "├", "hi_fg", false);
            c.line(g.x + 1, g.y + 8, 29, "─", "div_line");
            c.label(g.x + 30, g.y + 8, "┬", "div_line", false);
            c.line(g.x + 31, g.y + 8, 46, "─", "div_line");
            c.label(g.x + 77, g.y + 8, "┤", "hi_fg", false);
            c.label(g.x + 30, g.y + g.height + 5, "┴", "hi_fg", false);
            for row in 0..g.height - 4 {
                c.label(g.x + 30, g.y + 9 + row, "│", "div_line", false);
            }
            let mut x = g.x + 4;
            for (i, name) in CATEGORIES.iter().enumerate() {
                c.label(
                    x,
                    g.y + 7,
                    &if i == v.menu.category {
                        "[".into()
                    } else {
                        (i + 1).to_string()
                    },
                    "hi_fg",
                    true,
                );
                c.label(x + 1, g.y + 7, name, "title", true);
                c.label(
                    x + 1 + name.len() as i32,
                    g.y + 7,
                    if i == v.menu.category { "]" } else { " " },
                    if i == v.menu.category {
                        "hi_fg"
                    } else {
                        "title"
                    },
                    true,
                );
                x += name.len() as i32 + 9;
            }
            let options = &categories()[v.menu.category];
            let page = v.menu.option / g.items;
            page_label(
                &mut c,
                g.x + 2,
                g.y + g.height + 5,
                page,
                options.len().div_ceil(g.items),
            );
            for (i, option) in options
                .iter()
                .enumerate()
                .skip(page * g.items)
                .take(g.items)
            {
                let selected = i == v.menu.option;
                let y = g.y + 9 + (i % g.items) as i32 * 2;
                let current = value(&option[0], app, v);
                let list = choices(&option[0], app);
                let mut name = option[0].replace('_', " ");
                name[..1].make_ascii_uppercase();
                if selected && !list.is_empty() {
                    name += &format!(
                        " {}/{}",
                        list.iter()
                            .position(|s| *s == display(current.clone()))
                            .unwrap_or(0)
                            + 1,
                        list.len()
                    );
                }
                let style = if selected {
                    c.style("selected_fg").bg(app.theme.color("selected_bg"))
                } else {
                    c.style("title")
                };
                c.text(
                    g.x + 1,
                    y,
                    &center(&name, 29),
                    style.add_modifier(Modifier::BOLD),
                );
                let text = if selected {
                    v.menu
                        .editor
                        .clone()
                        .unwrap_or_else(|| display(current.clone()))
                } else {
                    display(current.clone())
                };
                c.text(
                    g.x + 1,
                    y + 1,
                    &format!("  {}  ", center(&text, 25)),
                    (if selected { style } else { c.style("main_fg") })
                        .remove_modifier(Modifier::BOLD),
                );
                if selected {
                    let numeric = matches!(current, Some(Value::Number(_)));
                    let editing = v.menu.editor.is_some();
                    if !editing
                        && (!list.is_empty()
                            || matches!(current, Some(Value::Bool(_) | Value::Number(_))))
                    {
                        c.text(g.x + 2, y + 1, "←", style.add_modifier(Modifier::BOLD));
                        c.text(g.x + 28, y + 1, "→", style.add_modifier(Modifier::BOLD));
                    }
                    if list.is_empty()
                        && matches!(current, Some(Value::String(_) | Value::Number(_)))
                    {
                        c.text(
                            g.x + 28 - if numeric && !editing { 2 } else { 0 },
                            y + 1,
                            "↲",
                            style.add_modifier(Modifier::BOLD),
                        );
                    }
                    if editing {
                        let before = &text[..v.menu.cursor];
                        let offset = (25usize.saturating_sub(text.width())).div_ceil(2);
                        let cursor = (offset + before.width()).min(24);
                        let ch = text[v.menu.cursor..].chars().next().unwrap_or(' ');
                        c.text(
                            g.x + 3 + cursor as i32,
                            y + 1,
                            &ch.to_string(),
                            style.add_modifier(Modifier::REVERSED),
                        );
                    }
                    for (row, description) in option
                        .iter()
                        .skip(1)
                        .take((g.height - 4) as usize)
                        .enumerate()
                    {
                        c.text(
                            g.x + 32,
                            g.y + 9 + row as i32,
                            &description.chars().take(45).collect::<String>(),
                            c.style(if row == 0 { "title" } else { "main_fg" })
                                .remove_modifier(Modifier::BOLD)
                                .add_modifier(if row == 0 {
                                    Modifier::BOLD
                                } else {
                                    Modifier::empty()
                                }),
                        );
                    }
                    let error = if !v.menu.error.is_empty() {
                        &v.menu.error
                    } else if current.is_none() {
                        "Not implemented in AnyTop."
                    } else {
                        ""
                    };
                    if !error.is_empty() {
                        c.text(
                            g.x + 32,
                            g.y + g.height + 4,
                            &center(error, 45),
                            c.style("hi_fg").add_modifier(Modifier::BOLD),
                        );
                    }
                }
            }
        }
        Screen::Help => {
            let g = help_geometry(area);
            banner(&mut c, g.y);
            c.border(
                Rect::new(g.x as u16, (g.y + 6) as u16, 78, g.height as u16),
                "help",
                0,
                "hi_fg",
                false,
            );
            c.label(
                g.x + 1,
                g.y + 7,
                &(center("Key:", 20) + "Description:"),
                "title",
                true,
            );
            let pages = HELP.len().div_ceil(g.items);
            let page = v.menu.help_page % pages;
            for (row, (key, desc)) in HELP.iter().skip(page * g.items).take(g.items).enumerate() {
                c.label(
                    g.x + 1,
                    g.y + 8 + row as i32,
                    &center(key, 20),
                    "hi_fg",
                    true,
                );
                c.text(
                    g.x + 21,
                    g.y + 8 + row as i32,
                    &desc.chars().take(56).collect::<String>(),
                    c.style("main_fg").remove_modifier(Modifier::BOLD),
                );
            }
            page_label(&mut c, g.x + 2, g.y + g.height + 5, page, pages);
        }
        Screen::Closed => {}
    }
}
pub(crate) fn mouse(app: &mut Dashboard, v: &mut View, event: MouseEvent, area: Rect) -> Action {
    if v.menu.screen == Screen::Closed {
        return Action::Unhandled;
    }
    if v.menu.editor.is_some() || area.width < 80 || area.height < 24 {
        return Action::Handled;
    }
    let code = match event.kind {
        MouseEventKind::ScrollDown => Some(KeyCode::Down),
        MouseEventKind::ScrollUp => Some(KeyCode::Up),
        MouseEventKind::Down(MouseButton::Left) => {
            let (x, y) = (event.column as i32, event.row as i32);
            match v.menu.screen {
                Screen::Main => {
                    let top = area.height as i32 / 2 - 4;
                    if (top..top + 9).contains(&y)
                        && (area.width as i32 / 2 - 11..area.width as i32 / 2 + 10).contains(&x)
                    {
                        let selected = ((y - top) / 3) as usize;
                        if v.menu.selected == selected {
                            Some(KeyCode::Enter)
                        } else {
                            v.menu.selected = selected;
                            None
                        }
                    } else {
                        Some(KeyCode::Esc)
                    }
                }
                Screen::Options => {
                    let g = options_geometry(area);
                    if y == g.y + 7 {
                        let mut left = g.x + 4;
                        for (i, name) in CATEGORIES.iter().enumerate() {
                            if (left..left + name.len() as i32 + 2).contains(&x) {
                                v.menu.category = i;
                                v.menu.option = 0;
                                v.menu.error.clear();
                            }
                            left += name.len() as i32 + 9;
                        }
                        None
                    } else if (g.y + 9..g.y + g.height + 5).contains(&y)
                        && (g.x + 1..g.x + 30).contains(&x)
                    {
                        let i = v.menu.option / g.items * g.items + ((y - g.y - 9) / 2) as usize;
                        if i < categories()[v.menu.category].len() {
                            if i != v.menu.option {
                                v.menu.option = i;
                                v.menu.error.clear();
                                None
                            } else if x <= g.x + 4 {
                                Some(KeyCode::Left)
                            } else if x >= g.x + 27 {
                                Some(KeyCode::Right)
                            } else {
                                Some(KeyCode::Enter)
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                Screen::Help => Some(KeyCode::Esc),
                Screen::Closed => None,
            }
        }
        _ => None,
    };
    code.map(|code| key(app, v, KeyEvent::new(code, KeyModifiers::NONE), area))
        .unwrap_or(Action::Handled)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(app: &mut Dashboard, view: &mut View, code: KeyCode) -> Action {
        key(
            app,
            view,
            KeyEvent::new(code, KeyModifiers::NONE),
            Rect::new(0, 0, 120, 40),
        )
    }
    #[test]
    fn menus_are_modal_and_return_to_parent() {
        let mut app = Dashboard::new();
        let mut view = View::default();
        assert_eq!(
            press(&mut app, &mut view, KeyCode::Char('m')),
            Action::Handled
        );
        assert_eq!(
            press(&mut app, &mut view, KeyCode::Char('k')),
            Action::Handled
        );
        assert_eq!(view.menu.selected, 2);
        assert_eq!(press(&mut app, &mut view, KeyCode::Enter), Action::Quit);
        press(&mut app, &mut view, KeyCode::Down);
        press(&mut app, &mut view, KeyCode::Enter);
        assert_eq!(view.menu.screen, Screen::Options);
        press(&mut app, &mut view, KeyCode::Tab);
        assert_eq!(view.menu.category, 1);
        press(&mut app, &mut view, KeyCode::Esc);
        assert_eq!(view.menu.screen, Screen::Main);
        press(&mut app, &mut view, KeyCode::Char('q'));
        assert_eq!(view.menu.screen, Screen::Closed);
    }
    #[test]
    fn options_validate_before_changing_settings() {
        let mut app = Dashboard::new();
        let mut view = View::default();
        let interval = app.interval;
        assert!(apply("update_ms", "0", &mut app, &mut view).is_err());
        assert_eq!(app.interval, interval);
        apply("update_ms", "200", &mut app, &mut view).unwrap();
        assert_eq!(app.interval, Duration::from_millis(200));
        let panels = app.panels;
        assert!(apply("shown_boxes", "cpu\"\nupdate_ms = 2", &mut app, &mut view).is_err());
        assert_eq!(app.panels, panels);
        apply("theme_background", "false", &mut app, &mut view).unwrap();
        assert!(!app.appearance.theme_background);
        apply("color_theme", "dracula", &mut app, &mut view).unwrap();
        assert_eq!(app.theme.name, "dracula");
    }
    #[test]
    fn unicode_editor_and_resize_are_safe() {
        let mut app = Dashboard::new();
        let mut view = View::default();
        open(&mut view, Screen::Options, false);
        view.menu.editor = Some("a界".into());
        view.menu.cursor = 4;
        press(&mut app, &mut view, KeyCode::Left);
        assert_eq!(view.menu.cursor, 1);
        press(&mut app, &mut view, KeyCode::Delete);
        assert_eq!(view.menu.editor.as_deref(), Some("a"));
        press(&mut app, &mut view, KeyCode::Esc);
        assert!(view.menu.editor.is_none());
        for (width, height) in [(80, 24), (120, 40), (160, 50), (35, 10)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            for screen in [Screen::Main, Screen::Options, Screen::Help] {
                view.menu.screen = screen;
                terminal.draw(|f| draw(f, &app, &view)).unwrap();
            }
        }
    }
}
