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
    /// filmstrip scrub: velocity in photos per second (fling), and whether the strip is being dragged
    film_vel: f32,
    film_drag: bool,
    last_wheel: Instant,
    ed: Option<Editor>,
    confirm_delete: bool,
    started: bool,
    /// scale the photo was drawn at last frame, for the zoom % in the bar
    shown_scale: f32,
    more_open: bool,
}

impl Viewer {
    pub fn new(id: u64, list: Vec<Photo>, index: usize, standalone: bool, folder: String, in_library: bool) -> Viewer {
        Viewer {
            id, index: index.min(list.len().saturating_sub(1)), list, standalone, folder, in_library, want_edit: false, fullscreen: None, zoom: None, pan: Vec2::ZERO,
            info: false, last_move: Instant::now(), film_pos: f32::NAN, film_vel: 0.0, film_drag: false, last_wheel: Instant::now(), ed: None, confirm_delete: false, started: false, shown_scale: 1.0, more_open: false,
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
        let bar_visible = !auto_hide || editing || self.last_move.elapsed() < Duration::from_millis(2600) || self.more_open;
        if !bar_visible { ctx.set_cursor_icon(egui::CursorIcon::None); } else if auto_hide { ctx.request_repaint_after(Duration::from_millis(400)); }
        if !self.keys(ctx, core, &p) { return false; }
        let opacity = core.viewer_opacity();
        let backdrop = Color32::from_rgba_unmultiplied(8, 9, 12, 255).gamma_multiply(0.45 + 0.55 * opacity);
        // side panels first so the image gets the rest
        if editing {
            egui::SidePanel::right("editor").exact_width(320.0).resizable(false).frame(egui::Frame::new().fill(pal.panel).inner_margin(14)).show(ctx, |ui| self.editor_panel(ui, core, &p));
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
            // `.pv.idle`: the skirt fades and drops 24 px, the top buttons fade
            let vis = ui.ctx().animate_bool_with_time(egui::Id::new("pv-vis"), bar_visible, 0.35);
            if vis > 0.0 { close = self.chrome(ui, core, &p, area, vis); }
            if self.info && !editing { info_box(ui, &p, area); }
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
        // web viewer's `avail()`: 40 px at the sides, 54 px on top, the 158 px skirt below (none while editing)
        let (side, top, bottom) = if self.ed.is_some() { (0.0, 0.0, 0.0) } else { (40.0, 54.0, 158.0) };
        let avail = Vec2::new((area.width() - side * 2.0).max(100.0), (area.height() - top - bottom).max(100.0));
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
        let center = Pos2::new(area.center().x, area.top() + top + (area.height() - top - bottom) / 2.0) + self.pan;
        let rect = Rect::from_center_size(center, size);
        ui.painter().with_clip_rect(area).image(tid, rect, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        if let Some(e) = &mut self.ed { e.img_rect = rect; }
        if editing_crop { self.crop_overlay(ui, rect, resp); }
        self.shown_scale = scale;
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

    // ---------- chrome: `.pv-top` buttons, `.pv-skirt` with the filmstrip and `.pv-bar` ----------
    fn chrome(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo, area: Rect, vis: f32) -> bool {
        let mut close = false;
        let editing = self.ed.is_some();
        ui.set_opacity(vis);
        // top right: [library] window/fullscreen, close
        {
            let mut x = area.right() - 12.0;
            let y = area.top() + 10.0;
            let mut top = |ui: &mut egui::Ui, ic: &str, tip: &str| -> bool { x -= 36.0; let r = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(36.0)); x -= 6.0; pv_btn(ui, r, ic, tip, Kind::Small, false) };
            if top(ui, "close", &tr("Exit (Esc)")) { close = true; }
            let fs = self.fullscreen.unwrap_or(true);
            if top(ui, if fs { "restore" } else { "fullscreen" }, &if fs { tr("Window mode (F11)") } else { tr("Full screen (F11)") }) { self.toggle_fullscreen(ui.ctx()); }
            if self.standalone && top(ui, "photos", &tr("Open Captura library")) { core.cmds.push(Cmd::OpenLibrary); }
        }
        if editing { return close; }
        // skirt: 158 px, transparent to 55 % black at 45 %; slides down 24 px when idle
        let drop = 24.0 * (1.0 - vis);
        let skirt = Rect::from_min_max(Pos2::new(area.left(), area.bottom() - 158.0 + drop), Pos2::new(area.right(), area.bottom() + drop));
        let mut m = egui::Mesh::default();
        let stops = [(0.0, 0u8), (0.45, 140), (1.0, 140)];
        for (i, (f, a)) in stops.iter().enumerate() {
            let yy = skirt.top() + skirt.height() * f;
            m.colored_vertex(Pos2::new(skirt.left(), yy), Color32::from_black_alpha(*a));
            m.colored_vertex(Pos2::new(skirt.right(), yy), Color32::from_black_alpha(*a));
            if i > 0 { let k = (i as u32) * 2; m.add_triangle(k - 2, k - 1, k); m.add_triangle(k - 1, k, k + 1); }
        }
        ui.painter().add(egui::Shape::mesh(m));
        // the bar: status | actions pill | zoom text, padding 4 18 14; the film (92 px) sits on top of it
        let bar_h = 46.0 + 10.0 + 4.0 + 14.0;
        let bar = Rect::from_min_max(Pos2::new(skirt.left() + 18.0, skirt.bottom() - bar_h + 4.0), Pos2::new(skirt.right() - 18.0, skirt.bottom() - 14.0));
        let film = Rect::from_min_max(Pos2::new(skirt.left(), bar.top() - 4.0 - 92.0), Pos2::new(skirt.right(), bar.top() - 4.0));
        self.filmstrip(ui, core, film);
        // actions pill
        let items: [(&str, &str, String); 13] = [
            ("nav", "left", tr("Previous photo (←)")), ("nav", "right", tr("Next photo (→)")), ("gap", "", String::new()),
            ("small", "zoomout", tr("Zoom out (−)")), ("small", "1:1", tr("Zoom to 1:1 (1)")), ("small", "zoom", tr("Zoom in (+)")), ("gap", "", String::new()),
            ("small", "rotate", tr("Rotate counter-clockwise ([)")), ("small", "rotateR", tr("Rotate clockwise (])")), ("gap", "", String::new()),
            ("small", "play", tr("Play slideshow (F5)")), ("small", "star", tr("Star (S)")), ("small", "edit", tr("Edit (E)")),
        ];
        let w_of = |k: &str| match k { "nav" => 46.0, "gap" => 10.0, _ => 36.0 };
        let inner: f32 = items.iter().map(|i| w_of(i.0)).sum::<f32>() + 36.0 + 6.0 * items.len() as f32;
        let pill = Rect::from_center_size(Pos2::new(bar.center().x, bar.center().y), Vec2::new(inner + 20.0, 46.0 + 10.0));
        ui.painter().rect(pill, 255, Color32::from_rgba_unmultiplied(20, 21, 25, 179), Stroke::new(1.0, Color32::from_white_alpha(20)), egui::StrokeKind::Inside);
        let mut x = pill.left() + 10.0;
        let fit_now = self.zoom.is_none();
        for (kind, ic, tip) in items.iter() {
            let w = w_of(kind);
            if *kind == "gap" { x += w + 6.0; continue; }
            let r = Rect::from_center_size(Pos2::new(x + w / 2.0, pill.center().y), Vec2::splat(w));
            x += w + 6.0;
            let k = if *kind == "nav" { Kind::Nav } else { Kind::Small };
            if pv_btn(ui, r, ic, tip, k, *ic == "star" && p.star) {
                match *ic {
                    "left" => self.go(self.index as isize - 1),
                    "right" => self.go(self.index as isize + 1),
                    "zoomout" => self.zoom = Some((self.shown_scale / 1.25).max(0.02)),
                    "zoom" => self.zoom = Some((self.shown_scale * 1.25).min(16.0)),
                    "1:1" => { if fit_now || (self.shown_scale - 1.0).abs() > 0.001 { self.zoom = Some(1.0); } else { self.zoom = None; } self.pan = Vec2::ZERO; }
                    "rotate" => self.rotate(core, p, -1),
                    "rotateR" => self.rotate(core, p, 1),
                    "play" => core.cmds.push(Cmd::Slideshow { list: self.list.clone(), index: self.index }),
                    "star" => core.patch(&[p.id.clone()], PhotoPatch { star: Some(!p.star), ..Default::default() }),
                    "edit" => self.start_edit(core),
                    _ => {}
                }
            }
        }
        let more_r = Rect::from_center_size(Pos2::new(x + 18.0, pill.center().y), Vec2::splat(36.0));
        let more = pv_btn_resp(ui, more_r, "more", &tr("More options"), Kind::Small, false);
        self.more_menu(ui, core, p, &more);
        // status (left) and zoom (right), with a 1 px dark text shadow
        let shadow = |ui: &egui::Ui, pos: Pos2, al: Align2, t: &str, f: FontId, c: Color32| { ui.painter().text(pos + Vec2::new(0.0, 1.0), al, t, f.clone(), Color32::from_black_alpha(200)); ui.painter().text(pos, al, t, f, c); };
        let max_w = (pill.left() - bar.left() - 16.0).max(40.0);
        let name = if p.caption.trim().is_empty() { p.name.clone() } else { p.caption.clone() };
        let mut job = egui::text::LayoutJob::simple_singleline(name, crate::theme::semi(13.5), Color32::from_rgb(0xf2, 0xf2, 0xf4));
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
        let g = ui.painter().layout_job(job);
        let gh = g.size().y;
        let ty = pill.center().y - (gh + 17.0) / 2.0;
        ui.painter().galley(Pos2::new(bar.left(), ty + 1.0), g.clone(), Color32::from_black_alpha(200));
        ui.painter().galley(Pos2::new(bar.left(), ty), g, Color32::WHITE);
        let dims = if p.w > 0 { format!("{} × {}", p.w, p.h) } else { String::new() };
        let sub = [crate::i18n::trv("{i} of {n}", &[("i", (self.index + 1).to_string()), ("n", self.list.len().to_string())]), dims, fmt_bytes(p.size)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join("  ·  ");
        shadow(ui, Pos2::new(bar.left(), ty + gh + 1.0), Align2::LEFT_TOP, &sub, FontId::proportional(12.5), Color32::from_rgb(0xb9, 0xbc, 0xc6));
        shadow(ui, Pos2::new(bar.right(), pill.center().y), Align2::RIGHT_CENTER, &format!("{}%", (self.shown_scale * 100.0).round()), crate::theme::semi(13.0), Color32::from_rgb(0xd6, 0xd8, 0xe0));
        close
    }

    /// `.pv-film`: 62 px cards with a white border; ±1 sit 92 px out, the rest 58 px apart, turned away (3D) or flat.
    fn filmstrip(&mut self, ui: &mut egui::Ui, core: &mut Core, film: Rect) {
        let n = self.list.len() as isize;
        if n == 0 { return; }
        let flat = core.s_str("filmstrip") == Some("flat");
        let target = self.index as f32;
        if self.film_pos.is_nan() { self.film_pos = target; }
        let dt = ui.ctx().input(|i| i.stable_dt).min(0.05);
        // drag anywhere on the strip to scrub, iPhone-style: the strip follows the finger and the photo follows the strip,
        // a fling keeps it coasting and it settles on the nearest photo
        let strip = ui.interact(film, egui::Id::new("film-strip"), Sense::click_and_drag());
        let step = if flat { 80.0 } else { 64.0 };
        let last = (n - 1) as f32;
        if strip.drag_started() { self.film_drag = true; self.film_vel = 0.0; }
        if self.film_drag && strip.dragged() {
            let dx = strip.drag_delta().x;
            let d = -dx / step;
            self.film_pos = (self.film_pos + d).clamp(-0.4, last + 0.4);
            if dt > 0.0 { self.film_vel = self.film_vel * 0.6 + (d / dt) * 0.4; }
            ui.ctx().request_repaint();
        }
        if strip.drag_stopped() {
            self.film_drag = false;
            // a fling below ~2 photos/s is just a release
            if self.film_vel.abs() < 2.0 { self.film_vel = 0.0; }
        }
        if !self.film_drag && self.film_vel != 0.0 {
            self.film_pos += self.film_vel * dt;
            self.film_vel *= (-3.5 * dt).exp();
            if self.film_pos <= 0.0 || self.film_pos >= last { self.film_pos = self.film_pos.clamp(0.0, last); self.film_vel = 0.0; }
            if self.film_vel.abs() < 1.5 { self.film_vel = 0.0; }
            ui.ctx().request_repaint();
        }
        if self.film_drag || self.film_vel != 0.0 {
            // the shown photo tracks the strip
            let i = self.film_pos.round().clamp(0.0, last) as isize;
            if i != self.index as isize { self.go(i); }
        } else {
            let diff = target - self.film_pos;
            if diff.abs() > 0.002 {
                self.film_pos += diff * (1.0 - (-12.0 * dt).exp());
                ui.ctx().request_repaint();
            } else { self.film_pos = target; }
        }
        let cx = film.center().x;
        let c0 = self.film_pos.round() as isize;
        // far cards first so the centre one is painted on top
        let mut order: Vec<isize> = ((c0 - 9)..=(c0 + 9)).filter(|i| *i >= 0 && *i < n).collect();
        order.sort_by(|a, b| (*b as f32 - self.film_pos).abs().partial_cmp(&(*a as f32 - self.film_pos).abs()).unwrap());
        let painter = ui.painter().with_clip_rect(film.expand2(Vec2::new(0.0, 40.0)));
        // painted far to near, so the last card under the pointer is the one on top
        let mut hits: Vec<(isize, Rect)> = Vec::new();
        for i in order {
            let o = i as f32 - self.film_pos;
            let a = o.abs();
            let sign = o.signum();
            let x = if flat { o * 80.0 } else { sign * if a <= 1.0 { a * 92.0 } else { 92.0 + (a - 1.0) * 58.0 } };
            let near = (1.0 - a).clamp(0.0, 1.0);
            let scale = 1.0 + near * if flat { 0.12 } else { 0.22 };
            // perspective 700 px: translateZ(-26 px per step) shrinks the far cards
            let z = if flat { 0.0 } else { -a.min(5.0) * 26.0 };
            let persp = 700.0 / (700.0 - z);
            let ph = self.list[i as usize].clone();
            let ar = if ph.w > 0 && ph.h > 0 { ph.w as f32 / ph.h as f32 } else { 1.33 };
            let w = (62.0 * ar).clamp(36.0, 110.0) * scale * persp;
            let h = 62.0 * scale * persp;
            let ry = if flat { 0.0 } else { (a * 28.0).min(55.0).to_radians() };
            let vw = w * ry.cos(); // turned card looks narrower
            let center = Pos2::new(cx + x * persp, film.top() + 12.0 + 31.0);
            let r = Rect::from_center_size(center, Vec2::new(vw, h));
            let alpha = (1.0 - (a - 5.0).max(0.0) * 0.25).clamp(0.0, 1.0);
            if alpha <= 0.0 || r.right() < film.left() || r.left() > film.right() { continue; }
            // the far edge gets shorter, like `rotateY` under perspective
            let tilt = h * 0.5 * (ry.sin() * w / 700.0);
            let (lt, rt) = if o < 0.0 { (tilt, 0.0) } else { (0.0, tilt) };
            let quad = [Pos2::new(r.left(), r.top() + lt), Pos2::new(r.right(), r.top() + rt), Pos2::new(r.right(), r.bottom() - rt), Pos2::new(r.left(), r.bottom() - lt)];
            hits.push((i, r));
            let cur = i == self.index as isize;
            // no frame: only the current card gets a thin accent ring
            let b: f32 = 0.0;
            if cur {
                let g = 2.0;
                let ring = vec![quad[0] + Vec2::new(-g, -g), quad[1] + Vec2::new(g, -g), quad[2] + Vec2::new(g, g), quad[3] + Vec2::new(-g, g)];
                painter.add(egui::Shape::convex_polygon(ring, core.pal.accent.gamma_multiply(alpha), Stroke::NONE));
            }
            painter.add(egui::Shape::convex_polygon(quad.to_vec(), Color32::from_rgb(0x1c, 0x1d, 0x22).gamma_multiply(alpha), Stroke::NONE));
            if let Some((tid, sz)) = core.imgs.thumb(&ph).map(|t| (t.id(), t.size_vec2())) {
                let (ta, ra) = (sz.x / sz.y, w / h);
                let uv = if ta > ra { let k = ra / ta; Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0)) } else { let k = ta / ra; Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0)) };
                let col = Color32::WHITE.gamma_multiply(alpha);
                let mut m = egui::Mesh::with_texture(tid);
                for (pt, t) in quad.iter().zip([uv.left_top(), uv.right_top(), uv.right_bottom(), uv.left_bottom()]) { m.vertices.push(egui::epaint::Vertex { pos: *pt, uv: t, color: col }); }
                m.indices.extend([0, 1, 2, 0, 2, 3]);
                painter.add(egui::Shape::mesh(m));
                // `-webkit-box-reflect: below 3px`, fading in from 60 % to 18 % white
                let gap = b * 2.0 + 3.0;
                let rh = (quad[3].y - quad[0].y) * 0.4;
                let mut m = egui::Mesh::with_texture(tid);
                let top_l = quad[3] + Vec2::new(0.0, gap); let top_r = quad[2] + Vec2::new(0.0, gap);
                let fade = |a: f32| Color32::from_white_alpha((a * 255.0 * alpha) as u8);
                m.vertices.push(egui::epaint::Vertex { pos: top_l, uv: uv.left_bottom(), color: fade(0.18) });
                m.vertices.push(egui::epaint::Vertex { pos: top_r, uv: uv.right_bottom(), color: fade(0.18) });
                m.vertices.push(egui::epaint::Vertex { pos: top_r + Vec2::new(0.0, rh), uv: Pos2::new(uv.right(), uv.bottom() - uv.height() * 0.4), color: fade(0.0) });
                m.vertices.push(egui::epaint::Vertex { pos: top_l + Vec2::new(0.0, rh), uv: Pos2::new(uv.left(), uv.bottom() - uv.height() * 0.4), color: fade(0.0) });
                m.indices.extend([0, 1, 2, 0, 2, 3]);
                painter.add(egui::Shape::mesh(m));
            }
        }
        let under = strip.hover_pos().and_then(|p| hits.iter().rev().find(|(_, r)| r.contains(p)).copied());
        if let Some((i, _)) = under {
            let name = self.list[i as usize].name.clone();
            let strip = strip.on_hover_cursor(if self.film_drag { egui::CursorIcon::Grabbing } else { egui::CursorIcon::PointingHand });
            if !self.film_drag && self.film_vel == 0.0 { strip.clone().on_hover_text(name); }
            if strip.clicked() { self.film_vel = 0.0; self.go(i); }
        }
    }

    /// `.pv-menu`: info, Explorer, export | wheel zoom, auto-hide | (standalone) add folder, library, recycle bin.
    fn more_menu(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo, anchor: &egui::Response) {
        let id = egui::Id::new("pv-more");
        if anchor.clicked() { self.more_open = !self.more_open; }
        if !self.more_open { return; }
        let pos = Pos2::new(anchor.rect.left().min(ui.max_rect().right() - 330.0), anchor.rect.top() - 10.0);
        let mut close = false;
        let area = egui::Area::new(id).order(egui::Order::Foreground).pivot(Align2::LEFT_BOTTOM).fixed_pos(pos).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(Color32::from_rgb(0x1b, 0x1c, 0x21)).stroke(Stroke::new(1.0, Color32::from_rgb(0x2c, 0x2e, 0x36))).corner_radius(12).inner_margin(6)
                .shadow(egui::Shadow { offset: [0, 16], blur: 40, spread: 0, color: Color32::from_black_alpha(153) }).show(ui, |ui| {
                ui.set_min_width(308.0);
                ui.spacing_mut().item_spacing.y = 0.0;
                let mut item = |ui: &mut egui::Ui, label: &str, checked: Option<bool>| -> bool {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
                    if resp.hovered() { ui.painter().rect_filled(r, 8, Color32::from_rgb(0x2a, 0x2c, 0x34)); }
                    if checked == Some(true) { ui.painter().text(Pos2::new(r.left() + 10.0, r.center().y), Align2::LEFT_CENTER, "✓", crate::theme::semi(14.0), Color32::from_rgb(0x7c, 0x8c, 0xff)); }
                    ui.painter().text(Pos2::new(r.left() + 34.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), Color32::from_gray(0xee));
                    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                };
                let hr = |ui: &mut egui::Ui| { ui.add_space(5.0); let r = ui.available_rect_before_wrap(); ui.painter().hline(r.left() + 4.0..=r.right() - 4.0, r.top(), Stroke::new(1.0, Color32::from_rgb(0x2c, 0x2e, 0x36))); ui.add_space(6.0); };
                if item(ui, &tr("Photo info  (I)"), Some(self.info)) { self.info = !self.info; close = true; }
                if item(ui, &tr("Show in Explorer"), None) { util::reveal(&p.path); close = true; }
                if item(ui, &tr("Export…"), None) { core.cmds.push(Cmd::Export { photos: vec![p.clone()], name: String::new() }); close = true; }
                hr(ui);
                let wz = core.s_bool("wheelZoom", true);
                if item(ui, &tr("Zoom with mouse wheel (hold Ctrl to navigate)"), Some(wz)) { core.set_setting("wheelZoom", serde_json::json!(!wz)); close = true; }
                let ah = core.s_bool("autoHideBar", true);
                if item(ui, &tr("Auto-hide action bar"), Some(ah)) { core.set_setting("autoHideBar", serde_json::json!(!ah)); close = true; }
                if self.standalone {
                    hr(ui);
                    if !self.in_library && item(ui, &tr("Add this folder to Captura"), None) {
                        if let Some(dir) = std::path::Path::new(&p.path).parent() { match core.lib.add_folder(dir) { Ok(_) => { self.in_library = true; core.reload(); core.toast(tr("Folder added to your library")); } Err(e) => core.toast(e) } }
                        close = true;
                    }
                    if item(ui, &tr("Open Captura library"), None) { core.cmds.push(Cmd::OpenLibrary); close = true; }
                    if item(ui, &tr("Move to Recycle Bin  (Del)"), None) { self.confirm_delete = true; close = true; }
                }
            });
        });
        if close || (area.response.clicked_elsewhere() && !anchor.clicked()) || ui.input(|i| i.key_pressed(egui::Key::Escape)) { self.more_open = false; }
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
            // like the web viewer: menu, then zoom back to fit, then close
            if self.confirm_delete { self.confirm_delete = false; } else if self.more_open { self.more_open = false; } else if self.ed.is_some() { self.ed = None; } else if self.zoom.is_some() { self.zoom = None; self.pan = Vec2::ZERO; } else { return false; }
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

/// `.pv-info`: floating box top-left, 74 px key column.
fn info_box(ui: &mut egui::Ui, p: &Photo, area: Rect) {
    let mut rows: Vec<(String, String)> = vec![(tr("File"), p.name.clone())];
    if p.dated { rows.push((tr("Taken"), chrono::DateTime::from_timestamp_millis(p.ts as i64).map(|d| d.with_timezone(&chrono::Local).format("%d.%m.%Y %H:%M").to_string()).unwrap_or_default())); }
    rows.push((tr("Size"), [if p.w > 0 { format!("{} × {}", p.w, p.h) } else { String::new() }, fmt_bytes(p.size)].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")));
    if let Some(c) = &p.camera { rows.push((tr("Camera"), c.clone())); }
    if let Some(l) = &p.lens { rows.push((tr("Lens"), l.clone())); }
    let mut ex = vec![];
    if let Some(f) = p.fnumber { ex.push(format!("ƒ/{}", format!("{f:.1}").trim_end_matches(".0"))); }
    if let Some(e) = p.exposure { ex.push(if e < 1.0 { format!("1/{:.0}", 1.0 / e) } else { format!("{e}s") }); }
    if let Some(f) = p.focal { ex.push(format!("{f:.0} mm")); }
    if let Some(i) = p.iso { ex.push(format!("{}{i:.0}", tr("ISO "))); }
    if !ex.is_empty() { rows.push((tr("Exposure"), ex.join("  "))); }
    if let Some(g) = &p.gps { rows.push((tr("Location"), format!("{:.5}, {:.5}", g.lat, g.lon))); }
    rows.push((tr("Folder"), p.folder.clone()));
    egui::Area::new(egui::Id::new("pv-info")).order(egui::Order::Foreground).fixed_pos(area.min + Vec2::new(16.0, 14.0)).show(ui.ctx(), |ui| {
        egui::Frame::new().fill(Color32::from_rgba_unmultiplied(18, 19, 23, 209)).stroke(Stroke::new(1.0, Color32::from_white_alpha(20))).corner_radius(12).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_min_width(232.0);
            ui.set_max_width(352.0);
            ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
            for (k, v) in rows {
                ui.horizontal_top(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::new(74.0, 16.0), Sense::hover());
                    ui.painter().text(r.left_center(), Align2::LEFT_CENTER, k, FontId::proportional(12.5), Color32::from_rgb(0x9a, 0x9d, 0xaa));
                    ui.add(egui::Label::new(egui::RichText::new(v).size(12.5).color(Color32::from_rgb(0xf2, 0xf2, 0xf4))).wrap());
                });
            }
        });
    });
}

/// `fmtBytes` of the web version: 1024 steps, one decimal below 10.
fn fmt_bytes(n: u64) -> String {
    if n < 1024 { return format!("{n} B"); }
    let mut v = n as f64; let mut i = 0;
    let u = ["KB", "MB", "GB"];
    loop { v /= 1024.0; if v < 1024.0 || i == 2 { break; } i += 1; }
    if v < 10.0 { format!("{v:.1} {}", u[i]) } else { format!("{v:.0} {}", u[i]) }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind { Small, Nav }

/// `.pv-btn`: round, grey vertical gradient with a 1 px light border; `.nav` is bigger and accent blue. Returns clicked.
fn pv_btn(ui: &mut egui::Ui, r: Rect, ic: &str, tip: &str, kind: Kind, on: bool) -> bool { pv_btn_resp(ui, r, ic, tip, kind, on).clicked() }

fn pv_btn_resp(ui: &mut egui::Ui, r: Rect, ic: &str, tip: &str, kind: Kind, on: bool) -> egui::Response {
    let resp = ui.interact(r, egui::Id::new(("pvb", ic)), Sense::click());
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
    let down = resp.is_pointer_button_down_on();
    let press = if down { 0.94 } else { 1.0 };
    let c = r.center();
    let rad = r.width() / 2.0 * press;
    let p = ui.painter();
    // minimal: a flat translucent disc that only brightens on hover; nav arrows get a faint fill so they read as primary
    let base = if kind == Kind::Nav { 22.0 } else { 0.0 };
    let a = base + 26.0 * hov + if down { 14.0 } else { 0.0 };
    if a > 0.0 { p.circle_filled(c, rad, Color32::from_white_alpha(a as u8)); }
    let col = if on { Color32::from_rgb(0xff, 0xc9, 0x4d) } else { Color32::from_rgb(0xe8, 0xe9, 0xee).lerp_to_gamma(Color32::WHITE, hov) };
    match ic {
        "1:1" => { p.text(c, Align2::CENTER_CENTER, "1:1", FontId::proportional(11.5), col); }
        "zoomout" => {
            let s = 18.0 * press / 24.0; let o = c - Vec2::splat(12.0 * s);
            let pt = |x: f32, y: f32| o + Vec2::new(x, y) * s;
            p.circle_stroke(pt(11.0, 11.0), 7.0 * s, Stroke::new(1.5 * s, col));
            p.line_segment([pt(20.0, 20.0), pt(16.5, 16.5)], Stroke::new(1.5 * s, col));
            p.line_segment([pt(8.0, 11.0), pt(14.0, 11.0)], Stroke::new(1.5 * s, col));
        }
        _ => {
            let sz = if kind == Kind::Nav { 22.0 } else { 18.0 } * press;
            let ir = Rect::from_center_size(c, Vec2::splat(sz));
            if on && ic == "star" { icons::paint_filled(p, ir, ic, col); } else { icons::paint_w(p, ir, ic, col, 1.5); }
        }
    }
    resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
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
