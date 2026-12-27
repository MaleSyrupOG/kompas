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
    BufferSize, Device, ErrorKind, FromSample, I24, SampleFormat, SizedSample, StreamConfig,
    SupportedBufferSize, U24,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};

use crate::engine::{Engine, Remote};

/// Muestras que caben en el búfer intermedio; los bloques mayores se trocean.
const SCRATCH: usize = 8192;

#[derive(Clone, PartialEq, Eq, Debug)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
}

/// Lo que se ha conseguido abrir.
#[derive(Clone, Debug)]
pub struct Opened {
    pub name: String,
    pub sample_rate: u32,
    pub channels: usize,
}

enum Running {
    Stream { _stream: cpal::Stream },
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

pub struct Audio {
    /// El hilo de audio solo usa `try_lock`, y nadie más toca el cerrojo mientras
    /// suena: sirve para recuperar el motor al cambiar de tarjeta.
    engine: Arc<Mutex<Engine>>,
    running: Option<Running>,
    failed: Arc<AtomicBool>,
    pub opened: Option<Opened>,
}

impl Audio {
    pub fn new() -> (Self, Remote) {
        let (engine, remote) = Engine::new(48_000);
        let audio = Self {
            engine: Arc::new(Mutex::new(engine)),
            running: None,
            failed: Arc::default(),
            opened: None,
        };
        (audio, remote)
    }

    pub fn devices() -> Vec<DeviceInfo> {
        let Ok(devices) = cpal::default_host().output_devices() else { return Vec::new() };
        devices
            .filter_map(|d| Some(DeviceInfo { id: d.id().ok()?.to_string(), name: name(&d) }))
            .collect()
    }

    /// `true` una sola vez si la tarjeta ha dejado de funcionar (por ejemplo, al desenchufarla).
    pub fn take_failure(&self) -> bool {
        self.failed.swap(false, Relaxed)
    }

    /// Abre una tarjeta (`None` = la predeterminada). Si no puede, deja el motor en silencio.
    pub fn open(&mut self, id: Option<&str>, frames: Option<u32>) -> Result<(), String> {
        self.running = None;
        self.opened = None;
        self.failed = Arc::default();
        let result = self.open_stream(id, frames);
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

    fn open_stream(
        &self,
        id: Option<&str>,
        frames: Option<u32>,
    ) -> Result<(cpal::Stream, Opened), String> {
        let host = cpal::default_host();
        let device = match id {
            None => host.default_output_device(),
            Some(id) => id.parse().ok().and_then(|id| host.device_by_id(&id)),
        }
        .ok_or("No se encuentra la tarjeta de sonido")?;
        let supported = device
            .default_output_config()
            .map_err(|e| format!("La tarjeta de sonido no responde: {e}"))?;

        let mut config: StreamConfig = supported.config();
        config.buffer_size = match (frames, supported.buffer_size()) {
            (Some(n), SupportedBufferSize::Range { min, max }) if *min <= *max => {
                BufferSize::Fixed(n.clamp(*min, *max))
            }
            (Some(n), _) => BufferSize::Fixed(n),
            (None, _) => BufferSize::Default,
        };
        self.engine
            .lock()
            .map_err(|_| "El motor de audio se ha detenido")?
            .set_sample_rate(config.sample_rate);

        let format = supported.sample_format();
        let build = |config: StreamConfig| match format {
            SampleFormat::F32 => self.build::<f32>(&device, config),
            SampleFormat::F64 => self.build::<f64>(&device, config),
            SampleFormat::I8 => self.build::<i8>(&device, config),
            SampleFormat::I16 => self.build::<i16>(&device, config),
            SampleFormat::I24 => self.build::<I24>(&device, config),
            SampleFormat::I32 => self.build::<i32>(&device, config),
            SampleFormat::U8 => self.build::<u8>(&device, config),
            SampleFormat::U16 => self.build::<u16>(&device, config),
            SampleFormat::U24 => self.build::<U24>(&device, config),
            SampleFormat::U32 => self.build::<u32>(&device, config),
            other => Err(format!("Formato de salida no compatible: {other}")),
        };
        // Si la tarjeta rechaza el búfer pedido, se usa el suyo.
        let stream = build(config).or_else(|error| {
            if config.buffer_size == BufferSize::Default {
                return Err(error);
            }
            build(StreamConfig { buffer_size: BufferSize::Default, ..config })
        })?;
        stream.play().map_err(|e| format!("No se puede iniciar el sonido: {e}"))?;
        let opened = Opened {
            name: name(&device),
            sample_rate: config.sample_rate,
            channels: config.channels as usize,
        };
        Ok((stream, opened))
    }

    fn build<T: SizedSample + FromSample<f32>>(
        &self,
        device: &Device,
        config: StreamConfig,
    ) -> Result<cpal::Stream, String> {
        let engine = self.engine.clone();
        let failed = self.failed.clone();
        let channels = config.channels.max(1) as usize;
        let rate = config.sample_rate as f32;
        let mut scratch = vec![0.0f32; SCRATCH / channels * channels];
        device
            .build_output_stream(
                config,
                move |out: &mut [T], _| {
                    let started = Instant::now();
                    let Ok(mut engine) = engine.try_lock() else {
                        out.fill(T::EQUILIBRIUM);
                        return;
                    };
                    for part in out.chunks_mut(scratch.len()) {
                        let buffer = &mut scratch[..part.len()];
                        engine.render(buffer, channels);
                        for (o, v) in part.iter_mut().zip(buffer) {
                            *o = T::from_sample(*v);
                        }
                    }
                    let available = (out.len() / channels) as f32 / rate;
                    let load = &engine.shared().load;
                    let now = started.elapsed().as_secs_f32() / available.max(1e-6);
                    load.set(load.get() * 0.95 + now * 0.05);
                },
                move |error| {
                    if matches!(
                        error.kind(),
                        ErrorKind::DeviceNotAvailable
                            | ErrorKind::StreamInvalidated
                            | ErrorKind::HostUnavailable
                    ) {
                        failed.store(true, Relaxed);
                    }
                },
                None,
            )
            .map_err(|e| format!("No se puede abrir la tarjeta de sonido: {e}"))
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
                    engine.render(&mut buffer, 2);
                }
                next += Duration::from_secs_f64(BLOCK as f64 / 48_000.0);
                std::thread::sleep(next.saturating_duration_since(Instant::now()));
            }
        });
        Running::Silent { stop, thread: Some(thread) }
    }
}

fn name(device: &Device) -> String {
    device.description().map_or_else(|_| "Tarjeta de sonido".into(), |d| d.name().to_string())
}
