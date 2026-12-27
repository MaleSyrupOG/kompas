//! Lo que Kompas recuerda de cada pista: de momento, la rejilla retocada a mano.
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

pub fn load_grid(key: &str) -> Option<Grid> {
    parse(&std::fs::read_to_string(file(key)?).ok()?)
}

pub fn save_grid(key: &str, grid: &Grid) {
    if let Some(path) = file(key) {
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(path, to_text(grid));
    }
}

/// Olvida los retoques para volver a la rejilla detectada.
pub fn forget_grid(key: &str) {
    if let Some(path) = file(key) {
        let _ = std::fs::remove_file(path);
    }
}

fn to_text(grid: &Grid) -> String {
    grid.markers().iter().map(|m| format!("golpe={} {}\n", m.frame, m.beat)).collect()
}

fn parse(text: &str) -> Option<Grid> {
    let marker = |line: &str| {
        let (frame, beat) = line.strip_prefix("golpe=")?.split_once(' ')?;
        Some(Marker { frame: frame.parse().ok()?, beat: beat.trim().parse().ok()? })
    };
    Grid::from_markers(text.lines().filter_map(marker).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_rejilla_se_recupera_igual() {
        let grid = Grid::constant(1234.567, 21_533.203_125).shifted(0.1);
        assert_eq!(parse(&to_text(&grid)), Some(grid));
        assert_eq!(parse("golpe=1 x\nnada\n"), None);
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
