//! Mesa de mezclas: un canal por plato y el crossfader.

use eframe::egui::{self, Align2, Rect, pos2, vec2};

use super::{App, theme::*, widgets::*};
use crate::{
    controls,
    engine::{Band, Command, Side},
};

impl App {
    pub(super) fn mixer(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 4.0, PANEL);
        let area = rect.shrink(8.0);
        // Cada canal queda junto a su plato: C y A a la izquierda, B y D a la derecha.
        let order: &[usize] = if self.settings.four_decks { &[2, 0, 1, 3] } else { &[0, 1] };
        self.clock(ui, area.with_max_y(area.top() + 26.0));
        let strips = area.with_min_y(area.top() + 34.0).with_max_y(area.bottom() - 42.0);
        let width = strips.width() / order.len() as f32;
        for (i, deck) in order.iter().enumerate() {
            let left = strips.left() + i as f32 * width;
            let strip = Rect::from_min_size(pos2(left, strips.top()), vec2(width, strips.height()));
            self.channel(ui, strip.shrink2(vec2(4.0, 0.0)), *deck);
        }

        let row = area.with_min_y(area.bottom() - 32.0);
        let slider = row.shrink2(vec2(24.0, 0.0));
        for (x, direction) in [(row.left() + 8.0, -1.0), (row.right() - 8.0, 1.0)] {
            arrow(ui.painter(), pos2(x, row.center().y), direction, DIM);
        }
        let mut v = self.crossfader;
        if fader(ui, slider, Axis::Horizontal, &mut v, Some(0.5), TEXT) {
            self.set_crossfader(v);
        }
    }

    /// Tempo de la mezcla: el del plato maestro.
    fn clock(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let snap = Rect::from_min_size(rect.min, vec2(64.0, 22.0));
        let on = self.settings.snap;
        if button(ui, snap, "Ajustar", on, TEXT)
            .on_hover_text("Los puntos CUE se fijan en el golpe más cercano")
            .clicked()
        {
            self.toggle_snap();
        }
        let master = self.master();
        let bpm = master.and_then(|m| self.decks[m].bpm());
        let text = bpm.map_or("--".into(), |b| format!("{b:.2}"));
        let center = pos2(rect.center().x + if rect.width() < 260.0 { 20.0 } else { 0.0 }, rect.center().y - 2.0);
        let area = ui.painter().text(center, Align2::CENTER_CENTER, text, digits(21.0), TEXT);
        if let Some(m) = master.filter(|_| bpm.is_some()) {
            let at = pos2(area.right() + 8.0, center.y);
            ui.painter().text(at, Align2::LEFT_CENTER, LETTER[m], font(15.0), DECK[m]);
        }
    }

    fn channel(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let color = DECK[deck];
        let bottom = 24.0;
        let upper = rect.with_max_y(rect.bottom() - bottom - 6.0);
        let (knobs, right) = upper.split_left_right_at_fraction(0.5);

        let step = knobs.height() / 4.0;
        let cell = |i: usize| {
            let min = pos2(knobs.left(), knobs.top() + i as f32 * step);
            Rect::from_min_size(min, vec2(knobs.width(), (step - 5.0).min(62.0)))
        };
        if knob(ui, cell(0), &mut self.decks[deck].trim, 0.5, "Ganancia", color) {
            let gain = controls::trim(self.decks[deck].trim);
            self.send(Command::Gain { deck, gain });
        }
        let bands = [("Agudos", Band::High), ("Medios", Band::Mid), ("Graves", Band::Low)];
        for (i, (label, band)) in bands.into_iter().enumerate() {
            let cell = cell(i + 1);
            let killed = self.decks[deck].kill[band as usize];
            let ink = if killed { LINE } else { color };
            if knob(ui, cell, &mut self.decks[deck].eq[band as usize], 0.5, "", ink) {
                self.send_eq(deck, band);
            }
            let name = Rect::from_min_max(pos2(cell.left() + 2.0, cell.bottom() - 13.0), cell.max);
            let response = button(ui, name.with_max_x(cell.right() - 2.0), label, killed, ACCENT)
                .on_hover_text("Quitar o devolver esta banda");
            if response.clicked() {
                self.toggle_kill(deck, band);
            }
        }

        ui.painter().text(
            pos2(right.center().x - 4.0, right.top() + 8.0),
            Align2::CENTER_CENTER,
            LETTER[deck],
            font(15.0),
            color,
        );
        let body = right.with_min_y(right.top() + 20.0);
        let slot = Rect::from_min_max(body.min, pos2(body.right() - 11.0, body.bottom()));
        let vu = Rect::from_min_max(pos2(body.right() - 6.0, body.top()), body.max);
        meter(ui.painter(), vu, self.decks[deck].level);
        let mut volume = self.decks[deck].volume;
        if fader(ui, slot, Axis::Vertical, &mut volume, None, color) {
            self.set_volume(deck, volume);
        }

        let foot = rect.with_min_y(rect.bottom() - bottom);
        let (listen, assign) = foot.split_left_right_at_fraction(0.44);
        let on = self.decks[deck].monitor;
        let response = button(ui, listen.with_max_x(listen.right() - 4.0), "Oír", on, color)
            .on_hover_text("Escuchar este canal en los auriculares");
        if response.clicked() {
            self.toggle_listen(deck);
        }
        let third = assign.width() / 3.0;
        let sides = [
            (-1.0, Side::Left, "Lado izquierdo del crossfader"),
            (0.0, Side::Thru, "Sin pasar por el crossfader"),
            (1.0, Side::Right, "Lado derecho del crossfader"),
        ];
        for (i, (direction, side, help)) in sides.into_iter().enumerate() {
            let min = pos2(assign.left() + i as f32 * third, assign.top());
            let cell = Rect::from_min_size(min, vec2(third - 1.0, bottom));
            let on = self.decks[deck].side == side;
            let response = button(ui, cell, "", on, DIM).on_hover_text(help);
            let ink = if on { BACKGROUND } else { TEXT };
            if direction == 0.0 {
                ui.painter().circle_filled(cell.center(), 2.5, ink);
            } else {
                arrow(ui.painter(), cell.center(), direction, ink);
            }
            if response.clicked() {
                self.decks[deck].side = side;
                self.send(Command::Assign { deck, side });
            }
        }
    }
}
