use crate::{Dashboard, Theme, data::Store, runtime::View, system::Monitor};
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap},
};

fn block<'a>(title: impl Into<Line<'a>>, theme: &Theme, color: &str) -> Block<'a> {
    Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(theme.color(color)))
        .title_style(Style::default().fg(theme.color("title")).bold())
        .title(title)
}
pub(crate) fn draw(f: &mut Frame, app: &Dashboard, m: &Monitor, store: &Store, v: &mut View) {
    let t = &app.theme;
    f.render_widget(
        Block::default().style(Style::default().fg(t.color("main_fg")).bg(
            if app.appearance.theme_background {
                t.color("main_bg")
            } else {
                Color::Reset
            },
        )),
        f.area(),
    );
    if f.area().width < 36 || f.area().height < 12 {
        f.render_widget(
            Paragraph::new("Terminal too small. Resize to at least 36 × 12.\nq quit"),
            f.area(),
        );
        return;
    }
    let mut panels = app.panels;
    let body = if store.panels.is_empty() {
        f.area()
    } else {
        let all = f.area();
        let h = crate::telemetry::share(store, all, &mut panels, !m.gpus.is_empty());
        let area = Rect::new(0, all.height - h, all.width, h);
        crate::telemetry::draw(f, area, app, store, v);
        Rect::new(0, 0, all.width, all.height - h)
    };
    crate::renderer::draw(f, body, app, panels, m, v);
    if !app.panels.iter().any(|p| *p) && store.panels.is_empty() {
        f.render_widget(
            Paragraph::new("No panels. Press 1–4 or send telemetry."),
            body,
        );
    }
    if v.details
        && let Some(p) = v.selected_pid.and_then(|pid| m.system.process(pid))
    {
        let text = format!(
            "PID: {}    {}\nStatus: {:?}\nCPU: {:.1}%    Memory: {}\nUser: {}\n\n{}\n\nEnter / Esc to close",
            p.pid(),
            p.name().to_string_lossy(),
            p.status(),
            p.cpu_usage(),
            crate::system::bytes(p.memory()),
            p.user_id().map(|id| id.to_string()).unwrap_or_default(),
            p.cmd()
                .iter()
                .map(|s| s.to_string_lossy())
                .collect::<Vec<_>>()
                .join(" ")
        );
        overlay(f, "process info", &text, t);
    }
    if let Some(signal) = v.signal {
        overlay(
            f,
            "send signal",
            &format!(
                "Selected PID: {}\n\n{}\n\n←/→ choose   Enter confirm   Esc cancel",
                v.selected_pid.map(|p| p.to_string()).unwrap_or_default(),
                [
                    "SIGTERM · terminate",
                    "SIGKILL · kill",
                    "SIGSTOP · pause",
                    "SIGCONT · resume"
                ][signal]
            ),
            t,
        );
    }
    if !v.status.is_empty() {
        let area = Rect::new(0, f.area().height - 1, f.area().width, 1);
        f.render_widget(
            Paragraph::new(format!("{} · Esc dismiss", v.status))
                .style(Style::default().fg(t.color("title")).bg(t.color("main_bg"))),
            area,
        );
    }
    crate::menu::draw(f, app, v);
}
fn overlay(f: &mut Frame, title: &str, text: &str, t: &Theme) {
    let w = f.area().width.min(76);
    let h = f.area().height.min(23);
    let area = Rect::new((f.area().width - w) / 2, (f.area().height - h) / 2, w, h);
    f.render_widget(Clear, area);
    f.render_widget(
        Paragraph::new(text)
            .block(block(title, t, "hi_fg"))
            .style(
                Style::default()
                    .fg(t.color("main_fg"))
                    .bg(t.color("main_bg")),
            )
            .wrap(Wrap { trim: false }),
        area,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};
    #[test]
    fn renders_all_themes_and_sizes_without_panicking() {
        let mut app = Dashboard::new();
        let monitor = Monitor::new();
        let mut store = Store::default();
        store
            .apply(crate::Update::Metric {
                id: "loss".into(),
                value: -2.0,
                unit: "".into(),
            })
            .unwrap();
        for name in Theme::names() {
            app.theme = Theme::load(name).unwrap();
            for (w, h) in [(1, 1), (35, 10), (36, 12), (80, 24), (120, 40), (200, 60)] {
                let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
                terminal
                    .draw(|f| draw(f, &app, &monitor, &store, &mut View::default()))
                    .unwrap();
            }
        }
    }
    #[test]
    fn every_panel_combination_and_custom_type_renders() {
        let mut app = Dashboard::new();
        let monitor = Monitor::new();
        let mut store = Store::default();
        for update in [
            crate::Update::Progress {
                id: "job".into(),
                current: 5,
                total: 0,
                message: "working".into(),
            },
            crate::Update::Log {
                id: "log".into(),
                message: "hello".into(),
            },
            crate::Update::Table {
                id: "table".into(),
                columns: vec!["A".into()],
                rows: vec![vec!["B".into()]],
                meters: vec![],
            },
        ] {
            store.apply(update).unwrap();
        }
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        for mask in 0..64 {
            app.panels = std::array::from_fn(|i| mask & (1 << i) != 0);
            for custom in 0..3 {
                let mut v = View {
                    custom,
                    ..View::default()
                };
                terminal
                    .draw(|f| draw(f, &app, &monitor, &store, &mut v))
                    .unwrap();
            }
        }
    }
}
