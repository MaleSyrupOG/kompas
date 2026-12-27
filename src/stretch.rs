//! Cambio de tempo sin cambio de tono, con la biblioteca libre Signalsmith Stretch.

use std::ffi::{c_float, c_int, c_void};

unsafe extern "C" {
    fn kompas_stretch_new(sample_rate: c_float) -> *mut c_void;
    fn kompas_stretch_free(handle: *mut c_void);
    fn kompas_stretch_block(handle: *mut c_void) -> c_int;
    fn kompas_stretch_input_latency(handle: *mut c_void) -> c_int;
    fn kompas_stretch_output_latency(handle: *mut c_void) -> c_int;
    fn kompas_stretch_start(
        handle: *mut c_void,
        left: *const c_float,
        right: *const c_float,
        count: c_int,
        speed: f64,
    );
    fn kompas_stretch_key(handle: *mut c_void, semitones: f64, limit: c_float);
    fn kompas_stretch_process(
        handle: *mut c_void,
        in_left: *const c_float,
        in_right: *const c_float,
        in_count: c_int,
        out_left: *mut c_float,
        out_right: *mut c_float,
        out_count: c_int,
    );
}

/// Audio estéreo con los canales separados, como lo pide la biblioteca.
pub type Planar = [Vec<f32>; 2];

pub struct Stretcher {
    handle: *mut c_void,
    /// Muestras previas que necesita para arrancar.
    pub warmup: usize,
    pub input_latency: usize,
    pub output_latency: usize,
    semitones: f64,
    /// Límite de agudos, relativo a la frecuencia de muestreo.
    limit: f32,
}

// La biblioteca no usa estado global ni ligado a un hilo; cada objeto tiene un solo dueño.
unsafe impl Send for Stretcher {}

impl Stretcher {
    pub fn new(sample_rate: f32) -> Self {
        // SAFETY: las funciones solo leen el objeto recién creado, que no es nulo.
        unsafe {
            let handle = kompas_stretch_new(sample_rate);
            assert!(!handle.is_null(), "sin memoria");
            Self {
                handle,
                warmup: kompas_stretch_block(handle) as usize,
                input_latency: kompas_stretch_input_latency(handle) as usize,
                output_latency: kompas_stretch_output_latency(handle) as usize,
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

    /// Empieza de cero con las primeras `count` muestras de `input` como pasado.
    pub fn start(&mut self, input: &Planar, count: usize, speed: f64) {
        assert!(count <= input[0].len() && count <= input[1].len());
        // SAFETY: los punteros cubren `count` muestras, comprobado arriba.
        unsafe {
            kompas_stretch_start(self.handle, input[0].as_ptr(), input[1].as_ptr(), count as c_int, speed);
        }
    }

    /// Consume `consumed` muestras de `input` y escribe `produced` en `output`.
    pub fn process(&mut self, input: &Planar, consumed: usize, output: &mut Planar, produced: usize) {
        assert!(consumed <= input[0].len() && consumed <= input[1].len());
        assert!(produced <= output[0].len() && produced <= output[1].len());
        let [left, right] = output;
        // SAFETY: los punteros cubren las muestras indicadas, comprobado arriba, y
        // entrada y salida no se solapan porque son préstamos distintos.
        unsafe {
            kompas_stretch_process(
                self.handle,
                input[0].as_ptr(),
                input[1].as_ptr(),
                consumed as c_int,
                left.as_mut_ptr(),
                right.as_mut_ptr(),
                produced as c_int,
            );
        }
    }
}

impl Drop for Stretcher {
    fn drop(&mut self) {
        // SAFETY: `handle` viene de `kompas_stretch_new` y solo se libera aquí.
        unsafe { kompas_stretch_free(self.handle) }
    }
}
