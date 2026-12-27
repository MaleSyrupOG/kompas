//! Efectos para crear tensión: repeticiones que se aceleran, tiempo que se estira, subidas y
//! sonidos que se suman a la música.

use std::f32::consts::TAU;

use super::{Beat, Grab, Slot, choose, time::{TIMES, window}};
use crate::dsp::Frame;

/// Voces de Grains.
const VOICES: usize = 4;

impl Slot {
    /// Eco que sube o baja de tono en cada vuelta.
    pub(super) fn climb_echo(&mut self, sound: &mut [Frame], beat: Beat, [a, _, c]: [f32; 3]) {
        let ratio = 2f32.powf(((c - 0.5) * 24.0).round() / 12.0);
        let length = 0.06 * self.rate;
        let target = (choose(TIMES, a) * beat.length()).min(self.line.longest() - length);
        if self.glide < 0.0 {
            self.glide = target;
        }
        let (slow, treble, bass) = (self.ease(0.03), self.coef(7000.0), self.coef(90.0));
        for x in sound {
            self.glide += (target - self.glide) * slow;
            // Los cabezales leen alrededor del punto del eco, para que llegue a tiempo.
            let old = self.heads(ratio, length, (self.glide - length / 2.0).max(1.0));
            let old = self.tone.low(old, treble);
            let low = self.bass.low(old, bass);
            let echo = [0, 1].map(|c| (old[c] - low[c]).clamp(-2.0, 2.0));
            let (back, feed) = (self.params[1].next() * 0.9, self.on.next());
            self.line.push([0, 1].map(|c| x[c] * feed + echo[c] * back));
            let wet = self.wet.next();
            *x = [0, 1].map(|c| x[c] + echo[c] * wet);
        }
    }

    /// Granos sueltos de lo último que ha sonado, repartidos por el estéreo.
    pub(super) fn grains(&mut self, sound: &mut [Frame], [a, b, c]: [f32; 3]) {
        let length = (0.02 + 0.2 * a * a) * self.rate;
        let ratio = 2f32.powf(((c - 0.5) * 24.0).round() / 12.0);
        // Lo que corre de más un grano agudo tiene que haber sonado ya.
        let nearest = 1.0 + length * (ratio - 1.0).max(0.0);
        let reach = b * (self.line.longest() - nearest - length * (1.0 - ratio).max(0.0)).max(0.0);
        for x in sound {
            self.line.push(*x);
            self.head = (self.head + 1.0 / length).fract();
            let mut y = [0.0; 2];
            for voice in 0..VOICES {
                let phase = (self.head + voice as f32 / VOICES as f32).fract();
                if phase < 1.0 / length {
                    self.stages[voice] = [0.5 + 0.5 * self.random(), self.random() * b];
                }
                let [place, side] = self.stages[voice];
                let old = self.line.read(nearest + place * reach + phase * length * (1.0 - ratio));
                let g = window(phase) * 0.7;
                y = [y[0] + old[0] * g * (1.0 - side.max(0.0)), y[1] + old[1] * g * (1.0 + side.min(0.0))];
            }
            self.blend(x, y);
        }
    }

    /// Repeticiones cada vez más juntas, como una pelota que cae.
    pub(super) fn bounce(&mut self, sound: &mut [Frame], beat: Beat, [a, b, c]: [f32; 3]) {
        let mut beats = choose([2.0, 1.0, 0.5], a);
        while beats * beat.length() > self.line.longest() {
            beats /= 2.0;
        }
        let cycle = beats * beat.length();
        // Cada bote dura esta parte del anterior, y entre todos llenan el ciclo.
        let shrink = 0.85 - 0.35 * b;
        let (edge, shortest) = (0.001 * self.rate, 0.012 * self.rate);
        for (i, x) in sound.iter_mut().enumerate() {
            self.line.push(*x);
            let left = 1.0 - beat.phase(i, beats);
            let n = (left.ln() / shrink.ln()).max(0.0).floor();
            let start = 1.0 - shrink.powf(n);
            let length = shrink.powf(n) * (1.0 - shrink) * cycle;
            let passed = (1.0 - left) * cycle;
            let inside = (passed - start * cycle).max(0.0);
            // Con PITCH, cada bote es más agudo o más grave que el anterior.
            let speed = 2f32.powf((c - 0.5) * 2.0 * n / 4.0).clamp(0.25, 4.0);
            let back = passed - inside * speed;
            let mut g = (inside / edge).min((length - inside) / edge).clamp(0.0, 1.0) * 0.88f32.powf(n);
            if length < shortest || back < 0.0 {
                g = 0.0;
            }
            let y = self.line.read(1.0 + back.max(0.0)).map(|v| v * g);
            self.blend(x, y);
        }
    }

    /// Va más despacio que la música, con el mismo tono, y la alcanza en cada vuelta.
    pub(super) fn stretch(&mut self, sound: &mut [Frame], beat: Beat, [a, b, c]: [f32; 3]) {
        let lag = 0.85 * a;
        let mut beats = choose([4.0, 2.0, 1.0, 0.5], b);
        let length = (0.03 + 0.09 * c) * self.rate;
        while beats * beat.length() * lag + length > self.line.longest() {
            beats /= 2.0;
        }
        let cycle = beats * beat.length();
        for (i, x) in sound.iter_mut().enumerate() {
            self.line.push(*x);
            let behind = beat.phase(i, beats) * cycle * lag;
            self.head = (self.head + 1.0 / length).fract();
            let mut y = [0.0; 2];
            for (n, phase) in [self.head, (self.head + 0.5).fract()].into_iter().enumerate() {
                if phase < 1.0 / length {
                    self.held[n] = behind;
                }
                let (old, g) = (self.line.read(1.0 + self.held[n]), window(phase));
                y = [0, 1].map(|c| y[c] + old[c] * g);
            }
            self.blend(x, y);
        }
    }

    /// Como tirar del disco hacia atrás: vuelve deprisa sobre lo que ha sonado, y se para.
    pub(super) fn backspin(&mut self, sound: &mut [Frame], beat: Beat, [a, b, _]: [f32; 3]) {
        const CURVE: f32 = 1.5;
        let fast = 1.0 + 5.0 * b;
        // Lo que retrocede tiene que caber en la memoria.
        let lost = 1.0 + fast / (CURVE + 1.0);
        let length = (choose([4.0, 2.0, 1.0, 0.5], a) * beat.length()).min(self.line.longest() * 0.98 / lost);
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
                let speed = fast * left.powf(CURVE);
                self.hold += 1.0 + speed;
                let g = (speed * 4.0).min(1.0);
                y = if g > 0.0 { self.line.read(1.0 + self.hold).map(|v| v * g) } else { [0.0; 2] };
            }
            let depth = self.params[2].next();
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }

    /// Volumen de la música, para los que añaden un sonido suyo: si ella calla, ellos también.
    #[inline]
    fn follow(&mut self, x: &Frame, rise: f32, fall: f32) -> f32 {
        let peak = x[0].abs().max(x[1].abs());
        self.level += (peak - self.level) * if peak > self.level { rise } else { fall };
        self.level
    }

    /// Una subida que crece durante unos golpes y se corta en el compás.
    pub(super) fn riser(&mut self, sound: &mut [Frame], beat: Beat, [a, b, _]: [f32; 3]) {
        let beats = choose([32.0, 16.0, 8.0, 4.0], a);
        let (rise, fall, quick) = (self.ease(0.01), self.ease(0.6), self.ease(0.004));
        self.glide = self.glide.max(0.0);
        for (i, x) in sound.iter_mut().enumerate() {
            let phase = beat.phase(i, beats);
            let hz = 220.0 * 16f32.powf(phase);
            if i % 16 == 0 {
                let g = self.tangent(hz * 2.0);
                self.bands[0].tune(g, 2.0);
            }
            self.hold = (self.hold + hz / self.rate).fract();
            let hiss = [self.random(), self.random()];
            let (low, high) = self.bands[0].process(hiss);
            // De puro ruido a puro tono.
            let note = (TAU * self.hold).sin() * 0.7;
            let voice = [0, 1].map(|c| (hiss[c] - low[c] - high[c]) * (1.0 - b) + note * b);
            // Al llegar al compás se apaga en unos milisegundos.
            self.glide += (phase * phase - self.glide) * quick;
            let music = self.follow(x, rise, fall);
            let level = self.params[2].next() * self.on.next() * self.glide * music * 1.2;
            *x = [0, 1].map(|c| x[c] + voice[c] * level);
        }
    }

    /// Disparos que caen de agudo a grave, a tiempo.
    pub(super) fn laser(&mut self, sound: &mut [Frame], beat: Beat, [a, b, _]: [f32; 3]) {
        let beats = choose([2.0, 1.0, 0.5, 0.25, 0.125], a);
        let (rise, fall) = (self.ease(0.01), self.ease(0.4));
        let edge = 0.001 * self.rate;
        let length = beats * beat.length();
        for (i, x) in sound.iter_mut().enumerate() {
            let phase = beat.phase(i, beats);
            let hz = 90.0 + 3500.0 * (0.2 + 0.8 * b) * (-phase * 7.0).exp();
            self.hold = (self.hold + hz / self.rate).fract();
            let inside = phase * length;
            let shape = (inside / edge).min((length - inside) / edge).clamp(0.0, 1.0) * (-phase * 5.0).exp();
            let music = self.follow(x, rise, fall);
            let note = ((TAU * self.hold).sin() * 1.8).tanh();
            let level = self.params[2].next() * self.on.next() * shape * music * 0.9;
            *x = x.map(|v| v + note * level);
        }
    }

    /// Añade una octava por debajo de los graves.
    pub(super) fn sub_octave(&mut self, sound: &mut [Frame], [a, b, _]: [f32; 3]) {
        let hz = 70.0 * 3f32.powf(a);
        let (from, to) = (self.tangent(hz), self.tangent(hz * 0.8));
        self.bands[0].tune(from, 0.7);
        self.bands[1].tune(to, 0.7);
        let gain = 1.0 + 5.0 * b;
        let fall = self.fall(0.06);
        for x in sound {
            let (low, _) = self.bands[0].process([(x[0] + x[1]) * 0.5; 2]);
            let loud = self.loud(&low, fall);
            // Cada vuelta de los graves cambia de lado la onda, que va así a la mitad.
            if self.head <= 0.0 && low[0] > loud * 0.2 {
                (self.head, self.hold) = (1.0, 1.0 - self.hold);
            } else if low[0] < -loud * 0.2 {
                self.head = 0.0;
            }
            let wave = loud * (2.0 * self.hold - 1.0);
            let (sub, _) = self.bands[1].process([wave; 2]);
            let level = self.params[2].next() * self.on.next() * 2.0;
            let sub = (sub[0] * gain).tanh() / gain.sqrt() * level;
            *x = x.map(|v| v + sub);
        }
    }
}
