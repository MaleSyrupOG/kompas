//! Resumen de la pista para dibujarla: pico y energía por bandas cada pocas muestras.

use crate::eq::{BANDS, Eq, EqModel};

/// Muestras de audio que resume cada columna.
pub const BIN: usize = 256;
/// Columnas de la vista general de la pista.
pub const OVERVIEW: usize = 1000;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Column {
    pub peak: u8,
    pub low: u8,
    pub mid: u8,
    pub high: u8,
}

impl Column {
    pub fn max(self, o: Self) -> Self {
        Self {
            peak: self.peak.max(o.peak),
            low: self.low.max(o.low),
            mid: self.mid.max(o.mid),
            high: self.high.max(o.high),
        }
    }
}

#[derive(Default)]
pub struct Waveform {
    pub detail: Vec<Column>,
    pub overview: Vec<Column>,
}

/// Resume el sonido por trozos seguidos.
pub struct Painter {
    eq: Eq,
}

impl Painter {
    pub fn new(sample_rate: u32) -> Self {
        Self { eq: Eq::new(EqModel::Total, sample_rate as f64) }
    }

    /// Resume el siguiente trozo.
    pub fn column(&mut self, samples: &[[i16; 2]]) -> Column {
        let mut peak = 0.0f32;
        let mut bands = [0.0f64; BANDS];
        for s in samples {
            let x = [s[0] as f32 / 32768.0, s[1] as f32 / 32768.0];
            peak = peak.max(x[0].abs()).max(x[1].abs());
            for (max, band) in bands.iter_mut().zip(self.eq.split(x)) {
                *max = max.max(band[0].abs()).max(band[1].abs());
            }
        }
        self.eq.flush();
        let byte = |v: f64| (v * 255.0).clamp(0.0, 255.0) as u8;
        Column { peak: byte(peak as f64), low: byte(bands[0]), mid: byte(bands[1]), high: byte(bands[2]) }
    }
}

impl Waveform {
    pub fn analyze(samples: &[[i16; 2]], sample_rate: u32) -> Self {
        let mut painter = Painter::new(sample_rate);
        let detail: Vec<Column> = samples.chunks(BIN).map(|chunk| painter.column(chunk)).collect();
        let overview = (0..OVERVIEW)
            .map(|i| {
                let from = i * detail.len() / OVERVIEW;
                let to = ((i + 1) * detail.len() / OVERVIEW).max(from + 1).min(detail.len());
                detail[from.min(to)..to].iter().fold(Column::default(), |a, b| a.max(*b))
            })
            .collect();
        Self { detail, overview }
    }
}
