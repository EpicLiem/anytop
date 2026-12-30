//! AnyTop appearance settings and text configuration import.
use serde::{Deserialize, Serialize};
use std::{io, path::Path};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Appearance {
    pub rounded_corners: bool,
    pub theme_background: bool,
    pub graph_symbol: String,
    pub graph_symbol_cpu: String,
    pub graph_symbol_mem: String,
    pub graph_symbol_net: String,
    pub graph_symbol_proc: String,
    pub cpu_bottom: bool,
    pub cpu_single_graph: bool,
    pub cpu_invert_lower: bool,
    pub cpu_graph_upper: String,
    pub cpu_graph_lower: String,
    pub custom_cpu_name: String,
    pub show_cpu_freq: bool,
    pub show_uptime: bool,
    pub check_temp: bool,
    pub show_coretemp: bool,
    pub clock_format: String,
    pub mem_below_net: bool,
    pub mem_graphs: bool,
    pub show_swap: bool,
    pub swap_disk: bool,
    pub show_disks: bool,
    pub show_io_stat: bool,
    pub io_mode: bool,
    pub io_graph_combined: bool,
    pub io_graph_speeds: String,
    pub proc_left: bool,
    pub proc_mem_bytes: bool,
    pub proc_per_core: bool,
    pub proc_colors: bool,
    pub proc_gradient: bool,
    pub proc_cpu_graphs: bool,
    pub proc_tree: bool,
    pub proc_reversed: bool,
    pub proc_sorting: String,
    pub net_iface: String,
    pub net_auto: bool,
    pub net_sync: bool,
    pub net_download: u64,
    pub net_upload: u64,
    pub swap_upload_download: bool,
    pub base_10_sizes: bool,
}
impl Default for Appearance {
    fn default() -> Self {
        Self {
            rounded_corners: true,
            theme_background: true,
            graph_symbol: "braille".into(),
            graph_symbol_cpu: "default".into(),
            graph_symbol_mem: "default".into(),
            graph_symbol_net: "default".into(),
            graph_symbol_proc: "default".into(),
            cpu_bottom: false,
            cpu_single_graph: false,
            cpu_invert_lower: true,
            cpu_graph_upper: "total".into(),
            cpu_graph_lower: "total".into(),
            custom_cpu_name: String::new(),
            show_cpu_freq: true,
            show_uptime: true,
            check_temp: true,
            show_coretemp: true,
            clock_format: "%X".into(),
            mem_below_net: false,
            mem_graphs: true,
            show_swap: true,
            swap_disk: true,
            show_disks: true,
            show_io_stat: true,
            io_mode: false,
            io_graph_combined: false,
            io_graph_speeds: String::new(),
            proc_left: false,
            proc_mem_bytes: true,
            proc_per_core: false,
            proc_colors: true,
            proc_gradient: true,
            proc_cpu_graphs: true,
            proc_tree: false,
            proc_reversed: false,
            proc_sorting: "cpu lazy".into(),
            net_iface: String::new(),
            net_auto: true,
            net_sync: true,
            net_download: 100,
            net_upload: 100,
            swap_upload_download: false,
            base_10_sizes: false,
        }
    }
}
impl Appearance {
    pub fn symbol(&self, panel: &str) -> &str {
        let value = match panel {
            "cpu" => &self.graph_symbol_cpu,
            "mem" => &self.graph_symbol_mem,
            "net" => &self.graph_symbol_net,
            "proc" => &self.graph_symbol_proc,
            _ => &self.graph_symbol,
        };
        if value == "default" {
            &self.graph_symbol
        } else {
            value
        }
    }
    pub fn validate(&self) -> io::Result<()> {
        for symbol in [
            &self.graph_symbol,
            &self.graph_symbol_cpu,
            &self.graph_symbol_mem,
            &self.graph_symbol_net,
            &self.graph_symbol_proc,
        ] {
            if !["default", "braille", "block", "tty"].contains(&symbol.as_str()) {
                return Err(invalid(format!("unknown graph symbol {symbol}")));
            }
        }
        for field in [&self.cpu_graph_upper, &self.cpu_graph_lower] {
            if !["total", "Auto"].contains(&field.as_str()) {
                return Err(invalid(format!(
                    "CPU graph field {field:?} is not supported; use total or Auto"
                )));
            }
        }
        if ![
            "cpu lazy",
            "cpu direct",
            "memory",
            "pid",
            "name",
            "command",
            "threads",
            "user",
        ]
        .contains(&self.proc_sorting.as_str())
        {
            return Err(invalid("unsupported proc_sorting"));
        }
        if self.net_download == 0
            || self.net_upload == 0
            || self.net_download > 1_000_000
            || self.net_upload > 1_000_000
        {
            return Err(invalid("network scales must be 1–1000000 Mib/s"));
        }
        use chrono::format::{Item, StrftimeItems};
        if StrftimeItems::new(&self.clock_format).any(|i| matches!(i, Item::Error)) {
            return Err(invalid("invalid clock_format"));
        }
        Ok(())
    }
}
#[derive(Debug)]
pub struct AnyTopConfig {
    pub appearance: Appearance,
    pub theme: Option<String>,
    pub interval_ms: Option<u64>,
    pub panels: Option<[bool; 6]>,
    pub unsupported: Vec<String>,
}
impl AnyTopConfig {
    pub fn load(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let mut config = Self::parse(&std::fs::read_to_string(path)?)?;
        if let Some(theme) = &config.theme {
            let name = theme.strip_suffix(".theme").unwrap_or(theme);
            if !crate::Theme::names().contains(&name) && !Path::new(theme).is_absolute() {
                let local = path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("themes")
                    .join(format!("{name}.theme"));
                if local.is_file() {
                    config.theme = Some(local.to_string_lossy().into_owned());
                }
            }
        }
        Ok(config)
    }
    pub fn parse(source: &str) -> io::Result<Self> {
        let defaults =
            serde_json::to_value(Appearance::default()).expect("serializable appearance");
        let mut values = defaults.as_object().unwrap().clone();
        let mut config = Self {
            appearance: Appearance::default(),
            theme: None,
            interval_ms: None,
            panels: None,
            unsupported: Vec::new(),
        };
        for (index, line) in source.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (key, raw) = line
                .split_once('=')
                .ok_or_else(|| invalid(format!("line {}: expected key = value", index + 1)))?;
            let key = key.trim();
            let raw = raw.trim();
            let value = if let Some(q) = raw.strip_prefix('"') {
                q.split_once('"')
                    .ok_or_else(|| invalid(format!("line {}: unterminated string", index + 1)))?
                    .0
            } else {
                raw.split('#').next().unwrap().trim()
            };
            match key {
                "color_theme" => {
                    config.theme = Some(if value == "Default" { "default" } else { value }.into())
                }
                "update_ms" => {
                    let n = value.parse().map_err(|_| invalid("invalid update_ms"))?;
                    if !(200..=60000).contains(&n) {
                        return Err(invalid("update_ms must be 200–60000"));
                    }
                    config.interval_ms = Some(n);
                }
                "shown_boxes" => {
                    let mut panels = [false; 6];
                    for name in value.split_whitespace() {
                        match name {
                            "cpu" => panels[0] = true,
                            "mem" => {
                                panels[1] = true;
                                panels[4] = true;
                            }
                            "net" => panels[2] = true,
                            "proc" => panels[3] = true,
                            "gpu0" => panels[5] = true,
                            _ => {
                                return Err(invalid(format!(
                                    "unsupported shown_boxes entry {name}"
                                )));
                            }
                        }
                    }
                    config.panels = Some(panels);
                }
                _ if values.contains_key(key) => {
                    let parsed = match &values[key] {
                        serde_json::Value::Bool(_) => {
                            serde_json::Value::Bool(match value.to_ascii_lowercase().as_str() {
                                "true" => true,
                                "false" => false,
                                _ => return Err(invalid(format!("{key} must be True or False"))),
                            })
                        }
                        serde_json::Value::Number(_) => {
                            serde_json::json!(value.parse::<u64>().map_err(|_| invalid(
                                format!("{key} must be a positive integer")
                            ))?)
                        }
                        _ => serde_json::Value::String(value.into()),
                    };
                    values.insert(key.into(), parsed);
                }
                // These affect collection, input, persistence, or features outside this renderer.
                _ => config.unsupported.push(key.into()),
            }
        }
        config.appearance = serde_json::from_value(serde_json::Value::Object(values))
            .map_err(|e| invalid(e.to_string()))?;
        config.appearance.validate()?;
        Ok(config)
    }
}
fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message.into())
}

/// Compatibility alias for existing integrations.
pub type BtopConfig = AnyTopConfig;
