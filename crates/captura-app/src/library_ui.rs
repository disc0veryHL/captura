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

const HEAD_H: f32 = 57.0;
const GROUP_GAP: f32 = 15.0;
/// space above the first group header (content padding + group margin)
const TOP_PAD: f32 = 22.0;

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
        egui::SidePanel::left("sidebar").exact_width(248.0).resizable(false)
            .frame(egui::Frame::new().fill(pal.bg2).stroke(Stroke::new(1.0, pal.line))).show(ctx, |ui| self.sidebar(ui, core));
        egui::TopBottomPanel::top("topbar").frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(22, 14)).stroke(Stroke::new(1.0, pal.line)))
            .show(ctx, |ui| self.topbar(ui, core));
        egui::CentralPanel::default().frame(egui::Frame::new().fill(pal.bg).inner_margin(egui::Margin::symmetric(20, 0))).show(ctx, |ui| self.content(ui, core));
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
        let h = 34.0;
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
        let tw = rect.right() - x0 - 29.0 - 10.0 - if count.is_some() { 30.0 } else { 0.0 };
        let galley = ui.painter().layout(label.to_string(), FontId::proportional(if sub { 13.0 } else { 14.0 }), col, tw);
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
        let bottom = 84.0;
        let h = ui.available_height() - bottom;
        egui::ScrollArea::vertical().max_height(h).auto_shrink(false).show(ui, |ui| egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.y = 2.0;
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
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui::section_label(ui, &tr("Albums"), core);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::button(ui, "plus", 22.0, &tr("New album"), false, pal.accent).clicked() { self.new_album_prompt(vec![]); }
                });
            });
            if core.albums.is_empty() {
                egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 10, top: 6, bottom: 6 }).show(ui, |ui| {
                    ui.label(egui::RichText::new(tr("Drag photos here or press + to create an album.")).size(12.5).color(pal.text3));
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
                    ui.separator();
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
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui::section_label(ui, &tr("Folders"), core);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::button(ui, "plus", 22.0, &tr("Add folder"), false, pal.accent).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::AddFolder)); }
                    if icons::button(ui, "refresh", 22.0, &tr("Rescan folders"), false, pal.accent).clicked() { core.lib.rescan(); }
                });
            });
            if core.folders.is_empty() { ui.label(egui::RichText::new(tr("No folders watched yet.")).size(12.0).color(pal.text3)); }
            let mut by_folder: std::collections::BTreeMap<String, (String, usize, f64)> = Default::default();
            for p in &core.photos { let e = by_folder.entry(p.folder.clone()).or_insert((p.root.clone(), 0, 0.0)); e.1 += 1; e.2 = e.2.max(p.ts); }
            for root in core.folders.clone() {
                ui.horizontal(|ui| {
                    ui.add_space(10.0);
                    let shown = left_ellipsis(ui, &root, 12.0, ui.available_width() - 30.0);
                    ui.label(egui::RichText::new(&shown).size(12.0).color(pal.text3)).on_hover_text(&root);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icons::button(ui, "close", 20.0, &tr("Stop watching this folder"), false, pal.accent).clicked() {
                            self.modal = Modal::Confirm { title: tr("Stop watching folder?"), text: format!("{root}\n{}", tr("Files on disk are not touched. Albums, stars and edits for these photos are forgotten.")), ok: tr("Remove"), kind: ConfirmKind::RemoveFolder(root.clone()) };
                        }
                    });
                });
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
        // status line + settings button, like the old sidebar footer
        ui.separator();
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            ui.add_space(16.0);
            let sc = &core.scan;
            if sc.running {
                ui.label(egui::RichText::new(trv("Scanning… {n} photos", &[("n", sc.done.to_string())])).size(12.0).color(pal.text3));
                ui.add(egui::Spinner::new().size(12.0));
            } else if let Some((d, t)) = core.thumbq.progress() {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(trv("Preparing previews {done} / {total}", &[("done", d.to_string()), ("total", t.to_string())])).size(12.0).color(pal.text3));
                    ui.add(egui::ProgressBar::new(d as f32 / t.max(1) as f32).desired_height(4.0).desired_width(190.0));
                });
            } else {
                ui.label(egui::RichText::new(trv("{n} photos · {f} folders", &[("n", core.photos.len().to_string()), ("f", core.folders.len().to_string())])).size(12.0).color(pal.text3));
            }
        });
        ui.add_space(6.0);
        egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 0)).show(ui, |ui| {
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.0), Sense::click());
            let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
            if hov > 0.0 { ui.painter().rect_filled(rect, 8, pal.hover().gamma_multiply(hov)); }
            let col = pal.text2.lerp_to_gamma(pal.text, hov);
            icons::paint(ui.painter(), Rect::from_min_size(Pos2::new(rect.left() + 11.0, rect.center().y - 9.0), Vec2::splat(18.0)), "gear", col);
            ui.painter().text(Pos2::new(rect.left() + 40.0, rect.center().y), Align2::LEFT_CENTER, tr("Settings"), FontId::proportional(14.0), col);
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { self.modal = Modal::Settings("appearance"); }
        });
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
        let tw = ui.painter().layout_no_wrap(title.clone(), crate::theme::semi(20.0), pal.text).size().x
            .max(ui.painter().layout_no_wrap(sub.clone(), FontId::proportional(12.5), pal.text3).size().x);
        let title_w = tw.clamp(180.0, (total * 0.32).max(180.0));
        let actions_w = 480.0;
        let gap = 16.0;
        let room = (total - title_w - actions_w - 2.0 * gap).max(200.0);
        let search_w = room.min(560.0);
        ui.allocate_ui_with_layout(Vec2::new(total, 44.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(Vec2::new(title_w, 44.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(title_w);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.add(egui::Label::new(egui::RichText::new(title).font(crate::theme::semi(20.0))).truncate());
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
                let sort_label = |s: Sort| tr(match s { Sort::DateDesc => "Newest first", Sort::DateAsc => "Oldest first", Sort::Name => "Name", Sort::Size => "File size" });
                ui.scope(|ui| {
                    let v = ui.visuals_mut();
                    for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] { w.weak_bg_fill = pal.panel; w.bg_fill = pal.panel; w.corner_radius = CornerRadius::same(10); w.bg_stroke = Stroke::new(1.0, pal.line); }
                    v.widgets.hovered.bg_stroke = Stroke::new(1.0, pal.text3);
                    ui.spacing_mut().button_padding = Vec2::new(10.0, 8.0);
                    ui.spacing_mut().interact_size.y = 34.0;
                    egui::ComboBox::from_id_salt("sort").selected_text(sort_label(self.sort)).width(130.0).show_ui(ui, |ui| {
                        for s in [Sort::DateDesc, Sort::DateAsc, Sort::Name, Sort::Size] { ui.selectable_value(&mut self.sort, s, sort_label(s)); }
                    });
                });
                self.capture_button(ui, core);
            });
        });
    }

    fn capture_button(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        let resp = ui::primary(ui, Some("camera"), &tr("Capture"), core).on_hover_text(tr("Take a screenshot"));
        egui::Popup::menu(&resp).show(|ui| {
            ui.set_min_width(260.0);
            for (mode, ic, label) in [("region", "region", tr("Region")), ("window", "window", tr("Active window")), ("screen", "monitor", tr("Full screen")), ("last", "repeat", tr("Last region"))] {
                let hk = core.hotkey_label(mode);
                if menu_item(ui, core, ic, &label, Some(&hk), false) { core.cmds.push(Cmd::Capture { mode: match mode { "region" => "region", "window" => "window", "screen" => "screen", _ => "last" }, delay: 0 }); ui.close(); }
            }
            ui.separator();
            if menu_item(ui, core, "timer", &tr("Region in 3 seconds"), None, false) { core.cmds.push(Cmd::Capture { mode: "region", delay: 3 }); ui.close(); }
            if menu_item(ui, core, "timer", &tr("Full screen in 5 seconds"), None, false) { core.cmds.push(Cmd::Capture { mode: "screen", delay: 5 }); ui.close(); }
            ui.separator();
            if menu_item(ui, core, "folder", &tr("Open screenshots folder"), None, false) { util::open_folder(&crate::app::Host::screenshot_base(core)); ui.close(); }
        });
    }

    // ---------- content ----------
    fn content(&mut self, ui: &mut egui::Ui, core: &mut Core) {
        match self.view.clone() {
            View::Memories => { if let Some(v) = views::memories(ui, core, &mut self.views) { self.set_view(v); } return; }
            View::Duplicates => { views::duplicates(ui, core, &mut self.views); return; }
            View::Map => { views::map(ui, core, &mut self.views, &self.list); return; }
            _ => {}
        }
        if self.list.is_empty() { self.empty_state(ui, core); return; }
        let thumb_h = self.zoom_override.unwrap_or(core.s_f64("thumbSize", 200.0) as f32);
        let shape = core.s_str("thumbShape").unwrap_or("justified").to_string();
        let gap = match core.s_str("gridGap").unwrap_or("comfortable") { "compact" => 2.0, "spacious" => 12.0, _ => 4.0 };
        let width = ui.available_width() - 4.0;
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
        ui.separator();
        if menu_item(ui, core, "play", &if many { tr("Slideshow of selection") } else { tr("Slideshow from here") }, None, false) {
            if many { core.cmds.push(Cmd::Slideshow { list: ps.clone(), index: 0 }); }
            else { let list: Vec<Photo> = self.list.iter().map(|i| core.photos[*i].clone()).collect(); let index = list.iter().position(|q| q.id == p.id).unwrap_or(0); core.cmds.push(Cmd::Slideshow { list, index }); }
            ui.close();
        }
        if many && menu_item(ui, core, "collage", &tr("Make collage"), None, false) { core.cmds.push(Cmd::Collage(ps.iter().take(16).cloned().collect())); ui.close(); }
        if menu_item(ui, core, "export", &tr("Export…"), None, false) { core.cmds.push(Cmd::Export { photos: ps.clone(), name: String::new() }); ui.close(); }
        if !many && menu_item(ui, core, "reveal", &tr("Show in Explorer"), None, false) { util::reveal(&p.path); ui.close(); }
        if !many && menu_item(ui, core, "pin", &tr("Annotate in screenshot editor"), None, false) { core.cmds.push(Cmd::OpenShotEditor(p.id.clone())); ui.close(); }
        ui.separator();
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
            egui::Frame::new().fill(pal.panel).stroke(Stroke::new(1.0, pal.line2)).corner_radius(16).inner_margin(egui::Margin { left: 16, right: 8, top: 6, bottom: 6 })
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 30, spread: 0, color: Color32::from_black_alpha(90) }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(trv("{n} selected", &[("n", ids.len().to_string())])).strong());
                    ui.add_space(8.0);
                    let acc = pal.accent;
                    if icons::button(ui, "star", 34.0, &if all_star { tr("Unfavorite") } else { tr("Favorite (S)") }, all_star, acc).clicked() { core.patch(&ids, PhotoPatch { star: Some(!all_star), ..Default::default() }); }
                    if icons::button(ui, "album", 34.0, &tr("Add to album"), false, acc).clicked() { self.modal = Modal::AlbumPicker(ids.clone()); }
                    if icons::button(ui, "tag", 34.0, &tr("Add tag"), false, acc).clicked() { self.modal = Modal::Prompt { title: tr("Add tag"), label: tr("Tag"), value: String::new(), kind: PromptKind::AddTag(ids.clone()) }; }
                    ui.separator();
                    if icons::button(ui, "play", 34.0, &tr("Slideshow"), false, acc).clicked() { core.cmds.push(Cmd::Slideshow { list: ps.clone(), index: 0 }); }
                    if icons::button(ui, "collage", 34.0, &tr("Make collage"), false, acc).clicked() { core.cmds.push(Cmd::Collage(ps.iter().take(16).cloned().collect())); }
                    if icons::button(ui, "export", 34.0, &tr("Export"), false, acc).clicked() { core.cmds.push(Cmd::Export { photos: ps.clone(), name: String::new() }); }
                    if core.edit_clipboard.is_some() && icons::button(ui, "paste", 34.0, &tr("Paste edits"), false, acc).clicked() { self.paste_edits(core, &ids); }
                    if icons::button(ui, if all_hidden { "photos" } else { "hidden" }, 34.0, &if all_hidden { tr("Unhide") } else { tr("Hide (H)") }, false, acc).clicked() { self.toggle_hidden(core, &ids, !all_hidden); }
                    ui.separator();
                    if icons::button(ui, "close", 34.0, &tr("Clear selection (Esc)"), false, acc).clicked() { self.sel.clear(); }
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
