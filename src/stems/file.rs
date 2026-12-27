//! Archivos `.stem.mp4`: una canción que ya trae sus cuatro partes.
//!
//! Son un MP4 con cinco pistas de audio, primero la mezcla y luego las partes, y una caja
//! `moov/udta/stem` con sus nombres en JSON.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    str::Chars,
    thread,
};

use super::{NAMES, PARTS, Stems};
use crate::track::{Decoder, Track};

/// Las descripciones de verdad no pasan de unos pocos KB.
const LONGEST: u64 = 1 << 20;

/// Lee las partes que trae el archivo de una pista. `None` si es un archivo corriente.
pub fn read(path: &Path, track: &Track) -> Option<Stems> {
    let names = names(path)?;
    let one = |part: usize| -> Option<Vec<[i16; 2]>> {
        let mut decoder = Decoder::open_part(path, part + 1).ok()?;
        let mut samples = Vec::with_capacity(track.samples.len());
        while samples.len() < track.samples.len()
            && let Some(frames) = decoder.next()
        {
            samples.extend_from_slice(frames);
        }
        if decoder.sample_rate != track.sample_rate {
            return None;
        }
        samples.resize(track.samples.len(), [0; 2]);
        Some(samples)
    };
    let parts: [usize; PARTS] = std::array::from_fn(|part| part);
    let parts = thread::scope(|scope| parts.map(|part| scope.spawn(move || one(part))).map(|t| t.join().ok().flatten()));
    let [Some(a), Some(b), Some(c), Some(d)] = parts else { return None };
    Some(Stems::whole(track, [a, b, c, d], names))
}

/// Los nombres de las partes, si el archivo las trae.
fn names(path: &Path) -> Option<[String; PARTS]> {
    let kind = path.extension()?.to_str()?.to_lowercase();
    if !["mp4", "m4a"].contains(&kind.as_str()) {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let end = file.seek(SeekFrom::End(0)).ok()?;
    let mut found = Some((0, end));
    for name in [b"moov", b"udta", b"stem"] {
        found = found.and_then(|span| find(&mut file, span, name));
    }
    let given = match found {
        Some((start, end)) => {
            let mut text = Vec::new();
            file.seek(SeekFrom::Start(start)).ok()?;
            file.take((end - start).min(LONGEST)).read_to_end(&mut text).ok()?;
            values(&String::from_utf8_lossy(&text), "name")
        }
        // Hay programas que no ponen la descripción: vale con que lo diga el nombre del archivo.
        None if path.file_stem()?.to_str()?.to_lowercase().ends_with(".stem") => Vec::new(),
        None => return None,
    };
    let mut given = given.into_iter().map(|name| name.trim().to_uppercase());
    Some(NAMES.map(|usual| given.next().filter(|name| !name.is_empty()).unwrap_or(usual.into())))
}

/// Busca una caja dentro de un trozo del archivo. Devuelve dónde está lo que contiene.
fn find(file: &mut File, (mut at, end): (u64, u64), name: &[u8; 4]) -> Option<(u64, u64)> {
    while at + 8 <= end {
        let mut head = [0; 16];
        file.seek(SeekFrom::Start(at)).ok()?;
        file.read_exact(&mut head[..8]).ok()?;
        let (mut size, mut inside) = (u32::from_be_bytes(head[..4].try_into().unwrap()) as u64, 8);
        match size {
            // Llega hasta el final.
            0 => size = end - at,
            // El tamaño no cabía y va detrás.
            1 => {
                file.read_exact(&mut head[8..]).ok()?;
                (size, inside) = (u64::from_be_bytes(head[8..].try_into().unwrap()), 16);
            }
            _ => {}
        }
        if size < inside || size > end - at {
            return None;
        }
        if head[4..8] == *name {
            return Some((at + inside, at + size));
        }
        at += size;
    }
    None
}

/// Los textos que lleva la clave `key` en un JSON, estén donde estén.
fn values(json: &str, key: &str) -> Vec<String> {
    let (mut found, mut last, mut value) = (Vec::new(), String::new(), false);
    let mut chars = json.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                let text = quoted(&mut chars);
                if value && last == key {
                    found.push(text);
                } else if !value {
                    last = text;
                }
                value = false;
            }
            ':' => value = true,
            ',' | '{' | '[' => value = false,
            _ => {}
        }
    }
    found
}

/// Lo que queda de un texto entre comillas ya abiertas.
fn quoted(chars: &mut Chars) -> String {
    let mut text = Vec::new();
    while let Some(c) = chars.next() {
        let c = match c {
            '"' => break,
            '\\' => match chars.next() {
                Some('u') => {
                    let code: String = chars.by_ref().take(4).collect();
                    text.push(u16::from_str_radix(&code, 16).unwrap_or(0xFFFD));
                    continue;
                }
                Some('n' | 't' | 'r' | 'b' | 'f') | None => ' ',
                Some(other) => other,
            },
            other => other,
        };
        text.extend_from_slice(c.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16_lossy(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_leen_los_nombres_de_las_partes() {
        let json = r##"{"mastering_dsp":{"limiter":{"enabled":false,"ceiling":-0.35}},"version":1,
            "stems":[{"color":"#009E73","name":"Drums"},{"name":"Ba\u0144o \"x\"","color":"name"},{"name":""},{"name":"\ud83c\udfa4"}]}"##;
        assert_eq!(values(json, "name"), ["Drums", "Bańo \"x\"", "", "🎤"]);
        assert!(values("{\"name\":", "name").is_empty());
        assert!(values("", "name").is_empty());
    }

    #[test]
    fn un_archivo_con_cinco_pistas_trae_sus_partes() {
        // La mezcla son cuatro tonos, uno por parte, a la mitad de volumen que ellas.
        let path = Path::new("tests/datos/tonos.stem.mp4");
        let track = Track::load(path).unwrap();
        assert_eq!(track.title, "tonos");
        let stems = read(path, &track).unwrap();
        assert_eq!([0, 1, 2, 3].map(|part| stems.name(part)), ["BOMBO", "BAJO", "SINTES", "VOZ"]);

        let span = 8_000..16_000;
        let level = |samples: &[[i16; 2]], hz: f64| {
            let turn = |i: usize| (i as f64 * hz * std::f64::consts::TAU / track.sample_rate as f64).sin_cos();
            let sum = samples.iter().enumerate().fold((0.0, 0.0), |(a, b), (i, s)| {
                let (sin, cos) = turn(i);
                (a + s[0] as f64 * sin, b + s[0] as f64 * cos)
            });
            sum.0.hypot(sum.1) * 2.0 / samples.len() as f64
        };
        // En el plato suena lo mismo.
        let interp = crate::dsp::Interpolator::new();
        let live = stems.read(&interp, [0.0; 2], 9_000.0);
        for part in 0..PARTS {
            let saved = stems.mixed(&track, 9_000..9_001, std::array::from_fn(|p| (p == part) as u8 as f32))[0][0];
            assert!((live[part][0] * 32768.0 - saved as f32).abs() < 3.0, "parte {part}: {} y {saved}", live[part][0]);
        }
        let tones = [110.0, 220.0, 440.0, 880.0];
        for part in 0..PARTS {
            let alone = stems.mixed(&track, span.clone(), std::array::from_fn(|p| (p == part) as u8 as f32));
            for (other, hz) in tones.into_iter().enumerate() {
                let (heard, whole) = (level(&alone, hz), level(&track.samples[span.clone()], hz));
                // Suena solo su tono, y tan fuerte como en la mezcla.
                let expected = if other == part { whole } else { 0.0 };
                assert!((heard - expected).abs() < whole * 0.03, "parte {part}, {hz} Hz: {heard} en vez de {expected}");
            }
        }
    }

    #[test]
    fn los_archivos_corrientes_no_traen_partes() {
        for name in ["tono.m4a", "tono.mp3"] {
            assert!(names(&Path::new("tests/datos").join(name)).is_none());
        }
    }
}
