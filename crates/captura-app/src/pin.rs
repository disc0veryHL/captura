//! Pinned screenshots: small borderless always-on-top windows. Drag to move, wheel to resize,
//! double click or Esc to close, right click for the menu.

use crate::core::Core;
use crate::i18n::tr;
use eframe::egui::{self, Color32, Pos2, Rect, TextureHandle, Vec2};
use image::RgbaImage;
use std::sync::Mutex;

static REQUESTS: Mutex<Vec<RgbaImage>> = Mutex::new(Vec::new());
pub fn request(img: RgbaImage) { REQUESTS.lock().unwrap().push(img); }
pub fn take_requests() -> Vec<RgbaImage> { std::mem::take(&mut *REQUESTS.lock().unwrap()) }

pub struct Pin { id: u64, img: RgbaImage, tex: Option<TextureHandle>, scale: f32, opacity: f32 }

impl Pin {
    pub fn new(id: u64, img: RgbaImage) -> Pin { Pin { id, img, tex: None, scale: 1.0, opacity: 1.0 } }

    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let size = Vec2::new(self.img.width() as f32, self.img.height() as f32) * self.scale;
        let b = egui::ViewportBuilder::default().with_title("Captura pin").with_decorations(false).with_taskbar(false).with_always_on_top().with_inner_size(size).with_resizable(false);
        let mut keep = true;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("pin", self.id)), b, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) { keep = false; return; }
            let tex = self.tex.get_or_insert_with(|| ctx.load_texture(format!("pin{}", self.id), crate::imgs::to_color(&self.img), egui::TextureOptions::LINEAR)).clone();
            egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
                let r = ui.max_rect();
                let resp = ui.interact(r, egui::Id::new("pin"), egui::Sense::click_and_drag());
                ui.painter().image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::from_white_alpha((self.opacity * 255.0) as u8));
                ui.painter().rect_stroke(r, 0, egui::Stroke::new(1.0, core.pal.accent), egui::StrokeKind::Inside);
                if resp.drag_started() { ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag); }
                if resp.double_clicked() { keep = false; }
                let dy = ui.input(|i| i.smooth_scroll_delta.y);
                if resp.hovered() && dy != 0.0 { self.scale = (self.scale * (1.0 + dy * 0.0015)).clamp(0.1, 4.0); }
                resp.context_menu(|ui| {
                    if ui.button(tr("Copy")).clicked() { crate::clip::copy_image(&self.img); ui.close(); }
                    if ui.button(tr("Opacity 100%")).clicked() { self.opacity = 1.0; ui.close(); }
                    if ui.button(tr("Opacity 60%")).clicked() { self.opacity = 0.6; ui.close(); }
                    if ui.button(tr("Opacity 30%")).clicked() { self.opacity = 0.3; ui.close(); }
                    if ui.button(tr("Close")).clicked() { keep = false; ui.close(); }
                });
            });
        });
        keep
    }
}
