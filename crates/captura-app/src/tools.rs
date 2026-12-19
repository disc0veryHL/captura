//! Slideshow, export and collage windows.

use crate::core::Core;
use crate::i18n::{tr, trv};
use crate::ui;
use captura_core::pipeline::{self, Edits};
use captura_core::{thumbs, Photo};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, Sense, TextureHandle, Vec2};
use image::RgbaImage;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

struct Slideshow { id: u64, list: Vec<Photo>, index: usize, paused: bool, last: Instant, last_move: Instant }

struct Export { id: u64, photos: Vec<Photo>, name: String, format: u8, edge: u32, quality: u8, rx: Option<Receiver<Result<usize, String>>>, msg: String }

struct Collage { id: u64, photos: Vec<Photo>, cols: usize, gap: f32, bg: [u8; 3], aspect: usize, tex: Option<TextureHandle>, img: Option<RgbaImage>, rx: Option<Receiver<RgbaImage>>, sources: Vec<RgbaImage>, loading: Option<Receiver<Vec<RgbaImage>>>, dirty: bool }

#[derive(Default)]
pub struct Tools { shows: Vec<Slideshow>, exports: Vec<Export>, collages: Vec<Collage> }

impl Tools {
    pub fn slideshow(&mut self, id: u64, list: Vec<Photo>, index: usize) {
        if list.is_empty() { return; }
        self.shows.push(Slideshow { id, index: index.min(list.len() - 1), list, paused: false, last: Instant::now(), last_move: Instant::now() });
    }
    pub fn export(&mut self, id: u64, photos: Vec<Photo>, name: String) {
        let name = if name.is_empty() { "Captura".to_string() } else { name };
        self.exports.push(Export { id, photos, name, format: 0, edge: 0, quality: 90, rx: None, msg: String::new() });
    }
    pub fn collage(&mut self, id: u64, photos: Vec<Photo>) {
        if photos.is_empty() { return; }
        let (tx, rx) = channel();
        let list: Vec<String> = photos.iter().map(|p| p.path.clone()).collect();
        std::thread::spawn(move || {
            let imgs: Vec<RgbaImage> = list.iter().filter_map(|p| {
                let o = captura_core::meta::read(std::path::Path::new(p)).orientation;
                thumbs::decode_oriented(std::path::Path::new(p), o).ok().map(|i| thumbs::fit_within(i, 1400))
            }).collect();
            let _ = tx.send(imgs);
        });
        let cols = (photos.len() as f32).sqrt().ceil() as usize;
        self.collages.push(Collage { id, photos, cols, gap: 8.0, bg: [20, 22, 28], aspect: 1, tex: None, img: None, rx: None, sources: vec![], loading: Some(rx), dirty: true });
    }

    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) {
        let slides = std::mem::take(&mut self.shows);
        self.shows = slides.into_iter().filter_map(|mut s| if s.show(ctx, core) { Some(s) } else { None }).collect();
        let ex = std::mem::take(&mut self.exports);
        self.exports = ex.into_iter().filter_map(|mut e| if e.show(ctx, core) { Some(e) } else { None }).collect();
        let co = std::mem::take(&mut self.collages);
        self.collages = co.into_iter().filter_map(|mut c| if c.show(ctx, core) { Some(c) } else { None }).collect();
    }
}

impl Slideshow {
    fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let secs = core.s_f64("slideSeconds", 5.0).max(1.0);
        let mut keep = true;
        let b = egui::ViewportBuilder::default().with_title("Captura slideshow").with_fullscreen(true).with_decorations(false);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("slides", self.id)), b, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested() || i.key_pressed(egui::Key::Escape)) { keep = false; return; }
            if ctx.input(|i| i.pointer.delta() != Vec2::ZERO) { self.last_move = Instant::now(); }
            let n = self.list.len();
            let (right, left, space) = ctx.input(|i| (i.key_pressed(egui::Key::ArrowRight) || i.key_pressed(egui::Key::ArrowDown), i.key_pressed(egui::Key::ArrowLeft) || i.key_pressed(egui::Key::ArrowUp), i.key_pressed(egui::Key::Space)));
            if space { self.paused = !self.paused; }
            if right { self.index = (self.index + 1) % n; self.last = Instant::now(); }
            if left { self.index = (self.index + n - 1) % n; self.last = Instant::now(); }
            if !self.paused && self.last.elapsed().as_secs_f64() >= secs { self.index = (self.index + 1) % n; self.last = Instant::now(); }
            ctx.request_repaint_after(Duration::from_millis(250));
            let p = self.list[self.index].clone();
            let nxt = self.list[(self.index + 1) % n].clone();
            core.imgs.prefetch(&nxt);
            if self.last_move.elapsed() > Duration::from_secs(2) { ctx.set_cursor_icon(egui::CursorIcon::None); }
            egui::CentralPanel::default().frame(egui::Frame::new().fill(Color32::BLACK)).show(ctx, |ui| {
                let area = ui.max_rect();
                if let Some(f) = core.imgs.full(&p) {
                    let sz = f.tex.size_vec2();
                    let (fw, fh) = { let e = p.edits.as_ref().map(Edits::from_value).unwrap_or_default(); let (w, h) = pipeline::frame_size(p.w.max(1), p.h.max(1), &e); let c = e.crop.map(|c| (c.w, c.h)).unwrap_or((1.0, 1.0)); (w as f32 * c.0, h as f32 * c.1) };
                    let ar = if fw > 1.0 { fw / fh } else { sz.x / sz.y };
                    let k = (area.width() / ar).min(area.height());
                    ui.painter().image(f.tex.id(), Rect::from_center_size(area.center(), Vec2::new(k * ar, k)), Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
                } else { ui.painter().text(area.center(), Align2::CENTER_CENTER, tr("Loading…"), FontId::proportional(16.0), Color32::from_white_alpha(150)); }
                if self.paused { ui.painter().text(area.right_top() + Vec2::new(-20.0, 16.0), Align2::RIGHT_TOP, tr("Paused"), FontId::proportional(14.0), Color32::from_white_alpha(170)); }
                if ui.input(|i| i.pointer.any_click()) { self.index = (self.index + 1) % n; self.last = Instant::now(); }
            });
        });
        keep
    }
}

impl Export {
    fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        if let Some(rx) = &self.rx { if let Ok(r) = rx.try_recv() {
            self.rx = None;
            match r { Ok(n) => { core.toast(trv("Exported {n} photos", &[("n", n.to_string())])); return false; } Err(e) => self.msg = e }
        } }
        let (mut go, mut cancel, mut open) = (false, false, true);
        let busy = self.rx.is_some();
        // own window: the host's root viewport is invisible, a modal there would never be seen
        let b = egui::ViewportBuilder::default().with_title(tr("Export")).with_inner_size([540.0, 380.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("export", self.id)), b, |ctx, _| {
        if ctx.input(|i| i.viewport().close_requested()) { open = false; return; }
        open = ui::modal(ctx, core.pal, &tr("Export"), 440.0, |ui| {
            ui.label(trv("{n} photos", &[("n", self.photos.len().to_string())]));
            ui.add_space(8.0);
            ui.horizontal(|ui| { ui.label(tr("Format")); ui.selectable_value(&mut self.format, 0, "JPEG"); ui.selectable_value(&mut self.format, 1, "PNG"); });
            ui.horizontal(|ui| {
                ui.label(tr("Size"));
                for (v, l) in [(0u32, tr("Original")), (3840, "3840 px".into()), (2048, "2048 px".into()), (1280, "1280 px".into())] { ui.selectable_value(&mut self.edge, v, l); }
            });
            if self.format == 0 { ui.add(egui::Slider::new(&mut self.quality, 50..=100).text(tr("Quality"))); }
            ui.label(egui::RichText::new(trv("Saved to {dir}", &[("dir", export_dir(core).to_string_lossy().to_string())])).size(12.0).color(core.pal.text3));
            if !self.msg.is_empty() { ui.colored_label(core.pal.danger, &self.msg); }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui::plain(ui, None, &tr("Cancel"), core).clicked() { cancel = true; }
                if busy { ui.add(egui::Spinner::new()); } else if ui::primary(ui, Some("export"), &tr("Export"), core).clicked() { go = true; }
            });
        });
        });
        if go {
            let (tx, rx) = channel();
            self.rx = Some(rx);
            let (photos, fmt, edge, q, name, dir, lib, c2) = (self.photos.clone(), self.format, self.edge, self.quality, self.name.clone(), export_dir(core), core.lib.clone(), ctx.clone());
            std::thread::spawn(move || {
                let mut n = 0;
                let many = photos.len() > 1;
                for p in &photos {
                    let r = (|| -> Result<(), String> {
                        let o = captura_core::meta::read(std::path::Path::new(&p.path)).orientation;
                        let src = thumbs::decode_oriented(std::path::Path::new(&p.path), o)?;
                        let e = p.edits.as_ref().map(Edits::from_value).unwrap_or_default();
                        let out = pipeline::render_edited(&src, &e, if edge == 0 { u32::MAX / 4 } else { edge }, false);
                        let bytes = if fmt == 1 { captura_core::capture::encode_png(&out) } else { captura_core::capture::encode_jpeg(&image::DynamicImage::ImageRgba8(out).to_rgb8(), q) };
                        let stem = std::path::Path::new(&p.name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
                        lib.export(&bytes, &if many { format!("{name}_{stem}") } else { stem }, if fmt == 1 { "png" } else { "jpg" }, Some(&dir)).map(|_| ())
                    })();
                    match r { Ok(()) => n += 1, Err(e) => { let _ = tx.send(Err(e)); c2.request_repaint(); return; } }
                }
                let _ = tx.send(Ok(n));
                c2.request_repaint();
            });
        }
        open && !cancel
    }
}

fn export_dir(core: &Core) -> std::path::PathBuf {
    match core.s_str("exportDir") { Some(d) => d.into(), None => dirs_next::picture_dir().unwrap_or_default().join("Captura").join("Exports") }
}

impl Collage {
    fn render(&self, w: u32, h: u32) -> RgbaImage {
        let mut out = RgbaImage::from_pixel(w, h, image::Rgba([self.bg[0], self.bg[1], self.bg[2], 255]));
        let n = self.sources.len();
        if n == 0 { return out; }
        let cols = self.cols.clamp(1, n);
        let rows = n.div_ceil(cols);
        let g = self.gap;
        let (cw, ch) = ((w as f32 - g * (cols as f32 + 1.0)) / cols as f32, (h as f32 - g * (rows as f32 + 1.0)) / rows as f32);
        for (i, img) in self.sources.iter().enumerate() {
            let (c, r) = (i % cols, i / cols);
            let (x, y) = (g + c as f32 * (cw + g), g + r as f32 * (ch + g));
            // cover-fit crop
            let k = (cw / img.width() as f32).max(ch / img.height() as f32);
            let scaled = image::imageops::resize(img, (img.width() as f32 * k).ceil() as u32, (img.height() as f32 * k).ceil() as u32, image::imageops::FilterType::Triangle);
            let (ox, oy) = ((scaled.width() as f32 - cw) / 2.0, (scaled.height() as f32 - ch) / 2.0);
            let tile = image::imageops::crop_imm(&scaled, ox.max(0.0) as u32, oy.max(0.0) as u32, (cw as u32).min(scaled.width()), (ch as u32).min(scaled.height())).to_image();
            image::imageops::overlay(&mut out, &tile, x as i64, y as i64);
        }
        out
    }

    fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        if let Some(rx) = &self.loading { if let Ok(s) = rx.try_recv() { self.sources = s; self.loading = None; self.dirty = true; } }
        let _ = &self.rx;
        let dims = [(2400u32, 2400u32), (2400, 1800), (2560, 1440), (1800, 2400)][self.aspect];
        if self.dirty && !self.sources.is_empty() {
            let img = self.render(dims.0, dims.1);
            let prev = thumbs::fit_within(img.clone(), 900);
            self.tex = Some(ctx.load_texture(format!("collage{}", self.id), crate::imgs::to_color(&prev), egui::TextureOptions::LINEAR));
            self.img = Some(img);
            self.dirty = false;
        }
        let (mut save, mut cancel, mut open) = (false, false, true);
        let b = egui::ViewportBuilder::default().with_title(tr("Collage")).with_inner_size([1060.0, 700.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of(("collage", self.id)), b, |ctx, _| {
        if ctx.input(|i| i.viewport().close_requested()) { open = false; return; }
        open = ui::modal(ctx, core.pal, &tr("Collage"), 980.0, |ui| {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(220.0);
                    let mut ch = false;
                    ch |= ui.add(egui::Slider::new(&mut self.cols, 1..=8).text(tr("Columns"))).changed();
                    ch |= ui.add(egui::Slider::new(&mut self.gap, 0.0..=40.0).text(tr("Spacing"))).changed();
                    ui.horizontal(|ui| { for (i, l) in ["1:1", "4:3", "16:9", "3:4"].iter().enumerate() { ch |= ui.selectable_value(&mut self.aspect, i, *l).changed(); } });
                    let mut c = Color32::from_rgb(self.bg[0], self.bg[1], self.bg[2]);
                    if ui.color_edit_button_srgba(&mut c).changed() { self.bg = [c.r(), c.g(), c.b()]; ch = true; }
                    if ch { self.dirty = true; }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| { if ui::plain(ui, None, &tr("Cancel"), core).clicked() { cancel = true; } if ui::primary(ui, Some("check"), &tr("Save"), core).clicked() { save = true; } });
                });
                ui.separator();
                match &self.tex { Some(t) => { let s = t.size_vec2(); let k = (700.0 / s.x).min(520.0 / s.y); ui.image((t.id(), s * k)); } None => { ui.add(egui::Spinner::new()); } }
            });
        });
        });
        if save { if let Some(img) = &self.img {
            let bytes = captura_core::capture::encode_jpeg(&image::DynamicImage::ImageRgba8(img.clone()).to_rgb8(), 92);
            match core.lib.export(&bytes, "Collage", "jpg", Some(&export_dir(core))) { Ok(p) => { core.toast(format!("{} {}", tr("Saved"), p.display())); return false; } Err(e) => core.toast(e) }
        } }
        let _ = Sense::hover(); let _ = Pos2::ZERO;
        open && !cancel
    }
}
