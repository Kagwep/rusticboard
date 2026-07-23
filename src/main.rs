#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod export;
mod model;

use app::WhiteboardApp;

fn load_icon() -> egui::IconData {
    let bytes = include_bytes!("../assets/icon-256.png");
    let img = image::load_from_memory(bytes)
        .expect("embedded icon is valid")
        .to_rgba8();
    let (width, height) = img.dimensions();
    egui::IconData {
        rgba: img.into_raw(),
        width,
        height,
    }
}

fn main() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0])
            .with_icon(load_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "Rustic Whiteboard",
        options,
        Box::new(|cc| Ok(Box::new(WhiteboardApp::new(cc)))),
    )
}
