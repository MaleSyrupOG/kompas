//! Tono de una pista: qué notas suenan más y a qué escala se parecen.

use std::f32::consts::PI;

use rustfft::{FftPlanner, num_complex::Complex};

use crate::language::tr;

/// Las doce notas, desde do.
pub const NOTES: [&str; 12] = ["Do", "Do♯", "Re", "Mi♭", "Mi", "Fa", "Fa♯", "Sol", "La♭", "La", "Si♭", "Si"];

/// Tonalidad. `tonic` va de 0 (do) a 11 (si).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Key {
    pub tonic: u8,
    pub minor: bool,
}

impl Key {
    /// Posición en la rueda de quintas, de 1 a 12. Los números vecinos, y el mismo
    /// número en mayor y menor, combinan bien. Es la notación Open Key.
    pub fn number(self) -> u8 {
        // El relativo mayor de un tono menor está tres semitonos más arriba.
        let major = (self.tonic + if self.minor { 3 } else { 0 }) % 12;
        major * 7 % 12 + 1
    }

    /// Escrito como `8m` o `1d`.
    pub fn code(self) -> String {
        format!("{}{}", self.number(), if self.minor { 'm' } else { 'd' })
    }

    pub fn from_code(text: &str) -> Option<Self> {
        let minor = text.ends_with('m');
        let number: u8 = text.strip_suffix(['m', 'd'])?.parse().ok()?;
        let major = (1..=12).contains(&number).then(|| (number - 1) * 7 % 12)?;
        Some(Self { tonic: if minor { (major + 9) % 12 } else { major }, minor })
    }

    /// Si dos tonos combinan: el mismo número, o el de al lado en el mismo modo.
    pub fn blends(self, other: Self) -> bool {
        let apart = self.number().abs_diff(other.number());
        apart == 0 || self.minor == other.minor && matches!(apart, 1 | 11)
    }

    /// Nombre habitual en el idioma elegido.
    pub fn name(self) -> String {
        format!("{} {}", tr(NOTES[self.tonic as usize]), if self.minor { tr("menor") } else { tr("mayor") })
    }

    /// El mismo tono, subido o bajado esos semitonos.
    pub fn shifted(self, semitones: i32) -> Self {
        Self { tonic: (self.tonic as i32 + semitones).rem_euclid(12) as u8, ..self }
    }
}

/// Menos de un segundo: con más de dos golpes dentro, un bombo repetido forma rayas en el
/// espectro que parecen notas graves.
const SIZE: usize = 4096;
/// Divisiones de cada semitono, para encontrar la afinación.
const FINE: usize = 5;
/// Un semitono, y media división.
const SEMITONE: f32 = 1.059_463;
const DIVISION: f32 = 1.005_793;
/// De do2 a si6.
const LOWEST: f32 = 65.406;
const OCTAVES: usize = 5;

/// Peso de cada nota en una escala mayor y en una menor natural: primero la tónica y la
/// quinta, luego la tercera, después el resto de la escala, y casi nada lo de fuera.
/// Ajustado con progresiones habituales de música de baile.
const MAJOR: [f32; 12] = [1.0, 0.1, 0.5, 0.1, 0.75, 0.5, 0.15, 0.8, 0.1, 0.5, 0.2, 0.4];
const MINOR: [f32; 12] = [1.0, 0.15, 0.5, 0.75, 0.1, 0.55, 0.12, 0.8, 0.45, 0.2, 0.65, 0.15];
/// El bajo suele insistir en la tónica: desempata entre un tono y su relativo.
const BASS: f32 = 0.3;
/// En la música de baile hay más temas en menor.
const PREFER_MINOR: f32 = 0.05;
/// Parecido mínimo para dar un tono por bueno, y diferencia mínima entre unas notas y
/// otras: un ritmo sin notas no llega.
const ENOUGH: f32 = 0.5;
const UNEVEN: f32 = 0.3;

/// Mezcla los canales y quita lo que pasa de unos 2 kHz, que no ayuda a distinguir notas.
fn reduce(samples: &[[i16; 2]], rate: u32) -> (Vec<f32>, f32) {
    let step = (rate / 5000).max(1) as usize;
    let half = step * 8;
    let cut = 0.4 / step as f32;
    let filter: Vec<f32> = (0..=half * 2)
        .map(|i| {
            let t = i as f32 - half as f32;
            let sinc = if t == 0.0 { 2.0 * cut } else { (2.0 * PI * cut * t).sin() / (PI * t) };
            sinc * (0.5 + 0.5 * (PI * t / half as f32).cos())
        })
        .collect();
    let low = samples
        .windows(filter.len())
        .step_by(step)
        .map(|w| w.iter().zip(&filter).map(|(s, k)| (s[0] as f32 + s[1] as f32) * k).sum::<f32>() / 65_536.0)
        .collect();
    (low, rate as f32 / step as f32)
}

pub fn detect(samples: &[[i16; 2]], rate: u32) -> Option<Key> {
    let (low, rate) = reduce(samples, rate);
    if low.len() < SIZE {
        return None;
    }
    let fft = FftPlanner::new().plan_fft_forward(SIZE);
    let window: Vec<f32> = (0..SIZE).map(|i| 0.5 - 0.5 * (2.0 * PI * i as f32 / SIZE as f32).cos()).collect();
    // Casilla del espectro de cada división de semitono.
    let bins: Vec<f32> = (0..12 * OCTAVES * FINE)
        .map(|i| LOWEST * 2f32.powf((i as f32 / FINE as f32 - 0.4) / 12.0) * SIZE as f32 / rate)
        .collect();

    let mut total = vec![0.0f32; 12 * FINE];
    let mut bass = vec![0.0f32; 12 * FINE];
    let mut buffer = vec![Complex::default(); SIZE];
    let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
    let loudest = low.chunks(SIZE).map(energy).fold(0.0, f32::max);
    for start in (0..=low.len() - SIZE).step_by(SIZE / 2) {
        let part = &low[start..start + SIZE];
        if energy(part) <= loudest * 1e-3 {
            continue;
        }
        for ((slot, x), w) in buffer.iter_mut().zip(part).zip(&window) {
            *slot = Complex::new(x * w, 0.0);
        }
        fft.process_with_scratch(&mut buffer, &mut scratch);
        let last = SIZE / 2 - 1;
        let spectrum: Vec<f32> = buffer[..=last].iter().map(|c| c.norm()).collect();
        // Lo más alto entre dos puntos del espectro, y la media.
        let range = |from: f32, to: f32| &spectrum[(from.round() as usize).min(last)..=(to.round() as usize).min(last)];
        let peak = |from, to| range(from, to).iter().copied().fold(0.0, f32::max);
        let mean = |from, to| range(from, to).iter().sum::<f32>() / range(from, to).len() as f32;
        let mut chroma = vec![0.0f32; 12 * FINE];
        let mut low = vec![0.0f32; 12 * FINE];
        for (i, bin) in bins.iter().enumerate() {
            // Un golpe reparte su energía por igual: solo cuenta lo que sobresale de alrededor.
            let around = mean(bin / SEMITONE, bin * SEMITONE);
            let heard = (peak(bin / DIVISION, bin * DIVISION) - around * 1.5).max(0.0).sqrt();
            chroma[i % (12 * FINE)] += heard;
            if i < 12 * FINE {
                low[i] = heard;
            }
        }
        // Cada momento pesa lo mismo, suene fuerte o flojo.
        let size = chroma.iter().map(|v| v * v).sum::<f32>().sqrt();
        if size > 0.0 {
            total.iter_mut().zip(&chroma).for_each(|(t, v)| *t += v / size);
            bass.iter_mut().zip(&low).for_each(|(t, v)| *t += v / size);
        }
    }

    // La afinación es la división en la que más se concentra el sonido.
    let tuned = |fine: usize| (0..12).map(move |n| n * FINE + fine);
    let weight = |fine: usize| tuned(fine).map(|i| total[i].powi(2)).sum::<f32>();
    let fine = (0..FINE).max_by(|a, b| weight(*a).total_cmp(&weight(*b)))?;
    let notes: Vec<f32> = tuned(fine).map(|i| total[i]).collect();
    let mean = notes.iter().sum::<f32>() / 12.0;
    let spread = (notes.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / 12.0).sqrt();
    if spread <= mean * UNEVEN {
        return None;
    }
    let bass: Vec<f32> = tuned(fine).map(|i| bass[i]).collect();
    let all_bass = bass.iter().sum::<f32>().max(1e-9);
    let judged = (0..24u8).map(|i| {
        let key = Key { tonic: i % 12, minor: i >= 12 };
        let scale = if key.minor { &MINOR } else { &MAJOR };
        let heard: [f32; 12] = std::array::from_fn(|i| notes[(i + key.tonic as usize) % 12]);
        let fit = likeness(&heard, scale);
        let hints = BASS * bass[key.tonic as usize] / all_bass + if key.minor { PREFER_MINOR } else { 0.0 };
        (fit, fit + hints, key)
    });
    let (fit, _, key) = judged.max_by(|a, b| a.1.total_cmp(&b.1))?;
    (fit > ENOUGH).then_some(key)
}

fn energy(part: &[f32]) -> f32 {
    part.iter().map(|v| v * v).sum()
}

/// Correlación, de -1 a 1.
fn likeness(a: &[f32; 12], b: &[f32; 12]) -> f32 {
    let mean = |v: &[f32; 12]| v.iter().sum::<f32>() / 12.0;
    let (ma, mb) = (mean(a), mean(b));
    let sum = |f: &dyn Fn(f32, f32) -> f32| a.iter().zip(b).map(|(x, y)| f(x - ma, y - mb)).sum::<f32>();
    let size = (sum(&|x, _| x * x) * sum(&|_, y| y * y)).sqrt();
    if size > 0.0 { sum(&|x, y| x * y) / size } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Bombo en cada golpe, bajo y acordes con varios armónicos. Los grados van en semitonos.
    fn song(key: Key, rate: u32, tuning: f64, chords: &[[i32; 3]]) -> Vec<[i16; 2]> {
        let mut noise = 1u32;
        (0..rate as usize * 24)
            .map(|i| {
                let t = i as f64 / rate as f64;
                let chord = &chords[(t / 2.0) as usize % chords.len()];
                let hz = |note: i32| 261.6256 * tuning * 2f64.powf((key.tonic as i32 + note) as f64 / 12.0);
                let voice = |hz: f64, n: i32| -> f64 {
                    (1..=n).map(|h| (2.0 * std::f64::consts::PI * hz * h as f64 * t).sin() / h as f64).sum()
                };
                let beat = t % 0.5;
                let kick = (2.0 * std::f64::consts::PI * (50.0 * beat + 6.0 * (1.0 - (-beat * 30.0).exp()))).sin() * (-beat * 9.0).exp();
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let hat = (noise >> 16) as f64 / 32_768.0 - 1.0;
                let hat = hat * (-((t + 0.25) % 0.5) * 40.0).exp();
                let sound = kick * 0.5
                    + hat * 0.15
                    + voice(hz(chord[0] - 24), 4) * 0.12
                    + chord.iter().map(|n| voice(hz(*n), 6)).sum::<f64>() * 0.05;
                [(sound * 28_000.0) as i16; 2]
            })
            .collect()
    }

    #[test]
    fn reconoce_los_24_tonos() {
        // I-V-I-IV y i-VI-i-VII. En las que dan la vuelta entera, como i-VI-III-VII, ni
        // siquiera el oído distingue un tono de su relativo.
        let major = [[0, 4, 7], [7, 11, 14], [0, 4, 7], [5, 9, 12]];
        let minor = [[0, 3, 7], [8, 12, 15], [0, 3, 7], [10, 14, 17]];
        std::thread::scope(|s| {
            for tonic in 0..12 {
                s.spawn(move || {
                    for (minor, chords) in [(false, &major), (true, &minor)] {
                        let key = Key { tonic, minor };
                        let rate = if tonic % 2 == 0 { 44_100 } else { 48_000 };
                        let tuning = [1.0, 1.009, 0.991][tonic as usize % 3];
                        let found = detect(&song(key, rate, tuning, chords), rate);
                        assert_eq!(found, Some(key), "{}", key.name());
                    }
                });
            }
        });
    }

    /// Bombo y un bajo en semicorcheas que empieza de cero en cada nota, con acordes cortos.
    fn techno(key: Key, bpm: f64) -> Vec<[i16; 2]> {
        use std::f64::consts::TAU;
        let beat = 60.0 / bpm;
        let chords: [[i32; 3]; 4] = if key.minor {
            [[0, 3, 7], [8, 12, 15], [0, 3, 7], [10, 14, 17]]
        } else {
            [[0, 4, 7], [5, 9, 12], [0, 4, 7], [7, 11, 14]]
        };
        (0..44_100 * 40)
            .map(|i| {
                let t = i as f64 / 44_100.0;
                let chord = chords[(t / beat / 4.0) as usize % 4];
                let hz = |note: i32| 261.6256 * 2f64.powf((key.tonic as i32 + note) as f64 / 12.0);
                let voice = |hz: f64, t: f64| (1..4).map(|h| (TAU * hz * h as f64 * t).sin() / h as f64).sum::<f64>();
                let b = t % beat;
                let kick = (TAU * (48.0 * b + 7.0 * (1.0 - (-b * 28.0).exp()))).sin() * (-b * 11.0).exp();
                let step = b % (beat / 4.0);
                let bass = if b < beat / 4.0 { 0.0 } else { voice(hz(chord[0] - 24), step) * (-step * 8.0).exp() };
                let stab = chord.iter().map(|n| voice(hz(*n), b)).sum::<f64>() * (-b * 3.0).exp();
                [((kick * 0.6 + bass * 0.16 + stab * 0.05) * 28_000.0) as i16; 2]
            })
            .collect()
    }

    #[test]
    fn el_bombo_no_se_confunde_con_notas() {
        std::thread::scope(|s| {
            for (code, bpm) in [("11m", 124.0), ("12m", 128.0), ("4m", 134.0), ("2d", 124.0), ("4d", 124.0), ("5d", 140.0)] {
                s.spawn(move || {
                    let key = Key::from_code(code).unwrap();
                    assert_eq!(detect(&techno(key, bpm), 44_100), Some(key), "{code} a {bpm}");
                });
            }
        });
    }

    #[test]
    fn un_ritmo_sin_notas_no_tiene_tono() {
        let mut noise = 7u32;
        let hiss: Vec<[i16; 2]> = (0..48_000 * 12)
            .map(|i| {
                noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let level = (-((i % 24_000) as f64) / 3000.0).exp();
                [((noise >> 16) as f64 - 32_768.0) as i16; 2].map(|v| (v as f64 * level * 0.6) as i16)
            })
            .collect();
        assert_eq!(detect(&hiss, 48_000), None);
        assert_eq!(detect(&[[0; 2]; 480_000], 48_000), None);
        assert_eq!(detect(&[], 48_000), None);
    }

    #[test]
    fn la_notacion_va_y_vuelve() {
        let key = |tonic, minor| Key { tonic, minor };
        assert_eq!((key(0, false).code(), key(9, true).code()), ("1d".into(), "1m".into()));
        // Una quinta más arriba es el número siguiente.
        assert_eq!((key(7, false).code(), key(4, true).code()), ("2d".into(), "2m".into()));
        assert_eq!(key(9, true).name(), "La menor");
        for i in 0..24 {
            let k = key(i % 12, i > 11);
            assert_eq!(Key::from_code(&k.code()), Some(k));
        }
        assert_eq!([Key::from_code("13d"), Key::from_code("0m"), Key::from_code(""), Key::from_code("é")], [None; 4]);
        assert_eq!(key(11, true).shifted(3), key(2, true));
    }
}
