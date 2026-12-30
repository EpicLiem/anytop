//! Live system monitoring with bounded, thread-safe application telemetry.
//!
//! ```no_run
//! use anytop::Dashboard;
//! let dashboard = Dashboard::new().spawn()?;
//! let handle = dashboard.handle();
//! for item in handle.track("records", 0..100) {
//!     handle.metric("last record", item as f64, "")?;
//! }
//! dashboard.finish()?;
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
pub mod appearance;
pub mod data;
mod menu;
mod renderer;
mod runtime;
pub mod system;
mod telemetry;
pub mod theme;
mod ui;

pub use appearance::{AnyTopConfig, Appearance, BtopConfig};
pub use data::{Level, Update};
use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    thread::JoinHandle,
    time::Duration,
};
pub use theme::Theme;

#[derive(Clone)]
pub struct Handle {
    tx: SyncSender<Update>,
    stop: Arc<AtomicBool>,
}
impl Handle {
    /// Nonblocking: returns WouldBlock if the bounded queue is full.
    pub fn send(&self, update: Update) -> io::Result<()> {
        update
            .validate()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, e))?;
        self.tx.try_send(update).map_err(|e| match e {
            mpsc::TrySendError::Full(_) => {
                io::Error::new(io::ErrorKind::WouldBlock, "telemetry queue full")
            }
            mpsc::TrySendError::Disconnected(_) => {
                io::Error::new(io::ErrorKind::BrokenPipe, "dashboard closed")
            }
        })
    }
    pub fn metric(
        &self,
        id: impl Into<String>,
        value: f64,
        unit: impl Into<String>,
    ) -> io::Result<()> {
        self.send(Update::Metric {
            id: id.into(),
            value,
            unit: unit.into(),
        })
    }
    pub fn progress(&self, id: impl Into<String>, current: u64, total: u64) -> io::Result<()> {
        self.send(Update::Progress {
            id: id.into(),
            current,
            total,
            message: String::new(),
        })
    }
    pub fn log(&self, id: impl Into<String>, message: impl Into<String>) -> io::Result<()> {
        self.send(Update::Log {
            id: id.into(),
            message: message.into(),
        })
    }
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
    pub fn is_closed(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }
    /// Reports items yielded, like tqdm. Updates are best-effort and throttled to 10 Hz.
    pub fn track<I: IntoIterator>(&self, id: impl Into<String>, iter: I) -> Tracked<I::IntoIter>
    where
        I::IntoIter: ExactSizeIterator,
    {
        let iter = iter.into_iter();
        let total = iter.len() as u64;
        let id = id.into();
        let _ = self.progress(id.clone(), 0, total);
        Tracked {
            iter,
            handle: self.clone(),
            id,
            total,
            current: 0,
            last: std::time::Instant::now(),
        }
    }
}
pub struct Tracked<I> {
    iter: I,
    handle: Handle,
    id: String,
    total: u64,
    current: u64,
    last: std::time::Instant,
}
impl<I: Iterator> Iterator for Tracked<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<Self::Item> {
        let value = self.iter.next();
        if value.is_some() {
            self.current += 1;
        }
        if value.is_none()
            || self.current == self.total
            || self.last.elapsed() >= Duration::from_millis(100)
        {
            let _ = self
                .handle
                .progress(self.id.clone(), self.current, self.total);
            self.last = std::time::Instant::now();
        }
        value
    }
    fn size_hint(&self) -> (usize, Option<usize>) {
        self.iter.size_hint()
    }
}
impl<I: ExactSizeIterator> ExactSizeIterator for Tracked<I> {}

pub struct Dashboard {
    pub appearance: Appearance,
    pub title: String,
    pub theme: Theme,
    pub interval: Duration,
    /// CPU, memory, network, processes, disks, GPU.
    pub panels: [bool; 6],
    rx: Receiver<Update>,
    handle: Handle,
}
impl Default for Dashboard {
    fn default() -> Self {
        Self::new()
    }
}
impl Dashboard {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::sync_channel(1024);
        Self {
            appearance: Appearance::default(),
            title: "anytop".into(),
            theme: Theme::default(),
            interval: Duration::from_secs(2),
            panels: [true, true, true, true, true, false],
            rx,
            handle: Handle {
                tx,
                stop: Arc::new(AtomicBool::new(false)),
            },
        }
    }
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = data::clean(&title.into());
        self
    }
    pub fn appearance(mut self, appearance: Appearance) -> io::Result<Self> {
        appearance.validate()?;
        self.appearance = appearance;
        Ok(self)
    }
    pub fn theme(mut self, name: &str) -> io::Result<Self> {
        self.theme = Theme::load(name)?;
        Ok(self)
    }
    pub fn interval(mut self, interval: Duration) -> Self {
        self.interval = interval.max(Duration::from_millis(200));
        self
    }
    pub fn system_panels(mut self, panels: [bool; 6]) -> Self {
        self.panels = panels;
        self
    }
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
    pub fn run(self) -> io::Result<()> {
        runtime::run(self, None)
    }
    /// One frame as plain text, without a terminal. For tests and automated checks.
    pub fn preview(
        self,
        updates: impl IntoIterator<Item = Update>,
        width: u16,
        height: u16,
    ) -> io::Result<String> {
        runtime::preview(self, updates, width, height)
    }
    /// Waits for terminal initialization, so setup errors are returned to the caller.
    pub fn spawn(self) -> io::Result<RunningDashboard> {
        let handle = self.handle();
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = std::thread::spawn(move || runtime::run(self, Some(tx)));
        match rx.recv() {
            Ok(Ok(())) => Ok(RunningDashboard {
                handle,
                worker: Some(worker),
            }),
            Ok(Err(message)) => {
                let _ = worker.join();
                Err(io::Error::other(message))
            }
            Err(_) => {
                let _ = worker.join();
                Err(io::Error::other("dashboard initialization failed"))
            }
        }
    }
}
pub struct RunningDashboard {
    handle: Handle,
    worker: Option<JoinHandle<io::Result<()>>>,
}
impl RunningDashboard {
    pub fn handle(&self) -> Handle {
        self.handle.clone()
    }
    pub fn finish(mut self) -> io::Result<()> {
        self.handle.stop();
        self.worker
            .take()
            .unwrap()
            .join()
            .map_err(|_| io::Error::other("dashboard worker panicked"))?
    }
}
impl Drop for RunningDashboard {
    fn drop(&mut self) {
        self.handle.stop();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}
