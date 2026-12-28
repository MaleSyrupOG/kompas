//! Puertos MIDI: a quién se le manda el reloj de la mezcla y de quién se recibe.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::Duration,
};

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput};

use crate::language::tr;
use crate::{
    clock::{self, Follower, Ticker, Transport},
    engine::{AtomicF32, Shared},
};

const NAME: &str = "Kompas";
/// Lo más que duerme el hilo del reloj, para enterarse de los cambios.
const NAP: Duration = Duration::from_millis(15);

/// Nombres de los puertos por los que se puede mandar.
pub fn outputs() -> Vec<String> {
    let Ok(midi) = MidiOutput::new(NAME) else { return Vec::new() };
    midi.ports().iter().filter_map(|p| midi.port_name(p).ok()).collect()
}

/// Nombres de los puertos por los que se puede recibir.
pub fn inputs() -> Vec<String> {
    let Ok(midi) = MidiInput::new(NAME) else { return Vec::new() };
    midi.ports().iter().filter_map(|p| midi.port_name(p).ok()).collect()
}

/// Lo que la interfaz le pide al hilo del reloj, y lo que él cuenta.
#[derive(Default)]
struct Desk {
    stop: AtomicBool,
    /// Lo último que se ha pedido, y cuándo cambia.
    wanted: Mutex<Option<bool>>,
    /// Segundos que se retrasa, o se adelanta si es negativo.
    delay: AtomicF32,
    transport: AtomicU8,
    failed: AtomicBool,
}

/// Manda el reloj a un puerto mientras exista.
pub struct ClockOut {
    desk: Arc<Desk>,
    thread: Option<JoinHandle<()>>,
}

impl ClockOut {
    pub fn open(port: &str, shared: Arc<Shared>) -> Result<Self, String> {
        let midi = MidiOutput::new(NAME).map_err(|_| tr("Este PC no tiene puertos MIDI"))?;
        let found = midi.ports().into_iter().find(|p| midi.port_name(p).is_ok_and(|n| n == port));
        let found = found.ok_or(tr("El puerto MIDI no está conectado"))?;
        let mut out = midi.connect(&found, NAME).map_err(|_| tr("El puerto MIDI está ocupado por otro programa"))?;
        Ok(Self::run(shared, move |byte| out.send(&[byte]).is_ok()))
    }

    /// El hilo que lleva la cuenta. `send` devuelve si ha podido mandarlo.
    fn run(shared: Arc<Shared>, mut send: impl FnMut(u8) -> bool + Send + 'static) -> Self {
        let desk = Arc::new(Desk::default());
        let own = desk.clone();
        let thread = std::thread::spawn(move || {
            let mut song = Default::default();
            let mut ticker: Option<Ticker> = None;
            let mut put = |byte: u8| {
                if !send(byte) {
                    own.failed.store(true, Relaxed);
                }
            };
            while !own.stop.load(Relaxed) && !own.failed.load(Relaxed) {
                if let Some(moment) = shared.song.read() {
                    song = moment;
                    song.at += own.delay.get() as f64;
                } else if ticker.is_none() {
                    std::thread::sleep(NAP);
                    continue;
                }
                let now = clock::now();
                // Si el PC ha estado suspendido, no se mandan de golpe los pulsos perdidos.
                if ticker.as_ref().is_some_and(|t| now - t.next() > clock::LOST) {
                    ticker = None;
                }
                let ticker = ticker.get_or_insert_with(|| Ticker::new(song, now));
                match own.wanted.lock().ok().and_then(|mut w| w.take()) {
                    Some(true) => ticker.start(&mut put),
                    Some(false) => ticker.stop(&mut put),
                    None => {}
                }
                if ticker.next() <= now {
                    ticker.pulse(song, &mut put);
                }
                own.transport.store(ticker.transport as u8, Relaxed);
                let wait = Duration::from_secs_f64((ticker.next() - clock::now()).max(0.0));
                std::thread::sleep(wait.min(NAP));
            }
            // Al cerrar, los aparatos no se quedan sonando.
            if let Some(ticker) = &mut ticker {
                ticker.stop(&mut put);
            }
        });
        Self { desk, thread: Some(thread) }
    }

    /// Arranca los aparatos en el próximo compás, o los recoloca si ya iban.
    pub fn start(&self) {
        self.want(true);
    }

    pub fn stop(&self) {
        self.want(false);
    }

    fn want(&self, on: bool) {
        if let Ok(mut wanted) = self.desk.wanted.lock() {
            *wanted = Some(on);
        }
    }

    pub fn set_delay(&self, milliseconds: i32) {
        self.desk.delay.set(milliseconds as f32 / 1000.0);
    }

    pub fn transport(&self) -> Transport {
        let all = [Transport::Stopped, Transport::Waiting, Transport::Running];
        all.into_iter().find(|t| *t as u8 == self.desk.transport.load(Relaxed)).unwrap_or_default()
    }

    /// El puerto ha dejado de responder.
    pub fn failed(&self) -> bool {
        self.desk.failed.load(Relaxed)
    }
}

impl Drop for ClockOut {
    fn drop(&mut self) {
        self.desk.stop.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Recibe el reloj de un puerto mientras exista.
pub struct ClockIn {
    _connection: MidiInputConnection<()>,
}

impl ClockIn {
    pub fn open(port: &str, shared: Arc<Shared>) -> Result<Self, String> {
        let mut midi = MidiInput::new(NAME).map_err(|_| tr("Este PC no tiene puertos MIDI"))?;
        // Lo que interesa es justo lo que otros programas suelen descartar.
        midi.ignore(Ignore::SysexAndActiveSense);
        let found = midi.ports().into_iter().find(|p| midi.port_name(p).is_ok_and(|n| n == port));
        let found = found.ok_or(tr("El puerto MIDI no está conectado"))?;
        let mut follower = Follower::default();
        let receive = move |_, message: &[u8], _: &mut ()| {
            if let Some(moment) = follower.receive(message, clock::now()) {
                shared.outside.write(moment);
            }
        };
        let connection = midi.connect(&found, NAME, receive, ());
        Ok(Self { _connection: connection.map_err(|_| tr("El puerto MIDI está ocupado por otro programa"))? })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::Moment;

    #[test]
    fn el_hilo_manda_los_pulsos_a_su_hora() {
        let shared = Arc::new(Shared::default());
        shared.song.write(Moment { beat: 3.4, at: clock::now(), pace: 2.0 });
        let sent = Arc::new(Mutex::new(Vec::new()));
        let log = sent.clone();
        let out = ClockOut::run(shared, move |byte| {
            log.lock().unwrap().push((clock::now(), byte));
            true
        });
        out.start();
        std::thread::sleep(Duration::from_millis(1100));
        assert_eq!(out.transport(), Transport::Running);
        drop(out);
        let sent = sent.lock().unwrap();
        let bytes: Vec<u8> = sent.iter().map(|(_, b)| *b).filter(|b| *b != 0xF8).collect();
        assert_eq!(bytes, [0xFA, 0xFC]);
        // Un ordenador cargado puede retrasar alguno, pero no quitarlo.
        let count = sent.iter().filter(|(_, b)| *b == 0xF8).count();
        assert!((48..=56).contains(&count), "{count}");
    }

    #[test]
    fn si_el_puerto_deja_de_responder_se_nota() {
        let shared = Arc::new(Shared::default());
        shared.song.write(Moment { beat: 0.0, at: clock::now(), pace: 2.0 });
        let out = ClockOut::run(shared, |_| false);
        std::thread::sleep(Duration::from_millis(200));
        assert!(out.failed());
    }
}
