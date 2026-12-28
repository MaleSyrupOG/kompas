//! Conexión del motor con la tarjeta de sonido (WASAPI en Windows).

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

use cpal::{
    BufferSize, Device, ErrorKind, FromSample, I24, Sample, SampleFormat, SizedSample, StreamConfig,
    SupportedBufferSize, U24,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use crate::language::tr;
use crate::{
    clock,
    direct::Mode,
    engine::{Engine, Remote, Shared},
    phones::{self, Line, Receiver},
};

/// Muestras que caben en el búfer intermedio; los bloques mayores se trocean.
const SCRATCH: usize = 8192;
/// Un modo de la tarjeta que dura menos que esto no funciona de verdad.
const HASTY: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

/// Lo que se ha conseguido abrir.
#[derive(Clone, Debug)]
pub struct Opened {
    pub id: String,
    pub name: String,
    pub sample_rate: u32,
    pub channels: usize,
    /// Cómo suena de verdad, que puede no ser como se ha pedido.
    pub mode: Mode,
    /// Muestras por bloque, si se saben.
    pub frames: Option<u32>,
}

/// Lo que mantiene viva la tarjeta mientras no se suelte.
enum Stream {
    Usual { _stream: cpal::Stream },
    #[cfg(windows)]
    Direct { _stream: crate::direct::Stream },
}

enum Running {
    Stream { _stream: Stream },
    /// Sin tarjeta: el motor avanza en silencio para que todo lo demás funcione.
    Silent { stop: Arc<AtomicBool>, thread: Option<JoinHandle<()>> },
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Running::Silent { stop, thread } = self {
            stop.store(true, Relaxed);
            if let Some(thread) = thread.take() {
                let _ = thread.join();
            }
        }
    }
}

/// Quien pone el sonido en una tarjeta.
trait Source: Send + 'static {
    fn set_rate(&mut self, rate: u32);
    /// Hora a la que se oirá lo que se pida ahora.
    fn set_time(&mut self, _now: f64) {}
    /// Rellena `out`, intercalado con `channels` canales por muestra.
    fn fill(&mut self, out: &mut [f32], channels: usize);
}

impl Source for Engine {
    fn set_rate(&mut self, rate: u32) {
        self.set_sample_rate(rate);
    }

    fn set_time(&mut self, now: f64) {
        Engine::set_time(self, now);
    }

    fn fill(&mut self, out: &mut [f32], channels: usize) {
        self.render(out, channels);
    }
}

impl Source for Receiver {
    fn set_rate(&mut self, rate: u32) {
        Receiver::set_rate(self, rate);
    }

    fn fill(&mut self, out: &mut [f32], channels: usize) {
        self.render(out, channels);
    }
}

/// Canales de la entrada que se usan, desde 0. Iguales si es uno solo, como un micrófono.
pub type Pair = (usize, usize);

/// Entrada en directo.
struct Input {
    _stream: cpal::Stream,
    failed: Arc<AtomicBool>,
    opened: Opened,
}

/// Auriculares en otro dispositivo.
struct Phones {
    _stream: Stream,
    opened: Opened,
    since: Instant,
    failed: Arc<AtomicBool>,
}

pub struct Audio {
    /// El hilo de audio solo usa `try_lock`, y nadie más toca el cerrojo mientras
    /// suena: sirve para recuperar el motor al cambiar de tarjeta.
    engine: Arc<Mutex<Engine>>,
    running: Option<Running>,
    failed: Arc<AtomicBool>,
    shared: Arc<Shared>,
    pub opened: Option<Opened>,
    since: Instant,
    /// Modos y dispositivos que han fallado nada más abrirse: no se vuelve a intentar.
    broken: Vec<(Mode, String)>,
    phones: Option<Phones>,
    input: Option<Input>,
}

impl Audio {
    pub fn new() -> (Self, Remote) {
        let (engine, remote) = Engine::new(48_000);
        let audio = Self {
            shared: engine.shared().clone(),
            engine: Arc::new(Mutex::new(engine)),
            running: None,
            failed: Arc::default(),
            opened: None,
            since: Instant::now(),
            broken: Vec::new(),
            phones: None,
            input: None,
        };
        (audio, remote)
    }

    pub fn devices() -> Vec<DeviceInfo> {
        let Ok(devices) = cpal::default_host().output_devices() else { return Vec::new() };
        devices
            .filter_map(|d| Some(DeviceInfo { id: d.id().ok()?.to_string(), name: name(&d) }))
            .collect()
    }

    pub fn inputs() -> Vec<DeviceInfo> {
        let Ok(devices) = cpal::default_host().input_devices() else { return Vec::new() };
        devices
            .filter_map(|d| Some(DeviceInfo { id: d.id().ok()?.to_string(), name: name(&d) }))
            .collect()
    }

    /// `true` una sola vez si la tarjeta ha dejado de funcionar (por ejemplo, al desenchufarla).
    pub fn take_failure(&mut self) -> bool {
        let failed = self.failed.swap(false, Relaxed);
        if failed && let Some(opened) = &self.opened {
            distrust(&mut self.broken, opened, self.since);
        }
        failed
    }

    /// Lo mismo para el dispositivo de los auriculares.
    pub fn take_phones_failure(&mut self) -> bool {
        let Some(phones) = self.phones.as_ref().filter(|p| p.failed.swap(false, Relaxed)) else { return false };
        distrust(&mut self.broken, &phones.opened, phones.since);
        true
    }

    /// Cómo se han abierto los auriculares aparte.
    pub fn phones(&self) -> Option<&Opened> {
        self.phones.as_ref().map(|p| &p.opened)
    }

    /// Los auriculares suenan por su propio dispositivo.
    pub fn has_phones(&self) -> bool {
        self.phones.is_some()
    }

    /// Abre una tarjeta (`None` = la predeterminada). Si no puede, deja el motor en silencio.
    /// Los auriculares se cierran: hay que volver a abrirlos con [`Self::open_phones`].
    pub fn open(&mut self, id: Option<&str>, frames: Option<u32>, mode: Mode) -> Result<(), String> {
        self.broken.retain(|(broken, _)| *broken == mode);
        self.since = Instant::now();
        self.phones = None;
        self.running = None;
        self.opened = None;
        self.failed = Arc::default();
        let shared = self.shared.clone();
        let result = find(id).and_then(|device| {
            let mode = trusted(&self.broken, &device, mode);
            open_stream(&self.engine, &self.failed, &device, frames, mode, move |used| {
                shared.load.set(shared.load.get() * 0.95 + used * 0.05);
            })
        });
        match result {
            Ok((stream, opened)) => {
                self.running = Some(Running::Stream { _stream: stream });
                self.opened = Some(opened);
                Ok(())
            }
            Err(error) => {
                self.running = Some(self.run_silent());
                Err(error)
            }
        }
    }

    /// Abre otro dispositivo para los auriculares. Lo que devuelve va al motor.
    pub fn open_phones(&mut self, id: &str, frames: Option<u32>, mode: Mode) -> Result<Line, String> {
        self.phones = None;
        let main = self.opened.as_ref().ok_or(tr("Antes hay que elegir los altavoces"))?;
        if main.id == id {
            return Err(tr("Ese dispositivo ya es el de los altavoces").into());
        }
        let (line, receiver) = phones::line(main.sample_rate);
        let failed = Arc::new(AtomicBool::new(false));
        let device = find(Some(id))?;
        let mode = trusted(&self.broken, &device, mode);
        let (stream, opened) = open_stream(&Arc::new(Mutex::new(receiver)), &failed, &device, frames, mode, |_| {})?;
        self.phones = Some(Phones { _stream: stream, opened, since: Instant::now(), failed });
        Ok(line)
    }

    /// Abre la entrada en directo (`None` = la predeterminada). Lo que devuelve va al motor.
    pub fn open_input(&mut self, id: Option<&str>, pair: Pair, frames: Option<u32>) -> Result<Receiver, String> {
        self.input = None;
        let host = cpal::default_host();
        let device = match id {
            None => host.default_input_device(),
            Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
        }
        .ok_or(tr("No hay ningún micrófono ni otra entrada de sonido"))?;
        let failed = Arc::new(AtomicBool::new(false));
        let (stream, opened, receiver) = open_input_stream(&failed, &device, pair, frames)?;
        self.input = Some(Input { _stream: stream, failed, opened });
        Ok(receiver)
    }

    pub fn close_input(&mut self) {
        self.input = None;
    }

    pub fn input(&self) -> Option<&Opened> {
        self.input.as_ref().map(|i| &i.opened)
    }

    pub fn take_input_failure(&self) -> bool {
        self.input.as_ref().is_some_and(|i| i.failed.swap(false, Relaxed))
    }

    pub fn close_phones(&mut self) {
        self.phones = None;
    }

    fn run_silent(&self) -> Running {
        let stop = Arc::new(AtomicBool::new(false));
        let (engine, flag) = (self.engine.clone(), stop.clone());
        let thread = std::thread::spawn(move || {
            const BLOCK: usize = 480;
            let mut buffer = [0.0; BLOCK * 2];
            if let Ok(mut engine) = engine.lock() {
                engine.set_sample_rate(48_000);
            }
            let mut next = Instant::now();
            while !flag.load(Relaxed) {
                if let Ok(mut engine) = engine.lock() {
                    engine.set_time(clock::now());
                    engine.render(&mut buffer, 2);
                }
                next += Duration::from_secs_f64(BLOCK as f64 / 48_000.0);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Running::Silent { stop, thread: Some(thread) }
    }
}

/// Apunta un modo que se ha roto nada más empezar.
fn distrust(broken: &mut Vec<(Mode, String)>, opened: &Opened, since: Instant) {
    if opened.mode != Mode::Normal && since.elapsed() < HASTY {
        broken.push((opened.mode, opened.id.clone()));
    }
}

/// El modo pedido, o el normal si con este dispositivo ya ha fallado.
fn trusted(broken: &[(Mode, String)], device: &Device, mode: Mode) -> Mode {
    let id = device.id().map_or_else(|_| String::new(), |id| id.to_string());
    if broken.contains(&(mode, id)) { Mode::Normal } else { mode }
}

/// Por qué ha fallado, en pocas palabras.
fn reason(error: cpal::Error) -> String {
    match error.kind() {
        ErrorKind::DeviceNotAvailable => tr("no está disponible o se ha desconectado").into(),
        ErrorKind::DeviceBusy => tr("lo está usando otro programa en exclusiva").into(),
        ErrorKind::PermissionDenied => tr("el sistema no da permiso para usarlo").into(),
        _ => error.to_string(),
    }
}

fn find(id: Option<&str>) -> Result<Device, String> {
    let host = cpal::default_host();
    match id {
        None => host.default_output_device(),
        Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
    }
    .ok_or(tr("No se encuentra el dispositivo de sonido").into())
}

fn buffer_size(frames: Option<u32>, supported: &SupportedBufferSize) -> BufferSize {
    match (frames, supported) {
        (Some(n), SupportedBufferSize::Range { min, max }) if *min <= *max => BufferSize::Fixed(n.clamp(*min, *max)),
        (Some(n), _) => BufferSize::Fixed(n),
        (None, _) => BufferSize::Default,
    }
}

/// Repite una expresión con el tipo que corresponde al formato de la tarjeta.
macro_rules! by_format {
    ($format:expr, $t:ident => $body:expr) => {
        match $format {
            SampleFormat::F32 => { type $t = f32; $body }
            SampleFormat::F64 => { type $t = f64; $body }
            SampleFormat::I8 => { type $t = i8; $body }
            SampleFormat::I16 => { type $t = i16; $body }
            SampleFormat::I24 => { type $t = I24; $body }
            SampleFormat::I32 => { type $t = i32; $body }
            SampleFormat::U8 => { type $t = u8; $body }
            SampleFormat::U16 => { type $t = u16; $body }
            SampleFormat::U24 => { type $t = U24; $body }
            SampleFormat::U32 => { type $t = u32; $body }
            other => Err(trf!("Formato de sonido no compatible: {}", other)),
        }
    };
}

fn fatal(error: &cpal::Error) -> bool {
    matches!(error.kind(), ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated | ErrorKind::HostUnavailable)
}

/// Empieza a escuchar una entrada. Devuelve por dónde llega el sonido.
fn open_input_stream(
    failed: &Arc<AtomicBool>,
    device: &Device,
    pair: Pair,
    frames: Option<u32>,
) -> Result<(cpal::Stream, Opened, Receiver), String> {
    let supported =
        device.default_input_config().map_err(|e| trf!("La entrada de sonido no responde: {}", reason(e)))?;
    let mut config: StreamConfig = supported.config();
    config.buffer_size = buffer_size(frames, supported.buffer_size());
    let format = supported.sample_format();
    let build = |config: StreamConfig| {
        let (line, receiver) = phones::line(config.sample_rate);
        let stream = by_format!(format, T => listen::<T>(line, failed, device, config, pair))?;
        Ok((stream, receiver))
    };
    let (stream, receiver) = build(config).or_else(|error: String| {
        if config.buffer_size == BufferSize::Default {
            return Err(error);
        }
        build(StreamConfig { buffer_size: BufferSize::Default, ..config })
    })?;
    stream.play().map_err(|e| trf!("No se puede abrir la entrada: {}", reason(e)))?;
    Ok((stream, describe(device, &config), receiver))
}

fn listen<T: SizedSample>(
    mut line: Line,
    failed: &Arc<AtomicBool>,
    device: &Device,
    config: StreamConfig,
    pair: Pair,
) -> Result<cpal::Stream, String>
where
    f32: FromSample<T>,
{
    let failed = failed.clone();
    let channels = config.channels.max(1) as usize;
    // Si la entrada tiene menos canales de los pedidos, se usan los que haya.
    let (left, right) = (pair.0.min(channels - 1), pair.1.min(channels - 1));
    device
        .build_input_stream(
            config,
            move |data: &[T], _| {
                line.set_burst(data.len() / channels);
                for frame in data.chunks_exact(channels) {
                    line.push([f32::from_sample(frame[left]), f32::from_sample(frame[right])]);
                }
            },
            move |error| {
                if fatal(&error) {
                    failed.store(true, Relaxed);
                }
            },
            None,
        )
        .map_err(|e| trf!("No se puede abrir la entrada: {}", reason(e)))
}

fn describe(device: &Device, config: &StreamConfig) -> Opened {
    Opened {
        id: device.id().map_or_else(|_| String::new(), |id| id.to_string()),
        name: name(device),
        sample_rate: config.sample_rate,
        channels: config.channels as usize,
        mode: Mode::Normal,
        frames: match config.buffer_size {
            BufferSize::Fixed(frames) => Some(frames),
            BufferSize::Default => None,
        },
    }
}

/// Va llenando la tarjeta con lo que da `source`.
struct Pump<S, U> {
    source: Arc<Mutex<S>>,
    scratch: Vec<f32>,
    channels: usize,
    rate: f64,
    /// Recibe qué parte del tiempo disponible se ha gastado.
    used: U,
}

impl<S: Source, U: Fn(f32)> Pump<S, U> {
    fn new(source: Arc<Mutex<S>>, channels: usize, rate: u32, used: U) -> Self {
        let channels = channels.max(1);
        Self { source, scratch: vec![0.0; SCRATCH / channels * channels], channels, rate: rate as f64, used }
    }

    /// Da `samples` valores que se oirán dentro de `delay` segundos. `put` recibe cada trozo y dónde va.
    fn run(&mut self, samples: usize, delay: f64, put: &mut dyn FnMut(usize, &[f32])) {
        let started = Instant::now();
        let mut source = self.source.try_lock().ok();
        if let Some(source) = &mut source {
            // Una tarjeta que diga un disparate no debe descolocar el reloj.
            source.set_time(clock::now() + delay.min(0.5));
        }
        for at in (0..samples).step_by(self.scratch.len()) {
            let len = self.scratch.len().min(samples - at);
            let part = &mut self.scratch[..len];
            match &mut source {
                Some(source) => source.fill(part, self.channels),
                None => part.fill(0.0),
            }
            put(at, part);
        }
        let available = (samples / self.channels) as f64 / self.rate;
        (self.used)((started.elapsed().as_secs_f64() / available.max(1e-6)) as f32);
    }
}

/// Pone a sonar `source` en un dispositivo. `used` recibe qué parte del tiempo disponible gasta.
fn open_stream<S: Source>(
    source: &Arc<Mutex<S>>,
    failed: &Arc<AtomicBool>,
    device: &Device,
    frames: Option<u32>,
    mode: Mode,
    used: impl Fn(f32) + Clone + Send + 'static,
) -> Result<(Stream, Opened), String> {
    #[cfg(windows)]
    if mode != Mode::Normal
        && let Ok(id) = device.id()
    {
        let (source, used) = (source.clone(), used.clone());
        let ready = move |deal: crate::direct::Deal| {
            if let Ok(mut source) = source.lock() {
                source.set_rate(deal.rate);
            }
            let mut pump = Pump::new(source, deal.channels, deal.rate, used);
            move |samples: usize, delay: f64, put: &mut dyn FnMut(usize, &[f32])| pump.run(samples, delay, put)
        };
        // Si la tarjeta no lo admite, sigue la salida normal.
        if let Ok((stream, deal)) = crate::direct::open(id.id().to_string(), mode, frames, failed.clone(), ready) {
            let opened = Opened {
                id: id.to_string(),
                name: name(device),
                sample_rate: deal.rate,
                channels: deal.channels,
                mode,
                frames: Some(deal.frames),
            };
            return Ok((Stream::Direct { _stream: stream }, opened));
        }
    }
    #[cfg(not(windows))]
    let _ = mode;

    let supported =
        device.default_output_config().map_err(|e| trf!("El dispositivo de sonido no responde: {}", reason(e)))?;
    let mut config: StreamConfig = supported.config();
    config.buffer_size = buffer_size(frames, supported.buffer_size());
    source.lock().map_err(|_| tr("El motor de audio se ha detenido"))?.set_rate(config.sample_rate);

    let format = supported.sample_format();
    let build = |config: StreamConfig| {
        let used = used.clone();
        by_format!(format, T => build::<T, S>(source, failed, device, config, used))
    };
    // Si la tarjeta rechaza el búfer pedido, se usa el suyo.
    let stream = build(config).or_else(|error| {
        if config.buffer_size == BufferSize::Default {
            return Err(error);
        }
        build(StreamConfig { buffer_size: BufferSize::Default, ..config })
    })?;
    stream.play().map_err(|e| trf!("No se puede iniciar el sonido: {}", reason(e)))?;
    Ok((Stream::Usual { _stream: stream }, describe(device, &config)))
}

fn build<T: SizedSample + FromSample<f32>, S: Source>(
    source: &Arc<Mutex<S>>,
    failed: &Arc<AtomicBool>,
    device: &Device,
    config: StreamConfig,
    used: impl Fn(f32) + Send + 'static,
) -> Result<cpal::Stream, String> {
    let failed = failed.clone();
    let mut pump = Pump::new(source.clone(), config.channels as usize, config.sample_rate, used);
    device
        .build_output_stream(
            config,
            move |out: &mut [T], info| {
                let times = info.timestamp();
                let delay = times.playback.saturating_duration_since(times.callback).as_secs_f64();
                pump.run(out.len(), delay, &mut |at, from| {
                    for (o, v) in out[at..].iter_mut().zip(from) {
                        *o = T::from_sample(*v);
                    }
                });
            },
            move |error| {
                if fatal(&error) {
                    failed.store(true, Relaxed);
                }
            },
            None,
        )
        .map_err(|e| trf!("No se puede abrir el dispositivo de sonido: {}", reason(e)))
}

fn name(device: &Device) -> String {
    device.description().map_or_else(|_| tr("Tarjeta de sonido").into(), |d| d.name().to_string())
}
