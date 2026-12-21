//! The library window: sidebar, toolbar, justified photo grid, selection bar and dialogs.

use crate::core::{Cmd, Core, Purpose};
use crate::i18n::{self, tr, trv};
use crate::{icons, ui, views};
use captura_core::{pipeline::Edits, util, Photo, PhotoPatch};
use chrono::{Datelike, TimeZone};
use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use serde_json::{json, Value};
use std::collections::HashSet;

#[derive(Clone, PartialEq, Debug)]
pub enum View { Photos, Favorites, Screenshots, Memories, Map, Duplicates, Hidden, Album(String), Folder(String), Set(String, Vec<String>) }

#[derive(Clone, Copy, PartialEq)]
pub enum Sort { DateDesc, DateAsc, Name, Size }

pub enum Modal {
    None,
    Prompt { title: String, label: String, value: String, kind: PromptKind },
    Confirm { title: String, text: String, ok: String, kind: ConfirmKind },
    AlbumPicker(Vec<String>),
    Settings(&'static str),
}
#[derive(Clone)]
pub enum PromptKind { NewAlbum(Vec<String>), RenameAlbum(String), AddTag(Vec<String>) }
#[derive(Clone)]
pub enum ConfirmKind { DeleteAlbum(String), RemoveFolder(String) }

struct Row { y: f32, tiles: Vec<(usize, f32, f32)> }
struct Group { title: String, count: usize, head_y: f32, rows: Vec<Row>, ids: Vec<String> }
struct Layout { key: (u64, u32, u32, String, u32), groups: Vec<Group>, total: f32 }

pub struct LibraryUi {
    pub view: View,
    search: String,
    sort: Sort,
    pub sel: HashSet<String>,
    last_sel: Option<String>,
    list: Vec<usize>,
    list_key: Option<(u64, String)>,
    layout: Option<Layout>,
    pub modal: Modal,
    pub raise: bool,
    focus_search: bool,
    pub settings_ui: crate::settings_ui::SettingsState,
    pub views: views::ViewsState,
    zoom_override: Option<f32>,
}

const HEAD_H: f32 = 60.0;
const GROUP_GAP: f32 = 9.0;
/// space above the first group header (content padding + group margin)
const TOP_PAD: f32 = 18.0;

impl LibraryUi {
    pub fn new() -> LibraryUi {
        LibraryUi {
            view: View::Photos, search: String::new(), sort: Sort::DateDesc, sel: HashSet::new(), last_sel: None, list: vec![], list_key: None,
            layout: None, modal: Modal::None, raise: false, focus_search: false, settings_ui: Default::default(), views: Default::default(), zoom_override: None,
        }
    }

    fn set_view(&mut self, v: View) { self.view = v; self.sel.clear(); self.layout = None; self.list_key = None; }

    /// Returns false when the window was closed.
    pub fn show(&mut self, ctx: &egui::Context, core: &mut Core) -> bool {
        let mut keep = true;
        let mut builder = egui::ViewportBuilder::default().with_title("Captura").with_inner_size([1440.0, 900.0]).with_min_inner_size([900.0, 600.0]).with_maximized(true);
        if let Some(i) = crate::app::window_icon() { builder = builder.with_icon(i); }
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("library"), builder, |ctx, _| {
            if ctx.input(|i| i.viewport().close_requested()) { keep = false; return; }
            // egui-winit applies the inner size after creating the window maximized, which leaves a
            // "maximized" 1440x900 window; maximize again once it exists
            let once = egui::Id::new("library_maximized");
            if !ctx.data(|d| d.get_temp::<bool>(once).unwrap_or(false)) {
                ctx.data_mut(|d| d.insert_temp(once, true));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            if self.raise { self.raise = false; ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false)); ctx.send_viewport_cmd(egui::ViewportCommand::Focus); }
            self.frame(ctx, core);
        });
        keep
    }

    fn frame(&mut self, ctx: &egui::Context, core: &mut Core) {
        self.handle_picked(core);
        self.handle_drops(ctx, core);
        // set by the "Open" action of the album-created toast
        if let Some(Value::String(id)) = core.settings.remove("__open_album") { self.set_view(View::Album(id)); }
        // before handle_keys: it indexes `core.photos` through `self.list`, which a reload may have invalidated
        self.refresh_list(core);
        self.handle_keys(ctx, core);
        let pal = core.pal;
        // borders like the CSS: sidebar `border-right`, topbar `border-bottom` only
        egui::SidePanel::left("sidebar").exact_width(248.0).resizable(false).show_separator_line(false)
            .frame(egui::Frame::new().fill(pal.bg2)).show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().vline(r.right() - 0.5, r.y_range(), Stroke::new(1.0, pal.line));
                self.sidebar(ui, core)
            });
        egui::TopBottomPanel::top("topbar").show_separator_line(false).frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(22, 14)))
            .show(ctx, |ui| {
                let r = ui.max_rect().expand2(Vec2::new(22.0, 14.0));
                ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, pal.line));
                self.topbar(ui, core)
            });
        // `#content { padding: 4px 22px 120px }`; the scrollbar sits outside the right padding
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin { left: 22, right: 0, top: 0, bottom: 0 })).show(ctx, |ui| self.content(ui, core));
        self.selection_bar(ctx, core);
        self.modals(ctx, core);
        ui::paint_toasts(ctx, core);
        if ctx.input(|i| !i.raw.hovered_files.is_empty()) {
            egui::Area::new(egui::Id::new("drophint")).anchor(Align2::CENTER_CENTER, [0.0, 0.0]).order(egui::Order::Tooltip).show(ctx, |ui| {
                egui::Frame::new().fill(pal.panel).stroke(Stroke::new(2.0, pal.accent)).corner_radius(16).inner_margin(28)
                    .show(ui, |ui| ui.heading(tr("Drop a folder to add it to your library")));
            });
        }
    }

    // ---------- input ----------
    fn handle_picked(&mut self, core: &mut Core) {
        for (purpose, path) in std::mem::take(&mut core.picked) {
            let Some(p) = path else { continue };
            match purpose {
                Purpose::AddFolder => self.add_folder(core, &p),
                Purpose::ExportDir => core.set_setting("exportDir", json!(p.to_string_lossy())),
                Purpose::ScreenshotDir => core.set_setting("screenshotDir", json!(p.to_string_lossy())),
                Purpose::ExportTo => core.picked.push((purpose, Some(p))),
            }
        }
    }

    fn add_folder(&mut self, core: &mut Core, p: &std::path::Path) {
        match core.lib.add_folder(p) {
            Ok(_) => { core.reload(); core.toast(format!("Scanning {}", p.display())); }
            Err(e) => core.toast(e),
        }
    }

    fn handle_drops(&mut self, ctx: &egui::Context, core: &mut Core) {
        let dropped: Vec<_> = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(path) = dropped.iter().find_map(|f| f.path.clone()) {
            let dir = if path.is_dir() { path } else { path.parent().map(|p| p.to_path_buf()).unwrap_or(path) };
            self.add_folder(core, &dir);
        }
    }

    fn handle_keys(&mut self, ctx: &egui::Context, core: &mut Core) {
        if !ctx.input(|i| i.viewport().focused.unwrap_or(true)) || !matches!(self.modal, Modal::None) { return; }
        let typing = ctx.wants_keyboard_input();
        let km = core.keymap.clone();
        if km.pressed(ctx, "lib.search") && (!typing || ctx.input(|i| i.modifiers.ctrl)) { self.focus_search = true; return; }
        if typing { return; }
        let ids: Vec<String> = self.sel.iter().cloned().collect();
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            if !self.sel.is_empty() { self.sel.clear(); } else if !self.search.is_empty() { self.search.clear(); }
        } else if km.pressed(ctx, "lib.selectAll") { self.sel = self.list.iter().map(|i| core.photos[*i].id.clone()).collect(); }
        else if km.pressed(ctx, "lib.copyEdits") && ids.len() == 1 {
            if let Some(p) = core.photo(&ids[0]) { if let Some(e) = p.edits.clone().filter(|e| !Edits::from_value(e).is_identity()) { core.edit_clipboard = Some(e); core.toast(tr("Edits copied")); } }
        } else if km.pressed(ctx, "lib.pasteEdits") && !ids.is_empty() { self.paste_edits(core, &ids); }
        else if km.pressed(ctx, "lib.star") && !ids.is_empty() { let all = ids.iter().all(|i| core.photo(i).map(|p| p.star).unwrap_or(false)); core.patch(&ids, PhotoPatch { star: Some(!all), ..Default::default() }); }
        else if km.pressed(ctx, "lib.hide") && !ids.is_empty() { let all = ids.iter().all(|i| core.photo(i).map(|p| p.hidden).unwrap_or(false)); self.toggle_hidden(core, &ids, !all); }
        else if km.pressed(ctx, "lib.open") && !ids.is_empty() { let last = ids.last().unwrap().clone(); self.open_viewer(core, Some(&last), false); }
        else if km.pressed(ctx, "lib.slideshow") { self.slideshow(core); }
        else if km.pressed(ctx, "lib.help") { self.modal = Modal::Settings("keys"); }
        else if km.pressed(ctx, "lib.settings") { self.modal = Modal::Settings("appearance"); }
        else if km.pressed(ctx, "lib.capture") { core.cmds.push(Cmd::Capture { mode: "region", delay: 0 }); }
        else if km.pressed(ctx, "lib.zoomIn") { self.bump_zoom(core, 20.0); }
        else if km.pressed(ctx, "lib.zoomOut") { self.bump_zoom(core, -20.0); }
    }

    fn bump_zoom(&mut self, core: &mut Core, d: f32) {
        let z = (core.s_f64("thumbSize", 200.0) as f32 + d).clamp(120.0, 360.0);
        core.set_setting("thumbSize", json!(z));
    }

    fn paste_edits(&mut self, core: &mut Core, ids: &[String]) {
        if let Some(e) = core.edit_clipboard.clone() {
            core.patch(ids, PhotoPatch { edits: Some(e), ..Default::default() });
            core.toast(trv("Pasted edits to {n} photos", &[("n", ids.len().to_string())]));
        }
    }

    fn toggle_hidden(&mut self, core: &mut Core, ids: &[String], hidden: bool) {
        core.patch(ids, PhotoPatch { hidden: Some(hidden), ..Default::default() });
        self.sel.clear();
        let undo = ids.to_vec();
        core.toast_action(trv(if hidden { "Hid {n} photos" } else { "Unhid {n} photos" }, &[("n", ids.len().to_string())]),
            Some((tr("Undo"), Box::new(move |c: &mut Core| c.patch(&undo, PhotoPatch { hidden: Some(!hidden), ..Default::default() })))));
    }

    fn open_viewer(&mut self, core: &mut Core, id: Option<&str>, edit: bool) {
        let list: Vec<Photo> = self.list.iter().map(|i| core.photos[*i].clone()).collect();
        let index = id.and_then(|id| list.iter().position(|p| p.id == id)).unwrap_or(0);
        core.cmds.push(Cmd::OpenViewer { list, index, edit, standalone: false, folder: String::new(), in_library: true });
    }

    fn slideshow(&mut self, core: &mut Core) {
        let list: Vec<Photo> = if !self.sel.is_empty() { self.sel.iter().filter_map(|i| core.photo(i).cloned()).collect() }
            else if !self.list.is_empty() { self.list.iter().map(|i| core.photos[*i].clone()).collect() }
            else { core.photos.iter().filter(|p| !p.hidden).cloned().collect() };
        if !list.is_empty() { core.cmds.push(Cmd::Slideshow { list, index: 0 }); }
    }

    // ---------- list ----------
    fn view_key(&self) -> String { format!("{:?}|{}|{}", self.view, self.search, self.sort as u8) }

    fn refresh_list(&mut self, core: &Core) {
        let key = (core.gen, self.view_key());
        if self.list_key.as_ref() == Some(&key) { return; }
        self.list_key = Some(key);
        self.layout = None;
        self.list = views::visible(core, &self.view, &self.search, self.sort);
        let keep: HashSet<&String> = self.list.iter().map(|i| &core.photos[*i].id).collect();
        self.sel.retain(|id| keep.contains(id));
    }

    // ---------- sidebar ----------
    fn nav_item(&mut self, ui: &mut egui::Ui, core: &mut Core, ic: &str, label: &str, count: Option<usize>, active: bool, sub: bool, drop_target: bool) -> (egui::Response, Option<Vec<String>>) {
        // `.nav-item`: 7 px padding around a 14 px / 1.45 line; `.sub` rows use 13 px
        let h = if sub { 32.9 } else { 34.3 };
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::click());
        let pal = core.pal;
        let payload = if drop_target { resp.dnd_hover_payload::<Vec<String>>() } else { None };
        let dropped = if drop_target { resp.dnd_release_payload::<Vec<String>>().map(|a| (*a).clone()) } else { None };
        let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
        let act = ui.ctx().animate_bool_with_time(resp.id.with("act"), active, 0.2);
        if hov > 0.0 { ui.painter().rect_filled(rect, 8, pal.hover().gamma_multiply(hov)); }
        if act > 0.0 {
            ui.painter().rect_filled(rect, 8, pal.accent.linear_multiply(0.16 * act));
            // the accent bar sits on the sidebar edge, 10 px left of the row, and grows in
            let bh = (h - 16.0) * act;
            ui.painter().rect_filled(Rect::from_center_size(Pos2::new(rect.left() - 8.5, rect.center().y), Vec2::new(3.0, bh)), 2, pal.accent);
        }
        if payload.is_some() { ui.painter().rect_stroke(rect, 8, Stroke::new(2.0, pal.accent), egui::StrokeKind::Inside); }
        let col = if active || resp.hovered() { pal.text } else { pal.text2 };
        let x0 = rect.left() + if sub { 24.0 } else { 11.0 };
        icons::paint(ui.painter(), Rect::from_min_size(Pos2::new(x0, rect.center().y - 9.0), Vec2::splat(18.0)), ic, col);
        let cw = count.map(|n| ui.painter().layout_no_wrap(n.to_string(), FontId::proportional(12.0), col).size().x + 11.0).unwrap_or(0.0);
        let tw = rect.right() - 10.0 - (x0 + 29.0) - cw;
        let font = FontId::proportional(if sub { 13.0 } else { 14.0 });
        let galley = ui.painter().layout_job(egui::text::LayoutJob { wrap: egui::text::TextWrapping::truncate_at_width(tw), ..egui::text::LayoutJob::simple_singleline(label.to_string(), font, col) });
        ui.painter().with_clip_rect(Rect::from_min_max(Pos2::new(x0 + 29.0, rect.top()), Pos2::new(x0 + 29.0 + tw, rect.bottom())))
            .galley(Pos2::new(x0 + 29.0, rect.center().y - galley.size().y / 2.0), galley, col);
        if let Some(n) = count { ui.painter().text(Pos2::new(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, n.to_string(), FontId::proportional(12.0), pal.text3); }
        (resp.on_hover_cursor(egui::CursorIcon::PointingHand), dropped)
    }

    fn sidebar(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let pal = core.pal;
        ui.add_space(18.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            ui.add_space(20.0);
            let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(egui::Id::new("brand")));
            let tex = tex.unwrap_or_else(|| {
                let img = image::load_from_memory(crate::app::ICON_PNG).map(|i| i.to_rgba8()).unwrap_or_default();
                let t = ui.ctx().load_texture("brand", crate::imgs::to_color(&img), Default::default());
                ui.ctx().data_mut(|d| d.insert_temp(egui::Id::new("brand"), t.clone()));
                t
            });
            ui.image((tex.id(), Vec2::splat(28.0)));
            ui.label(egui::RichText::new("Captura").font(crate::theme::semi(19.0)));
        });
        ui.add_space(8.0);
        let bottom = if core.scan.running || core.thumbq.progress().is_some() { 64.0 } else { 85.0 };
        let h = ui.available_height() - bottom;
        egui::ScrollArea::vertical().max_height(h).auto_shrink(false).show(ui, |ui| egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
            ui.add_space(16.0);
            ui.spacing_mut().item_spacing.y = 0.0;
            let all: Vec<&Photo> = core.photos.iter().filter(|p| !p.hidden).collect();
            let (n_all, n_fav, n_shot, n_gps) = (all.len(), all.iter().filter(|p| p.star).count(), all.iter().filter(|p| p.captured).count(), all.iter().filter(|p| p.gps.is_some()).count());
            let n_hidden = core.photos.len() - n_all;
            let items: [(&str, String, Option<usize>, View); 7] = [
                ("photos", tr("Photos"), Some(n_all), View::Photos), ("star", tr("Favorites"), Some(n_fav), View::Favorites),
                ("camera", tr("Screenshots"), Some(n_shot).filter(|n| *n > 0), View::Screenshots), ("memories", tr("Memories"), None, View::Memories),
                ("map", tr("Places"), Some(n_gps).filter(|n| *n > 0), View::Map), ("dup", tr("Duplicates"), None, View::Duplicates),
                ("hidden", tr("Hidden"), Some(n_hidden).filter(|n| *n > 0), View::Hidden),
            ];
            for (ic, label, count, view) in items {
                let (r, dropped) = self.nav_item(ui, core, ic, &label, count, self.view == view, false, view == View::Favorites);
                if r.clicked() { self.set_view(view.clone()); }
                if let (Some(ids), View::Favorites) = (dropped, &view) { core.patch(&ids, PhotoPatch { star: Some(true), ..Default::default() }); core.toast(trv("Added {n} to Favorites", &[("n", ids.len().to_string())])); }
            }
            ui.add_space(14.0);
            if self.nav_head(ui, core, &tr("Albums"), &[("plus", tr("New album"))]) == Some(0) { self.new_album_prompt(vec![]); }
            if core.albums.is_empty() {
                egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 8, bottom: 4 }).show(ui, |ui| {
                    // egui sits text ~2 px higher in its line box than Chromium does
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.label(egui::RichText::new(tr("Drag photos here or press + to create an album.")).size(12.5).line_height(Some(18.0)).color(pal.text3));
                });
            }
            let mut albums = core.albums.clone();
            albums.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
            for a in &albums {
                let n = core.photos.iter().filter(|p| p.albums.contains(&a.id)).count();
                let active = self.view == View::Album(a.id.clone());
                let (r, dropped) = self.nav_item(ui, core, "album", &a.name, Some(n), active, false, true);
                if r.clicked() { self.set_view(View::Album(a.id.clone())); }
                if let Some(ids) = dropped {
                    core.patch(&ids, PhotoPatch { add_album: Some(a.id.clone()), ..Default::default() });
                    core.toast(trv("Added {n} to “{name}”", &[("n", ids.len().to_string()), ("name", a.name.clone())]));
                }
                r.context_menu(|ui| {
                    let list: Vec<Photo> = core.photos.iter().filter(|p| p.albums.contains(&a.id)).cloned().collect();
                    if menu_item(ui, core, "edit", &tr("Rename"), None, false) { self.modal = Modal::Prompt { title: tr("Rename album"), label: tr("Name"), value: a.name.clone(), kind: PromptKind::RenameAlbum(a.id.clone()) }; ui.close(); }
                    if menu_item(ui, core, "play", &tr("Slideshow"), None, false) { core.cmds.push(Cmd::Slideshow { list: list.clone(), index: 0 }); ui.close(); }
                    if menu_item(ui, core, "collage", &tr("Make collage"), None, false) { core.cmds.push(Cmd::Collage(list.iter().take(12).cloned().collect())); ui.close(); }
                    if menu_item(ui, core, "export", &tr("Export album…"), None, false) { core.cmds.push(Cmd::Export { photos: list.clone(), name: a.name.clone() }); ui.close(); }
                    menu_sep(ui, core);
                    if menu_item(ui, core, "trash", &tr("Delete album"), None, true) {
                        self.modal = Modal::Confirm { title: trv("Delete “{name}”?", &[("name", a.name.clone())]), text: tr("The album is removed. Your photos stay where they are."), ok: tr("Delete album"), kind: ConfirmKind::DeleteAlbum(a.id.clone()) };
                        ui.close();
                    }
                });
            }
            let (r, dropped) = self.nav_item(ui, core, "plus", &tr("New album"), None, false, false, true);
            if r.clicked() { self.new_album_prompt(vec![]); }
            if let Some(ids) = dropped { self.new_album_prompt(ids); }

            ui.add_space(14.0);
            match self.nav_head(ui, core, &tr("Folders"), &[("refresh", tr("Rescan folders")), ("plus", tr("Add folder"))]) {
                Some(0) => core.lib.rescan(),
                Some(_) => core.cmds.push(Cmd::PickFolder(Purpose::AddFolder)),
                None => {}
            }
            if core.folders.is_empty() {
                egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 6, bottom: 6 }).show(ui, |ui| { ui.label(egui::RichText::new(tr("No folders watched yet.")).size(12.5).color(pal.text3)); });
            }
            let mut by_folder: std::collections::BTreeMap<String, (String, usize, f64)> = Default::default();
            for p in &core.photos { let e = by_folder.entry(p.folder.clone()).or_insert((p.root.clone(), 0, 0.0)); e.1 += 1; e.2 = e.2.max(p.ts); }
            for root in core.folders.clone() {
                // `.nav-root`: 12 px path, ellipsis at the start, the remove button only shows on hover
                // 8 + 2 px padding around the inline 18 px close icon's line box (21.5 px); text width leaves a 6 px gap and the 22 px button
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 31.5), Sense::hover());
                let text_r = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.top() + 8.0), Pos2::new(rect.right() - 38.0, rect.bottom() - 2.0));
                let shown = left_ellipsis(ui, &root, 12.0, text_r.width());
                ui.painter().text(Pos2::new(text_r.left(), text_r.center().y + 2.0), Align2::LEFT_CENTER, &shown, FontId::proportional(12.0), pal.text3);
                let hover_row = ui.rect_contains_pointer(rect);
                let br = Rect::from_center_size(Pos2::new(rect.right() - 18.0, text_r.center().y), Vec2::splat(18.0));
                let b = ui.interact(br, egui::Id::new(("rmroot", &root)), Sense::click());
                if hover_row {
                    icons::paint(ui.painter(), br.shrink(2.0), "close", if b.hovered() { pal.text } else { pal.text3 });
                    if b.on_hover_text(tr("Stop watching this folder")).clicked() {
                        self.modal = Modal::Confirm { title: tr("Stop watching folder?"), text: format!("{root}\n{}", tr("Files on disk are not touched. Albums, stars and edits for these photos are forgotten.")), ok: tr("Remove"), kind: ConfirmKind::RemoveFolder(root.clone()) };
                    }
                }
                resp.on_hover_text(&root);
                let mut subs: Vec<(&String, &(String, usize, f64))> = by_folder.iter().filter(|(_, v)| v.0 == root).collect();
                subs.sort_by(|a, b| b.1 .2.partial_cmp(&a.1 .2).unwrap_or(std::cmp::Ordering::Equal));
                for (folder, (_, n, _)) in subs {
                    let rel = if *folder == root { folder.rsplit(['\\', '/']).next().unwrap_or(folder).to_string() } else { folder.get(root.len() + 1..).unwrap_or(folder).to_string() };
                    let (r, _) = self.nav_item(ui, core, "folder", &rel, Some(*n), self.view == View::Folder(folder.clone()), true, false);
                    if r.clicked() { self.set_view(View::Folder(folder.clone())); }
                    let r = r.on_hover_text(folder);
                    r.context_menu(|ui| {
                        if menu_item(ui, core, "reveal", &tr("Show in Explorer"), None, false) { util::reveal(folder); ui.close(); }
                        if menu_item(ui, core, "play", &tr("Slideshow"), None, false) {
                            let list: Vec<Photo> = core.photos.iter().filter(|p| p.folder == *folder && !p.hidden).cloned().collect();
                            core.cmds.push(Cmd::Slideshow { list, index: 0 }); ui.close();
                        }
                    });
                }
            }
        }));
        // `#scan-status`: top border, 12 px padding, status text, then the ghost "Settings" button
        let r = ui.available_rect_before_wrap();
        ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, pal.line));
        egui::Frame::new().inner_margin(egui::Margin { left: 18, right: 18, top: 12, bottom: 12 }).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            let sc = &core.scan;
            let small = |t: String| egui::RichText::new(t).size(12.0).color(pal.text3);
            let bar = |ui: &mut egui::Ui, f: f32| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), Sense::hover());
                ui.painter().rect_filled(r, 2, pal.line);
                ui.painter().rect_filled(Rect::from_min_size(r.min, Vec2::new(r.width() * f.clamp(0.0, 1.0), 4.0)), 2, pal.accent);
            };
            if sc.running {
                ui.label(small(trv("Scanning… {n} photos", &[("n", sc.done.to_string())])));
                let t = ui.input(|i| i.time) as f32;
                bar(ui, 0.35 + 0.1 * (t * 3.0).sin());
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(50));
            } else if let Some((d, t)) = core.thumbq.progress() {
                ui.label(small(trv("Preparing previews {done} / {total}", &[("done", d.to_string()), ("total", t.to_string())])));
                bar(ui, d as f32 / t.max(1) as f32);
            } else {
                // 12 px text on a 1.45 line, 6 px gap + 2 px margin, then the 29 px `.btn.ghost.sm`
                let (tr_, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 17.4), Sense::hover());
                ui.painter().text(Pos2::new(tr_.left(), tr_.center().y), Align2::LEFT_CENTER, trv("{n} photos · {f} folders", &[("n", core.photos.len().to_string()), ("f", core.folders.len().to_string())]), FontId::proportional(12.0), pal.text3);
                ui.add_space(2.0);
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 29.0), Sense::click());
                let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
                if hov > 0.0 { ui.painter().rect_filled(rect, 8, pal.hover().gamma_multiply(hov)); }
                let col = pal.text2.lerp_to_gamma(pal.text, hov);
                icons::paint(ui.painter(), Rect::from_min_size(Pos2::new(rect.left() + 10.0, rect.center().y - 9.0), Vec2::splat(18.0)), "gear", col);
                ui.painter().text(Pos2::new(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, tr("Settings"), crate::theme::semi(13.0), col);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.modal = Modal::Settings("appearance"); }
            }
        });
    }

    /// `.nav-head`: small caps title with little icon buttons on the right; returns the clicked button.
    fn nav_head(&mut self, ui: &mut egui::Ui, core: &Core, title: &str, buttons: &[(&str, String)]) -> Option<usize> {
        let pal = core.pal;
        // 4 px padding around 22 px buttons; with two buttons 2.0 wraps them into a column (the span holds block-level buttons)
        let stacked = buttons.len() > 1;
        let h = if stacked { 52.0 } else { 30.0 };
        let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let spaced: String = title.to_uppercase().chars().flat_map(|c| [c, '\u{200A}']).collect();
        // measured against 2.0: its head content sits 2 px lower than the box center
        ui.painter().text(Pos2::new(rect.left() + 10.0, rect.center().y + 2.0), Align2::LEFT_CENTER, spaced, crate::theme::semi(11.0), pal.text3);
        let mut out = None;
        for (i, (ic, tip)) in buttons.iter().enumerate() {
            let y = if stacked { rect.top() + 6.0 + 22.0 * i as f32 } else { rect.center().y - 9.0 };
            let br = Rect::from_min_size(Pos2::new(rect.right() - 10.0 - 22.0, y), Vec2::splat(22.0));
            let r = ui.interact(br, egui::Id::new(("navhead", title, i)), Sense::click());
            let hov = ui.ctx().animate_bool_with_time(r.id, r.hovered(), 0.12);
            if hov > 0.0 { ui.painter().rect_filled(br, 6, pal.hover().gamma_multiply(hov)); }
            icons::paint(ui.painter(), br.shrink(2.0), ic, pal.text3.lerp_to_gamma(pal.text, hov));
            if r.on_hover_text(tip.as_str()).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { out = Some(i); }
        }
        out
    }

    fn new_album_prompt(&mut self, ids: Vec<String>) {
        self.modal = Modal::Prompt { title: tr("New album"), label: tr("Album name"), value: String::new(), kind: PromptKind::NewAlbum(ids) };
    }

    // ---------- top bar ----------
    fn view_title(&self, core: &Core) -> String {
        match &self.view {
            View::Photos => tr("Photos"), View::Favorites => tr("Favorites"), View::Hidden => tr("Hidden"), View::Memories => tr("Memories"), View::Map => tr("Places"),
            View::Duplicates => tr("Duplicates"), View::Screenshots => tr("Screenshots"),
            View::Album(id) => core.albums.iter().find(|a| a.id == *id).map(|a| a.name.clone()).unwrap_or_else(|| tr("Album")),
            View::Folder(f) => f.rsplit(['\\', '/']).next().unwrap_or("").to_string(), View::Set(t, _) => t.clone(),
        }
    }

    fn topbar(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let pal = core.pal;
        let total = ui.available_width();
        let title = self.view_title(core);
        let sub = match &self.view {
            View::Memories => tr("Rediscover your photos"), View::Duplicates => tr("Similar and identical photos"),
            View::Map => trv("{n} photos with location", &[("n", self.list.len().to_string())]),
            _ if self.list.is_empty() => String::new(),
            _ => { let sz: u64 = self.list.iter().map(|i| core.photos[*i].size).sum(); format!("{} · {:.1} MB", trv("{n} photos", &[("n", self.list.len().to_string())]), sz as f64 / 1048576.0) }
        };
        // `.title-wrap { min-width: 180px; max-width: 32% }`
        let tw = ui.painter().layout_no_wrap(title.clone(), crate::theme::semi(20.0), pal.text).size().x
            .max(ui.painter().layout_no_wrap(sub.clone(), FontId::proportional(12.5), pal.text3).size().x);
        let title_w = tw.clamp(180.0, (total * 0.32).max(180.0));
        let sort_label = |s: Sort| tr(match s { Sort::DateDesc => "Newest first", Sort::DateAsc => "Oldest first", Sort::Name => "Name", Sort::Size => "File size" });
        let cap_w = capture_width(ui);
        let sel_w = ui.painter().layout_no_wrap(sort_label(self.sort), FontId::proportional(14.0), pal.text).size().x + 50.0;
        let actions_w = cap_w + 8.0 + sel_w + 8.0 + 110.0 + 8.0 + 36.0 + 8.0 + 36.0;
        let gap = 16.0;
        // `.search { flex: 1; max-width: 560px; margin: 0 auto }`: centred in what is left
        let room = (total - title_w - actions_w - 2.0 * gap).max(160.0);
        let search_w = room.min(560.0);
        ui.allocate_ui_with_layout(Vec2::new(total, 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(title_w, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(title_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add_space(-2.0);
                ui.add(egui::Label::new(egui::RichText::new(title).font(crate::theme::semi(20.0)).line_height(Some(24.0))).truncate());
                ui.add_space(1.0);
                ui.add(egui::Label::new(egui::RichText::new(sub).size(12.5).color(pal.text3)).truncate());
            });
            ui.add_space(gap + (room - search_w) / 2.0);
            let resp = ui::search_box(ui, &mut self.search, &tr("Search names, places, cameras, tags, dates…"), egui::Id::new("search"), search_w, pal);
            if self.focus_search { resp.request_focus(); self.focus_search = false; }
            if resp.changed() && !self.search.is_empty() && matches!(self.view, View::Memories | View::Map | View::Duplicates) { self.set_view(View::Photos); }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let dark = pal.dark;
                if icons::button(ui, if dark { "sun" } else { "moon" }, 36.0, &tr("Toggle theme"), false, pal.accent).clicked() { core.set_setting("theme", json!(if dark { "light" } else { "dark" })); }
                if icons::button(ui, "play", 36.0, &tr("Slideshow (current view)"), false, pal.accent).clicked() { self.slideshow(core); }
                let mut z = self.zoom_override.unwrap_or(core.s_f64("thumbSize", 200.0) as f32);
                let r = ui::slider_thin(ui, &mut z, 120.0, 360.0, 10.0, pal).on_hover_text(tr("Thumbnail size"));
                if r.changed() { self.zoom_override = Some(z); }
                if r.drag_stopped() || (r.changed() && !r.dragged()) { core.set_setting("thumbSize", json!(z)); self.zoom_override = None; }
                // `.select`: panel fill, 1 px line border, radius 10, chevron on the right
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(sel_w, 38.0), Sense::click());
                let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
                ui.painter().rect_filled(rect, 10, pal.panel);
                ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, pal.line.lerp_to_gamma(pal.line2, hov)), egui::StrokeKind::Inside);
                ui.painter().text(Pos2::new(rect.left() + 11.0, rect.center().y), Align2::LEFT_CENTER, sort_label(self.sort), FontId::proportional(14.0), pal.text);
                let c = Pos2::new(rect.right() - 17.0, rect.center().y);
                ui.painter().line(vec![c + Vec2::new(-4.0, -2.0), c + Vec2::new(0.0, 2.0), c + Vec2::new(4.0, -2.0)], Stroke::new(1.6, pal.text));
                let resp = resp.on_hover_text(tr("Sort")).on_hover_cursor(egui::CursorIcon::PointingHand);
                egui::Popup::menu(&resp).show(|ui| {
                    ui.set_min_width(sel_w.max(180.0));
                    for s in [Sort::DateDesc, Sort::DateAsc, Sort::Name, Sort::Size] {
                        if menu_item(ui, core, if self.sort == s { "check" } else { "" }, &sort_label(s), None, false) { self.sort = s; ui.close(); }
                    }
                });
                self.capture_button(ui, core);
            });
        });
    }

    fn capture_button(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let pal = core.pal;
        // `.btn.primary.capture-btn`: accent fill, radius 10, 7x14 padding, 17 px icon, weight 500
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(capture_width(ui), 36.0), Sense::click());
        let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.15);
        let press = ui.ctx().animate_bool_with_time(resp.id.with("p"), resp.is_pointer_button_down_on(), 0.08);
        let r = rect.shrink2(rect.size() * 0.01 * press);
        ui.painter().rect_filled(r, 10, pal.accent.gamma_multiply(1.0 + 0.08 * hov));
        icons::paint(ui.painter(), Rect::from_min_size(Pos2::new(r.left() + 15.0, r.center().y - 8.5), Vec2::splat(17.0)), "camera", pal.accent_ink);
        ui.painter().text(Pos2::new(r.left() + 40.0, r.center().y), Align2::LEFT_CENTER, tr("Capture"), crate::theme::semi(14.0), pal.accent_ink);
        let resp = resp.on_hover_text(tr("Take a screenshot")).on_hover_cursor(egui::CursorIcon::PointingHand);
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(260.0);
            for (mode, ic, label) in [("region", "region", tr("Region")), ("window", "window", tr("Active window")), ("screen", "monitor", tr("Full screen")), ("last", "repeat", tr("Last region"))] {
                let hk = core.hotkey_label(mode);
                if menu_item(ui, core, ic, &label, Some(&hk), false) { core.cmds.push(Cmd::Capture { mode: match mode { "region" => "region", "window" => "window", "screen" => "screen", _ => "last" }, delay: 0 }); ui.close(); }
            }
            menu_sep(ui, core);
            if menu_item(ui, core, "timer", &tr("Region in 3 seconds"), None, false) { core.cmds.push(Cmd::Capture { mode: "region", delay: 3 }); ui.close(); }
            if menu_item(ui, core, "timer", &tr("Full screen in 5 seconds"), None, false) { core.cmds.push(Cmd::Capture { mode: "screen", delay: 5 }); ui.close(); }
            menu_sep(ui, core);
            if menu_item(ui, core, "folder", &tr("Open screenshots folder"), None, false) { util::open_folder(&crate::app::Host::screenshot_base(core)); ui.close(); }
        });
    }

    // ---------- content ----------
    fn content(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        match self.view.clone() {
            View::Memories => { let v = egui::Frame::new().inner_margin(egui::Margin { right: 22, ..Default::default() }).show(ui, |ui| views::memories(ui, core, &mut self.views)).inner; if let Some(v) = v { self.set_view(v); } return; }
            View::Duplicates => { egui::Frame::new().inner_margin(egui::Margin { right: 22, ..Default::default() }).show(ui, |ui| views::duplicates(ui, core, &mut self.views)); return; }
            View::Map => { let list = self.list.clone(); egui::Frame::new().inner_margin(egui::Margin { right: 22, ..Default::default() }).show(ui, |ui| views::map(ui, core, &mut self.views, &list)); return; }
            _ => {}
        }
        if self.list.is_empty() { self.empty_state(ui, core); return; }
        let thumb_h = self.zoom_override.unwrap_or(core.s_f64("thumbSize", 200.0) as f32);
        let shape = core.s_str("thumbShape").unwrap_or("justified").to_string();
        let gap = match core.s_str("gridGap").unwrap_or("comfortable") { "compact" => 2.0, "spacious" => 12.0, _ => 4.0 };
        let width = ui.available_width() - 12.0 - 22.0;
        let key = (core.gen, (width as u32) / 4, thumb_h as u32 * 100 + gap as u32, format!("{shape}{}", self.view_key()), 0);
        if self.layout.as_ref().map(|l| l.key != key).unwrap_or(true) { self.layout = Some(self.build_layout(core, key, width, thumb_h, gap, &shape)); }
        let pal = core.pal;
        let accent = pal.accent;
        let total = self.layout.as_ref().unwrap().total;
        let mut open: Option<(String, bool)> = None;
        let mut sel_group: Option<Vec<String>> = None;
        egui::ScrollArea::vertical().auto_shrink(false).show_viewport(ui, |ui, vp| {
            let origin = ui.min_rect().min;
            ui.allocate_space(Vec2::new(width, total));
            let layout = self.layout.take().unwrap();
            for g in &layout.groups {
                let gh = g.rows.last().map(|r| r.y + thumb_h).unwrap_or(g.head_y);
                if gh < vp.top() - 50.0 || g.head_y > vp.bottom() + 50.0 { continue; }
                // same rule as build_layout's `has_head` (grouped titles are never empty): no header space, no header
                if !g.title.is_empty() {
                    let hp = origin + Vec2::new(2.0, g.head_y + 16.0);
                    ui.painter().text(hp, Align2::LEFT_TOP, &g.title, crate::theme::semi(15.0), pal.text);
                    let tw = ui.painter().layout_no_wrap(g.title.clone(), crate::theme::semi(15.0), pal.text).size().x;
                    ui.painter().text(hp + Vec2::new(tw + 10.0, 3.0), Align2::LEFT_TOP, trv("{n} photos", &[("n", g.count.to_string())]), FontId::proportional(12.5), pal.text3);
                    let br = Rect::from_min_size(origin + Vec2::new(width - 104.0, g.head_y + 12.0), Vec2::new(100.0, 26.0));
                    let r = ui.interact(br, egui::Id::new(("selall", g.head_y as i64)), Sense::click());
                    if ui.rect_contains_pointer(Rect::from_min_max(origin + Vec2::new(0.0, g.head_y), origin + Vec2::new(width, gh))) {
                        ui.painter().text(br.center(), Align2::CENTER_CENTER, tr("Select all"), FontId::proportional(12.5), if r.hovered() { accent } else { pal.text2 });
                    }
                    if r.clicked() { sel_group = Some(g.ids.clone()); }
                }
                for row in &g.rows {
                    if row.y + thumb_h < vp.top() - 20.0 || row.y > vp.bottom() + 20.0 { continue; }
                    for (li, x, w) in &row.tiles {
                        let idx = self.list[*li];
                        let rect = Rect::from_min_size(origin + Vec2::new(*x, row.y), Vec2::new(*w, thumb_h));
                        let p = core.photos[idx].clone();
                        self.tile(ui, core, rect, &p, *li, &shape, &mut open);
                    }
                }
            }
            self.layout = Some(layout);
        });
        if let Some(ids) = sel_group { for i in ids { self.sel.insert(i); } }
        if let Some((id, edit)) = open { self.open_viewer(core, Some(&id), edit); }
    }

    fn view_is_folder(&self) -> bool { matches!(self.view, View::Folder(_)) }

    fn build_layout(&self, core: &Core, key: (u64, u32, u32, String, u32), width: f32, h: f32, gap: f32, shape: &str) -> Layout {
        let grouped = matches!(self.sort, Sort::DateDesc | Sort::DateAsc) && !self.view_is_folder();
        let mut groups: Vec<(String, Vec<usize>)> = vec![]; // (title, positions in self.list)
        if grouped {
            let mut cur: Option<(i32, usize)> = None;
            for (pos, idx) in self.list.iter().enumerate() {
                let dt = chrono::Local.timestamp_millis_opt(core.photos[*idx].ts as i64).single().unwrap_or_else(chrono::Local::now);
                let k = dt.year() * 12 + dt.month0() as i32;
                if cur.map(|c| c.0) != Some(k) { groups.push((format!("{} {}{}", i18n::month_names()[dt.month0() as usize], dt.year(), if i18n::lang() == "ru" { " г." } else { "" }), vec![])); cur = Some((k, groups.len() - 1)); }
                groups.last_mut().unwrap().1.push(pos);
            }
        } else {
            let title = if let View::Folder(f) = &self.view { f.clone() } else { String::new() };
            for (i, ch) in (0..self.list.len()).collect::<Vec<_>>().chunks(300).enumerate() { groups.push((if i == 0 { title.clone() } else { String::new() }, ch.to_vec())); }
        }
        let justified = shape == "justified";
        let mut y = TOP_PAD;
        let mut out = vec![];
        for (title, members) in groups {
            let head_y = y;
            let has_head = grouped || !title.is_empty();
            y += if has_head { HEAD_H } else { 0.0 };
            let mut rows = vec![];
            let mut i = 0;
            while i < members.len() {
                let mut tiles: Vec<(usize, f32, f32)> = vec![];
                let mut ars = vec![];
                let mut sum = 0.0;
                while i < members.len() {
                    let p = &core.photos[self.list[members[i]]];
                    let ar = if justified { if p.w > 0 && p.h > 0 { (p.w as f32 / p.h as f32).clamp(0.4, 3.0) } else { 1.4 } } else { 1.0 };
                    let bw = ar * h;
                    let add = bw + if tiles.is_empty() { 0.0 } else { gap };
                    if !tiles.is_empty() && sum + add > width { break; }
                    sum += add; ars.push(ar); tiles.push((members[i], 0.0, bw)); i += 1;
                }
                let last = i >= members.len();
                if justified && !last {
                    let extra = (width - sum).max(0.0);
                    let tot: f32 = ars.iter().sum();
                    for (t, ar) in tiles.iter_mut().zip(&ars) { t.2 += extra * ar / tot; }
                }
                let mut x = 0.0;
                for t in tiles.iter_mut() { t.1 = x; x += t.2 + gap; }
                rows.push(Row { y, tiles });
                y += h + gap;
            }
            let ids = members.iter().map(|p| core.photos[self.list[*p]].id.clone()).collect();
            out.push(Group { title, count: members.len(), head_y, rows, ids });
            y += GROUP_GAP;
        }
        Layout { key, groups: out, total: y + 60.0 }
    }

    fn tile(&mut self, ui: &mut egui::Ui, core: &mut Core, rect: Rect, p: &Photo, li: usize, shape: &str, open: &mut Option<(String, bool)>) {
        let pal = core.pal;
        let id = egui::Id::new(("tile", &p.id));
        let resp = ui.interact(rect, id, Sense::click_and_drag());
        let selected = self.sel.contains(&p.id);
        let selecting = !self.sel.is_empty();
        let hovered = resp.hovered();
        let radius = match shape { "square" => 3.0, "rounded" => rect.width() * 0.16, "squircle" => rect.width() * 0.30, "custom" => rect.width() * core.s_f64("thumbRadius", 18.0) as f32 / 100.0, "bevel" => 0.0, _ => 6.0 };
        let hov = ui.ctx().animate_bool_with_time(id.with("h"), hovered, 0.18);
        let selt = ui.ctx().animate_bool_with_time(id.with("s"), selected, 0.15);
        let inner = rect.shrink(rect.width() * 0.03 * selt);
        ui.painter().rect_filled(rect, radius, pal.tile);
        let thumb = core.imgs.thumb(p).map(|t| (t.id(), t.size_vec2()));
        // thumbnails fade in once decoded; the placeholder breathes until then
        let fade = ui.ctx().animate_bool_with_time(id.with("f"), thumb.is_some(), 0.25);
        if thumb.is_none() {
            let t = ui.input(|i| i.time) as f32;
            let k = 0.5 + 0.5 * (t * 2.5 + rect.left() * 0.01).sin();
            ui.painter().rect_filled(rect, radius, pal.line.gamma_multiply(0.25 + 0.35 * k));
        }
        match thumb {
            Some((tid, size)) => {
                let (ta, ra) = (size.x / size.y, inner.width() / inner.height());
                let zoom = 1.0 / (1.0 + 0.03 * hov);
                let uv = if ta > ra { let k = ra / ta; Rect::from_min_max(Pos2::new(0.5 - k / 2.0, 0.0), Pos2::new(0.5 + k / 2.0, 1.0)) } else { let k = ta / ra; Rect::from_min_max(Pos2::new(0.0, 0.5 - k / 2.0), Pos2::new(1.0, 0.5 + k / 2.0)) };
                let uv = Rect::from_center_size(uv.center(), uv.size() * zoom);
                if shape == "bevel" { bevel(ui.painter(), inner, tid, uv); }
                else { ui.painter().add(egui::epaint::RectShape::filled(inner, radius + (4.0 - radius) * selt, Color32::WHITE.gamma_multiply(fade)).with_texture(tid, uv)); }
            }
            None => { if p.thumb.is_none() { core.thumbq.enqueue(&p.id, true); } ui.ctx().request_repaint_after(std::time::Duration::from_millis(60)); }
        }
        let selecting_t = ui.ctx().animate_bool_with_time(id.with("m"), selecting, 0.15);
        let shade = (hov.max(selt) * 45.0).max(selecting_t * 20.0);
        if shade > 0.5 { ui.painter().rect_filled(rect, radius, Color32::from_black_alpha(shade as u8)); }
        if selt > 0.0 { ui.painter().rect_stroke(rect.shrink(1.5), radius, Stroke::new(3.0, pal.accent.gamma_multiply(selt)), egui::StrokeKind::Inside); }
        let off = if shape == "justified" || shape == "square" { 8.0 } else { rect.width() * 0.12 };
        // check circle
        let check = Rect::from_center_size(rect.min + Vec2::splat(off + 11.0), Vec2::splat(22.0));
        let check_hit = ui.rect_contains_pointer(check);
        if hovered || selecting || selected {
            ui.painter().circle(check.center(), 10.0, if selected { pal.accent } else { Color32::from_black_alpha(50) }, Stroke::new(2.0, if selected { pal.accent } else { Color32::from_white_alpha(220) }));
            if selected { icons::paint(ui.painter(), check.shrink(4.0), "check", pal.accent_ink); }
        }
        // favourite star
        let star = Rect::from_center_size(Pos2::new(rect.right() - off - 8.0, rect.top() + off + 10.0), Vec2::splat(24.0));
        let star_hit = ui.rect_contains_pointer(star);
        if hovered || p.star {
            icons::paint(ui.painter(), star.shrink(3.0), "star", if p.star { pal.star } else { Color32::WHITE });
            if p.star { let c = star.center(); ui.painter().circle_filled(c, 4.0, pal.star.linear_multiply(0.8)); }
        }
        // badges / caption
        if hovered {
            if !matches!(shape, "squircle" | "bevel") {
                let cap = p.caption.clone().is_empty().then(|| p.name.clone()).unwrap_or_else(|| p.caption.clone());
                let g = ui.painter().layout(cap, FontId::proportional(12.0), Color32::WHITE, rect.width() - 16.0);
                ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.left() + 8.0, rect.bottom() - 8.0 - g.size().y), g, Color32::WHITE);
            }
        } else if core.s_bool("showBadges", true) {
            let mut x = rect.left() + if matches!(shape, "justified" | "square") { 8.0 } else { rect.width() * 0.15 };
            let y = rect.bottom() - if matches!(shape, "justified" | "square") { 8.0 } else { rect.width() * 0.09 } - 16.0;
            let edited = p.edits.as_ref().map(|e| !Edits::from_value(e).is_identity()).unwrap_or(false);
            let mut chip = |ic: &str, text: Option<String>| {
                let w = if text.is_some() { 38.0 } else { 24.0 };
                let r = Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, 18.0));
                ui.painter().rect_filled(r, 6, Color32::from_black_alpha(115));
                icons::paint(ui.painter(), Rect::from_min_size(r.min + Vec2::new(5.0, 3.0), Vec2::splat(12.0)), ic, Color32::WHITE);
                if let Some(t) = text { ui.painter().text(r.min + Vec2::new(20.0, 9.0), Align2::LEFT_CENTER, t, FontId::proportional(11.0), Color32::WHITE); }
                x += w + 4.0;
            };
            if edited { chip("edit", None); }
            if !p.albums.is_empty() { chip("album", Some(p.albums.len().to_string())); }
        }
        // interaction
        if resp.drag_started() {
            let ids: Vec<String> = if self.sel.contains(&p.id) { self.sel.iter().cloned().collect() } else { vec![p.id.clone()] };
            egui::DragAndDrop::set_payload(ui.ctx(), ids);
        }
        if resp.clicked() {
            let m = ui.input(|i| i.modifiers);
            if star_hit && (hovered || p.star) { core.patch(&[p.id.clone()], PhotoPatch { star: Some(!p.star), ..Default::default() }); }
            else if m.shift && self.last_sel.is_some() {
                let a = self.list.iter().position(|i| Some(&core.photos[*i].id) == self.last_sel.as_ref());
                if let Some(a) = a { let (lo, hi) = if a < li { (a, li) } else { (li, a) }; for i in lo..=hi { self.sel.insert(core.photos[self.list[i]].id.clone()); } }
            } else if m.command || m.ctrl || check_hit || selecting {
                if !self.sel.remove(&p.id) { self.sel.insert(p.id.clone()); }
                self.last_sel = Some(p.id.clone());
            } else { *open = Some((p.id.clone(), false)); }
        }
        if resp.double_clicked() && selecting { *open = Some((p.id.clone(), false)); }
        resp.context_menu(|ui| self.tile_menu(ui, core, p));
    }

    fn tile_menu(&mut self, ui: &mut egui::Ui, core: &mut Core, p: &Photo) {
        if !self.sel.contains(&p.id) { self.sel.clear(); self.sel.insert(p.id.clone()); }
        let ids: Vec<String> = self.sel.iter().cloned().collect();
        let many = ids.len() > 1;
        let ps: Vec<Photo> = ids.iter().filter_map(|i| core.photo(i).cloned()).collect();
        ui.set_min_width(240.0);
        let all_star = ps.iter().all(|q| q.star);
        if !many && menu_item(ui, core, "zoom", &tr("Open"), Some("Enter"), false) { self.open_viewer(core, Some(&p.id), false); ui.close(); }
        if !many && menu_item(ui, core, "edit", &tr("Edit"), Some("E"), false) { self.open_viewer(core, Some(&p.id), true); ui.close(); }
        if menu_item(ui, core, "star", &if all_star { tr("Unfavorite") } else { tr("Favorite") }, Some("S"), false) { core.patch(&ids, PhotoPatch { star: Some(!all_star), ..Default::default() }); ui.close(); }
        if menu_item(ui, core, "album", &tr("Add to album…"), None, false) { self.modal = Modal::AlbumPicker(ids.clone()); ui.close(); }
        menu_sep(ui, core);
        if menu_item(ui, core, "play", &if many { tr("Slideshow of selection") } else { tr("Slideshow from here") }, None, false) {
            if many { core.cmds.push(Cmd::Slideshow { list: ps.clone(), index: 0 }); }
            else { let list: Vec<Photo> = self.list.iter().map(|i| core.photos[*i].clone()).collect(); let index = list.iter().position(|q| q.id == p.id).unwrap_or(0); core.cmds.push(Cmd::Slideshow { list, index }); }
            ui.close();
        }
        if many && menu_item(ui, core, "collage", &tr("Make collage"), None, false) { core.cmds.push(Cmd::Collage(ps.iter().take(16).cloned().collect())); ui.close(); }
        if menu_item(ui, core, "export", &tr("Export…"), None, false) { core.cmds.push(Cmd::Export { photos: ps.clone(), name: String::new() }); ui.close(); }
        if !many && menu_item(ui, core, "reveal", &tr("Show in Explorer"), None, false) { util::reveal(&p.path); ui.close(); }
        if !many && menu_item(ui, core, "pin", &tr("Annotate in screenshot editor"), None, false) { core.cmds.push(Cmd::OpenShotEditor(p.id.clone())); ui.close(); }
        menu_sep(ui, core);
        let edited = p.edits.as_ref().map(|e| !Edits::from_value(e).is_identity()).unwrap_or(false);
        if !many && edited && menu_item(ui, core, "copy", &tr("Copy edits"), None, false) { core.edit_clipboard = p.edits.clone(); core.toast(tr("Edits copied")); ui.close(); }
        if core.edit_clipboard.is_some() && menu_item(ui, core, "paste", &if many { trv("Paste edits to {n}", &[("n", ids.len().to_string())]) } else { tr("Paste edits") }, None, false) { self.paste_edits(core, &ids); ui.close(); }
        if edited && menu_item(ui, core, "undo", &tr("Revert to original"), None, false) { core.patch(&ids, PhotoPatch { edits: Some(Value::Null), ..Default::default() }); ui.close(); }
        if menu_item(ui, core, if p.hidden { "photos" } else { "hidden" }, &if p.hidden { tr("Unhide") } else { tr("Hide") }, Some("H"), false) { self.toggle_hidden(core, &ids, !p.hidden); ui.close(); }
    }

    fn empty_state(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let pal = core.pal;
        let hk = core.hotkey_label("region");
        let q = self.search.clone();
        let (ic, title, text) = if !q.is_empty() { ("search", tr("No matches"), trv("Nothing matches “{q}”. Try a year, month, camera, folder or tag.", &[("q", q)])) }
            else if core.folders.is_empty() { ("photos", tr("Welcome to Captura"), tr("Add a folder with your photos. Captura indexes it locally and never changes your originals.")) }
            else { match &self.view {
                View::Favorites => ("star", tr("No favorites yet"), tr("Press S or click the star on any photo.")),
                View::Album(_) => ("album", tr("This album is empty"), tr("Drag photos onto the album in the sidebar, or use “Add to album”.")),
                View::Hidden => ("hidden", tr("Nothing hidden"), tr("Hidden photos stay on disk but are kept out of your library views.")),
                View::Screenshots => ("camera", tr("No screenshots yet"), trv("Press {key} to capture a region, or use the Capture button at the top.", &[("key", if hk.is_empty() { "Ctrl + PrtSc".into() } else { hk })])),
                View::Folder(_) => ("folder", tr("No photos in this folder"), String::new()),
                _ if core.scan.running => ("refresh", tr("Scanning…"), tr("Your photos will appear here in a moment.")),
                _ => ("photos", tr("No photos here"), String::new()),
            } };
        let no_folders = core.folders.is_empty();
        ui.vertical_centered(|ui| {
            ui.add_space((ui.available_height() / 2.0 - 120.0).max(40.0));
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(84.0), Sense::hover());
            ui.painter().rect_filled(rect, 22, pal.panel2);
            icons::paint(ui.painter(), rect.shrink(24.0), ic, pal.text2);
            ui.add_space(14.0);
            ui.label(egui::RichText::new(title).size(20.0).strong());
            if !text.is_empty() { ui.label(egui::RichText::new(text).color(pal.text2)); }
            ui.add_space(12.0);
            if no_folders { if ui::primary(ui, Some("plus"), &tr("Add folder"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::AddFolder)); } }
            else if matches!(self.view, View::Screenshots) { if ui::primary(ui, Some("region"), &tr("Capture region"), core).clicked() { core.cmds.push(Cmd::Capture { mode: "region", delay: 0 }); } }
        });
    }

    // ---------- selection bar ----------
    fn selection_bar(&mut self, ctx: &egui::Context, core: &mut Core) {
        // slides up / fades in; keeps drawing while it fades out is skipped for simplicity
        let shown = ctx.animate_bool_with_time(egui::Id::new("selbar_a"), !self.sel.is_empty(), 0.22);
        if self.sel.is_empty() { return; }
        let pal = core.pal;
        let ids: Vec<String> = self.sel.iter().cloned().collect();
        let ps: Vec<Photo> = ids.iter().filter_map(|i| core.photo(i).cloned()).collect();
        let (all_star, all_hidden) = (ps.iter().all(|p| p.star), ps.iter().all(|p| p.hidden));
        egui::Area::new(egui::Id::new("selbar")).order(egui::Order::Foreground).anchor(Align2::CENTER_BOTTOM, [124.0, -22.0 + 28.0 * (1.0 - shown * shown * (3.0 - 2.0 * shown))]).show(ctx, |ui| {
            ui.set_opacity(shown);
            egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.line2)).corner_radius(16).inner_margin(egui::Margin { left: 16, right: 8, top: 6, bottom: 6 }).fill(pal.panel.gamma_multiply(0.94))
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 30, spread: 0, color: Color32::from_black_alpha(90) }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(trv("{n} selected", &[("n", ids.len().to_string())])).font(crate::theme::semi(14.0)));
                    ui.add_space(10.0);
                    let acc = pal.accent;
                    if icons::button(ui, "star", 36.0, &if all_star { tr("Unfavorite") } else { tr("Favorite (S)") }, all_star, pal.star).clicked() { core.patch(&ids, PhotoPatch { star: Some(!all_star), ..Default::default() }); }
                    if icons::button(ui, "album", 36.0, &tr("Add to album"), false, acc).clicked() { self.modal = Modal::AlbumPicker(ids.clone()); }
                    if icons::button(ui, "tag", 36.0, &tr("Add tag"), false, acc).clicked() { self.modal = Modal::Prompt { title: tr("Add tag"), label: tr("Tag"), value: String::new(), kind: PromptKind::AddTag(ids.clone()) }; }
                    { let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 22.0), Sense::hover()); ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, pal.line2)); }
                    if icons::button(ui, "play", 36.0, &tr("Slideshow"), false, acc).clicked() { core.cmds.push(Cmd::Slideshow { list: ps.clone(), index: 0 }); }
                    if icons::button(ui, "collage", 36.0, &tr("Make collage"), false, acc).clicked() { core.cmds.push(Cmd::Collage(ps.iter().take(16).cloned().collect())); }
                    if icons::button(ui, "export", 36.0, &tr("Export"), false, acc).clicked() { core.cmds.push(Cmd::Export { photos: ps.clone(), name: String::new() }); }
                    if core.edit_clipboard.is_some() && icons::button(ui, "paste", 36.0, &tr("Paste edits"), false, acc).clicked() { self.paste_edits(core, &ids); }
                    if icons::button(ui, if all_hidden { "photos" } else { "hidden" }, 36.0, &if all_hidden { tr("Unhide") } else { tr("Hide (H)") }, false, acc).clicked() { self.toggle_hidden(core, &ids, !all_hidden); }
                    { let (r, _) = ui.allocate_exact_size(Vec2::new(9.0, 22.0), Sense::hover()); ui.painter().vline(r.center().x, r.y_range(), Stroke::new(1.0, pal.line2)); }
                    if icons::button(ui, "close", 36.0, &tr("Clear selection (Esc)"), false, acc).clicked() { self.sel.clear(); }
                });
            });
        });
    }

    // ---------- dialogs ----------
    fn modals(&mut self, ctx: &egui::Context, core: &mut Core) {
        let modal = std::mem::replace(&mut self.modal, Modal::None);
        match modal {
            Modal::None => {}
            Modal::Settings(section) => {
                let mut keep = true;
                let mut sec = section;
                keep = crate::settings_ui::show(ctx, core, &mut self.settings_ui, &mut sec) && keep;
                if keep { self.modal = Modal::Settings(sec); }
            }
            Modal::Prompt { title, label, mut value, kind } => {
                let (mut submit, mut cancel) = (false, false);
                let open = ui::modal(ctx, core.pal, &title, 380.0, |ui| {
                    ui.label(&label);
                    let r = ui.add(egui::TextEdit::singleline(&mut value).desired_width(f32::INFINITY));
                    r.request_focus();
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { submit = true; }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| { if ui::plain(ui, None, &tr("Cancel"), core).clicked() { cancel = true; } if ui::primary(ui, None, &tr("OK"), core).clicked() { submit = true; } });
                });
                if submit && !value.trim().is_empty() { self.apply_prompt(core, kind, value.trim().to_string()); }
                else if open && !cancel { self.modal = Modal::Prompt { title, label, value, kind }; }
            }
            Modal::Confirm { title, text, ok, kind } => {
                let (mut yes, mut cancel) = (false, false);
                let open = ui::modal(ctx, core.pal, &title, 420.0, |ui| {
                    ui.label(&text);
                    ui.add_space(10.0);
                    ui.horizontal(|ui| { if ui::plain(ui, None, &tr("Cancel"), core).clicked() { cancel = true; } if ui::danger(ui, &ok, core).clicked() { yes = true; } });
                });
                if yes {
                    match &kind {
                        ConfirmKind::DeleteAlbum(id) => { core.lib.delete_album(id); if self.view == View::Album(id.clone()) { self.set_view(View::Photos); } }
                        ConfirmKind::RemoveFolder(root) => { core.lib.remove_folder(root); }
                    }
                    core.reload();
                } else if open && !cancel { self.modal = Modal::Confirm { title, text, ok, kind }; }
            }
            Modal::AlbumPicker(ids) => {
                let (mut chosen, mut newalbum) = (None, false);
                let open = ui::modal(ctx, core.pal, &tr("Add to album"), 360.0, |ui| {
                    if core.albums.is_empty() { ui.label(tr("No albums yet.")); }
                    for a in &core.albums { if ui::plain(ui, Some("album"), &a.name, core).clicked() { chosen = Some(a.clone()); } }
                    ui.add_space(8.0);
                    if ui::primary(ui, None, &tr("New album…"), core).clicked() { newalbum = true; }
                });
                if let Some(a) = chosen {
                    core.patch(&ids, PhotoPatch { add_album: Some(a.id.clone()), ..Default::default() });
                    core.toast(trv("Added {n} to “{name}”", &[("n", ids.len().to_string()), ("name", a.name)]));
                } else if newalbum { self.new_album_prompt(ids); }
                else if open { self.modal = Modal::AlbumPicker(ids); }
            }
        }
    }

    fn apply_prompt(&mut self, core: &mut Core, kind: PromptKind, value: String) {
        match kind {
            PromptKind::NewAlbum(ids) => {
                let a = core.lib.create_album(&value, &ids);
                core.reload();
                let id = a.id.clone();
                let text = if ids.is_empty() { trv("Created “{name}”", &[("name", a.name.clone())]) } else { trv("Created “{name}” with {n} photos", &[("name", a.name.clone()), ("n", ids.len().to_string())]) };
                core.toast_action(text, Some((tr("Open"), Box::new(move |c: &mut Core| { c.settings.insert("__open_album".into(), json!(id)); }))));
            }
            PromptKind::RenameAlbum(id) => { core.lib.update_album(&id, Some(&value), None); core.reload(); }
            PromptKind::AddTag(ids) => { core.patch(&ids, PhotoPatch { add_tag: Some(value.clone()), ..Default::default() }); core.toast(trv("Tagged {n} photos “{tag}”", &[("n", ids.len().to_string()), ("tag", value)])); }
        }
    }
}

/// Menu row with an icon, label and optional shortcut hint.
/// Keeps the end of a path and cuts the start with an ellipsis (what CSS `direction: rtl` did).
fn left_ellipsis(ui: &egui::Ui, s: &str, size: f32, room: f32) -> String {
    let fits = |t: &str| ui.painter().layout_no_wrap(t.to_string(), FontId::proportional(size), Color32::WHITE).size().x <= room;
    if fits(s) { return s.to_string(); }
    let chars: Vec<char> = s.chars().collect();
    for i in 1..chars.len() {
        let t: String = std::iter::once('…').chain(chars[i..].iter().copied()).collect();
        if fits(&t) { return t; }
    }
    "…".into()
}

fn capture_width(ui: &egui::Ui) -> f32 {
    ui.painter().layout_no_wrap(tr("Capture"), crate::theme::semi(14.0), Color32::WHITE).size().x + 40.0 + 16.0
}

/// `#ctxmenu hr`: 1 px line with 5 px / 4 px margins.
pub fn menu_sep(ui: &mut egui::Ui, core: &Core) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 11.0), Sense::hover());
    ui.painter().hline(r.left() + 4.0..=r.right() - 4.0, r.center().y, Stroke::new(1.0, core.pal.line));
}

pub fn menu_item(ui: &mut egui::Ui, core: &Core, ic: &str, label: &str, hint: Option<&str>, danger: bool) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width().max(220.0), 34.0), Sense::click());
    let pal = core.pal;
    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
    if hov > 0.0 { ui.painter().rect_filled(rect, 8, pal.hover().gamma_multiply(hov)); }
    let col = if danger { pal.danger } else { pal.text };
    icons::paint(ui.painter(), Rect::from_min_size(rect.min + Vec2::new(10.0, 8.0), Vec2::splat(18.0)), ic, col);
    ui.painter().text(Pos2::new(rect.left() + 38.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), col);
    if let Some(h) = hint.filter(|h| !h.is_empty()) { ui.painter().text(Pos2::new(rect.right() - 10.0, rect.center().y), Align2::RIGHT_CENTER, h, FontId::proportional(12.0), pal.text3); }
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Octagonal "bevel" thumbnail: a textured polygon with the corners cut at 14 %.
fn bevel(painter: &egui::Painter, r: Rect, tex: egui::TextureId, uv: Rect) {
    let (w, h) = (r.width(), r.height());
    let pts = [(0.14, 0.0), (0.86, 0.0), (1.0, 0.14), (1.0, 0.86), (0.86, 1.0), (0.14, 1.0), (0.0, 0.86), (0.0, 0.14)];
    let mut mesh = egui::Mesh::with_texture(tex);
    for (fx, fy) in pts {
        mesh.vertices.push(egui::epaint::Vertex { pos: Pos2::new(r.left() + fx * w, r.top() + fy * h), uv: Pos2::new(uv.left() + fx * uv.width(), uv.top() + fy * uv.height()), color: Color32::WHITE });
    }
    for i in 1..7u32 { mesh.indices.extend([0, i, i + 1]); }
    painter.add(egui::Shape::mesh(mesh));
    let _ = CornerRadius::ZERO;
}
