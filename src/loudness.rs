//! Volumen percibido de una pista entera, según la recomendación ITU-R BS.1770.

use std::f64::consts::PI;

use crate::dsp::Biquad;

/// Volumen al que se llevan todas las pistas, en LUFS.
pub const TARGET: f64 = -13.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Loudness {
    pub lufs: f64,
    /// Muestra más alta, en decibelios.
    pub peak: f64,
}

/// Refuerza los agudos y quita los graves más profundos, como hace el oído.
fn weighting(rate: f64) -> [Biquad; 2] {
    let shape = |hz: f64, q: f64| {
        let k = (PI * hz / rate).tan();
        let a0 = 1.0 + k / q + k * k;
        (k, a0, [2.0 * (k * k - 1.0) / a0, (1.0 - k / q + k * k) / a0])
    };
    let q = 0.707_175_236_955_419_6;
    let (k, a0, a) = shape(1_681.974_450_955_533, q);
    let high = 10f64.powf(3.999_843_853_973_347 / 20.0);
    let band = high.powf(0.499_666_774_154_541_6);
    let b = [high + band * k / q + k * k, 2.0 * (k * k - high), high - band * k / q + k * k];
    let shelf = Biquad::raw(b.map(|v| v / a0), a);
    let (_, _, a) = shape(38.135_470_876_024_44, 0.500_327_037_323_877_3);
    [shelf, Biquad::raw([1.0, -2.0, 1.0], a)]
}

/// Volumen integrado. `None` si la pista es silencio.
pub fn measure(samples: &[[i16; 2]], sample_rate: u32) -> Option<Loudness> {
    let mut filters = weighting(sample_rate as f64);
    let tenth = (sample_rate / 10).max(1) as usize;
    let energy: Vec<f64> = samples
        .chunks_exact(tenth)
        .map(|part| {
            let total: f64 = part
                .iter()
                .map(|s| {
                    let mut x = s.map(|v| v as f64 / 32768.0);
                    for f in &mut filters {
                        x = f.process(x);
                    }
                    x[0] * x[0] + x[1] * x[1]
                })
                .sum();
            filters.iter_mut().for_each(Biquad::flush);
            total / tenth as f64
        })
        .collect();
    // Bloques de 0,4 s. Los silencios y las partes muy bajas no cuentan.
    let blocks: Vec<f64> = energy.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let mean = |floor: f64| {
        let loud = blocks.iter().filter(|b| **b > floor);
        let (sum, count) = loud.fold((0.0, 0usize), |(s, n), b| (s + b, n + 1));
        (count > 0).then(|| sum / count as f64)
    };
    let silence = 10f64.powf((-70.0 + 0.691) / 10.0);
    let first = mean(silence)?;
    let lufs = -0.691 + 10.0 * mean((first / 10.0).max(silence))?.log10();
    let top = samples.iter().flatten().map(|v| v.unsigned_abs()).max().unwrap_or(0).max(1);
    Some(Loudness { lufs, peak: 20.0 * (top as f64 / 32768.0).log10() })
}

/// Ganancia en decibelios que iguala la pista a las demás. Nunca sube tanto que sature.
pub fn correction(loudness: Option<Loudness>) -> f64 {
    loudness.map_or(0.0, |l| (TARGET - l.lufs).min(-l.peak).clamp(-12.0, 12.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(level: f64, seconds: usize, rate: u32) -> Vec<[i16; 2]> {
        (0..seconds * rate as usize)
            .map(|i| [((2.0 * PI * 997.0 * i as f64 / rate as f64).sin() * level * 32767.0) as i16; 2])
            .collect()
    }

    #[test]
    fn mide_como_dice_la_norma() {
        // Un tono estéreo de 1 kHz con picos a -23 dB mide -23 LUFS.
        for rate in [44_100, 48_000] {
            let mut samples = tone(10f64.powf(-23.0 / 20.0), 10, rate);
            let measured = measure(&samples, rate).unwrap().lufs;
            assert!((measured + 23.0).abs() < 0.1, "{rate} Hz: {measured}");
            // El silencio del final no cambia el resultado.
            samples.resize(samples.len() * 2, [0; 2]);
            assert!((measure(&samples, rate).unwrap().lufs - measured).abs() < 0.2);
        }
        assert_eq!(measure(&vec![[0; 2]; 96_000], 48_000), None);
        let correct = |lufs, peak| correction(Some(Loudness { lufs, peak }));
        assert_eq!(correct(-8.0, 0.0), -5.0);
        assert_eq!(correct(-19.0, -10.0), 6.0);
        // Subirla los 6 dB que le faltan saturaría los picos.
        assert_eq!(correct(-19.0, -2.0), 2.0);
    }
}
