//! Lo que Kompas sabe de cada archivo de música: etiquetas, BPM, tono, valoración y
//! veces que ha sonado. Se guarda en un archivo de texto para no analizarlo dos veces.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use crate::{cd, notes, settings, tonality::Key, track};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    /// Tamaño y fecha: si cambian, el archivo es otro.
    pub stamp: Stamp,
    /// La misma clave que usan sus notas. Sale del contenido, no del nombre.
    pub id: String,
    pub title: String,
    pub artist: String,
    pub genre: String,
    /// 0 si aún no se sabe.
    pub seconds: f32,
    pub bpm: f32,
    pub key: Option<Key>,
    /// Ya se le ha buscado el BPM y el tono, aunque no se hayan encontrado.
    pub analyzed: bool,
    /// De 0, sin valorar, a 5.
    pub rating: u8,
    pub plays: u32,
    /// Marca de color, del 1 a [`COLORS`]. 0 si no tiene.
    pub color: u8,
    /// Su BPM, su tono y su rejilla ya no se tocan.
    pub locked: bool,
}

pub const COLORS: usize = 7;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stamp {
    pub size: u64,
    pub modified: u64,
}

impl Stamp {
    pub fn of(path: &Path, data: &std::fs::Metadata) -> Self {
        // Los archivos de todos los CD tienen el mismo nombre, tamaño y fecha.
        if cd::is_piece(path) {
            return cd::Piece::read(path).map_or(Self::default(), |p| p.stamp);
        }
        let modified = data.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
        Self { size: data.len(), modified: modified.map_or(0, |d| d.as_secs()) }
    }
}

impl Facts {
    /// Lee las etiquetas del archivo.
    pub fn read(path: &Path, stamp: Stamp) -> Self {
        let info = track::info(path).unwrap_or_default();
        Self {
            stamp,
            id: notes::key(path).unwrap_or_default(),
            title: info.title.unwrap_or_default(),
            artist: info.artist.unwrap_or_default(),
            genre: info.genre.unwrap_or_default(),
            seconds: info.seconds.unwrap_or(0.0) as f32,
            ..Self::default()
        }
    }

    fn to_line(&self, path: &Path) -> String {
        let clean = |text: &str| text.replace(['\t', '\n', '\r'], " ");
        format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}{}\t{}\t{}\t{}\t{}\n",
            self.stamp.size,
            self.stamp.modified,
            self.id,
            self.seconds,
            self.bpm,
            self.key.map_or(String::new(), Key::code),
            self.analyzed as u8,
            self.rating,
            self.plays,
            self.color,
            if self.locked { "c" } else { "" },
            clean(&self.title),
            clean(&self.artist),
            clean(&self.genre),
            path.display()
        )
    }

    fn from_line(line: &str) -> Option<(PathBuf, Self)> {
        let parts: Vec<&str> = line.splitn(14, '\t').collect();
        // Hasta la 0.12 no se guardaba el género. Sin fecha, se vuelven a leer sus etiquetas.
        // Hasta la 0.15, ni el color ni el candado.
        let (old, plain) = (parts.len() == 12, parts.len() < 14);
        let mut parts = parts.into_iter();
        let mut next = || parts.next();
        let mut facts = Self {
            stamp: Stamp { size: next()?.parse().ok()?, modified: next()?.parse().ok()? },
            id: next()?.into(),
            seconds: next()?.parse().ok()?,
            bpm: next()?.parse().ok()?,
            key: Key::from_code(next()?),
            analyzed: next()? == "1",
            rating: next()?.parse::<u8>().ok()?.min(5),
            plays: next()?.parse().ok()?,
            color: 0,
            locked: false,
            title: String::new(),
            artist: String::new(),
            genre: String::new(),
        };
        if !plain {
            let marks = next()?;
            facts.locked = marks.ends_with('c');
            facts.color = marks.trim_end_matches('c').parse().ok().filter(|c| *c as usize <= COLORS)?;
        }
        (facts.title, facts.artist) = (next()?.into(), next()?.into());
        if old {
            facts.stamp = Stamp::default();
        } else {
            facts.genre = next()?.into();
        }
        Some((next()?.into(), facts))
    }
}

#[derive(Default)]
pub struct Catalog {
    facts: HashMap<PathBuf, Facts>,
    /// Dónde está cada contenido, para reconocer un archivo que se ha movido.
    places: HashMap<String, PathBuf>,
    changed: bool,
    /// Dónde se guarda. Sin archivo, solo vive en memoria.
    file: Option<PathBuf>,
}

impl Catalog {
    pub fn load() -> Self {
        let file = settings::folder().map(|f| f.join("coleccion.txt"));
        let text = file.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
        Self { file, ..text.map_or_else(Self::default, |t| Self::parse(&t)) }
    }

    fn parse(text: &str) -> Self {
        let mut catalog = Self::default();
        for (path, facts) in text.lines().filter_map(Facts::from_line) {
            catalog.insert(path, facts);
        }
        catalog.changed = false;
        catalog
    }

    fn to_text(&self) -> String {
        let mut lines: Vec<String> = self.facts.iter().map(|(path, facts)| facts.to_line(path)).collect();
        lines.sort_unstable();
        lines.concat()
    }

    /// Guarda los cambios. Escribe al lado y luego cambia el nombre: un corte a medias
    /// no estropea lo que había.
    pub fn save(&mut self) {
        if !std::mem::take(&mut self.changed) {
            return;
        }
        let Some(file) = &self.file else { return };
        if let Some(dir) = file.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let draft = file.with_extension("nuevo");
        if std::fs::write(&draft, self.to_text()).is_ok() {
            let _ = std::fs::rename(draft, file);
        }
    }

    pub fn get(&self, path: &Path) -> Option<&Facts> {
        self.facts.get(path)
    }

    /// Lo que se sabe del archivo, si no ha cambiado desde entonces.
    pub fn fresh(&self, path: &Path, stamp: Stamp) -> Option<&Facts> {
        self.get(path).filter(|f| f.stamp == stamp)
    }

    /// Anota lo leído de un archivo. Si es uno conocido que ha cambiado de sitio, de
    /// nombre o de etiquetas, conserva lo que se sabía de él.
    pub fn learn(&mut self, path: PathBuf, mut facts: Facts) {
        let known = self.places.get(&facts.id).and_then(|p| self.facts.get(p));
        if let Some(old) = known.filter(|_| !facts.id.is_empty()) {
            (facts.rating, facts.plays) = (old.rating, old.plays);
            (facts.color, facts.locked) = (old.color, old.locked);
            if !facts.analyzed && old.analyzed {
                (facts.bpm, facts.key, facts.analyzed) = (old.bpm, old.key, true);
                facts.seconds = old.seconds;
            }
        }
        self.insert(path, facts);
    }

    fn insert(&mut self, path: PathBuf, facts: Facts) {
        if !facts.id.is_empty() {
            self.places.insert(facts.id.clone(), path.clone());
        }
        self.facts.insert(path, facts);
        self.changed = true;
    }

    /// Cambia algo de un archivo conocido.
    pub fn edit(&mut self, path: &Path, change: impl FnOnce(&mut Facts)) {
        if let Some(facts) = self.facts.get_mut(path) {
            change(facts);
            self.changed = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(id: &str) -> Facts {
        Facts {
            stamp: Stamp { size: 10, modified: 20 },
            id: id.into(),
            title: "Título: 東京".into(),
            artist: "A & B".into(),
            genre: "House".into(),
            seconds: 361.25,
            bpm: 127.98,
            key: Key::from_code("8m"),
            analyzed: true,
            rating: 4,
            plays: 3,
            color: 5,
            locked: true,
        }
    }

    #[test]
    fn se_guarda_y_se_recupera_igual() {
        let mut catalog = Catalog::default();
        catalog.learn("C:\\Música\\uno.mp3".into(), facts("1"));
        catalog.learn("C:\\Música\\dos.mp3".into(), Facts::default());
        let again = Catalog::parse(&catalog.to_text());
        assert_eq!(again.facts, catalog.facts);
        let old = Catalog::parse("10\t20\tx\t61.5\t128\t8m\t1\t4\t3\tUno\tAna\tC:\\uno.mp3\n");
        let old = old.get(Path::new("C:\\uno.mp3")).unwrap();
        assert_eq!((old.stamp, old.rating, old.artist.as_str(), old.genre.as_str()), (Stamp::default(), 4, "Ana", ""));
        let old = Catalog::parse("10\t20\tx\t61.5\t128\t8m\t1\t4\t3\tUno\tAna\tHouse\tC:\\uno.mp3\n");
        let old = old.get(Path::new("C:\\uno.mp3")).unwrap();
        assert_eq!((old.title.as_str(), old.genre.as_str(), old.color, old.locked), ("Uno", "House", 0, false));
        assert!(Catalog::parse("nada\n\t\t\n1\t2\n").facts.is_empty());
    }

    #[test]
    fn un_archivo_movido_conserva_lo_que_se_sabia() {
        let mut catalog = Catalog::default();
        catalog.learn("a/uno.mp3".into(), facts("1"));
        let read = Facts { id: "1".into(), title: "Otro título".into(), ..Facts::default() };
        catalog.learn("b/uno.mp3".into(), read);
        let moved = catalog.get(Path::new("b/uno.mp3")).unwrap();
        assert_eq!((moved.rating, moved.bpm, moved.key), (4, 127.98, Key::from_code("8m")));
        assert_eq!((moved.color, moved.locked), (5, true));
        assert_eq!(moved.title, "Otro título");
        assert!(catalog.fresh(Path::new("b/uno.mp3"), Stamp { size: 1, modified: 1 }).is_none());
        catalog.edit(Path::new("b/uno.mp3"), |f| f.rating = 1);
        assert_eq!(catalog.get(Path::new("b/uno.mp3")).unwrap().rating, 1);
    }
}
