//! Preferencias que se recuerdan entre sesiones, en un archivo de texto `clave=valor`.

use std::{collections::BTreeMap, path::PathBuf};

use crate::{
    audio::Pair,
    engine::DECKS,
    eq::EqModel,
    filter::FilterModel,
    fx::{self, Kind, SLOTS, UNITS, channel_name},
    kits::{self, KITS},
    looper::BEATS,
};

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub four_decks: bool,
    /// Ondas ampliadas juntas arriba en vez de dentro de cada plato.
    pub waves_together: bool,
    /// Los puntos CUE se ajustan al golpe más cercano.
    pub snap: bool,
    /// Los saltos no pierden el compás.
    pub quantize: bool,
    /// Unidades de efectos a la vista.
    pub show_fx: bool,
    /// Cuatro unidades de efectos, en vez de dos.
    pub four_units: bool,
    /// La grabadora de bucles, en el sitio de la última fila de efectos.
    pub loop_panel: bool,
    /// Golpes que graba.
    pub loop_beats: u32,
    /// Efectos elegidos en cada unidad.
    pub fx: [[Kind; SLOTS]; UNITS],
    /// Kit de batería de cada unidad.
    pub kits: [usize; UNITS],
    /// Efecto que acompaña al filtro de cada canal.
    pub channels: [Option<Kind>; DECKS],
    pub eq: EqModel,
    pub filter: FilterModel,
    /// Decibelios que sube BOOST.
    pub boost: u32,
    pub folder: Option<PathBuf>,
    /// Carpeta de grabaciones; `None` usa la de siempre.
    pub recordings: Option<PathBuf>,
    pub device: Option<String>,
    /// Muestras por bloque; `None` deja el valor de la tarjeta.
    pub buffer: Option<u32>,
    pub split_output: bool,
    /// Cada plato por su par de salidas, para una mesa de verdad.
    pub external: bool,
    /// Dispositivo de los auriculares; `None` usa la misma tarjeta que la mezcla.
    pub phones: Option<String>,
    /// Entrada en directo; `None` usa la predeterminada.
    pub input: Option<String>,
    /// Sus canales, desde 0. Iguales si es uno solo.
    pub input_pair: Pair,
    pub favorites: Vec<Favorite>,
    /// Teclas cambiadas: nombre de la acción y de la tecla, vacío si no tiene ninguna.
    pub keys: BTreeMap<String, String>,
}

/// Favoritos que caben: dos filas de seis.
pub const FAVORITES: usize = 12;

/// Acceso directo a algo de la biblioteca.
#[derive(Clone, Debug, PartialEq)]
pub enum Favorite {
    Music,
    /// Subcarpeta, relativa a la de música.
    Folder(String),
    /// Lista propia, por su nombre.
    List(String),
    Recordings,
    /// Lo último que ha sonado.
    History,
}

impl Favorite {
    fn parse(text: &str) -> Option<Self> {
        Some(match text.split_once(':') {
            None if text == "musica" => Self::Music,
            None if text == "grabaciones" => Self::Recordings,
            None if text == "historial" => Self::History,
            Some(("carpeta", name)) => Self::Folder(name.into()),
            Some(("lista", name)) => Self::List(name.into()),
            _ => return None,
        })
    }

    fn to_text(&self) -> String {
        match self {
            Self::Music => "musica".into(),
            Self::Folder(name) => format!("carpeta:{name}"),
            Self::List(name) => format!("lista:{name}"),
            Self::Recordings => "grabaciones".into(),
            Self::History => "historial".into(),
        }
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            four_decks: false,
            waves_together: false,
            snap: true,
            quantize: true,
            show_fx: true,
            four_units: false,
            loop_panel: false,
            loop_beats: 8,
            fx: fx::FIRST,
            kits: [0; UNITS],
            channels: [None; DECKS],
            eq: EqModel::default(),
            filter: FilterModel::default(),
            boost: 6,
            folder: None,
            recordings: None,
            device: None,
            buffer: None,
            split_output: false,
            external: false,
            phones: None,
            input: None,
            input_pair: (0, 1),
            favorites: vec![Favorite::Music, Favorite::Recordings, Favorite::History],
            keys: BTreeMap::new(),
        }
    }
}

/// Carpeta donde Kompas guarda sus cosas.
pub fn folder() -> Option<PathBuf> {
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")))
    };
    Some(base?.join("kompas"))
}

fn path() -> Option<PathBuf> {
    Some(folder()?.join("ajustes.txt"))
}

fn read_kinds(kinds: &mut [Kind; SLOTS], text: &str) {
    for (slot, name) in kinds.iter_mut().zip(text.split(',')) {
        if let Some(kind) = Kind::all().find(|k| k.name() == name) {
            *slot = kind;
        }
    }
}

impl Settings {
    pub fn load() -> Self {
        path().and_then(|p| std::fs::read_to_string(p).ok()).map_or_else(Self::default, |t| Self::parse(&t))
    }

    pub fn parse(text: &str) -> Self {
        let mut s = Self::default();
        let mut favorites = None;
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key {
                "cuatro_platos" => s.four_decks = value == "si",
                "ondas_juntas" => s.waves_together = value == "si",
                "ajustar_cue" => s.snap = value == "si",
                "saltos_a_tiempo" => s.quantize = value == "si",
                "ver_efectos" => s.show_fx = value == "si",
                "cuatro_unidades" => s.four_units = value == "si",
                "ver_grabadora" => s.loop_panel = value == "si",
                "golpes_de_grabadora" => {
                    s.loop_beats = value.parse().ok().filter(|b| BEATS.contains(b)).unwrap_or(s.loop_beats);
                }
                "baterias" => {
                    for (kit, name) in s.kits.iter_mut().zip(value.split(',')) {
                        *kit = (0..KITS).find(|i| kits::name(*i) == name).unwrap_or(*kit);
                    }
                }
                "efectos_de_canal" => {
                    for (channel, name) in s.channels.iter_mut().zip(value.split(',')) {
                        *channel = fx::CHANNEL.into_iter().find(|k| channel_name(*k) == name).flatten();
                    }
                }
                "ecualizador" => s.eq = EqModel::ALL.into_iter().find(|m| m.name() == value).unwrap_or_default(),
                "filtro" => s.filter = FilterModel::ALL.into_iter().find(|m| m.name() == value).unwrap_or_default(),
                "boost" => s.boost = value.parse().unwrap_or(s.boost).min(12),
                "grabaciones" => s.recordings = Some(value.into()),
                "carpeta" => s.folder = Some(value.into()),
                "tarjeta" => s.device = Some(value.into()),
                "bufer" => s.buffer = value.parse().ok(),
                "mesa_externa" => s.external = value == "si",
                "salida_dividida" => s.split_output = value == "si",
                "auriculares" => s.phones = Some(value.into()),
                "entrada" => s.input = Some(value.into()),
                "canales_de_entrada" => {
                    let channel = |text: &str| text.parse::<usize>().ok()?.checked_sub(1);
                    let pair = value.split_once('-').and_then(|(l, r)| Some((channel(l)?, channel(r)?)));
                    s.input_pair = pair.unwrap_or(s.input_pair);
                }
                // Una línea por favorito; vacía si se han quitado todos.
                "favorito" => favorites.get_or_insert_with(Vec::new).extend(Favorite::parse(value)),
                _ => {
                    if let Some(action) = key.strip_prefix("tecla_") {
                        s.keys.insert(action.into(), value.into());
                    }
                    let unit = key.strip_prefix("efectos_").and_then(|n| n.parse::<usize>().ok());
                    if let Some(kinds) = unit.and_then(|n| s.fx.get_mut(n.checked_sub(1)?)) {
                        read_kinds(kinds, value);
                    }
                }
            }
        }
        s.favorites = favorites.unwrap_or(s.favorites);
        s.favorites.truncate(FAVORITES);
        s
    }

    pub fn to_text(&self) -> String {
        let yes = |v: bool| if v { "si" } else { "no" };
        let mut text = format!(
            "cuatro_platos={}\nondas_juntas={}\najustar_cue={}\nsaltos_a_tiempo={}\nver_efectos={}\ncuatro_unidades={}\nsalida_dividida={}\nmesa_externa={}\n",
            yes(self.four_decks),
            yes(self.waves_together),
            yes(self.snap),
            yes(self.quantize),
            yes(self.show_fx),
            yes(self.four_units),
            yes(self.split_output),
            yes(self.external)
        );
        for (i, kinds) in self.fx.iter().enumerate() {
            text += &format!("efectos_{}={}\n", i + 1, kinds.map(Kind::name).join(","));
        }
        text += &format!("ver_grabadora={}\ngolpes_de_grabadora={}\n", yes(self.loop_panel), self.loop_beats);
        text += &format!("baterias={}\n", self.kits.map(kits::name).join(","));
        text += &format!("efectos_de_canal={}\nboost={}\n", self.channels.map(channel_name).join(","), self.boost);
        text += &format!("ecualizador={}\nfiltro={}\n", self.eq.name(), self.filter.name());
        if let Some(folder) = &self.recordings {
            text += &format!("grabaciones={}\n", folder.display());
        }
        if let Some(folder) = &self.folder {
            text += &format!("carpeta={}\n", folder.display());
        }
        if let Some(device) = &self.device {
            text += &format!("tarjeta={device}\n");
        }
        if let Some(buffer) = self.buffer {
            text += &format!("bufer={buffer}\n");
        }
        if let Some(device) = &self.phones {
            text += &format!("auriculares={device}\n");
        }
        if let Some(device) = &self.input {
            text += &format!("entrada={device}\n");
        }
        text += &format!("canales_de_entrada={}-{}\n", self.input_pair.0 + 1, self.input_pair.1 + 1);
        if self.favorites.is_empty() {
            text += "favorito=\n";
        }
        for favorite in &self.favorites {
            text += &format!("favorito={}\n", favorite.to_text());
        }
        for (action, key) in &self.keys {
            text += &format!("tecla_{action}={key}\n");
        }
        text
    }

    /// Si no se puede guardar, la aplicación sigue igual: solo se pierden las preferencias.
    pub fn save(&self) {
        if let Some(path) = path() {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, self.to_text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn se_guardan_y_se_recuperan_igual() {
        let settings = Settings {
            four_decks: true,
            waves_together: true,
            snap: false,
            quantize: false,
            show_fx: false,
            four_units: true,
            loop_panel: true,
            loop_beats: 16,
            fx: [
                [Kind::Drive, Kind::LoFi, Kind::PingPong],
                [Kind::RingMod; SLOTS],
                [Kind::Brake, Kind::Glue, Kind::TapeEcho],
                [Kind::Filter, Kind::AutoFilter, Kind::Width],
            ],
            kits: [3, 1, 0, 5],
            channels: [None, Some(Kind::Noise), Some(Kind::Reverb), None],
            eq: EqModel::Four,
            filter: FilterModel::Ladder,
            boost: 3,
            recordings: Some("D:\\Sesiones".into()),
            folder: Some("C:\\Música\\a=b".into()),
            device: Some("wasapi:{0.0.0}".into()),
            buffer: Some(256),
            split_output: true,
            external: true,
            phones: Some("wasapi:{1.0.0}".into()),
            input: Some("wasapi:{2.0.0}".into()),
            input_pair: (2, 2),
            favorites: vec![
                Favorite::List("Viernes: 1=2".into()),
                Favorite::History,
                Favorite::Folder("House\\Deep".into()),
                Favorite::Music,
                Favorite::Recordings,
            ],
            keys: [("cargar", "Tab"), ("play_a", "")].map(|(a, k)| (a.into(), k.into())).into(),
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        let none = Settings { favorites: Vec::new(), ..Settings::default() };
        assert_eq!(Settings::parse(&none.to_text()), none);
        assert_eq!(Settings::parse("roto\n=\n"), Settings::default());
    }
}
