//! The always-on-top HUD overlay: configuration, sizing, painting and preview.
//!
//! Opacity and rounded corners are applied natively by Windows (see `win.rs`);
//! the HUD itself simply paints an opaque card.

use crate::data::{fmt_bps_short, lock, Data};
use crate::graphs::{self, nice_ceil, Line};
use crate::theme as t;
use crate::win;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub const HUD_TITLE: &str = "System HUD";

#[derive(Clone, PartialEq)]
pub struct Config {
    pub enabled: bool,
    pub show_cpu: bool,
    pub show_mem: bool,
    pub show_gpu: bool,
    pub show_disk: bool,
    pub show_net: bool,
    pub horizontal: bool,
    pub graphs: bool,
    pub opacity: f32,
    pub scale: f32,
    pub locked: bool,
    pub click_through: bool,
    pub main_on_top: bool,
    pub smooth: bool,
    pub background: bool,
    pub pos: Option<(f32, f32)>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            enabled: false,
            show_cpu: true,
            show_mem: true,
            show_gpu: true,
            show_disk: false,
            show_net: true,
            horizontal: false,
            graphs: true,
            opacity: 0.85,
            scale: 1.0,
            locked: false,
            click_through: false,
            main_on_top: false,
            smooth: true,
            background: true,
            pos: None,
        }
    }
}

impl Config {
    fn path() -> Option<PathBuf> {
        std::env::var_os("APPDATA")
            .map(|d| PathBuf::from(d).join("system-dashboard").join("settings.cfg"))
    }

    pub fn load() -> Self {
        let mut c = Self::default();
        let Some(text) = Self::path().and_then(|p| std::fs::read_to_string(p).ok()) else {
            return c;
        };
        let (mut px, mut py) = (None, None);
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim();
            let b = v == "true";
            match k.trim() {
                "enabled" => c.enabled = b,
                "show_cpu" => c.show_cpu = b,
                "show_mem" => c.show_mem = b,
                "show_gpu" => c.show_gpu = b,
                "show_disk" => c.show_disk = b,
                "show_net" => c.show_net = b,
                "horizontal" => c.horizontal = b,
                "graphs" => c.graphs = b,
                "locked" => c.locked = b,
                "click_through" => c.click_through = b,
                "main_on_top" => c.main_on_top = b,
                "smooth" => c.smooth = b,
                "background" => c.background = b,
                "opacity" => {
                    if let Ok(x) = v.parse::<f32>() {
                        c.opacity = x.clamp(0.3, 1.0);
                    }
                }
                "scale" => {
                    if let Ok(x) = v.parse::<f32>() {
                        c.scale = x.clamp(0.7, 2.0);
                    }
                }
                "pos_x" => px = v.parse::<f32>().ok(),
                "pos_y" => py = v.parse::<f32>().ok(),
                _ => {}
            }
        }
        if let (Some(x), Some(y)) = (px, py) {
            c.pos = Some((x, y));
        }
        c
    }

    pub fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut s = String::new();
        let mut add = |k: &str, v: String| {
            s.push_str(k);
            s.push('=');
            s.push_str(&v);
            s.push('\n');
        };
        add("enabled", self.enabled.to_string());
        add("show_cpu", self.show_cpu.to_string());
        add("show_mem", self.show_mem.to_string());
        add("show_gpu", self.show_gpu.to_string());
        add("show_disk", self.show_disk.to_string());
        add("show_net", self.show_net.to_string());
        add("horizontal", self.horizontal.to_string());
        add("graphs", self.graphs.to_string());
        add("locked", self.locked.to_string());
        add("click_through", self.click_through.to_string());
        add("main_on_top", self.main_on_top.to_string());
        add("smooth", self.smooth.to_string());
        add("background", self.background.to_string());
        add("opacity", self.opacity.to_string());
        add("scale", self.scale.to_string());
        if let Some((x, y)) = self.pos {
            add("pos_x", x.to_string());
            add("pos_y", y.to_string());
        }
        let _ = std::fs::write(p, s);
    }

    fn count(&self) -> usize {
        [self.show_cpu, self.show_mem, self.show_gpu, self.show_disk, self.show_net]
            .iter()
            .filter(|b| **b)
            .count()
    }
}

/// Window size (in points) that fits the current configuration.
pub fn size(c: &Config) -> egui::Vec2 {
    let s = c.scale;
    let n = c.count();
    if n == 0 {
        return vec2(210.0 * s, 52.0 * s);
    }
    let pad = 14.0 * s;
    if c.horizontal {
        let cell_w = (if c.graphs { 142.0 } else { 120.0 }) * s;
        let gap = 12.0 * s;
        let w = pad * 2.0 + n as f32 * cell_w + (n as f32 - 1.0) * gap;
        let h = pad * 2.0 + (if c.graphs { 52.0 } else { 22.0 }) * s;
        vec2(w, h)
    } else {
        let row_h = (if c.graphs { 32.0 } else { 24.0 }) * s;
        let gap = 5.0 * s;
        let w = (if c.graphs { 244.0 } else { 184.0 }) * s;
        let h = pad * 2.0 + n as f32 * row_h + (n as f32 - 1.0) * gap;
        vec2(w, h)
    }
}

struct Item<'a> {
    label: &'static str,
    color: Color32,
    value: String,
    vcolor: Color32,
    lines: Vec<Line<'a>>,
    max: f32,
}

/// Value colour that warms up as load rises.
fn heat(p: f32) -> Color32 {
    if p >= 90.0 {
        t::RED
    } else if p >= 70.0 {
        t::AMBER
    } else {
        t::TEXT
    }
}

fn build_items<'a>(c: &Config, d: &'a Data) -> Vec<Item<'a>> {
    let mut items = Vec::new();

    if c.show_cpu {
        let v = d.cpu.last();
        items.push(Item {
            label: "CPU",
            color: t::BLUE,
            value: format!("{v:.0}%"),
            vcolor: heat(v),
            lines: vec![Line::named(&d.cpu, t::BLUE, "CPU")],
            max: 100.0,
        });
    }

    if c.show_mem {
        let pct = if d.mem_total > 0 {
            d.mem_used as f64 / d.mem_total as f64 * 100.0
        } else {
            0.0
        };
        items.push(Item {
            label: "RAM",
            color: t::PURPLE,
            value: format!("{pct:.0}%"),
            vcolor: heat(pct as f32),
            lines: vec![Line::named(&d.mem, t::PURPLE, "RAM")],
            max: (d.mem_total as f32).max(1.0),
        });
    }

    if c.show_gpu {
        match d.gpus.iter().find(|g| g.active_seen) {
            Some(g) => {
                let v = g.util.last();
                items.push(Item {
                    label: "GPU",
                    color: t::ACCENT,
                    value: format!("{v:.0}%"),
                    vcolor: heat(v),
                    lines: vec![Line::named(&g.util, t::ACCENT, "GPU")],
                    max: 100.0,
                });
            }
            None => items.push(Item {
                label: "GPU",
                color: t::ACCENT,
                value: "n/a".to_string(),
                vcolor: t::TEXT_WEAK,
                lines: Vec::new(),
                max: 100.0,
            }),
        }
    }

    if c.show_disk {
        match d.disks.first() {
            Some(disk) => {
                let v = disk.active.last();
                items.push(Item {
                    label: "DSK",
                    color: t::GREEN,
                    value: format!("{v:.0}%"),
                    vcolor: heat(v),
                    lines: vec![Line::named(&disk.active, t::GREEN, "Disk")],
                    max: 100.0,
                });
            }
            None => items.push(Item {
                label: "DSK",
                color: t::GREEN,
                value: "n/a".to_string(),
                vcolor: t::TEXT_WEAK,
                lines: Vec::new(),
                max: 100.0,
            }),
        }
    }

    if c.show_net {
        let busiest = d.nics.iter().max_by(|a, b| {
            (a.recv.last() + a.send.last())
                .partial_cmp(&(b.recv.last() + b.send.last()))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        match busiest {
            Some(n) => {
                let max = nice_ceil(n.recv.peak().max(n.send.peak()).max(125_000.0));
                items.push(Item {
                    label: "NET",
                    color: t::CYAN,
                    value: format!(
                        "↓{} ↑{}",
                        fmt_bps_short(n.recv.last() as f64),
                        fmt_bps_short(n.send.last() as f64)
                    ),
                    vcolor: t::TEXT,
                    lines: vec![
                        Line::named(&n.recv, t::CYAN, "Down"),
                        Line::named(&n.send, t::AMBER, "Up"),
                    ],
                    max,
                });
            }
            None => items.push(Item {
                label: "NET",
                color: t::CYAN,
                value: "n/a".to_string(),
                vcolor: t::TEXT_WEAK,
                lines: Vec::new(),
                max: 1.0,
            }),
        }
    }

    items
}

fn paint_items(painter: &egui::Painter, rect: Rect, c: &Config, items: &[Item]) {
    let s = c.scale;
    let pad = 14.0 * s;

    if items.is_empty() {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "No metrics selected",
            FontId::proportional(13.0 * s),
            t::TEXT_WEAK,
        );
        return;
    }

    if c.horizontal {
        let gap = 12.0 * s;
        let n = items.len() as f32;
        let cell_w = (rect.width() - pad * 2.0 - (n - 1.0) * gap) / n;
        for (i, it) in items.iter().enumerate() {
            let x = rect.left() + pad + i as f32 * (cell_w + gap);
            let cell = Rect::from_min_size(pos2(x, rect.top() + pad), vec2(cell_w, rect.height() - pad * 2.0));

            painter.text(
                cell.left_top(),
                Align2::LEFT_TOP,
                it.label,
                FontId::proportional(12.0 * s),
                it.color,
            );
            let g = painter.layout_no_wrap(it.value.clone(), FontId::proportional(13.5 * s), it.vcolor);
            let w = g.size().x;
            painter.galley(pos2(cell.right() - w, cell.top() - 1.0 * s), g, it.vcolor);

            if c.graphs {
                let sp = Rect::from_min_max(pos2(cell.left(), cell.top() + 21.0 * s), cell.right_bottom());
                painter.rect_filled(sp, 3.0, Color32::from_black_alpha(45));
                graphs::panel(painter, sp, &it.lines, it.max, false, 1.5);
            }
        }
    } else {
        let gap = 5.0 * s;
        let row_h = (if c.graphs { 32.0 } else { 24.0 }) * s;
        for (i, it) in items.iter().enumerate() {
            let y = rect.top() + pad + i as f32 * (row_h + gap);
            let row = Rect::from_min_size(pos2(rect.left() + pad, y), vec2(rect.width() - pad * 2.0, row_h));

            painter.text(
                row.left_center(),
                Align2::LEFT_CENTER,
                it.label,
                FontId::proportional(12.5 * s),
                it.color,
            );
            let g = painter.layout_no_wrap(it.value.clone(), FontId::proportional(14.5 * s), it.vcolor);
            let w = g.size().x;
            painter.galley(pos2(row.right() - w, row.center().y - g.size().y / 2.0), g, it.vcolor);

            if c.graphs {
                let x0 = row.left() + 40.0 * s;
                let x1 = row.right() - w - 12.0 * s;
                if x1 - x0 > 16.0 {
                    let sp = Rect::from_min_max(pos2(x0, row.top() + 2.0 * s), pos2(x1, row.bottom() - 2.0 * s));
                    painter.rect_filled(sp, 3.0, Color32::from_black_alpha(45));
                    graphs::panel(painter, sp, &it.lines, it.max, false, 1.5);
                }
            }
        }
    }
}

/// Live preview used on the settings page (approximates opacity with a
/// translucent background over a colourful backdrop).
pub fn preview(ui: &mut egui::Ui, c: &Config, d: &Data) {
    let size = size(c);
    let pad = 22.0;
    let (outer, _) = ui.allocate_exact_size(
        vec2(ui.available_width().max(size.x + pad * 2.0), size.y + pad * 2.0),
        Sense::hover(),
    );
    let painter = ui.painter().clone();
    painter.rect_filled(outer, 3.0, Color32::from_rgb(0x4A, 0x55, 0x59));

    let rect = Rect::from_center_size(outer.center(), size);
    let alpha = (c.opacity.clamp(0.3, 1.0) * 255.0) as u8;
    painter.rect_filled(rect, 8.0, Color32::from_rgba_unmultiplied(0x12, 0x16, 0x17, alpha));
    painter.rect_stroke(rect, 8.0, Stroke::new(1.0_f32, t::BORDER));
    let items = build_items(c, d);
    paint_items(&painter.with_clip_rect(rect), rect, c, &items);
}

/// Body of the HUD window (runs as a deferred viewport callback).
pub fn draw(ctx: &egui::Context, data: &Arc<Mutex<Data>>, cfg_arc: &Arc<Mutex<Config>>) {
    graphs::set_clock(None); // the HUD redraws on new data only; no animation
    let c = lock(cfg_arc).clone();
    win::style_hud(HUD_TITLE, c.opacity, c.click_through);

    // Alt+F4 on the HUD just hides it.
    if ctx.input(|i| i.viewport().close_requested()) {
        {
            let mut g = lock(cfg_arc);
            g.enabled = false;
            g.save();
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
        return;
    }

    let mut hide = false;
    let mut toggle_lock = false;
    let mut toggle_click_through = false;
    let mut open_dash = false;
    let mut quit = false;

    {
        let d = lock(data);
        egui::CentralPanel::default()
            .frame(egui::Frame::none())
            .show(ctx, |ui| {
                let rect = ui.max_rect();
                let painter = ui.painter().clone();

                // Opaque card: Windows applies the opacity and rounds the corners.
                painter.rect_filled(rect, 0.0, t::BG);

                let items = build_items(&c, &d);
                paint_items(&painter, rect, &c, &items);

                let resp = ui.interact(rect, ui.id().with("hud_bg"), Sense::click_and_drag());
                if !c.locked && resp.is_pointer_button_down_on() && ctx.input(|i| i.pointer.primary_down()) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                }
                resp.context_menu(|ui| {
                    if ui.button("Open dashboard").clicked() {
                        open_dash = true;
                        ui.close_menu();
                    }
                    if ui.button("Hide HUD").clicked() {
                        hide = true;
                        ui.close_menu();
                    }
                    let lock_label = if c.locked { "Unlock position" } else { "Lock position" };
                    if ui.button(lock_label).clicked() {
                        toggle_lock = true;
                        ui.close_menu();
                    }
                    if ui.button("Click-through (undo in dashboard)").clicked() {
                        toggle_click_through = true;
                        ui.close_menu();
                    }
                    ui.separator();
                    if ui.button("Quit").clicked() {
                        quit = true;
                        ui.close_menu();
                    }
                });
            });
    }

    // Remember where the user dragged the HUD (only once the drag ends).
    if let Some(r) = ctx.input(|i| i.viewport().outer_rect) {
        let moved = match c.pos {
            Some((x, y)) => (x - r.min.x).abs() > 1.0 || (y - r.min.y).abs() > 1.0,
            None => true,
        };
        if moved && !ctx.input(|i| i.pointer.any_down()) {
            let mut g = lock(cfg_arc);
            g.pos = Some((r.min.x, r.min.y));
            g.save();
        }
    }

    if open_dash {
        win::open_dashboard();
    }
    if quit {
        win::quit_app();
    }

    if hide || toggle_lock || toggle_click_through {
        {
            let mut g = lock(cfg_arc);
            if hide {
                g.enabled = false;
            }
            if toggle_lock {
                g.locked = !g.locked;
            }
            if toggle_click_through {
                g.click_through = !g.click_through;
            }
            g.save();
        }
        if hide {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }
}
