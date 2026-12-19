//! Pinned screenshots: small borderless always-on-top windows.
use crate::core::Core;
use eframe::egui;
use image::RgbaImage;
use std::sync::Mutex;

static REQUESTS: Mutex<Vec<RgbaImage>> = Mutex::new(Vec::new());
pub fn request(img: RgbaImage) { REQUESTS.lock().unwrap().push(img); }
pub fn take_requests() -> Vec<RgbaImage> { std::mem::take(&mut *REQUESTS.lock().unwrap()) }

pub struct Pin { pub id: u64 }
impl Pin {
    pub fn new(id: u64, _img: RgbaImage) -> Pin { Pin { id } }
    pub fn show(&mut self, _ctx: &egui::Context, _core: &mut Core) -> bool { false }
}
