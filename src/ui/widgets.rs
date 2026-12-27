//! Mandos propios: giratorios, deslizadores, botones y medidores.

use std::f32::consts::PI;

use eframe::egui::{
    Align2, Color32, CursorIcon, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind,
    Ui, epaint::PathStroke, pos2, vec2,
};

use super::theme::*;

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
pub fn knob(ui: &mut Ui, rect: Rect, v: &mut f32, rest: f32, label: &str, color: Color32) -> bool {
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
    let label_height = 13.0;
    let radius = (rect.width().min(rect.height() - label_height) / 2.0 - 2.0).min(22.0);
    let center = pos2(rect.center().x, rect.top() + radius + 2.0);
    const SWEEP: f32 = PI * 0.75;
    let angle = |v: f32| (v * 2.0 - 1.0) * SWEEP;
    arc(painter, center, radius, -SWEEP, SWEEP, Stroke::new(2.5, LINE));
    if (*v - rest).abs() > 0.004 {
        arc(painter, center, radius, angle(rest), angle(*v), Stroke::new(2.5, color));
    }
    let hot = response.hovered() || response.dragged();
    painter.circle_filled(center, radius - 4.0, if hot { LINE } else { RAISED });
    let dir = vec2(angle(*v).sin(), -angle(*v).cos());
    painter.line_segment(
        [center + dir * (radius * 0.25), center + dir * (radius - 5.0)],
        Stroke::new(2.0, TEXT),
    );
    painter.text(
        pos2(center.x, rect.bottom()),
        Align2::CENTER_BOTTOM,
        label,
        font(10.5),
        DIM,
    );
    response.on_hover_cursor(CursorIcon::ResizeVertical);
    *v != before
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
    response.is_pointer_button_down_on() && response.ctx.input(|i| i.pointer.primary_pressed())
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

/// Medidor vertical. `level` es el pico lineal; la escala va de -48 a 0 dB.
pub fn meter(painter: &Painter, rect: Rect, level: f32) {
    painter.rect_filled(rect, 1.0, WELL);
    let position = |db: f32| ((db + 48.0) / 48.0).clamp(0.0, 1.0);
    let top = position(20.0 * level.max(1e-6).log10());
    let steps = [(f32::MIN, -12.0, GREEN), (-12.0, -3.0, YELLOW), (-3.0, 0.0, ACCENT)];
    for (from, to, color) in steps {
        let (from, to) = (position(from.max(-48.0)), position(to).min(top));
        if to > from {
            let y = |v: f32| rect.bottom() - v * rect.height();
            let bar = Rect::from_min_max(pos2(rect.left(), y(to)), pos2(rect.right(), y(from)));
            painter.rect_filled(bar, 0.0, color);
        }
    }
}

/// Texto en una línea, recortado al ancho disponible.
pub fn line(painter: &Painter, rect: Rect, text: &str, size: f32, color: Color32) {
    let mut job =
        eframe::egui::text::LayoutJob::simple_singleline(text.to_owned(), font(size), color);
    job.wrap = eframe::egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let y = rect.center().y - galley.size().y / 2.0;
    painter.galley(pos2(rect.left(), y), galley, color);
}
