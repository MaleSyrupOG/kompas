//! Carga de archivos de audio. Se hace siempre fuera del hilo de audio.

use std::{fs::File, path::Path, sync::Arc};

use symphonia::core::{
    codecs::audio::{AudioDecoder, AudioDecoderOptions},
    errors::Error,
    formats::{FormatOptions, FormatReader, Track as Source, TrackType, probe::Hint},
    io::MediaSourceStream,
    meta::{MetadataOptions, MetadataRevision, StandardTag, StandardVisualKey},
};

use crate::language::tr;
use crate::{cd, waveform::Waveform};

/// Extensiones que se muestran en el explorador.
pub const EXTENSIONS: &[&str] =
    &["mp3", "wav", "flac", "m4a", "aac", "mp4", "ogg", "oga", "aif", "aiff"];

/// Tope de duración: la pista entera vive en memoria (unos 10 MB por minuto).
const MAX_SECONDS: usize = 3 * 60 * 60;

/// Pista descodificada, lista para sonar.
pub struct Track {
    pub samples: Vec<[i16; 2]>,
    pub sample_rate: u32,
    pub title: String,
    pub artist: String,
    pub waveform: Waveform,
}

impl Track {
    pub fn from_samples(title: &str, samples: Vec<[i16; 2]>, sample_rate: u32) -> Self {
        let waveform = Waveform::analyze(&samples, sample_rate);
        Self { samples, sample_rate, title: title.into(), artist: String::new(), waveform }
    }

    pub fn seconds(&self) -> f64 {
        self.samples.len() as f64 / self.sample_rate as f64
    }

    /// Lee y descodifica un archivo completo.
    pub fn load(path: &Path) -> Result<Arc<Self>, String> {
        let mut decoder = Decoder::open(path)?;
        let mut samples: Vec<[i16; 2]> = Vec::with_capacity(decoder.expected.min(MAX_SECONDS * 48_000));
        while let Some(frames) = decoder.next() {
            samples.extend_from_slice(frames);
            if samples.len() > MAX_SECONDS * decoder.sample_rate as usize {
                return Err(tr("El archivo dura más de 3 horas").into());
            }
        }
        if decoder.cut() {
            return Err(tr("El CD ha dejado de responder").into());
        }
        if samples.is_empty() {
            return Err(tr("No se ha podido descodificar el audio").into());
        }
        samples.shrink_to_fit();

        let mut track = Self::from_samples(&decoder.title.unwrap_or(plain_name(path)), samples, decoder.sample_rate);
        track.artist = decoder.artist.unwrap_or_default();
        Ok(Arc::new(track))
    }
}

/// Nombre de un archivo sin su extensión, que puede ser doble: `.stem.mp4`.
pub fn plain_name(path: &Path) -> String {
    let name = path.file_stem().unwrap_or_default().to_string_lossy();
    let cut = name.len().saturating_sub(".stem".len());
    let double = name.get(cut..).is_some_and(|end| end.eq_ignore_ascii_case(".stem"));
    if double && cut > 0 { name[..cut].into() } else { name.into() }
}

/// Lee un archivo de audio poco a poco.
pub struct Decoder {
    from: Origin,
    frames: Vec<[i16; 2]>,
    /// Muestras que dice tener el archivo; 0 si no lo dice.
    pub expected: usize,
    /// Se sabe al leer el primer trozo.
    pub sample_rate: u32,
    pub title: Option<String>,
    pub artist: Option<String>,
}

/// De dónde sale el sonido.
enum Origin {
    File { format: Box<dyn FormatReader>, decoder: Box<dyn AudioDecoder>, track_id: u32, buffer: Vec<f32> },
    Disc(cd::Reader),
}

impl Decoder {
    pub fn open(path: &Path) -> Result<Self, String> {
        if cd::is_piece(path) {
            let reader = cd::Reader::open(path)?;
            let title = info(path)?.title;
            let (expected, from) = (reader.left(), Origin::Disc(reader));
            return Ok(Self { from, frames: Vec::new(), expected, sample_rate: cd::RATE, title, artist: None });
        }
        Self::choose(path, |format| format.default_track(TrackType::Audio))
    }

    /// Abre la pista de audio número `part` de un archivo con varias.
    pub fn open_part(path: &Path, part: usize) -> Result<Self, String> {
        let audio = |t: &&Source| t.codec_params.as_ref().is_some_and(|p| p.audio().is_some());
        Self::choose(path, |format| format.tracks().iter().filter(audio).nth(part))
    }

    fn choose(path: &Path, pick: impl Fn(&dyn FormatReader) -> Option<&Source>) -> Result<Self, String> {
        let mut format = probe(path)?;
        let mut tags = Info::default();
        each_revision(format.as_mut(), |rev| read_tags(rev, &mut tags));

        let source = pick(format.as_ref()).ok_or(tr("El archivo no tiene audio"))?;
        let params = source
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(tr("El archivo no tiene audio"))?;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|_| tr("Códec de audio no compatible").to_string())?;
        let (track_id, expected) = (source.id, source.num_frames.unwrap_or(0) as usize);
        let from = Origin::File { format, decoder, track_id, buffer: Vec::new() };
        let (title, artist) = (tags.title, tags.artist);
        Ok(Self { from, frames: Vec::new(), expected, sample_rate: 0, title, artist })
    }

    /// Se ha quedado a medias: han sacado el disco.
    pub fn cut(&self) -> bool {
        matches!(&self.from, Origin::Disc(reader) if reader.lost())
    }

    /// Las siguientes muestras, o `None` al terminar. Un archivo cortado o dañado se
    /// aprovecha hasta donde se pueda leer.
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Option<&[[i16; 2]]> {
        let (format, decoder, track_id, buffer) = match &mut self.from {
            Origin::File { format, decoder, track_id, buffer } => (format, decoder, track_id, buffer),
            Origin::Disc(reader) => {
                self.frames.clear();
                return reader.read(&mut self.frames).then_some(&self.frames);
            }
        };
        while let Ok(Some(packet)) = format.next_packet() {
            if packet.track_id != *track_id {
                continue;
            }
            let decoded = match decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
                Err(_) => break,
            };
            if self.sample_rate == 0 {
                self.sample_rate = decoded.spec().rate();
            }
            let channels = decoded.num_planes();
            if channels == 0 || self.sample_rate == 0 {
                continue;
            }
            buffer.resize(decoded.samples_interleaved(), 0.0);
            decoded.copy_to_slice_interleaved(&mut *buffer);
            let to_i16 = |v: f32| (v * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
            self.frames.clear();
            self.frames.extend(buffer.chunks_exact(channels).map(|f| {
                let left = to_i16(f[0]);
                [left, if channels > 1 { to_i16(f[1]) } else { left }]
            }));
            return Some(&self.frames);
        }
        None
    }
}

fn probe(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = File::open(path).map_err(|e| trf!("No se puede abrir el archivo: {}", e))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .probe(&hint, stream, FormatOptions::default(), MetadataOptions::default())
        .map_err(|_| tr("Formato de audio no reconocido").to_string())
}

/// Recorre las etiquetas del archivo, de las más antiguas a las más nuevas.
fn each_revision(format: &mut dyn FormatReader, mut f: impl FnMut(&MetadataRevision)) {
    let mut metadata = format.metadata();
    while let Some(rev) = metadata.pop() {
        f(&rev);
    }
    if let Some(rev) = metadata.current() {
        f(rev);
    }
}

/// Lo que se puede saber de un archivo sin descodificarlo.
#[derive(Default)]
pub struct Info {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub genre: Option<String>,
    pub seconds: Option<f64>,
}

pub fn info(path: &Path) -> Result<Info, String> {
    if cd::is_piece(path) {
        let piece = cd::Piece::read(path)?;
        return Ok(Info { title: Some(piece.title()), seconds: Some(piece.seconds), ..Info::default() });
    }
    let mut format = probe(path)?;
    let mut info = Info::default();
    each_revision(format.as_mut(), |rev| read_tags(rev, &mut info));
    if let Some(track) = format.default_track(TrackType::Audio) {
        let rate = track.codec_params.as_ref().and_then(|p| p.audio()).and_then(|p| p.sample_rate);
        info.seconds = rate.zip(track.num_frames).map(|(rate, frames)| frames as f64 / rate as f64);
    }
    Ok(info)
}

/// Carátula incluida en el archivo, tal como viene: suele ser JPEG o PNG.
pub fn cover(path: &Path) -> Option<Box<[u8]>> {
    let mut format = (!cd::is_piece(path)).then(|| probe(path))?.ok()?;
    let mut found: Option<(bool, Box<[u8]>)> = None;
    each_revision(format.as_mut(), |rev| {
        for visual in &rev.media.visuals {
            let front = visual.usage == Some(StandardVisualKey::FrontCover);
            if found.as_ref().is_none_or(|(was_front, _)| front && !was_front) {
                found = Some((front, visual.data.clone()));
            }
        }
    });
    found.map(|(_, data)| data)
}

fn read_tags(rev: &MetadataRevision, info: &mut Info) {
    for tag in &rev.media.tags {
        let (slot, value) = match &tag.std {
            Some(StandardTag::TrackTitle(v)) => (&mut info.title, v),
            Some(StandardTag::Artist(v)) => (&mut info.artist, v),
            Some(StandardTag::Genre(v)) => (&mut info.genre, v),
            _ => continue,
        };
        if !value.trim().is_empty() {
            *slot = Some(value.trim().to_string());
        }
    }
}
