//! Conjuntos de remezcla: los sonidos de un plato, cómo suena cada uno y los mandos de sus
//! columnas. Se guardan solos, cada uno en su carpeta, con los sonidos en FLAC.

use std::{
    io,
    ops::Range,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
    thread,
    time::{Duration, Instant},
};

use rtrb::Consumer;

use crate::language::{Language, tr};
use crate::{
    analysis, controls,
    dsp::Frame,
    lists::safe,
    loudness, notes,
    remix::{CELLS, COLUMNS, ColumnControls, Play, long_enough},
    sequence::{LENGTHS, MOST, Step},
    stems::{PARTS, Stems, flac},
    track::{self, Track},
};

/// Más corto que esto es un golpe suelto; hasta [`LOOP`], un bucle; más largo, una canción.
const HIT: f64 = 1.2;
const LOOP: f64 = 40.0;
/// Más largo no cabe con holgura en la memoria.
const LONGEST: f64 = 10.0 * 60.0;

/// El archivo que describe un conjunto, dentro de su carpeta.
const TEXT: &str = "conjunto.txt";

/// Dónde se guardan, dentro de `base`: la carpeta que ya haya, aunque se llame como en otro
/// idioma, para que cambiar de idioma no esconda lo guardado. Si no hay ninguna, con el nombre
/// del idioma de ahora.
pub fn folder(base: &Path) -> PathBuf {
    let own = tr("Remezclas");
    let known = Language::ALL.map(|language| language.word("Remezclas"));
    let kept = [own].into_iter().chain(known).map(|name| base.join(name)).find(|folder| folder.is_dir());
    kept.unwrap_or_else(|| base.join(own))
}

/// Un sonido de una columna.
#[derive(Clone)]
pub struct Cell {
    pub name: String,
    pub sound: Arc<Track>,
    /// Nombre de su archivo. Sale de su contenido: dos sonidos iguales comparten archivo.
    file: String,
    /// Principio y final dentro del sonido, en muestras, y lo que dura un golpe.
    pub start: f64,
    pub end: f64,
    pub beat: f64,
    pub looped: bool,
    pub reverse: bool,
    pub synced: bool,
    /// Solo suena mientras se mantiene pulsado.
    pub gate: bool,
    /// Decibelios elegidos a mano.
    pub gain: f32,
    pub semitones: f64,
    /// Decibelios que lo igualan a los demás.
    pub level: f64,
}

/// Lo que se copia de un plato a una celda.
pub struct Take {
    pub name: String,
    pub track: Arc<Track>,
    /// Las partes por separado y el volumen al que suena cada una, si se han tocado.
    pub stems: Option<(Arc<Stems>, [f32; PARTS])>,
    pub start: f64,
    pub end: f64,
    pub beat: f64,
    pub semitones: f64,
    pub level: f64,
}

/// Golpes que tendrá un bucle de esos segundos: los que dejan el tempo en lo habitual.
pub fn guess_beats(seconds: f64) -> f64 {
    let mut beats = 1.0;
    while 60.0 * beats / seconds < 85.0 {
        beats *= 2.0;
    }
    beats
}

impl Cell {
    fn new(name: &str, sound: Arc<Track>, span: Range<f64>, beat: f64) -> Self {
        let hash = sound.samples.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, s| {
            let both = (s[0] as u16 as u64) << 16 | s[1] as u16 as u64;
            (h ^ both).wrapping_mul(0x100_0000_01b3)
        });
        let short: String = safe(name).chars().take(40).collect();
        let file = format!("{} {:08x}.flac", short.trim(), (hash >> 32) as u32 ^ hash as u32);
        Self {
            name: name.into(),
            sound,
            file,
            start: span.start,
            end: span.end,
            beat,
            looped: true,
            reverse: false,
            synced: true,
            gate: false,
            gain: 0.0,
            semitones: 0.0,
            level: 0.0,
        }
    }

    /// Copia un trozo de lo que suena en un plato, con algo de margen a cada lado para poder
    /// moverlo y para que la vuelta del bucle no se note.
    pub fn capture(take: &Take) -> Result<Self, String> {
        let margin = (take.beat / 2.0).max(256.0);
        let length = take.track.samples.len();
        let from = (take.start - margin).max(0.0) as usize;
        let to = ((take.end + margin).ceil() as usize).min(length);
        let end = take.end.min(length as f64);
        if !long_enough(end - take.start) {
            return Err(tr("ahí no queda canción que capturar").into());
        }
        let samples = match &take.stems {
            Some((stems, levels)) => stems.mixed(&take.track, from..to, *levels),
            None => take.track.samples[from..to].to_vec(),
        };
        let sound = Arc::new(Track::from_samples(&take.name, samples, take.track.sample_rate));
        let span = take.start - from as f64..end - from as f64;
        Ok(Self { semitones: take.semitones, level: take.level, ..Self::new(&take.name, sound, span, take.beat) })
    }

    /// Un bucle recién grabado, que llega muestra a muestra. Alrededor lleva algo de margen, con
    /// lo que sonaría antes y después al repetirse.
    pub fn from_loop(name: &str, mut copy: Consumer<Frame>, frames: usize, rate: u32, beats: f64) -> Result<Self, String> {
        // Si se está sumando una capa, la copia espera a que termine la vuelta.
        let limit = Instant::now() + Duration::from_secs(90);
        while copy.slots() < frames && !copy.is_abandoned() && Instant::now() < limit {
            thread::sleep(Duration::from_millis(5));
        }
        let sound: Vec<Frame> = std::iter::from_fn(|| copy.pop().ok()).collect();
        if frames == 0 || sound.len() != frames {
            return Err(tr("el bucle se ha borrado antes de copiarlo").into());
        }
        let beat = frames as f64 / beats;
        let margin = (beat / 2.0) as usize;
        // La mezcla puede pasarse del máximo que cabe en la celda: se baja y se compensa después.
        let peak = sound.iter().flatten().fold(1.0f32, |a, b| a.max(b.abs()));
        let around = sound[frames - margin..].iter().chain(&sound).chain(&sound[..margin]);
        let samples = around.map(|x| x.map(|v| (v / peak * 32767.0).round() as i16)).collect();
        let sound = Arc::new(Track::from_samples(name, samples, rate));
        let span = margin as f64..(margin + frames) as f64;
        Ok(Self { gain: 20.0 * peak.log10(), ..Self::new(name, sound, span, beat) })
    }

    /// Lee un archivo y decide cómo suena por lo que dura.
    pub fn open(path: &Path) -> Result<Self, String> {
        let too_long = |seconds: f64| seconds > LONGEST;
        let problem = tr("dura más de 10 minutos, demasiado para una celda");
        if track::info(path)?.seconds.is_some_and(too_long) {
            return Err(problem.into());
        }
        let sound = Track::load(path)?;
        let (seconds, rate, length) = (sound.seconds(), sound.sample_rate as f64, sound.samples.len() as f64);
        if too_long(seconds) {
            return Err(problem.into());
        }
        if !long_enough(length) {
            return Err(tr("es demasiado corto").into());
        }
        let level = loudness::correction(loudness::measure(&sound.samples, sound.sample_rate));
        let name = sound.title.clone();
        let cell = if seconds < HIT {
            Self { looped: false, synced: false, ..Self::new(&name, sound, 0.0..length, rate / 2.0) }
        } else if seconds <= LOOP {
            Self::new(&name, sound, 0.0..length, length / guess_beats(seconds))
        } else {
            let noted = notes::key(path).and_then(|key| notes::Notes::load(&key).grid);
            let grid = noted.or_else(|| analysis::detect(&sound.samples, sound.sample_rate));
            let (start, beat) = match &grid {
                Some(grid) => (grid.frame_at(grid.beat_at(0.0).ceil()).max(0.0), grid.beat_length(length / 2.0)),
                None => (0.0, rate / 2.0),
            };
            Self { looped: false, synced: grid.is_some(), ..Self::new(&name, sound, start..length, beat) }
        };
        Ok(Self { level, ..cell })
    }

    pub fn bpm(&self) -> f64 {
        60.0 * self.sound.sample_rate as f64 / self.beat
    }

    /// `leveled`: igualarlo a los demás. `key`: semitonos que se suman a los suyos.
    pub fn play(&self, leveled: bool, key: f64) -> Play {
        Play {
            start: self.start,
            end: self.end,
            beat: self.beat,
            looped: self.looped,
            reverse: self.reverse,
            synced: self.synced,
            gain: controls::db(self.gain + if leveled { self.level as f32 } else { 0.0 }),
            semitones: (self.semitones + key).clamp(-24.0, 24.0),
        }
    }

    /// Mueve el trozo que suena, sin salirse del sonido ni cambiar lo que dura.
    pub fn nudge(&mut self, frames: f64) {
        let room = self.sound.samples.len() as f64 - self.end;
        let frames = frames.clamp(-self.start, room.max(0.0));
        self.start += frames;
        self.end += frames;
    }
}

/// Mandos de una columna, tal como se ven: de 0 a 1.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Knobs {
    pub volume: f32,
    pub muted: bool,
    pub filter: f32,
    pub keylock: bool,
    pub fx: bool,
    pub monitor: bool,
    pub punch: bool,
}

impl Default for Knobs {
    fn default() -> Self {
        Self { volume: 1.0, muted: false, filter: 0.5, keylock: true, fx: true, monitor: false, punch: false }
    }
}

impl Knobs {
    pub fn controls(self) -> ColumnControls {
        ColumnControls {
            volume: controls::fader(self.volume),
            muted: self.muted,
            filter: self.filter * 2.0 - 1.0,
            keylock: self.keylock,
            fx: self.fx,
            monitor: self.monitor,
            punch: self.punch,
        }
    }
}

#[derive(Clone)]
pub struct Set {
    pub name: String,
    pub bpm: f64,
    /// Los sonidos empiezan en múltiplos de tantos golpes, como potencia de dos, si están
    /// activados.
    pub quantum: i32,
    pub quantize: bool,
    pub knobs: [Knobs; COLUMNS],
    pub cells: [[Option<Cell>; CELLS]; COLUMNS],
    /// Golpes que dura la secuencia grabada, y lo que lanza.
    pub sequence: Option<(f64, Vec<Step>)>,
}

/// De un cuarto de golpe a 32.
pub const QUANTA: std::ops::RangeInclusive<i32> = -2..=5;

/// Celda tal como está escrita, antes de leer su sonido.
struct Written {
    column: usize,
    cell: usize,
    numbers: [f64; 6],
    flags: String,
    file: String,
    name: String,
}

impl Set {
    pub fn new(name: String, bpm: f64) -> Self {
        let cells = std::array::from_fn(|_| std::array::from_fn(|_| None));
        Self { name, bpm, quantum: 0, quantize: true, knobs: Default::default(), cells, sequence: None }
    }

    pub fn is_empty(&self) -> bool {
        self.cells.iter().flatten().all(Option::is_none)
    }

    fn filled(&self) -> impl Iterator<Item = (usize, usize, &Cell)> {
        let columns = self.cells.iter().enumerate();
        columns.flat_map(|(column, cells)| cells.iter().enumerate().filter_map(move |(i, c)| Some((column, i, c.as_ref()?))))
    }

    fn to_text(&self) -> String {
        let words = |flags: &[(bool, &str)]| {
            let on: Vec<&str> = flags.iter().filter(|f| f.0).map(|f| f.1).collect();
            if on.is_empty() { "nada".into() } else { on.join(",") }
        };
        let quantize = if self.quantize { "si" } else { "no" };
        let mut text = format!("bpm={}\ngolpes={} {quantize}\n", self.bpm, self.quantum);
        for (i, k) in self.knobs.iter().enumerate() {
            let flags = words(&[(k.keylock, "tono"), (k.fx, "efectos"), (k.monitor, "auriculares"), (k.punch, "sigue")]);
            text += &format!("columna={} {} {} {flags}\n", i + 1, k.volume, k.filter);
        }
        for (column, i, c) in self.filled() {
            let flags = words(&[(c.looped, "bucle"), (c.reverse, "inversa"), (c.synced, "sync"), (c.gate, "mantener")]);
            let Cell { start, end, beat, gain, semitones, level, file, .. } = c;
            let name = c.name.replace(['\t', '\n', '\r'], " ");
            text += &format!(
                "celda={} {} {start} {end} {beat} {gain} {semitones} {level} {flags}\t{file}\t{name}\n",
                column + 1,
                i + 1
            );
        }
        if let Some((length, steps)) = &self.sequence {
            let step = |s: &Step| {
                let cell = s.cell.map_or("-".into(), |cell| (cell + 1).to_string());
                format!("{}:{}:{cell}", s.at, s.column + 1)
            };
            text += &format!("secuencia={length}\t{}\n", steps.iter().map(step).collect::<Vec<_>>().join(" "));
        }
        text
    }

    fn parse(name: &str, text: &str) -> (Self, Vec<Written>) {
        let mut set = Self::new(name.into(), 120.0);
        let mut cells = Vec::new();
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let (head, rest) = value.split_once('\t').unwrap_or((value, ""));
            let mut words: Vec<&str> = head.split_whitespace().collect();
            match key {
                "bpm" => set.bpm = value.parse().ok().filter(|b| (20.0..=300.0).contains(b)).unwrap_or(set.bpm),
                "golpes" if words.len() == 2 => {
                    set.quantize = words[1] == "si";
                    set.quantum = words[0].parse().ok().filter(|q| QUANTA.contains(q)).unwrap_or(set.quantum);
                }
                "secuencia" => {
                    let Some(length) = LENGTHS.into_iter().map(f64::from).find(|l| head.parse() == Ok(*l)) else { continue };
                    let step = |text: &str| {
                        let (at, place) = text.split_once(':')?;
                        let (column, cell) = place.split_once(':')?;
                        let within = |text: &str, count| text.parse::<usize>().ok()?.checked_sub(1).filter(|i| *i < count);
                        Some(Step {
                            at: at.parse().ok().filter(|at| (0.0..=length).contains(at))?,
                            column: within(column, COLUMNS)?,
                            cell: if cell == "-" { None } else { Some(within(cell, CELLS)?) },
                        })
                    };
                    let steps: Vec<Step> = rest.split_whitespace().filter_map(step).take(MOST).collect();
                    set.sequence = Some((length, steps)).filter(|s| !s.1.is_empty());
                }
                "columna" | "celda" => {
                    let flags = words.pop().unwrap_or("");
                    let on = |flag: &str| flags.split(',').any(|f| f == flag);
                    let Ok(numbers) = words.iter().map(|w| w.parse::<f64>()).collect::<Result<Vec<_>, _>>() else {
                        continue;
                    };
                    let place = |v: f64, count: usize| (v as usize).checked_sub(1).filter(|i| *i < count);
                    match *numbers.as_slice() {
                        [column, volume, filter] => {
                            let Some(column) = place(column, COLUMNS) else { continue };
                            set.knobs[column] = Knobs {
                                volume: volume.clamp(0.0, 1.0) as f32,
                                filter: filter.clamp(0.0, 1.0) as f32,
                                muted: false,
                                keylock: on("tono"),
                                fx: on("efectos"),
                                monitor: on("auriculares"),
                                punch: on("sigue"),
                            };
                        }
                        [column, cell, a, b, c, d, e, f] => {
                            let (Some(column), Some(cell)) = (place(column, COLUMNS), place(cell, CELLS)) else { continue };
                            let Some((file, name)) = rest.split_once('\t') else { continue };
                            // Un conjunto que llega de fuera no puede señalar archivos de otra carpeta.
                            if safe(file) == file {
                                let numbers = [a, b, c, d, e, f];
                                let (flags, file, name) = (flags.into(), file.into(), name.into());
                                cells.push(Written { column, cell, numbers, flags, file, name });
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        (set, cells)
    }

    /// Lee un conjunto de su carpeta. Devuelve también cuántos sonidos faltan.
    fn read(folder: &Path) -> Result<(Self, usize), String> {
        let text = std::fs::read_to_string(folder.join(TEXT)).map_err(|e| e.to_string())?;
        let (mut set, cells) = Self::parse(&folder.file_name().unwrap_or_default().to_string_lossy(), &text);
        let mut files: Vec<&str> = cells.iter().map(|c| c.file.as_str()).collect();
        files.sort_unstable();
        files.dedup();
        let mut sounds: Vec<Option<Arc<Track>>> = vec![None; files.len()];
        let share = files.len().div_ceil(4).max(1);
        thread::scope(|scope| {
            for (files, sounds) in files.chunks(share).zip(sounds.chunks_mut(share)) {
                scope.spawn(move || {
                    for (file, sound) in files.iter().zip(sounds) {
                        let path = folder.join(file);
                        *sound = std::panic::catch_unwind(|| Track::load(&path).ok()).ok().flatten();
                    }
                });
            }
        });
        let mut missing = 0;
        for written in &cells {
            let sound = files.binary_search(&written.file.as_str()).ok().and_then(|i| sounds[i].clone());
            let cell = sound.and_then(|sound| written.with(sound));
            missing += usize::from(cell.is_none());
            set.cells[written.column][written.cell] = cell;
        }
        Ok((set, missing))
    }

    /// Escribe los sonidos que faltan, la descripción y, al final, borra los que ya no usa.
    fn write(&self, folder: &Path) -> io::Result<()> {
        std::fs::create_dir_all(folder)?;
        let swap = |name: &str, data: &[u8]| {
            let draft = folder.join(name).with_extension("nuevo");
            std::fs::write(&draft, data)?;
            std::fs::rename(draft, folder.join(name))
        };
        let before = std::fs::read_to_string(folder.join(TEXT)).unwrap_or_default();
        for (_, _, cell) in self.filled() {
            if !folder.join(&cell.file).exists() {
                swap(&cell.file, &flac::encode(&cell.sound.samples, cell.sound.sample_rate))?;
            }
        }
        swap(TEXT, self.to_text().as_bytes())?;
        for old in Self::parse("", &before).1 {
            if !self.filled().any(|(_, _, c)| c.file == old.file) {
                let _ = std::fs::remove_file(folder.join(old.file));
            }
        }
        Ok(())
    }
}

impl Written {
    fn with(&self, sound: Arc<Track>) -> Option<Cell> {
        let [start, end, beat, gain, semitones, level] = self.numbers;
        let on = |flag: &str| self.flags.split(',').any(|f| f == flag);
        let sane = self.numbers.iter().all(|v| v.is_finite()) && start >= 0.0 && beat >= 64.0;
        (sane && long_enough(end - start) && end <= sound.samples.len() as f64).then(|| Cell {
            name: self.name.clone(),
            sound,
            file: self.file.clone(),
            start,
            end,
            beat,
            looped: on("bucle"),
            reverse: on("inversa"),
            synced: on("sync"),
            gate: on("mantener"),
            gain: gain.clamp(-24.0, 24.0) as f32,
            semitones: semitones.clamp(-12.0, 12.0),
            level: level.clamp(-12.0, 12.0),
        })
    }
}

enum Job {
    Save(Box<Set>),
    Rename { from: String, to: String },
    Delete(String),
    Load { name: String, deck: usize, request: u64 },
}

pub enum News {
    /// Conjuntos que hay guardados, por orden alfabético.
    Names(Vec<String>),
    Loaded { deck: usize, request: u64, result: Result<Box<(Set, usize)>, String> },
    /// Un sonido listo para una celda.
    Sound { deck: usize, request: u64, column: usize, cell: usize, result: Result<Box<Cell>, String> },
    Problem(String),
}

/// Guarda, busca y lee los conjuntos en otro hilo, de uno en uno y en orden.
pub struct Shelf {
    pub names: Vec<String>,
    jobs: Option<Sender<Job>>,
    worker: Option<thread::JoinHandle<()>>,
    sender: Sender<News>,
    receiver: Receiver<News>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

fn names(folder: &Path) -> Vec<String> {
    let items = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let sets = items.filter(|item| item.path().join(TEXT).is_file());
    let mut names: Vec<String> = sets.map(|item| item.file_name().to_string_lossy().into_owned()).collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn work(folder: &Path, job: Job, tell: &dyn Fn(News)) {
    let problem = |text: String| tell(News::Problem(text));
    let changes = !matches!(job, Job::Load { .. });
    match job {
        Job::Save(set) => {
            if let Err(error) = set.write(&folder.join(&set.name)) {
                problem(trf!("No se puede guardar {}: {}.", set.name, error));
            }
        }
        Job::Rename { from, to } => {
            // Si aún no se había guardado, bastará con guardarlo con el nombre nuevo.
            if folder.join(&from).exists()
                && let Err(error) = std::fs::rename(folder.join(&from), folder.join(&to))
            {
                problem(trf!("No se puede cambiar el nombre de {}: {}.", from, error));
            }
        }
        Job::Delete(name) => {
            let place = folder.join(&name);
            let text = std::fs::read_to_string(place.join(TEXT)).unwrap_or_default();
            // Solo lo que ha escrito Kompas. Si hay algo más en la carpeta, se queda.
            for cell in Set::parse("", &text).1 {
                let _ = std::fs::remove_file(place.join(cell.file));
            }
            if let Err(error) = std::fs::remove_file(place.join(TEXT)) {
                problem(trf!("No se puede borrar {}: {}.", name, error));
            }
            let _ = std::fs::remove_dir(place);
        }
        Job::Load { name, deck, request } => {
            let result = Set::read(&folder.join(name)).map(Box::new);
            tell(News::Loaded { deck, request, result });
        }
    }
    if changes {
        tell(News::Names(names(folder)));
    }
}

impl Shelf {
    /// `wake` avisa a la interfaz de que hay novedades.
    pub fn new(folder: PathBuf, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = channel();
        let (jobs, queue) = channel();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(wake);
        let mut shelf = Self { names: Vec::new(), jobs: Some(jobs), worker: None, sender, receiver, wake };
        let tell = shelf.teller();
        shelf.worker = Some(thread::spawn(move || {
            tell(News::Names(names(&folder)));
            while let Ok(job) = queue.recv() {
                work(&folder, job, &tell);
            }
        }));
        shelf
    }

    fn teller(&self) -> impl Fn(News) + Send + 'static {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        move |news| {
            let _ = sender.send(news);
            wake();
        }
    }

    fn ask(&self, job: Job) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(job);
        }
    }

    pub fn save(&self, set: Set) {
        self.ask(Job::Save(Box::new(set)));
    }

    pub fn rename(&self, from: String, to: String) {
        self.ask(Job::Rename { from, to });
    }

    pub fn delete(&self, name: String) {
        self.ask(Job::Delete(name));
    }

    pub fn load(&self, name: String, deck: usize, request: u64) {
        self.ask(Job::Load { name, deck, request });
    }

    /// Prepara un sonido en otro hilo, sin esperar a lo que se esté guardando.
    pub fn fetch(
        &self,
        (deck, request, column, cell): (usize, u64, usize, usize),
        make: impl FnOnce() -> Result<Cell, String> + Send + 'static,
    ) {
        let tell = self.teller();
        thread::spawn(move || {
            let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(make));
            let result = made.unwrap_or_else(|_| Err(tr("el archivo está dañado").into())).map(Box::new);
            tell(News::Sound { deck, request, column, cell, result });
        });
    }

    pub fn poll(&mut self) -> Option<News> {
        let news = self.receiver.try_recv().ok()?;
        if let News::Names(names) = &news {
            self.names = names.clone();
        }
        Some(news)
    }

    /// Espera a que termine de guardar. Después ya no guarda nada más.
    pub fn close(&mut self) {
        self.jobs = None;
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }

    /// Un nombre válido y sin usar, parecido a `name`. `others`: los que aún no se han guardado.
    pub fn free(&self, name: &str, others: &[String]) -> Option<String> {
        let name = Some(safe(name)).filter(|n| !n.is_empty())?;
        let taken = |n: &String| self.names.iter().chain(others).any(|t| t.to_lowercase() == n.to_lowercase());
        let options = (1..1000).map(|n| if n == 1 { name.clone() } else { format!("{name} {n}") });
        options.into_iter().find(|n| !taken(n))
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(title: &str, frames: usize) -> Arc<Track> {
        let sample = |i: usize| ((i as f64 * 0.05).sin() * 9000.0) as i16;
        Arc::new(Track::from_samples(title, (0..frames).map(|i| [sample(i), sample(i / 2)]).collect(), 48_000))
    }

    #[test]
    fn cambiar_de_idioma_no_esconde_los_conjuntos() {
        let base = test_folder("idiomas");
        assert_eq!(folder(&base), base.join("Remezclas"));
        std::fs::create_dir_all(base.join("Remixes")).unwrap();
        assert_eq!(folder(&base), base.join("Remixes"));
        std::fs::create_dir_all(base.join("Remezclas")).unwrap();
        assert_eq!(folder(&base), base.join("Remezclas"));
        std::fs::remove_dir_all(base).unwrap();
    }

    fn test_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("kompas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        folder
    }

    #[test]
    fn un_bucle_grabado_llega_a_la_celda_con_margen_y_sin_saturar() {
        let sound: Vec<Frame> = (0..8000).map(|i| [i as f32 / 4000.0, 0.5]).collect();
        let (mut out, copy) = rtrb::RingBuffer::new(8000);
        let maker = thread::spawn(move || Cell::from_loop("Bucle", copy, 8000, 48_000, 4.0));
        sound.iter().for_each(|x| out.push(*x).unwrap());
        let cell = maker.join().unwrap().unwrap();
        assert_eq!((cell.start, cell.end, cell.beat), (1000.0, 9000.0, 2000.0));
        assert!(cell.looped && cell.synced);
        let at = |i: usize| cell.sound.samples[i][0] as f32 / 32768.0 * controls::db(cell.gain);
        for (i, wanted) in [(0, 7000), (999, 7999), (1000, 0), (5000, 4000), (8999, 7999), (9000, 0), (9999, 999)] {
            assert!((at(i) - sound[wanted][0]).abs() < 1e-3, "muestra {i}: {}", at(i));
        }
        // Si se borra a medias, da un error en vez de quedarse esperando.
        let (out, copy) = rtrb::RingBuffer::new(8000);
        drop(out);
        assert!(Cell::from_loop("Bucle", copy, 8000, 48_000, 4.0).is_err());
    }

    #[test]
    fn se_captura_el_trozo_justo_con_margen() {
        let track = tone("Una: canción", 480_000);
        let take = |start, end| Take { name: "Una: canción".into(), track: track.clone(), stems: None, start, end, beat: 24_000.0, semitones: 2.0, level: -3.0 };
        let cell = Cell::capture(&take(100_000.0, 196_000.0)).unwrap();
        assert_eq!((cell.start, cell.end, cell.semitones), (12_000.0, 108_000.0, 2.0));
        assert_eq!(cell.sound.samples.len(), 120_000);
        assert_eq!(cell.sound.samples[12_000], track.samples[100_000]);
        assert_eq!(cell.bpm(), 120.0);
        assert!((cell.play(true, 1.0).gain - controls::db(-3.0)).abs() < 1e-6);
        assert_eq!((cell.play(false, 1.0).gain, cell.play(false, 1.0).semitones), (1.0, 3.0));
        // Al principio y al final de la canción hay menos margen, o menos trozo.
        assert_eq!(Cell::capture(&take(1000.0, 97_000.0)).unwrap().start, 1000.0);
        assert_eq!(Cell::capture(&take(470_000.0, 566_000.0)).unwrap().end, 22_000.0);
        assert!(Cell::capture(&take(480_000.0, 576_000.0)).is_err());
    }

    #[test]
    fn mover_el_principio_no_se_sale_del_sonido() {
        let mut cell = Cell::new("x", tone("x", 10_000), 1000.0..9000.0, 2000.0);
        cell.nudge(-1500.0);
        assert_eq!((cell.start, cell.end), (0.0, 8000.0));
        cell.nudge(5000.0);
        assert_eq!((cell.start, cell.end), (2000.0, 10_000.0));
    }

    #[test]
    fn un_archivo_suena_segun_lo_que_dura() {
        let folder = test_folder("celdas");
        std::fs::create_dir_all(&folder).unwrap();
        let file = |name: &str, frames: usize| {
            let path = folder.join(name);
            std::fs::write(&path, flac::encode(&tone(name, frames).samples, 48_000)).unwrap();
            Cell::open(&path)
        };
        let hit = file("golpe.flac", 20_000).unwrap();
        assert!(!hit.looped && !hit.synced && hit.name == "golpe");
        // Cuatro compases a 128.
        let beats = file("bucle.flac", 360_000).unwrap();
        assert!(beats.looped && beats.synced && (beats.bpm() - 128.0).abs() < 1e-9);
        assert!(!file("larga.flac", 48_000 * 45).unwrap().looped);
        assert!(file("nada.flac", 100).is_err());
        assert_eq!([1.875, 7.5, 16.0, 2.0].map(guess_beats), [4.0, 16.0, 32.0, 4.0]);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn un_conjunto_se_guarda_y_vuelve_igual() {
        let folder = test_folder("conjuntos");
        let mut shelf = Shelf::new(folder.clone(), || {});
        let wait = |shelf: &mut Shelf, wanted: &dyn Fn(&News) -> bool| loop {
            if let Some(news) = shelf.poll() {
                assert!(!matches!(news, News::Problem(_)));
                if wanted(&news) {
                    return news;
                }
            }
            thread::sleep(std::time::Duration::from_millis(1));
        };
        let named = |names: &'static [&'static str]| move |n: &News| matches!(n, News::Names(found) if found == names);

        let mut set = Set::new("Bucles".into(), 126.5);
        (set.quantum, set.quantize) = (2, false);
        set.knobs[2] = Knobs { volume: 0.25, filter: 0.75, keylock: false, fx: false, monitor: true, punch: true, muted: false };
        let a = Cell { reverse: true, gate: true, gain: -4.5, semitones: 3.0, level: 1.25, ..Cell::new("Bajo\tá", tone("a", 9000), 10.5..8000.25, 2000.125) };
        set.cells[0][0] = Some(Cell::new("Bajo", a.sound.clone(), 0.0..9000.0, 2250.0));
        set.cells[3][15] = Some(a);
        set.cells[1][2] = Some(Cell { looped: false, synced: false, ..Cell::new("Golpe", tone("b", 700), 0.0..700.0, 24_000.0) });
        let step = |at, column, cell| Step { at, column, cell };
        set.sequence = Some((8.0, vec![step(0.0, 0, Some(0)), step(2.75, 3, Some(15)), step(7.5, 0, None)]));
        shelf.save(set.clone());
        wait(&mut shelf, &named(&["Bucles"]));
        // El mismo sonido en dos celdas con otro nombre son dos archivos; con el mismo, uno.
        assert_eq!(std::fs::read_dir(folder.join("Bucles")).unwrap().count(), 4);

        shelf.rename("Bucles".into(), "Viernes".into());
        shelf.load("Viernes".into(), 1, 7);
        let News::Loaded { deck: 1, request: 7, result: Ok(loaded) } = wait(&mut shelf, &|n| matches!(n, News::Loaded { .. }))
        else {
            panic!("no se ha leído")
        };
        let (back, missing) = *loaded;
        assert_eq!((back.name.as_str(), missing), ("Viernes", 0));
        assert_eq!(back.to_text(), set.to_text());
        assert_eq!(back.sequence, set.sequence);
        assert!(back.cells[3][15].as_ref().unwrap().sound.samples == set.cells[3][15].as_ref().unwrap().sound.samples);

        // Quitar una celda borra su sonido. Lo que haya puesto otro en la carpeta se respeta.
        std::fs::write(folder.join("Viernes/mio.flac"), "x").unwrap();
        let mut less = back.clone();
        less.cells[1][2] = None;
        shelf.save(less);
        wait(&mut shelf, &named(&["Viernes"]));
        assert_eq!(std::fs::read_dir(folder.join("Viernes")).unwrap().count(), 4);
        assert_eq!(shelf.free("viernes", &["Viernes 2".into()]).as_deref(), Some("viernes 3"));
        assert_eq!(shelf.free(" ", &[]), None);
        shelf.delete("Viernes".into());
        wait(&mut shelf, &named(&[]));
        assert!(folder.join("Viernes/mio.flac").exists() && !folder.join("Viernes").join(TEXT).exists());
        drop(shelf);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn un_conjunto_roto_no_rompe_nada() {
        let text = "bpm=nan\ngolpes=9 si\ncolumna=7 1 1 tono\ncolumna=x\ncelda=1 1 0 9 9 0 0 0 bucle\t../fuera.flac\tx\ncelda=0 1 0 9 9 0 0 0 bucle\ta.flac\tx\ncelda=1 1 0 9\n=\nsecuencia=7\t0:1:1\nsecuencia=8\t9:1:1 nan:1:1 0:5:1 0:1:17 0:0:1 x\n";
        let (set, cells) = Set::parse("x", text);
        assert_eq!((set.bpm, set.quantum, cells.len()), (120.0, 0, 0));
        assert!(set.sequence.is_none());
        let written = |numbers| Written { column: 0, cell: 0, numbers, flags: String::new(), file: String::new(), name: String::new() };
        let sound = tone("a", 5000);
        assert!(written([0.0, 5000.0, 1000.0, 0.0, 0.0, 0.0]).with(sound.clone()).is_some());
        assert!(written([0.0, 5001.0, 1000.0, 0.0, 0.0, 0.0]).with(sound.clone()).is_none());
        assert!(written([0.0, 5000.0, 0.0, 0.0, 0.0, 0.0]).with(sound.clone()).is_none());
        assert!(written([f64::NAN, 5000.0, 1000.0, 0.0, 0.0, 0.0]).with(sound).is_none());
    }
}
