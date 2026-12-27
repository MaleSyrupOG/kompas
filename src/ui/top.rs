//! Barra superior y ajustes de sonido.

use eframe::egui::{self, Align2, ComboBox, Rect, Stroke, pos2, vec2};

use super::{App, Pick, theme::*, widgets::*};
use crate::{
    audio::Audio,
    engine::{Command, Output},
};

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let middle = rect.center().y;
        let slot = |x: f32, w: f32| Rect::from_min_size(pos2(x, middle - 12.0), vec2(w, 24.0));
        let name = pos2(rect.left() + 6.0, middle);
        let name = ui.painter().text(name, Align2::LEFT_CENTER, "Kompas", font(20.0), TEXT);

        // Estado del sonido y carga del motor.
        let (text, ink, load) = match &self.audio.opened {
            None => ("Sin sonido".to_string(), ACCENT, 0.0),
            Some(o) => {
                (format!("{} kHz", o.sample_rate as f32 / 1000.0), DIM, self.remote.shared.load.get())
            }
        };
        let sound = slot(name.right() + 16.0, 78.0);
        let response = button(ui, sound, "", self.sound_open, TEXT).on_hover_text(format!(
            "Elegir la tarjeta de sonido. El motor usa el {:.0} % de su tiempo",
            load * 100.0
        ));
        let ink = if self.sound_open { BACKGROUND } else { ink };
        ui.painter().text(sound.center() - vec2(0.0, 2.0), Align2::CENTER_CENTER, text, font(12.0), ink);
        let bar = Rect::from_min_size(pos2(sound.left() + 8.0, sound.bottom() - 5.0), vec2(sound.width() - 16.0, 2.0));
        ui.painter().rect_filled(bar, 1.0, LINE);
        let used = bar.with_max_x(bar.left() + bar.width() * load.min(1.0));
        ui.painter().rect_filled(used, 1.0, if load > 0.7 { ACCENT } else { GREEN });
        if response.clicked() {
            self.sound_open = !self.sound_open;
            if self.sound_open {
                self.devices = Audio::devices();
            }
        }

        // Nivel de la mezcla, encima de la mesa.
        let width = (rect.width() * 0.22).clamp(200.0, 340.0);
        let lights = Rect::from_center_size(rect.center(), vec2(width, 11.0));
        for (level, y) in self.master_level.into_iter().zip([lights.top(), lights.top() + 6.0]) {
            let row = Rect::from_min_size(pos2(lights.left(), y), vec2(width, 5.0));
            meter(ui.painter(), row, Axis::Horizontal, level);
        }

        // De derecha a izquierda.
        let mut right = rect.right();
        let mut place = |w: f32| {
            right -= w + 4.0;
            slot(right + 4.0, w)
        };
        let full = ui.input(|i| i.viewport().fullscreen == Some(true));
        let cell = place(30.0);
        if button(ui, cell, "", full, TEXT).on_hover_text("Pantalla completa (F11)").clicked() {
            self.toggle_fullscreen(ui.ctx());
        }
        let ink = Stroke::new(1.6, if full { BACKGROUND } else { TEXT });
        let frame = Rect::from_center_size(cell.center(), vec2(13.0, 11.0));
        for (corner, dx, dy) in [
            (frame.left_top(), 4.0, 4.0),
            (frame.right_top(), -4.0, 4.0),
            (frame.left_bottom(), 4.0, -4.0),
            (frame.right_bottom(), -4.0, -4.0),
        ] {
            ui.painter().line_segment([corner, corner + vec2(dx, 0.0)], ink);
            ui.painter().line_segment([corner, corner + vec2(0.0, dy)], ink);
        }
        if button(ui, place(64.0), "Teclado", self.help_open, TEXT).clicked() {
            self.help_open = !self.help_open;
        }
        let shown = self.settings.show_fx;
        if button(ui, place(34.0), "FX", shown, TEXT).on_hover_text("Mostrar u ocultar las unidades de efectos").clicked() {
            self.settings.show_fx = !shown;
            self.settings.save();
        }
        let layouts = [
            ((false, false), "2 platos"),
            ((false, true), "2 platos, ondas juntas"),
            ((true, false), "4 platos"),
            ((true, true), "4 platos, ondas juntas"),
        ];
        let current = (self.settings.four_decks, self.settings.waves_together);
        let mut chosen = current;
        let shown = layouts.iter().find(|(l, _)| *l == current).map_or("", |(_, name)| *name);
        super::inside(ui, place(196.0), "disposicion", |ui| {
            ComboBox::from_id_salt("disposicion").width(190.0).selected_text(shown).show_ui(ui, |ui| {
                for (layout, name) in layouts {
                    ui.selectable_value(&mut chosen, layout, name);
                }
            });
        });
        if chosen != current {
            self.set_layout(chosen);
        }
        // Grabar: un punto que se enciende, con el tiempo grabado al lado.
        let recorded = self.recorder.as_ref().map(|r| r.seconds() as u64);
        let cell = place(if recorded.is_some() { 76.0 } else { 26.0 });
        let help = if recorded.is_some() { "Terminar la grabación (Ctrl+R)" } else { "Grabar la mezcla (Ctrl+R)" };
        let response = button(ui, cell, "", false, TEXT).on_hover_text(help);
        let dot = pos2(cell.left() + 13.0, middle);
        ui.painter().circle_filled(dot, 6.0, if recorded.is_some() { ACCENT } else { DIM });
        if let Some(s) = recorded {
            let text = if s < 3600 { format!("{:02}:{:02}", s / 60, s % 60) } else { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) };
            ui.painter().text(pos2(cell.right() - 5.0, middle), Align2::RIGHT_CENTER, text, digits(12.0), TEXT);
        }
        if response.clicked() {
            self.toggle_recording();
        }
        let time = chrono::Local::now().format("%H:%M").to_string();
        ui.painter().text(place(48.0).center(), Align2::CENTER_CENTER, time, digits(14.0), TEXT);
    }

    /// Aviso temporal, abajo y por encima de todo.
    pub(super) fn notice(&self, ctx: &egui::Context, area: Rect) {
        let Some((text, _)) = &self.notice else { return };
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("aviso"));
        let painter = ctx.layer_painter(layer);
        let galley = painter.layout(text.clone(), font(14.0), BACKGROUND, area.width() * 0.8);
        let center = pos2(area.center().x, area.bottom() - galley.size().y / 2.0 - 16.0);
        let rect = Rect::from_center_size(center, galley.size());
        painter.rect_filled(rect.expand2(vec2(14.0, 9.0)), 4.0, YELLOW);
        painter.galley(rect.min, galley, BACKGROUND);
    }

    pub(super) fn sound_window(&mut self, ctx: &egui::Context) {
        let mut open = self.sound_open;
        let before = self.settings.clone();
        egui::Window::new("Sonido")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([200.0, 60.0])
            .show(ctx, |ui| {
                let selected = match &self.settings.device {
                    None => "Predeterminada del sistema".to_string(),
                    Some(id) => self
                        .devices
                        .iter()
                        .find(|d| d.id == *id)
                        .map_or("Tarjeta no conectada".into(), |d| d.name.clone()),
                };
                ui.label("Salida");
                ComboBox::from_id_salt("salida").width(340.0).selected_text(selected).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.device, None, "Predeterminada del sistema");
                    for d in &self.devices {
                        ui.selectable_value(&mut self.settings.device, Some(d.id.clone()), &d.name);
                    }
                });
                ui.add_space(8.0);
                ui.label("Tamaño del búfer (menos es más inmediato, pero puede cortarse)");
                let name = |b: Option<u32>| b.map_or("El de la tarjeta".into(), |n| format!("{n} muestras"));
                ComboBox::from_id_salt("bufer")
                    .width(340.0)
                    .selected_text(name(self.settings.buffer))
                    .show_ui(ui, |ui| {
                        for option in [None, Some(128), Some(256), Some(512), Some(1024)] {
                            ui.selectable_value(&mut self.settings.buffer, option, name(option));
                        }
                    });
                ui.add_space(8.0);
                ui.checkbox(
                    &mut self.settings.split_output,
                    "Cable en Y: mezcla a la izquierda, auriculares a la derecha",
                );
                let channels = self.audio.opened.as_ref().map_or(0, |o| o.channels);
                let phones = match (self.settings.split_output, channels) {
                    (true, _) => "Los auriculares suenan por el canal derecho.",
                    (false, 0) => "No hay ninguna tarjeta abierta.",
                    (false, 1..=3) => "Esta tarjeta solo tiene una salida: no hay escucha previa por auriculares.",
                    (false, _) => "Los auriculares suenan por las salidas 3 y 4.",
                };
                ui.label(egui::RichText::new(phones).color(DIM));
                ui.add_space(8.0);
                ui.label("BOOST: cuánto sube la mezcla");
                ComboBox::from_id_salt("boost").width(340.0).selected_text(format!("{} dB", self.settings.boost)).show_ui(ui, |ui| {
                    for option in [3, 6, 9] {
                        ui.selectable_value(&mut self.settings.boost, option, format!("{option} dB"));
                    }
                });
                ui.add_space(8.0);
                ui.label("Las grabaciones se guardan en");
                let folder = self.recordings_folder();
                ui.label(egui::RichText::new(folder.display().to_string()).color(DIM));
                ui.horizontal(|ui| {
                    if ui.button("Cambiar carpeta").clicked() {
                        self.pick(ui.ctx(), Pick::Recordings);
                    }
                    if ui.button("Ver grabaciones").clicked() {
                        let explorer = if cfg!(windows) { "explorer" } else { "xdg-open" };
                        let opened = std::fs::create_dir_all(&folder)
                            .and_then(|()| std::process::Command::new(explorer).arg(&folder).spawn());
                        if let Err(error) = opened {
                            self.say(format!("No se puede abrir {}: {error}.", folder.display()));
                        }
                    }
                });
                ui.add_space(8.0);
                if ui.button("Volver a buscar tarjetas").clicked() {
                    self.devices = Audio::devices();
                    if self.audio.opened.is_none() {
                        self.open_audio();
                    }
                }
            });
        self.sound_open = open;
        if self.settings != before {
            self.settings.save();
            self.send_boost();
            if self.settings.device != before.device || self.settings.buffer != before.buffer {
                self.open_audio();
            } else {
                let split = self.settings.split_output;
                self.send(Command::Output(if split { Output::Split } else { Output::Stereo }));
            }
        }
    }
}
