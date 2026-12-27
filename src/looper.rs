//! Grabadora de bucles: graba a tiempo unos golpes de la mezcla, de los auriculares o de un
//! canal, los repite y deja sumar capas encima. La última capa se puede quitar y volver a poner.
//!
//! La interfaz reserva la memoria antes de grabar y la libera después: aquí no se reserva nada.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

use rtrb::Producer;

use crate::{
    dsp::{Frame, Interpolator, Smooth},
    engine::{AtomicF32, DECKS},
    fx::Beat,
};

/// Golpes que puede durar un bucle.
pub const BEATS: [u32; 4] = [4, 8, 16, 32];
/// Trozos en los que se resume la onda para dibujarla.
pub const PEAKS: usize = 128;

/// Muestras recientes que se guardan siempre: si se pulsa tarde, se graba desde el golpe.
const HISTORY: usize = 1 << 16;
/// Fundido entre el final del bucle y lo que sonaba justo antes de su principio.
const SEAM: usize = 512;
/// Fundido al cambiar de sitio o al dejar una capa a medias.
const FADE: usize = 256;
/// La capa nueva se escribe esto por detrás de lo que se lee, para no oírse a sí misma.
const BEHIND: usize = 64;
/// Muestras que se copian de una vez en los trabajos largos.
const CHUNK: usize = 4096;

/// De dónde se graba.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Source {
    #[default]
    Main,
    /// Los canales con los auriculares encendidos.
    Phones,
    /// Un canal, antes de su volumen.
    Deck(usize),
}

impl Source {
    pub fn all() -> impl Iterator<Item = Self> {
        [Self::Main, Self::Phones].into_iter().chain((0..DECKS).map(Self::Deck))
    }
}

/// Memoria de un bucle: lo grabado y la última capa.
pub struct Reel {
    base: Box<[Frame]>,
    layer: Box<[Frame]>,
}

impl Reel {
    pub fn new(frames: usize) -> Self {
        let make = || {
            let mut frames = vec![[0.0; 2]; frames].into_boxed_slice();
            // El sistema no entrega la memoria hasta que se usa, y eso no debe pasar mientras suena.
            std::hint::black_box(&mut frames).fill([0.0; 2]);
            frames
        };
        Self { base: make(), layer: make() }
    }

    /// Para tantos golpes a ese tempo, con holgura por si cambia mientras se graba.
    pub fn for_beats(beats: u32, bpm: f64, rate: u32) -> Self {
        Self::new((beats as f64 * 60.0 / bpm.max(30.0) * rate as f64 * 1.25) as usize + SEAM * 4)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Stage {
    #[default]
    Empty,
    /// Espera al golpe en el que empieza a grabar.
    Waiting,
    Recording,
    Ready,
}

impl Stage {
    const ALL: [Self; 4] = [Self::Empty, Self::Waiting, Self::Recording, Self::Ready];
}

/// Lo que ve la interfaz.
pub struct LooperState {
    stage: AtomicUsize,
    pub playing: AtomicBool,
    /// Se está sumando una capa.
    pub dubbing: AtomicBool,
    /// Hay una última capa, y suena.
    pub layered: AtomicBool,
    pub undone: AtomicBool,
    /// Parte de la vuelta por la que va, de 0 a 1.
    pub position: AtomicF32,
    pub beats: AtomicF32,
    /// Muestras de una vuelta y su frecuencia.
    pub frames: AtomicUsize,
    pub rate: AtomicF32,
    pub peaks: [AtomicF32; PEAKS],
}

impl Default for LooperState {
    fn default() -> Self {
        Self {
            stage: AtomicUsize::new(0),
            playing: AtomicBool::default(),
            dubbing: AtomicBool::default(),
            layered: AtomicBool::default(),
            undone: AtomicBool::default(),
            position: AtomicF32::default(),
            beats: AtomicF32::default(),
            frames: AtomicUsize::default(),
            rate: AtomicF32::default(),
            peaks: std::array::from_fn(|_| AtomicF32::default()),
        }
    }
}

impl LooperState {
    pub fn stage(&self) -> Stage {
        Stage::ALL[self.stage.load(Relaxed).min(3)]
    }
}

/// Vuelta en la que se escribe una capa.
struct Lap {
    /// Muestra del bucle en la que empezó y cuántas lleva escritas.
    from: usize,
    done: usize,
    /// Lo que ha avanzado la lectura desde que empezó.
    travel: f64,
    /// Entra sonido. Si no, solo queda terminar de pasar la capa anterior a la base.
    open: bool,
    /// Volumen de la capa anterior al empezar esta.
    old: f32,
}

impl Lap {
    fn close(&mut self, reel: &mut Reel, length: usize) {
        if !std::mem::replace(&mut self.open, false) {
            return;
        }
        let count = FADE.min(self.done);
        for i in 0..count {
            let slot = &mut reel.layer[(self.from + self.done - count + i) % length];
            let gain = 1.0 - (i + 1) as f32 / count as f32;
            *slot = slot.map(|v| v * gain);
        }
    }
}

pub struct Looper {
    rate: f64,
    pub source: Source,
    history: Box<[Frame]>,
    /// Muestras recibidas desde el principio.
    now: u64,
    reel: Option<Reel>,
    stage: Stage,
    /// Golpe en el que empieza la vuelta, y los que dura.
    origin: f64,
    beats: f64,
    /// Primera muestra del bucle, contada como `now`.
    start: u64,
    length: usize,
    written: usize,
    /// Frecuencia a la que se grabó.
    recorded: f64,
    /// Lo que sonaba justo antes de empezar a grabar.
    lead: Box<[Frame; SEAM]>,
    at: f64,
    /// Lectura anterior, apagándose tras un cambio de sitio, y lo que le queda.
    leaving: (f64, usize),
    playing: bool,
    mix: f32,
    dry: Smooth,
    wet: Smooth,
    layered: bool,
    layer: Smooth,
    undone: bool,
    lap: Option<Lap>,
    /// Se ha pedido otra capa antes de terminar con la anterior.
    again: bool,
    /// Se borra en cuanto deje de oírse.
    deleting: bool,
    export: Option<(Producer<Frame>, usize)>,
    peaks: [[f32; PEAKS]; 2],
}

/// Lo que hay que liberar fuera del hilo de audio.
pub enum Spent {
    Reel(#[allow(dead_code)] Reel),
    Export(#[allow(dead_code)] Producer<Frame>),
}

impl Looper {
    pub fn new(rate: f64) -> Self {
        let smooth = |v| Smooth::new(v, rate as f32);
        Self {
            rate,
            source: Source::Main,
            history: vec![[0.0; 2]; HISTORY].into(),
            now: 0,
            reel: None,
            stage: Stage::Empty,
            origin: 0.0,
            beats: 4.0,
            start: 0,
            length: 0,
            written: 0,
            recorded: rate,
            lead: Box::new([[0.0; 2]; SEAM]),
            at: 0.0,
            leaving: (0.0, 0),
            playing: false,
            mix: 0.5,
            dry: smooth(1.0),
            wet: smooth(0.0),
            layered: false,
            layer: smooth(1.0),
            undone: false,
            lap: None,
            again: false,
            deleting: false,
            export: None,
            peaks: [[0.0; PEAKS]; 2],
        }
    }

    /// La tarjeta va a otra frecuencia. El bucle sigue, y lo que se estuviera grabando se pierde.
    pub fn set_rate(&mut self, rate: f64) {
        self.rate = rate;
        self.history.fill([0.0; 2]);
        for smooth in [&mut self.dry, &mut self.wet, &mut self.layer] {
            *smooth = Smooth::new(smooth.target, rate as f32);
        }
        if matches!(self.stage, Stage::Waiting | Stage::Recording) {
            self.deleting = true;
        }
        self.close_lap();
    }

    /// No hay nada grabado ni grabándose: hace falta un carrete para empezar.
    pub fn is_empty(&self) -> bool {
        self.stage == Stage::Empty || self.deleting
    }

    /// Suena algo del bucle.
    pub fn sounding(&self) -> bool {
        !self.wet.is_off()
    }

    /// Pulsar REC: empieza a grabar en `reel`, suma una capa o deja de sumarla.
    pub fn record(&mut self, reel: Option<Reel>, beats: u32, beat: Beat) -> Option<Reel> {
        if !self.is_empty() {
            match (self.stage, &mut self.lap) {
                // La primera vuelta a medias no sirve de nada.
                (Stage::Waiting | Stage::Recording, _) => self.delete(),
                (_, Some(lap)) if lap.open => self.close_lap(),
                (_, Some(_)) => self.again ^= true,
                (_, None) => {
                    self.play(true);
                    self.open_lap();
                }
            }
            return reel;
        }
        let Some(reel) = reel else { return None };
        self.beats = beats.max(1) as f64;
        self.origin = beat.at.round();
        // Si se pulsa un poco tarde, el principio ya ha sonado y está en la reserva.
        let mut late = ((beat.at - self.origin) / beat.step()).round();
        if late > ((HISTORY - SEAM * 2) as u64).min(self.now) as f64 {
            self.origin += 1.0;
            late = ((beat.at - self.origin) / beat.step()).round();
        }
        self.start = (self.now as i64 - late as i64).max(0) as u64;
        self.length = (self.beats / beat.step()) as usize;
        (self.stage, self.written, self.recorded) = (Stage::Waiting, 0, self.rate);
        (self.layered, self.undone, self.again, self.lap, self.deleting) = (false, false, false, None, false);
        self.layer = Smooth::new(1.0, self.rate as f32);
        self.peaks = [[0.0; PEAKS]; 2];
        if let Some((_, done)) = &mut self.export {
            // Copiaba el anterior: ya no hay nada que copiar.
            *done = usize::MAX;
        }
        self.playing = false;
        self.set_gains();
        self.reel.replace(reel)
    }

    pub fn play(&mut self, on: bool) {
        self.playing = on && self.stage == Stage::Ready && !self.deleting;
        self.set_gains();
    }

    /// 0 es solo la mezcla y 1, solo el bucle.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix = mix.clamp(0.0, 1.0);
        self.set_gains();
    }

    fn set_gains(&mut self) {
        let (wet, dry) = (self.mix * std::f32::consts::FRAC_PI_2).sin_cos();
        (self.dry.target, self.wet.target) = match self.playing {
            // El coseno deja en el extremo un resto diminuto.
            true => (if self.mix >= 1.0 { 0.0 } else { dry }, wet),
            false => (1.0, 0.0),
        };
    }

    /// Quita la última capa o la vuelve a poner.
    pub fn undo(&mut self) {
        if self.layered {
            self.close_lap();
            self.undone ^= true;
            self.layer.target = if self.undone { 0.0 } else { 1.0 };
        }
    }

    pub fn delete(&mut self) {
        if self.stage != Stage::Empty {
            self.deleting = true;
            self.playing = false;
            self.set_gains();
        }
    }

    /// Copia el bucle entero en `out`, poco a poco.
    pub fn copy_to(&mut self, out: Producer<Frame>) -> Option<Spent> {
        if self.stage != Stage::Ready {
            return Some(Spent::Export(out));
        }
        self.export.replace((out, 0)).map(|(old, _)| Spent::Export(old))
    }

    fn open_lap(&mut self) {
        self.again = false;
        let old = if self.layered { self.layer.next() } else { 0.0 };
        // La lectura puede ir entre dos muestras: la capa empieza en la primera.
        let from = self.at.floor() as usize % self.length;
        self.remember_lead(self.now.saturating_sub(BEHIND as u64));
        self.lap = Some(Lap { from: (from + self.length - BEHIND) % self.length, done: 0, travel: self.at.fract() + BEHIND as f64, open: true, old });
        self.layer = Smooth::new(1.0, self.rate as f32);
        self.peaks[0] = std::array::from_fn(|i| self.peaks[0][i].max(if old > 0.5 { self.peaks[1][i] } else { 0.0 }));
        self.peaks[1] = [0.0; PEAKS];
        (self.layered, self.undone) = (true, false);
    }

    /// Deja de sumar sonido. Lo último que ha entrado se apaga para que no haga un chasquido.
    fn close_lap(&mut self) {
        if let (Some(lap), Some(reel)) = (&mut self.lap, &mut self.reel) {
            lap.close(reel, self.length);
        }
    }

    fn remember_lead(&mut self, start: u64) {
        for (i, slot) in self.lead.iter_mut().enumerate() {
            let at = (start + i as u64).checked_sub(SEAM as u64);
            *slot = at.map_or([0.0; 2], |at| self.history[at as usize % HISTORY]);
        }
    }

    fn mark_peak(peaks: &mut [f32; PEAKS], at: usize, length: usize, x: Frame) {
        let slot = &mut peaks[(at * PEAKS / length.max(1)).min(PEAKS - 1)];
        *slot = slot.max(x[0].abs()).max(x[1].abs());
    }

    /// Valor de una muestra del bucle con su última capa.
    #[inline]
    fn value(reel: &Reel, lap: Option<&Lap>, length: usize, layer: f32, at: usize) -> Frame {
        let new = lap.is_none_or(|lap| (at + length - lap.from) % length < lap.done);
        let gain = match lap {
            Some(lap) if !new => lap.old,
            _ => layer,
        };
        let (base, layer) = (reel.base[at], reel.layer[at]);
        [base[0] + layer[0] * gain, base[1] + layer[1] * gain]
    }

    fn read(&self, reel: &Reel, interp: &Interpolator, layer: f32, at: f64) -> Frame {
        let value = |i: usize| Self::value(reel, self.lap.as_ref(), self.length, layer, i % self.length);
        let whole = at.floor();
        let first = whole as usize + self.length;
        if at == whole {
            return value(first);
        }
        let window: [Frame; Interpolator::TAPS] =
            std::array::from_fn(|tap| value(first + tap + 1 - Interpolator::TAPS / 2));
        interp.between(&window, at - whole)
    }

    /// Un tramo: `input` es lo que se graba y `main`, la mezcla, donde se suma el bucle.
    pub fn process(&mut self, interp: &Interpolator, beat: Beat, input: &[Frame], main: &mut [Frame]) -> Option<Spent> {
        for (i, x) in input.iter().enumerate() {
            self.history[(self.now + i as u64) as usize % HISTORY] = *x;
        }
        let before = self.now;
        self.now += input.len() as u64;
        if self.stage == Stage::Empty {
            return None;
        }
        match self.stage {
            Stage::Ready => self.repeat(interp, beat, main),
            _ => self.take(beat, before),
        }
        if self.deleting && self.wet.is_off() && self.leaving.1 == 0 {
            (self.stage, self.deleting, self.lap, self.layered) = (Stage::Empty, false, None, false);
            // Lo que se estuviera copiando se queda sin origen; el carrete, en la próxima vuelta.
            if let Some((out, _)) = self.export.take() {
                (self.stage, self.deleting) = (Stage::Waiting, true);
                return Some(Spent::Export(out));
            }
            return self.reel.take().map(Spent::Reel);
        }
        self.send_copy()
    }

    /// Primera vuelta: copia de la reserva desde el golpe en el que empieza.
    fn take(&mut self, beat: Beat, before: u64) {
        if self.deleting || self.now <= self.start {
            return;
        }
        let Some(mut reel) = self.reel.take() else { return };
        if self.stage == Stage::Waiting {
            self.stage = Stage::Recording;
            self.remember_lead(self.start);
        }
        // Termina en su golpe, aunque el tempo haya cambiado por el camino.
        let left = (self.origin + self.beats - beat.at) / beat.step();
        let end = (before as f64 + left).round().max(self.start as f64 + SEAM as f64 * 2.0) as u64;
        let end = ((end - self.start) as usize).min(reel.base.len());
        let ready = (self.now - self.start) as usize;
        let last = ready >= end;
        let until = if last { end } else { ready.min(self.written + CHUNK) };
        for i in self.written..until {
            let x = self.history[(self.start + i as u64) as usize % HISTORY];
            reel.base[i] = x;
            Self::mark_peak(&mut self.peaks[0], i, self.length, x);
        }
        self.written = until;
        if last {
            self.length = end;
            // El final se funde con lo que sonaba antes del principio: así el primer golpe
            // de cada vuelta entra entero.
            for (i, lead) in self.lead.iter().enumerate() {
                let slot = &mut reel.base[end - SEAM + i];
                *slot = blend(*slot, *lead, (i + 1) as f32 / SEAM as f32);
            }
            self.stage = Stage::Ready;
            self.playing = true;
            self.set_gains();
            let next = Beat { at: beat.at + (self.now - before) as f64 * beat.step, step: beat.step };
            self.at = self.target(next).round() % self.length as f64;
        }
        self.reel = Some(reel);
    }

    /// Muestra del bucle que toca en ese golpe.
    fn target(&self, beat: Beat) -> f64 {
        ((beat.at - self.origin) / self.beats).rem_euclid(1.0) * self.length as f64
    }

    fn repeat(&mut self, interp: &Interpolator, beat: Beat, main: &mut [Frame]) {
        let Some(mut reel) = self.reel.take() else { return };
        let length = self.length as f64;
        let mut step = beat.step() * length / self.beats;
        let error = self.target(beat) - self.at;
        let error = error - (error / length).round() * length;
        if error.abs() > (0.03 * length / self.beats).max(32.0) {
            if let Some(lap) = &mut self.lap {
                lap.close(&mut reel, self.length);
            }
            self.leaving = (self.at, FADE);
            self.at = self.target(beat).round() % length;
            if (step - 1.0).abs() < 1e-4 {
                step = 1.0;
            }
        } else if (step - 1.0).abs() < 1e-4 && error.abs() < 1.5 {
            // Al tempo al que se grabó se leen las muestras tal cual, sin interpolar.
            self.at = self.at.round() % length;
            step = 1.0;
        } else {
            // Una diferencia pequeña se recupera poco a poco.
            step *= 1.0 + (error / (0.1 * self.rate)).clamp(-0.003, 0.003);
        }
        for out in main.iter_mut() {
            let (dry, wet, layer) = (self.dry.next(), self.wet.next(), self.layer.next());
            if wet != 0.0 || dry != 1.0 {
                let mut x = self.read(&reel, interp, layer, self.at);
                if self.leaving.1 > 0 {
                    let old = self.read(&reel, interp, layer, self.leaving.0);
                    x = blend(x, old, self.leaving.1 as f32 / FADE as f32);
                }
                *out = [out[0] * dry + x[0] * wet, out[1] * dry + x[1] * wet];
            }
            self.at += step;
            if self.at >= length {
                self.at -= length;
            }
            if self.leaving.1 > 0 {
                self.leaving = ((self.leaving.0 + step) % length, self.leaving.1 - 1);
            }
        }
        self.write_layer(&mut reel, step, step * main.len() as f64);
        self.reel = Some(reel);
        if self.lap.is_none() && self.again {
            self.open_lap();
        }
    }

    /// Pasa la capa anterior a la base y deja en su sitio lo que entra.
    fn write_layer(&mut self, reel: &mut Reel, step: f64, advanced: f64) {
        let Some(lap) = &mut self.lap else { return };
        let until = if lap.open {
            lap.travel += advanced;
            (lap.travel.floor() as usize).saturating_sub(BEHIND).min(self.length)
        } else {
            (lap.done + CHUNK).min(self.length)
        };
        for i in lap.done..until {
            let at = (lap.from + i) % self.length;
            let mut x = [0.0; 2];
            if lap.open {
                // Lo que entraba cuando la lectura pasó por aquí.
                let ago = (lap.travel - i as f64) / step;
                let whole = ago.ceil();
                let first = self.now.saturating_sub(whole as u64);
                let a = self.history[first as usize % HISTORY];
                x = if whole == ago { a } else { blend(a, self.history[(first + 1) as usize % HISTORY], (whole - ago) as f32) };
            }
            if let Some(tail) = (i + SEAM).checked_sub(self.length) {
                x = blend(x, self.lead[tail], (tail + 1) as f32 / SEAM as f32);
            }
            let old = reel.layer[at];
            let base = &mut reel.base[at];
            *base = [base[0] + old[0] * lap.old, base[1] + old[1] * lap.old];
            reel.layer[at] = x;
            Self::mark_peak(&mut self.peaks[1], at, self.length, x);
        }
        lap.done = until;
        if lap.done == self.length {
            self.lap = None;
        }
    }

    fn send_copy(&mut self) -> Option<Spent> {
        if self.lap.is_some() || self.stage != Stage::Ready {
            return None;
        }
        let (reel, (out, done)) = (self.reel.as_ref()?, self.export.as_mut()?);
        let until = done.saturating_add(CHUNK * 2).min(self.length);
        let layer = if self.layered { self.layer.target } else { 0.0 };
        while *done < until && out.push(Self::value(reel, None, self.length, layer, *done)).is_ok() {
            *done += 1;
        }
        if *done < self.length && !out.is_abandoned() {
            return None;
        }
        self.export.take().map(|(out, _)| Spent::Export(out))
    }

    pub fn show(&self, state: &LooperState) {
        let stage = if self.deleting { Stage::Empty } else { self.stage };
        state.stage.store(stage as usize, Relaxed);
        if stage == Stage::Empty {
            state.playing.store(false, Relaxed);
            state.dubbing.store(false, Relaxed);
            state.layered.store(false, Relaxed);
            return;
        }
        state.playing.store(self.playing, Relaxed);
        state.dubbing.store(self.again || self.lap.as_ref().is_some_and(|lap| lap.open), Relaxed);
        state.layered.store(self.layered, Relaxed);
        state.undone.store(self.undone, Relaxed);
        let at = if stage == Stage::Ready { self.at } else { self.written as f64 };
        state.position.set((at / self.length.max(1) as f64) as f32);
        state.beats.set(self.beats as f32);
        state.frames.store(self.length, Relaxed);
        state.rate.set(self.recorded as f32);
        let layer = if self.layered && !self.undone { 1.0 } else { 0.0 };
        for (slot, (base, top)) in state.peaks.iter().zip(self.peaks[0].iter().zip(&self.peaks[1])) {
            slot.set(base.max(top * layer));
        }
    }
}

/// Mezcla de dos muestras: 0 es `a` y 1, `b`.
fn blend(a: Frame, b: Frame, t: f32) -> Frame {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f64 = 48_000.0;
    /// 120 golpes por minuto.
    const PACE: f64 = 2.0 / RATE;
    const BEAT: usize = 24_000;
    const SLICE: usize = 128;

    struct Rig {
        looper: Looper,
        interp: Interpolator,
        beat: f64,
        step: f64,
        n: usize,
        input: Box<dyn Fn(usize) -> f32>,
    }

    impl Rig {
        /// Empieza en el golpe `beat` y oye solo el bucle.
        fn new(beat: f64, input: impl Fn(usize) -> f32 + 'static) -> Self {
            let mut looper = Looper::new(RATE);
            looper.set_mix(1.0);
            Self { looper, interp: Interpolator::new(), beat, step: PACE, n: 0, input: Box::new(input) }
        }

        fn run(&mut self, frames: usize) -> Vec<f32> {
            let mut out = Vec::new();
            while out.len() < frames {
                let count = SLICE.min(frames - out.len());
                let input: Vec<Frame> = (0..count).map(|i| [(self.input)(self.n + i); 2]).collect();
                let mut main = input.clone();
                let beat = Beat { at: self.beat, step: self.step };
                self.looper.process(&self.interp, beat, &input, &mut main);
                self.beat += self.step * count as f64;
                self.n += count;
                out.extend(main.iter().map(|x| x[0]));
            }
            out
        }

        fn rec(&mut self) {
            let beat = Beat { at: self.beat, step: self.step };
            let reel = self.looper.is_empty().then(|| Reel::for_beats(4, self.step * RATE * 60.0, RATE as u32));
            self.looper.record(reel, 4, beat);
        }
    }

    /// Ruido repetible, distinto en cada muestra.
    fn noise(n: usize) -> f32 {
        let x = (n as u32 ^ 0x5bd1).wrapping_mul(0x9E37_79B1);
        ((x ^ x >> 15).wrapping_mul(0x85EB_CA77) >> 16) as f32 / 65536.0 - 0.5
    }

    fn sine(hz: f64) -> impl Fn(usize) -> f32 {
        move |n| ((n as f64 * hz / RATE * std::f64::consts::TAU).sin() * 0.4) as f32
    }

    fn jump(x: &[f32]) -> f32 {
        x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn repite_justo_lo_grabado_desde_el_golpe_aunque_se_pulse_tarde_o_pronto() {
        // Se pulsa 0,1 s después del golpe 8, que cae en la muestra 24000; o 0,1 s antes.
        for press in [BEAT + 4800, BEAT - 4800] {
            let mut rig = Rig::new(7.0, noise);
            rig.run(press);
            rig.rec();
            rig.run(BEAT * 5 - press + 4800);
            assert_eq!((rig.looper.stage, rig.looper.length), (Stage::Ready, BEAT * 4));
            let from = rig.n;
            let heard = rig.run(BEAT * 9);
            for (i, x) in heard.iter().enumerate() {
                let at = (from + i - BEAT) % (BEAT * 4);
                if at < BEAT * 4 - SEAM {
                    assert!((x - noise(BEAT + at)).abs() < 1e-5, "muestra {i}: {x}");
                }
            }
        }
    }

    #[test]
    fn la_capa_se_suma_se_quita_y_vuelve() {
        let mut rig = Rig::new(0.0, |n| if n < BEAT * 6 { noise(n) } else { 0.25 * noise(n + 77) });
        rig.run(1000);
        rig.rec();
        rig.run(BEAT * 7 + 333);
        rig.rec();
        assert!(rig.looper.lap.is_some());
        // La capa empieza un poco antes de pulsar.
        let first = rig.n - BEHIND;
        rig.run(BEAT * 4 + 1000);
        assert!(rig.looper.lap.is_none(), "la capa dura una vuelta");
        let base = |n: usize| noise(n % (BEAT * 4));
        let top = |n: usize| 0.25 * noise(first + (n - first) % (BEAT * 4) + 77);
        let check = |rig: &mut Rig, layer: f32| {
            rig.run(4800);
            let from = rig.n;
            for (i, x) in rig.run(BEAT * 5).iter().enumerate() {
                let n = from + i;
                let seams = [n % (BEAT * 4), (n - first) % (BEAT * 4)];
                if seams.iter().all(|at| *at < BEAT * 4 - SEAM) {
                    let wanted = base(n) + layer * top(n);
                    assert!((x - wanted).abs() < 1e-4, "muestra {n}: {x} en vez de {wanted}");
                }
            }
        };
        check(&mut rig, 1.0);
        rig.looper.undo();
        check(&mut rig, 0.0);
        rig.looper.undo();
        check(&mut rig, 1.0);
        // Otra capa encima de una quitada: la quitada no vuelve.
        rig.looper.undo();
        rig.input = Box::new(|_| 0.0);
        rig.run(4800);
        rig.rec();
        rig.run(BEAT * 5);
        check(&mut rig, 0.0);
    }

    #[test]
    fn no_hace_chasquidos() {
        // Un tono que no encaja en la vuelta: todo lo brusco sería un fallo.
        let mut rig = Rig::new(0.3, sine(313.7));
        rig.run(5000);
        rig.rec();
        let smooth = jump(&(0..2000).map(sine(313.7)).collect::<Vec<_>>());
        let check = |rig: &mut Rig, what: &str, frames: usize| {
            let worst = jump(&rig.run(frames));
            assert!(worst < smooth * 6.0, "{what}: {worst} frente a {smooth}");
        };
        check(&mut rig, "grabar y repetir", BEAT * 13);
        rig.input = Box::new(sine(501.3));
        check(&mut rig, "cambio de entrada", BEAT);
        rig.rec();
        check(&mut rig, "capa", BEAT);
        rig.rec();
        check(&mut rig, "capa a medias", BEAT * 9);
        rig.looper.undo();
        check(&mut rig, "quitar la capa", BEAT);
        rig.beat += 0.4;
        check(&mut rig, "cambio de golpe", BEAT);
        rig.looper.play(false);
        rig.looper.play(true);
        check(&mut rig, "pausa", BEAT);
        rig.looper.delete();
        check(&mut rig, "borrar", BEAT);
        assert_eq!(rig.looper.stage, Stage::Empty);
        assert!(!rig.looper.sounding());
    }

    #[test]
    fn sigue_el_tempo_y_el_golpe() {
        let mut rig = Rig::new(0.0, |n| if n % BEAT < 200 { 0.8 } else { 0.0 });
        rig.run(100);
        rig.rec();
        rig.run(BEAT * 4 + 300);
        rig.input = Box::new(|_| 0.0);
        rig.step = PACE * 1.1;
        rig.run(BEAT * 4);
        let from = rig.beat;
        let heard = rig.run(BEAT * 4);
        let hits: Vec<usize> = (1..heard.len()).filter(|i| heard[*i] > 0.4 && heard[i - 1] <= 0.4).collect();
        assert_eq!(hits.len(), 4 + usize::from(from.ceil() + 4.0 < rig.beat), "{hits:?}");
        for hit in hits {
            let beat = from + hit as f64 * rig.step;
            assert!((beat - beat.round()).abs() < 0.0005, "el golpe cae en {beat}");
        }
    }

    #[test]
    fn se_copia_entero_con_su_capa() {
        let mut rig = Rig::new(0.0, |n| if n < BEAT * 4 { noise(n) } else { 0.1 });
        rig.rec();
        rig.run(BEAT * 4 + 128);
        rig.rec();
        rig.run(128);
        let state = LooperState::default();
        rig.looper.show(&state);
        let (out, mut copy) = rtrb::RingBuffer::new(state.frames.load(Relaxed));
        assert!(rig.looper.copy_to(out).is_none());
        // Espera a que termine la capa.
        rig.run(BEAT * 6);
        assert_eq!(copy.slots(), BEAT * 4);
        for n in 0..BEAT * 4 - SEAM {
            let x = copy.pop().unwrap()[0];
            assert!((x - noise(n) - 0.1).abs() < 0.11, "muestra {n}");
        }
        assert!(copy.is_abandoned());
        assert!(state.peaks.iter().all(|p| p.get() > 0.3));
    }
}
