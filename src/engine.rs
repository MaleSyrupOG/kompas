//! Motor de mezcla. `Engine::render` corre en el hilo de audio: no reserva
//! memoria, no espera a nadie y no toca el disco.
//!
//! Todo lo que lo controla (botones, teclado y, más adelante, MIDI) entra como
//! un [`Command`]. Lo que la interfaz necesita ver sale por [`Shared`].

use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering::Relaxed},
};

use rtrb::{Consumer, Producer, RingBuffer};

use crate::{
    clock::{self, Moment, Timeline},
    drums::{DrumControls, Player, STEPS},
    dsp::{Frame, Interpolator, Limiter, Maximizer, Smooth},
    eq::{BANDS, Eq, EqModel},
    filter::FilterModel,
    fx::{self, Beat, Channel, Kind, UNITS, Unit, UnitControls},
    grid::Grid,
    looper::{Looper, LooperState, Reel, Source, Spent},
    parts::{Lanes, PartControls, Parts},
    phones::{Line, Receiver},
    preview::{self, Sound},
    reader::{Mode, PLAIN, Reader, Region, SHORTEST, STRETCH_RANGE, Song, Start},
    remix::{self, CELLS, COLUMNS, ColumnControls, Play, Remix, Shot},
    sequence::{Sequence, SequenceState},
    stems::Stems,
    track::Track,
};

pub const DECKS: usize = 4;

/// Lado del crossfader al que obedece un canal.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Side {
    Left,
    /// Suena siempre, sin pasar por el crossfader.
    Thru,
    Right,
}

/// Cómo se reparten la mezcla y los auriculares entre las salidas.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Output {
    /// Mezcla en 1-2 y, si la tarjeta tiene más salidas, auriculares en 3-4.
    Stereo,
    /// Para mezclar en una mesa de verdad: el plato A sale por 1-2, el B por 3-4 y así. Su
    /// volumen y el crossfader no actúan. Necesita cuatro salidas; con menos es como `Stereo`.
    External,
    /// Con un cable en Y: mezcla en mono a la izquierda, auriculares a la derecha.
    Split,
}

pub use crate::eq::Band;

/// Órdenes para el motor. `deck` va de 0 a 3 (A, B, C, D).
pub enum Command {
    Load { deck: usize, track: Arc<Track>, grid: Option<Arc<Grid>> },
    /// Batería, bajo, voz y lo demás de la pista cargada, por separado.
    Stems { deck: usize, stems: Arc<Stems> },
    /// Mandos de una de las cuatro partes, todos a la vez.
    Part { deck: usize, part: usize, controls: PartControls },
    /// Convierte el plato en uno de remezcla, vacío. `grid` marca su tempo, en muestras de
    /// [`remix::RATE`].
    Remix { deck: usize, grid: Arc<Grid> },
    /// Lo convierte en un plato de entrada: suena lo que llega de [`Command::LiveInput`] mientras
    /// está en marcha.
    Live { deck: usize },
    /// De dónde llega el sonido de los platos de entrada.
    LiveInput(Option<Box<Receiver>>),
    /// Deja el plato vacío, listo para una pista.
    Eject { deck: usize },
    /// Cambia la secuencia de un plato de remezcla. Una nueva se graba desde el primer sonido.
    Sequence { deck: usize, sequence: Option<Box<Sequence>> },
    /// Pone en marcha la secuencia o la para.
    RunSequence { deck: usize, on: bool },
    /// Graba encima de la secuencia durante una vuelta, o deja de hacerlo.
    DubSequence { deck: usize, on: bool },
    /// Ha cambiado el sonido de una celda, y la secuencia lanzará el nuevo.
    Fill { deck: usize, column: usize, cell: usize, shot: Option<Shot> },
    /// Lanza un sonido en una columna. Si el plato está parado, arranca.
    Fire { deck: usize, column: usize, shot: Shot },
    /// Calla una columna en el próximo golpe.
    Hush { deck: usize, column: usize },
    /// Suelta una celda que solo suena mientras se pulsa.
    Let { deck: usize, column: usize, cell: usize },
    /// Cambia cómo suena una celda, si es la que suena.
    Retouch { deck: usize, column: usize, cell: usize, play: Play },
    /// Mandos de una columna, todos a la vez.
    Column { deck: usize, column: usize, controls: ColumnControls },
    /// Los sonidos de este plato empiezan en múltiplos de tantos golpes, o al momento.
    Quantum { deck: usize, beats: Option<f64> },
    /// Sustituye la rejilla de la pista cargada, o el tempo de un plato de remezcla.
    Grid { deck: usize, grid: Option<Arc<Grid>> },
    Play { deck: usize, on: bool },
    /// Pulsar (`true`) y soltar (`false`) el botón CUE.
    Cue { deck: usize, down: bool },
    /// Pulsar vuelve al punto CUE y espera; al soltar, suena desde ahí.
    CuePlay { deck: usize, down: bool },
    /// Posición en muestras de la pista.
    Seek { deck: usize, frame: f64 },
    /// Velocidad: 1.0 es la original. En un plato que sigue a otro, lo suelta.
    Tempo { deck: usize, ratio: f64 },
    /// Mantiene el tono al cambiar la velocidad.
    Keylock { deck: usize, on: bool },
    /// Sube o baja el tono, en semitonos. Solo si se conserva el tono.
    Key { deck: usize, semitones: f64 },
    /// Sigue el tempo y los golpes del plato maestro.
    Sync { deck: usize, on: bool },
    Master { deck: usize },
    /// Cuando el maestro calla, pasa a otro plato que esté sonando.
    AutoMaster(bool),
    /// El tempo lo marca un reloj propio en vez de un plato.
    Clock(bool),
    /// Lo marca un reloj que copia al de otro aparato, el que llega a [`Shared::outside`].
    ClockGuide,
    /// Tempo del reloj, en golpes por minuto.
    ClockTempo(f64),
    /// Avanza o retrocede ese número de golpes. Con un bucle activo, lo mueve entero.
    Jump { deck: usize, beats: f64 },
    /// `Some`: repite ese número de golpes desde aquí o, si ya hay un bucle, le
    /// cambia la longitud. `None`: sale del bucle.
    Loop { deck: usize, beats: Option<f64> },
    /// Marca aquí el principio de un bucle.
    LoopIn { deck: usize },
    /// Cierra aquí el bucle y empieza a repetirlo.
    LoopOut { deck: usize },
    /// Pulsar un punto guardado; `end` si es un bucle. Parado, suena hasta [`Command::Release`].
    Trigger { deck: usize, frame: f64, end: Option<f64> },
    /// Soltar el punto guardado.
    Release { deck: usize },
    /// Suena hacia atrás. Al quitarlo, la pista sigue por donde iría.
    Reverse { deck: usize, on: bool },
    /// Al terminar un bucle o soltar un punto, la pista sigue por donde iría sin ellos.
    Flux { deck: usize, on: bool },
    /// Los puntos CUE y los bucles se fijan en el golpe más cercano.
    Snap(bool),
    /// Los saltos no pierden el compás.
    Quantize(bool),
    /// Empujón momentáneo que se suma a la velocidad.
    Nudge { deck: usize, amount: f64 },
    Gain { deck: usize, gain: f32 },
    Eq { deck: usize, band: Band, gain: f32 },
    /// Modelo de ecualizador de todos los canales. Cada uno tiene su recorrido: hay que
    /// mandar otra vez las ganancias.
    EqModel(EqModel),
    /// Modelo de todos los filtros de un mando.
    FilterModel(FilterModel),
    /// De -1 (solo graves) a 1 (solo agudos). En 0 no filtra.
    Filter { deck: usize, amount: f32 },
    FilterOn { deck: usize, on: bool },
    /// Efecto que acompaña al filtro del canal; `None` deja el filtro solo.
    ChannelFx { deck: usize, kind: Option<Kind> },
    /// Pasa o no el plato por una unidad de efectos.
    FxAssign { deck: usize, unit: usize, on: bool },
    /// Mandos de una unidad de efectos, todos a la vez.
    Fx { unit: usize, controls: UnitControls },
    /// Mandos de la caja de ritmos de una unidad. Suena si algún plato pasa por ella.
    Drums { unit: usize, controls: DrumControls },
    Volume { deck: usize, gain: f32 },
    Assign { deck: usize, side: Side },
    Monitor { deck: usize, on: bool },
    /// 0 = todo a la izquierda, 1 = todo a la derecha.
    Crossfader(f32),
    MasterVolume(f32),
    /// Sube la mezcla antes del limitador: 1 la deja como está.
    Boost(f32),
    /// Empieza a grabar la mezcla en esa cinta, o deja de grabar.
    Record(Option<Tape>),
    /// REC de la grabadora de bucles. El carrete solo hace falta si está vacía.
    LoopRecord { reel: Option<Reel>, beats: u32 },
    LoopPlay(bool),
    /// Quita la última capa, o la vuelve a poner.
    LoopUndo,
    LoopDelete,
    LoopSource(Source),
    /// 0 = solo la mezcla, 1 = solo el bucle.
    LoopMix(f32),
    /// Copia el bucle, tantas muestras como dice [`LooperState::frames`].
    LoopCopy(Producer<Frame>),
    /// 0 = solo canales con auriculares activados, 1 = solo la mezcla.
    MonitorMix(f32),
    MonitorVolume(f32),
    Output(Output),
    /// Lleva los auriculares a otro dispositivo, o los devuelve a esta tarjeta.
    Phones(Option<Line>),
    /// Escucha una canción en los auriculares sin cargarla en ningún plato, o deja de hacerlo.
    Preview(Option<Arc<Sound>>),
    PreviewPlay(bool),
    /// Posición en muestras de la canción que se escucha.
    PreviewSeek(f64),
}

/// Número decimal compartido entre hilos sin bloqueos.
#[derive(Default)]
pub struct AtomicF32(AtomicU32);
impl AtomicF32 {
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f32) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Default)]
pub struct AtomicF64(AtomicU64);
impl AtomicF64 {
    pub fn get(&self) -> f64 {
        f64::from_bits(self.0.load(Relaxed))
    }
    pub fn set(&self, v: f64) {
        self.0.store(v.to_bits(), Relaxed);
    }
}

#[derive(Default)]
pub struct DeckState {
    pub position: AtomicF64,
    pub cue: AtomicF64,
    pub playing: AtomicBool,
    /// Suena solo mientras se mantiene CUE pulsado.
    pub previewing: AtomicBool,
    /// Velocidad del plato, sin contar empujones ni correcciones.
    pub tempo: AtomicF64,
    pub synced: AtomicBool,
    /// Distancia al golpe del maestro, de -0,5 a 0,5 golpes. Positiva si va atrasado.
    pub phase: AtomicF32,
    pub reverse: AtomicBool,
    pub flux: AtomicBool,
    /// Principio y final del bucle activo. Iguales si no hay ninguno.
    pub region: [AtomicF64; 2],
    /// Principio de un bucle sin cerrar; negativo si no hay.
    pub loop_in: AtomicF64,
    /// Por dónde iría la pista sin el bucle o la inversa; negativo si no se sigue.
    pub ghost: AtomicF64,
    /// Pico del canal en el último bloque, antes del volumen.
    pub level: AtomicF32,
    /// Columnas de un plato de remezcla.
    pub columns: [ColumnState; COLUMNS],
    pub sequence: SequenceState,
}

pub struct ColumnState {
    /// Celda que suena y la que espera su golpe; [`CELLS`] si no hay.
    pub cell: AtomicUsize,
    pub next: AtomicUsize,
    /// Va a callar en el próximo golpe.
    pub stopping: AtomicBool,
    /// Muestra por la que va el sonido.
    pub position: AtomicF64,
}

impl Default for ColumnState {
    fn default() -> Self {
        let none = || AtomicUsize::new(CELLS);
        Self { cell: none(), next: none(), stopping: AtomicBool::new(false), position: AtomicF64::default() }
    }
}

#[derive(Default)]
pub struct Shared {
    pub decks: [DeckState; DECKS],
    /// Plato que marca el tempo; `DECKS` si no hay ninguno.
    pub master: AtomicUsize,
    /// Tempo del reloj propio; 0 si no marca el ritmo.
    pub clock: AtomicF64,
    /// Ese reloj sigue al de otro aparato.
    pub guided: AtomicBool,
    /// Paso por el que va cada caja de ritmos; `STEPS` si está parada.
    pub steps: [AtomicUsize; UNITS],
    /// Escucha previa: por qué muestra va y si está en marcha.
    pub preview: (AtomicF64, AtomicBool),
    /// Pico de lo que llega por la entrada, esté o no abierta en algún plato.
    pub live_level: AtomicF32,
    pub looper: LooperState,
    /// Tempo al que van las baterías y la grabadora de bucles, haya o no un plato sonando.
    pub pace: AtomicF32,
    /// Por qué golpe va la mezcla y a qué hora se oye: lo que sigue el reloj MIDI.
    pub song: Timeline,
    /// Lo mismo del aparato al que se sigue, si llega su reloj.
    pub outside: Timeline,
    pub master_level: [AtomicF32; 2],
    /// Ganancia del limitador: por debajo de 1 está actuando.
    pub limiter: AtomicF32,
    /// Parte del tiempo disponible que gasta el motor (0 a 1).
    pub load: AtomicF32,
}

/// Por donde salen las muestras de la mezcla que se graban.
pub struct Tape {
    pub frames: Producer<Frame>,
    /// Muestras que no han cabido porque el disco no daba abasto.
    pub lost: Arc<AtomicU64>,
}

/// Lo que el motor devuelve para que se libere fuera del hilo de audio.
enum Retired {
    Tape(#[allow(dead_code)] Tape),
    Track(#[allow(dead_code)] Arc<Track>),
    Grid(#[allow(dead_code)] Arc<Grid>),
    Phones(#[allow(dead_code)] Line),
    Sound(#[allow(dead_code)] Arc<Sound>),
    Stems(#[allow(dead_code)] Arc<Stems>),
    Loop(#[allow(dead_code)] Spent),
    Live(#[allow(dead_code)] Box<Receiver>),
    Sequence(#[allow(dead_code)] Box<Sequence>),
}

/// Lado de la interfaz: envía órdenes y lee el estado.
pub struct Remote {
    commands: Producer<Command>,
    waiting: std::collections::VecDeque<Command>,
    retired: Consumer<Retired>,
    pub shared: Arc<Shared>,
}

impl Remote {
    pub fn send(&mut self, command: Command) {
        self.waiting.push_back(command);
        self.pump();
    }

    /// Entrega lo pendiente y libera las pistas que el motor ya no usa.
    pub fn pump(&mut self) {
        while !self.waiting.is_empty() && !self.commands.is_full() {
            if let Some(command) = self.waiting.pop_front() {
                let _ = self.commands.push(command);
            }
        }
        while self.retired.pop().is_ok() {}
    }
}

/// El motor avanza de tramo en tramo; las velocidades se revisan al empezar cada uno.
pub const SLICE: usize = 128;
const FADE_OUT: usize = 256;
const FADE_IN: usize = 64;
/// Fundido al pasar de conservar el tono a no hacerlo, o al revés.
const FADE_MODE: usize = 512;

/// Convierte a la distancia más corta: de -0,5 a 0,5.
fn wrap(beats: f64) -> f64 {
    beats - beats.round()
}

struct Deck {
    track: Option<Arc<Track>>,
    /// Es un plato de remezcla: en vez de leer una pista, lanza sonidos. Su posición
    /// cuenta el tiempo.
    remixing: bool,
    remix: Remix,
    /// Es un plato de entrada, y cuánto está abierta.
    live: bool,
    open: Smooth,
    stems: Option<Arc<Stems>>,
    parts: Parts,
    grid: Option<Arc<Grid>>,
    reader: Reader,
    /// Lo que queda por oír de lo que sonaba antes de parar o saltar, apagándose.
    /// Evita chasquidos.
    fading: [Lanes; FADE_MODE],
    fading_left: usize,
    /// Muestras que faltan para sonar a pleno volumen, y las que había al empezar.
    fade_in: (usize, usize),
    cue: f64,
    playing: bool,
    previewing: bool,
    /// Adónde vuelve al soltar el botón que lo hace sonar.
    home: f64,
    region: Option<Region>,
    loop_in: Option<f64>,
    reverse: bool,
    flux: bool,
    /// Se mantiene pulsado un punto guardado mientras suena.
    held: bool,
    /// Por dónde iría la pista sin bucles, puntos ni inversa. Solo con flux.
    ghost: Option<f64>,
    /// Cuenta de golpes que no se detiene en los bucles ni en la inversa.
    clock: f64,
    tempo: f64,
    nudge: f64,
    keylock: bool,
    key: f64,
    synced: bool,
    /// Desfase con el maestro que se ha dejado a propósito con los empujones.
    offset: f64,
    phase: f64,
    /// Velocidad real de este tramo: tempo, empujón y corrección.
    speed: f64,
    /// Muestras de pista por cada muestra de la tarjeta, a velocidad normal.
    ratio: f64,
    eq: Eq,
    bands: [Smooth; BANDS],
    channel: Channel,
    units: [Unit; UNITS],
    /// Cuánto le afecta el DUCK de cada unidad.
    ducked: [Smooth; UNITS],
    /// Golpes para los efectos: siguen contando con el plato parado y no saltan.
    pulse: f64,
    gain: Smooth,
    volume: Smooth,
    fader: Smooth,
    monitor: Smooth,
    side: Side,
    /// Muestras seguidas en silencio: pasado un momento, el plato no gasta nada.
    silent: u32,
    buffer: [Frame; SLICE],
    /// Lo que cada parte manda a los efectos, si no es lo mismo que suena.
    sent: [Frame; SLICE],
    /// Lo que va a los auriculares aunque el canal no los tenga encendidos.
    cued: [Frame; SLICE],
    /// Ecualizador de lo que va a los efectos.
    sent_eq: Eq,
}

/// Muestras de la entrada que caben en un bloque.
const LIVE: usize = 8192;
/// Lo que tarda de sobra en apagarse el ecualizador.
const SETTLE: u32 = 1 << 15;

impl Deck {
    fn new(rate: f32, side: Side) -> Self {
        Self {
            track: None,
            remixing: false,
            remix: Remix::new(rate),
            live: false,
            open: Smooth::new(0.0, rate),
            stems: None,
            parts: Parts::new(rate),
            grid: None,
            reader: Reader::new(rate, true),
            fading: [Lanes::default(); FADE_MODE],
            fading_left: 0,
            fade_in: (0, FADE_IN),
            cue: 0.0,
            playing: false,
            previewing: false,
            home: 0.0,
            region: None,
            loop_in: None,
            reverse: false,
            flux: false,
            held: false,
            ghost: None,
            clock: 0.0,
            tempo: 1.0,
            nudge: 0.0,
            keylock: true,
            key: 0.0,
            synced: false,
            offset: 0.0,
            phase: 0.0,
            speed: 1.0,
            ratio: 1.0,
            eq: Eq::new(EqModel::default(), rate as f64),
            bands: [Smooth::new(1.0, rate); BANDS],
            channel: Channel::new(rate),
            units: std::array::from_fn(|_| Unit::new(rate)),
            ducked: [Smooth::new(0.0, rate); UNITS],
            pulse: 0.0,
            gain: Smooth::new(1.0, rate),
            volume: Smooth::new(1.0, rate),
            fader: Smooth::new(1.0, rate),
            monitor: Smooth::new(0.0, rate),
            side,
            silent: SETTLE,
            buffer: [[0.0; 2]; SLICE],
            sent: [[0.0; 2]; SLICE],
            cued: [[0.0; 2]; SLICE],
            sent_eq: Eq::new(EqModel::default(), rate as f64),
        }
    }

    fn position(&self) -> f64 {
        self.reader.position
    }

    fn set_position(&mut self, frame: f64) {
        self.reader.position = frame;
    }

    fn length(&self) -> f64 {
        if self.remixing { f64::INFINITY } else { self.track.as_ref().map_or(0.0, |t| t.samples.len() as f64) }
    }

    /// Frecuencia de las muestras en las que se mide la posición. `None` si está vacío.
    fn units(&self) -> Option<f64> {
        if self.remixing { Some(remix::RATE as f64) } else { self.track.as_ref().map(|t| t.sample_rate as f64) }
    }

    /// Golpes que avanza por muestra de la tarjeta.
    fn step(&self) -> f64 {
        self.speed * self.ratio / self.beat_length(self.position())
    }

    /// Conserva el tono y separa las partes solo si hace falta. El margen evita que
    /// cambie sin parar.
    fn wanted_mode(&self) -> Mode {
        let margin = if self.reader.mode.stretched { PLAIN } else { PLAIN * 2.0 };
        let altered = self.key != 0.0 || (self.speed - 1.0).abs() > margin;
        Mode {
            stretched: self.keylock && altered && STRETCH_RANGE.contains(&self.speed),
            split: self.stems.is_some() && self.parts.needed(self.reader.mode.split),
        }
    }

    fn direction(&self) -> f64 {
        if self.reverse { -1.0 } else { 1.0 }
    }

    /// Duración de un golpe. Sin rejilla se cuenta a 120 BPM.
    fn beat_length(&self, frame: f64) -> f64 {
        let rate = self.units().unwrap_or(44_100.0);
        self.grid.as_ref().map_or(rate / 2.0, |g| g.beat_length(frame))
    }

    /// Punto que está `beats` golpes después de `frame`.
    fn after(&self, frame: f64, beats: f64) -> f64 {
        match &self.grid {
            Some(grid) => grid.frame_at(grid.beat_at(frame) + beats),
            None => frame + beats * self.beat_length(frame),
        }
    }

    /// La pista no avanza en línea recta: hay que contar los golpes aparte.
    fn detoured(&self) -> bool {
        self.region.is_some() || self.reverse || (self.held && self.ghost.is_some())
    }

    /// Golpe en el que está, como si nunca se hubiera desviado.
    fn beat(&self) -> Option<f64> {
        let grid = self.grid.as_ref()?;
        Some(if self.playing && self.detoured() { self.clock } else { grid.beat_at(self.position()) })
    }

    /// El punto más cercano a `frame` que cae a tiempo con lo que está sonando.
    fn in_time(&self, frame: f64) -> f64 {
        let (Some(grid), Some(beat)) = (self.grid.as_ref().filter(|_| self.playing && !self.previewing), self.beat())
        else {
            return frame;
        };
        let length = grid.beat_length(frame);
        let target = frame + wrap(beat - grid.beat_at(frame)) * length;
        if target < 0.0 { target + length } else { target }
    }

    /// Corta lo que se estuviera apagando.
    fn quiet(&mut self) {
        self.fading.fill(Lanes::default());
        self.fading_left = 0;
    }

    /// Sube el volumen poco a poco tras empezar a sonar.
    fn ease_in(&mut self, out: &mut [Lanes]) {
        let (left, total) = &mut self.fade_in;
        for slot in out.iter_mut().take(*left) {
            let g = 1.0 - *left as f32 / *total as f32;
            *slot = slot.map(|frame| frame.map(|v| v * g));
            *left -= 1;
        }
    }

    /// Guarda las próximas `length` muestras de lo que suena, cada vez más bajas, y
    /// deja el lector libre.
    fn let_go(&mut self, interp: &Interpolator, length: usize) {
        let (track, stems) = (self.track.clone(), self.stems.clone());
        let Some(track) = track.filter(|_| self.playing) else { return };
        let song = Song { track: &track, stems: stems.as_deref() };
        let mut old = [Lanes::default(); FADE_MODE];
        for part in old[..length].chunks_mut(SLICE) {
            self.reader.render(&song, interp, self.speed, self.ratio, part);
            self.ease_in(part);
        }
        for (i, (slot, old)) in self.fading.iter_mut().zip(&old[..length]).enumerate() {
            let g = 1.0 - i as f32 / length as f32;
            for (slot, old) in slot.iter_mut().zip(old) {
                *slot = [slot[0] + old[0] * g, slot[1] + old[1] * g];
            }
        }
        self.fading_left = self.fading_left.max(length);
    }

    /// Empieza a leer desde `frame` y deja que lo que sonaba se apague.
    fn switch(&mut self, interp: &Interpolator, frame: f64, fade_in: usize, fade_out: usize) {
        if self.remixing {
            let beats = (frame - self.position()) / self.beat_length(frame);
            self.remix.shift(interp, beats, self.step(), true);
            return self.set_position(frame);
        }
        self.let_go(interp, fade_out);
        let Some(track) = &self.track else { return };
        let start = Start {
            position: frame,
            direction: self.direction(),
            region: self.region,
            speed: self.speed,
            ratio: self.ratio,
            mode: self.wanted_mode(),
            semitones: self.key,
        };
        let song = Song { track, stems: self.stems.as_deref().filter(|_| start.mode.split) };
        self.reader.begin(&song, interp, start);
        self.fade_in = (fade_in, fade_in);
    }

    fn start(&mut self, interp: &Interpolator) {
        if !self.playing && self.units().is_some() {
            self.clock = self.beat().unwrap_or(0.0);
            self.pulse = self.clock;
            if self.remixing {
                self.remix.resume(interp, self.step());
            } else {
                self.switch(interp, self.position(), FADE_IN, FADE_OUT);
            }
            self.playing = true;
        }
    }

    fn stop(&mut self, interp: &Interpolator) {
        let position = self.position();
        if self.remixing && self.playing {
            self.remix.pause(interp);
        }
        self.let_go(interp, FADE_OUT);
        self.set_position(position);
        self.playing = false;
        self.previewing = false;
        self.held = false;
        self.ghost = None;
    }

    /// Lleva la pista a `frame` y le pone o le quita el bucle.
    fn place(&mut self, interp: &Interpolator, frame: f64, region: Option<Region>) {
        let frame = frame.clamp(0.0, self.length());
        self.region = region;
        if self.playing {
            self.switch(interp, frame, FADE_IN, FADE_OUT);
        } else {
            if self.remixing {
                let beats = (frame - self.position()) / self.beat_length(frame);
                self.remix.shift(interp, beats, self.step(), false);
            }
            self.set_position(frame);
        }
    }

    /// Salta a un punto. Si cae fuera del bucle activo, lo abandona.
    fn jump(&mut self, interp: &Interpolator, frame: f64) {
        let outside = |r: &Region| if self.reverse { frame < r.start } else { frame >= r.end };
        let region = self.region.filter(|r| !outside(r));
        self.place(interp, frame, region);
    }

    /// Cambia el bucle sin moverse de donde está, o lo justo para quedar dentro.
    fn set_region(&mut self, interp: &Interpolator, region: Option<Region>) {
        let here = self.position();
        let target = region.map_or(here, |r| r.wrap(here, self.direction()));
        if target != here || (self.playing && self.reader.committed(region)) {
            self.place(interp, target, region);
        } else {
            self.region = region;
            self.reader.region = region;
        }
    }

    /// Vuelve a contar los golpes desde donde está ahora.
    fn recount(&mut self) {
        if let Some(grid) = &self.grid {
            self.clock = grid.beat_at(self.position());
        }
    }

    /// Se llama justo antes de desviarse de la línea recta. Con `back`, recuerda por
    /// dónde iría la pista para volver allí.
    fn depart(&mut self, back: bool) {
        self.clock = self.beat().unwrap_or(0.0);
        if back && self.playing && !self.previewing && self.ghost.is_none() {
            self.ghost = Some(self.position());
        }
    }

    /// Tras un desvío, vuelve a la línea recta: al punto que tocaría con flux o,
    /// si `keep`, al más cercano que no pierda el golpe. `beat` es la cuenta que
    /// llevaba. Devuelve si ha tenido que saltar.
    fn rejoin(&mut self, interp: &Interpolator, beat: Option<f64>, keep: bool) -> bool {
        if self.detoured() || !self.playing {
            return false;
        }
        if let Some(ghost) = self.ghost.take() {
            self.place(interp, ghost, None);
            return true;
        }
        let (Some(grid), Some(beat), true) = (&self.grid, beat, keep) else { return false };
        let here = self.position();
        let error = wrap(beat - grid.beat_at(here));
        if error.abs() < 0.01 {
            return false;
        }
        let length = grid.beat_length(here);
        let target = here + error * length;
        self.place(interp, if target < 0.0 { target + length } else { target }, None);
        true
    }

    fn set_loop(&mut self, interp: &Interpolator, beats: f64, snap: bool) {
        if self.track.is_none() {
            return;
        }
        let here = self.position();
        let start = match (&self.region, &self.grid) {
            (Some(region), _) => region.start,
            // Los bucles largos empiezan en el golpe más cercano; los que duran menos
            // de un golpe, en la fracción que está sonando.
            (None, Some(grid)) if snap && beats >= 1.0 => grid.nearest_beat(here),
            (None, Some(grid)) if snap => grid.frame_at((grid.beat_at(here) / beats + 1e-6).floor() * beats),
            _ => here,
        }
        .max(0.0);
        self.close_loop(interp, start, self.after(start, beats));
    }

    fn close_loop(&mut self, interp: &Interpolator, start: f64, end: f64) {
        let end = end.min(self.length());
        if end - start >= SHORTEST {
            self.depart(self.flux);
            self.loop_in = None;
            self.set_region(interp, Some(Region { start, end }));
        }
    }

    /// Avanza `beats` golpes. Un bucle activo se mueve con la posición.
    fn skip(&mut self, interp: &Interpolator, beats: f64) {
        let here = self.position();
        match self.region {
            Some(region) => {
                let start = self.after(region.start, beats);
                let end = self.after(region.end, beats);
                if start >= 0.0 && end <= self.length() {
                    self.place(interp, self.after(here, beats), Some(Region { start, end }));
                }
            }
            None => {
                let mut target = self.after(here, beats);
                if target < 0.0 && self.playing {
                    // No hay sitio para el salto entero: vuelve al primer golpe que encaje.
                    target += (-target / self.beat_length(0.0)).ceil() * self.beat_length(0.0);
                }
                self.place(interp, target, None);
            }
        }
    }

    /// Hace sonar un punto guardado.
    fn trigger(&mut self, interp: &Interpolator, frame: f64, end: Option<f64>, keep: bool) {
        if self.track.is_none() {
            return;
        }
        let start = frame.clamp(0.0, self.length());
        let region = end.map(|end| Region { start, end: end.min(self.length()) });
        let region = region.filter(|r| r.length() >= SHORTEST);
        if self.playing && !self.previewing {
            let target = if keep { self.in_time(start) } else { start };
            self.depart(self.flux);
            self.held = true;
            self.place(interp, region.map_or(target, |r| r.wrap(target, self.direction())), region);
            if !keep {
                self.recount();
            }
        } else {
            self.stop(interp);
            self.reverse = false;
            self.place(interp, start, region);
            self.start(interp);
            (self.previewing, self.home) = (true, start);
        }
    }

    /// Suelta el punto guardado o el botón CUE.
    fn release(&mut self, interp: &Interpolator) {
        if self.previewing {
            self.stop(interp);
            self.set_position(self.home);
        } else if std::mem::take(&mut self.held) && self.ghost.is_some() {
            self.region = None;
            self.rejoin(interp, None, false);
        }
    }

    fn cue(&mut self, interp: &Interpolator, down: bool, snap: bool) {
        if self.track.is_none() {
            return;
        }
        if !down {
            // Si mientras tanto se pulsó PLAY, `previewing` ya es falso y sigue sonando.
            if self.previewing {
                self.release(interp);
            }
        } else if self.playing {
            self.stop(interp);
            self.region = None;
            self.set_position(self.cue);
        } else if (self.position() - self.cue).abs() < 1.0 {
            self.start(interp);
            (self.previewing, self.home) = (true, self.cue);
        } else {
            let here = self.position();
            self.cue = self.snapped(here, snap).clamp(0.0, self.length());
            self.set_position(self.cue);
        }
    }

    fn snapped(&self, frame: f64, snap: bool) -> f64 {
        self.grid.as_ref().filter(|_| snap).map_or(frame, |g| g.nearest_beat(frame))
    }

    /// Golpes del tramo que se acaba de leer, para los efectos.
    fn fx_beat(&mut self, count: usize, rate: f64) -> Beat {
        let step = match &self.grid {
            Some(grid) => self.speed * self.ratio / grid.beat_length(self.position()),
            None => 2.0 / rate,
        };
        let length = step * count as f64;
        if self.playing && let Some(beat) = self.beat() {
            self.pulse += wrap(beat - length - self.pulse);
        }
        let at = self.pulse;
        self.pulse += length;
        Beat { at, step }
    }

    /// Siguiente tramo de un plato de remezcla.
    fn render_remix(&mut self, interp: &Interpolator, count: usize) -> bool {
        let beat = Beat { at: self.beat().unwrap_or(0.0), step: self.step() };
        let buses = [&mut self.buffer, &mut self.sent, &mut self.cued].map(|bus| &mut bus[..count]);
        let heard = self.remix.render(interp, beat, self.playing, buses);
        if self.playing {
            self.reader.position += self.speed * self.ratio * count as f64;
            self.clock += beat.step * count as f64;
        }
        self.silent = if heard { 0 } else { self.silent.saturating_add(count as u32) };
        self.silent < SETTLE
    }

    /// Siguiente tramo de un plato de entrada.
    fn render_live(&mut self, live: &[Frame]) -> bool {
        self.open.target = if self.playing { 1.0 } else { 0.0 };
        if self.open.is_off() {
            self.buffer.fill([0.0; 2]);
            self.silent = self.silent.saturating_add(live.len() as u32);
            return self.silent < SETTLE;
        }
        for (out, x) in self.buffer.iter_mut().zip(live) {
            let gain = self.open.next();
            *out = x.map(|v| v * gain);
        }
        self.silent = 0;
        true
    }

    /// A los efectos no les llega lo mismo que suena.
    fn apart(&self) -> bool {
        if self.remixing { self.remix.apart() } else { self.parts.apart() }
    }

    /// Llena `buffer` con el siguiente tramo, sin ecualizar. Devuelve si hay algo que oír.
    fn render(&mut self, interp: &Interpolator, live: &[Frame]) -> bool {
        let count = live.len();
        if self.live {
            return self.render_live(live);
        }
        if self.remixing {
            return self.render_remix(interp, count);
        }
        let (Some(track), stems) = (self.track.clone(), self.stems.clone()) else { return false };
        let mut lanes = [Lanes::default(); SLICE];
        let lanes = &mut lanes[..count];
        if self.playing {
            if self.wanted_mode() != self.reader.mode && self.fading_left == 0 {
                self.switch(interp, self.position(), FADE_MODE, FADE_MODE);
            }
            let step = self.speed * self.ratio * count as f64;
            if let Some(grid) = &self.grid {
                self.clock += step / grid.beat_length(self.reader.position);
            }
            if let Some(ghost) = &mut self.ghost {
                *ghost += step;
            }
            let song = Song { track: &track, stems: stems.as_deref() };
            self.reader.render(&song, interp, self.speed, self.ratio, lanes);
            self.ease_in(lanes);
            // Con flux, la pista sigue por detrás aunque el desvío llegue a un extremo.
            let end = track.samples.len() as f64;
            let position = self.reader.position;
            let over = if self.reverse { position <= 0.0 } else { position >= end };
            if over && self.ghost.is_none_or(|g| g >= end) {
                self.reader.position = position.clamp(0.0, end);
                self.playing = false;
                self.previewing = false;
                self.held = false;
            }
        }
        // Con las partes sueltas, sus mandos solo importan mientras suenan.
        let split = self.reader.mode.split || self.fading_left > 0;
        if self.fading_left > 0 {
            for (slot, old) in lanes.iter_mut().zip(&self.fading) {
                for (slot, old) in slot.iter_mut().zip(old) {
                    *slot = [slot[0] + old[0], slot[1] + old[1]];
                }
            }
            self.fading.copy_within(count.., 0);
            self.fading[FADE_MODE - count..].fill(Lanes::default());
            self.fading_left = self.fading_left.saturating_sub(count);
            self.silent = 0;
        } else if self.playing {
            self.silent = 0;
        } else {
            self.silent = self.silent.saturating_add(count as u32);
        }
        let sounding = split && self.silent == 0 && self.stems.is_some();
        self.parts.mix(lanes, &mut self.buffer[..count], &mut self.sent[..count], sounding);
        self.silent < SETTLE
    }
}

pub struct Engine {
    /// Fuera de la pila: ocupan mucho, y en Windows es pequeña.
    decks: Box<[Deck; DECKS]>,
    interp: Interpolator,
    rate: f64,
    crossfader: f32,
    master: Smooth,
    monitor_mix: Smooth,
    monitor_volume: Smooth,
    limiter: Maximizer,
    tape: Option<Tape>,
    looper: Looper,
    /// Entrada en directo, y lo que ha llegado para este bloque.
    input: Option<Box<Receiver>>,
    live: Box<[Frame]>,
    monitor_limiter: Limiter,
    /// Uno por plato, para la mesa externa.
    outer: [Limiter; DECKS],
    eq_model: EqModel,
    units: [UnitControls; UNITS],
    drums: [Player; UNITS],
    /// Golpe por el que van las cajas de ritmos, y golpes por segundo. Si no suena
    /// nada, siguen al último tempo.
    drum_beat: f64,
    drum_pace: f64,
    output: Output,
    phones: Option<Line>,
    preview: preview::Player,
    /// La escucha previa suena por los altavoces: no hay auriculares, y nadie está mezclando.
    aloud: Smooth,
    tempo_master: Option<usize>,
    auto_master: bool,
    /// Tempo del reloj propio, si marca el ritmo él.
    clock: Option<f64>,
    /// Golpe en el que va el reloj.
    pulse: f64,
    /// El reloj copia el de otro aparato. Lo de dentro es si ya se ha colocado con él.
    guided: Option<bool>,
    /// Cuánto acelera el reloj para alcanzarlo.
    pull: f64,
    /// Golpes enteros que separan a `drum_beat` de los compases de quien marca el tempo.
    bar: f64,
    /// Hora a la que se oirá lo siguiente.
    now: f64,
    snap: bool,
    quantize: bool,
    commands: Consumer<Command>,
    retired: Producer<Retired>,
    shared: Arc<Shared>,
}

impl Engine {
    pub fn new(sample_rate: u32) -> (Self, Remote) {
        let (commands_in, commands) = RingBuffer::new(1024);
        let (retired, retired_out) = RingBuffer::new(64);
        let shared = Arc::new(Shared::default());
        shared.limiter.set(1.0);
        shared.pace.set(120.0);
        shared.master.store(DECKS, Relaxed);
        shared.steps.iter().for_each(|s| s.store(STEPS, Relaxed));
        let rate = sample_rate as f32;
        // Como en una mesa de cuatro canales: A y C a la izquierda, B y D a la derecha.
        let sides = [Side::Left, Side::Right, Side::Left, Side::Right];
        let decks: Box<[Deck]> = sides.into_iter().map(|side| Deck::new(rate, side)).collect();
        let mut engine = Self {
            decks: decks.try_into().ok().expect("hay cuatro lados"),
            interp: Interpolator::new(),
            rate: sample_rate as f64,
            crossfader: 0.5,
            master: Smooth::new(1.0, rate),
            monitor_mix: Smooth::new(0.0, rate),
            monitor_volume: Smooth::new(1.0, rate),
            limiter: Maximizer::new(rate),
            tape: None,
            looper: Looper::new(sample_rate as f64),
            input: None,
            live: vec![[0.0; 2]; LIVE].into(),
            monitor_limiter: Limiter::new(rate),
            outer: [Limiter::new(rate); DECKS],
            eq_model: EqModel::default(),
            units: fx::FIRST.map(UnitControls::new),
            drums: std::array::from_fn(|_| Player::new(rate)),
            drum_beat: 0.0,
            drum_pace: 2.0,
            output: Output::Stereo,
            phones: None,
            preview: preview::Player::new(rate),
            aloud: Smooth::new(0.0, rate),
            tempo_master: None,
            auto_master: true,
            clock: None,
            pulse: 0.0,
            guided: None,
            pull: 0.0,
            bar: 0.0,
            now: 0.0,
            snap: false,
            quantize: false,
            commands,
            retired,
            shared: shared.clone(),
        };
        engine.update_faders();
        engine.update_units();
        let remote = Remote {
            commands: commands_in,
            waiting: Default::default(),
            retired: retired_out,
            shared,
        };
        (engine, remote)
    }

    /// Adapta el motor a otra tarjeta de sonido sin perder pistas ni mandos.
    /// Se llama con el audio parado.
    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let rate = sample_rate as f32;
        self.rate = sample_rate as f64;
        let renew = |s: &mut Smooth| *s = Smooth::new(s.target, rate);
        for deck in self.decks.iter_mut() {
            let position = deck.position();
            deck.reader = Reader::new(rate, true);
            deck.parts = deck.parts.at_rate(rate);
            deck.reader.region = deck.region;
            deck.reader.direction = deck.direction();
            deck.quiet();
            deck.remix = std::mem::replace(&mut deck.remix, Remix::new(rate)).at_rate(rate);
            if let Some(units) = deck.units() {
                deck.ratio = units / self.rate;
            }
            deck.set_position(position);
            deck.eq = Eq::new(self.eq_model, self.rate);
            deck.sent_eq = deck.eq;
            deck.channel = deck.channel.at_rate(rate);
            let assigned = deck.units.each_ref().map(Unit::assigned);
            deck.units = assigned.map(|on| {
                let mut unit = Unit::new(rate);
                unit.assign(on);
                unit
            });
            deck.bands.iter_mut().for_each(renew);
            deck.ducked.iter_mut().for_each(renew);
            [&mut deck.open, &mut deck.gain, &mut deck.volume, &mut deck.fader, &mut deck.monitor]
                .into_iter()
                .for_each(renew);
        }
        self.preview.set_rate(rate);
        self.looper.set_rate(self.rate);
        if let Some(input) = &mut self.input {
            input.set_rate(sample_rate);
        }
        [&mut self.master, &mut self.monitor_mix, &mut self.monitor_volume, &mut self.aloud]
            .into_iter()
            .for_each(renew);
        self.drums = self.drums.each_ref().map(|player| player.at_rate(rate));
        let boost = self.limiter.drive.target;
        self.limiter = Maximizer::new(rate);
        self.limiter.drive = Smooth::new(boost, rate);
        self.monitor_limiter = Limiter::new(rate);
        self.outer = [Limiter::new(rate); DECKS];
        self.update_units();
    }

    fn update_units(&mut self) {
        for deck in self.decks.iter_mut() {
            for (unit, controls) in deck.units.iter_mut().zip(&self.units) {
                unit.set(controls);
            }
        }
    }

    /// Curva de potencia constante: el volumen percibido no baja en el centro.
    fn update_faders(&mut self) {
        let angle = self.crossfader * std::f32::consts::FRAC_PI_2;
        for deck in self.decks.iter_mut() {
            deck.fader.target = match deck.side {
                // En los extremos el coseno deja un resto diminuto; se quita.
                Side::Left if self.crossfader >= 1.0 => 0.0,
                Side::Left => angle.cos(),
                Side::Thru => 1.0,
                Side::Right => angle.sin(),
            };
        }
    }

    fn retire(&mut self, old: Option<Retired>) {
        if let Some(old) = old
            && let Err(rtrb::PushError::Full(old)) = self.retired.push(old)
        {
            // Liberar aquí podría cortar el sonido; es preferible perder esa memoria.
            std::mem::forget(old);
        }
    }

    /// Golpes que le faltan a `deck` para coincidir con el maestro. `None` si no sigue a nadie.
    fn sync_error(&self, deck: usize) -> Option<f64> {
        let d = &self.decks[deck];
        if !d.synced {
            return None;
        }
        let beat = match (self.clock, self.tempo_master) {
            (Some(_), _) => self.pulse,
            (None, Some(m)) if m != deck && self.decks[m].playing => self.decks[m].beat()?,
            _ => return None,
        };
        Some(wrap(beat * self.beat_factor(deck, self.lead(deck)?)? - d.beat()?))
    }

    /// Golpes por segundo de quien marca el tempo a `deck`.
    fn lead(&self, deck: usize) -> Option<f64> {
        match self.clock {
            Some(bpm) => Some(bpm / 60.0),
            None => self.beats_per_second(self.tempo_master.filter(|m| *m != deck)?),
        }
    }

    /// Los saltos de este plato no deben perder el compás.
    fn keeps_time(&self, deck: usize) -> bool {
        self.quantize || self.sync_error(deck).is_some()
    }

    /// Golpes por segundo de un plato a su velocidad actual.
    fn beats_per_second(&self, deck: usize) -> Option<f64> {
        let d = &self.decks[deck];
        let length = d.grid.as_ref()?.beat_length(d.position());
        Some(d.tempo * d.units()? / length)
    }

    /// Relación entre los golpes del plato y los del maestro (`lead`, por segundo): un tema de 87 encaja con uno de
    /// 174 contando la mitad de golpes, sin forzar su velocidad.
    fn beat_factor(&self, deck: usize, lead: f64) -> Option<f64> {
        let own = self.beats_per_second(deck)? / self.decks[deck].tempo;
        let distance = |f: &f64| (lead * f / own).ln().abs();
        [1.0, 0.5, 2.0].into_iter().min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Arranca un plato de remezcla porque se ha lanzado algo en él.
    fn start_remix(&mut self, deck: usize) {
        let d = &mut self.decks[deck];
        if d.remix.idle() {
            // Sin nadie a quien seguir, suena en cuanto se pulsa.
            d.set_position(0.0);
        }
        self.align(deck);
        self.decks[deck].start(&self.interp);
    }

    /// Mueve un plato al golpe del maestro.
    fn align(&mut self, deck: usize) {
        let Some(error) = self.sync_error(deck) else { return };
        let d = &mut self.decks[deck];
        d.offset = 0.0;
        if error.abs() < 0.01 {
            return;
        }
        let here = d.position();
        let length = d.beat_length(here);
        let mut target = here + error * length;
        if target < 0.0 {
            target += length;
        }
        if let Some(region) = d.region {
            target = region.wrap(target, d.direction());
        }
        d.clock += error;
        if let Some(ghost) = &mut d.ghost {
            *ghost += error * length;
        }
        d.jump(&self.interp, target);
    }

    /// Elige el maestro y calcula la velocidad de cada plato para el siguiente tramo.
    fn follow(&mut self) {
        let leads = |d: &Deck| d.playing && !d.previewing && d.grid.is_some();
        let current = self.tempo_master.filter(|m| self.decks[*m].grid.is_some());
        if self.clock.is_some() {
            self.tempo_master = None;
        } else if self.auto_master && !current.is_some_and(|m| leads(&self.decks[m])) {
            // Si el maestro calla, el relevo es para otro que esté sonando.
            self.tempo_master = self.decks.iter().position(leads).or(current);
        }
        for i in 0..DECKS {
            let lead = self.lead(i).filter(|_| self.decks[i].synced);
            let tempo = lead.and_then(|lead| {
                let own = self.beats_per_second(i)? / self.decks[i].tempo;
                Some(lead * self.beat_factor(i, lead)? / own)
            });
            let error = self.sync_error(i);
            let d = &mut self.decks[i];
            if let Some(tempo) = tempo {
                d.tempo = tempo.clamp(0.25, 4.0);
            }
            d.speed = (d.tempo + d.nudge).max(0.05);
            d.phase = error.unwrap_or(0.0);
            let Some(error) = error.filter(|_| d.playing && !d.previewing) else { continue };
            if d.nudge != 0.0 {
                // El empujón decide el nuevo desfase; al soltar, se mantiene.
                d.offset = error;
            } else if let (Some(grid), Some(units)) = (&d.grid, d.units()) {
                let length = grid.beat_length(d.position()) / units / d.tempo;
                // Recupera el error en un cuarto de segundo, sin correcciones bruscas.
                let fix = wrap(error - d.offset) * length / 0.25;
                d.speed *= 1.0 + fix.clamp(-0.03, 0.03);
            }
        }
    }

    /// Golpe y golpes por segundo de quien marca el tempo.
    fn time_source(&self) -> Option<(f64, f64)> {
        if let Some(bpm) = self.clock {
            return Some((self.pulse, bpm / 60.0));
        }
        let m = self.tempo_master?;
        let d = &self.decks[m];
        let sounding = d.playing && !d.previewing;
        Some((d.beat().filter(|_| sounding)?, self.beats_per_second(m)? * d.speed / d.tempo))
    }

    /// Golpes del siguiente tramo para las cajas de ritmos. Los saltos del maestro no les
    /// hacen perder el compás.
    fn keep_beat(&mut self, count: usize) -> Beat {
        if let Some((beat, pace)) = self.time_source() {
            self.drum_pace = pace;
            self.drum_beat += wrap(beat - self.drum_beat);
            self.bar = (beat - self.drum_beat).round();
        }
        let now = Beat { at: self.drum_beat, step: self.drum_pace / self.rate };
        self.drum_beat += now.step * count as f64;
        now
    }

    /// Hora a la que se oirá el próximo bloque. La pone quien lleva la tarjeta de sonido.
    pub fn set_time(&mut self, now: f64) {
        self.now = now;
    }

    /// Acerca el reloj propio al del aparato que se sigue.
    fn guide(&mut self) {
        self.pull = 0.0;
        let Some(placed) = self.guided else { return };
        let fresh = |m: &Moment| self.now - m.at < clock::LOST + 0.1;
        // Sin señal, sigue al último tempo que tuvo.
        let Some(outside) = self.shared.outside.read().filter(fresh) else { return };
        self.clock = Some((outside.pace * 60.0).clamp(40.0, 250.0));
        let error = outside.beat_at(self.now) - self.pulse;
        // Los golpes enteros no se oyen, pero hacen que coincidan los compases.
        self.pulse += error.round();
        let near = wrap(error);
        if placed && near.abs() < 0.25 {
            self.pull = (near * 0.5).clamp(-0.02, 0.02);
        } else {
            self.pulse += near;
            self.guided = Some(true);
        }
    }

    /// Vacía un plato para lo que venga.
    fn vacate(&mut self, deck: usize, ratio: f64, grid: Option<Arc<Grid>>) {
        let d = &mut self.decks[deck];
        d.playing = false;
        d.previewing = false;
        d.held = false;
        d.reverse = false;
        (d.region, d.loop_in, d.ghost) = (None, None, None);
        d.quiet();
        d.remix.clear();
        d.live = false;
        d.set_position(0.0);
        d.cue = 0.0;
        d.ratio = ratio;
        d.offset = 0.0;
        d.eq.reset();
        let old = d.track.take();
        let old_grid = std::mem::replace(&mut d.grid, grid);
        let old_stems = d.stems.take();
        let old_sequence = d.remix.sequence.take();
        self.shared.decks[deck].sequence.clear();
        self.retire(old_sequence.map(Retired::Sequence));
        self.retire(old_stems.map(Retired::Stems));
        self.retire(old.map(Retired::Track));
        self.retire(old_grid.map(Retired::Grid));
        self.collect(deck);
    }

    /// Recoge los sonidos que un plato de remezcla ya no usa.
    fn collect(&mut self, deck: usize) {
        for (column, i) in (0..COLUMNS).flat_map(|column| [(column, 0), (column, 1)]) {
            let old = self.decks[deck].remix.spent(column, i);
            self.retire(old.map(Retired::Track));
        }
    }

    fn apply(&mut self, command: Command) {
        match command {
            Command::Load { deck, track, grid } => {
                let ratio = track.sample_rate as f64 / self.rate;
                self.vacate(deck, ratio, grid);
                self.decks[deck].remixing = false;
                self.decks[deck].track = Some(track);
            }
            Command::Remix { deck, grid } => {
                self.vacate(deck, remix::RATE as f64 / self.rate, Some(grid));
                self.decks[deck].remixing = true;
            }
            Command::Live { deck } => {
                self.vacate(deck, 1.0, None);
                self.decks[deck].remixing = false;
                self.decks[deck].live = true;
            }
            Command::LiveInput(input) => {
                let old = std::mem::replace(&mut self.input, input);
                if let Some(input) = &mut self.input {
                    input.set_rate(self.rate as u32);
                }
                self.retire(old.map(Retired::Live));
            }
            Command::Eject { deck } => {
                self.vacate(deck, 1.0, None);
                self.decks[deck].remixing = false;
            }
            Command::Fire { deck, column, shot } => {
                let d = &mut self.decks[deck];
                if !d.remixing {
                    return self.retire(Some(Retired::Track(shot.sound)));
                }
                if !d.playing {
                    self.start_remix(deck);
                }
                let d = &mut self.decks[deck];
                let beat = d.beat().unwrap_or(0.0);
                d.remix.cue(column, Some(shot), beat);
                self.collect(deck);
            }
            Command::Sequence { deck, sequence } => {
                let old = self.decks[deck].remix.set_sequence(sequence);
                self.shared.decks[deck].sequence.clear();
                self.retire(old.map(Retired::Sequence));
                self.collect(deck);
            }
            Command::RunSequence { deck, on } => {
                if on && self.decks[deck].remixing && !self.decks[deck].playing {
                    self.start_remix(deck);
                }
                let d = &mut self.decks[deck];
                let beat = d.beat().unwrap_or(0.0);
                d.remix.run_sequence(on, beat);
                self.collect(deck);
            }
            Command::DubSequence { deck, on } => {
                let d = &mut self.decks[deck];
                let beat = d.beat().unwrap_or(0.0);
                if let Some(sequence) = &mut d.remix.sequence {
                    sequence.dub(on, beat);
                }
            }
            Command::Fill { deck, column, cell, shot } => {
                self.decks[deck].remix.fill(column, cell, shot);
                self.collect(deck);
            }
            Command::Hush { deck, column } => {
                let d = &mut self.decks[deck];
                let beat = d.beat().unwrap_or(0.0);
                if d.playing {
                    d.remix.cue(column, None, beat);
                } else {
                    d.remix.hush(column);
                }
                self.collect(deck);
            }
            Command::Let { deck, column, cell } => {
                let d = &mut self.decks[deck];
                let beat = d.beat().unwrap_or(0.0);
                d.remix.release(&self.interp, d.playing, beat, column, cell);
                self.collect(deck);
            }
            Command::Retouch { deck, column, cell, play } => {
                let d = &mut self.decks[deck];
                let step = d.step();
                d.remix.retouch(&self.interp, step, d.playing, column, cell, play);
            }
            Command::Column { deck, column, controls } => self.decks[deck].remix.control(column, controls),
            Command::Quantum { deck, beats } => self.decks[deck].remix.quantum = beats,
            Command::Stems { deck, stems } => {
                let old = self.decks[deck].stems.replace(stems);
                self.retire(old.map(Retired::Stems));
            }
            Command::Part { deck, part, controls } => self.decks[deck].parts.set(part, controls),
            Command::Grid { deck, grid } => {
                let d = &mut self.decks[deck];
                if d.remixing && let (Some(beat), Some(new)) = (d.beat(), &grid) {
                    // El tiempo sigue por el mismo golpe, a otro paso.
                    d.reader.position = new.frame_at(beat);
                }
                let old = std::mem::replace(&mut d.grid, grid);
                self.retire(old.map(Retired::Grid));
            }
            Command::Play { deck, on } => {
                let d = &mut self.decks[deck];
                if d.live {
                    d.playing = on;
                } else if !on {
                    d.stop(&self.interp);
                } else if d.previewing {
                    d.previewing = false;
                    self.align(deck);
                } else if !d.playing {
                    self.align(deck);
                    self.decks[deck].start(&self.interp);
                }
            }
            Command::Cue { deck, down } => self.decks[deck].cue(&self.interp, down, self.snap),
            Command::CuePlay { deck, down: true } => {
                let d = &mut self.decks[deck];
                if d.track.is_some() {
                    d.stop(&self.interp);
                    d.region = None;
                    d.set_position(d.cue);
                }
            }
            Command::CuePlay { deck, down: false } => {
                if !self.decks[deck].playing {
                    self.align(deck);
                    self.decks[deck].start(&self.interp);
                }
            }
            Command::Seek { deck, frame } => {
                let keep = self.keeps_time(deck);
                let d = &mut self.decks[deck];
                d.ghost = None;
                let target = if keep { d.in_time(frame) } else { frame };
                d.jump(&self.interp, target);
                if !keep {
                    d.recount();
                }
            }
            Command::Jump { deck, beats } => self.decks[deck].skip(&self.interp, beats),
            Command::Loop { deck, beats: Some(beats) } => {
                self.decks[deck].set_loop(&self.interp, beats.clamp(1.0 / 64.0, 256.0), self.snap);
            }
            Command::Loop { deck, beats: None } => {
                let keep = self.keeps_time(deck);
                let d = &mut self.decks[deck];
                d.loop_in = None;
                if d.region.is_some() {
                    let beat = d.beat();
                    d.region = None;
                    if !d.rejoin(&self.interp, beat, keep) {
                        d.set_region(&self.interp, None);
                    }
                }
            }
            Command::LoopIn { deck } => {
                let d = &mut self.decks[deck];
                if d.track.is_some() {
                    d.loop_in = Some(d.snapped(d.position(), self.snap).max(0.0));
                }
            }
            Command::LoopOut { deck } => {
                let d = &mut self.decks[deck];
                if let Some(start) = d.loop_in {
                    let end = d.snapped(d.position(), self.snap);
                    d.close_loop(&self.interp, start, end);
                }
            }
            Command::Trigger { deck, frame, end } => {
                let keep = self.keeps_time(deck);
                self.decks[deck].trigger(&self.interp, frame, end, keep);
            }
            Command::Release { deck } => self.decks[deck].release(&self.interp),
            Command::Reverse { deck, on } => {
                let keep = self.keeps_time(deck);
                let d = &mut self.decks[deck];
                if d.reverse != on && !d.remixing {
                    let beat = d.beat();
                    d.depart(true);
                    d.reverse = on;
                    if on || !d.rejoin(&self.interp, beat, keep) {
                        d.place(&self.interp, d.position(), d.region);
                    }
                }
            }
            Command::Flux { deck, on } => {
                self.decks[deck].flux = on;
                self.decks[deck].ghost = None;
            }
            Command::Keylock { deck, on } => self.decks[deck].keylock = on,
            Command::Key { deck, semitones } => {
                let d = &mut self.decks[deck];
                d.key = semitones.clamp(-24.0, 24.0);
                d.reader.set_key(d.key);
            }
            Command::Sync { deck, on } => {
                self.decks[deck].synced = on;
                self.decks[deck].offset = 0.0;
                if on {
                    self.follow();
                    if self.decks[deck].playing {
                        self.align(deck);
                    }
                }
            }
            Command::Master { deck } => {
                if self.decks[deck].grid.is_some() {
                    self.tempo_master = Some(deck);
                    (self.clock, self.guided) = (None, None);
                }
            }
            Command::AutoMaster(on) => self.auto_master = on,
            Command::Clock(true) => {
                // Sigue justo por donde iba el maestro, así que nadie lo nota.
                let deck = self.tempo_master.filter(|m| self.decks[*m].playing);
                if let Some(m) = deck
                    && let (Some(beat), Some(tempo)) = (self.decks[m].beat(), self.beats_per_second(m))
                {
                    (self.pulse, self.clock) = (beat, Some(tempo * 60.0));
                }
                self.clock.get_or_insert(120.0);
            }
            Command::Clock(false) => (self.clock, self.guided) = (None, None),
            Command::ClockGuide => {
                self.apply(Command::Clock(true));
                self.guided = Some(false);
            }
            Command::ClockTempo(bpm) => {
                if let Some(clock) = &mut self.clock {
                    *clock = bpm.clamp(40.0, 250.0);
                }
            }
            Command::Snap(on) => self.snap = on,
            Command::Quantize(on) => self.quantize = on,
            Command::Tempo { deck, ratio } => {
                let d = &mut self.decks[deck];
                d.tempo = ratio.clamp(0.25, 4.0);
                if self.tempo_master != Some(deck) {
                    d.synced = false;
                }
            }
            Command::Nudge { deck, amount } => self.decks[deck].nudge = amount,
            Command::Gain { deck, gain } => self.decks[deck].gain.target = gain,
            Command::Eq { deck, band, gain } => {
                self.decks[deck].bands[band as usize].target = gain;
            }
            Command::EqModel(model) => {
                self.eq_model = model;
                for deck in self.decks.iter_mut() {
                    deck.eq.choose(model);
                    deck.sent_eq.choose(model);
                }
            }
            Command::FilterModel(model) => {
                for deck in self.decks.iter_mut() {
                    deck.channel.choose_filter(model);
                    deck.parts.choose_filter(model);
                    deck.remix.choose_filter(model);
                }
            }
            Command::Filter { deck, amount } => self.decks[deck].channel.turn(amount),
            Command::FilterOn { deck, on } => self.decks[deck].channel.switch(on),
            Command::ChannelFx { deck, kind } => self.decks[deck].channel.choose(kind),
            Command::FxAssign { deck, unit, on } => {
                let d = &mut self.decks[deck];
                d.units[unit].assign(on);
                d.ducked[unit].target = if on { 1.0 } else { 0.0 };
            }
            Command::Drums { unit, controls } => {
                if controls.on && self.drums[unit].origin().is_none() {
                    // Si la otra ya suena, comparten compás.
                    let other = self.drums.iter().find_map(Player::origin);
                    if other.is_none() && self.time_source().is_none() {
                        // Nadie marca el tempo: empieza ahora mismo.
                        self.drum_beat = self.drum_beat.round();
                    }
                    let origin = other.unwrap_or(self.drum_beat.round());
                    self.drums[unit].start(origin, self.drum_beat);
                }
                self.drums[unit].set(controls);
            }
            Command::Fx { unit, controls } => {
                self.units[unit] = controls;
                self.update_units();
            }
            Command::Volume { deck, gain } => self.decks[deck].volume.target = gain,
            Command::Assign { deck, side } => {
                self.decks[deck].side = side;
                self.update_faders();
            }
            Command::Monitor { deck, on } => {
                self.decks[deck].monitor.target = if on { 1.0 } else { 0.0 };
            }
            Command::Crossfader(x) => {
                self.crossfader = x.clamp(0.0, 1.0);
                self.update_faders();
            }
            // Va después del limitador: por encima de 1 volvería a saturar.
            Command::MasterVolume(gain) => self.master.target = gain.clamp(0.0, 1.0),
            Command::Boost(gain) => self.limiter.drive.target = gain,
            Command::Record(tape) => {
                let old = std::mem::replace(&mut self.tape, tape);
                self.retire(old.map(Retired::Tape));
            }
            Command::LoopRecord { reel, beats } => {
                let drumming = self.drums.iter().any(|d| d.origin().is_some());
                if self.looper.is_empty() && !drumming && self.time_source().is_none() {
                    // Nadie marca el tempo: empieza ahora mismo.
                    self.drum_beat = self.drum_beat.round();
                }
                let beat = Beat { at: self.drum_beat, step: self.drum_pace / self.rate };
                let old = self.looper.record(reel, beats, beat);
                self.retire(old.map(|reel| Retired::Loop(Spent::Reel(reel))));
            }
            Command::LoopPlay(on) => self.looper.play(on),
            Command::LoopUndo => self.looper.undo(),
            Command::LoopDelete => self.looper.delete(),
            Command::LoopSource(source) => self.looper.source = source,
            Command::LoopMix(mix) => self.looper.set_mix(mix),
            Command::LoopCopy(out) => {
                let old = self.looper.copy_to(out);
                self.retire(old.map(Retired::Loop));
            }
            Command::MonitorMix(mix) => self.monitor_mix.target = mix.clamp(0.0, 1.0),
            Command::MonitorVolume(gain) => self.monitor_volume.target = gain,
            Command::Output(output) => self.output = output,
            Command::Phones(line) => {
                let old = std::mem::replace(&mut self.phones, line);
                self.retire(old.map(Retired::Phones));
            }
            Command::Preview(sound) => {
                let old = self.preview.open(sound);
                self.retire(old.map(Retired::Sound));
            }
            Command::PreviewPlay(on) => self.preview.play(on),
            Command::PreviewSeek(frame) => self.preview.seek(frame),
        }
    }

    /// Rellena `out`, intercalado con `channels` canales por muestra.
    pub fn render(&mut self, out: &mut [f32], channels: usize) {
        while let Ok(command) = self.commands.pop() {
            self.apply(command);
        }

        self.guide();

        let mut levels = [0.0f32; DECKS];
        let mut master_level = [0.0f32; 2];
        let channels = channels.max(1);
        if let Some(line) = &self.phones {
            line.set_burst(out.len() / channels);
        }
        let frames = out.len().div_ceil(channels).min(LIVE);
        let mut live_level = 0.0;
        if let Some(input) = &mut self.input {
            let live = &mut self.live[..frames];
            input.render(live.as_flattened_mut(), 2);
            live_level = live.iter().flatten().fold(0.0f32, |a, b| a.max(b.abs()));
        } else {
            self.live[..frames].fill([0.0; 2]);
        }
        self.shared.live_level.set(live_level);
        for (i, slice) in out.chunks_mut(SLICE * channels).enumerate() {
            let count = slice.len().div_ceil(channels);
            self.follow();
            let beat = self.keep_beat(count);
            // Un bloque más largo de lo que cabe no lo pide ninguna tarjeta: el resto iría en silencio.
            let live = self.live.get(i * SLICE..i * SLICE + count).unwrap_or(&[[0.0; 2]; SLICE][..count]);
            let audible = self.decks.each_mut().map(|d| d.render(&self.interp, live));
            self.mix(slice, channels, audible, beat, &mut levels, &mut master_level);
            self.pulse += self.clock.unwrap_or(0.0) / 60.0 * (1.0 + self.pull) * count as f64 / self.rate;
        }
        self.now += (out.len() / channels) as f64 / self.rate;
        self.shared.song.write(Moment { beat: self.drum_beat + self.bar, at: self.now, pace: self.drum_pace });

        for ((deck, state), level) in self.decks.iter_mut().zip(&self.shared.decks).zip(levels) {
            deck.eq.flush();
            state.position.set(deck.position());
            state.cue.set(deck.cue);
            state.playing.store(deck.playing, Relaxed);
            state.previewing.store(deck.previewing, Relaxed);
            state.tempo.set(deck.tempo);
            state.synced.store(deck.synced, Relaxed);
            state.phase.set(deck.phase as f32);
            state.reverse.store(deck.reverse, Relaxed);
            state.flux.store(deck.flux, Relaxed);
            let region = deck.region.map_or([0.0; 2], |r| [r.start, r.end]);
            state.region.iter().zip(region).for_each(|(slot, v)| slot.set(v));
            state.loop_in.set(deck.loop_in.unwrap_or(-1.0));
            state.ghost.set(deck.ghost.unwrap_or(-1.0));
            state.level.set(level);
            for (shown, column) in state.columns.iter().zip(deck.remix.shown()) {
                shown.cell.store(column.cell, Relaxed);
                shown.next.store(column.next, Relaxed);
                shown.stopping.store(column.stopping, Relaxed);
                shown.position.set(column.position);
            }
            if let Some(sequence) = &mut deck.remix.sequence {
                sequence.publish(&state.sequence);
            }
        }
        (0..DECKS).for_each(|deck| self.collect(deck));
        for (shown, player) in self.shared.steps.iter().zip(&self.drums) {
            shown.store(player.step().unwrap_or(STEPS), Relaxed);
        }
        self.looper.show(&self.shared.looper);
        self.shared.pace.set((self.drum_pace * 60.0) as f32);
        self.shared.preview.0.set(self.preview.position());
        self.shared.preview.1.store(self.preview.playing(), Relaxed);
        self.shared.clock.set(self.clock.unwrap_or(0.0));
        self.shared.guided.store(self.guided.is_some(), Relaxed);
        self.shared.master.store(self.tempo_master.unwrap_or(DECKS), Relaxed);
        self.shared.master_level[0].set(master_level[0]);
        self.shared.master_level[1].set(master_level[1]);
        self.shared.limiter.set(self.limiter.gain());
    }

    /// Ecualiza y suma los platos de un tramo.
    fn mix(
        &mut self,
        out: &mut [f32],
        channels: usize,
        audible: [bool; DECKS],
        beat: Beat,
        levels: &mut [f32; DECKS],
        master_level: &mut [f32; 2],
    ) {
        let count = out.len().div_ceil(channels);
        let mut main = [[0.0f32; 2]; SLICE];
        let mut cued = [[0.0f32; 2]; SLICE];
        let mut hits = [[[0.0f32; 2]; SLICE]; UNITS];
        let mut dips = [[1.0f32; SLICE]; UNITS];
        let mut drumming = [false; UNITS];
        // Lo que graba la grabadora de bucles, si es de un solo canal.
        let mut taken = [[0.0f32; 2]; SLICE];
        let external = self.output == Output::External && channels >= 4;
        let mut apart_out = [[[0.0f32; 2]; SLICE]; DECKS];
        for (u, player) in self.drums.iter_mut().enumerate() {
            // Suena una sola vez, junto al primer plato que tenga asignado.
            player.route(self.decks.iter().position(|d| d.units[u].assigned()));
            drumming[u] = player.render(beat, &self.interp, &mut hits[u][..count], &mut dips[u][..count]);
        }
        for (i, ((deck, level), audible)) in self.decks.iter_mut().zip(levels.iter_mut()).zip(audible).enumerate() {
            let mut sound = [[0.0f32; 2]; SLICE];
            // Lo que va a las unidades de efectos, si cada parte manda una cantidad distinta.
            let mut sent = [[0.0f32; 2]; SLICE];
            let apart = audible && deck.apart();
            let monitored = audible && deck.remixing && deck.remix.monitored();
            if !apart {
                deck.sent_eq = deck.eq;
            }
            for n in 0..count {
                let gain = deck.gain.next();
                let gains = deck.bands.each_mut().map(Smooth::next);
                let shape = |eq: &mut Eq, x: Frame| eq.process(x, &gains).map(|v| v as f32 * gain);
                if audible {
                    sound[n] = shape(&mut deck.eq, deck.buffer[n]);
                }
                if apart {
                    sent[n] = shape(&mut deck.sent_eq, deck.sent[n]);
                }
                if monitored {
                    deck.cued[n] = deck.cued[n].map(|v| v * gain);
                }
            }
            // Un plato de entrada no tiene golpes propios: sus efectos van al tempo de la mezcla.
            let fx_beat = if deck.live { beat } else { deck.fx_beat(count, self.rate) };
            deck.channel.follow(&mut sent[..count], apart);
            let mut heard = deck.channel.process(&mut sound[..count], fx_beat, audible);
            if self.looper.source == Source::Deck(i) {
                taken = sound;
            }
            for (n, (sound, cued)) in sound[..count].iter_mut().zip(&mut cued).enumerate() {
                let faders = deck.volume.next() * deck.fader.next();
                let mut volume = if external { 1.0 } else { faders };
                for (ducked, dip) in deck.ducked.iter_mut().zip(&dips) {
                    volume *= 1.0 - ducked.next() * (1.0 - dip[n]);
                }
                let monitor = deck.monitor.next();
                for ch in 0..2 {
                    *level = level.max(sound[ch].abs());
                    cued[ch] += sound[ch] * monitor;
                    if monitored {
                        cued[ch] += deck.cued[n][ch] * (1.0 - monitor);
                    }
                    sound[ch] *= volume;
                    sent[n][ch] *= volume;
                }
            }
            // La batería entra aquí: el volumen del canal no la baja, y la otra unidad puede
            // ponerle efectos.
            for (u, player) in self.drums.iter().enumerate() {
                if drumming[u] && player.host() == i {
                    heard = true;
                    for ((sound, sent), hit) in sound[..count].iter_mut().zip(&mut sent).zip(&hits[u]) {
                        for ch in 0..2 {
                            sound[ch] += hit[ch];
                            sent[ch] += hit[ch];
                        }
                    }
                }
            }
            // Las unidades van después del volumen: al bajarlo, los ecos siguen sonando.
            for unit in &mut deck.units {
                heard |= if apart {
                    unit.process_apart(&mut sent[..count], &mut sound[..count], fx_beat, heard)
                } else {
                    unit.process(&mut sound[..count], fx_beat, heard)
                };
            }
            if external {
                apart_out[i] = sound;
            }
            if heard {
                for (slot, v) in main.iter_mut().zip(sound) {
                    *slot = [slot[0] + v[0], slot[1] + v[1]];
                }
            }
        }

        match self.looper.source {
            Source::Main => taken = main,
            Source::Phones => taken = cued,
            Source::Deck(_) => {}
        }
        // Con una mesa externa, el bucle sale por el canal del que se graba o, si no es de uno
        // solo, por el primero.
        let into = match (external, self.looper.source) {
            (false, _) => &mut main,
            (true, Source::Deck(deck)) => &mut apart_out[deck],
            (true, _) => &mut apart_out[0],
        };
        let old = self.looper.process(&self.interp, beat, &taken[..count], &mut into[..count]);
        self.retire(old.map(Retired::Loop));

        let mut sample = [[0.0f32; 2]; SLICE];
        let (_, old) = self.preview.render(&self.interp, &mut sample[..count]);
        self.retire(old.map(Retired::Sound));
        // Sin auriculares se oye por los altavoces, pero nunca encima de una mezcla.
        let quiet = !self.looper.sounding();
        let alone = quiet && !self.has_phones(channels) && !self.decks.iter().any(|d| d.playing) && !drumming.contains(&true);
        self.aloud.target = if alone { 1.0 } else { 0.0 };

        for (n, (((frame, mix), phones), sample)) in out.chunks_mut(channels).zip(main).zip(cued).zip(sample).enumerate() {
            let master = self.master.next();
            let (mix, phones) = self.limiter.process(mix, phones);
            // Se graba antes del volumen general, que es solo para la sala.
            if let Some(tape) = &mut self.tape
                && tape.frames.push(mix).is_err()
            {
                tape.lost.fetch_add(1, Relaxed);
            }
            let aloud = self.aloud.next();
            let mix = [0, 1].map(|c| (mix[c] + sample[c] * aloud) * master);
            let blend = self.monitor_mix.next();
            let volume = self.monitor_volume.next();
            let phones = [0, 1].map(|c| (phones[c] * (1.0 - blend) + mix[c] * blend + sample[c]) * volume);
            let phones = self.monitor_limiter.process(phones);
            master_level[0] = master_level[0].max(mix[0].abs());
            master_level[1] = master_level[1].max(mix[1].abs());

            frame.fill(0.0);
            let mono = |f: Frame| (f[0] + f[1]) * 0.5;
            let output = match &mut self.phones {
                Some(line) => {
                    line.push(phones);
                    None
                }
                None => Some(self.output),
            };
            if external {
                let decks = self.outer.iter_mut().zip(&apart_out);
                for (pair, (limiter, sound)) in frame.chunks_exact_mut(2).zip(decks) {
                    pair.copy_from_slice(&limiter.process(sound[n]));
                }
                continue;
            }
            match (output, frame) {
                (_, [only]) => *only = mono(mix),
                (None, [l, r, ..]) => (*l, *r) = (mix[0], mix[1]),
                (Some(Output::Split), [l, r, ..]) => (*l, *r) = (mono(mix), mono(phones)),
                (Some(Output::Stereo | Output::External), [l, r, rest @ ..]) => {
                    (*l, *r) = (mix[0], mix[1]);
                    if let [l, r, ..] = rest {
                        (*l, *r) = (phones[0], phones[1]);
                    }
                }
                (_, []) => {}
            }
        }
    }

    /// Los auriculares tienen por dónde salir en una tarjeta de `channels` canales.
    fn has_phones(&self, channels: usize) -> bool {
        let needed = match self.output {
            Output::Split => 2,
            Output::Stereo => 4,
            // Las salidas son para los platos.
            Output::External => if channels >= 4 { usize::MAX } else { 4 },
        };
        self.phones.is_some() || channels >= needed
    }

    pub fn shared(&self) -> &Arc<Shared> {
        &self.shared
    }
}
