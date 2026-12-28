//! Ventana para retocar la rejilla de tiempos del plato activo.

use std::sync::Arc;

use eframe::egui::{self, DragValue, RichText};

use super::{App, theme::*};
use crate::language::tr;
use crate::{engine::Command, grid::Grid};

/// Golpes marcados a mano: posición de la pista en cada pulsación.
#[derive(Default)]
pub(super) struct Taps {
    deck: usize,
    frames: Vec<f64>,
}

impl Taps {
    /// Añade una pulsación. Con cuatro o más, devuelve la rejilla que mejor encaja.
    fn add(&mut self, deck: usize, frame: f64, rate: f64) -> Option<Grid> {
        let last = self.frames.last().copied().unwrap_or(f64::MIN);
        if deck != self.deck || frame <= last || frame - last > rate * 2.0 {
            self.frames.clear();
            self.deck = deck;
        }
        self.frames.push(frame);
        let n = self.frames.len() as f64;
        if n < 4.0 {
            return None;
        }
        // Recta por mínimos cuadrados: reparte la imprecisión de los dedos.
        let (mid, mean) = ((n - 1.0) / 2.0, self.frames.iter().sum::<f64>() / n);
        let (mut top, mut bottom) = (0.0, 0.0);
        for (i, f) in self.frames.iter().enumerate() {
            top += (i as f64 - mid) * (f - mean);
            bottom += (i as f64 - mid).powi(2);
        }
        let length = top / bottom;
        (length > rate * 0.2).then(|| Grid::constant(mean - mid * length, length))
    }
}

impl App {
    pub(super) fn edit_grid(&mut self, deck: usize, grid: Grid) {
        self.decks[deck].notes.grid = Some(grid.clone());
        self.save_notes(deck);
        let grid = Arc::new(grid);
        self.decks[deck].grid = Some(grid.clone());
        self.send(Command::Grid { deck, grid: Some(grid) });
    }

    /// La rejilla de una canción con candado se guarda, para que no se vuelva a detectar.
    pub(super) fn settle_grid(&mut self, deck: usize) {
        let d = &mut self.decks[deck];
        if d.path.as_deref().is_some_and(|path| self.library.is_locked(path))
            && d.notes.grid.is_none()
            && let Some(grid) = &d.grid
        {
            d.notes.grid = Some((**grid).clone());
            self.save_notes(deck);
        }
    }

    pub(super) fn grid_window(&mut self, ctx: &egui::Context) {
        let deck = self.grid_deck;
        let mut open = self.grid_open;
        egui::Window::new(tr("Rejilla"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([400.0, 580.0])
            .show(ctx, |ui| self.grid_controls(ui, deck));
        self.grid_open = open;
    }

    fn grid_controls(&mut self, ui: &mut egui::Ui, deck: usize) {
        ui.label(RichText::new(trf!("Plato {}", LETTER[deck])).font(font(15.0)).color(DECK[deck]));
        if let Some(own) = self.decks[deck].remix.as_ref().map(|s| s.set.bpm) {
            let mut bpm = own;
            ui.horizontal(|ui| {
                ui.label("BPM");
                ui.add(DragValue::new(&mut bpm).speed(0.01).range(40.0..=250.0).fixed_decimals(2));
                for (label, factor) in [("÷2", 0.5), ("×2", 2.0)] {
                    if ui.button(label).clicked() {
                        bpm *= factor;
                    }
                }
            });
            ui.label(RichText::new(tr("Es el tempo del plato cuando no sigue a otro.")).color(DIM));
            if bpm != own {
                self.set_base(deck, bpm);
            }
            return;
        }
        let Some(track) = self.decks[deck].track.clone() else {
            ui.label(tr("Carga una pista para ver su rejilla."));
            return;
        };
        if let Some(path) = self.decks[deck].path.clone().filter(|path| self.library.is_locked(path)) {
            ui.label(tr("Esta canción tiene el candado puesto: su rejilla no se toca."));
            if ui.button(tr("Quitar el candado")).clicked() {
                self.lock_song(&path, false);
            }
            return;
        }
        let rate = track.sample_rate as f64;
        let here = self.decks[deck].position;
        let mut edited = None;

        if let Some(grid) = self.decks[deck].grid.clone() {
            ui.horizontal(|ui| {
                let bpm = grid.bpm_at(here, track.sample_rate);
                let mut value = bpm;
                ui.label("BPM");
                let field = DragValue::new(&mut value).speed(0.01).range(40.0..=250.0).fixed_decimals(2);
                if ui.add(field).changed() && value != bpm {
                    edited = Some(grid.with_tempo(value / bpm, here));
                }
                if ui.button("÷2").clicked() {
                    edited = Some(grid.scaled(0.5, here));
                }
                if ui.button("×2").clicked() {
                    edited = Some(grid.scaled(2.0, here));
                }
            });
            if !grid.is_constant() {
                ui.horizontal(|ui| {
                    ui.label(trf!("Tempo variable, {} tramos", grid.markers().len() - 1));
                    if ui.button(tr("Usar tempo fijo")).clicked() {
                        edited = Some(Grid::constant(
                            grid.frame_at((grid.beat_at(here) / 4.0).round() * 4.0),
                            grid.beat_length(here),
                        ));
                    }
                });
            }
            ui.horizontal(|ui| {
                ui.label(tr("Mover"));
                for ms in [-10.0, -1.0, 1.0, 10.0] {
                    if ui.button(format!("{ms:+.0} ms")).clicked() {
                        edited = Some(grid.shifted(ms / 1000.0 * rate));
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui.button(tr("Aquí hay un golpe")).clicked() {
                    edited = Some(grid.shifted(here - grid.nearest_beat(here)));
                }
                if ui.button(tr("Aquí empieza el compás")).clicked() {
                    edited = Some(grid.with_bar_at(here));
                }
            });
        } else {
            ui.label(tr("No se ha encontrado un ritmo claro. Puedes marcarlo tú."));
        }
        ui.horizontal(|ui| {
            let tap = ui.button(tr("Marcar el ritmo")).on_hover_text(tr("Con la pista sonando, pulsa al menos cuatro veces siguiendo el ritmo"));
            if super::widgets::pressed(&tap) && self.playing(deck) {
                let grid = self.taps.add(deck, self.remote.shared.decks[deck].position.get(), rate);
                edited = edited.take().or(grid);
            }
            if ui.button(tr("Volver a detectar")).clicked() {
                self.decks[deck].notes.grid = None;
                self.save_notes(deck);
                self.library.detect(deck, self.decks[deck].request, track.clone());
            }
        });
        ui.label(RichText::new(tr("Los retoques se guardan solos y no cambian tu archivo de música.")).color(DIM));
        if let Some(grid) = edited {
            self.edit_grid(deck, grid);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marcar_el_ritmo_promedia_las_pulsaciones() {
        let mut taps = Taps::default();
        let mut grid = None;
        for (i, slip) in [300.0, -250.0, 100.0, -150.0, 200.0, -200.0].iter().enumerate() {
            grid = taps.add(1, 10_000.0 + i as f64 * 22_050.0 + slip, 44_100.0);
        }
        let grid = grid.expect("seis pulsaciones bastan");
        assert!((grid.bpm_at(0.0, 44_100) - 120.0).abs() < 0.8);
        // Una pausa larga empieza una cuenta nueva.
        assert!(taps.add(1, 900_000.0, 44_100.0).is_none());
    }
}
