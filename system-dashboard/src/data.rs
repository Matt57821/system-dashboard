//! Shared live data (written by a collector thread, read by every window)
//! plus number-formatting helpers.

use crate::graphs::Series;
use crate::sampler::{Msg, StaticInfo};
use eframe::egui;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex, MutexGuard};

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn hud_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("system_hud")
}

#[derive(Default)]
pub struct DiskState {
    pub instance: String,
    pub active: Series,
    pub read: Series,
    pub write: Series,
    pub latency_ms: f32,
}

#[derive(Default)]
pub struct NicState {
    pub name: String,
    pub recv: Series,
    pub send: Series,
    pub bandwidth: f64,
}

#[derive(Default)]
pub struct GpuState {
    pub luid: String,
    pub util: Series,
    pub dedicated: Series,
    pub shared: f64,
    pub active_seen: bool,
}

#[derive(Default)]
pub struct Data {
    pub info: Option<StaticInfo>,
    pub gpu_names: Vec<String>,
    pub perf_unavailable: Vec<&'static str>,

    pub cpu: Series,
    pub cores: Vec<Series>,
    pub cpu_mhz: u64,
    pub processes: usize,
    pub uptime: u64,

    pub mem: Series,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_avail: u64,
    pub swap_total: u64,
    pub swap_used: u64,

    pub disks: Vec<DiskState>,
    pub nics: Vec<NicState>,
    pub gpus: Vec<GpuState>,
}

impl Data {
    pub fn apply(&mut self, msg: Msg) {
        match msg {
            Msg::Static(i) => self.info = Some(i),
            Msg::GpuNames(n) => self.gpu_names = n,
            Msg::PerfUnavailable(l) => {
                if !self.perf_unavailable.contains(&l) {
                    self.perf_unavailable.push(l);
                }
            }
            Msg::Snap(s) => {
                self.cpu.push(s.cpu_total);
                while self.cores.len() < s.cpu_cores.len() {
                    self.cores.push(Series::default());
                }
                for (series, v) in self.cores.iter_mut().zip(s.cpu_cores.iter()) {
                    series.push(*v);
                }
                self.cpu_mhz = s.cpu_mhz;
                self.processes = s.processes;
                self.uptime = s.uptime;
                self.mem.push(s.mem_used as f32);
                self.mem_total = s.mem_total;
                self.mem_used = s.mem_used;
                self.mem_avail = s.mem_avail;
                self.swap_total = s.swap_total;
                self.swap_used = s.swap_used;
            }
            Msg::Gpu(list) => {
                for s in &list {
                    let idx = match self.gpus.iter().position(|g| g.luid == s.luid) {
                        Some(i) => i,
                        None => {
                            self.gpus.push(GpuState {
                                luid: s.luid.clone(),
                                ..Default::default()
                            });
                            self.gpus.len() - 1
                        }
                    };
                    let g = &mut self.gpus[idx];
                    g.util.push(s.util);
                    g.dedicated.push(s.dedicated as f32);
                    g.shared = s.shared;
                    if s.util > 0.5 || s.dedicated > 0.0 {
                        g.active_seen = true;
                    }
                }
                self.gpus.retain(|g| list.iter().any(|s| s.luid == g.luid));
            }
            Msg::Disk(list) => {
                for s in &list {
                    let idx = match self.disks.iter().position(|d| d.instance == s.instance) {
                        Some(i) => i,
                        None => {
                            self.disks.push(DiskState {
                                instance: s.instance.clone(),
                                ..Default::default()
                            });
                            self.disks.len() - 1
                        }
                    };
                    let d = &mut self.disks[idx];
                    d.active.push(s.active);
                    d.read.push(s.read as f32);
                    d.write.push(s.write as f32);
                    d.latency_ms = s.latency_ms;
                }
                self.disks.retain(|d| list.iter().any(|s| s.instance == d.instance));
            }
            Msg::Net(list) => {
                for s in &list {
                    let idx = match self.nics.iter().position(|n| n.name == s.name) {
                        Some(i) => i,
                        None => {
                            self.nics.push(NicState {
                                name: s.name.clone(),
                                ..Default::default()
                            });
                            self.nics.len() - 1
                        }
                    };
                    let n = &mut self.nics[idx];
                    n.recv.push(s.recv as f32);
                    n.send.push(s.send as f32);
                    n.bandwidth = s.bandwidth;
                }
                self.nics.retain(|n| list.iter().any(|s| s.name == n.name));
            }
        }
    }

    /// GPUs that have actually shown activity (hides software adapters).
    pub fn visible_gpus(&self) -> Vec<&GpuState> {
        self.gpus.iter().filter(|g| g.active_seen).collect()
    }

    /// "Wi-Fi", "Ethernet", "Ethernet 2"…
    pub fn nic_labels(&self) -> Vec<String> {
        let mut counts: Vec<(&str, usize)> = vec![("Wi-Fi", 0), ("Ethernet", 0)];
        self.nics
            .iter()
            .map(|n| {
                let l = n.name.to_lowercase();
                let kind = if l.contains("wi-fi") || l.contains("wireless") || l.contains("wlan") || l.contains("802.11") {
                    0
                } else {
                    1
                };
                counts[kind].1 += 1;
                if counts[kind].1 == 1 {
                    counts[kind].0.to_string()
                } else {
                    format!("{} {}", counts[kind].0, counts[kind].1)
                }
            })
            .collect()
    }

    /// Total capacity and drive type of the volumes on a physical disk instance ("0 C: D:").
    pub fn disk_capacity(&self, instance: &str) -> (u64, &'static str) {
        let letters: Vec<String> = instance
            .split_whitespace()
            .skip(1)
            .map(|s| s.to_uppercase())
            .collect();
        let mut total = 0;
        let mut kind = "Disk";
        if let Some(info) = &self.info {
            for v in &info.volumes {
                let m = v.mount.to_uppercase();
                if letters.iter().any(|l| m.starts_with(l.as_str())) {
                    total += v.total;
                    kind = v.kind;
                }
            }
        }
        (total, kind)
    }
}

pub fn disk_title(instance: &str) -> String {
    let mut it = instance.split_whitespace();
    let idx = it.next().unwrap_or("?");
    let letters: Vec<&str> = it.collect();
    if letters.is_empty() {
        format!("Disk {idx}")
    } else {
        format!("Disk {idx} ({})", letters.join(", "))
    }
}

pub fn spawn_collector(rx: Receiver<Msg>, data: Arc<Mutex<Data>>, ctx: egui::Context) {
    std::thread::spawn(move || {
        while let Ok(msg) = rx.recv() {
            lock(&data).apply(msg);
            ctx.request_repaint();
            ctx.request_repaint_of(hud_id());
        }
    });
}

pub fn fmt_bytes(b: f64) -> String {
    const KB: f64 = 1024.0;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.1} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{b:.0} B")
    }
}

pub fn fmt_rate(bytes_per_sec: f64) -> String {
    format!("{}/s", fmt_bytes(bytes_per_sec))
}

/// Bytes/s shown as bits/s, like Task Manager.
pub fn fmt_bps(bytes_per_sec: f64) -> String {
    let bits = bytes_per_sec * 8.0;
    if bits >= 1e9 {
        format!("{:.2} Gbps", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1} Mbps", bits / 1e6)
    } else if bits >= 1e3 {
        format!("{:.0} Kbps", bits / 1e3)
    } else {
        format!("{bits:.0} bps")
    }
}

pub fn fmt_bps_short(bytes_per_sec: f64) -> String {
    let bits = bytes_per_sec * 8.0;
    if bits >= 1e9 {
        format!("{:.1}G", bits / 1e9)
    } else if bits >= 1e6 {
        format!("{:.1}M", bits / 1e6)
    } else if bits >= 1e3 {
        format!("{:.0}K", bits / 1e3)
    } else {
        format!("{bits:.0}")
    }
}

/// Link speed from a "Current Bandwidth" value (already in bits/s).
pub fn fmt_link(bits_per_sec: f64) -> String {
    if bits_per_sec >= 1e9 {
        format!("{} Gbps", trim_zero(bits_per_sec / 1e9))
    } else if bits_per_sec >= 1e6 {
        format!("{} Mbps", trim_zero(bits_per_sec / 1e6))
    } else {
        format!("{:.0} Kbps", bits_per_sec / 1e3)
    }
}

fn trim_zero(v: f64) -> String {
    let s = format!("{v:.1}");
    s.trim_end_matches(".0").to_string()
}

pub fn fmt_uptime(secs: u64) -> String {
    let d = secs / 86_400;
    let h = (secs % 86_400) / 3_600;
    let m = (secs % 3_600) / 60;
    let s = secs % 60;
    format!("{d}:{h:02}:{m:02}:{s:02}")
}

// Axis-label formatters (fn pointers used by `graphs::graph`).
pub fn f_percent(v: f32) -> String {
    format!("{v:.0}%")
}
pub fn f_bytes(v: f32) -> String {
    fmt_bytes(v as f64)
}
pub fn f_rate(v: f32) -> String {
    fmt_rate(v as f64)
}
pub fn f_bps(v: f32) -> String {
    fmt_bps(v as f64)
}
