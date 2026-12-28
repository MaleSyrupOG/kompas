//! Sonidos de batería propios. Se calculan con fórmulas la primera vez que se elige un
//! kit: no hay grabaciones, ni propias ni de ninguna caja de ritmos.

use std::{f32::consts::TAU, sync::OnceLock};

use crate::dsp::{Frame, Svf};

/// Frecuencia a la que están hechos.
pub const RATE: u32 = 48_000;
pub const SOUNDS: usize = 8;

/// Papel de cada sonido. Todos los kits tienen los ocho, en este orden.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Role {
    Kick,
    Snare,
    Clap,
    Closed,
    Open,
    Percussion,
    Shaker,
    Ride,
}

impl Role {
    pub const ALL: [Self; SOUNDS] =
        [Self::Kick, Self::Snare, Self::Clap, Self::Closed, Self::Open, Self::Percussion, Self::Shaker, Self::Ride];

    pub fn name(self) -> &'static str {
        match self {
            Self::Kick => "KICK",
            Self::Snare => "SNARE",
            Self::Clap => "CLAP",
            Self::Closed => "HAT C",
            Self::Open => "HAT O",
            Self::Percussion => "PERC",
            Self::Shaker => "SHAKR",
            Self::Ride => "RIDE",
        }
    }

    /// Pico de cada uno, para que ninguno tape a los demás.
    fn level(self) -> f32 {
        match self {
            Self::Kick => 0.95,
            Self::Snare | Self::Clap => 0.75,
            Self::Percussion => 0.6,
            Self::Closed | Self::Open => 0.45,
            Self::Shaker | Self::Ride => 0.4,
        }
    }
}

pub struct Kit {
    pub name: &'static str,
    pub sounds: [Box<[[i16; 2]]>; SOUNDS],
}

/// Dos kits son el mismo si se llaman igual.
impl PartialEq for Kit {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
    }
}

/// Bombo: un tono que cae deprisa, con un golpe de ruido al principio.
struct Kick {
    hz: f32,
    /// Hercios que añade al empezar, y lo deprisa que caen.
    sweep: f32,
    bend: f32,
    decay: f32,
    click: f32,
    drive: f32,
}

/// Caja: dos tonos cortos y ruido agudo.
struct Snare {
    hz: f32,
    body: f32,
    body_decay: f32,
    cut: f32,
    noise_decay: f32,
}

/// Palmas: varios golpes de ruido muy juntos y una cola.
struct Clap {
    hz: f32,
    gap: f32,
    tail: f32,
}

/// Platillos: seis ondas cuadradas que no casan entre sí, más ruido, sin graves.
struct Metal {
    hz: f32,
    noise: f32,
    cut: f32,
    closed: f32,
    open: f32,
    ride: f32,
}

struct Percussion {
    hz: f32,
    sweep: f32,
    bend: f32,
    decay: f32,
    /// Segunda nota, respecto a la primera; 0 si no hay.
    second: f32,
    square: bool,
}

struct Shaker {
    cut: f32,
    rise: f32,
    decay: f32,
}

struct Recipe {
    name: &'static str,
    kick: Kick,
    snare: Snare,
    clap: Clap,
    metal: Metal,
    percussion: Percussion,
    shaker: Shaker,
    /// Muestras que dura cada valor. Más de una suena a máquina vieja.
    grain: usize,
}

const RECIPES: [Recipe; 17] = [
    Recipe {
        name: "Kit club",
        kick: Kick { hz: 49.0, sweep: 190.0, bend: 38.0, decay: 7.5, click: 0.35, drive: 1.8 },
        snare: Snare { hz: 188.0, body: 0.7, body_decay: 22.0, cut: 1700.0, noise_decay: 17.0 },
        clap: Clap { hz: 1250.0, gap: 0.011, tail: 16.0 },
        metal: Metal { hz: 415.0, noise: 0.5, cut: 7600.0, closed: 55.0, open: 9.0, ride: 3.6 },
        percussion: Percussion { hz: 395.0, sweep: 160.0, bend: 60.0, decay: 26.0, second: 1.53, square: false },
        shaker: Shaker { cut: 5600.0, rise: 0.014, decay: 34.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit grave",
        kick: Kick { hz: 45.0, sweep: 95.0, bend: 62.0, decay: 3.6, click: 0.12, drive: 1.1 },
        snare: Snare { hz: 172.0, body: 0.9, body_decay: 17.0, cut: 2600.0, noise_decay: 23.0 },
        clap: Clap { hz: 1020.0, gap: 0.012, tail: 12.0 },
        metal: Metal { hz: 322.0, noise: 0.08, cut: 6900.0, closed: 68.0, open: 7.0, ride: 3.0 },
        percussion: Percussion { hz: 2350.0, sweep: 0.0, bend: 1.0, decay: 75.0, second: 0.0, square: false },
        shaker: Shaker { cut: 6800.0, rise: 0.007, decay: 55.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit techno",
        kick: Kick { hz: 47.0, sweep: 260.0, bend: 52.0, decay: 6.0, click: 0.5, drive: 4.5 },
        snare: Snare { hz: 228.0, body: 0.45, body_decay: 30.0, cut: 2900.0, noise_decay: 20.0 },
        clap: Clap { hz: 1650.0, gap: 0.009, tail: 22.0 },
        metal: Metal { hz: 505.0, noise: 0.9, cut: 8600.0, closed: 70.0, open: 11.0, ride: 4.4 },
        percussion: Percussion { hz: 690.0, sweep: 420.0, bend: 85.0, decay: 33.0, second: 1.41, square: false },
        shaker: Shaker { cut: 7400.0, rise: 0.010, decay: 44.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit mínimo",
        kick: Kick { hz: 54.0, sweep: 130.0, bend: 75.0, decay: 13.0, click: 0.2, drive: 1.3 },
        snare: Snare { hz: 310.0, body: 1.2, body_decay: 48.0, cut: 3600.0, noise_decay: 60.0 },
        clap: Clap { hz: 1900.0, gap: 0.006, tail: 42.0 },
        metal: Metal { hz: 610.0, noise: 0.3, cut: 9400.0, closed: 120.0, open: 24.0, ride: 7.0 },
        percussion: Percussion { hz: 1180.0, sweep: 300.0, bend: 160.0, decay: 85.0, second: 0.0, square: false },
        shaker: Shaker { cut: 8200.0, rise: 0.005, decay: 85.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit latino",
        kick: Kick { hz: 57.0, sweep: 110.0, bend: 45.0, decay: 9.5, click: 0.25, drive: 1.5 },
        snare: Snare { hz: 265.0, body: 1.1, body_decay: 26.0, cut: 2300.0, noise_decay: 30.0 },
        clap: Clap { hz: 1420.0, gap: 0.013, tail: 24.0 },
        metal: Metal { hz: 455.0, noise: 0.6, cut: 6300.0, closed: 60.0, open: 12.0, ride: 4.0 },
        percussion: Percussion { hz: 212.0, sweep: 46.0, bend: 30.0, decay: 13.0, second: 0.0, square: false },
        shaker: Shaker { cut: 4300.0, rise: 0.022, decay: 28.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit eléctrico",
        kick: Kick { hz: 52.0, sweep: 340.0, bend: 24.0, decay: 8.5, click: 0.1, drive: 2.4 },
        snare: Snare { hz: 205.0, body: 0.8, body_decay: 14.0, cut: 1300.0, noise_decay: 11.0 },
        clap: Clap { hz: 880.0, gap: 0.015, tail: 9.0 },
        metal: Metal { hz: 268.0, noise: 0.2, cut: 5400.0, closed: 45.0, open: 6.5, ride: 2.8 },
        percussion: Percussion { hz: 565.0, sweep: 0.0, bend: 1.0, decay: 15.0, second: 1.49, square: true },
        shaker: Shaker { cut: 5100.0, rise: 0.009, decay: 40.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit profundo",
        kick: Kick { hz: 46.0, sweep: 80.0, bend: 40.0, decay: 5.5, click: 0.15, drive: 1.4 },
        snare: Snare { hz: 420.0, body: 1.3, body_decay: 60.0, cut: 2000.0, noise_decay: 70.0 },
        clap: Clap { hz: 1100.0, gap: 0.01, tail: 14.0 },
        metal: Metal { hz: 360.0, noise: 0.35, cut: 7000.0, closed: 62.0, open: 10.0, ride: 3.2 },
        percussion: Percussion { hz: 320.0, sweep: 40.0, bend: 40.0, decay: 18.0, second: 0.0, square: false },
        shaker: Shaker { cut: 6000.0, rise: 0.018, decay: 30.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit garaje",
        kick: Kick { hz: 60.0, sweep: 170.0, bend: 55.0, decay: 12.0, click: 0.3, drive: 1.6 },
        snare: Snare { hz: 240.0, body: 1.0, body_decay: 35.0, cut: 2100.0, noise_decay: 34.0 },
        clap: Clap { hz: 1500.0, gap: 0.008, tail: 30.0 },
        metal: Metal { hz: 540.0, noise: 0.7, cut: 8800.0, closed: 85.0, open: 14.0, ride: 5.0 },
        percussion: Percussion { hz: 900.0, sweep: 0.0, bend: 1.0, decay: 45.0, second: 1.26, square: false },
        shaker: Shaker { cut: 7000.0, rise: 0.008, decay: 60.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit breaks",
        kick: Kick { hz: 63.0, sweep: 90.0, bend: 35.0, decay: 11.0, click: 0.45, drive: 2.2 },
        snare: Snare { hz: 195.0, body: 1.1, body_decay: 20.0, cut: 1500.0, noise_decay: 15.0 },
        clap: Clap { hz: 1300.0, gap: 0.014, tail: 18.0 },
        metal: Metal { hz: 380.0, noise: 1.2, cut: 5600.0, closed: 48.0, open: 8.0, ride: 2.6 },
        percussion: Percussion { hz: 262.0, sweep: 55.0, bend: 28.0, decay: 12.0, second: 0.0, square: false },
        shaker: Shaker { cut: 4800.0, rise: 0.012, decay: 36.0 },
        grain: 2,
    },
    Recipe {
        name: "Kit lo-fi",
        kick: Kick { hz: 55.0, sweep: 120.0, bend: 40.0, decay: 9.0, click: 0.15, drive: 1.7 },
        snare: Snare { hz: 215.0, body: 0.8, body_decay: 24.0, cut: 1800.0, noise_decay: 20.0 },
        clap: Clap { hz: 1150.0, gap: 0.012, tail: 20.0 },
        metal: Metal { hz: 430.0, noise: 0.8, cut: 6000.0, closed: 65.0, open: 12.0, ride: 4.0 },
        percussion: Percussion { hz: 480.0, sweep: 60.0, bend: 40.0, decay: 22.0, second: 1.33, square: false },
        shaker: Shaker { cut: 5000.0, rise: 0.015, decay: 38.0 },
        grain: 4,
    },
    Recipe {
        name: "Kit industrial",
        kick: Kick { hz: 50.0, sweep: 420.0, bend: 60.0, decay: 5.0, click: 0.7, drive: 8.0 },
        snare: Snare { hz: 160.0, body: 0.6, body_decay: 12.0, cut: 2200.0, noise_decay: 10.0 },
        clap: Clap { hz: 750.0, gap: 0.017, tail: 8.0 },
        metal: Metal { hz: 233.0, noise: 0.1, cut: 5000.0, closed: 40.0, open: 6.0, ride: 2.5 },
        percussion: Percussion { hz: 140.0, sweep: 500.0, bend: 30.0, decay: 12.0, second: 1.37, square: true },
        shaker: Shaker { cut: 9000.0, rise: 0.004, decay: 30.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit hardcore",
        kick: Kick { hz: 55.0, sweep: 500.0, bend: 35.0, decay: 5.5, click: 0.4, drive: 12.0 },
        snare: Snare { hz: 250.0, body: 0.7, body_decay: 28.0, cut: 2600.0, noise_decay: 16.0 },
        clap: Clap { hz: 1750.0, gap: 0.007, tail: 16.0 },
        metal: Metal { hz: 590.0, noise: 1.0, cut: 9000.0, closed: 60.0, open: 10.0, ride: 4.0 },
        percussion: Percussion { hz: 800.0, sweep: 900.0, bend: 40.0, decay: 20.0, second: 0.0, square: true },
        shaker: Shaker { cut: 6400.0, rise: 0.011, decay: 48.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit láser",
        kick: Kick { hz: 43.0, sweep: 60.0, bend: 30.0, decay: 3.0, click: 0.3, drive: 1.05 },
        snare: Snare { hz: 330.0, body: 0.9, body_decay: 30.0, cut: 3800.0, noise_decay: 28.0 },
        clap: Clap { hz: 1250.0, gap: 0.012, tail: 13.0 },
        metal: Metal { hz: 300.0, noise: 0.05, cut: 7800.0, closed: 95.0, open: 8.0, ride: 3.4 },
        percussion: Percussion { hz: 200.0, sweep: 2600.0, bend: 45.0, decay: 20.0, second: 0.0, square: false },
        shaker: Shaker { cut: 7600.0, rise: 0.005, decay: 70.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit trap",
        kick: Kick { hz: 38.0, sweep: 130.0, bend: 70.0, decay: 2.9, click: 0.25, drive: 2.6 },
        snare: Snare { hz: 290.0, body: 0.5, body_decay: 40.0, cut: 3200.0, noise_decay: 25.0 },
        clap: Clap { hz: 1800.0, gap: 0.009, tail: 17.0 },
        metal: Metal { hz: 720.0, noise: 0.4, cut: 10500.0, closed: 140.0, open: 16.0, ride: 5.0 },
        percussion: Percussion { hz: 1500.0, sweep: 0.0, bend: 1.0, decay: 60.0, second: 2.0, square: false },
        shaker: Shaker { cut: 8800.0, rise: 0.006, decay: 75.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit acústico",
        kick: Kick { hz: 66.0, sweep: 45.0, bend: 25.0, decay: 10.0, click: 0.55, drive: 1.1 },
        snare: Snare { hz: 182.0, body: 1.0, body_decay: 18.0, cut: 1100.0, noise_decay: 19.0 },
        clap: Clap { hz: 1000.0, gap: 0.019, tail: 26.0 },
        metal: Metal { hz: 345.0, noise: 1.6, cut: 4800.0, closed: 40.0, open: 5.5, ride: 2.4 },
        percussion: Percussion { hz: 165.0, sweep: 30.0, bend: 14.0, decay: 8.0, second: 0.0, square: false },
        shaker: Shaker { cut: 4000.0, rise: 0.026, decay: 26.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit tropical",
        kick: Kick { hz: 62.0, sweep: 75.0, bend: 48.0, decay: 14.0, click: 0.2, drive: 1.4 },
        snare: Snare { hz: 520.0, body: 1.4, body_decay: 55.0, cut: 2800.0, noise_decay: 48.0 },
        clap: Clap { hz: 1600.0, gap: 0.01, tail: 28.0 },
        metal: Metal { hz: 480.0, noise: 0.9, cut: 7200.0, closed: 75.0, open: 13.0, ride: 4.2 },
        percussion: Percussion { hz: 345.0, sweep: 70.0, bend: 35.0, decay: 16.0, second: 1.5, square: false },
        shaker: Shaker { cut: 4600.0, rise: 0.03, decay: 22.0 },
        grain: 1,
    },
    Recipe {
        name: "Kit espacial",
        kick: Kick { hz: 48.0, sweep: 700.0, bend: 90.0, decay: 6.5, click: 0.05, drive: 1.5 },
        snare: Snare { hz: 140.0, body: 0.5, body_decay: 9.0, cut: 3400.0, noise_decay: 9.0 },
        clap: Clap { hz: 2200.0, gap: 0.021, tail: 10.0 },
        metal: Metal { hz: 812.0, noise: 0.02, cut: 8000.0, closed: 50.0, open: 6.0, ride: 2.6 },
        percussion: Percussion { hz: 1750.0, sweep: -900.0, bend: 25.0, decay: 9.0, second: 1.25, square: false },
        shaker: Shaker { cut: 9500.0, rise: 0.04, decay: 20.0 },
        grain: 1,
    },
];

pub const KITS: usize = RECIPES.len();

pub fn name(index: usize) -> &'static str {
    RECIPES[index].name
}

/// Devuelve un kit. La primera vez lo calcula, así que no se llama desde el hilo de audio.
pub fn kit(index: usize) -> &'static Kit {
    static READY: [OnceLock<Kit>; KITS] = [const { OnceLock::new() }; KITS];
    READY[index].get_or_init(|| {
        let recipe = &RECIPES[index];
        let sound = |role| match recipe.grain {
            1 => make(recipe, role),
            grain => coarse(make(recipe, role), grain, matches!(role, Role::Closed | Role::Open | Role::Shaker | Role::Ride)),
        };
        Kit { name: recipe.name, sounds: Role::ALL.map(|role| finish(sound(role), role.level())) }
    })
}

/// Ruido distinto en cada canal, pero con una parte común para que no se abra demasiado.
struct Noise(u32);

impl Noise {
    fn one(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0 as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    fn next(&mut self) -> Frame {
        let both = self.one() * 0.8;
        [both + self.one() * 0.35, both + self.one() * 0.35]
    }
}

fn filter(hz: f32, q: f32) -> Svf {
    let mut filter = Svf::default();
    filter.tune((std::f32::consts::PI * hz / RATE as f32).tan(), q);
    filter
}

fn render(seconds: f32, mut f: impl FnMut(f32) -> Frame) -> Vec<Frame> {
    (0..(seconds * RATE as f32) as usize).map(|i| f(i as f32 / RATE as f32)).collect()
}

/// Tono cuya frecuencia cae desde `hz + sweep` hasta `hz`.
fn falling(hz: f32, sweep: f32, bend: f32) -> impl FnMut(f32) -> f32 {
    let mut phase = 0.0f32;
    move |t| {
        let now = (phase * TAU).sin();
        phase = (phase + (hz + sweep * (-t * bend).exp()) / RATE as f32).fract();
        now
    }
}

fn make(recipe: &Recipe, role: Role) -> Vec<Frame> {
    let mut noise = Noise(0x9e37_79b9 ^ role as u32);
    let metal = |seconds: f32, cut: f32, decay: f32| {
        const RATIOS: [f32; 6] = [1.0, 1.342, 1.517, 1.811, 2.203, 2.671];
        let m = &recipe.metal;
        let mut stages = [filter(cut, 0.8), filter(cut, 0.8)];
        let mut hiss = Noise(noise.0);
        render(seconds, |t| {
            let ring = RATIOS.iter().map(|r| if (t * m.hz * r).fract() < 0.5 { 1.0 } else { -1.0 }).sum::<f32>() / 6.0;
            let sound = hiss.next().map(|n| ring + n * m.noise);
            let sound = stages.iter_mut().fold(sound, |x, stage| stage.process(x).1);
            // Un principio de un milisegundo, para que no chasquee.
            sound.map(|v| v * (-t * decay).exp() * (t * 1000.0).min(1.0))
        })
    };
    match role {
        Role::Kick => {
            let k = &recipe.kick;
            let mut body = falling(k.hz, k.sweep, k.bend);
            let mut soft = filter(3500.0, 0.7);
            render((6.0 / k.decay).min(1.4), |t| {
                let body = (body(t) * (-t * k.decay).exp() * k.drive).tanh() / k.drive.tanh();
                let click = soft.process([noise.one(); 2]).0[0] * k.click * (-t * 350.0).exp() * (t * 4000.0).min(1.0);
                [body + click; 2]
            })
        }
        Role::Snare => {
            let s = &recipe.snare;
            let (mut low, mut high) = (falling(s.hz, s.hz * 0.5, 90.0), falling(s.hz * 1.68, 0.0, 1.0));
            let mut bright = filter(s.cut, 0.7);
            render((6.0 / s.noise_decay.min(s.body_decay)).min(0.7), |t| {
                let body = (low(t) + high(t) * 0.5) * s.body * (-t * s.body_decay).exp();
                let hiss = bright.process(noise.next()).1;
                hiss.map(|n| body * 0.6 + n * (-t * s.noise_decay).exp() * (t * 2000.0).min(1.0))
            })
        }
        Role::Clap => {
            let c = &recipe.clap;
            let mut band = filter(c.hz, 1.4);
            let start = c.gap * 3.0;
            render((start + 6.0 / c.tail).min(0.8), |t| {
                let x = noise.next();
                let (low, high) = band.process(x);
                let level = if t < start {
                    let since = t % c.gap;
                    (-since * 260.0).exp() * (since * 2000.0).min(1.0)
                } else {
                    (-(t - start) * c.tail).exp() * ((t - start) * 2000.0).min(1.0)
                };
                [0, 1].map(|i| (x[i] - low[i] - high[i] + high[i] * 0.12) * level)
            })
        }
        Role::Closed => metal((6.0 / recipe.metal.closed).min(0.3), recipe.metal.cut, recipe.metal.closed),
        Role::Open => metal((6.0 / recipe.metal.open).min(0.9), recipe.metal.cut, recipe.metal.open),
        Role::Ride => {
            let mut bell = falling(recipe.metal.hz * 7.3, 0.0, 1.0);
            let mut sound = metal(1.4, recipe.metal.cut * 0.62, recipe.metal.ride);
            for (i, frame) in sound.iter_mut().enumerate() {
                let t = i as f32 / RATE as f32;
                let ping = bell(t) * (-t * 14.0).exp() * 0.12;
                *frame = frame.map(|v| v + ping);
            }
            sound
        }
        Role::Percussion => {
            let p = &recipe.percussion;
            let mut notes = [falling(p.hz, p.sweep, p.bend), falling(p.hz * p.second, p.sweep * p.second, p.bend)];
            let mut soft = filter(5000.0, 0.7);
            render((6.0 / p.decay).min(0.8), |t| {
                let [a, b] = notes.each_mut().map(|note| note(t));
                let shape = |v: f32| if p.square { v.signum() * 0.7 } else { v };
                let both = shape(a) + if p.second > 0.0 { shape(b) * 0.7 } else { 0.0 };
                soft.process([both * (-t * p.decay).exp() * (t * 2500.0).min(1.0); 2]).0
            })
        }
        Role::Shaker => {
            let s = &recipe.shaker;
            let mut bright = filter(s.cut, 0.9);
            render(s.rise + 6.0 / s.decay, |t| {
                let level = if t < s.rise { (t / s.rise).powi(2) } else { (-(t - s.rise) * s.decay).exp() };
                bright.process(noise.next()).1.map(|v| v * level)
            })
        }
    }
}

/// Repite cada muestra `grain` veces, con menos valores posibles. Eso añade graves que a los
/// sonidos agudos hay que quitarles.
fn coarse(mut sound: Vec<Frame>, grain: usize, bright: bool) -> Vec<Frame> {
    let steps = 256.0 / grain as f32;
    for part in sound.chunks_mut(grain) {
        let held = part[0].map(|v| (v * steps).round() / steps);
        part.fill(held);
    }
    if bright {
        let mut stages = [filter(3500.0, 0.7), filter(3500.0, 0.7)];
        sound.iter_mut().for_each(|x| *x = stages.iter_mut().fold(*x, |x, stage| stage.process(x).1));
    }
    sound
}

/// Ajusta el pico y apaga el final para que no se corte.
fn finish(mut sound: Vec<Frame>, level: f32) -> Box<[[i16; 2]]> {
    let peak = sound.iter().flatten().fold(1e-6f32, |a, v| a.max(v.abs()));
    let length = sound.len();
    let tail = length / 5;
    for (i, frame) in sound.iter_mut().enumerate() {
        let fade = ((length - 1 - i) as f32 / tail as f32).min(1.0);
        *frame = frame.map(|v| v / peak * level * fade);
    }
    sound.iter().map(|f| f.map(|v| (v * 32_767.0) as i16)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn todos_los_sonidos_se_oyen_y_no_chasquean() {
        for index in 0..KITS {
            let kit = kit(index);
            for (role, sound) in Role::ALL.into_iter().zip(&kit.sounds) {
                let what = format!("{} {}", kit.name, role.name());
                let peak = sound.iter().flatten().fold(0.0f32, |a, v| a.max((*v as f32 / 32_767.0).abs()));
                assert!((peak - role.level()).abs() < 0.01, "{what}: pico de {peak}");
                let seconds = sound.len() as f32 / RATE as f32;
                assert!((0.04..=1.5).contains(&seconds), "{what}: {seconds} s");
                assert!(sound[0].iter().chain(&sound[sound.len() - 1]).all(|v| v.abs() < 700), "{what} no empieza o acaba en silencio");
            }
        }
    }

    /// Parte de la energía que queda por debajo de `hz`.
    fn below(sound: &[[i16; 2]], hz: f32) -> f32 {
        let mut filter = filter(hz, 0.7);
        let (mut low, mut all) = (0.0, 0.0);
        for s in sound {
            let x = s.map(|v| v as f32);
            low += filter.process(x).0[0].powi(2);
            all += x[0].powi(2);
        }
        low / all
    }

    #[test]
    fn cada_sonido_esta_en_su_zona() {
        for index in 0..KITS {
            let kit = kit(index);
            let part = |role: Role, hz| below(&kit.sounds[role as usize], hz);
            assert!(part(Role::Kick, 250.0) > 0.7, "{}: bombo sin graves, {}", kit.name, part(Role::Kick, 250.0));
            for role in [Role::Closed, Role::Open, Role::Shaker, Role::Ride] {
                assert!(part(role, 2000.0) < 0.15, "{}: {} con graves, {}", kit.name, role.name(), part(role, 2000.0));
            }
            let lengths = [Role::Closed, Role::Open, Role::Ride].map(|r| kit.sounds[r as usize].len());
            assert!(lengths.is_sorted(), "{}: {lengths:?}", kit.name);
        }
    }
}
