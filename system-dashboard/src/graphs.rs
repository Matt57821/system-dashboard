//! Rolling 60-second series and the graphs drawn from them.

use crate::theme as t;
use eframe::egui::{
    pos2, vec2, Align2, Color32, FontId, Mesh, Painter, Pos2, Rect, RichText, Sense, Shape,
    Stroke, Ui,
};
use std::cell::Cell;
use std::collections::VecDeque;
use std::time::{Duration, Instant};

pub const WINDOW_SECS: f32 = 60.0;

// When scrolling smoothly the graph is drawn this far in the past, so the
// line can move continuously between real samples.
const SMOOTH_DELAY: f32 = 1.6;

thread_local! {
    static CLOCK: Cell<Option<Instant>> = Cell::new(None);
}

/// `Some(now)` scrolls the graphs continuously; `None` ends them at the latest sample.
pub fn set_clock(c: Option<Instant>) {
    CLOCK.with(|x| x.set(c));
}

fn clock() -> Option<Instant> {
    CLOCK.with(|x| x.get())
}

fn age_secs(reference: Instant, ts: Instant) -> f32 {
    if reference >= ts {
        reference.duration_since(ts).as_secs_f32()
    } else {
        -ts.duration_since(reference).as_secs_f32()
    }
}

#[derive(Default)]
pub struct Series {
    pts: VecDeque<(Instant, f32)>,
}

impl Series {
    pub fn push(&mut self, v: f32) {
        let now = Instant::now();
        self.pts.push_back((now, v));
        let keep = Duration::from_secs_f32(WINDOW_SECS + 8.0);
        while let Some(&(ts, _)) = self.pts.front() {
            if now.duration_since(ts) > keep {
                self.pts.pop_front();
            } else {
                break;
            }
        }
    }

    pub fn last(&self) -> f32 {
        self.pts.back().map(|p| p.1).unwrap_or(0.0)
    }

    pub fn peak(&self) -> f32 {
        self.pts.iter().map(|p| p.1).fold(0.0, f32::max)
    }

    /// The instant on the graph's right edge.
    pub fn reference(&self) -> Instant {
        let latest = self.pts.back().map(|p| p.0).unwrap_or_else(Instant::now);
        match clock() {
            Some(c) => c
                .checked_sub(Duration::from_secs_f32(SMOOTH_DELAY))
                .unwrap_or(c),
            None => latest,
        }
    }

    /// Value `age` seconds before `reference`, interpolated between samples.
    pub fn at_age(&self, reference: Instant, age: f32) -> Option<f32> {
        let mut prev: Option<(f32, f32)> = None;
        for (ts, v) in self.pts.iter() {
            let a = age_secs(reference, *ts);
            if let Some((pa, pv)) = prev {
                if pa >= age && a <= age {
                    let span = pa - a;
                    if span <= f32::EPSILON {
                        return Some(*v);
                    }
                    let f = (pa - age) / span;
                    return Some(pv + (*v - pv) * f);
                }
            }
            prev = Some((a, *v));
        }
        None
    }
}

pub struct Line<'a> {
    pub series: &'a Series,
    pub color: Color32,
    pub label: &'static str,
}

impl<'a> Line<'a> {
    pub fn new(series: &'a Series, color: Color32) -> Self {
        Self { series, color, label: "" }
    }
    pub fn named(series: &'a Series, color: Color32, label: &'static str) -> Self {
        Self { series, color, label }
    }
}

/// Round up to 1, 2, 5 or 10 times a power of ten, for axis maximums.
pub fn nice_ceil(v: f32) -> f32 {
    if v <= 0.0 {
        return 1.0;
    }
    let base = 10f32.powf(v.log10().floor());
    let f = v / base;
    let m = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    m * base
}

/// Grid, translucent fill and line for each series, clipped to `rect`.
pub fn panel(painter: &Painter, rect: Rect, lines: &[Line], max: f32, grid: bool, stroke_w: f32) {
    let p = painter.with_clip_rect(rect);
    let max = max.max(f32::EPSILON);

    if grid {
        for i in 1..10 {
            let y = rect.bottom() - rect.height() * i as f32 / 10.0;
            p.line_segment(
                [pos2(rect.left(), y), pos2(rect.right(), y)],
                Stroke::new(1.0_f32, t::GRID),
            );
        }
        for i in 1..6 {
            let x = rect.left() + rect.width() * i as f32 / 6.0;
            p.line_segment(
                [pos2(x, rect.top()), pos2(x, rect.bottom())],
                Stroke::new(1.0_f32, t::GRID),
            );
        }
    }

    let fill = if lines.len() > 1 { 0.10 } else { 0.16 };

    for line in lines {
        let pts = &line.series.pts;
        if pts.len() < 2 {
            continue;
        }
        let reference = line.series.reference();
        let coords: Vec<Pos2> = pts
            .iter()
            .map(|(ts, v)| {
                let age = age_secs(reference, *ts);
                pos2(
                    rect.right() - age / WINDOW_SECS * rect.width(),
                    rect.bottom() - (*v / max).clamp(0.0, 1.0) * rect.height(),
                )
            })
            .collect();

        let tint = line.color.gamma_multiply(fill);
        let mut mesh = Mesh::default();
        for w in coords.windows(2) {
            let (a, b) = (w[0], w[1]);
            let i = mesh.vertices.len() as u32;
            mesh.colored_vertex(a, tint);
            mesh.colored_vertex(b, tint);
            mesh.colored_vertex(pos2(b.x, rect.bottom()), tint);
            mesh.colored_vertex(pos2(a.x, rect.bottom()), tint);
            mesh.add_triangle(i, i + 1, i + 2);
            mesh.add_triangle(i, i + 2, i + 3);
        }
        p.add(mesh);
        p.add(Shape::line(coords, Stroke::new(stroke_w, line.color)));
    }
}

/// Full-size graph with a border, a title, the axis maximum and a hover read-out.
pub fn graph(ui: &mut Ui, height: f32, lines: &[Line], max: f32, title: &str, fmt: fn(f32) -> String) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter().clone();
    painter.rect_filled(rect, 3.0, t::INPUT);
    panel(&painter, rect.shrink(1.0), lines, max, true, 1.5);
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, t::BORDER));

    let font = FontId::proportional(12.0);
    painter.text(rect.left_top() + vec2(8.0, 6.0), Align2::LEFT_TOP, title, font.clone(), t::TEXT_WEAK);
    painter.text(rect.right_top() + vec2(-8.0, 6.0), Align2::RIGHT_TOP, fmt(max), font.clone(), t::TEXT_WEAK);
    painter.text(rect.left_bottom() + vec2(8.0, -6.0), Align2::LEFT_BOTTOM, "60 seconds", font.clone(), t::TEXT_WEAK);
    painter.text(rect.right_bottom() + vec2(-8.0, -6.0), Align2::RIGHT_BOTTOM, "0", font, t::TEXT_WEAK);

    if let Some(pos) = resp.hover_pos() {
        if rect.contains(pos) {
            hover_readout(&painter, rect, pos, lines, max, fmt);
        }
    }
}

fn hover_readout(p: &Painter, rect: Rect, pos: Pos2, lines: &[Line], max: f32, fmt: fn(f32) -> String) {
    if lines.is_empty() {
        return;
    }
    let inner = rect.shrink(1.0);
    let x = pos.x.clamp(inner.left(), inner.right());
    let age = ((inner.right() - x) / inner.width() * WINDOW_SECS).max(0.0);
    p.line_segment(
        [pos2(x, inner.top()), pos2(x, inner.bottom())],
        Stroke::new(1.0_f32, t::TEXT_WEAK.gamma_multiply(0.6)),
    );

    let mut rows: Vec<(Color32, String)> = Vec::new();
    for l in lines {
        let reference = l.series.reference();
        if let Some(v) = l.series.at_age(reference, age) {
            let y = inner.bottom() - (v / max.max(f32::EPSILON)).clamp(0.0, 1.0) * inner.height();
            p.circle_filled(pos2(x, y), 3.5, l.color);
            let text = if l.label.is_empty() {
                fmt(v)
            } else {
                format!("{}  {}", l.label, fmt(v))
            };
            rows.push((l.color, text));
        }
    }
    if rows.is_empty() {
        return;
    }

    let font = FontId::proportional(12.5);
    let head = format!("{age:.0}s ago");
    let mut w = p.layout_no_wrap(head.clone(), font.clone(), t::TEXT_WEAK).size().x;
    for (c, s) in &rows {
        w = w.max(p.layout_no_wrap(s.clone(), font.clone(), *c).size().x + 14.0);
    }
    let bw = w + 20.0;
    let bh = (rows.len() as f32 + 1.0) * 18.0 + 12.0;
    let bx = if x + 14.0 + bw < rect.right() { x + 14.0 } else { x - 14.0 - bw };
    let by = (pos.y - bh / 2.0).clamp(rect.top() + 4.0, (rect.bottom() - bh - 4.0).max(rect.top() + 4.0));
    let b = Rect::from_min_size(pos2(bx, by), vec2(bw, bh));
    p.rect_filled(b, 3.0, t::SURFACE_HI);
    p.rect_stroke(b, 3.0, Stroke::new(1.0_f32, t::BORDER));
    p.text(pos2(b.left() + 10.0, b.top() + 6.0), Align2::LEFT_TOP, head, font.clone(), t::TEXT_WEAK);
    for (i, (c, s)) in rows.iter().enumerate() {
        let y = b.top() + 6.0 + (i as f32 + 1.0) * 18.0;
        p.circle_filled(pos2(b.left() + 14.0, y + 8.0), 3.0, *c);
        p.text(pos2(b.left() + 24.0, y), Align2::LEFT_TOP, s, font.clone(), t::TEXT);
    }
}

pub fn legend(ui: &mut Ui, items: &[(&str, Color32)]) {
    ui.horizontal(|ui| {
        for (label, color) in items {
            let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, *color);
            ui.label(RichText::new(*label).size(12.5).color(t::TEXT_WEAK));
            ui.add_space(8.0);
        }
    });
}
