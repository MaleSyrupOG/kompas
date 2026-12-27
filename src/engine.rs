//! Motor de mezcla. `Engine::render` corre en el hilo de audio: no reserva
//! memoria, no espera a nadie y no toca el disco.
//!
//! Todo lo que lo controla (botones, teclado y, más adelante, MIDI) entra como
//! un [`Command`]. Lo que la interfaz necesita ver sale por [`Shared`].

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{
    dsp::{Eq3, Frame, Interpolator, Limiter, Smooth},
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
    Load { deck: usize, track: Arc<Track> },
    Play { deck: usize, on: bool },
    /// Pulsar (`true`) y soltar (`false`) el botón CUE.
    Cue { deck: usize, down: bool },
    /// Posición en muestras de la pista.
    Seek { deck: usize, frame: f64 },
    /// Velocidad: 1.0 es la original.
    Tempo { deck: usize, ratio: f64 },
    /// Empujón momentáneo que se suma a la velocidad.
    Nudge { deck: usize, amount: f64 },
    Gain { deck: usize, gain: f32 },
    Eq { deck: usize, band: Band, gain: f32 },
    Volume { deck: usize, gain: f32 },
    Assign { deck: usize, side: Side },
    Monitor { deck: usize, on: bool },
    /// 0 = todo a la izquierda, 1 = todo a la derecha.
    Crossfader(f32),
    Master(f32),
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
    /// Pico del canal en el último bloque, antes del volumen.
    pub level: AtomicF32,
}

#[derive(Default)]
pub struct Shared {
    pub decks: [DeckState; DECKS],
    pub master_level: [AtomicF32; 2],
    /// Ganancia del limitador: por debajo de 1 está actuando.
    pub limiter: AtomicF32,
    /// Parte del tiempo disponible que gasta el motor (0 a 1).
    pub load: AtomicF32,
}

/// Lado de la interfaz: envía órdenes y lee el estado.
pub struct Remote {
    commands: Producer<Command>,
    waiting: std::collections::VecDeque<Command>,
    retired: Consumer<Arc<Track>>,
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

const FADE_OUT: u32 = 256;
const FADE_IN: u32 = 64;

/// Sonido que se apaga en unos milisegundos tras parar o saltar, para evitar chasquidos.
#[derive(Clone, Copy)]
struct Tail {
    position: f64,
    left: u32,
}

struct Deck {
    track: Option<Arc<Track>>,
    position: f64,
    cue: f64,
    playing: bool,
    previewing: bool,
    tempo: f64,
    nudge: f64,
    fade_in: u32,
    tail: Option<Tail>,
    eq: Eq3,
    bands: [Smooth; 3],
    gain: Smooth,
    volume: Smooth,
    fader: Smooth,
    monitor: Smooth,
    side: Side,
    /// Muestras seguidas en silencio: pasado un momento, el plato no gasta nada.
    silent: u32,
}

/// Lo que tarda de sobra en apagarse el ecualizador.
const SETTLE: u32 = 1 << 15;

impl Deck {
    fn new(rate: f32, side: Side) -> Self {
        Self {
            track: None,
            position: 0.0,
            cue: 0.0,
            playing: false,
            previewing: false,
            tempo: 1.0,
            nudge: 0.0,
            fade_in: 0,
            tail: None,
            eq: Eq3::new(rate as f64),
            bands: [Smooth::new(1.0, rate); 3],
            gain: Smooth::new(1.0, rate),
            volume: Smooth::new(1.0, rate),
            fader: Smooth::new(1.0, rate),
            monitor: Smooth::new(0.0, rate),
            side,
            silent: SETTLE,
        }
    }

    fn start(&mut self) {
        if !self.playing && self.track.is_some() {
            self.playing = true;
            self.fade_in = FADE_IN;
        }
    }

    fn stop(&mut self) {
        if self.playing {
            self.tail = Some(Tail { position: self.position, left: FADE_OUT });
            self.playing = false;
        }
        self.previewing = false;
    }

    fn jump(&mut self, frame: f64) {
        let Some(track) = &self.track else { return };
        if self.playing {
            self.tail = Some(Tail { position: self.position, left: FADE_OUT });
            self.fade_in = FADE_IN;
        }
        self.position = frame.clamp(0.0, track.samples.len() as f64);
    }

    fn cue(&mut self, down: bool) {
        if self.track.is_none() {
            return;
        }
        if !down {
            // Si mientras tanto se pulsó PLAY, `previewing` ya es falso y sigue sonando.
            if self.previewing {
                self.stop();
                self.position = self.cue;
            }
        } else if self.playing {
            self.stop();
            self.position = self.cue;
        } else if (self.position - self.cue).abs() < 1.0 {
            self.start();
            self.previewing = true;
        } else {
            self.cue = self.position;
        }
    }

    /// Siguiente muestra de la pista, sin ecualizar.
    #[inline]
    fn next(&mut self, interp: &Interpolator, device_rate: f64) -> Frame {
        let Some(track) = &self.track else { return [0.0; 2] };
        let step = (self.tempo + self.nudge).max(0.0) * track.sample_rate as f64 / device_rate;
        let mut out = [0.0; 2];
        if self.playing {
            out = interp.read(&track.samples, self.position);
            if self.fade_in > 0 {
                let g = 1.0 - self.fade_in as f32 / FADE_IN as f32;
                out = out.map(|v| v * g);
                self.fade_in -= 1;
            }
            self.position += step;
            if self.position >= track.samples.len() as f64 {
                self.position = track.samples.len() as f64;
                self.playing = false;
                self.previewing = false;
            }
        }
        if let Some(tail) = &mut self.tail {
            let g = tail.left as f32 / FADE_OUT as f32;
            let old = interp.read(&track.samples, tail.position);
            out = [out[0] + old[0] * g, out[1] + old[1] * g];
            tail.position += step;
            tail.left -= 1;
            if tail.left == 0 {
                self.tail = None;
            }
        }
        out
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
    commands: Consumer<Command>,
    retired: Producer<Arc<Track>>,
    shared: Arc<Shared>,
}

impl Engine {
    pub fn new(sample_rate: u32) -> (Self, Remote) {
        let (commands_in, commands) = RingBuffer::new(1024);
        let (retired, retired_out) = RingBuffer::new(64);
        let shared = Arc::new(Shared::default());
        shared.limiter.set(1.0);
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

    fn apply(&mut self, command: Command) {
        match command {
            Command::Load { deck, track } => {
                let d = &mut self.decks[deck];
                d.playing = false;
                d.previewing = false;
                d.tail = None;
                d.position = 0.0;
                d.cue = 0.0;
                d.eq.reset();
                if let Some(old) = d.track.replace(track)
                    && let Err(rtrb::PushError::Full(old)) = self.retired.push(old)
                {
                    // Liberar aquí podría cortar el sonido; es preferible perder esa memoria.
                    std::mem::forget(old);
                }
            }
            Command::Play { deck, on } => {
                let d = &mut self.decks[deck];
                if on {
                    d.start();
                    d.previewing = false;
                } else {
                    d.stop();
                }
            }
            Command::Cue { deck, down } => self.decks[deck].cue(down),
            Command::Seek { deck, frame } => self.decks[deck].jump(frame),
            Command::Tempo { deck, ratio } => self.decks[deck].tempo = ratio.clamp(0.0, 4.0),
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
            Command::Master(gain) => self.master.target = gain,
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
        for frame in out.chunks_mut(channels.max(1)) {
            let mut mix = [0.0f32; 2];
            let mut phones = [0.0f32; 2];
            for (deck, level) in self.decks.iter_mut().zip(&mut levels) {
                let gain = deck.gain.next();
                let gains = [deck.bands[0].next(), deck.bands[1].next(), deck.bands[2].next()];
                let volume = deck.volume.next() * deck.fader.next();
                let monitor = deck.monitor.next();
                if deck.playing || deck.tail.is_some() {
                    deck.silent = 0;
                } else if deck.silent >= SETTLE {
                    continue;
                } else {
                    deck.silent += 1;
                }
                let x = deck.next(&self.interp, self.rate);
                let bands = deck.eq.split(x);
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

        for ((deck, state), level) in self.decks.iter_mut().zip(&self.shared.decks).zip(levels) {
            deck.eq.flush();
            state.position.set(deck.position);
            state.cue.set(deck.cue);
            state.playing.store(deck.playing, Relaxed);
            state.previewing.store(deck.previewing, Relaxed);
            state.level.set(level);
        }
        self.shared.master_level[0].set(master_level[0]);
        self.shared.master_level[1].set(master_level[1]);
        self.shared.limiter.set(self.limiter.gain());
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}
