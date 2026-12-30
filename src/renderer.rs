//! Rust port of btop's terminal geometry and drawing primitives.
//! Reference: aristocratos/btop src/btop_draw.cpp (Apache-2.0), see NOTICE.
use crate::{Appearance, Dashboard, Theme, data::clean, runtime::View, system::Monitor};
use ratatui::{
    Frame,
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
};
use std::collections::VecDeque;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Boxes {
    pub cpu: Rect,
    pub mem: Rect,
    pub net: Rect,
    pub proc: Rect,
    pub gpu: Rect,
}
pub(crate) fn geometry(
    area: Rect,
    panels: [bool; 6],
    a: &Appearance,
    gpu_available: bool,
) -> Boxes {
    let [cpu, mem, net, proc, disks, gpu] = panels;
    let mem = mem || disks;
    let gpu = gpu && gpu_available;
    let h = area.height;
    let w = area.width;
    let ch = if cpu {
        if !mem && !net && !proc && !gpu {
            h
        } else {
            ((h as f64 * if gpu { 0.21 } else { 0.32 }).ceil() as u16)
                .max(8)
                .min(h)
        }
    } else {
        0
    };
    let gh = if gpu {
        if !cpu && !mem && !net && !proc {
            h
        } else {
            ch.max(8).min(h.saturating_sub(ch))
        }
    } else {
        0
    };
    let rest = h.saturating_sub(ch + gh);
    // Too short to stack memory over network: put them side by side, or drop network.
    let short = mem && net && proc && rest < 16;
    if short && w >= 130 {
        let y = area.y + if a.cpu_bottom { gh } else { ch + gh };
        let mw = (w as f64 * 0.36).round() as u16;
        let nw = (w as f64 * 0.24).round() as u16;
        let pw = w - mw - nw;
        let left = area.x + if a.proc_left { pw } else { 0 };
        let (mx, nx) = if a.mem_below_net {
            (left + nw, left)
        } else {
            (left, left + mw)
        };
        let px = area.x + if a.proc_left { 0 } else { mw + nw };
        return Boxes {
            cpu: if cpu {
                let y = area.y + if a.cpu_bottom { h - ch } else { 0 };
                Rect::new(area.x, y, w, ch)
            } else {
                Rect::default()
            },
            gpu: if gpu {
                let y = area.y + if a.cpu_bottom { 0 } else { ch };
                Rect::new(area.x, y, w, gh)
            } else {
                Rect::default()
            },
            mem: Rect::new(mx, y, mw, rest),
            net: Rect::new(nx, y, nw, rest),
            proc: Rect::new(px, y, pw, rest),
        };
    }
    let net = net && !(short && rest < 13);
    let lw = if proc {
        ((w as f64 * 0.45).round() as u16).min(w)
    } else {
        w
    };
    let mh = if mem {
        if net {
            ((h as f64 * 0.68).ceil() as u16)
                .saturating_sub(ch + gh)
                .min(rest)
        } else {
            rest
        }
    } else {
        0
    };
    let nh = if net { rest.saturating_sub(mh) } else { 0 };
    let ly = area.y + if a.cpu_bottom { gh } else { ch + gh };
    let lx = area.x + if a.proc_left && proc { w - lw } else { 0 };
    Boxes {
        cpu: if cpu {
            Rect::new(
                area.x,
                area.y + if a.cpu_bottom { h - ch } else { 0 },
                w,
                ch,
            )
        } else {
            Rect::default()
        },
        mem: if mem {
            Rect::new(lx, ly + if a.mem_below_net { nh } else { 0 }, lw, mh)
        } else {
            Rect::default()
        },
        net: if net {
            Rect::new(lx, ly + if a.mem_below_net { 0 } else { mh }, lw, nh)
        } else {
            Rect::default()
        },
        proc: if proc {
            Rect::new(
                area.x + if a.proc_left || (!mem && !net) { 0 } else { lw },
                ly,
                if mem || net { w - lw } else { w },
                rest,
            )
        } else {
            Rect::default()
        },
        gpu: if gpu {
            Rect::new(area.x, area.y + if a.cpu_bottom { 0 } else { ch }, w, gh)
        } else {
            Rect::default()
        },
    }
}
pub(crate) struct Canvas<'a> {
    pub(crate) buf: &'a mut Buffer,
    pub(crate) clip: Rect,
    pub(crate) t: &'a Theme,
    pub(crate) a: &'a Appearance,
}
impl Canvas<'_> {
    pub(crate) fn style(&self, key: &str) -> Style {
        Style::default()
            .fg(self.t.color(key))
            .bg(if self.a.theme_background {
                self.t.color("main_bg")
            } else {
                Color::Reset
            })
    }
    pub(crate) fn text(&mut self, x: i32, y: i32, text: &str, style: Style) {
        if y < self.clip.y as i32 || y >= self.clip.bottom() as i32 || x >= self.clip.right() as i32
        {
            return;
        }
        let left = self.clip.x as i32;
        if x < left {
            return;
        }
        self.buf.set_stringn(
            x as u16,
            y as u16,
            text,
            (self.clip.right() as i32 - x) as usize,
            style,
        );
    }
    pub(crate) fn label(&mut self, x: i32, y: i32, text: &str, key: &str, bold: bool) {
        let s = self.style(key);
        self.text(
            x,
            y,
            text,
            if bold {
                s.add_modifier(Modifier::BOLD)
            } else {
                s
            },
        );
    }
    pub(crate) fn line(&mut self, x: i32, y: i32, n: i32, symbol: &str, key: &str) {
        if n > 0 {
            self.label(x, y, &symbol.repeat(n as usize), key, false);
        }
    }
    pub(crate) fn border(&mut self, r: Rect, title: &str, num: usize, color: &str, bottom: bool) {
        if r.width < 2 || r.height < 2 {
            return;
        }
        let (x, y, w, h) = (r.x as i32, r.y as i32, r.width as i32, r.height as i32);
        let corners = if self.a.rounded_corners {
            ['╭', '╮', '╰', '╯']
        } else {
            ['┌', '┐', '└', '┘']
        };
        self.line(x + 1, y, w - 2, "─", color);
        self.line(x + 1, y + h - 1, w - 2, "─", color);
        for yy in y + 1..y + h - 1 {
            if color != "div_line" {
                self.line(x + 1, yy, w - 2, " ", color);
            }
            self.label(x, yy, "│", color, false);
            self.label(x + w - 1, yy, "│", color, false);
        }
        for (xx, yy, c) in [
            (x, y, corners[0]),
            (x + w - 1, y, corners[1]),
            (x, y + h - 1, corners[2]),
            (x + w - 1, y + h - 1, corners[3]),
        ] {
            self.label(xx, yy, &c.to_string(), color, false);
        }
        if !title.is_empty() {
            let yy = if bottom { y + h - 1 } else { y };
            let mut xx = x + 2;
            self.label(xx, yy, if bottom { "┘" } else { "┐" }, color, false);
            xx += 1;
            if num > 0 {
                self.label(
                    xx,
                    yy,
                    ["", "¹", "²", "³", "⁴", "⁵", "⁶"][num.min(6)],
                    "hi_fg",
                    true,
                );
                xx += 1;
            }
            let title = fit(title, (x + w - xx - 2).max(0) as usize);
            self.label(xx, yy, &title, "title", true);
            xx += title.width() as i32;
            self.label(xx, yy, if bottom { "└" } else { "┌" }, color, false);
        }
    }
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        x: i32,
        y: i32,
        text: &str,
        key: Option<char>,
        color: &str,
        bottom: bool,
        active: bool,
    ) {
        self.label(x, y, if bottom { "┘" } else { "┐" }, color, false);
        self.label(x + 1, y, text, "title", active);
        if let Some(key) = key
            && let Some(i) = if text == "tree" {
                text.rfind(key)
            } else {
                text.find(key)
            }
        {
            self.label(
                x + 1 + text[..i].width() as i32,
                y,
                &key.to_string(),
                "hi_fg",
                active,
            );
        }
        self.label(
            x + 1 + text.width() as i32,
            y,
            if bottom { "└" } else { "┌" },
            color,
            false,
        );
    }
    pub(crate) fn meter(&mut self, x: i32, y: i32, width: i32, value: u64, prefix: &str) {
        for i in 1..=width {
            let level = (i as f64 * 100.0 / width as f64).round() as u64;
            let color = if value.min(100) >= level {
                self.t.gradient(prefix, level as f64 / 100.0)
            } else {
                self.t.color("meter_bg")
            };
            self.text(x + i - 1, y, "■", self.style("main_fg").fg(color));
        }
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn graph(
        &mut self,
        r: Rect,
        data: &VecDeque<u64>,
        prefix: &str,
        symbol: &str,
        invert: bool,
        no_zero: bool,
        max: u64,
    ) {
        if r.is_empty() {
            return;
        }
        let samples = if symbol == "tty" { 1 } else { 2 };
        let width = r.width as usize;
        let n = data.len().div_ceil(samples);
        let count = n.min(width);
        let skip = data.len().saturating_sub(width * samples);
        for col in 0..count {
            let first = skip as isize + col as isize * samples as isize
                - if samples == 2 && data.len() % 2 == 1 {
                    1
                } else {
                    0
                };
            let value = |i: isize| {
                if i < 0 {
                    0
                } else {
                    data.get(i as usize).copied().unwrap_or(0)
                }
            };
            let left = value(first);
            let right = if samples == 1 { left } else { value(first + 1) };
            for row in 0..r.height {
                let ch = graph_cell(left, right, r.height, row, invert, no_zero, max, symbol);
                if ch == ' ' {
                    continue;
                }
                let level = if r.height == 1 {
                    (left.max(right) as f64 / max.max(1) as f64 * 100.0).clamp(0.0, 100.0)
                } else if invert {
                    ((row as u32 + 1) * 100 / r.height as u32) as f64
                } else {
                    (100 - row as u32 * 100 / r.height as u32) as f64
                };
                let color = self.t.gradient(prefix, level / 100.0);
                self.text(
                    r.x as i32 + (width - count + col) as i32,
                    r.y as i32 + row as i32,
                    &ch.to_string(),
                    self.style("main_fg").fg(color),
                );
            }
        }
    }
}
pub(crate) fn fit(s: &str, width: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for c in clean(s).chars() {
        let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
        if n + w > width {
            break;
        }
        out.push(c);
        n += w;
    }
    out
}
pub(crate) fn pad(s: &str, width: usize, right: bool) -> String {
    let s = fit(s, width);
    let spaces = " ".repeat(width.saturating_sub(s.width()));
    if right { spaces + &s } else { s + &spaces }
}
/// Linux lists a process's extra threads; other systems report none.
fn threads(p: &sysinfo::Process) -> usize {
    1 + p.tasks().map_or(0, |t| t.len())
}
fn percent(n: u64, d: u64) -> u64 {
    if d == 0 {
        0
    } else {
        (n as f64 / d as f64 * 100.0).round().clamp(0.0, 100.0) as u64
    }
}
fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect::new(
        x.max(0) as u16,
        y.max(0) as u16,
        w.max(0) as u16,
        h.max(0) as u16,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn graph_cell(
    left: u64,
    right: u64,
    height: u16,
    row: u16,
    invert: bool,
    no_zero: bool,
    max: u64,
    symbol: &str,
) -> char {
    if height == 0 {
        return ' ';
    }
    let horizon = if invert { height - 1 - row } else { row };
    let hi = (100.0 * (height - horizon) as f64 / height as f64).round() as u64;
    let lo = (100.0 * (height - horizon - 1) as f64 / height as f64).round() as u64;
    let quantize = |v: u64| {
        let v = ((v as u128 * 100 / max.max(1) as u128).min(100)) as u64;
        let min = if no_zero && horizon == height - 1 {
            1
        } else {
            0
        };
        if v >= hi {
            4
        } else if v <= lo {
            min
        } else {
            (((v - lo) as f64 * 4.0 / (hi - lo) as f64 + if height == 1 { 0.3 } else { 0.1 })
                .round() as usize)
                .clamp(min, 4)
        }
    };
    let i = quantize(left) * 5 + quantize(right);
    let chars = match (symbol, invert) {
        ("block", false) => " ▗▗▐▐▖▄▄▟▟▖▄▄▟▟▌▙▙██▌▙▙██",
        ("block", true) => " ▝▝▐▐▘▀▀▜▜▘▀▀▜▜▌▛▛██▌▛▛██",
        ("tty", _) => " ░░▒▒░░▒▒█░▒▒▒█▒▒▒██▒████",
        (_, false) => " ⢀⢠⢰⢸⡀⣀⣠⣰⣸⡄⣄⣤⣴⣼⡆⣆⣦⣶⣾⡇⣇⣧⣷⣿",
        (_, true) => " ⠈⠘⠸⢸⠁⠉⠙⠹⢹⠃⠋⠛⠻⢻⠇⠏⠟⠿⢿⡇⡏⡟⡿⣿",
    };
    chars.chars().nth(i).unwrap_or(' ')
}
pub(crate) fn human(value: u64, short: bool, base10: bool, bit: bool, per_second: bool) -> String {
    let mut n = value as u128 * 100 * if bit { 8 } else { 1 };
    let base = if base10 { 1000 } else { 1024 };
    let mut unit = 0;
    while n >= base * 100 && unit < 6 {
        n /= base;
        unit += 1;
    }
    let mut text = if unit > 0 && n < 1000 {
        format!("{}.{:02}", n / 100, n % 100)
    } else if unit > 0 && n < 10000 && !base10 {
        format!("{}.{:01}", n / 100, n % 100 / 10)
    } else {
        (n / 100).to_string()
    };
    if short {
        if text.contains('.') {
            let v = text.parse::<f64>().unwrap_or(0.0);
            text = format!("{v:.1}");
            if text.len() > 3 {
                text = format!("{v:.0}");
            }
        }
        if text.len() > 3 {
            text.truncate(3);
        }
        text.push(
            ["B", "K", "M", "G", "T", "P", "E"][unit]
                .chars()
                .next()
                .unwrap(),
        );
    } else {
        text.push(' ');
        text.push_str(if bit {
            if base10 {
                ["bit", "kb", "Mb", "Gb", "Tb", "Pb", "Eb"][unit]
            } else {
                ["bit", "Kib", "Mib", "Gib", "Tib", "Pib", "Eib"][unit]
            }
        } else if base10 {
            ["Byte", "kB", "MB", "GB", "TB", "PB", "EB"][unit]
        } else {
            ["Byte", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"][unit]
        });
    }
    if per_second {
        text.push_str(if bit { "ps" } else { "/s" });
    }
    text
}
pub(crate) fn draw(
    f: &mut Frame,
    area: Rect,
    app: &Dashboard,
    panels: [bool; 6],
    m: &Monitor,
    v: &mut View,
) {
    let b = geometry(area, panels, &app.appearance, !m.gpus.is_empty());
    let mut c = Canvas {
        buf: f.buffer_mut(),
        clip: area,
        t: &app.theme,
        a: &app.appearance,
    };
    for (r, kind) in [(b.cpu, 0), (b.mem, 1), (b.net, 2), (b.proc, 3), (b.gpu, 4)] {
        if r.width < 4 || r.height < 3 {
            continue;
        }
        c.clip = r;
        match kind {
            0 => cpu(&mut c, r, app, m, v),
            1 => memory(&mut c, r, app, m),
            2 => network(&mut c, r, m, v),
            3 => processes(&mut c, r, m, v),
            _ => gpu(&mut c, r, m),
        }
    }
}
fn cpu(c: &mut Canvas, r: Rect, app: &Dashboard, m: &Monitor, v: &View) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.width as i32, r.height as i32);
    let a = c.a;
    c.border(r, "cpu", 1, "cpu_box", a.cpu_bottom);
    let by = if a.cpu_bottom { y + h - 1 } else { y };
    c.button(x + 10, by, "menu", Some('m'), "cpu_box", a.cpu_bottom, true);
    c.button(
        x + 16,
        by,
        &format!(
            "preset {}",
            v.preset
                .map(|n| n.to_string())
                .unwrap_or_else(|| "*".into())
        ),
        Some('p'),
        "cpu_box",
        a.cpu_bottom,
        true,
    );
    let update = format!("- {}ms +", app.interval.as_millis());
    c.button(
        x + w - update.len() as i32 - 4,
        by,
        &update,
        Some('-'),
        "cpu_box",
        a.cpu_bottom,
        true,
    );
    c.label(x + w - update.len() as i32 - 3, by, "- ", "hi_fg", true);
    c.label(x + w - 5, by, " +", "hi_fg", true);
    if !a.clock_format.is_empty() && w > 70 {
        let clock = chrono::Local::now().format(&a.clock_format).to_string();
        let clock = clock
            .replace("/host", &sysinfo::System::host_name().unwrap_or_default())
            .replace("/user", &std::env::var("USER").unwrap_or_default());
        let clock = fit(&clock, (w - 60) as usize);
        c.button(
            x + w / 2 - clock.width() as i32 / 2,
            by,
            &clock,
            None,
            "cpu_box",
            a.cpu_bottom,
            true,
        );
    }
    let temp = if a.check_temp {
        m.components
            .iter()
            .filter_map(|s| s.temperature())
            .max_by(f32::total_cmp)
    } else {
        None
    };
    let show_temp = i32::from(temp.is_some());
    let cores = m.system.cpus().len() as i32;
    let mut columns = ((cores + 1) as f64 / (h - 5).max(1) as f64).ceil() as i32;
    columns = columns.max(2);
    let (size, bw) = if columns * (21 + 12 * show_temp) < w - w / 3 {
        (2, 29.max((21 + 12 * show_temp) * columns - (columns - 1)))
    } else if columns * (15 + 6 * show_temp) < w - w / 3 {
        (1, (15 + 6 * show_temp) * columns - (columns - 1))
    } else {
        if columns * (8 + 6 * show_temp) >= w - w / 3 {
            columns = ((w - w / 3) / (8 + 6 * show_temp)).max(1);
        }
        (0, (8 + 6 * show_temp) * columns + 1)
    };
    let bw = bw.min(w - 3);
    let bh = (h - 2).min((cores as f64 / columns as f64).ceil() as i32 + 4);
    let bx = x + w - bw - 1;
    let by = y + ((h - 2) as f64 / 2.0).ceil() as i32 - (bh as f64 / 2.0).ceil() as i32 + 1;
    let brand = m
        .system
        .cpus()
        .first()
        .map(|cpu| cpu.brand())
        .unwrap_or("CPU");
    let name = if a.custom_cpu_name.is_empty() {
        cpu_name(brand)
    } else {
        a.custom_cpu_name.clone()
    };
    c.border(
        rect(bx, by, bw, bh),
        &fit(
            &name,
            (bw - if a.show_cpu_freq { 14 } else { 5 }).max(0) as usize,
        ),
        0,
        "div_line",
        false,
    );
    if a.show_cpu_freq
        && let Some(cpu) = m.system.cpus().first()
    {
        let frequency = cpu.frequency();
        if frequency > 0 {
            let label = if frequency >= 1000 {
                format!("{:.1} GHz", frequency as f64 / 1000.0)
            } else {
                format!("{frequency} MHz")
            };
            c.button(
                bx + bw - label.len() as i32 - 3,
                by,
                &label,
                None,
                "div_line",
                false,
                true,
            );
        }
    }
    let gh = if a.cpu_single_graph {
        h - 2
    } else {
        ((h - 2) as f64 / 2.0).ceil() as i32
    };
    c.graph(
        rect(x + 1, y + 1, w - bw - 2, gh),
        &m.cpu_history,
        "cpu",
        a.symbol("cpu"),
        false,
        true,
        100,
    );
    if !a.cpu_single_graph {
        c.graph(
            rect(x + 1, y + 1 + gh, w - bw - 2, h - 2 - gh),
            &m.cpu_history,
            "cpu",
            a.symbol("cpu"),
            a.cpu_invert_lower,
            true,
            100,
        );
    }
    if a.show_uptime {
        let up = sysinfo::System::uptime();
        let label = if up >= 86400 {
            format!(
                "up {}d {:02}:{:02}",
                up / 86400,
                up / 3600 % 24,
                up / 60 % 60
            )
        } else {
            format!("up {:02}:{:02}:{:02}", up / 3600, up / 60 % 60, up % 60)
        };
        c.label(
            x + 2,
            if a.cpu_single_graph || !a.cpu_invert_lower {
                y + 1
            } else {
                y + h - 2
            },
            &label,
            "graph_text",
            false,
        );
    }
    let total = m.system.global_cpu_usage().round() as u64;
    let meter_width = (bw
        - if show_temp == 1 {
            23 - if size <= 1 && columns == 1 { 6 } else { 0 }
        } else {
            11
        })
    .max(0);
    c.label(bx + 1, by + 1, "CPU ", "main_fg", true);
    c.meter(bx + 5, by + 1, meter_width, total, "cpu");
    c.text(
        bx + 5 + meter_width,
        by + 1,
        &format!("{total:>4}"),
        c.style("main_fg")
            .fg(c.t.gradient("cpu", total as f64 / 100.0))
            .bold(),
    );
    c.label(bx + 9 + meter_width, by + 1, "%", "main_fg", true);
    if let Some(temp) = temp {
        c.label(
            bx + bw - 7,
            by + 1,
            &format!("{temp:>4.0}°C"),
            "main_fg",
            false,
        );
    }
    let mut row = 1;
    let mut col = 0;
    let mut cy = by + 2;
    for (i, cpu) in m.system.cpus().iter().enumerate() {
        if col >= columns {
            break;
        }
        let cx = bx + 1 + (bw / columns) * col;
        let cw = if size == 0 { 2 } else { 3 } + i32::from(cores >= 100);
        let label = if cores < 100 {
            format!("C{:<width$}", i, width = cw as usize)
        } else {
            format!("{:<width$}", i, width = cw as usize)
        };
        c.label(cx, cy, &label, "main_fg", false);
        let graphw = 5 * size;
        let extra = if cores < 100 { 1 } else { 0 };
        let gx = cx + cw + extra;
        if graphw > 0 {
            c.line(gx, cy, graphw, "⣀", "inactive_fg");
            if let Some(hist) = m.core_history.get(i) {
                c.graph(
                    rect(gx, cy, graphw, 1),
                    hist,
                    "cpu",
                    a.symbol("cpu"),
                    false,
                    false,
                    100,
                );
            }
        }
        let usage = cpu.cpu_usage().round() as u64;
        let value = format!("{:>width$}", usage, width = if size < 2 { 3 } else { 4 });
        let xx = gx + graphw;
        c.text(
            xx,
            cy,
            &value,
            c.style("main_fg")
                .fg(c.t.gradient("cpu", usage as f64 / 100.0)),
        );
        c.label(xx + value.len() as i32, cy, "%", "main_fg", false);
        if show_temp == 1 && a.show_coretemp {
            c.label(
                xx + value.len() as i32 + 1,
                cy,
                "   n/a",
                "inactive_fg",
                false,
            );
        }
        let end = bx + (bw / columns) * (col + 1);
        c.label(
            if col == columns - 1 { bx + bw - 1 } else { end },
            cy,
            "│",
            "div_line",
            false,
        );
        row += 1;
        cy += 1;
        if row > (cores as f64 / columns as f64).ceil() as i32 || row == bh - 3 {
            col += 1;
            row = 1;
            cy = by + 2;
        }
    }
    let load = sysinfo::System::load_average();
    let pre = if size == 2 && show_temp == 1 {
        "Load AVG:"
    } else if size == 2 || (size == 1 && show_temp == 1) {
        "LAV:"
    } else if size == 1 || show_temp == 1 {
        "L"
    } else {
        ""
    };
    let label = format!(
        "{pre}{}",
        [load.one, load.five, load.fifteen]
            .iter()
            .map(|n| format!(
                "{}{}",
                if size == 2 && show_temp == 1 {
                    "   "
                } else {
                    " "
                },
                if pre.len() < 3 {
                    format!("{n:.0}")
                } else {
                    fit(&format!("{n:.6}"), 4)
                }
            ))
            .collect::<String>()
    );
    c.label(
        bx + (bw / columns) * col.min(columns - 1) + 1,
        by + bh - 2,
        &label,
        "main_fg",
        false,
    );
    if v.paused {
        c.button(
            x + 28,
            if a.cpu_bottom { y + h - 1 } else { y },
            "paused",
            None,
            "cpu_box",
            a.cpu_bottom,
            true,
        );
    }
}
fn cpu_name(brand: &str) -> String {
    let s = brand
        .replace("(R)", "")
        .replace("(TM)", "")
        .replace("CPU", "");
    let s = s.split('@').next().unwrap_or(&s).trim();
    let s = s.strip_prefix("AMD ").unwrap_or(s);
    let s = s.split("with Radeon").next().unwrap_or(s);
    let s = s.split(" -Core").next().unwrap_or(s);
    let mut words: Vec<_> = s.split_whitespace().collect();
    if let Some(i) = words.iter().position(|w| w.ends_with("-Core")) {
        words.truncate(i);
    }
    words.join(" ")
}
fn memory(c: &mut Canvas, r: Rect, app: &Dashboard, m: &Monitor) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.width as i32, r.height as i32);
    let a = c.a;
    c.border(r, "mem", 2, "mem_box", false);
    let show_disks = a.show_disks && app.panels[4];
    let mw = if show_disks {
        let n = ((w - 3) as f64 / 2.0).ceil() as i32;
        n + n % 2
    } else {
        w - 1
    };
    let dw = w - mw - 2;
    let divider = x + mw;
    c.button(
        if show_disks { divider + 2 } else { x + w - 9 },
        y,
        "disks",
        Some('d'),
        "mem_box",
        false,
        show_disks,
    );
    if show_disks {
        c.label(divider, y, "┬", "mem_box", false);
        c.label(divider, y + h - 1, "┴", "mem_box", false);
        for yy in y + 1..y + h - 1 {
            c.label(divider, yy, "│", "div_line", false);
        }
        c.button(x + w - 6, y, "io", Some('i'), "mem_box", false, a.io_mode);
    }
    let has_swap = a.show_swap && m.system.total_swap() > 0;
    let items = if has_swap && !a.swap_disk { 6 } else { 4 };
    let size = if h - if has_swap && !a.swap_disk { 3 } else { 2 } > 2 * items {
        3
    } else if mw > 25 {
        2
    } else {
        1
    };
    let mut meter = (mw - if size > 2 { 7 } else { 17 }).max(0) + if size == 1 { 6 } else { 0 };
    let gh = if a.mem_graphs {
        (((h - if has_swap && !a.swap_disk { 2 } else { 1 })
            - if size == 3 { 2 } else { 1 } * items) as f64
            / items as f64)
            .round()
            .max(1.0) as i32
    } else {
        0
    };
    if gh > 1 {
        meter += 6;
    }
    let total = human(
        m.system.total_memory(),
        false,
        a.base_10_sizes,
        false,
        false,
    );
    c.label(
        x + 2,
        y + 1,
        &format!("Total:{}", pad(&total, (mw - 9).max(0) as usize, true)),
        "title",
        true,
    );
    let mut cy = 1;
    for (name, value) in m.memory_values() {
        if name.starts_with("swap_") && (!has_swap || a.swap_disk) {
            continue;
        }
        if cy > h - 4 {
            break;
        }
        if name == "swap_used" {
            if cy > h - 5 {
                break;
            }
            cy += 1;
            let swap = human(m.system.total_swap(), false, a.base_10_sizes, false, false);
            c.label(
                x + 2,
                y + 1 + cy,
                &format!("Swap:{}", pad(&swap, (mw - 8).max(0) as usize, true)),
                "title",
                true,
            );
            cy += 1;
        }
        let prefix = name.strip_prefix("swap_").unwrap_or(name);
        let title = format!("{}{}", prefix[..1].to_uppercase(), &prefix[1..]);
        let total = if name.starts_with("swap_") {
            m.system.total_swap()
        } else {
            m.system.total_memory()
        };
        let p = percent(value, total);
        let humanized = human(value, false, a.base_10_sizes, false, false);
        let empty = VecDeque::new();
        let history = m.mem_history.get(name).unwrap_or(&empty);
        if size > 2 {
            if gh > 0 {
                c.line(x + 1, y + 1 + cy, mw - 1, "─", "div_line");
                c.label(x, y + 1 + cy, "├", "mem_box", false);
                c.label(
                    divider,
                    y + 1 + cy,
                    "┤",
                    if show_disks { "div_line" } else { "mem_box" },
                    false,
                );
            }
            c.label(
                x + 2,
                y + 1 + cy,
                &format!("{}:", fit(&title, if mw > 21 { 10 } else { 5 })),
                "main_fg",
                false,
            );
            c.label(
                x + mw - 1 - humanized.len() as i32,
                y + 1 + cy,
                &humanized.replace(' ', if gh > 0 { "─" } else { " " }),
                "main_fg",
                false,
            );
            let gx = x + if gh >= 2 { 1 } else { 2 };
            if gh > 0 {
                c.graph(
                    rect(gx, y + 2 + cy, meter, gh),
                    history,
                    prefix,
                    a.symbol("mem"),
                    false,
                    false,
                    100,
                );
            } else {
                c.meter(gx, y + 2 + cy, meter, p, prefix);
            }
            c.label(
                if gh >= 2 { x + 2 } else { gx + meter },
                y + 2 + cy,
                &format!("{p:>3}%"),
                "main_fg",
                false,
            );
            cy += if gh == 0 { 2 } else { gh + 1 };
        } else {
            let label = pad(&title, if size > 1 { 5 } else { 1 }, false);
            c.label(x + 2, y + 1 + cy, &label, "main_fg", false);
            let gx = x + 2 + label.len() as i32 + if gh >= 2 { 0 } else { 1 };
            if gh > 0 {
                c.graph(
                    rect(gx, y + 1 + cy, meter, gh),
                    history,
                    prefix,
                    a.symbol("mem"),
                    false,
                    false,
                    100,
                );
            } else {
                c.meter(gx, y + 1 + cy, meter, p, prefix);
            }
            c.label(
                gx + meter,
                y + 1 + cy,
                &pad(&humanized, if size > 1 { 9 } else { 7 }, true),
                "title",
                false,
            );
            cy += gh.max(1);
        }
    }
    if gh > 0 && cy < h - 2 {
        c.line(x + 1, y + 1 + cy, mw - 1, "─", "div_line");
        c.label(x, y + 1 + cy, "├", "mem_box", false);
        c.label(
            divider,
            y + 1 + cy,
            "┤",
            if show_disks { "div_line" } else { "mem_box" },
            false,
        );
    }
    if !show_disks {
        return;
    }
    let big = dw >= 25;
    let meter = (w - mw - 23).max(-14) + if !big { 14 } else { 0 };
    let mut cy = 0;
    let mut disks: Vec<_> = m.disks.iter().collect();
    disks.sort_by_key(|d| d.mount_point());
    if a.io_mode {
        let count = disks.len().max(1) as i32;
        let graph_h = ((h - 2 - count * 2) / count).max(if a.io_graph_combined { 1 } else { 2 });
        for disk in disks {
            if cy > h - 3 {
                break;
            }
            let name = disk
                .mount_point()
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "root".into());
            let label = human(disk.total_space(), !big, a.base_10_sizes, false, false);
            c.line(divider + 1, y + 1 + cy, dw, "─", "div_line");
            c.label(divider, y + 1 + cy, "├", "div_line", false);
            c.label(x + w - 1, y + 1 + cy, "┤", "mem_box", false);
            c.label(
                divider + 2,
                y + 1 + cy,
                &fit(&name, (dw - 8).max(0) as usize),
                "title",
                true,
            );
            c.label(
                divider + dw - label.len() as i32,
                y + 1 + cy,
                &label.replace(' ', "─"),
                "title",
                true,
            );
            cy += 1;
            let empty = crate::system::Interface::default();
            let key = disk.name().to_string_lossy();
            let io = m.disk_io.get(key.as_ref()).unwrap_or(&empty);
            let max = a
                .io_graph_speeds
                .split_whitespace()
                .filter_map(|s| s.rsplit_once(':'))
                .find(|(path, _)| *path == disk.mount_point().to_string_lossy())
                .and_then(|(_, n)| n.parse::<u64>().ok())
                .filter(|n| *n > 0 && *n < 1_000_000)
                .unwrap_or(100)
                * (1 << 20);
            if let Some(activity) = m.disk_activity.get(key.as_ref())
                && cy <= h - 3
            {
                c.label(divider + 1, y + 1 + cy, " IO% ", "main_fg", false);
                c.line(divider + 6, y + 1 + cy, dw - 6, "⣀", "inactive_fg");
                c.graph(
                    rect(divider + 6, y + 1 + cy, dw - 6, 1),
                    activity,
                    "available",
                    a.symbol("mem"),
                    false,
                    false,
                    100,
                );
                cy += 1;
            }
            if a.io_graph_combined {
                let history = io
                    .rx_history
                    .iter()
                    .zip(&io.tx_history)
                    .map(|(r, w)| r.saturating_add(*w))
                    .collect();
                c.graph(
                    rect(divider + 1, y + 1 + cy, dw, graph_h.min(h - 2 - cy)),
                    &history,
                    "available",
                    a.symbol("mem"),
                    false,
                    true,
                    max,
                );
                c.label(
                    divider + 1,
                    y + 1 + cy,
                    &format!(
                        "RW {}",
                        human(
                            io.rx.saturating_add(io.tx),
                            true,
                            a.base_10_sizes,
                            false,
                            false
                        )
                    ),
                    "main_fg",
                    false,
                );
            } else {
                let up = (graph_h as f64 / 2.0).ceil() as i32;
                let down = graph_h - up;
                c.graph(
                    rect(divider + 1, y + 1 + cy, dw, up.min(h - 2 - cy)),
                    &io.rx_history,
                    "available",
                    a.symbol("mem"),
                    false,
                    true,
                    max,
                );
                c.graph(
                    rect(divider + 1, y + 1 + cy + up, dw, down.min(h - 2 - cy - up)),
                    &io.tx_history,
                    "used",
                    a.symbol("mem"),
                    true,
                    true,
                    max,
                );
                c.label(
                    divider + 1,
                    y + 1 + cy,
                    &format!("R {}", human(io.rx, true, a.base_10_sizes, false, false)),
                    "main_fg",
                    false,
                );
                c.label(
                    divider + 1,
                    y + cy + graph_h,
                    &format!("W {}", human(io.tx, true, a.base_10_sizes, false, false)),
                    "main_fg",
                    false,
                );
            }
            cy += graph_h;
        }
        return;
    }
    let count = disks.len() + usize::from(has_swap && a.swap_disk);
    let free_rows = count * 3 + if a.show_io_stat { disks.len() } else { 0 } <= (h - 1) as usize;
    for (name, total, used, available, io) in disks
        .iter()
        .map(|d| {
            let mount = d.mount_point();
            let name = if mount == std::path::Path::new("/") {
                String::from("root")
            } else {
                mount
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            };
            let usage = d.usage();
            (
                name,
                d.total_space(),
                d.total_space().saturating_sub(d.available_space()),
                d.available_space(),
                Some((
                    ((usage.read_bytes + usage.written_bytes) as f64 / m.sample_seconds) as u64,
                    d.name().to_string_lossy().into_owned(),
                    usage.read_bytes > 0,
                    usage.written_bytes > 0,
                )),
            )
        })
        .chain(if has_swap && a.swap_disk {
            Some((
                "swap".into(),
                m.system.total_swap(),
                m.system.used_swap(),
                m.system.total_swap().saturating_sub(m.system.used_swap()),
                None,
            ))
        } else {
            None
        })
    {
        if cy > h - 3 {
            break;
        }
        let yy = y + 1 + cy;
        let total_text = human(total, !big, a.base_10_sizes, false, false);
        c.line(divider + 1, yy, dw, "─", "div_line");
        c.label(divider, yy, "├", "div_line", false);
        c.label(x + w - 1, yy, "┤", "mem_box", false);
        c.label(
            divider + 2,
            yy,
            &fit(&name, (dw - 8).max(0) as usize),
            "title",
            true,
        );
        c.label(
            divider + dw - total_text.len() as i32,
            yy,
            &total_text.replace(' ', "─"),
            "title",
            true,
        );
        if big
            && let Some((speed, _, read, write)) = &io
            && *speed > 0
        {
            let label = format!(
                "{}{}{}",
                if *write { "▼" } else { "" },
                if *read { "▲" } else { "" },
                human(*speed, true, a.base_10_sizes, false, false)
            );
            c.label(
                divider + 1 + (dw as f64 / 2.0).round() as i32
                    - (label.width() as f64 / 2.0).round() as i32,
                yy,
                &label,
                "main_fg",
                false,
            );
        }
        cy += 1;
        let activity = io
            .as_ref()
            .and_then(|(_, device, _, _)| m.disk_activity.get(device));
        if a.show_io_stat && activity.is_some() && cy <= h - 3 {
            c.label(
                divider + 1,
                y + 1 + cy,
                if big { " IO% " } else { " IO " },
                "main_fg",
                false,
            );
            c.line(divider + 6, y + 1 + cy, dw - 6, "⣀", "inactive_fg");
            if let Some(history) = activity {
                c.graph(
                    rect(divider + 6, y + 1 + cy, dw - 6, 1),
                    history,
                    "available",
                    a.symbol("mem"),
                    false,
                    false,
                    100,
                );
            }
            cy += 1;
        }
        for (title, value, prefix) in [("Used", used, "used"), ("Free", available, "free")] {
            if title == "Free" && !free_rows {
                continue;
            }
            if cy > h - 3 {
                break;
            }
            let p = percent(value, total);
            let label = if big {
                format!(" {title}:{p:>3}% ")
            } else {
                format!("{} ", &title[..1])
            };
            c.label(divider + 1, y + 1 + cy, &label, "main_fg", false);
            let gx = divider + 1 + label.len() as i32;
            c.meter(gx, y + 1 + cy, meter, p, prefix);
            let value = human(value, !big, a.base_10_sizes, false, false);
            c.label(
                gx + meter,
                y + 1 + cy,
                &pad(&value, if big { 9 } else { 5 }, true),
                "main_fg",
                false,
            );
            cy += 1;
        }
        if count * 4 + if a.show_io_stat { disks.len() } else { 0 } <= (h - 1) as usize {
            cy += 1;
        }
    }
    if cy < h - 2 {
        c.line(divider + 1, y + 1 + cy, dw, "─", "div_line");
        c.label(divider, y + 1 + cy, "├", "div_line", false);
        c.label(x + w - 1, y + 1 + cy, "┤", "mem_box", false);
    }
}
/// Traffic a machine sends itself says nothing about its network.
fn loopback(name: &str) -> bool {
    name.strip_prefix("lo")
        .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
}
fn network(c: &mut Canvas, r: Rect, m: &Monitor, v: &mut View) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.width as i32, r.height as i32);
    let a = c.a;
    c.border(r, "net", 3, "net_box", false);
    if !m.networks.is_empty() && !m.networks.contains_key(&v.net_iface) {
        v.net_iface = if m.networks.contains_key(&a.net_iface) {
            a.net_iface.clone()
        } else {
            m.networks
                .iter()
                .filter(|(n, _)| !loopback(n))
                .max_by_key(|(_, n)| n.total_received().saturating_add(n.total_transmitted()))
                .or_else(|| m.networks.iter().next())
                .map(|(n, _)| n.clone())
                .unwrap_or_default()
        };
    }
    let name = fit(&v.net_iface, 15);
    let n = name.width() as i32;
    c.button(
        x + w - n - 9,
        y,
        &format!("<b {name} n>"),
        None,
        "net_box",
        false,
        true,
    );
    c.label(x + w - n - 8, y, "<b ", "hi_fg", true);
    c.label(x + w - 5, y, " n>", "hi_fg", true);
    c.button(
        x + w - n - 15,
        y,
        "zero",
        Some('z'),
        "net_box",
        false,
        false,
    );
    if w - n - 20 > 6 {
        c.button(
            x + w - n - 21,
            y,
            "auto",
            Some('a'),
            "net_box",
            false,
            v.net_auto.unwrap_or(a.net_auto),
        );
    }
    if w - n - 20 > 13 {
        c.button(
            x + w - n - 27,
            y,
            "sync",
            Some('y'),
            "net_box",
            false,
            v.net_sync.unwrap_or(a.net_sync),
        );
    }
    let bw = if w > 45 { 27 } else { 19 };
    let bh = if h > 10 { 9 } else { h - 2 };
    let bx = x + w - bw - 1;
    let by = y + (h - 2) / 2 - bh / 2 + 1;
    c.border(
        rect(bx, by, bw, bh),
        if a.swap_upload_download {
            "upload"
        } else {
            "download"
        },
        0,
        "div_line",
        false,
    );
    c.button(
        bx + 2,
        by + bh - 1,
        if a.swap_upload_download {
            "download"
        } else {
            "upload"
        },
        None,
        "div_line",
        true,
        true,
    );
    let empty = crate::system::Interface::default();
    let data = m.interfaces.get(&v.net_iface).unwrap_or(&empty);
    let totals = m
        .networks
        .get(&v.net_iface)
        .map(|n| (n.total_received(), n.total_transmitted()))
        .unwrap_or_default();
    let auto = v.net_auto.unwrap_or(a.net_auto);
    let sync = v.net_sync.unwrap_or(a.net_sync);
    let mut maxima = [
        if auto {
            data.rx_history
                .iter()
                .copied()
                .max()
                .unwrap_or(0)
                .max(10 << 10)
        } else {
            a.net_download * (1 << 20) / 8
        },
        if auto {
            data.tx_history
                .iter()
                .copied()
                .max()
                .unwrap_or(0)
                .max(10 << 10)
        } else {
            a.net_upload * (1 << 20) / 8
        },
    ];
    if sync {
        maxima = [maxima[0].max(maxima[1]); 2];
    }
    let top_h = (h - 2) / 2;
    let bottom_h = h - 2 - top_h;
    for (i, prefix, speed, peak, total, history) in [
        (
            0,
            "download",
            data.rx,
            data.top_rx,
            totals.0.saturating_sub(v.net_zero.0),
            &data.rx_history,
        ),
        (
            1,
            "upload",
            data.tx,
            data.top_tx,
            totals.1.saturating_sub(v.net_zero.1),
            &data.tx_history,
        ),
    ] {
        let top = (i == 0) != a.swap_upload_download;
        let gh = if top { top_h } else { bottom_h };
        let gy = if top { y + 1 } else { y + 1 + top_h };
        c.graph(
            rect(x + 1, gy, w - bw - 2, gh),
            history,
            prefix,
            a.symbol("net"),
            !top,
            true,
            maxima[i],
        );
        c.label(
            x + 1,
            if top { y + 1 } else { y + h - 2 },
            &human(maxima[i], true, a.base_10_sizes, false, false),
            "graph_text",
            false,
        );
        let symbol = if i == 0 { "▼" } else { "▲" };
        let sy = if top { by + 1 } else { by + bh - bh / 2 };
        let speed_text = human(speed, false, a.base_10_sizes, false, true);
        let bits = human(speed, false, a.base_10_sizes, true, true);
        c.label(
            bx + 1,
            sy,
            &format!(
                "{symbol} {}{}",
                pad(&speed_text, 10, false),
                if bw >= 20 {
                    pad(&format!("({bits})"), 13, true)
                } else {
                    String::new()
                }
            ),
            "main_fg",
            false,
        );
        if bh >= 8 {
            let peak = human(peak, false, a.base_10_sizes, true, true);
            c.label(
                bx + 1,
                sy + 1,
                &format!(
                    "{symbol} Top: {})",
                    pad(&format!("({peak}"), if bw >= 20 { 17 } else { 9 }, true)
                ),
                "main_fg",
                false,
            );
        }
        if bh >= 6 {
            c.label(
                bx + 1,
                sy + 1 + i32::from(bh >= 8),
                &format!(
                    "{symbol} Total: {}",
                    pad(
                        &human(total, false, a.base_10_sizes, false, false),
                        if bw >= 20 { 16 } else { 8 },
                        true
                    )
                ),
                "main_fg",
                false,
            );
        }
    }
}
fn processes(c: &mut Canvas, r: Rect, m: &Monitor, v: &mut View) {
    let (x, y, w, h) = (r.x as i32, r.y as i32, r.width as i32, r.height as i32);
    let a = c.a;
    c.border(r, "proc", 4, "proc_box", false);
    let filter = v.filter.to_lowercase();
    let mut list: Vec<_> = m
        .processes()
        .filter(|p| {
            filter.is_empty()
                || p.name().to_string_lossy().to_lowercase().contains(&filter)
                || p.pid().to_string().contains(&filter)
        })
        .collect();
    let percore = v.per_core.unwrap_or(a.proc_per_core);
    let divide = if percore {
        1.0
    } else {
        m.system.cpus().len().max(1) as f32
    };
    let average = |pid: sysinfo::Pid| {
        m.proc_history
            .get(&pid)
            .map(|h| h.iter().sum::<u64>() as f64 / h.len().max(1) as f64)
            .unwrap_or(0.0)
    };
    list.sort_by(|p, q| {
        let order = match v.sort {
            0 => average(q.pid()).total_cmp(&average(p.pid())),
            1 => q.cpu_usage().total_cmp(&p.cpu_usage()),
            2 => q.memory().cmp(&p.memory()),
            3 => p.pid().cmp(&q.pid()),
            4 => p.name().cmp(q.name()),
            5 => p.cmd().cmp(q.cmd()),
            6 => threads(q).cmp(&threads(p)),
            _ => p.user_id().cmp(&q.user_id()),
        }
        .then_with(|| p.pid().cmp(&q.pid()));
        if v.reverse { order.reverse() } else { order }
    });
    let tree = v.tree.unwrap_or(a.proc_tree);
    let mut depths = std::collections::HashMap::new();
    if tree {
        let all: std::collections::HashSet<_> = list.iter().map(|p| p.pid()).collect();
        let mut children: std::collections::HashMap<Option<sysinfo::Pid>, Vec<_>> =
            std::collections::HashMap::new();
        for p in &list {
            children
                .entry(p.parent().filter(|id| all.contains(id) && *id != p.pid()))
                .or_default()
                .push(*p);
        }
        let mut stack: Vec<_> = children
            .get(&None)
            .into_iter()
            .flatten()
            .rev()
            .map(|p| (*p, 0))
            .collect();
        let mut ordered = Vec::new();
        let mut seen = std::collections::HashSet::new();
        while let Some((p, depth)) = stack.pop() {
            if !seen.insert(p.pid()) {
                continue;
            }
            depths.insert(p.pid(), depth);
            ordered.push(p);
            if let Some(kids) = children.get(&Some(p.pid())) {
                for child in kids.iter().rev() {
                    stack.push((*child, (depth + 1).min(20)));
                }
            }
        }
        for p in &list {
            if seen.insert(p.pid()) {
                ordered.push(*p);
            }
        }
        list = ordered;
    }
    let sorting = [
        "cpu lazy",
        "cpu direct",
        "memory",
        "pid",
        "name",
        "command",
        "threads",
        "user",
    ][v.sort % 8];
    let sortpos = x + w - sorting.len() as i32 - 8;
    let filterlabel = if v.editing {
        format!("f {} ↵", fit(&v.filter, (w - 66).max(6) as usize))
    } else if !v.filter.is_empty() {
        format!("f {} del", fit(&v.filter, (w - 66).max(6) as usize))
    } else {
        "filter".into()
    };
    c.button(
        x + 9,
        y,
        &filterlabel,
        Some('f'),
        "proc_box",
        false,
        !v.filter.is_empty(),
    );
    if w > 55 + sorting.len() as i32 {
        c.button(
            sortpos - 25,
            y,
            "per-core",
            Some('c'),
            "proc_box",
            false,
            percore,
        );
    }
    if w > 45 + sorting.len() as i32 {
        c.button(
            sortpos - 15,
            y,
            "reverse",
            Some('r'),
            "proc_box",
            false,
            v.reverse,
        );
    }
    if w > 35 + sorting.len() as i32 {
        c.button(sortpos - 6, y, "tree", Some('e'), "proc_box", false, tree);
    }
    c.button(
        sortpos,
        y,
        &format!("< {sorting} >"),
        Some('<'),
        "proc_box",
        false,
        true,
    );
    c.label(sortpos + 1, y, "< ", "hi_fg", true);
    c.label(sortpos + sorting.len() as i32 + 3, y, " >", "hi_fg", true);
    let bottom = y + h - 1;
    let mut bx = x + 1;
    for (label, key, on) in [
        ("↑ select ↓", '↓', true),
        ("info ↵", '↵', true),
        ("terminate", 't', w > 60),
        ("kill", 'k', w > 55),
        ("signals", 's', true),
    ] {
        if !on {
            continue;
        }
        c.button(
            bx,
            bottom,
            label,
            Some(key),
            "proc_box",
            true,
            v.selected > 0 || key == '↓',
        );
        if v.selected == 0 && key != '↓' {
            c.label(bx + 1, bottom, label, "inactive_fg", true);
        }
        bx += label.width() as i32 + 2;
    }
    c.label(
        x + 2,
        bottom,
        "↑",
        if v.selected == 0 {
            "inactive_fg"
        } else {
            "hi_fg"
        },
        true,
    );
    let user_size = if w < 75 { 5 } else { 10 };
    let thread_size = if w < 75 { -1 } else { 4 };
    let prog_size = if w > 70 {
        16
    } else if w > 55 {
        8
    } else {
        w - user_size - thread_size - 33
    };
    let mut cmd_size = if w > 55 {
        w - prog_size - user_size - thread_size - 33
    } else {
        -1
    };
    let mut tree_size = w - user_size - thread_size - 23;
    if !a.proc_cpu_graphs {
        cmd_size += 5;
        tree_size += 5;
    }
    let mut head = if tree {
        format!("{} ", pad("Tree:", tree_size.max(0) as usize, false))
    } else {
        format!(
            "{} {} {} ",
            pad("Pid:", 8, true),
            pad("Program:", prog_size.max(0) as usize, false),
            if cmd_size > 0 {
                pad("Command:", cmd_size as usize, false)
            } else {
                String::new()
            }
        )
    };
    if thread_size > 0 {
        head.truncate(head.len().saturating_sub(4));
        head.push_str("Threads: ");
    }
    head.push_str(&format!(
        "{} {} {}",
        pad("User:", user_size as usize, false),
        pad(if a.proc_mem_bytes { "MemB" } else { "Mem%" }, 5, true),
        pad("Cpu%", if a.proc_cpu_graphs { 10 } else { 5 }, true)
    ));
    c.label(x + 1, y + 1, &head, "title", true);
    let visible = (h - 3).max(0) as usize;
    v.selected = v.selected.min(list.len());
    if v.selected > 0 {
        if v.selected <= v.process_offset {
            v.process_offset = v.selected - 1;
        }
        if v.selected > v.process_offset + visible {
            v.process_offset = v.selected - visible;
        }
    }
    v.process_offset = v.process_offset.min(list.len().saturating_sub(visible));
    v.selected_pid = if v.selected > 0 {
        list.get(v.selected - 1).map(|p| p.pid())
    } else {
        None
    };
    for (row, p) in list.iter().skip(v.process_offset).take(visible).enumerate() {
        let yy = y + 2 + row as i32;
        let selected = v.selected > 0 && v.selected == row + v.process_offset + 1;
        let cpu = p.cpu_usage() / divide;
        let text_color = if a.proc_gradient {
            mix(
                c.t.color("main_fg"),
                c.t.color("inactive_fg"),
                row as f64 / visible.max(1) as f64,
            )
        } else {
            c.t.color("main_fg")
        };
        let base = if selected {
            c.style("selected_fg").bg(c.t.color("selected_bg")).bold()
        } else {
            c.style("main_fg").fg(text_color)
        };
        let theme = c.t;
        let metric_color = |value: f64| {
            if !a.proc_colors {
                return text_color;
            }
            if a.proc_gradient {
                let level = (value.round().clamp(0.0, 100.0) + 100.0)
                    - row as f64 * 100.0 / visible.max(1) as f64;
                if level < 100.0 {
                    mix(
                        theme.color("inactive_fg"),
                        theme.color("process_start"),
                        level / 100.0,
                    )
                } else {
                    theme.gradient("process", (level - 100.0) / 100.0)
                }
            } else {
                theme.gradient("process", value / 100.0)
            }
        };
        c.text(x + 1, yy, &" ".repeat((w - 2) as usize), base);
        let user = p
            .user_id()
            .and_then(|id| m.users.iter().find(|u| u.id() == id))
            .map(|u| u.name())
            .unwrap_or("?");
        let user = if user.width() > user_size as usize {
            format!("{}+", fit(user, user_size as usize - 1))
        } else {
            user.into()
        };
        let command = p
            .cmd()
            .iter()
            .map(|s| s.to_string_lossy())
            .collect::<Vec<_>>()
            .join(" ");
        let name = p.name().to_string_lossy();
        let prefix = if tree {
            let depth = depths.get(&p.pid()).copied().unwrap_or(0);
            let tree_name = format!(
                "{}{} {} {}",
                if depth == 0 {
                    String::new()
                } else {
                    format!("{}└─ ", "  ".repeat(depth - 1))
                },
                p.pid(),
                name,
                command
            );
            format!("{} ", pad(&tree_name, tree_size.max(0) as usize, false))
        } else {
            format!(
                "{} {} {}",
                pad(&p.pid().to_string(), 8, true),
                pad(&name, prog_size.max(0) as usize, false),
                if cmd_size > 0 {
                    format!("{} ", pad(&command, cmd_size as usize, false))
                } else {
                    String::new()
                }
            )
        };
        c.text(x + 1, yy, &prefix, base);
        if !tree && !selected {
            c.text(
                x + 10,
                yy,
                &pad(&name, prog_size.max(0) as usize, false),
                base.fg(metric_color(cpu as f64)),
            );
        }
        let mut xx = x + 1 + prefix.width() as i32;
        if thread_size > 0 {
            let n = threads(p);
            c.text(
                xx,
                yy,
                &format!("{n:>4} "),
                if selected {
                    base
                } else {
                    base.fg(metric_color(n as f64 / 3.0))
                },
            );
            xx += 5;
        }
        c.text(
            xx,
            yy,
            &format!("{} ", pad(&user, user_size as usize, false)),
            base,
        );
        xx += user_size + 1;
        let mem = if a.proc_mem_bytes {
            human(p.memory(), true, a.base_10_sizes, false, false)
        } else {
            format!(
                "{}%",
                fit(
                    &format!(
                        "{:.1}",
                        p.memory() as f64 / m.system.total_memory().max(1) as f64 * 100.0
                    ),
                    3
                )
                .trim_end_matches('.')
            )
        };
        let proc_color = metric_color(cpu as f64);
        let colored = if selected { base } else { base.fg(proc_color) };
        c.text(
            xx,
            yy,
            &format!("{} ", pad(&mem, 5, true)),
            if selected {
                base
            } else {
                base.fg(metric_color(
                    p.memory() as f64 / m.system.total_memory().max(1) as f64 * 100.0,
                ))
            },
        );
        xx += 6;
        if a.proc_cpu_graphs {
            c.text(
                xx,
                yy,
                "⣀⣀⣀⣀⣀",
                if selected {
                    base
                } else {
                    base.fg(c.t.color("inactive_fg"))
                },
            );
            if let Some(hist) = m.proc_history.get(&p.pid()) {
                let history = hist
                    .iter()
                    .map(|n| {
                        let n = (*n as f32 / divide).round() as u64;
                        if n > 0 && n < 5 { 5 } else { n }
                    })
                    .collect();
                c.graph(
                    rect(xx, yy, 5, 1),
                    &history,
                    "process",
                    a.symbol("proc"),
                    false,
                    false,
                    100,
                );
            }
            xx += 5;
        }
        let cpu_text = if cpu < 10.0 {
            format!("{cpu:.1}")
        } else {
            format!("{cpu:.0}")
        };
        c.text(xx, yy, &format!(" {:>4}  ", cpu_text), colored);
    }
    if list.len() > visible && h > 4 {
        c.label(x + w - 2, y + 1, "↑", "main_fg", true);
        c.label(x + w - 2, y + h - 2, "↓", "main_fg", true);
        let scroll = ((v.process_offset as f64 * visible as f64
            / list.len().saturating_sub(visible).max(1) as f64)
            .round() as i32)
            .clamp(0, h - 5);
        c.label(x + w - 2, y + 2 + scroll, "█", "main_fg", false);
    }
    let loc = format!("{}/{}", v.selected.max(v.process_offset), list.len());
    let start = x + w - 3 - 9.max(loc.len() as i32);
    c.line(
        start,
        bottom,
        (9 - loc.len() as i32).max(0),
        "─",
        "proc_box",
    );
    c.button(
        start + (9 - loc.len() as i32).max(0),
        bottom,
        &loc,
        None,
        "proc_box",
        true,
        true,
    );
}
pub(crate) fn mix(a: Color, b: Color, t: f64) -> Color {
    match (a, b) {
        (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
            let lerp = |a: u8, b: u8| (a as f64 + (b as f64 - a as f64) * t.clamp(0.0, 1.0)) as u8;
            Color::Rgb(lerp(ar, br), lerp(ag, bg), lerp(ab, bb))
        }
        _ => a,
    }
}
fn gpu(c: &mut Canvas, r: Rect, m: &Monitor) {
    c.border(r, "gpu0", 5, "cpu_box", false);
    let Some(g) = m.gpus.first() else {
        return;
    };
    let x = r.x as i32;
    let y = r.y as i32;
    let w = r.width as i32;
    let bw = (w / 2).clamp(30, 65).min(w - 2);
    let bx = x + w - bw - 1;
    let bh = (r.height as i32 - 2).min(7);
    let by = y + 1;
    c.border(
        rect(bx, by, bw, bh),
        &fit(&g.name, (bw - 5).max(0) as usize),
        0,
        "div_line",
        false,
    );
    let usage = g.usage.unwrap_or(0);
    c.label(bx + 1, by + 1, "GPU ", "main_fg", true);
    c.meter(bx + 5, by + 1, bw - 11, usage, "cpu");
    c.label(
        bx + bw - 6,
        by + 1,
        &format!("{usage:>3}%"),
        "main_fg",
        true,
    );
    if bh > 3 {
        c.label(
            bx + 1,
            by + 2,
            &format!(
                "VRAM {} / {}",
                g.used
                    .map(|n| human(n, false, c.a.base_10_sizes, false, false))
                    .unwrap_or_else(|| "n/a".into()),
                g.total
                    .map(|n| human(n, false, c.a.base_10_sizes, false, false))
                    .unwrap_or_else(|| "n/a".into())
            ),
            "main_fg",
            false,
        );
    }
    if bh > 4 {
        c.label(
            bx + 1,
            by + 3,
            &format!(
                "{}  {}",
                g.temperature.map(|t| format!("{t}°C")).unwrap_or_default(),
                g.watts.map(|p| format!("{p:.0}W")).unwrap_or_default()
            ),
            "main_fg",
            false,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::Store;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn matches_captured_btop_chrome_cells() {
        // Button positions depend on the interface name, so use the captured host's "lo".
        let mut monitor = Monitor::new();
        monitor.networks = sysinfo::Networks::new();
        for source in [
            include_str!("../tests/fixtures/btop-default-120x40.json"),
            include_str!("../tests/fixtures/btop-dracula-80x24.json"),
            include_str!("../tests/fixtures/btop-nord-160x50-reversed.json"),
        ] {
            let fixture: serde_json::Value = serde_json::from_str(source).unwrap();
            let mut app = Dashboard::new()
                .theme(fixture["theme"].as_str().unwrap())
                .unwrap();
            app.interval = std::time::Duration::from_secs(1);
            app.appearance.clock_format.clear();
            app.appearance.check_temp = false;
            app.appearance.show_cpu_freq = false;
            app.appearance.cpu_bottom = fixture["cpu_bottom"].as_bool().unwrap();
            app.appearance.proc_left = fixture["proc_left"].as_bool().unwrap();
            app.appearance.mem_below_net = fixture["mem_below_net"].as_bool().unwrap();
            app.appearance.rounded_corners = fixture["rounded_corners"].as_bool().unwrap();
            let mut terminal = Terminal::new(TestBackend::new(
                fixture["width"].as_u64().unwrap() as u16,
                fixture["height"].as_u64().unwrap() as u16,
            ))
            .unwrap();
            terminal
                .draw(|f| {
                    let mut view = View {
                        net_iface: "lo".into(),
                        ..View::default()
                    };
                    crate::ui::draw(f, &app, &monitor, &Store::default(), &mut view)
                })
                .unwrap();
            for expected in fixture["cells"].as_array().unwrap() {
                let x = expected["x"].as_u64().unwrap() as u16;
                let y = expected["y"].as_u64().unwrap() as u16;
                let actual = &terminal.backend().buffer()[(x, y)];
                let color = |color: Color| match color {
                    Color::Rgb(r, g, b) => format!("{r:02x}{g:02x}{b:02x}"),
                    Color::Reset => "default".into(),
                    other => format!("{other:?}"),
                };
                let context = format!("{} {x},{y}", fixture["theme"]);
                assert_eq!(
                    actual.symbol(),
                    expected["text"].as_str().unwrap(),
                    "{context} glyph"
                );
                assert_eq!(
                    color(actual.fg),
                    expected["fg"].as_str().unwrap(),
                    "{context} fg"
                );
                assert_eq!(
                    color(actual.bg),
                    expected["bg"].as_str().unwrap(),
                    "{context} bg"
                );
                assert_eq!(
                    actual.modifier.contains(Modifier::BOLD),
                    expected["bold"].as_bool().unwrap(),
                    "{context} bold"
                );
            }
        }
    }
    #[test]
    fn btop_graph_symbols_quantization_and_inversion() {
        assert_eq!(graph_cell(0, 25, 1, 0, false, false, 100, "braille"), '⢀');
        assert_eq!(graph_cell(50, 75, 1, 0, false, false, 100, "braille"), '⣴');
        assert_eq!(graph_cell(50, 75, 1, 0, true, false, 100, "braille"), '⠻');
        assert_eq!(graph_cell(50, 75, 1, 0, false, false, 100, "block"), '▟');
        assert_eq!(graph_cell(0, 0, 2, 1, false, true, 100, "braille"), '⣀');
        assert_eq!(
            graph_cell(100, 100, 2, 0, false, false, 100, "braille"),
            '⣿'
        );
        assert_eq!(
            graph_cell(1000, 1000, 2, 0, false, false, 1000, "braille"),
            '⣿'
        );
    }
    #[test]
    fn meters_use_individually_colored_squares() {
        let mut buffer = Buffer::empty(Rect::new(0, 0, 10, 1));
        let theme = Theme::default();
        let appearance = Appearance::default();
        let mut c = Canvas {
            buf: &mut buffer,
            clip: Rect::new(0, 0, 10, 1),
            t: &theme,
            a: &appearance,
        };
        c.meter(0, 0, 10, 50, "cpu");
        assert_eq!(buffer[(4, 0)].symbol(), "■");
        assert_eq!(buffer[(4, 0)].fg, theme.gradient("cpu", 0.5));
        assert_eq!(buffer[(5, 0)].fg, theme.color("meter_bg"));
        assert_eq!(human(1536, false, false, false, false), "1.50 KiB");
        assert_eq!(human(1536, true, false, false, false), "1.5K");
    }
    #[test]
    fn appearance_variants_fit_their_bounds() {
        let monitor = Monitor::new();
        let mut app = Dashboard::new();
        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        for symbol in ["braille", "block", "tty"] {
            for mask in 0..64 {
                app.appearance.graph_symbol = symbol.into();
                app.appearance.mem_graphs = mask & 1 != 0;
                app.appearance.cpu_single_graph = mask & 2 != 0;
                app.appearance.cpu_invert_lower = mask & 4 != 0;
                app.appearance.io_mode = mask & 8 != 0;
                app.appearance.io_graph_combined = mask & 16 != 0;
                app.appearance.proc_tree = mask & 32 != 0;
                terminal
                    .draw(|f| {
                        crate::ui::draw(f, &app, &monitor, &Store::default(), &mut View::default())
                    })
                    .unwrap();
            }
        }
    }
}
