//! La red SCNet (Tong y otros, 2024), que separa el espectro de una canción en batería,
//! bajo, lo demás y voz. Está escrita a partir de su artículo y su código (MIT), y solo
//! hace el camino de ida: usar el modelo, no entrenarlo.
//!
//! Los datos van por filas: frecuencia, canal y tiempo. Así cada banda se calcula por su lado.

use std::sync::Arc;

use rustfft::{Fft, FftPlanner, num_complex::Complex32};

use super::math::{self, LANE, Matrix, Team};
use crate::language::tr;

/// Trozos de tiempo que ve la red de una vez: unos once segundos.
pub const FRAMES: usize = 476;
/// Frecuencias del espectro.
pub const BINS: usize = 2049;
/// Izquierda y derecha, parte real e imaginaria.
pub const INPUTS: usize = 4;
/// Partes que separa: batería, bajo, lo demás y voz.
pub const SOURCES: usize = 4;

/// Canales de cada nivel, de fuera adentro.
const DIMS: [usize; 4] = [INPUTS, 32, 64, 128];
/// Graves, medios y agudos: cuantas más frecuencias altas, más se resumen.
const SHARE: [f64; 2] = [0.175, 0.392];
const STRIDE: [usize; 3] = [1, 4, 16];
const KERNEL: [usize; 3] = [3, 4, 16];
/// Capas de detalle en el tiempo de cada zona.
const DEPTH: [usize; 3] = [3, 2, 1];
const LAYERS: usize = 6;
/// Columnas que se calculan de una vez en las convoluciones.
const BLOCK: usize = 3 * LANE;

/// Datos entre capas.
pub struct Map {
    pub bins: usize,
    pub channels: usize,
    pub frames: usize,
    pub data: Vec<f32>,
}

impl Map {
    pub fn new(bins: usize, channels: usize, frames: usize) -> Self {
        Self { bins, channels, frames, data: vec![0.0; bins * channels * frames] }
    }

    /// Lo que hay en una frecuencia: un canal por fila.
    fn bin(&self, bin: usize) -> &[f32] {
        let size = self.channels * self.frames;
        &self.data[bin * size..][..size]
    }

    fn row(&self, bin: usize, channel: usize) -> &[f32] {
        &self.data[(bin * self.channels + channel) * self.frames..][..self.frames]
    }

    fn size(&self) -> usize {
        self.channels * self.frames
    }
}

/// Lee los pesos en el orden en que se guardaron.
struct Reader<'a> {
    data: &'a [u8],
}

pub const HEADER: &[u8] = b"KOMPAS-SCNET-1\n";

impl Reader<'_> {
    fn bytes(&mut self, count: usize) -> Result<&[u8], String> {
        let (head, rest) = self.data.split_at_checked(count).ok_or(tr("El modelo está incompleto"))?;
        self.data = rest;
        Ok(head)
    }

    /// `rows` filas de `cols` valores. En ocho bits, cada fila trae su escala.
    fn tensor(&mut self, rows: usize, cols: usize) -> Result<Vec<f32>, String> {
        match self.bytes(1)?[0] {
            0 => {
                let raw = self.bytes(rows * cols * 4)?;
                Ok(floats(raw).collect())
            }
            1 => {
                let raw = self.bytes(rows * cols * 2)?;
                Ok(raw.as_chunks().0.iter().map(|b| half(u16::from_le_bytes(*b))).collect())
            }
            2 => {
                let scales = self.bytes(rows * 4)?;
                let scales: Vec<f32> = floats(scales).collect();
                let raw = self.bytes(rows * cols)?;
                Ok(raw.chunks_exact(cols).zip(scales).flat_map(|(row, s)| row.iter().map(move |v| *v as i8 as f32 * s)).collect())
            }
            _ => Err(tr("El modelo no es de esta versión").into()),
        }
    }
}

fn floats(raw: &[u8]) -> impl Iterator<Item = f32> {
    raw.as_chunks().0.iter().map(|b| f32::from_le_bytes(*b))
}

/// Número de dieciséis bits a uno de treinta y dos.
fn half(bits: u16) -> f32 {
    let sign = ((bits & 0x8000) as u32) << 16;
    let (exponent, fraction) = ((bits >> 10) & 0x1f, (bits & 0x3ff) as u32);
    if exponent == 0 {
        return f32::from_bits(sign | (fraction as f32 / 16_777_216.0).to_bits());
    }
    f32::from_bits(sign | (exponent as u32 + 112) << 23 | fraction << 13)
}

/// Iguala el nivel de todo lo que entra y lo ajusta por canal.
struct Norm {
    weight: Vec<f32>,
    bias: Vec<f32>,
}

impl Norm {
    fn read(reader: &mut Reader, channels: usize) -> Result<Self, String> {
        Ok(Self { weight: reader.tensor(1, channels)?, bias: reader.tensor(1, channels)? })
    }

    /// Escala y desplazamiento de cada canal para unos datos con esta suma y esta suma de cuadrados.
    fn factors(&self, sums: [f64; 2], count: usize) -> impl Fn(usize) -> (f32, f32) {
        let mean = sums[0] / count as f64;
        let deviation = (sums[1] / count as f64 - mean * mean + 1e-5).sqrt();
        move |channel| {
            let scale = self.weight[channel] as f64 / deviation;
            (scale as f32, (self.bias[channel] as f64 - mean * scale) as f32)
        }
    }

    fn apply(&self, x: &mut [f32], frames: usize) {
        let mut sums = [0.0; 2];
        math::sums(x, &mut sums);
        let factors = self.factors(sums, x.len());
        for (channel, row) in x.chunks_exact_mut(frames).enumerate() {
            let (scale, offset) = factors(channel);
            math::scale(row, scale, offset);
        }
    }
}

/// Mezcla filas de datos con una matriz: la base de todas las convoluciones.
struct Mixer {
    weights: Matrix,
    bias: Vec<f32>,
}

/// Memoria de trabajo de un hilo.
#[derive(Default)]
struct Scratch {
    input: Vec<f32>,
    output: Vec<f32>,
    layer: [Vec<f32>; 3],
}

fn sized(v: &mut Vec<f32>, size: usize) -> &mut [f32] {
    if v.len() < size {
        v.resize(size, 0.0);
    }
    &mut v[..size]
}

impl Mixer {
    /// Convolución en una sola dirección. Las filas de entrada van canal a canal para cada peso.
    fn read(reader: &mut Reader, inputs: usize, outputs: usize, kernel: usize) -> Result<Self, String> {
        let w = reader.tensor(outputs, inputs * kernel)?;
        let weights =
            Matrix::new(outputs, inputs * kernel, |o, i| w[(o * inputs + i % inputs) * kernel + i / inputs]);
        Ok(Self { weights, bias: reader.tensor(1, outputs)? })
    }

    /// `fill(fila, desde, hueco)` pone en `hueco` los datos de esa fila a partir de `desde`.
    fn run(
        &self,
        (input, output): (&mut Vec<f32>, &mut Vec<f32>),
        out: &mut [f32],
        frames: usize,
        fill: impl Fn(usize, usize, &mut [f32]),
    ) {
        let input = sized(input, self.weights.cols * BLOCK);
        let output = sized(output, self.weights.rows * BLOCK);
        for from in (0..frames).step_by(BLOCK) {
            let count = BLOCK.min(frames - from);
            let width = count.next_multiple_of(LANE);
            for (i, row) in input.chunks_exact_mut(width).take(self.weights.cols).enumerate() {
                row[count..].fill(0.0);
                fill(i, from, &mut row[..count]);
            }
            self.weights.mul(input, output, width);
            for ((row, result), bias) in out.chunks_exact_mut(frames).zip(output.chunks_exact(width)).zip(&self.bias) {
                for (x, y) in row[from..][..count].iter_mut().zip(result) {
                    *x = y + bias;
                }
            }
        }
    }
}

/// Copia una fila desplazada `shift` puestos, con ceros fuera de los bordes.
fn shifted(row: &[f32], from: usize, shift: isize, into: &mut [f32]) {
    let start = from as isize + shift;
    let end = start + into.len() as isize;
    let (first, last) = (start.max(0), end.min(row.len() as isize));
    if start < 0 || end > row.len() as isize {
        into.fill(0.0);
    }
    if first < last {
        into[(first - start) as usize..][..(last - first) as usize].copy_from_slice(&row[first as usize..last as usize]);
    }
}

/// Convolución de tres en el tiempo o de uno, según las columnas.
fn along_time(mixer: &Mixer, work: (&mut Vec<f32>, &mut Vec<f32>), x: &[f32], out: &mut [f32], frames: usize) {
    let channels = x.len() / frames;
    let reach = (mixer.weights.cols / channels / 2) as isize;
    mixer.run(work, out, frames, |i, from, into| {
        shifted(&x[i % channels * frames..][..frames], from, (i / channels) as isize - reach, into);
    });
}

/// Capa que retoca el sonido de una frecuencia mirando un poco antes y después.
struct Detail {
    first: Norm,
    widen: Mixer,
    /// Tres pesos y un desplazamiento por canal.
    each: Vec<([f32; 3], f32)>,
    second: Norm,
    narrow: Mixer,
}

impl Detail {
    fn read(reader: &mut Reader, channels: usize) -> Result<Self, String> {
        let hidden = channels / 4;
        let first = Norm::read(reader, channels)?;
        let widen = Mixer::read(reader, channels, hidden * 2, 3)?;
        let weights = reader.tensor(hidden, 3)?;
        let bias = reader.tensor(1, hidden)?;
        let each = weights.as_chunks().0.iter().copied().zip(bias).collect();
        let second = Norm::read(reader, hidden)?;
        let narrow = Mixer::read(reader, hidden, channels, 1)?;
        Ok(Self { first, widen, each, second, narrow })
    }

    fn apply(&self, x: &mut [f32], frames: usize, scratch: &mut Scratch) {
        let hidden = self.each.len();
        let Scratch { input, output, layer: [whole, wide, thin] } = scratch;
        let whole = sized(whole, x.len());
        whole.copy_from_slice(x);
        self.first.apply(whole, frames);

        let wide = sized(wide, 2 * hidden * frames);
        along_time(&self.widen, (input, output), whole, wide, frames);
        let (kept, gate) = wide.split_at_mut(hidden * frames);
        math::gate(kept, gate);

        let thin = sized(thin, hidden * frames);
        for ((row, source), (weights, bias)) in
            thin.chunks_exact_mut(frames).zip(kept.chunks_exact(frames)).zip(&self.each)
        {
            let last = frames - 1;
            math::blend(&mut row[1..last], [source, &source[1..], &source[2..]], *weights, *bias);
            row[0] = source[0] * weights[1] + source[1] * weights[2] + bias;
            row[last] = source[last - 1] * weights[0] + source[last] * weights[1] + bias;
        }
        self.second.apply(thin, frames);
        math::swish(thin);

        along_time(&self.narrow, (input, output), thin, whole, frames);
        x.iter_mut().zip(whole).for_each(|(x, y)| *x += *y);
    }
}

/// Principio de cada zona de frecuencias, y el final.
fn zones(bins: usize) -> [usize; 4] {
    let at = |share: f64| (bins as f64 * share).ceil() as usize;
    [0, at(SHARE[0]), at(SHARE[0] + SHARE[1]), bins]
}

/// Frecuencias que quedan de cada zona al resumirla.
fn resumed(bins: usize) -> [usize; 3] {
    let edges = zones(bins);
    std::array::from_fn(|i| (edges[i + 1] - edges[i]).div_ceil(STRIDE[i]))
}

struct Encoder {
    /// Resumen de cada zona.
    zones: [Mixer; 3],
    details: [Vec<Detail>; 3],
    around: Around,
}

/// Convolución de tres por tres.
struct Around {
    mixer: Mixer,
    /// La salida trae la mitad de los canales y su compuerta.
    gated: bool,
}

impl Around {
    fn read(reader: &mut Reader, channels: usize) -> Result<Self, String> {
        let w = reader.tensor(channels, channels * 9)?;
        let weights = Matrix::new(channels, channels * 9, |o, i| {
            let (c, bin, time) = (i % channels, i / channels / 3, i / channels % 3);
            w[(o * channels + c) * 9 + bin * 3 + time]
        });
        Ok(Self { mixer: Mixer { weights, bias: reader.tensor(1, channels)? }, gated: false })
    }

    /// La de los decodificadores recibe lo mismo dos veces: basta con sumar los pesos.
    fn read_double(reader: &mut Reader, channels: usize) -> Result<Self, String> {
        let double = channels * 2;
        let w = reader.tensor(double, double * 9)?;
        let weights = Matrix::new(double, channels * 9, |o, i| {
            let (c, bin, time) = (i % channels, i / channels / 3, i / channels % 3);
            let at = |c: usize| w[(o * double + c) * 9 + bin * 3 + time];
            at(c) + at(c + channels)
        });
        Ok(Self { mixer: Mixer { weights, bias: reader.tensor(1, double)? }, gated: true })
    }

    fn apply(&self, x: &Map, team: &Team) -> Map {
        let mut out = Map::new(x.bins, x.channels, x.frames);
        let size = out.size();
        team.each(&mut out.data, size, Scratch::default, |scratch, bin, part| {
            let Scratch { input, output, layer: [wide, ..] } = scratch;
            let fill = |i: usize, from: usize, into: &mut [f32]| {
                let source = (bin + i / x.channels / 3).checked_sub(1).filter(|b| *b < x.bins);
                match source {
                    Some(source) => {
                        shifted(x.row(source, i % x.channels), from, (i / x.channels % 3) as isize - 1, into);
                    }
                    None => into.fill(0.0),
                }
            };
            if self.gated {
                let wide = sized(wide, 2 * size);
                self.mixer.run((input, output), wide, x.frames, fill);
                let (kept, gate) = wide.split_at(size);
                part.copy_from_slice(kept);
                math::gate(part, gate);
            } else {
                self.mixer.run((input, output), part, x.frames, fill);
            }
        });
        out
    }
}

impl Encoder {
    fn read(reader: &mut Reader, inputs: usize, outputs: usize) -> Result<Self, String> {
        let mut zones = Vec::new();
        for kernel in KERNEL {
            zones.push(Mixer::read(reader, inputs, outputs, kernel)?);
        }
        let mut details = Vec::new();
        for depth in DEPTH {
            details.push((0..depth).map(|_| Detail::read(reader, outputs)).collect::<Result<_, _>>()?);
        }
        let around = Around::read(reader, outputs)?;
        let fixed = "tres zonas";
        Ok(Self {
            zones: zones.try_into().ok().expect(fixed),
            details: details.try_into().ok().expect(fixed),
            around,
        })
    }

    /// Devuelve lo resumido y lo que se guarda para reconstruir después.
    fn apply(&self, x: &Map, team: &Team) -> (Map, Map) {
        let (edges, sizes) = (zones(x.bins), resumed(x.bins));
        let outputs = self.zones[0].weights.rows;
        let mut skip = Map::new(sizes.iter().sum(), outputs, x.frames);
        let size = skip.size();
        team.each(&mut skip.data, size, Scratch::default, |scratch, bin, part| {
            let (zone, bin) = locate(bin, sizes);
            let (start, end) = (edges[zone], edges[zone + 1]);
            let (stride, kernel) = (STRIDE[zone], KERNEL[zone]);
            let padding = if stride == 1 { kernel - 1 } else { (stride - (end - start) % stride) % stride };
            let first = (start + bin * stride) as isize - (padding / 2) as isize;
            self.zones[zone].run((&mut scratch.input, &mut scratch.output), part, x.frames, |i, from, into| {
                let source = first + (i / x.channels) as isize;
                if source >= start as isize && source < end as isize {
                    into.copy_from_slice(&x.row(source as usize, i % x.channels)[from..][..into.len()]);
                } else {
                    into.fill(0.0);
                }
            });
            for detail in &self.details[zone] {
                detail.apply(part, x.frames, scratch);
            }
            math::gelu(part);
        });
        (self.around.apply(&skip, team), skip)
    }
}

/// Zona a la que pertenece una fila resumida y su sitio en ella.
fn locate(bin: usize, sizes: [usize; 3]) -> (usize, usize) {
    let [low, mid, _] = sizes;
    if bin < low {
        (0, bin)
    } else if bin < low + mid {
        (1, bin - low)
    } else {
        (2, bin - low - mid)
    }
}

struct Decoder {
    fusion: Around,
    /// Por zona y por fase: qué pesos tocan según la posición dentro del paso.
    zones: [Vec<Mixer>; 3],
    outputs: usize,
}

impl Decoder {
    fn read(reader: &mut Reader, inputs: usize, outputs: usize) -> Result<Self, String> {
        let fusion = Around::read_double(reader, inputs)?;
        let mut zones: [Vec<Mixer>; 3] = Default::default();
        for (zone, (kernel, stride)) in zones.iter_mut().zip(KERNEL.into_iter().zip(STRIDE)) {
            let w = reader.tensor(outputs, inputs * kernel)?;
            let bias = reader.tensor(1, outputs)?;
            let phase = |phase: usize| Mixer {
                weights: Matrix::new(outputs, inputs * (kernel / stride), |o, i| {
                    w[(o * inputs + i % inputs) * kernel + phase + i / inputs * stride]
                }),
                bias: bias.clone(),
            };
            zone.extend((0..stride).map(phase));
        }
        Ok(Self { fusion, zones, outputs })
    }

    fn apply(&self, mut x: Map, skip: Map, bins: usize, team: &Team) -> Map {
        x.data.iter_mut().zip(&skip.data).for_each(|(x, s)| *x += s);
        drop(skip);
        let x = self.fusion.apply(&x, team);
        let (edges, sizes) = (zones(bins), resumed(bins));
        let starts = [0, sizes[0], sizes[0] + sizes[1]];
        let mut out = Map::new(bins, self.outputs, x.frames);
        let size = out.size();
        team.each(&mut out.data, size, Scratch::default, |scratch, bin, part| {
            let zone = (bin >= edges[1]) as usize + (bin >= edges[2]) as usize;
            let (stride, kernel) = (STRIDE[zone], KERNEL[zone]);
            let whole = (sizes[zone] - 1) * stride + kernel;
            let at = bin - edges[zone] + (whole - (edges[zone + 1] - edges[zone])) / 2;
            let work = (&mut scratch.input, &mut scratch.output);
            self.zones[zone][at % stride].run(work, part, x.frames, |i, from, into| {
                let source = (at / stride).checked_sub(i / x.channels).filter(|s| *s < sizes[zone]);
                match source {
                    Some(source) => {
                        let row = x.row(starts[zone] + source, i % x.channels);
                        into.copy_from_slice(&row[from..][..into.len()]);
                    }
                    None => into.fill(0.0),
                }
            });
        });
        out
    }
}

/// Memoria que recorre una secuencia en un sentido.
struct Memory {
    gates: Matrix,
    bias: Vec<f32>,
}

/// Recorre el sonido hacia los dos lados, a lo largo de las frecuencias o del tiempo.
struct Path {
    norm: Norm,
    ways: [Memory; 2],
    join: Mixer,
}

/// Secuencias que se recorren a la vez. A lo largo del tiempo hay menos.
const TOGETHER: [usize; 2] = [BLOCK, LANE];

impl Path {
    fn read(reader: &mut Reader, channels: usize) -> Result<Self, String> {
        let norm = Norm::read(reader, channels)?;
        let mut way = || -> Result<Memory, String> {
            let input = reader.tensor(4 * channels, channels)?;
            let state = reader.tensor(4 * channels, channels)?;
            let gates = Matrix::new(4 * channels, 2 * channels, |row, col| {
                if col < channels { input[row * channels + col] } else { state[row * channels + col - channels] }
            });
            Ok(Memory { gates, bias: reader.tensor(1, 4 * channels)? })
        };
        let ways = [way()?, way()?];
        Ok(Self { norm, ways, join: Mixer::read(reader, 2 * channels, channels, 1)? })
    }

    fn apply(&self, x: Map, along_time: bool, team: &Team) -> Map {
        let channels = x.channels;
        let mut sums = [0.0; 2];
        math::sums(&x.data, &mut sums);
        let factors = self.norm.factors(sums, x.data.len());
        let factors: Vec<(f32, f32)> = (0..channels).map(factors).collect();

        let (steps, batch) = if along_time { (x.frames, x.bins) } else { (x.bins, x.frames) };
        let width = TOGETHER[along_time as usize];
        // Por cada grupo de secuencias y sentido: paso, canal y secuencia.
        let size = steps * channels * width;
        let mut told = vec![0.0f32; batch.div_ceil(width) * 2 * size];
        team.each(&mut told, size, <[Vec<f32>; 3]>::default, |[joint, gates, cell], task, told| {
            let (first, way) = (task / 2 * width, task % 2);
            let count = width.min(batch - first);
            let joint = sized(joint, 2 * channels * width);
            let gates = sized(gates, 4 * channels * width);
            let cell = sized(cell, channels * width);
            joint.fill(0.0);
            cell.fill(0.0);
            for step in 0..steps {
                let step = if way == 0 { step } else { steps - 1 - step };
                for ((c, row), (scale, offset)) in joint.chunks_exact_mut(width).take(channels).enumerate().zip(&factors) {
                    let row = &mut row[..count];
                    if along_time {
                        for (i, v) in row.iter_mut().enumerate() {
                            *v = x.data[((first + i) * channels + c) * x.frames + step] * scale + offset;
                        }
                    } else {
                        for (v, x) in row.iter_mut().zip(&x.row(step, c)[first..]) {
                            *v = x * scale + offset;
                        }
                    }
                }
                let Memory { gates: weights, bias } = &self.ways[way];
                weights.mul(joint, gates, width);
                for (row, bias) in gates.chunks_exact_mut(width).zip(bias) {
                    row.iter_mut().for_each(|v| *v += bias);
                }
                let state = &mut joint[channels * width..];
                math::remember(gates, cell, state);
                told[step * channels * width..][..channels * width].copy_from_slice(state);
            }
        });

        let mut out = x;
        let size = out.size();
        let frames = out.frames;
        team.each(&mut out.data, size, Scratch::default, |scratch, bin, part| {
            let Scratch { input, output, layer: [added, ..] } = scratch;
            let added = sized(added, size);
            let group = steps * channels * width;
            self.join.run((input, output), added, frames, |i, from, into| {
                let (way, channel) = (i / channels, i % channels);
                if along_time {
                    let base = (bin / width * 2 + way) * group + channel * width + bin % width;
                    for (j, v) in into.iter_mut().enumerate() {
                        *v = told[base + (from + j) * channels * width];
                    }
                } else {
                    let base = (from / width * 2 + way) * group + (bin * channels + channel) * width;
                    into.copy_from_slice(&told[base..][..into.len()]);
                }
            });
            part.iter_mut().zip(added).for_each(|(x, y)| *x += *y);
        });
        out
    }
}

/// Pasa del tiempo a sus ritmos y al revés, para que la red vea lo que se repite.
struct Rhythm {
    forward: Arc<dyn Fft<f32>>,
    inverse: Arc<dyn Fft<f32>>,
}

impl Rhythm {
    fn new() -> Self {
        let mut planner = FftPlanner::new();
        Self { forward: planner.plan_fft_forward(FRAMES), inverse: planner.plan_fft_inverse(FRAMES) }
    }

    fn forward(&self, x: &Map, team: &Team) -> Map {
        let half = FRAMES / 2 + 1;
        let mut out = Map::new(x.bins, x.channels * 2, half);
        let size = out.size();
        let gain = 0.5 / (FRAMES as f32).sqrt();
        team.each(&mut out.data, size, Vec::new, |buffer, bin, part| {
            let (real, imaginary) = part.split_at_mut(size / 2);
            // Dos canales de una vez: uno en la parte real y otro en la imaginaria.
            let pairs = real.chunks_exact_mut(2 * half).zip(imaginary.chunks_exact_mut(2 * half));
            for ((real, imaginary), rows) in pairs.zip(x.bin(bin).as_chunks::<{ 2 * FRAMES }>().0) {
                let (a, b) = rows.split_at(FRAMES);
                buffer.clear();
                buffer.extend(a.iter().zip(b).map(|(a, b)| Complex32::new(a * gain, b * gain)));
                self.forward.process(buffer);
                for k in 0..half {
                    let (z, w) = (buffer[k], buffer[(FRAMES - k) % FRAMES].conj());
                    let (a, b) = (z + w, z - w);
                    (real[k], imaginary[k]) = (a.re, a.im);
                    (real[half + k], imaginary[half + k]) = (b.im, -b.re);
                }
            }
        });
        out
    }

    fn inverse(&self, x: &Map, team: &Team) -> Map {
        let half = x.frames;
        let mut out = Map::new(x.bins, x.channels / 2, FRAMES);
        let size = out.size();
        let gain = 1.0 / (FRAMES as f32).sqrt();
        team.each(&mut out.data, size, Vec::new, |buffer, bin, part| {
            let (real, imaginary) = x.bin(bin).split_at(x.size() / 2);
            let pairs = real.chunks_exact(2 * half).zip(imaginary.chunks_exact(2 * half));
            for ((real, imaginary), rows) in pairs.zip(part.as_chunks_mut::<{ 2 * FRAMES }>().0) {
                buffer.clear();
                buffer.resize(FRAMES, Complex32::default());
                for k in 0..half {
                    let edge = k == 0 || k == half - 1;
                    let at = |c: usize| {
                        Complex32::new(real[c * half + k], if edge { 0.0 } else { imaginary[c * half + k] }) * gain
                    };
                    let (a, b) = (at(0), at(1));
                    let i = Complex32::i();
                    buffer[k] = a + b * i;
                    if !edge {
                        buffer[FRAMES - k] = a.conj() + b.conj() * i;
                    }
                }
                self.inverse.process(buffer);
                let (a, b) = rows.split_at_mut(FRAMES);
                for ((a, b), z) in a.iter_mut().zip(b).zip(&*buffer) {
                    (*a, *b) = (z.re, z.im);
                }
            }
        });
        out
    }
}

/// La red completa con sus pesos.
pub struct Net {
    encoders: Vec<Encoder>,
    layers: Vec<[Path; 2]>,
    decoders: Vec<Decoder>,
    rhythm: Rhythm,
}

impl Net {
    pub fn load(data: &[u8]) -> Result<Self, String> {
        let data = data.strip_prefix(HEADER).ok_or(tr("El modelo no es de esta versión"))?;
        let mut reader = Reader { data };
        let r = &mut reader;
        let encoders = DIMS.windows(2).map(|d| Encoder::read(r, d[0], d[1])).collect::<Result<_, _>>()?;
        let layers = (0..LAYERS)
            .map(|i| {
                let channels = DIMS[3] << (i % 2);
                Ok([Path::read(r, channels)?, Path::read(r, channels)?])
            })
            .collect::<Result<_, String>>()?;
        let decoders = (0..3)
            .rev()
            .map(|i| Decoder::read(r, DIMS[i + 1], if i == 0 { INPUTS * SOURCES } else { DIMS[i] }))
            .collect::<Result<_, _>>()?;
        if !reader.data.is_empty() {
            return Err(tr("El modelo no es de esta versión").into());
        }
        Ok(Self { encoders, layers, decoders, rhythm: Rhythm::new() })
    }

    /// Separa un espectro. Cada parte sale con los mismos cuatro canales que la entrada.
    /// Si se pide parar a medias, el resultado no vale.
    pub fn run(&self, spectrum: Map, team: &Team) -> Map {
        assert_eq!((spectrum.bins, spectrum.channels, spectrum.frames), (BINS, INPUTS, FRAMES));
        let mut x = spectrum;
        let mut skips = Vec::new();
        for encoder in &self.encoders {
            let bins = x.bins;
            let (inner, skip) = encoder.apply(&x, team);
            x = inner;
            skips.push((skip, bins));
        }
        for (i, [across, along]) in self.layers.iter().enumerate() {
            x = across.apply(x, false, team);
            x = along.apply(x, true, team);
            x = if i % 2 == 0 { self.rhythm.forward(&x, team) } else { self.rhythm.inverse(&x, team) };
        }
        for decoder in &self.decoders {
            let (skip, bins) = skips.pop().expect("un nivel por decodificador");
            x = decoder.apply(x, skip, bins, team);
        }
        x
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::atomic::AtomicBool, time::Instant};

    use super::*;

    fn stored(path: PathBuf) -> Vec<f32> {
        floats(&std::fs::read(path).unwrap()).collect()
    }

    /// Los archivos los prepara `herramientas/modelo.py --comparar`.
    #[test]
    #[ignore = "necesita lo que da el modelo original"]
    fn igual_que_el_original() {
        let folder = PathBuf::from(std::env::var("KOMPAS_COMPARAR").expect("falta la carpeta"));
        let net = Net::load(&std::fs::read("modelo/scnet.bin").unwrap()).unwrap();
        let data = stored(folder.join("entrada.f32"));
        let start = Instant::now();
        let out = net.run(Map { bins: BINS, channels: INPUTS, frames: FRAMES, data }, &Team::new(&AtomicBool::new(false)));
        let took = start.elapsed().as_secs_f32();
        let (mut error, mut power) = (0.0, 0.0);
        for (ours, theirs) in out.data.iter().zip(stored(folder.join("salida.f32"))) {
            error += (ours - theirs).powi(2) as f64;
            power += theirs.powi(2) as f64;
        }
        let error = 10.0 * (error / power).log10();
        println!("{took:.2} s para once segundos de música, diferencia de {error:.1} dB");
        assert!(error < -70.0);
    }
}
