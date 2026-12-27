//! Dibujo de las formas de onda.

use eframe::egui::{
    Align2, Color32, CursorIcon, Mesh, Painter, Rect, Rgba, Sense, Shape, Stroke, Ui,
    epaint::Vertex, lerp, pos2,
};

use super::theme::*;
use crate::{
    grid::Grid,
    track::Track,
    waveform::{BIN, Column},
};

/// Graves cálidos, medios dorados y agudos casi blancos.
fn tint(c: Column) -> Rgba {
    const LOW: Color32 = Color32::from_rgb(0xD8, 0x4A, 0x32);
    const MID: Color32 = Color32::from_rgb(0xE5, 0xB2, 0x4F);
    const HIGH: Color32 = Color32::from_rgb(0xD9, 0xEC, 0xF2);
    // Los agudos llevan menos energía; se compensan para que se vean.
    let w = [c.low as f32, c.mid as f32 * 1.3, c.high as f32 * 2.2].map(|v| v * v + 0.01);
    let total: f32 = w.iter().sum();
    Rgba::from(LOW) * (w[0] / total) + Rgba::from(MID) * (w[1] / total) + Rgba::from(HIGH) * (w[2] / total)
}

fn bar(mesh: &mut Mesh, rect: Rect, x: [f32; 2], height: f32, color: Color32) {
    let half = (height * rect.height() / 2.0).max(0.5);
    let y = rect.center().y;
    let first = mesh.vertices.len() as u32;
    for (x, y) in [(x[0], y - half), (x[1], y - half), (x[1], y + half), (x[0], y + half)] {
        mesh.vertices.push(Vertex { pos: pos2(x, y), uv: eframe::egui::epaint::WHITE_UV, color });
    }
    mesh.add_triangle(first, first + 1, first + 2);
    mesh.add_triangle(first, first + 2, first + 3);
}

pub struct View {
    pub position: f64,
    pub cue: f64,
    pub tempo: f64,
}

/// Vista ampliada que se desplaza bajo un cabezal fijo. Está escalada por el
/// tempo: un segundo de escucha mide lo mismo en todos los platos.
/// Devuelve la nueva posición si se arrastra.
pub fn scrolling(
    ui: &mut Ui,
    rect: Rect,
    deck: usize,
    track: Option<&Track>,
    grid: Option<&Grid>,
    view: &View,
    seconds: f32,
) -> Option<f64> {
    let response = ui.allocate_rect(rect, Sense::drag());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, WELL);
    let mut target = None;
    if let Some(track) = track {
        let frames_per_px = seconds as f64 * track.sample_rate as f64 * view.tempo.max(0.05)
            / rect.width() as f64;
        let middle = rect.center().x;
        let x_of = |frame: f64| middle + ((frame - view.position) / frames_per_px) as f32;

        // Las columnas se agrupan en múltiplos fijos para que no parpadeen al moverse.
        let group = ((frames_per_px / BIN as f64).ceil() as usize).max(1);
        let span = (group * BIN) as f64;
        let half = rect.width() as f64 / 2.0 * frames_per_px;
        let first = ((view.position - half) / span).floor().max(0.0) as usize;
        let last = ((view.position + half) / span).ceil().max(0.0) as usize;
        let mut mesh = Mesh::default();
        for (i, columns) in
            track.waveform.detail.chunks(group).enumerate().take(last + 1).skip(first)
        {
            let c = columns.iter().fold(Column::default(), |a, b| a.max(*b));
            let x = [x_of(i as f64 * span), x_of((i + 1) as f64 * span)];
            bar(&mut mesh, rect, x, c.peak as f32 / 255.0 * 0.94, tint(c).into());
        }
        painter.add(Shape::mesh(mesh));
        if let Some(grid) = grid {
            beat_lines(&painter, rect, grid, view.position - half, view.position + half, x_of);
        }

        let cue = x_of(view.cue);
        if rect.x_range().contains(cue) {
            marker(&painter, rect, cue, DECK[deck]);
        }
        painter.vline(middle, rect.y_range(), Stroke::new(2.0, TEXT));
        if response.dragged() {
            target = Some(view.position - response.drag_delta().x as f64 * frames_per_px);
        }
        response.on_hover_cursor(CursorIcon::Grab);
    }
    painter.vline(rect.left() + 1.5, rect.y_range(), Stroke::new(3.0, DECK[deck]));
    painter.text(
        rect.left_top() + eframe::egui::vec2(9.0, 5.0),
        Align2::LEFT_TOP,
        LETTER[deck],
        font(14.0),
        DECK[deck],
    );
    target
}

/// Una línea por golpe, más marcada al empezar cada compás.
fn beat_lines(painter: &Painter, rect: Rect, grid: &Grid, from: f64, to: f64, x_of: impl Fn(f64) -> f32) {
    let (first, last) = (grid.beat_at(from).ceil(), grid.beat_at(to).floor());
    let gap = rect.width() as f64 / (last - first + 1.0).max(1.0);
    let mut beat = first;
    while beat <= last {
        let bar = beat.rem_euclid(4.0) == 0.0;
        // Muy de lejos, solo los compases.
        if bar || gap > 9.0 {
            let x = x_of(grid.frame_at(beat));
            let (alpha, size) = if bar { (0.75, 6.0) } else { (0.3, 3.5) };
            let color = TEXT.gamma_multiply(alpha);
            painter.vline(x, rect.y_range(), Stroke::new(1.0, color.gamma_multiply(0.55)));
            for (y, end) in [(rect.top(), rect.top() + size), (rect.bottom(), rect.bottom() - size)] {
                painter.line_segment([pos2(x, y), pos2(x, end)], Stroke::new(2.0, color));
            }
        }
        beat += 1.0;
    }
}

fn marker(painter: &Painter, rect: Rect, x: f32, color: Color32) {
    painter.vline(x, rect.y_range(), Stroke::new(1.5, color));
    painter.add(Shape::convex_polygon(
        vec![
            pos2(x - 5.0, rect.bottom()),
            pos2(x + 5.0, rect.bottom()),
            pos2(x, rect.bottom() - 7.0),
        ],
        color,
        Stroke::NONE,
    ));
}

/// Vista de la pista completa. Devuelve la posición elegida al pulsar o arrastrar.
pub fn overview(ui: &mut Ui, rect: Rect, deck: usize, track: &Track, view: &View) -> Option<f64> {
    let response = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 2.0, WELL);
    let total = track.samples.len() as f64;
    let played = (view.position / total) as f32;
    let columns = &track.waveform.overview;
    let mut mesh = Mesh::default();
    let count = (rect.width() as usize).clamp(1, columns.len());
    for i in 0..count {
        let range = i * columns.len() / count..((i + 1) * columns.len() / count);
        let c = columns[range].iter().fold(Column::default(), |a, b| a.max(*b));
        let at = |i: usize| lerp(rect.x_range(), i as f32 / count as f32);
        let dim = if (i as f32 / count as f32) < played { 0.3 } else { 1.0 };
        let color: Color32 = (tint(c) * dim).to_opaque().into();
        bar(&mut mesh, rect, [at(i), at(i + 1)], c.peak as f32 / 255.0 * 0.9, color);
    }
    painter.add(Shape::mesh(mesh));
    let x_of = |frame: f64| lerp(rect.x_range(), (frame / total) as f32);
    marker(&painter, rect, x_of(view.cue), DECK[deck]);
    painter.vline(x_of(view.position), rect.y_range(), Stroke::new(2.0, TEXT));

    let pointer = response.interact_pointer_pos()?;
    let choosing = response.dragged() || super::widgets::pressed(&response);
    choosing.then(|| {
        ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * total
    })
}
