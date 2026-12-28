//! Lo que se ve en la pantalla: el panel donde se elige, la altura de los platos y los
//! platos pequeños de la biblioteca grande.

use eframe::egui::{self, Align2, CursorIcon, Mesh, Popup, PopupCloseBehavior, Rect, Sense, Shape, Stroke, TextEdit, pos2, vec2};

use super::{
    App, Held,
    deck::{CUE_HELP, Row},
    keys::{Action, Holder},
    theme::*,
    wave,
    widgets::*,
};
use crate::language::{self, Language, tr};
use crate::{
    remix::COLUMNS,
    settings::{LAYOUTS, Layout, Look},
    waveform::Column,
};

/// Alto de un plato pequeño.
pub(super) const SMALL: f32 = 60.0;
/// Alto que se le deja siempre a la biblioteca.
const LIBRARY: f32 = 130.0;

/// Una muestra de los colores de una onda: del bombo a los platillos.
fn sample(painter: &egui::Painter, rect: Rect, look: Look) {
    let mut mesh = Mesh::default();
    let count = 24;
    for i in 0..count {
        let at = i as f32 / count as f32;
        let part = |center: f32| ((1.0 - (at - center).abs() * 2.2).max(0.0) * 255.0) as u8;
        let column = Column { peak: 0, low: part(0.0), mid: part(0.5) / 2 + part(0.5) / 4, high: part(1.0) / 2 };
        let height = 0.95 - 0.55 * at - if i % 3 == 2 { 0.2 } else { 0.0 };
        let x = [i, i + 1].map(|i| rect.left() + i as f32 * rect.width() / count as f32);
        wave::bar(&mut mesh, rect, x, height, wave::shade(look, column, 1.0));
    }
    painter.add(Shape::mesh(mesh));
}

fn caption(ui: &mut egui::Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(110.0, 20.0), Sense::hover());
    ui.painter().text(rect.left_center(), Align2::LEFT_CENTER, text, font(13.0), DIM);
}

/// Una fila del panel: lo que se elige y sus opciones.
fn options<T: PartialEq + Copy>(ui: &mut egui::Ui, name: &str, value: &mut T, options: &[(T, &str)]) {
    ui.horizontal(|ui| {
        caption(ui, name);
        for (option, name) in options {
            ui.selectable_value(value, *option, *name);
        }
    });
}

impl App {
    /// Botón de la barra de arriba. Abre el panel de la pantalla.
    pub(super) fn screen_menu(&mut self, ui: &mut egui::Ui, cell: Rect) {
        let current = self.settings.layout;
        let saved = self.settings.layouts.iter().find(|(_, l)| *l == current).map(|(name, _)| name.clone());
        let label = saved.unwrap_or(if current.four_decks { tr("4 platos") } else { tr("2 platos") }.into());
        let response = button(ui, cell, "", false, TEXT).on_hover_text(tr("Elegir lo que se ve en la pantalla"));
        line(ui.painter(), cell.shrink2(vec2(9.0, 0.0)).with_max_x(cell.right() - 20.0), &label, 13.0, TEXT);
        let at = pos2(cell.right() - 12.0, cell.center().y);
        let points = vec![at + vec2(-4.5, -2.5), at + vec2(4.5, -2.5), at + vec2(0.0, 3.5)];
        ui.painter().add(Shape::convex_polygon(points, TEXT, Stroke::NONE));
        Popup::menu(&response)
            .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| self.screen_panel(ui));
    }

    fn screen_panel(&mut self, ui: &mut egui::Ui) {
        ui.set_min_width(430.0);
        let current = self.settings.layout;
        let mut layout = current;
        options(ui, tr("Platos"), &mut layout.four_decks, &[(false, tr("Dos")), (true, tr("Cuatro"))]);
        options(ui, tr("Ondas"), &mut layout.waves_together, &[(false, tr("En cada plato")), (true, tr("Juntas, arriba"))]);
        let mut units = if layout.show_fx { 1 + layout.four_units as u8 } else { 0 };
        options(ui, tr("Efectos"), &mut units, &[(0, tr("Ocultos")), (1, tr("2 unidades")), (2, tr("4 unidades"))]);
        layout.show_fx = units > 0;
        if units > 0 {
            layout.four_units = units == 2;
        }
        options(ui, tr("Mesa"), &mut layout.mixer, &[(true, tr("En el centro")), (false, tr("Oculta"))]);
        options(ui, tr("Biblioteca"), &mut layout.big_library, &[(false, "Normal"), (true, tr("Grande, con platos pequeños"))]);
        if layout != current {
            self.set_layout(layout);
        }

        ui.add_space(4.0);
        ui.horizontal(|ui| {
            caption(ui, tr("Color de onda"));
            for look in Look::ALL {
                let (rect, response) = ui.allocate_exact_size(vec2(74.0, 42.0), Sense::click());
                let chosen = self.settings.look == look;
                ui.painter().rect_filled(rect, 3.0, if chosen || response.hovered() { LINE } else { WELL });
                sample(ui.painter(), rect.shrink2(vec2(8.0, 4.0)).with_max_y(rect.bottom() - 16.0), look);
                let ink = if chosen { TEXT } else { DIM };
                ui.painter().text(rect.center_bottom() - vec2(0.0, 8.0), Align2::CENTER_CENTER, tr(look.name()), font(11.5), ink);
                if response.clicked() {
                    self.settings.look = look;
                    self.settings.save();
                }
            }
        });

        // En los dos idiomas, para poder encontrarlo si está en el que no se entiende.
        let mut language = self.settings.language;
        let own = Language::ALL.map(|l| (Some(l), l.name()));
        options(ui, "Idioma · Language", &mut language, &[(None, tr("El de Windows")), own[0], own[1]]);
        if language != self.settings.language {
            self.settings.language = language;
            self.settings.save();
            language::choose(language);
        }

        ui.separator();
        let mut removed = None;
        for i in 0..self.settings.layouts.len() {
            let (name, saved) = self.settings.layouts[i].clone();
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(saved == self.settings.layout, name).clicked() {
                        self.set_layout(saved);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("×").on_hover_text(tr("Olvidar esta disposición")).clicked() {
                            removed = Some(i);
                        }
                    });
                })
            });
        }
        if let Some(i) = removed {
            self.settings.layouts.remove(i);
            self.settings.save();
        }
        ui.horizontal(|ui| {
            let edit = ui.add(TextEdit::singleline(&mut self.layout_name).hint_text(tr("Nombre")).desired_width(180.0));
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui.button(tr("Guardar esta disposición")).clicked() || enter {
                self.keep_layout();
            }
        });
    }

    /// Guarda lo que se ve con el nombre escrito. Con uno que ya existe, lo cambia.
    fn keep_layout(&mut self) {
        let name = self.layout_name.trim().to_string();
        let layouts = &mut self.settings.layouts;
        if name.is_empty() {
            self.say(tr("Escribe antes un nombre para la disposición."));
            return;
        }
        match layouts.iter().position(|(n, _)| *n == name) {
            Some(i) => layouts[i].1 = self.settings.layout,
            None if layouts.len() >= LAYOUTS => {
                self.say(trf!("Caben {} disposiciones. Olvida antes alguna.", LAYOUTS));
                return;
            }
            None => layouts.push((name, self.settings.layout)),
        }
        self.layout_name.clear();
        self.settings.save();
    }

    pub(super) fn set_layout(&mut self, layout: Layout) {
        if !layout.four_decks && (self.playing(2) || self.playing(3)) {
            self.say(tr("Para los platos C y D antes de pasar a dos platos."));
            return;
        }
        self.settings.layout = layout;
        if !layout.four_units {
            self.close_units();
        }
        self.focus %= self.visible_decks().len();
        self.settings.save();
    }

    pub(super) fn toggle_library(&mut self) {
        self.settings.layout.big_library ^= true;
        self.settings.save();
    }

    /// Alto de los platos, con la mesa. `free` es lo que se reparten con la biblioteca.
    pub(super) fn decks_height(&self, free: f32) -> f32 {
        let layout = &self.settings.layout;
        if layout.big_library {
            return if layout.four_decks { SMALL * 2.0 + super::GAP } else { SMALL };
        }
        // Lo que piden la mesa o, sin ella, los platos.
        let least: f32 = match (layout.four_decks, layout.waves_together, layout.mixer) {
            (true, false, true) => 516.0,
            (true, true, true) => 492.0,
            (true, false, false) => 460.0,
            (true, true, false) => 380.0,
            (false, false, true) => 356.0,
            (false, true, true) => 340.0,
            (false, false, false) => 270.0,
            (false, true, false) => 220.0,
        };
        let usual = match (layout.four_decks, layout.waves_together) {
            (_, true) => least,
            (true, false) => (free * 0.68).clamp(least, 780.0),
            (false, false) => (free * 0.5).clamp(least, 480.0),
        };
        layout.share.map_or(usual, |share| (free * share).min(free - LIBRARY).max(least))
    }

    /// El borde entre los platos y la biblioteca. Arrastrarlo reparte el alto.
    pub(super) fn divider(&mut self, ui: &mut egui::Ui, edge: Rect, top: f32, free: f32) {
        if self.settings.layout.big_library {
            return;
        }
        let response = ui.interact(edge, ui.scope_id().with("reparto"), Sense::click_and_drag());
        if response.hovered() || response.dragged() {
            ui.painter().hline(edge.x_range(), edge.center().y, Stroke::new(2.0, DIM));
        }
        if let Some(pointer) = response.interact_pointer_pos().filter(|_| response.dragged()) {
            self.settings.layout.share = Some(((pointer.y - top) / free).clamp(0.0, 1.0));
            // Se guarda lo que de verdad ocupan, no por dónde anda el ratón.
            self.settings.layout.share = Some((self.decks_height(free) / free).clamp(0.0, 1.0));
        }
        if response.double_clicked() {
            self.settings.layout.share = None;
        }
        if response.drag_stopped() || response.double_clicked() {
            self.settings.save();
        }
        response
            .on_hover_cursor(CursorIcon::ResizeVertical)
            .on_hover_text_at_pointer(tr("Arrastra para repartir el alto. Doble clic: como estaba"));
    }

    /// Un plato con lo justo: PLAY, CUE, SYNC, título, tiempo, BPM y la canción entera.
    pub(super) fn small_deck(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let back = self.deck_back(ui, rect, deck);
        let area = rect.shrink2(vec2(8.0, 5.0));
        let mut row = Row { rect: area, gap: 4.0 };
        self.play_button(ui, row.left(44.0), deck);
        let (live, remix) = (self.decks[deck].live, self.is_remix(deck));
        let letter = row.right(30.0);
        self.letter(ui, letter.with_max_y(letter.top() + 22.0), deck);
        if live {
            let (head, foot) = row.rect.split_top_bottom_at_y(area.center().y);
            line(ui.painter(), head, if self.playing(deck) { tr("Entrada en directo, abierta") } else { tr("Entrada en directo, cerrada") }, 14.0, TEXT);
            let strip = Rect::from_center_size(foot.center(), vec2(foot.width(), 6.0));
            let level = self.decks[deck].level;
            meter(ui.painter(), strip, Axis::Horizontal, level);
            return self.deck_edges(ui, rect, &back, deck);
        }

        let column = row.left(48.0);
        let (above, below) = column.split_top_bottom_at_y(column.center().y);
        let (above, below) = (above.with_max_y(above.bottom() - 1.0), below.with_min_y(below.top() + 1.0));
        if remix {
            if pressed(&button(ui, above, "STOP", false, YELLOW).on_hover_text(tr("Callar las cuatro columnas en el próximo golpe"))) {
                self.hush_all(deck);
            }
        } else {
            let on = self.decks[deck].held.is_some_and(|(h, _)| h == Held::Cue);
            if pressed(&button(ui, above, "CUE", on, YELLOW).on_hover_text(tr(CUE_HELP))) {
                self.hold(deck, Held::Cue, Holder::Mouse);
            }
        }
        self.sync_button(ui, below, deck);

        row.rect.min.x += 4.0;
        let (head, foot) = row.rect.split_top_bottom_at_y(area.top() + 23.0);
        let foot = foot.with_min_y(foot.top() + 2.0);
        if remix {
            self.remix_header(ui, head, deck);
            let width = (foot.width() + 4.0) / COLUMNS as f32;
            for column in 0..COLUMNS {
                let min = pos2(foot.left() + column as f32 * width, foot.top());
                self.column_strip(ui, Rect::from_min_size(min, vec2(width - 4.0, foot.height())), deck, column);
            }
        } else {
            self.header(ui, head, deck);
            self.whole_track(ui, foot, deck);
        }
        self.deck_edges(ui, rect, &back, deck);
    }

    /// Botón que abre y cierra la biblioteca grande.
    pub(super) fn library_button(&mut self, ui: &mut egui::Ui, cell: Rect) {
        let on = self.settings.layout.big_library;
        let help = trf!("Biblioteca grande, con los platos pequeños{}", self.key_of(Action::BigLibrary));
        if button(ui, cell, "", on, TEXT).on_hover_text(help).clicked() {
            self.toggle_library();
        }
        let ink = Stroke::new(1.6, if on { BACKGROUND } else { TEXT });
        for y in [-4.0, 0.0, 4.0] {
            let y = cell.center().y + y;
            ui.painter().hline(cell.center().x - 3.0..=cell.center().x + 7.0, y, ink);
            ui.painter().hline(cell.center().x - 7.0..=cell.center().x - 5.0, y, ink);
        }
    }
}
