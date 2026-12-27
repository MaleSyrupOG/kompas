//! Cambio de tempo sin cambio de tono, con la biblioteca libre Signalsmith Stretch.

use std::ffi::{c_float, c_int, c_void};

unsafe extern "C" {
    fn kompas_stretch_new(channels: c_int, sample_rate: c_float) -> *mut c_void;
    fn kompas_stretch_free(handle: *mut c_void);
    fn kompas_stretch_block(handle: *mut c_void) -> c_int;
    fn kompas_stretch_input_latency(handle: *mut c_void) -> c_int;
    fn kompas_stretch_output_latency(handle: *mut c_void) -> c_int;
    fn kompas_stretch_start(
        handle: *mut c_void,
        input: *const *const c_float,
        count: c_int,
        speed: f64,
    );
    fn kompas_stretch_key(handle: *mut c_void, semitones: f64, limit: c_float);
    fn kompas_stretch_process(
        handle: *mut c_void,
        input: *const *const c_float,
        in_count: c_int,
        output: *const *mut c_float,
        out_count: c_int,
    );
}

/// Audio con los canales separados, como lo pide la biblioteca.
pub type Planar = Vec<Vec<f32>>;

/// Canales que se pueden estirar a la vez.
pub const MOST: usize = 8;

pub struct Stretcher {
    handle: *mut c_void,
    /// Muestras previas que necesita para arrancar.
    pub warmup: usize,
    pub input_latency: usize,
    pub output_latency: usize,
    channels: usize,
    semitones: f64,
    /// Límite de agudos, relativo a la frecuencia de muestreo.
    limit: f32,
}

// La biblioteca no usa estado global ni ligado a un hilo; cada objeto tiene un solo dueño.
unsafe impl Send for Stretcher {}

impl Stretcher {
    /// Los canales que se estiran juntos conservan su relación: al sumarlos suenan como uno.
    pub fn new(channels: usize, sample_rate: f32) -> Self {
        assert!((1..=MOST).contains(&channels));
        // SAFETY: las funciones solo leen el objeto recién creado, que no es nulo.
        unsafe {
            let handle = kompas_stretch_new(channels as c_int, sample_rate);
            assert!(!handle.is_null(), "sin memoria");
            Self {
                handle,
                warmup: kompas_stretch_block(handle) as usize,
                input_latency: kompas_stretch_input_latency(handle) as usize,
                output_latency: kompas_stretch_output_latency(handle) as usize,
                channels,
                semitones: 0.0,
                limit: 8000.0 / sample_rate,
            }
        }
    }

    /// Sube o baja el tono.
    pub fn set_key(&mut self, semitones: f64) {
        if semitones != self.semitones {
            self.semitones = semitones;
            // SAFETY: `handle` es válido mientras exista `self`.
            unsafe { kompas_stretch_key(self.handle, semitones, self.limit) }
        }
    }

    /// Punteros a los canales de `audio`, que deben tener al menos `count` muestras.
    fn channels(&self, audio: &Planar, count: usize) -> [*const f32; MOST] {
        assert!(audio.len() >= self.channels && audio[..self.channels].iter().all(|c| c.len() >= count));
        std::array::from_fn(|i| audio.get(i).map_or(std::ptr::null(), |c| c.as_ptr()))
    }

    /// Empieza de cero con las primeras `count` muestras de `input` como pasado.
    pub fn start(&mut self, input: &Planar, count: usize, speed: f64) {
        let input = self.channels(input, count);
        // SAFETY: los punteros de los canales que usa cubren `count` muestras.
        unsafe { kompas_stretch_start(self.handle, input.as_ptr(), count as c_int, speed) }
    }

    /// Consume `consumed` muestras de `input` y escribe `produced` en `output`.
    pub fn process(&mut self, input: &Planar, consumed: usize, output: &mut Planar, produced: usize) {
        let input = self.channels(input, consumed);
        assert!(output.len() >= self.channels && output[..self.channels].iter().all(|c| c.len() >= produced));
        let mut out = [std::ptr::null_mut(); MOST];
        out.iter_mut().zip(output).for_each(|(p, channel)| *p = channel.as_mut_ptr());
        // SAFETY: los punteros de los canales que usa cubren las muestras indicadas, y
        // entrada y salida no se solapan porque son préstamos distintos.
        unsafe {
            kompas_stretch_process(self.handle, input.as_ptr(), consumed as c_int, out.as_ptr(), produced as c_int);
        }
    }
}

impl Drop for Stretcher {
    fn drop(&mut self) {
        // SAFETY: `handle` viene de `kompas_stretch_new` y solo se libera aquí.
        unsafe { kompas_stretch_free(self.handle) }
    }
}
