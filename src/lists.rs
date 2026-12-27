//! Listas de canciones e historial, en archivos M3U que también abren otros programas.

use std::path::{Path, PathBuf};

use crate::settings;

#[derive(Clone, Debug, PartialEq)]
pub struct List {
    pub name: String,
    pub tracks: Vec<PathBuf>,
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
        if file.extension()? != "m3u8" {
            return None;
        }
        let text = std::fs::read_to_string(file).ok()?;
        let tracks = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(PathBuf::from);
        Some(Self { name: file.file_stem()?.to_string_lossy().into(), tracks: tracks.collect(), file: file.into() })
    }

    /// Una lista nueva y vacía. Si el nombre ya está en uso, le añade un número.
    pub fn create(shelf: Shelf, name: &str) -> std::io::Result<Self> {
        let folder = shelf.folder().ok_or(std::io::ErrorKind::NotFound)?;
        Self::create_in(&folder, name)
    }

    fn create_in(folder: &Path, name: &str) -> std::io::Result<Self> {
        std::fs::create_dir_all(folder)?;
        let list = Self { name: String::new(), tracks: Vec::new(), file: folder.join("x") };
        let file = list.free(name).ok_or(std::io::ErrorKind::InvalidInput)?;
        let list = Self { name: file.file_stem().unwrap_or_default().to_string_lossy().into(), file, ..list };
        list.save()?;
        Ok(list)
    }

    /// Un archivo sin usar para ese nombre, en la misma carpeta.
    fn free(&self, name: &str) -> Option<PathBuf> {
        let name = safe(name);
        let options = (1..1000).map(|n| if n == 1 { format!("{name}.m3u8") } else { format!("{name} ({n}).m3u8") });
        options.map(|n| self.file.with_file_name(n)).find(|f| !name.is_empty() && !f.exists())
    }

    pub fn save(&self) -> std::io::Result<()> {
        let mut text = String::from("#EXTM3U\n");
        for track in &self.tracks {
            text += &format!("{}\n", track.display());
        }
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
        let mut list = List::create_in(&folder, "Viernes: AC/DC?").unwrap();
        assert_eq!(list.name, "Viernes- AC-DC-");
        list.tracks = ["C:\\Música\\á.mp3", "b.flac", "c.wav"].map(PathBuf::from).into();
        list.shift(0, 3);
        list.shift(1, 0);
        assert_eq!(list.tracks, ["c.wav", "b.flac", "C:\\Música\\á.mp3"].map(PathBuf::from));
        list.save().unwrap();
        assert_eq!(List::load(&list.file), Some(list.clone()));

        let mut other = List::create_in(&folder, "Viernes- AC-DC-").unwrap();
        assert_eq!(other.name, "Viernes- AC-DC- (2)");
        other.rename("Sábado").unwrap();
        assert!(other.rename("  ").is_err());
        assert_eq!(List::load(&folder.join("Sábado.m3u8")), Some(other.clone()));
        other.delete().unwrap();
        list.delete().unwrap();
        assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);
        std::fs::remove_dir_all(folder).unwrap();
    }
}
