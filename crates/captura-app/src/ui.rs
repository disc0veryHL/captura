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
    let t = ui.ctx().animate_bool(resp.id, *on);
    let bg = if *on { accent } else { ui.visuals().widgets.inactive.bg_fill.gamma_multiply(1.4) };
    ui.painter().rect_filled(rect, CornerRadius::same(11), bg.lerp_to_gamma(accent, t * 0.0));
    let x = rect.left() + 11.0 + t * 18.0;
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 8.0, Color32::WHITE);
    resp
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
    let galley = ui.painter().layout_no_wrap(text.to_string(), FontId::proportional(13.5), ink);
    let iw = if icon.is_some() { 22.0 } else { 0.0 };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(galley.size().x + 26.0 + iw, 32.0), Sense::click());
    let fill = if resp.hovered() { fill.gamma_multiply(1.08) } else { fill };
    ui.painter().rect_filled(rect, 9, fill);
    if let Some(b) = border { ui.painter().rect_stroke(rect, 9, Stroke::new(1.0, b), egui::StrokeKind::Inside); }
    let mut x = rect.left() + 13.0;
    if let Some(ic) = icon { icons::paint(ui.painter(), Rect::from_min_size(egui::pos2(x, rect.center().y - 8.0), Vec2::splat(16.0)), ic, ink); x += 22.0; }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Neutral button (panel colour, thin border).
pub fn plain(ui: &mut Ui, icon: Option<&str>, text: &str, core: &Core) -> egui::Response {
    button_styled(ui, icon, text, core.pal.panel2, core.pal.text, Some(core.pal.line2))
}

pub fn danger(ui: &mut Ui, text: &str, core: &Core) -> egui::Response {
    button_styled(ui, None, text, core.pal.danger.linear_multiply(0.2), core.pal.danger, Some(core.pal.danger.linear_multiply(0.5)))
}

pub fn section_label(ui: &mut Ui, text: &str, core: &Core) {
    ui.label(egui::RichText::new(text.to_uppercase()).size(11.0).strong().color(core.pal.text3));
}

/// A modal-style window centred in the viewport; returns false when closed.
pub fn modal(ctx: &egui::Context, pal: crate::theme::Palette, title: &str, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let mut open = true;
    let screen = ctx.screen_rect();
    egui::Area::new(egui::Id::new(("scrim", title))).order(egui::Order::Middle).fixed_pos(screen.min).show(ctx, |ui| {
        let (rect, resp) = ui.allocate_exact_size(screen.size(), Sense::click());
        ui.painter().rect_filled(rect, 0, Color32::from_black_alpha(140));
        if resp.clicked() { open = false; }
    });
    egui::Window::new(egui::RichText::new(title).size(16.0).strong()).order(egui::Order::Foreground).collapsible(false).resizable(false).open(&mut open)
        .anchor(Align2::CENTER_CENTER, [0.0, 0.0]).fixed_size([width, 0.0]).frame(egui::Frame::window(&ctx.style()).fill(pal.panel).corner_radius(16).inner_margin(18)).show(ctx, add);
    if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { open = false; }
    open
}
