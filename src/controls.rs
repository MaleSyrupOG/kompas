//! Recorrido de los mandos: de la posición física (0 a 1) al valor que entiende
//! el motor. La interfaz y las controladoras MIDI deben usar las mismas curvas.

pub fn db(value: f32) -> f32 {
    10f32.powf(value / 20.0)
}

/// Ecualizador: 0 elimina la banda, el centro la deja igual y 1 la sube 6 dB.
pub fn eq(v: f32) -> f32 {
    if v <= 0.5 { (2.0 * v).powi(2) } else { db(6.0 * (2.0 * v - 1.0)) }
}

/// Ganancia de entrada: de -12 a +12 dB, con el centro en 0.
pub fn trim(v: f32) -> f32 {
    db(24.0 * (v - 0.5))
}

/// Volumen: arriba del todo la señal pasa tal cual, abajo hay silencio.
pub fn fader(v: f32) -> f32 {
    v * v
}

/// Tempo: `v` de -1 a 1 y margen en tanto por ciento. Devuelve la velocidad.
pub fn tempo(v: f64, range: f64) -> f64 {
    1.0 + v * range / 100.0
}
