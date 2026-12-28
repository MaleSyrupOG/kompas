//! Filtro de un solo mando, con varios modelos.

use std::f32::consts::PI;

use crate::dsp::{Frame, Smooth, Svf};
use crate::language::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FilterModel {
    #[default]
    Clean,
    Ladder,
    Gentle,
}

impl FilterModel {
    pub const ALL: [Self; 3] = [Self::Clean, Self::Ladder, Self::Gentle];

    pub fn name(self) -> &'static str {
        match self {
            Self::Clean => "Limpio",
            Self::Ladder => "Escalera",
            Self::Gentle => "Suave",
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Clean => tr("Corte rápido, con algo de resonancia."),
            Self::Ladder => tr("Como los sintetizadores antiguos: más resonancia y un poco de saturación."),
            Self::Gentle => tr("Corte lento y sin resonancia."),
        }
    }
}

/// Filtro en escalera: cuatro etapas de primer orden y una vuelta del final al principio,
/// que se satura.
#[derive(Clone, Copy, Default)]
struct Ladder {
    g: f32,
    z: [[f32; 4]; 2],
}

impl Ladder {
    /// Cuánto vuelve. Con 4 sonaría solo.
    const BACK: f32 = 2.4;
    /// A partir de qué volumen se nota la saturación.
    const DRIVE: f32 = 0.5;

    #[inline]
    fn process(&mut self, x: Frame, low: bool) -> Frame {
        let pass = 1.0 / (1.0 + self.g);
        // Lo que cada etapa deja pasar de su entrada, y lo que aporta su memoria.
        let (own, kept) = if low { (self.g * pass, pass) } else { (pass, -pass) };
        let mut out = [0.0; 2];
        for ch in 0..2 {
            let z = &mut self.z[ch];
            let past = z.iter().fold(0.0, |sum, z| sum * own + z * kept);
            let through = own.powi(4);
            // La salida depende de sí misma: se despeja en vez de usar la muestra anterior.
            let input = x[ch] * (1.0 + Self::BACK);
            let last = (through * input + past) / (1.0 + Self::BACK * through);
            let mut y = ((input - Self::BACK * last) * Self::DRIVE).tanh() / Self::DRIVE;
            for z in z {
                let v = (y - *z) * self.g * pass;
                let under = v + *z;
                *z = under + v;
                y = if low { under } else { y - under };
            }
            out[ch] = y;
        }
        out
    }
}

/// Muestras que dura el paso de un modelo a otro.
const CHANGE: u32 = 480;

/// Del centro a la izquierda quita agudos; a la derecha, graves. En el centro o apagado no
/// toca la señal.
#[derive(Clone, Copy)]
pub struct Sweep {
    /// De -1 a 1.
    pub amount: Smooth,
    /// 1 activado, 0 apagado.
    pub on: Smooth,
    model: FilterModel,
    /// El modelo anterior, mientras se apaga.
    old: Option<(FilterModel, u32)>,
    clean: [Svf; 2],
    gentle: Svf,
    ladder: Ladder,
    rate: f32,
    until_tune: u32,
}

impl Sweep {
    /// Un poco de resonancia para que se note el corte.
    const Q: [f32; 2] = [0.6, 1.9];

    pub fn new(sample_rate: f32) -> Self {
        Self {
            amount: Smooth::new(0.0, sample_rate),
            on: Smooth::new(0.0, sample_rate),
            model: FilterModel::default(),
            old: None,
            clean: [Svf::default(); 2],
            gentle: Svf::default(),
            ladder: Ladder::default(),
            rate: sample_rate,
            until_tune: 0,
        }
    }

    pub fn choose(&mut self, model: FilterModel) {
        if model != self.model {
            self.old = Some((self.model, CHANGE));
            self.model = model;
            self.forget(model);
            self.until_tune = 0;
        }
    }

    /// Lo mismo, para otra frecuencia de muestreo.
    pub fn at_rate(&self, sample_rate: f32) -> Self {
        Self {
            amount: Smooth::new(self.amount.target, sample_rate),
            on: Smooth::new(self.on.target, sample_rate),
            model: self.model,
            ..Self::new(sample_rate)
        }
    }

    fn forget(&mut self, model: FilterModel) {
        match model {
            FilterModel::Clean => self.clean.iter_mut().for_each(Svf::reset),
            FilterModel::Ladder => self.ladder.z = Default::default(),
            FilterModel::Gentle => self.gentle.reset(),
        }
    }

    #[inline]
    fn run(&mut self, model: FilterModel, x: Frame, low: bool) -> Frame {
        let side = |(under, over)| if low { under } else { over };
        match model {
            FilterModel::Clean => self.clean.iter_mut().fold(x, |y, stage| side(stage.process(y))),
            FilterModel::Ladder => self.ladder.process(x, low),
            FilterModel::Gentle => side(self.gentle.process(x)),
        }
    }

    #[inline]
    pub fn process(&mut self, x: Frame) -> Frame {
        let amount = self.amount.next();
        let wet = self.on.next() * ((amount.abs() - 0.01) / 0.05).clamp(0.0, 1.0);
        if wet <= 0.0 {
            self.until_tune = 0;
            self.old = None;
            self.forget(self.model);
            return x;
        }
        let low = amount < 0.0;
        if self.until_tune == 0 {
            self.until_tune = 16;
            let reach = amount.abs();
            let hz = if low { 20_000.0 * 0.003f32.powf(reach) } else { 20.0 * 450f32.powf(reach) };
            let g = (PI * (hz / self.rate).min(0.45)).tan();
            for (stage, q) in self.clean.iter_mut().zip(Self::Q) {
                stage.tune(g, q);
            }
            self.gentle.tune(g, 0.75);
            self.ladder.g = g;
        }
        self.until_tune -= 1;
        let mut y = self.run(self.model, x, low);
        if let Some((old, left)) = self.old {
            let before = self.run(old, x, low);
            let part = left as f32 / CHANGE as f32;
            y = [0, 1].map(|c| y[c] + (before[c] - y[c]) * part);
            self.old = if left > 1 { Some((old, left - 1)) } else { None };
        }
        [0, 1].map(|c| x[c] + (y[c] - x[c]) * wet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Cuánto deja pasar de un tono flojo, en decibelios.
    fn response(model: FilterModel, amount: f32, hz: f32) -> f32 {
        let mut sweep = Sweep::new(48_000.0);
        sweep.choose(model);
        (sweep.amount.target, sweep.on.target) = (amount, 1.0);
        let (mut before, mut after) = (0.0, 0.0);
        for n in 0..48_000 {
            let x = 0.05 * (2.0 * PI * (hz * n as f32 / 48_000.0).fract()).sin();
            let y = sweep.process([x; 2])[0];
            assert!(y.is_finite() && y.abs() < 1.0);
            if n >= 24_000 {
                (before, after) = (before + x * x, after + y * y);
            }
        }
        10.0 * (after / before).max(1e-12).log10()
    }

    #[test]
    fn todos_los_modelos_quitan_el_lado_que_toca() {
        for model in FilterModel::ALL {
            // A media vuelta corta hacia 1100 Hz por la izquierda y 420 Hz por la derecha.
            let [bass, treble] = [80.0, 9000.0].map(|hz| response(model, -0.5, hz));
            assert!(bass.abs() < 1.5 && treble < -24.0, "{model:?} a la izquierda: {bass:.1} y {treble:.1} dB");
            let [bass, treble] = [80.0, 9000.0].map(|hz| response(model, 0.5, hz));
            assert!(treble.abs() < 1.5 && bass < -24.0, "{model:?} a la derecha: {bass:.1} y {treble:.1} dB");
            assert!(response(model, 0.0, 1000.0).abs() < 0.01);
        }
        // Junto al corte, la escalera es la que más resuena y la suave no resuena.
        let [clean, ladder, gentle] = FilterModel::ALL.map(|model| response(model, -0.5, 1000.0));
        assert!(ladder > clean + 1.0 && gentle < 0.0, "{clean:.1}, {ladder:.1} y {gentle:.1} dB");
    }

    #[test]
    fn aguanta_barridos_rapidos_y_cambios_de_modelo() {
        let mut sweep = Sweep::new(48_000.0);
        sweep.on.target = 1.0;
        let mut last = 0.0;
        for n in 0..96_000 {
            let t = n as f32 / 48_000.0;
            sweep.amount.target = (2.0 * PI * 0.7 * t).sin();
            if n % 5000 == 4999 {
                sweep.choose(FilterModel::ALL[n / 5000 % 3]);
            }
            let y = sweep.process([0.4 * (2.0 * PI * 110.0 * t).sin(); 2])[0];
            assert!(y.is_finite() && y.abs() < 1.5 && (y - last).abs() < 0.08, "{y} tras {last} en {n}");
            last = y;
        }
    }
}
