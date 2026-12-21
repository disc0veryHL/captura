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

fn row(ui: &mut egui::Ui, pal: crate::theme::Palette, title: &str, sub: Option<&str>, add: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 260.0);
            ui.label(egui::RichText::new(title).size(14.0));
            if let Some(s) = sub { ui.label(egui::RichText::new(s).size(12.0).color(pal.text3)); }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add);
    });
    ui.add_space(6.0);
    ui.separator();
    ui.add_space(4.0);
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
    let sections: [(&'static str, &str, String); 6] = [("appearance", "palette", tr("Appearance")), ("viewer", "photos", tr("Viewer")), ("library", "folder", tr("Library")), ("capture", "camera", tr("Screenshots")), ("keys", "keyboard", tr("Shortcuts")), ("updates", "refresh", tr("Updates"))];
    let mut sec = *section;
    let open = ui::modal(ctx, core.pal, &tr("Settings"), 860.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(170.0);
                for (id, ic, label) in &sections {
                    let on = sec == *id;
                    let (rect, resp) = ui.allocate_exact_size(Vec2::new(170.0, 34.0), Sense::click());
                    if on { ui.painter().rect_filled(rect, 8, core.pal.accent.linear_multiply(0.16)); } else if resp.hovered() { ui.painter().rect_filled(rect, 8, core.pal.hover()); }
                    icons::paint(ui.painter(), Rect::from_min_size(rect.min + Vec2::new(10.0, 8.0), Vec2::splat(18.0)), ic, if on { core.pal.text } else { core.pal.text2 });
                    ui.painter().text(rect.min + Vec2::new(36.0, 17.0), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(14.0), if on { core.pal.text } else { core.pal.text2 });
                    if resp.clicked() { sec = id; st.recording = None; }
                }
            });
            ui.separator();
            ui.vertical(|ui| {
                ui.set_width(640.0);
                egui::ScrollArea::vertical().max_height(560.0).auto_shrink([false, true]).show(ui, |ui| match sec {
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
    row(ui, core.pal, &tr("Language"), None, |ui| {
        egui::ComboBox::from_id_salt("lang").selected_text(LANGS.iter().find(|l| l.0 == lang).map(|l| if l.0 == "auto" { tr(l.1) } else { l.1.to_string() }).unwrap_or_default()).width(200.0).show_ui(ui, |ui| {
            for (code, name) in LANGS { ui.selectable_value(&mut lang, code.to_string(), if code == "auto" { tr(name) } else { name.to_string() }); }
        });
    });
    if Some(lang.as_str()) != core.s_str("language").or(Some("auto")) { core.set_setting("language", if lang == "auto" { Value::Null } else { json!(lang) }); }
    let theme_now = core.s_str("theme").unwrap_or("dark").to_string();
    let items = [("dark".to_string(), tr("Dark")), ("light".to_string(), tr("Light")), ("system".to_string(), tr("System"))];
    let mut pick = None;
    row(ui, core.pal, &tr("Theme"), None, |ui| {
        let cur = items.iter().position(|i| i.0 == theme_now).unwrap_or(0);
        let list: Vec<(usize, String)> = items.iter().enumerate().map(|(i, x)| (i, x.1.clone())).collect();
        pick = ui::seg(ui, cur, &list, pal.accent).map(|i| items[i].0.clone());
    });
    if let Some(t) = pick { core.set_setting("theme", json!(t)); }
    let cur_acc = core.s_str("accent").map(|s| s.to_lowercase());
    row(ui, core.pal, &tr("Accent color"), None, |ui| {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            let mut set: Option<Option<String>> = None;
            for a in theme::ACCENTS.iter() {
                let (rect, resp) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                ui.painter().circle_filled(rect.center(), 10.0, theme::hex(a).unwrap_or(Color32::GRAY));
                if cur_acc.as_deref() == Some(a) { ui.painter().circle_stroke(rect.center(), 12.0, Stroke::new(2.0, pal.text)); }
                if resp.clicked() { set = Some(Some(a.to_string())); }
            }
            let r = ui.add(egui::TextEdit::singleline(&mut st.custom_accent).desired_width(80.0).hint_text("#rrggbb"));
            if r.lost_focus() && theme::hex(&st.custom_accent).is_some() { set = Some(Some(st.custom_accent.clone())); }
            if ui::plain(ui, None, &tr("Default"), core).clicked() { set = Some(None); }
            if let Some(s) = set { core.set_setting("accent", s.map(|s| json!(s)).unwrap_or(Value::Null)); }
        });
    });
    let shape = core.s_str("thumbShape").unwrap_or("justified").to_string();
    let shapes = [("justified", tr("Justified")), ("square", tr("Square")), ("rounded", tr("Rounded")), ("squircle", tr("Squircle")), ("bevel", tr("Bevel")), ("custom", tr("Custom"))];
    row(ui, core.pal, &tr("Thumbnail shape"), None, |ui| {
        egui::ComboBox::from_id_salt("shape").selected_text(shapes.iter().find(|s| s.0 == shape).map(|s| s.1.clone()).unwrap_or_default()).width(200.0).show_ui(ui, |ui| {
            for (id, label) in &shapes { if ui.selectable_label(shape == *id, label).clicked() { core.set_setting("thumbShape", json!(id)); } }
        });
    });
    if shape == "custom" {
        let mut r = core.s_f64("thumbRadius", 18.0) as f32;
        row(ui, core.pal, &tr("Corner radius"), None, |ui| { if ui.add(egui::Slider::new(&mut r, 0.0..=50.0).suffix("%")).changed() { core.set_setting("thumbRadius", json!(r)); } });
    }
    let mut z = core.s_f64("thumbSize", 200.0) as f32;
    row(ui, core.pal, &tr("Thumbnail size"), None, |ui| { if ui.add(egui::Slider::new(&mut z, 120.0..=360.0).step_by(10.0)).drag_stopped() { core.set_setting("thumbSize", json!(z)); } });
    let gap = core.s_str("gridGap").unwrap_or("comfortable").to_string();
    let gaps = [("compact", tr("Compact")), ("comfortable", tr("Comfortable")), ("spacious", tr("Spacious"))];
    let mut pick = None;
    row(ui, core.pal, &tr("Spacing"), None, |ui| {
        let list: Vec<(usize, String)> = gaps.iter().enumerate().map(|(i, g)| (i, g.1.clone())).collect();
        pick = ui::seg(ui, gaps.iter().position(|g| g.0 == gap).unwrap_or(1), &list, pal.accent).map(|i| gaps[i].0);
    });
    if let Some(g) = pick { core.set_setting("gridGap", json!(g)); }
    sw_row(ui, core, &tr("Show badges on thumbnails"), Some(&tr("Edited and album markers")), "showBadges", true);
    if ui::plain(ui, Some("undo"), &tr("Reset appearance"), core).clicked() {
        for k in ["theme", "accent", "thumbShape", "thumbRadius", "gridGap", "showBadges", "thumbSize"] { core.set_setting(k, Value::Null); }
    }
}

fn viewer(ui: &mut egui::Ui, core: &mut Core) {
    let pal = core.pal;
    sw_row(ui, core, &tr("Open photos in full screen"), Some(&tr("Click the empty area or the window button to switch to window mode")), "viewerFullscreen", true);
    let wz = core.s_bool("wheelZoom", true);
    let mut pick = None;
    row(ui, core.pal, &tr("Mouse wheel"), Some(&tr("The other action works while holding Ctrl")), |ui| {
        pick = ui::seg(ui, wz, &[(true, tr("Zooms")), (false, tr("Changes photo"))], pal.accent);
    });
    if let Some(v) = pick { core.set_setting("wheelZoom", json!(v)); }
    let fs = core.s_str("filmstrip").unwrap_or("3d").to_string();
    let mut pick = None;
    row(ui, core.pal, &tr("Filmstrip"), None, |ui| { pick = ui::seg(ui, fs == "3d", &[(true, "3D".to_string()), (false, tr("Flat"))], pal.accent); });
    if let Some(v) = pick { core.set_setting("filmstrip", json!(if v { "3d" } else { "flat" })); }
    let mut o = core.s_f64("viewerOpacity", 100.0) as f32;
    row(ui, core.pal, &tr("Backdrop darkness"), None, |ui| { if ui.add(egui::Slider::new(&mut o, 50.0..=100.0).suffix("%")).drag_stopped() { core.set_setting("viewerOpacity", json!(o)); } });
    sw_row(ui, core, &tr("Auto-hide action bar"), Some(&tr("Hide controls when the mouse is still")), "autoHideBar", true);
    let secs = core.s_f64("slideSeconds", 5.0) as u32;
    let mut pick = None;
    row(ui, core.pal, &tr("Slideshow speed"), None, |ui| {
        let list: Vec<(u32, String)> = [3u32, 5, 8, 12].iter().map(|s| (*s, format!("{s} s"))).collect();
        pick = ui::seg(ui, secs, &list, pal.accent);
    });
    if let Some(v) = pick { core.set_setting("slideSeconds", json!(v)); }
}

fn library(ui: &mut egui::Ui, core: &mut Core) {
    let mut dir = core.s_str("exportDir").unwrap_or("").to_string();
    row(ui, core.pal, &tr("Export folder"), Some(&tr("Where exports and collages are saved")), |ui| {
        if ui::plain(ui, None, &tr("Browse…"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::ExportDir)); }
        if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(220.0)).lost_focus() { core.set_setting("exportDir", json!(dir.clone())); }
    });
    let folders = if core.folders.is_empty() { tr("None") } else { core.folders.join("\n") };
    row(ui, core.pal, &tr("Watched folders"), Some(&folders), |ui| {
        if ui::plain(ui, Some("refresh"), &tr("Rescan"), core).clicked() { core.lib.rescan(); }
        if ui::plain(ui, Some("plus"), &tr("Add folder"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::AddFolder)); }
    });
    row(ui, core.pal, &tr("Your originals"), Some(&tr("Captura never changes your photo files. Edits, stars and albums are stored in Captura’s own library.")), |_| {});
}

fn capture(ui: &mut egui::Ui, core: &mut Core, st: &mut SettingsState) {
    let mut dir = core.s_str("screenshotDir").unwrap_or("").to_string();
    row(ui, core.pal, &tr("Save folder"), Some(&tr("Screenshots are saved here in monthly folders and appear under Screenshots")), |ui| {
        if ui::plain(ui, None, &tr("Browse…"), core).clicked() { core.cmds.push(Cmd::PickFolder(Purpose::ScreenshotDir)); }
        if ui.add(egui::TextEdit::singleline(&mut dir).desired_width(220.0).hint_text("Pictures\\Captura\\Screenshots")).lost_focus() {
            core.set_setting("screenshotDir", if dir.trim().is_empty() { Value::Null } else { json!(dir.trim()) });
        }
    });
    let after = core.after_capture();
    let mut vals = [after.0, after.1, after.2, after.3];
    let defs = [("save", tr("Keep the file"), tr("Off: clipboard only (when the editor is off too)")), ("copy", tr("Copy to clipboard"), tr("After every capture")), ("editor", tr("Open in editor"), tr("Annotate, blur and crop right after capturing")), ("notify", tr("Show notification"), tr("Click it to open the editor"))];
    let acc = core.pal.accent;
    let mut changed = false;
    for (i, (_, title, sub)) in defs.iter().enumerate() { let mut v = vals[i]; row(ui, core.pal, title, Some(sub), |ui| { if ui::switch(ui, &mut v, acc).changed() { changed = true; } }); vals[i] = v; }
    if changed { core.set_setting("afterCapture", json!({ "save": vals[0], "copy": vals[1], "editor": vals[2], "notify": vals[3] })); }
    ui.add_space(8.0);
    ui::section_label(ui, &tr("Hotkeys — type the keys, e.g. Control+Shift+S; clear to turn off"), core);
    ui.add_space(6.0);
    let names = [("region", tr("Capture region")), ("window", tr("Capture active window")), ("screen", tr("Capture full screen")), ("last", tr("Repeat last region"))];
    for (mode, name) in names {
        let def = DEFAULT_HOTKEYS.iter().find(|d| d.0 == mode).map(|d| d.1).unwrap_or("");
        let cur = core.settings.get("hotkeys").and_then(|h| h.get(mode)).and_then(|v| v.as_str()).unwrap_or(def).to_string();
        let text = st.hk_text.entry(mode.to_string()).or_insert_with(|| cur.clone());
        let status = core.hotkey_status.get(mode).copied().unwrap_or("off");
        let mut commit: Option<String> = None;
        row(ui, core.pal, &name, None, |ui| {
            if ui::plain(ui, None, &tr("Default"), core).clicked() { commit = Some(def.to_string()); }
            let r = ui.add(egui::TextEdit::singleline(text).desired_width(180.0).horizontal_align(egui::Align::Center));
            if r.lost_focus() && *text != cur { commit = Some(text.trim().to_string()); }
            let (label, col) = match status { "ok" => ("active", core.pal.accent), "taken" => ("in use by another app", core.pal.danger), _ => ("off", core.pal.text3) };
            ui.label(egui::RichText::new(label).size(12.0).color(col));
        });
        if let Some(c) = commit {
            st.hk_text.insert(mode.to_string(), c.clone());
            let mut map = core.settings.get("hotkeys").and_then(|h| h.as_object().cloned()).unwrap_or_default();
            map.insert(mode.to_string(), json!(c));
            core.set_setting("hotkeys", Value::Object(map));
        }
    }
    ui.label(egui::RichText::new(tr("If Print Screen does nothing: Windows Settings → Accessibility → Keyboard → turn off “Use the Print screen key to open screen capture”.")).size(12.0).color(core.pal.text3));
    ui.add_space(8.0);
    sw_row(ui, core, &tr("Keep running in the tray"), Some(&tr("Hotkeys keep working after the window is closed")), "trayOnClose", true);
    let mut auto = crate::clip::autostart_enabled();
    row(ui, core.pal, &tr("Start with Windows"), Some(&tr("Starts quietly in the tray")), |ui| {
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
