//! MIDI Clock: el tempo de la mezcla convertido en pulsos para otros aparatos, y al revés.
//! Aquí solo están las cuentas. Los puertos y los hilos van en `midi.rs`.

use std::{
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::Instant,
};

use crate::engine::AtomicF64;

/// Pulsos por golpe, según la norma MIDI.
pub const PULSES: f64 = 24.0;
/// Segundos sin pulsos a partir de los que se da la señal por perdida.
pub const LOST: f64 = 0.5;

const PULSE: u8 = 0xF8;
const START: u8 = 0xFA;
const CONTINUE: u8 = 0xFB;
const STOP: u8 = 0xFC;
const PLACE: u8 = 0xF2;

/// Segundos desde que se abrió el programa. Es la hora común del motor y de MIDI.
pub fn now() -> f64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

/// Por qué golpe va algo a una hora, y a cuántos golpes por segundo.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Moment {
    pub beat: f64,
    pub at: f64,
    pub pace: f64,
}

impl Moment {
    pub fn beat_at(&self, time: f64) -> f64 {
        self.beat + (time - self.at) * self.pace
    }
}

/// Un [`Moment`] que un hilo escribe y otros leen sin esperarse.
#[derive(Default)]
pub struct Timeline {
    /// Impar mientras se escribe.
    turn: AtomicU64,
    beat: AtomicF64,
    at: AtomicF64,
    pace: AtomicF64,
}

impl Timeline {
    /// Solo puede escribir un hilo.
    pub fn write(&self, moment: Moment) {
        let turn = self.turn.load(Ordering::Relaxed);
        self.turn.store(turn + 1, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        self.beat.set(moment.beat);
        self.at.set(moment.at);
        self.pace.set(moment.pace);
        self.turn.store(turn + 2, Ordering::Release);
    }

    /// `None` si lo han pillado a medias, o si aún no se ha escrito nada.
    pub fn read(&self) -> Option<Moment> {
        let turn = self.turn.load(Ordering::Acquire);
        let moment = Moment { beat: self.beat.get(), at: self.at.get(), pace: self.pace.get() };
        std::sync::atomic::fence(Ordering::Acquire);
        (turn > 0 && turn.is_multiple_of(2) && self.turn.load(Ordering::Relaxed) == turn).then_some(moment)
    }
}

/// Lo que hacen los aparatos que reciben el reloj.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Stopped,
    /// Arrancan en el próximo compás.
    Waiting,
    Running,
}

/// Decide cuándo toca cada pulso.
pub struct Ticker {
    /// Hora del siguiente pulso, y qué número hace. El 0 cae en el golpe 0.
    next: f64,
    count: i64,
    pub transport: Transport,
}

impl Ticker {
    pub fn new(song: Moment, now: f64) -> Self {
        let count = (song.beat_at(now) * PULSES).ceil();
        let next = now + (count / PULSES - song.beat_at(now)) / song.pace.max(0.1);
        Self { next, count: count as i64, transport: Transport::Stopped }
    }

    pub fn next(&self) -> f64 {
        self.next
    }

    /// Arranca los aparatos en el próximo compás. Si ya estaban en marcha, los recoloca.
    pub fn start(&mut self, mut send: impl FnMut(u8)) {
        if self.transport == Transport::Running {
            send(STOP);
        }
        self.transport = Transport::Waiting;
    }

    pub fn stop(&mut self, mut send: impl FnMut(u8)) {
        if self.transport == Transport::Running {
            send(STOP);
        }
        self.transport = Transport::Stopped;
    }

    /// Manda el pulso que toca y calcula el siguiente.
    pub fn pulse(&mut self, song: Moment, mut send: impl FnMut(u8)) {
        send(PULSE);
        let length = 1.0 / (PULSES * song.pace.clamp(0.5, 5.0));
        self.count += 1;
        let next = self.next + length;
        // Si la mezcla cambia de maestro, los golpes pueden dar un salto. Los pulsos se
        // acercan poco a poco: ningún aparato aguanta que falten o sobren de golpe.
        let error = song.beat_at(next) - self.count as f64 / PULSES;
        let near = error - error.round();
        // Casi en su sitio, lo que queda suele ser temblor de la medida.
        let gain = if near.abs() * PULSES < 0.3 { 0.05 } else { 0.15 };
        self.next = next - (near * PULSES * gain).clamp(-0.3, 0.3) * length;
        // Los golpes enteros no se notan en los pulsos, pero sí en dónde empieza el compás.
        self.count += error.round() as i64 * PULSES as i64;
        let bar = self.count.rem_euclid(PULSES as i64 * 4) == 0;
        if self.transport == Transport::Waiting && bar && near.abs() < 0.02 {
            // El siguiente pulso es el primero del compás.
            send(START);
            self.transport = Transport::Running;
        }
    }
}

/// Pulsos que se recuerdan: cuatro golpes.
const MEMORY: usize = 96;

/// Saca el tempo y el golpe de los pulsos que llegan.
pub struct Follower {
    times: [f64; MEMORY],
    /// Pulsos seguidos que hay en `times`, y dónde va el siguiente.
    known: usize,
    place: usize,
    /// Número del último pulso. El 0 cae en el golpe 0.
    count: i64,
}

impl Default for Follower {
    fn default() -> Self {
        Self { times: [0.0; MEMORY], known: 0, place: 0, count: -1 }
    }
}

impl Follower {
    fn time(&self, ago: usize) -> f64 {
        self.times[(self.place + MEMORY - 1 - ago) % MEMORY]
    }

    /// Un mensaje MIDI que llega a esa hora. Devuelve por dónde va el otro, si ya se sabe.
    pub fn receive(&mut self, message: &[u8], at: f64) -> Option<Moment> {
        match *message {
            [START, ..] => self.count = -1,
            [PLACE, low, high, ..] => {
                // La posición viene en semicorcheas, de seis pulsos.
                self.count = (low as i64 | (high as i64) << 7) * 6 - 1;
            }
            [PULSE, ..] => return self.pulse(at),
            [CONTINUE | STOP, ..] => {}
            _ => {}
        }
        None
    }

    fn pulse(&mut self, at: f64) -> Option<Moment> {
        self.count += 1;
        if self.known > 0 && !(0.0..LOST).contains(&(at - self.time(0))) {
            self.known = 0;
        }
        // Un hueco largo es que el otro ha parado: lo anterior no sirve para medir.
        if self.known >= 7 && at - self.time(0) > 2.5 * self.line(7).0 {
            self.known = 0;
        }
        self.times[self.place] = at;
        self.place = (self.place + 1) % MEMORY;
        self.known = (self.known + 1).min(MEMORY);
        // Si el tempo ha cambiado, los pulsos viejos ya no valen.
        if self.known > 24 {
            let (length, last) = self.line(self.known);
            let (recent, _) = self.line(8);
            if (last - at).abs() > 0.25 * length || (recent / length - 1.0).abs() > 0.08 {
                self.known = 8;
            }
        }
        if self.known < 7 {
            return None;
        }
        let (length, last) = self.line(self.known);
        let pace = 1.0 / (PULSES * length);
        (0.5..=5.0).contains(&pace).then_some(Moment { beat: self.count as f64 / PULSES, at: last, pace })
    }

    /// Recta que mejor pasa por los últimos `n` pulsos: lo que dura cada uno, y a qué hora
    /// debió de caer el último. Así el temblor de cada mensaje casi no cuenta.
    fn line(&self, n: usize) -> (f64, f64) {
        let origin = self.time(0);
        let (mut sum, mut slope) = (0.0, 0.0);
        let middle = (n - 1) as f64 / 2.0;
        let mut spread = 0.0;
        for ago in 0..n {
            let (x, y) = (middle - ago as f64, self.time(ago) - origin);
            sum += y;
            slope += x * y;
            spread += x * x;
        }
        let length = slope / spread;
        (length, origin + sum / n as f64 + middle * length)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manda pulsos hasta `until` y devuelve cada mensaje con su hora.
    fn run(ticker: &mut Ticker, until: f64, song: impl Fn(f64) -> Moment) -> Vec<(f64, u8)> {
        let mut sent = Vec::new();
        while ticker.next() < until {
            let at = ticker.next();
            ticker.pulse(song(at), |byte| sent.push((at, byte)));
        }
        sent
    }

    fn pulses(sent: &[(f64, u8)]) -> Vec<f64> {
        sent.iter().filter(|(_, b)| *b == PULSE).map(|(at, _)| *at).collect()
    }

    #[test]
    fn hay_24_pulsos_por_golpe_y_arranca_en_el_compas() {
        let song = Moment { beat: 1.3, at: 10.0, pace: 2.0 };
        let mut ticker = Ticker::new(song, 10.0);
        ticker.start(|_| panic!("aún no había nada en marcha"));
        let sent = run(&mut ticker, 15.0, |_| song);
        for (i, at) in pulses(&sent).iter().enumerate() {
            let beat = song.beat_at(*at) * PULSES;
            assert!((beat - beat.round()).abs() < 1e-6, "pulso {i}: {beat}");
        }
        assert_eq!(pulses(&sent).len(), 240);
        let start = sent.iter().position(|(_, b)| *b == START).unwrap();
        assert_eq!(sent.iter().filter(|(_, b)| *b == START).count(), 1);
        assert!((song.beat_at(sent[start + 1].0) - 4.0).abs() < 1e-6);

        // Recolocarlos: paran, y vuelven a arrancar en otro compás.
        let mut again = Vec::new();
        ticker.start(|byte| again.push(byte));
        assert_eq!((again, ticker.transport), (vec![STOP], Transport::Waiting));
        let sent = run(&mut ticker, 18.0, |_| song);
        let start = sent.iter().position(|(_, b)| *b == START).unwrap();
        assert!((song.beat_at(sent[start + 1].0) / 4.0).fract() < 1e-6);
    }

    #[test]
    fn un_salto_de_la_mezcla_no_quita_ni_anade_pulsos_de_golpe() {
        let song = |at: f64| Moment { beat: if at < 4.0 { 0.0 } else { 0.45 }, at: 0.0, pace: 2.0 };
        let mut ticker = Ticker::new(song(0.0), 0.0);
        let times = pulses(&run(&mut ticker, 12.0, song));
        let length = 1.0 / 48.0;
        for pair in times.windows(2) {
            let gap = (pair[1] - pair[0]) / length;
            assert!((0.69..1.31).contains(&gap), "{gap}");
        }
        let last = song(11.0).beat_at(*times.last().unwrap()) * PULSES;
        assert!((last - last.round()).abs() < 0.01, "{last}");
    }

    #[test]
    fn el_temblor_de_las_medidas_apenas_llega_a_los_pulsos() {
        // Cada lectura de la mezcla puede bailar dos milisegundos.
        let song = |at: f64| Moment { beat: 0.0, at: ((at * 7919.0).sin()) * 0.002, pace: 2.1 };
        let mut ticker = Ticker::new(song(0.0), 0.0);
        let times = pulses(&run(&mut ticker, 20.0, song));
        let length = 1.0 / (PULSES * 2.1);
        let worst = times[200..].windows(2).map(|p| (p[1] - p[0] - length).abs()).fold(0.0, f64::max);
        assert!(worst < 0.0005, "{worst}");
    }

    #[test]
    fn se_sigue_el_tempo_y_el_golpe_de_otro_aparato() {
        let mut follower = Follower::default();
        let mut last = None;
        let jitter = |i: usize| ((i * 7919) as f64).sin() * 0.001;
        let mut play = |follower: &mut Follower, from: f64, bpm: f64, count: usize| {
            for i in 0..count {
                last = follower.receive(&[PULSE], from + i as f64 * 60.0 / bpm / PULSES + jitter(i));
            }
            last
        };
        // Los pulsos llegan siempre; el golpe 0 lo marca el arranque.
        play(&mut follower, 0.0, 128.0, 31);
        follower.receive(&[START], 0.99);
        let heard = play(&mut follower, 1.0, 128.0, 240).unwrap();
        assert!((heard.pace * 60.0 - 128.0).abs() < 0.1, "{heard:?}");
        assert!((heard.beat_at(1.0)).abs() < 0.003, "{heard:?}");

        // Un tempo nuevo se reconoce en menos de dos golpes.
        let heard = play(&mut follower, 6.0, 90.0, 40).unwrap();
        assert!((heard.pace * 60.0 - 90.0).abs() < 1.0, "{heard:?}");

        // Tras un corte, vuelve a empezar.
        assert_eq!(follower.receive(&[PULSE], 60.0), None);
        follower.receive(&[PLACE, 4, 0], 60.0);
        let heard = play(&mut follower, 61.0, 120.0, 25).unwrap();
        assert!((heard.beat - 2.0).abs() < 1e-9, "{heard:?}");
    }

    #[test]
    fn lo_que_se_escribe_se_lee_entero() {
        let line = Timeline::default();
        assert_eq!(line.read(), None);
        std::thread::scope(|scope| {
            scope.spawn(|| (1..200_000).for_each(|i| line.write(Moment { beat: i as f64, at: i as f64, pace: i as f64 })));
            for _ in 0..200_000 {
                if let Some(m) = line.read() {
                    assert!(m.beat == m.at && m.at == m.pace, "{m:?}");
                }
            }
        });
    }
}
