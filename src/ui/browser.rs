//! Biblioteca: árbol a la izquierda y lista de canciones a la derecha.

use std::{collections::HashSet, path::MAIN_SEPARATOR};

use eframe::egui::{
    self, Align2, Rect, Response, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextEdit, pos2, vec2,
};

use super::{App, deck::Dragged, favorites::carry, floating, inside, listen, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    catalog::Facts,
    library::{Column, Source, stem},
    settings::Favorite,
    smart::Rules,
};

const ROW: f32 = 25.0;
const NODE: f32 = 21.0;
const HEAD: f32 = 20.0;
const STAR: f32 = 13.0;

pub(super) fn search_id() -> egui::Id {
    egui::Id::unique("buscador")
}

pub(super) fn rename_id() -> egui::Id {
    egui::Id::unique("nombre de la lista")
}

/// Lo que está desplegado en el árbol.
pub(super) struct Tree {
    music: bool,
    folders: HashSet<String>,
    lists: bool,
    history: bool,
    /// Lista a la que se está cambiando el nombre, y si acaba de empezar.
    renaming: Option<(usize, String, bool)>,
    remixes: bool,
    /// Lo mismo con un conjunto de remezcla: el nombre de antes y el nuevo.
    pub renaming_set: Option<(String, String, bool)>,
}

impl Default for Tree {
    fn default() -> Self {
        Self { music: true, folders: HashSet::new(), lists: true, history: false, renaming: None, remixes: true, renaming_set: None }
    }
}

/// Fila del árbol.
struct Node<'a> {
    label: &'a str,
    glyph: Option<Glyph>,
    depth: usize,
    /// Si tiene algo dentro, y si está desplegado.
    open: Option<bool>,
    chosen: bool,
    count: Option<usize>,
}

/// Dibuja una fila del árbol. Devuelve su respuesta y si se ha pulsado la flecha.
fn node(ui: &mut egui::Ui, node: Node) -> (Response, bool) {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), NODE), Sense::click_and_drag());
    if node.chosen || response.hovered() {
        ui.painter().rect_filled(rect, 2.0, if node.chosen { LINE } else { RAISED.gamma_multiply(0.6) });
    }
    let left = rect.left() + 4.0 + node.depth as f32 * 12.0;
    let mut toggled = false;
    if let Some(open) = node.open {
        let at = pos2(left + 5.0, rect.center().y);
        let points = if open {
            vec![at + vec2(-4.0, -2.0), at + vec2(4.0, -2.0), at + vec2(0.0, 3.0)]
        } else {
            vec![at + vec2(-2.0, -4.0), at + vec2(3.0, 0.0), at + vec2(-2.0, 4.0)]
        };
        ui.painter().add(Shape::convex_polygon(points, DIM, Stroke::NONE));
        toggled = response.clicked() && response.interact_pointer_pos().is_some_and(|p| p.x < left + 13.0);
    }
    let mut text = rect.with_min_x(left + 15.0).with_max_x(rect.right() - 6.0);
    if let Some(shape) = node.glyph {
        glyph(ui.painter(), pos2(text.left() + 7.0, rect.center().y), shape, DIM);
        text.min.x += 19.0;
    }
    if let Some(count) = node.count {
        let used = ui.painter().text(text.right_center(), Align2::RIGHT_CENTER, count.to_string(), font(11.0), DIM);
        text.max.x = used.left() - 6.0;
    }
    line(ui.painter(), text, node.label, 13.0, TEXT);
    (response, toggled)
}

/// Fila de un conjunto de remezcla. Si está en un plato, dice en cuál.
pub(super) fn set_node(ui: &mut egui::Ui, name: &str, deck: Option<usize>) -> Response {
    let (response, _) = node(ui, Node { label: name, glyph: None, depth: 1, open: None, chosen: false, count: None });
    if let Some(deck) = deck {
        let at = response.rect.right_center() - vec2(8.0, 0.0);
        ui.painter().text(at, Align2::RIGHT_CENTER, LETTER[deck], font(12.5), DECK[deck]);
    }
    response
}

/// Una columna de la lista, con su sitio.
struct Cell {
    column: Option<Column>,
    name: &'static str,
    left: f32,
    width: f32,
}

/// Reparte el ancho. Si falta sitio, se quitan las columnas menos necesarias.
fn cells(left: f32, width: f32) -> Vec<Cell> {
    let narrow = width < 640.0;
    let fixed = [
        (Some(Column::Color), "", 18.0),
        (Some(Column::Order), tr("Nº"), 34.0),
        (Some(Column::Locked), "", 64.0),
        (None, "", 46.0),
    ];
    let known = [
        (Some(Column::Bpm), "BPM", 58.0),
        (Some(Column::Key), tr("Tono"), 46.0),
        (Some(Column::Seconds), tr("Dura"), if narrow { 0.0 } else { 50.0 }),
        (Some(Column::Rating), tr("Valoración"), STAR * 5.0 + 14.0),
    ];
    let taken: f32 = fixed.iter().chain(&known).map(|c| c.2).sum();
    let free = (width - taken).max(120.0);
    // Título, artista, género y archivo.
    let shares = match width {
        ..640.0 => [0.6, 0.4, 0.0, 0.0],
        ..1000.0 => [0.38, 0.26, 0.0, 0.36],
        _ => [0.33, 0.23, 0.14, 0.3],
    };
    let texts = [
        (Some(Column::Title), tr("Título"), free * shares[0]),
        (Some(Column::Artist), tr("Artista"), free * shares[1]),
        (Some(Column::Genre), tr("Género"), free * shares[2]),
    ];
    let file = (Some(Column::File), tr("Archivo"), free * shares[3]);
    let mut x = left;
    let all = fixed.into_iter().chain(texts).chain(known).chain([file]);
    all.filter(|c| c.2 > 0.0)
        .map(|(column, name, width)| {
            x += width;
            Cell { column, name, left: x - width, width }
        })
        .collect()
}

impl App {
    pub(super) fn browser(&mut self, ui: &mut egui::Ui, rect: Rect) {
        self.covers.receive();
        ui.painter().rect_filled(rect, 2.0, PANEL);
        let area = rect.shrink(5.0);
        let (side, list) = area.split_left_right_at_x(area.left() + (area.width() * 0.17).clamp(170.0, 260.0));
        self.sidebar(ui, side.with_max_x(side.right() - 6.0));
        self.songs(ui, list);
    }

    /// Buscador, árbol y, si hay trabajo pendiente, cuánto falta.
    fn sidebar(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let head = rect.with_max_y(rect.top() + 24.0);
        let open = head.with_min_x(head.right() - 52.0);
        if button(ui, open, tr("Abrir…"), false, TEXT).on_hover_text(tr("Elegir tu carpeta de música")).clicked() {
            self.pick(ui.ctx(), super::Pick::Music);
        }
        let edit = TextEdit::singleline(&mut self.library.filter)
            .hint_text(tr("Buscar"))
            .align(Align2::LEFT_CENTER)
            .id(search_id());
        if ui.put(head.with_max_x(open.left() - 4.0), edit).changed() {
            self.library.refresh();
        }

        let mut body = rect.with_min_y(head.bottom() + 4.0);
        if self.preview.is_some() {
            let (rest, player) = body.split_top_bottom_at_y(body.bottom() - listen::HEIGHT);
            self.preview_player(ui, player);
            body = rest.with_max_y(rest.bottom() - 3.0);
        }
        let pending = self.library.pending();
        let status = if self.library.scanning {
            tr("Leyendo la carpeta…").to_string()
        } else if pending > 0 && self.library.busy.load(std::sync::atomic::Ordering::Relaxed) {
            trf!("Faltan {} por analizar, al parar", pending)
        } else if pending > 0 {
            trf!("Analizando. Faltan {}", pending)
        } else {
            String::new()
        };
        let stems = self.stems_status();
        for status in [stems, Some(status)].into_iter().flatten().filter(|s| !s.is_empty()) {
            let (rest, foot) = body.split_top_bottom_at_y(body.bottom() - 16.0);
            line(ui.painter(), foot.shrink2(vec2(4.0, 0.0)), &status, 11.0, DIM);
            body = rest;
        }
        inside(ui, body, "arbol", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.nodes(ui));
        });
    }

    fn nodes(&mut self, ui: &mut egui::Ui) {
        let source = self.library.source.clone();
        let mut show = None;

        // Carpeta de música.
        let name = self.library.root.as_deref().and_then(|r| r.file_name()).map(|n| n.to_string_lossy().into_owned());
        let label = name.unwrap_or_else(|| tr("Música").into());
        let has_folders = !self.library.folders.is_empty();
        let music = Node {
            label: &label,
            glyph: Some(Glyph::Music),
            depth: 0,
            open: has_folders.then_some(self.tree.music),
            chosen: source == Source::Music,
            count: Some(self.library.count()),
        };
        let (response, toggled) = node(ui, music);
        self.offer_favorite(ui, &response, Favorite::Music);
        self.tree.music ^= toggled || response.double_clicked();
        if response.clicked() && !toggled {
            show = Some(Source::Music);
        }
        if self.tree.music {
            for i in 0..self.library.folders.len() {
                let folder = self.library.folders[i].clone();
                let mut above = folder.match_indices(MAIN_SEPARATOR).map(|(at, _)| &folder[..at]);
                if !above.all(|f| self.tree.folders.contains(f)) {
                    continue;
                }
                let holds_more = self.library.folders.get(i + 1).is_some_and(|next| {
                    next.strip_prefix(&folder).is_some_and(|rest| rest.starts_with(MAIN_SEPARATOR))
                });
                let open = self.tree.folders.contains(&folder);
                let (response, toggled) = node(ui, Node {
                    label: folder.rsplit(MAIN_SEPARATOR).next().unwrap_or(&folder),
                    glyph: Some(Glyph::Folder),
                    depth: 1 + folder.matches(MAIN_SEPARATOR).count(),
                    open: holds_more.then_some(open),
                    chosen: source == Source::Folder(folder.clone()),
                    count: None,
                });
                self.offer_favorite(ui, &response, Favorite::Folder(folder.clone()));
                if holds_more && (toggled || response.double_clicked()) {
                    if !self.tree.folders.remove(&folder) {
                        self.tree.folders.insert(folder);
                    }
                } else if response.clicked() {
                    show = Some(Source::Folder(folder));
                }
            }
        }

        // Solo aparece cuando hay uno puesto.
        if !self.library.disc.is_empty() {
            let (response, _) = node(ui, Node {
                label: tr("CD de audio"),
                glyph: Some(Glyph::Disc),
                depth: 0,
                open: None,
                chosen: source == Source::Disc,
                count: Some(self.library.disc.len()),
            });
            if response.on_hover_text(tr("Las pistas se copian a la memoria al cargarlas, a la velocidad del lector")).clicked() {
                show = Some(Source::Disc);
            }
        }

        // Listas propias.
        let (response, _) = node(ui, Node {
            label: tr("Listas"),
            glyph: Some(Glyph::List),
            depth: 0,
            open: Some(self.tree.lists),
            chosen: false,
            count: None,
        });
        let plus = Rect::from_center_size(response.rect.right_center() - vec2(12.0, 0.0), vec2(18.0, 17.0));
        let new = button(&mut floating(ui, plus), plus, "+", false, TEXT).on_hover_text(tr("Lista nueva"));
        egui::Popup::menu(&new).show(|ui| {
            // Con una lista corriente, lo que se ve no cambia, para poder arrastrarle canciones.
            if ui.button(tr("Lista de canciones")).clicked() {
                self.new_list(None);
            }
            if ui.button(tr("Lista inteligente")).on_hover_text(tr("Se llena sola con las canciones que cumplen unas condiciones")).clicked()
                && let Some(list) = self.new_list(Some(Rules::default()))
            {
                show = Some(Source::List(list));
                self.smart = Some(list);
            }
        });
        if !new.clicked() && response.clicked() {
            self.tree.lists ^= true;
        }
        if self.tree.lists {
            self.list_nodes(ui, &source, &mut show);
        }

        if !self.sets.names.is_empty() {
            let (response, _) = node(ui, Node {
                label: tr("Remezclas"),
                glyph: Some(Glyph::Remixes),
                depth: 0,
                open: Some(self.tree.remixes),
                chosen: false,
                count: None,
            });
            self.tree.remixes ^= response.clicked();
            if self.tree.remixes {
                self.set_nodes(ui);
            }
        }

        let recordings = Node {
            label: tr("Grabaciones"),
            glyph: Some(Glyph::Recordings),
            depth: 0,
            open: None,
            chosen: source == Source::Recordings,
            count: None,
        };
        let (response, _) = node(ui, recordings);
        self.offer_favorite(ui, &response, Favorite::Recordings);
        if response.clicked() {
            show = Some(Source::Recordings);
        }

        // Una lista por día, de lo último a lo primero.
        let days = !self.library.history.is_empty();
        let (response, _) = node(ui, Node {
            label: tr("Historial"),
            glyph: Some(Glyph::History),
            depth: 0,
            open: days.then_some(self.tree.history),
            chosen: false,
            count: None,
        });
        self.offer_favorite(ui, &response, Favorite::History);
        if response.clicked() && days {
            self.tree.history ^= true;
        }
        if self.tree.history {
            for (i, day) in self.library.history.iter().enumerate() {
                let (response, _) = node(ui, Node {
                    label: &day.name,
                    glyph: None,
                    depth: 1,
                    open: None,
                    chosen: source == Source::History(i),
                    count: Some(day.tracks.len()),
                });
                if response.clicked() {
                    show = Some(Source::History(i));
                }
            }
        }
        if let Some(source) = show {
            self.open_source(source);
        }
    }

    /// Una rama del árbol se puede arrastrar a los favoritos, o añadir con el botón derecho.
    fn offer_favorite(&mut self, ui: &egui::Ui, response: &Response, favorite: Favorite) {
        carry(ui, response, &self.library.name(&favorite));
        response.context_menu(|ui| self.favorite_item(ui, &favorite));
        response.dnd_set_drag_payload(favorite);
    }

    fn list_nodes(&mut self, ui: &mut egui::Ui, source: &Source, show: &mut Option<Source>) {
        let mut delete = None;
        for i in 0..self.library.lists.len() {
            if let Some((index, name, fresh)) = &mut self.tree.renaming
                && *index == i
            {
                if let Some(done) = rename(ui, rename_id(), None, name, fresh) {
                    self.tree.renaming = None;
                    let old = self.library.lists[i].name.clone();
                    if let Some(name) = done {
                        match self.library.lists[i].rename(&name) {
                            Ok(()) => {
                                let new = self.library.lists[i].name.clone();
                                self.follow_list(&old, Some(&new));
                            }
                            Err(error) => self.say(trf!("No se puede cambiar el nombre: {}.", error)),
                        }
                    }
                }
                continue;
            }
            let list = &self.library.lists[i];
            let (name, count, smart) = (list.name.clone(), list.tracks.len(), list.rules.is_some());
            let (response, _) = node(ui, Node {
                label: &name,
                glyph: smart.then_some(Glyph::Smart),
                depth: 1,
                open: None,
                chosen: *source == Source::List(i),
                count: Some(count),
            });
            if !smart && response.dnd_hover_payload::<Dragged>().is_some() {
                ui.painter().rect_stroke(response.rect, 2.0, Stroke::new(1.5, TEXT), StrokeKind::Inside);
            }
            if !smart && let Some(dragged) = dropped::<Dragged>(&response) {
                self.add_to_list(i, &dragged.path);
            }
            if smart && response.double_clicked() {
                self.smart = Some(i);
            } else if response.double_clicked() {
                self.tree.renaming = Some((i, name, true));
            } else if response.clicked() {
                *show = Some(Source::List(i));
            }
            let favorite = Favorite::List(self.library.lists[i].name.clone());
            carry(ui, &response, &self.library.lists[i].name);
            response.dnd_set_drag_payload(favorite.clone());
            response.context_menu(|ui| {
                self.favorite_item(ui, &favorite);
                if smart && ui.button(tr("Cambiar las condiciones")).clicked() {
                    *show = Some(Source::List(i));
                    self.smart = Some(i);
                }
                if smart && ui.button(tr("Copiar a una lista de canciones")).clicked() {
                    let tracks = self.library.lists[i].tracks.clone();
                    if let Some(list) = self.new_list(None)
                        && let Err(error) = self.library.add_to_list(list, &tracks)
                    {
                        self.say(trf!("No se puede guardar la lista: {}.", error));
                    }
                }
                if ui.button(tr("Cambiar el nombre")).clicked() {
                    self.tree.renaming = Some((i, self.library.lists[i].name.clone(), true));
                }
                ui.menu_button(tr("Borrar la lista"), |ui| {
                    ui.label(tr("Las canciones no se borran."));
                    if ui.button(tr("Borrar")).clicked() {
                        delete = Some(i);
                    }
                });
            });
        }
        if let Some(i) = delete {
            let name = self.library.lists[i].name.clone();
            self.follow_list(&name, None);
            self.smart = None;
            if let Err(error) = self.library.delete_list(i) {
                self.say(trf!("No se puede borrar la lista: {}.", error));
            }
        }
    }

    /// Crea una lista y deja su nombre listo para escribirlo.
    fn new_list(&mut self, rules: Option<Rules>) -> Option<usize> {
        match self.library.create_list(rules) {
            Ok(list) => {
                self.tree.lists = true;
                self.tree.renaming = Some((list, self.library.lists[list].name.clone(), true));
                Some(list)
            }
            Err(error) => {
                self.say(trf!("No se puede crear la lista: {}.", error));
                None
            }
        }
    }

    pub(super) fn add_to_list(&mut self, list: usize, path: &std::path::Path) {
        match self.library.add_to_list(list, &[path.to_path_buf()]) {
            Ok(()) => {
                let text = trf!("{} está en la lista {}.", self.library.title(path), self.library.lists[list].name);
                self.say(text);
            }
            Err(error) => self.say(trf!("No se puede guardar la lista: {}.", error)),
        }
    }

    fn songs(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let (bar, rect) = rect.split_top_bottom_at_y(rect.top() + self.favorites_height() + 2.0);
        self.favorites(ui, bar.with_max_y(bar.bottom() - 2.0));
        let (head, list) = rect.split_top_bottom_at_y(rect.top() + HEAD);
        // A la derecha va la barra de desplazamiento.
        let cells = cells(list.left(), list.width() - 10.0);
        ui.painter().rect_filled(head, 0.0, BAR);
        for cell in &cells {
            let Some(column) = cell.column else { continue };
            let place = Rect::from_min_size(pos2(cell.left, head.top()), vec2(cell.width - 6.0, HEAD));
            let response = ui.allocate_rect(place, Sense::click()).on_hover_text(tr("Ordenar por esta columna"));
            let sorted = self.library.sort.0 == column && column != Column::Order;
            let ink = if sorted || response.hovered() { TEXT } else { DIM };
            let used = match column {
                Column::Color => {
                    ui.painter().circle_filled(place.left_center() + vec2(6.0, 0.0), 3.5, ink);
                    10.0
                }
                Column::Locked => {
                    padlock(ui.painter(), place.left_center() + vec2(5.0, 0.0), ink);
                    8.0
                }
                _ => line(ui.painter(), place, cell.name, 11.5, ink),
            };
            if sorted {
                let at = pos2((place.left() + used + 8.0).min(place.right()), place.center().y);
                let down = if self.library.sort.1 { 1.0 } else { -1.0 };
                let mut points = vec![at + vec2(-3.5, -2.0 * down), at + vec2(3.5, -2.0 * down), at + vec2(0.0, 2.5 * down)];
                if down < 0.0 {
                    points.reverse();
                }
                ui.painter().add(Shape::convex_polygon(points, TEXT, Stroke::NONE));
            }
            if response.clicked() {
                self.library.sort_by(column);
            }
        }

        if self.library.rows.is_empty() {
            let text = match &self.library.source {
                _ if self.library.scanning => "",
                _ if !self.library.filter.trim().is_empty() => tr("Ninguna canción coincide con la búsqueda."),
                Source::Music if self.library.root.is_none() => {
                    tr("Abre tu carpeta de música, o arrastra aquí canciones desde el Explorador.")
                }
                Source::Music | Source::Folder(_) => {
                    tr("En esta carpeta no hay audio compatible (MP3, WAV, FLAC, M4A, OGG, AIFF).")
                }
                Source::List(i) if self.library.is_smart(*i) => tr("Ninguna canción cumple las condiciones de esta lista."),
                Source::List(_) => tr("Lista vacía. Arrastra canciones hasta su nombre, a la izquierda."),
                Source::Recordings => tr("Aún no hay grabaciones. Ctrl+R graba la mezcla."),
                Source::Disc => "",
                Source::History(_) => tr("Aquí aparece lo que va sonando."),
            };
            ui.painter().text(list.center(), Align2::CENTER_CENTER, text, font(13.5), DIM);
            return;
        }
        inside(ui, list, "lista", |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut scroll = ScrollArea::vertical().auto_shrink(false);
            if let Some(row) = self.reveal.take() {
                // Se mueve lo justo para que la fila elegida quede a la vista.
                let (offset, height) = self.list_view;
                let top = row as f32 * ROW;
                scroll = scroll.vertical_scroll_offset(offset.min(top).max(top + ROW - height));
            }
            let output = scroll.show_rows(ui, ROW, self.library.rows.len(), |ui, rows| {
                for row in rows {
                    self.song(ui, row, &cells);
                }
            });
            self.list_view = (output.state.clamped_offset().y, output.inner_rect.height());

            // Soltar debajo de la última canción la lleva al final.
            let count = self.library.rows.len();
            let end = list.top() + count as f32 * ROW - self.list_view.0;
            if end < list.bottom() && self.can_reorder() {
                let rest = list.with_min_y(end);
                let response = ui.interact(rest, ui.scope_id().with("final"), Sense::hover());
                if response.dnd_hover_payload::<Dragged>().is_some() {
                    ui.painter().hline(rest.x_range(), end, Stroke::new(2.0, TEXT));
                }
                if let Some(dragged) = dropped::<Dragged>(&response) {
                    self.edit_list(|list| list.shift(dragged.order, count));
                }
            }
        });
    }

    /// Se está viendo una lista hecha a mano.
    fn shows_own_list(&self) -> bool {
        matches!(self.library.source, Source::List(i) if !self.library.is_smart(i))
    }

    /// Una lista propia se reordena arrastrando si se ve entera y en su orden.
    fn can_reorder(&self) -> bool {
        self.shows_own_list()
            && self.library.sort == (Column::Order, false)
            && self.library.filter.trim().is_empty()
    }

    pub(super) fn move_selection(&mut self, by: isize) {
        let Some(last) = self.library.rows.len().checked_sub(1) else { return };
        let row = self.library.selected.map_or(0, |row| row.saturating_add_signed(by).min(last));
        self.library.selected = Some(row);
        self.reveal = Some(row);
    }

    pub(super) fn selected_path(&self) -> Option<std::path::PathBuf> {
        Some(self.library.rows.get(self.library.selected?)?.path.clone())
    }

    fn song(&mut self, ui: &mut egui::Ui, row: usize, cells: &[Cell]) {
        // Una acción de esta misma pantalla puede haber acortado la lista.
        let Some(crate::library::Row { path, order }) = self.library.rows.get(row).cloned() else { return };
        let facts = self.library.catalog.get(&path).cloned().unwrap_or_default();
        let title = if facts.title.is_empty() { stem(&path) } else { facts.title.clone() };
        let (_, rect) = ui.allocate_space(vec2(ui.available_width(), ROW));
        // Con su propio nombre: así los botones de la fila señalada no cambian el de las
        // siguientes, y arrastrar hacia arriba deprisa no suelta la canción.
        let response = ui.interact(rect, ui.scope_id().with(("canción", row)), Sense::click_and_drag());
        let chosen = self.library.selected == Some(row);
        let fill = if chosen {
            LINE
        } else if response.hovered() {
            RAISED.gamma_multiply(0.7)
        } else if row % 2 == 1 {
            BAR.gamma_multiply(0.45)
        } else {
            PANEL
        };
        ui.painter().rect_filled(rect, 0.0, fill);
        // La marca de color tiñe un poco toda la fila.
        let tag = TAGS.get((facts.color as usize).wrapping_sub(1)).map(|t| t.1);
        if let Some(tag) = tag {
            ui.painter().rect_filled(rect, 0.0, tag.gamma_multiply(0.13));
        }
        for cell in cells {
            let place = Rect::from_min_size(pos2(cell.left, rect.top()), vec2(cell.width - 6.0, ROW));
            self.song_cell(ui, place, cell.column, &path, order, &title, &facts);
        }

        // Pulsar una estrella la pone; volver a pulsarla la quita.
        let stars = cells.iter().find(|c| c.column == Some(Column::Rating)).map_or(0.0, |c| c.left);
        let at = response.interact_pointer_pos().map_or(-1.0, |p| (p.x - stars) / STAR);
        let near = |column| {
            let left = cells.iter().find(|c| c.column == Some(column)).map_or(f32::MAX, |c| c.left);
            Rect::from_min_size(pos2(left - 2.0, rect.top()), vec2(16.0, ROW))
        };
        // Lo mismo con el candado.
        let lock = near(Column::Locked);
        let on_lock = response.interact_pointer_pos().is_some_and(|p| lock.contains(p));
        if response.clicked() {
            self.library.selected = Some(row);
            if (0.0..5.0).contains(&at) {
                self.library.rate(&path, at as u8 + 1);
            } else if on_lock {
                self.lock_song(&path, !facts.locked);
            }
        }
        let pointed = ui.rect_contains_pointer(rect);
        if pointed && !facts.locked {
            padlock(ui.painter(), lock.left_center() + vec2(7.0, 0.0), LINE);
        }
        let dot = ui.interact(near(Column::Color), ui.scope_id().with(("color", row)), Sense::click());
        let at_dot = dot.rect.left_center() + vec2(8.0, 0.0);
        match tag {
            Some(tag) => {
                ui.painter().circle_filled(at_dot, 4.0, tag);
            }
            None if pointed => {
                ui.painter().circle_stroke(at_dot, 3.5, Stroke::new(1.2, if dot.hovered() { TEXT } else { DIM }));
            }
            None => {}
        }
        egui::Popup::menu(&dot).show(|ui| self.color_menu(ui, &path, facts.color));
        if response.double_clicked() && !(0.0..5.0).contains(&at) && !on_lock {
            self.load_anywhere(path.clone());
        }
        response.dnd_set_drag_payload(Dragged { path: path.clone(), order });
        carry(ui, &response, &title);

        if self.can_reorder() {
            if response.dnd_hover_payload::<Dragged>().is_some() {
                ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(2.0, TEXT));
            }
            if let Some(dragged) = dropped::<Dragged>(&response) {
                self.edit_list(|list| list.shift(dragged.order, order));
            }
        }
        response.context_menu(|ui| self.song_menu(ui, &path, order));

        // Botones para cargarla, en la fila que se señala.
        if ui.rect_contains_pointer(rect) && !egui::DragAndDrop::has_any_payload(ui.ctx()) {
            let decks = self.visible_decks();
            let right = rect.right() - 8.0;
            let width = (decks.len() + 1) as f32 * 28.0;
            ui.painter().rect_filled(rect.with_min_x(right - width - 6.0), 0.0, if chosen { LINE } else { RAISED });
            let place = |i: usize| {
                let min = pos2(right - width + i as f32 * 28.0, rect.top() + 2.0);
                Rect::from_min_size(min, vec2(26.0, ROW - 4.0))
            };
            let on = self.is_previewed(&path);
            let help = trf!("Escuchar en los auriculares sin cargarla{}", self.key_of(super::keys::Action::PreviewSong));
            if button(&mut floating(ui, place(0)), place(0), "", on, POINT).on_hover_text(help).clicked() {
                self.library.selected = Some(row);
                self.preview(path.clone());
            }
            headphones(ui.painter(), place(0).center() - vec2(0.0, 2.0), if on { BACKGROUND } else { TEXT });
            for (i, deck) in decks.iter().enumerate() {
                let cell = place(i + 1);
                if button(&mut floating(ui, cell), cell, LETTER[*deck], false, DECK[*deck]).on_hover_text(tr("Cargar en este plato")).clicked() {
                    self.library.selected = Some(row);
                    self.load(*deck, path.clone());
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn song_cell(&mut self, ui: &mut egui::Ui, place: Rect, column: Option<Column>, path: &std::path::Path, order: usize, title: &str, facts: &Facts) {
        let painter = ui.painter().clone();
        let number = |text: String, ink| painter.text(place.left_center(), Align2::LEFT_CENTER, text, font(12.5), ink);
        match column {
            None => {
                let frame = Rect::from_center_size(place.center(), vec2(40.0, ROW - 2.0));
                if let Some(texture) = self.covers.get(path) {
                    // Se recorta la franja central para que no se deforme.
                    let [w, h] = texture.resolution().map(|v| v as f32);
                    let part = (w / h.max(1.0) * frame.height() / frame.width()).min(1.0) / 2.0;
                    let uv = Rect::from_min_max(pos2(0.0, 0.5 - part), pos2(1.0, 0.5 + part));
                    painter.image(texture.id(), frame, uv, egui::Color32::WHITE);
                } else {
                    painter.rect_filled(frame, 1.0, WELL);
                    note(&painter, frame.center(), LINE);
                }
            }
            Some(Column::Color) => {}
            Some(Column::Locked) => {
                // Candado, si se está escuchando, platos en los que está y si ya ha sonado hoy.
                if facts.locked {
                    padlock(&painter, pos2(place.left() + 5.0, place.center().y), DIM);
                }
                let mut x = place.left() + 15.0;
                if self.is_previewed(path) {
                    headphones(&painter, pos2(x + 7.0, place.center().y - 2.0), POINT);
                    x += 19.0;
                }
                for deck in self.visible_decks().iter().filter(|d| self.decks[**d].path.as_deref() == Some(path)) {
                    painter.text(pos2(x, place.center().y), Align2::LEFT_CENTER, LETTER[*deck], font(12.5), DECK[*deck]);
                    x += 11.0;
                }
                if self.library.played.contains(path) {
                    let at = pos2(place.right() - 8.0, place.center().y);
                    let tick = vec![at + vec2(-4.0, 0.0), at + vec2(-1.0, 3.0), at + vec2(4.5, -4.0)];
                    painter.add(Shape::line(tick, Stroke::new(1.6, GREEN)));
                }
            }
            Some(Column::Order) => {
                number((order + 1).to_string(), DIM);
            }
            Some(Column::Title) => {
                line(&painter, place, title, 13.5, TEXT);
            }
            Some(Column::Artist) => {
                line(&painter, place, &facts.artist, 13.0, TEXT);
            }
            Some(Column::Genre) => {
                line(&painter, place, &facts.genre, 12.5, DIM);
            }
            Some(Column::Bpm) if facts.bpm > 0.0 => {
                number(format!("{:.2}", facts.bpm), TEXT);
            }
            Some(Column::Bpm | Column::Key) if self.library.will_analyze(path, facts) => {
                number("…".into(), LINE);
            }
            Some(Column::Key) => {
                if let Some(key) = facts.key {
                    number(key.code(), key_color(key));
                }
            }
            Some(Column::Seconds) if facts.seconds > 0.0 => {
                let s = facts.seconds.round() as u32;
                number(format!("{}:{:02}", s / 60, s % 60), DIM);
            }
            Some(Column::Bpm | Column::Seconds) => {}
            Some(Column::Rating) => {
                for i in 0..5 {
                    let at = pos2(place.left() + (i as f32 + 0.5) * STAR, place.center().y);
                    star(&painter, at, if i < facts.rating { YELLOW } else { LINE });
                }
            }
            Some(Column::File) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                line(&painter, place, &name, 12.5, DIM);
            }
        }
    }

    /// Los colores con los que se puede marcar una canción.
    fn color_menu(&mut self, ui: &mut egui::Ui, path: &std::path::Path, now: u8) {
        for (i, (name, color)) in TAGS.iter().enumerate() {
            let chosen = now as usize == i + 1;
            let label = egui::RichText::new(format!("●  {}", tr(name))).color(*color);
            if ui.selectable_label(chosen, label).clicked() {
                self.library.paint(path, i as u8 + 1);
                ui.close();
            }
        }
        if now > 0 && ui.selectable_label(false, tr("Sin color")).clicked() {
            self.library.paint(path, 0);
            ui.close();
        }
    }

    /// Con candado, la rejilla que tenga la canción en un plato queda guardada tal cual.
    pub(super) fn lock_song(&mut self, path: &std::path::Path, on: bool) {
        self.library.lock(path, on);
        for deck in 0..self.decks.len() {
            if self.decks[deck].path.as_deref() == Some(path) {
                self.settle_grid(deck);
            }
        }
    }

    fn edit_list(&mut self, change: impl FnOnce(&mut crate::lists::List)) {
        if let Err(error) = self.library.edit_shown(change) {
            self.say(trf!("No se puede guardar la lista: {}.", error));
        }
    }

    fn song_menu(&mut self, ui: &mut egui::Ui, path: &std::path::Path, order: usize) {
        for deck in self.visible_decks() {
            if ui.button(trf!("Cargar en {}", LETTER[*deck])).clicked() {
                self.load(*deck, path.to_path_buf());
            }
        }
        if ui.button(tr("Escuchar en los auriculares")).clicked() {
            self.preview(path.to_path_buf());
        }
        ui.separator();
        ui.menu_button(tr("Añadir a una lista"), |ui| {
            for i in (0..self.library.lists.len()).filter(|i| !self.library.is_smart(*i)).collect::<Vec<_>>() {
                if ui.button(&self.library.lists[i].name).clicked() {
                    self.add_to_list(i, path);
                }
            }
            if ui.button(tr("Lista nueva")).clicked()
                && let Some(list) = self.new_list(None)
            {
                self.add_to_list(list, path);
            }
        });
        if self.shows_own_list() && ui.button(tr("Quitar de esta lista")).clicked() {
            self.edit_list(|list| {
                if order < list.tracks.len() {
                    list.tracks.remove(order);
                }
            });
        }
        ui.separator();
        if self.shop.progress(path).is_some() {
            if ui.button(tr("Dejar de separar sus stems")).clicked() {
                self.shop.cancel(path);
            }
        } else if ui.button(tr("Separar sus stems")).clicked() {
            self.shop.separate(path.to_path_buf(), None);
        }
        let facts = self.library.catalog.get(path).map(|f| (f.color, f.locked));
        if let Some((color, locked)) = facts {
            ui.menu_button(tr("Color"), |ui| self.color_menu(ui, path, color));
            let help = tr("Con candado, su BPM, su tono y su rejilla no cambian");
            if ui.button(if locked { tr("Quitar el candado") } else { tr("Poner el candado") }).on_hover_text(help).clicked() {
                self.lock_song(path, !locked);
            }
            if ui.add_enabled(!locked, egui::Button::new(tr("Volver a analizar"))).clicked() {
                self.library.analyze_again(path);
            }
        }
        if ui.button(tr("Ver el archivo")).clicked()
            && let Err(error) = reveal(path)
        {
            self.say(trf!("No se puede abrir la carpeta: {}.", error));
        }
    }
}

/// Abre la carpeta del archivo en el Explorador, con el archivo elegido.
fn reveal(path: &std::path::Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // El Explorador exige las comillas solo alrededor de la ruta.
        std::process::Command::new("explorer").raw_arg(format!("/select,\"{}\"", path.display())).spawn()?;
    }
    #[cfg(not(windows))]
    std::process::Command::new("xdg-open").arg(path.parent().unwrap_or(path)).spawn()?;
    Ok(())
}
