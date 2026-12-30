use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, VecDeque},
    time::Instant,
};

pub const HISTORY: usize = 240;
pub const MAX_PANELS: usize = 64;
pub const MAX_ROWS: usize = 1000;
pub const MAX_TEXT: usize = 4096;

pub const MAX_FIELDS: usize = 16;

/// Severity of a status panel, mapped to the theme's palette.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    #[default]
    Info,
    Ok,
    Warn,
    Error,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Update {
    /// Full-width summary pinned above the other panels.
    Status {
        id: String,
        state: String,
        /// An alert, shown above the progress bar. Empty while nothing is wrong.
        #[serde(default)]
        message: String,
        #[serde(default)]
        level: Level,
        #[serde(default)]
        current: u64,
        /// Zero when unknown.
        #[serde(default)]
        total: u64,
        #[serde(default)]
        unit: String,
        /// Label/value pairs.
        #[serde(default)]
        fields: Vec<(String, String)>,
    },
    Metric {
        id: String,
        value: f64,
        #[serde(default)]
        unit: String,
    },
    Progress {
        id: String,
        current: u64,
        total: u64,
        #[serde(default)]
        message: String,
    },
    Log {
        id: String,
        message: String,
    },
    Table {
        id: String,
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        /// Indexes of columns to draw as bars. Percentages fill out of 100;
        /// plain numbers are scaled to the largest value in their column.
        #[serde(default)]
        meters: Vec<usize>,
    },
    Remove {
        id: String,
    },
}
impl Update {
    pub fn validate(&self) -> Result<(), String> {
        let id = self.id();
        if id.is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return Err("id must be 1–128 bytes without control characters".into());
        }
        let text_ok = |s: &str| s.len() <= MAX_TEXT;
        match self {
            Self::Metric { value, unit, .. } if !value.is_finite() || !text_ok(unit) => {
                Err("metric must be finite and unit <= 4096 bytes".into())
            }
            Self::Status {
                state,
                message,
                unit,
                fields,
                ..
            } if !text_ok(state)
                || !text_ok(message)
                || !text_ok(unit)
                || fields.len() > MAX_FIELDS
                || fields.iter().any(|(k, v)| !text_ok(k) || !text_ok(v)) =>
            {
                Err("status needs <= 16 fields and text <= 4096 bytes".into())
            }
            Self::Progress { message, .. } | Self::Log { message, .. } if !text_ok(message) => {
                Err("message exceeds 4096 bytes".into())
            }
            Self::Table {
                columns, meters, ..
            } if meters.len() > columns.len() || meters.iter().any(|i| *i >= columns.len()) => {
                Err("table meters must be valid column indexes".into())
            }
            Self::Table { columns, rows, .. }
                if columns.is_empty()
                    || columns.len() > 32
                    || rows.len() > MAX_ROWS
                    || columns.iter().any(|c| !text_ok(c))
                    || rows
                        .iter()
                        .any(|r| r.len() != columns.len() || r.iter().any(|c| !text_ok(c))) =>
            {
                Err(
                    "table needs 1–32 columns, <= 1000 rectangular rows, cells <= 4096 bytes"
                        .into(),
                )
            }
            _ => Ok(()),
        }
    }
    pub fn id(&self) -> &str {
        match self {
            Self::Status { id, .. }
            | Self::Metric { id, .. }
            | Self::Progress { id, .. }
            | Self::Log { id, .. }
            | Self::Table { id, .. }
            | Self::Remove { id } => id,
        }
    }
}
#[derive(Debug)]
pub enum Content {
    Status {
        state: String,
        message: String,
        level: Level,
        current: u64,
        total: u64,
        unit: String,
        fields: Vec<(String, String)>,
    },
    Metric {
        value: f64,
        unit: String,
        history: VecDeque<f64>,
    },
    Progress {
        current: u64,
        total: u64,
        message: String,
        started: Instant,
        initial: u64,
    },
    Log(VecDeque<String>),
    Table {
        columns: Vec<String>,
        rows: Vec<Vec<String>>,
        meters: Vec<usize>,
    },
}
#[derive(Default, Debug)]
pub struct Store {
    pub panels: BTreeMap<String, Content>,
}
impl Store {
    pub fn apply(&mut self, update: Update) -> Result<(), String> {
        update.validate()?;
        let id = update.id().to_owned();
        if matches!(update, Update::Remove { .. }) {
            self.panels.remove(&id);
            return Ok(());
        }
        if !self.panels.contains_key(&id) && self.panels.len() >= MAX_PANELS {
            return Err(
                "dashboard is limited to 64 custom panels; remove an old panel first".into(),
            );
        }
        let content = match update {
            Update::Status {
                state,
                message,
                level,
                current,
                total,
                unit,
                fields,
                ..
            } => Content::Status {
                state: clean(&state),
                message: clean(&message),
                level,
                current,
                total,
                unit: clean(&unit),
                fields: fields.iter().map(|(k, v)| (clean(k), clean(v))).collect(),
            },
            Update::Metric { value, unit, .. } => {
                let mut history = match self.panels.remove(&id) {
                    Some(Content::Metric { history, .. }) => history,
                    _ => VecDeque::new(),
                };
                push_bounded(&mut history, value, HISTORY);
                Content::Metric {
                    value,
                    unit: clean(&unit),
                    history,
                }
            }
            Update::Progress {
                current,
                total,
                message,
                ..
            } => {
                let (started, initial) = match self.panels.get(&id) {
                    Some(Content::Progress {
                        started,
                        initial,
                        current: prev,
                        ..
                    }) if current >= *prev => (*started, *initial),
                    _ => (Instant::now(), current),
                };
                Content::Progress {
                    current,
                    total,
                    message: clean(&message),
                    started,
                    initial,
                }
            }
            Update::Log { message, .. } => {
                let mut lines = match self.panels.remove(&id) {
                    Some(Content::Log(lines)) => lines,
                    _ => VecDeque::new(),
                };
                push_bounded(&mut lines, clean(&message), HISTORY);
                Content::Log(lines)
            }
            Update::Table {
                columns,
                rows,
                meters,
                ..
            } => Content::Table {
                meters,
                columns: columns.iter().map(|s| clean(s)).collect(),
                rows: rows
                    .iter()
                    .map(|r| r.iter().map(|s| clean(s)).collect())
                    .collect(),
            },
            Update::Remove { .. } => unreachable!(),
        };
        self.panels.insert(id, content);
        Ok(())
    }
}
pub fn clean(s: &str) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}
pub fn push_bounded<T>(q: &mut VecDeque<T>, value: T, capacity: usize) {
    if q.len() >= capacity {
        q.pop_front();
    }
    q.push_back(value);
}
