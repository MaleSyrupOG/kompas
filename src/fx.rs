//! Efectos. Cada plato tiene su propia copia de las cuatro unidades, así que asignar una
//! unidad a varios platos no los mezcla entre sí. Nada de aquí reserva memoria
//! mientras suena.

mod build;
#[cfg(test)]
mod tests;
mod time;
mod tone;

use std::f32::consts::{PI, TAU};

use crate::{
    dsp::{Frame, Smooth, Svf},
    engine::SLICE,
    filter::{FilterModel, Sweep},
};
use tone::Quadrature;

pub const UNITS: usize = 4;
pub const SLOTS: usize = 3;

/// Efectos de cada unidad la primera vez que se abre la aplicación.
pub const FIRST: [[Kind; SLOTS]; UNITS] =
    [
        [Kind::Roll, Kind::Flanger, Kind::LoFi],
        [Kind::Delay, Kind::Reverb, Kind::Gater],
        [Kind::Slicer, Kind::Formant, Kind::Brake],
        [Kind::TapeEcho, Kind::Shimmer, Kind::Filter],
    ];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Delay,
    PingPong,
    TapeEcho,
    DuckEcho,
    ClimbEcho,
    Reverb,
    Shimmer,
    Freeze,
    Grains,
    Gater,
    Tremolo,
    AutoPan,
    Roll,
    Slicer,
    Reverse,
    Brake,
    Backspin,
    Bounce,
    Stretch,
    Flanger,
    Phaser,
    Chorus,
    Rotary,
    Vibrato,
    Barber,
    Shifter,
    Pitch,
    RingMod,
    Filter,
    AutoFilter,
    AutoWah,
    Formant,
    Resonator,
    Telephone,
    LoFi,
    Drive,
    Folder,
    Punch,
    Glue,
    Width,
    Exciter,
    SubOctave,
    Noise,
    Riser,
    Laser,
}

/// Lo que se ve de un efecto.
struct Face {
    name: &'static str,
    /// Para debajo de su mando.
    short: &'static str,
    /// Los tres mandos cuando la unidad lleva un solo efecto, y su posición inicial.
    labels: [&'static str; 3],
    defaults: [f32; 3],
}

/// Efectos que puede llevar cada canal en su mando de filtro. El primero es el filtro solo.
pub const CHANNEL: [Option<Kind>; 10] = [
    None,
    Some(Kind::Reverb),
    Some(Kind::Delay),
    Some(Kind::TapeEcho),
    Some(Kind::Noise),
    Some(Kind::Gater),
    Some(Kind::Flanger),
    Some(Kind::Phaser),
    Some(Kind::Shifter),
    Some(Kind::LoFi),
];

/// Nombre de un efecto de canal. "Filter" es el filtro solo.
pub fn channel_name(kind: Option<Kind>) -> &'static str {
    kind.map_or("Filter", Kind::name)
}

impl Kind {
    /// Todos, por familias.
    pub const FAMILIES: [(&'static str, &'static [Self]); 6] = [
        ("Ecos", &[Self::Delay, Self::PingPong, Self::TapeEcho, Self::DuckEcho, Self::ClimbEcho, Self::Reverb, Self::Shimmer, Self::Freeze, Self::Grains]),
        ("Ritmo", &[Self::Gater, Self::Tremolo, Self::AutoPan, Self::Roll, Self::Slicer, Self::Bounce, Self::Stretch, Self::Reverse, Self::Brake, Self::Backspin]),
        ("Modulación", &[Self::Flanger, Self::Phaser, Self::Barber, Self::Chorus, Self::Rotary, Self::Vibrato, Self::Shifter, Self::Pitch, Self::RingMod]),
        ("Filtros", &[Self::Filter, Self::AutoFilter, Self::AutoWah, Self::Formant, Self::Resonator, Self::Telephone]),
        ("Color", &[Self::LoFi, Self::Drive, Self::Folder, Self::Punch, Self::Glue, Self::Width, Self::Exciter]),
        ("Añadidos", &[Self::Noise, Self::Riser, Self::Laser, Self::SubOctave]),
    ];

    pub fn all() -> impl Iterator<Item = Self> {
        Self::FAMILIES.into_iter().flat_map(|(_, kinds)| kinds.iter().copied())
    }

    fn face(self) -> Face {
        let face = |name, short, labels, defaults| Face { name, short, labels, defaults };
        match self {
            Self::Delay => face("Delay", "DELAY", ["TIME", "FEEDB", "TONE"], [0.8, 0.5, 0.7]),
            Self::PingPong => face("Ping Pong", "PING", ["TIME", "FEEDB", "TONE"], [0.8, 0.5, 0.7]),
            Self::TapeEcho => face("Tape Echo", "TAPE", ["TIME", "FEEDB", "WOW"], [0.8, 0.6, 0.5]),
            Self::DuckEcho => face("Duck Echo", "DUCKE", ["TIME", "FEEDB", "DUCK"], [0.5, 0.6, 1.0]),
            Self::ClimbEcho => face("Climb Echo", "CLIMB", ["TIME", "FEEDB", "PITCH"], [0.5, 0.7, 0.79]),
            Self::Reverb => face("Reverb", "REVRB", ["SIZE", "DAMP", "LOCUT"], [0.5, 0.4, 0.3]),
            Self::Shimmer => face("Shimmer", "SHIMR", ["SIZE", "SHINE", "LOCUT"], [0.6, 0.6, 0.5]),
            Self::Freeze => face("Freeze", "FREEZ", ["SIZE", "DRIFT", "TONE"], [0.5, 0.3, 1.0]),
            Self::Grains => face("Grains", "GRAIN", ["SIZE", "SPREAD", "PITCH"], [0.5, 0.6, 0.5]),
            Self::Gater => face("Gater", "GATER", ["RATE", "LENGTH", "DEPTH"], [0.5, 0.5, 1.0]),
            Self::Tremolo => face("Tremolo", "TREM", ["RATE", "DEPTH", "SHAPE"], [0.4, 0.8, 0.2]),
            Self::AutoPan => face("Auto Pan", "PAN", ["RATE", "DEPTH", "SHAPE"], [0.2, 1.0, 0.0]),
            Self::Roll => face("Roll", "ROLL", ["SIZE", "DECAY", "TONE"], [0.4, 0.0, 1.0]),
            Self::Slicer => face("Slicer", "SLICE", ["ORDER", "SIZE", "LENGTH"], [0.3, 0.5, 1.0]),
            Self::Reverse => face("Reverse", "REVRS", ["SIZE", "DEPTH", "TONE"], [0.5, 1.0, 1.0]),
            Self::Brake => face("Brake", "BRAKE", ["TIME", "CURVE", "DEPTH"], [0.5, 0.4, 1.0]),
            Self::Backspin => face("Backspin", "SPIN", ["TIME", "SPEED", "DEPTH"], [0.6, 0.6, 1.0]),
            Self::Bounce => face("Bounce", "BOUNC", ["SIZE", "CURVE", "PITCH"], [0.2, 0.4, 0.5]),
            Self::Stretch => face("Stretch", "STRCH", ["SLOW", "SIZE", "GRAIN"], [0.6, 0.4, 0.4]),
            Self::Flanger => face("Flanger", "FLNGR", ["RATE", "DEPTH", "FEEDB"], [0.6, 0.7, 0.5]),
            Self::Phaser => face("Phaser", "PHASR", ["RATE", "DEPTH", "FEEDB"], [0.4, 0.8, 0.5]),
            Self::Chorus => face("Chorus", "CHOR", ["RATE", "DEPTH", "WIDTH"], [0.35, 0.7, 1.0]),
            Self::Rotary => face("Rotary", "ROTRY", ["SPEED", "DEPTH", "DRIVE"], [0.8, 0.7, 0.3]),
            Self::Vibrato => face("Vibrato", "VIBR", ["RATE", "DEPTH", "WOW"], [0.6, 0.6, 0.3]),
            Self::Barber => face("Barber Pole", "BARBR", ["RATE", "DIR", "FEEDB"], [0.5, 1.0, 0.6]),
            Self::Shifter => face("Shifter", "SHIFT", ["SHIFT", "FEEDB", "WIDTH"], [0.65, 0.2, 0.0]),
            Self::Pitch => face("Pitch", "PITCH", ["PITCH", "GRAIN", "DEPTH"], [0.79, 0.5, 1.0]),
            Self::RingMod => face("Ring Mod", "RING", ["PITCH", "DEPTH", "WIDTH"], [0.5, 1.0, 0.0]),
            Self::Filter => face("Filter", "FILTER", ["CUT", "RESO", "DRIVE"], [0.3, 0.4, 0.2]),
            Self::AutoFilter => face("Auto Filter", "AUTOF", ["RATE", "DEPTH", "RESO"], [0.2, 0.8, 0.4]),
            Self::AutoWah => face("Auto Wah", "WAH", ["SENS", "RESO", "BASE"], [0.6, 0.5, 0.3]),
            Self::Formant => face("Formant", "VOWEL", ["VOWEL", "RATE", "DEPTH"], [0.0, 0.4, 1.0]),
            Self::Resonator => face("Resonator", "RESON", ["NOTE", "RESO", "TONE"], [0.45, 0.6, 0.7]),
            Self::Telephone => face("Telephone", "PHONE", ["BAND", "WIDTH", "GRIT"], [0.45, 0.5, 0.3]),
            Self::LoFi => face("Lo-Fi", "LO-FI", ["RATE", "BITS", "TONE"], [0.5, 0.5, 1.0]),
            Self::Drive => face("Drive", "DRIVE", ["DRIVE", "TONE", "LEVEL"], [0.5, 0.8, 0.5]),
            Self::Folder => face("Folder", "FOLD", ["FOLD", "TONE", "LEVEL"], [0.5, 0.8, 0.5]),
            Self::Punch => face("Punch", "PUNCH", ["ATTACK", "SUSTAIN", "LEVEL"], [0.7, 0.35, 0.5]),
            Self::Glue => face("Glue", "GLUE", ["AMOUNT", "RELEASE", "LEVEL"], [0.6, 0.4, 0.5]),
            Self::Width => face("Width", "WIDTH", ["WIDTH", "LOMONO", "DEPTH"], [0.85, 0.4, 1.0]),
            Self::Exciter => face("Exciter", "EXCIT", ["FROM", "DRIVE", "LEVEL"], [0.4, 0.5, 0.6]),
            Self::SubOctave => face("Sub Octave", "SUB", ["TUNE", "DRIVE", "LEVEL"], [0.4, 0.3, 0.6]),
            Self::Riser => face("Riser", "RISER", ["LENGTH", "TONE", "LEVEL"], [0.6, 0.3, 0.7]),
            Self::Laser => face("Laser", "LASER", ["RATE", "RANGE", "LEVEL"], [0.5, 0.6, 0.6]),
            Self::Noise => face("Noise", "NOISE", ["COLOR", "PULSE", "LEVEL"], [0.8, 0.0, 0.5]),
        }
    }

    pub fn name(self) -> &'static str {
        self.face().name
    }

    pub fn short(self) -> &'static str {
        self.face().short
    }

    pub fn labels(self) -> [&'static str; 3] {
        self.face().labels
    }

    pub fn defaults(self) -> [f32; 3] {
        self.face().defaults
    }

    /// Reparte el mando único del modo de tres efectos entre los del efecto. El último
    /// valor es cuánto se oye. A cero, el efecto no hace nada.
    fn spread(self, k: f32) -> ([f32; 3], f32) {
        let quick = (k * 6.0).min(1.0);
        let sudden = if k > 0.0 { 1.0 } else { 0.0 };
        match self {
            Self::Delay | Self::PingPong => ([0.8, 0.25 + 0.6 * k, 0.7], (k * 1.6).min(1.0)),
            Self::Reverb => ([0.2 + 0.7 * k, 0.4, 0.3], (k * 1.3).min(1.0)),
            Self::Gater => ([0.5, 0.5, k], 1.0),
            Self::Roll => ([k, 0.0, 1.0], sudden),
            Self::Flanger => ([0.6, 0.7, k * 0.9], quick),
            Self::Phaser => ([0.4, 0.8, k * 0.9], quick),
            Self::AutoFilter => ([0.2, k, 0.4], quick),
            Self::AutoPan => ([0.2, k, 0.0], 1.0),
            Self::RingMod => ([0.25 + 0.6 * k, 1.0, 0.0], k),
            Self::LoFi => ([k, k * 0.8, 1.0], quick),
            Self::Drive => ([k, 0.8, 0.5], quick),
            Self::Noise => ([0.8, 0.0, k], 1.0),
            Self::TapeEcho => ([0.8, 0.3 + 0.7 * k, 0.5], (k * 1.6).min(1.0)),
            Self::DuckEcho => ([0.5, 0.3 + 0.6 * k, 1.0], (k * 2.0).min(1.0)),
            Self::Shimmer => ([0.3 + 0.6 * k, 0.6, 0.5], (k * 1.3).min(1.0)),
            Self::Freeze => ([0.5, 0.3, 1.0], quick),
            Self::Tremolo => ([0.4, k, 0.2], 1.0),
            Self::Slicer => ([(k * 0.999).max(0.0), 0.5, 1.0], sudden),
            Self::Reverse => ([0.5, k, 1.0], 1.0),
            Self::Brake => ([k * 0.9, 0.4, 1.0], sudden),
            Self::Chorus => ([0.35, k, 1.0], quick),
            Self::Rotary => ([k, 0.8, 0.3], quick),
            Self::Shifter => ([0.5 + 0.5 * k, 0.3 * k, 0.0], quick),
            Self::Pitch => ([0.5 + 0.5 * k, 0.5, 1.0], quick),
            Self::Filter => ([0.5 - 0.5 * k, 0.4, 0.1], quick),
            Self::AutoWah => ([k, 0.5, 0.3], quick),
            Self::Formant => ([k, 0.0, 1.0], quick),
            Self::Resonator => ([0.45, 0.3 + 0.6 * k, 0.7], k),
            Self::Telephone => ([0.45, 1.0 - 0.7 * k, 0.1 + 0.4 * k], quick),
            Self::Folder => ([k, 0.8, 0.5], quick),
            Self::Punch => ([k, 0.5 - 0.3 * k, 0.5], quick),
            Self::Glue => ([k, 0.4, 0.5], quick),
            Self::Width => ([0.5 + 0.5 * k, 0.4, 1.0], quick),
            Self::ClimbEcho => ([0.5, 0.3 + 0.6 * k, 0.79], (k * 1.6).min(1.0)),
            Self::Grains => ([0.5, k, 0.5], quick),
            Self::Backspin => ([0.8 - 0.6 * k, 0.6, 1.0], sudden),
            Self::Bounce => ([0.2, k, 0.5], sudden),
            Self::Stretch => ([k, 0.4, 0.4], quick),
            Self::Vibrato => ([0.6, k, 0.3], quick),
            Self::Barber => ([0.5, 1.0, k * 0.9], quick),
            Self::Exciter => ([0.4, k, 0.3 + 0.5 * k], quick),
            Self::SubOctave => ([0.4, 0.3, k], 1.0),
            Self::Riser => ([0.6, 0.3, k], 1.0),
            Self::Laser => ([0.5, 0.6, k], 1.0),
        }
    }

    /// Añade algo al sonido en vez de transformarlo: al apagarlo, lo que quedaba
    /// sonando se extingue solo.
    fn is_send(self) -> bool {
        matches!(self, Self::Delay | Self::PingPong | Self::TapeEcho | Self::DuckEcho | Self::ClimbEcho | Self::Reverb | Self::Shimmer)
    }

    /// Al encenderlo necesita saber qué acaba de sonar.
    fn remembers(self) -> bool {
        matches!(
            self,
            Self::Roll | Self::Slicer | Self::Reverse | Self::Freeze | Self::Brake | Self::Backspin | Self::Bounce | Self::Stretch | Self::Grains
        )
    }
}

/// Elige un valor de una lista según la posición del mando.
fn choose<const N: usize>(values: [f32; N], v: f32) -> f32 {
    values[((v * N as f32) as usize).min(N - 1)]
}

/// Mandos de un efecto.
#[derive(Clone, Copy, PartialEq)]
pub struct SlotControls {
    pub kind: Kind,
    pub on: bool,
    /// Mando único del modo de tres efectos.
    pub amount: f32,
}

/// Lo que hace una unidad.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Tres efectos, cada uno con un mando.
    Three,
    /// Solo el primer efecto, con sus tres mandos.
    One,
    /// Caja de ritmos: los efectos se apagan.
    Drums,
}

/// Mandos de una unidad. Es lo mismo que se ve en pantalla.
#[derive(Clone, Copy, PartialEq)]
pub struct UnitControls {
    /// De 0, sin efecto, a 1.
    pub mix: f32,
    pub mode: Mode,
    pub slots: [SlotControls; SLOTS],
    pub params: [f32; 3],
}

impl UnitControls {
    pub fn new(kinds: [Kind; SLOTS]) -> Self {
        Self {
            mix: 0.5,
            mode: Mode::Three,
            slots: kinds.map(|kind| SlotControls { kind, on: false, amount: 0.5 }),
            params: kinds[0].defaults(),
        }
    }
}

/// Golpe en el que empieza un tramo y lo que avanza en cada muestra.
#[derive(Clone, Copy)]
pub struct Beat {
    pub at: f64,
    pub step: f64,
}

impl Beat {
    pub fn step(&self) -> f64 {
        self.step.max(1e-7)
    }

    /// Muestras que dura un golpe.
    fn length(&self) -> f32 {
        (1.0 / self.step()) as f32
    }

    /// Por dónde va, de 0 a 1, algo que dura tantos golpes, en la muestra `i` del tramo.
    #[inline]
    fn phase(&self, i: usize, beats: f32) -> f32 {
        ((self.at + i as f64 * self.step()) / beats as f64).rem_euclid(1.0) as f32
    }
}

/// Memoria de lo que ha sonado. Lo que no se ha escrito desde el último reinicio es silencio.
struct Line {
    data: Box<[Frame]>,
    at: usize,
    filled: usize,
}

impl Line {
    fn new(length: usize) -> Self {
        Self { data: vec![[0.0; 2]; length.max(4)].into_boxed_slice(), at: 0, filled: 0 }
    }

    fn reset(&mut self) {
        self.filled = 0;
    }

    #[inline]
    fn push(&mut self, x: Frame) {
        self.data[self.at] = x;
        self.at = if self.at + 1 == self.data.len() { 0 } else { self.at + 1 };
        self.filled = (self.filled + 1).min(self.data.len());
    }

    /// Lo que se escribió hace `back` muestras; 1 es la última.
    #[inline]
    fn back(&self, back: usize) -> Frame {
        if back == 0 || back > self.filled {
            return [0.0; 2];
        }
        let length = self.data.len();
        self.data[(self.at + length - back) % length]
    }

    #[inline]
    fn read(&self, delay: f32) -> Frame {
        let whole = delay.floor();
        let part = delay - whole;
        let (a, b) = (self.back(whole as usize), self.back(whole as usize + 1));
        [0, 1].map(|c| a[c] + (b[c] - a[c]) * part)
    }

    fn longest(&self) -> f32 {
        self.data.len() as f32 - 2.0
    }
}

/// Filtro suave de primer orden que quita agudos.
#[derive(Clone, Copy, Default)]
struct Tone {
    z: Frame,
}

impl Tone {
    #[inline]
    fn low(&mut self, x: Frame, coef: f32) -> Frame {
        for (z, x) in self.z.iter_mut().zip(x) {
            *z += (x - *z) * coef;
        }
        self.z
    }
}

const PATHS: usize = 8;

/// Reverberación: ocho ecos cortos que se alimentan entre sí.
struct Room {
    paths: [Line; PATHS],
    damp: [Tone; PATHS],
    lengths: [usize; PATHS],
    cut: Tone,
}

impl Room {
    /// Longitudes a 48 kHz, primas entre sí para que los ecos no coincidan.
    const LENGTHS: [f32; PATHS] = [1433.0, 1601.0, 1867.0, 2053.0, 2251.0, 2399.0, 2617.0, 2797.0];

    fn new(rate: f32) -> Self {
        let lengths = Self::LENGTHS.map(|l| (l * rate / 48_000.0) as usize);
        Self {
            paths: lengths.map(Line::new),
            damp: [Tone::default(); PATHS],
            lengths,
            cut: Tone::default(),
        }
    }

    fn reset(&mut self) {
        self.paths.iter_mut().for_each(Line::reset);
        self.damp = [Tone::default(); PATHS];
        self.cut = Tone::default();
    }

    /// Lo que baja cada eco para que todo se apague en esos segundos.
    fn gains(&self, seconds: f32, rate: f32) -> [f32; PATHS] {
        self.lengths.map(|l| 10f32.powf(-3.0 * l as f32 / (seconds * rate)))
    }

    #[inline]
    fn process(&mut self, x: Frame, gains: &[f32; PATHS], damp: f32, cut: f32) -> Frame {
        let low = self.cut.low(x, cut);
        let x = [x[0] - low[0], x[1] - low[1]];
        let mut heard = [[0.0f32; 2]; PATHS];
        for (i, slot) in heard.iter_mut().enumerate() {
            let old = self.paths[i].back(self.lengths[i]);
            *slot = self.damp[i].low(old, damp).map(|v| v * gains[i]);
        }
        let mut out = [0.0; 2];
        for c in 0..2 {
            let sum: f32 = heard.iter().map(|h| h[c]).sum::<f32>() * (2.0 / PATHS as f32);
            for (i, h) in heard.iter().enumerate() {
                // Los canales se cruzan para que el eco llene el espacio.
                let feed = if i % 2 == 0 { x[c] } else { x[1 - c] };
                let sign = if (i / 2) % 2 == 0 { 1.0 } else { -1.0 };
                let slot = self.paths[i].at;
                self.paths[i].data[slot][c] = h[c] - sum + feed * sign * 0.35;
                out[c] += h[c] * if (i + c) % 2 == 0 { 1.0 } else { -0.8 };
            }
        }
        for path in &mut self.paths {
            let slot = path.at;
            path.push(path.data[slot]);
        }
        out
    }
}

/// Lo que se ha quedado grabado al encender Roll, Freeze o Brake.
#[derive(Clone, Copy)]
struct Grab {
    /// Golpe en el que empieza y muestras capturadas desde entonces.
    beat: f64,
    captured: usize,
}

/// Un efecto con todo lo que necesita cualquiera de ellos.
struct Slot {
    kind: Kind,
    on: Smooth,
    wet: Smooth,
    params: [Smooth; 3],
    line: Line,
    room: Room,
    tone: Tone,
    bass: Tone,
    bands: [Svf; 3],
    quadrature: [Quadrature; 2],
    stages: [Frame; 6],
    last: Frame,
    held: Frame,
    hold: f32,
    /// Otro contador que da vueltas, para los que necesitan dos.
    head: f32,
    /// Retardo o ganancia que se mueve despacio.
    glide: f32,
    /// Volumen de lo que entra.
    level: f32,
    grab: Option<Grab>,
    /// Último número al azar, para el ruido.
    seed: u32,
    /// Efecto que espera a que se apague el actual, con sus mandos.
    next: Option<(Kind, bool, [f32; 3], f32)>,
    rate: f32,
}

impl Slot {
    fn new(rate: f32) -> Self {
        let smooth = |v| Smooth::new(v, rate);
        Self {
            kind: Kind::Delay,
            on: smooth(0.0),
            wet: smooth(0.0),
            params: [smooth(0.0); 3],
            // Un golpe entero a 50 BPM.
            line: Line::new((rate * 1.25) as usize),
            room: Room::new(rate),
            tone: Tone::default(),
            bass: Tone::default(),
            bands: Default::default(),
            quadrature: Default::default(),
            stages: [[0.0; 2]; 6],
            last: [0.0; 2],
            held: [0.0; 2],
            hold: 0.0,
            head: 0.0,
            glide: -1.0,
            level: 0.0,
            grab: None,
            seed: 0x9E37_79B9,
            next: None,
            rate,
        }
    }

    fn reset(&mut self) {
        self.line.reset();
        self.room.reset();
        (self.tone, self.bass) = Default::default();
        (self.bands, self.quadrature) = Default::default();
        self.stages = [[0.0; 2]; 6];
        (self.last, self.held, self.grab) = ([0.0; 2], [0.0; 2], None);
        (self.hold, self.head, self.glide, self.level) = (0.0, 0.0, -1.0, 0.0);
    }

    fn set(&mut self, kind: Kind, on: bool, params: [f32; 3], wet: f32) {
        self.next = None;
        if kind != self.kind {
            if self.on.is_off() && (!self.kind.is_send() || self.wet.is_off() || self.line.filled == 0) {
                self.kind = kind;
                self.reset();
            } else {
                // Cambiar de golpe haría un chasquido: primero se apaga lo que suena.
                self.next = Some((kind, on, params, wet));
                (self.on.target, self.wet.target) = (0.0, 0.0);
                return;
            }
        }
        self.on.target = if on { 1.0 } else { 0.0 };
        self.wet.target = wet;
        for (slot, v) in self.params.iter_mut().zip(params) {
            slot.target = v;
        }
    }

    /// Está encendido, o lo estará en cuanto se apague el efecto anterior.
    fn wanted(&self) -> bool {
        self.on.target > 0.0 || self.next.is_some()
    }

    /// Coeficiente de [`Tone`] para esa frecuencia.
    fn coef(&self, hz: f32) -> f32 {
        1.0 - (-TAU * (hz / self.rate).min(0.45)).exp()
    }

    /// Parte del camino que se recorre en cada muestra para llegar en unos `seconds`.
    fn ease(&self, seconds: f32) -> f32 {
        1.0 - self.fall(seconds)
    }

    /// Lo que queda de algo tras una muestra si se apaga en unos `seconds`.
    fn fall(&self, seconds: f32) -> f32 {
        (-1.0 / (seconds * self.rate)).exp()
    }

    /// Pasa del sonido de antes al del efecto según lo encendido que esté.
    #[inline]
    fn blend(&mut self, x: &mut Frame, y: Frame) {
        let mix = self.on.next() * self.wet.next();
        *x = [0, 1].map(|c| x[c] + (y[c] - x[c]) * mix);
    }

    /// Procesa un tramo. Los mandos se leen una vez por tramo, salvo los que
    /// darían saltos en el sonido.
    fn process(&mut self, sound: &mut [Frame], beat: Beat) {
        let send = self.kind.is_send();
        if !send && self.on.is_off() && self.next.is_none() {
            self.rest(sound);
            return;
        }
        let params = self.params.map(|p| p.target);
        let [a, b, c] = params;
        let rate = self.rate;
        let coef = |hz: f32| 1.0 - (-TAU * (hz / rate).min(0.45)).exp();
        let per_beat = beat.length();
        let phase_of = |i: usize, beats: f32| beat.phase(i, beats);
        // Un acercamiento de unos 30 ms para los retardos.
        let slow = self.ease(0.03);
        let tone = coef(300.0 * 60f32.powf(c));
        let rates = choose([1.0, 2.0, 4.0, 8.0, 16.0, 32.0], a);

        match self.kind {
            Kind::Delay | Kind::PingPong => {
                let beats = choose([0.125, 0.25, 0.375, 0.5, 0.75, 1.0], a);
                let target = (beats * per_beat).min(self.line.longest());
                if self.glide < 0.0 {
                    self.glide = target;
                }
                let cross = self.kind == Kind::PingPong;
                for x in sound {
                    self.glide += (target - self.glide) * slow;
                    let back = self.params[1].next() * 0.95;
                    let echo = self.tone.low(self.line.read(self.glide), tone);
                    let feed = self.on.next();
                    self.line.push(if cross {
                        [(x[0] + x[1]) * 0.6 * feed + echo[1] * back, echo[0] * back]
                    } else {
                        [x[0] * feed + echo[0] * back, x[1] * feed + echo[1] * back]
                    });
                    let wet = self.wet.next();
                    *x = [x[0] + echo[0] * wet, x[1] + echo[1] * wet];
                }
            }
            Kind::Reverb => {
                let seconds = 0.4 + 7.0 * a * a;
                let gains = self.room.gains(seconds, rate);
                let (damp, cut) = (coef(16_000.0 * 0.08f32.powf(b)), coef(20.0 * 30f32.powf(c)));
                for x in sound {
                    let feed = self.on.next();
                    let echo = self.room.process(x.map(|v| v * feed), &gains, damp, cut);
                    let wet = self.wet.next();
                    *x = [x[0] + echo[0] * wet, x[1] + echo[1] * wet];
                }
            }
            Kind::Gater => {
                let beats = choose([1.0, 0.5, 0.25, 1.0 / 6.0, 0.125], a);
                let open = 0.1 + 0.8 * b;
                // Abre y cierra en un par de milisegundos: seco, pero sin chasquido.
                let quick = 1.0 - (-1.0 / (0.0008 * rate)).exp();
                if self.glide < 0.0 {
                    self.glide = 1.0;
                }
                for (i, x) in sound.iter_mut().enumerate() {
                    let depth = self.params[2].next() * self.on.next();
                    let gate = if phase_of(i, beats) < open { 1.0 } else { 1.0 - depth };
                    self.glide += (gate - self.glide) * quick;
                    *x = x.map(|v| v * self.glide);
                }
            }
            Kind::Roll => self.roll(sound, beat, choose([1.0, 0.5, 0.25, 0.125, 0.0625, 0.03125], a), b, coef(200.0 * 100f32.powf(c)), c),
            Kind::Flanger => {
                for (i, x) in sound.iter_mut().enumerate() {
                    let swing = 0.5 - 0.5 * (TAU * phase_of(i, rates)).cos();
                    let delay = (0.0006 + 0.007 * swing * self.params[1].next()) * rate;
                    let echo = self.line.read(delay);
                    let back = self.params[2].next() * 0.85;
                    self.line.push([0, 1].map(|c| x[c] + echo[c] * back));
                    let mix = self.on.next() * self.wet.next();
                    *x = [0, 1].map(|c| x[c] + ((x[c] + echo[c]) * 0.7 - x[c]) * mix);
                }
            }
            Kind::Phaser => {
                for (i, x) in sound.iter_mut().enumerate() {
                    let swing = 0.5 - 0.5 * (TAU * phase_of(i, rates)).cos();
                    let hz = 250.0 * 14f32.powf(swing * self.params[1].next());
                    let w = PI * hz / rate;
                    let k = (w - 1.0) / (w + 1.0);
                    let back = self.params[2].next() * 0.8;
                    let mut y = [0, 1].map(|c| x[c] + self.last[c] * back);
                    for z in &mut self.stages {
                        y = [0, 1].map(|c| {
                            let out = k * y[c] + z[c];
                            z[c] = y[c] - k * out;
                            out
                        });
                    }
                    self.last = y;
                    let mix = self.on.next() * self.wet.next();
                    *x = [0, 1].map(|c| x[c] + ((x[c] + y[c]) * 0.6 - x[c]) * mix);
                }
            }
            Kind::AutoFilter => {
                let q = 0.7 + 5.0 * c * c;
                for (i, x) in sound.iter_mut().enumerate() {
                    let depth = self.params[1].next();
                    if i % 16 == 0 {
                        let swing = 0.5 + 0.5 * (TAU * phase_of(i, rates)).cos();
                        let hz = 18_000.0 * 0.007f32.powf(depth * (1.0 - swing));
                        self.bands[0].tune((PI * (hz / rate).min(0.45)).tan(), q);
                    }
                    let (low, _) = self.bands[0].process(*x);
                    let mix = self.on.next() * self.wet.next();
                    *x = [0, 1].map(|c| x[c] + (low[c] - x[c]) * mix);
                }
            }
            Kind::AutoPan => {
                for (i, x) in sound.iter_mut().enumerate() {
                    let wave = (TAU * phase_of(i, rates)).sin();
                    let square = (wave * (1.0 + 12.0 * c)).tanh() / (1.0 + 12.0 * c).tanh();
                    let depth = self.params[1].next() * self.on.next();
                    *x = [x[0] * (1.0 - depth * (0.5 + 0.5 * square)), x[1] * (1.0 - depth * (0.5 - 0.5 * square))];
                }
            }
            Kind::RingMod => {
                let hz = 40.0 * 80f32.powf(a);
                for x in sound {
                    self.hold = (self.hold + hz / rate).fract();
                    let mix = self.params[1].next() * self.on.next() * self.wet.next();
                    let carrier = [(TAU * self.hold).sin(), (TAU * (self.hold + 0.25 * c)).sin()];
                    *x = [0, 1].map(|c| x[c] * (1.0 - mix + mix * carrier[c] * 1.2));
                }
            }
            Kind::LoFi => {
                let every = 1.0 + 40.0 * a * a * rate / 48_000.0;
                let levels = 2f32.powf(13.0 - 10.5 * b);
                let tone = coef(800.0 * 25f32.powf(c));
                for x in sound {
                    self.hold += 1.0;
                    if self.hold >= every {
                        self.hold -= every;
                        self.held = x.map(|v| (v * levels).round() / levels);
                    }
                    let y = self.tone.low(self.held, tone);
                    let mix = self.on.next() * self.wet.next();
                    *x = [0, 1].map(|c| x[c] + (y[c] - x[c]) * mix);
                }
            }
            Kind::Noise => {
                let tone = coef(300.0 * 60f32.powf(a));
                let fall = (-1.0 / (0.25 * rate)).exp();
                self.glide = self.glide.max(0.0);
                for (i, x) in sound.iter_mut().enumerate() {
                    // Sigue el volumen de la música: si calla, el ruido también.
                    let peak = x[0].abs().max(x[1].abs());
                    self.glide = if peak > self.glide { self.glide + (peak - self.glide) * slow } else { self.glide * fall };
                    let dip = 1.0 - b * (1.0 - phase_of(i, 1.0)).powi(2);
                    let level = self.params[2].next() * self.on.next() * self.glide * dip * 0.8;
                    let hiss = [self.random(), self.random()];
                    let hiss = self.tone.low(hiss, tone);
                    *x = [0, 1].map(|c| x[c] + hiss[c] * level);
                }
            }
            Kind::Drive => {
                let tone = coef(800.0 * 25f32.powf(b));
                for x in sound {
                    let gain = 40f32.powf(self.params[0].next());
                    // Más distorsión, pero parecido volumen.
                    let level = gain.powf(-0.55) * 2.0 * self.params[2].next();
                    let y = self.tone.low(x.map(|v| (v * gain).tanh() * level), tone);
                    let mix = self.on.next() * self.wet.next();
                    *x = [0, 1].map(|c| x[c] + (y[c] - x[c]) * mix);
                }
            }
            Kind::TapeEcho => self.tape_echo(sound, beat, params),
            Kind::DuckEcho => self.duck_echo(sound, beat, params),
            Kind::Shimmer => self.shimmer(sound, params),
            Kind::Freeze => self.freeze(sound, beat, params),
            Kind::Slicer => self.slicer(sound, beat, params),
            Kind::Reverse => self.reverse(sound, beat, params),
            Kind::Brake => self.brake(sound, beat, params),
            Kind::Pitch => self.pitch(sound, params),
            Kind::Chorus => self.chorus(sound, params),
            Kind::Rotary => self.rotary(sound, params),
            Kind::Tremolo => self.tremolo(sound, beat, params),
            Kind::Shifter => self.shifter(sound, params),
            Kind::Filter => self.filter(sound, params),
            Kind::AutoWah => self.auto_wah(sound, params),
            Kind::Formant => self.formant(sound, beat, params),
            Kind::Resonator => self.resonator(sound, params),
            Kind::Telephone => self.telephone(sound, params),
            Kind::Folder => self.folder(sound, params),
            Kind::Punch => self.punch(sound, params),
            Kind::Width => self.width(sound, params),
            Kind::Glue => self.glue(sound, params),
            Kind::ClimbEcho => self.climb_echo(sound, beat, params),
            Kind::Grains => self.grains(sound, params),
            Kind::Bounce => self.bounce(sound, beat, params),
            Kind::Stretch => self.stretch(sound, beat, params),
            Kind::Backspin => self.backspin(sound, beat, params),
            Kind::Vibrato => self.vibrato(sound, params),
            Kind::Barber => self.barber(sound, beat, params),
            Kind::Exciter => self.exciter(sound, params),
            Kind::SubOctave => self.sub_octave(sound, params),
            Kind::Riser => self.riser(sound, beat, params),
            Kind::Laser => self.laser(sound, beat, params),
        }
        if self.on.is_off()
            && (!send || self.wet.is_off())
            && let Some((kind, on, params, wet)) = self.next.take()
        {
            self.kind = kind;
            self.reset();
            self.set(kind, on, params, wet);
        }
    }

    /// Un número al azar entre -1 y 1.
    #[inline]
    fn random(&mut self) -> f32 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        self.seed as i32 as f32 / i32::MAX as f32
    }

    /// Apagado, no gasta nada: solo recuerda lo que suena, si al encenderlo le hará falta.
    fn rest(&mut self, sound: &[Frame]) {
        self.grab = None;
        if self.kind.remembers() {
            sound.iter().for_each(|x| self.line.push(*x));
        } else {
            self.line.reset();
        }
        self.wet.snap();
        self.params.iter_mut().for_each(Smooth::snap);
    }

    /// Repite lo que acaba de sonar, desde la última fracción de golpe.
    fn roll(&mut self, sound: &mut [Frame], beat: Beat, beats: f32, decay: f32, tone: f32, open: f32) {
        let beats = beats as f64;
        let edge = 0.001 * self.rate as f64;
        for (i, x) in sound.iter_mut().enumerate() {
            let now = beat.at + i as f64 * beat.step;
            let on = self.on.target > 0.0 && self.wet.target > 0.0;
            if on && self.grab.is_none() {
                let start = (now / beats).floor() * beats;
                let captured = ((now - start) / beat.step) as usize;
                // Si no se había grabado lo suficiente, espera a la siguiente fracción.
                self.grab = Some(if captured <= self.line.filled {
                    Grab { beat: start, captured }
                } else {
                    Grab { beat: start + beats, captured: 0 }
                });
            }
            let mut y = *x;
            match &mut self.grab {
                // Se graba siempre, hasta tener un golpe entero desde el principio de la captura.
                None => self.line.push(*x),
                Some(grab) => {
                    if now < grab.beat {
                        self.line.push(*x);
                    } else if (grab.captured as f64) < (1.0 / beat.step).min(self.line.data.len() as f64 - 1.0) {
                        self.line.push(*x);
                        grab.captured += 1;
                    }
                    let passed = (now - grab.beat).max(0.0) / beats;
                    if passed < 1.0 {
                        // Se aparta justo antes de la primera vuelta.
                        let fade = ((1.0 - passed) * beats / beat.step / edge).min(1.0) as f32;
                        y = y.map(|v| v * fade);
                    } else {
                        let inside = passed.fract() * beats / beat.step;
                        let length = beats / beat.step;
                        let back = grab.captured as f64 - inside;
                        y = if back >= 1.0 { self.line.read(back as f32) } else { [0.0; 2] };
                        // Un fundido muy corto en cada vuelta.
                        let fade = (inside / edge).min((length - inside) / edge).clamp(0.0, 1.0) as f32;
                        let fall = (1.0 - decay).powf(passed.floor() as f32 - 1.0);
                        y = y.map(|v| v * fade * fall);
                        if open < 0.99 {
                            y = self.tone.low(y, tone);
                        }
                    }
                }
            }
            let mix = self.on.next() * self.wet.next();
            *x = [0, 1].map(|c| x[c] + (y[c] - x[c]) * mix);
        }
    }
}

/// Una unidad de efectos dentro de un plato.
pub struct Unit {
    slots: [Slot; SLOTS],
    mix: Smooth,
    /// Si el plato pasa por la unidad.
    assigned: Smooth,
    /// Muestras seguidas sin usarse ni oírse nada de ella.
    quiet: u32,
    running: bool,
}

/// Por debajo de esto, un eco ya no se oye.
const INAUDIBLE: f32 = 2e-5;

impl Unit {
    pub fn new(rate: f32) -> Self {
        Self {
            slots: std::array::from_fn(|_| Slot::new(rate)),
            mix: Smooth::new(0.5, rate),
            assigned: Smooth::new(0.0, rate),
            quiet: 0,
            running: false,
        }
    }

    pub fn assign(&mut self, on: bool) {
        self.assigned.target = if on { 1.0 } else { 0.0 };
    }

    pub fn assigned(&self) -> bool {
        self.assigned.target > 0.0
    }

    pub fn set(&mut self, controls: &UnitControls) {
        self.mix.target = controls.mix;
        for (i, (slot, c)) in self.slots.iter_mut().zip(&controls.slots).enumerate() {
            if controls.mode == Mode::One {
                slot.set(c.kind, c.on && i == 0, if i == 0 { controls.params } else { c.kind.defaults() }, 1.0);
            } else {
                let (params, wet) = c.kind.spread(c.amount);
                slot.set(c.kind, c.on && controls.mode == Mode::Three, params, wet);
            }
        }
    }

    /// Añade el efecto a `sound`. `audible` dice si el plato suena. Devuelve si la
    /// unidad tiene algo que añadir, aunque el plato esté parado.
    pub fn process(&mut self, sound: &mut [Frame], beat: Beat, audible: bool) -> bool {
        self.add(sound, None, beat, audible)
    }

    /// Lo mismo, pero el efecto sale de `sent` y se oye en `sound`. También se queda en
    /// `sent`, para que la siguiente unidad lo reciba.
    pub fn process_apart(&mut self, sent: &mut [Frame], sound: &mut [Frame], beat: Beat, audible: bool) -> bool {
        self.add(sent, Some(sound), beat, audible)
    }

    fn add(&mut self, sound: &mut [Frame], mut other: Option<&mut [Frame]>, beat: Beat, audible: bool) -> bool {
        let wanted = audible && self.assigned() && self.slots.iter().any(Slot::wanted);
        if !wanted && !self.running {
            if audible && self.assigned() {
                self.slots.iter_mut().filter(|s| s.kind.remembers()).for_each(|s| s.rest(sound));
            }
            return false;
        }
        self.running = true;
        let mut inside = [[0.0; 2]; SLICE];
        let inside = &mut inside[..sound.len()];
        for (slot, x) in inside.iter_mut().zip(sound.iter()) {
            let g = self.assigned.next();
            *slot = x.map(|v| v * g);
        }
        let mut dry = [[0.0; 2]; SLICE];
        let dry = &mut dry[..sound.len()];
        dry.copy_from_slice(inside);
        for slot in &mut self.slots {
            slot.process(inside, beat);
        }
        let mut heard = 0.0f32;
        for (n, ((x, wet), dry)) in sound.iter_mut().zip(inside.iter()).zip(dry.iter()).enumerate() {
            let mix = self.mix.next();
            for c in 0..2 {
                let added = wet[c] - dry[c];
                heard = heard.max(added.abs());
                x[c] += added * mix;
                if let Some(other) = &mut other {
                    other[n][c] += added * mix;
                }
            }
        }
        self.quiet = if wanted || heard > INAUDIBLE { 0 } else { self.quiet + sound.len() as u32 };
        // Un silencio más largo que cualquier retardo: ya no puede volver a sonar.
        if self.quiet as f32 > self.slots[0].rate * 1.3 {
            self.running = false;
            self.quiet = 0;
            self.slots.iter_mut().for_each(Slot::reset);
        }
        self.running
    }
}

/// Mando único de cada canal: un filtro y, si se elige, un efecto delante. A los dos
/// lados del centro crece el efecto; a la izquierda se van los agudos y a la derecha,
/// los graves.
pub struct Channel {
    slot: Slot,
    filter: Sweep,
    /// El mismo filtro para lo que va a los efectos por su lado.
    sent: Sweep,
    kind: Option<Kind>,
    /// De -1 a 1.
    amount: f32,
    on: bool,
    quiet: u32,
    running: bool,
}

impl Channel {
    pub fn new(rate: f32) -> Self {
        Self {
            slot: Slot::new(rate),
            filter: Sweep::new(rate),
            sent: Sweep::new(rate),
            kind: None,
            amount: 0.0,
            on: false,
            quiet: 0,
            running: false,
        }
    }

    /// Lo mismo, para otra frecuencia de muestreo.
    pub fn at_rate(&self, rate: f32) -> Self {
        let mut other = Self::new(rate);
        (other.kind, other.amount, other.on) = (self.kind, self.amount, self.on);
        (other.filter, other.sent) = (self.filter.at_rate(rate), self.sent.at_rate(rate));
        other.update();
        other
    }

    pub fn choose(&mut self, kind: Option<Kind>) {
        self.kind = kind;
        self.update();
    }

    pub fn choose_filter(&mut self, model: FilterModel) {
        self.filter.choose(model);
        self.sent.choose(model);
    }

    pub fn turn(&mut self, amount: f32) {
        self.amount = amount.clamp(-1.0, 1.0);
        self.update();
    }

    pub fn switch(&mut self, on: bool) {
        self.on = on;
        self.update();
    }

    fn update(&mut self) {
        // Con un efecto delante, el filtro llega menos lejos para que se siga oyendo.
        self.filter.amount.target = self.amount * if self.kind.is_some() { 0.65 } else { 1.0 };
        self.filter.on.target = if self.on { 1.0 } else { 0.0 };
        match self.kind {
            Some(kind) => {
                let (params, wet) = kind.spread(self.amount.abs());
                self.slot.set(kind, self.on && self.amount.abs() > 0.01, params, wet);
            }
            None => {
                self.slot.next = None;
                self.slot.on.target = 0.0;
            }
        }
    }

    /// Pasa por el mismo filtro lo que va a los efectos por su lado. Se llama antes que
    /// [`Self::process`].
    pub fn follow(&mut self, sent: &mut [Frame], apart: bool) {
        if !apart {
            self.sent = self.filter;
            return;
        }
        (self.sent.amount.target, self.sent.on.target) = (self.filter.amount.target, self.filter.on.target);
        sent.iter_mut().for_each(|x| *x = self.sent.process(*x));
    }

    /// Devuelve si hay algo que oír, aunque el plato esté parado.
    pub fn process(&mut self, sound: &mut [Frame], beat: Beat, audible: bool) -> bool {
        let wanted = audible && self.slot.wanted();
        if wanted || self.running {
            self.running = true;
            let mut dry = [[0.0; 2]; SLICE];
            let dry = &mut dry[..sound.len()];
            dry.copy_from_slice(sound);
            self.slot.process(sound, beat);
            let changed = sound.iter().zip(dry).any(|(x, d)| (x[0] - d[0]).abs().max((x[1] - d[1]).abs()) > INAUDIBLE);
            self.quiet = if wanted || changed { 0 } else { self.quiet + sound.len() as u32 };
            if self.quiet as f32 > self.slot.rate * 1.3 {
                self.running = false;
                self.quiet = 0;
                self.slot.reset();
            }
        }
        let heard = audible || self.running;
        if heard {
            sound.iter_mut().for_each(|x| *x = self.filter.process(*x));
        }
        heard
    }
}
