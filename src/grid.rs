//! Rejilla de tiempos: relaciona cada punto de la pista con su golpe musical.
//!
//! Se guarda como marcas (muestra, golpe) unidas por rectas. Una pista de tempo
//! fijo tiene dos marcas; una con tempo variable, las que hagan falta. Los golpes
//! múltiplos de 4 son principios de compás.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    pub frame: f64,
    pub beat: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Grid {
    markers: Vec<Marker>,
}

impl Grid {
    /// Tempo fijo: `frame` cae en el golpe 0.
    pub fn constant(frame: f64, frames_per_beat: f64) -> Self {
        Self {
            markers: vec![
                Marker { frame, beat: 0.0 },
                Marker { frame: frame + frames_per_beat * 4.0, beat: 4.0 },
            ],
        }
    }

    /// `None` si no hay dos marcas o si no avanzan siempre.
    pub fn from_markers(markers: Vec<Marker>) -> Option<Self> {
        let grows = |w: &[Marker]| w[1].frame - w[0].frame > 1.0 && w[1].beat > w[0].beat;
        let finite = markers.iter().all(|m| m.frame.is_finite() && m.beat.is_finite());
        (markers.len() >= 2 && finite && markers.windows(2).all(grows)).then_some(Self { markers })
    }

    pub fn markers(&self) -> &[Marker] {
        &self.markers
    }

    pub fn is_constant(&self) -> bool {
        self.markers.len() == 2
    }

    /// Tramo que gobierna un punto. Antes de la primera marca y después de la
    /// última se prolonga el tramo más cercano.
    fn segment(&self, after: impl Fn(&Marker) -> bool) -> (Marker, Marker) {
        let i = self.markers.partition_point(after).clamp(1, self.markers.len() - 1);
        (self.markers[i - 1], self.markers[i])
    }

    pub fn beat_at(&self, frame: f64) -> f64 {
        let (a, b) = self.segment(|m| m.frame <= frame);
        a.beat + (frame - a.frame) * (b.beat - a.beat) / (b.frame - a.frame)
    }

    pub fn frame_at(&self, beat: f64) -> f64 {
        let (a, b) = self.segment(|m| m.beat <= beat);
        a.frame + (beat - a.beat) * (b.frame - a.frame) / (b.beat - a.beat)
    }

    /// Muestras que dura un golpe en ese punto.
    pub fn beat_length(&self, frame: f64) -> f64 {
        let (a, b) = self.segment(|m| m.frame <= frame);
        (b.frame - a.frame) / (b.beat - a.beat)
    }

    pub fn bpm_at(&self, frame: f64, sample_rate: u32) -> f64 {
        60.0 * sample_rate as f64 / self.beat_length(frame)
    }

    pub fn nearest_beat(&self, frame: f64) -> f64 {
        self.frame_at(self.beat_at(frame).round())
    }

    fn edited(&self, f: impl Fn(Marker) -> Marker) -> Self {
        Self { markers: self.markers.iter().copied().map(f).collect() }
    }

    /// Desplaza toda la rejilla.
    pub fn shifted(&self, frames: f64) -> Self {
        self.edited(|m| Marker { frame: m.frame + frames, ..m })
    }

    /// Cambia el tempo sin mover el golpe más cercano a `around` ni añadir golpes.
    pub fn with_tempo(&self, factor: f64, around: f64) -> Self {
        let pivot = self.nearest_beat(around);
        self.edited(|m| Marker { frame: pivot + (m.frame - pivot) / factor, ..m })
    }

    /// Cuenta más o menos golpes por compás de reloj (doble o mitad de BPM) dejando
    /// quieto el golpe más cercano a `around`.
    pub fn scaled(&self, factor: f64, around: f64) -> Self {
        let pivot = self.beat_at(around).round();
        // Al doblar o partir, el golpe fijo sigue en la misma posición del compás.
        self.edited(|m| Marker { beat: pivot + (m.beat - pivot) * factor, ..m })
    }

    /// Hace que el golpe más cercano a `frame` empiece un compás.
    pub fn with_bar_at(&self, frame: f64) -> Self {
        let offset = self.beat_at(frame).round().rem_euclid(4.0);
        self.edited(|m| Marker { beat: m.beat - offset, ..m })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn variable() -> Grid {
        Grid::from_markers(vec![
            Marker { frame: 1000.0, beat: 0.0 },
            Marker { frame: 9000.0, beat: 8.0 },
            Marker { frame: 13_000.0, beat: 16.0 },
        ])
        .unwrap()
    }

    #[test]
    fn va_y_vuelve_entre_muestra_y_golpe() {
        let grid = variable();
        for frame in [-500.0, 1000.0, 5500.0, 9000.0, 11_250.0, 20_000.0] {
            assert!((grid.frame_at(grid.beat_at(frame)) - frame).abs() < 1e-6);
        }
        assert_eq!(grid.beat_at(5000.0), 4.0);
        assert_eq!(grid.beat_at(11_000.0), 12.0);
        assert_eq!(grid.beat_length(0.0), 1000.0);
        assert_eq!(grid.beat_length(50_000.0), 500.0);
    }

    #[test]
    fn los_retoques_mueven_lo_que_deben() {
        let grid = Grid::constant(100.0, 500.0);
        assert_eq!(grid.shifted(20.0).frame_at(0.0), 120.0);
        assert_eq!(grid.scaled(2.0, 1100.0).beat_length(0.0), 250.0);
        assert_eq!(grid.scaled(2.0, 1100.0).frame_at(2.0), 1100.0);
        assert_eq!(grid.with_tempo(1.25, 1100.0).beat_length(0.0), 400.0);
        assert_eq!(grid.with_tempo(1.25, 1100.0).frame_at(2.0), 1100.0);
        assert_eq!(grid.with_bar_at(1590.0).beat_at(1600.0), 0.0);
        assert_eq!(variable().shifted(5.0).markers().len(), 3);
    }

    #[test]
    fn rechaza_marcas_sin_sentido() {
        let m = |frame, beat| Marker { frame, beat };
        assert!(Grid::from_markers(vec![m(0.0, 0.0)]).is_none());
        assert!(Grid::from_markers(vec![m(0.0, 0.0), m(0.0, 1.0)]).is_none());
        assert!(Grid::from_markers(vec![m(0.0, 1.0), m(100.0, 1.0)]).is_none());
        assert!(Grid::from_markers(vec![m(0.0, 0.0), m(f64::NAN, 1.0)]).is_none());
    }
}
