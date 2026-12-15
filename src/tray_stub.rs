use crate::data::Frame;

#[allow(dead_code)]
pub enum TrayAction {
    Show,
    Quit,
}

pub struct Tray;

impl Tray {
    pub fn new(_ctx: &egui::Context, _s: &crate::settings::Settings) -> Option<Self> {
        None
    }

    pub fn poll(&self) -> Vec<TrayAction> {
        Vec::new()
    }

    pub fn update(&mut self, _f: &Frame, _accent: [u8; 3], _s: &crate::settings::Settings) {}
}
