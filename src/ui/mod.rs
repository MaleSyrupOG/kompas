//! Interfaz. Solo envía órdenes al motor y dibuja su estado; no toca el audio.

mod browser;
mod covers;
mod deck;
mod drums;
mod favorites;
mod fx;
mod grid;
mod keys;
mod listen;
mod live;
mod looper;
mod midi;
mod mixer;
mod remix;
mod screen;
mod smart;
mod sequence;
mod stems;
mod theme;
mod top;
mod wave;
mod widgets;

use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::Ordering::Relaxed,
        mpsc::{Receiver, Sender, channel},
    },
    time::{Duration, Instant},
};

use eframe::egui::{self, Rect, UiBuilder, pos2, vec2};

use crate::language::{self, tr};
use crate::{
    audio::{Audio, DeviceInfo},
    controls,
    engine::{Band, Command, DECKS, Output, Remote, Side},
    eq::{BANDS, EqModel},
    fx::{Kind, UNITS, UnitControls},
    grid::Grid,
    library::{Event, Library, Loaded, is_audio},
    loudness::{self, Loudness},
    notes::{Hotcue, Notes},
    recorder::{self, Recorder},
    sets::{Cell, Shelf},
    settings::Settings,
    stems::{PARTS, Stems, shop::{self, Shop}},
    track::{EXTENSIONS, Track, plain_name},
};
use keys::Holder;
use wave::View;

/// Márgenes de tempo disponibles, en tanto por ciento.
const TEMPO_RANGES: [f64; 3] = [8.0, 16.0, 50.0];
const NUDGE: f64 = 0.03;
/// Segundos que tiene que sonar una canción para entrar en el historial.
const HEARD: f32 = 30.0;
const NOTICE: Duration = Duration::from_secs(7);
/// Tamaños de bucle y de salto, como potencias de dos: de 1/32 a 32 golpes y de 1 a 64.
const LOOP_SIZES: std::ops::RangeInclusive<i32> = -5..=5;
const JUMP_SIZES: std::ops::RangeInclusive<i32> = 0..=6;

/// Botón que actúa mientras se mantiene pulsado.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Cue,
    CuePlay,
    Hot(usize),
    Reverse,
}

struct Deck {
    track: Option<Arc<Track>>,
    path: Option<PathBuf>,
    grid: Option<Arc<Grid>>,
    stems: Option<Arc<Stems>>,
    /// Con esto es un plato de remezcla, y sin ello de pista.
    remix: Option<Box<remix::Slots>>,
    /// Es un plato de entrada en directo.
    live: bool,
    /// Se ven las cuatro partes en vez de la onda entera.
    stems_open: bool,
    parts: [stems::Part; PARTS],
    notes: Notes,
    /// Con este nombre se guardan las notas de la pista.
    file: Option<String>,
    loudness: Option<Loudness>,
    /// Nombre del archivo que se está cargando.
    loading: Option<String>,
    request: u64,
    /// Velocidad: 1 es la original.
    ratio: f64,
    keylock: bool,
    /// Cambio de tono, en semitonos, y la posición de su mando.
    key: f64,
    key_knob: f32,
    synced: bool,
    range: usize,
    trim: f32,
    auto_gain: bool,
    filter: f32,
    filter_on: bool,
    /// Unidades de efectos por las que pasa.
    fx: [bool; UNITS],
    eq: [f32; BANDS],
    kill: [bool; BANDS],
    volume: f32,
    side: Side,
    monitor: bool,
    /// Posición suavizada para dibujar: el motor avanza a saltos, por bloques.
    position: f64,
    held: Option<(Held, Holder)>,
    loop_size: i32,
    jump_size: i32,
    nudge: f64,
    level: f32,
    /// Segundos que lleva sonando; `None` si ya está en el historial.
    heard: Option<f32>,
}

impl Deck {
    fn new(side: Side) -> Self {
        Self {
            track: None,
            path: None,
            grid: None,
            stems: None,
            remix: None,
            live: false,
            stems_open: false,
            parts: Default::default(),
            notes: Notes::default(),
            file: None,
            loudness: None,
            loading: None,
            request: 0,
            ratio: 1.0,
            keylock: true,
            key: 0.0,
            key_knob: 0.5,
            synced: false,
            range: 0,
            trim: 0.5,
            auto_gain: true,
            filter: 0.5,
            filter_on: false,
            fx: [false; UNITS],
            eq: [0.5; BANDS],
            kill: [false; BANDS],
            volume: 1.0,
            side,
            monitor: false,
            position: 0.0,
            held: None,
            loop_size: 2,
            jump_size: 2,
            nudge: 0.0,
            level: 0.0,
            heard: None,
        }
    }

    /// BPM que se está oyendo.
    fn bpm(&self) -> Option<f64> {
        if let Some(slots) = &self.remix {
            return Some(slots.set.bpm * self.ratio);
        }
        let rate = self.track.as_ref()?.sample_rate;
        Some(self.grid.as_ref()?.bpm_at(self.position, rate) * self.ratio)
    }
}

/// Lo que se pide al selector de archivos, y lo que devuelve si no se cancela.
#[derive(Clone, Copy)]
enum Pick {
    Music,
    Recordings,
    Track { deck: usize },
    Cell { deck: usize, column: usize, cell: usize },
}
type Picked = (Pick, Option<PathBuf>);

pub struct App {
    audio: Audio,
    remote: Remote,
    library: Library,
    shop: Shop,
    /// Conjuntos de remezcla guardados.
    sets: Shelf,
    /// Sonido copiado de una celda.
    copied: Option<Cell>,
    settings: Settings,
    decks: [Deck; DECKS],
    units: [UnitControls; UNITS],
    drums: [drums::DrumBox; UNITS],
    looper: looper::LoopBox,
    input: live::LiveInput,
    crossfader: f32,
    master: f32,
    boost: bool,
    recorder: Option<Recorder>,
    monitor_mix: f32,
    monitor_volume: f32,
    master_level: [f32; 2],
    /// Segundos visibles en las ondas ampliadas.
    zoom: f32,
    tree: browser::Tree,
    covers: covers::Covers,
    /// Desplazamiento y altura visible de la lista en el último dibujo.
    list_view: (f32, f32),
    /// Fila que hay que dejar a la vista.
    reveal: Option<usize>,
    /// Plato al que se dirigen los atajos de teclado.
    focus: usize,
    key_nudge: f64,
    /// Números y signos pulsados, por su sitio en el teclado.
    places: Vec<egui::Key>,
    want_load: Option<(usize, PathBuf)>,
    preview: Option<listen::Listening>,
    keys: Vec<(keys::Action, Option<egui::Key>)>,
    /// Acción que espera una tecla nueva, y las dos que acaban de intercambiarla.
    binding: Option<keys::Action>,
    swapped: Option<(keys::Action, keys::Action)>,
    help_open: bool,
    grid_open: bool,
    midi: midi::Ports,
    /// Nombre que se está escribiendo para guardar la disposición.
    layout_name: String,
    /// Lista inteligente cuyas condiciones se están cambiando.
    smart: Option<usize>,
    /// Plato de la ventana de la rejilla.
    grid_deck: usize,
    /// Los platos muestran el tiempo transcurrido en vez del restante.
    elapsed: bool,
    auto_master: bool,
    taps: grid::Taps,
    sound_open: bool,
    devices: Vec<DeviceInfo>,
    notice: Option<(String, Instant)>,
    /// Hasta cuándo hay que redibujar aunque no suene nada.
    awake_until: Instant,
    picked: (Sender<Picked>, Receiver<Picked>),
    picking: bool,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        theme::apply(&cc.egui_ctx);
        let (audio, remote) = Audio::new();
        let settings = Settings::load();
        language::choose(settings.language);
        let mut app = Self {
            audio,
            remote,
            library: Library::new(waker(&cc.egui_ctx)),
            shop: Shop::new(shop::folder(), waker(&cc.egui_ctx)),
            sets: Shelf::new(recorder::default_folder().join(tr("Remezclas")), waker(&cc.egui_ctx)),
            copied: None,
            decks: [Side::Left, Side::Right, Side::Left, Side::Right].map(Deck::new),
            units: settings.fx.map(UnitControls::new),
            drums: settings.kits.map(drums::DrumBox::new),
            looper: Default::default(),
            input: Default::default(),
            crossfader: 0.5,
            master: 1.0,
            boost: false,
            recorder: None,
            monitor_mix: 0.0,
            monitor_volume: 0.8,
            master_level: [0.0; 2],
            zoom: 8.0,
            tree: browser::Tree::default(),
            covers: covers::Covers::new(&cc.egui_ctx),
            list_view: (0.0, 0.0),
            reveal: None,
            focus: 0,
            key_nudge: 0.0,
            places: Vec::new(),
            want_load: None,
            preview: None,
            keys: keys::keymap(&settings.keys),
            binding: None,
            swapped: None,
            help_open: false,
            grid_open: false,
            midi: Default::default(),
            layout_name: String::new(),
            smart: None,
            grid_deck: 0,
            elapsed: false,
            auto_master: true,
            taps: grid::Taps::default(),
            sound_open: false,
            devices: Vec::new(),
            notice: None,
            awake_until: Instant::now(),
            picked: channel(),
            picking: false,
            settings,
        };
        app.open_audio();
        app.remote.send(Command::Snap(app.settings.snap));
        app.remote.send(Command::Quantize(app.settings.quantize));
        app.send_eq_model();
        app.send(Command::FilterModel(app.settings.filter));
        for unit in 0..UNITS {
            app.send_unit(unit);
        }
        for (deck, kind) in app.settings.channels.into_iter().enumerate() {
            app.send(Command::ChannelFx { deck, kind });
        }
        app.remote.send(Command::MonitorVolume(controls::fader(app.monitor_volume)));
        app.open_midi();
        if let Some(folder) = app.settings.folder.clone().filter(|f| f.is_dir()) {
            app.library.open_folder(folder);
        }
        app.library.watch_discs();
        // Permite abrir canciones desde la línea de comandos: una por plato.
        let files: Vec<PathBuf> =
            std::env::args_os().skip(1).map(PathBuf::from).filter(|p| is_audio(p)).collect();
        if files.len() > 2 {
            app.settings.layout.four_decks = true;
        }
        for (deck, path) in files.into_iter().take(DECKS).enumerate() {
            app.load(deck, path);
        }
        app
    }

    fn visible_decks(&self) -> &'static [usize] {
        if self.settings.layout.four_decks { &[0, 1, 2, 3] } else { &[0, 1] }
    }

    fn playing(&self, deck: usize) -> bool {
        self.remote.shared.decks[deck].playing.load(Relaxed)
    }

    fn say(&mut self, text: impl Into<String>) {
        self.notice = Some((text.into(), Instant::now()));
    }

    fn send(&mut self, command: Command) {
        self.remote.send(command);
        // El motor responde en el siguiente bloque: se sigue dibujando un momento.
        self.awake_until = Instant::now() + Duration::from_millis(300);
    }

    fn open_audio(&mut self) {
        // La tarjeta nueva puede ir a otra frecuencia, y un archivo solo tiene una.
        let recording = self.recorder.is_some();
        if recording {
            self.stop_recording();
        }
        let device = self.settings.device.clone();
        let mut result = self.audio.open(device.as_deref(), self.settings.buffer, self.settings.mode);
        if result.is_err() && device.is_some() {
            // La tarjeta guardada puede estar desenchufada: se prueba con la de Windows.
            result = self.audio.open(None, self.settings.buffer, self.settings.mode);
            if result.is_ok() {
                self.say(tr("La tarjeta elegida no está disponible. Se usa la predeterminada."));
            }
        }
        if let Err(error) = result {
            self.say(trf!("Sin sonido. {}", error));
        }
        self.send_output();
        self.open_phones();
        if recording {
            self.start_recording();
        }
    }

    /// Mezcla en una mesa de verdad: aquí no actúan los volúmenes ni el crossfader.
    fn external(&self) -> bool {
        self.settings.external && self.audio.opened.as_ref().is_some_and(|o| o.channels >= 4)
    }

    fn send_output(&mut self) {
        let output = if self.external() {
            Output::External
        } else if self.settings.split_output {
            Output::Split
        } else {
            Output::Stereo
        };
        self.send(Command::Output(output));
    }

    /// Lleva los auriculares al dispositivo elegido, o los deja en la tarjeta de la mezcla.
    fn open_phones(&mut self) {
        let line = match self.settings.phones.clone() {
            Some(id) if self.audio.opened.is_some() => match self.audio.open_phones(&id, self.settings.buffer, self.settings.mode) {
                Ok(line) => Some(line),
                Err(error) => {
                    self.say(trf!("Los auriculares no suenan. {}.", error));
                    None
                }
            },
            _ => {
                self.audio.close_phones();
                None
            }
        };
        self.send(Command::Phones(line));
    }

    fn recordings_folder(&self) -> PathBuf {
        self.settings.recordings.clone().unwrap_or_else(recorder::default_folder)
    }

    fn start_recording(&mut self) {
        let rate = self.audio.opened.as_ref().map_or(48_000, |o| o.sample_rate);
        match Recorder::start(&self.recordings_folder(), rate) {
            Ok((recorder, tape)) => {
                self.recorder = Some(recorder);
                self.send(Command::Record(Some(tape)));
            }
            Err(error) => {
                let folder = self.recordings_folder();
                self.say(trf!("No se puede grabar en {}: {}.", folder.display(), error));
            }
        }
    }

    fn stop_recording(&mut self) {
        let Some(recorder) = self.recorder.take() else { return };
        self.send(Command::Record(None));
        let rate = self.audio.opened.as_ref().map_or(48_000, |o| o.sample_rate);
        self.say(match recorder.finish() {
            Err(error) => trf!("La grabación se ha cortado: {}. Lo anterior está en {}.", error, self.recordings_folder().display()),
            Ok(done) => {
                let file = done.files.last().map(|f| f.display().to_string()).unwrap_or_default();
                let mut text = trf!("Grabado en {}", file);
                if done.files.len() > 1 {
                    text += " ";
                    text += &trf!("y {} archivos anteriores", done.files.len() - 1);
                }
                if done.lost > 0 {
                    text += &trf!(". Faltan {} s: el disco no daba abasto", format_args!("{:.1}", done.lost as f64 / rate as f64));
                }
                text + "."
            }
        });
    }

    fn toggle_recording(&mut self) {
        if self.recorder.is_some() { self.stop_recording() } else { self.start_recording() }
    }

    fn send_boost(&mut self) {
        let gain = if self.boost { controls::db(self.settings.boost as f32) } else { 1.0 };
        self.send(Command::Boost(gain));
    }

    /// Carga una canción en un plato. En uno de remezcla va a una celda libre.
    fn load(&mut self, deck: usize, path: PathBuf) {
        if self.is_remix(deck) {
            return self.fill_cell(deck, path, None);
        }
        if self.playing(deck) {
            self.say(trf!("Para el plato {} antes de cargar otra pista.", theme::LETTER[deck]));
            return;
        }
        let d = &mut self.decks[deck];
        d.request += 1;
        d.loading = Some(plain_name(&path));
        self.library.load_track(deck, d.request, path);
    }

    /// Carga en el primer plato libre: antes uno vacío que uno parado.
    fn load_anywhere(&mut self, path: PathBuf) {
        let free = |app: &Self, d: usize| !app.playing(d) && app.decks[d].loading.is_none() && !app.is_remix(d) && !app.decks[d].live;
        let decks = self.visible_decks();
        let empty = decks.iter().find(|d| free(self, **d) && self.decks[**d].track.is_none());
        match empty.or_else(|| decks.iter().find(|d| free(self, **d))) {
            Some(deck) => self.load(*deck, path),
            None => self.say(tr("No hay ningún plato de pista libre. Para uno para cargar otra.")),
        }
    }

    fn finish_load(&mut self, deck: usize, request: u64, result: Result<Box<Loaded>, String>) {
        if request != self.decks[deck].request || self.is_remix(deck) {
            return;
        }
        let name = self.decks[deck].loading.take().unwrap_or_default();
        match result {
            Err(error) => self.say(format!("{name}: {error}.")),
            Ok(_) if self.playing(deck) => {
                self.say(trf!("El plato {} ya está sonando: no se ha cargado {}.", theme::LETTER[deck], name));
            }
            Ok(loaded) => {
                let Loaded { track, path, grid, loudness, notes, id, .. } = *loaded;
                let d = &mut self.decks[deck];
                d.live = false;
                d.track = Some(track.clone());
                d.path = Some(path.clone());
                (d.stems, d.stems_open) = (None, false);
                d.grid = grid.clone();
                (d.notes, d.file, d.loudness) = (notes, id, loudness);
                d.heard = Some(0.0);
                d.position = 0.0;
                d.held = None;
                self.set_key(deck, 0.0);
                self.send_gain(deck);
                self.send(Command::Load { deck, track, grid });
                self.reset_parts(deck);
                self.recall_stems(deck, &path);
                self.settle_grid(deck);
                self.keep_input();
            }
        }
    }

    /// Abre el selector de Windows en otro hilo para que la pantalla no se congele.
    fn pick(&mut self, ctx: &egui::Context, what: Pick) {
        if std::mem::replace(&mut self.picking, true) {
            return;
        }
        let (sender, wake) = (self.picked.0.clone(), waker(ctx));
        let folder = match what {
            Pick::Recordings => Some(self.recordings_folder()).filter(|f| f.is_dir()),
            _ => self.library.root.clone(),
        };
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            let picked = match what {
                Pick::Music => dialog.set_title(tr("Elige tu carpeta de música")).pick_folder(),
                Pick::Recordings => dialog.set_title(tr("Elige dónde guardar las grabaciones")).pick_folder(),
                Pick::Track { .. } | Pick::Cell { .. } => {
                    dialog.set_title(tr("Elige una pista")).add_filter("Audio", EXTENSIONS).pick_file()
                }
            };
            let _ = sender.send((what, picked));
            wake();
        });
    }

    fn open_folder(&mut self, folder: PathBuf) {
        self.settings.folder = Some(folder.clone());
        self.settings.save();
        self.library.open_folder(folder);
    }

    /// Cuatro platos o dos, y ondas juntas o cada una en su plato.
    fn toggle_play(&mut self, deck: usize) {
        let state = &self.remote.shared.decks[deck];
        // Con CUE mantenido, PLAY deja la pista sonando en vez de pararla.
        let on = !state.playing.load(Relaxed) || state.previewing.load(Relaxed);
        self.send(Command::Play { deck, on });
    }

    /// Aprieta un botón que actúa mientras se mantiene. Si había otro, lo releva.
    fn hold(&mut self, deck: usize, held: Held, holder: Holder) {
        let command = match held {
            Held::Cue => Command::Cue { deck, down: true },
            Held::CuePlay => Command::CuePlay { deck, down: true },
            Held::Reverse => Command::Reverse { deck, on: true },
            Held::Hot(slot) => match self.decks[deck].notes.hotcues[slot] {
                Some(Hotcue { frame, end }) => Command::Trigger { deck, frame, end },
                None => return,
            },
        };
        if self.decks[deck].held.is_some_and(|(h, _)| h == held) {
            return;
        }
        if self.decks[deck].held.is_some_and(|(h, _)| h == Held::Reverse) {
            self.release(deck);
        }
        self.decks[deck].held = Some((held, holder));
        self.send(command);
    }

    fn release(&mut self, deck: usize) {
        match self.decks[deck].held.take() {
            None => {}
            Some((Held::Cue, _)) => self.send(Command::Cue { deck, down: false }),
            Some((Held::CuePlay, _)) => self.send(Command::CuePlay { deck, down: false }),
            Some((Held::Hot(_), _)) => self.send(Command::Release { deck }),
            Some((Held::Reverse, _)) => self.send(Command::Reverse { deck, on: false }),
        }
    }

    fn save_notes(&self, deck: usize) {
        if let Some(file) = &self.decks[deck].file {
            self.decks[deck].notes.save(file);
        }
    }

    /// Salta a un punto guardado o, si el hueco está libre, guarda uno.
    fn press_hotcue(&mut self, deck: usize, slot: usize, holder: Holder) {
        if self.decks[deck].track.is_none() {
            return;
        }
        if self.decks[deck].notes.hotcues[slot].is_some() {
            self.hold(deck, Held::Hot(slot), holder);
            return;
        }
        let cue = match self.region(deck) {
            Some([start, end]) => Hotcue { frame: start, end: Some(end) },
            None => {
                let here = self.remote.shared.decks[deck].position.get();
                let grid = self.decks[deck].grid.as_ref().filter(|_| self.settings.snap);
                Hotcue { frame: grid.map_or(here, |g| g.nearest_beat(here)).max(0.0), end: None }
            }
        };
        self.decks[deck].notes.hotcues[slot] = Some(cue);
        self.save_notes(deck);
    }

    fn forget_hotcue(&mut self, deck: usize, slot: usize) {
        self.decks[deck].notes.hotcues[slot] = None;
        self.save_notes(deck);
    }

    /// Bucle activo: principio y final.
    fn region(&self, deck: usize) -> Option<[f64; 2]> {
        let region = self.remote.shared.decks[deck].region.each_ref().map(|v| v.get());
        (region[1] > region[0]).then_some(region)
    }

    /// Golpes del bucle activo o, si no hay, los del que se haría.
    fn loop_beats(&self, deck: usize) -> f64 {
        match (self.region(deck), &self.decks[deck].grid) {
            (Some([start, end]), Some(grid)) => grid.beat_at(end) - grid.beat_at(start),
            _ => 2f64.powi(self.decks[deck].loop_size),
        }
    }

    fn toggle_loop(&mut self, deck: usize) {
        let beats = self.region(deck).is_none().then(|| 2f64.powi(self.decks[deck].loop_size));
        self.send(Command::Loop { deck, beats });
    }

    /// El doble (`1`) o la mitad (`-1`) de bucle.
    fn resize_loop(&mut self, deck: usize, step: i32) {
        let beats = self.loop_beats(deck) * 2f64.powi(step);
        let size = beats.log2().round() as i32;
        if LOOP_SIZES.contains(&size) {
            self.decks[deck].loop_size = size;
            if self.region(deck).is_some() {
                self.send(Command::Loop { deck, beats: Some(beats) });
            }
        }
    }

    fn resize_jump(&mut self, deck: usize, step: i32) {
        let size = &mut self.decks[deck].jump_size;
        *size = (*size + step).clamp(*JUMP_SIZES.start(), *JUMP_SIZES.end());
    }

    fn jump(&mut self, deck: usize, sign: f64) {
        let beats = sign * 2f64.powi(self.decks[deck].jump_size);
        self.send(Command::Jump { deck, beats });
    }

    fn toggle_flux(&mut self, deck: usize) {
        let on = !self.remote.shared.decks[deck].flux.load(Relaxed);
        self.send(Command::Flux { deck, on });
    }

    fn set_key(&mut self, deck: usize, semitones: f64) {
        let semitones = semitones.clamp(-12.0, 12.0);
        let d = &mut self.decks[deck];
        (d.key, d.key_knob) = (semitones, (semitones / 24.0 + 0.5) as f32);
        // Un cambio de tono sin conservar el tono no se oiría.
        if semitones != 0.0 && !d.keylock {
            self.toggle_keylock(deck);
        }
        self.send(Command::Key { deck, semitones });
        self.retouch_playing(deck);
    }

    fn send_gain(&mut self, deck: usize) {
        let d = &self.decks[deck];
        let auto = if d.auto_gain { loudness::correction(d.loudness) } else { 0.0 };
        self.send(Command::Gain { deck, gain: controls::trim(d.trim) * controls::db(auto as f32) });
        self.retouch_playing(deck);
    }

    fn choose_channel(&mut self, deck: usize, kind: Option<Kind>) {
        self.settings.channels[deck] = kind;
        self.settings.save();
        self.send(Command::ChannelFx { deck, kind });
    }

    /// Mover el mando enciende el filtro; dejarlo en el centro lo apaga.
    fn turn_filter(&mut self, deck: usize) {
        let amount = self.decks[deck].filter * 2.0 - 1.0;
        self.send(Command::Filter { deck, amount });
        let on = amount.abs() > 0.01;
        if self.decks[deck].filter_on != on {
            self.toggle_filter(deck);
        }
    }

    fn toggle_filter(&mut self, deck: usize) {
        self.decks[deck].filter_on ^= true;
        let on = self.decks[deck].filter_on;
        self.send(Command::FilterOn { deck, on });
    }

    fn toggle_quantize(&mut self) {
        self.settings.quantize ^= true;
        self.settings.save();
        self.send(Command::Quantize(self.settings.quantize));
    }

    fn toggle_fullscreen(&self, ctx: &egui::Context) {
        let full = ctx.input(|i| i.viewport().fullscreen == Some(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(!full));
    }

    fn set_nudge(&mut self, deck: usize, amount: f64) {
        if self.decks[deck].nudge != amount {
            self.decks[deck].nudge = amount;
            self.send(Command::Nudge { deck, amount });
        }
    }

    fn send_tempo(&mut self, deck: usize) {
        let ratio = self.decks[deck].ratio;
        self.decks[deck].synced = self.master() == Some(deck) && self.decks[deck].synced;
        self.send(Command::Tempo { deck, ratio });
    }

    /// Plato que marca el tempo.
    fn master(&self) -> Option<usize> {
        Some(self.remote.shared.master.load(Relaxed)).filter(|m| *m < DECKS)
    }

    fn toggle_sync(&mut self, deck: usize) {
        if self.decks[deck].grid.is_none() && self.decks[deck].track.is_some() && !self.decks[deck].synced {
            self.say(tr("Esta pista no tiene rejilla de tiempos. Pulsa su BPM para marcar el ritmo."));
        }
        self.decks[deck].synced ^= true;
        let on = self.decks[deck].synced;
        self.send(Command::Sync { deck, on });
    }

    fn toggle_keylock(&mut self, deck: usize) {
        self.decks[deck].keylock ^= true;
        let on = self.decks[deck].keylock;
        self.keylock_columns(deck, on);
        self.send(Command::Keylock { deck, on });
    }

    fn toggle_snap(&mut self) {
        self.settings.snap ^= true;
        self.settings.save();
        self.send(Command::Snap(self.settings.snap));
    }

    fn send_eq(&mut self, deck: usize, band: Band) {
        let d = &self.decks[deck];
        let gain = if d.kill[band as usize] { 0.0 } else { controls::eq(self.settings.eq, d.eq[band as usize]) };
        self.send(Command::Eq { deck, band, gain });
    }

    /// El modelo de ecualizador, con las ganancias que le tocan.
    fn send_eq_model(&mut self) {
        self.send(Command::EqModel(self.settings.eq));
        for deck in 0..DECKS {
            for band in [Band::Low, Band::LowMid, Band::Mid, Band::High] {
                self.send_eq(deck, band);
            }
        }
    }

    /// La tecla de los medios quita los dos, si el ecualizador los tiene separados.
    fn kill_key(&mut self, deck: usize, band: Band) {
        self.toggle_kill(deck, band);
        if band == Band::Mid && self.settings.eq == EqModel::Four {
            let on = self.decks[deck].kill[band as usize];
            if self.decks[deck].kill[Band::LowMid as usize] != on {
                self.toggle_kill(deck, Band::LowMid);
            }
        }
    }

    fn toggle_kill(&mut self, deck: usize, band: Band) {
        self.decks[deck].kill[band as usize] ^= true;
        self.send_eq(deck, band);
    }

    fn toggle_listen(&mut self, deck: usize) {
        self.decks[deck].monitor ^= true;
        let on = self.decks[deck].monitor;
        self.send(Command::Monitor { deck, on });
    }

    fn set_volume(&mut self, deck: usize, v: f32) {
        self.decks[deck].volume = v.clamp(0.0, 1.0);
        let gain = controls::fader(self.decks[deck].volume);
        self.send(Command::Volume { deck, gain });
    }

    fn set_crossfader(&mut self, v: f32) {
        self.crossfader = v.clamp(0.0, 1.0);
        self.send(Command::Crossfader(self.crossfader));
    }

    fn view(&self, deck: usize) -> View {
        let state = &self.remote.shared.decks[deck];
        let known = |v: f64| Some(v).filter(|v| *v >= 0.0);
        View {
            look: self.settings.look,
            position: self.decks[deck].position,
            tempo: self.decks[deck].ratio,
            cue: state.cue.get(),
            hotcues: self.decks[deck].notes.hotcues,
            region: self.region(deck),
            loop_in: known(state.loop_in.get()),
            ghost: known(state.ghost.get()),
        }
    }

    /// Onda ampliada de la canción o, con `split`, de sus cuatro partes.
    fn scrolling_wave(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize, split: bool) {
        let view = self.view(deck);
        let track = self.decks[deck].track.clone();
        let grid = self.decks[deck].grid.clone();
        let stems = self.shown_stems(deck).filter(|_| split);
        let lanes: Vec<wave::Lane> =
            stems.iter().flat_map(|s| s.waveforms.iter().zip(self.part_levels(deck))).collect();
        if let Some(frame) = wave::scrolling(ui, rect, deck, track.as_deref(), &lanes, grid.as_deref(), &view, self.zoom) {
            self.decks[deck].position = frame.max(0.0);
            self.send(Command::Seek { deck, frame });
        }
        if ui.rect_contains_pointer(rect) {
            let scroll = ui.input(|i| i.smooth_scroll_delta().y);
            self.zoom = (self.zoom * (-scroll / 300.0).exp()).clamp(2.0, 30.0);
        }
    }

    /// Recoge lo que ha llegado de otros hilos.
    fn receive(&mut self, ctx: &egui::Context) {
        self.remote.pump();
        while let Some(event) = self.library.poll() {
            match event {
                Event::Grid { deck, request, grid } => {
                    if request == self.decks[deck].request && self.decks[deck].loading.is_none() {
                        self.decks[deck].grid = grid.clone();
                        self.send(Command::Grid { deck, grid });
                    }
                }
                Event::Track { deck, request, result } => self.finish_load(deck, request, result),
            }
        }
        self.receive_stems();
        self.receive_sets();
        self.keep_sets(false);
        while let Ok(picked) = self.picked.1.try_recv() {
            self.picking = false;
            match picked {
                (_, None) => {}
                (Pick::Music, Some(path)) => self.open_folder(path),
                (Pick::Recordings, Some(path)) => {
                    self.settings.recordings = Some(path);
                    self.settings.save();
                }
                (Pick::Track { deck }, Some(path)) => self.load(deck, path),
                (Pick::Cell { deck, column, cell }, Some(path)) => self.fill_cell(deck, path, Some((column, cell))),
            }
        }
        // Lo que se suelta desde el Explorador de Windows llega sin posición fiable.
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            let path = file.path().to_path_buf();
            if path.is_dir() {
                self.open_folder(path);
            } else if is_audio(&path) {
                self.load_anywhere(path);
            } else {
                self.say(tr("Ese archivo no es de un formato de audio compatible."));
            }
        }
        if self.recorder.as_ref().is_some_and(Recorder::failed) {
            self.stop_recording();
        }
        if self.audio.take_failure() {
            self.open_audio();
            if self.audio.opened.is_some() {
                self.say(tr("Se ha perdido la tarjeta de sonido. Sigue por la predeterminada."));
            }
        }
        if self.audio.take_phones_failure() {
            self.open_phones();
            if !self.audio.has_phones() {
                self.say(tr("Se han desconectado los auriculares. Cuando vuelvan, pulsa Volver a buscar en Sonido."));
            }
        }
        self.check_preview();
        self.check_input();
        self.check_midi();
        if self.notice.as_ref().is_some_and(|(_, at)| at.elapsed() > NOTICE) {
            self.notice = None;
        }
    }

    /// Suaviza posiciones y medidores. Devuelve si algo se sigue moviendo.
    fn animate(&mut self, dt: f32) -> bool {
        let mut moving = false;
        let fall = 0.05f32.powf(dt / 0.4);
        let master = self.master();
        for i in 0..DECKS {
            let playing = self.playing(i);
            let state = &self.remote.shared.decks[i];
            let (target, level) = (state.position.get(), state.level.get());
            let (tempo, synced) = (state.tempo.get(), state.synced.load(Relaxed));
            let direction = if state.reverse.load(Relaxed) { -1.0 } else { 1.0 };
            let region = self.region(i);
            let d = &mut self.decks[i];
            if synced && d.synced && master != Some(i) {
                d.ratio = tempo;
            }
            if d.remix.is_some() || d.live {
                d.position = target;
                d.level = level.max(d.level * fall);
                moving |= playing || d.level > 0.003;
                continue;
            }
            let Some(track) = &d.track else { continue };
            let rate = track.sample_rate as f64;
            if playing {
                d.position += rate * (d.ratio + d.nudge) * dt as f64 * direction;
                let mut error = target - d.position;
                if let Some([start, end]) = region.filter(|r| (r[0]..=r[1]).contains(&target)) {
                    // Dentro de un bucle, el camino más corto puede pasar por la vuelta.
                    let length = end - start;
                    error -= (error / length).round() * length;
                    if error.abs() < rate * 0.12 {
                        d.position = start + (d.position + error * 0.12 - start).rem_euclid(length);
                        error = 0.0;
                    }
                }
                d.position += if error.abs() > rate * 0.12 { error } else { error * 0.12 };
            } else {
                d.position = target;
            }
            d.level = level.max(d.level * fall);
            moving |= playing || d.level > 0.003;
            if playing && let Some(heard) = &mut d.heard {
                *heard += dt;
                if *heard > HEARD {
                    d.heard = None;
                    if let Some(path) = d.path.clone() {
                        self.library.log_play(&path);
                    }
                }
            }
        }
        let drumming = self.drums.iter().any(|d| d.on);
        let previewing = self.previewing();
        moving |= self.watch_input(dt);
        moving |= drumming || previewing || self.looping();
        let busy = drumming || previewing || self.looping() || (0..DECKS).any(|d| self.playing(d) || self.decks[d].loading.is_some());
        self.library.busy.store(busy, Relaxed);
        if !busy {
            self.library.save_sometimes();
        }
        for (shown, level) in self.master_level.iter_mut().zip(&self.remote.shared.master_level) {
            *shown = level.get().max(*shown * fall);
        }
        moving
    }

    fn schedule_repaint(&self, ctx: &egui::Context, moving: bool) {
        let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
        if minimized {
            ctx.request_repaint_after(Duration::from_millis(500));
        } else if moving || Instant::now() < self.awake_until {
            ctx.request_repaint();
        } else if self.library.is_stale() || self.midi_waits() || self.shop.working() || self.sets_pending() {
            ctx.request_repaint_after(Duration::from_millis(400));
        } else if self.notice.is_some() || self.recorder.is_some() {
            ctx.request_repaint_after(Duration::from_secs(1));
        } else {
            // Parado del todo solo comprueba de vez en cuando que la tarjeta sigue ahí.
            ctx.request_repaint_after(Duration::from_secs(2));
        }
    }
}

fn waker(ctx: &egui::Context) -> impl Fn() + Send + 'static {
    let ctx = ctx.clone();
    move || ctx.request_repaint()
}

/// Separación entre las zonas de la pantalla.
const GAP: f32 = 3.0;

/// Dibuja dentro de un rectángulo exacto.
fn inside<R>(ui: &mut egui::Ui, rect: Rect, id: &str, f: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.scope_builder(UiBuilder::new().max_rect(rect).id_salt(id), f).inner
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.receive(&ctx);
        self.keyboard(&ctx);
        if let Some((deck, path)) = self.want_load.take() {
            self.load(deck, path);
        }
        let moving = self.animate(ctx.input(|i| i.stable_dt).min(0.1));

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::BACKGROUND);
        let area = full.shrink(4.0);
        let decks = self.visible_decks();
        let four = decks.len() > 2;

        let row = |top: f32, height: f32| {
            Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height))
        };
        let top = row(area.top(), 28.0);
        self.top_bar(ui, top);

        // Las ondas van dentro de cada plato o, si se prefiere, juntas una sobre
        // otra para comparar los golpes a la vista.
        let mut y = top.bottom() + 4.0;
        let together = self.settings.layout.waves_together;
        if together {
            let height = (area.height() * if four { 0.06 } else { 0.1 }).clamp(36.0, 96.0);
            let order: &[usize] = if four { &[2, 0, 1, 3] } else { &[0, 1] };
            for deck in order {
                // Un plato de remezcla no tiene una onda, sino cuatro, y van en sus columnas.
                if self.is_remix(*deck) || self.decks[*deck].live {
                    continue;
                }
                let rect = row(y, height);
                self.scrolling_wave(ui, rect, *deck, false);
                let at = rect.left_top() + vec2(8.0, 4.0);
                ui.painter().text(at, egui::Align2::LEFT_TOP, theme::LETTER[*deck], theme::font(15.0), theme::DECK[*deck]);
                y += height + 2.0;
            }
            y += 2.0;
        }

        // Platos a los lados y mesa en el centro.
        let free = area.bottom() - y;
        let layout = self.settings.layout;
        let height = self.decks_height(free);
        // Con cuatro unidades hay otra fila, y sale del sitio de la lista.
        let rows = if layout.show_fx && !layout.big_library { self.visible_units() / 2 } else { 0 };
        let fx_row = fx::HEIGHT + GAP;
        let main = row(y, height + rows.saturating_sub(1) as f32 * fx_row);
        let mut middle = GAP;
        if layout.mixer && !layout.big_library {
            let width = (area.width() * 0.17).clamp(214.0, 280.0).round();
            self.mixer(ui, Rect::from_center_size(main.center(), vec2(width, main.height())));
            middle = width + GAP * 2.0;
        }
        let side_width = (main.width() - middle) / 2.0;
        // Las unidades de efectos van a la altura del panel central.
        for unit in 0..rows * 2 {
            let x = if unit % 2 == 0 { main.left() } else { main.right() - side_width };
            let place = pos2(x, main.top() + (unit / 2) as f32 * fx_row);
            let mut rect = Rect::from_min_size(place, vec2(side_width, fx::HEIGHT));
            if unit % 2 == 0 {
                rect.min.x += looper::EDGE + 2.0;
            }
            match (self.settings.loop_panel && unit / 2 == rows - 1, unit % 2) {
                (false, _) => self.fx_unit(ui, rect, unit),
                (true, 0) => self.loop_controls(ui, rect),
                (true, _) => self.loop_wave(ui, rect),
            }
        }
        if rows > 0 {
            let height = rows as f32 * fx_row - GAP;
            self.panel_switch(ui, Rect::from_min_size(main.min, vec2(looper::EDGE, height)));
        }
        let top = rows as f32 * fx_row;
        let area_height = main.height() - top;
        let deck_height = if four { (area_height - GAP) / 2.0 } else { area_height };
        for deck in decks {
            let x = if deck % 2 == 0 { main.left() } else { main.right() - side_width };
            let y = main.top() + top + (deck / 2) as f32 * (deck_height + GAP);
            let rect = Rect::from_min_size(pos2(x, y), vec2(side_width, deck_height));
            if layout.big_library {
                self.small_deck(ui, rect, *deck);
            } else {
                self.deck(ui, rect, *deck);
            }
        }

        let browser = Rect::from_min_max(pos2(area.left(), main.bottom() + GAP), area.max);
        self.browser(ui, browser);
        let edge = Rect::from_x_y_ranges(area.x_range(), main.bottom() - 2.0..=browser.top() + 2.0);
        self.divider(ui, edge, y + main.height() - height, free);
        self.sound_window(&ctx);
        self.midi_window(&ctx);
        self.help_window(&ctx);
        self.grid_window(&ctx);
        self.smart_window(&ctx);
        self.notice(&ctx, area);
        self.schedule_repaint(&ctx, moving);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.keep_sets(true);
        self.sets.close();
    }
}

/// Para dibujar encima de algo ya colocado, sin mover lo que viene después.
fn floating(ui: &mut egui::Ui, rect: Rect) -> egui::Ui {
    ui.new_child(UiBuilder::new().max_rect(rect))
}

/// Textos que están en tablas y se traducen al mostrarlos.
#[cfg(test)]
pub fn table_texts() -> impl Iterator<Item = &'static str> {
    let tags = theme::TAGS.iter().map(|(name, _)| *name);
    tags.chain(keys::help_texts()).chain([deck::CUE_HELP])
}

/// Icono propio: una aguja de compás sobre un disco.
pub fn icon() -> egui::IconData {
    const SIZE: u32 = 128;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let (dx, dy) = (x as f32 - 63.5, y as f32 - 63.5);
            let r = dx.hypot(dy);
            // Ejes girados 35 grados: a lo largo y a lo ancho de la aguja.
            let (sin, cos) = 35f32.to_radians().sin_cos();
            let (along, across) = (dx * sin - dy * cos, dx * cos + dy * sin);
            let needle = across.abs() / 13.0 + along.abs() / 46.0 < 1.0;
            let color = if r < 5.0 {
                theme::BACKGROUND
            } else if needle && along > 0.0 {
                theme::ACCENT
            } else if needle {
                theme::TEXT
            } else if r < 55.0 {
                theme::RAISED
            } else {
                theme::DECK[0]
            };
            let alpha = ((62.0 - r).clamp(0.0, 1.0) * 255.0) as u8;
            rgba.extend([color.r(), color.g(), color.b(), alpha]);
        }
    }
    egui::IconData { rgba, width: SIZE, height: SIZE }
}
