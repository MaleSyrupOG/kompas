//! Stems: separa una canción en batería, bajo, voz y lo demás.

pub mod flac;
pub mod math;
pub mod net;
pub mod separate;
pub mod shop;

use crate::{
    dsp::{Frame, Interpolator},
    track::Track,
    waveform::Waveform,
};

/// Partes de una canción, en el orden en que se ven.
pub const PARTS: usize = 4;
pub const NAMES: [&str; PARTS] = ["BATERÍA", "BAJO", "OTROS", "VOZ"];
/// Las que se guardan. Lo demás es lo que falta para completar la canción, así que las
/// cuatro juntas suenan exactamente como el original.
const KEPT: [usize; 3] = [0, 1, 3];
const OTHER: usize = 2;

/// Las partes de una pista, muestra a muestra con ella.
pub struct Stems {
    kept: [Vec<[i16; 2]>; KEPT.len()],
    pub waveforms: [Waveform; PARTS],
}

impl Stems {
    /// `kept`: batería, bajo y voz, tan largas como la pista.
    pub fn new(track: &Track, kept: [Vec<[i16; 2]>; KEPT.len()]) -> Self {
        assert!(kept.iter().all(|part| part.len() == track.samples.len()));
        let rate = track.sample_rate;
        let [drums, bass, voice] = &kept;
        let rest: Vec<[i16; 2]> = (track.samples.iter().zip(drums).zip(bass).zip(voice))
            .map(|(((all, a), b), c)| {
                let left = |i: usize| all[i] as i32 - a[i] as i32 - b[i] as i32 - c[i] as i32;
                [0, 1].map(|i| left(i).clamp(i16::MIN as i32, i16::MAX as i32) as i16)
            })
            .collect();
        let waveforms = [drums, bass, &rest, voice].map(|part| Waveform::analyze(part, rate));
        Self { kept, waveforms }
    }

    /// Un trozo de la canción con cada parte a su volumen.
    pub fn mixed(&self, track: &Track, span: std::ops::Range<usize>, levels: [f32; PARTS]) -> Vec<[i16; 2]> {
        // Lo demás es lo que falta para completar la canción: se saca de ella.
        let rest = levels[OTHER];
        let blend = |i: usize, c: usize| {
            let kept = KEPT.iter().zip(&self.kept).map(|(part, s)| s[i][c] as f32 * (levels[*part] - rest));
            let sum = track.samples[i][c] as f32 * rest + kept.sum::<f32>();
            sum.round().clamp(i16::MIN as f32, i16::MAX as f32) as i16
        };
        span.map(|i| [blend(i, 0), blend(i, 1)]).collect()
    }

    /// Las cuatro partes en un punto. `whole` es la canción entera en ese mismo punto.
    #[inline]
    pub fn read(&self, interp: &Interpolator, whole: Frame, at: f64) -> [Frame; PARTS] {
        let mut parts = [whole; PARTS];
        for (part, samples) in KEPT.into_iter().zip(&self.kept) {
            parts[part] = interp.read(samples, at);
            for c in 0..2 {
                parts[OTHER][c] -= parts[part][c];
            }
        }
        parts
    }
}
