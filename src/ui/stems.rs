//! Stems de un plato: el botón que los pide y, junto a las cuatro ondas, los mandos de cada parte.

use std::{path::PathBuf, sync::Arc};

use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::{App, keys::Action, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    controls,
    engine::{Command, DECKS},
    parts::PartControls,
    stems::{NAMES, PARTS, Stems, shop::News},
};

/// Un color por parte: batería, bajo, otros y voz.
const PART: [egui::Color32; PARTS] = [
    egui::Color32::from_rgb(0xF2, 0x8C, 0x4B),
    egui::Color32::from_rgb(0xD0, 0x7B, 0xE8),
    egui::Color32::from_rgb(0x63, 0xCF, 0x9B),
    egui::Color32::from_rgb(0x5F, 0xBD, 0xF0),
];

/// Mandos de una parte, tal como se ven: de 0 a 1.
#[derive(Clone, Copy, PartialEq)]
pub(super) struct Part {
    pub volume: f32,
    pub muted: bool,
    pub filter: f32,
    pub filter_on: bool,
    pub send: f32,
    pub send_on: bool,
}

impl Default for Part {
    fn default() -> Self {
        Self { volume: 1.0, muted: false, filter: 0.5, filter_on: false, send: 1.0, send_on: true }
    }
}

impl Part {
    fn controls(self) -> PartControls {
        PartControls {
            volume: controls::fader(self.volume),
            muted: self.muted,
            filter: self.filter * 2.0 - 1.0,
            filter_on: self.filter_on,
            send: self.send,
            send_on: self.send_on,
        }
    }
}

/// Ancho de los mandos a la izquierda de las ondas.
pub(super) const CONTROLS: f32 = 142.0;

impl App {
    /// Pide los stems, dice por dónde van o los enseña.
    pub(super) fn stems_button(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let color = DECK[deck];
        let d = &self.decks[deck];
        let progress = d.path.as_ref().and_then(|p| self.shop.progress(p));
        let ready = d.stems.is_some();
        let label = match progress {
            Some(done) if done > 0.0 => format!("{:.0} %", done * 100.0),
            Some(_) => tr("EN COLA").into(),
            None => "STEMS".into(),
        };
        let on = ready && d.stems_open && progress.is_none();
        let response = button(ui, rect, if progress.is_some() { "" } else { &label }, on, color);
        if let Some(done) = progress {
            let p = ui.painter();
            p.rect_filled(rect.with_max_x(egui::lerp(rect.x_range(), done)), 3.0, color.gamma_multiply(0.45));
            p.text(rect.center(), Align2::CENTER_CENTER, label, font(10.0), TEXT);
        }
        // Con las ondas escondidas, una luz recuerda que hay stems y si se está tocando alguno.
        if ready && !on && progress.is_none() {
            let touched = d.parts.iter().any(|p| *p != Part::default());
            ui.painter().circle_filled(rect.right_center() - vec2(6.0, 0.0), 2.0, if touched { ACCENT } else { color });
        }
        let key = self.key_of(Action::Stems);
        let help = match (progress, ready) {
            (Some(_), _) => trf!("Separando la canción. Pulsa para dejarlo{}", key),
            (None, true) => trf!("Mostrar u ocultar las cuatro partes{}. Clic derecho: más", key),
            (None, false) => trf!("Separar batería, bajo, voz y lo demás{}. Solo hace falta una vez por canción", key),
        };
        let response = response.on_hover_text(help);
        if response.clicked() {
            self.press_stems(deck);
        }
        if ready {
            response.context_menu(|ui| {
                if ui.button(tr("Dejar las cuatro partes como al principio")).clicked() {
                    self.reset_parts(deck);
                }
                let built_in = self.decks[deck].stems.as_ref().is_some_and(|stems| stems.built_in());
                if !built_in
                    && ui.button(tr("Borrar los stems guardados de esta canción")).clicked()
                    && let Some(path) = &self.decks[deck].path
                {
                    self.shop.forget(path);
                    self.say(tr("Stems borrados del disco. Siguen en el plato hasta que cargues otra canción."));
                }
            });
        }
    }

    pub(super) fn press_stems(&mut self, deck: usize) {
        let d = &mut self.decks[deck];
        let (Some(path), Some(track)) = (d.path.clone(), d.track.clone()) else { return };
        if self.shop.progress(&path).is_some() {
            self.shop.cancel(&path);
        } else if d.stems.is_some() {
            d.stems_open ^= true;
        } else {
            self.shop.separate(path, Some(track));
        }
    }

    pub(super) fn send_part(&mut self, deck: usize, part: usize) {
        let controls = self.decks[deck].parts[part].controls();
        self.send(Command::Part { deck, part, controls });
    }

    pub(super) fn reset_parts(&mut self, deck: usize) {
        self.decks[deck].parts = Default::default();
        (0..PARTS).for_each(|part| self.send_part(deck, part));
    }

    pub(super) fn toggle_part(&mut self, deck: usize, part: usize) {
        if self.decks[deck].stems.is_some() {
            self.decks[deck].parts[part].muted ^= true;
            self.send_part(deck, part);
        }
    }

    /// Deja solo una parte o, si ya estaba sola, vuelven todas.
    pub(super) fn solo_part(&mut self, deck: usize, part: usize) {
        if self.decks[deck].stems.is_none() {
            return;
        }
        let parts = &mut self.decks[deck].parts;
        let alone = (0..PARTS).all(|p| parts[p].muted == (p != part));
        for (p, slot) in parts.iter_mut().enumerate() {
            slot.muted = !alone && p != part;
        }
        (0..PARTS).for_each(|p| self.send_part(deck, p));
    }

    /// Una fila por parte: nombre, volumen, filtro y envío a efectos, cada uno con su luz.
    pub(super) fn part_rows(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let height = rect.height() / PARTS as f32;
        let stems = self.decks[deck].stems.clone();
        for part in 0..PARTS {
            let row = Rect::from_min_size(pos2(rect.left(), rect.top() + part as f32 * height), vec2(rect.width(), height));
            let row = row.with_max_y(row.bottom() - 1.0);
            let color = PART[part];
            let before = self.decks[deck].parts[part];
            let mut now = before;

            let name = row.with_max_x(row.left() + 58.0);
            let response = ui.interact(name, ui.scope_id().with(("parte", deck, part)), Sense::click());
            let p = ui.painter();
            p.rect_filled(row, 1.0, if response.hovered() { LINE } else { RAISED });
            p.rect_filled(row.with_max_x(row.left() + 2.5), 0.0, if now.muted { DIM.gamma_multiply(0.5) } else { color });
            let ink = if now.muted { DIM.gamma_multiply(0.7) } else { TEXT };
            // Los nombres que trae un archivo pueden no caber.
            let title = stems.as_ref().map_or(tr(NAMES[part]), |s| s.name(part)).chars().take(9).collect::<String>();
            p.text(pos2(row.left() + 7.0, row.center().y), Align2::LEFT_CENTER, title, font(9.5), ink);
            let key = self.key_of(Action::MutePart(part));
            let response = response.on_hover_text(trf!("Callarla o devolverla{}. Clic derecho o Mayús: dejarla sola", key));
            if response.secondary_clicked() || (response.clicked() && ui.input(|i| i.modifiers.shift)) {
                self.solo_part(deck, part);
                continue;
            }
            if response.clicked() {
                now.muted ^= true;
            }

            let size = (height - 3.0).min(18.0);
            let mut x = name.right();
            let mut dial = |ui: &mut egui::Ui, v: &mut f32, from: f32, lit: &mut bool, ink: egui::Color32, help: [&str; 2]| {
                let at = Rect::from_center_size(pos2(x + 9.0, row.center().y), vec2(18.0, size));
                let ring = if *lit { ink } else { DIM.gamma_multiply(0.6) };
                let rest = if from == 0.5 { 0.5 } else { 1.0 };
                let moved = tiny_knob(ui, at, v, rest, from, ring).on_hover_text(help[0]).changed();
                let lamp = Rect::from_min_max(pos2(x + 18.0, row.top()), pos2(x + 27.0, row.bottom()));
                let toggle = ui.allocate_rect(lamp, Sense::click());
                let glow = if *lit { ink } else if toggle.hovered() { DIM } else { LINE };
                ui.painter().circle(lamp.center(), 2.6, glow, Stroke::new(0.8, WELL));
                if toggle.on_hover_text(help[1]).clicked() {
                    *lit ^= true;
                }
                x += 28.0;
                moved
            };
            let mut heard = !now.muted;
            dial(ui, &mut now.volume, 0.0, &mut heard, TEXT, [tr("Volumen"), tr("Se oye o se calla")]);
            now.muted = !heard;
            // Mover el filtro lo enciende, y dejarlo en el centro lo apaga.
            if dial(ui, &mut now.filter, 0.5, &mut now.filter_on, YELLOW, [tr("Filtro: a la izquierda, graves; a la derecha, agudos"), tr("Filtro encendido o apagado")]) {
                now.filter_on = (now.filter - 0.5).abs() > 0.005;
            }
            dial(ui, &mut now.send, 0.0, &mut now.send_on, ACCENT, [tr("Cuánto va a los efectos del plato"), tr("Pasa por los efectos o no")]);
            if now != before {
                self.decks[deck].parts[part] = now;
                self.send_part(deck, part);
            }
        }
    }

    /// Lo que se dibuja en cada fila de la onda: su resumen y su volumen.
    pub(super) fn part_levels(&self, deck: usize) -> [f32; PARTS] {
        self.decks[deck].parts.map(|p| if p.muted { 0.0 } else { controls::fader(p.volume) })
    }

    /// Los stems de este plato, si se están viendo.
    pub(super) fn shown_stems(&self, deck: usize) -> Option<Arc<Stems>> {
        self.decks[deck].stems.clone().filter(|_| self.decks[deck].stems_open)
    }

    /// Recoge lo que ha terminado el taller.
    pub(super) fn receive_stems(&mut self) {
        while let Some(news) = self.shop.poll() {
            match news {
                News::Ready { track, stems } => {
                    for deck in 0..DECKS {
                        if self.decks[deck].track.as_ref().is_some_and(|t| Arc::ptr_eq(t, &track)) {
                            self.decks[deck].stems = Some(stems.clone());
                            self.decks[deck].stems_open = true;
                            self.send(Command::Stems { deck, stems: stems.clone() });
                        }
                    }
                }
                News::Done { path, problem } => {
                    if let Some(problem) = problem {
                        let name = self.library.title(&path);
                        self.say(format!("{name}: {problem}."));
                    }
                    // Puede estar también en otro plato, cargada por separado.
                    for deck in 0..DECKS {
                        self.recall_stems(deck, &path);
                    }
                }
            }
        }
    }

    /// Si la canción de este plato es `path` y aún no tiene stems, mira si están guardados.
    pub(super) fn recall_stems(&self, deck: usize, path: &PathBuf) {
        let d = &self.decks[deck];
        if let (Some(own), Some(track), None) = (&d.path, &d.track, &d.stems)
            && own == path
        {
            self.shop.recall(path.clone(), track.clone());
        }
    }

    /// Lo que está haciendo el taller, en una línea.
    pub(super) fn stems_status(&self) -> Option<String> {
        let (path, done, waiting) = self.shop.current()?;
        let more = match waiting {
            0 => String::new(),
            1 => tr(". Queda otra").into(),
            n => trf!(". Quedan otras {}", n),
        };
        Some(trf!("Separando {}: {} %{}", self.library.title(path), format_args!("{:.0}", done * 100.0), more))
    }
}
