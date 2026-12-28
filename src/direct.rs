//! Salida directa a la tarjeta de sonido en Windows, con menos retraso que la normal.
//!
//! El modo rápido comparte la tarjeta con los demás programas y pide a Windows bloques más
//! cortos. El exclusivo se queda con la tarjeta: nadie más suena, y nada pasa por el mezclador
//! de Windows. Si la tarjeta no admite uno de los dos, [`crate::audio`] usa la salida normal.

use crate::language::tr;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    #[default]
    Normal,
    Fast,
    Exclusive,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Fast, Self::Exclusive];

    pub fn name(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::Fast => tr("Rápido"),
            Self::Exclusive => tr("Exclusivo"),
        }
    }

    pub fn help(self) -> &'static str {
        match self {
            Self::Normal => tr("El de siempre. Funciona con cualquier tarjeta"),
            Self::Fast => tr("Responde antes a lo que tocas. Los demás programas siguen sonando"),
            Self::Exclusive => tr("Kompas se queda con la tarjeta y los demás programas callan. El más inmediato"),
        }
    }

    /// Nombre en el archivo de ajustes.
    pub fn code(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Fast => "rapido",
            Self::Exclusive => "exclusivo",
        }
    }

    pub fn from_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.code() == code)
    }
}

/// Segundos por bloque cuando no se pide un tamaño: la mitad de lo normal, con margen para no cortarse.
const USUAL: f64 = 0.005;

/// Muestras por bloque en modo rápido: un múltiplo de `step` entre `min` y `max`.
#[cfg_attr(not(windows), allow(dead_code))]
fn period(frames: Option<u32>, rate: u32, step: u32, min: u32, max: u32) -> u32 {
    let wanted = frames.unwrap_or((rate as f64 * USUAL).ceil() as u32);
    wanted.next_multiple_of(step.max(1)).clamp(min, max.max(min))
}

/// Cómo quiere la tarjeta cada muestra.
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Clone, Copy, PartialEq, Debug)]
enum Form {
    F32,
    /// También sirve para 24 bits en un hueco de 32: los ocho de abajo no se usan.
    I32,
    I24,
    I16,
}

#[cfg_attr(not(windows), allow(dead_code))]
impl Form {
    fn bytes(self) -> usize {
        match self {
            Self::F32 | Self::I32 => 4,
            Self::I24 => 3,
            Self::I16 => 2,
        }
    }

    fn write(self, from: &[f32], to: &mut [u8]) {
        let whole = |v: f32| (v.clamp(-1.0, 1.0) as f64 * i32::MAX as f64) as i32;
        for (v, out) in from.iter().zip(to.chunks_exact_mut(self.bytes())) {
            match self {
                Self::F32 => out.copy_from_slice(&v.to_le_bytes()),
                Self::I32 => out.copy_from_slice(&whole(*v).to_le_bytes()),
                Self::I24 => out.copy_from_slice(&whole(*v).to_le_bytes()[1..]),
                Self::I16 => out.copy_from_slice(&((v.clamp(-1.0, 1.0) * 32767.0).round() as i16).to_le_bytes()),
            }
        }
    }
}

#[cfg(windows)]
pub use system::{Deal, Stream, open};

#[cfg(windows)]
mod system {
    use std::{
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering::Relaxed},
            mpsc,
        },
        thread::JoinHandle,
    };

    use windows::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, S_OK, WAIT_OBJECT_0, WAIT_TIMEOUT},
            Media::{
                Audio::{
                    AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED, AUDCLNT_E_UNSUPPORTED_FORMAT, AUDCLNT_SHAREMODE_EXCLUSIVE,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK, IAudioClient, IAudioClient3, IAudioRenderClient, IMMDevice,
                    IMMDeviceEnumerator, MMDeviceEnumerator, WAVE_FORMAT_PCM, WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
                    WAVEFORMATEXTENSIBLE_0,
                },
                KernelStreaming::{KSDATAFORMAT_SUBTYPE_PCM, WAVE_FORMAT_EXTENSIBLE},
                Multimedia::{KSDATAFORMAT_SUBTYPE_IEEE_FLOAT, WAVE_FORMAT_IEEE_FLOAT},
            },
            System::{
                Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize},
                Threading::{
                    AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, CreateEventW, WaitForSingleObject,
                },
            },
        },
        core::{Error, HSTRING, Result, w},
    };

    use super::{Form, Mode, USUAL, period};

    /// Unidades de tiempo de Windows en un segundo.
    const TICKS: f64 = 1e7;
    /// Los dos altavoces de siempre.
    const STEREO: u32 = 3;

    /// Lo que se ha acordado con la tarjeta.
    #[derive(Clone, Copy)]
    pub struct Deal {
        pub rate: u32,
        pub channels: usize,
        /// Muestras por bloque.
        pub frames: u32,
    }

    pub struct Stream {
        stop: Arc<AtomicBool>,
        thread: Option<JoinHandle<()>>,
    }

    impl Drop for Stream {
        fn drop(&mut self) {
            self.stop.store(true, Relaxed);
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
    }

    /// Abre la tarjeta `id`. `ready` prepara el motor para lo acordado y devuelve quien da el sonido:
    /// recibe cuántas muestras hacen falta, cuánto tardarán en oírse y dónde ponerlas.
    pub fn open<F>(
        id: String,
        mode: Mode,
        frames: Option<u32>,
        failed: Arc<AtomicBool>,
        ready: impl FnOnce(Deal) -> F + Send + 'static,
    ) -> std::result::Result<(Stream, Deal), String>
    where
        F: FnMut(usize, f64, &mut dyn FnMut(usize, &[f32])),
    {
        let stop = Arc::new(AtomicBool::new(false));
        let (flag, (tell, answer)) = (stop.clone(), mpsc::channel());
        // Windows quiere que cada hilo use lo que él mismo ha abierto, así que todo pasa en este.
        let thread = std::thread::spawn(move || unsafe {
            let started = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
            match Card::open(&id, mode, frames) {
                Ok(card) => {
                    let mut fill = ready(card.deal);
                    let mut tell = Some(tell);
                    let done = card.play(&flag, &mut fill, || {
                        if let Some(tell) = tell.take() {
                            let _ = tell.send(Ok(card.deal));
                        }
                    });
                    if let Err(error) = done {
                        match tell {
                            Some(tell) => drop(tell.send(Err(error.to_string()))),
                            None => failed.store(true, Relaxed),
                        }
                    }
                }
                Err(error) => drop(tell.send(Err(error.to_string()))),
            }
            if started {
                CoUninitialize();
            }
        });
        let stream = Stream { stop, thread: Some(thread) };
        let deal = answer.recv().map_err(|_| crate::language::tr("La tarjeta no responde"))??;
        Ok((stream, deal))
    }

    struct Card {
        client: IAudioClient,
        render: IAudioRenderClient,
        event: HANDLE,
        form: Form,
        exclusive: bool,
        /// Muestras que caben en la tarjeta.
        room: u32,
        deal: Deal,
    }

    impl Drop for Card {
        fn drop(&mut self) {
            unsafe {
                let _ = self.client.Stop();
                let _ = CloseHandle(self.event);
            }
        }
    }

    impl Card {
        unsafe fn open(id: &str, mode: Mode, frames: Option<u32>) -> Result<Self> {
            unsafe {
                let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
                let device = devices.GetDevice(&HSTRING::from(id))?;
                let (client, form, deal) =
                    if mode == Mode::Exclusive { exclusive(&device, frames)? } else { fast(&device, frames)? };
                let event = CreateEventW(None, false, false, None)?;
                // Desde aquí, si algo falla el aviso se cierra solo.
                let guard = Event(event);
                client.SetEventHandle(event)?;
                let render = client.GetService()?;
                let room = client.GetBufferSize()?;
                std::mem::forget(guard);
                Ok(Self { client, render, event, form, exclusive: mode == Mode::Exclusive, room, deal })
            }
        }

        /// Suena hasta que se pida parar. Avisa con `going` en cuanto la tarjeta se pone en marcha.
        unsafe fn play(
            &self,
            stop: &AtomicBool,
            fill: &mut impl FnMut(usize, f64, &mut dyn FnMut(usize, &[f32])),
            going: impl FnOnce(),
        ) -> Result<()> {
            unsafe {
                let mut index = 0;
                let boost = AvSetMmThreadCharacteristicsW(w!("Pro Audio"), &mut index);
                let result = self.run(stop, fill, going);
                if let Ok(boost) = boost {
                    let _ = AvRevertMmThreadCharacteristics(boost);
                }
                result
            }
        }

        unsafe fn run(
            &self,
            stop: &AtomicBool,
            fill: &mut impl FnMut(usize, f64, &mut dyn FnMut(usize, &[f32])),
            going: impl FnOnce(),
        ) -> Result<()> {
            let Deal { rate, channels, frames } = self.deal;
            let size = self.form.bytes();
            // Compartiendo la tarjeta caben más bloques de los que hacen falta: llenarla solo añade retraso.
            let mut target = if self.exclusive { self.room } else { (frames * 2).min(self.room) };
            let latency = unsafe { self.client.GetStreamLatency().unwrap_or(0) } as f64 / TICKS;
            let latency = if self.exclusive { target as f64 / rate as f64 } else { latency };
            let mut put = |count: u32, ahead: u32| -> Result<()> {
                let samples = count as usize * channels;
                let delay = latency + ahead as f64 / rate as f64;
                unsafe {
                    let data = std::slice::from_raw_parts_mut(self.render.GetBuffer(count)?, samples * size);
                    fill(samples, delay, &mut |at, from| self.form.write(from, &mut data[at * size..]));
                    self.render.ReleaseBuffer(count, 0)
                }
            };
            put(target, 0)?;
            unsafe { self.client.Start()? };
            going();
            let mut misses = 0;
            while !stop.load(Relaxed) {
                match unsafe { WaitForSingleObject(self.event, 500) } {
                    WAIT_OBJECT_0 => misses = 0,
                    WAIT_TIMEOUT if misses < 4 => {
                        misses += 1;
                        continue;
                    }
                    _ => return Err(Error::from_hresult(windows::Win32::Foundation::E_FAIL)),
                }
                if self.exclusive {
                    put(self.room, 0)?;
                } else {
                    let waiting = unsafe { self.client.GetCurrentPadding()? };
                    if waiting == 0 {
                        // Se ha quedado sin sonido: desde ahora, un bloque más de reserva.
                        target = (target + frames).min(self.room);
                    }
                    if waiting < target {
                        put(target - waiting, waiting)?;
                    }
                }
            }
            Ok(())
        }
    }

    /// Cierra el aviso si no llega a usarse.
    struct Event(HANDLE);

    impl Drop for Event {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }

    /// El formato con el que Windows mezcla.
    struct Mix(*mut WAVEFORMATEX);

    impl Mix {
        unsafe fn of(client: &IAudioClient) -> Result<Self> {
            unsafe { client.GetMixFormat().map(Self) }
        }

        fn basic(&self) -> WAVEFORMATEX {
            unsafe { self.0.read_unaligned() }
        }

        fn wide(&self) -> Option<WAVEFORMATEXTENSIBLE> {
            let wide = self.basic().wFormatTag as u32 == WAVE_FORMAT_EXTENSIBLE;
            wide.then(|| unsafe { self.0.cast::<WAVEFORMATEXTENSIBLE>().read_unaligned() })
        }

        fn is_float(&self) -> bool {
            let basic = self.basic();
            let float = match self.wide() {
                Some(wide) => {
                    let kind = wide.SubFormat;
                    kind == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT
                }
                None => basic.wFormatTag as u32 == WAVE_FORMAT_IEEE_FLOAT,
            };
            float && basic.wBitsPerSample == 32
        }
    }

    impl Drop for Mix {
        fn drop(&mut self) {
            unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
        }
    }

    unsafe fn fast(device: &IMMDevice, frames: Option<u32>) -> Result<(IAudioClient, Form, Deal)> {
        unsafe {
            let client: IAudioClient3 = device.Activate(CLSCTX_ALL, None)?;
            let base: IAudioClient = windows::core::Interface::cast(&client)?;
            let mix = Mix::of(&base)?;
            if !mix.is_float() {
                return Err(Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT));
            }
            let (mut usual, mut step, mut min, mut max) = (0, 0, 0, 0);
            client.GetSharedModeEnginePeriod(mix.0, &mut usual, &mut step, &mut min, &mut max)?;
            let basic = mix.basic();
            let frames = period(frames, basic.nSamplesPerSec, step, min, max);
            client.InitializeSharedAudioStream(AUDCLNT_STREAMFLAGS_EVENTCALLBACK, frames, mix.0, None)?;
            let deal = Deal { rate: basic.nSamplesPerSec, channels: basic.nChannels as usize, frames };
            Ok((base, Form::F32, deal))
        }
    }

    unsafe fn exclusive(device: &IMMDevice, frames: Option<u32>) -> Result<(IAudioClient, Form, Deal)> {
        unsafe {
            let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
            let mix = Mix::of(&client)?;
            let basic = mix.basic();
            let (rate, channels) = (basic.nSamplesPerSec, basic.nChannels);
            let mask = mix.wide().map_or(STEREO, |wide| wide.dwChannelMask);
            let (format, form) = [(channels, mask), (2, STEREO)]
                .into_iter()
                .flat_map(|(channels, mask)| [rate, 48_000, 44_100].map(|rate| (channels, mask, rate)))
                .flat_map(|(channels, mask, rate)| formats(channels, mask, rate))
                .find(|(format, _)| client.IsFormatSupported(AUDCLNT_SHAREMODE_EXCLUSIVE, &format.Format, None) == S_OK)
                .ok_or(Error::from_hresult(AUDCLNT_E_UNSUPPORTED_FORMAT))?;
            let basic = format.Format;
            let rate = basic.nSamplesPerSec;

            let mut least = 0;
            client.GetDevicePeriod(None, Some(&mut least))?;
            let wanted = frames.map_or(USUAL, |frames| frames as f64 / rate as f64);
            let length = ((wanted * TICKS).round() as i64).max(least);
            let begin = |client: &IAudioClient, length: i64| {
                let flags = AUDCLNT_STREAMFLAGS_EVENTCALLBACK;
                client.Initialize(AUDCLNT_SHAREMODE_EXCLUSIVE, flags, length, length, &format.Format, None)
            };
            let client = match begin(&client, length) {
                // La tarjeta dice qué tamaño le vale, y hay que volver a empezar con él.
                Err(error) if error.code() == AUDCLNT_E_BUFFER_SIZE_NOT_ALIGNED => {
                    let frames = client.GetBufferSize()?;
                    drop(client);
                    let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
                    begin(&client, (frames as f64 * TICKS / rate as f64).round() as i64)?;
                    client
                }
                result => {
                    result?;
                    client
                }
            };
            let deal = Deal { rate, channels: basic.nChannels as usize, frames: client.GetBufferSize()? };
            Ok((client, form, deal))
        }
    }

    /// Maneras de mandar el sonido, de la mejor a la peor.
    fn formats(channels: u16, mask: u32, rate: u32) -> [(WAVEFORMATEXTENSIBLE, Form); 6] {
        let wide = |form: Form, valid: u16| {
            let bytes = form.bytes() as u16;
            let block = channels * bytes;
            WAVEFORMATEXTENSIBLE {
                Format: WAVEFORMATEX {
                    wFormatTag: WAVE_FORMAT_EXTENSIBLE as u16,
                    nChannels: channels,
                    nSamplesPerSec: rate,
                    nAvgBytesPerSec: rate * block as u32,
                    nBlockAlign: block,
                    wBitsPerSample: bytes * 8,
                    cbSize: (size_of::<WAVEFORMATEXTENSIBLE>() - size_of::<WAVEFORMATEX>()) as u16,
                },
                Samples: WAVEFORMATEXTENSIBLE_0 { wValidBitsPerSample: valid },
                dwChannelMask: mask,
                SubFormat: if form == Form::F32 { KSDATAFORMAT_SUBTYPE_IEEE_FLOAT } else { KSDATAFORMAT_SUBTYPE_PCM },
            }
        };
        // Algunas tarjetas antiguas solo entienden la forma corta.
        let mut plain = wide(Form::I16, 16);
        plain.Format.wFormatTag = WAVE_FORMAT_PCM as u16;
        plain.Format.cbSize = 0;
        [
            (wide(Form::I32, 32), Form::I32),
            (wide(Form::I32, 24), Form::I32),
            (wide(Form::I24, 24), Form::I24),
            (wide(Form::F32, 32), Form::F32),
            (wide(Form::I16, 16), Form::I16),
            (plain, Form::I16),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn el_bloque_es_uno_de_los_que_admite_la_tarjeta() {
        // Una tarjeta corriente a 48 kHz: de 128 a 480, de 32 en 32.
        let ask = |frames| period(frames, 48_000, 32, 128, 480);
        assert_eq!(ask(None), 256);
        assert_eq!(ask(Some(128)), 128);
        assert_eq!(ask(Some(200)), 224);
        assert_eq!(ask(Some(16)), 128);
        assert_eq!(ask(Some(1024)), 480);
        // Una que no sabe ir más rápido.
        assert_eq!(period(Some(128), 48_000, 480, 480, 480), 480);
    }

    #[test]
    fn cada_formato_guarda_la_misma_onda() {
        let wave = [0.0, 0.5, -0.5, 1.0, -1.0, 1.5];
        let read = |form: Form| {
            let mut bytes = vec![0; wave.len() * form.bytes()];
            form.write(&wave, &mut bytes);
            let value = |b: &[u8]| match form {
                Form::F32 => f32::from_le_bytes(b.try_into().unwrap()),
                Form::I32 => i32::from_le_bytes(b.try_into().unwrap()) as f32 / i32::MAX as f32,
                Form::I24 => i32::from_le_bytes([0, b[0], b[1], b[2]]) as f32 / i32::MAX as f32,
                Form::I16 => i16::from_le_bytes(b.try_into().unwrap()) as f32 / 32767.0,
            };
            bytes.chunks_exact(form.bytes()).map(value).collect::<Vec<_>>()
        };
        assert_eq!(read(Form::F32), wave);
        for form in [Form::I32, Form::I24, Form::I16] {
            for (got, want) in read(form).iter().zip([0.0, 0.5, -0.5, 1.0, -1.0, 1.0]) {
                assert!((got - want).abs() < 1e-4, "{form:?}: {got} en vez de {want}");
            }
        }
    }
}
