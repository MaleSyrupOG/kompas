//! Secuencias de remezcla: qué sonidos se lanzan y en qué golpe, para que se repitan solos.

use std::sync::atomic::{
    AtomicU8, AtomicU64, AtomicUsize,
    Ordering::{Acquire, Relaxed, Release},
};

use crate::{
    engine::AtomicF64,
    remix::{CELLS, COLUMNS, Play, Shot},
};

/// Lanzamientos que caben en una secuencia.
pub const MOST: usize = 128;
/// Golpes que puede durar.
pub const LENGTHS: [u32; 5] = [4, 8, 16, 32, 64];

/// Dos lanzamientos más juntos que esto, en golpes, son el mismo.
const SAME: f64 = 0.02;
/// Partes en que se divide un golpe para enseñar dónde cae cada lanzamiento.
const FINE: f64 = 960.0;

/// Un lanzamiento.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Step {
    /// Golpe, contado desde el principio de la secuencia.
    pub at: f64,
    pub column: usize,
    /// Celda que suena; `None` calla la columna.
    pub cell: Option<usize>,
}

/// En qué está una secuencia.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
#[repr(u8)]
pub enum Stage {
    /// No hay ninguna.
    #[default]
    Empty,
    /// Empezará a grabar con el primer sonido.
    Armed,
    /// Grabando por primera vez.
    First,
    /// Sonando, y grabando encima lo que se lance.
    Over,
    Playing,
    Stopped,
}

impl Stage {
    fn from(code: u8) -> Self {
        [Self::Armed, Self::First, Self::Over, Self::Playing, Self::Stopped]
            .into_iter()
            .find(|stage| *stage as u8 == code)
            .unwrap_or_default()
    }

    pub fn recording(self) -> bool {
        matches!(self, Self::First | Self::Over)
    }

    pub fn playing(self) -> bool {
        matches!(self, Self::Over | Self::Playing)
    }
}

/// Todo lo que hace falta para repetirla está dentro: el motor no pide nada mientras suena.
pub struct Sequence {
    steps: [Step; MOST],
    count: usize,
    pub length: f64,
    /// Los sonidos que lanza.
    shots: [[Option<Shot>; CELLS]; COLUMNS],
    stage: Stage,
    /// Golpe del plato en el que empieza la primera vuelta.
    origin: f64,
    /// Golpe en el que termina lo que se está grabando.
    until: f64,
    /// Hasta qué golpe se ha lanzado ya en cada columna.
    done: [f64; COLUMNS],
    /// Golpe del plato la última vez que se miró.
    seen: f64,
    /// Hay lanzamientos nuevos que enseñar.
    fresh: bool,
}

impl Sequence {
    /// Una vacía, lista para grabar.
    pub fn new(length: f64) -> Self {
        Self::from_steps(length, &[], |_, _| None)
    }

    /// Una que ya estaba grabada. `shot` da el sonido de cada celda.
    pub fn from_steps(length: f64, steps: &[Step], shot: impl Fn(usize, usize) -> Option<Shot>) -> Self {
        let mut own = [Step { at: 0.0, column: 0, cell: None }; MOST];
        let count = steps.len().min(MOST);
        own[..count].copy_from_slice(&steps[..count]);
        let used = |column, cell| own[..count].iter().any(|s| (s.column, s.cell) == (column, Some(cell)));
        Self {
            shots: std::array::from_fn(|column| {
                std::array::from_fn(|cell| if used(column, cell) { shot(column, cell) } else { None })
            }),
            steps: own,
            count,
            length: length.max(1.0),
            stage: if count == 0 { Stage::Armed } else { Stage::Stopped },
            origin: 0.0,
            until: 0.0,
            done: [f64::MIN; COLUMNS],
            seen: f64::NAN,
            fresh: true,
        }
    }

    pub fn stage(&self) -> Stage {
        self.stage
    }

    /// Empieza a repetirse en el golpe `at`, o se para.
    pub fn run(&mut self, on: bool, at: f64) {
        match (on, self.stage) {
            (true, Stage::Stopped) => {
                self.stage = Stage::Playing;
                self.origin = at;
                self.done = [at - SAME; COLUMNS];
                self.seen = f64::NAN;
            }
            (false, Stage::Playing | Stage::Over) => self.stage = Stage::Stopped,
            _ => {}
        }
    }

    /// Graba encima durante una vuelta desde `beat`, o deja de hacerlo.
    pub fn dub(&mut self, on: bool, beat: f64) {
        match (on, self.stage) {
            (true, Stage::Playing) => {
                (self.stage, self.until) = (Stage::Over, beat.max(self.origin) + self.length);
            },
            (false, Stage::Over) => self.stage = Stage::Playing,
            _ => {}
        }
    }

    /// Algo se ha lanzado a mano para el golpe `at`. Devuelve un sonido que ya no hace falta.
    pub fn note(&mut self, at: f64, column: usize, shot: Option<&Shot>) -> Option<Shot> {
        if self.stage == Stage::Armed && shot.is_some() {
            (self.stage, self.origin, self.until) = (Stage::First, at, at + self.length);
            self.done = [self.until - SAME; COLUMNS];
        }
        let mut old = None;
        if self.stage.recording() && at < self.until - SAME && at > self.origin - SAME {
            let place = (at - self.origin).rem_euclid(self.length);
            let place = if self.length - place < 1e-6 { 0.0 } else { place };
            let step = Step { at: place, column, cell: shot.map(|s| s.cell) };
            let same = |s: &Step| {
                let gap = (s.at - place).abs();
                s.column == column && gap.min(self.length - gap) < SAME
            };
            let slot = self.steps[..self.count].iter().position(same).unwrap_or(self.count);
            if slot < MOST {
                self.steps[slot] = step;
                self.count = self.count.max(slot + 1);
                self.fresh = true;
                if let Some(shot) = shot {
                    old = self.shots[column][shot.cell].replace(shot.clone());
                }
            }
        }
        old
    }

    /// Lo que se lanza a mano en el golpe `at` manda sobre lo que tocaba hasta ese momento, y
    /// ocupa el sitio de lo que ya estuviera esperando.
    pub fn yield_to(&mut self, at: f64, column: usize) {
        let first = if self.stage == Stage::First { self.until - SAME } else { at };
        self.done[column] = first.max(at);
    }

    /// Lo que se lanzó a mano para el golpe `at` no ha llegado a sonar.
    pub fn forget(&mut self, at: f64, column: usize) {
        let place = (at - self.origin).rem_euclid(self.length);
        let near = |s: &Step| s.column == column && (s.at - place).abs() < SAME;
        if self.stage.recording()
            && let Some(slot) = self.steps[..self.count].iter().position(near)
        {
            self.count -= 1;
            self.steps.swap(slot, self.count);
            self.fresh = true;
        }
    }

    /// El contenido de una celda ha cambiado. Devuelve el sonido que había.
    pub fn fill(&mut self, column: usize, cell: usize, shot: Option<Shot>) -> Option<Shot> {
        std::mem::replace(&mut self.shots[column][cell], shot)
    }

    /// Ha cambiado cómo suena una celda.
    pub fn retouch(&mut self, column: usize, cell: usize, play: Play) {
        if let Some(shot) = &mut self.shots[column][cell] {
            shot.play = play;
        }
    }

    /// El plato va por el golpe `beat`. Devuelve los golpes enteros que ha saltado.
    pub fn advance(&mut self, beat: f64) -> f64 {
        // Si el plato salta, la secuencia sigue por donde iba, a tiempo con los golpes.
        let jump = if self.seen.is_finite() { (beat - self.seen).round() } else { 0.0 };
        if jump != 0.0 {
            (self.origin, self.until) = (self.origin + jump, self.until + jump);
            self.done.iter_mut().for_each(|done| *done += jump);
        }
        self.seen = beat;
        if self.stage.recording() && beat >= self.until {
            self.stage = Stage::Playing;
        }
        jump
    }

    /// Lo siguiente que toca en una columna, si es antes del golpe `until`. Solo lo da una vez.
    pub fn due(&mut self, column: usize, until: f64) -> Option<(f64, Option<Shot>)> {
        if !self.stage.playing() && self.stage != Stage::First {
            return None;
        }
        // Lo que ya ha pasado no se lanza tarde.
        let mut from = self.done[column].max(self.seen - SAME);
        loop {
            let steps = self.steps[..self.count].iter().filter(|s| s.column == column);
            let (at, cell) = steps
                .map(|s| {
                    let first = self.origin + s.at;
                    let turns = ((from - first) / self.length + 1e-9).floor() + 1.0;
                    (first + turns.max(0.0) * self.length, s.cell)
                })
                .min_by(|a, b| a.0.total_cmp(&b.0))?;
            if at >= until {
                return None;
            }
            self.done[column] = at;
            match cell {
                None => return Some((at, None)),
                // Una celda vacía no lanza nada.
                Some(cell) => match &self.shots[column][cell] {
                    Some(shot) => return Some((at, Some(shot.clone()))),
                    None => from = at,
                },
            }
        }
    }

    pub fn publish(&mut self, state: &SequenceState) {
        let now = if self.stage == Stage::Stopped || !self.seen.is_finite() { 0.0 } else { self.seen - self.origin };
        state.position.set(if now < 0.0 { 0.0 } else { now.rem_euclid(self.length) });
        if self.fresh {
            for (slot, step) in state.steps.iter().zip(&self.steps[..self.count]) {
                let place = ((step.at * FINE).round() as u64) << 16;
                slot.store(place | (step.column as u64) << 8 | step.cell.unwrap_or(CELLS) as u64, Relaxed);
            }
            state.length.set(self.length);
            state.count.store(self.count, Relaxed);
            self.fresh = false;
        }
        // Lo último: quien vea que ha terminado de grabar ya tiene todos los lanzamientos.
        state.stage.store(self.stage as u8, Release);
    }
}

/// Lo que se ve de una secuencia.
pub struct SequenceState {
    stage: AtomicU8,
    /// Golpe por el que va.
    pub position: AtomicF64,
    pub length: AtomicF64,
    count: AtomicUsize,
    steps: [AtomicU64; MOST],
}

impl Default for SequenceState {
    fn default() -> Self {
        Self {
            stage: AtomicU8::default(),
            position: AtomicF64::default(),
            length: AtomicF64::default(),
            count: AtomicUsize::default(),
            steps: std::array::from_fn(|_| AtomicU64::default()),
        }
    }
}

impl SequenceState {
    pub fn stage(&self) -> Stage {
        Stage::from(self.stage.load(Acquire))
    }

    /// Ya no hay ninguna.
    pub fn clear(&self) {
        self.count.store(0, Relaxed);
        self.stage.store(Stage::Empty as u8, Release);
    }

    pub fn steps(&self) -> impl Iterator<Item = Step> {
        self.steps[..self.count.load(Relaxed).min(MOST)].iter().map(|slot| {
            let code = slot.load(Relaxed);
            Step {
                at: (code >> 16) as f64 / FINE,
                column: ((code >> 8) as usize & 0xFF).min(COLUMNS - 1),
                cell: Some((code & 0xFF) as usize).filter(|cell| *cell < CELLS),
            }
        })
    }
}
