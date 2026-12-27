//! Atajos de teclado. Todos salen de la tabla `BINDINGS`: la ayuda en pantalla
//! se genera de ella, y cambiar una tecla es cambiar una línea.

use eframe::egui::{self, Align2, Event, Key, vec2};

use super::{App, Held, NUDGE, TEMPO_RANGES, theme::*};
use crate::engine::{Band, Command};

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action {
    // Sobre un plato concreto.
    Play(usize),
    Cue(usize),
    CuePlay,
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
    Hot(usize),
    LoopIn,
    LoopOut,
    ToggleLoop,
    HalveLoop,
    DoubleLoop,
    Reverse,
    Flux,
    SendFx(usize),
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
    /// Encender o apagar un efecto: unidad y hueco.
    Effect(usize, usize),
    FullScreen,
    Help,
}

use Action::*;

/// Las letras se buscan por su nombre. Los números y los signos, por su sitio en el
/// teclado: así funcionan también con Mayús y en cualquier idioma.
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
    (Key::P, CuePlay),
    (Key::Num5, Hot(0)),
    (Key::Num6, Hot(1)),
    (Key::Num7, Hot(2)),
    (Key::Num8, Hot(3)),
    (Key::Num9, Hot(4)),
    (Key::Num0, Hot(5)),
    (Key::Minus, Hot(6)),
    (Key::Equals, Hot(7)),
    (Key::I, LoopIn),
    (Key::O, LoopOut),
    (Key::M, ToggleLoop),
    (Key::Comma, HalveLoop),
    (Key::Period, DoubleLoop),
    (Key::Slash, Flux),
    (Key::Backspace, Reverse),
    (Key::OpenBracket, SendFx(0)),
    (Key::CloseBracket, SendFx(1)),
    (Key::F5, Effect(0, 0)),
    (Key::F6, Effect(0, 1)),
    (Key::F7, Effect(0, 2)),
    (Key::F8, Effect(1, 0)),
    (Key::F9, Effect(1, 1)),
    (Key::F10, Effect(1, 2)),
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
    (Key::F11, FullScreen),
    (Key::F12, Help),
];

/// Quién mantiene pulsado CUE: solo lo suelta el mismo que lo apretó.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Holder {
    Mouse,
    Key(Key),
}

/// Líneas de la ayuda: acciones que se explican juntas.
type Section = (&'static str, &'static [(&'static [Action], &'static str)]);
const HELP: [Section; 3] = [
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
            (&[CuePlay], "CUP: volver al punto CUE y sonar al soltar"),
            (
                &[Hot(0), Hot(1), Hot(2), Hot(3), Hot(4), Hot(5), Hot(6), Hot(7)],
                "Puntos 1 a 8: guardar o saltar. Con Mayús, borrar",
            ),
            (&[ToggleLoop], "Empezar o terminar el bucle"),
            (&[HalveLoop, DoubleLoop], "Bucle de la mitad o del doble"),
            (&[LoopIn, LoopOut], "Principio y final de un bucle a mano"),
            (&[Flux], "FLX: al volver, la pista sigue por donde iría"),
            (&[Reverse], "REV: hacia atrás mientras se mantiene"),
            (&[Slower, Faster], "Frenar o acelerar mientras se mantiene"),
            (&[TempoDown, TempoUp], "Tempo, de 0,05 en 0,05 %. Con Mayús, de 0,5 en 0,5 %"),
            (&[TempoReset], "Tempo original"),
            (&[Sync, LeadTempo], "Sincronizar con el maestro. Hacerlo maestro"),
            (&[Keylock], "Conservar el tono al cambiar el tempo"),
            (&[EditGrid], "Retocar la rejilla de tiempos"),
            (&[SendFx(0), SendFx(1)], "Pasar por la unidad de efectos 1 o 2"),
            (&[Kill(Band::Low), Kill(Band::Mid), Kill(Band::High)], "Quitar graves, medios o agudos"),
            (&[VolumeDown, VolumeUp], "Bajar o subir el volumen"),
            (&[Listen], "Escuchar en los auriculares"),
            (&[Back, Forward], "Saltar golpes atrás o adelante. Con Mayús, cambiar cuántos"),
        ],
    ),
    (
        "Mezcla y biblioteca",
        &[
            (&[FadeLeft, FadeRight], "Mover el crossfader. Con Mayús, de golpe hasta el extremo"),
            (&[Effect(0, 0), Effect(0, 1), Effect(0, 2)], "Efectos de la unidad 1, o PLAY, NEXT y DUCK de su batería"),
            (&[Effect(1, 0), Effect(1, 1), Effect(1, 2)], "Lo mismo en la unidad 2"),
            (&[Previous, Next], "Recorrer la lista de canciones"),
            (&[Load], "Cargar la canción elegida en el plato activo"),
            (&[SnapCue], "SNAP: fijar puntos y bucles en el golpe más cercano"),
            (&[FullScreen], "Pantalla completa"),
            (&[Help], "Mostrar u ocultar esta ayuda"),
        ],
    ),
];

fn help_section(ui: &mut egui::Ui, (title, lines): &Section) {
    ui.label(egui::RichText::new(*title).font(font(15.0)).color(DECK[1]));
    egui::Grid::new(title).num_columns(2).spacing([14.0, 4.0]).show(ui, |ui| {
        for (actions, help) in *lines {
            let keys: Vec<String> = actions
                .iter()
                .filter_map(|a| BINDINGS.iter().find(|(_, b)| a == b))
                .map(|(key, _)| key_name(*key))
                .collect();
            ui.monospace(keys.join(" "));
            ui.label(*help);
            ui.end_row();
        }
    });
}

fn key_name(key: Key) -> String {
    match key {
        Key::Space => "Espacio".into(),
        Key::Enter => "Intro".into(),
        Key::ArrowLeft => "←".into(),
        Key::ArrowRight => "→".into(),
        Key::ArrowUp => "↑".into(),
        Key::ArrowDown => "↓".into(),
        Key::Backspace => "Retroceso".into(),
        // Lo que hay en esas teclas en un teclado español.
        Key::Minus => "'".into(),
        Key::Equals => "¡".into(),
        Key::Slash => "-".into(),
        Key::OpenBracket => "`".into(),
        Key::CloseBracket => "+".into(),
        Key::Comma => ",".into(),
        Key::Period => ".".into(),
        other => other.name().into(),
    }
}

/// Teclas que se reconocen por su sitio.
fn by_place(key: Key) -> bool {
    use Key::*;
    matches!(key, Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9 | Minus | Equals | Slash | Comma | Period | OpenBracket | CloseBracket)
}

impl App {
    /// Apunta qué teclas de las que van por su sitio están pulsadas.
    fn track_places(&mut self, ctx: &egui::Context) {
        ctx.input(|i| {
            for event in &i.events {
                if let Event::Key { physical_key: Some(key), pressed, .. } = event
                    && by_place(*key)
                {
                    self.places.retain(|k| k != key);
                    if *pressed {
                        self.places.push(*key);
                    }
                }
            }
            if !i.focused {
                self.places.clear();
            }
        });
    }

    fn key_down(&self, ctx: &egui::Context, key: Key) -> bool {
        if by_place(key) { self.places.contains(&key) } else { ctx.input(|i| i.focused && i.key_down(key)) }
    }

    pub(super) fn keyboard(&mut self, ctx: &egui::Context) {
        self.track_places(ctx);
        // Suelta lo mantenido cuando se levanta la tecla o el botón, o si la ventana pierde el foco.
        for deck in 0..self.decks.len() {
            let held = match self.decks[deck].held {
                None => continue,
                Some((_, Holder::Mouse)) => ctx.input(|i| i.pointer.primary_down()),
                Some((_, Holder::Key(key))) => self.key_down(ctx, key),
            };
            if !held {
                self.release(deck);
            }
        }
        self.key_nudge = 0.0;

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R)) {
            self.toggle_recording();
        }
        let search = super::browser::search_id();
        let find = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F));
        if find {
            ctx.memory_mut(|m| m.request_focus(search));
            return;
        }
        // Solo el buscador y el nombre de una lista pueden quedarse el teclado: así un botón con foco no
        // se traga la barra espaciadora.
        if let Some(id) = ctx.memory(|m| m.focused()) {
            if id == search || id == super::browser::rename_id() {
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
            let down = self.key_down(ctx, *key);
            let (presses, repeats) = ctx.input(|i| {
                let count = |again: bool| {
                    i.events
                        .iter()
                        .filter(|e| match e {
                            Event::Key { key: k, physical_key, pressed: true, repeat, .. } => {
                                let same = if by_place(*key) { *physical_key == Some(*key) } else { k == key };
                                same && *repeat == again
                            }
                            _ => false,
                        })
                        .count()
                };
                (count(false), count(true))
            });
            let (first, hits) = (presses > 0, presses + repeats);
            if hits > 0 || down {
                self.act(ctx, *action, *key, first, hits, down, shift, dt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn act(&mut self, ctx: &egui::Context, action: Action, key: Key, first: bool, hits: usize, down: bool, shift: bool, dt: f32) {
        let deck = self.focus;
        let visible = |app: &Self, d: usize| app.visible_decks().contains(&d);
        match action {
            Play(d) if first && visible(self, d) => self.toggle_play(d),
            Cue(d) if first && visible(self, d) => self.hold(d, Held::Cue, Holder::Key(key)),
            CuePlay if first => self.hold(deck, Held::CuePlay, Holder::Key(key)),
            Hot(slot) if first && shift => self.forget_hotcue(deck, slot),
            Hot(slot) if first => self.press_hotcue(deck, slot, Holder::Key(key)),
            LoopIn if first => self.send(Command::LoopIn { deck }),
            LoopOut if first => self.send(Command::LoopOut { deck }),
            ToggleLoop if first => self.toggle_loop(deck),
            HalveLoop if first => self.resize_loop(deck, -1),
            DoubleLoop if first => self.resize_loop(deck, 1),
            Reverse if first => self.hold(deck, Held::Reverse, Holder::Key(key)),
            Flux if first => self.toggle_flux(deck),
            SendFx(unit) if first => self.toggle_fx(deck, unit),
            Effect(unit, slot) if first => self.toggle_effect(unit, slot),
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
            EditGrid if first => {
                self.grid_open = !(self.grid_open && self.grid_deck == deck);
                self.grid_deck = deck;
            }
            SnapCue if first => self.toggle_snap(),
            Kill(band) if first => self.toggle_kill(deck, band),
            Listen if first => self.toggle_listen(deck),
            Back | Forward if hits > 0 => {
                let sign = if action == Forward { 1 } else { -1 };
                for _ in 0..hits {
                    if shift {
                        self.resize_jump(deck, sign);
                    } else {
                        self.jump(deck, sign as f64);
                    }
                }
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
            FullScreen if first => self.toggle_fullscreen(ctx),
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
            .default_width(900.0)
            .show(ctx, |ui| {
                // El plato activo tiene más atajos que el resto junto: va en su columna.
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        help_section(ui, &HELP[1]);
                    });
                    ui.add_space(24.0);
                    ui.vertical(|ui| {
                        help_section(ui, &HELP[0]);
                        ui.add_space(10.0);
                        help_section(ui, &HELP[2]);
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        "Ctrl+R graba la mezcla y, al repetirlo, termina. Ctrl+F busca en la lista y Esc sale del buscador.\n\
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
