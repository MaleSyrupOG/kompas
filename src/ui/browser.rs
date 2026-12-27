//! Lista de canciones.

use eframe::egui::{
    self, Align2, CursorIcon, Rect, ScrollArea, Sense, TextEdit, pos2, vec2,
};

use super::{App, deck::Dragged, inside, theme::*, widgets::*};

const ROW: f32 = 25.0;

pub(super) fn search_id() -> egui::Id {
    egui::Id::unique("buscador")
}

impl App {
    pub(super) fn browser(&mut self, ui: &mut egui::Ui, rect: Rect) {
        ui.painter().rect_filled(rect, 4.0, PANEL);
        let area = rect.shrink(8.0);
        let head = area.with_max_y(area.top() + 26.0);
        let open = Rect::from_min_size(head.min, vec2(112.0, 26.0));
        if button(ui, open, "Abrir carpeta", false, TEXT).clicked() {
            self.pick(ui.ctx(), super::Pick::Music);
        }
        let search = Rect::from_min_size(pos2(open.right() + 8.0, head.top()), vec2(280.0, 26.0));
        let edit = TextEdit::singleline(&mut self.library.filter)
            .hint_text("Buscar")
            .align(egui::Align2::LEFT_CENTER)
            .id(search_id());
        if ui.put(search, edit).changed() {
            self.library.apply_filter();
            self.selected = None;
        }
        let status = match (&self.library.root, self.library.scanning) {
            (_, true) => "Leyendo la carpeta…".to_string(),
            (None, _) => String::new(),
            (Some(root), _) => {
                let count = self.library.visible.len();
                let noun = if count == 1 { "pista" } else { "pistas" };
                format!("{count} {noun} en {}", root.display())
            }
        };
        let place = Rect::from_min_max(pos2(search.right() + 12.0, head.top()), head.max);
        line(ui.painter(), place, &status, 12.0, DIM);

        let list = area.with_min_y(head.bottom() + 6.0);
        if self.library.visible.is_empty() {
            let text = if self.library.scanning {
                ""
            } else if self.library.root.is_none() {
                "Abre tu carpeta de música, o arrastra aquí canciones desde el Explorador."
            } else if self.library.entries.is_empty() {
                "En esta carpeta no hay audio compatible (MP3, WAV, FLAC, M4A, OGG, AIFF)."
            } else {
                "Ninguna pista coincide con la búsqueda."
            };
            ui.painter().text(list.center(), Align2::CENTER_CENTER, text, font(13.5), DIM);
            return;
        }
        inside(ui, list, "lista", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let total = self.library.visible.len();
            let mut scroll = ScrollArea::vertical().auto_shrink(false);
            if let Some(row) = self.reveal.take() {
                // Se mueve lo justo para que la fila elegida quede a la vista.
                let (offset, height) = self.list_view;
                let top = row as f32 * ROW;
                scroll = scroll.vertical_scroll_offset(offset.min(top).max(top + ROW - height));
            }
            let output = scroll.show_rows(ui, ROW, total, |ui, rows| {
                for row in rows {
                    self.row(ui, row);
                }
            });
            self.list_view = (output.state.clamped_offset().y, output.inner_rect.height());
        });
    }

    pub(super) fn move_selection(&mut self, by: isize) {
        let Some(last) = self.library.visible.len().checked_sub(1) else { return };
        let row = self.selected.map_or(0, |row| row.saturating_add_signed(by).min(last));
        self.selected = Some(row);
        self.reveal = Some(row);
    }

    pub(super) fn selected_path(&self) -> Option<std::path::PathBuf> {
        let index = *self.library.visible.get(self.selected?)?;
        Some(self.library.entries[index].path.clone())
    }

    fn row(&mut self, ui: &mut egui::Ui, row: usize) {
        let entry = &self.library.entries[self.library.visible[row]];
        let (path, name, folder) = (entry.path.clone(), entry.name.clone(), entry.folder.clone());
        let size = vec2(ui.available_width(), ROW);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
        let fill = if self.selected == Some(row) {
            RAISED
        } else if response.hovered() {
            RAISED.gamma_multiply(0.5)
        } else {
            PANEL
        };
        ui.painter().rect_filled(rect, 2.0, fill);

        let decks = self.visible_decks();
        let buttons = decks.len() as f32 * 28.0 + 8.0;
        let text = rect.with_max_x(rect.right() - buttons - 8.0).shrink2(vec2(8.0, 0.0));
        // Letra de los platos que la tienen cargada.
        let mut x = text.left();
        for deck in decks.iter().filter(|d| self.decks[**d].path.as_ref() == Some(&path)) {
            ui.painter().text(pos2(x, text.center().y), Align2::LEFT_CENTER, LETTER[*deck], font(13.5), DECK[*deck]);
            x += 14.0;
        }
        let text = text.with_min_x(text.left() + 34.0);
        let (left, right) = text.split_left_right_at_fraction(0.62);
        line(ui.painter(), left.with_max_x(left.right() - 12.0), &name, 13.5, TEXT);
        line(ui.painter(), right, &folder, 12.0, DIM);

        if response.clicked() {
            self.selected = Some(row);
        }
        if response.double_clicked() {
            self.load_anywhere(ui.ctx(), path.clone());
        }
        response.dnd_set_drag_payload(Dragged(path.clone()));
        if response.dragged()
            && let Some(at) = ui.ctx().pointer_interact_pos()
        {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
            let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("arrastre"));
            let painter = ui.ctx().layer_painter(layer);
            let galley = painter.layout_no_wrap(name, font(13.0), TEXT);
            let min = at + vec2(14.0, 6.0);
            let back = Rect::from_min_size(min, galley.size()).expand(6.0);
            painter.rect_filled(back, 3.0, RAISED);
            painter.galley(min, galley, TEXT);
        }
        for (i, deck) in decks.iter().enumerate() {
            let min = pos2(rect.right() - buttons + i as f32 * 28.0, rect.top() + 2.0);
            let cell = Rect::from_min_size(min, vec2(26.0, ROW - 4.0));
            if button(ui, cell, LETTER[*deck], false, DECK[*deck]).clicked() {
                self.selected = Some(row);
                self.load(ui.ctx(), *deck, path.clone());
            }
        }
    }
}
