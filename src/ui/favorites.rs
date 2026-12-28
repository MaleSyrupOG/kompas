//! Favoritos: accesos directos a listas y carpetas, encima de las canciones.

use eframe::egui::{self, CursorIcon, Rect, Sense, Stroke, StrokeKind, pos2, vec2};

use super::{App, deck::Dragged, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    library::Source,
    settings::{FAVORITES, Favorite},
};

const PER_ROW: usize = 6;
const HEIGHT: f32 = 20.0;

/// Favorito que se cambia de sitio dentro de la barra.
struct Moved(usize);

impl App {
    /// Alto de la barra: una fila, o dos si no caben en una.
    pub(super) fn favorites_height(&self) -> f32 {
        if self.settings.favorites.len() > PER_ROW { HEIGHT * 2.0 } else { HEIGHT }
    }

    pub(super) fn favorites(&mut self, ui: &mut egui::Ui, rect: Rect) {
        // Lo que se suelta fuera de un favorito va al final.
        let back = ui.interact(rect, ui.scope_id().with("favoritos"), Sense::hover());
        let width = rect.width() / PER_ROW as f32;
        let favorites = self.settings.favorites.clone();
        let mut placed: Option<(Favorite, usize)> = None;
        for (i, favorite) in favorites.iter().enumerate() {
            let min = rect.min + vec2((i % PER_ROW) as f32 * width, (i / PER_ROW) as f32 * HEIGHT);
            let cell = Rect::from_min_size(min, vec2(width - 4.0, HEIGHT - 1.0));
            let response = ui.interact(cell, ui.scope_id().with(("favorito", i)), Sense::click_and_drag());
            let source = self.library.resolve(favorite);
            let chosen = source.as_ref() == Some(&self.library.source);
            if chosen || response.hovered() {
                ui.painter().rect_filled(cell, 2.0, if chosen { LINE } else { RAISED });
            }
            let ink = if source.is_some() { TEXT } else { DIM.gamma_multiply(0.7) };
            let name = self.library.name(favorite);
            let smart = matches!(source, Some(Source::List(i)) if self.library.is_smart(i));
            let shape = if smart { Glyph::Smart } else { Glyph::of(favorite) };
            glyph(ui.painter(), pos2(cell.left() + 11.0, cell.center().y), shape, ink);
            line(ui.painter(), cell.with_min_x(cell.left() + 22.0).with_max_x(cell.right() - 4.0), &name, 13.0, ink);

            // Una lista recibe canciones; cualquiera, otro favorito delante.
            if !smart
                && let Favorite::List(list) = favorite
                && let Some(list) = self.library.lists.iter().position(|l| l.name == *list)
            {
                if response.dnd_hover_payload::<Dragged>().is_some() {
                    ui.painter().rect_stroke(cell, 2.0, Stroke::new(1.5, TEXT), StrokeKind::Inside);
                }
                if let Some(dragged) = dropped::<Dragged>(&response) {
                    self.add_to_list(list, &dragged.path);
                }
            }
            if response.dnd_hover_payload::<Moved>().is_some() || response.dnd_hover_payload::<Favorite>().is_some() {
                ui.painter().vline(cell.left(), cell.y_range(), Stroke::new(2.0, TEXT));
            }
            if let Some(moved) = dropped::<Moved>(&response) {
                placed = Some((favorites[moved.0].clone(), i));
            } else if let Some(new) = dropped::<Favorite>(&response) {
                placed = Some((Favorite::clone(&new), i));
            }

            response.dnd_set_drag_payload(Moved(i));
            carry(ui, &response, &name);
            response.context_menu(|ui| {
                if ui.button(tr("Quitar de favoritos")).clicked() {
                    self.remove_favorite(favorite);
                }
            });
            if source.is_none() {
                response.on_hover_text(match favorite {
                    Favorite::History => tr("Aquí aparece lo que va sonando."),
                    Favorite::Folder(_) => tr("Esta carpeta no está en tu carpeta de música."),
                    _ => tr("Esta lista ya no existe."),
                });
            } else if response.clicked()
                && let Some(source) = source
            {
                self.open_source(source);
            }
        }
        if back.dnd_hover_payload::<Moved>().is_some() || back.dnd_hover_payload::<Favorite>().is_some() {
            ui.painter().rect_stroke(rect, 2.0, Stroke::new(1.0, DIM), StrokeKind::Inside);
        }
        if let Some(moved) = dropped::<Moved>(&back) {
            placed = Some((favorites[moved.0].clone(), favorites.len()));
        } else if let Some(new) = dropped::<Favorite>(&back) {
            placed = Some((Favorite::clone(&new), favorites.len()));
        }
        if let Some((favorite, at)) = placed {
            self.place_favorite(favorite, at);
        }
        if favorites.is_empty() {
            line(ui.painter(), rect.shrink2(vec2(6.0, 0.0)), tr("Favoritos: arrastra aquí una lista o una carpeta."), 12.5, DIM);
        }
    }

    /// Pone un favorito en ese sitio. Si ya estaba, lo mueve.
    pub(super) fn place_favorite(&mut self, favorite: Favorite, at: usize) {
        let favorites = &mut self.settings.favorites;
        let mut at = at.min(favorites.len());
        match favorites.iter().position(|f| *f == favorite) {
            Some(old) => {
                favorites.remove(old);
                at -= usize::from(at > old);
            }
            None if favorites.len() >= FAVORITES => {
                self.say(trf!("Caben {} favoritos. Quita alguno con el botón derecho.", FAVORITES));
                return;
            }
            None => {}
        }
        self.settings.favorites.insert(at, favorite);
        self.settings.save();
    }

    fn remove_favorite(&mut self, favorite: &Favorite) {
        self.settings.favorites.retain(|f| f != favorite);
        self.settings.save();
    }

    /// Entrada del menú de una rama del árbol.
    pub(super) fn favorite_item(&mut self, ui: &mut egui::Ui, favorite: &Favorite) {
        if self.settings.favorites.contains(favorite) {
            if ui.button(tr("Quitar de favoritos")).clicked() {
                self.remove_favorite(favorite);
            }
        } else if ui.button(tr("Añadir a favoritos")).clicked() {
            self.place_favorite(favorite.clone(), usize::MAX);
        }
    }

    /// Una lista ha cambiado de nombre, o ya no está.
    pub(super) fn follow_list(&mut self, old: &str, new: Option<&str>) {
        let old = Favorite::List(old.into());
        match new {
            None => self.remove_favorite(&old),
            Some(new) => {
                self.settings.favorites.iter_mut().filter(|f| **f == old).for_each(|f| *f = Favorite::List(new.into()));
                self.settings.save();
            }
        }
    }

    pub(super) fn open_source(&mut self, source: Source) {
        if source == Source::Recordings {
            self.library.read_recordings(self.recordings_folder());
        }
        self.library.show(source);
        self.reveal = Some(0);
    }
}

/// Lleva el nombre de lo que se arrastra junto al puntero.
pub(super) fn carry(ui: &egui::Ui, response: &egui::Response, name: &str) {
    if response.dragged()
        && let Some(at) = ui.ctx().pointer_interact_pos()
    {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("arrastre"));
        let painter = ui.ctx().layer_painter(layer);
        let galley = painter.layout_no_wrap(name.to_owned(), font(13.0), TEXT);
        let min = at + vec2(14.0, 6.0);
        painter.rect_filled(Rect::from_min_size(min, galley.size()).expand(6.0), 3.0, RAISED);
        painter.galley(min, galley, TEXT);
    }
}
