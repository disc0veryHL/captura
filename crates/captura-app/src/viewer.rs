//! Picasa-style photo viewer with the photo editor docked on the right.

use crate::core::{Cmd, Core};
use crate::i18n::{tr, trv};
use crate::{icons, ui};
use captura_core::pipeline::{self, Adj, Crop, Edits, FilterSel};
use captura_core::{thumbs, util, Photo, PhotoPatch};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, Stroke, TextureHandle, Vec2};
use image::RgbaImage;
use serde_json::Value;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

const PREVIEW_EDGE: u32 = 1400;

#[derive(Clone, Copy, PartialEq)]
enum Tab { Adjust, Crop, Filters }

struct Editor {
    src: Option<RgbaImage>,
    loading: Option<Receiver<Option<RgbaImage>>>,
    edits: Edits,
    undo: Vec<Edits>,
    redo: Vec<Edits>,
    tab: Tab,
    tex: Option<TextureHandle>,
    dirty: bool,
    compare: bool,
    hist: Option<[[u32; 64]; 3]>,
    /// true while one slider/pointer gesture is already recorded as an undo step
    in_gesture: bool,
    /// key of the geometry (rotation, crop, …) last uploaded to the GPU
    geo_key: String,
    geo_size: (u32, u32),
    gpu_tex: Option<(egui::TextureId, [u32; 2])>,
    hist_dirty: bool,
    crop_start: Option<Pos2>,
    /// last frame's image rect, for the crop overlay
    img_rect: Rect,
}

pub struct Viewer {
    pub id: u64,
    list: Vec<Photo>,
    index: usize,
    standalone: bool,
    folder: String,
    in_library: bool,
    pub want_edit: bool,
    fullscreen: Option<bool>,
    zoom: Option<f32>,
    pan: Vec2,
    info: bool,
    last_move: Instant,
    /// smoothed filmstrip centre (fractional photo index) so the strip glides when the photo changes
    film_pos: f32,
    last_wheel: Instant,
    ed: Option<Editor>,
    confirm_delete: bool,
    started: bool,
}

impl Viewer {
    pub fn new(id: u64, list: Vec<Photo>, index: usize, standalone: bool, folder: String, in_library: bool) -> Viewer {
        Viewer {
            id, index: index.min(list.len().saturating_sub(1)), list, standalone, folder, in_library, want_edit: false, fullscreen: None, zoom: None, pan: Vec2::ZERO,
            info: false, last_move: Instant::now(), film_pos: f32::NAN, last_wheel: Instant::now(), ed: None, confirm_delete: false, started: false,
        }
    }

    fn cur(&self, core: &Core) -> Option<Photo> {
        let p = self.list.get(self.index)?;
        // files opened from Explorer are not in `core.photos`; read them back so star/rotate/edits show
        Some(core.photo(&p.id).cloned().or_else(|| core.lib.get_photo(&p.id)).unwrap_or_else(|| p.clone()))
    }

    fn go(&mut self, to: isize) {
        let n = self.list.len() as isize;
        if n == 0 { return; }
        let t = to.clamp(0, n - 1) as usize;
        if t != self.index { self.index = t; self.zoom = None; self.pan = Vec2::ZERO; self.ed = None; }
    }

    /// Returns false when the window closed.
    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let mut keep = true;
        let fs = *self.fullscreen.get_or_insert_with(|| core.s_bool("viewerFullscreen", true));
        let vid = egui::ViewportId::from_hash_of(("viewer", self.id));
        let mut b = egui::ViewportBuilder::default().with_title("Captura viewer").with_inner_size([1280.0, 820.0]).with_min_inner_size([640.0, 420.0]).with_decorations(false);
        if let Some(i) = crate::app::window_icon() { b = b.with_icon(i); }
        ctx.show_viewport_immediate(vid, b, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested()) { keep = false; return; }
            if !self.started {
                self.started = true;
                if fs { ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(true)); } else { center_window(ctx); }
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus); if self.want_edit { self.start_edit(core); }
            }
            keep = self.frame(ctx, core);
        });
        keep
    }

    fn frame(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let Some(p) = self.cur(core) else { return false };
        let pal = core.pal;
        self.poll_editor(ctx, core);
        if ctx.input(|i| i.pointer.delta() != Vec2::ZERO || i.pointer.any_down()) { self.last_move = Instant::now(); }
        let editing = self.ed.is_some();
        let auto_hide = core.s_bool("autoHideBar", true);
        let bar_visible = !auto_hide || editing || self.last_move.elapsed() < Duration::from_millis(2600) || self.info;
        if !bar_visible { ctx.set_cursor_icon(egui::CursorIcon::None); } else if auto_hide { ctx.request_repaint_after(Duration::from_millis(400)); }
        if !self.keys(ctx, core, &p) { return false; }
        let opacity = core.viewer_opacity();
        let backdrop = Color32::from_rgba_unmultiplied(8, 9, 12, 255).gamma_multiply(0.45 + 0.55 * opacity);
        // side panels first so the image gets the rest
        if editing {
            egui::SidePanel::right("editor").exact_width(320.0).resizable(false).frame(egui::Frame::new().fill(pal.panel).inner_margin(14)).show(ctx, |ui| self.editor_panel(ui, core, &p));
        } else if self.info {
            egui::SidePanel::right("info").exact_width(300.0).resizable(false).frame(egui::Frame::new().fill(pal.panel).inner_margin(16)).show(ctx, |ui| info_panel(ui, core, &p));
        }
        let mut close = false;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(backdrop)).show(ctx, |ui| {
            let area = ui.max_rect();
            let resp = ui.interact(area, egui::Id::new("canvas"), Sense::click_and_drag());
            self.canvas(ui, core, &p, area, &resp);
            let windowed = self.fullscreen == Some(false);
            if windowed && bar_visible {
                // the window has no OS title bar: the top bar drags it, a double click maximises
                let r = ui.interact(Rect::from_min_size(area.min, Vec2::new(area.width(), 52.0)), egui::Id::new("win-drag"), Sense::click_and_drag());
                if r.drag_started() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag); }
                if r.double_clicked() { let m = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false)); ui.ctx().send_viewport_cmd(egui::ViewportCommand::Maximized(!m)); }
            }
            if bar_visible { close = self.chrome(ui, core, &p, area); }
            if windowed { window_grips(ui, area); }
            // thin frame so the borderless window stays visible; a close button appears when the pointer is near the top-right corner
            ui.painter().rect_stroke(area.shrink(0.5), 0, Stroke::new(1.0, Color32::from_white_alpha(46)), egui::StrokeKind::Inside);
            if !bar_visible {
                let corner = Rect::from_min_size(Pos2::new(area.right() - 56.0, area.top() + 8.0), Vec2::splat(40.0));
                if ui.input(|i| i.pointer.hover_pos()).map(|q| Rect::from_min_max(Pos2::new(area.right() - 120.0, area.top()), Pos2::new(area.right(), area.top() + 90.0)).contains(q)).unwrap_or(false) {
                    let r = ui.interact(corner, egui::Id::new("corner-x"), Sense::click());
                    ui.painter().circle_filled(corner.center(), 16.0, Color32::from_black_alpha(if r.hovered() { 200 } else { 130 }));
                    ui.painter().text(corner.center(), Align2::CENTER_CENTER, "✕", FontId::proportional(15.0), Color32::WHITE);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                    if r.clicked() { close = true; }
                }
            }
        });
        ui::paint_toasts(ctx, core);
        if self.confirm_delete { self.delete_dialog(ctx, core, &p); }
        !close
    }

    // ---------- canvas ----------
    fn canvas(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo, area: Rect, resp: &egui::Response) {
        let editing_crop = self.ed.as_ref().map(|e| e.tab == Tab::Crop).unwrap_or(false);
        // choose what to show
        let gpu_view = self.ed.as_ref().filter(|e| !e.compare).and_then(|e| e.gpu_tex);
        let (tid, tsize, label) = if let Some((id, sz)) = gpu_view {
            (Some(id), Vec2::new(sz[0] as f32, sz[1] as f32), None)
        } else if let Some(tex) = self.ed.as_ref().and_then(|e| e.tex.as_ref().filter(|_| !e.compare)) {
            (Some(tex.id()), tex.size_vec2(), None)
        } else {
            match core.imgs.full(p) {
                Some(f) => (Some(f.tex.id()), Vec2::new(p.w.max(f.size[0]) as f32, p.h.max(f.size[1]) as f32).max(f.tex.size_vec2()).min(Vec2::new(f32::MAX, f32::MAX)), None),
                None => (None, Vec2::ZERO, Some(if core.imgs.failed(p) { tr("Can’t open this photo") } else { tr("Loading…") })),
            }
        };
        if let Some(l) = label { ui.painter().text(area.center(), Align2::CENTER_CENTER, l, FontId::proportional(16.0), Color32::from_white_alpha(170)); return; }
        let Some(tid) = tid else { return };
        // the logical size of the picture: the real pixel size of the photo (after edits' rotation) so 100 % is true size
        let (lw, lh) = match self.ed.as_ref().filter(|e| (e.tex.is_some() || e.gpu_tex.is_some()) && !e.compare) {
            Some(e) => { let (fw, fh) = pipeline::frame_size(p.w, p.h, &e.edits); let cw = e.edits.crop.filter(|_| !editing_crop).map(|c| c.w).unwrap_or(1.0); let ch = e.edits.crop.filter(|_| !editing_crop).map(|c| c.h).unwrap_or(1.0); (fw as f32 * cw, fh as f32 * ch) }
            None => { let e = p.edits.as_ref().map(Edits::from_value).unwrap_or_default(); let (fw, fh) = pipeline::frame_size(p.w, p.h, &e); let (cw, ch) = e.crop.map(|c| (c.w, c.h)).unwrap_or((1.0, 1.0)); (fw as f32 * cw, fh as f32 * ch) }
        };
        let (lw, lh) = if lw < 1.0 || lh < 1.0 { (tsize.x, tsize.y) } else { (lw, lh) };
        let avail = area.shrink2(Vec2::new(0.0, 0.0)).size() - Vec2::new(0.0, if self.ed.is_some() { 0.0 } else { 96.0 });
        let fit = (avail.x / lw).min(avail.y / lh).min(1.0).max(0.01);
        let scale = self.zoom.unwrap_or(fit);
        // wheel
        let wheel_zoom = core.s_bool("wheelZoom", true);
        if resp.hovered() {
            let (dy, ctrl, ptr) = ui.input(|i| (i.smooth_scroll_delta.y, i.modifiers.ctrl || i.modifiers.command, i.pointer.hover_pos()));
            if dy != 0.0 {
                if wheel_zoom != ctrl {
                    let ns = (scale * (1.0 + dy * 0.0016)).clamp(fit.min(0.05), 16.0);
                    if let Some(c) = ptr { let k = ns / scale; let center = area.center() + self.pan; self.pan += (c - center) * (1.0 - k); }
                    self.zoom = Some(ns);
                } else if self.last_wheel.elapsed() > Duration::from_millis(140) {
                    self.last_wheel = Instant::now();
                    self.go(self.index as isize + if dy < 0.0 { 1 } else { -1 });
                }
            }
        }
        if resp.dragged() && !editing_crop && self.zoom.map(|z| z > fit + 0.001).unwrap_or(false) { self.pan += resp.drag_delta(); }
        if resp.double_clicked() { if self.zoom.is_some() { self.zoom = None; self.pan = Vec2::ZERO; } else { self.zoom = Some(1.0); } }
        let size = Vec2::new(lw, lh) * scale;
        if size.x <= avail.x && size.y <= avail.y { self.pan = Vec2::ZERO; }
        let center = Pos2::new(area.center().x, area.top() + (area.height() - if self.ed.is_some() { 0.0 } else { 96.0 }) / 2.0 + if self.ed.is_some() { 0.0 } else { 0.0 }) + self.pan;
        let rect = Rect::from_center_size(center, size);
        ui.painter().with_clip_rect(area).image(tid, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        if let Some(e) = &mut self.ed { e.img_rect = rect; }
        if editing_crop { self.crop_overlay(ui, rect, resp); }
        if self.zoom.is_some() { ui.painter().text(area.right_top() + Vec2::new(-16.0, 14.0), Align2::RIGHT_TOP, format!("{}%", (scale * 100.0).round()), FontId::proportional(13.0), Color32::from_white_alpha(190)); }
        if self.ed.as_ref().map(|e| e.compare).unwrap_or(false) { ui.painter().text(area.center_top() + Vec2::new(0.0, 16.0), Align2::CENTER_TOP, tr("Original"), FontId::proportional(14.0), Color32::WHITE); }
        // neighbours
        for d in [-2isize, -1, 1, 2] { if let Some(n) = self.list.get((self.index as isize + d).max(0) as usize).filter(|_| self.index as isize + d >= 0) { let n = n.clone(); core.imgs.prefetch(&n); } }
    }

    fn crop_overlay(&mut self, ui: &mut egui::Ui, rect: Rect, resp: &egui::Response) {
        let Some(e) = &mut self.ed else { return };
        let crop = e.edits.crop.unwrap_or(Crop { x: 0.0, y: 0.0, w: 1.0, h: 1.0 });
        let r = Rect::from_min_size(rect.min + Vec2::new(crop.x * rect.width(), crop.y * rect.height()), Vec2::new(crop.w * rect.width(), crop.h * rect.height()));
        let dim = Color32::from_black_alpha(140);
        let p = ui.painter();
        p.rect_filled(Rect::from_min_max(rect.min, Pos2::new(rect.right(), r.top())), 0, dim);
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), r.bottom()), rect.max), 0, dim);
        p.rect_filled(Rect::from_min_max(Pos2::new(rect.left(), r.top()), Pos2::new(r.left(), r.bottom())), 0, dim);
        p.rect_filled(Rect::from_min_max(Pos2::new(r.right(), r.top()), Pos2::new(rect.right(), r.bottom())), 0, dim);
        p.rect_stroke(r, 0, Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Middle);
        for k in 1..3 { let f = k as f32 / 3.0; p.line_segment([Pos2::new(r.left() + r.width() * f, r.top()), Pos2::new(r.left() + r.width() * f, r.bottom())], Stroke::new(1.0, Color32::from_white_alpha(90))); p.line_segment([Pos2::new(r.left(), r.top() + r.height() * f), Pos2::new(r.right(), r.top() + r.height() * f)], Stroke::new(1.0, Color32::from_white_alpha(90))); }
        // drag on the picture = new crop rectangle
        // crop drags change the edits outside the panel's before/after check: record the undo step here
        if resp.drag_started() { e.crop_start = resp.interact_pointer_pos(); let before = e.edits.clone(); e.push_history(before); }
        if let (true, Some(s), Some(q)) = (resp.dragged(), e.crop_start, resp.interact_pointer_pos()) {
            let a = Pos2::new(s.x.clamp(rect.left(), rect.right()), s.y.clamp(rect.top(), rect.bottom()));
            let b = Pos2::new(q.x.clamp(rect.left(), rect.right()), q.y.clamp(rect.top(), rect.bottom()));
            let nr = Rect::from_two_pos(a, b);
            if nr.width() > 8.0 && nr.height() > 8.0 {
                e.edits.crop = Some(Crop { x: (nr.left() - rect.left()) / rect.width(), y: (nr.top() - rect.top()) / rect.height(), w: nr.width() / rect.width(), h: nr.height() / rect.height() });
                e.dirty = true;
            }
        }
        if resp.drag_stopped() { e.crop_start = None; }
    }

    // ---------- chrome (top bar, arrows, filmstrip) ----------
    fn chrome(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo, area: Rect) -> bool {
        let pal = core.pal;
        let mut close = false;
        let editing = self.ed.is_some();
        // top bar
        let bar = Rect::from_min_size(area.min, Vec2::new(area.width(), 52.0));
        ui.painter().rect_filled(bar, 0, Color32::from_black_alpha(110));
        ui.painter().text(bar.left_center() + Vec2::new(18.0, 0.0), Align2::LEFT_CENTER, format!("{}  ·  {}/{}", p.name, self.index + 1, self.list.len()), FontId::proportional(14.0), Color32::from_white_alpha(230));
        let mut x = bar.right() - 12.0;
        let mut btn = |ui: &mut egui::Ui, ic: &str, tip: &str, on: bool| -> bool {
            x -= 38.0;
            let r = Rect::from_min_size(Pos2::new(x, bar.top() + 7.0), Vec2::splat(38.0));
            let resp = ui.interact(r, egui::Id::new(("tb", ic, tip)), Sense::click());
            if resp.hovered() || on { ui.painter().rect_filled(r.shrink(2.0), 9, if on { pal.accent.linear_multiply(0.3) } else { Color32::from_white_alpha(22) }); }
            icons::paint(ui.painter(), r.shrink(9.0), ic, Color32::WHITE);
            resp.on_hover_text(tip).clicked()
        };
        if btn(ui, "close", &tr("Close (Esc)"), false) { close = true; }
        let fs = self.fullscreen.unwrap_or(true);
        if btn(ui, if fs { "window" } else { "fullscreen" }, &tr("Full screen ⇄ window"), false) { self.toggle_fullscreen(ui.ctx()); }
        if btn(ui, "info", &tr("Photo info (I)"), self.info) { self.info = !self.info; }
        if btn(ui, "play", &tr("Slideshow"), false) { core.cmds.push(Cmd::Slideshow { list: self.list.clone(), index: self.index }); }
        if btn(ui, "trash", &tr("Move to Recycle Bin"), false) { self.confirm_delete = true; }
        if btn(ui, "edit", &tr("Edit photo (E)"), editing) { if editing { self.ed = None; } else { self.start_edit(core); } }
        if btn(ui, "rotate-cw", &tr("Rotate clockwise"), false) { self.rotate(core, p, 1); }
        if btn(ui, "rotate-ccw", &tr("Rotate counter-clockwise"), false) { self.rotate(core, p, -1); }
        if btn(ui, "star", &tr("Star"), p.star) { core.patch(&[p.id.clone()], PhotoPatch { star: Some(!p.star), ..Default::default() }); }
        if self.standalone && !self.in_library && btn(ui, "plus", &tr("Add this folder to the library"), false) {
            if let Some(dir) = std::path::Path::new(&p.path).parent() { match core.lib.add_folder(dir) { Ok(_) => { self.in_library = true; core.reload(); core.toast(tr("Folder added")); } Err(e) => core.toast(e) } }
        }
        // arrows
        for (dir, ic) in [(-1isize, "chevron-left"), (1, "chevron-right")] {
            let can = if dir < 0 { self.index > 0 } else { self.index + 1 < self.list.len() };
            if !can { continue; }
            let c = Pos2::new(if dir < 0 { area.left() + 36.0 } else { area.right() - 36.0 }, area.center().y);
            let r = Rect::from_center_size(c, Vec2::splat(52.0));
            let resp = ui.interact(r, egui::Id::new(("arrow", dir)), Sense::click());
            ui.painter().circle_filled(c, 24.0, Color32::from_black_alpha(if resp.hovered() { 150 } else { 80 }));
            icons::paint(ui.painter(), Rect::from_center_size(c, Vec2::splat(24.0)), ic, Color32::WHITE);
            if resp.clicked() { self.go(self.index as isize + dir); }
        }
        // filmstrip: glides to the current photo; items shrink, dim and tilt with their distance from the centre
        if !editing {
            let n = self.list.len() as isize;
            let h = 64.0;
            let y = area.bottom() - h - 14.0;
            let strip = Rect::from_min_max(Pos2::new(area.left(), y - 10.0), area.max);
            ui.painter().rect_filled(strip, 0, Color32::from_black_alpha(90));
            let cx = area.center().x;
            let target = self.index as f32;
            if self.film_pos.is_nan() { self.film_pos = target; }
            let diff = target - self.film_pos;
            if diff.abs() > 0.002 {
                let dt = ui.ctx().input(|i| i.stable_dt).min(0.05);
                self.film_pos += diff * (1.0 - (-14.0 * dt).exp());
                ui.ctx().request_repaint();
            } else { self.film_pos = target; }
            let three = core.s_str("filmstrip").unwrap_or("3d") == "3d";
            let c0 = self.film_pos.round() as isize;
            for i in (c0 - 11)..=(c0 + 11) {
                if i < 0 || i >= n { continue; }
                let off = i as f32 - self.film_pos;
                let near = (1.0 - off.abs()).clamp(0.0, 1.0); // 1 at the centre, 0 one slot away
                let ph = self.list[i as usize].clone();
                let w = h * (ph.w.max(1) as f32 / ph.h.max(1) as f32).clamp(0.6, 1.8);
                let r = Rect::from_center_size(Pos2::new(cx + off * (h * 1.15), y + h / 2.0), Vec2::new(w, h * (0.86 + 0.14 * near)));
                if r.right() < area.left() || r.left() > area.right() { continue; }
                let id = egui::Id::new(("film", i));
                let resp = ui.interact(r, id, Sense::click());
                let hov = ui.ctx().animate_bool_with_time(id.with("h"), resp.hovered(), 0.12);
                let edge = (1.0 - ((off.abs() - 8.0) / 3.0)).clamp(0.0, 1.0); // fade out at the far ends
                let r = r.translate(Vec2::new(0.0, -3.0 * hov));
                if !three { ui.painter().rect_filled(r, 4, pal.tile.gamma_multiply(edge)); }
                if let Some((tid, sz)) = core.imgs.thumb(&ph).map(|t| (t.id(), t.size_vec2())) {
                    let (ta, ra) = (sz.x / sz.y, r.width() / r.height());
                    let uv = if ta > ra { let k = ra / ta; Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0)) } else { let k = ta / ra; Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0)) };
                    let bright = (150.0 + 105.0 * near.max(hov * 0.8)) as u8;
                    let col = Color32::from_gray(bright).gamma_multiply(edge);
                    if three {
                        // the side far from the centre is shorter, like a card turned away
                        let far = (0.07 * off.abs().min(4.0)).min(0.3) * (1.0 - near * 0.0);
                        let tilt = r.height() * far * (1.0 - near);
                        let (l, rt) = if off < 0.0 { (tilt, 0.0) } else { (0.0, tilt) };
                        let mut m = egui::Mesh::with_texture(tid);
                        let pts = [(Pos2::new(r.left(), r.top() + l), uv.left_top()), (Pos2::new(r.right(), r.top() + rt), uv.right_top()), (Pos2::new(r.right(), r.bottom() - rt), uv.right_bottom()), (Pos2::new(r.left(), r.bottom() - l), uv.left_bottom())];
                        for (p, t) in pts { m.vertices.push(egui::epaint::Vertex { pos: p, uv: t, color: col }); }
                        m.indices.extend([0, 1, 2, 0, 2, 3]);
                        ui.painter().add(egui::Shape::mesh(m));
                    } else {
                        ui.painter().add(egui::epaint::RectShape::filled(r, 4, col).with_texture(tid, uv));
                    }
                }
                if near > 0.0 { ui.painter().rect_stroke(r.expand(1.0), 4, Stroke::new(2.0, pal.accent.gamma_multiply(near)), egui::StrokeKind::Outside); }
                if resp.clicked() { self.go(i); }
            }
        }
        close
    }

    fn toggle_fullscreen(&mut self, ctx: &egui::Context) {
        let fs = !self.fullscreen.unwrap_or(true);
        self.fullscreen = Some(fs);
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fs));
        ctx.send_viewport_cmd(egui::ViewportCommand::Decorations(false));
        if !fs { center_window(ctx); }
    }

    fn rotate(&mut self, core: &mut Core, p: &Photo, dir: i32) {
        let mut e = p.edits.as_ref().map(Edits::from_value).unwrap_or_default();
        e.rot = (e.rot + dir).rem_euclid(4);
        // a crop is relative to the rotated frame, so it no longer fits
        e.crop = None;
        core.patch(&[p.id.clone()], PhotoPatch { edits: Some(e.to_value()), ..Default::default() });
        if let Some(ed) = &mut self.ed { ed.edits = e; ed.dirty = true; }
    }

    // ---------- keys ----------
    fn keys(&mut self, ctx: &egui::Context, core: &mut Core, p: &Photo) -> bool {
        if ctx.wants_keyboard_input() { return true; }
        let km = core.keymap.clone();
        let k = |id: &str| km.pressed(ctx, id);
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.confirm_delete { self.confirm_delete = false; } else if self.ed.is_some() { self.ed = None; } else if self.info { self.info = false; } else { return false; }
            return true;
        }
        if self.confirm_delete { return true; }
        if let Some(e) = &mut self.ed {
            e.compare = km.keys_for("ed.compare").iter().any(|c| c == "\\") && ctx.input(|i| i.key_down(egui::Key::Backslash));
            if k("ed.undo") { e.undo_step(); }
            else if k("ed.redo") { e.redo_step(); }
            else if k("ed.save") { self.save_edit(core, p); }
        }
        let i = self.index as isize;
        if k("pv.next") { self.go(i + 1); } else if k("pv.prev") { self.go(i - 1); }
        else if k("pv.first") { self.go(0); } else if k("pv.last") { self.go(isize::MAX / 2); }
        else if k("pv.fit") { self.zoom = None; self.pan = Vec2::ZERO; } else if k("pv.actual") { self.zoom = Some(1.0); }
        else if k("pv.zoomIn") { self.zoom = Some(((self.zoom.unwrap_or(0.5)) * 1.25).min(16.0)); } else if k("pv.zoomOut") { self.zoom = Some((self.zoom.unwrap_or(0.5) / 1.25).max(0.05)); }
        else if k("pv.rotateCW") { self.rotate(core, p, 1); } else if k("pv.rotateCCW") { self.rotate(core, p, -1); }
        else if k("pv.star") { core.patch(&[p.id.clone()], PhotoPatch { star: Some(!p.star), ..Default::default() }); }
        else if k("pv.info") { self.info = !self.info; }
        else if k("pv.edit") { if self.ed.is_some() { self.ed = None; } else { self.start_edit(core); } }
        else if k("pv.slideshow") { core.cmds.push(Cmd::Slideshow { list: self.list.clone(), index: self.index }); }
        else if k("pv.fullscreen") { self.toggle_fullscreen(ctx); }
        else if k("pv.delete") { self.confirm_delete = true; }
        true
    }

    fn delete_dialog(&mut self, ctx: &egui::Context, core: &mut Core, p: &Photo) {
        let mut yes = false;
        let open = ui::modal(ctx, core.pal, &trv("Move “{name}” to the Recycle Bin?", &[("name", p.name.clone())]), 420.0, |ui| {
            ui.label(tr("The file is moved to the Recycle Bin. You can restore it from there."));
            ui.add_space(8.0);
            ui.horizontal(|ui| { if ui::danger(ui, &tr("Move to Recycle Bin"), core).clicked() { yes = true; } });
        });
        if yes {
            if core.lib.trash_photo(&p.id) {
                core.reload();
                self.list.remove(self.index);
                if self.list.is_empty() { self.index = 0; } else { self.index = self.index.min(self.list.len() - 1); }
                self.ed = None;
            } else { core.toast(tr("Could not move the file")); }
            self.confirm_delete = false;
        } else if !open { self.confirm_delete = false; }
    }

    // ---------- editor ----------
    fn start_edit(&mut self, core: &mut Core) {
        let Some(p) = self.cur(core) else { return };
        let (tx, rx) = channel();
        let (path, ctx) = (p.path.clone(), core.ctx.clone());
        std::thread::spawn(move || {
            let o = captura_core::meta::read(std::path::Path::new(&path)).orientation;
            let _ = tx.send(thumbs::decode_oriented(std::path::Path::new(&path), o).ok().map(|i| thumbs::fit_within(i, PREVIEW_EDGE)));
            ctx.request_repaint();
        });
        let edits = p.edits.as_ref().map(Edits::from_value).unwrap_or_default();
        self.ed = Some(Editor { src: None, loading: Some(rx), edits, undo: vec![], redo: vec![], tab: Tab::Adjust, tex: None, dirty: true, compare: false, hist: None, in_gesture: false, geo_key: String::new(), geo_size: (1, 1), gpu_tex: None, hist_dirty: false, crop_start: None, img_rect: Rect::NOTHING });
    }

    fn poll_editor(&mut self, ctx: &egui::Context, core: &mut Core) {
        let Some(e) = &mut self.ed else { return };
        if let Some(rx) = &e.loading { if let Ok(img) = rx.try_recv() { e.loading = None; e.src = img; e.dirty = true; } }
        if e.dirty { if let (Some(src), Some(gpu)) = (&e.src, core.gpu.as_mut()) {
            // GPU path: only geometry is rendered on the CPU (when it changes); the shader does the rest every frame
            let geo = Edits { rot: e.edits.rot, flip: e.edits.flip, angle: e.edits.angle, crop: e.edits.crop, ..Default::default() };
            let key = format!("{geo:?}{}", e.tab == Tab::Crop);
            if key != e.geo_key {
                let img = pipeline::render_geometry(src, &geo, PREVIEW_EDGE, e.tab == Tab::Crop);
                e.geo_size = (img.width(), img.height());
                gpu.upload_source(&img);
                e.geo_key = key;
            }
            if let Some(p) = pipeline::gpu_params(&e.edits, e.geo_size.0, e.geo_size.1) {
                if let Some(t) = gpu.apply(&p) { e.gpu_tex = Some(t); e.tex = None; e.dirty = false; e.hist_dirty = true; }
            } else { e.gpu_tex = None; }
        } }
        if e.hist_dirty && !ctx.input(|i| i.pointer.any_down()) {
            // histogram from a small CPU render, only when no slider is being dragged
            if let Some(src) = &e.src { e.hist = Some(pipeline::histogram(&pipeline::render_edited(src, &e.edits, 400, e.tab == Tab::Crop))); }
            e.hist_dirty = false;
        }
        if e.dirty { if let Some(src) = &e.src {
            e.gpu_tex = None;
            // shortcut: rendered on the UI thread; ~1400 px keeps it interactive. Move to a worker if sliders lag.
            let img = pipeline::render_edited(src, &e.edits, PREVIEW_EDGE, e.tab == Tab::Crop);
            e.hist = Some(pipeline::histogram(&img));
            e.tex = Some(ctx.load_texture("editor-preview", crate::imgs::to_color(&img), egui::TextureOptions::LINEAR));
            e.dirty = false;
        } }
        let _ = core;
    }

    fn save_edit(&mut self, core: &mut Core, p: &Photo) {
        let Some(e) = &self.ed else { return };
        let v = if e.edits.is_identity() { Value::Null } else { e.edits.to_value() };
        core.patch(&[p.id.clone()], PhotoPatch { edits: Some(v), ..Default::default() });
        core.toast(tr("Saved"));
    }

    fn editor_panel(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo) {
        let pal = core.pal;
        let mut save = false;
        let mut close = false;
        let Some(e) = &mut self.ed else { return };
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(tr("Edit photo")).size(16.0).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icons::button(ui, "close", 28.0, &tr("Close editor"), false, pal.accent).clicked() { close = true; }
                if icons::button(ui, "redo", 28.0, &tr("Redo"), false, pal.accent).clicked() { e.redo_step(); }
                if icons::button(ui, "undo", 28.0, &tr("Undo"), false, pal.accent).clicked() { e.undo_step(); }
            });
        });
        ui.add_space(6.0);
        if let Some(h) = &e.hist { histogram(ui, h, &pal); }
        ui.add_space(6.0);
        let tabs = [(Tab::Adjust, tr("Adjust")), (Tab::Crop, tr("Crop")), (Tab::Filters, tr("Filters"))];
        let list: Vec<(usize, String)> = tabs.iter().enumerate().map(|(i, t)| (i, t.1.clone())).collect();
        if let Some(i) = ui::seg(ui, tabs.iter().position(|t| t.0 == e.tab).unwrap_or(0), &list, pal.accent) { e.tab = tabs[i].0; e.dirty = true; }
        ui.add_space(8.0);
        let before = e.edits.clone();
        egui::ScrollArea::vertical().max_height(ui.available_height() - 110.0).show(ui, |ui| match e.tab {
            Tab::Adjust => {
                if ui::plain(ui, Some("magic"), &tr("I’m feeling lucky"), core).clicked() {
                    if let Some(src) = &e.src { e.edits.auto = Some(pipeline::compute_auto(src)); }
                }
                let a = &mut e.edits.adj;
                let groups: [(&str, Vec<(&str, &mut f32, f32)>); 1] = [("", vec![])];
                let _ = groups;
                macro_rules! sl { ($ui:expr, $label:expr, $v:expr, $lo:expr) => {{ let mut x = *$v * 100.0; if $ui.add(egui::Slider::new(&mut x, ($lo * 100.0)..=100.0).text(tr($label)).fixed_decimals(0)).changed() { *$v = x / 100.0; } }}; }
                ui::section_label(ui, &tr("Light"), core);
                sl!(ui, "Exposure", &mut a.exposure, -1.0); sl!(ui, "Contrast", &mut a.contrast, -1.0); sl!(ui, "Highlights", &mut a.highlights, -1.0);
                sl!(ui, "Shadows", &mut a.shadows, -1.0); sl!(ui, "Whites", &mut a.whites, -1.0); sl!(ui, "Blacks", &mut a.blacks, -1.0); sl!(ui, "Fill light", &mut a.fill, 0.0);
                ui.add_space(6.0);
                ui::section_label(ui, &tr("Color"), core);
                sl!(ui, "Temperature", &mut a.temp, -1.0); sl!(ui, "Tint", &mut a.tint, -1.0); sl!(ui, "Vibrance", &mut a.vibrance, -1.0); sl!(ui, "Saturation", &mut a.saturation, -1.0);
                ui.add_space(6.0);
                ui::section_label(ui, &tr("Detail & effects"), core);
                sl!(ui, "Clarity", &mut a.clarity, -1.0); sl!(ui, "Sharpen", &mut a.sharpen, 0.0); sl!(ui, "Grain", &mut a.grain, 0.0); sl!(ui, "Vignette", &mut a.vignette, -1.0);
            }
            Tab::Crop => {
                ui.horizontal_wrapped(|ui| {
                    if ui::plain(ui, Some("rotate-ccw"), &tr("Rotate left"), core).clicked() { e.edits.rot = (e.edits.rot - 1).rem_euclid(4); e.edits.crop = None; }
                    if ui::plain(ui, Some("rotate-cw"), &tr("Rotate right"), core).clicked() { e.edits.rot = (e.edits.rot + 1).rem_euclid(4); e.edits.crop = None; }
                    if ui::plain(ui, Some("flip"), &tr("Flip"), core).clicked() { e.edits.flip = !e.edits.flip; }
                });
                ui.add_space(6.0);
                let mut ang = e.edits.angle;
                if ui.add(egui::Slider::new(&mut ang, -45.0..=45.0).text(tr("Straighten")).suffix("°").fixed_decimals(1)).changed() { e.edits.angle = ang; }
                ui.add_space(6.0);
                ui::section_label(ui, &tr("Aspect ratio"), core);
                let (fw, fh) = pipeline::frame_size(p.w, p.h, &e.edits);
                let frame_ar = fw as f32 / fh.max(1) as f32;
                ui.horizontal_wrapped(|ui| {
                    for (label, ar) in [("1:1", 1.0f32), ("4:3", 4.0 / 3.0), ("3:2", 1.5), ("16:9", 16.0 / 9.0), ("3:4", 0.75), ("2:3", 2.0 / 3.0), ("9:16", 9.0 / 16.0)] {
                        if ui::plain(ui, None, label, core).clicked() {
                            // largest centred rectangle of this ratio inside the frame
                            let (w, h) = if ar > frame_ar { (1.0, frame_ar / ar) } else { (ar / frame_ar, 1.0) };
                            e.edits.crop = Some(Crop { x: (1.0 - w) / 2.0, y: (1.0 - h) / 2.0, w, h });
                        }
                    }
                });
                if ui::plain(ui, Some("undo"), &tr("Reset crop"), core).clicked() { e.edits.crop = None; e.edits.angle = 0.0; }
                ui.label(egui::RichText::new(tr("Drag on the photo to draw the crop.")).size(12.0).color(pal.text3));
            }
            Tab::Filters => {
                let cur = e.edits.filter.clone();
                if ui::plain(ui, None, &tr("None"), core).clicked() { e.edits.filter = None; }
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    for (id, name) in pipeline::FILTERS {
                        let on = cur.as_ref().map(|f| f.id == *id).unwrap_or(false);
                        let r = ui::button_styled(ui, None, &tr(name), if on { pal.accent.linear_multiply(0.3) } else { pal.panel2 }, pal.text, Some(if on { pal.accent } else { pal.line2 }));
                        if r.clicked() { e.edits.filter = Some(FilterSel { id: id.to_string(), amount: Some(1.0) }); }
                    }
                });
                if let Some(f) = &mut e.edits.filter {
                    let mut a = f.amount.unwrap_or(1.0) * 100.0;
                    ui.add_space(8.0);
                    if ui.add(egui::Slider::new(&mut a, 0.0..=100.0).text(tr("Amount")).fixed_decimals(0)).changed() { f.amount = Some(a / 100.0); }
                }
            }
        });
        if e.edits != before { e.dirty = true; if !e.in_gesture { e.push_history(before); e.in_gesture = true; } }
        if !ui.input(|i| i.pointer.any_down()) { e.in_gesture = false; }
        ui.add_space(8.0);
        ui.separator();
        ui.horizontal(|ui| {
            if ui::primary(ui, Some("check"), &tr("Save"), core).clicked() { save = true; }
            if ui::plain(ui, Some("undo"), &tr("Reset"), core).clicked() { let before = e.edits.clone(); e.edits = Edits::default(); e.push_history(before); e.dirty = true; }
        });
        ui.horizontal(|ui| {
            if ui::plain(ui, Some("copy"), &tr("Copy edits"), core).clicked() { core.edit_clipboard = Some(e.edits.to_value()); core.toast(tr("Edits copied")); }
            if core.edit_clipboard.is_some() && ui::plain(ui, Some("paste"), &tr("Paste edits"), core).clicked() {
                let before = e.edits.clone();
                if let Some(v) = &core.edit_clipboard { e.edits = Edits::from_value(v); }
                e.push_history(before); e.dirty = true;
            }
        });
        if save { self.save_edit(core, p); }
        if close { self.ed = None; }
    }
}

impl Editor {
    fn push_history(&mut self, before: Edits) {
        // collapse a slider drag into one step: only push when the previous top differs
        if self.undo.last() != Some(&before) { self.undo.push(before); if self.undo.len() > 80 { self.undo.remove(0); } }
        self.redo.clear();
    }
    fn undo_step(&mut self) { if let Some(e) = self.undo.pop() { self.redo.push(std::mem::replace(&mut self.edits, e)); self.dirty = true; } }
    fn redo_step(&mut self) { if let Some(e) = self.redo.pop() { self.undo.push(std::mem::replace(&mut self.edits, e)); self.dirty = true; } }
}

fn histogram(ui: &mut egui::Ui, h: &[[u32; 64]; 3], pal: &crate::theme::Palette) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 70.0), Sense::hover());
    ui.painter().rect_filled(rect, 8, pal.bg2);
    let mx = h.iter().flat_map(|c| c.iter()).copied().max().unwrap_or(1).max(1) as f32;
    for (ch, col) in [(0, Color32::from_rgba_unmultiplied(255, 90, 90, 110)), (1, Color32::from_rgba_unmultiplied(90, 220, 120, 110)), (2, Color32::from_rgba_unmultiplied(100, 140, 255, 110))] {
        for (i, v) in h[ch].iter().enumerate() {
            let x = rect.left() + rect.width() * i as f32 / 64.0;
            let hh = (*v as f32 / mx).sqrt() * (rect.height() - 6.0);
            ui.painter().rect_filled(Rect::from_min_max(Pos2::new(x, rect.bottom() - 3.0 - hh), Pos2::new(x + rect.width() / 64.0, rect.bottom() - 3.0)), 0, col);
        }
    }
}

fn info_panel(ui: &mut egui::Ui, core: &mut Core, p: &Photo) {
    let pal = core.pal;
    ui.label(egui::RichText::new(&p.name).size(16.0).strong());
    ui.add_space(8.0);
    let mut rows: Vec<(String, String)> = vec![
        (tr("Size"), format!("{} × {} · {:.1} MB", p.w, p.h, p.size as f64 / 1048576.0)),
        (tr("Folder"), p.folder.clone()),
    ];
    if p.dated { rows.push((tr("Date"), chrono::DateTime::from_timestamp_millis(p.ts as i64).map(|d| d.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default())); }
    if let Some(c) = &p.camera { rows.push((tr("Camera"), c.clone())); }
    if let Some(l) = &p.lens { rows.push((tr("Lens"), l.clone())); }
    let mut ex = vec![];
    if let Some(f) = p.focal { ex.push(format!("{f:.0} mm")); }
    if let Some(f) = p.fnumber { ex.push(format!("ƒ/{f:.1}")); }
    if let Some(e) = p.exposure { ex.push(if e < 1.0 { format!("1/{:.0} s", 1.0 / e) } else { format!("{e:.1} s") }); }
    if let Some(i) = p.iso { ex.push(format!("ISO {i:.0}")); }
    if !ex.is_empty() { rows.push((tr("Exposure"), ex.join("  "))); }
    if let Some(g) = &p.gps { rows.push((tr("Location"), format!("{:.5}, {:.5}", g.lat, g.lon))); }
    for (k, v) in rows { ui.label(egui::RichText::new(k).size(11.0).color(pal.text3)); ui.label(egui::RichText::new(v).size(13.0)); ui.add_space(6.0); }
    ui.add_space(6.0);
    if ui::plain(ui, Some("reveal"), &tr("Show in Explorer"), core).clicked() { util::reveal(&p.path); }
}

/// Open the borderless viewer at ~78% of the monitor, centred.
fn center_window(ctx: &egui::Context) {
    let m = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1600.0, 900.0));
    let size = Vec2::new((m.x * 0.78).max(640.0), (m.y * 0.78).max(420.0)).min(m);
    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(size));
    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(Pos2::new(((m.x - size.x) / 2.0).max(0.0), ((m.y - size.y) / 2.0).max(0.0))));
}

/// Invisible resize handles along the edges and corners of a borderless window.
fn window_grips(ui: &mut egui::Ui, area: Rect) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    let g = 6.0;
    let (l, r, t, b) = (area.left(), area.right(), area.top(), area.bottom());
    let spots = [
        (Rect::from_min_max(Pos2::new(l + g, t), Pos2::new(r - g, t + g)), D::North, C::ResizeVertical),
        (Rect::from_min_max(Pos2::new(l + g, b - g), Pos2::new(r - g, b)), D::South, C::ResizeVertical),
        (Rect::from_min_max(Pos2::new(l, t + g), Pos2::new(l + g, b - g)), D::West, C::ResizeHorizontal),
        (Rect::from_min_max(Pos2::new(r - g, t + g), Pos2::new(r, b - g)), D::East, C::ResizeHorizontal),
        (Rect::from_min_max(Pos2::new(l, t), Pos2::new(l + g, t + g)), D::NorthWest, C::ResizeNwSe),
        (Rect::from_min_max(Pos2::new(r - g, t), Pos2::new(r, t + g)), D::NorthEast, C::ResizeNeSw),
        (Rect::from_min_max(Pos2::new(l, b - g), Pos2::new(l + g, b)), D::SouthWest, C::ResizeNeSw),
        (Rect::from_min_max(Pos2::new(r - g, b - g), Pos2::new(r, b)), D::SouthEast, C::ResizeNwSe),
    ];
    for (i, (rect, dir, cur)) in spots.into_iter().enumerate() {
        let resp = ui.interact(rect, egui::Id::new(("grip", i)), Sense::drag());
        if resp.hovered() || resp.dragged() { ui.ctx().set_cursor_icon(cur); }
        if resp.drag_started() { ui.ctx().send_viewport_cmd(egui::ViewportCommand::BeginResize(dir)); }
    }
}
