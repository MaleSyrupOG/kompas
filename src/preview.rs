//! Escucha previa: una canción que suena en los auriculares sin cargarla en ningún
//! plato. Empieza al momento, mientras el resto se sigue leyendo en otro hilo.

use std::{
    path::PathBuf,
    sync::{
        Arc, OnceLock, Weak,
        atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::*},
    },
    time::Duration,
};

use crate::language::tr;
use crate::{
    dsp::{Frame, Interpolator, Smooth},
    engine::SLICE,
    track::Decoder,
    waveform::{Column, Painter},
};

/// Muestras de cada trozo, y columnas con las que se dibuja.
const CHUNK: usize = 32_768;
pub const COLUMNS: usize = 8;
/// Trozos que caben: algo más de tres horas a 48 kHz.
const MOST: usize = 16_000;
/// Trozos que se leen por delante de lo que suena, unos diez minutos.
const AHEAD: usize = 800;

struct Chunk {
    samples: Box<[[i16; 2]]>,
    columns: [Column; COLUMNS],
}

/// Canción que se va leyendo por trozos. El hilo de audio solo mira los ya terminados.
pub struct Sound {
    chunks: Box<[OnceLock<Chunk>]>,
    rate: AtomicU32,
    /// Muestras que dura: lo que dice el archivo hasta que se lee entero.
    length: AtomicUsize,
    done: AtomicBool,
    /// Trozo por el que va la escucha.
    at: AtomicUsize,
    error: OnceLock<String>,
}

impl Sound {
    /// Empieza a leer un archivo. `wake` avisa cuando ya puede sonar y al terminar.
    pub fn open(path: PathBuf, wake: impl Fn() + Send + 'static) -> Arc<Self> {
        let sound = Arc::new(Self {
            chunks: (0..MOST).map(|_| OnceLock::new()).collect(),
            rate: AtomicU32::new(0),
            length: AtomicUsize::new(0),
            done: AtomicBool::new(false),
            at: AtomicUsize::new(0),
            error: OnceLock::new(),
        });
        let target = Arc::downgrade(&sound);
        std::thread::spawn(move || {
            // Un archivo dañado no debe cerrar la aplicación en mitad de una sesión.
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| read(&path, &target, &wake)))
                .unwrap_or_else(|_| Err(tr("El archivo está dañado").into()));
            if let Some(sound) = target.upgrade() {
                if let Err(error) = result {
                    let _ = sound.error.set(error);
                }
                sound.done.store(true, Release);
            }
            wake();
        });
        sound
    }

    pub fn error(&self) -> Option<&str> {
        self.error.get().map(String::as_str)
    }

    /// Muestras por segundo; 0 si aún no se sabe.
    pub fn sample_rate(&self) -> u32 {
        self.rate.load(Relaxed)
    }

    /// Muestras que dura.
    pub fn len(&self) -> usize {
        self.length.load(Relaxed)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Resumen entre dos puntos de la canción, de 0 a 1. `None` si aún no se ha leído.
    pub fn columns(&self, from: f32, to: f32) -> Option<Column> {
        let column = |v: f32| (v as f64 * self.len() as f64 / CHUNK as f64 * COLUMNS as f64) as usize;
        let (first, last) = (column(from), column(to).max(column(from) + 1));
        (first..last)
            .filter_map(|i| Some(self.chunks.get(i / COLUMNS)?.get()?.columns[i % COLUMNS]))
            .reduce(Column::max)
    }

    /// Copia muestras seguidas. Fuera de la canción hay silencio. `false` si alguna no se ha leído aún.
    fn copy(&self, from: i64, out: &mut [[i16; 2]]) -> bool {
        let done = self.done.load(Acquire);
        let mut filled = 0;
        while filled < out.len() {
            let at = from + filled as i64;
            let rest = &mut out[filled..];
            let Ok(at) = usize::try_from(at) else {
                let count = rest.len().min(-at as usize);
                rest[..count].fill([0; 2]);
                filled += count;
                continue;
            };
            let part = self.chunks.get(at / CHUNK).and_then(OnceLock::get);
            let part = part.and_then(|c| c.samples.get(at % CHUNK..)).filter(|p| !p.is_empty());
            let Some(part) = part else {
                rest.fill([0; 2]);
                return done;
            };
            let count = rest.len().min(part.len());
            rest[..count].copy_from_slice(&part[..count]);
            filled += count;
        }
        true
    }
}

fn read(path: &std::path::Path, target: &Weak<Sound>, wake: &impl Fn()) -> Result<(), String> {
    let mut decoder = Decoder::open(path)?;
    let mut pending: Vec<[i16; 2]> = Vec::with_capacity(CHUNK * 2);
    let mut painter = None;
    let mut index = 0;
    loop {
        let more = decoder.next().map(|frames| pending.extend_from_slice(frames)).is_some();
        // Si ya nadie la escucha, no hace falta seguir.
        let Some(sound) = target.upgrade() else { return Ok(()) };
        if index == 0 && sound.sample_rate() == 0 && !pending.is_empty() {
            sound.length.store(decoder.expected.max(CHUNK), Relaxed);
            sound.rate.store(decoder.sample_rate, Release);
        }
        while pending.len() >= CHUNK || (!more && !pending.is_empty()) {
            let samples: Box<[_]> = pending.drain(..pending.len().min(CHUNK)).collect();
            let painter = painter.get_or_insert_with(|| Painter::new(decoder.sample_rate));
            let mut columns = [Column::default(); COLUMNS];
            for (column, part) in columns.iter_mut().zip(samples.chunks(CHUNK / COLUMNS)) {
                *column = painter.column(part);
            }
            let Some(slot) = sound.chunks.get(index) else {
                sound.length.store(index * CHUNK, Relaxed);
                return Ok(());
            };
            let total = index * CHUNK + samples.len();
            if !more || total > sound.len() {
                sound.length.store(total, Relaxed);
            }
            let _ = slot.set(Chunk { samples, columns });
            index += 1;
            if index == 1 {
                wake();
            }
        }
        if !more {
            return if index == 0 { Err(tr("No se ha podido descodificar el audio").into()) } else { Ok(()) };
        }
        let far = index > sound.at.load(Relaxed) + AHEAD;
        drop(sound);
        if far {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

/// Lo que cabe en un tramo con la canción a más frecuencia y la tarjeta a menos.
const WINDOW: usize = SLICE * 5 + Interpolator::TAPS + 2;

/// Reproductor de la escucha previa, en el hilo de audio. Los cambios se hacen en silencio, tras un
/// fundido breve, para que no den chasquidos.
pub struct Player {
    sound: Option<Arc<Sound>>,
    /// Lo que viene en cuanto se apague lo que suena: otra canción, o nada.
    next: Option<Option<Arc<Sound>>>,
    jump: Option<f64>,
    position: f64,
    playing: bool,
    rate: f64,
    gain: Smooth,
}

impl Player {
    pub fn new(rate: f32) -> Self {
        Self { sound: None, next: None, jump: None, position: 0.0, playing: false, rate: rate as f64, gain: Smooth::new(0.0, rate) }
    }

    pub fn set_rate(&mut self, rate: f32) {
        (self.rate, self.gain) = (rate as f64, Smooth::new(0.0, rate));
    }

    pub fn position(&self) -> f64 {
        self.jump.unwrap_or(self.position)
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    /// Escucha otra canción desde el principio, o ninguna. Devuelve la que esperaba su turno.
    pub fn open(&mut self, sound: Option<Arc<Sound>>) -> Option<Arc<Sound>> {
        (self.playing, self.jump) = (sound.is_some(), Some(0.0));
        self.next.replace(sound).flatten()
    }

    pub fn play(&mut self, on: bool) {
        self.playing = on && self.next.as_ref().unwrap_or(&self.sound).is_some();
    }

    pub fn seek(&mut self, frame: f64) {
        self.jump = Some(frame.max(0.0));
    }

    /// Escribe el siguiente tramo. Devuelve si suena, y la canción que ya no hace falta.
    pub fn render(&mut self, interp: &Interpolator, out: &mut [Frame]) -> (bool, Option<Arc<Sound>>) {
        out.fill([0.0; 2]);
        let mut old = None;
        if self.gain.is_off() {
            if let Some(next) = self.next.take() {
                old = std::mem::replace(&mut self.sound, next);
            }
            if let Some(jump) = self.jump.take() {
                self.position = jump;
            }
        }
        let changing = self.next.is_some() || self.jump.is_some();
        self.gain.target = if self.playing && !changing { 1.0 } else { 0.0 };
        let Some(sound) = self.sound.as_ref().filter(|_| !self.gain.is_off()) else { return (false, old) };
        let rate = sound.sample_rate();
        sound.at.store(self.position as usize / CHUNK, Relaxed);
        if rate == 0 {
            // Aún no ha llegado nada. Si es porque no se puede leer, no se espera más.
            self.playing &= !sound.done.load(Acquire);
            return (false, old);
        }
        let step = (rate as f64 / self.rate).min(5.0);
        let first = self.position.floor() as i64 - Interpolator::TAPS as i64 / 2;
        let count = ((out.len() as f64 * step).ceil() as usize + Interpolator::TAPS + 2).min(WINDOW);
        let mut window = [[0i16; 2]; WINDOW];
        if !sound.copy(first, &mut window[..count]) {
            // Se espera, sin avanzar, a que llegue ese trozo.
            self.gain.target = 0.0;
            self.gain.snap();
            return (false, old);
        }
        let start = self.position - first as f64;
        for (i, slot) in out.iter_mut().enumerate() {
            let gain = self.gain.next();
            *slot = interp.read(&window[..count], start + i as f64 * step).map(|v| v * gain);
        }
        self.position += step * out.len() as f64;
        if self.position >= sound.len() as f64 && sound.done.load(Acquire) {
            (self.playing, self.position) = (false, 0.0);
            self.gain.target = 0.0;
            self.gain.snap();
        }
        (true, old)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn sample(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos").join(name)
    }

    fn wait(sound: &Sound) {
        while !sound.done.load(Acquire) {
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn lee_lo_mismo_que_un_plato() {
        for item in std::fs::read_dir(sample("")).unwrap().flatten() {
            let Ok(track) = crate::track::Track::load(&item.path()) else { continue };
            let sound = Sound::open(item.path(), || {});
            wait(&sound);
            assert_eq!((sound.len(), sound.sample_rate()), (track.samples.len(), track.sample_rate));
            let mut all = vec![[0; 2]; sound.len() + 20];
            assert!(sound.copy(-10, &mut all));
            assert!(all[10..sound.len() + 10] == track.samples[..], "{:?}", item.path());
            assert!(all[..10].iter().chain(&all[sound.len() + 10..]).all(|s| *s == [0; 2]));
            assert!(sound.columns(0.0, 1.0).unwrap().peak > 0);
        }
    }

    #[test]
    fn un_archivo_roto_da_un_error_y_no_suena() {
        let sound = Sound::open(sample("no existe.mp3"), || {});
        wait(&sound);
        assert!(sound.error().is_some());
        let mut player = Player::new(48_000.0);
        player.open(Some(sound));
        let mut out = [[0.0; 2]; SLICE];
        for _ in 0..10 {
            assert!(!player.render(&Interpolator::new(), &mut out).0);
        }
        assert!(!player.playing());
    }
}
