//! The host: an invisible root window that lives as long as the app, owns the tray icon,
//! global hotkeys and every real window (library, viewers, editors, overlays, pins) as a
//! child viewport. Closing every window leaves the app running in the tray.

use crate::core::{Cmd, Core, Msg, Purpose, DEFAULT_HOTKEYS};
use crate::i18n::{tr, trv};
use crate::{library_ui::LibraryUi, pin::Pin, region::{Region, RegionState}, shot::ShotEditor, tools, viewer::Viewer};
use captura_core::{capture, util, Library};
use eframe::egui;
use global_hotkey::{hotkey::HotKey, GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

pub const ICON_PNG: &[u8] = include_bytes!("../../../public/icon.png");

pub fn window_icon() -> Option<egui::IconData> {
    let img = image::load_from_memory(ICON_PNG).ok()?.to_rgba8();
    Some(egui::IconData { width: img.width(), height: img.height(), rgba: img.into_raw() })
}

pub struct Host {
    pub core: Core,
    rx: Receiver<Msg>,
    library: Option<LibraryUi>,
    viewers: Vec<Viewer>,
    editors: Vec<ShotEditor>,
    pins: Vec<Pin>,
    tools: tools::Tools,
    region: Option<Region>,
    tray: Option<TrayIcon>,
    hotkeys: Option<GlobalHotKeyManager>,
    registered: Vec<HotKey>,
    hotkey_modes: Arc<Mutex<HashMap<u32, String>>>,
    capturing: bool,
    /// While a capture is being prepared our own windows are not shown (so they stay out of the shot).
    suspended: bool,
    had_window: bool,
    last_region: Option<(i32, i32, [f32; 4])>,
    next_id: u64,
    data_dir: PathBuf,
    _guard: crate::ipc::Guard,
}

impl Host {
    pub fn new(cc: &eframe::CreationContext<'_>, data_dir: PathBuf, guard: crate::ipc::Guard, file: Option<String>, hidden: bool) -> Host {
        let ctx = cc.egui_ctx.clone();
        crate::theme::install_fonts(&ctx);
        let (tx, rx) = channel::<Msg>();
        let lib = Library::open(&data_dir);
        let mut core = Core::new(ctx.clone(), lib, tx.clone());
        core.gpu = cc.wgpu_render_state.clone().map(crate::gpu::Gpu::new);
        crate::i18n::set_language(core.s_str("language"));
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
        crate::ipc::listen(data_dir.clone(), crate::ipc::forward(tx.clone(), ctx.clone()));
        core.queue_missing_thumbs();
        if core.s_bool("autoUpdate", true) { core.check_updates(false); }

        // tray + hotkey events arrive on their own threads
        {
            let (t1, c1) = (tx.clone(), ctx.clone());
            MenuEvent::set_event_handler(Some(move |e: MenuEvent| { let _ = t1.send(Msg::TrayMenu(e.id.0)); c1.request_repaint(); }));
            let (t2, c2) = (tx.clone(), ctx.clone());
            TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
                if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e { let _ = t2.send(Msg::TrayClick); c2.request_repaint(); }
            }));
        }
        let modes: Arc<Mutex<HashMap<u32, String>>> = Arc::default();
        {
            let (t3, c3, m3) = (tx.clone(), ctx.clone(), modes.clone());
            GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
                if e.state == HotKeyState::Pressed {
                    if let Some(mode) = m3.lock().unwrap().get(&e.id).cloned() { let _ = t3.send(Msg::Hotkey(mode)); c3.request_repaint(); }
                }
            }));
        }
        let mut host = Host {
            core, rx, library: None, viewers: vec![], editors: vec![], pins: vec![], tools: tools::Tools::default(), region: None, tray: None,
            hotkeys: GlobalHotKeyManager::new().ok(), registered: vec![], hotkey_modes: modes, capturing: false, suspended: false, had_window: false,
            last_region: None, next_id: 1, data_dir, _guard: guard,
        };
        host.register_hotkeys();
        host.build_tray();
        match file {
            Some(f) => host.open_file(&f),
            None if !hidden => host.open_library(),
            None => {}
        }
        host
    }

    fn id(&mut self) -> u64 { self.next_id += 1; self.next_id }

    // ---------- windows ----------
    fn open_library(&mut self) {
        if self.library.is_none() {
            self.core.lib.scan_once();
            self.core.reload();
            self.library = Some(LibraryUi::new());
        } else if let Some(l) = &mut self.library { l.raise = true; }
    }

    fn open_file(&mut self, file: &str) {
        match self.core.lib.browse(Path::new(file)) {
            Some(b) => { let id = self.id(); self.viewers.push(Viewer::new(id, b.photos, b.index, true, b.folder, b.in_library)); }
            None => self.open_library(),
        }
    }

    fn open_editor(&mut self, photo_id: &str) {
        if let Some(p) = self.core.lib.get_photo(photo_id) { let id = self.id(); self.editors.push(ShotEditor::new(id, p)); }
    }

    // ---------- tray ----------
    fn build_tray(&mut self) {
        let hk = |m: &str| self.core.hotkey_label(m);
        let label = |text: &str, mode: &str| { let h = hk(mode); if h.is_empty() { text.to_string() } else { format!("{text}\t{h}") } };
        let item = |id: &str, text: String| MenuItem::with_id(id, text, true, None);
        let menu = Menu::new();
        let t = |k: &str| captura_core::i18n::t(match k { _ => Box::leak(k.to_string().into_boxed_str()) });
        let items: Vec<Box<dyn tray_icon::menu::IsMenuItem>> = vec![
            Box::new(item("cap-region", label(t("Capture region"), "region"))), Box::new(item("cap-window", label(t("Capture active window"), "window"))),
            Box::new(item("cap-screen", label(t("Capture full screen"), "screen"))), Box::new(item("cap-last", label(t("Repeat last region"), "last"))),
            Box::new(item("cap-delay", t("Capture region in 3 seconds").to_string())), Box::new(PredefinedMenuItem::separator()),
            Box::new(item("open", t("Open Captura").to_string())), Box::new(item("folder", t("Open screenshots folder").to_string())),
            Box::new(PredefinedMenuItem::separator()), Box::new(item("quit", t("Quit Captura").to_string())),
        ];
        for i in &items { let _ = menu.append(i.as_ref()); }
        match &self.tray {
            Some(tray) => tray.set_menu(Some(Box::new(menu))),
            None => {
                let icon = image::load_from_memory(ICON_PNG).ok().map(|i| i.to_rgba8())
                    .and_then(|i| tray_icon::Icon::from_rgba(i.as_raw().clone(), i.width(), i.height()).ok());
                let mut b = TrayIconBuilder::new().with_tooltip("Captura").with_menu(Box::new(menu)).with_menu_on_left_click(false);
                if let Some(i) = icon { b = b.with_icon(i); }
                self.tray = b.build().ok();
            }
        }
    }

    fn register_hotkeys(&mut self) {
        let Some(m) = &self.hotkeys else { return };
        for h in self.registered.drain(..) { let _ = m.unregister(h); }
        let mut modes = self.hotkey_modes.lock().unwrap();
        modes.clear();
        self.core.hotkey_status.clear();
        for (mode, def) in DEFAULT_HOTKEYS {
            let acc = self.core.settings.get("hotkeys").and_then(|h| h.get(mode)).and_then(|v| v.as_str()).unwrap_or(def).to_string();
            if acc.is_empty() { self.core.hotkey_status.insert(mode.into(), "off"); continue; }
            let ok = HotKey::from_str(&acc).ok().map(|hk| { let r = m.register(hk).is_ok(); if r { modes.insert(hk.id(), mode.to_string()); self.registered.push(hk); } r }).unwrap_or(false);
            self.core.hotkey_status.insert(mode.into(), if ok { "ok" } else { "taken" });
        }
    }

    fn unregister_hotkeys(&mut self) {
        if let Some(m) = &self.hotkeys { for h in self.registered.drain(..) { let _ = m.unregister(h); } }
        self.hotkey_modes.lock().unwrap().clear();
    }

    pub fn screenshot_base(core: &Core) -> PathBuf {
        match core.s_str("screenshotDir") {
            Some(d) => PathBuf::from(d),
            None => dirs_next::picture_dir().or_else(dirs_next::home_dir).unwrap_or_default().join("Captura").join("Screenshots"),
        }
    }

    // ---------- capture ----------
    fn start_capture(&mut self, mode: &'static str, delay: u64) {
        if self.capturing { return; }
        self.capturing = true;
        let from_app = self.core.ctx.input(|i| i.viewport().focused == Some(true)) || self.any_focus();
        if from_app { self.set_windows_visible(false); self.suspended = true; }
        let (tx, ctx) = (self.core.tx.clone(), self.core.ctx.clone());
        let last = self.last_region;
        std::thread::spawn(move || {
            if from_app { std::thread::sleep(Duration::from_millis(350)); }
            if delay > 0 { std::thread::sleep(Duration::from_secs(delay)); }
            let send = |m: Msg| { let _ = tx.send(m); ctx.request_repaint(); };
            let region = || send(Msg::Grabs(capture::grab_all(), capture::windows()));
            match mode {
                "region" => region(),
                "window" => match capture::active_window() { Some(i) => send(Msg::Captured(i)), None => send(Msg::CaptureFailed("no window".into())) },
                "screen" => match crate::platform::grab_under_cursor() { Some(g) => send(Msg::Captured(g.image)), None => send(Msg::CaptureFailed("no screen".into())) },
                _ => match last.and_then(|(mx, my, r)| {
                    let g = capture::grab_at(mx + 1, my + 1)?;
                    let k = g.pixel_ratio() as f32;
                    capture::crop(&g.image, (r[0] * k) as i64, (r[1] * k) as i64, (r[2] * k) as i64, (r[3] * k) as i64)
                }) { Some(i) => send(Msg::Captured(i)), None => region() },
            }
        });
    }

    fn any_focus(&self) -> bool {
        let ctx = &self.core.ctx;
        ctx.input(|i| i.raw.viewports.values().any(|v| v.focused == Some(true)))
    }

    /// Hide or show our own windows (they must stay out of the screenshot but keep their size and place).
    fn set_windows_visible(&self, vis: bool) {
        let c = &self.core.ctx;
        let send = |id: egui::ViewportId| c.send_viewport_cmd_to(id, egui::ViewportCommand::Visible(vis));
        if self.library.is_some() { send(egui::ViewportId::from_hash_of("library")); }
        for v in &self.viewers { send(egui::ViewportId::from_hash_of(("viewer", v.id))); }
        for e in &self.editors { send(egui::ViewportId::from_hash_of(("shot", e.id()))); }
    }

    fn resume_windows(&mut self) { if self.suspended { self.suspended = false; self.set_windows_visible(true); } }

    fn finish_capture_state(&mut self) { self.capturing = false; self.resume_windows(); self.core.ctx.request_repaint(); }

    /// ShareX-style after-capture tasks: save, copy, open the editor.
    fn after_capture(&mut self, img: image::RgbaImage) {
        self.resume_windows();
        let (keep, copy, editor, notify) = self.core.after_capture();
        let base = Self::screenshot_base(&self.core);
        let (lib, tx, ctx) = (self.core.lib.clone(), self.core.tx.clone(), self.core.ctx.clone());
        std::thread::spawn(move || {
            let done = |m: Msg| { let _ = tx.send(m); let _ = tx.send(Msg::CaptureEnded); ctx.request_repaint(); };
            let now = chrono::Local::now();
            let dir = base.join(now.format("%Y-%m").to_string());
            if std::fs::create_dir_all(&dir).is_err() { return done(Msg::CaptureFailed("cannot create the screenshots folder".into())); }
            let file = util::unique_file(&dir, &now.format("Captura_%Y-%m-%d_%H-%M-%S").to_string(), ".png");
            if copy { crate::clip::copy_image(&img); }
            if std::fs::write(&file, capture::encode_png(&img)).is_err() { return done(Msg::CaptureFailed("cannot write the file".into())); }
            let photo = lib.add_capture(&file, &base);
            let name = file.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
            if notify { crate::clip::notify(&captura_core::i18n::t("Screenshot captured").to_string(), &format!("{name}{}", if copy { format!(" · {}", captura_core::i18n::t("copied to clipboard")) } else { String::new() })); }
            let id = photo.map(|p| p.id);
            let _ = tx.send(Msg::LibraryChanged);
            if editor { done(Msg::ShotSaved(id)); } else {
                if !keep { std::thread::sleep(Duration::from_millis(1500)); let _ = std::fs::remove_file(&file); let _ = tx.send(Msg::LibraryChanged); }
                done(Msg::ShotSaved(None));
            }
        });
    }

    // ---------- message / command handling ----------
    fn handle_msgs(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::TrayMenu(id) => match id.as_str() {
                    "cap-region" => self.start_capture("region", 0), "cap-window" => self.start_capture("window", 0),
                    "cap-screen" => self.start_capture("screen", 0), "cap-last" => self.start_capture("last", 0),
                    "cap-delay" => self.start_capture("region", 3), "open" => self.open_library(),
                    "folder" => util::open_folder(&Self::screenshot_base(&self.core)),
                    "quit" => { self.core.lib.flush(); std::process::exit(0); }
                    _ => {}
                },
                Msg::TrayClick => self.open_library(),
                Msg::Hotkey(mode) => self.start_capture(match mode.as_str() { "region" => "region", "window" => "window", "screen" => "screen", _ => "last" }, 0),
                Msg::Ipc(f) => match f { Some(f) => self.open_file(&f), None => self.open_library() },
                Msg::Grabs(grabs, wins) => {
                    if grabs.is_empty() { self.finish_capture_state(); } else { let id = self.id(); let last = self.last_region; self.region = Some(Region::new(id, grabs, wins, last)); }
                }
                Msg::Captured(img) => self.after_capture(img),
                Msg::CaptureFailed(why) => { self.finish_capture_state(); self.core.toast(format!("{}\n{why}", captura_core::i18n::t("The screenshot could not be taken."))); }
                Msg::CaptureEnded => self.finish_capture_state(),
                Msg::ShotSaved(id) => { self.core.reload(); if let Some(id) = id { self.open_editor(&id); } }
                Msg::LibraryChanged => { self.core.reload(); self.core.queue_missing_thumbs(); }
                Msg::FolderPicked(p, path) => self.core.picked.push((p, path)),
                Msg::Toast(t) => self.core.toast(t),
                Msg::Update(st, manual) => {
                    if let crate::update::State::Available { tag, url } = &st {
                        let url = url.clone();
                        self.core.toast_action(format!("{} {tag}", captura_core::i18n::t("Update available:")), Some((captura_core::i18n::t("Download").to_string(), Box::new(move |_| crate::update::open_page(&url)))));
                    } else if manual { if let crate::update::State::Failed(e) = &st { self.core.toast(format!("{}\n{e}", captura_core::i18n::t("Could not check for updates."))); } }
                    self.core.update = st;
                }
            }
        }
    }

    fn handle_cmds(&mut self) {
        let cmds: Vec<Cmd> = self.core.cmds.drain(..).collect();
        for c in cmds {
            match c {
                Cmd::OpenViewer { list, index, edit, standalone, folder, in_library } => {
                    let id = self.id();
                    let mut v = Viewer::new(id, list, index, standalone, folder, in_library);
                    v.want_edit = edit;
                    self.viewers.push(v);
                }
                Cmd::OpenLibrary => self.open_library(),
                Cmd::Capture { mode, delay } => self.start_capture(mode, delay),
                Cmd::OpenShotEditor(id) => self.open_editor(&id),
                Cmd::Slideshow { list, index } => { let id = self.id(); self.tools.slideshow(id, list, index); }
                Cmd::Export { photos, name } => { let id = self.id(); self.tools.export(id, photos, name); }
                Cmd::Collage(photos) => { let id = self.id(); self.tools.collage(id, photos); }
                Cmd::PickFolder(purpose) => {
                    let (tx, ctx) = (self.core.tx.clone(), self.core.ctx.clone());
                    let title = tr("Choose a folder");
                    std::thread::spawn(move || {
                        let p = rfd::FileDialog::new().set_title(title).pick_folder();
                        let _ = tx.send(Msg::FolderPicked(purpose, p));
                        ctx.request_repaint();
                    });
                }
                Cmd::HotkeysOff => self.unregister_hotkeys(),
                Cmd::ReapplyHotkeys => { self.register_hotkeys(); self.build_tray(); }
                Cmd::SetLanguage => self.build_tray(),
                Cmd::SetAutostart(on) => crate::clip::set_autostart(on),
                Cmd::Quit => { self.core.lib.flush(); std::process::exit(0); }
            }
        }
    }
}

impl eframe::App for Host {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.core.tick();
        self.handle_msgs();
        {
            if let Some(l) = &mut self.library {
                if !l.show(ctx, &mut self.core) { self.library = None; }
            }
            let core = &mut self.core;
            self.viewers.retain_mut(|v| v.show(ctx, core));
            self.editors.retain_mut(|e| e.show(ctx, core));
            self.pins.retain_mut(|p| p.show(ctx, core));
            self.tools.show(ctx, core);
        }
        if let Some(r) = &mut self.region {
            match r.show(ctx, &mut self.core) {
                RegionState::Running => {}
                RegionState::Cancelled => { self.region = None; self.finish_capture_state(); }
                RegionState::Selected { monitor, rect, img } => {
                    self.last_region = Some((monitor.0, monitor.1, rect));
                    self.region = None;
                    self.after_capture(img);
                }
            }
        }
        // pins requested by editors
        for img in crate::pin::take_requests() { let id = self.id(); self.pins.push(Pin::new(id, img)); }
        self.handle_cmds();
        // without the tray the app ends with its last window
        let any = self.library.is_some() || !self.viewers.is_empty() || !self.editors.is_empty() || !self.pins.is_empty() || self.region.is_some() || self.capturing;
        if any { self.had_window = true; } else if self.had_window && !self.core.s_bool("trayOnClose", true) { self.core.lib.flush(); std::process::exit(0); }
        
        if self.library.is_none() && self.viewers.is_empty() && self.editors.is_empty() { ctx.request_repaint_after(Duration::from_secs(1)); }
        let _ = trv;
    }
}
