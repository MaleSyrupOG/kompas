//! Ecualizador de cada canal, con varios modelos. Todos separan el sonido en bandas que, al
//! sumarlas, dejan el volumen de cada frecuencia como estaba.

use std::f64::consts::PI;

use crate::dsp::{Biquad, FilterKind, Frame};
use crate::language::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Band {
    Low,
    /// Los medios o, con cuatro bandas, los de arriba.
    Mid,
    High,
    /// Los medios de abajo. Solo existe con cuatro bandas.
    LowMid,
}

pub const BANDS: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum EqModel {
    #[default]
    Total,
    Soft,
    Edges,
    Four,
}

impl EqModel {
    pub const ALL: [Self; 4] = [Self::Total, Self::Soft, Self::Edges, Self::Four];

    pub fn name(self) -> &'static str {
        match self {
            Self::Total => "Corte total",
            Self::Soft => "Suave",
            Self::Edges => "Extremos",
            Self::Four => "Cuatro bandas",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Total => tr("Cada mando elimina su banda del todo, con un corte seco."),
            Self::Soft => tr("Las bandas se mezclan entre sí. A cero queda un poco de cada una; la luz las quita."),
            Self::Edges => tr("HI y LO solo tocan lo más agudo y lo más grave. MID se queda con todo lo demás."),
            Self::Four => tr("Dos mandos para los medios. Cada uno elimina su banda del todo."),
        }
    }

    /// Frecuencias entre banda y banda.
    fn crossings(self) -> &'static [f64] {
        match self {
            Self::Total => &[220.0, 2600.0],
            Self::Soft => &[250.0, 2500.0],
            Self::Edges => &[110.0, 6500.0],
            Self::Four => &[120.0, 650.0, 3500.0],
        }
    }

    /// Bandas de graves a agudos.
    pub fn bands(self) -> &'static [Band] {
        match self {
            Self::Four => &[Band::Low, Band::LowMid, Band::Mid, Band::High],
            _ => &[Band::Low, Band::Mid, Band::High],
        }
    }

    /// Cortes de 24 dB por octava, o de 12.
    fn steep(self) -> bool {
        self != Self::Soft
    }
}

/// Corte Linkwitz-Riley entre dos bandas. Al sumarlas, el volumen no cambia: solo la fase.
#[derive(Clone, Copy, Default)]
struct Cross {
    low: [Biquad; 2],
    high: [Biquad; 2],
    /// En el corte suave las dos bandas salen en sentidos opuestos, y hay que girar una.
    soft: bool,
}

impl Cross {
    fn new(hz: f64, rate: f64, steep: bool) -> Self {
        let pair = |kind| [if steep { Biquad::new(kind, hz, rate) } else { Biquad::with_q(kind, hz, rate, 0.5) }; 2];
        Self { low: pair(FilterKind::LowPass), high: pair(FilterKind::HighPass), soft: !steep }
    }

    #[inline]
    fn split(&mut self, x: [f64; 2]) -> [[f64; 2]; 2] {
        let (low, high) = (self.low[0].process(x), self.high[0].process(x));
        if self.soft { [low, high.map(|v| -v)] } else { [self.low[1].process(low), self.high[1].process(high)] }
    }

    /// Filtro que cambia la fase igual que separar y volver a sumar.
    fn phase(hz: f64, rate: f64, steep: bool) -> Biquad {
        if steep {
            return Biquad::new(FilterKind::AllPass, hz, rate);
        }
        let k = (PI * (hz / rate).min(0.49)).tan();
        let a = (k - 1.0) / (k + 1.0);
        Biquad::raw([a, 1.0, 0.0], [a, 0.0])
    }
}

const CROSSINGS: usize = BANDS - 1;

/// Los filtros de un modelo.
#[derive(Clone, Copy)]
struct Bank {
    model: EqModel,
    cross: [Cross; CROSSINGS],
    /// Por cada banda, la fase que añaden los cortes que no la separan.
    phase: [[Biquad; CROSSINGS]; CROSSINGS],
}

impl Bank {
    fn new(model: EqModel, rate: f64) -> Self {
        let mut bank = Self { model, cross: Default::default(), phase: Default::default() };
        for (i, hz) in model.crossings().iter().enumerate() {
            bank.cross[i] = Cross::new(*hz, rate, model.steep());
            for band in &mut bank.phase[..i] {
                band[i] = Cross::phase(*hz, rate, model.steep());
            }
        }
        bank
    }

    /// Las bandas por separado, en el orden de [`Band`].
    #[inline]
    fn split(&mut self, x: [f64; 2]) -> [[f64; 2]; BANDS] {
        let bands = self.model.bands();
        let count = bands.len() - 1;
        let mut out = [[0.0; 2]; BANDS];
        let mut rest = x;
        for i in 0..count {
            let [mut low, high] = self.cross[i].split(rest);
            for phase in &mut self.phase[i][i + 1..count] {
                low = phase.process(low);
            }
            out[bands[i] as usize] = low;
            rest = high;
        }
        out[bands[count] as usize] = rest;
        out
    }

    #[inline]
    fn process(&mut self, x: [f64; 2], gains: &[f32; BANDS]) -> [f64; 2] {
        let bands = self.split(x);
        [0, 1].map(|c| bands.iter().zip(gains).map(|(band, gain)| band[c] * *gain as f64).sum())
    }

    fn filters(&mut self) -> impl Iterator<Item = &mut Biquad> {
        let cross = self.cross.iter_mut().flat_map(|c| c.low.iter_mut().chain(&mut c.high));
        cross.chain(self.phase.iter_mut().flatten())
    }
}

/// Muestras que dura el paso de un modelo a otro.
const CHANGE: u32 = 480;

#[derive(Clone, Copy)]
pub struct Eq {
    bank: Bank,
    /// El modelo anterior, mientras se apaga.
    old: Option<(Bank, u32)>,
    rate: f64,
}

impl Eq {
    pub fn new(model: EqModel, sample_rate: f64) -> Self {
        Self { bank: Bank::new(model, sample_rate), old: None, rate: sample_rate }
    }

    pub fn choose(&mut self, model: EqModel) {
        if model != self.bank.model {
            let old = std::mem::replace(&mut self.bank, Bank::new(model, self.rate));
            self.old = Some((old, CHANGE));
        }
    }

    /// `gains` va en el orden de [`Band`].
    #[inline]
    pub fn process(&mut self, x: Frame, gains: &[f32; BANDS]) -> [f64; 2] {
        let x = x.map(|v| v as f64);
        let y = self.bank.process(x, gains);
        let Some((old, left)) = &mut self.old else { return y };
        let before = old.process(x, gains);
        let part = *left as f64 / CHANGE as f64;
        *left -= 1;
        if *left == 0 {
            self.old = None;
        }
        [0, 1].map(|c| y[c] + (before[c] - y[c]) * part)
    }

    /// Las bandas por separado, en el orden de [`Band`].
    pub fn split(&mut self, x: Frame) -> [[f64; 2]; BANDS] {
        self.bank.split(x.map(|v| v as f64))
    }

    pub fn flush(&mut self) {
        self.bank.filters().for_each(Biquad::flush);
    }

    pub fn reset(&mut self) {
        self.bank.filters().for_each(Biquad::reset);
        self.old = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuánto deja pasar de un tono, en decibelios.
    fn response(model: EqModel, hz: f64, gains: [f32; BANDS]) -> f64 {
        let rate = 48_000.0;
        let mut eq = Eq::new(model, rate);
        let power = |v: f64| v * v;
        let (mut before, mut after) = (0.0, 0.0);
        for n in 0..48_000 {
            let x = (2.0 * PI * hz * n as f64 / rate).sin();
            let y = eq.process([x as f32; 2], &gains)[0];
            if n >= 24_000 {
                (before, after) = (before + power(x), after + power(y));
            }
        }
        10.0 * (after / before).max(1e-20).log10()
    }

    #[test]
    fn todos_los_modelos_en_el_centro_dejan_el_sonido_igual() {
        for model in EqModel::ALL {
            for hz in [30.0, 110.0, 250.0, 650.0, 1000.0, 2600.0, 3500.0, 6500.0, 15_000.0] {
                let change = response(model, hz, [1.0; BANDS]);
                assert!(change.abs() < 0.05, "{model:?} cambia {change:.2} dB a {hz} Hz");
            }
        }
    }

    #[test]
    fn cada_banda_toca_lo_suyo() {
        for model in EqModel::ALL {
            let crossings = model.crossings();
            let edges = [&[25.0], crossings, &[16_000.0]].concat();
            for (i, band) in model.bands().iter().enumerate() {
                let center = (edges[i] * edges[i + 1]).sqrt();
                let mut gains = [1.0; BANDS];
                gains[*band as usize] = 0.0;
                let own = response(model, center, gains);
                let floor = if model.steep() { -15.0 } else { -8.0 };
                assert!(own < floor, "{model:?} deja {own:.1} dB de {band:?}");
                let far = if i == 0 { 14_000.0 } else { 25.0 };
                let other = response(model, far, gains);
                assert!(other.abs() < 0.5, "{model:?} toca {other:.1} dB fuera de {band:?}");
            }
            assert!(response(model, 1000.0, [0.0; BANDS]) < -100.0);
        }
    }

    #[test]
    fn cambiar_de_modelo_no_hace_chasquidos() {
        let mut eq = Eq::new(EqModel::Total, 48_000.0);
        let mut last = 0.0;
        for n in 0..24_000 {
            if n % 3000 == 2999 {
                eq.choose(EqModel::ALL[n / 3000 % 4]);
            }
            let y = eq.process([(2.0 * PI * 200.0 * n as f64 / 48_000.0).sin() as f32 * 0.5; 2], &[1.0; BANDS])[0];
            assert!((y - last).abs() < 0.03, "salto de {} en {n}", (y - last).abs());
            last = y;
        }
    }
}
