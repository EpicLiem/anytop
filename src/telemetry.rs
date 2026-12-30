//! Application telemetry panels, drawn with the same primitives as the system boxes.
use crate::{
    Dashboard,
    data::{Content, Level, Store},
    renderer::{Canvas, fit, mix, pad},
    runtime::View,
};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Color, Modifier},
};
use std::collections::VecDeque;
use unicode_width::UnicodeWidthStr;

/// Status panels are pinned above the others, so paging skips them.
pub(crate) fn pageable(store: &Store) -> usize {
    store
        .panels
        .values()
        .filter(|c| !matches!(c, Content::Status { .. }))
        .count()
}
/// Rows for telemetry below the system boxes: what its panels need, up to the point where
/// the boxes stop being readable. If its panels would not fit, only the CPU and GPU boxes stay.
pub(crate) fn share(store: &Store, area: Rect, panels: &mut [bool; 6], gpus: bool) -> u16 {
    let total = area.height;
    let [cpu, mem, net, proc, disks, gpu] = *panels;
    let top = 8 * (u16::from(cpu) + u16::from(gpu && gpus));
    let lower = mem || net || proc || disks;
    if top == 0 && !lower {
        return total;
    }
    let mut floor = top + if lower { 8 } else { 0 };
    // A dashboard with very many panels pages anyway, so it does not evict the boxes.
    let least = needed(store, area.width, false).min(32);
    if top > 0 && lower && total < floor + least {
        *panels = [cpu, false, false, false, false, gpu];
        floor = top;
    }
    let base = (total as f64 * 0.35).round() as u16;
    needed(store, area.width, true)
        .min(total.saturating_sub(floor))
        .max(base)
}
/// Rows that show every panel, in full or at its smallest useful height.
fn needed(store: &Store, width: u16, full: bool) -> u16 {
    let mut rows = 0;
    let mut sizes = Vec::new();
    for content in store.panels.values() {
        if let Content::Status {
            message,
            current,
            total,
            fields,
            ..
        } = content
        {
            rows += status_rows(message, *current, *total, fields, width);
        } else {
            sizes.push(size(content));
        }
    }
    if !sizes.is_empty() {
        let tall = Rect::new(0, 0, width, u16::MAX);
        let mut packed = split(sizes.len(), columns(tall, sizes.len()));
        if full {
            packed = widen(&packed, &sizes, width).unwrap_or(packed);
        }
        rows += packed
            .into_iter()
            .map(|row| {
                sizes[row]
                    .iter()
                    .map(|s| if full { s.1 } else { s.0 })
                    .max()
                    .unwrap_or(0)
            })
            .sum::<u16>();
    }
    rows
}
/// Rows a status needs to show everything it holds.
fn status_rows(
    message: &str,
    current: u64,
    total: u64,
    fields: &[(String, String)],
    width: u16,
) -> u16 {
    let width = width.saturating_sub(4);
    let bands = if fields.is_empty() {
        0
    } else {
        field_grid(fields, width).1
    };
    let bar = u16::from(current > 0 || total > 0);
    (2 + headline(message, width).len() as u16 + bar + bands * 2).max(3)
}
fn columns(area: Rect, panels: usize) -> usize {
    (area.width as usize / 45).clamp(1, 4).min(panels)
}
/// Panels per row, in order; earlier rows hold fewer, wider ones.
fn split(shown: usize, columns: usize) -> Vec<std::ops::Range<usize>> {
    let rows = shown.div_ceil(columns);
    let mut start = 0;
    (0..rows)
        .map(|row| {
            let n = shown / rows + usize::from(row >= rows - shown % rows);
            start += n;
            start - n..start
        })
        .collect()
}
/// The same panels with the first table on a row of its own, if sharing one would clip it.
fn widen(
    rows: &[std::ops::Range<usize>],
    sizes: &[Size],
    width: u16,
) -> Option<Vec<std::ops::Range<usize>>> {
    let (first, shown) = (rows.first()?.len(), rows.last()?.end);
    if first < 2 || sizes[0].4 <= width / first as u16 {
        return None;
    }
    let most = rows.iter().map(|r| r.len()).max()?;
    let rest = split(shown - 1, most).into_iter();
    Some(
        std::iter::once(0..1)
            .chain(rest.map(|r| r.start + 1..r.end + 1))
            .collect(),
    )
}
/// Leading digits order panels ("02 Workers") and are not part of the visible name.
fn display_name(id: &str) -> &str {
    let rest = id.trim_start_matches(|c: char| c.is_ascii_digit());
    let name = rest.trim_start_matches([' ', '.', '·', '-', '_']);
    if rest.len() == id.len() || rest.len() == name.len() || name.is_empty() {
        id
    } else {
        name
    }
}
fn duration(seconds: f64) -> String {
    let s = seconds.max(0.0).round() as u64;
    match s {
        0..60 => format!("{s}s"),
        60..3600 => format!("{}m {:02}s", s / 60, s % 60),
        3600..86400 => format!("{}h {:02}m", s / 3600, s % 3600 / 60),
        _ => format!("{}d {:02}h", s / 86400, s % 86400 / 3600),
    }
}
fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
fn number(value: f64) -> String {
    let abs = value.abs();
    if abs != 0.0 && !(0.001..1e12).contains(&abs) {
        return format!("{value:.2e}");
    }
    let decimals = match abs {
        a if a >= 1000.0 => 0,
        a if a >= 100.0 => 1,
        a if a >= 10.0 => 2,
        a if a >= 1.0 => 3,
        _ => 4,
    };
    let text = format!("{abs:.decimals$}");
    let (whole, fraction) = text.split_once('.').unwrap_or((&text, ""));
    let fraction = fraction.trim_end_matches('0');
    format!(
        "{}{}{}{fraction}",
        if value < 0.0 { "-" } else { "" },
        whole.parse().map(grouped).unwrap_or_else(|_| whole.into()),
        if fraction.is_empty() { "" } else { "." },
    )
}
fn numeric(cell: &str) -> bool {
    let cell = cell.trim();
    cell.is_empty()
        || cell == "—"
        || (cell.contains(|c: char| c.is_ascii_digit())
            && cell
                .chars()
                .all(|c| c.is_ascii_digit() || ",.+-%/".contains(c)))
}
/// Value of a bar cell and whether it is a percentage.
fn amount(cell: &str) -> Option<(f64, bool)> {
    let cell = cell.trim();
    let number = cell.trim_end_matches('%').replace(',', "");
    let value = number.parse::<f64>().ok().filter(|v| v.is_finite())?;
    Some((value, cell.ends_with('%')))
}
/// Severity of a cell that is exactly a well-known state word.
fn state_word(cell: &str) -> Option<Level> {
    Some(match cell.trim().to_lowercase().as_str() {
        "ok" | "pass" | "passed" | "done" | "complete" | "completed" | "success" | "succeeded"
        | "healthy" => Level::Ok,
        "running" | "active" | "in progress" => Level::Info,
        "warning" | "stale" | "slow" | "retrying" | "degraded" | "blocked" => Level::Warn,
        "fail" | "failed" | "error" | "crashed" | "rejected" | "killed" | "timeout" | "stopped" => {
            Level::Error
        }
        _ => return None,
    })
}
/// Greedy word wrap; words longer than a line are clipped when drawn.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match lines.last_mut() {
            Some(line) if line.width() + 1 + word.width() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines
}
/// Wrapped status message, at most two lines, with an ellipsis when cut.
fn headline(message: &str, width: u16) -> Vec<String> {
    let mut lines = wrap(message, width as usize);
    if lines.len() > 2 {
        let rest = lines.split_off(1).join(" ");
        lines.push(fit(&rest, (width as usize).saturating_sub(1)) + "…");
    }
    lines
}
fn ratio(current: u64, total: u64) -> f64 {
    if total == 0 {
        0.0
    } else {
        (current as f64 / total as f64).clamp(0.0, 1.0)
    }
}

impl Canvas<'_> {
    fn colored(&mut self, x: i32, y: i32, text: &str, color: Color, bold: bool) {
        let style = self.style("main_fg").fg(color);
        self.text(
            x,
            y,
            text,
            if bold {
                style.add_modifier(Modifier::BOLD)
            } else {
                style
            },
        );
    }
    fn dim(&self) -> Color {
        mix(self.t.color("main_fg"), self.t.color("inactive_fg"), 0.4)
    }
    fn level(&self, level: Level) -> Color {
        match level {
            Level::Info => self.t.color("title"),
            Level::Ok => self.t.gradient("cpu", 0.0),
            Level::Warn => self.t.gradient("cpu", 0.5),
            Level::Error => self.t.gradient("cpu", 1.0),
        }
    }
    /// Notched label whose last cell sits at `right`.
    fn tag(&mut self, right: i32, y: i32, text: &str, box_color: &str, color: Color, bottom: bool) {
        let x = right - text.width() as i32 - 1;
        self.label(x, y, if bottom { "┘" } else { "┐" }, box_color, false);
        self.colored(x + 1, y, text, color, !bottom);
        self.label(right, y, if bottom { "└" } else { "┌" }, box_color, false);
    }
    fn progress(&mut self, x: i32, y: i32, width: i32, current: u64, total: u64, unit: &str) {
        let unit = if unit.is_empty() {
            String::new()
        } else {
            format!(" {unit}")
        };
        if total == 0 {
            self.label(x, y, &format!("{}{unit}", grouped(current)), "title", true);
            return;
        }
        let r = ratio(current, total);
        // Floor, so an unfinished run never reads as 100%.
        let percent = format!("{:.1}%", (r * 1000.0).floor() / 10.0);
        let count = format!("{} / {}{unit}", grouped(current), grouped(total));
        let mut text = percent.width() + 2 + count.width();
        let show_count = width >= text as i32 + 12;
        if !show_count {
            text = percent.width();
        }
        let meter = width - text as i32 - 2;
        self.meter(x, y, meter, (r * 100.0) as u64, "task_free");
        let at = x + meter.max(0) + 2;
        self.label(at, y, &percent, "title", true);
        if show_count {
            let color = self.dim();
            self.colored(at + percent.width() as i32 + 2, y, &count, color, false);
        }
    }
}

struct Status<'a> {
    state: &'a str,
    message: &'a str,
    level: Level,
    current: u64,
    total: u64,
    unit: &'a str,
    fields: &'a [(String, String)],
}
/// Columns and rows of label/value pairs that fit at this width.
fn field_grid(fields: &[(String, String)], width: u16) -> (usize, u16) {
    let widest = fields
        .iter()
        .map(|(k, v)| k.width().max(v.width()))
        .max()
        .unwrap_or(0)
        .min(28);
    let columns = (width as usize / (widest + 3)).clamp(1, fields.len().max(1));
    (columns, fields.len().div_ceil(columns) as u16)
}
fn status(c: &mut Canvas, r: Rect, name: &str, s: &Status) {
    c.border(r, name, 0, "cpu_box", false);
    let color = c.level(s.level);
    let right = r.right() as i32 - 3;
    let state = fit(
        &format!("● {}", s.state),
        (r.width as usize).saturating_sub(name.width() + 10),
    );
    c.tag(right, r.y as i32, &state, "cpu_box", color, false);
    let (x, mut y, w) = (r.x as i32 + 2, r.y as i32 + 1, r.width.saturating_sub(4));
    let bottom = r.bottom() as i32 - 1;
    if y >= bottom {
        return;
    }
    for line in headline(s.message, w) {
        if y >= bottom {
            return;
        }
        c.label(x, y, &line, "title", true);
        y += 1;
    }
    if y < bottom && (s.current > 0 || s.total > 0) {
        c.progress(x, y, w as i32, s.current, s.total, s.unit);
        y += 1;
    }
    if s.fields.is_empty() {
        return;
    }
    let (columns, _) = field_grid(s.fields, w);
    let cell = w as usize / columns;
    let dim = c.dim();
    for band in s.fields.chunks(columns) {
        if y + 1 >= bottom {
            break;
        }
        for (i, (label, value)) in band.iter().enumerate() {
            let xx = x + (i * cell) as i32;
            c.label(xx, y, &fit(value, cell.saturating_sub(1)), "title", true);
            c.colored(xx, y + 1, &fit(label, cell.saturating_sub(1)), dim, false);
        }
        y += 2;
    }
}

pub(crate) fn draw(f: &mut Frame, area: Rect, app: &Dashboard, store: &Store, v: &mut View) {
    let mut c = Canvas {
        buf: f.buffer_mut(),
        clip: area,
        t: &app.theme,
        a: &app.appearance,
    };
    let mut rest = area;
    let mut title = Some(app.title.as_str()).filter(|t| *t != "anytop");
    for (id, content) in &store.panels {
        let Content::Status {
            state,
            message,
            level,
            current,
            total,
            unit,
            fields,
        } = content
        else {
            continue;
        };
        // Keep at least half of the region for the remaining panels, if there are any.
        let limit = if pageable(store) == 0 {
            rest.height
        } else {
            (area.height / 2).max(3).min(rest.height)
        };
        let wanted = status_rows(message, *current, *total, fields, area.width);
        // A value needs its label below it, so rows are only given up in pairs.
        let excess = wanted.saturating_sub(limit).div_ceil(2) * 2;
        let h = wanted.saturating_sub(excess).max(3).min(limit);
        if h < 3 {
            break;
        }
        c.clip = Rect::new(rest.x, rest.y, rest.width, h);
        let clip = c.clip;
        status(
            &mut c,
            clip,
            title.take().unwrap_or(display_name(id)),
            &Status {
                state,
                message,
                level: *level,
                current: *current,
                total: *total,
                unit,
                fields,
            },
        );
        rest.y += h;
        rest.height -= h;
    }
    let panels: Vec<_> = store
        .panels
        .iter()
        .filter(|(_, c)| !matches!(c, Content::Status { .. }))
        .collect();
    if panels.is_empty() || rest.height < 3 {
        return;
    }
    v.custom %= panels.len();
    let order: Vec<_> = (0..panels.len())
        .map(|slot| (v.custom + slot) % panels.len())
        .collect();
    let sizes: Vec<_> = order.iter().map(|i| size(panels[*i].1)).collect();
    let cells = arrange(rest, &sizes);
    let count = cells.len();
    for (slot, r) in cells.into_iter().enumerate() {
        let index = order[slot];
        let (id, content) = panels[index];
        c.clip = r;
        let color = ["mem_box", "net_box", "proc_box"][index % 3];
        let name = match title.filter(|_| slot == 0) {
            Some(title) => format!("{title} · {}", display_name(id)),
            None => display_name(id).to_owned(),
        };
        c.border(r, &name, 0, color, false);
        if slot == 0 && count < panels.len() {
            let hint = format!("[ ] panel {}/{}", index + 1, panels.len());
            let x = r.x as i32 + 3 + hint.width() as i32;
            let dim = c.dim();
            c.tag(x, r.bottom() as i32 - 1, &hint, color, dim, true);
        }
        let mut other = 0;
        let offset = if slot == 0 {
            &mut v.custom_offset
        } else {
            &mut other
        };
        panel(&mut c, r, content, offset, color);
    }
}
/// Smallest useful height, height that shows everything, whether more helps, and
/// whether it holds bars that need width. Last, the width that shows a whole table, or 0.
type Size = (u16, u16, bool, bool, u16);
fn size(content: &Content) -> Size {
    match content {
        Content::Status { .. } => (3, 3, false, false, 0),
        Content::Metric { .. } => (7, 10, true, false, 0),
        Content::Progress { .. } => (5, 6, false, false, 0),
        Content::Log(lines) => (5, (lines.len() as u16 + 2).clamp(5, 10), true, false, 0),
        Content::Table {
            columns,
            rows,
            meters,
            ..
        } => {
            let full = rows.len().min(200) as u16 + 3;
            let gaps = 2 * columns.len().saturating_sub(1) + 4;
            let width = gaps + natural_widths(columns, rows, meters).iter().sum::<usize>();
            let width = width.min(u16::MAX as usize) as u16;
            (full.min(8), full, false, !meters.is_empty(), width)
        }
    }
}
/// Pack as many panels as fit into rows, in order. Earlier rows hold fewer, wider
/// panels. Rows end where their content does unless a graph or log can use the space.
fn arrange(area: Rect, sizes: &[Size]) -> Vec<Rect> {
    let columns = columns(area, sizes.len());
    let split = |shown| split(shown, columns);
    let tallest = |row: &std::ops::Range<usize>, full: bool| {
        let sizes = sizes[row.clone()].iter();
        sizes.map(|s| if full { s.1 } else { s.0 }).max().unwrap()
    };
    let mut rows = (columns..=sizes.len())
        .rev()
        .map(split)
        .find(|rows| rows.iter().map(|r| tallest(r, false)).sum::<u16>() <= area.height)
        .unwrap_or_else(|| split(columns));
    if let Some(mut wide) = widen(&rows, sizes, area.width) {
        let fits = |rows: &[std::ops::Range<usize>]| {
            rows.iter().map(|r| tallest(r, false)).sum::<u16>() <= area.height
        };
        // If a whole row makes it readable, later panels can wait behind [ and ].
        while !fits(&wide) && wide.len() > 2 && sizes[0].4 <= area.width {
            wide.pop();
        }
        if fits(&wide) {
            rows = wide;
        }
    }
    // Beside a tall graph a short table is mostly empty box, so it goes above at full width.
    let lead = sizes.iter().take_while(|s| !s.2).count();
    if rows.len() == 1 && (1..columns).contains(&lead) {
        let (above, below) = (0..lead, lead..columns);
        let height = tallest(&above, true);
        if height * 2 < area.height && height + tallest(&below, true) <= area.height {
            rows = vec![above, below];
        }
    }
    let mut heights: Vec<_> = rows.iter().map(|r| tallest(r, false)).collect();
    let mut spare = area.height.saturating_sub(heights.iter().sum());
    if rows.len() == 1 {
        heights[0] = heights[0].min(area.height);
    }
    // First show everything, top row first, then let graphs and logs grow evenly.
    for (height, row) in heights.iter_mut().zip(&rows) {
        let more = (tallest(row, true).saturating_sub(*height)).min(spare);
        *height += more;
        spare -= more;
    }
    let flexible: Vec<_> = (0..rows.len())
        .filter(|i| sizes[rows[*i].clone()].iter().any(|s| s.2))
        .collect();
    for (n, i) in flexible.iter().enumerate() {
        let share = spare / (flexible.len() - n) as u16;
        heights[*i] += share;
        spare -= share;
    }
    let mut cells = Vec::new();
    let mut y = area.y;
    for (row, height) in rows.iter().zip(heights) {
        let n = row.len();
        // Bars need room beside their labels, so those tables get a wider share.
        let weights: Vec<usize> = (row.clone())
            .map(|i| if sizes[i].3 { 3 } else { 2 })
            .collect();
        let all: usize = weights.iter().sum();
        for slot in 0..n {
            let before: usize = weights[..slot].iter().sum();
            let left = area.width as usize * before / all;
            let right = area.width as usize * (before + weights[slot]) / all;
            let width = (right - left) as u16;
            cells.push(Rect::new(area.x + left as u16, y, width, height));
        }
        y += height;
    }
    cells
}
fn panel(c: &mut Canvas, r: Rect, content: &Content, offset: &mut usize, color: &str) {
    let inner = Rect::new(
        r.x + 2,
        r.y + 1,
        r.width.saturating_sub(4),
        r.height.saturating_sub(2),
    );
    if inner.is_empty() {
        return;
    }
    c.clip = inner;
    let (x, y, w) = (inner.x as i32, inner.y as i32, inner.width as i32);
    let dim = c.dim();
    match content {
        Content::Status { .. } => {}
        Content::Metric {
            value,
            unit,
            history,
        } => {
            let min = history.iter().copied().fold(f64::INFINITY, f64::min);
            let max = history.iter().copied().fold(f64::NEG_INFINITY, f64::max);
            let value = number(*value);
            c.label(x, y, &value, "title", true);
            let used = value.width() as i32 + 1;
            c.colored(x + used, y, unit, dim, false);
            let range = format!("{} – {}", number(min), number(max));
            let at = x + w - range.width() as i32;
            if at > x + used + unit.width() as i32 + 1 {
                c.colored(at, y, &range, dim, false);
            }
            let area = Rect::new(inner.x, inner.y + 1, inner.width, inner.height - 1);
            let symbol = c.a.graph_symbol.clone();
            let slots = inner.width as usize * if symbol == "tty" { 1 } else { 2 };
            // Scaled to 5–100 so the minimum stays visible; a flat series sits midway,
            // unless it is all zeros.
            let data: VecDeque<_> = condense(history, slots)
                .into_iter()
                .map(|v| {
                    if max > min {
                        5 + ((v / 2.0 - min / 2.0) / (max / 2.0 - min / 2.0) * 95.0) as u64
                    } else if max == 0.0 {
                        5
                    } else {
                        50
                    }
                })
                .collect();
            c.graph(area, &data, "task_cached", &symbol, false, true, 100);
        }
        Content::Progress {
            current,
            total,
            message,
            started,
            initial,
        } => {
            c.progress(x, y, w, *current, *total, "");
            let elapsed = started.elapsed().as_secs_f64();
            let speed = current.saturating_sub(*initial) as f64 / elapsed.max(0.001);
            let mut line = format!("{}/s", number(speed));
            if speed > 0.0 && *total > *current {
                line += &format!("   ETA {}", duration((*total - *current) as f64 / speed));
            }
            line += &format!("   elapsed {}", duration(elapsed));
            c.colored(x, y + 1, &line, dim, false);
            for (i, line) in wrap(message, w as usize).iter().enumerate() {
                c.label(x, y + 2 + i as i32, line, "main_fg", false);
            }
        }
        Content::Log(lines) => {
            let h = inner.height as usize;
            *offset = (*offset).min(lines.len().saturating_sub(h));
            let start = lines.len().saturating_sub(h).saturating_sub(*offset);
            for (i, line) in lines.iter().skip(start).take(h).enumerate() {
                let newest = start + i + 1 == lines.len();
                let key = if newest { "title" } else { "main_fg" };
                c.label(x, y + i as i32, line, key, false);
            }
        }
        Content::Table {
            columns,
            rows,
            meters,
        } => {
            let h = inner.height.saturating_sub(1) as usize;
            *offset = (*offset).min(rows.len().saturating_sub(h));
            table(c, inner, columns, rows, meters, *offset);
            if rows.len() > h && h > 0 {
                c.clip = r;
                let text = format!("{}–{}/{}", *offset + 1, *offset + h, rows.len());
                let right = r.right() as i32 - 3;
                c.tag(right, r.bottom() as i32 - 1, &text, color, dim, true);
            }
        }
    }
}
/// The whole history in at most `slots` points, so the drawing covers the printed range.
/// Each point averages its neighbors.
fn condense(history: &VecDeque<f64>, slots: usize) -> Vec<f64> {
    let n = history.len();
    if n <= slots || slots == 0 {
        return history.iter().copied().collect();
    }
    (0..slots)
        .map(|i| {
            let (from, to) = (i * n / slots, (i + 1) * n / slots);
            let count = (to - from) as f64;
            history.range(from..to).map(|v| v / count).sum()
        })
        .collect()
}
/// What each column needs to show every cell; bars get a few cells beside their label.
fn natural_widths(columns: &[String], rows: &[Vec<String>], meters: &[usize]) -> Vec<usize> {
    let widths = columns.iter().enumerate().map(|(i, name)| {
        let cells = rows.iter().map(|r| r[i].width()).max().unwrap_or(0);
        let extra = if meters.contains(&i) { 7 } else { 0 };
        (cells + extra).max(name.width())
    });
    widths.collect()
}
fn column_widths(
    columns: &[String],
    rows: &[Vec<String>],
    meters: &[usize],
    right: &[bool],
    available: usize,
) -> Vec<usize> {
    let mut widths = natural_widths(columns, rows, meters);
    let budget = available.saturating_sub(2 * columns.len().saturating_sub(1));
    // Meters give way first, then text, then numbers: a clipped number is misleading.
    for pass in 0..3 {
        while widths.iter().sum::<usize>() > budget {
            let floor = [10, 6, 1][pass];
            let Some(i) = (0..widths.len())
                .filter(|i| match pass {
                    0 => meters.contains(i),
                    1 => !right[*i],
                    _ => true,
                })
                .filter(|i| widths[*i] > floor)
                .max_by_key(|i| widths[*i])
            else {
                break;
            };
            widths[i] -= 1;
        }
    }
    let spare = budget.saturating_sub(widths.iter().sum());
    let meters: Vec<_> = (0..widths.len()).filter(|i| meters.contains(i)).collect();
    if meters.is_empty() {
        // Numbers move to the right edge; a table of plain text stays packed left.
        if right.iter().any(|r| *r)
            && let Some(first) = widths.first_mut()
        {
            *first += spare;
        }
    } else {
        for i in &meters {
            widths[*i] += spare / meters.len();
        }
    }
    widths
}
fn table(
    c: &mut Canvas,
    r: Rect,
    columns: &[String],
    rows: &[Vec<String>],
    meters: &[usize],
    offset: usize,
) {
    let right: Vec<_> = (0..columns.len())
        .map(|i| {
            rows.iter().all(|r| numeric(&r[i]))
                && rows
                    .iter()
                    .any(|r| r[i].contains(|c: char| c.is_ascii_digit()))
        })
        .collect();
    let widths = column_widths(columns, rows, meters, &right, r.width as usize);
    let (mut x, y) = (r.x as i32, r.y as i32);
    let dim = c.dim();
    for (i, width) in widths.iter().enumerate() {
        let meter = meters.contains(&i);
        let largest = rows
            .iter()
            .filter_map(|r| amount(&r[i]))
            .filter(|(_, percent)| !percent)
            .fold(0.0, |top: f64, (value, _)| top.max(value));
        let header = pad(&columns[i], *width, right[i] && !meter);
        c.label(x, y, &header, "title", true);
        for (n, row) in rows
            .iter()
            .skip(offset)
            .take(r.height.saturating_sub(1) as usize)
            .enumerate()
        {
            let (cell, yy) = (&row[i], y + 1 + n as i32);
            if meter && let Some((value, is_percent)) = amount(cell) {
                let percent = match is_percent {
                    true => value,
                    false if largest > 0.0 => value / largest * 100.0,
                    false => 0.0,
                };
                let text = cell.width().max(6);
                let bar = width.saturating_sub(text + 1);
                // Anything above zero fills at least one cell.
                let least = if percent > 0.0 {
                    100_usize.div_ceil(bar.max(1))
                } else {
                    0
                };
                let percent = (percent.clamp(0.0, 100.0) as u64).max(least as u64);
                c.meter(x, yy, bar as i32, percent, "task_free");
                let text = pad(cell, text.min(*width), true);
                c.label(x + (width - text.width()) as i32, yy, &text, "title", false);
            } else {
                // The first text column names the row; other text is secondary.
                let color = if let Some(level) = state_word(cell) {
                    c.level(level)
                } else if right[i] || Some(i) == right.iter().position(|r| !r) {
                    c.t.color("main_fg")
                } else {
                    dim
                };
                c.colored(x, yy, &pad(cell, *width, right[i]), color, false);
            }
        }
        x += *width as i32 + 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Update, system::Monitor, ui};
    use ratatui::{Terminal, backend::TestBackend};

    fn render(store: &Store, view: &mut View, w: u16, h: u16) -> String {
        let mut app = Dashboard::new().title("Run");
        app.panels = [false; 6];
        let monitor = Monitor::new();
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| ui::draw(f, &app, &monitor, store, view))
            .unwrap();
        let buffer = terminal.backend().buffer();
        (0..h)
            .map(|y| (0..w).map(|x| buffer[(x, y)].symbol()).collect::<String>() + "\n")
            .collect()
    }
    fn json(store: &mut Store, line: &str) {
        store
            .apply(serde_json::from_str::<Update>(line).unwrap())
            .unwrap();
    }

    #[test]
    fn status_is_pinned_and_skipped_by_paging() {
        let mut store = Store::default();
        json(
            &mut store,
            r#"{"type":"status","id":"01 Job","state":"RUNNING","level":"ok","current":1999,"total":2000,"unit":"steps","fields":[["ETA","5m"]]}"#,
        );
        for id in ["02 a", "03 b"] {
            json(
                &mut store,
                &format!(r#"{{"type":"log","id":"{id}","message":"hello"}}"#),
            );
        }
        assert_eq!(pageable(&store), 2);
        let mut view = View {
            custom: 1,
            ..View::default()
        };
        let text = render(&store, &mut view, 60, 20);
        let first = text.lines().next().unwrap();
        assert!(first.contains("Run") && first.contains("● RUNNING"));
        assert!(text.contains("99.9%") && text.contains("1,999 / 2,000 steps"));
        assert!(text.contains("┐b┌") && !text.contains("03 b"), "{text}");
        assert!(text.contains("┐a┌") && !text.contains("[ ]"), "{text}");
        let text = render(&store, &mut view, 60, 12);
        assert!(text.contains("[ ] panel 2/2") && !text.contains("┐a┌"));
    }
    #[test]
    fn panels_pack_into_rows_sized_to_their_content() {
        let area = Rect::new(0, 5, 160, 43);
        let table = |rows: u16| (rows.min(5) + 3, rows + 3, false, false, 40);
        // Three short tables: one row, no taller than the longest.
        let cells = arrange(area, &[table(4), table(9), table(2)]);
        assert_eq!(cells.iter().map(|r| r.height).max(), Some(12));
        // Five panels: two wide ones lead, and the graph takes the spare height.
        let graph = (7, 10, true, false, 0);
        let cells = arrange(area, &[table(4), table(4), graph, table(2), table(2)]);
        assert_eq!((cells[0].width, cells[2].width), (80, 53));
        assert_eq!((cells[0].height, cells[2].height), (7, 36));
        assert!(cells.iter().all(|r| r.bottom() <= area.bottom()));
        // A table with bars takes a wider share of its row.
        let low = Rect::new(0, 5, 160, 16);
        let cells = arrange(low, &[(5, 7, false, true, 40), graph, graph]);
        assert_eq!((cells[0].width, cells[1].width), (68, 46));
        // A short table goes above a graph that would stretch far below it.
        let cells = arrange(area, &[table(4), graph]);
        assert_eq!((cells[0].width, cells[0].height), (160, 7));
        assert_eq!((cells[1].width, cells[1].height), (160, 36));
        // A first table that sharing would clip gets a row of its own, when there is room.
        let wide = (7, 7, false, false, 120);
        let cells = arrange(area, &[wide, table(4), table(4)]);
        assert_eq!((cells[0].width, cells[1].width), (160, 80));
        let cells = arrange(Rect::new(0, 0, 160, 10), &[wide, table(4), table(4)]);
        assert_eq!((cells.len(), cells[0].width), (3, 53));
        // Otherwise it leaves later panels for [ and ].
        let cells = arrange(Rect::new(0, 0, 160, 15), &[wide, table(4), graph, graph]);
        assert_eq!((cells.len(), cells[0].width), (2, 160));
        // Too short for a second row: later panels wait behind [ and ].
        let short = Rect::new(0, 0, 100, 9);
        assert_eq!(arrange(short, &[table(20), graph, graph]).len(), 2);
    }
    #[test]
    fn history_is_condensed_to_the_width() {
        let history: VecDeque<f64> = (0..240).map(f64::from).collect();
        let points = condense(&history, 80);
        assert_eq!((points.len(), points[0], points[79]), (80, 1.0, 238.0));
        assert_eq!(condense(&history, 500).len(), 240);
        assert_eq!(condense(&history, 0).len(), 240);
    }
    #[test]
    fn telemetry_gets_the_rows_it_needs() {
        let mut store = Store::default();
        json(
            &mut store,
            r#"{"type":"status","id":"s","state":"A","message":"b","current":1,"fields":[["k","v"]]}"#,
        );
        for id in 0..6 {
            json(
                &mut store,
                &format!(r#"{{"type":"metric","id":"{id}","value":1}}"#),
            );
        }
        let all = [true; 6];
        let mut panels = all;
        // A six-row header and two rows of graphs.
        let rows = |w, h, p: &mut _| share(&store, Rect::new(0, 0, w, h), p, false);
        assert_eq!(rows(160, 60, &mut panels), 26);
        assert_eq!(rows(160, 40, &mut panels), 24);
        assert_eq!(panels, all);
        // The graphs would not fit under every box: only the CPU box stays.
        assert_eq!(rows(100, 32, &mut panels), 24);
        assert_eq!(panels, [true, false, false, false, false, true]);
        assert_eq!(rows(100, 32, &mut [false; 6]), 32);
    }
    #[test]
    fn bare_status_is_still_drawn() {
        let mut store = Store::default();
        json(
            &mut store,
            r#"{"type":"status","id":"s","state":"NO DATA"}"#,
        );
        json(&mut store, r#"{"type":"log","id":"l","message":"oops"}"#);
        let text = render(&store, &mut View::default(), 60, 20);
        assert!(
            text.contains("● NO DATA") && text.contains("oops"),
            "{text}"
        );
    }
    #[test]
    fn status_message_wraps_and_number_bars_scale() {
        let mut store = Store::default();
        json(
            &mut store,
            r#"{"type":"status","id":"s","state":"WAITING","message":"The new prompt exposes 27 facts, down from 31, and still needs an independent check before anyone relies on it for real documents."}"#,
        );
        json(
            &mut store,
            r#"{"type":"table","id":"t","columns":["Prompt","Exposed"],"rows":[["Old","1,000"],["New","500"]],"meters":[1]}"#,
        );
        let text = render(&store, &mut View::default(), 60, 20);
        assert!(text.contains("The new prompt exposes 27 facts"), "{text}");
        assert!(text.lines().nth(2).unwrap().contains('…'), "{text}");
        assert_eq!(amount("1,000"), Some((1000.0, false)));
        assert_eq!(amount("42%"), Some((42.0, true)));
        assert_eq!(state_word("Failed"), Some(Level::Error));
        assert_eq!(state_word("not failed"), None);
    }
    #[test]
    fn tables_align_numbers_draw_meters_and_scroll() {
        let mut store = Store::default();
        let rows: Vec<_> = (0..30)
            .map(|i| format!(r#"["w{i}","{i}","50%"]"#))
            .collect();
        json(
            &mut store,
            &format!(
                r#"{{"type":"table","id":"t","columns":["Name","Jobs","Done"],"meters":[2],"rows":[{}]}}"#,
                rows.join(",")
            ),
        );
        let mut view = View {
            custom_offset: 99,
            ..View::default()
        };
        let text = render(&store, &mut view, 60, 12);
        assert!(text.contains("w29") && text.contains("■"));
        assert!(text.contains("22–30/30"), "{text}");
    }
    #[test]
    fn every_content_fits_any_size() {
        let mut store = Store::default();
        for line in [
            r#"{"type":"status","id":"s","state":"a very long state description indeed","fields":[["k","v"],["長い","値値値"]]}"#,
            r#"{"type":"metric","id":"m","value":-1e300}"#,
            r#"{"type":"metric","id":"m","value":1e300}"#,
            r#"{"type":"progress","id":"p","current":3,"total":0,"message":"one two three four"}"#,
            r#"{"type":"table","id":"t","columns":["A","B","C"],"meters":[1,2],"rows":[["x","n/a","250%"]]}"#,
            r#"{"type":"table","id":"u","columns":["A"],"rows":[]}"#,
        ] {
            json(&mut store, line);
        }
        for (w, h) in [(36, 12), (45, 13), (90, 14), (200, 60)] {
            for custom in 0..5 {
                let mut view = View {
                    custom,
                    ..View::default()
                };
                render(&store, &mut view, w, h);
            }
        }
    }
    #[test]
    fn formatting() {
        assert_eq!(display_name("02 Workers"), "Workers");
        assert_eq!(display_name("7zip"), "7zip");
        assert_eq!(display_name("2026"), "2026");
        assert_eq!(number(14.330), "14.33");
        assert_eq!(number(-1234567.0), "-1,234,567");
        assert_eq!(number(0.0003), "3.00e-4");
        assert_eq!(number(0.0), "0");
        assert_eq!(duration(3661.0), "1h 01m");
        assert!(numeric("20,000/20,000") && !numeric("GTO-3x") && !numeric("a"));
    }
}
