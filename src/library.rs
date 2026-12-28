//! Biblioteca: la carpeta de música, las listas y el historial, con lo que se sabe de
//! cada canción. Todo lo lento va en hilos aparte.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed},
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use crate::language::tr;
use crate::{
    analysis,
    catalog::{Catalog, Facts, Stamp},
    cd,
    grid::Grid,
    lists::{List, Shelf},
    loudness::{self, Loudness},
    notes::{self, Notes},
    settings::Favorite,
    smart::{Around, Rules, fold},
    tonality::{self, Key},
    track::{EXTENSIONS, Track, plain_name},
};

const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 12;
/// Segundos a partir de los que algo es una sesión y no una canción.
const LONG: f32 = 20.0 * 60.0;

/// Archivo de música encontrado en una carpeta.
#[derive(Clone, Debug, PartialEq)]
pub struct File {
    pub path: PathBuf,
    pub stamp: Stamp,
    /// Carpeta, relativa a la elegida. Vacía si está en la propia carpeta.
    pub folder: String,
}

/// Lo que se está viendo en la lista.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    Music,
    Folder(String),
    List(usize),
    Recordings,
    /// El CD de audio que hay en el lector.
    Disc,
    History(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Color,
    Order,
    Locked,
    Title,
    Artist,
    Genre,
    Bpm,
    Key,
    Seconds,
    Rating,
    File,
}

/// Fila de la lista. `order` es su sitio en la lista sin ordenar ni filtrar.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub path: PathBuf,
    pub order: usize,
}

/// Lo que se averigua al analizar el sonido.
#[derive(Clone, Copy, Debug)]
pub struct Study {
    pub seconds: f32,
    pub bpm: f32,
    pub key: Option<Key>,
}

/// Pista lista para un plato, con lo que se sabe de ella.
pub struct Loaded {
    pub track: Arc<Track>,
    pub path: PathBuf,
    pub grid: Option<Arc<Grid>>,
    pub loudness: Option<Loudness>,
    pub notes: Notes,
    /// Con esta clave se guardan sus notas.
    pub id: Option<String>,
    pub study: Study,
}

pub enum Event {
    Track { deck: usize, request: u64, result: Result<Box<Loaded>, String> },
    /// Rejilla recién detectada para la pista de un plato.
    Grid { deck: usize, request: u64, grid: Option<Arc<Grid>> },
}

enum Finding {
    Folder { root: PathBuf, files: Vec<File> },
    Recordings(Vec<File>),
    Disc(Vec<File>),
    Tags(Vec<(PathBuf, Facts)>),
    /// Ya no quedan etiquetas por leer: toca analizar.
    TagsDone,
    Study(PathBuf, Study),
    Deck(Event),
}

pub struct Library {
    pub root: Option<PathBuf>,
    files: Vec<File>,
    /// Subcarpetas con música, en orden.
    pub folders: Vec<String>,
    recordings: Vec<File>,
    /// Pistas del CD de audio. Vacío si no hay ninguno.
    pub disc: Vec<File>,
    pub lists: Vec<List>,
    pub history: Vec<List>,
    /// Lo que ha sonado desde que se abrió la aplicación.
    pub played: HashSet<PathBuf>,
    pub catalog: Catalog,

    pub source: Source,
    pub filter: String,
    /// Columna que ordena la lista, y si va al revés.
    pub sort: (Column, bool),
    pub rows: Vec<Row>,
    pub selected: Option<usize>,
    pub scanning: bool,

    /// Hay datos nuevos que aún no se ven en la lista.
    stale: bool,
    /// Y hay que volver a llenar las listas inteligentes.
    unfilled: bool,
    refreshed: Instant,
    /// Con música sonando no se analiza: el procesador es para la mezcla.
    pub busy: Arc<AtomicBool>,
    /// Canciones que faltan por analizar.
    left: Arc<AtomicUsize>,
    /// Cambian al empezar otra carpeta u otro análisis: el trabajo anterior se detiene.
    round: Arc<AtomicU64>,
    analysis: Arc<AtomicU64>,
    saved: Instant,
    wake: Arc<dyn Fn() + Send + Sync>,
    sender: Sender<Finding>,
    receiver: Receiver<Finding>,
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
        || (cfg!(windows) && cd::is_piece(path))
}

pub fn scan(root: &Path) -> Vec<File> {
    let mut files = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(items) = std::fs::read_dir(&dir) else { continue };
        let folder = dir.strip_prefix(root).unwrap_or(&dir).display().to_string();
        for item in items.flatten() {
            // `file_type` no sigue enlaces, así que no hay bucles.
            let Ok(kind) = item.file_type() else { continue };
            let path = item.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                pending.push((path, depth + 1));
            } else if kind.is_file() && is_audio(&path) && files.len() < MAX_ENTRIES {
                let stamp = item.metadata().map(|m| Stamp::of(&path, &m)).unwrap_or_default();
                files.push(File { path, stamp, folder: folder.clone() });
            }
        }
    }
    files.sort_by_cached_key(|f| (f.folder.to_lowercase(), stem(&f.path).to_lowercase()));
    files
}

/// Todas las subcarpetas con música y las que las contienen, cada una detrás de la suya.
fn tree(files: &[File]) -> Vec<String> {
    let mut folders: Vec<String> = Vec::new();
    for file in files {
        if folders.last() == Some(&file.folder) {
            continue;
        }
        let mut folder = Path::new(&file.folder);
        while !folder.as_os_str().is_empty() {
            folders.push(folder.display().to_string());
            folder = folder.parent().unwrap_or(Path::new(""));
        }
    }
    let parts = |f: &String| -> Vec<String> { f.split(std::path::MAIN_SEPARATOR).map(str::to_lowercase).collect() };
    folders.sort_by_cached_key(|f| (parts(f), f.clone()));
    folders.dedup();
    folders
}

/// Nombre del archivo sin la extensión.
pub fn stem(path: &Path) -> String {
    plain_name(path)
}

fn summarize(track: &Track, grid: Option<&Grid>, key: Option<Key>) -> Study {
    let middle = track.samples.len() as f64 / 2.0;
    let bpm = grid.map_or(0.0, |g| g.bpm_at(middle, track.sample_rate));
    Study { seconds: track.seconds() as f32, bpm: bpm as f32, key }
}

/// `known` es el tono, si ya se había buscado.
fn load(path: &Path, known: Option<Option<Key>>) -> Result<Box<Loaded>, String> {
    let track = Track::load(path)?;
    let id = notes::key(path);
    let notes = id.as_deref().map_or_else(Notes::default, Notes::load);
    let (grid, loudness, key) = std::thread::scope(|s| {
        let loudness = s.spawn(|| loudness::measure(&track.samples, track.sample_rate));
        let key = s.spawn(|| known.unwrap_or_else(|| tonality::detect(&track.samples, track.sample_rate)));
        let detect = || analysis::detect(&track.samples, track.sample_rate);
        (notes.grid.clone().or_else(detect), loudness.join().ok().flatten(), key.join().ok().flatten())
    });
    let study = summarize(&track, grid.as_ref(), key);
    Ok(Box::new(Loaded { track, path: path.to_path_buf(), grid: grid.map(Arc::new), loudness, notes, id, study }))
}

/// Busca el BPM y el tono de un archivo que no está en ningún plato.
fn study(path: &Path) -> Option<Study> {
    let track = Track::load(path).ok()?;
    let notes = notes::key(path).as_deref().map_or_else(Notes::default, Notes::load);
    let grid = notes.grid.or_else(|| analysis::detect(&track.samples, track.sample_rate));
    Some(summarize(&track, grid.as_ref(), tonality::detect(&track.samples, track.sample_rate)))
}

impl Library {
    /// `wake` avisa a la interfaz de que hay novedades.
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (sender, receiver) = channel();
        Self {
            root: None,
            files: Vec::new(),
            folders: Vec::new(),
            recordings: Vec::new(),
            disc: Vec::new(),
            lists: Shelf::Lists.read(),
            history: Shelf::History.read(),
            played: HashSet::new(),
            catalog: Catalog::load(),
            source: Source::Music,
            filter: String::new(),
            sort: (Column::Order, false),
            rows: Vec::new(),
            selected: None,
            scanning: false,
            stale: false,
            unfilled: true,
            refreshed: Instant::now(),
            busy: Arc::default(),
            left: Arc::default(),
            round: Arc::default(),
            analysis: Arc::default(),
            saved: Instant::now(),
            wake: Arc::new(wake),
            sender,
            receiver,
        }
    }

    /// Hace un trabajo en otro hilo. `work` recibe por dónde contar lo que encuentra.
    fn background(&self, work: impl FnOnce(&dyn Fn(Finding)) + Send + 'static) {
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        std::thread::spawn(move || {
            work(&|finding| {
                let _ = sender.send(finding);
                wake();
            });
        });
    }

    pub fn open_folder(&mut self, root: PathBuf) {
        self.scanning = true;
        self.round.fetch_add(1, Relaxed);
        self.analysis.fetch_add(1, Relaxed);
        self.background(move |tell| {
            let files = scan(&root);
            tell(Finding::Folder { root, files });
        });
    }

    pub fn read_recordings(&self, folder: PathBuf) {
        self.background(move |tell| {
            let mut files = scan(&folder);
            files.sort_by_key(|f| std::cmp::Reverse(f.stamp.modified));
            tell(Finding::Recordings(files));
        });
    }

    /// Mira cada poco si hay un CD de audio en algún lector.
    pub fn watch_discs(&self) {
        if !cfg!(windows) {
            return;
        }
        let (sender, wake) = (self.sender.clone(), self.wake.clone());
        std::thread::spawn(move || {
            cd::quiet();
            let mut last = Vec::new();
            loop {
                let pieces = cd::pieces().into_iter().filter_map(|path| Some((cd::Piece::read(&path).ok()?.stamp, path)));
                let files: Vec<File> = pieces.map(|(stamp, path)| File { path, stamp, folder: String::new() }).collect();
                if files != last {
                    last = files.clone();
                    if sender.send(Finding::Disc(files)).is_err() {
                        return;
                    }
                    wake();
                }
                std::thread::sleep(Duration::from_secs(3));
            }
        });
    }

    pub fn load_track(&self, deck: usize, request: u64, path: PathBuf) {
        let known = self.catalog.get(&path).filter(|f| f.analyzed).map(|f| f.key);
        self.background(move |tell| {
            // Un archivo dañado no debe cerrar la aplicación en mitad de una sesión.
            let result = std::panic::catch_unwind(|| load(&path, known))
                .unwrap_or_else(|_| Err(tr("El archivo está dañado").into()));
            tell(Finding::Deck(Event::Track { deck, request, result }));
        });
    }

    /// Vuelve a buscar el ritmo de una pista ya cargada.
    pub fn detect(&self, deck: usize, request: u64, track: Arc<Track>) {
        self.background(move |tell| {
            let grid = analysis::detect(&track.samples, track.sample_rate).map(Arc::new);
            tell(Finding::Deck(Event::Grid { deck, request, grid }));
        });
    }

    /// Lee las etiquetas de los archivos que no se conocen o han cambiado.
    fn read_tags(&self, files: &[(PathBuf, Option<Stamp>)]) {
        let unknown: Vec<_> = files
            .iter()
            .filter(|(path, stamp)| match stamp {
                Some(stamp) => self.catalog.fresh(path, *stamp).is_none(),
                None => self.catalog.get(path).is_none(),
            })
            .cloned()
            .collect();
        let (round, now) = (self.round.clone(), self.round.load(Relaxed));
        self.background(move |tell| {
            let mut batch = Vec::new();
            let mut told = Instant::now();
            for (path, stamp) in unknown {
                if round.load(Relaxed) != now {
                    return;
                }
                let stamp = stamp.or_else(|| Some(Stamp::of(&path, &std::fs::metadata(&path).ok()?)));
                if let Some(stamp) = stamp {
                    let facts = std::panic::catch_unwind(|| Facts::read(&path, stamp)).unwrap_or_default();
                    batch.push((path, facts));
                }
                if told.elapsed() > Duration::from_millis(300) {
                    tell(Finding::Tags(std::mem::take(&mut batch)));
                    told = Instant::now();
                }
            }
            tell(Finding::Tags(batch));
            tell(Finding::TagsDone);
        });
    }

    /// Si se va a analizar sola: las canciones de la carpeta de música, no las sesiones
    /// largas, que cambian de BPM y de tono y ocuparían mucha memoria, ni las de un CD, que
    /// tendrían el lector ocupado un buen rato.
    pub fn will_analyze(&self, path: &Path, facts: &Facts) -> bool {
        !cd::is_piece(path) && !facts.locked && !facts.analyzed && facts.seconds < LONG && self.root.as_ref().is_some_and(|root| path.starts_with(root))
    }

    /// Analiza lo que falte de la carpeta, de una en una y solo si no suena nada.
    fn analyze_rest(&self) {
        let pending: Vec<PathBuf> = self
            .files
            .iter()
            .filter(|f| self.catalog.get(&f.path).is_some_and(|c| self.will_analyze(&f.path, c)))
            .map(|f| f.path.clone())
            .collect();
        self.left.store(pending.len(), Relaxed);
        let (round, busy, left) = (self.analysis.clone(), self.busy.clone(), self.left.clone());
        let now = round.fetch_add(1, Relaxed) + 1;
        self.background(move |tell| {
            for path in pending {
                while busy.load(Relaxed) && round.load(Relaxed) == now {
                    std::thread::sleep(Duration::from_millis(500));
                }
                if round.load(Relaxed) != now {
                    return;
                }
                // Si no se puede leer, se da por visto para no intentarlo cada vez.
                let found = std::panic::catch_unwind(|| study(&path)).ok().flatten();
                let found = found.unwrap_or(Study { seconds: 0.0, bpm: 0.0, key: None });
                left.fetch_sub(1, Relaxed);
                tell(Finding::Study(path, found));
            }
        });
    }

    /// Vuelve a buscar el BPM y el tono de una canción.
    pub fn analyze_again(&mut self, path: &Path) {
        if self.is_locked(path) {
            return;
        }
        self.catalog.edit(path, |f| f.analyzed = false);
        let path = path.to_path_buf();
        self.background(move |tell| {
            let found = std::panic::catch_unwind(|| study(&path)).ok().flatten();
            tell(Finding::Study(path, found.unwrap_or(Study { seconds: 0.0, bpm: 0.0, key: None })));
        });
    }

    /// Guarda lo que se sabe de las canciones, como mucho cada medio minuto.
    pub fn save_sometimes(&mut self) {
        if self.saved.elapsed() > Duration::from_secs(30) {
            self.catalog.save();
            self.saved = Instant::now();
        }
    }

    /// Canciones que hay en total en la carpeta de música.
    pub fn count(&self) -> usize {
        self.files.len()
    }

    /// Canciones que faltan por analizar.
    pub fn pending(&self) -> usize {
        self.left.load(Relaxed)
    }

    /// Recoge lo que han encontrado los otros hilos. Devuelve lo que es para los platos.
    pub fn poll(&mut self) -> Option<Event> {
        while let Ok(finding) = self.receiver.try_recv() {
            match finding {
                Finding::Folder { root, files } => {
                    self.root = Some(root);
                    self.scanning = false;
                    self.folders = tree(&files);
                    self.files = files;
                    self.unfilled = true;
                    self.source = Source::Music;
                    self.selected = None;
                    self.left.store(0, Relaxed);
                    self.refresh();
                    let all: Vec<_> = self.files.iter().map(|f| (f.path.clone(), Some(f.stamp))).collect();
                    self.read_tags(&all);
                }
                Finding::Recordings(files) => {
                    self.recordings = files;
                    if self.source == Source::Recordings {
                        self.refresh();
                        self.read_shown();
                    }
                }
                Finding::Disc(files) => {
                    let all: Vec<_> = files.iter().map(|f| (f.path.clone(), Some(f.stamp))).collect();
                    self.disc = files;
                    if self.source == Source::Disc {
                        if self.disc.is_empty() { self.show(Source::Music) } else { self.refresh() }
                    }
                    self.read_tags(&all);
                }
                Finding::Tags(facts) => {
                    facts.into_iter().for_each(|(path, facts)| self.catalog.learn(path, facts));
                    self.news();
                }
                Finding::TagsDone => self.analyze_rest(),
                Finding::Study(path, study) => self.note_study(&path, study),
                Finding::Deck(event) => {
                    if let Event::Track { result: Ok(loaded), .. } = &event {
                        if self.catalog.get(&loaded.path).is_none()
                            && let Ok(data) = std::fs::metadata(&loaded.path)
                        {
                            self.catalog.learn(loaded.path.clone(), Facts::read(&loaded.path, Stamp::of(&loaded.path, &data)));
                        }
                        self.note_study(&loaded.path, loaded.study);
                    }
                    return Some(event);
                }
            }
        }
        // Mientras llegan etiquetas, la lista se rehace de vez en cuando, no con cada una.
        if self.stale && self.refreshed.elapsed() > Duration::from_millis(400) {
            self.refresh();
        }
        None
    }

    fn note_study(&mut self, path: &Path, study: Study) {
        self.catalog.edit(path, |f| {
            if !(f.locked && f.analyzed) {
                (f.bpm, f.key, f.analyzed) = (study.bpm, study.key, true);
            }
            if study.seconds > 0.0 {
                f.seconds = study.seconds;
            }
        });
        self.news();
    }

    fn news(&mut self) {
        (self.stale, self.unfilled) = (true, true);
    }

    /// Falta poner al día la lista: hay que volver a llamar a [`Self::poll`] pronto.
    pub fn is_stale(&self) -> bool {
        self.stale
    }

    pub fn title(&self, path: &Path) -> String {
        self.catalog.get(path).map(|f| f.title.clone()).filter(|t| !t.is_empty()).unwrap_or_else(|| stem(path))
    }

    /// Para que otro hilo avise de que hay novedades.
    pub fn waker(&self) -> impl Fn() + Send + 'static {
        let wake = self.wake.clone();
        move || wake()
    }

    /// Lo que abre un favorito, si sigue existiendo.
    pub fn resolve(&self, favorite: &Favorite) -> Option<Source> {
        match favorite {
            Favorite::Music => Some(Source::Music),
            Favorite::Recordings => Some(Source::Recordings),
            Favorite::History => (!self.history.is_empty()).then_some(Source::History(0)),
            Favorite::Folder(name) => self.folders.contains(name).then(|| Source::Folder(name.clone())),
            Favorite::List(name) => self.lists.iter().position(|l| l.name == *name).map(Source::List),
        }
    }

    pub fn name(&self, favorite: &Favorite) -> String {
        match favorite {
            Favorite::Music => {
                let folder = self.root.as_deref().and_then(Path::file_name);
                folder.map_or(tr("Música").into(), |f| f.to_string_lossy().into_owned())
            }
            Favorite::Recordings => tr("Grabaciones").into(),
            Favorite::History => tr("Historial").into(),
            Favorite::Folder(name) => name.rsplit(std::path::MAIN_SEPARATOR).next().unwrap_or(name).into(),
            Favorite::List(name) => name.clone(),
        }
    }

    pub fn show(&mut self, source: Source) {
        self.source = source;
        self.selected = None;
        self.sort = (Column::Order, false);
        self.refresh();
        self.read_shown();
    }

    /// Las listas pueden tener canciones de fuera de la carpeta de música.
    fn read_shown(&self) {
        if !matches!(self.source, Source::Music | Source::Folder(_) | Source::Disc) {
            let shown: Vec<_> = self.rows.iter().map(|r| (r.path.clone(), None)).collect();
            if shown.iter().any(|(p, _)| self.catalog.get(p).is_none()) {
                self.read_tags(&shown);
            }
        }
    }

    /// Ordena por una columna. Pulsarla otra vez le da la vuelta y, a la tercera, la quita.
    pub fn sort_by(&mut self, column: Column) {
        self.sort = match self.sort {
            (same, false) if same == column => (column, true),
            (same, true) if same == column => (Column::Order, false),
            _ => (column, false),
        };
        self.refresh();
    }

    /// Rehace las filas. La canción elegida sigue elegida.
    pub fn refresh(&mut self) {
        self.fill_smart();
        let chosen = self.selected.and_then(|i| self.rows.get(i).cloned());
        let inside = |folder: &str, wanted: &str| {
            folder.strip_prefix(wanted).is_some_and(|rest| rest.is_empty() || rest.starts_with(std::path::MAIN_SEPARATOR))
        };
        let paths: Vec<PathBuf> = match &self.source {
            Source::Music => self.files.iter().map(|f| f.path.clone()).collect(),
            Source::Folder(wanted) => {
                self.files.iter().filter(|f| inside(&f.folder, wanted)).map(|f| f.path.clone()).collect()
            }
            Source::Recordings => self.recordings.iter().map(|f| f.path.clone()).collect(),
            Source::Disc => self.disc.iter().map(|f| f.path.clone()).collect(),
            Source::List(i) => self.lists.get(*i).map_or_else(Vec::new, |l| l.tracks.clone()),
            Source::History(i) => self.history.get(*i).map_or_else(Vec::new, |l| l.tracks.clone()),
        };
        let mut rows: Vec<Row> = paths.into_iter().enumerate().map(|(order, path)| Row { path, order }).collect();

        let filter = fold(&self.filter);
        let words: Vec<&str> = filter.split_whitespace().collect();
        if !words.is_empty() {
            rows.retain(|row| {
                let facts = self.catalog.get(&row.path);
                let (title, artist, genre) = facts.map_or(("", "", ""), |f| (&f.title, &f.artist, &f.genre));
                let place = row.path.strip_prefix(self.root.as_deref().unwrap_or(Path::new(""))).unwrap_or(&row.path);
                let text = fold(&format!("{title} {artist} {genre} {}", place.display()));
                words.iter().all(|w| text.contains(w))
            });
        }

        let facts = |row: &Row| self.catalog.get(&row.path);
        let (column, backwards) = self.sort;
        match column {
            Column::Order => {}
            Column::Title => rows.sort_by_cached_key(|r| self.title(&r.path).to_lowercase()),
            Column::File => rows.sort_by_cached_key(|r| stem(&r.path).to_lowercase()),
            // Lo que no se sabe va al final.
            Column::Artist | Column::Genre => rows.sort_by_cached_key(|r| {
                let text = facts(r).map_or("", |f| if column == Column::Artist { &f.artist } else { &f.genre });
                (text.is_empty(), text.to_lowercase())
            }),
            Column::Key => rows.sort_by_cached_key(|r| {
                facts(r).and_then(|f| f.key).map_or((u8::MAX, false), |k| (k.number(), !k.minor))
            }),
            Column::Bpm | Column::Seconds => rows.sort_by_cached_key(|r| {
                let v = facts(r).map_or(0.0, |f| if column == Column::Bpm { f.bpm } else { f.seconds });
                if v > 0.0 { (v * 100.0) as u32 } else { u32::MAX }
            }),
            // Las marcadas van primero.
            Column::Color => rows.sort_by_cached_key(|r| facts(r).map_or(0, |f| f.color).wrapping_sub(1)),
            Column::Locked => rows.sort_by_cached_key(|r| !facts(r).is_some_and(|f| f.locked)),
            Column::Rating => rows.sort_by_cached_key(|r| std::cmp::Reverse(facts(r).map_or(0, |f| f.rating))),
        }
        if backwards {
            rows.reverse();
        }
        self.selected = chosen.and_then(|old| {
            rows.iter().position(|r| *r == old).or_else(|| rows.iter().position(|r| r.path == old.path))
        });
        self.rows = rows;
        self.stale = false;
        self.refreshed = Instant::now();
    }

    /// Busca las canciones de las listas inteligentes, si ha cambiado algo.
    fn fill_smart(&mut self) {
        if !std::mem::take(&mut self.unfilled) || !self.lists.iter().any(|l| l.rules.is_some()) {
            return;
        }
        let today = chrono::Local::now();
        // El historial tiene una lista por día, con la fecha por nombre.
        let mut played: HashMap<&Path, u32> = HashMap::new();
        for day in &self.history {
            let date = day.name.get(..10).and_then(|d| d.parse::<chrono::NaiveDate>().ok());
            let Some(ago) = date.map(|d| (today.date_naive() - d).num_days().max(0) as u32) else { continue };
            for track in &day.tracks {
                played.entry(track).and_modify(|least| *least = ago.min(*least)).or_insert(ago);
            }
        }
        let now = today.timestamp() as u64;
        let unknown = Facts::default();
        let mut found: Vec<Vec<PathBuf>> = vec![Vec::new(); self.lists.len()];
        for file in &self.files {
            let facts = self.catalog.get(&file.path).unwrap_or(&unknown);
            let name = if facts.title.is_empty() { stem(&file.path) } else { String::new() };
            let around = Around {
                title: if facts.title.is_empty() { &name } else { &facts.title },
                folder: &file.folder,
                played: played.get(file.path.as_path()).copied(),
                age: (file.stamp.modified > 0).then(|| (now.saturating_sub(file.stamp.modified) / 86_400) as u32),
            };
            for (list, found) in self.lists.iter().zip(&mut found) {
                if list.rules.as_ref().is_some_and(|r| r.accept(facts, around)) {
                    found.push(file.path.clone());
                }
            }
        }
        for (list, found) in self.lists.iter_mut().zip(found).filter(|(l, _)| l.rules.is_some()) {
            list.tracks = found;
        }
    }

    pub fn rate(&mut self, path: &Path, rating: u8) {
        self.catalog.edit(path, |f| f.rating = if f.rating == rating { 0 } else { rating });
        self.news();
    }

    pub fn paint(&mut self, path: &Path, color: u8) {
        self.catalog.edit(path, |f| f.color = color);
        self.news();
    }

    pub fn is_locked(&self, path: &Path) -> bool {
        self.catalog.get(path).is_some_and(|f| f.locked)
    }

    pub fn lock(&mut self, path: &Path, on: bool) {
        self.catalog.edit(path, |f| f.locked = on);
        self.news();
    }

    pub fn is_smart(&self, list: usize) -> bool {
        self.lists.get(list).is_some_and(|l| l.rules.is_some())
    }

    /// Cambia las condiciones de una lista inteligente.
    pub fn set_rules(&mut self, list: usize, rules: Rules) -> std::io::Result<()> {
        let Some(list) = self.lists.get_mut(list) else { return Ok(()) };
        list.rules = Some(rules);
        let result = list.save();
        self.unfilled = true;
        self.refresh();
        result
    }

    /// Añade canciones al final de una lista.
    pub fn add_to_list(&mut self, list: usize, tracks: &[PathBuf]) -> std::io::Result<()> {
        let Some(target) = self.lists.get_mut(list).filter(|l| l.rules.is_none()) else { return Ok(()) };
        target.tracks.extend_from_slice(tracks);
        let result = target.save();
        if self.source == Source::List(list) {
            self.refresh();
        }
        result
    }

    pub fn create_list(&mut self, rules: Option<Rules>) -> std::io::Result<usize> {
        let name = if rules.is_some() { tr("Lista inteligente") } else { tr("Lista nueva") };
        self.lists.push(List::create(Shelf::Lists, name, rules)?);
        self.news();
        Ok(self.lists.len() - 1)
    }

    pub fn delete_list(&mut self, index: usize) -> std::io::Result<()> {
        if index >= self.lists.len() {
            return Ok(());
        }
        let result = self.lists.remove(index).delete();
        match self.source {
            Source::List(i) if i == index => self.show(Source::Music),
            Source::List(i) if i > index => self.source = Source::List(i - 1),
            _ => {}
        }
        result
    }

    /// Cambia la lista que se está viendo y la guarda.
    pub fn edit_shown(&mut self, change: impl FnOnce(&mut List)) -> std::io::Result<()> {
        let Source::List(index) = self.source else { return Ok(()) };
        let Some(list) = self.lists.get_mut(index).filter(|l| l.rules.is_none()) else { return Ok(()) };
        change(list);
        let result = list.save();
        self.refresh();
        result
    }

    /// Apunta en el historial de hoy una canción que ya ha sonado un rato.
    pub fn log_play(&mut self, path: &Path) {
        self.played.insert(path.to_path_buf());
        self.catalog.edit(path, |f| f.plays += 1);
        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        if self.history.first().is_none_or(|l| l.name != today) {
            let Ok(list) = List::create(Shelf::History, &today, None) else { return };
            self.history.insert(0, list);
            if let Source::History(i) = &mut self.source {
                *i += 1;
            }
        }
        self.history[0].tracks.push(path.to_path_buf());
        let _ = self.history[0].save();
        self.news();
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        self.catalog.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn library() -> Library {
        let mut library = Library::new(|| {});
        library.catalog = Catalog::default();
        (library.lists, library.history) = (Vec::new(), Vec::new());
        let file = |folder: &str, name: &str| File {
            path: Path::new("/m").join(folder).join(name),
            stamp: Stamp::default(),
            folder: folder.into(),
        };
        library.root = Some("/m".into());
        library.files = vec![file("", "uno.mp3"), file("House", "dos.mp3"), file("Housemix", "tres.mp3")];
        for (file, title, bpm, key) in
            [("uno.mp3", "Zeta", 128.0, "8m"), ("House/dos.mp3", "", 0.0, ""), ("Housemix/tres.mp3", "Alfa", 120.5, "1d")]
        {
            let facts = Facts { title: title.into(), bpm, key: Key::from_code(key), ..Facts::default() };
            library.catalog.learn(Path::new("/m").join(file), facts);
        }
        library.refresh();
        library
    }

    fn names(library: &Library) -> Vec<String> {
        library.rows.iter().map(|r| stem(&r.path)).collect()
    }

    #[test]
    fn se_ordena_se_filtra_y_no_se_pierde_la_elegida() {
        let mut library = library();
        assert_eq!(names(&library), ["uno", "dos", "tres"]);
        library.selected = Some(0);
        library.sort_by(Column::Title);
        assert_eq!(names(&library), ["tres", "dos", "uno"]);
        assert_eq!(library.selected, Some(2));
        library.sort_by(Column::Bpm);
        assert_eq!(names(&library), ["tres", "uno", "dos"]);
        library.sort_by(Column::Bpm);
        assert_eq!(names(&library), ["dos", "uno", "tres"]);
        library.sort_by(Column::Bpm);
        assert_eq!((names(&library)[0].as_str(), library.sort), ("uno", (Column::Order, false)));
        library.sort_by(Column::Key);
        assert_eq!(names(&library), ["tres", "uno", "dos"]);

        library.filter = "zETA".into();
        library.refresh();
        assert_eq!(names(&library), ["uno"]);
        library.filter = "house".into();
        library.refresh();
        assert_eq!((names(&library), library.selected), (vec!["tres".into(), "dos".to_string()], None));
    }

    #[test]
    fn una_cancion_con_candado_conserva_su_bpm() {
        let mut library = library();
        let path = Path::new("/m/uno.mp3");
        library.note_study(path, Study { seconds: 60.0, bpm: 128.0, key: None });
        library.lock(path, true);
        library.note_study(path, Study { seconds: 60.0, bpm: 64.0, key: None });
        library.analyze_again(path);
        let facts = library.catalog.get(path).unwrap();
        assert_eq!((facts.bpm, facts.analyzed), (128.0, true));
        library.lock(path, false);
        library.note_study(path, Study { seconds: 60.0, bpm: 64.0, key: None });
        assert_eq!(library.catalog.get(path).unwrap().bpm, 64.0);

        library.lock(Path::new("/m/House/dos.mp3"), true);
        library.sort_by(Column::Locked);
        assert_eq!(names(&library)[0], "dos");
        library.paint(Path::new("/m/Housemix/tres.mp3"), 7);
        library.paint(path, 2);
        library.sort_by(Column::Color);
        assert_eq!(names(&library), ["uno", "tres", "dos"]);
    }

    #[test]
    fn una_lista_inteligente_se_llena_sola() {
        let mut library = library();
        library.lists = vec![List::default()];
        library.lists[0].rules = Rules::parse("todas\nbpm\tdesde\t121\n");
        library.unfilled = true;
        library.show(Source::List(0));
        assert_eq!(names(&library), ["uno"]);

        // Cambia con lo que se sabe de cada canción, no a mano.
        library.note_study(Path::new("/m/House/dos.mp3"), Study { seconds: 60.0, bpm: 125.0, key: None });
        library.refresh();
        assert_eq!(names(&library), ["uno", "dos"]);
        library.add_to_list(0, &["/m/otra.mp3".into()]).unwrap();
        library.edit_shown(|l| l.tracks.clear()).unwrap();
        assert_eq!(library.lists[0].tracks.len(), 2);

        let today = chrono::Local::now().format("%Y-%m-%d").to_string();
        library.history = vec![List::default()];
        (library.history[0].name, library.history[0].tracks) = (today, vec!["/m/uno.mp3".into()]);
        library.lists[0].rules = Rules::parse("todas\nsono\tdentro\t1\n");
        library.news();
        library.refresh();
        assert_eq!(names(&library), ["uno"]);
        library.lists[0].rules = Rules::parse("todas\nsono\tfuera\t1\n");
        library.news();
        library.refresh();
        assert_eq!(names(&library), ["dos", "tres"]);
    }

    #[test]
    fn el_arbol_incluye_las_carpetas_intermedias() {
        let file = |folder: &str| File {
            path: "x.mp3".into(),
            stamp: Stamp::default(),
            folder: folder.replace('/', std::path::MAIN_SEPARATOR_STR),
        };
        let found = tree(&["", "b/2/x", "b/2/x", "B-side", "a", "b/10"].map(file));
        let found: Vec<String> = found.iter().map(|f| f.replace(std::path::MAIN_SEPARATOR, "/")).collect();
        assert_eq!(found, ["a", "b", "b/10", "b/2", "b/2/x", "B-side"]);
    }

    #[test]
    fn una_carpeta_no_incluye_otra_que_empieza_igual() {
        let mut library = library();
        library.show(Source::Folder("House".into()));
        assert_eq!(names(&library), ["dos"]);
    }

    #[test]
    fn un_favorito_lleva_a_lo_suyo_mientras_exista() {
        let mut library = library();
        library.folders = vec!["House".into()];
        assert_eq!(library.resolve(&Favorite::Folder("House".into())), Some(Source::Folder("House".into())));
        assert_eq!(library.resolve(&Favorite::Folder("Techno".into())), None);
        assert_eq!((library.resolve(&Favorite::List("x".into())), library.resolve(&Favorite::History)), (None, None));
        let deep = format!("House{}Deep", std::path::MAIN_SEPARATOR);
        assert_eq!((library.name(&Favorite::Folder(deep)), library.name(&Favorite::Music)), ("Deep".into(), "m".into()));
    }

    #[test]
    fn lee_la_carpeta_y_analiza_las_canciones() {
        let mut library = library();
        library.open_folder(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos"));
        let start = Instant::now();
        let done = |l: &Library| !l.rows.is_empty() && l.rows.iter().all(|r| l.catalog.get(&r.path).is_some_and(|f| f.analyzed));
        while !(done(&library) && library.pending() == 0) {
            assert!(start.elapsed() < Duration::from_secs(30));
            library.poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        let mp3 = library.rows.iter().find(|r| r.path.extension().is_some_and(|e| e == "mp3")).unwrap();
        assert!(library.catalog.get(&mp3.path).unwrap().seconds > 0.0);
    }
}
