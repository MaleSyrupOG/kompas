//! Las dos unidades de efectos, encima de los platos.

use eframe::egui::{self, Align2, ComboBox, Rect, pos2, vec2};

use super::{App, inside, theme::*, widgets::*};
use crate::{
    engine::Command,
    fx::{Kind, SLOTS},
};

pub(super) const HEIGHT: f32 = 64.0;

/// Nombre corto, para debajo del mando.
pub(super) fn short(kind: Kind) -> &'static str {
    match kind {
        Kind::PingPong => "PING",
        Kind::Reverb => "REVRB",
        Kind::AutoFilter => "FILTER",
        Kind::AutoPan => "PAN",
        Kind::RingMod => "RING",
        Kind::LoFi => "LO-FI",
        Kind::Delay => "DELAY",
        Kind::Gater => "GATER",
        Kind::Roll => "ROLL",
        Kind::Flanger => "FLNGR",
        Kind::Phaser => "PHASR",
        Kind::Drive => "DRIVE",
        Kind::Noise => "NOISE",
    }
}

impl App {
    pub(super) fn send_unit(&mut self, unit: usize) {
        self.send(Command::Fx { unit, controls: self.units[unit] });
    }

    pub(super) fn toggle_fx(&mut self, deck: usize, unit: usize) {
        self.decks[deck].fx[unit] ^= true;
        let on = self.decks[deck].fx[unit];
        self.send(Command::FxAssign { deck, unit, on });
    }

    pub(super) fn toggle_effect(&mut self, unit: usize, slot: usize) {
        let slot = if self.units[unit].single { 0 } else { slot };
        self.units[unit].slots[slot].on ^= true;
        self.send_unit(unit);
    }

    fn choose_effect(&mut self, unit: usize, slot: usize, kind: Kind) {
        self.units[unit].slots[slot].kind = kind;
        if slot == 0 {
            self.units[unit].params = kind.defaults();
        }
        self.settings.fx[unit][slot] = kind;
        self.settings.save();
        self.send_unit(unit);
    }

    pub(super) fn fx_unit(&mut self, ui: &mut egui::Ui, rect: Rect, unit: usize) {
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let color = UNIT[unit];
        let area = rect.shrink2(vec2(8.0, 5.0));
        let before = self.units[unit];
        let mut now = before;

        // Ancho fijo: la unidad 1 pegada a la izquierda y la 2, a la derecha.
        const LEAD: f32 = 26.0;
        let menu = (area.width() - LEAD - 58.0 * 4.0).clamp(96.0, 150.0);
        let total = LEAD + 58.0 * 4.0 + menu;
        let left = if unit == 0 { area.left() } else { area.right() - total };
        let column = |x: f32, w: f32| Rect::from_min_size(pos2(left + x, area.top()), vec2(w, area.height()));

        // Número de la unidad y modo: tres rayas si lleva tres efectos, una si lleva uno.
        let mode = column(0.0, LEAD - 4.0).with_max_y(area.top() + 24.0);
        let help = if now.single { "Un efecto con tres mandos. Pulsa para usar tres efectos" } else { "Tres efectos. Pulsa para usar uno solo con tres mandos" };
        let response = ui.allocate_rect(mode, egui::Sense::click()).on_hover_text(help);
        if response.hovered() {
            ui.painter().rect_filled(mode, 2.0, LINE);
        }
        ui.painter().text(mode.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, (unit + 1).to_string(), font(15.0), color);
        let bars = if now.single { &[0.0][..] } else { &[-4.0, 0.0, 4.0] };
        for y in bars {
            let bar = Rect::from_center_size(mode.center() + vec2(5.0, *y), vec2(6.0, 2.0));
            ui.painter().rect_filled(bar, 0.0, color);
        }
        now.single ^= response.clicked();

        let dial = |cell: Rect| Rect::from_center_size(pos2(cell.center().x, cell.top() + 15.0), vec2(31.0, 31.0));
        let name = |ui: &egui::Ui, cell: Rect, text: &str| {
            let at = pos2(cell.center().x, cell.top() + 35.0);
            ui.painter().text(at, Align2::CENTER_CENTER, text, font(9.5), DIM);
        };
        let cell = column(LEAD, 58.0);
        let (_, response) = knob(ui, dial(cell), &mut now.mix, 0.0, color);
        response.on_hover_text("Cuánto efecto se añade al sonido");
        name(ui, cell, "D/W");

        let menus = column(LEAD + 58.0, menu - 8.0);
        let slots = if now.single { 1 } else { SLOTS };
        for slot in 0..slots {
            let row = Rect::from_min_size(menus.min + vec2(0.0, slot as f32 * 18.0), vec2(menus.width(), 17.0));
            let mut kind = now.slots[slot].kind;
            inside(ui, row, &format!("efecto {unit} {slot}"), |ui| {
                ui.spacing_mut().interact_size.y = 17.0;
                ui.spacing_mut().button_padding = vec2(6.0, 0.0);
                ui.style_mut().override_font_id = Some(font(12.0));
                ComboBox::from_id_salt("menu")
                    .width(row.width())
                    .height(400.0)
                    .selected_text(kind.name())
                    .show_ui(ui, |ui| {
                        ui.style_mut().override_font_id = Some(font(13.5));
                        for option in Kind::ALL {
                            ui.selectable_value(&mut kind, option, option.name());
                        }
                    });
            });
            if kind != now.slots[slot].kind {
                self.choose_effect(unit, slot, kind);
                return;
            }
        }

        for i in 0..SLOTS {
            let cell = column(LEAD + 58.0 + menu + i as f32 * 58.0, 58.0);
            let button_area = Rect::from_min_max(pos2(cell.left() + 8.0, area.bottom() - 11.0), pos2(cell.right() - 8.0, area.bottom() + 1.0));
            if now.single {
                let (_, response) = knob(ui, dial(cell), &mut now.params[i], now.slots[0].kind.defaults()[i], color);
                response.on_hover_text("Doble clic: valor inicial");
                name(ui, cell, now.slots[0].kind.labels()[i]);
                if i == 1 {
                    let reset = button(ui, button_area, "RST", false, color).on_hover_text("Devolver los tres mandos a su sitio");
                    if reset.clicked() {
                        now.params = now.slots[0].kind.defaults();
                    }
                }
                if i != 0 {
                    continue;
                }
            } else {
                let (_, response) = knob(ui, dial(cell), &mut now.slots[i].amount, 0.0, color);
                response.on_hover_text(now.slots[i].kind.name());
                name(ui, cell, short(now.slots[i].kind));
            }
            let on = now.slots[i].on;
            if pressed(&button(ui, button_area, if on { "ON" } else { "OFF" }, on, color)) {
                now.slots[i].on = !on;
            }
        }
        if now != before {
            self.units[unit] = now;
            self.send_unit(unit);
        }
    }
}
