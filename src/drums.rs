//! Caja de ritmos de cada unidad: un sonido que repite un patrón de 16 pasos, a tiempo
//! con el maestro.

use crate::{
    dsp::{Frame, Interpolator, Smooth},
    fx::Beat,
    kits::{self, Kit, Role, SOUNDS},
};

/// Un compás de semicorcheas.
pub const STEPS: usize = 16;
pub const PATTERNS: usize = 8;

const fn read(text: &str) -> u16 {
    let bytes = text.as_bytes();
    assert!(bytes.len() == STEPS);
    let (mut steps, mut i) = (0, 0);
    while i < STEPS {
        if bytes[i] == b'x' {
            steps |= 1 << i;
        }
        i += 1;
    }
    steps
}

/// Patrones propios de cada sonido, de menos a más golpes.
const ALL: [[&str; PATTERNS]; SOUNDS] = [
    [
        "x.......x.......",
        "x......x..x.....",
        "x...x...x...x...",
        "x...x...x...x.x.",
        "x..x..x.x...x...",
        "x...x..xx...x.x.",
        "x..xx...x..xx.x.",
        "x.xxx..xx.x.x..x",
    ],
    [
        "............x...",
        "....x.......x...",
        "....x.......x..x",
        "....x..x....x.x.",
        "....x..x.x..x..x",
        "..x.x..x.x..x..x",
        "....x.xx.x..xxx.",
        "..x.x.xx.xx.xxxx",
    ],
    [
        "....x...........",
        "....x.......x...",
        "....x.......x.x.",
        "...x..x.....x..x",
        "....x..x..x.x..x",
        "..x.x..x..x.x..x",
        "...x..x..x..xxxx",
        "..xxx..x.xx.x.xx",
    ],
    [
        "..x.......x.....",
        "..x...x...x.....",
        "..x...x...x...x.",
        "..x..xx...x...x.",
        "..x.x.x...x.x.x.",
        "x.x.x.x.x.x.x.x.",
        "x.xxx.xxx.xxx.xx",
        "xxxxxxxxxxxxxxxx",
    ],
    [
        "..............x.",
        "......x.......x.",
        "..x...x...x...x.",
        "..x...x..xx...x.",
        "..x..xx..xx...x.",
        "..x.x.x..xx.x.x.",
        "x.x.x.x.x.x.x.x.",
        "x.xxx.x.x.xxx.x.",
    ],
    [
        "...x......x.....",
        "...x..x...x.....",
        "x..x..x...x.x...",
        "x..x...x..x.x...",
        "x..x..x..x..x.x.",
        ".x.x..xx..x.x..x",
        "x.xx.x.xx.x.xx.x",
        "x.xxx.xxx.xx.xxx",
    ],
    [
        "..x...x...x...x.",
        "x...x.x.x...x.x.",
        "x.x.x.x.x.x.x.x.",
        "x.xxx.x.x.xxx.x.",
        "x.xxx.xxx.xxx.xx",
        "xxx.xxx.xxx.xxx.",
        "xxxxx.xxxxxxx.xx",
        "xxxxxxxxxxxxxxxx",
    ],
    [
        "x.......x.......",
        "....x.......x...",
        "x...x...x...x...",
        "..x...x...x...x.",
        "x..x..x.x..x..x.",
        "x.x.x.x.x.x.x.x.",
        "x.xxx.x.x.xxx.x.",
        "x.xxx.xxx.xxx.xx",
    ],
];

/// Pasos de un patrón: el bit más bajo es el primero.
pub fn pattern(role: Role, index: usize) -> u16 {
    read(ALL[role as usize][index])
}

/// Patrón con el que empieza cada sonido: uno que encaja casi con cualquier tema.
pub fn usual(role: Role) -> usize {
    if matches!(role, Role::Snare | Role::Clap) { 1 } else { 2 }
}

/// Mandos de una caja de ritmos, todos a la vez.
#[derive(Clone, Copy, PartialEq)]
pub struct DrumControls {
    pub on: bool,
    pub kit: &'static Kit,
    pub role: Role,
    pub steps: u16,
    /// De 0 a 1.
    pub volume: f32,
    /// En semitonos. También cambia la duración.
    pub pitch: f32,
    /// De 0, muy corto, a 1, entero.
    pub decay: f32,
    /// Baja los platos asignados en cada golpe.
    pub duck: bool,
}

/// El mando a la mitad deja los golpes algo por debajo de una pista igualada.
fn loudness(volume: f32) -> f32 {
    volume * volume * 2.4
}

/// Un golpe que está sonando.
#[derive(Clone, Copy, Default)]
struct Voice {
    sound: Option<&'static [[i16; 2]]>,
    at: f64,
    /// Dónde acaba, según DECAY.
    end: f64,
    /// Volumen al cortarlo porque llega el siguiente; `None` mientras suena entero.
    cut: Option<f32>,
}

/// Segundos que tarda en apagarse un golpe cuando llega el siguiente.
const CUT: f32 = 0.003;

pub struct Player {
    controls: Option<DrumControls>,
    rate: f32,
    /// Golpe en el que empieza el patrón.
    origin: f64,
    /// Último paso por el que ha pasado.
    last: i64,
    voices: [Voice; 2],
    volume: Smooth,
    /// Si pasa por algún plato.
    gate: Smooth,
    /// Segundos desde el último golpe, para DUCK.
    since: f32,
    dip: Smooth,
    /// Plato con el que se mezcla.
    host: usize,
}

impl Player {
    pub fn new(rate: f32) -> Self {
        Self {
            controls: None,
            rate,
            origin: 0.0,
            last: 0,
            voices: [Voice::default(); 2],
            volume: Smooth::new(0.0, rate),
            gate: Smooth::new(0.0, rate),
            since: 1.0,
            dip: Smooth::new(1.0, rate),
            host: 0,
        }
    }

    pub fn at_rate(&self, rate: f32) -> Self {
        let mut new = Self::new(rate);
        (new.controls, new.origin, new.last, new.host) = (self.controls, self.origin, self.last, self.host);
        new.volume = Smooth::new(self.volume.target, rate);
        new.gate = Smooth::new(self.gate.target, rate);
        new
    }

    /// Golpe en el que empezó, si está en marcha.
    pub fn origin(&self) -> Option<f64> {
        self.controls.filter(|c| c.on).map(|_| self.origin)
    }

    pub fn set(&mut self, controls: DrumControls) {
        self.controls = Some(controls);
        self.volume.target = loudness(controls.volume);
    }

    /// Plato con el que suena; `None` si ninguno pasa por la unidad.
    pub fn route(&mut self, host: Option<usize>) {
        self.gate.target = if host.is_some() { 1.0 } else { 0.0 };
        self.host = host.unwrap_or(self.host);
    }

    pub fn host(&self) -> usize {
        self.host
    }

    /// Empieza el patrón en el golpe `origin`; ahora va por el golpe `at`.
    pub fn start(&mut self, origin: f64, at: f64) {
        self.origin = origin;
        // El paso que ya ha empezado no se toca tarde: se espera al siguiente.
        self.last = ((at - origin) * 4.0 - 0.02).floor() as i64;
    }

    /// Paso por el que va, si está en marcha y ya ha empezado.
    pub fn step(&self) -> Option<usize> {
        self.origin().filter(|_| self.last >= 0).map(|_| self.last as usize % STEPS)
    }

    fn hit(&mut self, controls: &DrumControls) {
        let [now, before] = &mut self.voices;
        *before = Voice { cut: Some(1.0), ..*now };
        let sound = &controls.kit.sounds[controls.role as usize];
        let end = sound.len() as f64 * (0.04 + 0.96 * (controls.decay * controls.decay) as f64);
        *now = Voice { sound: Some(sound), at: 0.0, end, cut: None };
        self.since = 0.0;
    }

    /// Escribe el siguiente tramo en `sound` y, en `dip`, el volumen que deja DUCK a los
    /// platos asignados. Devuelve si hay algo que oír.
    pub fn render(&mut self, beat: Beat, interp: &Interpolator, sound: &mut [Frame], dip: &mut [f32]) -> bool {
        let Some(controls) = self.controls else { return false };
        let release = 0.2 + 0.3 * controls.decay;
        let quiet = self.voices.iter().all(|v| v.sound.is_none());
        if !controls.on && quiet && self.since > release && self.dip.settled() {
            return false;
        }
        if quiet {
            // El primer golpe ya sale a su volumen.
            self.volume.snap();
            self.gate.snap();
        }
        let depth = if controls.duck { 0.85 * (controls.volume * 1.6).min(1.0) } else { 0.0 };
        let pace = 2f64.powf(controls.pitch as f64 / 12.0) * kits::RATE as f64 / self.rate as f64;
        for (n, (out, dip)) in sound.iter_mut().zip(dip).enumerate() {
            if controls.on {
                let step = ((beat.at + beat.step * n as f64 - self.origin) * 4.0 + 1e-6).floor() as i64;
                // Al corregir el tempo puede retroceder un poco: ese paso ya ha sonado.
                if step > self.last || step < self.last - 1 {
                    self.last = step;
                    if step >= 0 && controls.steps >> (step as usize % STEPS) & 1 == 1 {
                        self.hit(&controls);
                    }
                }
            }
            let mut sum = [0.0; 2];
            for voice in &mut self.voices {
                let Some(samples) = voice.sound else { continue };
                let left = ((voice.end - voice.at) / (voice.end * 0.6)).clamp(0.0, 1.0) as f32;
                let cut = voice.cut.unwrap_or(1.0);
                if left <= 0.0 || cut <= 0.0 {
                    voice.sound = None;
                    continue;
                }
                let gain = left * left * cut;
                let heard = interp.read(samples, voice.at);
                sum = [sum[0] + heard[0] * gain, sum[1] + heard[1] * gain];
                voice.at += pace;
                voice.cut = voice.cut.map(|c| c - 1.0 / (CUT * self.rate));
            }
            let gain = self.volume.next() * self.gate.next();
            *out = sum.map(|v| v * gain);
            self.since += 1.0 / self.rate;
            let back = 1.0 - (self.since / release).min(1.0);
            self.dip.target = 1.0 - depth * back * back;
            *dip = self.dip.next();
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_patrones_van_de_menos_a_mas_y_no_se_repiten() {
        for role in Role::ALL {
            let steps: Vec<u16> = (0..PATTERNS).map(|i| pattern(role, i)).collect();
            assert!(steps.iter().map(|s| s.count_ones()).is_sorted(), "{}", role.name());
            assert!(steps.iter().enumerate().all(|(i, s)| *s != 0 && !steps[..i].contains(s)), "{}", role.name());
        }
        assert_eq!(pattern(Role::Kick, usual(Role::Kick)), 0b0001_0001_0001_0001);
        assert_eq!(pattern(Role::Snare, usual(Role::Snare)), 0b0001_0000_0001_0000);
    }
}
