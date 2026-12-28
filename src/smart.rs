//! Listas inteligentes: en vez de canciones guardan condiciones, y se llenan solas.

use crate::language::tr;
use crate::{catalog::Facts, tonality::Key};

/// Lo que se mira de cada canción.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Title,
    Artist,
    Genre,
    Folder,
    Bpm,
    Key,
    Minutes,
    Rating,
    Plays,
    /// Cuándo sonó por última vez.
    Played,
    /// Fecha del archivo.
    Added,
}

impl Field {
    pub const ALL: [Self; 11] = [
        Self::Bpm,
        Self::Key,
        Self::Genre,
        Self::Rating,
        Self::Title,
        Self::Artist,
        Self::Folder,
        Self::Minutes,
        Self::Plays,
        Self::Played,
        Self::Added,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Title => tr("Título"),
            Self::Artist => tr("Artista"),
            Self::Genre => tr("Género"),
            Self::Folder => tr("Carpeta"),
            Self::Bpm => "BPM",
            Self::Key => tr("Tono"),
            Self::Minutes => tr("Minutos"),
            Self::Rating => tr("Valoración"),
            Self::Plays => tr("Veces que ha sonado"),
            Self::Played => tr("Última vez que sonó"),
            Self::Added => tr("Fecha del archivo"),
        }
    }

    /// Nombre en el archivo de la lista.
    fn code(self) -> &'static str {
        match self {
            Self::Title => "titulo",
            Self::Artist => "artista",
            Self::Genre => "genero",
            Self::Folder => "carpeta",
            Self::Bpm => "bpm",
            Self::Key => "tono",
            Self::Minutes => "minutos",
            Self::Rating => "valoracion",
            Self::Plays => "veces",
            Self::Played => "sono",
            Self::Added => "archivo",
        }
    }

    /// Condición con la que empieza.
    pub fn start(self) -> Want {
        match self {
            Self::Title | Self::Artist | Self::Genre | Self::Folder => Want::Text(Match::Has, String::new()),
            Self::Bpm => Want::Number(Some(120.0), Some(130.0)),
            Self::Minutes => Want::Number(Some(3.0), Some(8.0)),
            Self::Rating => Want::Number(Some(4.0), None),
            Self::Plays => Want::Number(None, Some(0.0)),
            Self::Key => Want::Key { key: Key { tonic: 9, minor: true }, near: true },
            Self::Played => Want::Days { days: 30, inside: false },
            Self::Added => Want::Days { days: 30, inside: true },
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    Has,
    Lacks,
    Is,
}

/// Lo que se le pide.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    Text(Match, String),
    /// Desde y hasta, los dos incluidos. Al menos uno de los dos está.
    Number(Option<f32>, Option<f32>),
    /// Ese tono o, con `near`, también los que combinan con él.
    Key { key: Key, near: bool },
    /// En los últimos días, contando hoy, o antes.
    Days { days: u32, inside: bool },
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub field: Field,
    pub want: Want,
}

/// Lo que no está en la ficha de la canción.
#[derive(Clone, Copy, Debug, Default)]
pub struct Around<'a> {
    /// Título, o el nombre del archivo si no tiene.
    pub title: &'a str,
    pub folder: &'a str,
    /// Días desde que sonó por última vez. 0 es hoy.
    pub played: Option<u32>,
    /// Días que tiene el archivo.
    pub age: Option<u32>,
}

impl Rule {
    pub fn new(field: Field) -> Self {
        Self { field, want: field.start() }
    }

    /// Una condición de texto sin escribir no cuenta todavía.
    fn is_ready(&self) -> bool {
        !matches!(&self.want, Want::Text(_, text) if text.trim().is_empty())
    }

    fn holds(&self, facts: &Facts, around: Around) -> bool {
        match &self.want {
            Want::Text(how, wanted) => {
                let text = fold(match self.field {
                    Field::Artist => &facts.artist,
                    Field::Genre => &facts.genre,
                    Field::Folder => around.folder,
                    _ => around.title,
                });
                let wanted = fold(wanted.trim());
                match how {
                    Match::Has => text.contains(&wanted),
                    Match::Lacks => !text.contains(&wanted),
                    Match::Is => text == wanted,
                }
            }
            Want::Number(from, to) => {
                // Sin BPM o sin duración, aún no se sabe.
                let known = |v: f32| (v > 0.0).then_some((v * 100.0).round() / 100.0);
                let value = match self.field {
                    Field::Bpm => known(facts.bpm),
                    Field::Minutes => known(facts.seconds / 60.0),
                    Field::Rating => Some(facts.rating as f32),
                    _ => Some(facts.plays as f32),
                };
                value.is_some_and(|v| from.is_none_or(|from| v >= from) && to.is_none_or(|to| v <= to))
            }
            Want::Key { key, near } => facts.key.is_some_and(|k| k == *key || *near && k.blends(*key)),
            Want::Days { days, inside } => {
                let since = if self.field == Field::Played { around.played } else { around.age };
                since.map_or(!inside && self.field == Field::Played, |d| (d < *days) == *inside)
            }
        }
    }

    fn to_line(&self) -> String {
        let what = match &self.want {
            Want::Text(how, text) => {
                let how = match how {
                    Match::Has => "contiene",
                    Match::Lacks => "sin",
                    Match::Is => "es",
                };
                format!("{how}\t{}", text.replace(['\t', '\n', '\r'], " "))
            }
            Want::Number(Some(from), Some(to)) => format!("entre\t{from}\t{to}"),
            Want::Number(None, to) => format!("hasta\t{}", to.unwrap_or(0.0)),
            Want::Number(Some(from), None) => format!("desde\t{from}"),
            Want::Key { key, near } => format!("{}\t{}", if *near { "combina" } else { "es" }, key.code()),
            Want::Days { days, inside } => format!("{}\t{days}", if *inside { "dentro" } else { "fuera" }),
        };
        format!("{}\t{what}\n", self.field.code())
    }

    fn from_line(line: &str) -> Option<Self> {
        let mut parts = line.split('\t');
        let code = parts.next()?;
        let field = Field::ALL.into_iter().find(|f| f.code() == code)?;
        let (how, first) = (parts.next()?, parts.next()?);
        let number = |text: &str| text.trim().parse::<f32>().ok().filter(|v| v.is_finite());
        let want = match (field.start(), how) {
            (Want::Text(..), "contiene") => Want::Text(Match::Has, first.into()),
            (Want::Text(..), "sin") => Want::Text(Match::Lacks, first.into()),
            (Want::Text(..), "es") => Want::Text(Match::Is, first.into()),
            (Want::Number(..), "entre") => Want::Number(Some(number(first)?), Some(number(parts.next()?)?)),
            (Want::Number(..), "desde") => Want::Number(Some(number(first)?), None),
            (Want::Number(..), "hasta") => Want::Number(None, Some(number(first)?)),
            (Want::Key { .. }, "combina" | "es") => Want::Key { key: Key::from_code(first)?, near: how == "combina" },
            (Want::Days { .. }, "dentro" | "fuera") => Want::Days { days: first.parse().ok()?, inside: how == "dentro" },
            _ => return None,
        };
        Some(Self { field, want })
    }
}

/// Condiciones de una lista.
#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    /// Hay que cumplirlas todas, o basta con una.
    pub all: bool,
    pub rules: Vec<Rule>,
}

impl Default for Rules {
    fn default() -> Self {
        Self { all: true, rules: vec![Rule::new(Field::Bpm)] }
    }
}

impl Rules {
    /// Sin ninguna condición, entran todas.
    pub fn accept(&self, facts: &Facts, around: Around) -> bool {
        let mut ready = self.rules.iter().filter(|r| r.is_ready()).peekable();
        if self.all || ready.peek().is_none() {
            ready.all(|r| r.holds(facts, around))
        } else {
            ready.any(|r| r.holds(facts, around))
        }
    }

    pub fn to_text(&self) -> String {
        let lines: String = self.rules.iter().map(Rule::to_line).collect();
        format!("{}\n{lines}", if self.all { "todas" } else { "alguna" })
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut lines = text.lines();
        let all = match lines.next()?.trim() {
            "todas" => true,
            "alguna" => false,
            _ => return None,
        };
        Some(Self { all, rules: lines.filter_map(Rule::from_line).collect() })
    }
}

/// El texto en minúsculas y sin acentos, para comparar.
pub fn fold(text: &str) -> String {
    let plain = |c| match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        _ => c,
    };
    text.chars().flat_map(char::to_lowercase).map(plain).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            artist: "Óscar Núñez".into(),
            genre: "Tech House".into(),
            seconds: 372.0,
            bpm: 128.004,
            key: Key::from_code("8m"),
            rating: 3,
            plays: 2,
            ..Facts::default()
        }
    }

    fn check(line: &str, facts: &Facts) -> bool {
        let around = Around { title: "Canción de día", folder: "Viernes/Cierre", played: Some(6), age: Some(40) };
        let rules = Rules::parse(&format!("todas\n{line}")).unwrap();
        assert_eq!(rules.rules.len(), 1, "{line}");
        assert_eq!(Rules::parse(&rules.to_text()), Some(rules.clone()));
        rules.accept(facts, around)
    }

    #[test]
    fn cada_condicion_acepta_lo_suyo() {
        let known = facts();
        for (line, expected) in [
            ("titulo\tcontiene\tCANCION", true),
            ("titulo\tes\tcanción", false),
            ("artista\tcontiene\toscar", true),
            ("genero\tsin\ttechno", true),
            ("genero\tsin\ttech", false),
            ("carpeta\tcontiene\tcierre", true),
            ("bpm\tentre\t120\t128", true),
            ("bpm\tdesde\t128.01", false),
            ("bpm\thasta\t127", false),
            ("minutos\tentre\t6\t6.2", true),
            ("tono\tes\t8m", true),
            ("tono\tes\t8d", false),
            ("tono\tcombina\t8d", true),
            ("tono\tcombina\t9m", true),
            ("tono\tcombina\t9d", false),
            ("tono\tcombina\t10m", false),
            ("valoracion\tdesde\t4", false),
            ("veces\thasta\t2", true),
            ("sono\tdentro\t7", true),
            ("sono\tfuera\t7", false),
            ("sono\tdentro\t6", false),
            ("archivo\tdentro\t30", false),
            ("archivo\tfuera\t30", true),
        ] {
            assert_eq!(check(line, &known), expected, "{line}");
        }
        // El uno y el doce son vecinos en la rueda.
        assert!(check("tono\tcombina\t12m", &Facts { key: Key::from_code("1m"), ..Facts::default() }));
    }

    #[test]
    fn lo_que_no_se_sabe_no_entra_por_su_numero() {
        let unknown = Facts::default();
        for line in ["bpm\thasta\t200", "minutos\thasta\t60", "tono\tcombina\t8m"] {
            assert!(!check(line, &unknown), "{line}");
        }
        let never = Rules::parse("todas\nsono\tfuera\t30").unwrap();
        assert!(never.accept(&unknown, Around::default()));
        let old = Rules::parse("todas\narchivo\tfuera\t30").unwrap();
        assert!(!old.accept(&unknown, Around::default()));
    }

    #[test]
    fn todas_o_alguna_y_las_que_estan_a_medias_no_cuentan() {
        let text = "\nbpm\tentre\t120\t130\ngenero\tcontiene\tambient\ntitulo\tcontiene\t \nraro\tes\t1\n";
        let mut rules = Rules::parse(&format!("todas{text}")).unwrap();
        assert_eq!(rules.rules.len(), 3);
        assert!(!rules.accept(&facts(), Around::default()));
        rules.all = false;
        assert!(rules.accept(&facts(), Around::default()));
        assert!(!rules.accept(&Facts::default(), Around::default()));
        rules.rules.drain(..2);
        assert!(rules.accept(&Facts::default(), Around::default()));
        assert_eq!(Rules::parse("#EXTM3U\n"), None);
    }
}
