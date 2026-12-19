use crate::core::Core;
use captura_core::Photo;
use eframe::egui;
#[derive(Default)]
pub struct Tools {}
impl Tools {
    pub fn slideshow(&mut self, _id: u64, _l: Vec<Photo>, _i: usize) {}
    pub fn export(&mut self, _id: u64, _p: Vec<Photo>, _n: String) {}
    pub fn collage(&mut self, _id: u64, _p: Vec<Photo>) {}
    pub fn show(&mut self, _ctx: &egui::Context, _core: &mut Core) {}
}
