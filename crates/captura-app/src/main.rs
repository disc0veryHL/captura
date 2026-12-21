// Captura: native photo library, Picasa-style viewer and screenshot tool (egui + wgpu).
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod annot;
mod app;
mod clip;
mod core;
mod gpu;
mod icon_data;
mod icons;
mod imgs;
mod ipc;
mod i18n;
mod key_data;
mod keys;
mod library_ui;
mod map;
mod settings_ui;
mod views;
mod pin;
mod platform;
mod region;
mod shot;
mod theme;
mod tools;
mod ui;
mod update;
mod viewer;

use eframe::egui;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let hidden = args.iter().any(|a| a == "--hidden");
    let file = args.iter().filter(|a| !a.starts_with('-')).map(std::path::PathBuf::from)
        .find(|p| captura_core::util::is_image(p) && p.exists()).map(|p| p.to_string_lossy().to_string());
    let data_dir = captura_core::util::default_data_dir();
    let _ = std::fs::create_dir_all(&data_dir);
    let guard = match ipc::acquire(&data_dir) {
        Ok(g) => g,
        Err(()) => { ipc::send(&data_dir, file.as_deref()); return; }
    };
    // the root window is invisible: it only hosts the tray, hotkeys and the real windows
    // eframe shows the root after its first paint, so it is also borderless, transparent and parked off-screen
    let viewport = egui::ViewportBuilder::default().with_visible(false).with_inner_size([1.0, 1.0]).with_position([-32000.0, -32000.0])
        .with_decorations(false).with_transparent(true).with_taskbar(false).with_active(false).with_title("Captura");
    let options = eframe::NativeOptions { viewport, renderer: eframe::Renderer::Wgpu, ..Default::default() };
    let mut slot = Some((guard, file));
    eframe::run_native("Captura", options, Box::new(move |cc| {
        let (guard, file) = slot.take().unwrap();
        Ok(Box::new(app::Host::new(cc, data_dir.clone(), guard, file, hidden)))
    })).expect("cannot start Captura");
}
