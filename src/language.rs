//! Idiomas de la interfaz. Los textos están en español en el código, y cada idioma tiene una
//! tabla que los traduce. Para añadir otro: una tabla como `english.rs` y su línea en `Language`.

mod english;

use std::collections::HashMap;
use std::fmt::{Display, Write};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering::Relaxed};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Language {
    Spanish,
    English,
}

static CURRENT: AtomicU8 = AtomicU8::new(0);

impl Language {
    pub const ALL: [Self; 2] = [Self::Spanish, Self::English];

    /// Cómo se llama en su propio idioma.
    pub fn name(self) -> &'static str {
        match self {
            Self::Spanish => "Español",
            Self::English => "English",
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::Spanish => "es",
            Self::English => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|language| language.code() == code)
    }

    /// El que corresponde al idioma del sistema. Quien lo tiene en catalán, gallego o euskera
    /// también sabe español.
    pub fn of_system() -> Self {
        let code = system().to_lowercase();
        if ["es", "ca", "gl", "eu"].iter().any(|own| code.starts_with(own)) { Self::Spanish } else { Self::English }
    }

    fn table(self) -> Option<&'static HashMap<&'static str, &'static str>> {
        static ENGLISH: OnceLock<HashMap<&str, &str>> = OnceLock::new();
        match self {
            Self::Spanish => None,
            Self::English => Some(ENGLISH.get_or_init(|| english::TABLE.iter().copied().collect())),
        }
    }

    /// Un texto en este idioma, sin elegirlo.
    pub fn word(self, text: &'static str) -> &'static str {
        self.find(text).unwrap_or(text)
    }

    fn find(self, text: &str) -> Option<&'static str> {
        self.table()?.get(text).copied()
    }
}

/// Idioma en el que está Windows, como "es-ES".
#[cfg(windows)]
fn system() -> String {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};
    let mut name = [0; 85];
    // SAFETY: la función escribe como mucho lo que mide `name`.
    let length = unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), 0) };
    String::from_utf16_lossy(&name[..usize::try_from(length).unwrap_or(0).saturating_sub(1)])
}

#[cfg(not(windows))]
fn system() -> String {
    ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|name| std::env::var(name).ok().filter(|v| !v.is_empty())).unwrap_or_default()
}

/// Cambia el idioma. `None` es el del sistema.
pub fn choose(language: Option<Language>) {
    CURRENT.store(language.unwrap_or_else(Language::of_system) as u8, Relaxed);
}

pub fn current() -> Language {
    Language::ALL[CURRENT.load(Relaxed) as usize]
}

/// El texto en el idioma elegido. Si falta su traducción, se queda en español.
pub fn tr(text: &'static str) -> &'static str {
    current().find(text).unwrap_or(text)
}

/// Un número escrito con punto, con la coma decimal si el idioma la usa.
pub fn decimal(number: String) -> String {
    if current() == Language::Spanish { number.replace('.', ",") } else { number }
}

/// Pone cada dato en su hueco: `{}` por orden, o `{0}`, `{1}` si la frase los cambia de sitio.
pub fn fill(text: &str, values: &[&dyn Display]) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let (mut rest, mut next) = (text, 0);
    while let Some((before, after)) = rest.split_once('{') {
        let Some((hole, after)) = after.split_once('}') else { break };
        out += before;
        let at = hole.parse().unwrap_or(next);
        next += 1;
        if let Some(value) = values.get(at) {
            let _ = write!(out, "{value}");
        }
        rest = after;
    }
    out + rest
}

/// Como `format!`, con la frase traducida. Los huecos van vacíos: `trf!("Plato {}", letra)`.
macro_rules! trf {
    ($text:literal $(, $value:expr)* $(,)?) => {
        $crate::language::fill($crate::language::tr($text), &[$(&$value as &dyn std::fmt::Display),*])
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn cada_dato_va_a_su_hueco() {
        assert_eq!(fill("Plato {}: {}.", &[&"A", &3]), "Plato A: 3.");
        assert_eq!(fill("{1} in {0}", &[&"A", &3]), "3 in A");
        assert_eq!(fill("sin huecos", &[]), "sin huecos");
        // Lo que trae un dato no se toca.
        assert_eq!(fill("{} y {}", &[&"{1}", &"b"]), "{1} y b");
    }

    #[test]
    fn las_traducciones_tienen_los_mismos_huecos() {
        for (text, english) in english::TABLE {
            let holes = text.matches('{').count();
            assert_eq!(holes, english.matches('{').count(), "{text}");
            // Con números, cada dato sale una vez.
            let filled = |text| {
                let marks: Vec<String> = (0..holes).map(|i| format!("<{i}>")).collect();
                let values: Vec<&dyn Display> = marks.iter().map(|m| m as &dyn Display).collect();
                fill(text, &values)
            };
            assert!((0..holes).all(|i| filled(english).contains(&format!("<{i}>"))), "{text}");
            assert_eq!(text.starts_with(' '), english.starts_with(' '), "{text}");
        }
        assert_eq!(english::TABLE.len(), Language::English.table().unwrap().len(), "hay textos repetidos");
    }

    /// Los textos que hay en el código entre `start` y la comilla que los cierra.
    fn texts(code: &str, start: &str) -> Vec<String> {
        let mut found = Vec::new();
        for (at, _) in code.match_indices(start) {
            let mut text = String::new();
            let mut letters = code[at + start.len()..].chars();
            while let Some(letter) = letters.next() {
                match letter {
                    '"' => break,
                    '\\' => text.extend(letters.next().map(|c| if c == 'n' { '\n' } else { c })),
                    _ => text.push(letter),
                }
            }
            found.push(text);
        }
        found
    }

    fn read(folder: &Path, all: &mut String) {
        for item in std::fs::read_dir(folder).unwrap().flatten() {
            let path = item.path();
            if path.is_dir() {
                read(&path, all);
            } else if !path.ends_with("language.rs") {
                *all += &std::fs::read_to_string(path).unwrap();
            }
        }
    }

    #[test]
    fn todo_lo_que_se_traduce_esta_en_la_tabla() {
        let mut code = String::new();
        read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut code);
        let mut wanted = texts(&code, "tr(\"");
        wanted.extend(texts(&code, "trf!(\""));
        assert!(wanted.len() > 400, "{}", wanted.len());
        // Los que se guardan en español en los ajustes, o en una tabla, y se traducen al mostrarlos.
        wanted.extend(crate::stems::NAMES.map(String::from));
        wanted.extend((0..crate::kits::KITS).map(|kit| crate::kits::name(kit).to_string()));
        wanted.extend(crate::eq::EqModel::ALL.map(|m| m.name().to_string()));
        wanted.extend(crate::filter::FilterModel::ALL.map(|m| m.name().to_string()));
        wanted.extend(crate::settings::Look::ALL.map(|l| l.name().to_string()));
        wanted.extend(crate::fx::Kind::FAMILIES.map(|(name, _)| name.to_string()));
        wanted.extend(crate::tonality::NOTES.map(String::from));
        wanted.extend(crate::ui::table_texts().map(String::from));
        for text in &wanted {
            assert!(Language::English.find(text).is_some(), "sin traducir: {text}");
        }
        for (text, _) in english::TABLE {
            assert!(wanted.iter().any(|w| w == text), "sobra en la tabla: {text}");
        }
    }
}
