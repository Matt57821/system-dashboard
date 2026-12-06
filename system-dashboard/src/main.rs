// No console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod data;
mod graphs;
mod hud;
mod sampler;
mod theme;
mod win;

use crate::data::*;
use crate::graphs::{nice_ceil, Line};
use crate::hud::Config;
use crate::theme as t;
use eframe::egui::{
    self, pos2, vec2, Align, Align2, FontId, Layout, Margin, Rect, RichText, Sense, Stroke,
};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const MAIN_TITLE: &str = "System Dashboard";

#[derive(Clone, PartialEq)]
enum Selected {
    Cpu,
    Memory,
    Disk(String),
    Net(String),
    Gpu(String),
    Hud,
}

#[derive(Clone, Copy, PartialEq)]
enum CpuMode {
    Overall,
    Logical,
}

struct App {
    data: Arc<Mutex<Data>>,
    cfg: Arc<Mutex<Config>>,
    selected: Selected,
    cpu_mode: CpuMode,
    hud_start_pos: Option<(f32, f32)>,
    init_done: bool,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let (tx, rx) = channel();
        let data = Arc::new(Mutex::new(Data::default()));
        let cfg = Arc::new(Mutex::new(Config::load()));
        sampler::start(tx, cc.egui_ctx.clone());
        win::tray_init(cc.egui_ctx.clone(), Arc::clone(&cfg));
        spawn_collector(rx, Arc::clone(&data), cc.egui_ctx.clone());
        let hud_start_pos = lock(&cfg).pos;
        Self {
            data,
            cfg,
            selected: Selected::Cpu,
            cpu_mode: CpuMode::Overall,
            hud_start_pos,
            init_done: false,
        }
    }

    fn selected_valid(&self, d: &Data) -> bool {
        match &self.selected {
            Selected::Cpu | Selected::Memory | Selected::Hud => true,
            Selected::Disk(i) => d.disks.iter().any(|x| &x.instance == i),
            Selected::Net(i) => d.nics.iter().any(|x| &x.name == i),
            Selected::Gpu(i) => d.visible_gpus().iter().any(|g| &g.luid == i),
        }
    }

    fn show_hud(&mut self, ctx: &egui::Context) {
        let c = lock(&self.cfg).clone();
        if !c.enabled {
            return;
        }
        let size = hud::size(&c);

        if self.hud_start_pos.is_none() {
            if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
                self.hud_start_pos = Some((m.x - size.x - 24.0, 24.0));
            }
        }

        let mut builder = egui::ViewportBuilder::default()
            .with_title(hud::HUD_TITLE)
            .with_inner_size(size)
            .with_decorations(false)
            .with_always_on_top()
            .with_resizable(false)
            .with_mouse_passthrough(c.click_through);
        if let Some((x, y)) = self.hud_start_pos {
            builder = builder.with_position(pos2(x, y));
        }

        let data = Arc::clone(&self.data);
        let cfg = Arc::clone(&self.cfg);
        ctx.show_viewport_deferred(hud_id(), builder, move |ctx, _class| {
            hud::draw(ctx, &data, &cfg);
        });
    }

    fn side_panel(&mut self, ui: &mut egui::Ui, d: &Data) {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;

                let sub = format!("{:.0}%  {:.2} GHz", d.cpu.last(), d.cpu_mhz as f64 / 1000.0);
                let clicked = tile(
                    ui,
                    self.selected == Selected::Cpu,
                    "CPU",
                    &sub,
                    &[Line::new(&d.cpu, t::BLUE)],
                    100.0,
                )
                .clicked();
                if clicked {
                    self.selected = Selected::Cpu;
                }

                let gb = 1024.0 * 1024.0 * 1024.0;
                let pct = if d.mem_total > 0 {
                    d.mem_used as f64 / d.mem_total as f64 * 100.0
                } else {
                    0.0
                };
                let sub = format!(
                    "{:.1}/{:.0} GB ({:.0}%)",
                    d.mem_used as f64 / gb,
                    d.mem_total as f64 / gb,
                    pct
                );
                let clicked = tile(
                    ui,
                    self.selected == Selected::Memory,
                    "Memory",
                    &sub,
                    &[Line::new(&d.mem, t::PURPLE)],
                    (d.mem_total as f32).max(1.0),
                )
                .clicked();
                if clicked {
                    self.selected = Selected::Memory;
                }

                for disk in &d.disks {
                    let (_, kind) = d.disk_capacity(&disk.instance);
                    let sub = format!("{}  {:.0}%", kind, disk.active.last());
                    let sel = self.selected == Selected::Disk(disk.instance.clone());
                    let clicked = tile(
                        ui,
                        sel,
                        &disk_title(&disk.instance),
                        &sub,
                        &[Line::new(&disk.active, t::GREEN)],
                        100.0,
                    )
                    .clicked();
                    if clicked {
                        self.selected = Selected::Disk(disk.instance.clone());
                    }
                }

                let labels = d.nic_labels();
                for (nic, label) in d.nics.iter().zip(labels.iter()) {
                    let sub = format!(
                        "S: {}  R: {}",
                        fmt_bps_short(nic.send.last() as f64),
                        fmt_bps_short(nic.recv.last() as f64)
                    );
                    let max = nice_ceil(nic.recv.peak().max(nic.send.peak()).max(125_000.0));
                    let sel = self.selected == Selected::Net(nic.name.clone());
                    let clicked = tile(
                        ui,
                        sel,
                        label,
                        &sub,
                        &[Line::new(&nic.recv, t::CYAN), Line::new(&nic.send, t::AMBER)],
                        max,
                    )
                    .clicked();
                    if clicked {
                        self.selected = Selected::Net(nic.name.clone());
                    }
                }

                for (i, g) in d.visible_gpus().into_iter().enumerate() {
                    let sub = format!("{:.0}%  ({})", g.util.last(), fmt_bytes(g.dedicated.last() as f64));
                    let sel = self.selected == Selected::Gpu(g.luid.clone());
                    let clicked = tile(
                        ui,
                        sel,
                        &format!("GPU {i}"),
                        &sub,
                        &[Line::new(&g.util, t::ACCENT)],
                        100.0,
                    )
                    .clicked();
                    if clicked {
                        self.selected = Selected::Gpu(g.luid.clone());
                    }
                }

                ui.add_space(8.0);
                ui.separator();
                let on = lock(&self.cfg).enabled;
                let clicked = plain_row(
                    ui,
                    self.selected == Selected::Hud,
                    "HUD overlay",
                    if on { "On" } else { "Off" },
                )
                .clicked();
                if clicked {
                    self.selected = Selected::Hud;
                }
            });
    }

    fn cpu_view(&mut self, ui: &mut egui::Ui, d: &Data, avail: f32) {
        let name = d.info.as_ref().map(|i| i.cpu_name.clone()).unwrap_or_default();
        header(ui, "CPU", &name);

        ui.horizontal(|ui| {
            ui.selectable_value(&mut self.cpu_mode, CpuMode::Overall, "Overall utilization");
            ui.selectable_value(&mut self.cpu_mode, CpuMode::Logical, "Logical processors");
        });
        ui.add_space(2.0);

        let gh = (avail - 230.0).clamp(160.0, 460.0);
        match self.cpu_mode {
            CpuMode::Overall => {
                graphs::graph(
                    ui,
                    gh,
                    &[Line::named(&d.cpu, t::BLUE, "CPU")],
                    100.0,
                    "% Utilization",
                    f_percent,
                );
            }
            CpuMode::Logical => {
                let n = d.cores.len().max(1);
                let cols = ((n as f32).sqrt().ceil() as usize).max(2);
                let gap = 6.0;
                let w = (ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32;
                let h = (w * 0.55).clamp(52.0, 100.0);
                for (ri, row) in d.cores.chunks(cols).enumerate() {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for (j, s) in row.iter().enumerate() {
                            let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
                            let p = ui.painter().clone();
                            p.rect_filled(rect, 3.0, t::INPUT);
                            graphs::panel(&p, rect.shrink(1.0), &[Line::new(s, t::BLUE)], 100.0, false, 1.2);
                            p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, t::BORDER));
                            p.text(
                                rect.left_top() + vec2(6.0, 4.0),
                                Align2::LEFT_TOP,
                                format!("{}", ri * cols + j),
                                FontId::proportional(11.5),
                                t::TEXT_WEAK,
                            );
                            p.text(
                                rect.right_top() + vec2(-6.0, 4.0),
                                Align2::RIGHT_TOP,
                                format!("{:.0}%", s.last()),
                                FontId::proportional(11.5),
                                t::TEXT_WEAK,
                            );
                        }
                    });
                }
            }
        }

        ui.add_space(10.0);
        let (physical, logical) = match &d.info {
            Some(i) => (
                i.physical_cores.map(|c| c.to_string()).unwrap_or_else(|| "-".into()),
                i.logical.to_string(),
            ),
            None => ("-".into(), "-".into()),
        };
        stats(
            ui,
            "cpu_stats",
            &[
                ("Utilization", format!("{:.0}%", d.cpu.last())),
                ("Speed", format!("{:.2} GHz", d.cpu_mhz as f64 / 1000.0)),
                ("Processes", d.processes.to_string()),
                ("Up time", fmt_uptime(d.uptime)),
                ("Cores", physical),
                ("Logical processors", logical),
            ],
            3,
        );
    }

    fn mem_view(&self, ui: &mut egui::Ui, d: &Data, avail: f32) {
        let total = d.mem_total as f64;
        header(ui, "Memory", &fmt_bytes(total));

        let gh = (avail - 270.0).clamp(160.0, 420.0);
        graphs::graph(
            ui,
            gh,
            &[Line::named(&d.mem, t::PURPLE, "In use")],
            (d.mem_total as f32).max(1.0),
            "Memory usage",
            f_bytes,
        );

        ui.add_space(8.0);
        ui.label(RichText::new("Memory composition").size(12.0).color(t::TEXT_WEAK));
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::hover());
        let frac = if total > 0.0 { (d.mem_used as f64 / total).clamp(0.0, 1.0) as f32 } else { 0.0 };
        let p = ui.painter();
        p.rect_filled(rect, 3.0, t::INPUT);
        p.rect_filled(
            Rect::from_min_size(rect.min, vec2(rect.width() * frac, rect.height())),
            3.0,
            t::PURPLE.gamma_multiply(0.8),
        );
        p.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, t::BORDER));
        graphs::legend(ui, &[("In use", t::PURPLE), ("Available", t::TEXT_WEAK)]);

        ui.add_space(6.0);
        let pct = if total > 0.0 { d.mem_used as f64 / total * 100.0 } else { 0.0 };
        stats(
            ui,
            "mem_stats",
            &[
                ("In use", fmt_bytes(d.mem_used as f64)),
                ("Available", fmt_bytes(d.mem_avail as f64)),
                ("Usage", format!("{pct:.0}%")),
                ("Total", fmt_bytes(total)),
                (
                    "Page file",
                    format!("{} / {}", fmt_bytes(d.swap_used as f64), fmt_bytes(d.swap_total as f64)),
                ),
            ],
            3,
        );
    }

    fn disk_view(&self, ui: &mut egui::Ui, d: &Data, avail: f32, instance: &str) {
        let Some(disk) = d.disks.iter().find(|x| x.instance == instance) else { return };
        let (cap, kind) = d.disk_capacity(instance);
        let sub = if cap > 0 { format!("{kind}, {}", fmt_bytes(cap as f64)) } else { kind.to_string() };
        header(ui, &disk_title(instance), &sub);

        let gh = (avail - 280.0).clamp(220.0, 480.0);
        graphs::graph(
            ui,
            gh * 0.5,
            &[Line::named(&disk.active, t::GREEN, "Active")],
            100.0,
            "Active time",
            f_percent,
        );
        ui.add_space(4.0);
        let max = nice_ceil(disk.read.peak().max(disk.write.peak()).max(1_048_576.0));
        graphs::graph(
            ui,
            gh * 0.5,
            &[
                Line::named(&disk.read, t::GREEN, "Read"),
                Line::named(&disk.write, t::AMBER, "Write"),
            ],
            max,
            "Disk transfer rate",
            f_rate,
        );
        graphs::legend(ui, &[("Read", t::GREEN), ("Write", t::AMBER)]);

        ui.add_space(4.0);
        stats(
            ui,
            "disk_stats",
            &[
                ("Active time", format!("{:.0}%", disk.active.last())),
                ("Average response time", format!("{:.1} ms", disk.latency_ms)),
                ("Capacity", if cap > 0 { fmt_bytes(cap as f64) } else { "-".into() }),
                ("Read speed", fmt_rate(disk.read.last() as f64)),
                ("Write speed", fmt_rate(disk.write.last() as f64)),
                ("Type", kind.to_string()),
            ],
            3,
        );
    }

    fn net_view(&self, ui: &mut egui::Ui, d: &Data, avail: f32, name: &str) {
        let Some(pos) = d.nics.iter().position(|n| n.name == name) else { return };
        let nic = &d.nics[pos];
        let labels = d.nic_labels();
        header(ui, &labels[pos], &nic.name);

        let gh = (avail - 230.0).clamp(160.0, 460.0);
        let max = nice_ceil(nic.recv.peak().max(nic.send.peak()).max(125_000.0));
        graphs::graph(
            ui,
            gh,
            &[
                Line::named(&nic.recv, t::CYAN, "Receive"),
                Line::named(&nic.send, t::AMBER, "Send"),
            ],
            max,
            "Throughput",
            f_bps,
        );
        graphs::legend(ui, &[("Receive", t::CYAN), ("Send", t::AMBER)]);

        ui.add_space(4.0);
        stats(
            ui,
            "net_stats",
            &[
                ("Send", fmt_bps(nic.send.last() as f64)),
                ("Receive", fmt_bps(nic.recv.last() as f64)),
                ("Link speed", fmt_link(nic.bandwidth)),
            ],
            3,
        );
    }

    fn gpu_view(&self, ui: &mut egui::Ui, d: &Data, avail: f32, luid: &str) {
        let visible = d.visible_gpus();
        let Some(idx) = visible.iter().position(|g| g.luid == luid) else { return };
        let g = visible[idx];
        let sub = if visible.len() == 1 { d.gpu_names.join(", ") } else { String::new() };
        header(ui, &format!("GPU {idx}"), &sub);

        let gh = (avail - 280.0).clamp(220.0, 480.0);
        graphs::graph(
            ui,
            gh * 0.55,
            &[Line::named(&g.util, t::ACCENT, "GPU")],
            100.0,
            "Utilization (busiest engine)",
            f_percent,
        );
        ui.add_space(4.0);
        let max = nice_ceil((g.dedicated.peak() * 1.2).max(512.0 * 1024.0 * 1024.0));
        graphs::graph(
            ui,
            gh * 0.45,
            &[Line::named(&g.dedicated, t::BLUE, "Dedicated")],
            max,
            "Dedicated GPU memory",
            f_bytes,
        );

        ui.add_space(4.0);
        stats(
            ui,
            "gpu_stats",
            &[
                ("Utilization", format!("{:.0}%", g.util.last())),
                ("Dedicated memory", fmt_bytes(g.dedicated.last() as f64)),
                ("Shared memory", fmt_bytes(g.shared)),
            ],
            3,
        );
        if visible.len() > 1 && !d.gpu_names.is_empty() {
            ui.add_space(6.0);
            weak(ui, &format!("Adapters: {}", d.gpu_names.join(", ")));
        }
    }

    fn hud_view(&mut self, ui: &mut egui::Ui, d: &Data, ctx: &egui::Context) {
        let mut c = lock(&self.cfg).clone();
        let before = c.clone();
        let mut reset = false;

        header(ui, "HUD overlay", "");
        ui.checkbox(&mut c.enabled, "Show HUD");
        ui.add_space(6.0);
        hud::preview(ui, &c, d);

        group(ui, "Show");
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut c.show_cpu, "CPU");
            ui.checkbox(&mut c.show_mem, "Memory");
            ui.checkbox(&mut c.show_gpu, "GPU");
            ui.checkbox(&mut c.show_disk, "Disk");
            ui.checkbox(&mut c.show_net, "Network");
        });

        group(ui, "Layout");
        ui.horizontal(|ui| {
            ui.selectable_value(&mut c.horizontal, false, "Vertical");
            ui.selectable_value(&mut c.horizontal, true, "Horizontal");
            ui.add_space(8.0);
            ui.checkbox(&mut c.graphs, "Mini graphs");
        });
        ui.spacing_mut().slider_width = 240.0;
        ui.horizontal(|ui| {
            ui.label("Opacity");
            ui.add(
                egui::Slider::new(&mut c.opacity, 0.3..=1.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Size      ");
            ui.add(
                egui::Slider::new(&mut c.scale, 0.7..=2.0)
                    .custom_formatter(|v, _| format!("{:.0}%", v * 100.0)),
            );
        });

        group(ui, "Behavior");
        ui.checkbox(&mut c.locked, "Lock position");
        ui.checkbox(&mut c.click_through, "Click-through");
        if c.click_through {
            weak(ui, "The HUD ignores the mouse. Turn this off to move it or use its menu.");
        }
        ui.checkbox(&mut c.background, "Keep running in the tray when this window is closed");
        ui.add_space(4.0);
        if ui.button("Reset position").clicked() {
            reset = true;
        }

        if reset {
            if let Some(m) = ctx.input(|i| i.viewport().monitor_size) {
                let sz = hud::size(&c);
                ctx.send_viewport_cmd_to(
                    hud_id(),
                    egui::ViewportCommand::OuterPosition(pos2(m.x - sz.x - 24.0, 24.0)),
                );
            }
        }
        if c != before {
            *lock(&self.cfg) = c.clone();
            c.save();
            ctx.request_repaint_of(hud_id());
        }
    }
}

fn weak(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.5).color(t::TEXT_WEAK));
}

fn group(ui: &mut egui::Ui, text: &str) {
    ui.add_space(10.0);
    ui.label(RichText::new(text).strong());
}

/// Title on the left, hardware name on the right.
fn header(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).size(22.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(subtitle).size(14.0).color(t::TEXT_WEAK));
        });
    });
    ui.add_space(4.0);
}

/// Label-over-value pairs in a grid.
fn stats(ui: &mut egui::Ui, id: &str, items: &[(&str, String)], cols: usize) {
    egui::Grid::new(id)
        .num_columns(cols)
        .spacing([44.0, 10.0])
        .show(ui, |ui| {
            for (i, (label, value)) in items.iter().enumerate() {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(RichText::new(*label).size(12.0).color(t::TEXT_WEAK));
                    ui.label(RichText::new(value.as_str()).size(18.0));
                });
                if (i + 1) % cols == 0 {
                    ui.end_row();
                }
            }
        });
}

/// Sidebar entry: sparkline, name, one line of live numbers.
fn tile(
    ui: &mut egui::Ui,
    selected: bool,
    title: &str,
    subtitle: &str,
    lines: &[Line],
    max: f32,
) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::click());
    let p = ui.painter().clone();

    if selected {
        p.rect_filled(rect, 4.0, t::SURFACE);
    } else if resp.hovered() {
        p.rect_filled(rect, 4.0, t::SURFACE_HI.gamma_multiply(0.5));
    }

    let spark = Rect::from_min_size(rect.min + vec2(8.0, 9.0), vec2(72.0, 40.0));
    p.rect_filled(spark, 2.0, t::INPUT);
    graphs::panel(&p, spark, lines, max, false, 1.2);
    p.rect_stroke(spark, 2.0, Stroke::new(1.0_f32, t::BORDER));

    let clipped = p.with_clip_rect(rect.shrink2(vec2(4.0, 0.0)));
    let tx = spark.right() + 10.0;
    clipped.text(pos2(tx, rect.top() + 11.0), Align2::LEFT_TOP, title, FontId::proportional(14.0), t::TEXT);
    clipped.text(pos2(tx, rect.top() + 32.0), Align2::LEFT_TOP, subtitle, FontId::proportional(12.0), t::TEXT_WEAK);

    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

/// Sidebar entry without a graph.
fn plain_row(ui: &mut egui::Ui, selected: bool, title: &str, value: &str) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let p = ui.painter().clone();
    if selected {
        p.rect_filled(rect, 4.0, t::SURFACE);
    } else if resp.hovered() {
        p.rect_filled(rect, 4.0, t::SURFACE_HI.gamma_multiply(0.5));
    }
    p.text(pos2(rect.left() + 10.0, rect.center().y), Align2::LEFT_CENTER, title, FontId::proportional(14.0), t::TEXT);
    p.text(pos2(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, value, FontId::proportional(12.5), t::TEXT_WEAK);
    if resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    resp
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let smooth = lock(&self.cfg).smooth;
        graphs::set_clock(if smooth { Some(Instant::now()) } else { None });
        win::style_main(MAIN_TITLE);

        // With the HUD running, closing the window hides it to the tray instead of quitting.
        if ctx.input(|i| i.viewport().close_requested()) {
            let c = lock(&self.cfg).clone();
            if c.enabled && c.background {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
                win::tray_add();
            }
        }

        if !self.init_done {
            self.init_done = true;
            if lock(&self.cfg).main_on_top {
                ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
            }
        }

        let data = Arc::clone(&self.data);
        let d = lock(&data);

        if !self.selected_valid(&d) {
            self.selected = Selected::Cpu;
        }

        self.show_hud(ctx);

        egui::TopBottomPanel::bottom("footer")
            .exact_height(32.0)
            .frame(
                egui::Frame::none()
                    .fill(t::SIDEBAR)
                    .inner_margin(Margin::symmetric(14.0, 0.0)),
            )
            .show(ctx, |ui| {
                ui.horizontal_centered(|ui| {
                    if !d.perf_unavailable.is_empty() {
                        ui.label(
                            RichText::new(format!(
                                "No data for: {} (needs English-language Windows)",
                                d.perf_unavailable.join(", ")
                            ))
                            .size(12.5)
                            .color(t::AMBER),
                        );
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let mut v = smooth;
                        let was = v;
                        ui.checkbox(&mut v, "Smooth graphs");
                        if v != was {
                            let mut g = lock(&self.cfg);
                            g.smooth = v;
                            g.save();
                        }

                        ui.add_space(10.0);
                        let mut on_top = lock(&self.cfg).main_on_top;
                        let was = on_top;
                        ui.checkbox(&mut on_top, "Always on top");
                        if on_top != was {
                            {
                                let mut g = lock(&self.cfg);
                                g.main_on_top = on_top;
                                g.save();
                            }
                            let level = if on_top {
                                egui::WindowLevel::AlwaysOnTop
                            } else {
                                egui::WindowLevel::Normal
                            };
                            ctx.send_viewport_cmd(egui::ViewportCommand::WindowLevel(level));
                        }

                        ui.add_space(10.0);
                        let mut hud_on = lock(&self.cfg).enabled;
                        let was = hud_on;
                        ui.checkbox(&mut hud_on, "HUD overlay");
                        if hud_on != was {
                            let mut g = lock(&self.cfg);
                            g.enabled = hud_on;
                            g.save();
                        }
                    });
                });
            });

        egui::SidePanel::left("side")
            .resizable(false)
            .exact_width(270.0)
            .frame(
                egui::Frame::none()
                    .fill(t::SIDEBAR)
                    .inner_margin(Margin::same(10.0)),
            )
            .show(ctx, |ui| self.side_panel(ui, &d));

        egui::CentralPanel::default()
            .frame(
                egui::Frame::none()
                    .fill(t::BG)
                    .inner_margin(Margin::symmetric(22.0, 16.0)),
            )
            .show(ctx, |ui| {
                let avail = ui.available_height();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.selected.clone() {
                        Selected::Cpu => self.cpu_view(ui, &d, avail),
                        Selected::Memory => self.mem_view(ui, &d, avail),
                        Selected::Disk(i) => self.disk_view(ui, &d, avail, &i),
                        Selected::Net(i) => self.net_view(ui, &d, avail, &i),
                        Selected::Gpu(i) => self.gpu_view(ui, &d, avail, &i),
                        Selected::Hud => self.hud_view(ui, &d, ctx),
                    });
            });

        let next = if smooth { Duration::from_millis(33) } else { Duration::from_secs(2) };
        ctx.request_repaint_after(next);
    }
}

fn main() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 720.0])
            .with_min_inner_size([820.0, 540.0])
            .with_title(MAIN_TITLE),
        ..Default::default()
    };
    eframe::run_native(
        MAIN_TITLE,
        options,
        Box::new(|cc| {
            theme::setup_fonts(&cc.egui_ctx);
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(App::new(cc)))
        }),
    )
}
