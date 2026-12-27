//! Dibujo de las formas de onda.

use eframe::egui::{
    Align2, Color32, CursorIcon, Mesh, Painter, Rect, Rgba, Sense, Shape, Stroke, Ui,
    epaint::Vertex, lerp, pos2, vec2,
};

use super::theme::*;
use crate::{
    grid::Grid,
    notes::{Hotcue, SLOTS},
    track::Track,
    waveform::{BIN, Column, Waveform},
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

/// El color de una columna, con menos luz si no está sonando o ya ha sonado.
pub fn shade(c: Column, light: f32) -> Color32 {
    let [r, g, b, _] = (tint(c) * light).to_array();
    Rgba::from_rgb(r, g, b).into()
}

pub fn bar(mesh: &mut Mesh, rect: Rect, x: [f32; 2], height: f32, color: Color32) {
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
    pub tempo: f64,
    pub cue: f64,
    pub hotcues: [Option<Hotcue>; SLOTS],
    pub region: Option<[f64; 2]>,
    pub loop_in: Option<f64>,
    /// Por dónde iría la pista sin el bucle o la inversa.
    pub ghost: Option<f64>,
}

/// Bucle, puntos guardados, punto CUE y sombra, sobre cualquiera de las dos ondas.
fn marks(painter: &Painter, rect: Rect, deck: usize, view: &View, x_of: impl Fn(f64) -> f32) {
    if let Some([start, end]) = view.region {
        let area = Rect::from_min_max(pos2(x_of(start), rect.top()), pos2(x_of(end).max(x_of(start) + 2.0), rect.bottom()));
        painter.rect_filled(area.intersect(rect), 0.0, GREEN.gamma_multiply(0.22));
        for x in [area.left(), area.right()] {
            painter.vline(x, rect.y_range(), Stroke::new(1.5, GREEN));
        }
    }
    if let Some(frame) = view.loop_in {
        painter.vline(x_of(frame), rect.y_range(), Stroke::new(1.5, GREEN));
    }
    if let Some(frame) = view.ghost {
        painter.vline(x_of(frame), rect.y_range(), Stroke::new(2.0, TEXT.gamma_multiply(0.45)));
    }
    marker(painter, rect, x_of(view.cue), DECK[deck]);
    for (i, cue) in view.hotcues.iter().enumerate() {
        if let Some(cue) = cue {
            let color = if cue.end.is_some() { GREEN } else { POINT };
            let x = x_of(cue.frame);
            painter.vline(x, rect.y_range(), Stroke::new(1.0, color));
            let flag = Rect::from_min_size(pos2(x, rect.top()), vec2(11.0, 11.0));
            painter.rect_filled(flag, 1.0, color);
            painter.text(flag.center(), Align2::CENTER_CENTER, (i + 1).to_string(), font(9.5), BACKGROUND);
        }
    }
}

/// Una de las ondas que se dibujan una sobre otra, con su volumen.
pub type Lane<'a> = (&'a Waveform, f32);

/// Vista ampliada que se desplaza bajo un cabezal fijo. Está escalada por el
/// tempo: un segundo de escucha mide lo mismo en todos los platos. Con `lanes`, en vez
/// de la canción entera dibuja sus partes, una por fila.
/// Devuelve la nueva posición si se arrastra.
#[allow(clippy::too_many_arguments)]
pub fn scrolling(
    ui: &mut Ui,
    rect: Rect,
    deck: usize,
    track: Option<&Track>,
    lanes: &[Lane],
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
        let whole = [(&track.waveform, 1.0)];
        let lanes = if lanes.is_empty() { &whole } else { lanes };
        let height = rect.height() / lanes.len() as f32;
        let mut mesh = Mesh::default();
        for (row, (waveform, volume)) in lanes.iter().enumerate() {
            let min = pos2(rect.left(), rect.top() + row as f32 * height);
            let lane = Rect::from_min_size(min, vec2(rect.width(), height));
            // Lo que no suena se queda en una sombra, para ver qué se está quitando.
            let (scale, light) = if *volume > 0.0 { (volume.sqrt(), 1.0) } else { (1.0, 0.16) };
            for (i, columns) in waveform.detail.chunks(group).enumerate().take(last + 1).skip(first) {
                let c = columns.iter().fold(Column::default(), |a, b| a.max(*b));
                let x = [x_of(i as f64 * span), x_of((i + 1) as f64 * span)];
                bar(&mut mesh, lane, x, c.peak as f32 / 255.0 * 0.94 * scale, shade(c, light));
            }
            if row > 0 {
                painter.hline(rect.x_range(), min.y, Stroke::new(1.0, LINE));
            }
        }
        painter.add(Shape::mesh(mesh));
        if let Some(grid) = grid {
            beat_lines(&painter, rect, grid, view.position - half, view.position + half, x_of);
        }

        marks(&painter, rect, deck, view, x_of);
        painter.vline(middle, rect.y_range(), Stroke::new(2.0, TEXT));
        if response.dragged() {
            target = Some(view.position - response.drag_delta().x as f64 * frames_per_px);
        }
        response.on_hover_cursor(CursorIcon::Grab);
    }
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
        bar(&mut mesh, rect, [at(i), at(i + 1)], c.peak as f32 / 255.0 * 0.9, shade(c, dim));
    }
    painter.add(Shape::mesh(mesh));
    let x_of = |frame: f64| lerp(rect.x_range(), (frame / total) as f32);
    marks(&painter, rect, deck, view, x_of);
    painter.vline(x_of(view.position), rect.y_range(), Stroke::new(2.0, TEXT));

    let pointer = response.interact_pointer_pos()?;
    let choosing = response.dragged() || super::widgets::pressed(&response);
    choosing.then(|| {
        ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0) as f64 * total
    })
}
