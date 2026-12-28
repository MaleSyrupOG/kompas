#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use eframe::egui;
use kompas::{language::{self, tr}, ui::App};

fn main() -> eframe::Result {
    // El de Windows, hasta que se lean los ajustes.
    language::choose(None);
    let opened = run(eframe::Renderer::Glow);
    // Sin tarjeta gráfica o sin su controlador, Windows no trae OpenGL, pero sí DirectX, que
    // entonces dibuja con el procesador. Pasa sobre todo en máquinas virtuales.
    #[cfg(windows)]
    let opened = opened.or_else(|_| run(eframe::Renderer::Wgpu));
    if let Err(error) = &opened {
        let text = tr("Kompas no puede dibujar su ventana. Actualiza el controlador de la tarjeta gráfica y vuelve a probar.");
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title("Kompas")
            .set_description(format!("{text}\n\n{error}"))
            .show();
    }
    opened
}

fn run(renderer: eframe::Renderer) -> eframe::Result {
    let options = eframe::NativeOptions {
        renderer,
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
