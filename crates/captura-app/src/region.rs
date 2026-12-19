//! Region picker: one frozen, borderless, always-on-top window per monitor.
//! Drag = region, click = window under the cursor, Shift = square, Enter = whole screen,
//! arrows nudge by 1 px, Ctrl+C copies the colour under the cursor, Esc/right click cancels.

use crate::core::Core;
use crate::i18n::tr;
use captura_core::capture::{self, Grab, RelWin, WinRect};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Stroke, TextureHandle, Vec2};

pub enum RegionState { Running, Cancelled, Selected { monitor: (i32, i32), rect: [f32; 4], img: image::RgbaImage } }

struct Mon { grab: Grab, wins: Vec<RelWin>, tex: Option<TextureHandle> }

pub struct Region {
    id: u64,
    mons: Vec<Mon>,
    /// (monitor, start, current) in that monitor's logical points
    drag: Option<(usize, Pos2, Pos2)>,
    result: Option<(usize, [f32; 4])>,
    cancel: bool,
    focused_once: bool,
}

impl Region {
    pub fn new(id: u64, grabs: Vec<Grab>, wins: Vec<WinRect>, _last: Option<(i32, i32, [f32; 4])>) -> Region {
        let mons = grabs.into_iter().map(|g| { let w = capture::windows_for(&g, &wins); Mon { grab: g, wins: w, tex: None } }).collect();
        Region { id, mons, drag: None, result: None, cancel: false, focused_once: false }
    }

    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> RegionState {
        for i in 0..self.mons.len() {
            let (x, y, w, h, scale) = { let g = &self.mons[i].grab; (g.x, g.y, g.width, g.height, g.scale) };
            let (lw, lh) = (w as f32 / scale as f32, h as f32 / scale as f32);
            let b = egui::ViewportBuilder::default().with_title("Captura capture").with_decorations(false).with_taskbar(false).with_always_on_top()
                .with_position(Pos2::new(x as f32 / scale as f32, y as f32 / scale as f32)).with_inner_size([lw, lh]).with_resizable(false);
            ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("region", self.id, i)), b, |ctx, _| { self.paint(ctx, core, i, lw, lh); });
        }
        if self.cancel { return RegionState::Cancelled; }
        if let Some((mi, r)) = self.result.take() {
            let g = &self.mons[mi].grab;
            let k = g.pixel_ratio() as f32;
            return match capture::crop(&g.image, (r[0] * k).round() as i64, (r[1] * k).round() as i64, (r[2] * k).round() as i64, (r[3] * k).round() as i64) {
                Some(img) => RegionState::Selected { monitor: (g.x, g.y), rect: r, img },
                None => RegionState::Cancelled,
            };
        }
        RegionState::Running
    }

    fn paint(&mut self, ctx: &egui::Context, core: &mut Core, mi: usize, lw: f32, lh: f32) {
        if !self.focused_once { ctx.send_viewport_cmd(egui::ViewportCommand::Focus); if mi == self.mons.len() - 1 { self.focused_once = true; } }
        if self.mons[mi].tex.is_none() {
            let t = ctx.load_texture(format!("grab{mi}"), crate::imgs::to_color(&self.mons[mi].grab.image), egui::TextureOptions::LINEAR);
            self.mons[mi].tex = Some(t);
        }
        let accent = Color32::from_rgb(0xb0, 0x7c, 0xff);
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        let tex = self.mons[mi].tex.clone().unwrap();
        egui::CentralPanel::default().frame(egui::Frame::new()).show(ctx, |ui| {
            let full = Rect::from_min_size(Pos2::ZERO, Vec2::new(lw, lh));
            let resp = ui.interact(full, egui::Id::new(("rg", mi)), egui::Sense::click_and_drag());
            let p = ui.painter();
            p.image(tex.id(), full, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
            let (shift, ptr) = ctx.input(|i| (i.modifiers.shift, i.pointer.hover_pos()));
            let mut sel: Option<Rect> = None;
            if let Some((m, a, b)) = self.drag { if m == mi {
                let mut d = b - a;
                if shift { let s = d.x.abs().max(d.y.abs()); d = Vec2::new(s * d.x.signum(), s * d.y.signum()); }
                sel = Some(Rect::from_two_pos(a, (a + d).clamp(full.min, full.max)));
            } }
            let snap = if sel.is_none() { ptr.and_then(|q| self.mons[mi].wins.iter().filter(|w| Rect::from_min_size(Pos2::new(w.x as f32, w.y as f32), Vec2::new(w.width as f32, w.height as f32)).contains(q)).next()) } else { None };
            let snap_rect = snap.map(|w| Rect::from_min_size(Pos2::new(w.x as f32, w.y as f32), Vec2::new(w.width as f32, w.height as f32)).intersect(full));
            let hole = sel.or(snap_rect);
            let dim = Color32::from_black_alpha(115);
            match hole {
                Some(h) => {
                    p.rect_filled(Rect::from_min_max(full.min, Pos2::new(full.right(), h.top())), 0, dim);
                    p.rect_filled(Rect::from_min_max(Pos2::new(full.left(), h.bottom()), full.max), 0, dim);
                    p.rect_filled(Rect::from_min_max(Pos2::new(full.left(), h.top()), Pos2::new(h.left(), h.bottom())), 0, dim);
                    p.rect_filled(Rect::from_min_max(Pos2::new(h.right(), h.top()), Pos2::new(full.right(), h.bottom())), 0, dim);
                    p.rect_stroke(h, 0, Stroke::new(2.0, accent), egui::StrokeKind::Outside);
                    let label = format!("{} × {}", h.width().round(), h.height().round());
                    let ty = if h.top() > 28.0 { h.top() - 26.0 } else { h.top() + 6.0 };
                    let g = p.layout_no_wrap(label, FontId::proportional(12.5), Color32::WHITE);
                    let r = Rect::from_min_size(Pos2::new(h.left(), ty), g.size() + Vec2::new(14.0, 8.0));
                    p.rect_filled(r, 6, Color32::from_black_alpha(190));
                    p.galley(r.min + Vec2::new(7.0, 4.0), g, Color32::WHITE);
                }
                None => { p.rect_filled(full, 0, dim); }
            }
            if let Some(q) = ptr {
                // crosshair lines
                p.line_segment([Pos2::new(q.x, 0.0), Pos2::new(q.x, lh)], Stroke::new(1.0, Color32::from_white_alpha(60)));
                p.line_segment([Pos2::new(0.0, q.y), Pos2::new(lw, q.y)], Stroke::new(1.0, Color32::from_white_alpha(60)));
                self.magnifier(ui, mi, q, lw, lh);
            }
            // input
            if resp.drag_started() { if let Some(q) = resp.interact_pointer_pos() { self.drag = Some((mi, q, q)); } }
            if resp.dragged() { if let (Some((m, a, _)), Some(q)) = (self.drag, resp.interact_pointer_pos()) { if m == mi { self.drag = Some((m, a, q)); } } }
            if resp.drag_stopped() {
                if let Some(s) = sel.filter(|s| s.width() >= 3.0 && s.height() >= 3.0) { self.result = Some((mi, [s.left(), s.top(), s.width(), s.height()])); } else { self.drag = None; }
            } else if resp.clicked_by(egui::PointerButton::Primary) {
                if let Some(s) = snap_rect { self.result = Some((mi, [s.left(), s.top(), s.width(), s.height()])); }
            }
            if resp.clicked_by(egui::PointerButton::Secondary) { self.cancel = true; }
            let (esc, enter) = ctx.input(|i| (i.key_pressed(egui::Key::Escape), i.key_pressed(egui::Key::Enter)));
            if esc { self.cancel = true; }
            if enter && ptr.is_some() { self.result = Some((mi, [0.0, 0.0, lw, lh])); }
            if ctx.input(|i| i.modifiers.command && i.key_pressed(egui::Key::C)) {
                if let Some(q) = ptr { if let Some(hex) = self.hex_at(mi, q) { crate::clip::copy_text(&hex); core.toast(format!("{} {hex}", tr("Copied"))); } }
            }
            // arrows move the pointer by one pixel is not possible from egui; they nudge the selection instead
            if let Some((m, a, b)) = self.drag { if m == mi {
                let d = ctx.input(|i| Vec2::new(i.key_pressed(egui::Key::ArrowRight) as i32 as f32 - i.key_pressed(egui::Key::ArrowLeft) as i32 as f32, i.key_pressed(egui::Key::ArrowDown) as i32 as f32 - i.key_pressed(egui::Key::ArrowUp) as i32 as f32));
                if d != Vec2::ZERO { self.drag = Some((m, a, b + d)); }
            } }
            ctx.request_repaint();
        });
    }

    fn hex_at(&self, mi: usize, q: Pos2) -> Option<String> {
        let g = &self.mons[mi].grab;
        let k = g.pixel_ratio() as f32;
        let (x, y) = ((q.x * k) as u32, (q.y * k) as u32);
        (x < g.image.width() && y < g.image.height()).then(|| { let p = g.image.get_pixel(x, y).0; format!("#{:02X}{:02X}{:02X}", p[0], p[1], p[2]) })
    }

    fn magnifier(&self, ui: &mut egui::Ui, mi: usize, q: Pos2, lw: f32, lh: f32) {
        let g = &self.mons[mi].grab;
        let k = g.pixel_ratio() as f32;
        let (cx, cy) = ((q.x * k) as i32, (q.y * k) as i32);
        let cell = 9.0;
        let size = 15.0 * cell;
        let mut pos = q + Vec2::new(22.0, 22.0);
        if pos.x + size > lw { pos.x = q.x - 22.0 - size; }
        if pos.y + size + 26.0 > lh { pos.y = q.y - 22.0 - size - 26.0; }
        let p = ui.painter();
        p.rect_filled(Rect::from_min_size(pos - Vec2::splat(2.0), Vec2::new(size + 4.0, size + 30.0)), 6, Color32::from_black_alpha(220));
        for dy in 0..15 { for dx in 0..15 {
            let (px, py) = (cx + dx - 7, cy + dy - 7);
            let c = if px >= 0 && py >= 0 && (px as u32) < g.image.width() && (py as u32) < g.image.height() { let v = g.image.get_pixel(px as u32, py as u32).0; Color32::from_rgb(v[0], v[1], v[2]) } else { Color32::BLACK };
            p.rect_filled(Rect::from_min_size(pos + Vec2::new(dx as f32 * cell, dy as f32 * cell), Vec2::splat(cell)), 0, c);
        } }
        p.rect_stroke(Rect::from_min_size(pos + Vec2::splat(7.0 * cell), Vec2::splat(cell)), 0, Stroke::new(1.5, Color32::WHITE), egui::StrokeKind::Outside);
        if let Some(h) = self.hex_at(mi, q) { p.text(pos + Vec2::new(size / 2.0, size + 14.0), Align2::CENTER_CENTER, h, FontId::monospace(12.5), Color32::WHITE); }
    }
}
