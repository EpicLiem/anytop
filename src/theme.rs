use ratatui::style::Color;
use std::{collections::HashMap, io, path::Path};
include!(concat!(env!("OUT_DIR"), "/themes.rs"));

#[derive(Clone, Debug)]
pub struct Theme {
    pub name: String,
    pub colors: HashMap<String, Color>,
}
impl Default for Theme {
    fn default() -> Self {
        Self::parse("default", include_str!("../themes/default.theme"))
            .expect("valid default theme")
    }
}
impl Theme {
    pub fn names() -> Vec<&'static str> {
        BUNDLED.iter().map(|(name, _)| *name).collect()
    }
    pub fn load(name: &str) -> io::Result<Self> {
        let name = if name == "Default" { "default" } else { name };
        let name = name
            .strip_suffix(".theme")
            .filter(|n| BUNDLED.iter().any(|(name, _)| name == n))
            .unwrap_or(name);
        if let Some((name, source)) = BUNDLED.iter().find(|(n, _)| *n == name) {
            return Self::parse(name, source);
        }
        let path = Path::new(name);
        Self::parse(
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("custom"),
            &std::fs::read_to_string(path)?,
        )
    }
    pub fn parse(name: &str, source: &str) -> io::Result<Self> {
        let mut colors = HashMap::new();
        for (line_no, line) in source.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some(rest) = line.strip_prefix("theme[") else {
                continue;
            };
            let Some((key, value)) = rest.split_once(']') else {
                return Err(invalid(line_no));
            };
            let Some(value) = value.trim().strip_prefix('=') else {
                return Err(invalid(line_no));
            };
            let value = value.trim();
            let value = if let Some(quoted) = value.strip_prefix('"') {
                quoted.split_once('"').ok_or_else(|| invalid(line_no))?.0
            } else {
                value
            };
            let color = if value.is_empty() {
                Color::Reset
            } else if let Some(hex) = value.strip_prefix('#') {
                if hex.len() == 6 {
                    let rgb = u32::from_str_radix(hex, 16).map_err(|_| invalid(line_no))?;
                    Color::Rgb((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
                } else if hex.len() == 2 {
                    let gray = u8::from_str_radix(hex, 16).map_err(|_| invalid(line_no))?;
                    Color::Rgb(gray, gray, gray)
                } else {
                    return Err(invalid(line_no));
                }
            } else {
                let rgb: Vec<u8> = value
                    .split_whitespace()
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .map_err(|_| invalid(line_no))?;
                if rgb.len() != 3 {
                    return Err(invalid(line_no));
                }
                Color::Rgb(rgb[0], rgb[1], rgb[2])
            };
            colors.insert(key.to_owned(), color);
        }
        if colors.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "theme contains no colors",
            ));
        }
        Ok(Self {
            name: name.into(),
            colors,
        })
    }
    pub fn color(&self, key: &str) -> Color {
        static DEFAULT: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
        self.colors.get(key).copied().unwrap_or_else(|| {
            if let Some(suffix) = key.strip_prefix("process_") {
                return self.color(&format!("cpu_{suffix}"));
            }
            if key == "meter_bg" || key == "graph_text" {
                return self.color("inactive_fg");
            }
            DEFAULT
                .get_or_init(Theme::default)
                .colors
                .get(key)
                .copied()
                .unwrap_or(Color::Reset)
        })
    }
    pub fn gradient(&self, prefix: &str, ratio: f64) -> Color {
        if let Some(prefix) = prefix.strip_prefix("task_") {
            return self.calm(prefix, ratio);
        }
        let level = (ratio.clamp(0.0, 1.0) * 100.0).round() as i32;
        let start = self.color(&format!("{prefix}_start"));
        let mid = self.color(&format!("{prefix}_mid"));
        let end = self.color(&format!("{prefix}_end"));
        if end == Color::Reset {
            return start;
        }
        let (a, b, step, range) = if mid == Color::Reset {
            (start, end, level, 100)
        } else if level < 50 {
            (start, mid, level, 50)
        } else {
            (mid, end, level - 50, 50)
        };
        match (a, b) {
            (Color::Rgb(ar, ag, ab), Color::Rgb(br, bg, bb)) => {
                let mix = |a: u8, b: u8| (a as i32 + (b as i32 - a as i32) * step / range) as u8;
                Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
            }
            (a, _) => a,
        }
    }
}
impl Theme {
    /// Gradient for task bars and graphs. Some themes reuse the CPU load colors everywhere,
    /// which would paint a finished job in the same red as a failure.
    fn calm(&self, prefix: &str, ratio: f64) -> Color {
        if self.gradient(prefix, 1.0) == self.gradient("cpu", 1.0) {
            let low = self.gradient(prefix, 0.0);
            let shade = 0.45 * (1.0 - ratio.clamp(0.0, 1.0));
            return crate::renderer::mix(low, self.color("meter_bg"), shade);
        }
        self.gradient(prefix, ratio)
    }
}
fn invalid(line: usize) -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidData,
        format!("invalid theme color on line {}", line + 1),
    )
}
