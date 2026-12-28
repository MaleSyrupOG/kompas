//! Panel de la grabadora de bucles. Ocupa el sitio de la última fila de efectos; se cambia de
//! uno a otra en el borde izquierdo.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Color32, ComboBox, CursorIcon, Rect, Shape, Stroke, pos2, vec2};

use super::{App, favorites::carry, inside, keys::Action, remix::kind_icon, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    engine::Command,
    looper::{BEATS, PEAKS, Reel, Source, Stage},
    sets::Cell,
};

/// Ancho del borde donde se elige entre efectos y grabadora.
pub(super) const EDGE: f32 = 20.0;
const COLOR: Color32 = GREEN;

/// Se arrastra el bucle.
pub(super) struct LoopGrip;

pub(super) struct LoopBox {
    pub source: Source,
    pub mix: f32,
}

impl Default for LoopBox {
    fn default() -> Self {
        Self { source: Source::Main, mix: 0.5 }
    }
}

fn source_name(source: Source) -> String {
    match source {
        Source::Main => tr("Mezcla").into(),
        Source::Phones => tr("Auriculares").into(),
        Source::Deck(deck) => trf!("Canal {}", LETTER[deck]),
    }
}

impl App {
    fn loop_stage(&self) -> Stage {
        self.remote.shared.looper.stage()
    }

    /// Algo se mueve en la grabadora.
    pub(super) fn looping(&self) -> bool {
        let state = &self.remote.shared.looper;
        match state.stage() {
            Stage::Empty => false,
            Stage::Ready => state.playing.load(Relaxed) || state.dubbing.load(Relaxed),
            _ => true,
        }
    }

    pub(super) fn record_loop(&mut self) {
        let rate = self.audio.opened.as_ref().map_or(48_000, |o| o.sample_rate);
        let beats = self.settings.loop_beats;
        let bpm = self.remote.shared.pace.get() as f64;
        let reel = (self.loop_stage() == Stage::Empty).then(|| Reel::for_beats(beats, bpm, rate));
        self.send(Command::LoopRecord { reel, beats });
    }

    pub(super) fn toggle_loop_play(&mut self) {
        let on = !self.remote.shared.looper.playing.load(Relaxed);
        self.send(Command::LoopPlay(on));
    }

    /// Lleva una copia del bucle a una celda de un plato de remezcla.
    pub(super) fn drop_loop(&mut self, deck: usize, at: (usize, usize)) {
        let state = &self.remote.shared.looper;
        if state.stage() != Stage::Ready {
            return;
        }
        let (frames, rate, beats) = (state.frames.load(Relaxed), state.rate.get(), state.beats.get());
        let name = match self.looper.source {
            Source::Main => tr("Bucle de la mezcla").into(),
            Source::Phones => tr("Bucle de los auriculares").into(),
            Source::Deck(deck) => trf!("Bucle del canal {}", LETTER[deck]),
        };
        let (out, copy) = rtrb::RingBuffer::new(frames);
        self.send(Command::LoopCopy(out));
        self.fetch(deck, at, move || Cell::from_loop(&name, copy, frames, rate as u32, beats as f64));
    }

    /// Los dos botones del borde: efectos o grabadora.
    pub(super) fn panel_switch(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let shown = self.settings.loop_panel;
        let (top, bottom) = rect.split_top_bottom_at_fraction(0.5);
        let help = tr("Unidades de efectos");
        if pressed(&button(ui, top.with_max_y(top.bottom() - 1.0), "FX", !shown, TEXT).on_hover_text(help)) {
            self.show_loop_panel(false);
        }
        let place = bottom.with_min_y(bottom.top() + 1.0);
        let help = tr("Grabadora de bucles");
        if pressed(&button(ui, place, "", shown, TEXT).on_hover_text(help)) {
            self.show_loop_panel(true);
        }
        // Con el panel cerrado, el dibujo avisa de que hay un bucle en marcha.
        let ink = match self.loop_stage() {
            Stage::Waiting | Stage::Recording => ACCENT,
            Stage::Ready if self.remote.shared.looper.playing.load(Relaxed) => COLOR,
            _ if shown => BACKGROUND,
            _ => TEXT,
        };
        if shown && ink == COLOR {
            ui.painter().rect_filled(place, 3.0, COLOR);
        }
        kind_icon(ui.painter(), place.center(), true, if shown && ink == COLOR { BACKGROUND } else { ink });
    }

    pub(super) fn show_loop_panel(&mut self, on: bool) {
        if self.settings.loop_panel != on {
            self.settings.loop_panel = on;
            self.settings.save();
        }
    }

    /// Mandos, a la izquierda de la mesa.
    pub(super) fn loop_controls(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let area = rect.shrink2(vec2(8.0, 5.0));
        let state = self.remote.shared.clone();
        let state = &state.looper;
        let stage = state.stage();
        let mut x = area.left();
        let mut place = |width: f32| {
            let cell = Rect::from_min_size(pos2(x, area.top()), vec2(width, area.height()));
            x += width + 6.0;
            cell
        };

        let cell = place(52.0);
        let dial = Rect::from_center_size(pos2(cell.center().x, cell.top() + 17.0), vec2(33.0, 33.0));
        let (changed, response) = knob_from(ui, dial, &mut self.looper.mix, 0.5, 0.5, COLOR);
        response.on_hover_text(tr("A la izquierda se oye solo la mezcla, y a la derecha, solo el bucle"));
        ui.painter().text(pos2(cell.center().x, cell.top() + 42.0), Align2::CENTER_CENTER, "D/W", font(9.5), DIM);
        if changed {
            self.send(Command::LoopMix(self.looper.mix));
        }

        let cell = place(128.0);
        let row = |i: f32| Rect::from_min_size(cell.min + vec2(0.0, i * 28.0), vec2(cell.width(), 24.0));
        let mut source = self.looper.source;
        inside(ui, row(0.0), "origen del bucle", |ui| {
            ui.spacing_mut().interact_size.y = 24.0;
            ui.style_mut().override_font_id = Some(font(12.0));
            ComboBox::from_id_salt("menu").width(cell.width()).selected_text(source_name(source)).show_ui(ui, |ui| {
                for option in Source::all().filter(|s| !matches!(s, Source::Deck(d) if !self.visible_decks().contains(d))) {
                    ui.selectable_value(&mut source, option, source_name(option));
                }
            })
            .response
            .on_hover_text(tr("Qué se graba. Un canal se graba antes de su volumen, así que puede estar bajado"));
        });
        if source != self.looper.source {
            self.looper.source = source;
            self.send(Command::LoopSource(source));
        }
        // Con un bucle hecho, su duración ya no se puede cambiar.
        let free = stage == Stage::Empty;
        let beats = if free { self.settings.loop_beats } else { state.beats.get() as u32 };
        let sizes = row(1.0);
        let width = sizes.width() / BEATS.len() as f32;
        for (i, option) in BEATS.into_iter().enumerate() {
            let chip = Rect::from_min_size(sizes.min + vec2(i as f32 * width, 0.0), vec2(width - 2.0, sizes.height()));
            let chosen = option == beats;
            if !free && !chosen {
                ui.painter().rect_filled(chip, 3.0, BAR);
                ui.painter().text(chip.center(), Align2::CENTER_CENTER, option.to_string(), font(12.0), LINE);
                continue;
            }
            let help = if free { tr("Golpes que dura el bucle") } else { tr("Golpes que dura. Para cambiarlo, borra el bucle") };
            if pressed(&button(ui, chip, &option.to_string(), chosen, COLOR).on_hover_text(help)) && free {
                self.settings.loop_beats = option;
                self.settings.save();
            }
        }

        let recording = matches!(stage, Stage::Waiting | Stage::Recording) || state.dubbing.load(Relaxed);
        let playing = state.playing.load(Relaxed);
        let (layered, undone) = (state.layered.load(Relaxed), state.undone.load(Relaxed));
        let ready = stage == Stage::Ready;
        let help = match stage {
            Stage::Empty => tr("Grabar. Empieza en el golpe, termina solo y se queda repitiendo"),
            Stage::Ready if recording => tr("Dejar de sumar"),
            Stage::Ready => tr("Sumar otra capa encima durante una vuelta"),
            _ => tr("Dejarlo sin guardar nada"),
        };
        let buttons = [
            ("REC", true, recording, format!("{help}{}", self.key_of(Action::LoopRecord))),
            ("PLAY", ready, playing, trf!("Oír el bucle o callarlo{}", self.key_of(Action::LoopPlay))),
            (
                if undone { tr("REHACER") } else { tr("DESHACER") },
                layered,
                false,
                format!("{}{}", if undone { tr("Volver a poner la última capa") } else { tr("Quitar la última capa") }, self.key_of(Action::LoopUndo)),
            ),
            (tr("BORRAR"), !free, false, tr("Borrar el bucle entero").to_string()),
        ];
        for (i, (name, usable, on, help)) in buttons.into_iter().enumerate() {
            let cell = place(56.0);
            let face = cell.with_max_y(cell.top() + 36.0);
            let color = if i == 0 { ACCENT } else { COLOR };
            let ink = if !usable { LINE } else if on { BACKGROUND } else { TEXT };
            if usable {
                if pressed(&button(ui, face, "", on, color).on_hover_text(help)) {
                    match i {
                        0 => self.record_loop(),
                        1 => self.toggle_loop_play(),
                        2 => self.send(Command::LoopUndo),
                        _ => self.send(Command::LoopDelete),
                    }
                }
            } else {
                ui.painter().rect_filled(face, 3.0, BAR);
            }
            let (p, center) = (ui.painter(), face.center());
            match i {
                0 => {
                    p.circle_filled(center, 7.0, if on { BACKGROUND } else { ACCENT });
                    if on {
                        p.rect_filled(Rect::from_center_size(center, vec2(5.0, 5.0)), 0.0, ACCENT);
                    }
                }
                1 => play_icon(p, center, 12.0, playing, ink),
                2 => turn_icon(p, center, if undone { 1.0 } else { -1.0 }, ink),
                _ => {
                    for side in [-1.0, 1.0] {
                        p.line_segment([center + vec2(-5.0, -5.0 * side), center + vec2(5.0, 5.0 * side)], Stroke::new(2.0, ink));
                    }
                }
            }
            p.text(pos2(cell.center().x, cell.top() + 47.0), Align2::CENTER_CENTER, name, font(9.5), DIM);
        }
    }

    /// La onda del bucle, a la derecha de la mesa.
    pub(super) fn loop_wave(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let well = rect.shrink2(vec2(8.0, 6.0));
        let state = self.remote.shared.clone();
        let state = &state.looper;
        let stage = state.stage();
        let response = ui.allocate_rect(well, egui::Sense::click_and_drag());
        let p = ui.painter().with_clip_rect(well);
        p.rect_filled(well, 2.0, WELL);
        let help = |text: &str| {
            line(&p, Rect::from_center_size(well.center(), vec2(well.width() - 20.0, 16.0)), text, 12.5, DIM);
        };
        match stage {
            Stage::Empty => return help(tr("Elige qué grabar y cuántos golpes, y pulsa REC.")),
            Stage::Waiting => return help(tr("Empieza en el próximo golpe…")),
            _ => {}
        }
        let beats = state.beats.get();
        for beat in 1..beats as usize {
            let x = well.left() + well.width() * beat as f32 / beats;
            p.vline(x, well.y_range(), Stroke::new(1.0, if beat.is_multiple_of(4) { LINE } else { RAISED }));
        }
        let position = state.position.get();
        let color = if stage == Stage::Recording {
            ACCENT
        } else if state.playing.load(Relaxed) {
            COLOR
        } else {
            DIM
        };
        let width = well.width() / PEAKS as f32;
        let loudest = state.peaks.iter().map(|p| p.get()).fold(0.25, f32::max);
        for (i, peak) in state.peaks.iter().enumerate() {
            let height = (peak.get() / loudest * (well.height() - 6.0)).max(1.0);
            if stage == Stage::Recording && i as f32 > position * PEAKS as f32 {
                break;
            }
            let center = pos2(well.left() + (i as f32 + 0.5) * width, well.center().y);
            p.rect_filled(Rect::from_center_size(center, vec2((width - 1.0).max(1.0), height)), 0.0, color);
        }
        let x = well.left() + well.width() * position.min(1.0);
        p.vline(x, well.y_range(), Stroke::new(2.0, TEXT));
        if state.dubbing.load(Relaxed) {
            p.rect_stroke(well, 2.0, Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
        }
        if stage == Stage::Ready {
            carry(ui, &response, &trf!("Bucle de {} golpes", beats));
            response.dnd_set_drag_payload(LoopGrip);
            response.on_hover_cursor(CursorIcon::Grab).on_hover_text(tr("Arrástralo a una celda de un plato de remezcla"));
        }
    }
}

/// Flecha que da la vuelta: hacia atrás (`-1`) o hacia delante (`1`).
fn turn_icon(painter: &egui::Painter, center: egui::Pos2, direction: f32, color: Color32) {
    let at = |x: f32, y: f32| center + vec2(x * direction, y);
    let arc = (0..=10).map(|i| {
        let a = -std::f32::consts::FRAC_PI_2 + i as f32 / 10.0 * std::f32::consts::PI;
        at(-2.0 - a.cos() * 4.5, 1.5 + a.sin() * 4.5)
    });
    let path = std::iter::once(at(3.0, -3.0)).chain(arc).chain([at(4.0, 6.0)]);
    painter.add(Shape::line(path.collect(), Stroke::new(1.8, color)));
    let head = vec![at(7.0, -3.0), at(2.0, -6.5), at(2.0, 0.5)];
    painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
}
