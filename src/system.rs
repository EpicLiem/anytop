use crate::data::{HISTORY, push_bounded};
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    time::Instant,
};
use sysinfo::{Components, Disks, Networks, Pid, System, Users};

pub struct Monitor {
    pub core_history: Vec<VecDeque<u64>>,
    pub mem_history: BTreeMap<String, VecDeque<u64>>,
    pub proc_history: HashMap<Pid, VecDeque<u64>>,
    pub interfaces: BTreeMap<String, Interface>,
    pub users: Users,
    pub sample_seconds: f64,
    pub disk_activity: BTreeMap<String, VecDeque<u64>>,
    pub disk_io: BTreeMap<String, Interface>,
    disk_busy: BTreeMap<String, u64>,
    pub system: System,
    pub disks: Disks,
    pub networks: Networks,
    pub components: Components,
    pub cpu_history: VecDeque<u64>,
    pub rx_history: VecDeque<u64>,
    pub tx_history: VecDeque<u64>,
    pub rx: u64,
    pub tx: u64,
    pub gpus: Vec<Gpu>,
    nvml: Option<nvml_wrapper::Nvml>,
    last: Instant,
}
#[derive(Default)]
pub struct Interface {
    pub rx: u64,
    pub tx: u64,
    pub top_rx: u64,
    pub top_tx: u64,
    pub rx_history: VecDeque<u64>,
    pub tx_history: VecDeque<u64>,
}
#[derive(Debug)]
pub struct Gpu {
    pub name: String,
    pub usage: Option<u64>,
    pub used: Option<u64>,
    pub total: Option<u64>,
    pub temperature: Option<u32>,
    pub watts: Option<f64>,
}
impl Default for Monitor {
    fn default() -> Self {
        Self::new()
    }
}
impl Monitor {
    /// Processes without the extra entries Linux reports for each of their threads.
    pub fn processes(&self) -> impl Iterator<Item = &sysinfo::Process> {
        self.system
            .processes()
            .values()
            .filter(|p| p.thread_kind() != Some(sysinfo::ThreadKind::Userland))
    }
    pub fn new() -> Self {
        let nvml = nvml_wrapper::Nvml::init().ok();
        let gpus = gpu_stats(nvml.as_ref());
        Self {
            core_history: Vec::new(),
            mem_history: BTreeMap::new(),
            proc_history: HashMap::new(),
            interfaces: BTreeMap::new(),
            users: Users::new_with_refreshed_list(),
            sample_seconds: 1.0,
            disk_activity: BTreeMap::new(),
            disk_io: BTreeMap::new(),
            disk_busy: BTreeMap::new(),
            system: System::new_all(),
            disks: Disks::new_with_refreshed_list(),
            networks: Networks::new_with_refreshed_list(),
            components: Components::new_with_refreshed_list(),
            cpu_history: VecDeque::new(),
            rx_history: VecDeque::new(),
            tx_history: VecDeque::new(),
            rx: 0,
            tx: 0,
            gpus,
            nvml,
            last: Instant::now(),
        }
    }
    pub fn refresh(&mut self) {
        self.system.refresh_all();
        self.networks.refresh(true);
        let seconds = self.last.elapsed().as_secs_f64().max(0.001);
        self.last = Instant::now();
        self.sample_seconds = seconds;
        self.disks.refresh(true);
        for disk in &self.disks {
            let name = disk.name().to_string_lossy();
            let io = self.disk_io.entry(name.to_string()).or_default();
            let usage = disk.usage();
            io.rx = (usage.read_bytes as f64 / seconds) as u64;
            io.tx = (usage.written_bytes as f64 / seconds) as u64;
            push_bounded(&mut io.rx_history, io.rx, HISTORY);
            push_bounded(&mut io.tx_history, io.tx, HISTORY);
            let Some(device) = std::path::Path::new(name.as_ref()).file_name() else {
                continue;
            };
            let path = std::path::Path::new("/sys/class/block")
                .join(device)
                .join("stat");
            if let Some(busy) = std::fs::read_to_string(path).ok().and_then(|s| {
                s.split_whitespace()
                    .nth(9)
                    .and_then(|n| n.parse::<u64>().ok())
            }) {
                let prev = self
                    .disk_busy
                    .insert(name.to_string(), busy)
                    .unwrap_or(busy);
                let activity = (busy.saturating_sub(prev) as f64 / (seconds * 10.0))
                    .round()
                    .min(100.0) as u64;
                push_bounded(
                    self.disk_activity.entry(name.to_string()).or_default(),
                    activity,
                    HISTORY,
                );
            }
        }
        self.components.refresh(true);
        self.core_history
            .resize_with(self.system.cpus().len(), VecDeque::new);
        for (cpu, history) in self.system.cpus().iter().zip(&mut self.core_history) {
            push_bounded(history, cpu.cpu_usage().round() as u64, HISTORY);
        }
        for (name, value) in self.memory_values() {
            let total = if name.starts_with("swap_") {
                self.system.total_swap()
            } else {
                self.system.total_memory()
            };
            push_bounded(
                self.mem_history.entry(name.into()).or_default(),
                if total == 0 {
                    0
                } else {
                    (value as f64 / total as f64 * 100.0).round() as u64
                },
                HISTORY,
            );
        }
        self.proc_history
            .retain(|pid, _| self.system.processes().contains_key(pid));
        for (pid, proc) in self.system.processes() {
            push_bounded(
                self.proc_history.entry(*pid).or_default(),
                proc.cpu_usage().round() as u64,
                10,
            );
        }
        self.interfaces
            .retain(|name, _| self.networks.contains_key(name));
        for (name, net) in &self.networks {
            let entry = self.interfaces.entry(name.clone()).or_default();
            entry.rx = (net.received() as f64 / seconds) as u64;
            entry.tx = (net.transmitted() as f64 / seconds) as u64;
            entry.top_rx = entry.top_rx.max(entry.rx);
            entry.top_tx = entry.top_tx.max(entry.tx);
            push_bounded(&mut entry.rx_history, entry.rx, HISTORY);
            push_bounded(&mut entry.tx_history, entry.tx, HISTORY);
        }
        self.rx = (self
            .networks
            .values()
            .map(|n| n.received() as f64)
            .sum::<f64>()
            / seconds) as u64;
        self.tx = (self
            .networks
            .values()
            .map(|n| n.transmitted() as f64)
            .sum::<f64>()
            / seconds) as u64;
        push_bounded(
            &mut self.cpu_history,
            self.system.global_cpu_usage().round() as u64,
            HISTORY,
        );
        push_bounded(&mut self.rx_history, self.rx, HISTORY);
        push_bounded(&mut self.tx_history, self.tx, HISTORY);
        self.gpus = gpu_stats(self.nvml.as_ref());
    }
    pub fn memory_values(&self) -> [(&'static str, u64); 6] {
        let s = &self.system;
        let cached = s
            .total_memory()
            .saturating_sub(s.free_memory())
            .saturating_sub(s.used_memory());
        [
            ("used", s.used_memory()),
            ("available", s.available_memory()),
            ("cached", cached),
            ("free", s.free_memory()),
            ("swap_used", s.used_swap()),
            ("swap_free", s.total_swap().saturating_sub(s.used_swap())),
        ]
    }
}
fn gpu_stats(nvml: Option<&nvml_wrapper::Nvml>) -> Vec<Gpu> {
    let mut gpus = Vec::new();
    if let Some(nvml) = nvml {
        for index in 0..nvml.device_count().unwrap_or(0) {
            if let Ok(device) = nvml.device_by_index(index) {
                let memory = device.memory_info().ok();
                gpus.push(Gpu {
                    name: device.name().unwrap_or_else(|_| format!("NVIDIA {index}")),
                    usage: device.utilization_rates().ok().map(|u| u.gpu as u64),
                    used: memory.as_ref().map(|m| m.used),
                    total: memory.as_ref().map(|m| m.total),
                    temperature: device
                        .temperature(nvml_wrapper::enum_wrappers::device::TemperatureSensor::Gpu)
                        .ok(),
                    watts: device.power_usage().ok().map(|p| p as f64 / 1000.0),
                });
            }
        }
    }
    // DRM exports AMD utilization and VRAM without starting a vendor command per frame.
    if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
        for card in cards.flatten() {
            let name = card.file_name().to_string_lossy().into_owned();
            if !name
                .strip_prefix("card")
                .is_some_and(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit()))
            {
                continue;
            }
            let path = card.path().join("device");
            let read = |file: &str| {
                std::fs::read_to_string(path.join(file))
                    .ok()?
                    .trim()
                    .parse::<u64>()
                    .ok()
            };
            let usage = read("gpu_busy_percent");
            let total = read("mem_info_vram_total");
            if usage.is_some() || total.is_some() {
                gpus.push(Gpu {
                    name,
                    usage,
                    total,
                    used: read("mem_info_vram_used"),
                    temperature: None,
                    watts: None,
                });
            }
        }
    }
    gpus.sort_by(|a, b| a.name.cmp(&b.name));
    gpus
}
pub fn bytes(value: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB", "PiB"];
    let mut n = value as f64;
    let mut i = 0;
    while n >= 1024.0 && i < units.len() - 1 {
        n /= 1024.0;
        i += 1;
    }
    format!("{n:.1} {}", units[i])
}

#[cfg(test)]
mod tests {
    #[test]
    fn threads_are_not_listed_as_processes() {
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        let worker = std::thread::spawn(move || wait.recv());
        let monitor = super::Monitor::new();
        let me = std::process::id().to_string();
        // Threads of this test share its command line; only one entry may remain.
        let exe = std::env::current_exe().unwrap();
        let mine = monitor
            .processes()
            .filter(|p| p.exe() == Some(exe.as_path()))
            .filter(|p| {
                p.pid().to_string() == me || p.parent().is_some_and(|q| q.to_string() == me)
            })
            .count();
        drop(stop);
        let _ = worker.join();
        assert_eq!(mine, 1);
    }
}
