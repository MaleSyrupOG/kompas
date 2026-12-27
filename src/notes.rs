//! Lo que Kompas recuerda de cada pista: la rejilla retocada a mano y los puntos guardados.
//!
//! Se guarda aparte, sin tocar nunca el archivo de música. La clave sale del
//! contenido, así que mover o cambiar de nombre el archivo no pierde los retoques.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

use crate::{
    grid::{Grid, Marker},
    settings,
};

/// Identifica un archivo por su tamaño y un trozo de su parte central.
pub fn key(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(size / 2)).ok()?;
    let mut part = Vec::new();
    file.take(64 * 1024).read_to_end(&mut part).ok()?;
    let hash = part.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ *b as u64).wrapping_mul(0x100_0000_01b3));
    Some(format!("{size:x}-{hash:016x}"))
}

fn file(key: &str) -> Option<PathBuf> {
    Some(settings::folder()?.join("pistas").join(format!("{key}.txt")))
}

/// Puntos guardados por pista.
pub const SLOTS: usize = 8;

/// Punto guardado, en muestras. Con final, es un bucle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hotcue {
    pub frame: f64,
    pub end: Option<f64>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Notes {
    /// Solo si se ha retocado: la detectada se vuelve a calcular.
    pub grid: Option<Grid>,
    pub hotcues: [Option<Hotcue>; SLOTS],
}

impl Notes {
    pub fn load(key: &str) -> Self {
        let text = file(key).and_then(|path| std::fs::read_to_string(path).ok());
        text.map_or_else(Self::default, |t| Self::parse(&t))
    }

    /// Si no se puede escribir, los cambios duran hasta cerrar la aplicación.
    pub fn save(&self, key: &str) {
        let Some(path) = file(key) else { return };
        if *self == Self::default() {
            let _ = std::fs::remove_file(path);
            return;
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, self.to_text());
    }

    fn to_text(&self) -> String {
        let markers = self.grid.iter().flat_map(|g| g.markers());
        let mut text: String = markers.map(|m| format!("golpe={} {}\n", m.frame, m.beat)).collect();
        for (slot, cue) in self.hotcues.iter().enumerate() {
            if let Some(Hotcue { frame, end }) = cue {
                let end = end.map_or(String::new(), |e| format!(" {e}"));
                text += &format!("punto={} {frame}{end}\n", slot + 1);
            }
        }
        text
    }

    fn parse(text: &str) -> Self {
        let mut notes = Self::default();
        let mut markers = Vec::new();
        for (name, value) in text.lines().filter_map(|l| l.split_once('=')) {
            let Ok(numbers) = value.split_whitespace().map(str::parse).collect::<Result<Vec<f64>, _>>() else {
                continue;
            };
            match (name, numbers.as_slice()) {
                ("golpe", &[frame, beat]) => markers.push(Marker { frame, beat }),
                ("punto", &[slot, frame, ref rest @ ..]) if slot >= 1.0 && frame >= 0.0 => {
                    if let Some(place) = notes.hotcues.get_mut(slot as usize - 1) {
                        *place = Some(Hotcue { frame, end: rest.first().copied().filter(|e| *e > frame) });
                    }
                }
                _ => {}
            }
        }
        notes.grid = Grid::from_markers(markers);
        notes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_recupera_igual() {
        let mut notes = Notes { grid: Some(Grid::constant(1234.567, 21_533.203_125).shifted(0.1)), ..Notes::default() };
        notes.hotcues[0] = Some(Hotcue { frame: 0.0, end: None });
        notes.hotcues[7] = Some(Hotcue { frame: 100.25, end: Some(200.5) });
        assert_eq!(Notes::parse(&notes.to_text()), notes);
        assert_eq!(Notes::parse("golpe=1 x\nnada\npunto=9 5\npunto=0 5\npunto=\n"), Notes::default());
    }

    #[test]
    fn la_clave_no_depende_del_nombre() {
        let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos");
        let copy = std::env::temp_dir().join("kompas-copia.mp3");
        std::fs::copy(data.join("tono.mp3"), &copy).unwrap();
        assert_eq!(key(&copy), key(&data.join("tono.mp3")));
        assert_ne!(key(&copy), key(&data.join("tono.flac")));
        let _ = std::fs::remove_file(copy);
    }
}
