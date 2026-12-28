//! Graba la mezcla en archivos WAV de 24 bits. El motor deja las muestras en una cola
//! y un hilo aparte las escribe, así que el disco nunca frena el sonido.

use std::{
    fs::File,
    io::{self, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::Duration,
};

use rtrb::{Consumer, RingBuffer};

use crate::language::tr;
use crate::{dsp::Frame, engine::Tape};

/// Segundos que puede estar parado el disco sin que se pierda nada.
const SLACK: usize = 10;
const FRAME_BYTES: u64 = 6;
/// Un WAV no puede pasar de 4 GB, unas cuatro horas. Al llegar aquí sigue en otro archivo.
const LARGEST: u64 = 4_000_000_000;

/// Lo que ha quedado grabado.
#[derive(Debug)]
pub struct Recording {
    pub files: Vec<PathBuf>,
    /// Muestras perdidas porque el disco no daba abasto.
    pub lost: u64,
}

pub struct Recorder {
    rate: u32,
    stop: Arc<AtomicBool>,
    written: Arc<AtomicU64>,
    lost: Arc<AtomicU64>,
    thread: Option<JoinHandle<io::Result<Vec<PathBuf>>>>,
}

impl Recorder {
    /// Crea el archivo y devuelve la cinta que hay que dar al motor.
    pub fn start(folder: &Path, rate: u32) -> io::Result<(Self, Tape)> {
        Self::start_with(folder, rate, LARGEST)
    }

    fn start_with(folder: &Path, rate: u32, largest: u64) -> io::Result<(Self, Tape)> {
        std::fs::create_dir_all(folder)?;
        let file = Wav::create(folder, rate)?;
        let (frames, queue) = RingBuffer::new(rate as usize * SLACK);
        let (stop, written, lost) = (Arc::<AtomicBool>::default(), Arc::<AtomicU64>::default(), Arc::default());
        let writer = Writer { queue, stop: stop.clone(), written: written.clone(), folder: folder.into(), rate, largest };
        let thread = std::thread::Builder::new().name("grabadora".into()).spawn(move || writer.run(file))?;
        let recorder = Self { rate, stop, written, lost: Arc::clone(&lost), thread: Some(thread) };
        Ok((recorder, Tape { frames, lost }))
    }

    pub fn seconds(&self) -> f64 {
        self.written.load(Relaxed) as f64 / self.rate as f64
    }

    /// La escritura ha fallado, por ejemplo porque el disco está lleno.
    pub fn failed(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }

    /// Escribe lo que falte y cierra el archivo.
    pub fn finish(mut self) -> io::Result<Recording> {
        let files = self.close().unwrap_or_else(|| Ok(Vec::new()))?;
        Ok(Recording { files, lost: self.lost.load(Relaxed) })
    }

    fn close(&mut self) -> Option<io::Result<Vec<PathBuf>>> {
        let thread = self.thread.take()?;
        self.stop.store(true, Relaxed);
        thread.thread().unpark();
        Some(thread.join().unwrap_or_else(|_| Err(io::Error::other(tr("la grabadora se ha detenido")))))
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.close();
    }
}

struct Writer {
    queue: Consumer<Frame>,
    stop: Arc<AtomicBool>,
    written: Arc<AtomicU64>,
    folder: PathBuf,
    rate: u32,
    largest: u64,
}

impl Writer {
    fn run(mut self, mut file: Wav) -> io::Result<Vec<PathBuf>> {
        let mut files = vec![file.path.clone()];
        let mut bytes = Vec::new();
        loop {
            // Se mira antes de vaciar la cola: lo que llegó antes de parar se escribe.
            let last = self.stop.load(Relaxed);
            loop {
                let room = (self.largest - file.size) / FRAME_BYTES;
                let count = self.queue.slots().min(self.rate as usize).min(room as usize);
                if let Ok(chunk) = self.queue.read_chunk(count) {
                    bytes.clear();
                    for v in chunk.into_iter().flatten() {
                        let v = (v.clamp(-1.0, 1.0) as f64 * 8_388_607.0).round() as i32;
                        bytes.extend_from_slice(&v.to_le_bytes()[..3]);
                    }
                    file.write(&bytes)?;
                    self.written.fetch_add(count as u64, Relaxed);
                }
                if self.queue.is_empty() {
                    break;
                }
                if file.size + FRAME_BYTES > self.largest {
                    file.close()?;
                    file = Wav::create(&self.folder, self.rate)?;
                    files.push(file.path.clone());
                }
            }
            if last {
                file.close()?;
                return Ok(files);
            }
            std::thread::park_timeout(Duration::from_millis(100));
        }
    }
}

struct Wav {
    path: PathBuf,
    file: File,
    rate: u32,
    /// Bytes de sonido escritos, y cuántos había la última vez que se anotó.
    size: u64,
    noted: u64,
}

impl Wav {
    /// Un archivo nuevo con la fecha y la hora. Nunca pisa uno que ya exista.
    fn create(folder: &Path, rate: u32) -> io::Result<Self> {
        let name = chrono::Local::now().format("Kompas %Y-%m-%d %H.%M").to_string();
        for copy in 1.. {
            let path = folder.join(if copy == 1 { format!("{name}.wav") } else { format!("{name} ({copy}).wav") });
            match File::create_new(&path) {
                Ok(file) => {
                    let mut wav = Self { path, file, rate, size: 0, noted: 0 };
                    wav.note()?;
                    return Ok(wav);
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::ErrorKind::AlreadyExists.into())
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)?;
        self.size += bytes.len() as u64;
        // Se anota el tamaño a menudo: si se va la luz, el archivo se puede abrir igual.
        if self.size - self.noted > self.rate as u64 * FRAME_BYTES * 2 {
            self.note()?;
        }
        Ok(())
    }

    /// Escribe la cabecera con el tamaño actual.
    fn note(&mut self) -> io::Result<()> {
        let size = self.size as u32;
        let mut header = Vec::with_capacity(44);
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&(size + 36).to_le_bytes());
        header.extend_from_slice(b"WAVEfmt ");
        header.extend_from_slice(&16u32.to_le_bytes());
        // PCM en estéreo.
        header.extend_from_slice(&1u16.to_le_bytes());
        header.extend_from_slice(&2u16.to_le_bytes());
        header.extend_from_slice(&self.rate.to_le_bytes());
        header.extend_from_slice(&(self.rate * FRAME_BYTES as u32).to_le_bytes());
        header.extend_from_slice(&(FRAME_BYTES as u16).to_le_bytes());
        header.extend_from_slice(&24u16.to_le_bytes());
        header.extend_from_slice(b"data");
        header.extend_from_slice(&size.to_le_bytes());
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header)?;
        self.file.seek(SeekFrom::End(0))?;
        self.noted = self.size;
        Ok(())
    }

    fn close(&mut self) -> io::Result<()> {
        self.note()?;
        self.file.sync_all()
    }
}

/// Carpeta de grabaciones si no se elige otra: `Kompas`, dentro de la de música.
pub fn default_folder() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    home.map(PathBuf::from).unwrap_or_default().join("Music").join("Kompas")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Track;

    #[test]
    fn graba_todo_lo_que_llega_y_sigue_en_otro_archivo_al_llenarse() {
        let folder = std::env::temp_dir().join(format!("kompas-grabadora-{}", std::process::id()));
        // Caben 1000 muestras por archivo.
        let (recorder, mut tape) = Recorder::start_with(&folder, 48_000, 6005).unwrap();
        let sound: Vec<Frame> = (0..2500).map(|i| [i as f32 / 5000.0, -(i as f32) / 5000.0]).collect();
        for part in sound.chunks(700) {
            part.iter().for_each(|x| tape.frames.push(*x).unwrap());
            std::thread::sleep(Duration::from_millis(120));
        }
        assert!(!recorder.failed());
        assert!(recorder.seconds() > 0.04);
        let Recording { files, lost } = recorder.finish().unwrap();
        assert_eq!((files.len(), lost), (3, 0));
        let heard: Vec<_> = files.iter().flat_map(|f| Track::load(f).unwrap().samples.clone()).collect();
        assert_eq!(heard.len(), sound.len());
        for (a, b) in heard.iter().zip(&sound) {
            assert!((0..2).all(|c| (a[c] as f32 / 32768.0 - b[c]).abs() < 1e-4), "{a:?} {b:?}");
        }
        std::fs::remove_dir_all(folder).unwrap();
    }
}
