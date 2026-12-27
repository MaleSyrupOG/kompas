//! Motor de mezcla. `Engine::render` corre en el hilo de audio: no reserva
//! memoria, no espera a nadie y no toca el disco.
//!
//! Todo lo que lo controla (botones, teclado y, más adelante, MIDI) entra como
//! un [`Command`]. Lo que la interfaz necesita ver sale por [`Shared`].

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{
    dsp::{Eq3, Frame, Interpolator, Limiter, Smooth},
    grid::Grid,
    stretch::{Planar, Stretcher},
    track::Track,
};

pub const DECKS: usize = 4;

/// Lado del crossfader al que obedece un canal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    /// Suena siempre, sin pasar por el crossfader.
    Thru,
    Right,
}

/// Cómo se reparten la mezcla y los auriculares entre las salidas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    /// Mezcla en 1-2 y, si la tarjeta tiene más salidas, auriculares en 3-4.
    Stereo,
    /// Con un cable en Y: mezcla en mono a la izquierda, auriculares a la derecha.
    Split,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Band {
    Low,
    Mid,
    High,
}

/// Órdenes para el motor. `deck` va de 0 a 3 (A, B, C, D).
pub enum Command {
    Load { deck: usize, track: Arc<Track>, grid: Option<Arc<Grid>> },
    /// Sustituye la rejilla de la pista cargada.
    Grid { deck: usize, grid: Option<Arc<Grid>> },
    Play { deck: usize, on: bool },
    /// Pulsar (`true`) y soltar (`false`) el botón CUE.
    Cue { deck: usize, down: bool },
    /// Posición en muestras de la pista.
    Seek { deck: usize, frame: f64 },
    /// Velocidad: 1.0 es la original. En un plato que sigue a otro, lo suelta.
    Tempo { deck: usize, ratio: f64 },
    /// Mantiene el tono al cambiar la velocidad.
    Keylock { deck: usize, on: bool },
    /// Sigue el tempo y los golpes del plato maestro.
    Sync { deck: usize, on: bool },
    Master { deck: usize },
    /// Los puntos CUE se fijan en el golpe más cercano.
    Snap(bool),
    /// Empujón momentáneo que se suma a la velocidad.
    Nudge { deck: usize, amount: f64 },
    Gain { deck: usize, gain: f32 },
    Eq { deck: usize, band: Band, gain: f32 },
    Volume { deck: usize, gain: f32 },
    Assign { deck: usize, side: Side },
    Monitor { deck: usize, on: bool },
    /// 0 = todo a la izquierda, 1 = todo a la derecha.
    Crossfader(f32),
    MasterVolume(f32),
    /// 0 = solo canales con auriculares activados, 1 = solo la mezcla.
    MonitorMix(f32),
    MonitorVolume(f32),
    Output(Output),
}

/// Número decimal compartido entre hilos sin bloqueos.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);
impl AtomicF32 {
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Default)]
pub struct AtomicF64(AtomicU64);
impl AtomicF64 {
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Default)]
pub struct DeckState {
    pub position: AtomicF64,
    pub cue: AtomicF64,
    pub playing: AtomicBool,
    /// Suena solo mientras se mantiene CUE pulsado.
    pub previewing: AtomicBool,
    /// Velocidad del plato, sin contar empujones ni correcciones.
    pub tempo: AtomicF64,
    pub synced: AtomicBool,
    /// Distancia al golpe del maestro, de -0,5 a 0,5 golpes. Positiva si va atrasado.
    pub phase: AtomicF32,
    /// Pico del canal en el último bloque, antes del volumen.
    pub level: AtomicF32,
}

#[derive(Default)]
pub struct Shared {
    pub decks: [DeckState; DECKS],
    /// Plato que marca el tempo; `DECKS` si no hay ninguno.
    pub master: AtomicUsize,
    pub master_level: [AtomicF32; 2],
    /// Ganancia del limitador: por debajo de 1 está actuando.
    pub limiter: AtomicF32,
    /// Parte del tiempo disponible que gasta el motor (0 a 1).
    pub load: AtomicF32,
}

/// Lo que el motor devuelve para que se libere fuera del hilo de audio.
enum Retired {
    Track(#[allow(dead_code)] Arc<Track>),
    Grid(#[allow(dead_code)] Arc<Grid>),
}

/// Lado de la interfaz: envía órdenes y lee el estado.
pub struct Remote {
    commands: Producer<Command>,
    waiting: std::collections::VecDeque<Command>,
    retired: Consumer<Retired>,
    pub shared: Arc<Shared>,
}

impl Remote {
    pub fn send(&mut self, command: Command) {
        self.waiting.push_back(command);
        self.pump();
    }

    /// Entrega lo pendiente y libera las pistas que el motor ya no usa.
    pub fn pump(&mut self) {
        while !self.waiting.is_empty() && !self.commands.is_full() {
            if let Some(command) = self.waiting.pop_front() {
                let _ = self.commands.push(command);
            }
        }
        while self.retired.pop().is_ok() {}
    }
}

/// El motor avanza de tramo en tramo; las velocidades se revisan al empezar cada uno.
const SLICE: usize = 128;
const FADE_OUT: u32 = 256;
const FADE_IN: u32 = 64;
/// Fundido al pasar de conservar el tono a no hacerlo, o al revés.
const FADE_MODE: u32 = 512;
/// Por debajo de esta diferencia de velocidad, el cambio de tono no se oye.
const PLAIN: f64 = 0.001;
/// Margen de velocidad en el que se conserva el tono.
const STRETCH_RANGE: std::ops::Range<f64> = 0.4..2.2;

/// Convierte a la distancia más corta: de -0,5 a 0,5.
fn wrap(beats: f64) -> f64 {
    beats - beats.round()
}

/// Lee la pista desde un punto, conservando el tono o no.
struct Reader {
    /// Lo que se está oyendo.
    position: f64,
    stretched: bool,
    /// Hasta dónde se ha entregado pista a la biblioteca, que necesita ir por delante.
    fed: f64,
    stretch: Stretcher,
    input: Planar,
    output: Planar,
}

impl Reader {
    fn new(rate: f32) -> Self {
        let stretch = Stretcher::new(rate);
        let longest = stretch.warmup + (stretch.output_latency as f64 * STRETCH_RANGE.end) as usize + SLICE;
        let planar = |n: usize| [vec![0.0; n], vec![0.0; n]];
        Self {
            position: 0.0,
            stretched: false,
            fed: 0.0,
            input: planar(longest),
            output: planar(stretch.output_latency.max(SLICE)),
            stretch,
        }
    }

    /// Copia `count` muestras de la pista, a la frecuencia de la tarjeta, desde `from`.
    fn fetch(&mut self, track: &Track, interp: &Interpolator, from: f64, ratio: f64, count: usize) {
        let [left, right] = &mut self.input;
        for (i, (l, r)) in left.iter_mut().zip(right).take(count).enumerate() {
            [*l, *r] = interp.read(&track.samples, from + i as f64 * ratio);
        }
    }

    /// Se prepara para sonar desde `position`. `ratio`: muestras de pista por muestra de tarjeta.
    fn begin(&mut self, track: &Track, interp: &Interpolator, position: f64, speed: f64, ratio: f64, stretched: bool) {
        self.position = position;
        self.stretched = stretched;
        if !stretched {
            return;
        }
        // Arranca un poco antes y descarta ese trozo: así el primer golpe sale entero.
        let (warmup, skip) = (self.stretch.warmup, self.stretch.output_latency);
        self.fed = position + self.stretch.input_latency as f64 * ratio;
        self.fetch(track, interp, self.fed - warmup as f64 * ratio, ratio, warmup);
        self.stretch.start(&self.input, warmup, speed);
        let count = (skip as f64 * speed).round() as usize;
        self.fetch(track, interp, self.fed, ratio, count);
        self.stretch.process(&self.input, count, &mut self.output, skip);
        self.fed += count as f64 * ratio;
    }

    fn render(&mut self, track: &Track, interp: &Interpolator, speed: f64, ratio: f64, out: &mut [Frame]) {
        let step = speed * ratio;
        if !self.stretched {
            for slot in out {
                *slot = interp.read(&track.samples, self.position);
                self.position += step;
            }
            return;
        }
        self.position += step * out.len() as f64;
        let ahead = self.stretch.input_latency as f64 + self.stretch.output_latency as f64 * speed;
        let wanted = (self.position + ahead * ratio - self.fed) / ratio;
        let count = (wanted.round().max(0.0) as usize).min(self.input[0].len());
        self.fetch(track, interp, self.fed, ratio, count);
        self.fed += count as f64 * ratio;
        self.stretch.process(&self.input, count, &mut self.output, out.len());
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = [self.output[0][i], self.output[1][i]];
        }
    }
}

struct Deck {
    track: Option<Arc<Track>>,
    grid: Option<Arc<Grid>>,
    /// El que suena y el que se apaga tras parar o saltar, para evitar chasquidos.
    readers: [Reader; 2],
    active: usize,
    tail: (u32, u32),
    fade_in: (u32, u32),
    cue: f64,
    playing: bool,
    previewing: bool,
    tempo: f64,
    nudge: f64,
    keylock: bool,
    synced: bool,
    /// Desfase con el maestro que se ha dejado a propósito con los empujones.
    offset: f64,
    phase: f64,
    /// Velocidad real de este tramo: tempo, empujón y corrección.
    speed: f64,
    /// Muestras de pista por cada muestra de la tarjeta, a velocidad normal.
    ratio: f64,
    eq: Eq3,
    bands: [Smooth; 3],
    gain: Smooth,
    volume: Smooth,
    fader: Smooth,
    monitor: Smooth,
    side: Side,
    /// Muestras seguidas en silencio: pasado un momento, el plato no gasta nada.
    silent: u32,
    buffer: [Frame; SLICE],
}

/// Lo que tarda de sobra en apagarse el ecualizador.
const SETTLE: u32 = 1 << 15;

impl Deck {
    fn new(rate: f32, side: Side) -> Self {
        Self {
            track: None,
            grid: None,
            readers: [Reader::new(rate), Reader::new(rate)],
            active: 0,
            tail: (0, FADE_OUT),
            fade_in: (0, FADE_IN),
            cue: 0.0,
            playing: false,
            previewing: false,
            tempo: 1.0,
            nudge: 0.0,
            keylock: true,
            synced: false,
            offset: 0.0,
            phase: 0.0,
            speed: 1.0,
            ratio: 1.0,
            eq: Eq3::new(rate as f64),
            bands: [Smooth::new(1.0, rate); 3],
            gain: Smooth::new(1.0, rate),
            volume: Smooth::new(1.0, rate),
            fader: Smooth::new(1.0, rate),
            monitor: Smooth::new(0.0, rate),
            side,
            silent: SETTLE,
            buffer: [[0.0; 2]; SLICE],
        }
    }

    fn position(&self) -> f64 {
        self.readers[self.active].position
    }

    fn set_position(&mut self, frame: f64) {
        self.readers[self.active].position = frame;
    }

    fn length(&self) -> f64 {
        self.track.as_ref().map_or(0.0, |t| t.samples.len() as f64)
    }

    /// Conserva el tono solo si hace falta. El margen evita que cambie sin parar.
    fn wants_stretch(&self) -> bool {
        let margin = if self.readers[self.active].stretched { PLAIN } else { PLAIN * 2.0 };
        self.keylock && (self.speed - 1.0).abs() > margin && STRETCH_RANGE.contains(&self.speed)
    }

    /// Empieza a leer desde `frame` con el otro lector y deja que el actual se apague.
    fn switch(&mut self, interp: &Interpolator, frame: f64, fade_in: u32, fade_out: u32) {
        let Some(track) = &self.track else { return };
        let stretched = self.wants_stretch();
        self.active = 1 - self.active;
        self.readers[self.active].begin(track, interp, frame, self.speed, self.ratio, stretched);
        self.fade_in = (fade_in, fade_in);
        self.tail = (fade_out, fade_out.max(1));
    }

    fn start(&mut self, interp: &Interpolator) {
        if !self.playing && self.track.is_some() {
            // Si el sonido anterior aún se apaga, sigue haciéndolo por su cuenta.
            let left = self.tail;
            self.switch(interp, self.position(), FADE_IN, 0);
            if left.0 > 0 {
                self.tail = (0, 1);
            }
            self.playing = true;
        }
    }

    fn stop(&mut self) {
        if self.playing {
            // El lector que sonaba se apaga; el otro se queda quieto en el mismo punto.
            let position = self.position();
            self.active = 1 - self.active;
            self.set_position(position);
            self.tail = (FADE_OUT, FADE_OUT);
            self.playing = false;
        }
        self.previewing = false;
    }

    fn jump(&mut self, interp: &Interpolator, frame: f64) {
        let frame = frame.clamp(0.0, self.length());
        if self.playing {
            self.switch(interp, frame, FADE_IN, FADE_OUT);
        } else {
            self.set_position(frame);
        }
    }

    fn cue(&mut self, interp: &Interpolator, down: bool, snap: bool) {
        if self.track.is_none() {
            return;
        }
        if !down {
            // Si mientras tanto se pulsó PLAY, `previewing` ya es falso y sigue sonando.
            if self.previewing {
                self.stop();
                self.set_position(self.cue);
            }
        } else if self.playing {
            self.stop();
            self.set_position(self.cue);
        } else if (self.position() - self.cue).abs() < 1.0 {
            self.start(interp);
            self.previewing = true;
        } else {
            let here = self.position();
            let beat = self.grid.as_ref().filter(|_| snap).map(|g| g.nearest_beat(here));
            self.cue = beat.unwrap_or(here).clamp(0.0, self.length());
            self.set_position(self.cue);
        }
    }

    /// Llena `buffer` con el siguiente tramo, sin ecualizar. Devuelve si hay algo que oír.
    fn render(&mut self, interp: &Interpolator, count: usize) -> bool {
        let Some(track) = self.track.clone() else { return false };
        let out = &mut self.buffer[..count];
        if self.playing {
            if self.wants_stretch() != self.readers[self.active].stretched && self.tail.0 == 0 {
                self.switch(interp, self.position(), FADE_MODE, FADE_MODE);
            }
            let out = &mut self.buffer[..count];
            let reader = &mut self.readers[self.active];
            reader.render(&track, interp, self.speed, self.ratio, out);
            let (left, total) = &mut self.fade_in;
            for slot in out.iter_mut().take(*left as usize) {
                let g = 1.0 - *left as f32 / *total as f32;
                *slot = slot.map(|v| v * g);
                *left -= 1;
            }
            if reader.position >= track.samples.len() as f64 {
                reader.position = track.samples.len() as f64;
                self.playing = false;
                self.previewing = false;
            }
        } else {
            out.fill([0.0; 2]);
        }
        if self.tail.0 > 0 {
            let mut old = [[0.0; 2]; SLICE];
            let reader = &mut self.readers[1 - self.active];
            reader.render(&track, interp, self.speed, self.ratio, &mut old[..count]);
            let (left, total) = &mut self.tail;
            for (slot, old) in self.buffer[..count].iter_mut().zip(old).take(*left as usize) {
                let g = *left as f32 / *total as f32;
                *slot = [slot[0] + old[0] * g, slot[1] + old[1] * g];
                *left -= 1;
            }
            self.silent = 0;
        } else if self.playing {
            self.silent = 0;
        } else {
            self.silent = self.silent.saturating_add(count as u32);
        }
        self.silent < SETTLE
    }
}

pub struct Engine {
    decks: [Deck; DECKS],
    interp: Interpolator,
    rate: f64,
    crossfader: f32,
    master: Smooth,
    monitor_mix: Smooth,
    monitor_volume: Smooth,
    limiter: Limiter,
    monitor_limiter: Limiter,
    output: Output,
    tempo_master: Option<usize>,
    snap: bool,
    commands: Consumer<Command>,
    retired: Producer<Retired>,
    shared: Arc<Shared>,
}

impl Engine {
    pub fn new(sample_rate: u32) -> (Self, Remote) {
        let (commands_in, commands) = RingBuffer::new(1024);
        let (retired, retired_out) = RingBuffer::new(64);
        let shared = Arc::new(Shared::default());
        shared.limiter.set(1.0);
        shared.master.store(DECKS, Relaxed);
        let rate = sample_rate as f32;
        // Como en una mesa de cuatro canales: A y C a la izquierda, B y D a la derecha.
        let sides = [Side::Left, Side::Right, Side::Left, Side::Right];
        let mut engine = Self {
            decks: sides.map(|side| Deck::new(rate, side)),
            interp: Interpolator::new(),
            rate: sample_rate as f64,
            crossfader: 0.5,
            master: Smooth::new(1.0, rate),
            monitor_mix: Smooth::new(0.0, rate),
            monitor_volume: Smooth::new(1.0, rate),
            limiter: Limiter::new(rate),
            monitor_limiter: Limiter::new(rate),
            output: Output::Stereo,
            tempo_master: None,
            snap: false,
            commands,
            retired,
            shared: shared.clone(),
        };
        engine.update_faders();
        let remote = Remote {
            commands: commands_in,
            waiting: Default::default(),
            retired: retired_out,
            shared,
        };
        (engine, remote)
    }

    /// Adapta el motor a otra tarjeta de sonido sin perder pistas ni mandos.
    /// Se llama con el audio parado.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let rate = sample_rate as f32;
        self.rate = sample_rate as f64;
        let renew = |s: &mut Smooth| *s = Smooth::new(s.target, rate);
        for deck in &mut self.decks {
            let position = deck.position();
            deck.readers = [Reader::new(rate), Reader::new(rate)];
            deck.tail.0 = 0;
            if let Some(track) = &deck.track {
                deck.ratio = track.sample_rate as f64 / self.rate;
            }
            deck.set_position(position);
            deck.eq = Eq3::new(self.rate);
            deck.bands.iter_mut().for_each(renew);
            [&mut deck.gain, &mut deck.volume, &mut deck.fader, &mut deck.monitor]
                .into_iter()
                .for_each(renew);
        }
        [&mut self.master, &mut self.monitor_mix, &mut self.monitor_volume]
            .into_iter()
            .for_each(renew);
        self.limiter = Limiter::new(rate);
        self.monitor_limiter = Limiter::new(rate);
    }

    /// Curva de potencia constante: el volumen percibido no baja en el centro.
    fn update_faders(&mut self) {
        let angle = self.crossfader * std::f32::consts::FRAC_PI_2;
        for deck in &mut self.decks {
            deck.fader.target = match deck.side {
                // En los extremos el coseno deja un resto diminuto; se quita.
                Side::Left if self.crossfader >= 1.0 => 0.0,
                Side::Left => angle.cos(),
                Side::Thru => 1.0,
                Side::Right => angle.sin(),
            };
        }
    }

    fn retire(&mut self, old: Option<Retired>) {
        if let Some(old) = old
            && let Err(rtrb::PushError::Full(old)) = self.retired.push(old)
        {
            // Liberar aquí podría cortar el sonido; es preferible perder esa memoria.
            std::mem::forget(old);
        }
    }

    /// Golpes que le faltan a `deck` para coincidir con el maestro si estuviera en
    /// `frame`. `None` si no sigue a nadie.
    fn sync_error(&self, deck: usize, frame: f64) -> Option<f64> {
        let d = &self.decks[deck];
        let master = self.tempo_master.filter(|m| *m != deck && d.synced)?;
        let m = &self.decks[master];
        if !m.playing {
            return None;
        }
        let (grid, lead) = (d.grid.as_ref()?, m.grid.as_ref()?);
        let factor = self.beat_factor(deck, master)?;
        Some(wrap(lead.beat_at(m.position()) * factor - grid.beat_at(frame)))
    }

    /// Golpes por segundo de un plato a su velocidad actual.
    fn beats_per_second(&self, deck: usize) -> Option<f64> {
        let d = &self.decks[deck];
        let track = d.track.as_ref()?;
        let length = d.grid.as_ref()?.beat_length(d.position());
        Some(d.tempo * track.sample_rate as f64 / length)
    }

    /// Relación entre los golpes de los dos platos: un tema de 87 encaja con uno de
    /// 174 contando la mitad de golpes, sin forzar su velocidad.
    fn beat_factor(&self, deck: usize, master: usize) -> Option<f64> {
        let lead = self.beats_per_second(master)?;
        let own = self.beats_per_second(deck)? / self.decks[deck].tempo;
        let distance = |f: &f64| (lead * f / own).ln().abs();
        [1.0, 0.5, 2.0].into_iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Mueve un plato al golpe del maestro.
    fn align(&mut self, deck: usize) {
        let here = self.decks[deck].position();
        let Some(error) = self.sync_error(deck, here) else { return };
        let d = &mut self.decks[deck];
        d.offset = 0.0;
        let Some(length) = d.grid.as_ref().map(|g| g.beat_length(here)) else { return };
        if error.abs() < 0.01 {
            return;
        }
        let mut target = here + error * length;
        if target < 0.0 {
            target += length;
        }
        d.jump(&self.interp, target);
    }

    /// Elige el maestro y calcula la velocidad de cada plato para el siguiente tramo.
    fn follow(&mut self) {
        let leads = |d: &Deck| d.playing && !d.previewing && d.grid.is_some();
        let current = self.tempo_master.filter(|m| self.decks[*m].grid.is_some());
        if !current.is_some_and(|m| leads(&self.decks[m])) {
            // Si el maestro calla, el relevo es para otro que esté sonando.
            self.tempo_master = self.decks.iter().position(leads).or(current);
        }
        for i in 0..DECKS {
            let lead = self.tempo_master.filter(|m| *m != i && self.decks[i].synced);
            let tempo = lead.and_then(|m| {
                let own = self.beats_per_second(i)? / self.decks[i].tempo;
                Some(self.beats_per_second(m)? * self.beat_factor(i, m)? / own)
            });
            let error = self.sync_error(i, self.decks[i].position());
            let d = &mut self.decks[i];
            if let Some(tempo) = tempo {
                d.tempo = tempo.clamp(0.25, 4.0);
            }
            d.speed = (d.tempo + d.nudge).max(0.05);
            d.phase = error.unwrap_or(0.0);
            let Some(error) = error.filter(|_| d.playing && !d.previewing) else { continue };
            if d.nudge != 0.0 {
                // El empujón decide el nuevo desfase; al soltar, se mantiene.
                d.offset = error;
            } else if let (Some(grid), Some(track)) = (&d.grid, &d.track) {
                let length = grid.beat_length(d.position()) / track.sample_rate as f64 / d.tempo;
                // Recupera el error en un cuarto de segundo, sin correcciones bruscas.
                let fix = wrap(error - d.offset) * length / 0.25;
                d.speed *= 1.0 + fix.clamp(-0.03, 0.03);
            }
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Load { deck, track, grid } => {
                let ratio = track.sample_rate as f64 / self.rate;
                let d = &mut self.decks[deck];
                d.playing = false;
                d.previewing = false;
                d.tail.0 = 0;
                d.set_position(0.0);
                d.cue = 0.0;
                d.ratio = ratio;
                d.offset = 0.0;
                d.eq.reset();
                let old = d.track.replace(track);
                let old_grid = std::mem::replace(&mut d.grid, grid);
                self.retire(old.map(Retired::Track));
                self.retire(old_grid.map(Retired::Grid));
            }
            Command::Grid { deck, grid } => {
                let old = std::mem::replace(&mut self.decks[deck].grid, grid);
                self.retire(old.map(Retired::Grid));
            }
            Command::Play { deck, on } => {
                let d = &mut self.decks[deck];
                if !on {
                    d.stop();
                } else if d.previewing {
                    d.previewing = false;
                    self.align(deck);
                } else if !d.playing {
                    self.align(deck);
                    self.decks[deck].start(&self.interp);
                }
            }
            Command::Cue { deck, down } => self.decks[deck].cue(&self.interp, down, self.snap),
            Command::Seek { deck, frame } => {
                let error = self.sync_error(deck, frame);
                let d = &mut self.decks[deck];
                // Un plato sincronizado que está sonando salta sin perder el compás.
                let shift = match (&d.grid, error) {
                    (Some(grid), Some(e)) if d.playing && !d.previewing => {
                        wrap(e - d.offset) * grid.beat_length(frame)
                    }
                    _ => 0.0,
                };
                d.jump(&self.interp, frame + shift);
            }
            Command::Keylock { deck, on } => self.decks[deck].keylock = on,
            Command::Sync { deck, on } => {
                self.decks[deck].synced = on;
                self.decks[deck].offset = 0.0;
                if on {
                    self.follow();
                    if self.decks[deck].playing {
                        self.align(deck);
                    }
                }
            }
            Command::Master { deck } => {
                if self.decks[deck].grid.is_some() {
                    self.tempo_master = Some(deck);
                }
            }
            Command::Snap(on) => self.snap = on,
            Command::Tempo { deck, ratio } => {
                let d = &mut self.decks[deck];
                d.tempo = ratio.clamp(0.25, 4.0);
                if self.tempo_master != Some(deck) {
                    d.synced = false;
                }
            }
            Command::Nudge { deck, amount } => self.decks[deck].nudge = amount,
            Command::Gain { deck, gain } => self.decks[deck].gain.target = gain,
            Command::Eq { deck, band, gain } => {
                self.decks[deck].bands[band as usize].target = gain;
            }
            Command::Volume { deck, gain } => self.decks[deck].volume.target = gain,
            Command::Assign { deck, side } => {
                self.decks[deck].side = side;
                self.update_faders();
            }
            Command::Monitor { deck, on } => {
                self.decks[deck].monitor.target = if on { 1.0 } else { 0.0 };
            }
            Command::Crossfader(x) => {
                self.crossfader = x.clamp(0.0, 1.0);
                self.update_faders();
            }
            Command::MasterVolume(gain) => self.master.target = gain,
            Command::MonitorMix(mix) => self.monitor_mix.target = mix.clamp(0.0, 1.0),
            Command::MonitorVolume(gain) => self.monitor_volume.target = gain,
            Command::Output(output) => self.output = output,
        }
    }

    /// Rellena `out`, intercalado con `channels` canales por muestra.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            self.apply(command);
        }

        let mut levels = [0.0f32; DECKS];
        let mut master_level = [0.0f32; 2];
        let channels = channels.max(1);
        for slice in out.chunks_mut(SLICE * channels) {
            let count = slice.len().div_ceil(channels);
            self.follow();
            let audible = self.decks.each_mut().map(|d| d.render(&self.interp, count));
            self.mix(slice, channels, audible, &mut levels, &mut master_level);
        }

        for ((deck, state), level) in self.decks.iter_mut().zip(&self.shared.decks).zip(levels) {
            deck.eq.flush();
            state.position.set(deck.position());
            state.cue.set(deck.cue);
            state.playing.store(deck.playing, Relaxed);
            state.previewing.store(deck.previewing, Relaxed);
            state.tempo.set(deck.tempo);
            state.synced.store(deck.synced, Relaxed);
            state.phase.set(deck.phase as f32);
            state.level.set(level);
        }
        self.shared.master.store(self.tempo_master.unwrap_or(DECKS), Relaxed);
        self.shared.master_level[0].set(master_level[0]);
        self.shared.master_level[1].set(master_level[1]);
        self.shared.limiter.set(self.limiter.gain());
    }

    /// Ecualiza y suma los platos de un tramo.
    fn mix(
        &mut self,
        out: &mut [f32],
        channels: usize,
        audible: [bool; DECKS],
        levels: &mut [f32; DECKS],
        master_level: &mut [f32; 2],
    ) {
        for (n, frame) in out.chunks_mut(channels).enumerate() {
            let mut mix = [0.0f32; 2];
            let mut phones = [0.0f32; 2];
            for ((deck, level), audible) in self.decks.iter_mut().zip(levels.iter_mut()).zip(audible) {
                let gain = deck.gain.next();
                let gains = [deck.bands[0].next(), deck.bands[1].next(), deck.bands[2].next()];
                let volume = deck.volume.next() * deck.fader.next();
                let monitor = deck.monitor.next();
                if !audible {
                    continue;
                }
                let bands = deck.eq.split(deck.buffer[n]);
                for ch in 0..2 {
                    let eq: f64 = bands.iter().zip(gains).map(|(b, g)| b[ch] * g as f64).sum();
                    let v = eq as f32 * gain;
                    *level = level.max(v.abs());
                    mix[ch] += v * volume;
                    phones[ch] += v * monitor;
                }
            }

            let master = self.master.next();
            let mix = self.limiter.process(mix.map(|v| v * master));
            let blend = self.monitor_mix.next();
            let volume = self.monitor_volume.next();
            let phones = self.monitor_limiter.process([
                (phones[0] * (1.0 - blend) + mix[0] * blend) * volume,
                (phones[1] * (1.0 - blend) + mix[1] * blend) * volume,
            ]);
            master_level[0] = master_level[0].max(mix[0].abs());
            master_level[1] = master_level[1].max(mix[1].abs());

            frame.fill(0.0);
            let mono = |f: Frame| (f[0] + f[1]) * 0.5;
            match (self.output, frame) {
                (_, [only]) => *only = mono(mix),
                (Output::Split, [l, r, ..]) => (*l, *r) = (mono(mix), mono(phones)),
                (Output::Stereo, [l, r, rest @ ..]) => {
                    (*l, *r) = (mix[0], mix[1]);
                    if let [l, r, ..] = rest {
                        (*l, *r) = (phones[0], phones[1]);
                    }
                }
                (_, []) => {}
            }
        }
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}
