//! Preferencias que se recuerdan entre sesiones, en un archivo de texto `clave=valor`.

use std::path::PathBuf;

use crate::{
    engine::DECKS,
    fx::{self, Kind, SLOTS, UNITS, channel_name},
    kits::{self, KITS},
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
    /// Efectos elegidos en cada unidad.
    pub fx: [[Kind; SLOTS]; UNITS],
    /// Kit de batería de cada unidad.
    pub kits: [usize; UNITS],
    /// Efecto que acompaña al filtro de cada canal.
    pub channels: [Option<Kind>; DECKS],
    /// Decibelios que sube BOOST.
    pub boost: u32,
    pub folder: Option<PathBuf>,
    /// Carpeta de grabaciones; `None` usa la de siempre.
    pub recordings: Option<PathBuf>,
    pub device: Option<String>,
    /// Muestras por bloque; `None` deja el valor de la tarjeta.
    pub buffer: Option<u32>,
    pub split_output: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            four_decks: false,
            waves_together: false,
            snap: true,
            quantize: true,
            show_fx: true,
            fx: fx::FIRST,
            kits: [0; UNITS],
            channels: [None; DECKS],
            boost: 6,
            folder: None,
            recordings: None,
            device: None,
            buffer: None,
            split_output: false,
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
        if let Some(kind) = Kind::ALL.into_iter().find(|k| k.name() == name) {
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
        for (key, value) in text.lines().filter_map(|l| l.split_once('=')) {
            match key {
                "cuatro_platos" => s.four_decks = value == "si",
                "ondas_juntas" => s.waves_together = value == "si",
                "ajustar_cue" => s.snap = value == "si",
                "saltos_a_tiempo" => s.quantize = value == "si",
                "ver_efectos" => s.show_fx = value == "si",
                "efectos_1" => read_kinds(&mut s.fx[0], value),
                "efectos_2" => read_kinds(&mut s.fx[1], value),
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
                "boost" => s.boost = value.parse().unwrap_or(s.boost).min(12),
                "grabaciones" => s.recordings = Some(value.into()),
                "carpeta" => s.folder = Some(value.into()),
                "tarjeta" => s.device = Some(value.into()),
                "bufer" => s.buffer = value.parse().ok(),
                "salida_dividida" => s.split_output = value == "si",
                _ => {}
            }
        }
        s
    }

    pub fn to_text(&self) -> String {
        let yes = |v: bool| if v { "si" } else { "no" };
        let mut text = format!(
            "cuatro_platos={}\nondas_juntas={}\najustar_cue={}\nsaltos_a_tiempo={}\nver_efectos={}\nsalida_dividida={}\n",
            yes(self.four_decks),
            yes(self.waves_together),
            yes(self.snap),
            yes(self.quantize),
            yes(self.show_fx),
            yes(self.split_output)
        );
        for (i, kinds) in self.fx.iter().enumerate() {
            text += &format!("efectos_{}={}\n", i + 1, kinds.map(Kind::name).join(","));
        }
        text += &format!("baterias={}\n", self.kits.map(kits::name).join(","));
        text += &format!("efectos_de_canal={}\nboost={}\n", self.channels.map(channel_name).join(","), self.boost);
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
            fx: [[Kind::Drive, Kind::LoFi, Kind::PingPong], [Kind::RingMod; SLOTS]],
            kits: [3, 1],
            channels: [None, Some(Kind::Noise), Some(Kind::Reverb), None],
            boost: 3,
            recordings: Some("D:\\Sesiones".into()),
            folder: Some("C:\\Música\\a=b".into()),
            device: Some("wasapi:{0.0.0}".into()),
            buffer: Some(256),
            split_output: true,
        };
        assert_eq!(Settings::parse(&settings.to_text()), settings);
        assert_eq!(Settings::parse("roto\n=\n"), Settings::default());
    }
}
