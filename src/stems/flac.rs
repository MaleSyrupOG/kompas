//! Escribe archivos FLAC, para guardar los stems sin perder nada y ocupando la mitad.
//!
//! Solo lo necesario: estéreo de dieciséis bits con predictores fijos. Los lee cualquier
//! reproductor, y Kompas mismo con el descodificador de siempre.

/// Muestras por bloque.
const BLOCK: usize = 4096;
/// Los predictores fijos llegan hasta el orden cuatro.
const ORDERS: usize = 5;
const PARTITIONS: u32 = 5;

struct Bits {
    bytes: Vec<u8>,
    pending: u64,
    count: u32,
}

impl Bits {
    fn put(&mut self, value: u64, bits: u32) {
        debug_assert!(bits <= 40 && (bits == 64 || value < 1 << bits));
        self.pending = self.pending << bits | value;
        self.count += bits;
        while self.count >= 8 {
            self.count -= 8;
            self.bytes.push((self.pending >> self.count) as u8);
        }
    }

    fn signed(&mut self, value: i32, bits: u32) {
        self.put(value as u64 & ((1 << bits) - 1), bits);
    }

    /// `value` ceros y un uno.
    fn unary(&mut self, mut value: u32) {
        while value >= 32 {
            self.put(0, 32);
            value -= 32;
        }
        self.put(1, value + 1);
    }

    fn align(&mut self) {
        if self.count > 0 {
            self.put(0, 8 - self.count);
        }
    }
}

fn crc(bytes: &[u8], polynomial: u32, width: u32) -> u32 {
    let top = 1 << (width - 1);
    let mask = (1u32 << width) - 1;
    bytes.iter().fold(0, |crc, byte| {
        let start = crc ^ (*byte as u32) << (width - 8);
        (0..8).fold(start, |c, _| if c & top != 0 { c << 1 ^ polynomial } else { c << 1 } & mask)
    })
}

/// Lo que cuesta guardar unos residuos: parámetro de cada trozo y bits en total.
struct Plan {
    order: usize,
    partitions: u32,
    bits: u64,
}

/// Quita a cada muestra lo que se puede adivinar por las anteriores.
fn residuals(samples: &[i32]) -> [Vec<i32>; ORDERS] {
    let mut all: [Vec<i32>; ORDERS] = Default::default();
    all[0] = samples.to_vec();
    for order in 1..ORDERS {
        let previous = &all[order - 1];
        all[order] = previous.windows(2).map(|w| w[1] - w[0]).collect();
    }
    all
}

/// Junta positivos y negativos en números pequeños sin signo.
fn fold(v: i32) -> u32 {
    (v << 1 ^ v >> 31) as u32
}

/// Mejor parámetro de Rice para unos valores, y los bits que ocupan.
fn rice(values: &[i32]) -> (u32, u64) {
    let sum: u64 = values.iter().map(|v| fold(*v) as u64).sum();
    let count = values.len() as u64;
    let cost = |k: u32| values.iter().map(|v| (fold(*v) >> k) as u64).sum::<u64>() + count * (k as u64 + 1);
    let guess = (sum / count.max(1)).max(1).ilog2();
    (guess.saturating_sub(1)..=guess + 1).map(|k| k.min(14)).map(|k| (k, cost(k))).min_by_key(|(_, bits)| *bits).unwrap()
}

/// Trozos en los que se parten los residuos: el primero pierde los que no se adivinan.
fn pieces(residual: &[i32], order: usize, length: usize, partitions: u32) -> impl Iterator<Item = &[i32]> {
    let size = length >> partitions;
    let (first, rest) = residual.split_at(size - order);
    std::iter::once(first).chain(rest.chunks(size))
}

fn plan(all: &[Vec<i32>; ORDERS], length: usize, depth: u32) -> Plan {
    let order = (0..ORDERS.min(length))
        .min_by_key(|o| all[*o].iter().map(|v| v.unsigned_abs() as u64).sum::<u64>())
        .unwrap_or(0);
    (0..=PARTITIONS)
        .filter(|p| length.is_multiple_of(1 << p) && length >> p > order)
        .map(|partitions| {
            let bits = pieces(&all[order], order, length, partitions).map(|piece| 4 + rice(piece).1).sum::<u64>();
            Plan { order, partitions, bits: bits + order as u64 * depth as u64 }
        })
        .min_by_key(|plan| plan.bits)
        .expect("siempre vale no partir")
}

fn subframe(bits: &mut Bits, samples: &[i32], depth: u32) {
    let every = samples.iter().fold(0, |a, b| a | b);
    if samples.iter().all(|v| *v == samples[0]) {
        bits.put(0, 8);
        bits.signed(samples[0], depth);
        return;
    }
    // Si los últimos bits son siempre cero, no se guardan.
    let wasted = every.trailing_zeros().min(depth - 1);
    let depth = depth - wasted;
    let samples: Vec<i32> = samples.iter().map(|v| v >> wasted).collect();
    let all = residuals(&samples);
    let Plan { order, partitions, .. } = plan(&all, samples.len(), depth);
    bits.put((0b1000 | order as u64) << 1 | (wasted > 0) as u64, 8);
    if wasted > 0 {
        bits.unary(wasted - 1);
    }
    samples[..order].iter().for_each(|v| bits.signed(*v, depth));
    bits.put(partitions as u64, 6);
    for piece in pieces(&all[order], order, samples.len(), partitions) {
        let (k, _) = if piece.is_empty() { (0, 0) } else { rice(piece) };
        bits.put(k as u64, 4);
        for v in piece {
            let v = fold(*v);
            bits.unary(v >> k);
            bits.put((v & ((1 << k) - 1)) as u64, k);
        }
    }
}

/// Número de bloque, escrito como un carácter de UTF-8 alargado.
fn number(bits: &mut Bits, n: u32) {
    if n < 0x80 {
        return bits.put(n as u64, 8);
    }
    let extra = (n.ilog2() - 1) / 5;
    let lead = 0xff00 >> (extra + 1) & 0xff;
    bits.put((lead | n >> (6 * extra)) as u64, 8);
    for i in (0..extra).rev() {
        bits.put((0x80 | n >> (6 * i) & 0x3f) as u64, 8);
    }
}

fn block(frames: &[[i16; 2]], index: u32) -> Vec<u8> {
    let mut bits = Bits { bytes: Vec::with_capacity(frames.len() * 2), pending: 0, count: 0 };
    let left: Vec<i32> = frames.iter().map(|f| f[0] as i32).collect();
    let right: Vec<i32> = frames.iter().map(|f| f[1] as i32).collect();
    let side: Vec<i32> = left.iter().zip(&right).map(|(l, r)| l - r).collect();
    let cost = |samples: &[i32], depth| plan(&residuals(samples), samples.len(), depth).bits;
    let (l, r, s) = (cost(&left, 16), cost(&right, 16), cost(&side, 17));
    // Los dos canales, o uno de ellos y la diferencia.
    let (kind, first, second) = match (l + r, l + s, r + s) {
        (both, a, b) if both <= a && both <= b => (0b0001, (&left, 16), (&right, 16)),
        (_, a, b) if a <= b => (0b1000, (&left, 16), (&side, 17)),
        _ => (0b1001, (&side, 17), (&right, 16)),
    };
    let whole = frames.len() == BLOCK;
    bits.put(0b11_1111_1111_1110 << 2, 16);
    bits.put(if whole { 0b1100 } else { 0b0111 }, 4);
    bits.put(0, 4);
    bits.put(kind, 4);
    bits.put(0b1000, 4);
    number(&mut bits, index);
    if !whole {
        bits.put(frames.len() as u64 - 1, 16);
    }
    let check = crc(&bits.bytes, 0x07, 8);
    bits.put(check as u64, 8);
    subframe(&mut bits, first.0, first.1);
    subframe(&mut bits, second.0, second.1);
    bits.align();
    let check = crc(&bits.bytes, 0x8005, 16);
    bits.put(check as u64, 16);
    bits.bytes
}

/// El archivo completo.
pub fn encode(samples: &[[i16; 2]], sample_rate: u32) -> Vec<u8> {
    let mut head = Bits { bytes: b"fLaC".to_vec(), pending: 0, count: 0 };
    head.put(0x80, 8);
    head.put(34, 24);
    head.put(BLOCK as u64, 16);
    head.put(BLOCK as u64, 16);
    head.put(0, 24);
    head.put(0, 24);
    head.put(sample_rate as u64, 20);
    head.put(1, 3);
    head.put(15, 5);
    head.put(samples.len() as u64, 36);
    (0..4).for_each(|_| head.put(0, 32));
    let mut bytes = head.bytes;
    for (i, frames) in samples.chunks(BLOCK).enumerate() {
        bytes.extend(block(frames, i as u32));
    }
    bytes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::Decoder;

    fn round_trip(name: &str, samples: &[[i16; 2]]) -> usize {
        let path = std::env::temp_dir().join(format!("kompas-flac-{name}-{}.flac", std::process::id()));
        let bytes = encode(samples, 44_100);
        std::fs::write(&path, &bytes).unwrap();
        let mut decoder = Decoder::open(&path).unwrap();
        assert_eq!(decoder.expected, samples.len());
        let mut back = Vec::new();
        while let Some(frames) = decoder.next() {
            back.extend_from_slice(frames);
        }
        std::fs::remove_file(&path).unwrap();
        assert_eq!(decoder.sample_rate, 44_100);
        assert!(back == samples, "{name}: no vuelve igual");
        bytes.len()
    }

    #[test]
    fn vuelve_igual_y_ocupa_menos() {
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as i16
        };
        let tone = |i: usize, hz: f64, level: f64| ((i as f64 * hz * std::f64::consts::TAU / 44_100.0).sin() * level) as i16;
        // Más de 128 bloques, para que el número de bloque ocupe dos bytes, y un final a medias.
        let song: Vec<[i16; 2]> = (0..BLOCK * 140 + 1234).map(|i| [tone(i, 220.0, 9000.0) & !3, tone(i, 331.0, 5000.0) & !3]).collect();
        assert!(round_trip("tono", &song) < song.len() * 4 / 2);
        let loud: Vec<[i16; 2]> = (0..BLOCK * 2 + 1).map(|_| [noise(), noise()]).collect();
        round_trip("ruido", &loud);
        let extremes: Vec<[i16; 2]> = (0..5000).map(|i| if i % 2 == 0 { [i16::MIN, i16::MAX] } else { [i16::MAX, i16::MIN] }).collect();
        round_trip("extremos", &extremes);
        assert!(round_trip("silencio", &vec![[0; 2]; 100_000]) < 1000);
        round_trip("corto", &[[1, -1], [2, 5], [0, 0]]);
    }
}
