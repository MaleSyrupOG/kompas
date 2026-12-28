//! Columna central: reloj de la mezcla, un canal por plato y el crossfader.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, Align2, Rect, pos2, vec2};

use super::{App, deck::key_label, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    controls,
    engine::{Band, Command, Side},
    eq::EqModel,
    fx,
    loudness,
};

const PANEL_HEIGHT: f32 = 64.0;
const FOOT_HEIGHT: f32 = 60.0;

impl App {
    pub(super) fn mixer(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let (panel, rest) = rect.split_top_bottom_at_y(rect.top() + PANEL_HEIGHT);
        let (channels, foot) = rest.split_top_bottom_at_y(rest.bottom() - FOOT_HEIGHT);
        self.clock(ui, panel);
        // A y B arriba, C y D debajo, cada uno al lado de su plato.
        let rows = self.visible_decks().len() / 2;
        let size = vec2(channels.width() / 2.0, (channels.height() - 2.0) / rows as f32);
        for deck in self.visible_decks() {
            let min = channels.min + vec2((deck % 2) as f32 * size.x, 2.0 + (deck / 2) as f32 * size.y);
            let cell = Rect::from_min_size(min, size - vec2(0.0, 2.0));
            let cell = if deck % 2 == 0 { cell.with_max_x(cell.right() - 1.0) } else { cell.with_min_x(cell.left() + 1.0) };
            self.channel(ui, cell, *deck);
        }
        self.crossfade(ui, foot);
    }

    /// SNAP, QUANT, tempo de la mezcla, quién lo marca y volumen general.
    fn clock(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 2.0, WELL);
        let area = rect.shrink(6.0);
        let side = Rect::from_min_size(area.min, vec2(46.0, 18.0));
        let snap = button(ui, side, "SNAP", self.settings.snap, TEXT)
            .on_hover_text(tr("Los puntos y los bucles se fijan en el golpe más cercano"));
        if snap.clicked() {
            self.toggle_snap();
        }
        let quant = button(ui, side.translate(vec2(0.0, 21.0)), "QUANT", self.settings.quantize, TEXT)
            .on_hover_text(tr("Los saltos entran a tiempo, sin perder el compás"));
        if quant.clicked() {
            self.toggle_quantize();
        }

        let main = area.with_min_x(area.right() - 46.0);
        if self.external() {
            // El volumen general y BOOST son de la mezcla, que aquí no sale.
            ui.painter().text(main.center(), Align2::CENTER_CENTER, "EXT", font(12.0), DIM);
        } else {
            self.main_volume(ui, main);
        }

        let middle = Rect::from_min_max(pos2(side.right() + 4.0, area.top()), pos2(main.left() - 4.0, area.bottom()));
        let own = self.remote.shared.clock.get();
        let master = self.master();
        let bpm = if own > 0.0 { Some(own) } else { master.and_then(|m| self.decks[m].bpm()) };
        let number = middle.with_max_y(middle.bottom() - 21.0);
        let response = ui.allocate_rect(number, egui::Sense::click_and_drag());
        let text = bpm.map_or("--".into(), |b| format!("{b:.2}"));
        let ink = master.map_or(TEXT, |m| DECK[m]);
        ui.painter().text(number.center(), Align2::CENTER_CENTER, text, digits(21.0), ink);
        if own > 0.0 && !self.remote.shared.guided.load(Relaxed) {
            let shift = ui.input(|i| i.modifiers.shift);
            let change = -response.drag_delta().y as f64 * if shift { 0.01 } else { 0.1 };
            if change != 0.0 {
                self.send(Command::ClockTempo(own + change));
            }
            response.on_hover_text(tr("Arrastra hacia arriba o hacia abajo para cambiar el tempo")).on_hover_cursor(egui::CursorIcon::ResizeVertical);
        }

        self.midi_button(ui, number);

        let guided = self.remote.shared.guided.load(Relaxed);
        let buttons = middle.with_min_y(middle.bottom() - 18.0);
        let (left, right) = buttons.split_left_right_at_fraction(0.44);
        let auto = button(ui, left.with_max_x(left.right() - 2.0), "AUTO", self.auto_master && own == 0.0, TEXT)
            .on_hover_text(tr("El tempo lo marca un plato que esté sonando, elegido solo"));
        if auto.clicked() {
            let clocked = own > 0.0;
            self.auto_master = clocked || !self.auto_master;
            self.send(Command::Clock(false));
            self.send(Command::AutoMaster(self.auto_master));
        }
        let (name, on, help) = if self.hears_clock() {
            ("EXT", guided, tr("El tempo lo marca el aparato MIDI que has elegido en la ventana de MIDI"))
        } else {
            ("MASTER", own > 0.0, tr("El tempo lo marca un reloj propio, y no cambia aunque paren los platos"))
        };
        if button(ui, right, name, on, TEXT).on_hover_text(help).clicked() {
            self.send(match (on, self.hears_clock()) {
                (true, _) => Command::Clock(false),
                (false, true) => Command::ClockGuide,
                (false, false) => Command::Clock(true),
            });
        }
    }

    fn channel(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let color = DECK[deck];
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let area = rect.shrink2(vec2(3.0, 5.0));
        // La columna de GAIN va siempre hacia fuera, junto al plato.
        let half = (area.width() - 6.0) / 2.0;
        let (left, right) = (area.with_max_x(area.left() + half), area.with_min_x(area.right() - half));
        let (outer, inner) = if deck % 2 == 0 { (left, right) } else { (right, left) };
        let step = ((area.height() - 64.0) / 3.0).min(54.0);
        let cell = |column: Rect, i: usize| {
            Rect::from_min_size(pos2(column.left(), column.top() + i as f32 * step), vec2(column.width(), step - 3.0))
        };

        let auto = self.decks[deck].auto_gain;
        let help = match self.decks[deck].loudness {
            Some(_) => trf!("Igualar el volumen de todas las pistas. En esta: {} dB", format_args!("{:+.1}", loudness::correction(self.decks[deck].loudness))),
            None => tr("Igualar el volumen de todas las pistas").into(),
        };
        let light = Lit { label: "GAIN", help: &help, lit: auto, color };
        let (moved, toggled) = lit_knob(ui, cell(outer, 0), &mut self.decks[deck].trim, light);
        self.decks[deck].auto_gain ^= toggled;
        if moved || toggled {
            self.send_gain(deck);
        }

        let kind = self.settings.channels[deck];
        let light = Lit {
            label: kind.map_or("FLTR", fx::Kind::short),
            help: tr("Activar o quitar el filtro y su efecto. A la izquierda quita agudos; a la derecha, graves"),
            lit: self.decks[deck].filter_on,
            color: ACCENT,
        };
        let (moved, toggled, menu) = menu_knob(ui, cell(outer, 1), &mut self.decks[deck].filter, light);
        if moved {
            self.turn_filter(deck);
        } else if toggled {
            self.toggle_filter(deck);
        }
        let mut chosen = kind;
        egui::Popup::menu(&menu).show(|ui| {
            for option in fx::CHANNEL {
                ui.selectable_value(&mut chosen, option, fx::channel_name(option));
            }
        });
        menu.on_hover_text(tr("Elegir el efecto que acompaña al filtro"));
        if chosen != kind {
            self.choose_channel(deck, chosen);
        }

        let row = Rect::from_min_size(pos2(outer.left(), outer.top() + step * 2.0 + 1.0), vec2(outer.width(), 32.0));
        let units = self.visible_units();
        let apart = if units == 2 { 22.0 } else { (row.width() / 4.0).min(15.0) };
        let width = if units == 2 { 20.0 } else { apart - 1.5 };
        for unit in 0..units {
            let x = row.center().x + (unit as f32 - (units - 1) as f32 / 2.0) * apart;
            let chip = Rect::from_center_size(pos2(x, row.top() + 9.0), vec2(width, 18.0));
            let on = self.decks[deck].fx[unit];
            let response = button(ui, chip, &(unit + 1).to_string(), on, UNIT[unit])
                .on_hover_text(trf!("Pasar este canal por la unidad de efectos {}", unit + 1));
            if pressed(&response) {
                self.toggle_fx(deck, unit);
            }
        }
        ui.painter().text(pos2(row.center().x, row.bottom() - 6.0), Align2::CENTER_CENTER, "FX", font(10.5), DIM);

        // Lo que entra en directo no se puede subir ni bajar de tono.
        if !self.decks[deck].live {
            self.key_knob(ui, cell(outer, 2).translate(vec2(0.0, 34.0)), deck);
        }

        let listen = pos2(outer.center().x, outer.top() + step * 3.0 + 46.0);
        let listen = Rect::from_center_size(listen, vec2(34.0, 22.0));
        let on = self.decks[deck].monitor;
        if button(ui, listen, "", on, color).on_hover_text(tr("Escuchar este canal en los auriculares")).clicked() {
            self.toggle_listen(deck);
        }
        headphones(ui.painter(), listen.center(), if on { BACKGROUND } else { TEXT });

        let bands: &[(&str, Band)] = match self.settings.eq {
            EqModel::Four => &[("HI", Band::High), ("MID +", Band::Mid), ("MID −", Band::LowMid), ("LO", Band::Low)],
            _ => &[("HI", Band::High), ("MID", Band::Mid), ("LO", Band::Low)],
        };
        // Cuatro mandos ocupan casi lo mismo que tres: el volumen necesita su sitio.
        let room = if bands.len() == 4 { ((area.height() - 54.0) / 4.0).min(step) } else { step };
        let place = |i: usize| {
            Rect::from_min_size(pos2(inner.left(), inner.top() + i as f32 * room), vec2(inner.width(), room - 3.0))
        };
        for (i, &(label, band)) in bands.iter().enumerate() {
            let killed = self.decks[deck].kill[band as usize];
            let light = Lit { label, help: tr("Quitar o devolver esta banda"), lit: killed, color: ACCENT };
            let mut v = self.decks[deck].eq[band as usize];
            let (moved, toggled) = lit_knob(ui, place(i), &mut v, light);
            self.decks[deck].eq[band as usize] = v;
            if moved {
                self.send_eq(deck, band);
            } else if toggled {
                self.toggle_kill(deck, band);
            }
        }
        let low = place(bands.len() - 1);
        let lights = Rect::from_min_max(pos2(area.center().x - 2.0, area.top() + 2.0), pos2(area.center().x + 2.0, low.bottom()));
        meter(ui.painter(), lights, Axis::Vertical, self.decks[deck].level);

        let slot = Rect::from_min_max(pos2(inner.center().x - 15.0, low.bottom() + 4.0), pos2(inner.center().x + 15.0, area.bottom()));
        if self.external() {
            let channels = self.audio.opened.as_ref().map_or(0, |o| o.channels);
            let text = if deck * 2 + 1 < channels { format!("{}-{}", deck * 2 + 1, deck * 2 + 2) } else { tr("sin\nsalida").into() };
            ui.painter().text(slot.center(), Align2::CENTER_CENTER, text, font(12.0), DIM);
            return;
        }
        let mut volume = self.decks[deck].volume;
        if fader(ui, slot, Axis::Vertical, &mut volume, None, color) {
            self.set_volume(deck, volume);
        }
    }

    /// Lado de cada canal, crossfader y mandos de los auriculares.
    fn crossfade(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect.with_min_y(rect.top() + 2.0), 2.0, PANEL);
        let area = rect.with_min_y(rect.top() + 2.0).shrink(5.0);
        let order: &[usize] = if self.settings.layout.four_decks { &[2, 0, 1, 3] } else { &[0, 1] };
        let width = area.width() / order.len() as f32;
        let external = self.external();
        if external {
            let text = pos2(area.center().x, area.top() + 9.0);
            ui.painter().text(text, Align2::CENTER_CENTER, tr("Mesa externa"), font(12.0), DIM);
        }
        for (i, deck) in order.iter().enumerate().filter(|_| !external) {
            let min = pos2(area.left() + i as f32 * width, area.top());
            let chip = Rect::from_min_size(min, vec2(width - 2.0, 17.0));
            let side = self.decks[*deck].side;
            let (next, help) = match side {
                Side::Left => (Side::Thru, tr("Suena con el crossfader a la izquierda. Pulsa para cambiarlo")),
                Side::Thru => (Side::Right, tr("No pasa por el crossfader. Pulsa para cambiarlo")),
                Side::Right => (Side::Left, tr("Suena con el crossfader a la derecha. Pulsa para cambiarlo")),
            };
            if button(ui, chip, "", false, TEXT).on_hover_text(help).clicked() {
                self.decks[*deck].side = next;
                self.send(Command::Assign { deck: *deck, side: next });
            }
            let c = chip.center();
            ui.painter().text(c, Align2::CENTER_CENTER, LETTER[*deck], font(11.0), DECK[*deck]);
            for (direction, idle) in [(-1.0, Side::Right), (1.0, Side::Left)] {
                let ink = if side == idle { LINE } else { TEXT };
                arrow(ui.painter(), c + vec2(direction * 13.0, 0.0), direction, ink);
            }
        }

        let row = area.with_min_y(area.bottom() - 28.0);
        let (left, rest) = row.split_left_right_at_x(row.left() + 28.0);
        let (slider, right) = rest.split_left_right_at_x(rest.right() - 28.0);
        let (moved, response) = knob(ui, left, &mut self.monitor_mix, 0.0, TEXT);
        response.on_hover_text(tr("Auriculares: a la izquierda, los canales elegidos; a la derecha, la mezcla"));
        if moved {
            self.send(Command::MonitorMix(self.monitor_mix));
        }
        let (moved, response) = knob(ui, right, &mut self.monitor_volume, 0.8, TEXT);
        response.on_hover_text(tr("Volumen de los auriculares"));
        if moved {
            self.send(Command::MonitorVolume(controls::fader(self.monitor_volume)));
        }
        if external {
            return;
        }
        let mut v = self.crossfader;
        if fader(ui, slider.shrink2(vec2(8.0, 1.0)), Axis::Horizontal, &mut v, Some(0.5), TEXT) {
            self.set_crossfader(v);
        }
    }

    /// Volumen general y BOOST.
    fn main_volume(&mut self, ui: &mut egui::Ui, main: Rect) {
        let dial = main.with_max_y(main.top() + 29.0);
        let (moved, response) = knob(ui, dial, &mut self.master, 1.0, TEXT);
        response.on_hover_text(tr("Volumen general"));
        if moved {
            self.send(Command::MasterVolume(controls::fader(self.master)));
        }
        // Se enciende cuando el limitador está bajando la salida.
        let limiting = self.remote.shared.limiter.get() < 0.98;
        let (label, ink) = if limiting { ("LIMIT", ACCENT) } else { ("MAIN", DIM) };
        ui.painter().text(pos2(main.center().x, main.top() + 33.0), Align2::CENTER_CENTER, label, font(10.0), ink);
        let boost = button(ui, main.with_min_y(main.bottom() - 14.0), "BOOST", self.boost, ACCENT)
            .on_hover_text(trf!("Subir la mezcla {} dB sin que sature. Se cambia en Sonido", self.settings.boost));
        if boost.clicked() {
            self.boost ^= true;
            self.send_boost();
        }
    }

    fn key_knob(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let key = self.decks[deck].key;
        let label = if key == 0.0 { "KEY".to_string() } else { key_label(key) };
        let light = Lit { label: &label, help: tr("Conservar el tono al cambiar el tempo"), lit: self.decks[deck].keylock, color: DECK[deck] };
        // El mando va de semitono en semitono; con Mayús, sin saltos.
        let mut v = self.decks[deck].key_knob;
        let (moved, toggled) = lit_knob(ui, rect, &mut v, light);
        if moved {
            let raw = (v as f64 - 0.5) * 24.0;
            let fine = ui.input(|i| i.modifiers.shift);
            self.set_key(deck, if fine { raw } else { raw.round() });
            self.decks[deck].key_knob = v;
        } else if toggled {
            self.toggle_keylock(deck);
        }
    }
}
