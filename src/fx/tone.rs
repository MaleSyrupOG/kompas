//! Efectos que cambian el timbre: modulación, filtros, distorsión y dinámica.

use std::f32::consts::{PI, TAU};

use super::{Beat, Slot, choose};
use crate::dsp::Frame;

/// Los dos o tres primeros formantes de cada vocal, en Hz.
const VOWELS: [[f32; 3]; 5] =
    [[750.0, 1350.0, 2700.0], [450.0, 1900.0, 2600.0], [300.0, 2250.0, 3000.0], [480.0, 950.0, 2600.0], [330.0, 720.0, 2500.0]];

/// Dos cadenas de filtros que dejan el mismo sonido con 90 grados de diferencia. Salen de un
/// filtro elíptico de orden 17 partido en dos: 50 dB de rechazo desde 40 Hz, a 48 kHz.
const QUADRATURE: [[f32; 4]; 2] =
    [[0.131_418_2, 0.662_963_9, 0.914_608_1, 0.982_532_2], [0.410_658_7, 0.825_616_2, 0.959_807_9, 0.995_124]];

/// Memoria de esas dos cadenas, por canal.
#[derive(Clone, Copy, Default)]
pub(super) struct Quadrature {
    /// Entradas y salidas de las dos muestras anteriores.
    past: [[[f32; 4]; 4]; 2],
    late: f32,
}

impl Quadrature {
    #[inline]
    fn process(&mut self, x: f32) -> [f32; 2] {
        let mut out = [x, self.late];
        for ((y, past), coefs) in out.iter_mut().zip(&mut self.past).zip(&QUADRATURE) {
            for ([x1, x2, y1, y2], a) in past.iter_mut().map(|p| p.each_mut()).zip(coefs) {
                let new = a * (*y + *y2) - *x2;
                (*x2, *x1) = (*x1, *y);
                (*y2, *y1) = (*y1, new);
                *y = new;
            }
        }
        self.late = x;
        out
    }
}

impl Slot {
    /// Varias copias un poco desafinadas.
    pub(super) fn chorus(&mut self, sound: &mut [Frame], [a, _, c]: [f32; 3]) {
        let hz = 0.15 * 20f32.powf(a);
        let ms = 0.001 * self.rate;
        for x in sound {
            self.line.push(*x);
            self.hold = (self.hold + hz / self.rate).fract();
            let depth = self.params[1].next();
            let mut y = x.map(|v| v * 0.6);
            for voice in 0..3 {
                for (side, y) in y.iter_mut().enumerate() {
                    let phase = self.hold + voice as f32 / 3.0 + side as f32 * c * 0.25;
                    let delay = (9.0 + voice as f32 * 4.0 + 5.0 * depth * (TAU * phase).sin()) * ms;
                    *y += self.line.read(delay)[side] * 0.42 * depth;
                }
            }
            self.blend(x, y);
        }
    }

    /// Altavoz giratorio: los agudos y los graves dan vueltas por separado.
    pub(super) fn rotary(&mut self, sound: &mut [Frame], [a, _, c]: [f32; 3]) {
        let hz = 0.7 * 10f32.powf(a);
        if self.glide < 0.0 {
            self.glide = hz;
        }
        // Tarda en acelerar y en frenar.
        let slow = self.ease(0.5);
        let split = self.coef(800.0);
        let gain = 1.0 + 5.0 * c;
        let ms = 0.001 * self.rate;
        for x in sound {
            self.glide += (hz - self.glide) * slow;
            self.hold = (self.hold + self.glide / self.rate).fract();
            self.head = (self.head + self.glide * 0.82 / self.rate).fract();
            let y = x.map(|v| (v * gain).tanh() / gain.sqrt());
            let low = self.tone.low(y, split);
            self.line.push([0, 1].map(|c| y[c] - low[c]));
            let depth = self.params[1].next();
            let y = [0.0, 0.5].map(|side| {
                let (horn, drum) = ((TAU * (self.hold + side)).sin(), (TAU * (self.head + side)).sin());
                let i = if side == 0.0 { 0 } else { 1 };
                let high = self.line.read((1.2 + 0.5 * depth * horn) * ms)[i];
                high * (1.0 - 0.45 * depth * (1.0 + horn)) * 1.3 + low[i] * (1.0 - 0.25 * depth * (1.0 + drum))
            });
            self.blend(x, y);
        }
    }

    /// El volumen sube y baja a tiempo.
    pub(super) fn tremolo(&mut self, sound: &mut [Frame], beat: Beat, [a, _, c]: [f32; 3]) {
        let beats = choose([1.0, 0.5, 0.25, 1.0 / 6.0, 0.125], a);
        let hard = 1.0 + 12.0 * c * c;
        for (i, x) in sound.iter_mut().enumerate() {
            let wave = ((TAU * beat.phase(i, beats)).cos() * hard).tanh() / hard.tanh();
            let depth = self.params[1].next();
            let y = x.map(|v| v * (1.0 - depth * (0.5 - 0.5 * wave)));
            self.blend(x, y);
        }
    }

    /// Mueve todas las frecuencias los mismos hercios: lo afinado deja de estarlo.
    pub(super) fn shifter(&mut self, sound: &mut [Frame], [a, _, c]: [f32; 3]) {
        let turn = 2.0 * a - 1.0;
        let hz = 1000.0 * turn * turn.abs();
        for x in sound {
            self.hold = (self.hold + hz / self.rate).rem_euclid(1.0);
            self.head = (self.head + hz * (1.0 - 2.0 * c) / self.rate).rem_euclid(1.0);
            let back = self.params[1].next() * 0.7;
            let phases = [self.hold, self.head];
            let y = [0, 1].map(|ch| {
                let [plain, turned] = self.quadrature[ch].process(x[ch] + self.last[ch] * back);
                let (sin, cos) = (TAU * phases[ch]).sin_cos();
                plain * cos - turned * sin
            });
            self.last = y;
            self.blend(x, y);
        }
    }

    /// Filtro a mano: del centro a la izquierda quita agudos; a la derecha, graves.
    pub(super) fn filter(&mut self, sound: &mut [Frame], [a, b, c]: [f32; 3]) {
        let q = 0.7 + 6.0 * b * b;
        let gain = 1.0 + 6.0 * c * c;
        let low = a < 0.5;
        for (i, x) in sound.iter_mut().enumerate() {
            let reach = (2.0 * self.params[0].next() - 1.0).abs();
            if i % 16 == 0 {
                let hz = if low { 20_000.0 * 0.003f32.powf(reach) } else { 20.0 * 450f32.powf(reach) };
                let g = self.tangent(hz);
                self.bands[0].tune(g, 0.6);
                self.bands[1].tune(g, q);
            }
            let mut y = x.map(|v| (v * gain).tanh() / gain.powf(0.7));
            for band in &mut self.bands[..2] {
                let (under, over) = band.process(y);
                y = if low { under } else { over };
            }
            let heard = (reach * 20.0).min(1.0);
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * heard);
            self.blend(x, y);
        }
    }

    /// Filtro que se abre con cada golpe.
    pub(super) fn auto_wah(&mut self, sound: &mut [Frame], [a, b, c]: [f32; 3]) {
        let q = 0.8 + 7.0 * b * b;
        let base = 80.0 * 8f32.powf(c);
        let (rise, fall) = (self.ease(0.004), self.ease(0.12));
        for (i, x) in sound.iter_mut().enumerate() {
            let peak = x[0].abs().max(x[1].abs());
            self.level += (peak - self.level) * if peak > self.level { rise } else { fall };
            if i % 16 == 0 {
                let open = (self.level * (0.3 + 2.2 * a * a)).min(1.0);
                let g = self.tangent(base * (6500.0 / base).powf(open));
                self.bands[0].tune(g, q);
            }
            let (y, _) = self.bands[0].process(*x);
            self.blend(x, y);
        }
    }

    /// La música dice vocales.
    pub(super) fn formant(&mut self, sound: &mut [Frame], beat: Beat, [_, b, _]: [f32; 3]) {
        // A cero no se mueve sola.
        let beats = if b < 0.05 { None } else { Some(choose([8.0, 4.0, 2.0, 1.0, 0.5], b)) };
        for (i, x) in sound.iter_mut().enumerate() {
            let vowel = self.params[0].next() * 4.0;
            if i % 16 == 0 {
                let swing = beats.map_or(0.0, |beats| 1.0 - (2.0 * beat.phase(i, beats) - 1.0).abs());
                let at = (vowel + swing * if vowel > 2.0 { -2.0 } else { 2.0 }).clamp(0.0, 3.999);
                let (from, part) = (at as usize, at.fract());
                for n in 0..3 {
                    let hz = VOWELS[from][n] * (VOWELS[from + 1][n] / VOWELS[from][n]).powf(part);
                    let g = self.tangent(hz);
                    self.bands[n].tune(g, 7.0);
                }
            }
            let mut y = [0.0; 2];
            for (band, level) in self.bands.iter_mut().zip([2.2, 1.6, 0.9]) {
                let (under, over) = band.process(*x);
                y = [0, 1].map(|c| y[c] + (x[c] - under[c] - over[c]) * level);
            }
            let depth = self.params[2].next();
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }

    /// Cuerda que vibra en una nota con lo que le llega.
    pub(super) fn resonator(&mut self, sound: &mut [Frame], [a, _, c]: [f32; 3]) {
        let hz = 55.0 * 2f32.powf((a * 36.0).round() / 12.0);
        let target = self.rate / hz;
        if self.glide < 0.0 {
            self.glide = target;
        }
        let slow = self.ease(0.02);
        let tone = self.coef(600.0 * 25f32.powf(c));
        for x in sound {
            self.glide += (target - self.glide) * slow;
            let back = 0.7 + 0.28 * self.params[1].next();
            let echo = self.tone.low(self.line.read(self.glide), tone);
            self.line.push([0, 1].map(|c| x[c] + echo[c] * back));
            let level = (1.0 - back).sqrt() * 1.6;
            let y = [0, 1].map(|c| x[c] * 0.35 + echo[c] * level);
            self.blend(x, y);
        }
    }

    /// Una banda estrecha y un poco rota, como un teléfono o una radio.
    pub(super) fn telephone(&mut self, sound: &mut [Frame], [a, b, c]: [f32; 3]) {
        let (center, half) = (400.0 * 7f32.powf(a), 2f32.powf(0.3 + 1.2 * b));
        let (from, to) = (self.tangent(center / half), self.tangent(center * half));
        self.bands[0].tune(from, 0.8);
        self.bands[1].tune(from, 0.8);
        self.bands[2].tune(to, 0.9);
        let gain = 1.0 + 25.0 * c * c;
        for x in sound {
            let y = self.bands[0].process(*x).1;
            let y = self.bands[1].process(y).1;
            let y = y.map(|v| (v * gain).tanh() * gain.powf(-0.6) * 1.5);
            let y = self.bands[2].process(y).0;
            self.blend(x, y);
        }
    }

    /// La onda se dobla sobre sí misma en vez de cortarse.
    pub(super) fn folder(&mut self, sound: &mut [Frame], [_, b, _]: [f32; 3]) {
        let tone = self.coef(800.0 * 25f32.powf(b));
        for x in sound {
            let turn = self.params[0].next();
            let gain = 1.0 + 14.0 * turn * turn;
            let level = (0.35 + 0.65 / gain) * 2.0 * self.params[2].next();
            let y = self.tone.low(x.map(|v| (v * gain).sin() * level), tone);
            self.blend(x, y);
        }
    }

    /// Marca o ablanda los golpes sin tocar el resto.
    pub(super) fn punch(&mut self, sound: &mut [Frame], [a, b, _]: [f32; 3]) {
        let (quick, slow, fall) = (self.ease(0.001), self.ease(0.03), self.ease(0.15));
        for x in sound {
            let peak = x[0].abs().max(x[1].abs());
            self.level += (peak - self.level) * if peak > self.level { quick } else { fall };
            self.glide = self.glide.max(0.0);
            self.glide += (self.level - self.glide) * slow;
            // Al principio de un golpe el volumen va por delante de su media; al final, por detrás.
            let lead = (self.level - self.glide) / (self.level + self.glide + 1e-4);
            let hit = 1.0 + 6.0 * a * lead.max(0.0);
            let tail = 10f32.powf((b - 0.5) * 2.0 * (1.0 - lead.max(0.0)).powi(2) * 0.6);
            let level = hit * tail * 2.0 * self.params[2].next();
            self.blend(x, x.map(|v| v * level));
        }
    }

    /// Abre o cierra el estéreo. Lo que está en el centro también se reparte un poco.
    pub(super) fn width(&mut self, sound: &mut [Frame], [_, b, _]: [f32; 3]) {
        let bass = self.coef(20.0 * 20f32.powf(b));
        let late = 0.011 * self.rate;
        for x in sound {
            let turn = 2.0 * self.params[0].next();
            let (mid, side) = ((x[0] + x[1]) * 0.5, (x[0] - x[1]) * 0.5);
            self.line.push([mid; 2]);
            let extra = self.line.read(late)[0] * 0.6 * (turn - 1.0).max(0.0);
            let side = side * if turn > 1.0 { 1.0 + 1.5 * (turn - 1.0) } else { turn } + extra;
            // Los graves se quedan en el centro.
            let side = side - self.bass.low([side; 2], bass)[0];
            let depth = self.params[2].next();
            let y = [mid + side, mid - side];
            let y = [0, 1].map(|c| x[c] + (y[c] - x[c]) * depth);
            self.blend(x, y);
        }
    }

    /// Compresor: acerca lo flojo a lo fuerte.
    pub(super) fn glue(&mut self, sound: &mut [Frame], [a, b, _]: [f32; 3]) {
        const FROM: f32 = 0.08;
        let (rise, fall) = (self.ease(0.008), self.ease(0.04 + 0.5 * b * b));
        let strength = 0.85 * a;
        // Recupera parte de lo que baja.
        let gain = FROM.powf(-0.62 * strength);
        for x in sound {
            let peak = x[0].abs().max(x[1].abs());
            self.level += (peak - self.level) * if peak > self.level { rise } else { fall };
            let down = (FROM / self.level.max(FROM)).powf(strength);
            let level = down * gain * 2.0 * self.params[2].next();
            self.blend(x, x.map(|v| v * level));
        }
    }

    /// El tono tiembla, como en una cinta gastada.
    pub(super) fn vibrato(&mut self, sound: &mut [Frame], [a, _, c]: [f32; 3]) {
        let hz = 0.4 * 20f32.powf(a);
        // Cuanto más deprisa, menos recorrido hace falta para el mismo temblor.
        let reach = 0.0045 / hz.sqrt() * self.rate;
        let slow = self.ease(0.15);
        for x in sound {
            self.line.push(*x);
            self.hold = (self.hold + hz / self.rate).fract();
            // Un paseo al azar, muy suave, para que no suene a máquina.
            self.level += (self.random() * 40.0 - self.level) * slow;
            self.glide += (self.level - self.glide) * slow;
            let depth = self.params[1].next();
            let turn = 0.5 + 0.5 * (TAU * self.hold).sin() * (1.0 - 0.5 * c) + 0.25 * c * self.glide.clamp(-1.0, 1.0);
            let y = self.line.read(1.0 + depth * reach * turn);
            self.blend(x, y);
        }
    }

    /// Un barrido que parece subir o bajar sin acabar nunca.
    pub(super) fn barber(&mut self, sound: &mut [Frame], beat: Beat, [a, b, _]: [f32; 3]) {
        const TAPS: usize = 4;
        let beats = choose([32.0, 16.0, 8.0, 4.0, 2.0], a);
        let up = b >= 0.5;
        for (i, x) in sound.iter_mut().enumerate() {
            let mut heard = [0.0; 2];
            for tap in 0..TAPS {
                let phase = (beat.phase(i, beats) + tap as f32 / TAPS as f32).fract();
                let turn = if up { 1.0 - phase } else { phase };
                // Cada uno entra y sale en silencio, así que no se oye por dónde vuelve a empezar.
                let g = (PI * phase).sin().powi(2) * 2.0 / TAPS as f32;
                let old = self.line.read(0.0004 * 22f32.powf(turn) * self.rate + 1.0);
                heard = [0, 1].map(|c| heard[c] + old[c] * g);
            }
            let back = self.params[2].next() * 0.8;
            self.line.push([0, 1].map(|c| x[c] + heard[c] * back));
            let y = [0, 1].map(|c| (x[c] + heard[c]) * 0.7);
            self.blend(x, y);
        }
    }

    /// Añade brillo: agudos nuevos, hechos con los que ya había.
    pub(super) fn exciter(&mut self, sound: &mut [Frame], [a, b, _]: [f32; 3]) {
        let hz = 900.0 * 7f32.powf(a);
        // Los armónicos salen de más abajo, así que también brilla lo que apenas tiene agudos.
        let (from, to) = (self.tangent(hz * 0.25), self.tangent(hz));
        self.bands[0].tune(from, 0.7);
        self.bands[1].tune(to, 0.7);
        let gain = 2.0 + 30.0 * b * b;
        for x in sound {
            let (_, high) = self.bands[0].process(*x);
            // Doblar un poco más un lado que el otro da armónicos pares, que suenan más dulces.
            let bent = high.map(|v| (v * gain + 0.3).tanh() - 0.291_312_6);
            let (_, new) = self.bands[1].process(bent.map(|v| v / gain.powf(0.5)));
            let level = self.params[2].next() * 1.2;
            let y = [0, 1].map(|c| x[c] + new[c] * level);
            self.blend(x, y);
        }
    }

    /// Tangente que piden los filtros para cortar en esa frecuencia.
    pub(super) fn tangent(&self, hz: f32) -> f32 {
        (PI * (hz / self.rate).min(0.45)).tan()
    }
}
