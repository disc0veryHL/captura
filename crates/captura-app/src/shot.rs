//! Screenshot editor: annotate, blur, crop; save over the capture, save a copy, copy, pin.

use crate::annot::{self, Ann, Kind};
use crate::core::Core;
use crate::i18n::tr;
use crate::{icons, ui};
use captura_core::Photo;
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};
use image::RgbaImage;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq)]
enum Tool { Select, Draw(Kind), Crop }

const TOOLS: &[(&str, &str, Tool, &str)] = &[
    ("sx.select", "tool_select", Tool::Select, "Select / move"), ("sx.rect", "tool_rect", Tool::Draw(Kind::Rect), "Rectangle"), ("sx.ellipse", "tool_ellipse", Tool::Draw(Kind::Ellipse), "Ellipse"),
    ("sx.line", "tool_line", Tool::Draw(Kind::Line), "Line"), ("sx.arrow", "tool_arrow", Tool::Draw(Kind::Arrow), "Arrow"), ("sx.pen", "tool_pen", Tool::Draw(Kind::Pen), "Freehand"),
    ("sx.text", "tool_text", Tool::Draw(Kind::Text), "Text"), ("sx.balloon", "tool_balloon", Tool::Draw(Kind::Balloon), "Speech balloon"), ("sx.step", "tool_step", Tool::Draw(Kind::Step), "Step number"),
    ("sx.highlight", "tool_highlight", Tool::Draw(Kind::Highlight), "Highlight"), ("sx.blur", "tool_blur", Tool::Draw(Kind::Blur), "Blur"), ("sx.pixelate", "tool_pixelate", Tool::Draw(Kind::Pixelate), "Pixelate"),
    ("sx.magnify", "tool_magnify", Tool::Draw(Kind::Magnify), "Magnify"), ("sx.spotlight", "tool_spotlight", Tool::Draw(Kind::Spotlight), "Spotlight"), ("sx.eraser", "tool_eraser", Tool::Draw(Kind::Eraser), "Smart eraser"),
    ("sx.crop", "tool_crop", Tool::Crop, "Crop"),
];
const COLORS: [[u8; 4]; 8] = [[255, 59, 48, 255], [255, 149, 0, 255], [255, 204, 0, 255], [52, 199, 89, 255], [10, 132, 255, 255], [176, 124, 255, 255], [255, 255, 255, 255], [20, 20, 20, 255]];

pub struct ShotEditor {
    id: u64,
    photo: Photo,
    base: Option<RgbaImage>,
    loading: Option<Receiver<Option<RgbaImage>>>,
    anns: Vec<Ann>,
    undo: Vec<(Vec<Ann>, Option<(u32, u32, u32, u32)>)>,
    redo: Vec<(Vec<Ann>, Option<(u32, u32, u32, u32)>)>,
    crop: Option<(u32, u32, u32, u32)>,
    tool: Tool,
    color: [u8; 4],
    width: f32,
    fill: bool,
    font: f32,
    sel: Option<usize>,
    drawing: bool,
    moving: bool,
    tex: Option<TextureHandle>,
    dirty: bool,
    zoom: Option<f32>,
    pan: Vec2,
    crop_drag: Option<Pos2>,
    dirty_doc: bool,
    confirm_close: bool,
    close: bool,
}

impl ShotEditor {
    pub fn id(&self) -> u64 { self.id }

    pub fn new(id: u64, photo: Photo) -> ShotEditor {
        let (tx, rx) = channel();
        let path = photo.path.clone();
        std::thread::spawn(move || { let _ = tx.send(image::open(&path).ok().map(|i| i.to_rgba8())); });
        ShotEditor {
            id, photo, base: None, loading: Some(rx), anns: vec![], undo: vec![], redo: vec![], crop: None, tool: Tool::Draw(Kind::Rect), color: COLORS[0], width: 4.0, fill: false, font: 28.0,
            sel: None, drawing: false, moving: false, tex: None, dirty: true, zoom: None, pan: Vec2::ZERO, crop_drag: None, dirty_doc: false, confirm_close: false, close: false,
        }
    }

    fn push_undo(&mut self) { self.undo.push((self.anns.clone(), self.crop)); self.redo.clear(); self.dirty_doc = true; }
    fn do_undo(&mut self) { if let Some((a, c)) = self.undo.pop() { self.redo.push((std::mem::replace(&mut self.anns, a), std::mem::replace(&mut self.crop, c))); self.sel = None; self.dirty = true; } }
    fn do_redo(&mut self) { if let Some((a, c)) = self.redo.pop() { self.undo.push((std::mem::replace(&mut self.anns, a), std::mem::replace(&mut self.crop, c))); self.sel = None; self.dirty = true; } }

    /// Returns false when the window closed.
    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let mut b = egui::ViewportBuilder::default().with_title("Captura editor").with_inner_size([1280.0, 820.0]).with_min_inner_size([760.0, 480.0]);
        if let Some(i) = crate::app::window_icon() { b = b.with_icon(i); }
        let mut keep = true;
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("shot", self.id)), b, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested()) {
                if self.dirty_doc && !self.confirm_close { ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose); self.confirm_close = true; } else { keep = false; return; }
            }
            self.frame(ctx, core);
            if self.close { keep = false; }
        });
        keep
    }

    fn frame(&mut self, ctx: &egui::Context, core: &mut Core) {
        if let Some(rx) = &self.loading { if let Ok(img) = rx.try_recv() { self.loading = None; self.base = img; self.dirty = true; } }
        self.keys(ctx, core);
        if self.dirty { if let Some(base) = &self.base {
            let out = annot::render(base, &self.anns, if self.tool == Tool::Crop { None } else { self.crop });
            self.tex = Some(ctx.load_texture("shot", crate::imgs::to_color(&out), egui::TextureOptions::LINEAR));
            self.dirty = false;
        } }
        let pal = core.pal;
        egui::SidePanel::left("tools").exact_width(52.0).resizable(false).frame(egui::Frame::new().fill(pal.panel).inner_margin(egui::Margin::symmetric(6, 8))).show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| {
                for (_, ic, tool, name) in TOOLS {
                    if icons::button(ui, ic, 38.0, &tr(name), self.tool == *tool, pal.accent).clicked() { self.set_tool(*tool); }
                }
            });
        });
        egui::TopBottomPanel::top("props").frame(egui::Frame::new().fill(pal.bg2).inner_margin(egui::Margin::symmetric(12, 8)).stroke(Stroke::new(1.0, pal.line))).show(ctx, |ui| self.props(ui, core));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg)).show(ctx, |ui| self.canvas(ui, core));
        ui::paint_toasts(ctx, core);
        if self.confirm_close {
            let (mut discard, mut stay) = (false, false);
            let open = ui::modal(ctx, pal, &tr("Discard changes?"), 400.0, |ui| {
                ui.label(tr("Your annotations have not been saved."));
                ui.add_space(8.0);
                ui.horizontal(|ui| { if ui::plain(ui, None, &tr("Keep editing"), core).clicked() { stay = true; } if ui::danger(ui, &tr("Discard"), core).clicked() { discard = true; } });
            });
            if discard { self.close = true; } else if stay || !open { self.confirm_close = false; }
        }
    }

    fn set_tool(&mut self, t: Tool) { self.tool = t; self.sel = None; self.dirty = true; if t != Tool::Crop {} }

    fn keys(&mut self, ctx: &egui::Context, core: &mut Core) {
        if ctx.wants_keyboard_input() { return; }
        let km = core.keymap.clone();
        for (id, _, tool, _) in TOOLS { if km.pressed(ctx, id) { self.set_tool(*tool); return; } }
        if km.pressed(ctx, "sx.undo") { self.do_undo(); }
        else if km.pressed(ctx, "sx.redo") { self.do_redo(); }
        else if km.pressed(ctx, "sx.copy") { self.copy(core); }
        else if km.pressed(ctx, "sx.save") { self.save(core, true); }
        else if km.pressed(ctx, "sx.saveCopy") { self.save(core, false); }
        else if km.pressed(ctx, "sx.delete") { if let Some(i) = self.sel.take() { self.push_undo(); self.anns.remove(i); self.dirty = true; } }
        else if km.pressed(ctx, "sx.fit") { self.zoom = None; self.pan = Vec2::ZERO; }
        else if km.pressed(ctx, "sx.actual") { self.zoom = Some(1.0); }
        else if ctx.input(|i| i.key_pressed(egui::Key::Escape)) { if self.sel.is_some() { self.sel = None; } else if self.dirty_doc { self.confirm_close = true; } else { self.close = true; } }
    }

    fn output(&self) -> Option<RgbaImage> { self.base.as_ref().map(|b| annot::render(b, &self.anns, self.crop)) }

    fn copy(&mut self, core: &mut Core) {
        match self.output() { Some(i) if crate::clip::copy_image(&i) => core.toast(tr("Copied to clipboard")), _ => core.toast(tr("Could not copy")) }
    }

    fn save(&mut self, core: &mut Core, overwrite: bool) {
        let Some(img) = self.output() else { return };
        match core.lib.save_annotation(&self.photo.id, &captura_core::capture::encode_png(&img), overwrite) {
            Ok((path, _replaced, photo)) => {
                core.reload();
                if let Some(p) = photo { self.photo = p; }
                self.dirty_doc = false;
                core.toast(format!("{} {}", tr("Saved"), path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()));
                if overwrite {
                    // the file on disk now already contains the annotations
                    if let Ok(i) = image::open(&path) { self.base = Some(i.to_rgba8()); self.anns.clear(); self.sel = None; self.undo.clear(); self.redo.clear(); self.crop = None; self.dirty = true; }
                }
            }
            Err(e) => core.toast(e),
        }
    }

    fn props(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let pal = core.pal;
        ui.horizontal(|ui| {
            for c in COLORS {
                let (r, resp) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
                let col = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
                ui.painter().circle_filled(r.center(), 9.0, col);
                if self.color == c { ui.painter().circle_stroke(r.center(), 11.5, Stroke::new(2.0, pal.text)); }
                if resp.clicked() { self.color = c; if let Some(i) = self.sel { self.push_undo(); self.anns[i].color = c; self.dirty = true; } }
            }
            ui.separator();
            let mut w = self.width;
            if ui.add(egui::Slider::new(&mut w, 1.0..=24.0).text(tr("Size"))).changed() { self.width = w; if let Some(i) = self.sel { self.anns[i].width = w; self.dirty = true; } }
            if ui.checkbox(&mut self.fill, tr("Fill")).changed() { if let Some(i) = self.sel { self.anns[i].fill = self.fill; self.dirty = true; } }
            let mut f = self.font;
            if ui.add(egui::Slider::new(&mut f, 12.0..=96.0).text(tr("Text size"))).changed() { self.font = f; if let Some(i) = self.sel { self.anns[i].size = f; self.dirty = true; } }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui::primary(ui, Some("check"), &tr("Save"), core).clicked() { self.save(core, true); }
                if ui::plain(ui, Some("copy"), &tr("Save copy"), core).clicked() { self.save(core, false); }
                if ui::plain(ui, Some("copy"), &tr("Copy"), core).clicked() { self.copy(core); }
                if ui::plain(ui, Some("pin"), &tr("Pin"), core).clicked() { if let Some(i) = self.output() { crate::pin::request(i); } }
                if icons::button(ui, "redo", 30.0, &tr("Redo"), false, pal.accent).clicked() { self.do_redo(); }
                if icons::button(ui, "undo", 30.0, &tr("Undo"), false, pal.accent).clicked() { self.do_undo(); }
            });
        });
        // text of the selected text/balloon annotation
        if let Some(i) = self.sel { if matches!(self.anns[i].kind, Kind::Text | Kind::Balloon) {
            let mut t = self.anns[i].text.clone();
            ui.add_space(4.0);
            if ui.add(egui::TextEdit::multiline(&mut t).desired_rows(2).desired_width(f32::INFINITY).hint_text(tr("Type the text"))).changed() { self.anns[i].text = t; self.dirty = true; self.dirty_doc = true; }
        } }
    }

    fn canvas(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let area = ui.max_rect();
        let Some(tex) = self.tex.clone() else {
            ui.painter().text(area.center(), Align2::CENTER_CENTER, tr("Loading…"), FontId::proportional(16.0), core.pal.text2);
            return;
        };
        let resp = ui.interact(area, egui::Id::new("shot-canvas"), Sense::click_and_drag());
        let isz = tex.size_vec2();
        let fit = ((area.width() - 40.0) / isz.x).min((area.height() - 40.0) / isz.y).min(1.0).max(0.02);
        let mut scale = self.zoom.unwrap_or(fit);
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy != 0.0 { scale = (scale * (1.0 + dy * 0.0015)).clamp(0.05, 16.0); self.zoom = Some(scale); }
        }
        if resp.dragged_by(egui::PointerButton::Middle) { self.pan += resp.drag_delta(); }
        let rect = Rect::from_center_size(area.center() + self.pan, isz * scale);
        ui.painter().with_clip_rect(area).rect_filled(rect.expand(1.0), 0, Color32::from_black_alpha(60));
        ui.painter().with_clip_rect(area).image(tex.id(), rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        let origin = match (self.tool, self.crop) { (Tool::Crop, _) | (_, None) => (0.0, 0.0), (_, Some(c)) => (c.0 as f32, c.1 as f32) };
        let to_img = |p: Pos2| ((p.x - rect.left()) / scale + origin.0, (p.y - rect.top()) / scale + origin.1);
        let to_scr = |p: (f32, f32)| Pos2::new(rect.left() + (p.0 - origin.0) * scale, rect.top() + (p.1 - origin.1) * scale);
        let shift = ui.input(|i| i.modifiers.shift);
        let ptr = resp.interact_pointer_pos();
        match self.tool {
            Tool::Draw(kind) => {
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(p) = ptr { self.push_undo(); let mut a = Ann::new(kind, to_img(p), self.color, self.width); a.fill = self.fill; a.size = self.font; self.anns.push(a); self.drawing = true; self.sel = None; }
                }
                if resp.dragged_by(egui::PointerButton::Primary) && self.drawing {
                    if let (Some(p), Some(a)) = (ptr, self.anns.last_mut()) {
                        let mut q = to_img(p);
                        if shift && matches!(kind, Kind::Rect | Kind::Ellipse | Kind::Highlight) { let (dx, dy) = (q.0 - a.a.0, q.1 - a.a.1); let s = dx.abs().max(dy.abs()); q = (a.a.0 + s * dx.signum(), a.a.1 + s * dy.signum()); }
                        a.b = q; if kind == Kind::Pen { a.pts.push(q); }
                        self.dirty = true;
                    }
                }
                if resp.drag_stopped() && self.drawing {
                    self.drawing = false;
                    let tiny = self.anns.last().map(|a| (a.b.0 - a.a.0).abs() < 3.0 && (a.b.1 - a.a.1).abs() < 3.0 && a.kind != Kind::Pen).unwrap_or(false);
                    if tiny { self.anns.pop(); self.undo.pop(); self.dirty = true; }
                    else if matches!(kind, Kind::Text | Kind::Balloon) { self.sel = Some(self.anns.len() - 1); }
                }
                // single click: text, step number
                if resp.clicked_by(egui::PointerButton::Primary) {
                    if let Some(p) = ptr { match kind {
                        Kind::Step => { self.push_undo(); let n = self.anns.iter().filter(|a| a.kind == Kind::Step).count() as u32 + 1; let mut a = Ann::new(Kind::Step, to_img(p), self.color, self.width); a.n = n; a.size = self.font.max(26.0); self.anns.push(a); self.dirty = true; }
                        Kind::Text => { self.push_undo(); let mut a = Ann::new(Kind::Text, to_img(p), self.color, self.width); a.size = self.font; a.text = tr("Text"); self.anns.push(a); self.sel = Some(self.anns.len() - 1); self.dirty = true; }
                        Kind::Balloon => { self.push_undo(); let q = to_img(p); let mut a = Ann::new(Kind::Balloon, q, self.color, self.width.min(4.0)); a.b = (q.0 + 200.0, q.1 + 70.0); a.size = self.font; a.text = tr("Text"); self.anns.push(a); self.sel = Some(self.anns.len() - 1); self.dirty = true; }
                        _ => {}
                    } }
                }
            }
            Tool::Select => {
                if resp.clicked_by(egui::PointerButton::Primary) || resp.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(p) = ptr {
                        let q = to_img(p);
                        self.sel = self.anns.iter().enumerate().rev().find(|(_, a)| { let b = a.bounds(); let m = 6.0 / scale; q.0 >= b.0 - m && q.0 <= b.2 + m && q.1 >= b.1 - m && q.1 <= b.3 + m }).map(|(i, _)| i);
                        if resp.drag_started() && self.sel.is_some() { self.push_undo(); self.moving = true; }
                    }
                }
                if resp.dragged_by(egui::PointerButton::Primary) && self.moving { if let Some(i) = self.sel { let d = resp.drag_delta() / scale; self.anns[i].translate(d.x, d.y); self.dirty = true; } }
                if resp.drag_stopped() { self.moving = false; }
            }
            Tool::Crop => {
                // undo restores the crop from before this drag
                if resp.drag_started() { self.crop_drag = ptr; self.push_undo(); }
                if let (true, Some(s), Some(q)) = (resp.dragged(), self.crop_drag, ptr) {
                    let (a, b) = (to_img(s), to_img(q));
                    let (iw, ih) = self.base.as_ref().map(|b| (b.width() as f32, b.height() as f32)).unwrap_or((1.0, 1.0));
                    let (x0, y0, x1, y1) = (a.0.min(b.0).clamp(0.0, iw), a.1.min(b.1).clamp(0.0, ih), a.0.max(b.0).clamp(0.0, iw), a.1.max(b.1).clamp(0.0, ih));
                    if x1 - x0 > 4.0 && y1 - y0 > 4.0 { self.crop = Some((x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)); }
                }
                if resp.drag_stopped() { self.crop_drag = None; }
            }
        }
        // selection outline and crop overlay
        let p = ui.painter().with_clip_rect(area);
        if let Some(i) = self.sel.filter(|i| *i < self.anns.len()) {
            let b = self.anns[i].bounds();
            p.rect_stroke(Rect::from_min_max(to_scr((b.0, b.1)), to_scr((b.2, b.3))).expand(4.0), 2, Stroke::new(1.5, core.pal.accent), egui::StrokeKind::Outside);
        }
        if self.tool == Tool::Crop {
            if let Some(c) = self.crop {
                let r = Rect::from_min_max(to_scr((c.0 as f32, c.1 as f32)), to_scr(((c.0 + c.2) as f32, (c.1 + c.3) as f32)));
                for s in [Rect::from_min_max(rect.min, Pos2::new(rect.right(), r.top())), Rect::from_min_max(Pos2::new(rect.left(), r.bottom()), rect.max), Rect::from_min_max(Pos2::new(rect.left(), r.top()), Pos2::new(r.left(), r.bottom())), Rect::from_min_max(Pos2::new(r.right(), r.top()), Pos2::new(rect.right(), r.bottom()))] { p.rect_filled(s, 0, Color32::from_black_alpha(140)); }
                p.rect_stroke(r, 0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Outside);
                p.text(r.left_top() + Vec2::new(4.0, -16.0), Align2::LEFT_TOP, format!("{} × {}", c.2, c.3), FontId::proportional(12.0), Color32::WHITE);
            } else { p.text(area.center_top() + Vec2::new(0.0, 14.0), Align2::CENTER_TOP, tr("Drag on the picture to crop"), FontId::proportional(13.0), Color32::WHITE); }
            if ui::plain(&mut ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_size(area.right_top() + Vec2::new(-130.0, 10.0), Vec2::new(120.0, 32.0)))), None, &tr("Reset crop"), core).clicked() { self.crop = None; self.dirty = true; }
        }
        if self.zoom.is_some() { p.text(area.right_bottom() - Vec2::new(14.0, 12.0), Align2::RIGHT_BOTTOM, format!("{}%", (scale * 100.0).round()), FontId::proportional(12.0), core.pal.text3); }
    }
}
