//! Interfaz. Solo envía órdenes al motor y dibuja su estado; no toca el audio.

mod browser;
mod deck;
mod grid;
mod keys;
mod mixer;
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

use crate::{
    audio::{Audio, DeviceInfo},
    controls,
    engine::{Band, Command, DECKS, Output, Remote, Side},
    grid::Grid,
    library::{Event, Library, Loaded, is_audio},
    settings::Settings,
    track::{EXTENSIONS, Track},
};
use keys::Holder;
use wave::View;

/// Márgenes de tempo disponibles, en tanto por ciento.
const TEMPO_RANGES: [f64; 3] = [8.0, 16.0, 50.0];
const NUDGE: f64 = 0.03;
const NOTICE: Duration = Duration::from_secs(7);

struct Deck {
    track: Option<Arc<Track>>,
    grid: Option<Arc<Grid>>,
    /// Clave con la que se guardan los retoques de la pista.
    key: Option<String>,
    /// Nombre del archivo que se está cargando.
    loading: Option<String>,
    request: u64,
    /// Velocidad: 1 es la original.
    ratio: f64,
    keylock: bool,
    synced: bool,
    range: usize,
    trim: f32,
    eq: [f32; 3],
    kill: [bool; 3],
    volume: f32,
    side: Side,
    monitor: bool,
    /// Posición suavizada para dibujar: el motor avanza a saltos, por bloques.
    position: f64,
    cue_holder: Option<Holder>,
    nudge: f64,
    level: f32,
}

impl Deck {
    fn new(side: Side) -> Self {
        Self {
            track: None,
            grid: None,
            key: None,
            loading: None,
            request: 0,
            ratio: 1.0,
            keylock: true,
            synced: false,
            range: 0,
            trim: 0.5,
            eq: [0.5; 3],
            kill: [false; 3],
            volume: 1.0,
            side,
            monitor: false,
            position: 0.0,
            cue_holder: None,
            nudge: 0.0,
            level: 0.0,
        }
    }

    /// BPM que se está oyendo.
    fn bpm(&self) -> Option<f64> {
        let rate = self.track.as_ref()?.sample_rate;
        Some(self.grid.as_ref()?.bpm_at(self.position, rate) * self.ratio)
    }
}

enum Picked {
    Folder(PathBuf),
    File { deck: usize, path: PathBuf },
}

pub struct App {
    audio: Audio,
    remote: Remote,
    library: Library,
    settings: Settings,
    decks: [Deck; DECKS],
    crossfader: f32,
    master: f32,
    monitor_mix: f32,
    monitor_volume: f32,
    master_level: [f32; 2],
    /// Segundos visibles en las ondas ampliadas.
    zoom: f32,
    selected: Option<usize>,
    /// Desplazamiento y altura visible de la lista en el último dibujo.
    list_view: (f32, f32),
    /// Fila que hay que dejar a la vista.
    reveal: Option<usize>,
    /// Plato al que se dirigen los atajos de teclado.
    focus: usize,
    /// El que lo era antes del último clic.
    focus_before: usize,
    key_nudge: f64,
    want_load: Option<(usize, PathBuf)>,
    help_open: bool,
    grid_open: bool,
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
        let mut app = Self {
            audio,
            remote,
            library: Library::default(),
            decks: [Side::Left, Side::Right, Side::Left, Side::Right].map(Deck::new),
            crossfader: 0.5,
            master: 1.0,
            monitor_mix: 0.0,
            monitor_volume: 0.8,
            master_level: [0.0; 2],
            zoom: 8.0,
            selected: None,
            list_view: (0.0, 0.0),
            reveal: None,
            focus: 0,
            focus_before: 0,
            key_nudge: 0.0,
            want_load: None,
            help_open: false,
            grid_open: false,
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
        app.remote.send(Command::MonitorVolume(controls::fader(app.monitor_volume)));
        if let Some(folder) = app.settings.folder.clone().filter(|f| f.is_dir()) {
            app.library.open_folder(folder, waker(&cc.egui_ctx));
        }
        // Permite abrir canciones desde la línea de comandos: una por plato.
        let files: Vec<PathBuf> =
            std::env::args_os().skip(1).map(PathBuf::from).filter(|p| is_audio(p)).collect();
        if files.len() > 2 {
            app.settings.four_decks = true;
        }
        for (deck, path) in files.into_iter().take(DECKS).enumerate() {
            app.load(&cc.egui_ctx, deck, path);
        }
        app
    }

    fn visible_decks(&self) -> &'static [usize] {
        if self.settings.four_decks { &[0, 1, 2, 3] } else { &[0, 1] }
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
        let device = self.settings.device.clone();
        let mut result = self.audio.open(device.as_deref(), self.settings.buffer);
        if result.is_err() && device.is_some() {
            // La tarjeta guardada puede estar desenchufada: se prueba con la de Windows.
            result = self.audio.open(None, self.settings.buffer);
            if result.is_ok() {
                self.say("La tarjeta elegida no está disponible. Se usa la predeterminada.");
            }
        }
        if let Err(error) = result {
            self.say(format!("Sin sonido. {error}"));
        }
        let output = if self.settings.split_output { Output::Split } else { Output::Stereo };
        self.send(Command::Output(output));
    }

    fn load(&mut self, ctx: &egui::Context, deck: usize, path: PathBuf) {
        if self.playing(deck) {
            self.say(format!("Para el plato {} antes de cargar otra pista.", theme::LETTER[deck]));
            return;
        }
        let d = &mut self.decks[deck];
        d.request += 1;
        d.loading = Some(path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        self.library.load_track(deck, d.request, path, waker(ctx));
    }

    /// Carga en el primer plato libre: antes uno vacío que uno parado.
    fn load_anywhere(&mut self, ctx: &egui::Context, path: PathBuf) {
        let free = |app: &Self, d: usize| !app.playing(d) && app.decks[d].loading.is_none();
        let decks = self.visible_decks();
        let empty = decks.iter().find(|d| free(self, **d) && self.decks[**d].track.is_none());
        match empty.or_else(|| decks.iter().find(|d| free(self, **d))) {
            Some(deck) => self.load(ctx, *deck, path),
            None => self.say("Todos los platos están sonando. Para uno para cargar otra pista."),
        }
    }

    fn finish_load(&mut self, deck: usize, request: u64, result: Result<Loaded, String>) {
        if request != self.decks[deck].request {
            return;
        }
        let name = self.decks[deck].loading.take().unwrap_or_default();
        match result {
            Err(error) => self.say(format!("{name}: {error}.")),
            Ok(_) if self.playing(deck) => {
                self.say(format!("El plato {} ya está sonando: no se ha cargado {name}.", theme::LETTER[deck]));
            }
            Ok(Loaded { track, grid, key }) => {
                let d = &mut self.decks[deck];
                d.track = Some(track.clone());
                d.grid = grid.clone();
                d.key = key;
                d.position = 0.0;
                self.send(Command::Load { deck, track, grid });
            }
        }
    }

    /// Abre el selector de Windows en otro hilo para que la pantalla no se congele.
    fn pick(&mut self, ctx: &egui::Context, deck: Option<usize>) {
        if std::mem::replace(&mut self.picking, true) {
            return;
        }
        let (sender, wake) = (self.picked.0.clone(), waker(ctx));
        let folder = self.library.root.clone();
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new();
            if let Some(folder) = folder {
                dialog = dialog.set_directory(folder);
            }
            let picked = match deck {
                None => dialog
                    .set_title("Elige tu carpeta de música")
                    .pick_folder()
                    .map(Picked::Folder),
                Some(deck) => dialog
                    .set_title("Elige una pista")
                    .add_filter("Audio", EXTENSIONS)
                    .pick_file()
                    .map(|path| Picked::File { deck, path }),
            };
            // Una carpeta vacía significa que se ha cancelado.
            let _ = sender.send(picked.unwrap_or(Picked::Folder(PathBuf::new())));
            wake();
        });
    }

    fn open_folder(&mut self, ctx: &egui::Context, folder: PathBuf) {
        self.settings.folder = Some(folder.clone());
        self.settings.save();
        self.library.open_folder(folder, waker(ctx));
    }

    fn set_four_decks(&mut self, four: bool) {
        if !four && (self.playing(2) || self.playing(3)) {
            self.say("Para los platos C y D antes de pasar a dos platos.");
            return;
        }
        self.settings.four_decks = four;
        self.focus %= self.visible_decks().len();
        self.settings.save();
    }

    fn toggle_play(&mut self, deck: usize) {
        let state = &self.remote.shared.decks[deck];
        // Con CUE mantenido, PLAY deja la pista sonando en vez de pararla.
        let on = !state.playing.load(Relaxed) || state.previewing.load(Relaxed);
        self.send(Command::Play { deck, on });
    }

    fn press_cue(&mut self, deck: usize, holder: Holder) {
        if self.decks[deck].cue_holder.is_none() {
            self.decks[deck].cue_holder = Some(holder);
            self.send(Command::Cue { deck, down: true });
        }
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
            self.say("Esta pista no tiene rejilla de tiempos. Pulsa Rejilla para marcar el ritmo.");
        }
        self.decks[deck].synced ^= true;
        let on = self.decks[deck].synced;
        self.send(Command::Sync { deck, on });
    }

    fn toggle_keylock(&mut self, deck: usize) {
        self.decks[deck].keylock ^= true;
        let on = self.decks[deck].keylock;
        self.send(Command::Keylock { deck, on });
    }

    fn toggle_snap(&mut self) {
        self.settings.snap ^= true;
        self.settings.save();
        self.send(Command::Snap(self.settings.snap));
    }

    fn send_eq(&mut self, deck: usize, band: Band) {
        let d = &self.decks[deck];
        let gain = if d.kill[band as usize] { 0.0 } else { controls::eq(d.eq[band as usize]) };
        self.send(Command::Eq { deck, band, gain });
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
        View {
            position: self.decks[deck].position,
            cue: self.remote.shared.decks[deck].cue.get(),
            tempo: self.decks[deck].ratio,
        }
    }

    fn scrolling_wave(&mut self, ui: &mut egui::Ui, rect: Rect, deck: usize) {
        let view = self.view(deck);
        let track = self.decks[deck].track.clone();
        let grid = self.decks[deck].grid.clone();
        if let Some(frame) = wave::scrolling(ui, rect, deck, track.as_deref(), grid.as_deref(), &view, self.zoom) {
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
                Event::Folder { root, entries } => {
                    self.selected = None;
                    self.library.set_entries(root, entries);
                }
                Event::Grid { deck, request, grid } => {
                    if request == self.decks[deck].request && self.decks[deck].loading.is_none() {
                        self.decks[deck].grid = grid.clone();
                        self.send(Command::Grid { deck, grid });
                    }
                }
                Event::Track { deck, request, result } => self.finish_load(deck, request, result),
            }
        }
        while let Ok(picked) = self.picked.1.try_recv() {
            self.picking = false;
            match picked {
                Picked::Folder(path) if path.as_os_str().is_empty() => {}
                Picked::Folder(path) => self.open_folder(ctx, path),
                Picked::File { deck, path } => self.load(ctx, deck, path),
            }
        }
        // Lo que se suelta desde el Explorador de Windows llega sin posición fiable.
        for file in ctx.input(|i| i.raw.dropped_files.clone()) {
            let path = file.path().to_path_buf();
            if path.is_dir() {
                self.open_folder(ctx, path);
            } else if is_audio(&path) {
                self.load_anywhere(ctx, path);
            } else {
                self.say("Ese archivo no es de un formato de audio compatible.");
            }
        }
        if self.audio.take_failure() {
            self.open_audio();
            if self.audio.opened.is_some() {
                self.say("Se ha perdido la tarjeta de sonido. Sigue por la predeterminada.");
            }
        }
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
            let d = &mut self.decks[i];
            if synced && d.synced && master != Some(i) {
                d.ratio = tempo;
            }
            let Some(track) = &d.track else { continue };
            let rate = track.sample_rate as f64;
            if playing {
                d.position += rate * (d.ratio + d.nudge) * dt as f64;
                let error = target - d.position;
                d.position += if error.abs() > rate * 0.12 { error } else { error * 0.12 };
            } else {
                d.position = target;
            }
            d.level = level.max(d.level * fall);
            moving |= playing || d.level > 0.003;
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
        } else if self.notice.is_some() {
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
            self.load(&ctx, deck, path);
        }
        let moving = self.animate(ctx.input(|i| i.stable_dt).min(0.1));

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, theme::BACKGROUND);
        let area = full.shrink(8.0);
        let decks = self.visible_decks();
        let four = decks.len() > 2;

        let row = |top: f32, height: f32| {
            Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), height))
        };
        let top = row(area.top(), 46.0);
        self.top_bar(ui, top);

        // Las ondas van dentro de cada plato o, si se prefiere, juntas una sobre
        // otra para comparar los golpes a la vista.
        let mut y = top.bottom() + 6.0;
        let together = self.settings.waves_together;
        if together {
            let height = if four { 52.0 } else { 78.0 };
            let order: &[usize] = if four { &[2, 0, 1, 3] } else { &[0, 1] };
            for deck in order {
                self.scrolling_wave(ui, row(y, height), *deck);
                y += height + 2.0;
            }
            y += 6.0;
        }

        // Platos a los lados y mesa en el centro.
        let main = row(y, if four && !together { 456.0 } else { 344.0 });
        let mixer_width = if four { 392.0 } else { 232.0 };
        let mixer = Rect::from_center_size(main.center(), vec2(mixer_width, main.height()));
        self.mixer(ui, mixer);
        let side_width = (main.width() - mixer_width) / 2.0 - 8.0;
        let deck_height = if four { (main.height() - 8.0) / 2.0 } else { main.height() };
        for deck in decks {
            let x = if deck % 2 == 0 { main.left() } else { main.right() - side_width };
            let y = main.top() + (deck / 2) as f32 * (deck_height + 8.0);
            let rect = Rect::from_min_size(pos2(x, y), vec2(side_width, deck_height));
            self.deck(ui, rect, *deck);
        }

        let browser = Rect::from_min_max(pos2(area.left(), main.bottom() + 8.0), area.max);
        self.browser(ui, browser);
        self.sound_window(&ctx);
        self.help_window(&ctx);
        self.grid_window(&ctx);
        self.notice(&ctx, area);
        self.schedule_repaint(&ctx, moving);
    }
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
