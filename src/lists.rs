//! Listas de canciones e historial, en archivos M3U que también abren otros programas.
//! Las listas inteligentes guardan sus condiciones en un archivo de texto.

use std::path::{Path, PathBuf};

use crate::{settings, smart::Rules};

const PLAIN: &str = "m3u8";
const SMART: &str = "inteligente";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct List {
    pub name: String,
    pub tracks: Vec<PathBuf>,
    /// Condiciones, si es inteligente. Entonces las canciones no se guardan: se buscan.
    pub rules: Option<Rules>,
    file: PathBuf,
}

/// Dónde va cada clase de lista dentro de la carpeta de Kompas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shelf {
    Lists,
    History,
}

impl Shelf {
    fn folder(self) -> Option<PathBuf> {
        Some(settings::folder()?.join(match self {
            Shelf::Lists => "listas",
            Shelf::History => "historial",
        }))
    }

    /// Todas las listas, por orden alfabético; el historial, de lo último a lo primero.
    pub fn read(self) -> Vec<List> {
        let Some(items) = self.folder().and_then(|f| std::fs::read_dir(f).ok()) else { return Vec::new() };
        let mut lists: Vec<List> = items.flatten().filter_map(|item| List::load(&item.path())).collect();
        lists.sort_by_key(|l| l.name.to_lowercase());
        if self == Shelf::History {
            lists.reverse();
        }
        lists
    }
}

/// Nombre que se puede dar a un archivo en Windows.
pub(crate) fn safe(name: &str) -> String {
    let name: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { '-' } else { c }).collect();
    name.trim().trim_end_matches('.').chars().take(100).collect()
}

impl List {
    fn load(file: &Path) -> Option<Self> {
        let smart = file.extension()? == SMART;
        if !smart && file.extension()? != PLAIN {
            return None;
        }
        let text = std::fs::read_to_string(file).ok()?;
        let name = file.file_stem()?.to_string_lossy().into();
        if smart {
            return Some(Self { name, tracks: Vec::new(), rules: Some(Rules::parse(&text)?), file: file.into() });
        }
        let tracks = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(PathBuf::from);
        Some(Self { name, tracks: tracks.collect(), rules: None, file: file.into() })
    }

    /// Una lista nueva y vacía. Si el nombre ya está en uso, le añade un número.
    pub fn create(shelf: Shelf, name: &str, rules: Option<Rules>) -> std::io::Result<Self> {
        let folder = shelf.folder().ok_or(std::io::ErrorKind::NotFound)?;
        Self::create_in(&folder, name, rules)
    }

    fn create_in(folder: &Path, name: &str, rules: Option<Rules>) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let list = Self { name: String::new(), tracks: Vec::new(), rules, file: folder.join("x") };
        let file = list.free(name).ok_or(std::io::ErrorKind::InvalidInput)?;
        let list = Self { name: file.file_stem().unwrap_or_default().to_string_lossy().into(), file, ..list };
        list.save()?;
        Ok(list)
    }

    /// Un archivo sin usar para ese nombre, en la misma carpeta.
    fn free(&self, name: &str) -> Option<PathBuf> {
        let name = safe(name);
        let options = (1..1000).map(|n| if n == 1 { name.clone() } else { format!("{name} ({n})") });
        // Tampoco vale el de una lista de la otra clase.
        let [taken, wanted] = if self.rules.is_some() { [PLAIN, SMART] } else { [SMART, PLAIN] };
        let place = |name: &str, extension| self.file.with_file_name(format!("{name}.{extension}"));
        let free = |n: &String| !place(n, taken).exists() && !place(n, wanted).exists();
        options.filter(|_| !name.is_empty()).find(free).map(|n| place(&n, wanted))
    }

    pub fn save(&self) -> std::io::Result<()> {
        let text = self.rules.as_ref().map_or_else(
            || self.tracks.iter().fold("#EXTM3U\n".into(), |text, track| format!("{text}{}\n", track.display())),
            Rules::to_text,
        );
        let draft = self.file.with_extension("nuevo");
        std::fs::write(&draft, text)?;
        std::fs::rename(draft, &self.file)
    }

    pub fn rename(&mut self, name: &str) -> std::io::Result<()> {
        if safe(name) == self.name {
            return Ok(());
        }
        let file = self.free(name).ok_or(std::io::ErrorKind::InvalidInput)?;
        std::fs::rename(&self.file, &file)?;
        self.name = file.file_stem().unwrap_or_default().to_string_lossy().into();
        self.file = file;
        Ok(())
    }

    pub fn delete(self) -> std::io::Result<()> {
        std::fs::remove_file(self.file)
    }

    /// Lleva la canción de `from` a delante de la que ahora está en `to`.
    pub fn shift(&mut self, from: usize, to: usize) {
        if from < self.tracks.len() && to <= self.tracks.len() {
            let track = self.tracks.remove(from);
            self.tracks.insert(if to > from { to - 1 } else { to }, track);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn una_lista_se_crea_se_cambia_y_se_borra() {
        let folder = std::env::temp_dir().join(format!("kompas-listas-{}", std::process::id()));
        let mut list = List::create_in(&folder, "Viernes: AC/DC?", None).unwrap();
        assert_eq!(list.name, "Viernes- AC-DC-");
        list.tracks = ["C:\\Música\\á.mp3", "b.flac", "c.wav"].map(PathBuf::from).into();
        list.shift(0, 3);
        list.shift(1, 0);
        assert_eq!(list.tracks, ["c.wav", "b.flac", "C:\\Música\\á.mp3"].map(PathBuf::from));
        list.save().unwrap();
        assert_eq!(List::load(&list.file), Some(list.clone()));

        let mut other = List::create_in(&folder, "Viernes- AC-DC-", None).unwrap();
        assert_eq!(other.name, "Viernes- AC-DC- (2)");
        other.rename("Sábado").unwrap();
        assert!(other.rename("  ").is_err());
        assert_eq!(List::load(&folder.join("Sábado.m3u8")), Some(other.clone()));

        // Una inteligente guarda sus condiciones, y no repite el nombre de otra.
        let smart = List::create_in(&folder, "Sábado", Some(Rules::default())).unwrap();
        assert_eq!(smart.name, "Sábado (2)");
        assert_eq!(List::load(&smart.file), Some(smart.clone()));
        smart.delete().unwrap();

        other.delete().unwrap();
        list.delete().unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
