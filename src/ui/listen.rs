//! Escucha previa: el reproductor que aparece debajo del árbol de la biblioteca.

use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering::Relaxed},
};

use eframe::egui::{self, Align2, Mesh, Rect, Sense, Shape, Stroke, lerp, pos2, vec2};

use super::{App, theme::*, wave, widgets::*};
use crate::language::tr;
use crate::{engine::Command, preview::Sound};

pub(super) const HEIGHT: f32 = 50.0;

/// La canción que se escucha.
pub(super) struct Listening {
    pub path: PathBuf,
    title: String,
    sound: Arc<Sound>,
}

impl App {
    /// Los auriculares tienen por dónde sonar aparte de la mezcla.
    pub(super) fn has_phones(&self) -> bool {
        let needed = if self.external() { usize::MAX } else if self.settings.split_output { 2 } else { 4 };
        self.audio.has_phones() || self.audio.opened.as_ref().is_some_and(|o| o.channels >= needed)
    }

    pub(super) fn previewing(&self) -> bool {
        self.preview.is_some() && self.remote.shared.preview.1.load(Relaxed)
    }

    fn mixing(&self) -> bool {
        (0..self.decks.len()).any(|d| self.playing(d)) || self.drums.iter().any(|d| d.on)
    }

    /// Escucha una canción sin cargarla. Con la que ya se está escuchando, para o sigue.
    pub(super) fn preview(&mut self, path: PathBuf) {
        let on = !(self.previewing() && self.preview.as_ref().is_some_and(|p| p.path == path));
        if on && !self.has_phones() && self.mixing() {
            self.say(tr("Para escuchar mientras mezclas, elige tus auriculares en Sonido, arriba a la izquierda."));
            return;
        }
        if self.preview.as_ref().is_some_and(|p| p.path == path) {
            self.send(Command::PreviewPlay(on));
            return;
        }
        let sound = Sound::open(path.clone(), self.library.waker());
        self.send(Command::Preview(Some(sound.clone())));
        self.preview = Some(Listening { title: self.library.title(&path), path, sound });
    }

    fn close_preview(&mut self) {
        self.preview = None;
        self.send(Command::Preview(None));
    }

    pub(super) fn skip_preview(&mut self, seconds: f64) {
        let Some(preview) = &self.preview else { return };
        let rate = preview.sound.sample_rate() as f64;
        let last = (preview.sound.len() as f64 - rate).max(0.0);
        let frame = (self.remote.shared.preview.0.get() + seconds * rate).clamp(0.0, last);
        self.send(Command::PreviewSeek(frame));
    }

    /// Si no se puede leer la canción, o si sin auriculares empieza la mezcla, se deja de escuchar.
    pub(super) fn check_preview(&mut self) {
        let Some(preview) = &self.preview else { return };
        if let Some(error) = preview.sound.error() {
            let text = format!("{}: {error}.", preview.title);
            self.close_preview();
            self.say(text);
        } else if self.previewing() && !self.has_phones() && self.mixing() {
            self.send(Command::PreviewPlay(false));
        }
    }

    pub(super) fn is_previewed(&self, path: &Path) -> bool {
        self.preview.as_ref().is_some_and(|p| p.path == path) && self.previewing()
    }

    pub(super) fn preview_player(&mut self, ui: &mut egui::Ui, rect: Rect) {
        let Some(Listening { path, title, sound }) = &self.preview else { return };
        let (path, title, sound) = (path.clone(), title.clone(), sound.clone());
        let on = self.previewing();
        ui.painter().rect_filled(rect, 2.0, BAR);
        let area = rect.shrink2(vec2(5.0, 4.0));
        let (head, stripe) = area.split_top_bottom_at_y(area.top() + 15.0);

        let close = head.with_min_x(head.right() - 15.0);
        let shut = ui.allocate_rect(close.expand2(vec2(3.0, 3.0)), Sense::click()).on_hover_text(tr("Quitar"));
        let ink = Stroke::new(1.5, if shut.hovered() { TEXT } else { DIM });
        for d in [vec2(3.5, 3.5), vec2(3.5, -3.5)] {
            ui.painter().line_segment([close.center() - d, close.center() + d], ink);
        }
        let rate = sound.sample_rate().max(1) as f64;
        let position = self.remote.shared.preview.0.get();
        let clock = |frames: f64| {
            let s = (frames / rate) as u32;
            format!("{}:{:02}", s / 60, s % 60)
        };
        let time = pos2(close.left() - 6.0, head.center().y);
        let text = format!("{} / {}", clock(position), clock(sound.len() as f64));
        let used = ui.painter().text(time, Align2::RIGHT_CENTER, text, digits(10.5), DIM);
        headphones(ui.painter(), head.left_center() + vec2(9.0, -1.0), if on { POINT } else { DIM });
        line(ui.painter(), head.with_min_x(head.left() + 22.0).with_max_x(used.left() - 6.0), &title, 12.0, TEXT);

        let stripe = stripe.with_min_y(stripe.top() + 3.0);
        let play = stripe.with_max_x(stripe.left() + 26.0);
        let help = trf!("Escuchar o parar{}", self.key_of(super::keys::Action::PreviewSong));
        if pressed(&button(ui, play, "", on, POINT).on_hover_text(help)) {
            self.preview(path);
        }
        play_icon(ui.painter(), play.center(), 10.0, on, if on { BACKGROUND } else { TEXT });

        // La canción entera. Lo que falta por leer va apareciendo.
        let whole = stripe.with_min_x(play.right() + 4.0);
        let response = ui.allocate_rect(whole, Sense::click_and_drag());
        ui.painter().rect_filled(whole, 2.0, WELL);
        let mut mesh = Mesh::default();
        let count = whole.width() as usize;
        let played = position / sound.len().max(1) as f64;
        for i in 0..count {
            let at = |i: usize| i as f32 / count as f32;
            let Some(column) = sound.columns(at(i), at(i + 1)) else { continue };
            let dim = if (at(i) as f64) < played { 0.35 } else { 1.0 };
            let x = [at(i), at(i + 1)].map(|v| lerp(whole.x_range(), v));
            wave::bar(&mut mesh, whole, x, column.peak as f32 / 255.0 * 0.92, wave::shade(self.settings.look, column, dim));
        }
        ui.painter().add(Shape::mesh(mesh));
        ui.painter().vline(lerp(whole.x_range(), played as f32), whole.y_range(), Stroke::new(1.5, TEXT));
        if let Some(pointer) = response.interact_pointer_pos()
            && (response.dragged() || pressed(&response))
        {
            let at = ((pointer.x - whole.left()) / whole.width()).clamp(0.0, 0.999) as f64;
            self.send(Command::PreviewSeek(at * sound.len() as f64));
        }
        if shut.clicked() {
            self.close_preview();
        }
    }
}
