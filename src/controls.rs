//! Recorrido de los mandos: de la posición física (0 a 1) al valor que entiende
//! el motor. La interfaz y las controladoras MIDI deben usar las mismas curvas.

use crate::eq::EqModel;

pub fn db(value: f32) -> f32 {
    10f32.powf(value / 20.0)
}

/// Ecualizador: el centro deja la banda igual y 1 la sube 6 dB. 0 la elimina, salvo en el
/// modelo suave, que la deja en -26 dB y sube hasta 9.
pub fn eq(model: EqModel, v: f32) -> f32 {
    let turn = 2.0 * v - 1.0;
    match (model, turn > 0.0) {
        (EqModel::Soft, true) => db(9.0 * turn),
        (EqModel::Soft, false) => db(26.0 * turn),
        (_, true) => db(6.0 * turn),
        (_, false) => (2.0 * v).powi(2),
    }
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
