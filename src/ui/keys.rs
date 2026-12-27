//! Atajos de teclado. Todos salen de la tabla `BINDINGS`: la ayuda en pantalla
//! se genera de ella, y cambiar una tecla es cambiar una línea.

use eframe::egui::{self, Align2, Event, Key, vec2};

use super::{App, NUDGE, TEMPO_RANGES, theme::*};
use crate::engine::{Band, Command};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    // Sobre un plato concreto.
    Play(usize),
    Cue(usize),
    Focus(usize),
    // Sobre el plato activo.
    PlayHere,
    Slower,
    Faster,
    TempoDown,
    TempoUp,
    TempoReset,
    Sync,
    LeadTempo,
    Keylock,
    EditGrid,
    Kill(Band),
    Listen,
    Back,
    Forward,
    VolumeDown,
    VolumeUp,
    // Generales.
    FadeLeft,
    FadeRight,
    Previous,
    Next,
    Load,
    SnapCue,
    Help,
}

use Action::*;

pub(super) const BINDINGS: &[(Key, Action)] = &[
    (Key::Num1, Play(0)),
    (Key::Num2, Play(1)),
    (Key::Num3, Play(2)),
    (Key::Num4, Play(3)),
    (Key::Q, Cue(0)),
    (Key::W, Cue(1)),
    (Key::E, Cue(2)),
    (Key::R, Cue(3)),
    (Key::F1, Focus(0)),
    (Key::F2, Focus(1)),
    (Key::F3, Focus(2)),
    (Key::F4, Focus(3)),
    (Key::Space, PlayHere),
    (Key::A, Slower),
    (Key::S, Faster),
    (Key::Z, TempoDown),
    (Key::X, TempoUp),
    (Key::C, TempoReset),
    (Key::T, Sync),
    (Key::Y, LeadTempo),
    (Key::U, Keylock),
    (Key::L, EditGrid),
    (Key::D, Kill(Band::Low)),
    (Key::F, Kill(Band::Mid)),
    (Key::G, Kill(Band::High)),
    (Key::H, Listen),
    (Key::J, Back),
    (Key::K, Forward),
    (Key::V, VolumeDown),
    (Key::B, VolumeUp),
    (Key::ArrowLeft, FadeLeft),
    (Key::ArrowRight, FadeRight),
    (Key::ArrowUp, Previous),
    (Key::ArrowDown, Next),
    (Key::Enter, Load),
    (Key::N, SnapCue),
    (Key::F12, Help),
];

/// Quién mantiene pulsado CUE: solo lo suelta el mismo que lo apretó.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Holder {
    Mouse,
    Key(Key),
}

/// Líneas de la ayuda: acciones que se explican juntas.
const HELP: &[(&str, &[(&[Action], &str)])] = &[
    (
        "Cada plato (A, B, C, D)",
        &[
            (&[Play(0), Play(1), Play(2), Play(3)], "Reproducir o pausar"),
            (&[Cue(0), Cue(1), Cue(2), Cue(3)], "CUE: fijar el punto, volver a él o escucharlo"),
            (&[Focus(0), Focus(1), Focus(2), Focus(3)], "Elegir el plato activo"),
        ],
    ),
    (
        "Plato activo",
        &[
            (&[PlayHere], "Reproducir o pausar"),
            (&[Slower, Faster], "Frenar o acelerar mientras se mantiene"),
            (&[TempoDown, TempoUp], "Tempo, de 0,05 en 0,05 %. Con Mayús, de 0,5 en 0,5 %"),
            (&[TempoReset], "Tempo original"),
            (&[Sync, LeadTempo], "Sincronizar con el maestro. Hacerlo maestro"),
            (&[Keylock], "Conservar el tono al cambiar el tempo"),
            (&[EditGrid], "Retocar la rejilla de tiempos"),
            (&[Kill(Band::Low), Kill(Band::Mid), Kill(Band::High)], "Quitar graves, medios o agudos"),
            (&[VolumeDown, VolumeUp], "Bajar o subir el volumen"),
            (&[Listen], "Escuchar en los auriculares"),
            (&[Back, Forward], "Saltar 5 segundos atrás o adelante"),
        ],
    ),
    (
        "Mezcla y biblioteca",
        &[
            (&[FadeLeft, FadeRight], "Mover el crossfader. Con Mayús, de golpe hasta el extremo"),
            (&[Previous, Next], "Recorrer la lista de canciones"),
            (&[Load], "Cargar la canción elegida en el plato activo"),
            (&[SnapCue], "Ajustar los puntos CUE al golpe más cercano"),
            (&[Help], "Mostrar u ocultar esta ayuda"),
        ],
    ),
];

fn key_name(key: Key) -> String {
    match key {
        Key::Space => "Espacio".into(),
        Key::Enter => "Intro".into(),
        Key::ArrowLeft => "←".into(),
        Key::ArrowRight => "→".into(),
        Key::ArrowUp => "↑".into(),
        Key::ArrowDown => "↓".into(),
        other => other.name().into(),
    }
}

impl App {
    pub(super) fn keyboard(&mut self, ctx: &egui::Context) {
        // Suelta CUE cuando se levanta la tecla o el botón, o si la ventana pierde el foco.
        for deck in 0..self.decks.len() {
            let held = match self.decks[deck].cue_holder {
                None => continue,
                Some(Holder::Mouse) => ctx.input(|i| i.pointer.primary_down()),
                Some(Holder::Key(key)) => ctx.input(|i| i.focused && i.key_down(key)),
            };
            if !held {
                self.decks[deck].cue_holder = None;
                self.send(Command::Cue { deck, down: false });
            }
        }
        self.key_nudge = 0.0;

        let search = super::browser::search_id();
        let find = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F));
        if find {
            ctx.memory_mut(|m| m.request_focus(search));
            return;
        }
        // Solo el buscador puede quedarse el teclado: así un botón con foco no
        // se traga la barra espaciadora.
        if let Some(id) = ctx.memory(|m| m.focused()) {
            if id == search {
                return;
            }
            ctx.memory_mut(|m| m.surrender_focus(id));
        }

        let (shift, command, dt) = ctx.input(|i| {
            (i.modifiers.shift, i.modifiers.command || i.modifiers.alt, i.stable_dt.min(0.05))
        });
        if command {
            return;
        }
        for (key, action) in BINDINGS {
            let (presses, repeats, down) = ctx.input(|i| {
                let count = |again: bool| {
                    i.events
                        .iter()
                        .filter(|e| matches!(e, Event::Key { key: k, pressed: true, repeat, .. } if k == key && *repeat == again))
                        .count()
                };
                (count(false), count(true), i.key_down(*key))
            });
            let (first, hits) = (presses > 0, presses + repeats);
            if hits > 0 || down {
                self.act(*action, *key, first, hits, down, shift, dt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn act(&mut self, action: Action, key: Key, first: bool, hits: usize, down: bool, shift: bool, dt: f32) {
        let deck = self.focus;
        let visible = |app: &Self, d: usize| app.visible_decks().contains(&d);
        match action {
            Play(d) if first && visible(self, d) => self.toggle_play(d),
            Cue(d) if first && visible(self, d) => self.press_cue(d, Holder::Key(key)),
            Focus(d) if first && visible(self, d) => self.focus = d,
            PlayHere if first => self.toggle_play(deck),
            Slower if down => self.key_nudge = -NUDGE,
            Faster if down => self.key_nudge = NUDGE,
            TempoDown | TempoUp if hits > 0 => {
                let step = if shift { 0.5 } else { 0.05 } * hits as f64;
                let sign = if action == TempoUp { 1.0 } else { -1.0 };
                let d = &mut self.decks[deck];
                let reach = TEMPO_RANGES[d.range] / 100.0;
                d.ratio = (d.ratio + sign * step / 100.0).clamp(1.0 - reach, 1.0 + reach);
                self.send_tempo(deck);
            }
            TempoReset if first => {
                self.decks[deck].ratio = 1.0;
                self.send_tempo(deck);
            }
            Sync if first => self.toggle_sync(deck),
            LeadTempo if first => self.send(Command::Master { deck }),
            Keylock if first => self.toggle_keylock(deck),
            EditGrid if first => self.grid_open = !self.grid_open,
            SnapCue if first => self.toggle_snap(),
            Kill(band) if first => self.toggle_kill(deck, band),
            Listen if first => self.toggle_listen(deck),
            Back | Forward if hits > 0 => {
                let Some(track) = &self.decks[deck].track else { return };
                let jump = 5.0 * track.sample_rate as f64 * hits as f64;
                let now = self.remote.shared.decks[deck].position.get();
                let frame = (now + if action == Forward { jump } else { -jump }).max(0.0);
                self.send(Command::Seek { deck, frame });
            }
            VolumeDown | VolumeUp if down => {
                let sign = if action == VolumeUp { 1.0 } else { -1.0 };
                self.set_volume(deck, self.decks[deck].volume + sign * dt);
            }
            FadeLeft | FadeRight if down => {
                let sign = if action == FadeRight { 1.0 } else { -1.0 };
                self.set_crossfader(self.crossfader + sign * if shift { 1.0 } else { dt * 0.8 });
            }
            Previous if hits > 0 => self.move_selection(-(hits as isize)),
            Next if hits > 0 => self.move_selection(hits as isize),
            Load if first => match self.selected_path() {
                Some(path) => self.want_load = Some((deck, path)),
                None => self.say("Elige antes una canción de la lista con las flechas."),
            },
            Help if first => self.help_open = !self.help_open,
            _ => {}
        }
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.help_open;
        egui::Window::new("Teclado")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .default_width(520.0)
            .show(ctx, |ui| {
                for (title, lines) in HELP {
                    ui.add_space(4.0);
                    ui.label(egui::RichText::new(*title).font(font(15.0)).color(DECK[1]));
                    egui::Grid::new(title).num_columns(2).spacing([18.0, 5.0]).show(ui, |ui| {
                        for (actions, help) in *lines {
                            let keys: Vec<String> = actions
                                .iter()
                                .filter_map(|a| BINDINGS.iter().find(|(_, b)| a == b))
                                .map(|(key, _)| key_name(*key))
                                .collect();
                            ui.monospace(keys.join("  "));
                            ui.label(*help);
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "Ctrl+F busca en la lista y Esc sale del buscador.\n\
                         Con el ratón, doble clic devuelve un mando a su sitio y Mayús lo mueve más fino.",
                    )
                    .color(DIM),
                );
            });
        self.help_open = open;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_tecla_hace_una_sola_cosa_y_sale_en_la_ayuda() {
        for (i, (key, action)) in BINDINGS.iter().enumerate() {
            assert!(!BINDINGS[..i].iter().any(|(k, a)| k == key || a == action), "{key:?} repetida");
            let explained =
                HELP.iter().flat_map(|(_, lines)| *lines).any(|(acts, _)| acts.contains(action));
            assert!(explained, "{key:?} no aparece en la ayuda");
        }
    }
}
