//! Un plato: información, vista general, transporte y tempo.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Rect, Stroke, StrokeKind, pos2, vec2};

use super::{App, NUDGE, keys::Holder, TEMPO_RANGES, theme::*, wave, widgets::*};
use crate::engine::Command;

/// Pista arrastrada desde la lista.
pub(super) struct Dragged(pub std::path::PathBuf);

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0);
    format!("{:02}:{:04.1}", (s / 60.0) as u32, (s % 60.0 * 10.0).floor() / 10.0)
}

impl App {
    pub(super) fn deck(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let color = DECK[deck];
        // El fondo recibe las pistas que se sueltan encima.
        let back = ui.interact(rect, ui.scope_id().with(("plato", deck)), egui::Sense::hover());
        ui.painter().rect_filled(rect, 4.0, PANEL);
        let pointed = ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.primary_pressed());
        if pointed {
            self.focus = deck;
        }
        if self.focus == deck {
            let stroke = Stroke::new(1.0, color.gamma_multiply(0.7));
            ui.painter().rect_stroke(rect, 4.0, stroke, StrokeKind::Inside);
        }
        if back.dnd_hover_payload::<Dragged>().is_some() {
            ui.painter().rect_stroke(rect, 4.0, Stroke::new(2.0, color), StrokeKind::Inside);
        }
        if let Some(dragged) = back.dnd_release_payload::<Dragged>() {
            self.focus = deck;
            self.load(ui.ctx(), deck, dragged.0.clone());
        }

        let area = rect.shrink(8.0);
        // El tempo va siempre en el borde exterior.
        let left_side = deck % 2 == 0;
        let tempo_width = 52.0;
        let (tempo, body) = if left_side {
            (
                area.with_max_x(area.left() + tempo_width),
                area.with_min_x(area.left() + tempo_width + 10.0),
            )
        } else {
            (
                area.with_min_x(area.right() - tempo_width),
                area.with_max_x(area.right() - tempo_width - 10.0),
            )
        };
        self.tempo(ui, tempo, deck);

        // Cabecera: letra, título y tiempos.
        let head = body.with_max_y(body.top() + 38.0);
        let badge = Rect::from_min_size(head.min, vec2(30.0, 34.0));
        ui.painter().rect_filled(badge, 3.0, color);
        ui.painter().text(badge.center(), Align2::CENTER_CENTER, LETTER[deck], font(20.0), BACKGROUND);
        let track = self.decks[deck].track.clone();
        let times = 86.0;
        let text = Rect::from_min_max(
            pos2(badge.right() + 8.0, head.top()),
            pos2(head.right() - times - 8.0, badge.bottom()),
        );
        let title = ui
            .allocate_rect(text, egui::Sense::click())
            .on_hover_text("Pulsa para elegir un archivo");
        if title.clicked() {
            self.pick(ui.ctx(), Some(deck));
        }
        let (upper, lower) = text.split_top_bottom_at_fraction(0.54);
        let (first, second) = match (&self.decks[deck].loading, &track) {
            (Some(name), _) => (name.as_str(), "Cargando…"),
            (None, Some(t)) => (t.title.as_str(), t.artist.as_str()),
            (None, None) => ("Vacío", "Arrastra una pista"),
        };
        let ink = if track.is_some() && title.hovered() { color } else { TEXT };
        line(ui.painter(), upper, first, 15.5, ink);
        line(ui.painter(), lower, second, 12.0, DIM);

        let view = self.view(deck);
        if let Some(track) = &track {
            let rate = track.sample_rate as f64;
            let right = head.right();
            let elapsed = clock(view.position / rate);
            let remaining = format!("-{}", clock((track.seconds() - view.position / rate) / view.tempo.max(0.05)));
            let p = ui.painter();
            p.text(pos2(right, upper.center().y), Align2::RIGHT_CENTER, elapsed, digits(17.0), TEXT);
            p.text(pos2(right, lower.center().y), Align2::RIGHT_CENTER, remaining, digits(12.0), DIM);
        }

        // Transporte, abajo.
        let bar_height = if body.height() > 200.0 { 56.0 } else { 40.0 };
        let bar = body.with_min_y(body.bottom() - bar_height);
        let mut overview = Rect::from_min_max(
            pos2(body.left(), head.bottom() + 4.0),
            pos2(body.right(), bar.top() - 8.0),
        );
        if !self.settings.waves_together {
            let (wave, rest) = overview.split_top_bottom_at_fraction(0.68);
            self.scrolling_wave(ui, wave.with_max_y(wave.bottom() - 4.0), deck);
            overview = rest;
        }
        match &track {
            Some(track) => {
                if let Some(frame) = wave::overview(ui, overview, deck, track, &view) {
                    self.decks[deck].position = frame;
                    self.send(Command::Seek { deck, frame });
                }
            }
            None => {
                ui.painter().rect_filled(overview, 2.0, WELL);
            }
        }

        let playing = self.playing(deck);
        let previewing = self.remote.shared.decks[deck].previewing.load(Relaxed);
        let cell = |i: f32, w: f32| {
            Rect::from_min_size(pos2(bar.left() + i, bar.top()), vec2(w, bar_height))
        };
        let wide = (bar.width() * 0.24).clamp(64.0, 120.0);
        let cue = button(ui, cell(0.0, wide), "CUE", self.decks[deck].cue_holder.is_some(), YELLOW)
            .on_hover_text("Parado: fija el punto. En el punto: suena mientras lo mantienes. Sonando: vuelve y para.");
        if pressed(&cue) {
            self.press_cue(deck, Holder::Mouse);
        }
        let on = playing && !previewing;
        let play_rect = cell(wide + 6.0, wide);
        let play = button(ui, play_rect, "", on, GREEN);
        play_icon(ui.painter(), play_rect.center(), 17.0, on, if on { BACKGROUND } else { TEXT });
        if pressed(&play) {
            self.toggle_play(deck);
        }

        // Empujones para cuadrar a oído.
        let small = 44.0;
        let start = bar.width() - small * 2.0 - 4.0;
        let mut nudge = if self.focus == deck { self.key_nudge } else { 0.0 };
        for (i, (label, amount)) in [("−", -NUDGE), ("+", NUDGE)].into_iter().enumerate() {
            let r = button(ui, cell(start + i as f32 * (small + 4.0), small), label, nudge == amount, color)
                .on_hover_text("Mantén pulsado para frenar o acelerar un momento");
            if r.is_pointer_button_down_on() {
                nudge = amount;
            }
        }
        self.set_nudge(deck, nudge);
    }

    fn tempo(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let percent = (self.decks[deck].ratio() - 1.0) * 100.0;
        ui.painter().text(
            pos2(rect.center().x, rect.top() + 8.0),
            Align2::CENTER_CENTER,
            format!("{percent:+.2}"),
            digits(12.0),
            if percent == 0.0 { DIM } else { TEXT },
        );
        let range = Rect::from_min_max(pos2(rect.left(), rect.bottom() - 20.0), rect.max);
        let label = format!("±{:.0} %", TEMPO_RANGES[self.decks[deck].range]);
        if button(ui, range, &label, false, TEXT).on_hover_text("Cambia el margen").clicked() {
            // Se conserva la velocidad actual siempre que quepa en el margen nuevo.
            let d = &mut self.decks[deck];
            d.range = (d.range + 1) % TEMPO_RANGES.len();
            d.tempo = (percent / TEMPO_RANGES[d.range]).clamp(-1.0, 1.0);
            self.send_tempo(deck);
        }
        let slot = Rect::from_min_max(
            pos2(rect.center().x - 17.0, rect.top() + 18.0),
            pos2(rect.center().x + 17.0, range.top() - 6.0),
        );
        // Como en un plato: hacia abajo va más rápido.
        let mut v = (0.5 - self.decks[deck].tempo / 2.0) as f32;
        if fader(ui, slot, Axis::Vertical, &mut v, Some(0.5), DECK[deck]) {
            self.decks[deck].tempo = 1.0 - 2.0 * v as f64;
            self.send_tempo(deck);
        }
    }
}
