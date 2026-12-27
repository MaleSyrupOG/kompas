//! Lista de canciones de una carpeta y carga de pistas en segundo plano.

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, Sender, channel},
    },
};

use crate::{
    analysis,
    grid::Grid,
    loudness::{self, Loudness},
    notes::{self, Notes},
    track::{EXTENSIONS, Track},
};

const MAX_ENTRIES: usize = 50_000;
const MAX_DEPTH: usize = 12;

pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    /// Carpeta, relativa a la elegida.
    pub folder: String,
    search: String,
}

/// Pista lista para un plato, con lo que se sabe de ella.
pub struct Loaded {
    pub track: Arc<Track>,
    pub path: PathBuf,
    pub grid: Option<Arc<Grid>>,
    pub loudness: Option<Loudness>,
    pub notes: Notes,
    /// Con esta clave se guardan sus notas.
    pub key: Option<String>,
}

pub enum Event {
    Folder { root: PathBuf, entries: Vec<Entry> },
    Track { deck: usize, request: u64, result: Result<Loaded, String> },
    /// Rejilla recién detectada para la pista de un plato.
    Grid { deck: usize, request: u64, grid: Option<Arc<Grid>> },
}

pub struct Library {
    pub root: Option<PathBuf>,
    pub entries: Vec<Entry>,
    pub filter: String,
    /// Índices de `entries` que coinciden con la búsqueda.
    pub visible: Vec<usize>,
    pub scanning: bool,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
}

impl Default for Library {
    fn default() -> Self {
        let (sender, receiver) = channel();
        Self {
            root: None,
            entries: Vec::new(),
            filter: String::new(),
            visible: Vec::new(),
            scanning: false,
            sender,
            receiver,
        }
    }
}

pub fn is_audio(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| EXTENSIONS.iter().any(|x| x.eq_ignore_ascii_case(e)))
}

pub fn scan(root: &Path) -> Vec<Entry> {
    let mut entries = Vec::new();
    let mut pending = vec![(root.to_path_buf(), 0)];
    while let Some((dir, depth)) = pending.pop() {
        let Ok(items) = std::fs::read_dir(&dir) else { continue };
        for item in items.flatten() {
            // `file_type` no sigue enlaces, así que no hay bucles.
            let Ok(kind) = item.file_type() else { continue };
            let path = item.path();
            if kind.is_dir() && depth < MAX_DEPTH {
                pending.push((path, depth + 1));
            } else if kind.is_file() && is_audio(&path) && entries.len() < MAX_ENTRIES {
                let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                let folder = dir.strip_prefix(root).unwrap_or(&dir).display().to_string();
                let search = format!("{name} {folder}").to_lowercase();
                entries.push(Entry { path, name, folder, search });
            }
        }
    }
    entries.sort_by(|a, b| a.search.cmp(&b.search));
    entries
}

fn load(path: &Path) -> Result<Loaded, String> {
    let track = Track::load(path)?;
    let key = notes::key(path);
    let notes = key.as_deref().map_or_else(Notes::default, Notes::load);
    let (grid, loudness) = std::thread::scope(|s| {
        let loudness = s.spawn(|| loudness::measure(&track.samples, track.sample_rate));
        let detect = || analysis::detect(&track.samples, track.sample_rate);
        (notes.grid.clone().or_else(detect), loudness.join().ok().flatten())
    });
    Ok(Loaded { track, path: path.to_path_buf(), grid: grid.map(Arc::new), loudness, notes, key })
}

impl Library {
    pub fn open_folder(&mut self, root: PathBuf, wake: impl Fn() + Send + 'static) {
        self.scanning = true;
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let entries = scan(&root);
            let _ = sender.send(Event::Folder { root, entries });
            wake();
        });
    }

    pub fn load_track(
        &self,
        deck: usize,
        request: u64,
        path: PathBuf,
        wake: impl Fn() + Send + 'static,
    ) {
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            // Un archivo dañado no debe cerrar la aplicación en mitad de una sesión.
            let result = std::panic::catch_unwind(|| load(&path))
                .unwrap_or_else(|_| Err("El archivo está dañado".into()));
            let _ = sender.send(Event::Track { deck, request, result });
            wake();
        });
    }

    /// Vuelve a buscar el ritmo de una pista ya cargada.
    pub fn detect(&self, deck: usize, request: u64, track: Arc<Track>, wake: impl Fn() + Send + 'static) {
        let sender = self.sender.clone();
        std::thread::spawn(move || {
            let grid = analysis::detect(&track.samples, track.sample_rate).map(Arc::new);
            let _ = sender.send(Event::Grid { deck, request, grid });
            wake();
        });
    }

    pub fn poll(&mut self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }

    pub fn set_entries(&mut self, root: PathBuf, entries: Vec<Entry>) {
        self.root = Some(root);
        self.entries = entries;
        self.scanning = false;
        self.apply_filter();
    }

    pub fn apply_filter(&mut self) {
        let text = self.filter.to_lowercase();
        let words: Vec<&str> = text.split_whitespace().collect();
        self.visible = (0..self.entries.len())
            .filter(|i| words.iter().all(|w| self.entries[*i].search.contains(w)))
            .collect();
    }
}
