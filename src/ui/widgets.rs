//! Mandos propios: giratorios, deslizadores, botones y medidores.

use std::{f32::consts::PI, sync::Arc};

use eframe::egui::{
    Align2, Color32, CursorIcon, DragAndDrop, Id, Key, Mesh, Painter, Pos2, Rect, Response, Sense, Shape, Stroke,
    StrokeKind, TextEdit, Ui, epaint::PathStroke, pos2,
    text::{CCursor, CCursorRange},
    text_edit::TextEditState,
    vec2,
};

use super::theme::*;
use crate::settings::Favorite;

/// Con Mayúsculas pulsada los mandos se mueven cinco veces más despacio.
fn fine(ui: &Ui) -> f32 {
    if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 }
}

fn arc(painter: &Painter, center: Pos2, radius: f32, from: f32, to: f32, stroke: Stroke) {
    let steps = ((to - from).abs() * 8.0).ceil().max(1.0) as usize;
    let points = (0..=steps)
        .map(|i| {
            let a = from + (to - from) * i as f32 / steps as f32;
            center + vec2(a.sin(), -a.cos()) * radius
        })
        .collect();
    painter.add(Shape::line(points, PathStroke::from(stroke)));
}

/// Mando giratorio de 0 a 1. Doble clic lo devuelve a `rest`.
pub fn knob(ui: &mut Ui, rect: Rect, v: &mut f32, rest: f32, color: Color32) -> (bool, Response) {
    knob_from(ui, rect, v, rest, rest, color)
}

/// Como [`knob`], con el arco de color desde `from`.
pub fn knob_from(ui: &mut Ui, rect: Rect, v: &mut f32, rest: f32, from: f32, color: Color32) -> (bool, Response) {
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let before = *v;
    if response.dragged() {
        let d = response.drag_delta();
        *v = (*v + (d.x - d.y) * fine(ui) / 160.0).clamp(0.0, 1.0);
    }
    if response.double_clicked() {
        *v = rest;
    }
    let painter = ui.painter();
    let radius = rect.width().min(rect.height()) / 2.0 - 2.0;
    let center = rect.center();
    const SWEEP: f32 = PI * 0.75;
    let angle = |v: f32| (v * 2.0 - 1.0) * SWEEP;
    arc(painter, center, radius, -SWEEP, SWEEP, Stroke::new(2.5, LINE));
    if (*v - from).abs() > 0.004 {
        arc(painter, center, radius, angle(from), angle(*v), Stroke::new(2.5, color));
    }
    let hot = response.hovered() || response.dragged();
    painter.circle_filled(center, radius - 3.5, if hot { LINE } else { RAISED });
    let dir = vec2(angle(*v).sin(), -angle(*v).cos());
    painter.line_segment(
        [center + dir * (radius * 0.2), center + dir * (radius - 5.0)],
        Stroke::new(2.0, TEXT),
    );
    (*v != before, response.on_hover_cursor(CursorIcon::ResizeVertical))
}

/// Mando pequeño para sitios estrechos: solo el arco y la aguja.
pub fn tiny_knob(ui: &mut Ui, rect: Rect, v: &mut f32, rest: f32, from: f32, color: Color32) -> Response {
    let mut response = ui.allocate_rect(rect, Sense::click_and_drag());
    let before = *v;
    if response.dragged() {
        let d = response.drag_delta();
        *v = (*v + (d.x - d.y) * fine(ui) / 120.0).clamp(0.0, 1.0);
    }
    if response.double_clicked() {
        *v = rest;
    }
    let painter = ui.painter();
    let radius = rect.width().min(rect.height()) / 2.0 - 1.5;
    let center = rect.center();
    const SWEEP: f32 = PI * 0.75;
    let angle = |v: f32| (v * 2.0 - 1.0) * SWEEP;
    let hot = response.hovered() || response.dragged();
    arc(painter, center, radius, -SWEEP, SWEEP, Stroke::new(2.0, if hot { DIM } else { WELL }));
    if (*v - from).abs() > 0.004 {
        arc(painter, center, radius, angle(from), angle(*v), Stroke::new(2.0, color));
    }
    let dir = vec2(angle(*v).sin(), -angle(*v).cos());
    painter.line_segment([center + dir * (radius * 0.35), center + dir * radius], Stroke::new(1.6, TEXT));
    if *v != before {
        response.mark_changed();
    }
    response.on_hover_cursor(CursorIcon::ResizeVertical)
}

/// Mando con su nombre y su luz. Pulsar el nombre o la luz cambia `lit`.
pub struct Lit<'a> {
    pub label: &'a str,
    pub help: &'a str,
    pub lit: bool,
    pub color: Color32,
}

/// Devuelve si se ha movido el mando y si se ha pulsado la luz.
pub fn lit_knob(ui: &mut Ui, rect: Rect, v: &mut f32, light: Lit) -> (bool, bool) {
    // Sin altura para poner el nombre debajo, va al lado.
    let beside = rect.height() < 32.0;
    let (dial, name) = if beside {
        rect.split_left_right_at_x(rect.left() + 22.0)
    } else {
        rect.split_top_bottom_at_y(rect.bottom() - 14.0)
    };
    let ring = if light.lit { light.color } else { DIM };
    let (moved, _) = knob(ui, if beside { dial.expand(1.0) } else { dial }, v, 0.5, ring);
    let toggle = ui.allocate_rect(name, Sense::click());
    let hot = toggle.hovered();
    let (at, align, size) = if beside {
        (name.left_center() + vec2(1.0, 0.0), Align2::LEFT_CENTER, 9.5)
    } else {
        (name.center() - vec2(4.0, 0.0), Align2::CENTER_CENTER, 10.5)
    };
    let bulb = if beside { name.right_center() - vec2(5.0, 0.0) } else { beside_name(name) };
    lamp(ui.painter(), bulb, light.lit, hot, light.color);
    ui.painter().text(at, align, light.label, font(size), if hot { TEXT } else { DIM });
    (moved, toggle.on_hover_text(light.help).clicked())
}

/// Sitio de la luz, a la derecha del nombre de un mando.
fn beside_name(name: Rect) -> Pos2 {
    name.center() + vec2(20.0, 0.0)
}

fn lamp(painter: &Painter, at: Pos2, lit: bool, hot: bool, color: Color32) {
    painter.circle_filled(at, 3.5, if lit { color } else if hot { DIM } else { LINE });
}

/// Como [`lit_knob`], pero el nombre abre un menú y solo la luz cambia `lit`.
/// Devuelve si se ha movido el mando, si se ha pulsado la luz y el botón del menú.
pub fn menu_knob(ui: &mut Ui, rect: Rect, v: &mut f32, light: Lit) -> (bool, bool, Response) {
    let (dial, name) = rect.split_top_bottom_at_y(rect.bottom() - 14.0);
    let (moved, _) = knob(ui, dial, v, 0.5, if light.lit { light.color } else { DIM });
    let label = Rect::from_center_size(pos2(name.center().x - 4.0, name.center().y), vec2(38.0, 14.0));
    let menu = button(ui, label, light.label, false, TEXT);
    let toggle = ui.allocate_rect(name.with_min_x(label.right()).expand2(vec2(2.0, 1.0)), Sense::click());
    lamp(ui.painter(), beside_name(name), light.lit, toggle.hovered(), light.color);
    (moved, toggle.on_hover_text(light.help).clicked(), menu)
}

#[derive(Clone, Copy, PartialEq)]
pub enum Axis {
    Vertical,
    Horizontal,
}

/// Deslizador de 0 a 1. En vertical, 1 está arriba. `rest` marca el punto de
/// reposo al que vuelve con doble clic.
pub fn fader(
    ui: &mut Ui,
    rect: Rect,
    axis: Axis,
    v: &mut f32,
    rest: Option<f32>,
    color: Color32,
) -> bool {
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let before = *v;
    let vertical = axis == Axis::Vertical;
    let thumb = if vertical { vec2(rect.width(), 14.0) } else { vec2(14.0, rect.height()) };
    let travel = if vertical { rect.height() - thumb.y } else { rect.width() - thumb.x };
    if response.dragged() {
        let d = response.drag_delta();
        let d = if vertical { -d.y } else { d.x };
        *v = (*v + d * fine(ui) / travel).clamp(0.0, 1.0);
    }
    if let Some(rest) = rest
        && response.double_clicked()
    {
        *v = rest;
    }
    let at = |v: f32| {
        if vertical {
            pos2(rect.center().x, rect.bottom() - thumb.y / 2.0 - v * travel)
        } else {
            pos2(rect.left() + thumb.x / 2.0 + v * travel, rect.center().y)
        }
    };
    let painter = ui.painter();
    let slot = if vertical {
        Rect::from_center_size(rect.center(), vec2(4.0, travel))
    } else {
        Rect::from_center_size(rect.center(), vec2(travel, 4.0))
    };
    painter.rect_filled(slot, 2.0, WELL);
    for i in 0..=10 {
        let p = at(i as f32 / 10.0);
        let long = i % 5 == 0;
        let half = if long { 0.42 } else { 0.28 };
        let stroke = Stroke::new(1.0, if long { DIM.gamma_multiply(0.7) } else { LINE });
        for side in [-1.0, 1.0] {
            let span = if vertical {
                [p + vec2(side * 5.0, 0.0), p + vec2(side * rect.width() * half, 0.0)]
            } else {
                [p + vec2(0.0, side * 5.0), p + vec2(0.0, side * rect.height() * half)]
            };
            painter.line_segment(span, stroke);
        }
    }
    let hot = response.hovered() || response.dragged();
    let cap = Rect::from_center_size(at(*v), thumb).shrink(1.0);
    painter.rect(cap, 3.0, if hot { LINE } else { RAISED }, Stroke::new(1.0, WELL), StrokeKind::Outside);
    let c = cap.center();
    let mark = if vertical {
        [pos2(cap.left() + 3.0, c.y), pos2(cap.right() - 3.0, c.y)]
    } else {
        [pos2(c.x, cap.top() + 3.0), pos2(c.x, cap.bottom() - 3.0)]
    };
    painter.line_segment(mark, Stroke::new(2.0, color));
    response.on_hover_cursor(if vertical {
        CursorIcon::ResizeVertical
    } else {
        CursorIcon::ResizeHorizontal
    });
    *v != before
}

/// Botón plano. Encendido se rellena con su color.
pub fn button(ui: &mut Ui, rect: Rect, label: &str, on: bool, color: Color32) -> Response {
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let pressed = response.is_pointer_button_down_on();
    let fill = match (on, pressed || response.hovered()) {
        (true, _) => color,
        (false, true) => LINE,
        (false, false) => RAISED,
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    let ink = if on { BACKGROUND } else { TEXT };
    let size = (rect.height() * 0.5).clamp(10.0, 14.0);
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font(size), ink);
    response
}

/// Botón de solo texto, para la barra de transporte. Encendido se rellena.
pub fn plain(ui: &mut Ui, rect: Rect, label: &str, on: bool, color: Color32) -> Response {
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    if on || response.hovered() {
        ui.painter().rect_filled(rect, 2.0, if on { color } else { LINE });
    }
    let ink = if on { BACKGROUND } else { TEXT };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, font(12.5), ink);
    response
}

/// Botón con una flecha.
pub fn arrow_button(ui: &mut Ui, rect: Rect, direction: f32, on: bool, color: Color32) -> Response {
    let response = button(ui, rect, "", on, color);
    arrow(ui.painter(), rect.center(), direction, if on { BACKGROUND } else { TEXT });
    response
}

pub fn headphones(painter: &Painter, center: Pos2, color: Color32) {
    headphones_sized(painter, center, 1.0, color);
}

pub fn headphones_sized(painter: &Painter, center: Pos2, size: f32, color: Color32) {
    arc(painter, center + vec2(0.0, 2.0) * size, 7.5 * size, -PI * 0.5, PI * 0.5, Stroke::new(1.8 * size, color));
    for side in [-1.0, 1.0] {
        let cup = Rect::from_center_size(center + vec2(side * 6.5, 5.0) * size, vec2(4.0, 7.0) * size);
        painter.rect_filled(cup, 1.5, color);
    }
}

pub fn note(painter: &Painter, center: Pos2, color: Color32) {
    painter.circle_filled(center + vec2(-2.0, 4.0), 2.8, color);
    let stem = [center + vec2(0.4, 4.0), center + vec2(0.4, -5.0), center + vec2(4.5, -2.5)];
    painter.add(Shape::line(stem.to_vec(), PathStroke::new(1.6, color)));
}

/// Dibujo de cada cosa de la biblioteca.
#[derive(Clone, Copy)]
pub enum Glyph {
    Music,
    Folder,
    List,
    /// Lista inteligente.
    Smart,
    Recordings,
    Disc,
    History,
    Remixes,
}

impl Glyph {
    pub fn of(favorite: &Favorite) -> Self {
        match favorite {
            Favorite::Music => Self::Music,
            Favorite::Folder(_) => Self::Folder,
            Favorite::List(_) => Self::List,
            Favorite::Recordings => Self::Recordings,
            Favorite::History => Self::History,
        }
    }
}

pub fn glyph(painter: &Painter, center: Pos2, glyph: Glyph, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let open = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| center + vec2(*x, *y)).collect();
        painter.add(Shape::line(points, PathStroke::from(stroke)));
    };
    match glyph {
        Glyph::Music => note(painter, center + vec2(-0.5, 0.0), color),
        Glyph::Folder => open(&[(-6.0, 4.5), (-6.0, -4.5), (-1.5, -4.5), (0.0, -2.5), (6.0, -2.5), (6.0, 4.5), (-6.0, 4.5)]),
        Glyph::List => {
            for (y, to) in [(-4.0, 6.0), (0.0, 1.0), (4.0, 1.0)] {
                open(&[(-6.0, y), (to, y)]);
            }
            painter.circle_filled(center + vec2(3.6, 4.0), 1.8, color);
            open(&[(5.2, 4.0), (5.2, -0.5)]);
        }
        Glyph::Smart => {
            for (y, to) in [(-4.0, 6.0), (0.0, 0.0), (4.0, -1.0)] {
                open(&[(-6.0, y), (to, y)]);
            }
            // Un rayo.
            open(&[(5.0, -1.5), (2.2, 2.0), (5.8, 2.0), (3.0, 5.5)]);
        }
        Glyph::Recordings => {
            painter.circle_stroke(center, 5.5, stroke);
            painter.circle_filled(center, 2.6, color);
        }
        Glyph::Disc => {
            painter.circle_stroke(center, 5.8, stroke);
            painter.circle_stroke(center, 1.8, stroke);
        }
        Glyph::Remixes => {
            for (x, y) in [(-3.2, -3.2), (3.2, -3.2), (-3.2, 3.2), (3.2, 3.2)] {
                painter.rect_filled(Rect::from_center_size(center + vec2(x, y), vec2(4.6, 4.6)), 1.0, color);
            }
        }
        Glyph::History => {
            painter.circle_stroke(center, 5.5, stroke);
            open(&[(0.0, -3.2), (0.0, 0.3), (2.6, 1.6)]);
        }
    }
}

pub fn padlock(painter: &Painter, center: Pos2, color: Color32) {
    painter.rect_filled(Rect::from_center_size(center + vec2(0.0, 2.0), vec2(8.0, 6.0)), 1.0, color);
    let arch: Vec<Pos2> = (0..=8)
        .map(|i| {
            let (sin, cos) = (i as f32 * PI / 8.0).sin_cos();
            center + vec2(2.6 * cos, -1.5 - 3.2 * sin)
        })
        .collect();
    painter.add(Shape::line(arch, PathStroke::new(1.3, color)));
}

pub fn star(painter: &Painter, center: Pos2, color: Color32) {
    let points: Vec<Pos2> = (0..10)
        .map(|i| {
            let (sin, cos) = (i as f32 * PI / 5.0).sin_cos();
            center + vec2(sin, -cos) * if i % 2 == 0 { 5.2 } else { 2.3 }
        })
        .collect();
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    points.iter().for_each(|p| mesh.colored_vertex(*p, color));
    (0..10).for_each(|i| mesh.add_triangle(0, i + 1, (i + 1) % 10 + 1));
    painter.add(Shape::mesh(mesh));
    // El borde suaviza los picos.
    painter.add(Shape::closed_line(points, PathStroke::new(0.7, color)));
}

/// Triángulo que apunta a la izquierda (`-1.0`) o a la derecha (`1.0`).
pub fn arrow(painter: &Painter, center: Pos2, direction: f32, color: Color32) {
    let (w, h) = (3.5 * direction, 4.5);
    let mut points = vec![center + vec2(-w, -h), center + vec2(w, 0.0), center + vec2(-w, h)];
    if direction < 0.0 {
        points.reverse();
    }
    painter.add(Shape::convex_polygon(points, color, Stroke::NONE));
}

/// Pulsado con el ratón: actúa al apretar, no al soltar, como un botón físico.
pub fn pressed(response: &Response) -> bool {
    // En un panel táctil, pulsar y soltar pueden llegar en el mismo fotograma.
    let on = response.is_pointer_button_down_on() || response.clicked();
    on && response.ctx.input(|i| i.pointer.primary_pressed())
}

/// Lo que se acaba de soltar encima, si es de esa clase.
pub fn dropped<T: Send + Sync + 'static>(response: &Response) -> Option<Arc<T>> {
    // egui se quedaría con lo arrastrado aunque fuera de otra clase.
    DragAndDrop::has_payload_of_type::<T>(&response.ctx).then(|| response.dnd_release_payload::<T>()).flatten()
}

pub fn play_icon(painter: &Painter, center: Pos2, size: f32, playing: bool, color: Color32) {
    let s = size / 2.0;
    if playing {
        for side in [-0.55, 0.55] {
            let bar = Rect::from_center_size(center + vec2(side * s, 0.0), vec2(s * 0.6, s * 1.8));
            painter.rect_filled(bar, 1.0, color);
        }
    } else {
        painter.add(Shape::convex_polygon(
            vec![
                center + vec2(-s * 0.7, -s),
                center + vec2(s, 0.0),
                center + vec2(-s * 0.7, s),
            ],
            color,
            Stroke::NONE,
        ));
    }
}

/// Medidor de luces. `level` es el pico lineal; la escala va de -42 a 0 dB. Se llena
/// hacia arriba o hacia la derecha.
pub fn meter(painter: &Painter, rect: Rect, axis: Axis, level: f32) {
    const PITCH: f32 = 4.0;
    let vertical = axis == Axis::Vertical;
    let length = if vertical { rect.height() } else { rect.width() };
    let count = (length / PITCH) as usize;
    let db = 20.0 * level.max(1e-6).log10();
    let lit = ((db + 42.0) / 42.0).clamp(0.0, 1.0) * count as f32;
    for i in 0..count {
        let top = i as f32 / count as f32 * 42.0 - 42.0;
        let color = match top {
            _ if i as f32 >= lit => RAISED,
            ..-9.0 => GREEN,
            ..-2.0 => YELLOW,
            _ => ACCENT,
        };
        let at = i as f32 * PITCH;
        let min = if vertical { pos2(rect.left(), rect.bottom() - at - PITCH + 1.0) } else { pos2(rect.left() + at, rect.top()) };
        let size = if vertical { vec2(rect.width(), PITCH - 1.0) } else { vec2(PITCH - 1.0, rect.height()) };
        painter.rect_filled(Rect::from_min_size(min, size), 0.5, color);
    }
}

/// Cuadro para cambiar un nombre, en `place` o donde toque. Al terminar devuelve el nombre
/// nuevo, o `Some(None)` si se cancela.
pub fn rename(ui: &mut Ui, id: Id, place: Option<Rect>, name: &mut String, fresh: &mut bool) -> Option<Option<String>> {
    let edit = TextEdit::singleline(name).id(id).desired_width(f32::INFINITY);
    let response = match place {
        Some(rect) => ui.put(rect, edit),
        None => ui.add(edit),
    };
    let fresh = std::mem::take(fresh);
    if fresh || response.double_clicked() {
        // Con todo elegido, lo que se escriba sustituye al nombre de antes. Quien abre el
        // cuadro con un doble clic da el segundo ya dentro.
        let mut state = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::default(), CCursor::new(name.chars().count()))));
        state.store(ui.ctx(), id);
    }
    if fresh {
        response.request_focus();
        return None;
    }
    let done = response.lost_focus() || !response.has_focus();
    done.then(|| Some(name.clone()).filter(|_| !ui.input(|i| i.key_pressed(Key::Escape))))
}

/// Texto en una línea, recortado al ancho disponible. Devuelve lo que ocupa.
pub fn line(painter: &Painter, rect: Rect, text: &str, size: f32, color: Color32) -> f32 {
    let mut job =
        eframe::egui::text::LayoutJob::simple_singleline(text.to_owned(), font(size), color);
    job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let size = galley.size();
    painter.galley(pos2(rect.left(), rect.center().y - size.y / 2.0), galley, color);
    size.x
}
