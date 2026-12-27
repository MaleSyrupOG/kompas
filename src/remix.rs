//! Plato de remezcla: cuatro columnas que lanzan sonidos cortos, a tiempo con el golpe del
//! plato. En cada columna suena uno a la vez.

use std::sync::Arc;

use crate::{
    dsp::{Frame, Interpolator, Smooth},
    engine::SLICE,
    filter::{FilterModel, Sweep},
    fx::Beat,
    parts::{Lanes, WHOLE},
    reader::{Mode, PLAIN, Reader, Region, SHORTEST, STRETCH_RANGE, Song, Start},
    sequence::Sequence,
    track::Track,
};

pub const COLUMNS: usize = 4;
/// Sonidos que caben en una columna: cuatro páginas de cuatro.
pub const CELLS: usize = 16;

/// Un plato de remezcla no lee ninguna pista: cuenta el tiempo en muestras de esta frecuencia.
pub const RATE: u32 = 48_000;

const FADE_IN: usize = 48;
const FADE_OUT: usize = 256;

/// Arrancar un sonido conservando el tono cuesta más de un milisegundo de cálculo. Los que
/// esperan su golpe se preparan antes, dentro de estos segundos.
const AHEAD: f64 = 0.5;
/// Segundos entre dos preparaciones, para que no se junten.
const APART: f64 = 0.01;

/// Cómo suena una celda.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Play {
    /// Principio y final dentro del sonido, en sus muestras.
    pub start: f64,
    pub end: f64,
    /// Muestras que dura un golpe.
    pub beat: f64,
    /// Se repite, o suena una vez.
    pub looped: bool,
    pub reverse: bool,
    /// Se adapta al tempo del plato, o va siempre a su velocidad.
    pub synced: bool,
    pub gain: f32,
    /// Cambio de tono. Solo si la columna conserva el tono.
    pub semitones: f64,
}

impl Play {
    fn direction(&self) -> f64 {
        if self.reverse { -1.0 } else { 1.0 }
    }

    fn region(&self) -> Region {
        Region { start: self.start, end: self.end }
    }

    /// Punto que toca a los `beats` golpes de empezar. Si se acaba, vuelve a empezar.
    fn after(&self, beats: f64) -> f64 {
        let length = self.region().length();
        let gone = (beats * self.beat).rem_euclid(length);
        if self.reverse { self.end - gone } else { self.start + gone }
    }

    /// Golpes que lleva sonando si va por `position`.
    fn elapsed(&self, position: f64) -> f64 {
        (if self.reverse { self.end - position } else { position - self.start }) / self.beat
    }
}

/// Mandos de una columna.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct ColumnControls {
    pub volume: f32,
    pub muted: bool,
    /// De -1 (solo graves) a 1 (solo agudos). En 0 no filtra.
    pub filter: f32,
    pub keylock: bool,
    /// Pasa por las unidades de efectos del plato.
    pub fx: bool,
    /// Se oye en los auriculares aunque el canal no los tenga encendidos.
    pub monitor: bool,
    /// Los sonidos no empiezan por el principio, sino por donde irían.
    pub punch: bool,
}

impl Default for ColumnControls {
    fn default() -> Self {
        Self { volume: 1.0, muted: false, filter: 0.0, keylock: true, fx: true, monitor: false, punch: false }
    }
}

/// Un sonido en una columna.
#[derive(Clone)]
pub struct Shot {
    pub cell: usize,
    pub sound: Arc<Track>,
    pub play: Play,
}

impl Shot {
    /// Muestras del sonido por muestra de tarjeta.
    fn ratio(&self, rate: f64) -> f64 {
        self.sound.sample_rate as f64 / rate
    }

    /// Velocidad con un plato que avanza `step` golpes por muestra.
    fn speed(&self, step: f64, rate: f64) -> f64 {
        if self.play.synced { (step * self.play.beat / self.ratio(rate)).clamp(0.05, 8.0) } else { 1.0 }
    }
}

/// Lo que pasará en un golpe: empieza un sonido o, si no hay ninguno, calla la columna.
struct Next {
    shot: Option<Shot>,
    at: f64,
    /// Lo ha puesto la secuencia, no una persona.
    auto: bool,
}

struct Column {
    reader: Reader,
    shot: Option<Shot>,
    next: Option<Next>,
    /// Lector para el sonido que espera, y cómo está preparado.
    spare: Reader,
    ready: Option<Start>,
    /// Velocidad a la que lee, contando la conversión de frecuencia aparte.
    speed: f64,
    /// Lo que queda por oír de lo que sonaba antes, apagándose.
    fading: [Frame; FADE_OUT],
    fading_left: usize,
    fade_in: usize,
    controls: ColumnControls,
    gain: Smooth,
    volume: Smooth,
    filter: Sweep,
    fx: Smooth,
    monitor: Smooth,
    /// Sonidos que ya no hacen falta, para liberarlos fuera del hilo de audio.
    spent: [Option<Arc<Track>>; 2],
}

impl Column {
    fn new(rate: f32) -> Self {
        let controls = ColumnControls::default();
        Self {
            reader: Reader::new(rate, false),
            shot: None,
            next: None,
            spare: Reader::new(rate, false),
            ready: None,
            speed: 1.0,
            fading: [[0.0; 2]; FADE_OUT],
            fading_left: 0,
            fade_in: 0,
            controls,
            gain: Smooth::new(1.0, rate),
            volume: Smooth::new(1.0, rate),
            filter: Sweep::new(rate),
            fx: Smooth::new(1.0, rate),
            monitor: Smooth::new(0.0, rate),
            spent: [None, None],
        }
    }

    fn set(&mut self, controls: ColumnControls) {
        self.controls = controls;
        self.volume.target = if controls.muted { 0.0 } else { controls.volume };
        self.filter.amount.target = controls.filter.clamp(-1.0, 1.0);
        self.filter.on.target = if controls.filter.abs() > 0.01 { 1.0 } else { 0.0 };
        self.fx.target = if controls.fx { 1.0 } else { 0.0 };
        self.monitor.target = if controls.monitor { 1.0 } else { 0.0 };
    }

    fn smooths(&mut self) -> [&mut Smooth; 6] {
        let Sweep { on, amount, .. } = &mut self.filter;
        [&mut self.gain, &mut self.volume, on, amount, &mut self.fx, &mut self.monitor]
    }

    fn ratio(&self, rate: f64) -> f64 {
        self.shot.as_ref().map_or(1.0, |s| s.ratio(rate))
    }

    /// Velocidad para que los golpes del sonido caigan con los del plato, que avanza
    /// `step` golpes por muestra.
    fn pace(&mut self, step: f64, rate: f64) {
        self.speed = self.shot.as_ref().map_or(1.0, |s| s.speed(step, rate));
    }

    fn mode(&self, play: &Play, speed: f64) -> Mode {
        let margin = if self.reader.mode.stretched { PLAIN } else { PLAIN * 2.0 };
        let altered = play.semitones != 0.0 || (speed - 1.0).abs() > margin;
        Mode { stretched: self.controls.keylock && altered && STRETCH_RANGE.contains(&speed), split: false }
    }

    fn wanted_mode(&self) -> Mode {
        self.shot.as_ref().map_or(Mode::default(), |s| self.mode(&s.play, self.speed))
    }

    /// Lee el sonido y le aplica su volumen, sin los mandos de la columna.
    fn read(&mut self, interp: &Interpolator, rate: f64, out: &mut [Frame]) {
        let ratio = self.ratio(rate);
        let Some(shot) = &self.shot else { return out.fill([0.0; 2]) };
        let mut lanes = [Lanes::default(); SLICE];
        let song = Song { track: &shot.sound, stems: None };
        self.reader.render(&song, interp, self.speed, ratio, &mut lanes[..out.len()]);
        for (slot, lanes) in out.iter_mut().zip(&lanes) {
            let gain = self.gain.next() * (1.0 - self.fade_in as f32 / FADE_IN as f32);
            self.fade_in = self.fade_in.saturating_sub(1);
            *slot = lanes[WHOLE].map(|v| v * gain);
        }
    }

    /// Deja que lo que suena se apague solo. El lector queda libre.
    fn let_go(&mut self, interp: &Interpolator, rate: f64) {
        if self.shot.is_none() {
            return;
        }
        let mut old = [[0.0; 2]; FADE_OUT];
        for part in old.chunks_mut(SLICE) {
            self.read(interp, rate, part);
        }
        for (i, (slot, old)) in self.fading.iter_mut().zip(old).enumerate() {
            let g = 1.0 - i as f32 / FADE_OUT as f32;
            *slot = [slot[0] + old[0] * g, slot[1] + old[1] * g];
        }
        self.fading_left = FADE_OUT;
    }

    /// Lleva el lector a un punto del sonido.
    fn begin(&mut self, interp: &Interpolator, rate: f64, position: f64) {
        let Some(shot) = &self.shot else { return };
        let start = self.start(shot, self.speed, rate, position);
        self.reader.begin(&Song { track: &shot.sound, stems: None }, interp, start);
        self.fade_in = FADE_IN;
    }

    fn start(&self, shot: &Shot, speed: f64, rate: f64, position: f64) -> Start {
        Start {
            position,
            direction: shot.play.direction(),
            region: Some(shot.play.region()).filter(|_| shot.play.looped),
            speed,
            ratio: shot.ratio(rate),
            mode: self.mode(&shot.play, speed),
            semitones: shot.play.semitones,
        }
    }

    /// Punto por el que entrará un sonido en el golpe `beat`, si el que suena ahora
    /// va entonces por `here`.
    fn entry(&self, new: &Play, beat: f64, here: f64) -> f64 {
        match &self.shot {
            _ if !self.controls.punch => new.after(0.0),
            Some(old) => new.after(old.play.elapsed(here)),
            None => new.after(beat),
        }
    }

    /// Deja listo el lector del sonido que espera, si ya le toca. Devuelve si ha tenido
    /// que calcular algo.
    fn prepare(&mut self, interp: &Interpolator, rate: f64, beat: Beat) -> bool {
        let Some(Next { shot: Some(shot), at, .. }) = &self.next else { return false };
        let due = (at - beat.at) / beat.step;
        if !(0.0..AHEAD * rate).contains(&due) {
            return false;
        }
        let here = self.reader.position + self.reader.direction * due * self.speed * self.ratio(rate);
        let start = self.start(shot, shot.speed(beat.step, rate), rate, self.entry(&shot.play, *at, here));
        if !start.mode.stretched || self.ready.is_some_and(|ready| ready.serves(&start)) {
            return false;
        }
        self.spare.begin(&Song { track: &shot.sound, stems: None }, interp, start);
        self.ready = Some(start);
        true
    }

    fn spend(&mut self, shot: Option<Shot>) {
        if let Some(shot) = shot {
            // Entre dos recogidas no pueden acabarse más de dos: el que sonaba y el que esperaba.
            match self.spent.iter_mut().find(|s| s.is_none()) {
                Some(free) => *free = Some(shot.sound),
                None => std::mem::forget(shot),
            }
        }
    }

    /// Cambia lo que suena, en el golpe `beat` del plato.
    fn change(&mut self, interp: &Interpolator, rate: f64, step: f64, beat: f64, shot: Option<Shot>) {
        let ready = self.ready.take();
        let position = shot.as_ref().map(|new| self.entry(&new.play, beat, self.reader.position));
        self.let_go(interp, rate);
        let old = std::mem::replace(&mut self.shot, shot);
        self.spend(old);
        if let Some((shot, position)) = self.shot.as_ref().zip(position) {
            self.gain.target = shot.play.gain;
            self.gain.snap();
            self.speed = shot.speed(step, rate);
            let start = self.start(shot, self.speed, rate, position);
            if ready.is_some_and(|ready| ready.serves(&start)) {
                std::mem::swap(&mut self.reader, &mut self.spare);
                self.fade_in = FADE_IN;
            } else {
                self.begin(interp, rate, position);
            }
        }
    }

    /// Muestras de la tarjeta que faltan para que se acabe un sonido que no se repite.
    fn left(&self, rate: f64) -> f64 {
        match &self.shot {
            Some(Shot { play, .. }) if !play.looped => {
                let frames = if play.reverse { self.reader.position - play.start } else { play.end - self.reader.position };
                frames / (self.speed * self.ratio(rate)).max(1e-6)
            }
            _ => f64::INFINITY,
        }
    }

    /// Siguiente tramo de la columna. Devuelve si hay algo que oír.
    fn render(&mut self, interp: &Interpolator, rate: f64, beat: Beat, running: bool, out: &mut [Frame]) -> bool {
        out.fill([0.0; 2]);
        let mut heard = self.fading_left > 0 || (running && self.shot.is_some());
        if running {
            self.pace(beat.step, rate);
            if self.left(rate) <= (FADE_OUT + out.len()) as f64 {
                self.let_go(interp, rate);
                let done = self.shot.take();
                self.spend(done);
            } else if self.shot.is_some() && self.wanted_mode() != self.reader.mode && self.fading_left == 0 {
                let here = self.reader.position;
                self.let_go(interp, rate);
                self.begin(interp, rate, here);
            }
            let due = self.next.as_ref().map(|next| ((next.at - beat.at) / beat.step).max(0.0));
            let split = due.filter(|due| *due < out.len() as f64).map(|due| due as usize);
            let (before, after) = out.split_at_mut(split.unwrap_or(out.len()));
            if self.shot.is_some() {
                self.read(interp, rate, before);
            }
            self.fade(before);
            if split.is_some() && let Some(next) = self.next.take() {
                self.change(interp, rate, beat.step, next.at, next.shot);
                heard = true;
                if self.shot.is_some() {
                    self.read(interp, rate, after);
                }
                self.fade(after);
            }
        } else {
            self.fade(out);
        }
        heard
    }

    /// Añade lo que se está apagando.
    fn fade(&mut self, out: &mut [Frame]) {
        if self.fading_left == 0 || out.is_empty() {
            return;
        }
        for (slot, old) in out.iter_mut().zip(&self.fading) {
            *slot = [slot[0] + old[0], slot[1] + old[1]];
        }
        self.fading.copy_within(out.len().min(FADE_OUT).., 0);
        self.fading[FADE_OUT - out.len()..].fill([0.0; 2]);
        self.fading_left = self.fading_left.saturating_sub(out.len());
    }

    /// Aplica los cambios de una celda que ya suena o espera.
    fn retouch(&mut self, interp: &Interpolator, rate: f64, step: f64, running: bool, cell: usize, play: Play) {
        if let Some(Next { shot: Some(shot), .. }) = &mut self.next
            && shot.cell == cell
        {
            shot.play = play;
        }
        let Some(shot) = self.shot.as_mut().filter(|s| s.cell == cell) else { return };
        let old = std::mem::replace(&mut shot.play, play);
        self.gain.target = play.gain;
        self.reader.set_key(play.semitones);
        let moved = |p: Play| (p.start, p.end, p.looped, p.reverse);
        if moved(old) != moved(play) {
            let shifted = self.reader.position + play.start - old.start;
            let target = play.region().wrap(shifted.min(play.end), 1.0).max(play.start);
            if running {
                // Se apaga tal como sonaba.
                self.shot.as_mut().expect("está sonando").play = old;
                self.let_go(interp, rate);
                self.shot.as_mut().expect("está sonando").play = play;
                self.pace(step, rate);
                self.begin(interp, rate, target);
            } else {
                self.reader.position = target;
            }
        }
    }
}

/// Lo que se ve de una columna.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// Celda que suena y la que espera su golpe; `CELLS` si no hay.
    pub cell: usize,
    pub next: usize,
    /// Va a callar en el próximo golpe.
    pub stopping: bool,
    /// Muestra por la que va.
    pub position: f64,
}

pub struct Remix {
    columns: [Column; COLUMNS],
    /// Los sonidos empiezan en múltiplos de tantos golpes; `None`, al momento.
    pub quantum: Option<f64>,
    /// Lo que se lanza solo.
    pub sequence: Option<Box<Sequence>>,
    rate: f64,
    /// Muestras que faltan para poder preparar otro sonido.
    rest: usize,
    apart: bool,
    monitored: bool,
}

impl Remix {
    pub fn new(rate: f32) -> Self {
        Self {
            columns: std::array::from_fn(|_| Column::new(rate)),
            quantum: Some(1.0),
            sequence: None,
            rate: rate as f64,
            rest: 0,
            apart: false,
            monitored: false,
        }
    }

    /// Los mismos sonidos y mandos, para otra frecuencia de muestreo. Quedan en pausa.
    pub fn at_rate(self, rate: f32) -> Self {
        let mut new = Self { quantum: self.quantum, sequence: self.sequence, ..Self::new(rate) };
        for (new, old) in new.columns.iter_mut().zip(self.columns) {
            new.filter = old.filter.at_rate(rate);
            new.set(old.controls);
            new.gain.target = old.gain.target;
            new.reader.position = old.reader.position;
            (new.shot, new.next) = (old.shot, old.next);
            new.smooths().into_iter().for_each(Smooth::snap);
        }
        new
    }

    /// No suena nada ni hay nada esperando.
    pub fn idle(&self) -> bool {
        self.columns.iter().all(|s| s.shot.is_none() && s.next.is_none())
    }

    /// A los efectos no les llega lo mismo que suena.
    pub fn apart(&self) -> bool {
        self.apart
    }

    /// Alguna columna se oye en los auriculares por su cuenta.
    pub fn monitored(&self) -> bool {
        self.monitored
    }

    pub fn choose_filter(&mut self, model: FilterModel) {
        self.columns.iter_mut().for_each(|c| c.filter.choose(model));
    }

    pub fn control(&mut self, column: usize, controls: ColumnControls) {
        self.columns[column].set(controls);
    }

    /// Golpe en el que entra lo que se pide en `beat`.
    pub fn next_beat(&self, beat: f64) -> f64 {
        // Un clic justo después del golpe aún cuenta como suyo.
        self.quantum.map_or(beat, |q| (beat / q - 0.01).ceil() * q)
    }

    /// Le cuenta a la secuencia lo que se lanza a mano.
    fn note(&mut self, at: f64, column: usize, shot: Option<&Shot>) {
        let old = self.sequence.as_mut().and_then(|s| s.note(at, column, shot));
        self.columns[column].spend(old);
    }

    /// Cambia el sonido que la secuencia lanza en una celda.
    pub fn fill(&mut self, column: usize, cell: usize, shot: Option<Shot>) {
        let old = match &mut self.sequence {
            Some(sequence) => sequence.fill(column, cell, shot),
            None => shot,
        };
        self.columns[column].spend(old);
    }

    /// Pone en marcha la secuencia en el próximo golpe que toque, o la para.
    pub fn run_sequence(&mut self, on: bool, beat: f64) {
        let at = self.next_beat(beat);
        if let Some(sequence) = &mut self.sequence {
            sequence.run(on, at);
        }
        if !on {
            self.drop_auto();
        }
    }

    /// Cambia la secuencia. Devuelve la que había.
    pub fn set_sequence(&mut self, sequence: Option<Box<Sequence>>) -> Option<Box<Sequence>> {
        self.drop_auto();
        std::mem::replace(&mut self.sequence, sequence)
    }

    /// Lo que había puesto a esperar la secuencia ya no suena.
    fn drop_auto(&mut self) {
        for column in &mut self.columns {
            let waiting = column.next.take_if(|n| n.auto);
            column.spend(waiting.and_then(|n| n.shot));
        }
    }

    /// Pone a esperar lo que toca en la secuencia.
    fn conduct(&mut self, beat: Beat, count: usize) {
        let Some(sequence) = &mut self.sequence else { return };
        let jump = sequence.advance(beat.at);
        for next in self.columns.iter_mut().filter_map(|c| c.next.as_mut()).filter(|n| n.auto) {
            next.at += jump;
        }
        // Con tiempo para prepararlo, como si se hubiera pulsado antes.
        let until = beat.at + beat.step * (AHEAD * self.rate).max(count as f64);
        for (i, column) in self.columns.iter_mut().enumerate().filter(|(_, c)| c.next.is_none()) {
            if let Some((at, shot)) = sequence.due(i, until)
                && (shot.is_some() || column.shot.is_some())
            {
                column.ready = None;
                column.next = Some(Next { shot, at, auto: true });
            }
        }
    }

    /// Prepara un sonido, o el silencio, para el próximo golpe que toque desde `beat`.
    pub fn cue(&mut self, column: usize, shot: Option<Shot>, beat: f64) {
        let at = self.next_beat(beat);
        let silent = shot.is_none() && self.columns[column].shot.is_none();
        if !silent {
            self.note(at, column, shot.as_ref());
        }
        if let Some(sequence) = &mut self.sequence {
            sequence.yield_to(at, column);
        }
        if silent {
            return self.drop_next(column);
        }
        let column = &mut self.columns[column];
        column.ready = None;
        let old = column.next.replace(Next { shot, at, auto: false });
        column.spend(old.and_then(|n| n.shot));
    }

    /// Lo que esperaba su golpe en una columna ya no suena, ni cuenta para la secuencia.
    fn drop_next(&mut self, column: usize) {
        let waiting = self.columns[column].next.take();
        if let Some((sequence, next)) = self.sequence.as_mut().zip(waiting.as_ref().filter(|n| !n.auto)) {
            sequence.forget(next.at, column);
        }
        self.columns[column].spend(waiting.and_then(|n| n.shot));
    }

    /// Suelta una celda que solo suena mientras se mantiene pulsada, y calla al momento.
    pub fn release(&mut self, interp: &Interpolator, running: bool, beat: f64, column: usize, cell: usize) {
        let this = |shot: &Option<Shot>| shot.as_ref().is_some_and(|s| s.cell == cell);
        if self.columns[column].next.as_ref().is_some_and(|n| this(&n.shot)) {
            self.drop_next(column);
        }
        if this(&self.columns[column].shot) {
            self.note(beat, column, None);
            let column = &mut self.columns[column];
            if running {
                column.let_go(interp, self.rate);
            }
            let done = column.shot.take();
            column.spend(done);
        }
    }

    pub fn retouch(&mut self, interp: &Interpolator, step: f64, running: bool, column: usize, cell: usize, play: Play) {
        self.columns[column].retouch(interp, self.rate, step, running, cell, play);
        if let Some(sequence) = &mut self.sequence {
            sequence.retouch(column, cell, play);
        }
    }

    /// Quita de una columna el sonido que está en pausa y el que esperaba.
    pub fn hush(&mut self, column: usize) {
        let column = &mut self.columns[column];
        let (shot, next) = (column.shot.take(), column.next.take());
        column.spend(shot);
        column.spend(next.and_then(|n| n.shot));
    }

    /// Vacía las cuatro columnas.
    pub fn clear(&mut self) {
        for column in 0..COLUMNS {
            self.hush(column);
            self.columns[column].fading_left = 0;
            self.columns[column].fading.fill([0.0; 2]);
        }
    }

    /// El plato se para: los sonidos se apagan y esperan donde estaban.
    pub fn pause(&mut self, interp: &Interpolator) {
        for column in &mut self.columns {
            let here = column.reader.position;
            column.let_go(interp, self.rate);
            column.reader.position = here;
        }
    }

    pub fn resume(&mut self, interp: &Interpolator, step: f64) {
        for column in &mut self.columns {
            column.pace(step, self.rate);
            column.begin(interp, self.rate, column.reader.position);
        }
    }

    /// El plato salta `beats` golpes para cuadrar, y los sonidos que lo siguen, con él.
    pub fn shift(&mut self, interp: &Interpolator, beats: f64, step: f64, running: bool) {
        for column in &mut self.columns {
            let Some(play) = column.shot.as_ref().map(|s| s.play).filter(|p| p.synced) else { continue };
            let gone = play.elapsed(column.reader.position) + beats;
            // Lo que no se repite no puede volver a empezar por el final.
            let target = play.after(if play.looped { gone } else { gone.max(0.0) });
            if running {
                column.let_go(interp, self.rate);
                column.pace(step, self.rate);
                column.begin(interp, self.rate, target);
            } else {
                column.reader.position = target;
            }
        }
    }

    /// Siguiente tramo: lo que suena, lo que va a los efectos y lo que solo va a los
    /// auriculares. Devuelve si hay algo que oír.
    pub fn render(
        &mut self,
        interp: &Interpolator,
        beat: Beat,
        running: bool,
        [sound, sent, cued]: [&mut [Frame]; 3],
    ) -> bool {
        let mut heard = false;
        [&mut *sound, &mut *sent, &mut *cued].into_iter().for_each(|bus| bus.fill([0.0; 2]));
        (self.apart, self.monitored) = (false, false);
        let mut own = [[0.0; 2]; SLICE];
        let own = &mut own[..sound.len()];
        self.rest = self.rest.saturating_sub(own.len());
        if running {
            self.conduct(beat, own.len());
        }
        if running && self.rest == 0 && self.columns.iter_mut().any(|c| c.prepare(interp, self.rate, beat)) {
            self.rest = (APART * self.rate) as usize;
        }
        for column in &mut self.columns {
            if !column.render(interp, self.rate, beat, running, own) {
                column.smooths().into_iter().for_each(Smooth::snap);
                continue;
            }
            heard = true;
            self.apart |= !column.controls.fx || !column.fx.settled();
            self.monitored |= column.controls.monitor || !column.monitor.settled();
            for (i, x) in own.iter().enumerate() {
                let (volume, fx, monitor) = (column.volume.next(), column.fx.next(), column.monitor.next());
                let y = column.filter.process(*x);
                for c in 0..2 {
                    sound[i][c] += y[c] * volume;
                    sent[i][c] += y[c] * volume * fx;
                    cued[i][c] += y[c] * volume * monitor;
                }
            }
        }
        heard
    }

    /// Uno de los dos sonidos que una columna ha dejado de usar, si lo hay.
    pub fn spent(&mut self, column: usize, which: usize) -> Option<Arc<Track>> {
        self.columns[column].spent[which].take()
    }

    pub fn shown(&self) -> [Shown; COLUMNS] {
        self.columns.each_ref().map(|column| {
            // Lo que lanza la secuencia no parpadea: nadie espera a que entre.
            let next = column.next.as_ref().filter(|n| !n.auto);
            Shown {
                cell: column.shot.as_ref().map_or(CELLS, |s| s.cell),
                next: next.and_then(|n| n.shot.as_ref()).map_or(CELLS, |s| s.cell),
                stopping: next.is_some_and(|n| n.shot.is_none()),
                position: column.reader.position,
            }
        })
    }
}

/// Un sonido tan corto no se puede lanzar a tiempo.
pub fn long_enough(frames: f64) -> bool {
    frames >= SHORTEST * 2.0
}
