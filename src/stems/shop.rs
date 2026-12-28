//! Taller de stems: separa canciones en segundo plano, de una en una, y guarda el
//! resultado para no repetirlo.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    thread,
};

use super::{KEPT, Stems, file, flac, math::Team, net::Net, separate::separate};
use crate::language::tr;
use crate::{
    notes,
    track::{Decoder, Track},
};

/// Los stems de una canción más larga no caben con holgura en la memoria.
const LONGEST: f64 = 20.0 * 60.0;
const FILES: [&str; KEPT.len()] = ["bateria.flac", "bajo.flac", "voz.flac"];

/// Pesos de SCNet. Ver `modelo/LEEME.md`.
static MODEL: &[u8] = include_bytes!("../../modelo/scnet.bin");

/// Canción que espera su turno o se está separando.
struct Job {
    path: PathBuf,
    /// Si ya está en un plato, no hace falta volver a leerla.
    track: Option<Arc<Track>>,
    cancel: AtomicBool,
    /// De 0 a 1000.
    progress: AtomicU32,
}

pub enum News {
    /// Stems listos para la pista de un plato.
    Ready { track: Arc<Track>, stems: Arc<Stems> },
    /// Ha terminado con un archivo. Con texto, algo que contar.
    Done { path: PathBuf, problem: Option<String> },
}

pub struct Shop {
    folder: Option<PathBuf>,
    jobs: Vec<Arc<Job>>,
    worker: Option<Sender<Arc<Job>>>,
    sender: Sender<News>,
    receiver: Receiver<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

/// Carpeta de los stems. No va con los ajustes porque ocupa mucho y se puede rehacer.
pub fn folder() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CACHE_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".cache")))
    };
    Some(base?.join("kompas").join("stems"))
}

/// Lee los stems guardados de una pista. `None` si no hay o no le corresponden.
fn read(folder: &Path, track: &Track) -> Option<Stems> {
    let one = |name: &str| -> Option<Vec<[i16; 2]>> {
        let mut decoder = Decoder::open(&folder.join(name)).ok()?;
        let mut samples = Vec::with_capacity(track.samples.len());
        while let Some(frames) = decoder.next() {
            samples.extend_from_slice(frames);
            if samples.len() > track.samples.len() {
                return None;
            }
        }
        (decoder.sample_rate == track.sample_rate && samples.len() == track.samples.len()).then_some(samples)
    };
    let parts = thread::scope(|scope| FILES.map(|name| scope.spawn(move || one(name))).map(|t| t.join().ok().flatten()));
    let [Some(drums), Some(bass), Some(voice)] = parts else { return None };
    Some(Stems::new(track, [drums, bass, voice]))
}

/// Los guarda en una carpeta aparte y le pone su nombre al final: o están enteros o no están.
fn write(folder: &Path, stems: &Stems, sample_rate: u32) -> std::io::Result<()> {
    let draft = folder.with_extension("a-medias");
    let _ = std::fs::remove_dir_all(&draft);
    std::fs::create_dir_all(&draft)?;
    let written = FILES.iter().zip(&stems.kept).try_for_each(|(name, samples)| {
        std::fs::write(draft.join(name), flac::encode(samples, sample_rate))
    });
    if let Err(error) = written {
        let _ = std::fs::remove_dir_all(&draft);
        return Err(error);
    }
    let _ = std::fs::remove_dir_all(folder);
    std::fs::rename(&draft, folder)
}

/// Hace un encargo completo. El error es para la persona.
fn work(job: &Job, net: &mut Option<Net>, folder: Option<&Path>, tell: &dyn Fn(News)) -> Result<(), String> {
    let track = match &job.track {
        Some(track) => track.clone(),
        None => Track::load(&job.path)?,
    };
    if let Some(stems) = file::read(&job.path, &track) {
        tell(News::Ready { track, stems: Arc::new(stems) });
        return Ok(());
    }
    if track.seconds() > LONGEST {
        return Err(tr("Dura más de 20 minutos, demasiado para separarla").into());
    }
    let place = folder.zip(notes::key(&job.path)).map(|(folder, key)| folder.join(key));
    if let Some(stems) = place.as_ref().and_then(|place| read(place, &track)) {
        tell(News::Ready { track, stems: Arc::new(stems) });
        return Ok(());
    }
    if net.is_none() {
        *net = Some(Net::load(MODEL)?);
    }
    let net = net.as_ref().expect("recién cargada");
    let team = Team::new(&job.cancel);
    let progress = |done: f32| job.progress.store((done * 1000.0) as u32, Relaxed);
    let Some(parts) = separate(net, &track, &team, progress) else { return Ok(()) };
    let stems = Arc::new(Stems::new(&track, parts));
    tell(News::Ready { track: track.clone(), stems: stems.clone() });
    let saved = place.ok_or(tr("no se puede leer el archivo").to_string());
    let saved = saved.and_then(|place| write(&place, &stems, track.sample_rate).map_err(|e| e.to_string()));
    saved.map_err(|e| trf!("Los stems suenan, pero no se han podido guardar: {}", e))
}

impl Shop {
    /// `wake` avisa a la interfaz de que hay novedades.
    pub fn new(folder: Option<PathBuf>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = channel();
        Self { folder, jobs: Vec::new(), worker: None, sender, receiver, wake: Arc::new(wake) }
    }

    fn teller(&self) -> impl Fn(News) + Send + 'static {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        move |news| {
            let _ = sender.send(news);
            wake();
        }
    }

    /// Pone una canción a la cola.
    pub fn separate(&mut self, path: PathBuf, track: Option<Arc<Track>>) {
        if self.progress(&path).is_some() {
            return;
        }
        let job = Arc::new(Job { path, track, cancel: AtomicBool::new(false), progress: AtomicU32::new(0) });
        self.jobs.push(job.clone());
        let worker = self.worker.take().unwrap_or_else(|| self.hire());
        let _ = worker.send(job);
        self.worker = Some(worker);
    }

    /// Empieza el hilo que separa. Suelta la red cuando no queda nada en la cola.
    fn hire(&self) -> Sender<Arc<Job>> {
        let (sender, queue) = channel::<Arc<Job>>();
        let (tell, folder) = (self.teller(), self.folder.clone());
        thread::spawn(move || {
            super::math::step_aside();
            let mut net = None;
            while let Ok(job) = queue.try_recv().or_else(|_| {
                net = None;
                queue.recv()
            }) {
                if job.cancel.load(Relaxed) {
                    continue;
                }
                let run = std::panic::AssertUnwindSafe(|| work(&job, &mut net, folder.as_deref(), &tell));
                let result = std::panic::catch_unwind(run).unwrap_or_else(|_| Err(tr("No se ha podido separar").into()));
                // Una que se ha dejado a medias ya no está en la lista: podría haber vuelto a entrar.
                if !job.cancel.load(Relaxed) {
                    tell(News::Done { path: job.path.clone(), problem: result.err() });
                }
            }
        });
        sender
    }

    /// Busca los stems de una pista recién cargada en un plato: los que trae el archivo o los guardados.
    pub fn recall(&self, path: PathBuf, track: Arc<Track>) {
        let folder = self.folder.clone();
        let tell = self.teller();
        thread::spawn(move || {
            let saved = || read(&folder?.join(notes::key(&path)?), &track);
            let find = std::panic::AssertUnwindSafe(|| file::read(&path, &track).or_else(saved).map(Arc::new));
            let found = std::panic::catch_unwind(find).ok().flatten();
            if let Some(stems) = found {
                tell(News::Ready { track, stems });
            }
        });
    }

    /// Por dónde va una canción, de 0 a 1. `None` si no está en la cola.
    pub fn progress(&self, path: &Path) -> Option<f32> {
        let job = self.jobs.iter().find(|job| job.path == path)?;
        Some(job.progress.load(Relaxed) as f32 / 1000.0)
    }

    pub fn working(&self) -> bool {
        !self.jobs.is_empty()
    }

    /// La que se está separando ahora y cuántas esperan detrás.
    pub fn current(&self) -> Option<(&Path, f32, usize)> {
        let job = self.jobs.first()?;
        Some((&job.path, job.progress.load(Relaxed) as f32 / 1000.0, self.jobs.len() - 1))
    }

    pub fn cancel(&mut self, path: &Path) {
        self.jobs.retain(|job| {
            let same = job.path == path;
            if same {
                job.cancel.store(true, Relaxed);
            }
            !same
        });
    }

    /// Borra lo guardado de una canción.
    pub fn forget(&self, path: &Path) {
        if let Some(place) = self.folder.as_ref().zip(notes::key(path)).map(|(folder, key)| folder.join(key)) {
            let _ = std::fs::remove_dir_all(place);
        }
    }

    pub fn poll(&mut self) -> Option<News> {
        let news = self.receiver.try_recv().ok()?;
        if let News::Done { path, .. } = &news {
            self.jobs.retain(|job| job.path != *path);
        }
        Some(news)
    }
}

impl Drop for Shop {
    fn drop(&mut self) {
        self.jobs.iter().for_each(|job| job.cancel.store(true, Relaxed));
    }
}
