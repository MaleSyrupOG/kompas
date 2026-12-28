//! Caja de ritmos dentro de una unidad: sonido, patrón de 16 pasos y sus mandos.

use std::sync::atomic::Ordering::Relaxed;

use eframe::egui::{self, ComboBox, CursorIcon, Rect, Sense, pos2, vec2};

use super::{App, fx::Columns, inside, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    drums::{DrumControls, PATTERNS, STEPS, pattern, usual},
    engine::Command,
    fx::Mode,
    kits::{self, KITS, Role, SOUNDS},
};

/// Lo que se recuerda de cada sonido al cambiar a otro.
#[derive(Clone, Copy)]
struct Sound {
    pattern: usize,
    /// Pasos encendidos. Pueden no ser los del patrón, si se han retocado.
    steps: u16,
    knob: f32,
}

impl Sound {
    fn new(role: Role, index: usize) -> Self {
        Self { pattern: index, steps: pattern(role, index), knob: index as f32 / (PATTERNS - 1) as f32 }
    }
}

pub(super) struct DrumBox {
    pub on: bool,
    kit: usize,
    role: Role,
    sounds: [Sound; SOUNDS],
    volume: f32,
    /// De 0 a 1; a la mitad no cambia el tono.
    pitch: f32,
    decay: f32,
    duck: bool,
    /// Lo que se pinta al arrastrar por los pasos.
    paint: bool,
}

impl DrumBox {
    pub fn new(kit: usize) -> Self {
        Self {
            on: false,
            kit,
            role: Role::Kick,
            sounds: Role::ALL.map(|role| Sound::new(role, usual(role))),
            volume: 0.5,
            pitch: 0.5,
            decay: 1.0,
            duck: false,
            paint: true,
        }
    }

    fn controls(&self) -> DrumControls {
        DrumControls {
            on: self.on,
            kit: kits::kit(self.kit),
            role: self.role,
            steps: self.sounds[self.role as usize].steps,
            volume: self.volume,
            pitch: ((self.pitch - 0.5) * 24.0).round(),
            decay: self.decay,
            duck: self.duck,
        }
    }

    fn turn(&mut self, by: isize) {
        self.role = Role::ALL[(self.role as isize + by).rem_euclid(SOUNDS as isize) as usize];
    }
}

impl App {
    fn send_drums(&mut self, unit: usize) {
        let controls = self.drums[unit].controls();
        self.send(Command::Drums { unit, controls });
    }

    pub(super) fn toggle_drums(&mut self, unit: usize) {
        self.drums[unit].on ^= true;
        // Sin ningún plato asignado no se oiría: se asigna el que se está usando.
        let assigned = self.visible_decks().iter().any(|d| self.decks[*d].fx[unit]);
        if self.drums[unit].on && !assigned {
            self.toggle_fx(self.focus, unit);
            self.say(trf!("La batería suena con el plato {}. Se cambia con el {} de FX.", LETTER[self.focus], unit + 1));
        }
        self.send_drums(unit);
    }

    /// Teclas de la unidad cuando es una caja de ritmos: PLAY, NEXT y DUCK.
    pub(super) fn drum_key(&mut self, unit: usize, slot: usize) {
        match slot {
            0 => self.toggle_drums(unit),
            1 => {
                self.drums[unit].turn(1);
                self.send_drums(unit);
            }
            _ => {
                self.drums[unit].duck ^= true;
                self.send_drums(unit);
            }
        }
    }

    pub(super) fn choose_mode(&mut self, unit: usize, mode: Mode) {
        self.units[unit].mode = mode;
        if mode != Mode::Drums && self.drums[unit].on {
            self.drums[unit].on = false;
            self.send_drums(unit);
        }
        self.send_unit(unit);
    }

    pub(super) fn drum_unit(&mut self, ui: &mut egui::Ui, unit: usize, columns: &Columns) {
        let color = UNIT[unit];
        let mut changed = false;
        let drums = &mut self.drums[unit];

        let cell = columns.lead();
        changed |= columns.knob(ui, cell, &mut drums.volume, 0.5, 0.0, "VOL").0;
        let play = columns.button(cell);
        let start = pressed(&button(ui, play, "", drums.on, color).on_hover_text(tr("Poner o parar la batería, a tiempo con la mezcla")));
        play_icon(ui.painter(), play.center(), 8.0, drums.on, if drums.on { BACKGROUND } else { TEXT });

        let menus = columns.menus();
        let mut kit = drums.kit;
        inside(ui, menus.with_max_y(menus.top() + 17.0), &format!("kit {unit}"), |ui| {
            ui.spacing_mut().interact_size.y = 17.0;
            ui.spacing_mut().button_padding = vec2(6.0, 0.0);
            ui.style_mut().override_font_id = Some(font(12.0));
            ComboBox::from_id_salt("menu").width(menus.width()).selected_text(tr(kits::name(kit))).show_ui(ui, |ui| {
                ui.style_mut().override_font_id = Some(font(13.5));
                for option in 0..KITS {
                    ui.selectable_value(&mut kit, option, tr(kits::name(option)));
                }
            });
        });
        let new_kit = kit != drums.kit;
        drums.kit = kit;
        changed |= new_kit;

        // Dos filas de ocho pasos. Arrastrar pinta varios seguidos.
        let grid = Rect::from_min_max(menus.min + vec2(0.0, 22.0), pos2(menus.right(), columns.area.bottom() + 1.0));
        let size = vec2(grid.width() / 8.0, grid.height() / 2.0);
        let response = ui.allocate_rect(grid, Sense::click_and_drag());
        let sound = &mut drums.sounds[drums.role as usize];
        if (pressed(&response) || response.is_pointer_button_down_on())
            && let Some(at) = response.interact_pointer_pos().filter(|at| grid.contains(*at))
        {
            let at = at - grid.min;
            let (column, row) = ((at.x / size.x) as usize, (at.y / size.y) as usize);
            let bit = 1 << (column.min(7) + 8 * row.min(1));
            if pressed(&response) {
                drums.paint = sound.steps & bit == 0;
            }
            let steps = if drums.paint { sound.steps | bit } else { sound.steps & !bit };
            changed |= steps != sound.steps;
            sound.steps = steps;
        }
        let now = self.remote.shared.steps[unit].load(Relaxed);
        for step in 0..STEPS {
            let min = grid.min + vec2((step % 8) as f32 * size.x, (step / 8) as f32 * size.y);
            let pad = Rect::from_min_size(min, size).shrink(1.0);
            let ink = match (sound.steps >> step & 1 == 1, step == now) {
                (true, true) => TEXT,
                (true, false) => color,
                (false, true) => TEXT.gamma_multiply(0.45),
                // El primer paso de cada golpe se distingue un poco.
                (false, false) => color.gamma_multiply(if step % 4 == 0 { 0.3 } else { 0.17 }),
            };
            ui.painter().rect_filled(pad, 1.0, ink);
        }
        response.on_hover_cursor(CursorIcon::PointingHand);

        // Sonido y patrón, tono y duración.
        let role = drums.role;
        let edited = sound.steps != pattern(role, sound.pattern);
        let label = format!("{} P{}{}", role.name(), sound.pattern + 1, if edited { "*" } else { "" });
        let cell = columns.slot(0);
        let rest = usual(role) as f32 / (PATTERNS - 1) as f32;
        let (moved, response) = columns.knob(ui, cell, &mut sound.knob, rest, 0.0, &label);
        let index = (sound.knob * (PATTERNS - 1) as f32).round() as usize;
        if response.double_clicked() || (moved && index != sound.pattern) {
            *sound = Sound { knob: sound.knob, ..Sound::new(role, index) };
            changed = true;
        }
        response.on_hover_text(tr("Patrón, de menos a más golpes. Doble clic: el habitual, sin tus retoques"));
        let before = button(ui, columns.button(cell), "PREV", false, color).on_hover_text(tr("Sonido anterior"));
        let after = button(ui, columns.button(columns.slot(1)), "NEXT", false, color).on_hover_text(tr("Sonido siguiente"));
        for (response, by) in [(before, -1), (after, 1)] {
            if pressed(&response) {
                drums.turn(by);
                changed = true;
            }
        }
        let semitones = ((drums.pitch - 0.5) * 24.0).round();
        let label = if semitones == 0.0 { "PITCH".to_string() } else { format!("{semitones:+}") };
        changed |= columns.knob(ui, columns.slot(1), &mut drums.pitch, 0.5, 0.5, &label).0;
        let cell = columns.slot(2);
        changed |= columns.knob(ui, cell, &mut drums.decay, 1.0, 0.0, "DECAY").0;
        let duck = button(ui, columns.button(cell), "DUCK", drums.duck, color)
            .on_hover_text(tr("Bajar el plato en cada golpe, para que la batería se oiga"));
        if pressed(&duck) {
            drums.duck ^= true;
            changed = true;
        }

        if new_kit {
            self.settings.kits[unit] = kit;
            self.settings.save();
        }
        if start {
            self.toggle_drums(unit);
        } else if changed {
            self.send_drums(unit);
        }
    }
}
