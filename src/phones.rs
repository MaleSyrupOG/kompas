//! Lleva los auriculares a otro dispositivo de sonido. Cada dispositivo tiene su propio
//! reloj, y ninguno va exactamente a su frecuencia: aquí se corrige la diferencia
//! estirando o encogiendo el sonido una fracción inaudible.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::dsp::{Frame, Interpolator};

/// Lado del motor.
pub struct Line {
    frames: Producer<Frame>,
    /// Muestras que el motor entrega de golpe.
    burst: Arc<AtomicUsize>,
}

impl Line {
    pub fn set_burst(&self, frames: usize) {
        self.burst.store(frames, Relaxed);
    }

    /// Si no cabe, se pierde: el otro dispositivo se ha parado.
    #[inline]
    pub fn push(&mut self, frame: Frame) {
        let _ = self.frames.push(frame);
    }
}

/// Lo más que se acelera o se frena: unas 5 centésimas de semitono.
const REACH: f64 = 0.003;
/// Segundos en los que se corrige un desfase.
const PATIENCE: f64 = 4.0;
/// Segundos que se vigila la reserva antes de cada corrección.
const WATCH: f64 = 0.5;
/// Reserva que queda, además de lo que el motor entrega de una vez.
const SPARE: f64 = 0.005;
const MOST_SPARE: f64 = 0.06;
/// Con más retraso que este no se espera a corregirlo poco a poco: se salta. En silencio
/// no se nota, así que se salta antes.
const LATE: f64 = 0.05;
const LATE_IN_SILENCE: f64 = 0.003;
const FADE: f32 = 0.004;

/// Lado de los auriculares.
pub struct Receiver {
    frames: Consumer<Frame>,
    burst: Arc<AtomicUsize>,
    /// Frecuencia del motor y de este dispositivo.
    from: f64,
    rate: f64,
    interp: Interpolator,
    /// Últimas muestras recibidas, dos veces seguidas para leerlas siempre de corrido.
    recent: [Frame; Interpolator::TAPS * 2],
    newest: usize,
    /// Posición entre dos muestras, de 0 a 1.
    at: f64,
    correction: f64,
    /// Ya hay reserva suficiente y está sonando.
    flowing: bool,
    spare: f64,
    /// Lo menos que ha quedado en la reserva desde la última corrección, y cuánto hace.
    lowest: usize,
    watched: usize,
    /// Lo más fuerte que ha sonado en ese tiempo.
    peak: f32,
    gain: f32,
    last: Frame,
    /// Resto de lo que se cortó, apagándose.
    tail: Frame,
}

/// `rate` es la frecuencia del motor.
pub fn line(rate: u32) -> (Line, Receiver) {
    let (sender, frames) = RingBuffer::new(rate as usize);
    let burst = Arc::new(AtomicUsize::new(0));
    let receiver = Receiver {
        frames,
        burst: burst.clone(),
        from: rate as f64,
        rate: rate as f64,
        interp: Interpolator::new(),
        recent: [[0.0; 2]; Interpolator::TAPS * 2],
        newest: 0,
        at: 0.0,
        correction: 0.0,
        flowing: false,
        spare: SPARE,
        lowest: usize::MAX,
        watched: 0,
        peak: 0.0,
        gain: 0.0,
        last: [0.0; 2],
        tail: [0.0; 2],
    };
    (Line { frames: sender, burst }, receiver)
}

impl Receiver {
    pub fn set_rate(&mut self, rate: u32) {
        self.rate = rate as f64;
    }

    /// Muestras que deben quedar siempre en la reserva.
    fn margin(&self) -> usize {
        self.burst.load(Relaxed) + (self.spare * self.from) as usize
    }

    fn take(&mut self) -> bool {
        let Ok(frame) = self.frames.pop() else { return false };
        self.recent[self.newest] = frame;
        self.recent[self.newest + Interpolator::TAPS] = frame;
        self.newest = (self.newest + 1) % Interpolator::TAPS;
        true
    }

    fn next(&mut self, step: f64) -> Option<Frame> {
        self.at += step;
        while self.at >= 1.0 {
            if !self.take() {
                return None;
            }
            self.at -= 1.0;
        }
        let window = &self.recent[self.newest..self.newest + Interpolator::TAPS];
        Some(self.interp.between(window, self.at))
    }

    /// Rellena `out`, intercalado con `channels` canales por muestra.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        let channels = channels.max(1);
        let count = out.len() / channels;
        let step = self.from / self.rate * (1.0 + self.correction);
        if !self.flowing {
            let wanted = self.margin() + (count as f64 * step).ceil() as usize;
            let ready = self.frames.slots();
            if ready >= wanted {
                self.skip(ready - wanted);
                self.flowing = true;
                (self.correction, self.lowest, self.watched) = (0.0, usize::MAX, 0);
            }
        }
        let rise = 1.0 / (FADE * self.rate as f32);
        for frame in out.chunks_mut(channels) {
            let sound = if self.flowing { self.next(step) } else { None };
            let sound = match sound {
                Some(sound) => {
                    self.gain = (self.gain + rise).min(1.0);
                    sound.map(|v| v * self.gain)
                }
                None => {
                    // Se ha quedado sin reserva: espera a tener más que antes.
                    if self.flowing {
                        self.flowing = false;
                        self.spare = (self.spare * 1.5).min(MOST_SPARE);
                        self.cut();
                    }
                    [0.0; 2]
                }
            };
            self.tail = self.tail.map(|v| if v.abs() < 1e-5 { 0.0 } else { v * 0.985 });
            self.last = [sound[0] + self.tail[0], sound[1] + self.tail[1]];
            self.peak = self.peak.max(self.last[0].abs()).max(self.last[1].abs());
            frame.fill(0.0);
            match frame {
                [only] => *only = (self.last[0] + self.last[1]) * 0.5,
                [l, r, ..] => [*l, *r] = self.last,
                [] => {}
            }
        }
        self.keep_pace(count);
    }

    /// Mira cuánto sobra o falta en la reserva y ajusta la velocidad.
    fn keep_pace(&mut self, count: usize) {
        if !self.flowing {
            return;
        }
        self.lowest = self.lowest.min(self.frames.slots());
        self.watched += count;
        if (self.watched as f64) < WATCH * self.rate {
            return;
        }
        let extra = self.lowest as f64 - self.margin() as f64;
        let late = if self.peak < 1e-4 { LATE_IN_SILENCE } else { LATE };
        if extra > late * self.from {
            self.skip(extra as usize);
            self.correction = 0.0;
            self.cut();
        } else {
            self.correction = (extra / (PATIENCE * self.from)).clamp(-REACH, REACH);
        }
        (self.lowest, self.watched, self.peak) = (usize::MAX, 0, 0.0);
    }

    /// Lo que viene no sigue a lo que sonaba: lo anterior se apaga mientras entra lo nuevo.
    fn cut(&mut self) {
        (self.tail, self.gain) = (self.last, 0.0);
    }

    fn skip(&mut self, count: usize) {
        for _ in 0..count {
            if self.frames.pop().is_err() {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::PI;

    /// Dos dispositivos simulados: cada uno pide un bloque cuando le toca según su reloj,
    /// con algo de imprecisión. Devuelve lo que suena en los auriculares.
    fn run(main: (f64, usize), phones: (f64, usize), nominal: (u32, u32), seconds: f64, stall: Option<(f64, f64)>) -> Vec<f32> {
        let (mut line, mut receiver) = line(nominal.0);
        receiver.set_rate(nominal.1);
        let (mut made, mut played) = (0usize, 0usize);
        let mut heard = Vec::new();
        let mut noise = 1u32;
        let mut jitter = || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 16) as f64 / 65536.0 * 0.002
        };
        let (mut next_main, mut next_phones) = (0.0, 0.0035);
        while played as f64 / phones.0 < seconds {
            if next_main <= next_phones {
                line.set_burst(main.1);
                for i in made..made + main.1 {
                    let v = (2.0 * PI * 440.0 * i as f64 / nominal.0 as f64).sin() * 0.5;
                    line.push([v as f32; 2]);
                }
                made += main.1;
                next_main = made as f64 / main.0 + jitter();
                if let Some((at, long)) = stall.filter(|(at, _)| next_main > *at && next_main < at + 0.02) {
                    next_main = at + long;
                }
            } else {
                let mut out = vec![0.0; phones.1 * 2];
                receiver.render(&mut out, 2);
                heard.extend(out.chunks(2).map(|f| f[0]));
                played += phones.1;
                next_phones = played as f64 / phones.0 + jitter() + 0.0035;
            }
        }
        heard
    }

    /// Mayor salto entre muestras seguidas, y silencio más largo tras empezar.
    fn faults(heard: &[f32]) -> (f32, usize) {
        let start = heard.iter().position(|v| v.abs() > 0.1).expect("no suena");
        let jump = heard[start..].windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let gap = heard[start..].split(|v| v.abs() > 0.02).map(<[f32]>::len).max().unwrap_or(0);
        (jump, gap)
    }

    #[test]
    fn dos_relojes_distintos_no_cortan_el_sonido() {
        // Un tono de 440 Hz y amplitud 0,5 sube como mucho 0,032 por muestra.
        for (main, phones, nominal) in [
            ((48_000.0, 480), (48_000.0 * 1.0002, 480), (48_000, 48_000)),
            ((48_000.0, 480), (44_100.0 * 0.9997, 441), (48_000, 44_100)),
            ((44_100.0, 441), (48_000.0 * 1.0003, 1056), (44_100, 48_000)),
            ((48_000.0, 1024), (48_000.0 * 0.9998, 128), (48_000, 48_000)),
        ] {
            let heard = run(main, phones, nominal, 180.0, None);
            let (jump, gap) = faults(&heard);
            assert!(jump < 0.036 && gap < 6, "{main:?} {phones:?}: salto {jump}, hueco {gap}");
        }
    }

    #[test]
    fn el_retraso_no_crece_y_se_recupera_de_un_paron() {
        assert!(delay(0.1, 6050) < 2400);
        // En silencio, enseguida.
        assert!(delay(0.0, 6050) < 1500);
    }

    /// Lo más que llega a esperar una muestra, dos segundos después de ese bloque.
    fn delay(level: f32, after: usize) -> usize {
        let (mut line, mut receiver) = line(48_000);
        line.set_burst(480);
        let mut out = [0.0; 960];
        let mut worst = 0;
        for block in 0..18_000 {
            // Los auriculares van un poco lentos y, al minuto, se paran medio segundo.
            for _ in 0..480 {
                line.push([level; 2]);
            }
            if block % 3001 != 0 && !(6000..6050).contains(&block) {
                receiver.render(&mut out, 2);
            }
            if block > after + 200 {
                worst = worst.max(receiver.frames.slots());
            }
        }
        worst
    }

    #[test]
    fn si_el_motor_se_para_calla_sin_chasquido_y_luego_sigue() {
        let heard = run((48_000.0, 480), (48_000.0, 480), (48_000, 48_000), 6.0, Some((3.0, 0.2)));
        let (jump, gap) = faults(&heard);
        assert!(jump < 0.036, "salto {jump}");
        assert!((4_000..14_000).contains(&gap), "hueco de {gap} muestras");
        // Un parón largo de los auriculares obliga a saltar: tampoco da un chasquido.
        let (mut line, mut receiver) = line(48_000);
        line.set_burst(480);
        let mut heard2 = Vec::new();
        for block in 0..300 {
            for i in 0..480 {
                let v = (2.0 * PI * 440.0 * (block * 480 + i) as f64 / 48_000.0).sin() * 0.5;
                line.push([v as f32; 2]);
            }
            if !(100..110).contains(&block) {
                let mut out = [0.0; 960];
                receiver.render(&mut out, 2);
                heard2.extend(out.chunks(2).map(|f| f[0]));
            }
        }
        assert!(faults(&heard2).0 < 0.045, "salto {}", faults(&heard2).0);
        assert!(receiver.frames.slots() < 1500);
        assert!(heard[heard.len() - 4800..].iter().fold(0.0f32, |a, v| a.max(*v)) > 0.49);
    }
}
