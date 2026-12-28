//! Atajos de teclado. Los de fábrica están en la tabla `BINDINGS`. Se cambian desde la
//! ventana de la ayuda, que se genera de ellos.

use std::collections::BTreeMap;

use eframe::egui::{self, Align2, Event, Key, vec2};

use super::{App, Held, NUDGE, TEMPO_RANGES, theme::*};
use crate::engine::{Band, Command};
use crate::language::{self, Language, tr};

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
    /// Separar la canción, o mostrar y ocultar sus partes.
    Stems,
    /// Callar una de las cuatro partes. Con Mayús, dejarla sola.
    MutePart(usize),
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
    /// Escuchar la canción elegida sin cargarla.
    PreviewSong,
    SkipAhead,
    SnapCue,
    /// Encender o apagar un efecto: unidad y hueco.
    Effect(usize, usize),
    LoopRecord,
    /// Con Mayús, borrar el bucle.
    LoopPlay,
    LoopUndo,
    FullScreen,
    BigLibrary,
    Help,
}

use Action::*;

/// Tecla, lo que hace y el nombre con el que se guarda si se cambia.
///
/// Las letras se buscan por su nombre. Los números y los signos, por su sitio en el
/// teclado: así funcionan también con Mayús y en cualquier idioma.
const BINDINGS: &[(Key, Action, &str)] = &[
    (Key::Num1, Play(0), "play_a"),
    (Key::Num2, Play(1), "play_b"),
    (Key::Num3, Play(2), "play_c"),
    (Key::Num4, Play(3), "play_d"),
    (Key::Q, Cue(0), "cue_a"),
    (Key::W, Cue(1), "cue_b"),
    (Key::E, Cue(2), "cue_c"),
    (Key::R, Cue(3), "cue_d"),
    (Key::F1, Focus(0), "plato_a"),
    (Key::F2, Focus(1), "plato_b"),
    (Key::F3, Focus(2), "plato_c"),
    (Key::F4, Focus(3), "plato_d"),
    (Key::Space, PlayHere, "play"),
    (Key::P, CuePlay, "cup"),
    (Key::Num5, Hot(0), "punto_1"),
    (Key::Num6, Hot(1), "punto_2"),
    (Key::Num7, Hot(2), "punto_3"),
    (Key::Num8, Hot(3), "punto_4"),
    (Key::Num9, Hot(4), "punto_5"),
    (Key::Num0, Hot(5), "punto_6"),
    (Key::Minus, Hot(6), "punto_7"),
    (Key::Equals, Hot(7), "punto_8"),
    (Key::I, LoopIn, "bucle_principio"),
    (Key::O, LoopOut, "bucle_final"),
    (Key::M, ToggleLoop, "bucle"),
    (Key::Comma, HalveLoop, "bucle_mitad"),
    (Key::Period, DoubleLoop, "bucle_doble"),
    (Key::Slash, Flux, "flux"),
    (Key::Backspace, Reverse, "inversa"),
    (Key::OpenBracket, SendFx(0), "pasar_por_fx_1"),
    (Key::CloseBracket, SendFx(1), "pasar_por_fx_2"),
    (Key::Insert, Stems, "stems"),
    (Key::Home, MutePart(0), "callar_bateria"),
    (Key::PageUp, MutePart(1), "callar_bajo"),
    (Key::End, MutePart(2), "callar_otros"),
    (Key::PageDown, MutePart(3), "callar_voz"),
    (Key::F5, Effect(0, 0), "efecto_1_1"),
    (Key::F6, Effect(0, 1), "efecto_1_2"),
    (Key::F7, Effect(0, 2), "efecto_1_3"),
    (Key::F8, Effect(1, 0), "efecto_2_1"),
    (Key::F9, Effect(1, 1), "efecto_2_2"),
    (Key::F10, Effect(1, 2), "efecto_2_3"),
    (Key::A, Slower, "frenar"),
    (Key::S, Faster, "acelerar"),
    (Key::Z, TempoDown, "tempo_menos"),
    (Key::X, TempoUp, "tempo_mas"),
    (Key::C, TempoReset, "tempo_original"),
    (Key::T, Sync, "sync"),
    (Key::Y, LeadTempo, "maestro"),
    (Key::U, Keylock, "tono_fijo"),
    (Key::L, EditGrid, "rejilla"),
    (Key::D, Kill(Band::Low), "quitar_graves"),
    (Key::F, Kill(Band::Mid), "quitar_medios"),
    (Key::G, Kill(Band::High), "quitar_agudos"),
    (Key::H, Listen, "auriculares"),
    (Key::J, Back, "salto_atras"),
    (Key::K, Forward, "salto_adelante"),
    (Key::V, VolumeDown, "volumen_menos"),
    (Key::B, VolumeUp, "volumen_mas"),
    (Key::ArrowLeft, FadeLeft, "crossfader_izquierda"),
    (Key::ArrowRight, FadeRight, "crossfader_derecha"),
    (Key::ArrowUp, Previous, "cancion_anterior"),
    (Key::ArrowDown, Next, "cancion_siguiente"),
    (Key::Enter, Load, "cargar"),
    (Key::Semicolon, PreviewSong, "escucha_previa"),
    (Key::Quote, SkipAhead, "escucha_adelante"),
    (Key::N, SnapCue, "snap"),
    (Key::IntlBackslash, LoopRecord, "grabadora_rec"),
    (Key::Backtick, LoopPlay, "grabadora_play"),
    (Key::Backslash, LoopUndo, "grabadora_deshacer"),
    (Key::Tab, BigLibrary, "biblioteca_grande"),
    (Key::F11, FullScreen, "pantalla_completa"),
    (Key::F12, Help, "ayuda"),
];

/// Teclas de cada acción, con los cambios de `changed`. Una acción puede no tener ninguna.
pub(super) fn keymap(changed: &BTreeMap<String, String>) -> Vec<(Action, Option<Key>)> {
    let mut map: Vec<(Action, Option<Key>)> = BINDINGS.iter().map(|(_, action, _)| (*action, None)).collect();
    let mut taken = Vec::new();
    // Primero lo elegido a mano: si una versión nueva trae otra acción en esa tecla, no se la quita.
    for own in [true, false] {
        for (slot, (key, _, name)) in map.iter_mut().zip(BINDINGS) {
            let key = match changed.get(*name) {
                Some(chosen) if own => Key::ALL.iter().copied().find(|k| format!("{k:?}") == *chosen),
                None if !own => Some(*key),
                _ => continue,
            };
            slot.1 = key.filter(|k| !taken.contains(k));
            taken.extend(slot.1);
        }
    }
    map
}

/// Solo lo que no es como de fábrica.
fn changes(map: &[(Action, Option<Key>)]) -> BTreeMap<String, String> {
    let all = map.iter().zip(BINDINGS);
    let changed = all.filter(|((_, key), (usual, ..))| *key != Some(*usual));
    changed.map(|((_, key), (_, _, name))| (name.to_string(), key.map_or(String::new(), |k| format!("{k:?}")))).collect()
}

/// Da una tecla a una acción. Si la usaba otra, esa se queda con la que esta deja libre.
/// Devuelve la otra acción.
fn rebind(map: &mut [(Action, Option<Key>)], action: Action, key: Option<Key>) -> Option<Action> {
    let at = map.iter().position(|(a, _)| *a == action)?;
    let old = map[at].1;
    let other = map.iter_mut().find(|(a, k)| *a != action && k.is_some() && *k == key);
    let other = other.map(|slot| {
        slot.1 = old;
        slot.0
    });
    map[at].1 = key;
    other
}

/// Quién mantiene pulsado CUE: solo lo suelta el mismo que lo apretó.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Holder {
    Mouse,
    Key(Key),
}

/// Líneas de la ayuda: acciones que se explican juntas.
type Section = (&'static str, &'static [(&'static [Action], &'static str)]);
const HELP: [Section; 4] = [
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
            (&[SendFx(0), SendFx(1)], "Pasar por la unidad de efectos 1 o 2 (con Mayús, 3 o 4)"),
            (&[Stems], "Separar batería, bajo y voz, y mostrar u ocultar las partes"),
            (
                &[MutePart(0), MutePart(1), MutePart(2), MutePart(3)],
                "Callar batería, bajo, otros o voz. Con Mayús, dejarla sola",
            ),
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
            (&[Effect(0, 0), Effect(0, 1), Effect(0, 2)], "Efectos de la unidad 1, o PLAY, NEXT y DUCK de su batería (con Mayús, la 3)"),
            (&[Effect(1, 0), Effect(1, 1), Effect(1, 2)], "Lo mismo en la unidad 2 (con Mayús, la 4)"),
            (&[Previous, Next], "Recorrer la lista de canciones"),
            (&[Load], "Cargar la canción elegida en el plato activo"),
            (&[PreviewSong], "Escucharla en los auriculares sin cargarla"),
            (&[SkipAhead], "Adelantar la escucha 15 segundos. Con Mayús, atrás"),
            (&[SnapCue], "SNAP: fijar puntos y bucles en el golpe más cercano"),
            (&[LoopRecord], "Grabadora de bucles: grabar o sumar una capa"),
            (&[LoopPlay], "Oír o callar su bucle. Con Mayús, borrarlo"),
            (&[LoopUndo], "Quitar su última capa o volver a ponerla"),
            (&[BigLibrary], "Biblioteca grande, con los platos pequeños"),
            (&[FullScreen], "Pantalla completa"),
            (&[Help], "Mostrar u ocultar esta ayuda"),
        ],
    ),
    // Las mismas teclas hacen otra cosa si el plato activo es de remezcla.
    (
        "Plato de remezcla activo",
        &[
            (
                &[Hot(0), Hot(1), Hot(2), Hot(3), Hot(4), Hot(5), Hot(6), Hot(7)],
                "Lanzar una celda o capturar en ella. Con Mayús, callar su columna",
            ),
            (&[Back, Forward], "Pasar a las celdas de arriba o de abajo"),
            (&[CuePlay], "Callar las cuatro columnas"),
            (&[MutePart(0), MutePart(1), MutePart(2), MutePart(3)], "Silenciar una columna. Con Mayús, dejarla sola"),
            (&[LoopIn, LoopOut], "Grabar una secuencia, y ponerla o pararla"),
            (&[ToggleLoop, HalveLoop, DoubleLoop], "Entrar a tiempo o al momento, y cada cuántos golpes"),
        ],
    ),
];

/// Los textos de la ayuda, para comprobar que están traducidos.
#[cfg(test)]
pub(super) fn help_texts() -> impl Iterator<Item = &'static str> {
    HELP.iter().flat_map(|(title, lines)| std::iter::once(*title).chain(lines.iter().map(|(_, help)| *help)))
}

fn key_name(key: Key) -> String {
    match key {
        Key::Space => tr("Espacio").into(),
        Key::Enter => tr("Intro").into(),
        Key::ArrowLeft => "←".into(),
        Key::ArrowRight => "→".into(),
        Key::ArrowUp => "↑".into(),
        Key::ArrowDown => "↓".into(),
        Key::Backspace => tr("Retroceso").into(),
        Key::Home => tr("Inicio").into(),
        Key::End => tr("Fin").into(),
        Key::PageUp => tr("RePág").into(),
        Key::PageDown => tr("AvPág").into(),
        Key::Insert => "Ins".into(),
        other => printed(other).unwrap_or_else(|| other.name().into()),
    }
}

/// Teclas cuyo dibujo cambia con el teclado: su código, y lo que pone en uno español y en uno
/// de Estados Unidos.
const PRINTED: [(Key, u32, &str, &str); 12] = [
    (Key::Minus, 0x0C, "'", "-"),
    (Key::Equals, 0x0D, "¡", "="),
    (Key::OpenBracket, 0x1A, "`", "["),
    (Key::CloseBracket, 0x1B, "+", "]"),
    (Key::Semicolon, 0x27, "Ñ", ";"),
    (Key::Quote, 0x28, "´", "'"),
    (Key::Backtick, 0x29, "º", "`"),
    (Key::Backslash, 0x2B, "Ç", "\\"),
    (Key::Comma, 0x33, ",", ","),
    (Key::Period, 0x34, ".", "."),
    (Key::Slash, 0x35, "-", "/"),
    (Key::IntlBackslash, 0x56, "<", "<"),
];

/// Lo que pone en una de esas teclas en este teclado.
fn printed(key: Key) -> Option<String> {
    let (_, code, spanish, american) = PRINTED.iter().find(|(own, ..)| *own == key)?;
    let guess = if language::current() == Language::Spanish { spanish } else { american };
    Some(on_keyboard(*code).unwrap_or_else(|| guess.to_string()))
}

/// Pregunta a Windows qué letra da la tecla con ese código en el teclado que se está usando.
#[cfg(windows)]
fn on_keyboard(code: u32) -> Option<String> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK, MapVirtualKeyW};
    // SAFETY: solo consulta tablas del sistema.
    let letter = unsafe { MapVirtualKeyW(MapVirtualKeyW(code, MAPVK_VSC_TO_VK), MAPVK_VK_TO_CHAR) };
    // El bit más alto avisa de que es un acento que espera a otra letra.
    let letter = char::from_u32(letter & 0xFFFF).filter(|c| !c.is_control() && !c.is_whitespace())?;
    Some(letter.to_uppercase().collect())
}

#[cfg(not(windows))]
fn on_keyboard(_: u32) -> Option<String> {
    None
}

/// Teclas que se reconocen por su sitio.
fn by_place(key: Key) -> bool {
    use Key::*;
    matches!(
        key,
        Num0 | Num1 | Num2 | Num3 | Num4 | Num5 | Num6 | Num7 | Num8 | Num9 | Minus | Equals | Slash | Comma
            | Period | OpenBracket | CloseBracket | Semicolon | Quote | Backslash | Backtick | IntlBackslash
    )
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
        let mouse = ctx.input(|i| i.pointer.primary_down());
        self.release_cells(|app, holder| match holder {
            Holder::Mouse => mouse,
            Holder::Key(key) => app.key_down(ctx, key),
        });
        self.key_nudge = 0.0;
        if self.choose_key(ctx) {
            return;
        }

        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::R)) {
            self.toggle_recording();
        }
        let search = super::browser::search_id();
        let find = ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::F));
        if find {
            ctx.memory_mut(|m| m.request_focus(search));
            return;
        }
        // Solo un campo donde se escribe puede quedarse el teclado: así un botón con foco no se traga
        // la barra espaciadora.
        if ctx.text_edit_focused() {
            return;
        }
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }

        let (command, dt) =
            ctx.input(|i| (i.modifiers.command || i.modifiers.alt, i.stable_dt.min(0.05)));
        if command {
            return;
        }
        for i in 0..self.keys.len() {
            let (action, Some(key)) = self.keys[i] else { continue };
            let down = self.key_down(ctx, key);
            let (mut presses, mut repeats) = (0, 0);
            // Mayús cuenta si estaba pulsada al dar a la tecla, aunque ya se haya soltado.
            let shift = ctx.input(|i| {
                let mut shift = i.modifiers.shift;
                for event in &i.events {
                    let Event::Key { key: k, physical_key, pressed: true, repeat, modifiers } = event else { continue };
                    let same = if by_place(key) { *physical_key == Some(key) } else { *k == key };
                    if same {
                        if *repeat { repeats += 1 } else { presses += 1 }
                        shift = modifiers.shift;
                    }
                }
                shift
            });
            let (first, hits) = (presses > 0, presses + repeats);
            if hits > 0 || down {
                self.act(ctx, action, key, first, hits, down, shift, dt);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn act(&mut self, ctx: &egui::Context, action: Action, key: Key, first: bool, hits: usize, down: bool, shift: bool, dt: f32) {
        let deck = self.focus;
        let four = self.settings.layout.four_units;
        let visible = |app: &Self, d: usize| app.visible_decks().contains(&d);
        let own = if let Cue(d) = action { d } else { deck };
        if hits > 0 && visible(self, own) && self.remix_key(own, action, Holder::Key(key), hits, first, shift) {
            return;
        }
        if self.live_ignores(own, action) {
            return;
        }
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
            SendFx(unit) if first => self.toggle_fx(deck, if shift && four { unit + 2 } else { unit }),
            Stems if first => self.press_stems(deck),
            MutePart(part) if first && shift => self.solo_part(deck, part),
            MutePart(part) if first => self.toggle_part(deck, part),
            Effect(unit, slot) if first => self.toggle_effect(if shift && four { unit + 2 } else { unit }, slot),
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
            Kill(band) if first => self.kill_key(deck, band),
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
                None => self.say(tr("Elige antes una canción de la lista con las flechas.")),
            },
            PreviewSong if first => match self.selected_path() {
                Some(path) => self.preview(path),
                None => self.say(tr("Elige antes una canción de la lista con las flechas.")),
            },
            SkipAhead if hits > 0 => self.skip_preview(if shift { -15.0 } else { 15.0 } * hits as f64),
            LoopRecord if first => self.record_loop(),
            LoopPlay if first && shift => self.send(Command::LoopDelete),
            LoopPlay if first => self.toggle_loop_play(),
            LoopUndo if first => self.send(Command::LoopUndo),
            BigLibrary if first => self.toggle_library(),
            FullScreen if first => self.toggle_fullscreen(ctx),
            Help if first => self.help_open = !self.help_open,
            _ => {}
        }
    }

    /// Espera la tecla nueva de una acción. Devuelve si el teclado está ocupado en eso.
    fn choose_key(&mut self, ctx: &egui::Context) -> bool {
        let Some(action) = self.binding.filter(|_| self.help_open) else {
            self.binding = None;
            return false;
        };
        let pressed = ctx.input(|i| {
            i.events.iter().find_map(|e| match e {
                Event::Key { key, physical_key, pressed: true, repeat: false, .. } => {
                    Some(physical_key.filter(|k| by_place(*k)).unwrap_or(*key))
                }
                _ => None,
            })
        });
        if let Some(id) = ctx.memory(|m| m.focused()) {
            ctx.memory_mut(|m| m.surrender_focus(id));
        }
        use Key::*;
        match pressed {
            None | Some(ShiftLeft | ShiftRight | ControlLeft | ControlRight | AltLeft | AltRight) => {}
            Some(Escape) => self.binding = None,
            Some(key) => {
                let key = Some(key).filter(|k| *k != Delete);
                let other = rebind(&mut self.keys, action, key);
                self.settings.keys = changes(&self.keys);
                self.settings.save();
                self.binding = None;
                self.swapped = other.map(|other| (action, other));
            }
        }
        true
    }

    fn help_section(&mut self, ui: &mut egui::Ui, (title, lines): &Section) {
        ui.label(egui::RichText::new(tr(title)).font(font(15.0)).color(DECK[1]));
        egui::Grid::new(title).num_columns(2).spacing([12.0, 3.0]).show(ui, |ui| {
            for (actions, help) in *lines {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.spacing_mut().button_padding = vec2(5.0, 1.0);
                    for action in *actions {
                        let Some(i) = self.keys.iter().position(|(a, _)| a == action) else { continue };
                        let (key, usual) = (self.keys[i].1, BINDINGS[i].0);
                        let waiting = self.binding == Some(*action);
                        let swapped = self.swapped.is_some_and(|(a, b)| a == *action || b == *action);
                        let name = if waiting { "…".into() } else { key.map_or("·".into(), key_name) };
                        let ink = if waiting { BACKGROUND } else if swapped || key != Some(usual) { YELLOW } else { TEXT };
                        let mut cap = egui::Button::new(egui::RichText::new(name).monospace().color(ink)).min_size(vec2(20.0, 18.0));
                        if waiting {
                            cap = cap.fill(YELLOW);
                        }
                        if ui.add(cap).on_hover_text(tr("Cambiar esta tecla")).clicked() {
                            self.binding = (!waiting).then_some(*action);
                            self.swapped = None;
                        }
                    }
                });
                ui.label(tr(help));
                ui.end_row();
            }
        });
    }

    pub(super) fn help_window(&mut self, ctx: &egui::Context) {
        let mut open = self.help_open;
        egui::Window::new(tr("Teclado"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(Align2::CENTER_CENTER, vec2(0.0, 0.0))
            .default_width(940.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let text = match (self.binding, self.swapped) {
                        (Some(_), _) => tr("Pulsa la tecla nueva. Esc lo deja como estaba y Supr la quita."),
                        (None, Some(_)) => tr("Esa tecla ya estaba ocupada: las dos acciones han intercambiado la suya."),
                        (None, None) => tr("Haz clic en una tecla para cambiarla. En amarillo, las que has cambiado."),
                    };
                    ui.label(egui::RichText::new(text).color(if self.binding.is_some() { YELLOW } else { DIM }));
                    let changed = !self.settings.keys.is_empty();
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.add_enabled(changed, egui::Button::new(tr("Volver a las teclas de fábrica"))).clicked() {
                            self.settings.keys.clear();
                            self.settings.save();
                            self.keys = keymap(&self.settings.keys);
                            (self.binding, self.swapped) = (None, None);
                        }
                    });
                });
                ui.add_space(6.0);
                // El plato activo tiene más atajos que el resto junto: va en su columna.
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        self.help_section(ui, &HELP[1]);
                    });
                    ui.add_space(20.0);
                    ui.vertical(|ui| {
                        self.help_section(ui, &HELP[0]);
                        ui.add_space(10.0);
                        self.help_section(ui, &HELP[2]);
                        ui.add_space(10.0);
                        self.help_section(ui, &HELP[3]);
                    });
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new(
                        [
                            tr("Ctrl+R graba la mezcla y, al repetirlo, termina. Ctrl+F busca en la lista y Esc sale del buscador."),
                            tr("Con el ratón, doble clic devuelve un mando a su sitio y Mayús lo mueve más fino."),
                        ]
                        .join("\n"),
                    )
                    .color(DIM),
                );
            });
        self.help_open = open && self.help_open;
        if !self.help_open {
            (self.binding, self.swapped) = (None, None);
        }
    }

    /// Nombre de la tecla de una acción, para las ayudas de los botones.
    pub(super) fn key_of(&self, action: Action) -> String {
        self.key_cap(action).map_or(String::new(), |key| format!(" ({key})"))
    }

    /// Lo que pone en la tecla de una acción, si tiene alguna.
    pub(super) fn key_cap(&self, action: Action) -> Option<String> {
        self.keys.iter().find(|(a, _)| *a == action)?.1.map(key_name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cada_tecla_hace_una_sola_cosa_y_sale_en_la_ayuda() {
        for (i, (key, action, name)) in BINDINGS.iter().enumerate() {
            assert!(!BINDINGS[..i].iter().any(|(k, a, n)| k == key || a == action || n == name), "{key:?} repetida");
            let explained =
                HELP.iter().flat_map(|(_, lines)| *lines).any(|(acts, _)| acts.contains(action));
            assert!(explained, "{key:?} no aparece en la ayuda");
        }
    }

    fn key(map: &[(Action, Option<Key>)], action: Action) -> Option<Key> {
        map.iter().find(|(a, _)| *a == action).unwrap().1
    }

    #[test]
    fn las_teclas_cambiadas_se_guardan_y_nunca_se_repiten() {
        let mut map = keymap(&BTreeMap::new());
        assert!(changes(&map).is_empty());
        // Una tecla libre.
        assert!(rebind(&mut map, Load, Some(Key::F20)).is_none());
        assert_eq!((key(&map, Load), changes(&map).len()), (Some(Key::F20), 1));
        // Una ocupada: se intercambian.
        assert!(rebind(&mut map, Load, Some(Key::Space)) == Some(PlayHere));
        assert_eq!((key(&map, Load), key(&map, PlayHere)), (Some(Key::Space), Some(Key::F20)));
        // Sin tecla. Otra acción sin tecla no se ve afectada.
        assert!(rebind(&mut map, Sync, None).is_none() && rebind(&mut map, Flux, None).is_none());
        let saved = changes(&map);
        assert_eq!((saved.len(), saved["sync"].as_str()), (4, ""));
        assert!(keymap(&saved) == map);
        // Volver a la de siempre deja de contar como cambio.
        rebind(&mut map, Sync, Some(Key::T));
        assert_eq!(changes(&map).len(), 3);
    }

    #[test]
    fn lo_elegido_a_mano_manda_sobre_lo_de_fabrica() {
        let changed = [("cargar", "T"), ("ayuda", "T"), ("snap", "Nada")].map(|(a, k)| (a.to_string(), k.to_string()));
        let map = keymap(&changed.into());
        assert_eq!((key(&map, Load), key(&map, Sync)), (Some(Key::T), None));
        assert_eq!((key(&map, Help), key(&map, SnapCue)), (None, None));
        assert_eq!(map.iter().filter(|(_, k)| *k == Some(Key::T)).count(), 1);
    }
}
