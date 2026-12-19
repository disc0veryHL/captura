use crate::core::Core;
use captura_core::capture::{Grab, WinRect};
use eframe::egui;
pub enum RegionState { Running, Cancelled, Selected { monitor: (i32, i32), rect: [f32; 4], img: image::RgbaImage } }
pub struct Region { id: u64 }
impl Region {
    pub fn new(id: u64, _g: Vec<Grab>, _w: Vec<WinRect>, _last: Option<(i32, i32, [f32; 4])>) -> Region { Region { id } }
    pub fn show(&mut self, _ctx: &egui::Context, _core: &mut Core) -> RegionState { let _ = self.id; RegionState::Cancelled }
}
