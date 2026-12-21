//! SVG icons of the old UI (24×24 grid, stroked) drawn with the egui painter.

use crate::icon_data::ICONS;
use eframe::egui::{self, epaint::PathStroke, Color32, Pos2, Rect, Shape, Stroke};
use kurbo::{BezPath, PathEl, Shape as _};
use std::collections::HashMap;
use std::sync::OnceLock;

enum Prim { Path(Vec<Vec<(f32, f32)>>), Fill(Vec<(f32, f32)>) }

fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let i = tag.find(&key)? + key.len();
    Some(tag[i..i + tag[i..].find('"')?].to_string())
}
fn num(tag: &str, name: &str) -> f64 { attr(tag, name).and_then(|v| v.parse().ok()).unwrap_or(0.0) }

fn flatten(p: &BezPath) -> Vec<Vec<(f32, f32)>> {
    let mut subs: Vec<Vec<(f32, f32)>> = vec![];
    kurbo::flatten(p.iter(), 0.05, |el| match el {
        PathEl::MoveTo(pt) => subs.push(vec![(pt.x as f32, pt.y as f32)]),
        PathEl::LineTo(pt) => { if let Some(s) = subs.last_mut() { s.push((pt.x as f32, pt.y as f32)); } }
        PathEl::ClosePath => { if let Some(s) = subs.last_mut() { if let Some(f) = s.first().copied() { s.push(f); } } }
        _ => {}
    });
    subs
}

fn parse(svg: &str) -> Vec<Prim> {
    let mut out = vec![];
    for tag in svg.split('<').filter(|t| !t.is_empty()) {
        let tag = format!(" {}", tag.trim_start());
        let name = tag.trim_start().split(|c: char| c.is_whitespace() || c == '/').next().unwrap_or("");
        let bez = match name {
            "path" => attr(&tag, "d").and_then(|d| BezPath::from_svg(&d).ok()),
            "circle" => Some(kurbo::Circle::new((num(&tag, "cx"), num(&tag, "cy")), num(&tag, "r")).to_path(0.01)),
            "ellipse" => Some(kurbo::Ellipse::new((num(&tag, "cx"), num(&tag, "cy")), (num(&tag, "rx"), num(&tag, "ry")), 0.0).to_path(0.01)),
            "rect" => {
                let (x, y, w, h, r) = (num(&tag, "x"), num(&tag, "y"), num(&tag, "width"), num(&tag, "height"), num(&tag, "rx"));
                Some(kurbo::RoundedRect::new(x, y, x + w, y + h, r).to_path(0.01))
            }
            _ => None,
        };
        if let Some(b) = bez {
            let subs = flatten(&b);
            if tag.contains("fill=\"currentColor\"") { for s in subs { out.push(Prim::Fill(s)); } } else { out.push(Prim::Path(subs)); }
        }
    }
    out
}

fn table() -> &'static HashMap<&'static str, Vec<Prim>> {
    static T: OnceLock<HashMap<&'static str, Vec<Prim>>> = OnceLock::new();
    T.get_or_init(|| ICONS.iter().map(|(k, v)| (*k, parse(v))).collect())
}

/// Draw icon `name` into `rect` (stroke scales with size; 1.8 on a 24 px grid like the CSS).
pub fn paint(painter: &egui::Painter, rect: Rect, name: &str, color: Color32) { paint_w(painter, rect, name, color, 1.8) }

/// Same as `paint` with a custom stroke width (on the 24 px grid).
pub fn paint_w(painter: &egui::Painter, rect: Rect, name: &str, color: Color32, width: f32) {
    let Some(prims) = table().get(name) else { return };
    let k = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - egui::vec2(12.0 * k, 12.0 * k);
    let map = |p: &(f32, f32)| Pos2::new(origin.x + p.0 * k, origin.y + p.1 * k);
    let stroke = Stroke::new((width * k).max(1.0), color);
    for prim in prims {
        match prim {
            Prim::Path(subs) => for s in subs {
                if s.len() >= 2 { painter.add(Shape::line(s.iter().map(map).collect(), PathStroke::new(stroke.width, stroke.color))); }
            },
            Prim::Fill(s) => { if s.len() >= 3 { painter.add(Shape::convex_polygon(s.iter().map(map).collect(), color, Stroke::NONE)); } }
        }
    }
}

/// Like `paint`, plus each outline filled as a fan from the icon centre (`fill: currentColor`; fine for star-shaped icons).
pub fn paint_filled(painter: &egui::Painter, rect: Rect, name: &str, color: Color32) {
    let Some(prims) = table().get(name) else { return };
    let k = rect.width().min(rect.height()) / 24.0;
    let origin = rect.center() - egui::vec2(12.0 * k, 12.0 * k);
    let map = |p: &(f32, f32)| Pos2::new(origin.x + p.0 * k, origin.y + p.1 * k);
    for prim in prims {
        if let Prim::Path(subs) = prim { for s in subs {
            if s.len() < 3 { continue; }
            let mut m = egui::Mesh::default();
            m.colored_vertex(rect.center(), color);
            for p in s { m.colored_vertex(map(p), color); }
            for i in 1..s.len() as u32 { m.add_triangle(0, i, i + 1); }
            painter.add(Shape::mesh(m));
        } }
    }
    paint(painter, rect, name, color);
}

/// A square icon button; returns the response. `on` highlights it with the accent.
pub fn button(ui: &mut egui::Ui, name: &str, size: f32, tip: &str, on: bool, accent: Color32) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click());
    let hovered = resp.hovered();
    let h = ui.ctx().animate_bool_with_time(resp.id, hovered || on, 0.12);
    if h > 0.0 { ui.painter().rect_filled(rect, 10.0, if on { accent.linear_multiply(0.2) } else { ui.visuals().widgets.hovered.weak_bg_fill.gamma_multiply(h) }); }
    // `.icon-btn`: text-2 at rest, text on hover
    let rest = ui.visuals().widgets.noninteractive.fg_stroke.color;
    let col = if on { accent } else { rest.lerp_to_gamma(ui.visuals().strong_text_color(), h) };
    paint(ui.painter(), rect.shrink(if size >= 40.0 { size * 0.22 } else { (size - 18.0) / 2.0 }), name, col);
    if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_icon_parses_to_something() {
        for (k, _) in super::ICONS { assert!(!super::table()[k].is_empty(), "{k}"); }
    }
}
