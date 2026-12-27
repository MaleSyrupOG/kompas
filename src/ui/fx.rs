//! Las unidades de efectos, encima de los platos. Cada una puede ser también una caja
//! de ritmos: ver `drums.rs`.

use eframe::egui::{self, Align2, Color32, ComboBox, Rect, Response, pos2, vec2};

use super::{App, inside, theme::*, widgets::*};
use crate::{
    engine::{Command, DECKS},
    fx::{Kind, Mode, SLOTS, UNITS},
};

pub(super) const HEIGHT: f32 = 64.0;

/// Sitio de cada cosa dentro de una unidad. Es el mismo con efectos y con batería.
pub(super) struct Columns {
    pub area: Rect,
    left: f32,
    menu: f32,
    color: Color32,
}

const LEAD: f32 = 26.0;
const CELL: f32 = 58.0;

impl Columns {
    /// Ancho fijo: las impares pegadas a la izquierda y las pares, a la derecha.
    fn new(rect: Rect, unit: usize) -> Self {
        let area = rect.shrink2(vec2(8.0, 5.0));
        let menu = (area.width() - LEAD - CELL * 4.0).clamp(96.0, 150.0);
        let left = if unit.is_multiple_of(2) { area.left() } else { area.right() - LEAD - CELL * 4.0 - menu };
        Self { area, left, menu, color: UNIT[unit] }
    }

    fn at(&self, x: f32, width: f32) -> Rect {
        Rect::from_min_size(pos2(self.left + x, self.area.top()), vec2(width, self.area.height()))
    }

    /// Número de la unidad y su modo.
    fn mode(&self) -> Rect {
        self.at(0.0, LEAD - 4.0).with_max_y(self.area.top() + 24.0)
    }

    /// Primer mando, antes de los menús.
    pub fn lead(&self) -> Rect {
        self.at(LEAD, CELL)
    }

    pub fn menus(&self) -> Rect {
        self.at(LEAD + CELL, self.menu - 8.0)
    }

    /// Uno de los tres mandos que hay después de los menús.
    pub fn slot(&self, i: usize) -> Rect {
        self.at(LEAD + CELL + self.menu + i as f32 * CELL, CELL)
    }

    /// Botón de debajo de un mando.
    pub fn button(&self, cell: Rect) -> Rect {
        let bottom = self.area.bottom();
        Rect::from_min_max(pos2(cell.left() + 8.0, bottom - 11.0), pos2(cell.right() - 8.0, bottom + 1.0))
    }

    /// `rest` es adonde vuelve con doble clic, y `from`, donde empieza el arco de color.
    pub fn knob(&self, ui: &mut egui::Ui, cell: Rect, v: &mut f32, rest: f32, from: f32, name: &str) -> (bool, Response) {
        let dial = Rect::from_center_size(pos2(cell.center().x, cell.top() + 15.0), vec2(31.0, 31.0));
        let result = knob_from(ui, dial, v, rest, from, self.color);
        let at = pos2(cell.center().x, cell.top() + 35.0);
        ui.painter().text(at, Align2::CENTER_CENTER, name, font(9.5), DIM);
        result
    }
}

impl App {
    pub(super) fn send_unit(&mut self, unit: usize) {
        self.send(Command::Fx { unit, controls: self.units[unit] });
    }

    pub(super) fn visible_units(&self) -> usize {
        if self.settings.four_units { UNITS } else { 2 }
    }

    pub(super) fn set_four_units(&mut self, on: bool) {
        self.settings.four_units = on;
        self.settings.save();
        if on {
            self.settings.show_fx = true;
            return;
        }
        // Lo que no se ve no debe seguir sonando.
        for unit in 2..UNITS {
            for deck in 0..DECKS {
                if self.decks[deck].fx[unit] {
                    self.toggle_fx(deck, unit);
                }
            }
            if self.drums[unit].on {
                self.toggle_drums(unit);
            }
        }
    }

    pub(super) fn toggle_fx(&mut self, deck: usize, unit: usize) {
        self.decks[deck].fx[unit] ^= true;
        let on = self.decks[deck].fx[unit];
        self.send(Command::FxAssign { deck, unit, on });
    }

    pub(super) fn toggle_effect(&mut self, unit: usize, slot: usize) {
        let slot = match self.units[unit].mode {
            Mode::Three => slot,
            Mode::One => 0,
            Mode::Drums => return self.drum_key(unit, slot),
        };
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

    /// El número de la unidad abre el menú de lo que hace.
    fn choose_unit_mode(&mut self, ui: &mut egui::Ui, unit: usize, columns: &Columns) {
        let (rect, color, mode) = (columns.mode(), UNIT[unit], self.units[unit].mode);
        let response = ui.allocate_rect(rect, egui::Sense::click());
        if response.hovered() {
            ui.painter().rect_filled(rect, 2.0, LINE);
        }
        ui.painter().text(rect.left_center() + vec2(2.0, 0.0), Align2::LEFT_CENTER, (unit + 1).to_string(), font(15.0), color);
        // Tres rayas si lleva tres efectos, una si lleva uno, y pasos si es una batería.
        let marks: &[(f32, f32, f32)] = match mode {
            Mode::Three => &[(0.0, -4.0, 6.0), (0.0, 0.0, 6.0), (0.0, 4.0, 6.0)],
            Mode::One => &[(0.0, 0.0, 6.0)],
            Mode::Drums => &[(-2.0, -3.0, 3.0), (3.0, -3.0, 3.0), (-2.0, 3.0, 3.0), (3.0, 3.0, 3.0)],
        };
        for (x, y, width) in marks {
            let height = if mode == Mode::Drums { 3.0 } else { 2.0 };
            let mark = Rect::from_center_size(rect.center() + vec2(5.0 + x, *y), vec2(*width, height));
            ui.painter().rect_filled(mark, 0.0, color);
        }
        let mut chosen = mode;
        egui::Popup::menu(&response).show(|ui| {
            for (option, name) in [(Mode::Three, "Tres efectos"), (Mode::One, "Un efecto con tres mandos"), (Mode::Drums, "Batería")] {
                ui.selectable_value(&mut chosen, option, name);
            }
        });
        response.on_hover_text("Elegir qué hace esta unidad: efectos o batería");
        if chosen != mode {
            self.choose_mode(unit, chosen);
        }
    }

    pub(super) fn fx_unit(&mut self, ui: &mut egui::Ui, rect: Rect, unit: usize) {
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let color = UNIT[unit];
        let columns = Columns::new(rect, unit);
        self.choose_unit_mode(ui, unit, &columns);
        if self.units[unit].mode == Mode::Drums {
            self.drum_unit(ui, unit, &columns);
            return;
        }
        let before = self.units[unit];
        let mut now = before;
        let single = now.mode == Mode::One;

        let (_, response) = columns.knob(ui, columns.lead(), &mut now.mix, 0.0, 0.0, "D/W");
        response.on_hover_text("Cuánto efecto se añade al sonido");

        let menus = columns.menus();
        let slots = if single { 1 } else { SLOTS };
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
                        ui.horizontal(|ui| {
                            for (family, kinds) in Kind::FAMILIES {
                                ui.vertical(|ui| {
                                    ui.label(egui::RichText::new(family).color(DIM).small());
                                    for option in kinds {
                                        ui.selectable_value(&mut kind, *option, option.name());
                                    }
                                });
                            }
                        });
                    });
            });
            if kind != now.slots[slot].kind {
                self.choose_effect(unit, slot, kind);
                return;
            }
        }

        for i in 0..SLOTS {
            let cell = columns.slot(i);
            let place = columns.button(cell);
            if single {
                let kind = now.slots[0].kind;
                let rest = kind.defaults()[i];
                let (_, response) = columns.knob(ui, cell, &mut now.params[i], rest, rest, kind.labels()[i]);
                response.on_hover_text("Doble clic: valor inicial");
                if i == 1 {
                    let reset = button(ui, place, "RST", false, color).on_hover_text("Devolver los tres mandos a su sitio");
                    if reset.clicked() {
                        now.params = kind.defaults();
                    }
                }
                if i != 0 {
                    continue;
                }
            } else {
                let kind = now.slots[i].kind;
                let (_, response) = columns.knob(ui, cell, &mut now.slots[i].amount, 0.0, 0.0, kind.short());
                response.on_hover_text(kind.name());
            }
            let on = now.slots[i].on;
            if pressed(&button(ui, place, if on { "ON" } else { "OFF" }, on, color)) {
                now.slots[i].on = !on;
            }
        }
        if now != before {
            self.units[unit] = now;
            self.send_unit(unit);
        }
    }
}
