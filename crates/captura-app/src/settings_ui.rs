//! Settings dialog: appearance, viewer, library, screenshots, shortcuts.

use crate::core::{Cmd, Core, Purpose, DEFAULT_HOTKEYS};
use crate::i18n::{tr, LANGS};
use crate::key_data::ACTIONS;
use crate::keys::{self, SCOPES};
use crate::{icons, theme, ui};
use eframe::egui::{self, Color32, Pos2, Rect, Sense, Stroke, Vec2};
use serde_json::{json, Value};

#[derive(Default)]
pub struct SettingsState { recording: Option<String>, hk_text: std::collections::HashMap<String, String>, custom_accent: String }

fn row(ui: &mut egui::Ui, pal: crate::theme::Palette, title: &str, sub: Option<&str>, add: impl FnOnce(&mut egui::Ui)) { row_w(ui, pal, title, sub, 260.0, add) }

/// Label on the left, control on the right (`reserve` = room kept for the control), 1 px rule below.
fn row_w(ui: &mut egui::Ui, pal: crate::theme::Palette, title: &str, sub: Option<&str>, reserve: f32, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(12.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width((ui.available_width() - reserve).max(120.0));
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(egui::RichText::new(title).size(14.0));
            if let Some(s) = sub { ui.label(egui::RichText::new(s).size(12.5).color(pal.text3)); }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
    rule(ui, pal);
}

/// Label above, control below (the old `.set-row.stack`).
fn row_stack(ui: &mut egui::Ui, pal: crate::theme::Palette, title: &str, sub: Option<&str>, add: impl FnOnce(&mut egui::Ui)) {
    ui.add_space(12.0);
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.label(egui::RichText::new(title).size(14.0));
    if let Some(s) = sub { ui.label(egui::RichText::new(s).size(12.5).color(pal.text3)); }
    ui.add_space(9.0);
    add(ui);
    rule(ui, pal);
}

fn rule(ui: &mut egui::Ui, pal: crate::theme::Palette) {
    ui.add_space(12.0);
    let r = ui.available_rect_before_wrap();
    ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, pal.line));
    ui.add_space(1.0);
}

fn sw_row(ui: &mut egui::Ui, core: &mut Core, title: &str, sub: Option<&str>, key: &str, def: bool) {
    let mut on = core.s_bool(key, def);
    let acc = core.pal.accent;
    let mut changed = false;
    row(ui, core.pal, title, sub, |ui| { changed = ui::switch(ui, &mut on, acc).changed(); });
    if changed { core.set_setting(key, json!(on)); }
}

/// Returns false when the dialog was closed. `section` is the open tab.
pub fn show(ctx: &egui::Context, core: &mut Core, st: &mut SettingsState, section: &mut &'static str) -> bool {
    let sections: [(&'static str, &str, String); 6] = [("appearance", "sun", tr("Appearance")), ("viewer", "photos", tr("Photo viewer")), ("capture", "camera", tr("Screenshots")), ("library", "folder", tr("Library")), ("keys", "keyboard", tr("Shortcuts")), ("updates", "refresh", tr("Updates"))];
    let mut sec = *section;
    let open = ui::modal(ctx, core.pal, &tr("Settings"), 980.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            ui.vertical(|ui| {
                ui.set_width(170.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for (id, ic, label) in &sections {
                    let on = sec == *id;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(158.0, 36.0), Sense::click());
                    let hov = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
                    let act = ui.ctx().animate_bool_with_time(resp.id.with("on"), on, 0.15);
                    if hov > 0.0 { ui.painter().rect_filled(rect, 8, core.pal.hover().gamma_multiply(hov)); }
                    if act > 0.0 { ui.painter().rect_filled(rect, 8, core.pal.accent.linear_multiply(0.16 * act)); }
                    let col = core.pal.text2.lerp_to_gamma(core.pal.text, hov.max(act));
                    icons::paint(ui.painter(), Rect::from_min_size(rect.min + Vec2::new(10.0, 9.0), Vec2::splat(18.0)), ic, col);
                    ui.painter().text(rect.min + Vec2::new(38.0, 18.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), col);
                    if resp.clicked() { sec = id; st.recording = None; }
                }
            });
            ui.add(egui::Separator::default().vertical().spacing(0.0));
            ui.vertical(|ui| {
                ui.set_width(740.0);
                egui::ScrollArea::vertical().min_scrolled_height(470.0).max_height(560.0).auto_shrink([false, false]).show(ui, |ui| match sec {
                    "appearance" => appearance(ui, core, st),
                    "viewer" => viewer(ui, core),
                    "library" => library(ui, core),
                    "capture" => capture(ui, core, st),
                    "updates" => updates(ui, core),
                    _ => shortcuts(ui, core, st),
                });
            });
        });
    });
    *section = sec;
    open
}

fn appearance(ui: &mut egui::Ui, core: &mut Core, st: &mut SettingsState) {
    let pal = core.pal;
    let mut lang = core.s_str("language").unwrap_or("auto").to_string();
    row(ui, pal, &tr("Language"), Some(&tr("Captura restarts its window to switch language")), |ui| {
        egui::ComboBox::from_id_salt("lang").selected_text(LANGS.iter().find(|l| l.0 == lang).map(|l| if l.0 == "auto" { tr(l.1) } else { l.1.to_string() }).unwrap_or_default()).width(200.0).show_ui(ui, |ui| {
            for (code, name) in LANGS { ui.selectable_value(&mut lang, code.to_string(), if code == "auto" { tr(name) } else { name.to_string() }); }
        });
    });
    if Some(lang.as_str()) != core.s_str("language").or(Some("auto")) { core.set_setting("language", if lang == "auto" { Value::Null } else { json!(lang) }); }
    let theme_now = core.s_str("theme").unwrap_or("dark").to_string();
    let items = [("dark".to_string(), tr("Dark")), ("light".to_string(), tr("Light")), ("system".to_string(), tr("System"))];
    let mut pick = None;
    row(ui, pal, &tr("Theme"), Some(&tr("Follow Windows or pick one")), |ui| {
        let cur = items.iter().position(|i| i.0 == theme_now).unwrap_or(0);
        let list: Vec<(usize, String)> = items.iter().enumerate().map(|(i, x)| (i, x.1.clone())).collect();
        pick = ui::seg2(ui, cur, &list, pal).map(|i| items[i].0.clone());
    });
    if let Some(t) = pick { core.set_setting("theme", json!(t)); }
    // accent swatches: default gradient, presets, custom colour
    let cur_acc = core.s_str("accent").map(|s| s.to_lowercase());
    let mut set: Option<Option<String>> = None;
    row_stack(ui, pal, &tr("Accent color"), Some(&tr("Used for buttons, selection and highlights")), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let swatch = |ui: &mut egui::Ui, on: bool, paint: &dyn Fn(&egui::Painter, Rect), tip: String| -> egui::Response {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(28.0), Sense::click());
                let h = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
                paint(ui.painter(), rect.shrink(1.0 - h));
                if on { ui.painter().circle_stroke(rect.center(), 13.0, Stroke::new(2.0, pal.text)); ui.painter().circle_stroke(rect.center(), 11.0, Stroke::new(2.0, pal.panel)); }
                resp.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand)
            };
            let grad = |p: &egui::Painter, r: Rect| {
                let mut m = egui::Mesh::default();
                let c = r.center(); let rad = r.width() / 2.0;
                m.colored_vertex(c, pal.accent);
                for k in 0..=32 { let a = k as f32 / 32.0 * std::f32::consts::TAU; let t = (a.cos() * 0.7071 + a.sin() * 0.7071) * 0.5 + 0.5; m.colored_vertex(c + Vec2::angled(a) * rad, theme::hex("#7c8cff").unwrap().lerp_to_gamma(theme::hex("#b48cff").unwrap(), t)); }
                for k in 1..=32 { m.add_triangle(0, k, k + 1); }
                p.add(m);
            };
            if swatch(ui, cur_acc.is_none(), &grad, tr("Default")).clicked() { set = Some(None); }
            for a in theme::ACCENTS.iter().skip(1) {
                let col = theme::hex(a).unwrap_or(Color32::GRAY);
                if swatch(ui, cur_acc.as_deref() == Some(a), &|p, r| { p.circle_filled(r.center(), r.width() / 2.0, col); }, a.to_string()).clicked() { set = Some(Some(a.to_string())); }
            }
            let custom_on = cur_acc.as_ref().map(|c| !theme::ACCENTS.contains(&c.as_str())).unwrap_or(false);
            let conic = |p: &egui::Painter, r: Rect| {
                let mut m = egui::Mesh::default();
                let c = r.center(); let rad = r.width() / 2.0;
                m.colored_vertex(c, Color32::WHITE);
                let stops = [Color32::RED, Color32::YELLOW, Color32::GREEN, Color32::from_rgb(0, 255, 255), Color32::BLUE, Color32::from_rgb(255, 0, 255), Color32::RED];
                for k in 0..=60 { let f = k as f32 / 60.0 * 6.0; let i = (f as usize).min(5); let col = stops[i].lerp_to_gamma(stops[i + 1], f - i as f32); m.colored_vertex(c + Vec2::angled(f / 6.0 * std::f32::consts::TAU) * rad, col); }
                for k in 1..=60 { m.add_triangle(0, k, k + 1); }
                p.add(m);
            };
            let r = swatch(ui, custom_on, &conic, tr("Custom color"));
            egui::Popup::menu(&r).show(|ui| {
                ui.set_min_width(200.0);
                let mut c = cur_acc.as_deref().and_then(theme::hex).unwrap_or(pal.accent);
                if egui::color_picker::color_picker_color32(ui, &mut c, egui::color_picker::Alpha::Opaque) { set = Some(Some(format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b()))); }
            });
            let _ = &mut st.custom_accent;
        });
    });
    if let Some(s) = set { core.set_setting("accent", s.map(|s| json!(s)).unwrap_or(Value::Null)); }
    // thumbnail shape cards (3 x 2)
    let shape = core.s_str("thumbShape").unwrap_or("justified").to_string();
    let shapes = [("justified", tr("Original"), tr("Real proportions")), ("square", tr("Square"), tr("Even grid")), ("rounded", tr("Rounded"), tr("Soft corners")),
                  ("squircle", tr("Squircle"), tr("Apple-style")), ("bevel", tr("Bevel"), tr("Cut corners")), ("custom", tr("Custom"), tr("Roundness slider"))];
    let mut pick_shape: Option<&str> = None;
    row_stack(ui, pal, &tr("Thumbnail shape"), Some(&tr("How previews look in the photo grid")), |ui| {
        let w = (ui.available_width() - 20.0) / 3.0;
        let radius_pct = core.s_f64("thumbRadius", 18.0) as f32;
        egui::Grid::new("shapes").spacing([10.0, 10.0]).show(ui, |ui| {
            for (n, (id, label, sub)) in shapes.iter().enumerate() {
                let on = shape == *id;
                let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 92.0), Sense::click());
                let a = ui.ctx().animate_bool_with_time(resp.id, on, 0.15);
                let hv = ui.ctx().animate_bool_with_time(resp.id.with("h"), resp.hovered(), 0.12);
                ui.painter().rect_filled(rect, 12, pal.panel2);
                if a > 0.0 { ui.painter().rect_stroke(rect.expand(1.5 * a), 13, Stroke::new(3.0 * a, pal.accent.linear_multiply(0.25)), egui::StrokeKind::Outside); }
                ui.painter().rect_stroke(rect, 12, Stroke::new(1.0, pal.line.lerp_to_gamma(if on { pal.accent } else { pal.text3 }, if on { a } else { hv * 0.6 })), egui::StrokeKind::Inside);
                let widths: [f32; 3] = if *id == "justified" { [18.0, 32.0, 24.0] } else { [24.0, 24.0, 24.0] };
                let total: f32 = widths.iter().sum::<f32>() + 8.0;
                let mut x = rect.center().x - total / 2.0;
                for wd in widths {
                    let r = Rect::from_min_size(Pos2::new(x, rect.top() + 12.0), Vec2::new(wd, 28.0));
                    let rad = match *id { "justified" => 4.0, "square" => 3.0, "rounded" => wd * 0.16, "squircle" => wd * 0.34, "bevel" => 0.0, _ => wd * radius_pct / 100.0 };
                    let col = pal.accent.lerp_to_gamma(pal.accent2, 0.5).gamma_multiply(0.9);
                    if *id == "bevel" {
                        let c = wd * 0.14;
                        let pts = vec![Pos2::new(r.left() + c, r.top()), Pos2::new(r.right() - c, r.top()), Pos2::new(r.right(), r.top() + c), Pos2::new(r.right(), r.bottom() - c),
                                       Pos2::new(r.right() - c, r.bottom()), Pos2::new(r.left() + c, r.bottom()), Pos2::new(r.left(), r.bottom() - c), Pos2::new(r.left(), r.top() + c)];
                        ui.painter().add(egui::Shape::convex_polygon(pts, col, Stroke::NONE));
                    } else { ui.painter().rect_filled(r, rad, col); }
                    x += wd + 4.0;
                }
                let col = pal.text2.lerp_to_gamma(pal.text, a.max(hv));
                ui.painter().text(Pos2::new(rect.center().x, rect.top() + 55.0), egui::Align2::CENTER_CENTER, label, egui::FontId::proportional(12.5), col);
                ui.painter().text(Pos2::new(rect.center().x, rect.top() + 73.0), egui::Align2::CENTER_CENTER, sub, egui::FontId::proportional(11.0), pal.text3);
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { pick_shape = Some(id); }
                if n % 3 == 2 { ui.end_row(); }
            }
        });
        if shape == "custom" {
            ui.add_space(4.0);
            let mut r = core.s_f64("thumbRadius", 18.0) as f32;
            ui.horizontal(|ui| {
                ui.label(tr("Corner roundness"));
                if ui::slider_thin(ui, &mut r, 0.0, 50.0, 1.0, pal).changed() { core.set_setting("thumbRadius", json!(r)); }
                ui.label(egui::RichText::new(format!("{}%", r as i32)).color(pal.text2));
            });
        }
    });
    if let Some(id) = pick_shape { core.set_setting("thumbShape", json!(id)); }
    let mut z = core.s_f64("thumbSize", 200.0) as f32;
    row(ui, pal, &tr("Thumbnail size"), None, |ui| { if ui::slider_thin(ui, &mut z, 120.0, 360.0, 10.0, pal).changed() { core.set_setting("thumbSize", json!(z)); } });
    let gap = core.s_str("gridGap").unwrap_or("comfortable").to_string();
    let gaps = [("compact", tr("Compact")), ("comfortable", tr("Normal")), ("spacious", tr("Spacious"))];
    let mut pick = None;
    row(ui, pal, &tr("Spacing"), Some(&tr("Gap between thumbnails")), |ui| {
        let list: Vec<(usize, String)> = gaps.iter().enumerate().map(|(i, g)| (i, g.1.clone())).collect();
        pick = ui::seg2(ui, gaps.iter().position(|g| g.0 == gap).unwrap_or(1), &list, pal).map(|i| gaps[i].0);
    });
    if let Some(g) = pick { core.set_setting("gridGap", json!(g)); }
    sw_row(ui, core, &tr("Show badges"), Some(&tr("Edited / album markers on thumbnails")), "showBadges", true);
    ui.add_space(14.0);
    if ui::plain(ui, None, &tr("Reset appearance"), core).clicked() {
        for k in ["theme", "accent", "thumbShape", "thumbRadius", "gridGap", "showBadges", "thumbSize"] { core.set_setting(k, Value::Null); }
    }
}

fn viewer(ui: &mut egui::Ui, core: &mut Core) {
    let pal = core.pal;
    sw_row(ui, core, &tr("Open photos in full screen"), Some(&tr("Click the empty area or the window button to switch to window mode")), "viewerFullscreen", true);
    let wz = core.s_bool("wheelZoom", true);
    let mut pick = None;
    row(ui, pal, &tr("Mouse wheel"), Some(&tr("The other action works while holding Ctrl")), |ui| {
        pick = ui::seg2(ui, wz, &[(true, tr("Zooms")), (false, tr("Changes photo"))], pal);
    });
    if let Some(v) = pick { core.set_setting("wheelZoom", json!(v)); }
    let fs = core.s_str("filmstrip").unwrap_or("3d").to_string();
    let mut pick = None;
    row(ui, pal, &tr("Filmstrip"), None, |ui| { pick = ui::seg2(ui, fs == "3d", &[(true, "3D".to_string()), (false, tr("Flat"))], pal); });
    if let Some(v) = pick { core.set_setting("filmstrip", json!(if v { "3d" } else { "flat" })); }
    // stored as a 0.5..1 fraction, like the web version
    let mut o = (core.viewer_opacity() * 100.0).round();
    row(ui, pal, &tr("Backdrop darkness"), None, |ui| { if ui::slider_thin(ui, &mut o, 50.0, 100.0, 1.0, pal).changed() { core.set_setting("viewerOpacity", json!(o as f64 / 100.0)); } });
    sw_row(ui, core, &tr("Auto-hide action bar"), Some(&tr("Hide controls when the mouse is still")), "autoHideBar", true);
    let secs = core.s_f64("slideSeconds", 5.0) as u32;
    let mut pick = None;
    row(ui, pal, &tr("Slideshow speed"), None, |ui| {
        let list: Vec<(u32, String)> = [3u32, 5, 8, 12].iter().map(|s| (*s, crate::i18n::trv("{n} seconds", &[("n", s.to_string())]))).collect();
        pick = ui::seg2(ui, secs, &list, pal);
    });
    if let Some(v) = pick { core.set_setting("slideSeconds", json!(v)); }
}

fn library(ui: &mut egui::Ui, core: &mut Core) {
    let mut dir = core.s_str("exportDir").unwrap_or("").to_string();
    row_w(ui, core.pal, &tr("Export folder"), Some(&tr("Where exports and collages are saved")), 420.0, |ui| {
        if ui::plain(ui, None, &tr("Browse…"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::ExportDir)); }
        if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(300.0).margin(egui::Margin::symmetric(10, 8))).lost_focus() { core.set_setting("exportDir", json!(dir.clone())); }
    });
    let folders = if core.folders.is_empty() { tr("None") } else { core.folders.join("\n") };
    row(ui, core.pal, &tr("Watched folders"), Some(&folders), |ui| {
        if ui::plain(ui, Some("refresh"), &tr("Rescan"), core).clicked() { core.lib.rescan(); }
        if ui::plain(ui, Some("plus"), &tr("Add folder"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::AddFolder)); }
    });
    row(ui, core.pal, &tr("Your originals"), Some(&tr("Captura never changes your photo files. Edits, stars and albums are stored in Captura’s own library.")), |_| {});
}

fn capture(ui: &mut egui::Ui, core: &mut Core, st: &mut SettingsState) {
    let pal = core.pal;
    let mut dir = core.s_str("screenshotDir").unwrap_or("").to_string();
    row_w(ui, pal, &tr("Save folder"), Some(&tr("Screenshots are saved here in monthly folders and appear under Screenshots")), 420.0, |ui| {
        if ui::plain(ui, None, &tr("Browse…"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::ScreenshotDir)); }
        if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(300.0).margin(egui::Margin::symmetric(10, 8)).hint_text("Pictures\\Captura\\Screenshots")).lost_focus() {
            core.set_setting("screenshotDir", if dir.trim().is_empty() { Value::Null } else { json!(dir.trim()) });
        }
    });
    let after = core.after_capture();
    // same order as the web version: copy, editor, notify, keep file
    let mut vals = [after.1, after.2, after.3, after.0];
    let defs = [(tr("Copy to clipboard"), tr("After every capture")), (tr("Open in editor"), tr("Annotate, blur and crop right after capturing")), (tr("Show notification"), tr("Click it to open the editor")), (tr("Keep the file"), tr("Off: clipboard only (when the editor is off too)"))];
    let acc = core.pal.accent;
    let mut changed = false;
    for (i, (title, sub)) in defs.iter().enumerate() { let mut v = vals[i]; row(ui, pal, title, Some(sub), |ui| { if ui::switch(ui, &mut v, acc).changed() { changed = true; } }); vals[i] = v; }
    if changed { core.set_setting("afterCapture", json!({ "copy": vals[0], "editor": vals[1], "notify": vals[2], "save": vals[3] })); }
    ui.add_space(18.0);
    ui::section_label(ui, &tr("Hotkeys — click a box and press the keys, Backspace clears"), core);
    let names = [("region", tr("Capture region")), ("window", tr("Capture active window")), ("screen", tr("Capture full screen")), ("last", tr("Repeat last region"))];
    // key pressed while a box is recording
    let mut rec_combo: Option<String> = None;
    if st.recording.is_some() {
        ui.ctx().input(|i| for e in &i.events { if let egui::Event::Key { key, pressed: true, modifiers, .. } = e {
            if *key == egui::Key::Escape { rec_combo = Some("\u{1}".into()); }
            else if matches!(key, egui::Key::Backspace | egui::Key::Delete) { rec_combo = Some(String::new()); }
            else if let Some(k) = keys::key_name(*key) {
                let mut s = String::new();
                if modifiers.ctrl || modifiers.command { s.push_str("Control+"); }
                if modifiers.alt { s.push_str("Alt+"); }
                if modifiers.shift { s.push_str("Shift+"); }
                s.push_str(&if k == "Num+" { "NumpadAdd".into() } else { k });
                rec_combo = Some(s);
            }
        } });
        // Print Screen is not an egui key and Windows only reports it on key-up
        #[cfg(windows)]
        if rec_combo.is_none() && unsafe { windows_sys::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(0x2C) } as u16 & 0x8001 != 0 {
            let m = ui.input(|i| i.modifiers);
            rec_combo = Some(format!("{}{}{}PrintScreen", if m.ctrl { "Control+" } else { "" }, if m.alt { "Alt+" } else { "" }, if m.shift { "Shift+" } else { "" }));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    for (mode, name) in names {
        let def = DEFAULT_HOTKEYS.iter().find(|d| d.0 == mode).map(|d| d.1).unwrap_or("");
        let cur = core.settings.get("hotkeys").and_then(|h| h.get(mode)).and_then(|v| v.as_str()).unwrap_or(def).to_string();
        let status = core.hotkey_status.get(mode).copied().unwrap_or("off");
        let mut commit: Option<String> = None;
        let recording = st.recording.as_deref() == Some(mode);
        row_w(ui, pal, &name, None, 440.0, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui::plain(ui, None, &tr("Default"), core).clicked() { commit = Some(def.to_string()); }
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(210.0, 36.0), Sense::click());
            ui.painter().rect_filled(rect, 10, pal.panel);
            ui.painter().rect_stroke(rect, 10, Stroke::new(1.0, if recording { pal.accent } else { pal.line }), egui::StrokeKind::Inside);
            let text = if recording { tr("Press keys…") } else if cur.is_empty() { tr("None") } else { core.hotkey_label(mode) };
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(12.5), if recording { pal.text2 } else { pal.text });
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && !recording { st.recording = Some(mode.to_string()); core.cmds.push(Cmd::HotkeysOff); }
            let (label, col) = match status { "ok" => ("active", Color32::from_rgb(0x2f, 0xbf, 0x71)), "taken" => ("in use by another app", pal.danger), _ => ("off", pal.text3) };
            ui.label(egui::RichText::new(label).size(12.0).color(col));
        });
        if recording {
            if let Some(c) = &rec_combo { st.recording = None; commit = Some(if c == "\u{1}" { cur.clone() } else { c.clone() }); core.cmds.push(Cmd::ReapplyHotkeys); }
            else if ui.input(|i| i.pointer.any_click()) && !ui.rect_contains_pointer(ui.min_rect()) { st.recording = None; core.cmds.push(Cmd::ReapplyHotkeys); }
        }
        if let Some(c) = commit {
            let mut map = core.settings.get("hotkeys").and_then(|h| h.as_object().cloned()).unwrap_or_default();
            map.insert(mode.to_string(), json!(c));
            core.set_setting("hotkeys", Value::Object(map));
        }
    }
    ui.add_space(8.0);
    ui.label(egui::RichText::new(tr("If Print Screen does nothing: Windows Settings → Accessibility → Keyboard → turn off “Use the Print screen key to open screen capture”.")).size(12.5).color(pal.text3));
    sw_row(ui, core, &tr("Keep running in the tray"), Some(&tr("Hotkeys keep working after the window is closed")), "trayOnClose", true);
    let mut auto = crate::clip::autostart_enabled();
    row(ui, pal, &tr("Start with Windows"), Some(&tr("Starts quietly in the tray")), |ui| {
        if ui::switch(ui, &mut auto, acc).changed() { core.cmds.push(Cmd::SetAutostart(auto)); core.set_setting("startWithWindows", json!(auto)); }
    });
}

fn shortcuts(ui: &mut egui::Ui, core: &mut Core, st: &mut SettingsState) {
    let pal = core.pal;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(tr("Click + and press a key combination. Shortcuts follow the physical key, so they work in any keyboard layout.")).size(12.0).color(pal.text3));
        if ui::plain(ui, None, &tr("Reset all"), core).clicked() { core.set_setting("keymap", Value::Null); }
    });
    // capture a key press while recording
    let mut recorded: Option<String> = None;
    if st.recording.is_some() {
        ui.ctx().input(|i| for e in &i.events { if let egui::Event::Key { key, physical_key, pressed: true, modifiers, .. } = e {
            if *key == egui::Key::Escape { recorded = Some(String::new()); } else if let Some(c) = keys::combo_of(physical_key.unwrap_or(*key), *modifiers) { recorded = Some(c); }
        } });
    }
    let mut km = core.settings.get("keymap").and_then(|v| v.as_object().cloned()).unwrap_or_default();
    let mut dirty = false;
    for (scope, label) in SCOPES {
        ui.add_space(10.0);
        ui::section_label(ui, &tr(label), core);
        for (id, sc, name, _) in ACTIONS.iter() {
            if *sc != scope { continue; }
            let mut list = core.keymap.keys_for(id);
            let custom = km.contains_key(*id);
            let mut changed = false;
            ui.horizontal(|ui| {
                ui.add_sized([230.0, 24.0], egui::Label::new(tr(name)));
                let mut remove = None;
                for (i, c) in list.iter().enumerate() {
                    let r = ui.add(egui::Button::new(format!("{}  ×", keys::pretty(c))).small());
                    if r.on_hover_text(tr("Remove")).clicked() { remove = Some(i); }
                }
                if let Some(i) = remove { list.remove(i); changed = true; }
                let rec = st.recording.as_deref() == Some(*id);
                if ui.add(egui::Button::new(if rec { tr("Press keys…") } else { "+".to_string() }).small()).clicked() { st.recording = if rec { None } else { Some(id.to_string()) }; }
                if rec { if let Some(c) = &recorded { st.recording = None; if !c.is_empty() && !list.contains(c) {
                    let clash = core.keymap.conflicts(scope, id, c);
                    if !clash.is_empty() { core.toast(crate::i18n::trv("{key} is also used for: {what}", &[("key", keys::pretty(c)), ("what", clash.iter().map(|x| tr(x)).collect::<Vec<_>>().join(", "))])); }
                    list.push(c.clone()); changed = true;
                } } }
                if custom && ui.small_button(tr("Default")).clicked() { km.remove(*id); dirty = true; }
            });
            if changed {
                if list == keys::default_keys(id) { km.remove(*id); } else { km.insert(id.to_string(), json!(list)); }
                dirty = true;
            }
        }
    }
    if dirty { core.set_setting("keymap", if km.is_empty() { Value::Null } else { Value::Object(km) }); }
    ui.add_space(10.0);
    ui.label(egui::RichText::new(tr("Esc always closes or cancels. Global screenshot hotkeys are set in the Screenshots tab.")).size(12.0).color(pal.text3));
    let _ = Pos2::ZERO;
}

fn updates(ui: &mut egui::Ui, core: &mut Core) {
    use crate::update::State;
    let pal = core.pal;
    ui.label(egui::RichText::new(format!("Captura {}", env!("CARGO_PKG_VERSION"))).size(15.0));
    ui.add_space(8.0);
    sw_row(ui, core, &tr("Check for updates on start"), Some(&tr("Asks github.com which versions exist; nothing is sent about your photos")), "autoUpdate", true);
    sw_row(ui, core, &tr("Install beta versions"), Some(&tr("Include pre-releases: newer features, less tested")), "betaUpdates", false);
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        if ui::primary(ui, Some("refresh"), &tr("Check for updates"), core).clicked() { core.check_updates(true); }
        match core.update.clone() {
            State::Idle => {}
            State::Checking => { ui.label(egui::RichText::new(tr("Checking…")).color(pal.text2)); }
            State::UpToDate => { ui.label(egui::RichText::new(tr("You have the latest version")).color(pal.text2)); }
            State::Failed(e) => { ui.label(egui::RichText::new(format!("{}: {e}", tr("Could not check for updates."))).color(pal.text2)); }
            State::Available { tag, url } => {
                ui.label(egui::RichText::new(format!("{} {tag}", tr("Update available:"))).color(pal.text));
                if ui::plain(ui, Some("export"), &tr("Download"), core).clicked() { crate::update::open_page(&url); }
            }
        }
    });
}
