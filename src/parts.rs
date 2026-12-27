//! Mandos de las cuatro partes de una canción: volumen, silencio, filtro y envío a efectos.

use crate::{
    dsp::{Frame, Smooth},
    filter::{FilterModel, Sweep},
    stems::PARTS,
};

/// Lo que sale de un plato: la canción entera y, detrás, sus partes. Suena una cosa o la
/// otra, y las dos solo mientras se pasa de una a otra.
pub type Lanes = [Frame; 1 + PARTS];
pub const WHOLE: usize = 0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PartControls {
    pub volume: f32,
    pub muted: bool,
    /// De -1 (solo graves) a 1 (solo agudos).
    pub filter: f32,
    pub filter_on: bool,
    /// Cuánto pasa por las unidades de efectos del plato.
    pub send: f32,
    pub send_on: bool,
}

impl Default for PartControls {
    fn default() -> Self {
        Self { volume: 1.0, muted: false, filter: 0.0, filter_on: false, send: 1.0, send_on: true }
    }
}

struct Part {
    volume: Smooth,
    send: Smooth,
    filter: Sweep,
}

impl Part {
    fn new(rate: f32) -> Self {
        Self { volume: Smooth::new(1.0, rate), send: Smooth::new(1.0, rate), filter: Sweep::new(rate) }
    }

    /// Sus mandos dejan el sonido como está.
    fn neutral(&self) -> bool {
        let filtered = self.filter.on.target > 0.0 && self.filter.amount.target.abs() > 0.01;
        self.volume.target == 1.0 && self.send.target == 1.0 && !filtered
    }

    fn smooths(&mut self) -> [&mut Smooth; 4] {
        [&mut self.volume, &mut self.send, &mut self.filter.on, &mut self.filter.amount]
    }

    fn settled(&self) -> bool {
        [&self.volume, &self.send, &self.filter.on, &self.filter.amount].iter().all(|s| s.settled())
    }
}

pub struct Parts {
    parts: [Part; PARTS],
    /// Muestras seguidas sin que ningún mando cambie nada.
    resting: u32,
    rate: f32,
    /// A los efectos no les llega lo mismo que suena.
    apart: bool,
}

impl Parts {
    pub fn new(rate: f32) -> Self {
        Self { parts: std::array::from_fn(|_| Part::new(rate)), resting: 0, rate, apart: false }
    }

    /// Los mismos mandos, para otra frecuencia de muestreo.
    pub fn at_rate(&self, rate: f32) -> Self {
        let mut other = Self::new(rate);
        for (new, old) in other.parts.iter_mut().zip(&self.parts) {
            new.volume = Smooth::new(old.volume.target, rate);
            new.send = Smooth::new(old.send.target, rate);
            new.filter = old.filter.at_rate(rate);
        }
        other
    }

    pub fn set(&mut self, part: usize, controls: PartControls) {
        let part = &mut self.parts[part];
        part.volume.target = if controls.muted { 0.0 } else { controls.volume };
        part.send.target = if controls.send_on { controls.send } else { 0.0 };
        part.filter.amount.target = controls.filter.clamp(-1.0, 1.0);
        part.filter.on.target = if controls.filter_on { 1.0 } else { 0.0 };
    }

    pub fn choose_filter(&mut self, model: FilterModel) {
        self.parts.iter_mut().for_each(|p| p.filter.choose(model));
    }

    /// Hace falta leer las partes por separado. Con todos los mandos en su sitio se lee la
    /// canción entera, que gasta menos; `split` dice si ahora van sueltas.
    pub fn needed(&self, split: bool) -> bool {
        !self.parts.iter().all(Part::neutral) || (split && (self.resting as f32) < self.rate / 2.0)
    }

    /// Lo que va a los efectos es distinto de lo que suena.
    pub fn apart(&self) -> bool {
        self.apart
    }

    /// Junta las partes en `sound`, y en `sent` lo que va a los efectos. Si las partes no
    /// suenan, los mandos llegan a su sitio de golpe.
    pub fn mix(&mut self, lanes: &[Lanes], sound: &mut [Frame], sent: &mut [Frame], sounding: bool) {
        if !sounding {
            self.parts.iter_mut().flat_map(Part::smooths).for_each(Smooth::snap);
            self.apart = false;
            self.resting = 0;
            sound.iter_mut().zip(lanes).for_each(|(slot, lanes)| *slot = lanes[WHOLE]);
            return;
        }
        let still = self.parts.iter().all(|p| p.neutral() && p.settled());
        self.resting = if still { self.resting.saturating_add(lanes.len() as u32) } else { 0 };
        self.apart = self.parts.iter().any(|p| p.send.target != 1.0 || !p.send.settled());
        for ((lanes, sound), sent) in lanes.iter().zip(sound).zip(sent) {
            let (whole, separate) = lanes.split_first().expect("siempre hay cinco");
            (*sound, *sent) = (*whole, *whole);
            for (part, x) in self.parts.iter_mut().zip(separate) {
                let (volume, send) = (part.volume.next(), part.send.next());
                let y = part.filter.process(*x);
                for c in 0..2 {
                    sound[c] += y[c] * volume;
                    sent[c] += y[c] * volume * send;
                }
            }
        }
    }
}
