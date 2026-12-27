//! Lectura de una pista: a qué velocidad, en qué sentido, con bucle o sin él, y con el
//! tono conservado o no.

use crate::{
    dsp::Interpolator,
    engine::SLICE,
    parts::{Lanes, WHOLE},
    stems::{PARTS, Stems},
    stretch::{Planar, Stretcher},
    track::Track,
};

/// Margen de velocidad en el que se conserva el tono.
pub const STRETCH_RANGE: std::ops::Range<f64> = 0.4..2.2;

/// Por debajo de esta diferencia de velocidad, el cambio de tono no se oye.
pub const PLAIN: f64 = 0.001;

/// Trozo de la pista que se repite, en muestras.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Region {
    pub start: f64,
    pub end: f64,
}

/// Muestras de pista en las que el final de un bucle se funde con su principio.
const SEAM: f64 = 96.0;
/// Un bucle más corto que esto ya no es un ritmo, sino un zumbido.
pub const SHORTEST: f64 = 256.0;

impl Region {
    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    fn seam(&self) -> f64 {
        SEAM.min(self.length() / 4.0)
    }

    /// Lleva un punto que ya ha pasado del final (o del principio, si va hacia
    /// atrás) a su sitio dentro del bucle.
    pub fn wrap(&self, frame: f64, direction: f64) -> f64 {
        let past = if direction > 0.0 { frame >= self.end } else { frame < self.start };
        if past { self.start + (frame - self.start).rem_euclid(self.length()) } else { frame }
    }

    /// Distancia hasta la costura, en el sentido de la marcha. Negativa si ya ha entrado en ella.
    fn ahead(&self, frame: f64, direction: f64) -> f64 {
        let edge = if direction > 0.0 { self.end - self.seam() - frame } else { frame - self.start - self.seam() };
        edge - 1.0
    }

    /// Lee un punto. Antes de volver al principio mezcla lo que sonaba justo antes
    /// de él, así que la vuelta no se nota.
    fn read(&self, song: &Song, interp: &Interpolator, frame: f64, direction: f64) -> Lanes {
        let at = self.wrap(frame, direction);
        let here = song.read(interp, at);
        let seam = self.seam();
        let (left, room) = if direction > 0.0 {
            (self.end - at, self.start)
        } else {
            (at - self.start, song.track.samples.len() as f64 - self.end)
        };
        // Un bucle que ocupa todo el archivo no tiene nada antes: ya viene cortado para repetirse.
        if left >= seam || left < 0.0 || room < seam {
            return here;
        }
        let other = song.read(interp, at - self.length() * direction);
        let g = (left / seam) as f32;
        std::array::from_fn(|lane| [0, 1].map(|c| here[lane][c] * g + other[lane][c] * (1.0 - g)))
    }
}

/// De dónde se lee: la canción entera o sus cuatro partes.
pub struct Song<'a> {
    pub track: &'a Track,
    pub stems: Option<&'a Stems>,
}

impl Song<'_> {
    #[inline]
    fn read(&self, interp: &Interpolator, at: f64) -> Lanes {
        let mut lanes = Lanes::default();
        let whole = interp.read(&self.track.samples, at);
        match self.stems {
            Some(stems) => lanes[WHOLE + 1..].copy_from_slice(&stems.read(interp, whole, at)),
            None => lanes[WHOLE] = whole,
        }
        lanes
    }
}

/// Cómo se lee la pista.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub struct Mode {
    /// Conserva el tono.
    pub stretched: bool,
    /// Las cuatro partes por separado.
    pub split: bool,
}

/// Cómo empieza a leer un lector.
#[derive(Clone, Copy)]
pub struct Start {
    pub position: f64,
    /// 1 hacia delante, -1 hacia atrás.
    pub direction: f64,
    pub region: Option<Region>,
    pub speed: f64,
    /// Muestras de pista por muestra de tarjeta.
    pub ratio: f64,
    pub mode: Mode,
    pub semitones: f64,
}

impl Start {
    /// Un lector preparado para `self` sirve también para `other`: no se nota la diferencia.
    pub fn serves(&self, other: &Self) -> bool {
        (self.direction, self.region, self.ratio) == (other.direction, other.region, other.ratio)
            && (self.mode, self.semitones) == (other.mode, other.semitones)
            && (self.position - other.position).abs() < 1.0
            && (self.speed / other.speed - 1.0).abs() < 0.01
    }
}

/// Lee la pista desde un punto, conservando el tono o no.
pub struct Reader {
    /// Lo que se está oyendo.
    pub position: f64,
    pub direction: f64,
    pub region: Option<Region>,
    pub mode: Mode,
    /// Hasta dónde se ha entregado pista a la biblioteca, que necesita ir por delante.
    fed: f64,
    /// Para la canción entera y, si hace falta, para las cuatro partes.
    stretch: Vec<Stretcher>,
    input: Planar,
    output: Planar,
}

impl Reader {
    /// Con `parts`, sabe leer también las cuatro partes de una canción.
    pub fn new(rate: f32, parts: bool) -> Self {
        let channels = if parts { 2 * PARTS } else { 2 };
        let stretch: Vec<Stretcher> = [2, channels][..1 + parts as usize].iter().map(|n| Stretcher::new(*n, rate)).collect();
        let longest = stretch[0].warmup + (stretch[0].output_latency as f64 * STRETCH_RANGE.end) as usize + SLICE;
        let planar = |n: usize| vec![vec![0.0; n]; channels];
        Self {
            position: 0.0,
            direction: 1.0,
            region: None,
            mode: Mode::default(),
            fed: 0.0,
            input: planar(longest),
            output: planar(stretch[0].output_latency.max(SLICE)),
            stretch,
        }
    }

    /// Carriles que se usan ahora.
    fn lanes(&self) -> std::ops::Range<usize> {
        if self.mode.split { WHOLE + 1..WHOLE + 1 + PARTS } else { WHOLE..WHOLE + 1 }
    }

    /// Sube o baja el tono, si lo está conservando.
    pub fn set_key(&mut self, semitones: f64) {
        self.stretch.iter_mut().for_each(|s| s.set_key(semitones));
    }

    /// Entrega a la biblioteca las `count` muestras que siguen a `from`, a la frecuencia de la tarjeta.
    fn fetch(&mut self, song: &Song, interp: &Interpolator, from: f64, ratio: f64, count: usize) {
        let lanes = self.lanes();
        let step = ratio * self.direction;
        for i in 0..count {
            let at = from + i as f64 * step;
            let sound = match &self.region {
                Some(region) => region.read(song, interp, at, self.direction),
                None => song.read(interp, at),
            };
            for (pair, frame) in self.input.as_chunks_mut::<2>().0.iter_mut().zip(&sound[lanes.clone()]) {
                (pair[0][i], pair[1][i]) = (frame[0], frame[1]);
            }
        }
    }

    pub fn begin(&mut self, song: &Song, interp: &Interpolator, start: Start) {
        let Start { position, direction, region, speed, ratio, mode, semitones } = start;
        (self.position, self.direction, self.region, self.mode) = (position, direction, region, mode);
        if !mode.stretched {
            return;
        }
        let stretch = &mut self.stretch[mode.split as usize];
        stretch.set_key(semitones);
        // Arranca un poco antes y descarta ese trozo: así el primer golpe sale entero.
        let (warmup, skip) = (stretch.warmup, stretch.output_latency);
        let step = ratio * direction;
        self.fed = position + stretch.input_latency as f64 * step;
        self.fetch(song, interp, self.fed - warmup as f64 * step, ratio, warmup);
        self.stretch[mode.split as usize].start(&self.input, warmup, speed);
        let count = (skip as f64 * speed).round() as usize;
        self.fetch(song, interp, self.fed, ratio, count);
        self.stretch[mode.split as usize].process(&self.input, count, &mut self.output, skip);
        self.fed += count as f64 * step;
    }

    pub fn render(&mut self, song: &Song, interp: &Interpolator, speed: f64, ratio: f64, out: &mut [Lanes]) {
        let song = &Song { stems: song.stems.filter(|_| self.mode.split), ..*song };
        let step = speed * ratio * self.direction;
        if self.mode.stretched {
            self.position += step * out.len() as f64;
            let stretch = &self.stretch[self.mode.split as usize];
            let ahead = stretch.input_latency as f64 + stretch.output_latency as f64 * speed;
            let wanted = ((self.position - self.fed) * self.direction + ahead * ratio) / ratio;
            let count = (wanted.round().max(0.0) as usize).min(self.input[0].len());
            self.fetch(song, interp, self.fed, ratio, count);
            self.fed += count as f64 * ratio * self.direction;
            self.stretch[self.mode.split as usize].process(&self.input, count, &mut self.output, out.len());
            let lanes = self.lanes();
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = Lanes::default();
                for (frame, pair) in slot[lanes.clone()].iter_mut().zip(self.output.as_chunks::<2>().0) {
                    *frame = [pair[0][i], pair[1][i]];
                }
            }
        } else {
            for (i, slot) in out.iter_mut().enumerate() {
                let at = self.position + i as f64 * step;
                *slot = match &self.region {
                    Some(region) => region.read(song, interp, at, self.direction),
                    None => song.read(interp, at),
                };
            }
            self.position += step * out.len() as f64;
        }
        if let Some(region) = self.region {
            let position = region.wrap(self.position, self.direction);
            self.fed += position - self.position;
            self.position = position;
        }
    }

    /// Si ya ha leído parte de la vuelta de un bucle, no puede cambiarlo sin empezar otra vez.
    pub fn committed(&self, region: Option<Region>) -> bool {
        let edge = if self.mode.stretched { self.fed } else { self.position };
        [self.region, region].into_iter().flatten().any(|r| r.ahead(edge, self.direction) < 0.0)
    }
}
