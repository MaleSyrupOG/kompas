//! Barra superior y ajustes de sonido.

use eframe::egui::{self, Align2, ComboBox, Rect, pos2, vec2};

use super::{App, theme::*, widgets::*};
use crate::{
    audio::Audio,
    controls,
    engine::{Command, Output},
};

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let middle = rect.center().y;
        let slot = |x: f32, w: f32, h: f32| Rect::from_min_size(pos2(x, middle - h / 2.0), vec2(w, h));
        ui.painter().text(
            pos2(rect.left() + 4.0, middle),
            Align2::LEFT_CENTER,
            "Kompas",
            font(22.0),
            TEXT,
        );

        let mut x = rect.left() + 100.0;
        for (four, label) in [(false, "2 platos"), (true, "4 platos")] {
            let on = self.settings.four_decks == four;
            if button(ui, slot(x, 68.0, 26.0), label, on, TEXT).clicked() && !on {
                self.set_four_decks(four);
            }
            x += 70.0;
        }
        x += 8.0;
        if button(ui, slot(x, 68.0, 26.0), "Sonido", self.sound_open, TEXT).clicked() {
            self.sound_open = !self.sound_open;
            if self.sound_open {
                self.devices = Audio::devices();
            }
        }
        x += 70.0;
        if button(ui, slot(x, 68.0, 26.0), "Teclado", self.help_open, TEXT).clicked() {
            self.help_open = !self.help_open;
        }
        x += 78.0;
        let together = self.settings.waves_together;
        if button(ui, slot(x, 100.0, 26.0), "Ondas juntas", together, TEXT).clicked() {
            self.settings.waves_together = !together;
            self.settings.save();
        }

        // Mandos generales, de derecha a izquierda.
        let mut right = rect.right();
        for (level, _) in self.master_level.iter().rev().zip(0..) {
            meter(ui.painter(), Rect::from_min_size(pos2(right - 6.0, rect.top()), vec2(6.0, 46.0)), *level);
            right -= 8.0;
        }
        let mut place = |w: f32| {
            right -= w;
            Rect::from_min_size(pos2(right, rect.top()), vec2(w, rect.height()))
        };
        if knob(ui, place(58.0), &mut self.master, 1.0, "General", TEXT) {
            self.send(Command::MasterVolume(controls::fader(self.master)));
        }
        let limiting = self.remote.shared.limiter.get() < 0.98;
        ui.painter().text(
            place(62.0).center(),
            Align2::CENTER_CENTER,
            "Limitador",
            font(11.0),
            if limiting { ACCENT } else { LINE },
        );
        if knob(ui, place(66.0), &mut self.monitor_volume, 0.8, "Auriculares", TEXT) {
            self.send(Command::MonitorVolume(controls::fader(self.monitor_volume)));
        }
        if knob(ui, place(66.0), &mut self.monitor_mix, 0.0, "Previa/mezcla", TEXT) {
            self.send(Command::MonitorMix(self.monitor_mix));
        }
        let status = place(150.0);

        let sound = match &self.audio.opened {
            None => ("Sin tarjeta de sonido".to_string(), ACCENT),
            Some(o) => {
                let load = self.remote.shared.load.get() * 100.0;
                (format!("{} kHz, motor al {load:.0} %", o.sample_rate as f32 / 1000.0), DIM)
            }
        };
        line(ui.painter(), status, &sound.0, 11.5, sound.1);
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
                ui.add_space(4.0);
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
            if self.settings.device != before.device || self.settings.buffer != before.buffer {
                self.open_audio();
            } else {
                let split = self.settings.split_output;
                self.send(Command::Output(if split { Output::Split } else { Output::Stereo }));
            }
        }
    }
}
