//! Separa una canción entera pasándola por la red a trozos de once segundos.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::{
    KEPT,
    math::Team,
    net::{BINS, FRAMES, INPUTS, Map, Net, SOURCES},
};
use crate::{
    dsp::{Frame, Interpolator},
    track::Track,
};

/// Frecuencia a la que aprendió la red.
const RATE: f64 = 44_100.0;
const WINDOW: usize = 4096;
const HOP: usize = 1024;
/// Muestras de cada trozo, y las que comparte con el siguiente para fundirse con él.
const LENGTH: usize = (FRAMES - 1) * HOP;
const SHARED: usize = LENGTH / 4;
/// Lugar de cada parte en lo que da la red: batería, bajo, lo demás y voz.
const _: () = assert!(SOURCES == super::PARTS);

/// Pasa de sonido a espectro y al revés.
struct Spectrum {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
    buffer: Vec<Complex32>,
}

impl Spectrum {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        Self { forward: planner.plan_fft_forward(WINDOW), inverse: planner.plan_fft_inverse(WINDOW), buffer: Vec::new() }
    }

    fn analyze(&mut self, sound: &[Frame]) -> Map {
        let mut map = Map::new(BINS, INPUTS, FRAMES);
        let gain = 0.5 / (WINDOW as f32).sqrt();
        for t in 0..FRAMES {
            // Los bordes se reflejan, como si el sonido rebotara.
            let first = (t * HOP) as isize - (WINDOW / 2) as isize;
            let last = LENGTH as isize - 1;
            self.buffer.clear();
            self.buffer.extend((first..first + WINDOW as isize).map(|i| {
                let i = i.abs();
                let [l, r] = sound[(if i > last { 2 * last - i } else { i }) as usize];
                Complex32::new(l * gain, r * gain)
            }));
            self.forward.process(&mut self.buffer);
            // Los dos canales van juntos, uno en cada parte del número complejo.
            for bin in 0..BINS {
                let (z, w) = (self.buffer[bin], self.buffer[(WINDOW - bin) % WINDOW].conj());
                let (l, r) = (z + w, z - w);
                for (channel, v) in [l.re, l.im, r.im, -r.re].into_iter().enumerate() {
                    map.data[(bin * INPUTS + channel) * FRAMES + t] = v;
                }
            }
        }
        map
    }

    /// Suma en `sound` una de las partes que ha separado la red.
    fn rebuild(&mut self, map: &Map, source: usize, sound: &mut Vec<Frame>) {
        sound.clear();
        sound.resize(LENGTH + WINDOW, [0.0; 2]);
        let gain = 1.0 / (WINDOW as f32).sqrt();
        for t in 0..FRAMES {
            self.buffer.clear();
            self.buffer.resize(WINDOW, Complex32::default());
            for bin in 0..BINS {
                let at = |channel: usize| map.data[(bin * map.channels + source * INPUTS + channel) * FRAMES + t] * gain;
                let edge = bin == 0 || bin == BINS - 1;
                let (l, r) = if edge {
                    (Complex32::new(at(0), 0.0), Complex32::new(at(2), 0.0))
                } else {
                    (Complex32::new(at(0), at(1)), Complex32::new(at(2), at(3)))
                };
                let i = Complex32::i();
                self.buffer[bin] = l + r * i;
                if !edge {
                    self.buffer[WINDOW - bin] = l.conj() + r.conj() * i;
                }
            }
            self.inverse.process(&mut self.buffer);
            for (slot, z) in sound[t * HOP..].iter_mut().zip(&self.buffer) {
                *slot = [slot[0] + z.re, slot[1] + z.im];
            }
        }
        // Cada muestra ha salido en hasta cuatro ventanas.
        sound.drain(..WINDOW / 2);
        sound.truncate(LENGTH);
        for (i, slot) in sound.iter_mut().enumerate() {
            let at = i + WINDOW / 2;
            let covering = (at / HOP).min(FRAMES - 1) + 1 - (at + HOP).saturating_sub(WINDOW) / HOP;
            *slot = slot.map(|v| v / covering as f32);
        }
    }
}

/// Se guardan catorce bits: el resto es ruido que la red no puede afinar, y ocupa la mitad.
fn rounded(v: f32) -> i16 {
    ((v * 8192.0).round().clamp(-8192.0, 8191.0) as i16) * 4
}

/// Devuelve batería, bajo y voz, muestra a muestra con la pista. `progress` recibe de 0 a 1.
/// `None` si se ha pedido parar.
pub fn separate(net: &Net, track: &Track, team: &Team, progress: impl Fn(f32)) -> Option<[Vec<[i16; 2]>; KEPT.len()]> {
    let interp = Interpolator::new();
    let ratio = track.sample_rate as f64 / RATE;
    let total = (track.samples.len() as f64 / ratio).ceil() as usize;
    let sample = |i: usize| -> Frame {
        if ratio == 1.0 {
            track.samples.get(i).map_or([0.0; 2], |s| s.map(|v| v as f32 / 32768.0))
        } else {
            interp.read(&track.samples, i as f64 * ratio)
        }
    };

    // La red espera el mismo nivel en todas las canciones.
    let (mut sum, mut square) = (0.0f64, 0.0f64);
    for s in &track.samples {
        let mono = (s[0] as f64 + s[1] as f64) / 65536.0;
        sum += mono;
        square += mono * mono;
    }
    let count = track.samples.len().max(1) as f64;
    let mean = (sum / count) as f32;
    let level = (square / count - (sum / count).powi(2)).max(0.0).sqrt() as f32;
    if level < 1e-6 {
        return Some(KEPT.map(|_| vec![[0; 2]; track.samples.len()]));
    }

    let mut parts = KEPT.map(|_| vec![[0i16; 2]; total]);
    let mut spectrum = Spectrum::new();
    let (mut sound, mut part) = (Vec::new(), Vec::new());
    let step = LENGTH - SHARED;
    let pieces = total.saturating_sub(LENGTH).div_ceil(step) + 1;
    for piece in 0..pieces {
        // El último se arrima al final para no pasar silencio por la red.
        let start = (piece * step).min(total.saturating_sub(LENGTH));
        sound.clear();
        sound.extend((start..start + LENGTH).map(|i| sample(i).map(|v| (v - mean) / level)));
        let split = net.run(spectrum.analyze(&sound), team);
        if team.cancelled() {
            return None;
        }
        for (source, out) in KEPT.into_iter().zip(&mut parts) {
            spectrum.rebuild(&split, source, &mut part);
            for (i, (slot, new)) in out[start..].iter_mut().zip(&part).enumerate() {
                let blend = if piece > 0 && i < SHARED { i as f32 / SHARED as f32 } else { 1.0 };
                *slot = [0, 1].map(|c| rounded(slot[c] as f32 / 32768.0 * (1.0 - blend) + new[c] * level * blend));
            }
        }
        progress((piece + 1) as f32 / pieces as f32);
    }
    if ratio != 1.0 {
        for part in &mut parts {
            let back = (0..track.samples.len()).map(|i| interp.read(part, i as f64 / ratio).map(rounded)).collect();
            *part = back;
        }
    }
    Some(parts)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    #[test]
    fn el_espectro_va_y_vuelve() {
        let sound: Vec<Frame> = (0..LENGTH)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                [(t * 440.0 * TAU).sin() * 0.5, (t * 97.0 * TAU).cos() * 0.3 + (t * 9000.0 * TAU).sin() * 0.1]
            })
            .collect();
        let mut spectrum = Spectrum::new();
        let map = spectrum.analyze(&sound);
        // El nivel es el mismo en el sonido y en el espectro.
        assert_eq!((map.bins, map.frames), (BINS, FRAMES));
        // Una red que pone todo en la segunda parte.
        let mut split = Map::new(BINS, INPUTS * SOURCES, FRAMES);
        for bin in 0..BINS {
            let from = bin * INPUTS * FRAMES;
            let to = (bin * INPUTS * SOURCES + INPUTS) * FRAMES;
            split.data[to..to + INPUTS * FRAMES].copy_from_slice(&map.data[from..from + INPUTS * FRAMES]);
        }
        let mut back = Vec::new();
        spectrum.rebuild(&split, 1, &mut back);
        assert_eq!(back.len(), sound.len());
        let worst = back.iter().zip(&sound).map(|(a, b)| (a[0] - b[0]).abs().max((a[1] - b[1]).abs())).fold(0.0, f32::max);
        assert!(worst < 2e-5, "{worst}");
        spectrum.rebuild(&split, 0, &mut back);
        assert!(back.iter().all(|f| *f == [0.0; 2]));
    }
}
