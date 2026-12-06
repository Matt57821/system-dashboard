//! Background data collection.
//!
//! * CPU / memory / processes / uptime come from `sysinfo` (1 s tick).
//! * Disk, network and GPU figures come from Windows performance counters,
//!   read by running `typeperf` (ships with every Windows install). Each
//!   group runs in its own thread so a missing group can't break the others.

use std::collections::{BTreeSet, HashMap};
use std::process::{Command, Stdio};
use std::sync::mpsc::Sender;
use std::time::Duration;
use sysinfo::{DiskKind, Disks, System};

pub struct VolumeInfo {
    pub mount: String,
    pub total: u64,
    pub kind: &'static str,
}

pub struct StaticInfo {
    pub cpu_name: String,
    pub physical_cores: Option<usize>,
    pub logical: usize,
    pub volumes: Vec<VolumeInfo>,
}

pub struct Snapshot {
    pub cpu_total: f32,
    pub cpu_cores: Vec<f32>,
    pub cpu_mhz: u64,
    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_avail: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub processes: usize,
    pub uptime: u64,
}

pub struct GpuSample {
    pub luid: String,
    pub util: f32,
    pub dedicated: f64,
    pub shared: f64,
}

pub struct DiskSample {
    pub instance: String,
    pub active: f32,
    pub read: f64,
    pub write: f64,
    pub latency_ms: f32,
}

pub struct NicSample {
    pub name: String,
    pub recv: f64,
    pub send: f64,
    pub bandwidth: f64,
}

pub enum Msg {
    Static(StaticInfo),
    GpuNames(Vec<String>),
    Snap(Snapshot),
    Gpu(Vec<GpuSample>),
    Disk(Vec<DiskSample>),
    Net(Vec<NicSample>),
    PerfUnavailable(&'static str),
}

pub fn start(tx: Sender<Msg>, ctx: eframe::egui::Context) {
    spawn_system(tx.clone(), ctx.clone());
    spawn_gpu_names(tx.clone(), ctx.clone());
    spawn_perf(tx.clone(), ctx.clone(), "GPU", &GPU_COUNTERS, parse_gpu);
    spawn_perf(tx.clone(), ctx.clone(), "disk", &DISK_COUNTERS, parse_disk);
    spawn_perf(tx, ctx, "network", &NET_COUNTERS, parse_net);
}

fn spawn_system(tx: Sender<Msg>, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        let mut sys = System::new();
        sys.refresh_cpu();
        sys.refresh_memory();
        sys.refresh_processes();

        let disks = Disks::new_with_refreshed_list();
        let volumes: Vec<VolumeInfo> = disks
            .list()
            .iter()
            .map(|d| VolumeInfo {
                mount: d.mount_point().to_string_lossy().to_string(),
                total: d.total_space(),
                kind: match d.kind() {
                    DiskKind::SSD => "SSD",
                    DiskKind::HDD => "HDD",
                    _ => "Disk",
                },
            })
            .collect();

        let info = StaticInfo {
            cpu_name: sys
                .cpus()
                .first()
                .map(|c| c.brand().trim().to_string())
                .unwrap_or_default(),
            physical_cores: sys.physical_core_count(),
            logical: sys.cpus().len(),
            volumes,
        };
        if tx.send(Msg::Static(info)).is_err() {
            return;
        }
        ctx.request_repaint();

        let mut tick: u32 = 0;
        loop {
            std::thread::sleep(Duration::from_millis(1000));
            sys.refresh_cpu();
            sys.refresh_memory();
            if tick % 2 == 0 {
                sys.refresh_processes();
            }
            tick = tick.wrapping_add(1);

            let cpu_cores: Vec<f32> = sys.cpus().iter().map(|c| c.cpu_usage()).collect();
            let n = cpu_cores.len().max(1) as f32;
            let cpu_total = cpu_cores.iter().sum::<f32>() / n;
            let cpu_mhz = if sys.cpus().is_empty() {
                0
            } else {
                sys.cpus().iter().map(|c| c.frequency()).sum::<u64>() / sys.cpus().len() as u64
            };

            let snap = Snapshot {
                cpu_total,
                cpu_cores,
                cpu_mhz,
                mem_total: sys.total_memory(),
                mem_used: sys.used_memory(),
                mem_avail: sys.available_memory(),
                swap_total: sys.total_swap(),
                swap_used: sys.used_swap(),
                processes: sys.processes().len(),
                uptime: System::uptime(),
            };
            if tx.send(Msg::Snap(snap)).is_err() {
                return;
            }
            ctx.request_repaint();
        }
    });
}

#[cfg(windows)]
fn no_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}

#[cfg(not(windows))]
fn no_window(_cmd: &mut Command) {}

fn spawn_gpu_names(tx: Sender<Msg>, ctx: eframe::egui::Context) {
    std::thread::spawn(move || {
        let mut cmd = Command::new("powershell");
        cmd.args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "(Get-CimInstance Win32_VideoController).Name",
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
        no_window(&mut cmd);
        if let Ok(out) = cmd.output() {
            let names: Vec<String> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
            if !names.is_empty() {
                let _ = tx.send(Msg::GpuNames(names));
                ctx.request_repaint();
            }
        }
    });
}

struct Row {
    object: String,
    instance: String,
    counter: String,
    value: f64,
}

fn csv_fields(line: &str) -> Vec<String> {
    line.trim()
        .trim_matches('"')
        .split("\",\"")
        .map(|s| s.to_string())
        .collect()
}

/// `\\HOST\Object(instance)\Counter` → (object, instance, counter)
fn parse_path(path: &str) -> Option<(String, String, String)> {
    let rest = path.strip_prefix("\\\\")?;
    let idx = rest.find('\\')?;
    let rest = &rest[idx + 1..];
    let (obj_inst, counter) = rest.rsplit_once('\\')?;
    let open = obj_inst.find('(')?;
    let close = obj_inst.rfind(')')?;
    if close <= open {
        return None;
    }
    Some((
        obj_inst[..open].to_string(),
        obj_inst[open + 1..close].to_string(),
        counter.to_string(),
    ))
}

/// Run `typeperf <counters> -sc 1` once and parse the single CSV sample.
fn typeperf(counters: &[&str]) -> Option<Vec<Row>> {
    let mut cmd = Command::new("typeperf");
    for c in counters {
        cmd.arg(c);
    }
    cmd.args(["-sc", "1"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    no_window(&mut cmd);

    let out = cmd.output().ok()?;
    let text = String::from_utf8_lossy(&out.stdout).to_string();
    let mut lines = text.lines().filter(|l| l.starts_with('"'));
    let header = csv_fields(lines.next()?);
    let data = csv_fields(lines.next()?);

    let mut rows = Vec::new();
    for (name, val) in header.iter().zip(data.iter()).skip(1) {
        if let Some((object, instance, counter)) = parse_path(name) {
            rows.push(Row {
                object,
                instance,
                counter,
                value: val.trim().parse().unwrap_or(0.0),
            });
        }
    }
    Some(rows)
}

fn spawn_perf(
    tx: Sender<Msg>,
    ctx: eframe::egui::Context,
    label: &'static str,
    counters: &'static [&'static str],
    parse: fn(&[Row]) -> Msg,
) {
    std::thread::spawn(move || {
        let mut fails: u32 = 0;
        loop {
            match typeperf(counters) {
                Some(rows) if !rows.is_empty() => {
                    fails = 0;
                    if tx.send(parse(&rows)).is_err() {
                        return;
                    }
                    ctx.request_repaint();
                }
                _ => {
                    fails += 1;
                    if fails == 3 {
                        let _ = tx.send(Msg::PerfUnavailable(label));
                        ctx.request_repaint();
                    }
                    let wait = if fails > 3 { 10 } else { 2 };
                    std::thread::sleep(Duration::from_secs(wait));
                }
            }
        }
    });
}

static GPU_COUNTERS: [&str; 3] = [
    r"\GPU Engine(*)\Utilization Percentage",
    r"\GPU Adapter Memory(*)\Dedicated Usage",
    r"\GPU Adapter Memory(*)\Shared Usage",
];

fn luid_of(inst: &str) -> Option<String> {
    let start = inst.find("luid_")? + 5;
    let rest = &inst[start..];
    let end = rest.find("_phys").unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

fn parse_gpu(rows: &[Row]) -> Msg {
    // Per (adapter, engine type) sums; adapter utilization = busiest engine type.
    let mut util: HashMap<(String, String), f64> = HashMap::new();
    let mut mem: HashMap<String, (f64, f64)> = HashMap::new();

    for r in rows {
        if r.object.eq_ignore_ascii_case("GPU Engine") {
            if let (Some(luid), Some(i)) = (luid_of(&r.instance), r.instance.find("engtype_")) {
                let engine = r.instance[i + 8..].to_string();
                *util.entry((luid, engine)).or_insert(0.0) += r.value;
            }
        } else if r.object.eq_ignore_ascii_case("GPU Adapter Memory") {
            if let Some(luid) = luid_of(&r.instance) {
                let e = mem.entry(luid).or_insert((0.0, 0.0));
                if r.counter.eq_ignore_ascii_case("Dedicated Usage") {
                    e.0 = r.value;
                } else if r.counter.eq_ignore_ascii_case("Shared Usage") {
                    e.1 = r.value;
                }
            }
        }
    }

    let mut luids: BTreeSet<String> = mem.keys().cloned().collect();
    for (l, _) in util.keys() {
        luids.insert(l.clone());
    }

    let samples = luids
        .into_iter()
        .map(|luid| {
            let mut best = 0.0f64;
            for ((l, _), v) in util.iter() {
                if *l == luid && *v > best {
                    best = *v;
                }
            }
            let (dedicated, shared) = mem.get(&luid).copied().unwrap_or((0.0, 0.0));
            GpuSample {
                luid,
                util: best.min(100.0) as f32,
                dedicated,
                shared,
            }
        })
        .collect();
    Msg::Gpu(samples)
}

static DISK_COUNTERS: [&str; 4] = [
    r"\PhysicalDisk(*)\% Disk Time",
    r"\PhysicalDisk(*)\Disk Read Bytes/sec",
    r"\PhysicalDisk(*)\Disk Write Bytes/sec",
    r"\PhysicalDisk(*)\Avg. Disk sec/Transfer",
];

fn parse_disk(rows: &[Row]) -> Msg {
    let mut map: HashMap<String, DiskSample> = HashMap::new();
    for r in rows {
        if !r.object.eq_ignore_ascii_case("PhysicalDisk") || r.instance.eq_ignore_ascii_case("_Total") {
            continue;
        }
        let d = map.entry(r.instance.clone()).or_insert(DiskSample {
            instance: r.instance.clone(),
            active: 0.0,
            read: 0.0,
            write: 0.0,
            latency_ms: 0.0,
        });
        let c = r.counter.to_lowercase();
        if c.contains("% disk time") {
            d.active = r.value.clamp(0.0, 100.0) as f32;
        } else if c.contains("read bytes") {
            d.read = r.value;
        } else if c.contains("write bytes") {
            d.write = r.value;
        } else if c.contains("sec/transfer") {
            d.latency_ms = (r.value * 1000.0) as f32;
        }
    }
    let mut list: Vec<DiskSample> = map.into_values().collect();
    list.sort_by(|a, b| a.instance.cmp(&b.instance));
    Msg::Disk(list)
}

static NET_COUNTERS: [&str; 3] = [
    r"\Network Interface(*)\Bytes Received/sec",
    r"\Network Interface(*)\Bytes Sent/sec",
    r"\Network Interface(*)\Current Bandwidth",
];

fn is_real_nic(name: &str) -> bool {
    const BAD: &[&str] = &[
        "loopback",
        "isatap",
        "teredo",
        "pseudo",
        "6to4",
        "kernel debug",
        "wan miniport",
        "filter",
        "qos",
        "scheduler",
        "native mac",
        "wfp",
        "lightweight",
        "virtual switch",
    ];
    let n = name.to_lowercase();
    !BAD.iter().any(|b| n.contains(b))
}

fn parse_net(rows: &[Row]) -> Msg {
    let mut map: HashMap<String, NicSample> = HashMap::new();
    for r in rows {
        if !r.object.eq_ignore_ascii_case("Network Interface") || !is_real_nic(&r.instance) {
            continue;
        }
        let n = map.entry(r.instance.clone()).or_insert(NicSample {
            name: r.instance.clone(),
            recv: 0.0,
            send: 0.0,
            bandwidth: 0.0,
        });
        let c = r.counter.to_lowercase();
        if c.contains("received") {
            n.recv = r.value;
        } else if c.contains("sent") {
            n.send = r.value;
        } else if c.contains("bandwidth") {
            n.bandwidth = r.value;
        }
    }
    let mut list: Vec<NicSample> = map.into_values().filter(|n| n.bandwidth > 0.0).collect();
    list.sort_by(|a, b| a.name.cmp(&b.name));
    Msg::Net(list)
}
