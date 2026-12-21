//! State shared by every window: the library, caches, settings, theme and a command queue
//! the windows use to ask the host for things (open a viewer, start a capture, …).

use crate::imgs::{Imgs, ThumbQueue};
use crate::keys::Keymap;
use crate::theme::{self, Palette};
use captura_core::{Album, Extra, Library, Photo, PhotoPatch, ScanStatus};
use eframe::egui::{self, Color32};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Requests from windows to the host (processed after the frame).
pub enum Cmd {
    OpenViewer { list: Vec<Photo>, index: usize, edit: bool, standalone: bool, folder: String, in_library: bool },
    OpenLibrary,
    Capture { mode: &'static str, delay: u64 },
    OpenShotEditor(String),
    Slideshow { list: Vec<Photo>, index: usize },
    Export { photos: Vec<Photo>, name: String },
    Collage(Vec<Photo>),
    PickFolder(Purpose),
    ReapplyHotkeys,
    HotkeysOff,
    SetLanguage,
    SetAutostart(bool),
    Quit,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose { AddFolder, ExportDir, ScreenshotDir, ExportTo }

/// Results coming back from background threads, trays, hotkeys and other processes.
pub enum Msg {
    TrayMenu(String),
    TrayClick,
    Hotkey(String),
    Ipc(Option<String>),
    Grabs(Vec<captura_core::capture::Grab>, Vec<captura_core::capture::WinRect>),
    Captured(image::RgbaImage),
    CaptureFailed(String),
    CaptureEnded,
    ShotSaved(Option<String>),
    LibraryChanged,
    FolderPicked(Purpose, Option<std::path::PathBuf>),
    Toast(String),
    Update(crate::update::State, bool),
}

pub struct Toast { pub text: String, pub action: Option<(String, Box<dyn Fn(&mut Core)>)>, pub until: Instant }

pub struct Core {
    pub ctx: egui::Context,
    pub lib: Arc<Library>,
    pub imgs: Imgs,
    pub thumbq: ThumbQueue,
    pub pal: Palette,
    pub settings: Extra,
    pub keymap: Keymap,
    pub photos: Vec<Photo>,
    pub albums: Vec<Album>,
    pub folders: Vec<String>,
    pub scan: ScanStatus,
    pub by_id: HashMap<String, usize>,
    pub toasts: Vec<Toast>,
    pub edit_clipboard: Option<Value>,
    pub cmds: Vec<Cmd>,
    pub tx: Sender<Msg>,
    pub hotkey_status: HashMap<String, &'static str>,
    pub picked: Vec<(Purpose, Option<std::path::PathBuf>)>,
    pub last_scan_version: u64,
    /// Bumped whenever `photos` changes, so views can cache their filtered lists.
    pub gen: u64,
    /// GPU photo-preview pipeline; `None` when the backend is not wgpu or setup failed.
    pub gpu: Option<crate::gpu::Gpu>,
    pub update: crate::update::State,
    regenerated: std::collections::HashSet<String>,
}

pub const DEFAULT_HOTKEYS: [(&str, &str); 4] = [("region", "Control+PrintScreen"), ("screen", "PrintScreen"), ("window", "Alt+PrintScreen"), ("last", "Control+Shift+PrintScreen")];

impl Core {
    pub fn new(ctx: egui::Context, lib: Arc<Library>, tx: Sender<Msg>) -> Core {
        let thumbq = ThumbQueue::new(lib.clone(), ctx.clone());
        let imgs = Imgs::new(lib.clone(), ctx.clone());
        let mut c = Core {
            ctx, lib, imgs, thumbq, pal: Palette::new(true, None), settings: Extra::new(), keymap: Keymap::default(), photos: vec![], albums: vec![],
            folders: vec![], scan: ScanStatus::default(), by_id: HashMap::new(), toasts: vec![], edit_clipboard: None, cmds: vec![], tx,
            hotkey_status: HashMap::new(), picked: vec![], last_scan_version: 0, gen: 0, gpu: None, update: crate::update::State::Idle, regenerated: Default::default(),
        };
        c.reload();
        c.refresh_palette();
        c
    }

    /// Re-read the library into the UI caches.
    pub fn reload(&mut self) {
        let s = self.lib.snapshot();
        self.settings = s.settings;
        self.keymap = Keymap(self.settings.get("keymap").and_then(|v| v.as_object()).cloned().unwrap_or_default());
        self.photos = s.photos;
        self.albums = s.albums;
        self.folders = s.folders;
        self.scan = s.scan;
        self.by_id = self.photos.iter().enumerate().map(|(i, p)| (p.id.clone(), i)).collect();
        self.gen += 1;
    }

    pub fn photo(&self, id: &str) -> Option<&Photo> { self.by_id.get(id).map(|i| &self.photos[*i]) }

    /// Queue thumbnails for everything that has none (visible ones are bumped by the grid).
    pub fn queue_missing_thumbs(&mut self) {
        let ids = self.lib.pending_thumbs();
        self.thumbq.enqueue_all(ids);
    }

    /// Per-frame housekeeping: finished thumbnails, scan progress, expired toasts.
    pub fn tick(&mut self) {
        self.imgs.poll();
        for id in self.imgs.take_bad() { if self.regenerated.insert(id.clone()) { self.thumbq.enqueue(&id, true); } }
        let done = self.thumbq.take_finished();
        for id in done {
            self.imgs.forget_thumb(&id);
            if let (Some(p), Some(i)) = (self.lib.get_photo(&id), self.by_id.get(&id).copied()) { self.photos[i] = p; self.gen += 1; }
        }
        let sc = self.lib.scan_status();
        if sc.running { self.ctx.request_repaint_after(Duration::from_millis(250)); }
        if sc.version != self.last_scan_version && !sc.running {
            self.last_scan_version = sc.version;
            self.reload();
            self.queue_missing_thumbs();
        }
        self.scan = sc;
        self.toasts.retain(|t| t.until > Instant::now());
        if !self.toasts.is_empty() { self.ctx.request_repaint_after(Duration::from_millis(200)); }
    }

    // ---------- settings ----------
    pub fn s_str(&self, k: &str) -> Option<&str> { self.settings.get(k).and_then(|v| v.as_str()).filter(|s| !s.is_empty()) }
    pub fn s_bool(&self, k: &str, def: bool) -> bool { self.settings.get(k).and_then(|v| v.as_bool()).unwrap_or(def) }
    pub fn s_f64(&self, k: &str, def: f64) -> f64 { self.settings.get(k).and_then(|v| v.as_f64()).unwrap_or(def) }

    pub fn set_setting(&mut self, k: &str, v: Value) {
        let mut patch = Extra::new();
        patch.insert(k.to_string(), v);
        self.settings = self.lib.patch_settings(&patch);
        match k {
            "theme" | "accent" => self.refresh_palette(),
            "keymap" => self.keymap = Keymap(self.settings.get("keymap").and_then(|v| v.as_object()).cloned().unwrap_or_default()),
            "language" => { crate::i18n::set_language(self.s_str("language")); self.cmds.push(Cmd::SetLanguage); }
            "hotkeys" => self.cmds.push(Cmd::ReapplyHotkeys),
            _ => {}
        }
    }

    pub fn refresh_palette(&mut self) {
        let dark = match self.s_str("theme").unwrap_or("dark") {
            "light" => false,
            "system" => self.ctx.system_theme().map(|t| t == egui::Theme::Dark).unwrap_or(true),
            _ => true,
        };
        self.pal = Palette::new(dark, self.s_str("accent").and_then(theme::hex));
        theme::apply(&self.ctx, &self.pal);
    }

    pub fn accent(&self) -> Color32 { self.pal.accent }

    /// "Control+PrintScreen" for display: "Ctrl + PrtSc".
    /// 0.5..1; early native builds stored a percentage, the web version a fraction.
    pub fn viewer_opacity(&self) -> f32 { let o = self.s_f64("viewerOpacity", 0.92); (if o > 1.0 { o / 100.0 } else { o }).clamp(0.0, 1.0) as f32 }

    pub fn hotkey_label(&self, mode: &str) -> String {
        let def = DEFAULT_HOTKEYS.iter().find(|d| d.0 == mode).map(|d| d.1).unwrap_or("");
        let hk = self.settings.get("hotkeys").and_then(|h| h.get(mode)).and_then(|v| v.as_str()).unwrap_or(def);
        hk.replace("Control", "Ctrl").replace("PrintScreen", "PrtSc").replace('+', " + ")
    }

    pub fn after_capture(&self) -> (bool, bool, bool, bool) {
        let g = |k: &str| self.settings.get("afterCapture").and_then(|a| a.get(k)).and_then(|v| v.as_bool()).unwrap_or(true);
        (g("save"), g("copy"), g("editor"), g("notify"))
    }

    // ---------- library actions ----------
    pub fn patch(&mut self, ids: &[String], patch: PhotoPatch) {
        let out = self.lib.patch_photos(ids, &patch);
        for p in out {
            if let Some(i) = self.by_id.get(&p.id).copied() { self.photos[i] = p.clone(); self.gen += 1; }
            if patch.edits.is_some() { self.thumbq.enqueue(&p.id, true); }
        }
    }

    /// Ask GitHub for newer releases in the background; `manual` also reports "up to date" and errors.
    pub fn check_updates(&mut self, manual: bool) {
        if self.update == crate::update::State::Checking { return; }
        self.update = crate::update::State::Checking;
        let (tx, ctx, beta) = (self.tx.clone(), self.ctx.clone(), self.s_bool("betaUpdates", false));
        std::thread::spawn(move || { let _ = tx.send(Msg::Update(crate::update::check(beta), manual)); ctx.request_repaint(); });
    }

    pub fn toast(&mut self, text: impl Into<String>) { self.toast_action(text, None); }
    pub fn toast_action(&mut self, text: impl Into<String>, action: Option<(String, Box<dyn Fn(&mut Core)>)>) {
        let secs = if action.is_some() { 7 } else { 3 };
        self.toasts.push(Toast { text: text.into(), action, until: Instant::now() + Duration::from_secs(secs) });
        self.ctx.request_repaint();
    }

    pub fn scan_json(&self) -> Value { json!({ "running": self.scan.running, "done": self.scan.done }) }
}
