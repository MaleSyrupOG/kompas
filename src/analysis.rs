//! Detección del BPM y de la rejilla de tiempos. Corre al cargar la pista, fuera
//! del hilo de audio.
//!
//! 1. Se mide cuánto "ataca" el sonido cada 5 ms (curva de ataques).
//! 2. La autocorrelación de esa curva da el tempo aproximado.
//! 3. Si un tempo fijo explica toda la pista, se afina con la pista entera.
//! 4. Si no, se siguen los golpes uno a uno y se resumen en tramos.

use std::f64::consts::TAU;

use rustfft::{FftPlanner, num_complex::Complex};

use crate::grid::{Grid, Marker};

/// Medidas por segundo de la curva de ataques.
const RATE: f64 = 200.0;
const FFT: usize = 1024;
const BANDS: usize = 24;
/// Bandas que cuentan como graves, donde vive el bombo.
const LOW_BANDS: usize = 4;
const MIN_BPM: f64 = 62.0;
const MAX_BPM: f64 = 195.0;

struct Onsets {
    /// Ataques en todo el espectro.
    full: Vec<f64>,
    /// Ataques solo en graves.
    low: Vec<f64>,
    /// Ataques en graves sin comprimir: aquí el bombo destaca sobre el bajo.
    kick: Vec<f64>,
    /// Energía por bandas, en escala logarítmica.
    bands: Vec<[f32; BANDS]>,
}

pub fn detect(samples: &[[i16; 2]], sample_rate: u32) -> Option<Grid> {
    let rate = sample_rate as f64;
    if (samples.len() as f64) < rate * 3.0 {
        return None;
    }
    let onsets = Onsets::measure(samples, rate);
    let curve: Vec<f64> = (0..onsets.full.len())
        .map(|i| onsets.full[i] + 0.5 * onsets.low[i] + onsets.kick[i])
        .collect();
    let rough = rough_bpm(&curve)?;
    let fixed = refine_bpm(&curve, rough);
    let attacks = Attacks::measure(samples, rate);
    let seconds = samples.len() as f64 / rate;

    let markers = if is_steady(&curve, fixed) {
        let period = 60.0 / snap_bpm(fixed, seconds);
        let phase = fold_phase(&onsets, period);
        let count = ((seconds - phase) / period).floor().max(4.0) as usize;
        let times: Vec<f64> = (0..=count).map(|i| phase + i as f64 * period).collect();
        let start = phase + attacks.offset(&times);
        vec![(start, 0.0), (start + period * 4.0, 4.0)]
    } else {
        let mut times = track_beats(&curve, fixed);
        if times.len() < 8 {
            return None;
        }
        let offset = attacks.offset(&times);
        times.iter_mut().for_each(|t| *t += offset);
        summarize(&times)
    };
    let markers = markers.into_iter().map(|(t, beat)| Marker { frame: t * rate, beat }).collect();
    let grid = Grid::from_markers(markers)?;
    let bar = bar_start(&onsets, &grid, rate, seconds);
    Some(grid.with_bar_at(grid.frame_at(bar)))
}

impl Onsets {
    fn measure(samples: &[[i16; 2]], rate: f64) -> Self {
        // Las pistas de más de 48 kHz se leen a saltos: aquí no hace falta tanto detalle.
        let skip = (rate / 50_000.0).ceil().max(1.0) as usize;
        let local = rate / skip as f64;
        let fft = FftPlanner::<f32>::new().plan_fft_forward(FFT);
        let window: Vec<f32> = (0..FFT)
            .map(|i| (0.5 - 0.5 * (TAU * i as f64 / FFT as f64).cos()) as f32 / 32768.0)
            .collect();
        // Límites de las bandas: crecen en proporción, de 30 Hz a 12 kHz.
        let bin = |hz: f64| (hz * FFT as f64 / local).round() as usize;
        let mut edges = vec![1usize];
        for b in 1..=BANDS {
            let top = (local * 0.45).min(12_000.0);
            let hz = 30.0 * (top / 30.0).powf(b as f64 / BANDS as f64);
            edges.push(bin(hz).max(edges[b - 1] + 1));
        }

        let count = (samples.len() as f64 / rate * RATE) as usize;
        let mut bands = Vec::with_capacity(count);
        let mut buffer = vec![Complex::default(); FFT];
        let mut scratch = vec![Complex::default(); fft.get_inplace_scratch_len()];
        for n in 0..count {
            let center = (n as f64 / RATE * local) as isize;
            for (i, (slot, w)) in buffer.iter_mut().zip(&window).enumerate() {
                let at = (center - FFT as isize / 2 + i as isize) * skip as isize;
                let s = usize::try_from(at).ok().and_then(|at| samples.get(at));
                let v = s.map_or(0.0, |s| (s[0] as f32 + s[1] as f32) * 0.5);
                *slot = Complex::new(v * w, 0.0);
            }
            fft.process_with_scratch(&mut buffer, &mut scratch);
            let mut row = [0.0f32; BANDS];
            for (b, out) in row.iter_mut().enumerate() {
                let bins = &buffer[edges[b]..edges[b + 1]];
                let mean = bins.iter().map(|c| c.norm()).sum::<f32>() / bins.len() as f32;
                *out = (1.0 + 60.0 * mean).ln();
            }
            bands.push(row);
        }

        let flux = |from: usize, to: usize| -> Vec<f64> {
            (0..count)
                .map(|n| {
                    let Some(before) = n.checked_sub(3) else { return 0.0 };
                    let rise = |b: usize| (bands[n][b] - bands[before][b]).max(0.0) as f64;
                    (from..to).map(rise).sum::<f64>() / (to - from) as f64
                })
                .collect()
        };
        let linear = |n: usize| (0..LOW_BANDS).map(|b| bands[n][b].exp() as f64).sum::<f64>();
        let kick = (0..count).map(|n| (linear(n) - linear(n.saturating_sub(3))).max(0.0)).collect();
        let level = (0..count).map(linear).sum::<f64>() / count as f64;
        Self {
            full: normalize(flux(0, BANDS), 0.12),
            low: normalize(flux(0, LOW_BANDS), 0.12),
            kick: normalize(kick, level * 0.12),
            bands,
        }
    }
}

/// Media móvil centrada.
fn smooth(x: &[f64], half: usize) -> Vec<f64> {
    let mut sums = vec![0.0; x.len() + 1];
    for (i, v) in x.iter().enumerate() {
        sums[i + 1] = sums[i] + v;
    }
    (0..x.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(half), (i + half + 1).min(x.len()));
            (sums[b] - sums[a]) / (b - a) as f64
        })
        .collect()
}

/// Quita el nivel de fondo y deja la curva con desviación típica 1. Si apenas
/// varía (menos de `floor`), no hay ataques y se queda casi a cero.
fn normalize(x: Vec<f64>, floor: f64) -> Vec<f64> {
    let base = smooth(&x, (RATE * 0.4) as usize);
    let mut out: Vec<f64> = x.iter().zip(base).map(|(v, b)| (v - b).max(0.0)).collect();
    let mean = out.iter().sum::<f64>() / out.len() as f64;
    let var = out.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / out.len() as f64;
    let scale = 1.0 / var.sqrt().max(floor).max(1e-9);
    // Un golpe suelto muy fuerte no debe pesar más que todo el resto.
    out.iter_mut().for_each(|v| *v = (*v * scale).min(6.0));
    out
}

fn autocorrelation(x: &[f64], max_lag: usize) -> Vec<f64> {
    let mean = x.iter().sum::<f64>() / x.len() as f64;
    let size = (x.len() + max_lag + 1).next_power_of_two();
    let mut planner = FftPlanner::<f64>::new();
    let mut buffer: Vec<Complex<f64>> = x.iter().map(|v| Complex::new(v - mean, 0.0)).collect();
    buffer.resize(size, Complex::default());
    planner.plan_fft_forward(size).process(&mut buffer);
    buffer.iter_mut().for_each(|c| *c = Complex::new(c.norm_sqr(), 0.0));
    planner.plan_fft_inverse(size).process(&mut buffer);
    let zero = buffer[0].re.max(x.len() as f64 * size as f64 * 0.05);
    (0..=max_lag)
        .map(|lag| buffer[lag].re / zero * x.len() as f64 / (x.len() - lag.min(x.len() - 1)) as f64)
        .collect()
}

fn sample(x: &[f64], at: f64) -> f64 {
    let i = at.floor().max(0.0) as usize;
    let f = at - i as f64;
    let get = |i: usize| x.get(i).copied().unwrap_or(0.0);
    get(i) * (1.0 - f) + get(i + 1) * f
}

/// Preferencia suave por los tempos habituales, para elegir entre 87 y 174.
fn prior(bpm: f64) -> f64 {
    let octaves = (bpm / 126.0).log2();
    (-0.5 * (octaves / 0.75).powi(2)).exp()
}

/// Puntuación de un periodo: se repite a uno, dos y cuatro golpes.
fn comb(acf: &[f64], lag: f64) -> f64 {
    sample(acf, lag) + 0.7 * sample(acf, 2.0 * lag) + 0.7 * sample(acf, 4.0 * lag)
}

fn rough_bpm(curve: &[f64]) -> Option<f64> {
    let max_lag = (4.2 * 60.0 / MIN_BPM * RATE) as usize;
    let acf = autocorrelation(curve, max_lag.min(curve.len() - 1));
    let mut best = (0.0, 0.0);
    let mut bpm = MIN_BPM;
    while bpm <= MAX_BPM {
        let score = comb(&acf, 60.0 / bpm * RATE);
        if score * prior(bpm) > best.0 {
            best = (score * prior(bpm), bpm);
        }
        bpm *= 1.001;
    }
    // Sin ataques, o sin repetición clara, no hay ritmo: voz, ambiente, silencio.
    let power = curve.iter().map(|v| v * v).sum::<f64>() / curve.len() as f64;
    let clear = power > 0.5 && comb(&acf, 60.0 / best.1.max(1.0) * RATE) > 0.12;
    (best.1 > 0.0 && clear).then_some(best.1)
}

/// Suma compleja de la curva a una frecuencia: mide cuánto late a ese ritmo.
fn pulse(curve: &[f64], offset: usize, hz: f64) -> Complex<f64> {
    let turn = Complex::from_polar(1.0, -TAU * hz / RATE);
    let mut phasor = Complex::from_polar(1.0, -TAU * hz * offset as f64 / RATE);
    let mut sum = Complex::default();
    for (i, v) in curve.iter().enumerate() {
        sum += phasor * v;
        phasor *= turn;
        if i % 1024 == 1023 {
            phasor /= phasor.norm();
        }
    }
    sum
}

fn refine_bpm(curve: &[f64], rough: f64) -> f64 {
    let seconds = curve.len() as f64 / RATE;
    let score = |bpm: f64| -> f64 {
        [1.0, 2.0, 4.0].iter().map(|h| pulse(curve, 0, bpm / 60.0 * h).norm()).sum()
    };
    // El pico se estrecha cuanto más larga es la pista: primero un barrido, luego se afina.
    let mut step = (60.0 / seconds / 10.0).min(rough * 0.002);
    let reach = rough * 0.012;
    let count = (reach / step).ceil() as i32;
    let mut best = rough;
    let mut top = 0.0;
    for i in -count..=count {
        let bpm = rough + i as f64 * step;
        let s = score(bpm);
        if s > top {
            (top, best) = (s, bpm);
        }
    }
    for _ in 0..8 {
        step *= 0.5;
        for bpm in [best - step, best + step] {
            let s = score(bpm);
            if s > top {
                (top, best) = (s, bpm);
            }
        }
    }
    best
}

/// Redondea a un BPM entero o a medias si eso no desplaza los golpes de forma audible.
fn snap_bpm(bpm: f64, seconds: f64) -> f64 {
    for unit in [1.0, 0.5] {
        let round = (bpm / unit).round() * unit;
        if (round - bpm).abs() / bpm * seconds < 0.018 {
            return round;
        }
    }
    bpm
}

/// ¿Va toda la pista al mismo tempo? Se mira, por tramos de unos ocho segundos,
/// si los golpes caen siempre en el mismo sitio de la rejilla fija.
fn is_steady(curve: &[f64], bpm: f64) -> bool {
    let hz = bpm / 60.0;
    let size = (RATE * 16.0 / hz) as usize;
    let mut agreed = Vec::new();
    let mut other_tempo = 0;
    for (i, part) in curve.chunks(size).enumerate().filter(|(_, p)| p.len() > size / 2) {
        let total = part.iter().sum::<f64>().max(1e-9);
        // El pulso a medio golpe no se despista cuando el bombo calla y quedan
        // solo los contratiempos.
        let beat = |hz: f64| pulse(part, i * size, hz).norm();
        let here = pulse(part, i * size, hz * 2.0);
        let strength = here.norm() + beat(hz);
        let nearby = (-24..=24)
            .map(|k| hz * (1.0 + k as f64 * 0.006))
            .map(|hz| beat(hz) + beat(hz * 2.0))
            .fold(0.0, f64::max);
        // Los tramos sin pulso claro no opinan.
        if nearby / total < 0.25 {
            continue;
        }
        if strength > nearby * 0.75 {
            agreed.push(here / here.norm());
        } else {
            other_tempo += 1;
        }
    }
    let mean: Complex<f64> = agreed.iter().sum();
    let mean = mean / mean.norm().max(1e-9);
    let near = agreed.iter().filter(|s| ((*s * mean.conj()).arg() / TAU).abs() < 0.14).count();
    near as f64 >= (agreed.len() + other_tempo) as f64 * 0.8
}

/// Dónde cae el golpe dentro del periodo, en segundos. Pesa más el bombo.
fn fold_phase(onsets: &Onsets, period: f64) -> f64 {
    const BINS: usize = 200;
    let mut fold = [0.0; BINS];
    for (n, (full, kick)) in onsets.full.iter().zip(&onsets.kick).enumerate() {
        let phase = (n as f64 / RATE / period).fract();
        fold[(phase * BINS as f64) as usize % BINS] += full + 3.0 * kick;
    }
    let around = |i: usize| -> f64 {
        (-3i32..=3).map(|d| fold[(i as i32 + d).rem_euclid(BINS as i32) as usize] * (4 - d.abs()) as f64).sum()
    };
    let best = (0..BINS).max_by(|a, b| around(*a).total_cmp(&around(*b))).unwrap_or(0);
    (best as f64 + 0.5) / BINS as f64 * period
}

/// Subidas de volumen con detalle de 1 ms, para clavar la rejilla en el ataque.
struct Attacks(Vec<f64>);

impl Attacks {
    const RATE: f64 = 1000.0;

    fn measure(samples: &[[i16; 2]], rate: f64) -> Self {
        let count = (samples.len() as f64 / rate * Self::RATE) as usize;
        let level: Vec<f64> = (0..count)
            .map(|n| {
                let from = (n as f64 / Self::RATE * rate) as usize;
                let to = (((n + 1) as f64 / Self::RATE * rate) as usize).min(samples.len());
                let sum: f64 = samples[from..to].iter().map(|s| (s[0] as f64 + s[1] as f64).abs()).sum();
                sum / (to - from).max(1) as f64 / 65536.0
            })
            .collect();
        let slow = |i: usize, n: usize| level[i.saturating_sub(n)..i].iter().sum::<f64>() / n as f64;
        Self((0..count).map(|i| (level[i] + level[(i + 1).min(count - 1)] - 2.0 * slow(i, 4)).max(0.0)).collect())
    }

    /// Corrección media, en segundos, para que los golpes caigan en el ataque.
    fn offset(&self, times: &[f64]) -> f64 {
        const REACH: i64 = 35;
        let mut fold = vec![0.0; (2 * REACH + 1) as usize];
        for t in times {
            let center = (t * Self::RATE).round() as i64;
            let window = |d: i64| usize::try_from(center + d).ok().and_then(|i| self.0.get(i)).copied().unwrap_or(0.0);
            let top = (-REACH..=REACH).map(window).fold(1e-6, f64::max);
            for (slot, d) in fold.iter_mut().zip(-REACH..=REACH) {
                // Cada golpe vota lo mismo, suene fuerte o flojo.
                *slot += window(d) / top.max(0.02);
            }
        }
        let score = |i: usize| {
            let get = |i: Option<usize>| i.and_then(|i| fold.get(i)).copied().unwrap_or(0.0);
            get(i.checked_sub(1)) + 2.0 * fold[i] + get(Some(i + 1))
        };
        let best = (0..fold.len()).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap_or(REACH as usize);
        (best as i64 - REACH) as f64 / Self::RATE
    }
}

/// Periodo del pulso, en medidas de la curva, a lo largo de la pista.
fn local_periods(curve: &[f64], bpm: f64) -> Vec<f64> {
    let base = 60.0 / bpm * RATE;
    // Candidatos en escala logarítmica, alrededor del tempo general.
    const STEPS: i32 = 60;
    let candidates: Vec<f64> = (-STEPS..=STEPS).map(|i| base * 1.0055f64.powi(i)).collect();
    let half = (RATE * 5.0) as usize;
    let hop = RATE as usize;
    let max_lag = (candidates[candidates.len() - 1] * 4.0) as usize + 2;
    let scores: Vec<Vec<f64>> = (0..curve.len().div_ceil(hop))
        .map(|w| {
            let center = w * hop;
            let part = &curve[center.saturating_sub(half)..(center + half).min(curve.len())];
            let acf = autocorrelation(part, max_lag.min(part.len() - 1));
            candidates.iter().map(|lag| comb(&acf, *lag)).collect()
        })
        .collect();
    // Camino que puntúa alto sin dar saltos bruscos de tempo.
    let n = candidates.len();
    let mut total = scores[0].clone();
    let mut from = vec![vec![0usize; n]];
    for row in &scores[1..] {
        let mut next = vec![0.0; n];
        let mut back = vec![0; n];
        for i in 0..n {
            let (best, value) = (i.saturating_sub(12)..(i + 13).min(n))
                .map(|j| (j, total[j] - 0.012 * (i as f64 - j as f64).powi(2)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap_or((i, total[i]));
            (next[i], back[i]) = (value + row[i], best);
        }
        total = next;
        from.push(back);
    }
    let mut at = (0..n).max_by(|a, b| total[*a].total_cmp(&total[*b])).unwrap_or(n / 2);
    let mut path = vec![0.0; scores.len()];
    for w in (0..scores.len()).rev() {
        path[w] = candidates[at];
        at = from[w][at];
    }
    path
}

/// Sigue los golpes uno a uno con programación dinámica. Devuelve sus tiempos en segundos.
fn track_beats(curve: &[f64], bpm: f64) -> Vec<f64> {
    let periods = local_periods(curve, bpm);
    let period = |n: usize| sample(&periods, (n as f64 / RATE).min(periods.len() as f64 - 1.0));
    let soft = smooth(curve, 2);
    const TIGHT: f64 = 600.0;
    let mut score = vec![0.0; curve.len()];
    let mut from = vec![usize::MAX; curve.len()];
    for n in 0..curve.len() {
        let p = period(n);
        let (near, far) = ((p * 0.6) as usize, (p * 1.6) as usize);
        let mut best = (0.0, usize::MAX);
        for lag in near.max(1)..=far.min(n) {
            let s = score[n - lag] - TIGHT * (lag as f64 / p).ln().powi(2);
            if s > best.0 {
                best = (s, n - lag);
            }
        }
        score[n] = soft[n] + best.0;
        from[n] = best.1;
    }
    let tail = curve.len().saturating_sub((period(curve.len() - 1) * 1.5) as usize);
    let Some(mut at) = (tail..curve.len()).max_by(|a, b| score[*a].total_cmp(&score[*b])) else {
        return Vec::new();
    };
    let mut beats = Vec::new();
    while at != usize::MAX {
        // Interpola el pico entre medidas vecinas.
        let get = |i: usize| soft.get(i).copied().unwrap_or(0.0);
        let (a, b, c) = (get(at.wrapping_sub(1)), get(at), get(at + 1));
        let bend = a - 2.0 * b + c;
        let shift = if bend < -1e-9 { (0.5 * (a - c) / bend).clamp(-0.5, 0.5) } else { 0.0 };
        beats.push((at as f64 + shift) / RATE);
        at = from[at];
    }
    beats.reverse();
    beats
}

/// Resume los golpes en el menor número de tramos rectos que no se desvíe de forma audible.
fn summarize(times: &[f64]) -> Vec<(f64, f64)> {
    // Primero se quita el temblor de cada golpe: recta local sobre los ocho vecinos.
    let clean: Vec<f64> = (0..times.len())
        .map(|i| {
            let half = 4.min(i).min(times.len() - 1 - i);
            let part = &times[i - half..=i + half];
            part.iter().sum::<f64>() / part.len() as f64
        })
        .collect();
    let mut keep = vec![0, times.len() - 1];
    let mut pending = vec![(0, times.len() - 1)];
    while let Some((a, b)) = pending.pop() {
        let line = |i: usize| clean[a] + (clean[b] - clean[a]) * (i - a) as f64 / (b - a) as f64;
        let worst = (a + 1..b)
            .map(|i| (i, (clean[i] - line(i)).abs()))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        if let Some((i, error)) = worst
            && error > 0.010
        {
            keep.push(i);
            pending.extend([(a, i), (i, b)]);
        }
    }
    keep.sort_unstable();
    keep.into_iter().map(|i| (clean[i], i as f64)).collect()
}

/// Golpe que empieza un compás: los cambios de la música suelen caer ahí.
fn bar_start(onsets: &Onsets, grid: &Grid, rate: f64, seconds: f64) -> f64 {
    let first = grid.beat_at(0.0).ceil() as i64;
    let last = grid.beat_at(seconds * rate).floor() as i64;
    let at = |beat: i64| (grid.frame_at(beat as f64) / rate * RATE).max(0.0) as usize;
    // Sonido medio de cada golpe, por bandas.
    let rows: Vec<[f32; BANDS]> = (first..last)
        .map(|beat| {
            let part = &onsets.bands[at(beat).min(onsets.bands.len() - 1)..at(beat + 1).min(onsets.bands.len())];
            let mut mean = [0.0; BANDS];
            for row in part {
                for (m, v) in mean.iter_mut().zip(row) {
                    *m += v / part.len() as f32;
                }
            }
            mean
        })
        .collect();
    let mut votes = [0.0f64; 4];
    const SPAN: usize = 8;
    for i in 0..rows.len() {
        let before = &rows[i.saturating_sub(SPAN)..i];
        let after = &rows[i..(i + SPAN).min(rows.len())];
        let mean = |part: &[[f32; BANDS]], b: usize| {
            part.iter().map(|r| r[b]).sum::<f32>() / part.len().max(1) as f32
        };
        let change: f64 = (0..BANDS).map(|b| ((mean(after, b) - mean(before, b)) as f64).powi(2)).sum();
        votes[(first + i as i64).rem_euclid(4) as usize] += change.powi(2);
    }
    let best = (0..4).max_by(|a, b| votes[*a].total_cmp(&votes[*b])).unwrap_or(0) as i64;
    (first + (best - first).rem_euclid(4)) as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f64 = 44_100.0;

    /// Ritmo sintético: bombo en cada golpe, caja en pares, charles a contratiempo
    /// y una línea de bajo que cambia cada compás. `at(beat)` da el segundo de cada golpe.
    fn song(seconds: f64, first: f64, at: impl Fn(f64) -> f64) -> Vec<[i16; 2]> {
        let mut out = vec![0.0f64; (seconds * SR) as usize];
        let mut noise = 12345u32;
        let mut random = move || {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            noise as f64 / u32::MAX as f64 * 2.0 - 1.0
        };
        let mut add = |time: f64, length: f64, f: &mut dyn FnMut(f64) -> f64| {
            let start = (time * SR).round().max(0.0) as usize;
            for i in 0..(length * SR) as usize {
                if let Some(slot) = out.get_mut(start + i) {
                    *slot += f(i as f64 / SR);
                }
            }
        };
        let mut beat = first;
        while at(beat) < seconds {
            let t = at(beat);
            let index = beat as i64;
            // Cada 32 golpes hay 8 sin bombo, como en una canción real.
            if index.rem_euclid(32) < 24 {
                add(t, 0.25, &mut |x| (TAU * (50.0 * x + 3.0 * (1.0 - (-x * 40.0).exp()))).sin() * (-x * 12.0).exp() * 0.6);
            }
            if index.rem_euclid(2) == 1 {
                add(t, 0.15, &mut |x| random() * (-x * 25.0).exp() * 0.2);
            }
            add(at(beat + 0.5), 0.05, &mut |x| random() * (-x * 80.0).exp() * 0.12);
            let note = 55.0 * [1.0, 1.2, 1.5, 1.33][index.div_euclid(8).rem_euclid(4) as usize];
            add(at(beat + 0.5), 0.2, &mut |x| (TAU * note * x).sin() * (-x * 6.0).exp() * 0.25);
            beat += 1.0;
        }
        out.iter().map(|v| [(v.clamp(-1.0, 1.0) * 32000.0) as i16; 2]).collect()
    }

    /// Error de la rejilla en milisegundos frente a los golpes reales: (medio, máximo).
    fn errors(grid: &Grid, seconds: f64, at: impl Fn(f64) -> f64) -> (f64, f64) {
        let mut list = Vec::new();
        let mut beat = 4.0;
        while at(beat) < seconds - 2.0 {
            let frame = at(beat) * SR;
            list.push((grid.nearest_beat(frame) - frame).abs() / SR * 1000.0);
            beat += 1.0;
        }
        (list.iter().sum::<f64>() / list.len() as f64, list.iter().copied().fold(0.0, f64::max))
    }

    #[test]
    fn acierta_el_tempo_fijo_y_donde_cae_cada_golpe() {
        for bpm in [90.0, 100.0, 122.0, 128.0, 126.37, 140.0, 174.0] {
            let at = |b: f64| 0.31 + b * 60.0 / bpm;
            let grid = detect(&song(90.0, 0.0, at), SR as u32).expect("tiene ritmo");
            let found = grid.bpm_at(0.0, SR as u32);
            assert!(grid.is_constant(), "{bpm}: ha salido variable");
            assert!((found - bpm).abs() < 0.02, "{bpm}: ha salido {found}");
            let (mean, worst) = errors(&grid, 90.0, at);
            assert!(worst < 6.0, "{bpm}: error medio {mean:.1} ms, máximo {worst:.1} ms");
            let bar = grid.beat_at(at(16.0) * SR).round().rem_euclid(4.0);
            assert_eq!(bar, 0.0, "{bpm}: el compás empieza donde no es");
        }
    }

    #[test]
    fn sigue_un_tempo_que_cambia() {
        // Un batería que oscila un 3 %, y una pista que pasa de 110 a 124.
        let drift = |b: f64| 0.2 + b * 60.0 / 112.0 + 0.35 * (b / 40.0).sin();
        let ramp = |b: f64| {
            let (slow, fast) = (60.0 / 110.0, 60.0 / 124.0);
            0.2 + if b < 80.0 {
                b * slow
            } else if b < 112.0 {
                let x = b - 80.0;
                80.0 * slow + x * slow + x * x / 64.0 * (fast - slow)
            } else {
                80.0 * slow + 16.0 * (slow + fast) + (b - 112.0) * fast
            }
        };
        let cases: [(&str, &dyn Fn(f64) -> f64); 2] = [("deriva", &drift), ("cambio", &ramp)];
        for (name, at) in cases {
            let grid = detect(&song(110.0, 0.0, at), SR as u32).expect("tiene ritmo");
            assert!(!grid.is_constant(), "{name}: ha salido fija");
            let (mean, worst) = errors(&grid, 110.0, at);
            assert!(mean < 8.0 && worst < 35.0, "{name}: medio {mean:.1} ms, máximo {worst:.1} ms");
        }
    }

    #[test]
    fn no_inventa_ritmo_donde_no_lo_hay() {
        assert!(detect(&vec![[0; 2]; SR as usize * 20], SR as u32).is_none());
        let hum: Vec<[i16; 2]> =
            (0..SR as usize * 20).map(|i| [((i as f64 * 220.0 * TAU / SR).sin() * 9000.0) as i16; 2]).collect();
        assert!(detect(&hum, SR as u32).is_none());
        assert!(detect(&[[0; 2]; 100], SR as u32).is_none());
    }

    #[test]
    fn redondea_solo_si_no_se_nota() {
        assert_eq!(snap_bpm(128.004, 300.0), 128.0);
        assert_eq!(snap_bpm(127.504, 200.0), 127.5);
        assert_eq!(snap_bpm(126.37, 300.0), 126.37);
    }
}
