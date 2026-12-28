//! Un plato: información, ondas, transporte, bucles, puntos guardados y tempo.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Rect, Response, Stroke, StrokeKind, pos2, vec2};

use super::{
    App, Held, NUDGE, TEMPO_RANGES,
    favorites::carry,
    keys::Holder,
    remix::{Carried, Grabbed},
    stems::CONTROLS,
    theme::*,
    wave,
    widgets::*,
};
use crate::language::{decimal, tr};
use crate::{controls, engine::Command, notes::SLOTS};

pub(super) const CUE_HELP: &str =
    "Parado: fija el punto. En el punto: suena mientras lo mantienes. Sonando: vuelve y para.";

/// Pista arrastrada desde la lista.
pub(super) struct Dragged {
    pub path: std::path::PathBuf,
    /// Su sitio en la lista de la que sale.
    pub order: usize,
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0) as u32;
    format!("{:02}:{:02}", s / 60, s % 60)
}

/// Golpes en el estilo de los DJ: 1/8, 1/2, 1, 4, 32…
pub(super) fn beats_label(beats: f64) -> String {
    let inverse = 1.0 / beats;
    if beats >= 0.99 && (beats - beats.round()).abs() < 0.02 {
        format!("{:.0}", beats)
    } else if beats < 0.99 && (inverse - inverse.round()).abs() < 0.02 * inverse {
        format!("1/{:.0}", inverse)
    } else {
        decimal(format!("{beats:.1}"))
    }
}

/// Reparte rectángulos de izquierda a derecha.
pub(super) struct Row {
    pub rect: Rect,
    pub gap: f32,
}

impl Row {
    pub fn left(&mut self, width: f32) -> Rect {
        let cell = self.rect.with_max_x(self.rect.left() + width);
        self.rect.min.x += width + self.gap;
        cell
    }

    pub fn right(&mut self, width: f32) -> Rect {
        let cell = self.rect.with_min_x(self.rect.right() - width);
        self.rect.max.x -= width + self.gap;
        cell
    }
}

impl App {
    pub(super) fn deck(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let back = self.deck_back(ui, rect, deck);

        // De abajo arriba: fila avanzada, transporte, onda completa. Lo que sobra es para la onda.
        let area = rect.shrink2(vec2(8.0, 5.0));
        let advanced = area.with_min_y(area.bottom() - 22.0);
        let bar = Rect::from_min_max(pos2(rect.left(), advanced.top() - 36.0), pos2(rect.right(), advanced.top() - 5.0));
        let remix = self.is_remix(deck);
        let upper = area.with_max_y(bar.top() - 5.0);
        let (body, tempo) = upper.split_left_right_at_x(upper.right() - 50.0);
        if self.decks[deck].live {
            self.live_deck(ui, area, bar, deck);
            self.letter(ui, tempo, deck);
            return self.deck_edges(ui, rect, &back, deck);
        }
        if remix {
            self.remix_params(ui, advanced, deck);
            self.remix_transport(ui, bar, deck);
        } else {
            self.advanced(ui, advanced, deck);
            self.transport(ui, bar, deck);
        }

        let body = body.with_max_x(body.right() - 8.0);
        self.tempo(ui, tempo, deck);
        let head = body.with_max_y(body.top() + 22.0);
        if remix {
            self.remix_header(ui, head, deck);
        } else {
            self.header(ui, head, deck);
        }
        self.phase_row(ui, body.with_min_y(body.top() + 24.0).with_max_y(body.top() + 42.0), deck);

        let waves = body.with_min_y(body.top() + 46.0);
        if remix {
            self.remix_columns(ui, waves, deck);
        } else {
            self.waves(ui, waves, deck);
        }

        self.deck_edges(ui, rect, &back, deck);
    }

    /// El fondo, que recibe las pistas que se sueltan encima.
    pub(super) fn deck_back(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) -> Response {
        let back = ui.interact(rect, ui.scope_id().with(("plato", deck)), egui::Sense::hover());
        ui.painter().rect_filled(rect, 2.0, PANEL);
        if ui.rect_contains_pointer(rect) && ui.input(|i| i.pointer.primary_pressed()) {
            self.focus = deck;
        }
        back
    }

    /// El borde del plato activo, y lo que se suelta encima.
    pub(super) fn deck_edges(&mut self, ui: &mut egui::Ui, rect: Rect, back: &Response, deck: usize) {
        let color = DECK[deck];
        if self.focus == deck {
            let stroke = Stroke::new(1.0, color.gamma_multiply(0.7));
            ui.painter().rect_stroke(rect, 2.0, stroke, StrokeKind::Inside);
        }
        if back.dnd_hover_payload::<Dragged>().is_some() || back.dnd_hover_payload::<Carried>().is_some() {
            ui.painter().rect_stroke(rect, 2.0, Stroke::new(2.0, color), StrokeKind::Inside);
        }
        if let Some(dragged) = dropped::<Dragged>(back) {
            self.focus = deck;
            self.load(deck, dragged.path.clone());
        } else if let Some(set) = dropped::<Carried>(back) {
            self.focus = deck;
            self.load_set(deck, set.0.clone());
        }
    }

    /// Onda ampliada, con las partes si se están viendo, y onda completa.
    fn waves(&mut self, ui: &mut egui::Ui, mut waves: Rect, deck: usize) {
        let stems = self.shown_stems(deck).is_some();
        if stems || !self.settings.layout.waves_together {
            let height = (waves.height() * 0.26).clamp(24.0, 40.0);
            let (zoomed, rest) = waves.split_top_bottom_at_y(waves.bottom() - height);
            let mut zoomed = zoomed.with_max_y(zoomed.bottom() - 4.0);
            if stems {
                self.part_rows(ui, zoomed.with_max_x(zoomed.left() + CONTROLS), deck);
                zoomed.min.x += CONTROLS + 3.0;
            }
            self.scrolling_wave(ui, zoomed, deck, stems);
            waves = rest;
        }
        self.whole_track(ui, waves, deck);
    }

    /// Título a la izquierda; tiempo y BPM a la derecha.
    pub(super) fn header(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let mut row = Row { rect, gap: 6.0 };
        let track = self.decks[deck].track.clone();
        if let Some(track) = &track {
            let d = &self.decks[deck];
            let bpm = d.bpm();
            let own = bpm.map_or(String::new(), |b| trf!("Original: {}.", format_args!("{:.2}", b / d.ratio)) + " ");
            let shown = bpm.map_or("--".into(), |b| format!("{b:.2}"));
            let cell = row.right(60.0);
            let response = ui.allocate_rect(cell, egui::Sense::click()).on_hover_text(own + tr("Pulsa para retocar el BPM y dónde cae cada golpe"));
            let ink = if response.hovered() { DECK[deck] } else { TEXT };
            ui.painter().text(cell.right_center(), Align2::RIGHT_CENTER, shown, digits(15.0), ink);
            if response.clicked() {
                self.grid_open = !(self.grid_open && self.grid_deck == deck);
                self.grid_deck = deck;
            }

            let seconds = self.decks[deck].position / track.sample_rate as f64;
            let time = if self.elapsed {
                clock(seconds)
            } else {
                format!("-{}", clock((track.seconds() - seconds) / self.decks[deck].ratio.max(0.05)))
            };
            let cell = row.right(56.0);
            let response = ui
                .allocate_rect(cell, egui::Sense::click())
                .on_hover_text(tr("Cambia entre tiempo restante y transcurrido"));
            ui.painter().text(cell.right_center(), Align2::RIGHT_CENTER, time, digits(14.0), TEXT);
            if response.clicked() {
                self.elapsed = !self.elapsed;
            }

            // El tono que se oye, contando lo que se haya movido KEY.
            let shift = self.decks[deck].key.round() as i32;
            let known = self.decks[deck].path.as_ref().and_then(|p| self.library.catalog.get(p)).and_then(|f| f.key);
            if let Some(key) = known.map(|k| k.shifted(shift)) {
                let cell = row.right(30.0);
                ui.allocate_rect(cell, egui::Sense::hover()).on_hover_text(trf!("{}. Combina bien con los números vecinos", key.name()));
                ui.painter().text(cell.right_center(), Align2::RIGHT_CENTER, key.code(), font(13.5), key_color(key));
            }
        }
        let title = ui
            .allocate_rect(row.rect, egui::Sense::click_and_drag())
            .on_hover_text(tr("Pulsa para elegir un archivo"));
        if title.clicked() {
            self.pick(ui.ctx(), super::Pick::Track { deck });
        }
        // Arrastrado a una celda de un plato de remezcla, captura en ella.
        if let Some(track) = &track
            && self.decks.iter().any(|d| d.remix.is_some())
        {
            carry(ui, &title, &track.title);
            title.dnd_set_drag_payload(Grabbed(deck));
        }
        let (first, second) = match (&self.decks[deck].loading, &track) {
            (Some(name), _) => (name.as_str(), tr("Cargando…")),
            (None, Some(t)) => (t.title.as_str(), t.artist.as_str()),
            (None, None) => (tr("Vacío"), tr("Arrastra una pista")),
        };
        let ink = if title.hovered() { DECK[deck] } else { TEXT };
        let used = line(ui.painter(), row.rect, first, 15.0, ink) + 10.0;
        if used + 40.0 < row.rect.width() {
            line(ui.painter(), row.rect.with_min_x(row.rect.left() + used), second, 12.5, DIM);
        }
    }

    pub(super) fn sync_button(&mut self, ui: &mut egui::Ui, cell: Rect, deck: usize) {
        let sync = button(ui, cell, "SYNC", self.decks[deck].synced, DECK[deck])
            .on_hover_text(tr("Sigue el tempo y los golpes del maestro"));
        if sync.clicked() {
            self.toggle_sync(deck);
        }
    }

    pub(super) fn play_button(&mut self, ui: &mut egui::Ui, cell: Rect, deck: usize) {
        // Con CUE mantenido suena, pero PLAY sigue sin estar dado.
        let on = self.playing(deck) && !self.remote.shared.decks[deck].previewing.load(Relaxed);
        let play = button(ui, cell, "", on, GREEN);
        play_icon(ui.painter(), cell.center(), 14.0, on, if on { BACKGROUND } else { TEXT });
        if pressed(&play) {
            self.toggle_play(deck);
        }
    }

    /// SYNC, MASTER, STEMS, distancia al golpe del maestro y empujones.
    fn phase_row(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let mut row = Row { rect, gap: 2.0 };
        self.sync_button(ui, row.left(48.0), deck);
        let master = self.master();
        let lead = button(ui, row.left(60.0), "MASTER", master == Some(deck), TEXT)
            .on_hover_text(tr("Este plato marca el tempo de los demás"));
        if lead.clicked() {
            self.send(Command::Master { deck });
        }
        if !self.is_remix(deck) {
            self.stems_button(ui, row.left(54.0), deck);
        }

        let mut nudge = if self.focus == deck { self.key_nudge } else { 0.0 };
        for direction in [1.0, -1.0] {
            let amount = NUDGE * direction;
            let r = arrow_button(ui, row.right(32.0), direction as f32, nudge == amount, DECK[deck])
                .on_hover_text(tr("Mantén pulsado para frenar o acelerar un momento"));
            if r.is_pointer_button_down_on() {
                nudge = amount;
            }
        }
        self.set_nudge(deck, nudge);

        // Aguja de fase: en el centro, los golpes caen a la vez.
        let meter = row.rect;
        let p = ui.painter();
        p.rect_filled(meter, 2.0, WELL);
        let y = meter.center().y;
        for part in [0.25, 0.5, 0.75] {
            let half = if part == 0.5 { 6.0 } else { 3.5 };
            p.vline(egui::lerp(meter.x_range(), part), (y - half)..=(y + half), Stroke::new(1.5, DIM));
        }
        if self.decks[deck].synced && master != Some(deck) && self.playing(deck) {
            let phase = self.remote.shared.decks[deck].phase.get();
            let x = meter.center().x - phase * (meter.width() - 6.0);
            let ink = if phase.abs() < 0.03 { GREEN } else { ACCENT };
            p.rect_filled(Rect::from_center_size(pos2(x, y), vec2(6.0, 12.0)), 1.0, ink);
        }
    }

    /// Vuelta al principio, onda completa y tono.
    pub(super) fn whole_track(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let mut row = Row { rect, gap: 3.0 };
        let home = row.left(20.0);
        let response = button(ui, home, "", false, TEXT).on_hover_text(tr("Volver al principio de la pista"));
        arrow(ui.painter(), home.center() + vec2(2.0, 0.0), -1.0, TEXT);
        let x = home.center().x - 4.5;
        ui.painter().vline(x, home.center().y - 4.5..=home.center().y + 4.5, Stroke::new(1.5, TEXT));
        if response.clicked() {
            self.send(Command::Seek { deck, frame: 0.0 });
        }

        let up = row.right(16.0);
        let middle = row.right(28.0);
        let down = row.right(16.0);
        for (cell, step) in [(down, -1.0), (up, 1.0)] {
            if arrow_button(ui, cell, step, false, TEXT).on_hover_text(tr("Bajar o subir un semitono")).clicked() {
                self.set_key(deck, self.decks[deck].key + step as f64);
            }
        }
        let (on, key) = (self.decks[deck].keylock, self.decks[deck].key);
        let label = if key == 0.0 { String::new() } else { key_label(key) };
        let lock = button(ui, middle, &label, on, DECK[deck])
            .on_hover_text(tr("Encendido, el tono no cambia con el tempo"));
        if key == 0.0 {
            note(ui.painter(), middle.center(), if on { BACKGROUND } else { TEXT });
        }
        if lock.clicked() {
            self.toggle_keylock(deck);
        }

        match self.decks[deck].track.clone() {
            Some(track) => {
                let view = self.view(deck);
                if let Some(frame) = wave::overview(ui, row.rect, deck, &track, &view) {
                    self.decks[deck].position = frame;
                    self.send(Command::Seek { deck, frame });
                }
            }
            None => {
                ui.painter().rect_filled(row.rect, 2.0, WELL);
            }
        }
    }

    fn transport(&mut self, ui: &mut egui::Ui, bar: Rect, deck: usize) {
        ui.painter().rect_filled(bar, 0.0, BAR);
        let color = DECK[deck];
        let mut row = Row { rect: bar.shrink2(vec2(8.0, 3.0)), gap: 4.0 };
        let state = &self.remote.shared.decks[deck];
        let (flux, reverse) = (state.flux.load(Relaxed), state.reverse.load(Relaxed));

        self.play_button(ui, row.left(56.0), deck);
        let holds = |held: Held| self.decks[deck].held.is_some_and(|(h, _)| h == held);
        let (cue, cup) = (holds(Held::Cue), holds(Held::CuePlay));
        if pressed(&plain(ui, row.left(38.0), "CUE", cue, YELLOW).on_hover_text(tr(CUE_HELP))) {
            self.hold(deck, Held::Cue, Holder::Mouse);
        }
        let help = tr("Vuelve al punto CUE y suena al soltar");
        if pressed(&plain(ui, row.left(38.0), "CUP", cup, YELLOW).on_hover_text(help)) {
            self.hold(deck, Held::CuePlay, Holder::Mouse);
        }
        row.rect.min.x += 6.0;
        let help = tr("Con FLX encendido, al terminar un bucle o soltar un punto la pista sigue por donde iría");
        if plain(ui, row.left(38.0), "FLX", flux, color).on_hover_text(help).clicked() {
            self.toggle_flux(deck);
        }
        let help = tr("Suena hacia atrás. Al quitarlo, la pista sigue por donde iría");
        if plain(ui, row.left(38.0), "REV", reverse, color).on_hover_text(help).clicked() {
            self.send(Command::Reverse { deck, on: !reverse });
        }

        // Tamaño del bucle. El número lo empieza y lo termina.
        let bigger = row.right(20.0);
        let middle = row.right(40.0);
        let smaller = row.right(20.0);
        if arrow_button(ui, smaller, -1.0, false, GREEN).on_hover_text(tr("La mitad")).clicked() {
            self.resize_loop(deck, -1);
        }
        if arrow_button(ui, bigger, 1.0, false, GREEN).on_hover_text(tr("El doble")).clicked() {
            self.resize_loop(deck, 1);
        }
        let active = self.region(deck).is_some();
        let label = beats_label(self.loop_beats(deck));
        if pressed(&button(ui, middle, &label, active, GREEN).on_hover_text(tr("Repetir ese número de golpes, o salir del bucle"))) {
            self.toggle_loop(deck);
        }
    }

    /// Puntos guardados, bucle a mano y saltos.
    fn advanced(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let mut row = Row { rect, gap: 2.0 };
        let forward = row.right(24.0);
        let middle = row.right(28.0);
        let back = row.right(24.0);
        for (cell, sign) in [(back, -1.0), (forward, 1.0)] {
            if pressed(&arrow_button(ui, cell, sign, false, TEXT).on_hover_text(tr("Saltar ese número de golpes"))) {
                self.jump(deck, sign as f64);
            }
        }
        let size = button(ui, middle, &beats_label(2f64.powi(self.decks[deck].jump_size)), false, TEXT)
            .on_hover_text(tr("Golpes de cada salto. Clic: el doble. Clic derecho: la mitad"));
        if size.clicked() {
            self.resize_jump(deck, 1);
        } else if size.secondary_clicked() {
            self.resize_jump(deck, -1);
        }
        row.rect.max.x -= 8.0;
        let marked = self.remote.shared.decks[deck].loop_in.get() >= 0.0;
        if pressed(&button(ui, row.right(30.0), "OUT", false, GREEN).on_hover_text(tr("Cierra el bucle aquí"))) {
            self.send(Command::LoopOut { deck });
        }
        if pressed(&button(ui, row.right(26.0), "IN", marked, GREEN).on_hover_text(tr("El bucle empieza aquí"))) {
            self.send(Command::LoopIn { deck });
        }
        row.rect.max.x -= 8.0;

        let width = ((row.rect.width() + row.gap) / SLOTS as f32 - row.gap).min(44.0);
        for slot in 0..SLOTS {
            let cue = self.decks[deck].notes.hotcues[slot];
            let color = if cue.is_some_and(|c| c.end.is_some()) { GREEN } else { POINT };
            let held = self.decks[deck].held.is_some_and(|(h, _)| h == Held::Hot(slot));
            let cell = row.left(width);
            let fill = if held { TEXT } else { color };
            let help = if cue.is_some() {
                tr("Saltar a este punto. Clic derecho: borrarlo")
            } else {
                tr("Guardar aquí un punto. Con un bucle activo, guarda el bucle")
            };
            let response: Response =
                button(ui, cell, &(slot + 1).to_string(), cue.is_some() || held, fill).on_hover_text(help);
            if response.secondary_clicked() {
                self.forget_hotcue(deck, slot);
            } else if pressed(&response) {
                self.press_hotcue(deck, slot, Holder::Mouse);
            }
        }
    }

    /// Letra del plato. Pulsarla abre el menú de lo que es.
    pub(super) fn letter(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let letter = Rect::from_center_size(pos2(rect.center().x, rect.top() + 11.0), vec2(30.0, 22.0));
        let menu = ui.allocate_rect(letter, egui::Sense::click());
        if menu.hovered() || menu.has_focus() {
            ui.painter().rect_filled(letter, 3.0, LINE);
        }
        ui.painter().text(letter.center(), Align2::CENTER_CENTER, LETTER[deck], font(21.0), DECK[deck]);
        egui::Popup::menu(&menu).show(|ui| self.deck_menu(ui, deck));
        menu.on_hover_text(tr("Elegir si es un plato de pista, de remezcla o de entrada en directo"));
    }

    /// Letra del plato y mando de tempo.
    fn tempo(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let color = DECK[deck];
        self.letter(ui, rect, deck);
        let percent = (self.decks[deck].ratio - 1.0) * 100.0;
        let reach = TEMPO_RANGES[self.decks[deck].range];
        let foot = rect.with_min_y(rect.bottom() - 16.0);
        let range = button(ui, foot, "", false, TEXT)
            .on_hover_text(trf!("Margen del mando: ±{} %. Pulsa para cambiarlo", format_args!("{reach:.0}")));
        // Redondeado antes, para que no salga un -0,00. Sumarle cero le quita el signo.
        let shown = (percent * 100.0).round() / 100.0;
        let ink = if shown == 0.0 { DIM } else { TEXT };
        ui.painter().text(foot.center(), Align2::CENTER_CENTER, format!("{:+.2}", shown + 0.0), digits(11.0), ink);
        if range.clicked() {
            // La velocidad no cambia; si no cabe en el margen nuevo, el mando se queda en el tope.
            let d = &mut self.decks[deck];
            d.range = (d.range + 1) % TEMPO_RANGES.len();
            self.say(trf!("Margen del tempo: ±{} %", format_args!("{:.0}", TEMPO_RANGES[self.decks[deck].range])));
        }
        let slot = Rect::from_min_max(
            pos2(rect.center().x - 16.0, rect.top() + 25.0),
            pos2(rect.center().x + 16.0, foot.top() - 5.0),
        );
        // Como en un plato: hacia abajo va más rápido.
        let mut v = (0.5 - percent / reach / 2.0).clamp(0.0, 1.0) as f32;
        if fader(ui, slot, Axis::Vertical, &mut v, Some(0.5), color) {
            self.decks[deck].ratio = controls::tempo(1.0 - 2.0 * v as f64, reach);
            self.send_tempo(deck);
        }
    }
}

pub(super) fn key_label(semitones: f64) -> String {
    if semitones == semitones.round() { format!("{semitones:+.0}") } else { format!("{semitones:+.1}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_golpes_se_escriben_como_en_una_mesa() {
        let shown: Vec<String> = [0.03125, 0.125, 0.5, 1.0, 4.0, 32.0, 3.5].map(beats_label).into();
        assert_eq!(shown, ["1/32", "1/8", "1/2", "1", "4", "32", "3,5"]);
    }
}
