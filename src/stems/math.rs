//! Cuentas de la red que separa los stems: producto de matrices, curvas y reparto entre
//! núcleos. Es lo único que hace falta para usar el modelo, sin bibliotecas aparte.

use std::{
    num::NonZero,
    sync::{Mutex, atomic::{AtomicBool, Ordering::Relaxed}},
    thread,
};

/// Columnas que se calculan de una vez. Los datos van en filas de un múltiplo de esto.
pub const LANE: usize = 16;
/// Filas de la matriz que se calculan de una vez.
const PANEL: usize = 6;

/// Matriz de pesos, guardada en el orden en que se lee al multiplicar.
pub struct Matrix {
    pub rows: usize,
    pub cols: usize,
    packed: Vec<f32>,
}

impl Matrix {
    pub fn new(rows: usize, cols: usize, at: impl Fn(usize, usize) -> f32) -> Self {
        let mut packed = Vec::with_capacity(rows.next_multiple_of(PANEL) * cols);
        for first in (0..rows).step_by(PANEL) {
            for col in 0..cols {
                packed.extend((first..first + PANEL).map(|row| if row < rows { at(row, col) } else { 0.0 }));
            }
        }
        Self { rows, cols, packed }
    }

    /// `out = self × input`, con `width` columnas por fila en los dos.
    pub fn mul(&self, input: &[f32], out: &mut [f32], width: usize) {
        assert!(width.is_multiple_of(LANE));
        assert!(input.len() >= self.cols * width && out.len() >= self.rows * width);
        for lane in (0..width).step_by(LANE) {
            for (panel, first) in self.packed.chunks_exact(PANEL * self.cols).zip((0..self.rows).step_by(PANEL)) {
                let sums = kernel(panel, &input[lane..], width);
                for (sum, row) in sums.iter().zip(first..self.rows) {
                    out[row * width + lane..][..LANE].copy_from_slice(sum);
                }
            }
        }
    }
}

type Sums = [[f32; LANE]; PANEL];

/// Multiplica seis filas de pesos por dieciséis columnas de datos.
#[inline]
fn kernel(panel: &[f32], input: &[f32], stride: usize) -> Sums {
    #[cfg(target_arch = "x86_64")]
    if modern() {
        // SAFETY: `modern` comprueba que el procesador tiene estas instrucciones.
        return unsafe { kernel_avx2(panel, input, stride) };
    }
    let mut sums = [[0.0; LANE]; PANEL];
    for (weights, row) in panel.as_chunks::<PANEL>().0.iter().zip(input.chunks(stride)) {
        let row: &[f32; LANE] = row[..LANE].try_into().unwrap();
        for (sum, w) in sums.iter_mut().zip(weights) {
            for (s, x) in sum.iter_mut().zip(row) {
                *s += w * x;
            }
        }
    }
    sums
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn kernel_avx2(panel: &[f32], input: &[f32], stride: usize) -> Sums {
    use std::arch::x86_64::*;
    let count = panel.len() / PANEL;
    assert!(count == 0 || input.len() >= (count - 1) * stride + LANE);
    let mut acc = [_mm256_setzero_ps(); 2 * PANEL];
    // SAFETY: se leen `count` grupos de PANEL pesos y `count` filas de LANE datos, dentro
    // de los límites comprobados arriba.
    unsafe {
        let (mut w, mut x) = (panel.as_ptr(), input.as_ptr());
        for _ in 0..count {
            let (low, high) = (_mm256_loadu_ps(x), _mm256_loadu_ps(x.add(8)));
            macro_rules! row {
                ($($r:literal)*) => {$(
                    let k = _mm256_broadcast_ss(&*w.add($r));
                    acc[2 * $r] = _mm256_fmadd_ps(k, low, acc[2 * $r]);
                    acc[2 * $r + 1] = _mm256_fmadd_ps(k, high, acc[2 * $r + 1]);
                )*};
            }
            row!(0 1 2 3 4 5);
            w = w.add(PANEL);
            x = x.wrapping_add(stride);
        }
        let mut sums = [[0.0; LANE]; PANEL];
        for (sum, pair) in sums.iter_mut().zip(acc.as_chunks::<2>().0) {
            _mm256_storeu_ps(sum.as_mut_ptr(), pair[0]);
            _mm256_storeu_ps(sum.as_mut_ptr().add(8), pair[1]);
        }
        sums
    }
}

/// El procesador tiene AVX2 y FMA: casi todos desde 2013.
#[cfg(target_arch = "x86_64")]
#[inline]
fn modern() -> bool {
    is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma")
}

/// Compila la función también para procesadores modernos y elige al llamarla.
macro_rules! quick {
    ($(#[$doc:meta])* $name:ident($($arg:ident: $kind:ty),*) $body:block) => {
        $(#[$doc])*
        pub fn $name($($arg: $kind),*) {
            #[inline(always)]
            fn plain($($arg: $kind),*) $body
            #[cfg(target_arch = "x86_64")]
            {
                #[target_feature(enable = "avx2,fma")]
                fn fast($($arg: $kind),*) {
                    plain($($arg),*)
                }
                if modern() {
                    // SAFETY: `modern` comprueba que el procesador tiene estas instrucciones.
                    return unsafe { fast($($arg),*) };
                }
            }
            plain($($arg),*)
        }
    };
}

/// Exponencial con error relativo de una millonésima. Fuera de ±87 se queda en el extremo.
#[inline(always)]
fn exp(x: f32) -> f32 {
    const ROUND: f32 = 12_582_912.0;
    let x = x.clamp(-87.0, 87.0) * std::f32::consts::LOG2_E;
    let shifted = x + ROUND;
    let f = x - (shifted - ROUND);
    let power = f32::from_bits((shifted.to_bits() << 23).wrapping_add(127 << 23));
    let series = 1.0
        + f * (std::f32::consts::LN_2
            + f * (0.240_226_5 + f * (0.055_504_11 + f * (0.009_618_129 + f * (0.001_333_355_8 + f * 0.000_154_035_3)))));
    series * power
}

#[inline(always)]
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + exp(-x))
}

/// Función de error, con siete cifras (Abramowitz y Stegun, 7.1.26).
#[inline(always)]
fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * a);
    let series = t * (0.254_829_6 + t * (-0.284_496_74 + t * (1.421_413_7 + t * (-1.453_152 + t * 1.061_405_4))));
    (1.0 - series * exp(-a * a)).copysign(x)
}

quick! {
    /// Deja en `x` los valores que la compuerta deja pasar.
    gate(x: &mut [f32], gate: &[f32]) {
        for (x, g) in x.iter_mut().zip(gate) {
            *x *= sigmoid(*g);
        }
    }
}

quick! {
    swish(x: &mut [f32]) {
        for x in x {
            *x *= sigmoid(*x);
        }
    }
}

quick! {
    gelu(x: &mut [f32]) {
        for x in x {
            *x *= 0.5 + 0.5 * erf(*x * std::f32::consts::FRAC_1_SQRT_2);
        }
    }
}

quick! {
    /// Un paso de memoria: `gates` trae las cuatro compuertas seguidas (entrada, olvido,
    /// contenido y salida), y actualiza lo recordado y lo que se dice.
    remember(gates: &[f32], cell: &mut [f32], state: &mut [f32]) {
        let size = cell.len();
        let (input, rest) = gates.split_at(size);
        let (forget, rest) = rest.split_at(size);
        let (content, output) = rest.split_at(size);
        let output = &output[..size];
        let state = &mut state[..size];
        for i in 0..size {
            let c = sigmoid(forget[i]) * cell[i] + sigmoid(input[i]) * (2.0 * sigmoid(2.0 * content[i]) - 1.0);
            cell[i] = c;
            state[i] = sigmoid(output[i]) * (2.0 * sigmoid(2.0 * c) - 1.0);
        }
    }
}

quick! {
    /// `x = x × scale + offset`
    scale(x: &mut [f32], scale: f32, offset: f32) {
        for x in x {
            *x = *x * scale + offset;
        }
    }
}

quick! {
    /// `x = a·left + b·here + c·right + d`, con las tres filas ya desplazadas.
    blend(x: &mut [f32], rows: [&[f32]; 3], k: [f32; 3], offset: f32) {
        let [a, b, c] = rows;
        let count = x.len();
        let (a, b, c) = (&a[..count], &b[..count], &c[..count]);
        for i in 0..count {
            x[i] = a[i] * k[0] + b[i] * k[1] + c[i] * k[2] + offset;
        }
    }
}

quick! {
    /// Suma y suma de cuadrados, en doble precisión por trozos.
    sums(x: &[f32], out: &mut [f64; 2]) {
        for chunk in x.chunks(256) {
            let (mut sum, mut square) = ([0.0f32; LANE], [0.0f32; LANE]);
            let (whole, rest) = chunk.as_chunks::<LANE>();
            for (i, x) in rest.iter().enumerate() {
                sum[i] += x;
                square[i] += x * x;
            }
            for part in whole {
                for i in 0..LANE {
                    sum[i] += part[i];
                    square[i] += part[i] * part[i];
                }
            }
            out[0] += sum.iter().map(|v| *v as f64).sum::<f64>();
            out[1] += square.iter().map(|v| *v as f64).sum::<f64>();
        }
    }
}

/// Reparte el trabajo entre varios núcleos sin estorbar al sonido.
pub struct Team<'a> {
    threads: usize,
    cancel: &'a AtomicBool,
}

impl<'a> Team<'a> {
    /// Usa la mitad de los hilos del procesador: el resto queda para mezclar.
    pub fn new(cancel: &'a AtomicBool) -> Self {
        let available = thread::available_parallelism().map_or(2, NonZero::get);
        Self { threads: available.div_ceil(2), cancel }
    }

    pub fn with(threads: usize, cancel: &'a AtomicBool) -> Self {
        Self { threads, cancel }
    }

    /// Han pedido parar: lo que se calcule ya no vale.
    pub fn cancelled(&self) -> bool {
        self.cancel.load(Relaxed)
    }

    /// Llama a `work` con cada trozo de `size` valores de `out` y su número. Cada núcleo
    /// coge el siguiente trozo al terminar el suyo.
    pub fn each<S>(&self, out: &mut [f32], size: usize, start: impl Fn() -> S + Sync, work: impl Fn(&mut S, usize, &mut [f32]) + Sync) {
        let parts = Mutex::new(out.chunks_mut(size).enumerate());
        let run = || {
            let mut scratch = start();
            while !self.cancelled() {
                let Some((index, part)) = parts.lock().unwrap().next() else { break };
                work(&mut scratch, index, part);
            }
        };
        thread::scope(|scope| {
            for _ in 1..self.threads {
                scope.spawn(|| {
                    step_aside();
                    run();
                });
            }
            run();
        });
    }
}

/// Baja la prioridad de este hilo: si falta procesador, el sonido y la ventana van antes.
pub fn step_aside() {
    #[cfg(windows)]
    {
        unsafe extern "system" {
            fn GetCurrentThread() -> isize;
            fn SetThreadPriority(thread: isize, priority: i32) -> i32;
        }
        const BELOW_NORMAL: i32 = -1;
        // SAFETY: funciones de Windows sin más requisitos; el identificador es el del propio hilo.
        unsafe { SetThreadPriority(GetCurrentThread(), BELOW_NORMAL) };
    }
    #[cfg(target_os = "linux")]
    {
        unsafe extern "C" {
            fn setpriority(which: i32, who: u32, priority: i32) -> i32;
        }
        // SAFETY: 0 y 0 se refieren al hilo que llama; si falla, sigue con la prioridad normal.
        unsafe { setpriority(0, 0, 10) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f64, margin: f64) {
        assert!((a as f64 - b).abs() <= margin, "{a} frente a {b}");
    }

    #[test]
    fn las_curvas_son_exactas() {
        for i in -2000..=2000 {
            let x = i as f32 / 100.0;
            let wide = x as f64;
            let expected = wide.exp();
            close(exp(x), expected, expected * 2e-6);
            close(sigmoid(x), 1.0 / (1.0 + (-wide).exp()), 3e-7);
        }
        // Valores de tablas.
        for (x, y) in [(0.0, 0.0), (0.5, 0.520_499_877_8), (-1.0, -0.842_700_792_9), (2.0, 0.995_322_265)] {
            close(erf(x), y, 4e-7);
        }
        assert_eq!(sigmoid(-1000.0), 1.0 / (1.0 + exp(87.0)));
        assert_eq!(sigmoid(1000.0), 1.0);
    }

    #[test]
    fn multiplica_matrices() {
        let (rows, cols, width) = (17, 5, 32);
        let weight = |r: usize, c: usize| (r * 7 + c * 3) as f32 % 11.0 - 5.0;
        let matrix = Matrix::new(rows, cols, weight);
        let input: Vec<f32> = (0..cols * width).map(|i| (i * 13 % 17) as f32 - 8.0).collect();
        let mut out = vec![0.0; rows * width];
        matrix.mul(&input, &mut out, width);
        for r in 0..rows {
            for x in 0..width {
                let expected: f32 = (0..cols).map(|c| weight(r, c) * input[c * width + x]).sum();
                assert_eq!(out[r * width + x], expected);
            }
        }
    }
}
