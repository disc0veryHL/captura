use crate::core::Core;
use captura_core::Photo;
use eframe::egui;
pub struct ShotEditor { id: u64, p: Photo }
impl ShotEditor {
    pub fn new(id: u64, p: Photo) -> ShotEditor { ShotEditor { id, p } }
    pub fn show(&mut self, _ctx: &egui::Context, _core: &mut Core) -> bool { let _ = (&self.id, &self.p); false }
}
