//! Plato de remezcla: cuatro columnas de sonidos que se lanzan a tiempo con la mezcla, los
//! mandos de cada columna y los ajustes de cada sonido.

use std::{
    path::PathBuf,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::{Duration, Instant},
};

use eframe::egui::{self, Align2, Color32, CursorIcon, Mesh, Rect, Sense, Shape, Stroke, StrokeKind, TextEdit, pos2, vec2};

use super::{
    App, Pick,
    browser::rename_id,
    looper::LoopGrip,
    deck::{Dragged, Row, beats_label, key_label},
    favorites::carry,
    keys::{Action, Holder},
    sequence::BUTTONS,
    theme::*,
    wave,
    widgets::*,
};
use crate::language::tr;
use crate::{
    controls,
    engine::{Command, DECKS},
    grid::Grid,
    lists::safe,
    loudness,
    remix::{CELLS, COLUMNS, RATE},
    sequence::Stage,
    stems::PARTS,
    sets::{Cell, Knobs, News, QUANTA, Set, Take, guess_beats},
    waveform::{BIN, Column},
};

/// Filas de una página, y las que se manejan a la vez con el teclado.
const PAGE: usize = 4;
const REACH: usize = 2;
/// Los cambios se guardan cuando llevas un momento sin tocar nada.
const PATIENCE: Duration = Duration::from_millis(1500);

/// Plato arrastrado por su título.
pub(super) struct Grabbed(pub usize);

/// Conjunto arrastrado desde la biblioteca.
pub(super) struct Carried(pub String);

/// Un plato de remezcla, visto desde la interfaz.
pub(super) struct Slots {
    pub set: Set,
    /// Distingue este conjunto de los que hubo antes en el plato, cuando llega un sonido.
    request: u64,
    /// Primera de las filas a las que van las teclas, contada de dos en dos.
    reach: usize,
    /// Plato del que se captura, si se ha elegido a mano.
    source: Option<usize>,
    chosen: Option<(usize, usize)>,
    /// Celdas que esperan su sonido.
    waiting: Vec<(usize, usize)>,
    /// Celdas que suenan mientras se mantienen pulsadas.
    held: Vec<(usize, usize, Holder)>,
    /// Desde cuándo hay cambios sin guardar.
    touched: Option<Instant>,
    /// Ya está en el disco.
    kept: bool,
    renaming: Option<(String, bool)>,
    /// Golpes que durará la próxima secuencia, y en qué estaba la de ahora.
    pub beats: u32,
    pub sequencing: Stage,
}

fn base(bpm: f64) -> Arc<Grid> {
    Arc::new(Grid::constant(0.0, RATE as f64 * 60.0 / bpm))
}

impl App {
    pub(super) fn is_remix(&self, deck: usize) -> bool {
        self.decks[deck].remix.is_some()
    }

    /// Nombres de los conjuntos que están en los platos, menos el de `deck`.
    fn sets_in_use(&self, deck: usize) -> Vec<String> {
        let others = (0..DECKS).filter(|d| *d != deck);
        others.filter_map(|d| self.decks[d].remix.as_ref().map(|s| s.set.name.clone())).collect()
    }

    /// Un plato no cambia de clase ni de conjunto mientras suena.
    pub(super) fn at_rest(&mut self, deck: usize) -> bool {
        let playing = self.playing(deck);
        if playing {
            self.say(trf!("Para antes el plato {}.", LETTER[deck]));
        }
        !playing
    }

    /// Convierte el plato en uno de remezcla, vacío, al tempo de la mezcla.
    pub(super) fn make_remix(&mut self, deck: usize) {
        if !self.at_rest(deck) || self.is_remix(deck) {
            return;
        }
        let lead = self.master().filter(|m| *m != deck).or_else(|| self.source_of(deck));
        let bpm = lead.and_then(|m| self.decks[m].bpm()).unwrap_or(120.0);
        let name = self.sets.free(tr("Remezcla"), &self.sets_in_use(deck)).unwrap_or_default();
        self.enter_remix(deck, Set::new(name, (bpm * 100.0).round() / 100.0), false);
    }

    /// Vuelve a ser un plato de pista, vacío.
    pub(super) fn make_track(&mut self, deck: usize) {
        if (self.is_remix(deck) || self.decks[deck].live) && self.at_rest(deck) {
            self.clear_deck(deck);
            self.send(Command::Eject { deck });
            self.keep_input();
        }
    }

    /// Suelta el conjunto del plato, ya guardado.
    pub(super) fn leave_remix(&mut self, deck: usize) {
        self.keep_set(deck, true);
        self.decks[deck].remix = None;
    }

    /// Suelta todo lo que tenga el plato, para que pase a ser otra cosa.
    pub(super) fn clear_deck(&mut self, deck: usize) {
        self.leave_remix(deck);
        self.release(deck);
        let d = &mut self.decks[deck];
        (d.track, d.path, d.grid, d.stems, d.file, d.loudness) = (None, None, None, None, None, None);
        (d.notes, d.stems_open, d.heard, d.loading) = (Default::default(), false, None, None);
        d.request += 1;
        d.position = 0.0;
        d.ratio = 1.0;
        d.live = false;
        (d.key, d.key_knob) = (0.0, 0.5);
    }

    fn enter_remix(&mut self, deck: usize, set: Set, kept: bool) {
        self.clear_deck(deck);
        let d = &mut self.decks[deck];
        let (bpm, knobs) = (set.bpm, set.knobs);
        d.remix = Some(Box::new(Slots {
            set,
            request: d.request,
            reach: 0,
            source: None,
            chosen: None,
            waiting: Vec::new(),
            held: Vec::new(),
            touched: None,
            kept,
            renaming: None,
            beats: 16,
            sequencing: Stage::Empty,
        }));
        d.keylock = knobs.iter().any(|k| k.keylock);
        self.send(Command::Remix { deck, grid: base(bpm) });
        self.send_quantum(deck);
        for (column, knobs) in knobs.into_iter().enumerate() {
            self.send(Command::Column { deck, column, controls: knobs.controls() });
        }
        self.send_sequence(deck);
        self.keep_input();
        self.send_gain(deck);
        self.send_tempo(deck);
        // Lo normal es que siga a la mezcla.
        if !self.decks[deck].synced {
            self.toggle_sync(deck);
        }
    }

    /// Trae un conjunto guardado a un plato.
    pub(super) fn load_set(&mut self, deck: usize, name: String) {
        if !self.at_rest(deck) {
            return;
        }
        let place = (0..DECKS).find(|d| self.decks[*d].remix.as_ref().is_some_and(|s| s.set.name == name));
        if let Some(place) = place {
            self.say(trf!("{} ya está en el plato {}.", name, LETTER[place]));
            return;
        }
        let d = &mut self.decks[deck];
        d.request += 1;
        d.loading = Some(name.clone());
        self.sets.load(name, deck, d.request);
    }

    /// Cambia el nombre de un conjunto, esté en un plato o no.
    pub(super) fn rename_set(&mut self, old: &str, new: &str) {
        let place = (0..DECKS).find(|d| self.decks[*d].remix.as_ref().is_some_and(|s| s.set.name == old));
        if new.trim() == old || new.trim().is_empty() {
            return;
        }
        // Cambiar solo mayúsculas no choca con nadie.
        let same = new.trim().to_lowercase() == old.to_lowercase();
        let free = if same { Some(safe(new)) } else { self.sets.free(new, &self.sets_in_use(DECKS)) };
        let Some(new) = free else { return };
        self.sets.rename(old.into(), new.clone());
        if let Some(slots) = place.and_then(|d| self.decks[d].remix.as_mut()) {
            slots.set.name = new;
        }
    }

    pub(super) fn delete_set(&mut self, name: &str) {
        if self.sets_in_use(DECKS).iter().any(|n| n == name) {
            self.say(trf!("{} está en un plato. Cámbialo antes de borrarlo.", name));
        } else {
            self.sets.delete(name.into());
        }
    }

    /// Apunta que hay cambios que guardar. Un conjunto vacío no se guarda hasta que tiene algo.
    pub(super) fn touch(&mut self, deck: usize) {
        if let Some(s) = &mut self.decks[deck].remix
            && (s.kept || !s.set.is_empty())
        {
            s.touched = Some(Instant::now());
        }
    }

    /// Guarda el conjunto de un plato si tiene cambios. Con `now`, sin esperar.
    fn keep_set(&mut self, deck: usize, now: bool) {
        if let Some(s) = &mut self.decks[deck].remix
            && s.touched.is_some_and(|t| now || t.elapsed() > PATIENCE)
        {
            (s.touched, s.kept) = (None, true);
            self.sets.save(s.set.clone());
        }
    }

    pub(super) fn keep_sets(&mut self, now: bool) {
        for deck in 0..DECKS {
            self.keep_sequence(deck);
            self.keep_set(deck, now);
        }
    }

    /// Falta guardar algo: hay que volver a pasar pronto.
    pub(super) fn sets_pending(&self) -> bool {
        self.decks.iter().any(|d| d.remix.as_ref().is_some_and(|s| s.touched.is_some()))
    }

    /// Recoge los conjuntos y los sonidos que han terminado de cargarse.
    pub(super) fn receive_sets(&mut self) {
        while let Some(news) = self.sets.poll() {
            match news {
                News::Names(_) => {}
                News::Problem(text) => self.say(text),
                News::Loaded { deck, request, result } => {
                    if request != self.decks[deck].request {
                        continue;
                    }
                    let name = self.decks[deck].loading.take().unwrap_or_default();
                    match result {
                        Err(error) => self.say(trf!("No se puede abrir {}: {}.", name, error)),
                        Ok(_) if !self.at_rest(deck) => {}
                        Ok(loaded) => {
                            let (set, missing) = *loaded;
                            self.enter_remix(deck, set, true);
                            if missing > 0 {
                                self.say(trf!("En {} faltan {} sonidos: sus archivos no están o no se pueden leer.", name, missing));
                            }
                        }
                    }
                }
                News::Sound { deck, request, column, cell, result } => {
                    let Some(s) = self.decks[deck].remix.as_mut().filter(|s| s.request == request) else { continue };
                    s.waiting.retain(|w| *w != (column, cell));
                    match result {
                        Ok(sound) => self.put_cell(deck, (column, cell), Some(*sound)),
                        Err(error) => self.say(trf!("No se ha podido cargar el sonido: {}.", error)),
                    }
                }
            }
        }
    }

    /// Cambia lo que hay en una celda. Si estaba sonando, calla.
    fn put_cell(&mut self, deck: usize, (column, cell): (usize, usize), sound: Option<Cell>) {
        self.send(Command::Let { deck, column, cell });
        if let Some(s) = &mut self.decks[deck].remix {
            s.set.cells[column][cell] = sound;
        }
        let shot = self.shot(deck, column, cell);
        self.send(Command::Fill { deck, column, cell, shot });
        self.touch(deck);
    }

    /// Platos de los que `deck` puede capturar: primero el de encima o debajo y luego el de al lado.
    fn sources(&self, deck: usize) -> impl Iterator<Item = usize> {
        let near = [deck ^ 2, deck ^ 1, deck ^ 3].into_iter();
        near.filter(|d| self.visible_decks().contains(d) && !self.is_remix(*d) && !self.decks[*d].live)
    }

    /// Plato del que captura `deck`: el elegido o, si no, uno que suene o que tenga una pista.
    fn source_of(&self, deck: usize) -> Option<usize> {
        let chosen = self.decks[deck].remix.as_ref().and_then(|s| s.source);
        let find = |test: &dyn Fn(usize) -> bool| self.sources(deck).find(|d| test(*d));
        find(&|d| chosen == Some(d))
            .or_else(|| find(&|d| self.playing(d)))
            .or_else(|| find(&|d| self.decks[d].track.is_some()))
            .or_else(|| find(&|_| true))
    }

    fn next_source(&mut self, deck: usize, from: usize) {
        let all: Vec<usize> = (0..DECKS).filter(|d| self.sources(deck).any(|s| s == *d)).collect();
        let next = all.iter().find(|d| **d > from).or(all.first()).copied();
        if let Some(s) = &mut self.decks[deck].remix {
            s.source = next;
        }
    }

    /// Copia a una celda el bucle de un plato o, si no tiene, los golpes que duraría.
    fn capture(&mut self, deck: usize, at: (usize, usize), source: usize) {
        let d = &self.decks[source];
        let Some(track) = d.track.clone().filter(|_| source != deck) else {
            self.say(trf!("El plato {} no tiene ninguna pista que capturar.", LETTER[source]));
            return;
        };
        let rate = track.sample_rate as f64;
        let grid = d.grid.clone();
        let region = self.region(source);
        let [start, end] = region.unwrap_or_else(|| {
            let here = self.remote.shared.decks[source].position.get();
            let beats = 2f64.powi(d.loop_size);
            match &grid {
                Some(grid) => {
                    let first = if self.settings.snap { grid.beat_at(here).round() } else { grid.beat_at(here) };
                    [first, first + beats].map(|beat| grid.frame_at(beat).max(0.0))
                }
                None => [here, here + beats * rate / 2.0],
            }
        });
        let beats = match (&grid, region) {
            (Some(grid), _) => grid.beat_at(end) - grid.beat_at(start),
            (None, Some(_)) => guess_beats((end - start) / rate),
            (None, None) => 2f64.powi(d.loop_size),
        };
        let levels = self.part_levels(source);
        // Si solo se oye una parte, el nombre lo dice.
        let mut heard = (0..PARTS).filter(|part| levels[*part] > 0.0);
        let part = match (&d.stems, heard.next(), heard.next()) {
            (Some(stems), Some(only), None) => format!(" ({})", stems.name(only).to_lowercase()),
            _ => String::new(),
        };
        let take = Take {
            name: track.title.clone() + &part,
            track,
            stems: d.stems.clone().filter(|_| levels.iter().any(|l| *l != 1.0)).map(|stems| (stems, levels)),
            start,
            end,
            beat: (end - start) / beats,
            semitones: if d.keylock { d.key } else { 0.0 },
            level: loudness::correction(d.loudness),
        };
        self.fetch(deck, at, move || Cell::capture(&take));
    }

    pub(super) fn fetch(&mut self, deck: usize, at: (usize, usize), make: impl FnOnce() -> Result<Cell, String> + Send + 'static) {
        let Some(s) = self.decks[deck].remix.as_mut().filter(|s| !s.waiting.contains(&at)) else { return };
        s.waiting.push(at);
        s.chosen = Some(at);
        self.sets.fetch((deck, s.request, at.0, at.1), make);
    }

    /// Lleva un archivo a una celda: a esa, a la elegida si está libre o a la primera libre
    /// desde la página que se ve.
    pub(super) fn fill_cell(&mut self, deck: usize, path: PathBuf, at: Option<(usize, usize)>) {
        let Some(s) = &self.decks[deck].remix else { return };
        let free = |at: &(usize, usize)| s.set.cells[at.0][at.1].is_none() && !s.waiting.contains(at);
        let page = s.reach / PAGE * PAGE * COLUMNS;
        let mut all = (page..CELLS * COLUMNS).chain(0..page).map(|i| (i % COLUMNS, i / COLUMNS));
        match at.or(s.chosen.filter(free)).or_else(|| all.find(free)) {
            Some(at) => self.fetch(deck, at, move || Cell::open(&path)),
            None => self.say(trf!("El plato {} no tiene ninguna celda libre.", LETTER[deck])),
        }
    }

    /// Lanza el sonido de una celda o, si está libre, captura en ella.
    fn press_cell(&mut self, deck: usize, at: (usize, usize), holder: Holder) {
        let shot = self.shot(deck, at.0, at.1);
        let Some(s) = &mut self.decks[deck].remix else { return };
        let (column, cell) = at;
        s.chosen = Some(at);
        if s.waiting.contains(&at) {
            return;
        }
        let Some((c, shot)) = s.set.cells[column][cell].as_ref().zip(shot) else {
            match self.source_of(deck) {
                Some(source) => self.capture(deck, at, source),
                None => self.say(tr("No hay ningún plato de pista del que capturar.")),
            }
            return;
        };
        if c.gate {
            s.held.push((column, cell, holder));
        }
        self.send(Command::Fire { deck, column, shot });
    }

    /// Calla las celdas que solo suenan mientras se mantienen, si ya se han soltado.
    pub(super) fn release_cells(&mut self, down: impl Fn(&Self, Holder) -> bool) {
        for deck in 0..DECKS {
            let held = self.decks[deck].remix.as_ref().map_or(Vec::new(), |s| s.held.clone());
            for (column, cell, holder) in held {
                if !down(self, holder) {
                    self.send(Command::Let { deck, column, cell });
                    if let Some(s) = &mut self.decks[deck].remix {
                        s.held.retain(|h| *h != (column, cell, holder));
                    }
                }
            }
        }
    }

    /// Calla las cuatro columnas y para la secuencia. Mientras se graba una, queda grabado.
    pub(super) fn hush_all(&mut self, deck: usize) {
        if self.remote.shared.decks[deck].sequence.stage() == Stage::Playing {
            self.toggle_sequence(deck);
        }
        (0..COLUMNS).for_each(|column| self.send(Command::Hush { deck, column }));
    }

    fn set_knobs(&mut self, deck: usize, column: usize, knobs: Knobs) {
        if let Some(s) = &mut self.decks[deck].remix
            && s.set.knobs[column] != knobs
        {
            s.set.knobs[column] = knobs;
            self.send(Command::Column { deck, column, controls: knobs.controls() });
            self.touch(deck);
        }
    }

    fn edit_knobs(&mut self, deck: usize, column: usize, change: impl FnOnce(&mut Knobs)) {
        if let Some(mut knobs) = self.decks[deck].remix.as_ref().map(|s| s.set.knobs[column]) {
            change(&mut knobs);
            self.set_knobs(deck, column, knobs);
        }
    }

    /// Conservar el tono en las cuatro columnas.
    pub(super) fn keylock_columns(&mut self, deck: usize, on: bool) {
        (0..COLUMNS).for_each(|column| self.edit_knobs(deck, column, |k| k.keylock = on));
    }

    /// Deja sola una columna o, si ya lo estaba, vuelven todas.
    fn solo_column(&mut self, deck: usize, column: usize) {
        let Some(s) = &self.decks[deck].remix else { return };
        let alone = (0..COLUMNS).all(|c| s.set.knobs[c].muted == (c != column));
        for c in 0..COLUMNS {
            self.edit_knobs(deck, c, |k| k.muted = !alone && c != column);
        }
    }

    fn send_quantum(&mut self, deck: usize) {
        if let Some(s) = &self.decks[deck].remix {
            let beats = s.set.quantize.then(|| 2f64.powi(s.set.quantum));
            self.send(Command::Quantum { deck, beats });
        }
    }

    fn set_quantum(&mut self, deck: usize, on: bool, quantum: i32) {
        if let Some(s) = &mut self.decks[deck].remix {
            (s.set.quantize, s.set.quantum) = (on, quantum.clamp(*QUANTA.start(), *QUANTA.end()));
        }
        self.send_quantum(deck);
        self.touch(deck);
    }

    /// Cambia el tempo propio del plato.
    pub(super) fn set_base(&mut self, deck: usize, bpm: f64) {
        if let Some(s) = &mut self.decks[deck].remix {
            s.set.bpm = bpm.clamp(40.0, 250.0);
            let grid = Some(base(s.set.bpm));
            self.send(Command::Grid { deck, grid });
            self.touch(deck);
        }
    }

    /// Cambia cómo suena una celda, también si ya está sonando.
    fn edit_cell(&mut self, deck: usize, at: (usize, usize), change: impl FnOnce(&mut Cell)) {
        if let Some(s) = &mut self.decks[deck].remix
            && let Some(cell) = &mut s.set.cells[at.0][at.1]
        {
            change(cell);
            self.touch(deck);
            self.retouch(deck, at);
        }
    }

    fn retouch(&mut self, deck: usize, (column, cell): (usize, usize)) {
        let d = &self.decks[deck];
        let found = d.remix.as_ref().and_then(|s| s.set.cells[column][cell].as_ref());
        if let Some(play) = found.map(|c| c.play(d.auto_gain, d.key)) {
            self.send(Command::Retouch { deck, column, cell, play });
        }
    }

    /// El tono o la ganancia del canal han cambiado: lo nota lo que suena y la secuencia.
    pub(super) fn retouch_playing(&mut self, deck: usize) {
        for column in 0..COLUMNS {
            for cell in self.cells_in_use(deck, column) {
                self.retouch(deck, (column, cell));
            }
        }
    }

    /// Lo que hacen las teclas en un plato de remezcla. Devuelve `false` si es lo de siempre.
    pub(super) fn remix_key(&mut self, deck: usize, action: Action, holder: Holder, hits: usize, first: bool, shift: bool) -> bool {
        let Some(s) = &mut self.decks[deck].remix else { return false };
        match action {
            Action::Hot(slot) if first => {
                let (column, cell) = (slot % COLUMNS, s.reach + slot / COLUMNS);
                if shift {
                    self.send(Command::Hush { deck, column });
                } else {
                    self.press_cell(deck, (column, cell), holder);
                }
            }
            Action::Back => s.reach = s.reach.saturating_sub(REACH * hits),
            Action::Forward => s.reach = (s.reach + REACH * hits).min(CELLS - REACH),
            Action::Cue(_) | Action::CuePlay if first => self.hush_all(deck),
            Action::MutePart(column) if first && shift => self.solo_column(deck, column),
            Action::MutePart(column) if first => self.edit_knobs(deck, column, |k| k.muted ^= true),
            Action::ToggleLoop if first => {
                let (on, quantum) = (s.set.quantize, s.set.quantum);
                self.set_quantum(deck, !on, quantum);
            }
            Action::HalveLoop | Action::DoubleLoop if first => {
                let step = if action == Action::DoubleLoop { 1 } else { -1 };
                let quantum = s.set.quantum + step;
                self.set_quantum(deck, true, quantum);
            }
            Action::LoopIn if first => self.record_sequence(deck),
            Action::LoopOut if first => self.toggle_sequence(deck),
            Action::Flux | Action::Reverse | Action::Stems if first => {
                self.say(tr("Esa tecla es para los platos de pista."));
            }
            Action::Hot(_) | Action::Cue(_) | Action::CuePlay | Action::MutePart(_) | Action::ToggleLoop => {}
            Action::HalveLoop | Action::DoubleLoop | Action::LoopIn | Action::LoopOut => {}
            Action::Flux | Action::Reverse | Action::Stems => {}
            _ => return false,
        }
        true
    }

    /// Nombre del conjunto, de dónde se captura y tempo.
    pub(super) fn remix_header(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let mut row = Row { rect, gap: 6.0 };
        let bpm = self.decks[deck].bpm().unwrap_or(0.0);
        let Some(s) = &self.decks[deck].remix else { return };
        let cell = row.right(60.0);
        let own = s.set.bpm;
        let response = ui.allocate_rect(cell, Sense::click()).on_hover_text(trf!("Tempo propio: {}. Pulsa para cambiarlo", format_args!("{own:.2}")));
        let ink = if response.hovered() { DECK[deck] } else { TEXT };
        ui.painter().text(cell.right_center(), Align2::RIGHT_CENTER, format!("{bpm:.2}"), digits(15.0), ink);
        if response.clicked() {
            self.grid_open = !(self.grid_open && self.grid_deck == deck);
            self.grid_deck = deck;
        }

        if let Some(source) = self.source_of(deck) {
            let from = ui.painter().layout_no_wrap(tr("DE").into(), font(10.0), DIM);
            let cell = row.right(from.size().x + 34.0).shrink2(vec2(0.0, 2.0));
            let (name, beats) = (LETTER[source], beats_label(self.loop_beats(source)));
            let help = match self.region(source) {
                Some(_) => trf!("Al pulsar una celda libre se copia el bucle del plato {}. Pulsa para capturar de otro", name),
                None => trf!("Al pulsar una celda libre se copian {} golpes del plato {}. Pulsa para capturar de otro", beats, name),
            };
            let response = button(ui, cell, "", false, TEXT).on_hover_text(help);
            let start = pos2(cell.left() + 9.0, cell.center().y - from.size().y / 2.0);
            ui.painter().galley(start, from, DIM);
            ui.painter().text(cell.right_center() - vec2(13.0, 0.0), Align2::CENTER_CENTER, name, font(13.0), DECK[source]);
            if response.clicked() {
                self.next_source(deck, source);
            }
        }

        let loading = self.decks[deck].loading.is_some();
        let Some(s) = &mut self.decks[deck].remix else { return };
        if let Some((name, fresh)) = &mut s.renaming {
            if let Some(done) = rename(ui, rename_id(), Some(row.rect), name, fresh) {
                s.renaming = None;
                let old = s.set.name.clone();
                if let Some(new) = done {
                    self.rename_set(&old, &new);
                }
            }
            return;
        }
        let title = ui.allocate_rect(row.rect, Sense::click()).on_hover_text(tr("Pulsa para cambiar el nombre. Se guarda solo"));
        if title.clicked() {
            s.renaming = Some((s.set.name.clone(), true));
        }
        let ink = if title.hovered() { DECK[deck] } else { TEXT };
        let used = line(ui.painter(), row.rect, &s.set.name, 15.0, ink) + 10.0;
        let count = s.set.cells.iter().flatten().flatten().count();
        let second = match count {
            _ if loading => tr("Cargando…").into(),
            0 => tr("Plato de remezcla").into(),
            1 => tr("1 sonido").into(),
            n => trf!("{} sonidos", n),
        };
        if used + 40.0 < row.rect.width() {
            line(ui.painter(), row.rect.with_min_x(row.rect.left() + used), &second, 12.5, DIM);
        }
    }

    /// PLAY, STOP, páginas, la secuencia y cuándo entran los sonidos.
    pub(super) fn remix_transport(&mut self, ui: &mut egui::Ui, bar: Rect, deck: usize) {
        ui.painter().rect_filled(bar, 0.0, BAR);
        let mut row = Row { rect: bar.shrink2(vec2(8.0, 3.0)), gap: 4.0 };
        self.play_button(ui, row.left(56.0), deck);
        let help = trf!("Callar las cuatro columnas en el próximo golpe y parar la secuencia{}", self.key_of(Action::Cue(deck)));
        if pressed(&plain(ui, row.left(44.0), "STOP", false, YELLOW).on_hover_text(help)) {
            self.hush_all(deck);
        }
        row.rect.min.x += 10.0;

        let columns = &self.remote.shared.decks[deck].columns;
        let playing: Vec<usize> = columns.iter().map(|c| c.cell.load(Relaxed) / PAGE).collect();
        let Some(s) = &mut self.decks[deck].remix else { return };
        for page in 0..CELLS / PAGE {
            let cell = row.left(24.0);
            let response = plain(ui, cell, &(page + 1).to_string(), s.reach / PAGE == page, DECK[deck]);
            // Una luz avisa de que algo de esa página está sonando.
            if playing.contains(&page) {
                ui.painter().circle_filled(cell.right_top() + vec2(-3.0, 4.0), 2.0, GREEN);
            }
            if response.on_hover_text(tr("Página de sonidos")).clicked() {
                s.reach = page * PAGE;
            }
        }

        let (quantize, quantum) = (s.set.quantize, s.set.quantum);
        let bigger = row.right(20.0);
        let middle = row.right(40.0);
        let smaller = row.right(20.0);
        for (cell, step, help) in [(smaller, -1, tr("La mitad")), (bigger, 1, tr("El doble"))] {
            if arrow_button(ui, cell, step as f32, false, DECK[deck]).on_hover_text(help).clicked() {
                self.set_quantum(deck, true, quantum + step);
            }
        }
        let label = beats_label(2f64.powi(quantum));
        let help = tr("Los sonidos entran en múltiplos de tantos golpes. Apagado, entran al momento");
        if button(ui, middle, &label, quantize, DECK[deck]).on_hover_text(help).clicked() {
            self.set_quantum(deck, !quantize, quantum);
        }
        // Si no hay sitio para todo, lo que sobra es el nombre.
        if row.rect.width() > BUTTONS + 44.0 {
            let name = row.right(40.0);
            ui.painter().text(name.right_center(), Align2::RIGHT_CENTER, "QUANT", font(10.5), DIM);
        }
        row.rect.min.x += 8.0;
        self.sequence_row(ui, row.rect, deck);
    }

    /// Las cuatro columnas: lo que suena, sus mandos y las celdas.
    pub(super) fn remix_columns(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        const GAP: f32 = 4.0;
        let width = (rect.width() - GAP * (COLUMNS - 1) as f32) / COLUMNS as f32;
        let strip = (rect.height() * 0.17).clamp(15.0, 30.0).round();
        let top = strip + 2.0 + 18.0 + 3.0;
        // Si no caben las cuatro filas de la página, se ven las dos que manejan las teclas.
        let rows = if rect.height() - top >= PAGE as f32 * 18.0 { PAGE } else { REACH };
        let reach = self.decks[deck].remix.as_ref().map_or(0, |s| s.reach);
        let first = reach / rows * rows;
        let height = (rect.height() - top + 2.0) / rows as f32;
        for column in 0..COLUMNS {
            let left = rect.left() + column as f32 * (width + GAP);
            let column_rect = Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height()));
            self.column_strip(ui, column_rect.with_max_y(rect.top() + strip), deck, column);
            self.column_knobs(ui, Rect::from_min_size(pos2(left, rect.top() + strip + 2.0), vec2(width, 18.0)), deck, column);
            for i in 0..rows {
                let min = pos2(left, rect.top() + top + i as f32 * height);
                let place = Rect::from_min_size(min, vec2(width, height - 2.0));
                self.cell(ui, place, deck, (column, first + i));
            }
        }
    }

    /// Onda de lo que suena en una columna. Pulsarla la calla.
    pub(super) fn column_strip(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize, column: usize) {
        let id = ui.scope_id().with(("columna", deck, column));
        let response = ui.interact(rect, id, Sense::click());
        let state = &self.remote.shared.decks[deck].columns[column];
        let (cell, position) = (state.cell.load(Relaxed), state.position.get());
        let Some(s) = &self.decks[deck].remix else { return };
        let knobs = s.set.knobs[column];
        let painter = ui.painter().with_clip_rect(rect);
        painter.rect_filled(rect, 2.0, WELL);
        if let Some(c) = s.set.cells[column].get(cell).and_then(Option::as_ref) {
            let columns = &c.sound.waveform.detail;
            let count = rect.width() as usize;
            let bin = |i: usize| ((c.start + (c.end - c.start) * i as f64 / count as f64) / BIN as f64) as usize;
            let (light, scale) = if knobs.muted { (0.16, 1.0) } else { (1.0, controls::fader(knobs.volume).sqrt()) };
            let mut mesh = Mesh::default();
            for i in 0..count {
                let from = bin(i).min(columns.len());
                let to = bin(i + 1).max(from + 1).min(columns.len());
                let peak = columns[from..to].iter().fold(Column::default(), |a, b| a.max(*b));
                let x = [i, i + 1].map(|i| rect.left() + i as f32);
                wave::bar(&mut mesh, rect, x, peak.peak as f32 / 255.0 * 0.92 * scale, wave::shade(self.settings.look, peak, light));
            }
            painter.add(Shape::mesh(mesh));
            let x = egui::lerp(rect.x_range(), ((position - c.start) / (c.end - c.start)) as f32);
            painter.vline(x, rect.y_range(), Stroke::new(1.5, TEXT));
        }
        if response.hovered() || knobs.muted {
            painter.rect_stroke(rect, 2.0, Stroke::new(1.0, if knobs.muted { ACCENT } else { LINE }), StrokeKind::Inside);
        }
        let help = trf!("Callar o devolver la columna{}. Con Mayús, dejarla sola", self.key_of(Action::MutePart(column)));
        if pressed(&response.on_hover_text(help)) {
            if ui.input(|i| i.modifiers.shift) {
                self.solo_column(deck, column);
            } else {
                self.edit_knobs(deck, column, |k| k.muted ^= true);
            }
        }
    }

    fn column_knobs(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize, column: usize) {
        let Some(mut knobs) = self.decks[deck].remix.as_ref().map(|s| s.set.knobs[column]) else { return };
        let mut row = Row { rect, gap: 1.0 };
        let dial = (rect.width() * 0.18).clamp(18.0, 24.0);
        tiny_knob(ui, row.left(dial), &mut knobs.volume, 1.0, 0.0, TEXT).on_hover_text(tr("Volumen de la columna"));
        let ink = if (knobs.filter - 0.5).abs() > 0.005 { YELLOW } else { DIM };
        tiny_knob(ui, row.left(dial), &mut knobs.filter, 0.5, 0.5, ink)
            .on_hover_text(tr("Filtro: a la izquierda, graves; a la derecha, agudos"));
        row.rect.min.x += 3.0;
        let width = ((row.rect.width() - 3.0) / 4.0).min(26.0);
        row.rect.min.x = row.rect.right() - width * 4.0 - 3.0;
        let color = DECK[deck];
        let ink = |on: bool| if on { BACKGROUND } else { TEXT };

        let cell = row.left(width);
        let help = tr("Conservar el tono aunque cambie el tempo");
        knobs.keylock ^= button(ui, cell, "", knobs.keylock, color).on_hover_text(help).clicked();
        note(ui.painter(), cell.center(), ink(knobs.keylock));
        let help = tr("Pasar por las unidades de efectos del plato");
        knobs.fx ^= button(ui, row.left(width), "FX", knobs.fx, color).on_hover_text(help).clicked();
        let cell = row.left(width);
        let help = tr("Escuchar esta columna en los auriculares, con el canal cerrado");
        knobs.monitor ^= button(ui, cell, "", knobs.monitor, color).on_hover_text(help).clicked();
        headphones_sized(ui.painter(), cell.center() - vec2(0.0, 1.0), 0.72, ink(knobs.monitor));
        let help = tr("PUNCH: el sonido nuevo entra por donde iría, en vez de por el principio");
        knobs.punch ^= button(ui, row.left(width), "P", knobs.punch, color).on_hover_text(help).clicked();
        self.set_knobs(deck, column, knobs);
    }

    fn cell(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize, at: (usize, usize)) {
        let (column, cell) = at;
        let id = ui.scope_id().with(("celda", deck, column, cell));
        let response = ui.interact(rect, id, Sense::click());
        let state = &self.remote.shared.decks[deck].columns[column];
        let (playing, next) = (state.cell.load(Relaxed) == cell, state.next.load(Relaxed) == cell);
        let stopping = playing && state.stopping.load(Relaxed);
        let running = self.playing(deck);
        let key = (self.focus == deck).then(|| self.reach_of(deck, at)).flatten();
        let source = self.source_of(deck);
        let Some(s) = &self.decks[deck].remix else { return };
        let color = DECK[deck];
        // Lo que espera su golpe parpadea.
        let blink = ui.input(|i| i.time) % 0.4 < 0.2;
        let lit = if next || stopping { blink && running || (playing && !running) } else { playing };
        let p = ui.painter();
        let mut text = rect.with_min_x(rect.left() + 7.0).with_max_x(rect.right() - 5.0);
        let ink = if lit { BACKGROUND } else { TEXT };
        if key.is_some() {
            text.max.x -= 12.0;
        }
        match &s.set.cells[column][cell] {
            Some(c) => {
                let fill = if lit { color } else if response.hovered() { LINE } else { RAISED };
                p.rect_filled(rect, 2.0, fill);
                let kind = if c.looped { GREEN } else { POINT };
                p.rect_filled(rect.with_max_x(rect.left() + 2.5), 0.0, if lit { BACKGROUND } else { kind });
                kind_icon(p, pos2(text.left() + 5.0, rect.center().y), c.looped, ink);
                line(p, text.with_min_x(text.left() + 15.0), &c.name, 11.5, ink);
            }
            None => {
                p.rect_filled(rect, 2.0, WELL);
                p.rect_stroke(rect, 2.0, Stroke::new(1.0, if response.hovered() { DIM } else { RAISED }), StrokeKind::Inside);
                if s.waiting.contains(&at) {
                    line(p, text, tr("Cargando…"), 11.0, DIM);
                } else if response.hovered()
                    && let Some(source) = source
                {
                    line(p, text, &trf!("Capturar de {}", LETTER[source]), 11.0, DIM);
                }
            }
        }
        if let Some(name) = &key {
            let ink = if lit { BACKGROUND } else { DIM };
            p.text(rect.right_center() - vec2(5.0, 0.0), Align2::RIGHT_CENTER, name, font(10.5), ink);
        }
        if s.chosen == Some(at) {
            p.rect_stroke(rect, 2.0, Stroke::new(1.0, TEXT.gamma_multiply(0.8)), StrokeKind::Inside);
        }

        // Se puede soltar encima una canción, o el título de un plato para capturar de él.
        if response.dnd_hover_payload::<Dragged>().is_some() || response.dnd_hover_payload::<Grabbed>().is_some()
            || response.dnd_hover_payload::<LoopGrip>().is_some()
        {
            ui.painter().rect_stroke(rect, 2.0, Stroke::new(2.0, color), StrokeKind::Inside);
        }
        if let Some(song) = dropped::<Dragged>(&response) {
            self.focus = deck;
            self.fill_cell(deck, song.path.clone(), Some(at));
        } else if let Some(source) = dropped::<Grabbed>(&response) {
            self.focus = deck;
            self.capture(deck, at, source.0);
        } else if dropped::<LoopGrip>(&response).is_some() {
            self.focus = deck;
            self.drop_loop(deck, at);
        } else if pressed(&response) {
            if ui.input(|i| i.modifiers.shift) {
                self.send(Command::Hush { deck, column });
            } else {
                self.press_cell(deck, at, Holder::Mouse);
            }
        } else if response.secondary_clicked()
            && let Some(s) = &mut self.decks[deck].remix
        {
            s.chosen = Some(at);
        }
        response.context_menu(|ui| self.cell_menu(ui, deck, at));
    }

    /// La tecla que lanza una celda, si está entre las que se manejan ahora.
    fn reach_of(&self, deck: usize, (column, cell): (usize, usize)) -> Option<String> {
        let row = cell.checked_sub(self.decks[deck].remix.as_ref()?.reach).filter(|row| *row < REACH)?;
        self.key_cap(Action::Hot(row * COLUMNS + column))
    }

    fn cell_menu(&mut self, ui: &mut egui::Ui, deck: usize, at: (usize, usize)) {
        let source = self.source_of(deck);
        let Some(s) = &mut self.decks[deck].remix else { return };
        let filled = s.set.cells[at.0][at.1].clone();
        if let Some(cell) = &mut s.set.cells[at.0][at.1] {
            // Se puede escribir en cuanto se pulsa, y Intro cierra.
            let edit = ui.add(TextEdit::singleline(&mut cell.name).id(rename_id()).desired_width(170.0));
            if edit.changed() {
                self.touch(deck);
            }
            if edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                ui.close();
            }
            ui.separator();
        } else if let Some(source) = source
            && ui.button(trf!("Capturar del plato {}", LETTER[source])).clicked()
        {
            self.capture(deck, at, source);
        }
        if ui.button(tr("Elegir un archivo…")).clicked() {
            self.pick(ui.ctx(), Pick::Cell { deck, column: at.0, cell: at.1 });
        }
        if let Some(cell) = &filled
            && ui.button(tr("Copiar")).clicked()
        {
            self.copied = Some(cell.clone());
        }
        if self.copied.is_some() && ui.button(tr("Pegar aquí")).clicked() {
            self.put_cell(deck, at, self.copied.clone());
        }
        if filled.is_some() && ui.button(tr("Borrar")).clicked() {
            self.put_cell(deck, at, None);
        }
    }

    /// Ajustes del sonido elegido.
    pub(super) fn remix_params(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let source = self.source_of(deck);
        let Some(s) = &self.decks[deck].remix else { return };
        let Some((at, cell)) = s.chosen.and_then(|at| Some((at, s.set.cells[at.0][at.1].clone()?))) else {
            let help = match source {
                Some(source) => trf!("Pulsa una celda libre para capturar del plato {}, o suelta en ella una canción.", LETTER[source]),
                None => tr("Suelta una canción en una celda libre.").into(),
            };
            line(ui.painter(), rect.shrink2(vec2(2.0, 0.0)), &help, 12.0, DIM);
            return;
        };
        let mut new = cell.clone();
        let color = DECK[deck];
        let mut row = Row { rect, gap: 2.0 };

        let place = row.left(26.0);
        let kind = if new.looped { GREEN } else { POINT };
        let help = if new.looped { tr("Se repite. Pulsa para que suene una vez") } else { tr("Suena una vez. Pulsa para que se repita") };
        new.looped ^= button(ui, place, "", true, kind).on_hover_text(help).clicked();
        kind_icon(ui.painter(), place.center(), cell.looped, BACKGROUND);
        let help = tr("Suena solo mientras se mantiene pulsado");
        new.gate ^= button(ui, row.left(36.0), "GATE", new.gate, color).on_hover_text(help).clicked();
        new.reverse ^= button(ui, row.left(30.0), "REV", new.reverse, color).on_hover_text(tr("Suena hacia atrás")).clicked();
        let help = tr("Se adapta al tempo del plato. Apagado, suena a su velocidad");
        new.synced ^= button(ui, row.left(36.0), "SYNC", new.synced, color).on_hover_text(help).clicked();
        row.rect.min.x += 6.0;

        let (down, middle, up) = (row.left(16.0), row.left(28.0), row.left(16.0));
        for (place, step) in [(down, -1.0), (up, 1.0)] {
            if arrow_button(ui, place, step, false, TEXT).on_hover_text(tr("Bajar o subir un semitono este sonido")).clicked() {
                new.semitones = (new.semitones + step as f64).clamp(-12.0, 12.0);
            }
        }
        let label = if cell.semitones == 0.0 { "0".into() } else { key_label(cell.semitones) };
        let zero = button(ui, middle, &label, false, TEXT).on_hover_text(tr("Tono, en semitonos. Pulsa para dejarlo como era"));
        if zero.clicked() {
            new.semitones = 0.0;
        }
        row.rect.min.x += 6.0;

        let mut v = new.gain / 24.0 + 0.5;
        let dial = tiny_knob(ui, row.left(20.0), &mut v, 0.5, 0.5, color).on_hover_text(tr("Ganancia de este sonido, en decibelios"));
        if dial.changed() {
            new.gain = (v - 0.5) * 24.0;
        }
        let place = row.left(30.0);
        ui.painter().text(place.left_center() + vec2(1.0, 0.0), Align2::LEFT_CENTER, format!("{:+.1}", cell.gain), digits(10.5), DIM);
        row.rect.min.x += 4.0;

        for (label, factor, help) in [("÷2", 2.0, tr("Contar la mitad de golpes")), ("×2", 0.5, tr("Contar el doble de golpes"))] {
            if button(ui, row.left(24.0), label, false, TEXT).on_hover_text(help).clicked() {
                new.beat *= factor;
            }
        }
        let place = row.left(46.0);
        let drag = ui.interact(place, ui.scope_id().with(("bpm de celda", deck)), Sense::drag());
        let ink = if drag.hovered() || drag.dragged() { color } else { TEXT };
        ui.painter().text(place.center(), Align2::CENTER_CENTER, format!("{:.2}", cell.bpm()), digits(11.5), ink);
        let move_by = -drag.drag_delta().y as f64 * if ui.input(|i| i.modifiers.shift) { 0.01 } else { 0.1 };
        if move_by != 0.0 {
            new.beat *= cell.bpm() / (cell.bpm() + move_by).clamp(30.0, 400.0);
        }
        drag.on_hover_text(tr("BPM de este sonido. Arrastra hacia arriba o hacia abajo")).on_hover_cursor(CursorIcon::ResizeVertical);
        row.rect.min.x += 4.0;

        // Donde empieza el sonido. Con Mayús, casi muestra a muestra.
        let fine = ui.input(|i| i.modifiers.shift);
        let step = if fine { cell.sound.sample_rate as f64 / 1000.0 } else { cell.beat / 32.0 };
        let (back, middle, forward) = (row.left(16.0), row.left(26.0), row.left(16.0));
        for (place, direction) in [(back, -1.0), (forward, 1.0)] {
            let help = tr("Mover dónde empieza, de 1/32 en 1/32 de golpe. Con Mayús, un milisegundo");
            if arrow_button(ui, place, direction, false, TEXT).on_hover_text(help).clicked() {
                new.nudge(step * direction as f64);
            }
        }
        ui.painter().text(middle.center(), Align2::CENTER_CENTER, tr("INI"), font(10.5), DIM);
        row.rect.min.x += 6.0;
        if row.rect.width() > 50.0 {
            line(ui.painter(), row.rect, &cell.name, 11.5, DIM);
        }

        let facts = |c: &Cell| (c.looped, c.gate, c.reverse, c.synced, c.semitones, c.gain, c.beat, c.start);
        if facts(&new) != facts(&cell) {
            self.edit_cell(deck, at, |c| *c = new);
        }
    }

    /// Menú de la letra del plato: de qué clase es.
    pub(super) fn deck_menu(&mut self, ui: &mut egui::Ui, deck: usize) {
        let (remix, live) = (self.is_remix(deck), self.decks[deck].live);
        if ui.selectable_label(!remix && !live, tr("Plato de pista")).clicked() {
            self.make_track(deck);
        }
        if ui.selectable_label(remix, tr("Plato de remezcla")).clicked() {
            self.make_remix(deck);
        }
        if ui.selectable_label(live, tr("Entrada en directo")).clicked() {
            self.make_live(deck);
        }
        if !self.sets.names.is_empty() {
            ui.menu_button(tr("Abrir una remezcla"), |ui| {
                for name in self.sets.names.clone() {
                    if ui.button(&name).clicked() {
                        self.load_set(deck, name);
                    }
                }
            });
        }
    }

    /// Los conjuntos guardados, como ramas del árbol de la biblioteca.
    pub(super) fn set_nodes(&mut self, ui: &mut egui::Ui) {
        for name in self.sets.names.clone() {
            if let Some((old, new, fresh)) = &mut self.tree.renaming_set
                && *old == name
            {
                if let Some(done) = rename(ui, rename_id(), None, new, fresh) {
                    self.tree.renaming_set = None;
                    if let Some(new) = done {
                        self.rename_set(&name, &new);
                    }
                }
                continue;
            }
            let place = (0..DECKS).find(|d| self.decks[*d].remix.as_ref().is_some_and(|s| s.set.name == name));
            let response = super::browser::set_node(ui, &name, place);
            carry(ui, &response, &name);
            response.dnd_set_drag_payload(Carried(name.clone()));
            if response.double_clicked() {
                self.load_set(self.focus, name.clone());
            }
            let response = response.on_hover_text(tr("Arrástrala a un plato, o haz doble clic para abrirla en el plato activo"));
            response.context_menu(|ui| {
                for deck in self.visible_decks() {
                    if ui.button(trf!("Abrir en {}", LETTER[*deck])).clicked() {
                        self.load_set(*deck, name.clone());
                    }
                }
                ui.separator();
                if ui.button(tr("Cambiar el nombre")).clicked() {
                    self.tree.renaming_set = Some((name.clone(), name.clone(), true));
                }
                ui.menu_button(tr("Borrar la remezcla"), |ui| {
                    ui.label(tr("Se borran también sus sonidos. Tus canciones, no."));
                    if ui.button(tr("Borrar")).clicked() {
                        self.delete_set(&name);
                    }
                });
            });
        }
    }
}

/// Dos flechas en círculo si se repite; una flecha hasta una raya si suena una vez.
pub(super) fn kind_icon(painter: &egui::Painter, center: egui::Pos2, looped: bool, color: Color32) {
    let stroke = Stroke::new(1.3, color);
    if looped {
        // Un círculo casi entero que acaba en punta, arriba a la derecha.
        let point = |a: f32, radius: f32| center + vec2(a.sin(), -a.cos()) * radius;
        painter.add(Shape::line((0..=12).map(|i| point(1.2 + i as f32 * 0.4, 3.9)).collect(), stroke));
        let head = vec![point(-0.45, 6.3), point(0.35, 3.9), point(-0.45, 1.5)];
        painter.add(Shape::convex_polygon(head, color, Stroke::NONE));
    } else {
        painter.line_segment([center + vec2(-5.0, 0.0), center + vec2(1.0, 0.0)], stroke);
        arrow(painter, center + vec2(0.5, 0.0), 0.7, color);
        painter.vline(center.x + 4.5, center.y - 4.0..=center.y + 4.0, stroke);
    }
}
