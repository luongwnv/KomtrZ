#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
#![allow(clippy::too_many_arguments)]

mod app;
mod appicon;
mod chrome;
mod data;
mod features;
mod fmt;
mod icons;
mod pages;
mod platform;
mod settings;
mod shot;
mod theme;
#[cfg(not(target_os = "linux"))]
mod tray;
#[cfg(target_os = "linux")]
#[path = "tray_stub.rs"]
mod tray;
mod widgets;

fn main() -> eframe::Result {
    let settings = settings::Settings::load();
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("KomtrZ")
            .with_app_id("dev.lit.komtrz")
            .with_inner_size([1340.0, 880.0])
            .with_min_inner_size([980.0, 640.0])
            .with_decorations(false)
            .with_transparent(true)
            .with_resizable(true)
            .with_icon(icons::app_icon())
            .with_active(std::env::var_os("KOMTR_SHOT").is_none())
            .with_visible(!(cfg!(not(target_os = "linux")) && std::env::args().any(|a| a == "--background"))),
        #[cfg(windows)]
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native("KomtrZ", options, Box::new(move |cc| Ok(Box::new(app::KomtrApp::new(cc, settings)))))
}
