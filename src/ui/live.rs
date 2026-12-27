//! Plato de entrada en directo: un micrófono, un instrumento u otro reproductor, con su canal
//! de la mesa y sus efectos.

use std::collections::VecDeque;

use eframe::egui::{self, Align2, ComboBox, Rect, Stroke, pos2, vec2};

use super::{App, deck::Row, inside, keys::Action, theme::*, widgets::*};
use crate::{
    audio::{Audio, DeviceInfo, Pair},
    engine::{Command, DECKS},
};

/// Niveles que se recuerdan para dibujarlos.
const MEMORY: usize = 240;
/// Segundos entre uno y otro.
const EVERY: f32 = 1.0 / 40.0;

#[derive(Default)]
pub(super) struct LiveInput {
    devices: Vec<DeviceInfo>,
    /// Por qué no se ha podido abrir.
    problem: Option<String>,
    /// Últimos niveles, y el que se está formando.
    levels: VecDeque<f32>,
    peak: f32,
    elapsed: f32,
}

fn pair_name((left, right): Pair) -> String {
    if left == right { format!("Canal {}", left + 1) } else { format!("Canales {} y {}", left + 1, right + 1) }
}

/// Lo que se puede elegir en una entrada con tantos canales: de dos en dos, o uno solo.
fn pairs(channels: usize) -> Vec<Pair> {
    let twos = (0..channels / 2).map(|i| (i * 2, i * 2 + 1));
    twos.chain((0..channels).map(|i| (i, i))).collect()
}

impl App {
    pub(super) fn has_live(&self) -> bool {
        self.decks.iter().any(|d| d.live)
    }

    /// Convierte el plato en uno de entrada, cerrado.
    pub(super) fn make_live(&mut self, deck: usize) {
        if self.decks[deck].live || !self.at_rest(deck) {
            return;
        }
        self.clear_deck(deck);
        self.decks[deck].live = true;
        self.send(Command::Live { deck });
        self.send_gain(deck);
        if self.audio.input().is_none() {
            self.open_input();
        }
    }

    /// El micrófono solo se escucha mientras hay un plato de entrada.
    pub(super) fn keep_input(&mut self) {
        if !self.has_live() && self.audio.input().is_some() {
            self.audio.close_input();
            self.send(Command::LiveInput(None));
        }
    }

    pub(super) fn open_input(&mut self) {
        self.input.devices = Audio::inputs();
        self.input.levels.clear();
        let device = self.settings.input.clone();
        let result = self.audio.open_input(device.as_deref(), self.settings.input_pair, self.settings.buffer);
        let receiver = match result {
            Ok(receiver) => {
                self.input.problem = None;
                Some(Box::new(receiver))
            }
            Err(error) => {
                self.input.problem = Some(error);
                None
            }
        };
        self.send(Command::LiveInput(receiver));
    }

    /// Apunta el nivel que llega. Devuelve si hay algo que dibujar.
    pub(super) fn watch_input(&mut self, dt: f32) -> bool {
        if self.audio.input().is_none() {
            return false;
        }
        let input = &mut self.input;
        input.peak = input.peak.max(self.remote.shared.live_level.get());
        input.elapsed += dt;
        while input.elapsed > EVERY {
            input.elapsed -= EVERY;
            input.levels.push_back(input.peak);
            input.peak = 0.0;
        }
        while input.levels.len() > MEMORY {
            input.levels.pop_front();
        }
        true
    }

    /// Las teclas de una pista no hacen nada en un plato de entrada.
    pub(super) fn live_ignores(&self, deck: usize, action: Action) -> bool {
        use Action::*;
        self.decks[deck].live
            && matches!(
                action,
                Cue(_) | CuePlay | Hot(_) | LoopIn | LoopOut | ToggleLoop | HalveLoop | DoubleLoop | Reverse | Flux
                    | Stems | MutePart(_) | Slower | Faster | TempoDown | TempoUp | TempoReset | Sync | LeadTempo
                    | Keylock | EditGrid | Back | Forward
            )
    }

    pub(super) fn live_deck(&mut self, ui: &mut egui::Ui, area: Rect, bar: Rect, deck: usize) {
        let color = DECK[deck];
        let on = self.playing(deck);
        let name = self.audio.input().map(|i| i.name.clone());
        let head = area.with_max_y(area.top() + 22.0).with_max_x(area.right() - 58.0);
        let used = line(ui.painter(), head, "Entrada en directo", 15.0, TEXT) + 10.0;
        line(ui.painter(), head.with_min_x(head.left() + used), name.as_deref().unwrap_or(""), 12.5, DIM);

        // Lo que llega, esté abierta o no: así se puede ajustar antes de que lo oiga nadie.
        let foot = area.with_min_y(area.bottom() - 22.0);
        let well = Rect::from_min_max(pos2(area.left(), head.bottom() + 6.0), pos2(area.right(), bar.top() - 5.0));
        let p = ui.painter().with_clip_rect(well);
        p.rect_filled(well, 2.0, WELL);
        let help = match (&self.input.problem, on) {
            (Some(problem), _) => Some(format!("{problem}.")),
            (None, false) => Some("Cerrada. Pulsa PLAY para que suene. Si el micrófono oye los altavoces, pitará.".into()),
            _ => None,
        };
        let middle = well.center().y;
        p.hline(well.x_range(), middle, Stroke::new(1.0, RAISED));
        let step = well.width() / MEMORY as f32;
        for (i, level) in self.input.levels.iter().rev().enumerate() {
            let x = well.right() - (i as f32 + 0.5) * step;
            let half = level.min(1.0).sqrt() * (well.height() / 2.0 - 4.0);
            let ink = match (*level >= 0.99, on) {
                (true, _) => ACCENT,
                (_, true) => color,
                (_, false) => LINE,
            };
            p.vline(x, middle - half..=middle + half, Stroke::new((step * 0.7).max(1.0), ink));
        }
        if let Some(help) = help {
            let place = Rect::from_min_size(well.left_top() + vec2(10.0, 8.0), vec2(well.width() - 20.0, 18.0));
            line(&p, place, &help, 12.5, if self.input.problem.is_some() { ACCENT } else { TEXT });
        }

        ui.painter().rect_filled(bar, 0.0, BAR);
        let mut row = Row { rect: bar.shrink2(vec2(8.0, 3.0)), gap: 8.0 };
        let cell = row.left(56.0);
        let play = button(ui, cell, "", on, GREEN).on_hover_text("Abrir o cerrar la entrada");
        play_icon(ui.painter(), cell.center(), 14.0, on, if on { BACKGROUND } else { TEXT });
        if pressed(&play) {
            self.toggle_play(deck);
        }
        ui.painter().text(row.rect.left_center(), Align2::LEFT_CENTER, if on { "Abierta" } else { "Cerrada" }, font(12.5), DIM);

        let mut row = Row { rect: foot, gap: 6.0 };
        let menu = |ui: &mut egui::Ui, id: &str, place: Rect, shown: String, add: &mut dyn FnMut(&mut egui::Ui)| {
            inside(ui, place, &format!("{id} {deck}"), |ui| {
                ui.spacing_mut().interact_size.y = place.height();
                ui.style_mut().override_font_id = Some(font(12.0));
                ComboBox::from_id_salt(id).width(place.width()).selected_text(shown).truncate().show_ui(ui, |ui| add(ui));
            });
        };
        let channels = self.audio.input().map_or(0, |i| i.channels);
        let chosen = self.settings.input_pair;
        let (mut device, mut pair) = (self.settings.input.clone(), chosen);
        let again = button(ui, row.right(58.0), "Buscar", false, TEXT).on_hover_text("Volver a buscar entradas de sonido");
        let place = row.right(118.0);
        if channels > 1 {
            menu(ui, "canales", place, pair_name(chosen), &mut |ui| {
                for option in pairs(channels) {
                    ui.selectable_value(&mut pair, option, pair_name(option));
                }
            });
        }
        let usual = "La predeterminada del sistema";
        let known = |id: &String| self.input.devices.iter().find(|d| d.id == *id).map(|d| d.name.clone());
        let shown = self.settings.input.as_ref().map_or(usual.into(), |id| known(id).unwrap_or("No conectada".into()));
        menu(ui, "entrada", row.rect, shown, &mut |ui| {
            ui.selectable_value(&mut device, None, usual);
            for option in &self.input.devices {
                ui.selectable_value(&mut device, Some(option.id.clone()), &option.name);
            }
        });
        if device != self.settings.input || pair != chosen {
            if device != self.settings.input {
                // Los canales de una entrada no valen para otra.
                pair = (0, 1);
            }
            (self.settings.input, self.settings.input_pair) = (device, pair);
            self.settings.save();
            self.open_input();
        } else if again.clicked() {
            self.open_input();
        }
    }

    /// Se ha desenchufado la entrada.
    pub(super) fn check_input(&mut self) {
        if self.audio.take_input_failure() {
            for deck in 0..DECKS {
                if self.decks[deck].live {
                    self.send(Command::Play { deck, on: false });
                }
            }
            self.audio.close_input();
            self.send(Command::LiveInput(None));
            self.input.problem = Some("Se ha desconectado. Cuando vuelva, pulsa Buscar".into());
            self.say("Se ha desconectado la entrada en directo.");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_ofrecen_los_canales_que_tiene_la_entrada() {
        assert_eq!(pairs(1), [(0, 0)]);
        assert_eq!(pairs(2), [(0, 1), (0, 0), (1, 1)]);
        assert_eq!(pairs(4).len(), 6);
        assert_eq!([pair_name((2, 3)), pair_name((1, 1))], ["Canales 3 y 4", "Canal 2"]);
    }
}
