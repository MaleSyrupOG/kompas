//! Barra superior y ajustes de sonido.

use eframe::egui::{self, Align2, ComboBox, Rect, Stroke, pos2, vec2};

use super::{App, Pick, keys::Action, theme::*, widgets::*};
use crate::language::{decimal, tr};
use crate::{
    audio::Audio,
    direct::Mode,
    engine::Command,
    eq::EqModel,
    filter::FilterModel,
};

impl App {
    pub(super) fn top_bar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let middle = rect.center().y;
        let slot = |x: f32, w: f32| Rect::from_min_size(pos2(x, middle - 12.0), vec2(w, 24.0));
        let name = pos2(rect.left() + 6.0, middle);
        let name = ui.painter().text(name, Align2::LEFT_CENTER, "Kompas", font(20.0), TEXT);

        // Estado del sonido y carga del motor.
        let (text, ink, load) = match &self.audio.opened {
            None => (tr("Sin sonido").to_string(), ACCENT, 0.0),
            Some(o) => {
                (format!("{} kHz", o.sample_rate as f32 / 1000.0), DIM, self.remote.shared.load.get())
            }
        };
        let sound = slot(name.right() + 16.0, 78.0);
        let response = button(ui, sound, "", self.sound_open, TEXT).on_hover_text(trf!("Elegir altavoces y auriculares. El motor usa el {} % de su tiempo", format_args!("{:.0}", load * 100.0)));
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

        let midi = slot(sound.right() + 6.0, 46.0);
        if button(ui, midi, "MIDI", self.midi.open, TEXT).on_hover_text(tr("Mandar el tempo a otros aparatos, o seguir el suyo")).clicked() {
            self.midi.open ^= true;
            if self.midi.open {
                self.open_midi();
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
        if button(ui, cell, "", full, TEXT).on_hover_text(trf!("Pantalla completa{}", self.key_of(Action::FullScreen))).clicked() {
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
        if button(ui, place(64.0), tr("Teclado"), self.help_open, TEXT).clicked() {
            self.help_open = !self.help_open;
        }
        let layout = &mut self.settings.layout;
        let shown = layout.show_fx && !layout.big_library;
        if button(ui, place(34.0), "FX", shown, TEXT).on_hover_text(tr("Mostrar u ocultar las unidades de efectos")).clicked() {
            (layout.show_fx, layout.big_library) = (!shown, false);
            self.settings.save();
        }
        self.library_button(ui, place(30.0));
        self.screen_menu(ui, place(150.0));
        // Grabar: un punto que se enciende, con el tiempo grabado al lado.
        let recorded = self.recorder.as_ref().map(|r| r.seconds() as u64);
        let cell = place(if recorded.is_some() { 76.0 } else { 26.0 });
        let help = if recorded.is_some() { tr("Terminar la grabación (Ctrl+R)") } else { tr("Grabar la mezcla (Ctrl+R)") };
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

    /// Cómo suena la tarjeta de verdad, si no se ha pedido el modo normal.
    fn mode_note(&self) -> Option<String> {
        let wanted = self.settings.mode;
        let opened = self.audio.opened.as_ref().filter(|_| wanted != Mode::Normal)?;
        if opened.mode != wanted {
            let name = wanted.name().to_lowercase();
            return Some(trf!("Esta tarjeta no admite el modo {}, o la usa otro programa. Suena en modo normal.", name));
        }
        let length = opened.frames.unwrap_or(0) as f32 * 1000.0 / opened.sample_rate as f32;
        let mut note = trf!("Funciona, con bloques de {} ms.", decimal(format!("{length:.1}")));
        if self.audio.phones().is_some_and(|phones| phones.mode != wanted) {
            note += " ";
            note += tr("Los auriculares no lo admiten y suenan en modo normal.");
        }
        Some(note)
    }

    pub(super) fn sound_window(&mut self, ctx: &egui::Context) {
        let mut open = self.sound_open;
        let before = self.settings.clone();
        egui::Window::new(tr("Sonido"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([200.0, 60.0])
            .show(ctx, |ui| {
                let name = |id: &String| {
                    self.devices.iter().find(|d| d.id == *id).map_or(tr("No conectado").into(), |d| d.name.clone())
                };
                let usual = tr("Los predeterminados del sistema");
                let speakers = self.settings.device.as_ref().map_or(usual.into(), name);
                let same = if self.audio.opened.as_ref().is_some_and(|o| o.channels >= 4) {
                    tr("Las salidas 3 y 4 de la misma tarjeta")
                } else {
                    tr("Ninguno")
                };
                let split = tr("Cable en Y: la mezcla por la izquierda, los auriculares por la derecha");
                let phones = match &self.settings.phones {
                    Some(id) => name(id),
                    None => if self.settings.split_output { split } else { same }.into(),
                };
                ui.label(tr("Altavoces: aquí suena la mezcla"));
                ComboBox::from_id_salt("salida").width(400.0).selected_text(speakers).show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.settings.device, None, usual);
                    for d in &self.devices {
                        ui.selectable_value(&mut self.settings.device, Some(d.id.clone()), &d.name);
                    }
                });
                ui.add_space(8.0);
                ui.label(tr("Auriculares: escucha previa y canales con los cascos encendidos"));
                ComboBox::from_id_salt("auriculares").width(400.0).selected_text(phones).show_ui(ui, |ui| {
                    let mut chosen = (self.settings.phones.clone(), self.settings.split_output);
                    ui.selectable_value(&mut chosen, (None, false), same);
                    // El dispositivo de los altavoces no vale: se oiría todo por el mismo sitio.
                    let taken = self.audio.opened.as_ref().map(|o| o.id.as_str());
                    for d in self.devices.iter().filter(|d| Some(d.id.as_str()) != taken) {
                        ui.selectable_value(&mut chosen, (Some(d.id.clone()), false), &d.name);
                    }
                    ui.selectable_value(&mut chosen, (None, true), split);
                    (self.settings.phones, self.settings.split_output) = chosen;
                });
                let note = match (&self.settings.phones, self.has_phones()) {
                    (Some(_), false) => tr("Ese dispositivo no está sonando. Comprueba que está conectado y pulsa Volver a buscar."),
                    (Some(_), true) => tr("Si son Bluetooth llegan con retraso. Para comparar golpes, oye en ellos también la mezcla: el mando a la izquierda del crossfader."),
                    (None, true) => "",
                    (None, false) => tr("Sin auriculares, la escucha previa suena por los altavoces y solo si no hay nada sonando."),
                };
                ui.label(egui::RichText::new(note).color(DIM).small());
                ui.add_space(8.0);
                let channels = self.audio.opened.as_ref().map_or(0, |o| o.channels);
                if channels >= 4 {
                    let help = tr("El plato A sale por 1-2, el B por 3-4, el C por 5-6 y el D por 7-8. Se mezcla en la mesa");
                    ui.checkbox(&mut self.settings.external, tr("Mesa externa: cada plato por su par de salidas")).on_hover_text(help);
                } else {
                    let text = tr("Para usar una mesa externa hace falta una tarjeta con cuatro salidas o más.");
                    ui.label(egui::RichText::new(text).color(DIM).small());
                }
                ui.add_space(8.0);
                if cfg!(windows) {
                    ui.horizontal(|ui| {
                        ui.label(tr("Modo de la tarjeta"));
                        for mode in Mode::ALL {
                            ui.selectable_value(&mut self.settings.mode, mode, mode.name()).on_hover_text(mode.help());
                        }
                    });
                    if let Some(note) = self.mode_note() {
                        ui.label(egui::RichText::new(note).color(DIM).small());
                    }
                    ui.add_space(8.0);
                }
                ui.label(tr("Tamaño del búfer (menos es más inmediato, pero puede cortarse)"));
                let name = |b: Option<u32>| b.map_or(tr("El de la tarjeta").into(), |n| trf!("{} muestras", n));
                ComboBox::from_id_salt("bufer")
                    .width(400.0)
                    .selected_text(name(self.settings.buffer))
                    .show_ui(ui, |ui| {
                        for option in [None, Some(128), Some(256), Some(512), Some(1024)] {
                            ui.selectable_value(&mut self.settings.buffer, option, name(option));
                        }
                    });
                ui.add_space(8.0);
                ui.columns(2, |columns| {
                    let (eq, filter) = (&mut self.settings.eq, &mut self.settings.filter);
                    columns[0].label(tr("Ecualizador"));
                    ComboBox::from_id_salt("ecualizador").width(190.0).selected_text(tr(eq.name())).show_ui(&mut columns[0], |ui| {
                        for option in EqModel::ALL {
                            ui.selectable_value(eq, option, tr(option.name())).on_hover_text(option.help());
                        }
                    });
                    let small = |ui: &mut egui::Ui, text| {
                        // Las columnas estiran el texto para llenar la línea.
                        let left = egui::Layout::top_down(egui::Align::LEFT);
                        ui.with_layout(left, |ui| ui.label(egui::RichText::new(text).color(DIM).small()));
                    };
                    small(&mut columns[0], eq.help());
                    columns[1].label(tr("Filtro"));
                    ComboBox::from_id_salt("filtro").width(190.0).selected_text(tr(filter.name())).show_ui(&mut columns[1], |ui| {
                        for option in FilterModel::ALL {
                            ui.selectable_value(filter, option, tr(option.name())).on_hover_text(option.help());
                        }
                    });
                    small(&mut columns[1], filter.help());
                });
                ui.add_space(8.0);
                ui.label(tr("BOOST: cuánto sube la mezcla"));
                ComboBox::from_id_salt("boost").width(400.0).selected_text(format!("{} dB", self.settings.boost)).show_ui(ui, |ui| {
                    for option in [3, 6, 9] {
                        ui.selectable_value(&mut self.settings.boost, option, format!("{option} dB"));
                    }
                });
                ui.add_space(8.0);
                ui.label(tr("Las grabaciones se guardan en"));
                let folder = self.recordings_folder();
                ui.label(egui::RichText::new(folder.display().to_string()).color(DIM));
                ui.horizontal(|ui| {
                    if ui.button(tr("Cambiar carpeta")).clicked() {
                        self.pick(ui.ctx(), Pick::Recordings);
                    }
                    if ui.button(tr("Ver grabaciones")).clicked() {
                        let explorer = if cfg!(windows) { "explorer" } else { "xdg-open" };
                        let opened = std::fs::create_dir_all(&folder)
                            .and_then(|()| std::process::Command::new(explorer).arg(&folder).spawn());
                        if let Err(error) = opened {
                            self.say(trf!("No se puede abrir {}: {}.", folder.display(), error));
                        }
                    }
                });
                ui.add_space(8.0);
                if ui.button(tr("Volver a buscar dispositivos")).clicked() {
                    self.devices = Audio::devices();
                    if self.audio.opened.is_none() {
                        self.open_audio();
                    } else if self.settings.phones.is_some() && !self.audio.has_phones() {
                        self.open_phones();
                    }
                }
            });
        self.sound_open = open;
        if self.settings != before {
            // Al enchufar unos cascos, Windows suele hacerlos predeterminados y la mezcla se iría a
            // ellos: con auriculares aparte, los altavoces quedan fijos.
            if self.settings.phones.is_some() && self.settings.device.is_none() {
                self.settings.device = self.audio.opened.as_ref().map(|o| o.id.clone());
            }
            self.settings.save();
            self.send_boost();
            if self.settings.eq != before.eq {
                self.send_eq_model();
            }
            if self.settings.filter != before.filter {
                self.send(Command::FilterModel(self.settings.filter));
            }
            if (&self.settings.device, self.settings.buffer, self.settings.mode) != (&before.device, before.buffer, before.mode) {
                self.open_audio();
            } else {
                if self.settings.phones != before.phones {
                    self.open_phones();
                }
                self.send_output();
            }
        }
    }
}
