//! La secuencia de un plato de remezcla: grabarla, repetirla y verla.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Rect, Sense, Stroke, pos2, vec2};

use super::{App, deck::Row, keys::Action, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    engine::Command,
    remix::{CELLS, COLUMNS, Shot},
    sequence::{LENGTHS, Sequence, Stage},
};

/// Lo que ocupan los botones, y lo mínimo para dibujar además los lanzamientos.
pub(super) const BUTTONS: f32 = 116.0;
const DRAWING: f32 = 50.0;

impl App {
    fn sequence_stage(&self, deck: usize) -> Stage {
        self.remote.shared.decks[deck].sequence.stage()
    }

    /// El sonido de una celda, listo para lanzarlo.
    pub(super) fn shot(&self, deck: usize, column: usize, cell: usize) -> Option<Shot> {
        let d = &self.decks[deck];
        let found = d.remix.as_ref()?.set.cells[column][cell].as_ref()?;
        Some(Shot { cell, sound: found.sound.clone(), play: found.play(d.auto_gain, d.key) })
    }

    /// Lleva al motor la secuencia que venía con el conjunto.
    pub(super) fn send_sequence(&mut self, deck: usize) {
        let Some((length, steps)) = self.decks[deck].remix.as_ref().and_then(|s| s.set.sequence.clone()) else { return };
        let sequence = Sequence::from_steps(length, &steps, |column, cell| self.shot(deck, column, cell));
        self.send(Command::Sequence { deck, sequence: Some(Box::new(sequence)) });
    }

    /// Cuando termina de grabarse algo, pasa a formar parte del conjunto.
    pub(super) fn keep_sequence(&mut self, deck: usize) {
        let state = &self.remote.shared.decks[deck].sequence;
        let stage = state.stage();
        let Some(s) = &mut self.decks[deck].remix else { return };
        let before = std::mem::replace(&mut s.sequencing, stage);
        if before.recording() && !stage.recording() && stage != Stage::Empty {
            s.set.sequence = Some((state.length.get(), state.steps().collect()));
            self.touch(deck);
        }
    }

    /// El botón REC. Sin secuencia, la prepara; con una, graba encima durante una vuelta.
    pub(super) fn record_sequence(&mut self, deck: usize) {
        let Some(length) = self.decks[deck].remix.as_ref().map(|s| s.beats) else { return };
        match self.sequence_stage(deck) {
            Stage::Empty => {
                let sequence = Some(Box::new(Sequence::new(length as f64)));
                self.send(Command::Sequence { deck, sequence });
            }
            Stage::Armed | Stage::First => self.send(Command::Sequence { deck, sequence: None }),
            Stage::Over => self.send(Command::DubSequence { deck, on: false }),
            stage => {
                if stage == Stage::Stopped {
                    self.send(Command::RunSequence { deck, on: true });
                }
                self.send(Command::DubSequence { deck, on: true });
            }
        }
    }

    pub(super) fn toggle_sequence(&mut self, deck: usize) {
        match self.sequence_stage(deck) {
            Stage::Stopped => self.send(Command::RunSequence { deck, on: true }),
            Stage::Playing | Stage::Over => self.send(Command::RunSequence { deck, on: false }),
            _ => {}
        }
    }

    fn delete_sequence(&mut self, deck: usize) {
        self.send(Command::Sequence { deck, sequence: None });
        if let Some(s) = &mut self.decks[deck].remix {
            s.set.sequence = None;
        }
        self.touch(deck);
    }

    /// Celdas de una columna que suenan, esperan o están en la secuencia.
    pub(super) fn cells_in_use(&self, deck: usize, column: usize) -> Vec<usize> {
        let state = &self.remote.shared.decks[deck];
        let own = &state.columns[column];
        let mut all = vec![own.cell.load(Relaxed), own.next.load(Relaxed)];
        all.extend(state.sequence.steps().filter(|s| s.column == column).filter_map(|s| s.cell));
        all.retain(|cell| *cell < CELLS);
        all.sort_unstable();
        all.dedup();
        all
    }

    /// REC, PLAY, duración, lo grabado y borrar.
    pub(super) fn sequence_row(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let shared = self.remote.shared.clone();
        let state = &shared.decks[deck].sequence;
        let stage = state.stage();
        let mut row = Row { rect, gap: 4.0 };
        let made = matches!(stage, Stage::Playing | Stage::Over | Stage::Stopped);

        let help = match stage {
            Stage::Empty => tr("Grabar una secuencia. Empieza con el primer sonido que lances y luego se repite sola"),
            Stage::Armed => tr("Esperando el primer sonido. Pulsa para dejarlo"),
            Stage::First => tr("Grabando. Pulsa para dejarlo sin guardar nada"),
            Stage::Over => tr("Dejar de grabar encima"),
            _ => tr("Grabar encima durante una vuelta"),
        };
        let help = format!("{help}{}", self.key_of(Action::LoopIn));
        let face = row.left(24.0);
        let on = stage.recording();
        if pressed(&plain(ui, face, "", on, ACCENT).on_hover_text(help)) {
            self.record_sequence(deck);
        }
        let ink = if on { BACKGROUND } else { ACCENT };
        if stage == Stage::Armed {
            ui.painter().circle_stroke(face.center(), 5.0, Stroke::new(2.0, ink));
        } else {
            ui.painter().circle_filled(face.center(), 5.0, ink);
        }

        let face = row.left(24.0);
        if made {
            let help = trf!("Repetir la secuencia o pararla{}", self.key_of(Action::LoopOut));
            if pressed(&plain(ui, face, "", stage.playing(), GREEN).on_hover_text(help)) {
                self.toggle_sequence(deck);
            }
        }
        let ink = if !made { LINE } else if stage.playing() { BACKGROUND } else { TEXT };
        play_icon(ui.painter(), face.center(), 10.0, stage.playing(), ink);

        let gone = row.right(18.0);
        if made {
            let response = ui.allocate_rect(gone, Sense::click()).on_hover_text(tr("Borrar la secuencia"));
            let ink = if response.hovered() { ACCENT } else { DIM };
            for side in [-4.0, 4.0] {
                let ends = [gone.center() + vec2(-4.0, -side), gone.center() + vec2(4.0, side)];
                ui.painter().line_segment(ends, Stroke::new(1.5, ink));
            }
            if response.clicked() {
                self.delete_sequence(deck);
            }
        }

        let place = row.left(30.0);
        let Some(s) = &mut self.decks[deck].remix else { return };
        let length = if stage == Stage::Empty { s.beats as f64 } else { state.length.get() };
        if stage == Stage::Empty {
            let help = tr("Golpes que durará la secuencia. Cada clic la dobla, y con el botón derecho se vuelve atrás");
            let response = plain(ui, place, &s.beats.to_string(), false, TEXT).on_hover_text(help);
            let i = LENGTHS.iter().position(|l| *l == s.beats).unwrap_or(0);
            if response.clicked() {
                s.beats = LENGTHS[(i + 1) % LENGTHS.len()];
            } else if response.secondary_clicked() {
                s.beats = LENGTHS[(i + LENGTHS.len() - 1) % LENGTHS.len()];
            }
        } else {
            ui.painter().text(place.center(), Align2::CENTER_CENTER, format!("{length:.0}"), font(12.5), DIM);
        }
        let done = (state.position.get() / length).clamp(0.0, 1.0) as f32;
        let moving = on || stage.playing();
        let color = if on { ACCENT } else { GREEN };

        let well = row.rect.shrink2(vec2(2.0, 3.0));
        if well.width() < DRAWING {
            if moving {
                let bar = place.with_min_y(place.bottom() - 2.0);
                ui.painter().rect_filled(bar.with_max_x(bar.left() + bar.width() * done), 0.0, color);
            }
            return;
        }
        // Una línea por columna, con una marca en cada lanzamiento.
        let p = ui.painter().with_clip_rect(well);
        p.rect_filled(well, 2.0, WELL);
        if !made && !on {
            let text = if stage == Stage::Armed { tr("Lanza un sonido") } else { tr("Sin secuencia") };
            line(&p, well.shrink2(vec2(6.0, 0.0)), text, 10.5, DIM);
            return;
        }
        let bars = (length / 4.0) as usize;
        for bar in 1..bars {
            let x = well.left() + well.width() * bar as f32 / bars as f32;
            p.vline(x, well.y_range(), Stroke::new(1.0, RAISED));
        }
        let height = well.height() / COLUMNS as f32;
        for step in state.steps() {
            let x = well.left() + (step.at / length) as f32 * (well.width() - 4.0);
            let mark = Rect::from_min_size(pos2(x, well.top() + step.column as f32 * height + 0.5), vec2(4.0, height - 1.0));
            if step.cell.is_some() {
                p.rect_filled(mark, 0.0, DECK[deck]);
            } else {
                p.rect_stroke(mark, 0.0, Stroke::new(1.0, DIM), egui::StrokeKind::Inside);
            }
        }
        if moving {
            p.vline(well.left() + well.width() * done, well.y_range(), Stroke::new(1.5, color));
        }
    }
}
