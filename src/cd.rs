//! CD de audio. Windows enseña cada pista como un archivo `.cda` de 44 bytes que solo dice cuál
//! es; el sonido se le pide al lector, sector a sector.

use std::{
    io,
    path::{Path, PathBuf},
};

use crate::catalog::Stamp;
use crate::language::tr;

pub const RATE: u32 = 44_100;
/// Sectores por segundo, muestras de cada uno y lo que ocupan.
const SPEED: u32 = 75;
const SECTOR: usize = 588;
const BYTES: usize = SECTOR * 4;
/// Sectores que se piden de una vez: casi 64 KB, el máximo de muchos lectores.
const BATCH: u32 = 26;
/// Un arañazo se queda en silencio. Si dura más de esto, es que el disco ya no está.
const LOST: u32 = SPEED * 2;
/// Lo que ocupa el paso de la parte de música a la de datos en un disco con las dos.
const GAP: u32 = 11_400;

/// Pista de un CD, tal como la describe su archivo `.cda`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Piece {
    pub number: u8,
    pub seconds: f64,
    /// Sale de lo que identifica al disco y a la pista: otro disco en el mismo lector es otra cosa.
    pub stamp: Stamp,
}

/// Si el archivo es una pista de CD.
pub fn is_piece(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("cda"))
}

/// Las pistas de los CD que haya puestos.
pub fn pieces() -> Vec<PathBuf> {
    let items = system::drives().into_iter().filter_map(|root| std::fs::read_dir(root).ok()).flatten().flatten();
    let mut all: Vec<PathBuf> = items.map(|item| item.path()).filter(|path| is_piece(path)).collect();
    all.sort();
    all
}

impl Piece {
    pub fn read(path: &Path) -> Result<Self, String> {
        system::quiet();
        let data = std::fs::read(path).map_err(|e| trf!("No se puede leer el CD: {}", e))?;
        Self::parse(&data).ok_or(tr("No es una pista de CD").into())
    }

    fn parse(data: &[u8]) -> Option<Self> {
        let word = |at: usize| Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?));
        if data.get(..4)? != b"RIFF" || data.get(8..16)? != b"CDDAfmt " {
            return None;
        }
        let number = data[22..].first().copied().filter(|n| (1..=99).contains(n))?;
        let mix = |h: u64, v: u32| (h ^ v as u64).wrapping_mul(0x100_0000_01b3);
        let (serial, first, sectors) = (word(24)?, word(28)?, word(32)?);
        let modified = [number as u32, serial, first, sectors].into_iter().fold(0xcbf2_9ce4_8422_2325, mix);
        // Una pista de cero sectores no existe, y un CD no llega a 100 minutos.
        let seconds = Some(sectors as f64 / SPEED as f64).filter(|s| (0.01..6000.0).contains(s))?;
        Some(Self { number, seconds, stamp: Stamp { size: data.len() as u64, modified } })
    }

    pub fn title(&self) -> String {
        trf!("Pista {}", self.number)
    }
}

/// Pone en `out` los sectores que empiezan en el que se le dice.
type Fetch = Box<dyn FnMut(u32, &mut [u8]) -> io::Result<()> + Send>;

/// Lee una pista poco a poco.
pub struct Reader {
    fetch: Fetch,
    next: u32,
    end: u32,
    data: Vec<u8>,
    /// Sectores seguidos que no se han podido leer.
    missed: u32,
}

impl Reader {
    pub fn open(path: &Path) -> Result<Self, String> {
        let piece = Piece::read(path)?;
        let (toc, fetch) = system::open(path).map_err(|e| trf!("No se puede leer el CD: {}", e))?;
        let [first, end] = span(&toc, piece.number).ok_or(tr("Esa pista del CD no es de música"))?;
        Ok(Self::new(fetch, first, end))
    }

    fn new(fetch: Fetch, first: u32, end: u32) -> Self {
        Self { fetch, next: first, end, data: Vec::new(), missed: 0 }
    }

    /// Muestras que faltan.
    pub fn left(&self) -> usize {
        (self.end - self.next) as usize * SECTOR
    }

    /// El disco ha dejado de responder.
    pub fn lost(&self) -> bool {
        self.missed > LOST
    }

    /// Añade a `frames` el siguiente trozo. Devuelve si había algo más.
    pub fn read(&mut self, frames: &mut Vec<[i16; 2]>) -> bool {
        let count = BATCH.min(self.end - self.next);
        if count == 0 || self.lost() {
            return false;
        }
        self.data.resize(count as usize * BYTES, 0);
        if (self.fetch)(self.next, &mut self.data).is_ok() {
            self.missed = 0;
        } else {
            // De uno en uno, para perder solo lo que esté dañado.
            for (i, sector) in self.data.as_chunks_mut::<BYTES>().0.iter_mut().enumerate() {
                let at = self.next + i as u32;
                if self.missed <= LOST && (0..3).any(|_| (self.fetch)(at, sector).is_ok()) {
                    self.missed = 0;
                } else {
                    sector.fill(0);
                    self.missed += 1;
                }
            }
        }
        self.next += count;
        let sample = |b: &[u8; 4]| [i16::from_le_bytes([b[0], b[1]]), i16::from_le_bytes([b[2], b[3]])];
        frames.extend(self.data.as_chunks().0.iter().map(sample));
        true
    }
}

/// Entrada del índice del disco: el número de la pista, si es de datos y dónde empieza, en
/// minutos, segundos y sectores.
#[derive(Clone, Copy, Debug)]
struct Entry {
    number: u8,
    data: bool,
    at: [u8; 3],
}

/// Primer sector de una pista de música y el siguiente al último.
fn span(toc: &[Entry], number: u8) -> Option<[u32; 2]> {
    let place = |e: &Entry| {
        let [minutes, seconds, sectors] = e.at.map(u32::from);
        // El índice cuenta desde dos segundos antes del primer sector.
        ((minutes * 60 + seconds) * SPEED + sectors).checked_sub(2 * SPEED)
    };
    let i = toc.iter().position(|e| e.number == number && !e.data)?;
    let next = toc.get(i + 1)?;
    let (first, mut end) = (place(&toc[i])?, place(next)?);
    // Detrás de la última puede haber una parte de datos, con un hueco antes.
    if next.data && next.number != OUT {
        end = end.checked_sub(GAP).filter(|end| *end > first).unwrap_or(end);
    }
    (end > first).then_some([first, end])
}

/// Con este número marca el índice el final del disco.
const OUT: u8 = 0xAA;

/// Lo que le pedimos a Windows.
#[cfg(windows)]
mod system {
    use std::{
        ffi::c_void,
        fs::File,
        io,
        os::windows::io::AsRawHandle,
        path::{Component, Path, PathBuf, Prefix},
    };

    use windows::{
        Win32::{
            Devices::Cdrom::{CDDA, CDROM_TOC, IOCTL_CDROM_RAW_READ, IOCTL_CDROM_READ_TOC, RAW_READ_INFO},
            Foundation::HANDLE,
            Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
            System::{
                Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode},
                IO::DeviceIoControl,
            },
        },
        core::HSTRING,
    };

    use super::{BYTES, Entry, Fetch};

    /// Lo que devuelve `GetDriveTypeW` para un lector de discos.
    const CDROM: u32 = 5;

    /// Un lector vacío da un error, no una ventana de aviso.
    pub fn quiet() {
        let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) };
    }

    /// Las carpetas de los lectores de discos.
    pub fn drives() -> Vec<PathBuf> {
        let present = unsafe { GetLogicalDrives() };
        let letters = (0..26u8).filter(|i| present >> i & 1 == 1).map(|i| format!("{}:\\", (b'A' + i) as char));
        letters.filter(|root| unsafe { GetDriveTypeW(&HSTRING::from(root)) } == CDROM).map(PathBuf::from).collect()
    }

    fn ask(drive: &File, code: u32, question: (*const c_void, usize), answer: (*mut c_void, usize)) -> io::Result<usize> {
        let mut got = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(drive.as_raw_handle()),
                code,
                Some(question.0).filter(|p| !p.is_null()),
                question.1 as u32,
                Some(answer.0),
                answer.1 as u32,
                Some(&mut got),
                None,
            )
        }?;
        Ok(got as usize)
    }

    /// Abre el lector en el que está `path` y lee el índice de su disco.
    pub fn open(path: &Path) -> io::Result<(Vec<Entry>, Fetch)> {
        let letter = path.components().next().and_then(|c| match c {
            Component::Prefix(p) => match p.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(letter as char),
                _ => None,
            },
            _ => None,
        });
        let letter = letter.ok_or_else(|| io::Error::other(crate::language::tr("la pista no está en un lector")))?;
        let drive = File::open(format!(r"\\.\{letter}:"))?;
        let mut toc = CDROM_TOC::default();
        ask(&drive, IOCTL_CDROM_READ_TOC, (std::ptr::null(), 0), (&raw mut toc as *mut c_void, size_of::<CDROM_TOC>()))?;
        // Después de la última viene el final del disco.
        let count = (toc.LastTrack as usize + 2).saturating_sub(toc.FirstTrack as usize).min(toc.TrackData.len());
        let entry = |t: &windows::Win32::Devices::Cdrom::TRACK_DATA| Entry {
            number: t.TrackNumber,
            data: t._bitfield & 4 != 0,
            at: [t.Address[1], t.Address[2], t.Address[3]],
        };
        let entries = toc.TrackData[..count].iter().map(entry).collect();
        let fetch = move |first: u32, out: &mut [u8]| {
            let info = RAW_READ_INFO { DiskOffset: first as i64 * 2048, SectorCount: (out.len() / BYTES) as u32, TrackMode: CDDA };
            let question = (&raw const info as *const c_void, size_of::<RAW_READ_INFO>());
            let got = ask(&drive, IOCTL_CDROM_RAW_READ, question, (out.as_mut_ptr().cast(), out.len()))?;
            if got == out.len() { Ok(()) } else { Err(io::Error::other(crate::language::tr("faltan sectores"))) }
        };
        Ok((entries, Box::new(fetch)))
    }
}

#[cfg(not(windows))]
mod system {
    use std::{
        io,
        path::{Path, PathBuf},
    };

    use super::{Entry, Fetch};

    pub fn quiet() {}

    pub fn drives() -> Vec<PathBuf> {
        Vec::new()
    }

    pub fn open(_: &Path) -> io::Result<(Vec<Entry>, Fetch)> {
        Err(io::Error::other(crate::language::tr("solo se puede en Windows")))
    }
}

pub use system::quiet;

#[cfg(test)]
mod tests {
    use super::*;

    fn described(number: u8, serial: u32, first: u32, sectors: u32) -> Vec<u8> {
        let mut data = b"RIFF\x24\0\0\0CDDAfmt \x18\0\0\0\x01\0".to_vec();
        data.extend([number, 0]);
        [serial, first, sectors, 0, 0].iter().for_each(|v| data.extend(v.to_le_bytes()));
        data
    }

    #[test]
    fn lee_la_descripcion_de_una_pista() {
        let data = described(3, 77, 1000, 75 * 200);
        assert_eq!(data.len(), 44);
        let piece = Piece::parse(&data).unwrap();
        assert_eq!((piece.number, piece.seconds, piece.title().as_str()), (3, 200.0, "Pista 3"));
        // La misma pista de otro disco no se confunde con esta.
        assert_ne!(piece.stamp, Piece::parse(&described(3, 78, 1000, 75 * 200)).unwrap().stamp);
        assert_eq!(piece, Piece::parse(&data).unwrap());
        assert!(Piece::parse(&data[..40]).is_some() && Piece::parse(&data[..30]).is_none());
        assert!(Piece::parse(&described(0, 1, 1, 100)).is_none() && Piece::parse(&described(1, 1, 1, 0)).is_none());
        assert!(Piece::parse(b"RIFF").is_none() && Piece::parse(b"").is_none());
        assert!(is_piece(Path::new("D:/Track01.CDA")) && !is_piece(Path::new("a.mp3")));
    }

    #[test]
    fn busca_los_sectores_en_el_indice_del_disco() {
        let entry = |number, data, at| Entry { number, data, at };
        let toc = [entry(1, false, [0, 2, 0]), entry(2, false, [3, 2, 10]), entry(3, true, [8, 0, 0]), entry(OUT, false, [9, 0, 0])];
        assert_eq!(span(&toc, 1), Some([0, 13_510]));
        // Antes de los datos sobra un hueco.
        assert_eq!(span(&toc, 2), Some([13_510, 35_850 - GAP]));
        assert_eq!((span(&toc, 3), span(&toc, 4)), (None, None));
        assert_eq!(span(&[entry(1, false, [1, 0, 0]), entry(OUT, true, [2, 0, 0])], 1), Some([4350, 8850]));
        assert_eq!(span(&[entry(1, false, [0, 0, 0]), entry(OUT, false, [2, 0, 0])], 1), None);
        assert_eq!(span(&toc[..1], 1), None);
    }

    /// Un disco en el que cada muestra dice cuál es, y en el que `broken` no se puede leer.
    fn disc(broken: impl Fn(u32) -> bool + Send + 'static) -> Fetch {
        Box::new(move |first, out| {
            assert!(out.len() <= 65_536 && out.len().is_multiple_of(BYTES));
            for (i, bytes) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                if broken(first + (i / SECTOR) as u32) {
                    return Err(io::Error::other("dañado"));
                }
                let n = first * SECTOR as u32 + i as u32;
                bytes.copy_from_slice(&(n + 1).to_le_bytes());
            }
            Ok(())
        })
    }

    fn all(reader: &mut Reader) -> Vec<[i16; 2]> {
        let mut frames = Vec::new();
        while reader.read(&mut frames) {}
        frames
    }

    fn sample(n: usize) -> [i16; 2] {
        let n = n as u32 + 1;
        [n as u16 as i16, (n >> 16) as i16]
    }

    #[test]
    fn lee_justo_la_pista_y_salva_lo_que_rodea_a_un_aranazo() {
        let mut reader = Reader::new(disc(|_| false), 100, 200);
        assert_eq!(reader.left(), 100 * SECTOR);
        let clean = all(&mut reader);
        assert_eq!((clean.len(), reader.left()), (100 * SECTOR, 0));
        assert!(clean.iter().enumerate().all(|(i, x)| *x == sample(100 * SECTOR + i)));

        let mut reader = Reader::new(disc(|sector| (150..153).contains(&sector)), 100, 200);
        let found = all(&mut reader);
        assert_eq!(found.len(), clean.len());
        assert!(!reader.lost());
        for (i, (found, clean)) in found.iter().zip(&clean).enumerate() {
            let hole = (50 * SECTOR..53 * SECTOR).contains(&i);
            assert_eq!(*found, if hole { [0, 0] } else { *clean });
        }
    }

    #[test]
    fn si_se_saca_el_disco_no_sigue_intentandolo() {
        let mut reader = Reader::new(disc(|sector| sector >= 1000), 0, 300_000);
        assert!(all(&mut reader).len() < 1300 * SECTOR);
        assert!(reader.lost());
    }
}
