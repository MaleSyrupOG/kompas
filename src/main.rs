#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use kompas::ui::App;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Kompas")
            .with_app_id("kompas")
            .with_icon(kompas::ui::icon())
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native("Kompas", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
