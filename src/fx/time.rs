//! Efectos que juegan con lo que ha sonado antes: ecos, repeticiones y tono.

use std::f32::consts::{PI, TAU};

use super::{Beat, Grab, Slot, choose};
use crate::dsp::Frame;

/// Ecos en golpes que se pueden elegir.
pub(super) const TIMES: [f32; 6] = [0.125, 0.25, 0.375, 0.5, 0.75, 1.0];

/// Trozos que reordena Slicer: cuántos hacia atrás se lee en cada paso.
const SLICES: [[u8; 16]; 8] = [
    [0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1],
    [0, 0, 2, 2, 0, 0, 2, 2, 0, 0, 2, 2, 0, 1, 2, 3],
    [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3],
    [0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 2, 0, 1, 0, 1],
    [0, 0, 1, 3, 0, 2, 0, 3, 0, 0, 1, 3, 0, 2, 4, 3],
    [2, 0, 1, 2, 4, 2, 0, 1, 2, 0, 1, 2, 4, 5, 6, 7],
    [1, 3, 5, 7, 1, 3, 5, 7, 1, 3, 5, 7, 1, 3, 5, 7],
    [0, 1, 2, 3, 4, 5, 6, 7, 0, 1, 2, 3, 0, 1, 0, 1],
];

/// Ventana que, sumada a la misma desplazada media vuelta, da siempre 1.
#[inline]
pub(super) fn window(phase: f32) -> f32 {
    (PI * phase).sin().powi(2)
}

impl Slot {
    /// Lo que suena leyendo la memoria con dos cabezales que se relevan. `ratio` es la
    /// velocidad de lectura, `length`, las muestras que recorre cada uno, y `from`, desde cuántas
    /// muestras atrás.
    #[inline]
    pub(super) fn heads(&mut self, ratio: f32, length: f32, from: f32) -> Frame {
        self.head = (self.head + (1.0 - ratio) / length).rem_euclid(1.0);
        let other = (self.head + 0.5).fract();
        let (a, b) = (self.line.read(from + self.head * length), self.line.read(from + other * length));
        let (g, h) = (window(self.head), window(other));
        [0, 1].map(|c| a[c] * g + b[c] * h)
    }

    /// Volumen de lo que suena: sube al momento y baja despacio.
    #[inline]
    pub(super) fn loud(&mut self, x: &Frame, fall: f32) -> f32 {
        let peak = x[0].abs().max(x[1].abs());
        self.level = peak.max(self.level * fall);
        self.level
    }

    /// Eco de cinta: se satura, pierde graves y agudos en cada vuelta y no gira del todo parejo.
    pub(super) fn tape_echo(&mut self, sound: &mut [Frame], beat: Beat, [a, _, c]: [f32; 3]) {
        let target = (choose(TIMES, a) * beat.length()).min(self.line.longest() * 0.98);
        if self.glide < 0.0 {
            self.glide = target;
        }
        // La cinta tarda en coger velocidad: el cambio de tiempo se oye.
        let slow = self.ease(0.12);
        let (treble, bass) = (self.coef(4500.0), self.coef(150.0));
        for x in sound {
            self.glide += (target - self.glide) * slow;
            self.hold = (self.hold + 0.7 / self.rate).fract();
            self.head = (self.head + 6.1 / self.rate).fract();
            let wow = 0.004 * (TAU * self.hold).sin() + 0.0007 * (TAU * self.head).sin();
            let old = self.line.read(self.glide * (1.0 + wow * c));
            let old = self.tone.low(old, treble);
            let low = self.bass.low(old, bass);
            let echo = [0, 1].map(|c| ((old[c] - low[c]) * 1.3).tanh());
            let (back, feed) = (self.params[1].next() * 0.8, self.on.next());
            self.line.push([0, 1].map(|c| x[c] * feed + echo[c] * back));
            let wet = self.wet.next();
            *x = [0, 1].map(|c| x[c] + echo[c] * wet);
        }
    }

    /// Eco que se aparta mientras suena la música y aparece en los huecos.
    pub(super) fn duck_echo(&mut self, sound: &mut [Frame], beat: Beat, [a, _, c]: [f32; 3]) {
        let target = (choose(TIMES, a) * beat.length()).min(self.line.longest());
        if self.glide < 0.0 {
            self.glide = target;
        }
        let (slow, tone, fall) = (self.ease(0.03), self.coef(6000.0), self.fall(0.12));
        for x in sound {
            self.glide += (target - self.glide) * slow;
            let echo = self.tone.low(self.line.read(self.glide), tone);
            let (back, feed) = (self.params[1].next() * 0.95, self.on.next());
            let busy = (self.loud(x, fall) * 4.0).min(1.0);
            self.line.push([0, 1].map(|c| x[c] * feed + echo[c] * back));
            let wet = self.wet.next() * (1.0 - 0.85 * c * busy);
            *x = [0, 1].map(|c| x[c] + echo[c] * wet);
        }
    }

    /// Reverberación en la que cada vuelta sube una octava.
    pub(super) fn shimmer(&mut self, sound: &mut [Frame], [a, b, c]: [f32; 3]) {
        let seconds = 1.0 + 7.0 * a * a;
        let gains = self.room.gains(seconds, self.rate);
        let (damp, cut, soft) = (self.coef(9000.0), self.coef(20.0 * 30f32.powf(c)), self.coef(5000.0));
        let length = 0.07 * self.rate;
        for x in sound {
            let feed = self.on.next();
            let high = self.tone.low(self.last, soft);
            let echo = self.room.process([0, 1].map(|c| x[c] * feed + (high[c] * b).tanh()), &gains, damp, cut);
            self.line.push(echo);
            self.last = self.heads(2.0, length, 1.0);
            let wet = self.wet.next();
            *x = [0, 1].map(|c| x[c] + echo[c] * wet);
        }
    }

    /// Mantiene sonando el último instante.
    pub(super) fn freeze(&mut self, sound: &mut [Frame], beat: Beat, [a, b, c]: [f32; 3]) {
        let length = (0.05 + 0.45 * a * a) * self.rate;
        let tone = self.coef(300.0 * 60f32.powf(c));
        for x in sound {
            if self.on.target > 0.0 && self.wet.target > 0.0 {
                self.grab.get_or_insert(Grab { beat: beat.at, captured: 0 });
            }
            let mut y = *x;
            if self.grab.is_some() {
                self.head = (self.head + 1.0 / length).fract();
                y = [0.0; 2];
                for (n, phase) in [self.head, (self.head + 0.5).fract()].into_iter().enumerate() {
                    // Cada vuelta empieza en otro punto de lo grabado: así no parece un bucle.
                    if phase < 1.0 / length {
                        self.held[n] = b * length * (0.5 + 0.5 * self.random());
                    }
                    let (old, g) = (self.line.read(1.0 + self.held[n] + (1.0 - phase) * length), window(phase));
                    y = [0, 1].map(|c| y[c] + old[c] * g);
                }
                y = self.tone.low(y, tone);
            } else {
                self.line.push(*x);
            }
            self.blend(x, y);
        }
    }

    /// Cambia de sitio trozos de lo último que ha sonado, a tiempo.
    pub(super) fn slicer(&mut self, sound: &mut [Frame], beat: Beat, [a, b, c]: [f32; 3]) {
        let pattern = &SLICES[((a * 8.0) as usize).min(7)];
        let step = choose([0.5, 0.25, 0.125], b) as f64;
        let length = step / beat.step();
        let most = (self.line.longest() as f64 / length) as usize;
        let back = |n: i64| (pattern[n.rem_euclid(16) as usize] as usize).min(most);
        let (open, edge) = ((0.15 + 0.9 * c) as f64, 0.001 * self.rate as f64);
        for (i, x) in sound.iter_mut().enumerate() {
            self.line.push(*x);
            let now = (beat.at + i as f64 * beat.step()) / step;
            let n = now.floor() as i64;
            let inside = now.fract() * length;
            let y = self.line.read((back(n) as f64 * length) as f32 + 1.0);
            // Solo se funde donde hay un corte.
            let mut g = 1.0f64;
            if back(n) != back(n - 1) {
                g = g.min(inside / edge);
            }
            if open < 1.0 {
                g = g.min((open * length - inside) / edge);
            } else if back(n) != back(n + 1) {
                g = g.min((length - inside) / edge);
            }
            self.blend(x, y.map(|v| v * g.clamp(0.0, 1.0) as f32));
        }
    }

    /// Cada trozo suena hacia atrás.
    pub(super) fn reverse(&mut self, sound: &mut [Frame], beat: Beat, [a, _, c]: [f32; 3]) {
        let mut beats = choose([2.0, 1.0, 0.5, 0.25, 0.125], a);
        while 2.0 * beats * beat.length() > self.line.longest() {
            beats /= 2.0;
        }
        let length = beats * beat.length();
        let (tone, edge) = (self.coef(300.0 * 60f32.powf(c)), 0.002 * self.rate);
        for (i, x) in sound.iter_mut().enumerate() {
            self.line.push(*x);
            let inside = beat.phase(i, beats) * length;
            let g = (inside / edge).min((length - inside) / edge).clamp(0.0, 1.0);
            let y = self.tone.low(self.line.read(1.0 + 2.0 * inside).map(|v| v * g), tone);
            let depth = self.params[1].next();
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }

    /// Frena como un plato al que se le corta la corriente, y se queda parado.
    pub(super) fn brake(&mut self, sound: &mut [Frame], beat: Beat, [a, b, _]: [f32; 3]) {
        let curve = 0.5 + 1.5 * b;
        // Frenar deja el sonido atrás: no puede ser más de lo que cabe en la memoria.
        let lost = 1.0 - 1.0 / (curve + 1.0);
        let length = (choose([4.0, 2.0, 1.0, 0.5, 0.25], a) * beat.length()).min(self.line.longest() * 0.98 / lost);
        for x in sound {
            self.line.push(*x);
            let on = self.on.target > 0.0 && self.wet.target > 0.0;
            if on && self.grab.is_none() {
                self.grab = Some(Grab { beat: beat.at, captured: 0 });
                self.hold = 0.0;
            }
            let mut y = *x;
            if let Some(grab) = &mut self.grab {
                let left = (1.0 - grab.captured as f32 / length).max(0.0);
                grab.captured += 1;
                let speed = left.powf(curve);
                self.hold += 1.0 - speed;
                y = if speed > 0.0 { self.line.read(1.0 + self.hold) } else { [0.0; 2] };
                y = y.map(|v| v * (speed * 8.0).min(1.0));
            }
            let depth = self.params[2].next();
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }

    /// Sube o baja el tono sin cambiar el tempo.
    pub(super) fn pitch(&mut self, sound: &mut [Frame], [a, b, _]: [f32; 3]) {
        let semitones = ((a - 0.5) * 24.0).round();
        let ratio = 2f32.powf(semitones / 12.0);
        let length = (0.03 + 0.09 * b) * self.rate;
        for x in sound {
            self.line.push(*x);
            let y = if semitones == 0.0 { *x } else { self.heads(ratio, length, 1.0) };
            let depth = self.params[2].next();
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }
}
