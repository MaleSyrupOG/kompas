//! Piezas de procesado de señal. Nada de aquí reserva memoria mientras suena.

use std::f64::consts::{FRAC_1_SQRT_2, PI};

/// Muestra estéreo.
pub type Frame = [f32; 2];

/// Filtro de segundo orden, estéreo, en forma directa II traspuesta.
#[derive(Clone, Copy, Default)]
pub struct Biquad {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z: [[f64; 2]; 2],
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterKind {
    LowPass,
    HighPass,
    AllPass,
}

impl Biquad {
    /// Filtro Butterworth (Q = 1/√2) a la frecuencia dada.
    pub fn new(kind: FilterKind, freq: f64, sample_rate: f64) -> Self {
        let w = 2.0 * PI * (freq / sample_rate).min(0.49);
        let (sin, cos) = w.sin_cos();
        let alpha = sin / (2.0 * FRAC_1_SQRT_2);
        let (b0, b1, b2) = match kind {
            FilterKind::LowPass => ((1.0 - cos) / 2.0, 1.0 - cos, (1.0 - cos) / 2.0),
            FilterKind::HighPass => ((1.0 + cos) / 2.0, -(1.0 + cos), (1.0 + cos) / 2.0),
            FilterKind::AllPass => (1.0 - alpha, -2.0 * cos, 1.0 + alpha),
        };
        let a0 = 1.0 + alpha;
        Self {
            b0: b0 / a0,
            b1: b1 / a0,
            b2: b2 / a0,
            a1: -2.0 * cos / a0,
            a2: (1.0 - alpha) / a0,
            z: [[0.0; 2]; 2],
        }
    }

    #[inline]
    pub fn process(&mut self, x: [f64; 2]) -> [f64; 2] {
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let z = &mut self.z[ch];
            let y = self.b0 * x[ch] + z[0];
            z[0] = self.b1 * x[ch] - self.a1 * y + z[1];
            z[1] = self.b2 * x[ch] - self.a2 * y;
            out[ch] = y;
        }
        out
    }

    /// Pone a cero los restos diminutos: los números desnormalizados son muy lentos.
    pub fn flush(&mut self) {
        for z in self.z.iter_mut().flatten() {
            if z.abs() < 1e-20 {
                *z = 0.0;
            }
        }
    }

    pub fn reset(&mut self) {
        self.z = [[0.0; 2]; 2];
    }
}

/// Ecualizador de tres bandas que separa la señal con cruces Linkwitz-Riley de
/// cuarto orden. Con las tres bandas a 1 la respuesta es plana, y a 0 la banda
/// desaparece por completo.
#[derive(Clone, Copy)]
pub struct Eq3 {
    low: [Biquad; 2],
    rest: [Biquad; 2],
    mid: [Biquad; 2],
    high: [Biquad; 2],
    low_phase: Biquad,
}

impl Eq3 {
    pub const LOW_HZ: f64 = 220.0;
    pub const HIGH_HZ: f64 = 2600.0;

    pub fn new(sample_rate: f64) -> Self {
        use FilterKind::*;
        let f = |kind, hz| Biquad::new(kind, hz, sample_rate);
        Self {
            low: [f(LowPass, Self::LOW_HZ); 2],
            rest: [f(HighPass, Self::LOW_HZ); 2],
            mid: [f(LowPass, Self::HIGH_HZ); 2],
            high: [f(HighPass, Self::HIGH_HZ); 2],
            // Iguala la fase de los graves con la que añade el segundo cruce.
            low_phase: f(AllPass, Self::HIGH_HZ),
        }
    }

    /// Devuelve las bandas `[graves, medios, agudos]` por separado.
    #[inline]
    pub fn split(&mut self, x: Frame) -> [[f64; 2]; 3] {
        let x = [x[0] as f64, x[1] as f64];
        let run = |f: &mut [Biquad; 2], x| {
            let y = f[0].process(x);
            f[1].process(y)
        };
        let low = run(&mut self.low, x);
        let low = self.low_phase.process(low);
        let rest = run(&mut self.rest, x);
        let mid = run(&mut self.mid, rest);
        let high = run(&mut self.high, rest);
        [low, mid, high]
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut Biquad> {
        self.low
            .iter_mut()
            .chain(&mut self.rest)
            .chain(&mut self.mid)
            .chain(&mut self.high)
            .chain(std::iter::once(&mut self.low_phase))
    }

    pub fn flush(&mut self) {
        self.filters().for_each(Biquad::flush);
    }

    pub fn reset(&mut self) {
        self.filters().for_each(Biquad::reset);
    }
}

/// Valor que se acerca a su objetivo poco a poco para que mover un mando no
/// produzca chasquidos.
#[derive(Clone, Copy)]
pub struct Smooth {
    pub target: f32,
    value: f32,
    coef: f32,
}

impl Smooth {
    pub fn new(value: f32, sample_rate: f32) -> Self {
        const SECONDS: f32 = 0.005;
        Self { target: value, value, coef: 1.0 - (-1.0 / (SECONDS * sample_rate)).exp() }
    }

    #[inline]
    pub fn next(&mut self) -> f32 {
        let diff = self.target - self.value;
        if diff.abs() < 1e-5 {
            self.value = self.target;
        } else {
            self.value += diff * self.coef;
        }
        self.value
    }
}

/// Limitador de la salida general. Por debajo del umbral no toca la señal.
#[derive(Clone, Copy)]
pub struct Limiter {
    gain: f32,
    release: f32,
}

impl Limiter {
    pub const THRESHOLD: f32 = 0.97;

    pub fn new(sample_rate: f32) -> Self {
        Self { gain: 1.0, release: 1.0 - (-1.0 / (0.12 * sample_rate)).exp() }
    }

    #[inline]
    pub fn process(&mut self, x: Frame) -> Frame {
        let peak = x[0].abs().max(x[1].abs());
        self.gain += (1.0 - self.gain) * self.release;
        if peak * self.gain > Self::THRESHOLD {
            self.gain = Self::THRESHOLD / peak;
        }
        [x[0] * self.gain, x[1] * self.gain]
    }

    pub fn gain(&self) -> f32 {
        self.gain
    }
}

/// Lectura de audio en posiciones fraccionarias con una sinc enventanada.
/// Sirve a la vez para el tempo y para convertir la frecuencia de muestreo.
pub struct Interpolator {
    table: Box<[[f32; Self::TAPS]]>,
}

impl Interpolator {
    pub const TAPS: usize = 16;
    const HALF: i64 = Self::TAPS as i64 / 2;
    const PHASES: usize = 512;

    pub fn new() -> Self {
        let table = (0..=Self::PHASES)
            .map(|phase| {
                let frac = phase as f64 / Self::PHASES as f64;
                let mut row = [0.0; Self::TAPS];
                for (tap, out) in row.iter_mut().enumerate() {
                    let t = (tap as i64 - (Self::HALF - 1)) as f64 - frac;
                    let sinc = if t.abs() < 1e-9 { 1.0 } else { (PI * t).sin() / (PI * t) };
                    let u = t / Self::HALF as f64;
                    let window = 0.42 + 0.5 * (PI * u).cos() + 0.08 * (2.0 * PI * u).cos();
                    *out = sinc * window;
                }
                let sum: f64 = row.iter().sum();
                row.map(|v| (v / sum) as f32)
            })
            .collect();
        Self { table }
    }

    #[inline]
    pub fn read(&self, samples: &[[i16; 2]], pos: f64) -> Frame {
        let base = pos.floor();
        let phase = (pos - base) * Self::PHASES as f64;
        let row = phase as usize;
        let mix = (phase - row as f64) as f32;
        let (a, b) = (&self.table[row], &self.table[(row + 1).min(Self::PHASES)]);
        let start = base as i64 - (Self::HALF - 1);
        let mut out = [0.0f32; 2];
        let mut add = |tap: usize, s: [i16; 2]| {
            let k = a[tap] + (b[tap] - a[tap]) * mix;
            out[0] += s[0] as f32 * k;
            out[1] += s[1] as f32 * k;
        };
        let inside = usize::try_from(start).ok().and_then(|s| samples.get(s..s + Self::TAPS));
        if let Some(window) = inside {
            for (tap, s) in window.iter().enumerate() {
                add(tap, *s);
            }
        } else {
            // Cerca del principio o del final: fuera de la pista hay silencio.
            for tap in 0..Self::TAPS {
                let index = usize::try_from(start + tap as i64).ok();
                add(tap, index.and_then(|i| samples.get(i)).copied().unwrap_or([0; 2]));
            }
        }
        out.map(|v| v / 32768.0)
    }
}

impl Default for Interpolator {
    fn default() -> Self {
        Self::new()
    }
}
