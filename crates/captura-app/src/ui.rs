//! Small shared widgets: toasts, toggle switch, segmented control, buttons.

use crate::core::Core;
use crate::icons;
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, Ui, Vec2};

/// Toasts at the bottom centre of the current viewport.
pub fn paint_toasts(ctx: &egui::Context, core: &mut Core) {
    if core.toasts.is_empty() { return; }
    let mut run: Option<usize> = None;
    egui::Area::new(egui::Id::new("toasts")).order(egui::Order::Tooltip).anchor(Align2::CENTER_BOTTOM, [0.0, -78.0]).interactable(true).show(ctx, |ui| {
        for (i, t) in core.toasts.iter().enumerate() {
            let a = ui.ctx().animate_bool_with_time(egui::Id::new(("toast_a", &t.text)), true, 0.2);
            ui.set_opacity(a);
            egui::Frame::new().fill(core.pal.panel2).stroke(Stroke::new(1.0, core.pal.line2)).corner_radius(12).inner_margin(egui::Margin::symmetric(16, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&t.text);
                    if let Some((label, _)) = &t.action { if ui.link(label).clicked() { run = Some(i); } }
                });
            });
            ui.add_space(6.0);
        }
    });
    if let Some(i) = run { let t = core.toasts.remove(i); if let Some((_, f)) = t.action { f(core); } }
}

pub fn switch(ui: &mut Ui, on: &mut bool, accent: Color32) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), Sense::click());
    if resp.clicked() { *on = !*on; resp.mark_changed(); }
    let t = ui.ctx().animate_bool_with_time(resp.id, *on, 0.15);
    // off colour = the old `--line-2`; ui.visuals has no handle on the palette here, so derive it
    let off = if ui.visuals().dark_mode { Color32::from_rgb(0x32, 0x37, 0x45) } else { Color32::from_rgb(0xcd, 0xd1, 0xdc) };
    ui.painter().rect_filled(rect, CornerRadius::same(11), off.lerp_to_gamma(accent, t));
    let x = rect.left() + 11.0 + t * 18.0;
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Segmented control in the settings style: bordered track, raised active segment.
pub fn seg2<T: PartialEq + Copy>(ui: &mut Ui, cur: T, items: &[(T, String)], pal: crate::theme::Palette) -> Option<T> {
    let mut out = None;
    egui::Frame::new().fill(pal.panel2).stroke(Stroke::new(1.0, pal.line)).corner_radius(10).inner_margin(3).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        // explicit LTR at the exact content width: rows place controls right-to-left (which would reverse the segments),
        // and a plain with_layout would stretch the frame over all the free width
        let widths: Vec<f32> = items.iter().map(|(_, l)| ui.painter().layout_no_wrap(l.clone(), FontId::proportional(14.0), pal.text).size().x + 24.0).collect();
        let total = widths.iter().sum::<f32>() + 2.0 * (items.len().saturating_sub(1)) as f32;
        ui.allocate_ui_with_layout(Vec2::new(total, 29.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            for ((v, label), w) in items.iter().zip(&widths) {
                let on = *v == cur;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(*w, 29.0), Sense::click());
                let a = ui.ctx().animate_bool_with_time(resp.id, on, 0.15);
                if a > 0.0 {
                    ui.painter().rect_filled(rect.translate(Vec2::new(0.0, 1.0)), 8, Color32::from_black_alpha((50.0 * a) as u8));
                    ui.painter().rect_filled(rect, 8, pal.panel.gamma_multiply(a));
                }
                let col = if on { pal.text } else if resp.hovered() { pal.text } else { pal.text2 };
                ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(14.0), col);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !on { out = Some(*v); }
            }
        });
    });
    out
}

/// Segmented control; returns the chosen value when it changed.
pub fn seg<T: PartialEq + Copy>(ui: &mut Ui, cur: T, items: &[(T, String)], accent: Color32) -> Option<T> {
    let mut out = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (v, label) in items {
            let on = *v == cur;
            let galley = ui.painter().layout_no_wrap(label.clone(), FontId::proportional(13.0), Color32::WHITE);
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 28.0), Sense::click());
            let fill = if on { accent.linear_multiply(0.22) } else if resp.hovered() { ui.visuals().widgets.hovered.weak_bg_fill } else { Color32::TRANSPARENT };
            ui.painter().rect_filled(rect, 8, fill);
            let col = if on { ui.visuals().strong_text_color() } else { ui.visuals().text_color() };
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), col);
            if resp.clicked() && !on { out = Some(*v); }
        }
    });
    out
}

/// Accent-filled primary button with an optional icon.
pub fn primary(ui: &mut Ui, icon: Option<&str>, text: &str, core: &Core) -> egui::Response {
    button_styled(ui, icon, text, core.pal.accent, core.pal.accent_ink, None)
}

pub fn button_styled(ui: &mut Ui, icon: Option<&str>, text: &str, fill: Color32, ink: Color32, border: Option<Color32>) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), crate::theme::semi(14.0), ink);
    let iw = if icon.is_some() { 26.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 30.0 + iw, 38.0), Sense::click());
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    let fill = fill.gamma_multiply(1.0 + 0.08 * hov);
    ui.painter().rect_filled(rect, 10, fill);
    if let Some(b) = border { ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, b), egui::StrokeKind::Inside); }
    let mut x = rect.left() + 14.0;
    if let Some(ic) = icon { icons::paint(ui.painter(), Rect::from_min_size(egui::pos2(x, rect.center().y - 9.0), Vec2::splat(18.0)), ic, ink); x += 26.0; }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Neutral button (panel colour, thin border).
pub fn plain(ui: &mut Ui, icon: Option<&str>, text: &str, core: &Core) -> egui::Response {
    button_styled(ui, icon, text, core.pal.panel2, core.pal.text, Some(core.pal.line2))
}

/// `.btn.sm`: 5x10 padding, 13 px, radius 8, panel-2 fill with a line-2 border (`ghost`: no fill, no border).
pub fn small(ui: &mut Ui, text: &str, core: &Core, ghost: bool) -> egui::Response {
    let pal = core.pal;
    let galley = ui.painter().layout_no_wrap(text.to_string(), crate::theme::semi(13.0), pal.text);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 22.0, 28.0), Sense::click());
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    if ghost { if hov > 0.0 { ui.painter().rect_filled(rect, 8, pal.hover().gamma_multiply(hov)); } }
    else {
        ui.painter().rect_filled(rect, 8, pal.panel2);
        ui.painter().rect_stroke(rect, 8, Stroke::new(1.0, pal.line2.lerp_to_gamma(pal.text3, hov)), egui::StrokeKind::Inside);
    }
    ui.painter().galley(egui::pos2(rect.left() + 11.0, rect.center().y - galley.size().y / 2.0), galley, pal.text);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `.select`: panel fill, line border, radius 10, chevron; opens a menu of `items`. Returns the picked value.
pub fn select<T: PartialEq + Clone>(ui: &mut Ui, id: &str, cur: &T, items: &[(T, String)], pal: crate::theme::Palette) -> Option<T> {
    let label = items.iter().find(|i| i.0 == *cur).map(|i| i.1.clone()).unwrap_or_default();
    let w = items.iter().map(|i| ui.painter().layout_no_wrap(i.1.clone(), FontId::proportional(14.0), pal.text).size().x).fold(0.0, f32::max) + 50.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 38.0), Sense::click());
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    ui.painter().rect_filled(rect, 10, pal.panel);
    ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, pal.line.lerp_to_gamma(pal.line2, hov)), egui::StrokeKind::Inside);
    ui.painter().text(egui::pos2(rect.left() + 11.0, rect.center().y), Align2::LEFT_CENTER, &label, FontId::proportional(14.0), pal.text);
    let c = egui::pos2(rect.right() - 17.0, rect.center().y);
    ui.painter().line(vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)], Stroke::new(1.6, pal.text));
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let mut out = None;
    egui::Popup::menu(&resp).id(egui::Id::new(("select", id))).show(|ui| {
        ui.set_min_width(w.max(160.0));
        for (v, l) in items {
            let (r, rr) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 32.0), Sense::click());
            if rr.hovered() { ui.painter().rect_filled(r, 8, pal.hover()); }
            if *v == *cur { icons::paint(ui.painter(), Rect::from_min_size(egui::pos2(r.left() + 8.0, r.center().y - 8.0), Vec2::splat(16.0)), "check", pal.accent); }
            ui.painter().text(egui::pos2(r.left() + 32.0, r.center().y), Align2::LEFT_CENTER, l, FontId::proportional(14.0), pal.text);
            if rr.clicked() { if *v != *cur { out = Some(v.clone()); } ui.close(); }
        }
    });
    out
}

/// `.pill`: tiny rounded status label.
pub fn pill(ui: &mut Ui, text: &str, fg: Color32, bg: Color32) {
    let g = ui.painter().layout_no_wrap(text.to_string(), crate::theme::semi(11.0), fg);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(g.size().x + 16.0, g.size().y + 2.0), Sense::hover());
    ui.painter().rect_filled(rect, 10, bg);
    ui.painter().galley(egui::pos2(rect.left() + 8.0, rect.center().y - g.size().y / 2.0), g, fg);
}

pub fn danger(ui: &mut Ui, text: &str, core: &Core) -> egui::Response {
    button_styled(ui, None, text, core.pal.danger.linear_multiply(0.2), core.pal.danger, Some(core.pal.danger.linear_multiply(0.5)))
}

/// Small caps heading (11 px, semibold, wide tracking like the CSS `letter-spacing: .08em`).
pub fn section_label(ui: &mut Ui, text: &str, core: &Core) {
    let spaced: String = text.to_uppercase().chars().flat_map(|c| [c, '\u{200A}']).collect();
    ui.label(egui::RichText::new(spaced).font(crate::theme::semi(11.0)).color(core.pal.text3));
}

/// Thin slider like the old topbar one: 4 px track, white thumb that grows while dragged.
pub fn slider_thin(ui: &mut Ui, v: &mut f32, lo: f32, hi: f32, step: f32, pal: crate::theme::Palette) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::new(110.0, 22.0), Sense::click_and_drag());
    if let Some(p) = resp.interact_pointer_pos() {
        if resp.dragged() || resp.clicked() {
            let t = ((p.x - rect.left() - 8.0) / (rect.width() - 16.0)).clamp(0.0, 1.0);
            let nv = ((lo + t * (hi - lo)) / step).round() * step;
            if (nv - *v).abs() > f32::EPSILON { *v = nv.clamp(lo, hi); resp.mark_changed(); }
        }
    }
    let t = ((*v - lo) / (hi - lo)).clamp(0.0, 1.0);
    let y = rect.center().y;
    ui.painter().rect_filled(Rect::from_min_max(egui::pos2(rect.left(), y - 2.0), egui::pos2(rect.right(), y + 2.0)), 2, pal.line2);
    let x = rect.left() + 8.0 + t * (rect.width() - 16.0);
    let grow = ui.ctx().animate_bool_with_time(resp.id, resp.dragged(), 0.1);
    ui.painter().circle_filled(egui::pos2(x, y + 1.0), 8.0 * (1.0 + 0.2 * grow), Color32::from_black_alpha(70));
    ui.painter().circle_filled(egui::pos2(x, y), 8.0 * (1.0 + 0.2 * grow), Color32::WHITE);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Pill-shaped search field with a leading magnifier; the border lights up on focus.
pub fn search_box(ui: &mut Ui, text: &mut String, hint: &str, id: egui::Id, width: f32, pal: crate::theme::Palette) -> egui::Response {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
    let focused = ui.memory(|m| m.has_focus(id));
    let f = ui.ctx().animate_bool_with_time(id.with("glow"), focused, 0.15);
    if f > 0.0 { ui.painter().rect_stroke(rect.expand(2.0 * f), 22, Stroke::new(4.0 * f, pal.accent.linear_multiply(0.2 * f)), egui::StrokeKind::Middle); }
    ui.painter().rect_filled(rect, 20, pal.panel);
    ui.painter().rect_stroke(rect, 20, Stroke::new(1.0, pal.line.lerp_to_gamma(pal.accent, f)), egui::StrokeKind::Inside);
    icons::paint(ui.painter(), Rect::from_min_size(rect.min + Vec2::new(12.0, 11.0), Vec2::splat(18.0)), "search", pal.text3);
    let inner = Rect::from_min_max(rect.min + Vec2::new(38.0, 0.0), rect.max - Vec2::new(14.0, 0.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)));
    child.add(egui::TextEdit::singleline(text).hint_text(egui::RichText::new(hint).color(pal.text3)).frame(false).desired_width(inner.width()).font(FontId::proportional(14.0)).id(id))
}

/// A modal-style window centred in the viewport; returns false when closed.
pub fn modal(ctx: &egui::Context, pal: crate::theme::Palette, title: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let mut open = true;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(("scrim", title))).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        let a = ui.ctx().animate_bool_with_time(egui::Id::new(("scrim_a", title)), true, 0.15);
        ui.painter().rect_filled(rect, 0, Color32::from_black_alpha((140.0 * a) as u8));
        if resp.clicked() { open = false; }
    });
    let mut close = false;
    egui::Window::new(title).title_bar(false).order(egui::Order::Foreground).collapsible(false).resizable(false)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0]).min_width(width).max_width(width).frame(egui::Frame::window(&ctx.style()).fill(pal.panel).corner_radius(18).inner_margin(egui::Margin { left: 22, right: 22, top: 14, bottom: 18 })).show(ctx, |ui| {
            let t = ui.label(egui::RichText::new(title).font(crate::theme::semi(18.0)));
            // the × glyph mirrors the title: as far from the right edge as the title is from the left, centred on the title line
            let icon = Rect::from_center_size(egui::pos2(ui.max_rect().right() - 6.0, t.rect.center().y), Vec2::splat(18.0));
            // the drawn × fills ~2/3 of its box, so the box sits 3 px into the margin to put the stroke on the 22 px line
            let hit = icon.expand(7.0);
            let r = ui.interact(hit, ui.id().with("modal_close"), Sense::click());
            let hov = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.15);
            // the hover square reaches into the dialog margin: paint on the layer, not the clipped content
            let lp = ui.ctx().layer_painter(ui.layer_id());
            if hov > 0.0 { lp.rect_filled(hit, 8, pal.hover().gamma_multiply(hov)); }
            icons::paint(&lp, icon, "close", pal.text2.lerp_to_gamma(pal.text, hov));
            if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { close = true; }
            // the old 34 px button row set the gap under the title; keep the body where it was
            ui.add_space(6.0 + (34.0 - t.rect.height()).max(0.0));
            add(ui);
        });
    if close { open = false; }
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { open = false; }
    open
}
