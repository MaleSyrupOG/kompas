//! Stems: separa una canción en batería, bajo, voz y lo demás.

pub mod file;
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
    /// Lo demás, si no es lo que falta: un archivo que ya trae sus partes puede tener la mezcla
    /// más trabajada que la suma de ellas.
    rest: Option<Vec<[i16; 2]>>,
    pub waveforms: [Waveform; PARTS],
    names: Option<[String; PARTS]>,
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
        Self { kept, rest: None, waveforms, names: None }
    }

    /// Las cuatro partes tal como vienen en un archivo, con sus nombres.
    pub fn whole(track: &Track, mut parts: [Vec<[i16; 2]>; PARTS], names: [String; PARTS]) -> Self {
        assert!(parts.iter().all(|part| part.len() == track.samples.len()));
        // Juntas, tan fuertes como la mezcla: así no hay un salto al empezar a tocarlas.
        let (mut whole, mut sum, mut peak) = (0.0, 0.0, 1);
        for (i, all) in track.samples.iter().enumerate() {
            for (c, all) in all.iter().enumerate() {
                let each = parts.each_ref().map(|part| part[i][c] as i32);
                whole += (*all as f64).powi(2);
                sum += (each.iter().sum::<i32>() as f64).powi(2);
                peak = each.iter().fold(peak, |peak, v| peak.max(v.abs()));
            }
        }
        let gain = if sum > 0.0 { (whole / sum).sqrt().clamp(0.1, 10.0) } else { 1.0 };
        let gain = gain.min(i16::MAX as f64 / peak as f64) as f32;
        if (gain - 1.0).abs() > 0.01 {
            parts.iter_mut().flatten().flatten().for_each(|v| *v = (*v as f32 * gain).round() as i16);
        }
        let waveforms = parts.each_ref().map(|part| Waveform::analyze(part, track.sample_rate));
        let [drums, bass, rest, voice] = parts;
        Self { kept: [drums, bass, voice], rest: Some(rest), waveforms, names: Some(names) }
    }

    /// Las traía el archivo: no se han separado aquí.
    pub fn built_in(&self) -> bool {
        self.rest.is_some()
    }

    pub fn name(&self, part: usize) -> &str {
        self.names.as_ref().map_or(crate::language::tr(NAMES[part]), |names| &names[part])
    }

    /// Un trozo de la canción con cada parte a su volumen.
    pub fn mixed(&self, track: &Track, span: std::ops::Range<usize>, levels: [f32; PARTS]) -> Vec<[i16; 2]> {
        // Lo demás es lo que falta para completar la canción: se saca de ella.
        let rest = levels[OTHER];
        let (base, taken) = self.rest.as_ref().map_or((&track.samples, rest), |own| (own, 0.0));
        let blend = |i: usize, c: usize| {
            let kept = KEPT.iter().zip(&self.kept).map(|(part, s)| s[i][c] as f32 * (levels[*part] - taken));
            let sum = base[i][c] as f32 * rest + kept.sum::<f32>();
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
        if let Some(rest) = &self.rest {
            parts[OTHER] = interp.read(rest, at);
        }
        parts
    }
}
