//! Pruebas del motor completo: se cargan pistas, se mandan órdenes y se mide lo que sale.

use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    f64::consts::PI,
    path::Path,
    sync::{Arc, atomic::Ordering::Relaxed},
    time::Instant,
};

use kompas::{
    controls,
    engine::{Band, Command, DECKS, Engine, Output, Remote, Side},
    track::Track,
};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;

/// Cuenta las reservas de memoria de cada hilo, para comprobar que el motor no hace ninguna.
struct Counting;
thread_local!(static ALLOCATIONS: Cell<usize> = const { Cell::new(0) });
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get() + 1));
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn tone(hz: f64, seconds: f64, rate: u32, level: f64) -> Arc<Track> {
    let samples = (0..(seconds * rate as f64) as usize)
        .map(|i| {
            let v = (2.0 * PI * hz * i as f64 / rate as f64).sin() * level;
            [(v * 32767.0) as i16; 2]
        })
        .collect();
    Arc::new(Track::from_samples("tono", samples, rate))
}

/// Amplitud de una frecuencia dentro de una señal (canal izquierdo).
fn amplitude(audio: &[[f32; 2]], hz: f64) -> f64 {
    let (mut re, mut im, mut total) = (0.0, 0.0, 0.0);
    for (i, s) in audio.iter().enumerate() {
        let window = 0.5 - 0.5 * (2.0 * PI * i as f64 / audio.len() as f64).cos();
        let a = 2.0 * PI * hz * i as f64 / RATE as f64;
        re += s[0] as f64 * window * a.cos();
        im += s[0] as f64 * window * a.sin();
        total += window;
    }
    2.0 * re.hypot(im) / total
}

struct Rig {
    engine: Engine,
    remote: Remote,
}

impl Rig {
    fn new() -> Self {
        let (engine, remote) = Engine::new(RATE);
        Self { engine, remote }
    }

    fn load(&mut self, deck: usize, track: Arc<Track>) {
        self.remote.send(Command::Load { deck, track });
    }

    fn play(&mut self, deck: usize) {
        self.remote.send(Command::Play { deck, on: true });
    }

    fn render_channels(&mut self, seconds: f64, channels: usize) -> Vec<f32> {
        let blocks = (seconds * RATE as f64 / BLOCK as f64).round() as usize;
        let mut out = vec![0.0; blocks * BLOCK * channels];
        for block in out.chunks_mut(BLOCK * channels) {
            self.engine.render(block, channels);
        }
        self.remote.pump();
        out
    }

    fn render(&mut self, seconds: f64) -> Vec<[f32; 2]> {
        self.render_channels(seconds, 2).chunks(2).map(|f| [f[0], f[1]]).collect()
    }

    /// Deja que los mandos lleguen a su sitio y devuelve medio segundo de salida.
    fn settled(&mut self) -> Vec<[f32; 2]> {
        self.render(0.2);
        self.render(0.5)
    }

    fn position(&self, deck: usize) -> f64 {
        self.remote.shared.decks[deck].position.get()
    }

    fn playing(&self, deck: usize) -> bool {
        self.remote.shared.decks[deck].playing.load(Relaxed)
    }
}

fn near(value: f64, expected: f64, tolerance: f64) {
    assert!((value - expected).abs() <= tolerance, "se esperaba {expected} y ha salido {value}");
}

#[test]
fn mezcla_dos_pistas_y_el_crossfader_las_reparte() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 20.0, 44_100, 0.4));
    rig.load(1, tone(1000.0, 20.0, 48_000, 0.4));
    rig.play(0);
    rig.play(1);

    let half = 0.4 * std::f64::consts::FRAC_1_SQRT_2;
    let both = rig.settled();
    near(amplitude(&both, 220.0), half, 0.01);
    near(amplitude(&both, 1000.0), half, 0.01);

    rig.remote.send(Command::Crossfader(0.0));
    let left = rig.settled();
    near(amplitude(&left, 220.0), 0.4, 0.01);
    near(amplitude(&left, 1000.0), 0.0, 1e-4);

    rig.remote.send(Command::Crossfader(1.0));
    let right = rig.settled();
    near(amplitude(&right, 220.0), 0.0, 1e-4);
    near(amplitude(&right, 1000.0), 0.4, 0.01);
}

#[test]
fn suenan_cuatro_platos_a_la_vez() {
    let mut rig = Rig::new();
    let tones = [150.0, 500.0, 1500.0, 5000.0];
    for (deck, hz) in tones.into_iter().enumerate() {
        rig.load(deck, tone(hz, 10.0, 44_100, 0.2));
        rig.remote.send(Command::Assign { deck, side: Side::Thru });
        rig.play(deck);
    }
    let out = rig.settled();
    for hz in tones {
        near(amplitude(&out, hz), 0.2, 0.01);
    }
}

#[test]
fn los_volumenes_son_independientes() {
    let mut rig = Rig::new();
    for (deck, hz) in [(0, 220.0), (2, 1000.0)] {
        rig.load(deck, tone(hz, 10.0, RATE, 0.4));
        rig.remote.send(Command::Assign { deck, side: Side::Thru });
        rig.play(deck);
    }
    rig.remote.send(Command::Volume { deck: 0, gain: controls::fader(0.0) });
    rig.remote.send(Command::Volume { deck: 2, gain: 0.5 });
    let out = rig.settled();
    near(amplitude(&out, 220.0), 0.0, 1e-4);
    near(amplitude(&out, 1000.0), 0.2, 0.005);
}

#[test]
fn el_tempo_cambia_la_velocidad() {
    let mut rig = Rig::new();
    rig.load(0, tone(1000.0, 20.0, 44_100, 0.5));
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Tempo { deck: 0, ratio: controls::tempo(1.0, 8.0) });
    rig.play(0);
    let out = rig.settled();
    near(amplitude(&out, 1080.0), 0.5, 0.01);
    near(amplitude(&out, 1000.0), 0.0, 0.005);
    near(rig.position(0), 0.7 * 44_100.0 * 1.08, 1.0);
}

#[test]
fn convertir_la_frecuencia_de_muestreo_no_ensucia() {
    let mut rig = Rig::new();
    rig.load(0, tone(1000.0, 5.0, 44_100, 0.5));
    rig.remote.send(Command::Crossfader(0.0));
    rig.play(0);
    let out = rig.settled();
    let level = amplitude(&out, 1000.0);
    let power: f64 = out.iter().map(|s| (s[0] as f64).powi(2)).sum::<f64>() / out.len() as f64;
    let residue = (power - level * level / 2.0).max(0.0);
    let db = 10.0 * (residue / power).max(1e-12).log10();
    assert!(db < -60.0, "ruido y distorsión: {db:.1} dB");
}

#[test]
fn el_ecualizador_es_plano_en_el_centro_y_elimina_cada_banda() {
    let bands = [(Band::Low, 60.0), (Band::Mid, 750.0), (Band::High, 9000.0)];
    let mut rig = Rig::new();
    rig.remote.send(Command::Crossfader(0.0));
    for hz in [40.0, 100.0, 220.0, 750.0, 2600.0, 6000.0, 15_000.0] {
        rig.load(0, tone(hz, 3.0, RATE, 0.5));
        rig.play(0);
        near(amplitude(&rig.settled(), hz), 0.5, 0.01);
    }
    for (band, hz) in bands {
        rig.load(0, tone(hz, 6.0, RATE, 0.5));
        rig.play(0);
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(0.0) });
        let cut = amplitude(&rig.settled(), hz);
        assert!(cut < 0.01, "{band:?} deja pasar {cut}");
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(1.0) });
        near(amplitude(&rig.settled(), hz), 0.5 * controls::db(6.0) as f64, 0.03);
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(0.5) });
        near(amplitude(&rig.settled(), hz), 0.5, 0.01);
    }
}

#[test]
fn el_boton_cue_se_comporta_como_en_un_plato() {
    let mut rig = Rig::new();
    rig.load(0, tone(440.0, 20.0, RATE, 0.5));
    let cue = |down| Command::Cue { deck: 0, down };

    // Parado fuera del punto: lo fija.
    rig.remote.send(Command::Seek { deck: 0, frame: 48_000.0 });
    rig.remote.send(cue(true));
    rig.remote.send(cue(false));
    rig.render(0.05);
    assert!(!rig.playing(0));
    near(rig.remote.shared.decks[0].cue.get(), 48_000.0, 0.0);

    // Parado en el punto: suena mientras se mantiene y vuelve al soltar.
    rig.remote.send(cue(true));
    rig.render(0.5);
    assert!(rig.playing(0));
    near(rig.position(0), 72_000.0, 1.0);
    rig.remote.send(cue(false));
    rig.render(0.05);
    assert!(!rig.playing(0));
    near(rig.position(0), 48_000.0, 0.0);

    // CUE mantenido y después PLAY: sigue sonando al soltar.
    rig.remote.send(cue(true));
    rig.render(0.1);
    rig.play(0);
    rig.remote.send(cue(false));
    rig.render(0.1);
    assert!(rig.playing(0));

    // Sonando: vuelve al punto y para.
    rig.remote.send(cue(true));
    rig.remote.send(cue(false));
    rig.render(0.1);
    assert!(!rig.playing(0));
    near(rig.position(0), 48_000.0, 0.0);
}

#[test]
fn parar_saltar_y_mover_mandos_no_da_chasquidos() {
    let mut rig = Rig::new();
    rig.load(0, tone(100.0, 20.0, RATE, 0.5));
    rig.remote.send(Command::Crossfader(0.0));
    rig.play(0);
    let mut out = rig.render(0.2);
    let steady = |a: &[[f32; 2]]| {
        a.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0f32, f32::max)
    };
    let normal = steady(&out);
    // 48 120 cae a un cuarto de ciclo: el salto sin fundido sería el peor posible.
    rig.remote.send(Command::Seek { deck: 0, frame: 48_120.0 });
    out.extend(rig.render(0.1));
    rig.remote.send(Command::Volume { deck: 0, gain: 0.0 });
    out.extend(rig.render(0.1));
    rig.remote.send(Command::Volume { deck: 0, gain: 1.0 });
    out.extend(rig.render(0.1125));
    rig.remote.send(Command::Play { deck: 0, on: false });
    out.extend(rig.render(0.1));
    let worst = steady(&out);
    assert!(worst < normal * 3.0, "escalón de {worst}, y lo normal es {normal}");
    assert!(out[out.len() - 100..].iter().all(|s| s[0].abs() < 1e-4));
}

#[test]
fn el_limitador_evita_la_saturacion() {
    let mut rig = Rig::new();
    for deck in 0..DECKS {
        rig.load(deck, tone(200.0 + 130.0 * deck as f64, 5.0, RATE, 0.95));
        rig.remote.send(Command::Assign { deck, side: Side::Thru });
        rig.play(deck);
    }
    let out = rig.settled();
    let peak = out.iter().flatten().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!(peak <= 0.971, "pico de {peak}");
    assert!(rig.remote.shared.limiter.get() < 0.9);
}

#[test]
fn los_auriculares_salen_aparte() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 10.0, RATE, 0.4));
    rig.load(1, tone(1000.0, 10.0, RATE, 0.4));
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Monitor { deck: 1, on: true });
    rig.play(0);
    rig.play(1);
    rig.render(0.2);

    let out = rig.render_channels(0.5, 4);
    let pair = |from: usize| -> Vec<[f32; 2]> {
        out.chunks(4).map(|f| [f[from], f[from + 1]]).collect()
    };
    near(amplitude(&pair(0), 220.0), 0.4, 0.01);
    near(amplitude(&pair(0), 1000.0), 0.0, 1e-4);
    near(amplitude(&pair(2), 220.0), 0.0, 1e-4);
    near(amplitude(&pair(2), 1000.0), 0.4, 0.01);

    rig.remote.send(Command::Output(Output::Split));
    let split = rig.settled();
    let right: Vec<[f32; 2]> = split.iter().map(|s| [s[1]; 2]).collect();
    near(amplitude(&split, 220.0), 0.4, 0.01);
    near(amplitude(&split, 1000.0), 0.0, 1e-4);
    near(amplitude(&right, 1000.0), 0.4, 0.01);
}

#[test]
fn la_pista_se_para_al_acabar() {
    let mut rig = Rig::new();
    rig.load(0, tone(440.0, 0.3, RATE, 0.5));
    rig.play(0);
    let out = rig.render(1.0);
    assert!(!rig.playing(0));
    near(rig.position(0), 0.3 * RATE as f64, 1.0);
    assert!(out[RATE as usize / 2..].iter().flatten().all(|v| v.abs() < 1e-4));
}

#[test]
fn el_hilo_de_audio_no_reserva_ni_libera_memoria() {
    let mut rig = Rig::new();
    let mut out = vec![0.0; BLOCK * 2];
    let old: Vec<_> = (0..DECKS).map(|_| tone(300.0, 2.0, 44_100, 0.5)).collect();
    let new: Vec<_> = (0..DECKS).map(|_| tone(600.0, 2.0, 44_100, 0.5)).collect();
    for (deck, track) in old.into_iter().enumerate() {
        rig.load(deck, track);
        rig.play(deck);
    }
    // La segunda carga desaloja la primera pista, que ya no tiene otro dueño.
    let mut measured = 0;
    let mut run = |engine: &mut Engine| {
        let before = ALLOCATIONS.get();
        engine.render(&mut out, 2);
        measured += ALLOCATIONS.get() - before;
    };
    run(&mut rig.engine);
    for (deck, track) in new.into_iter().enumerate() {
        rig.load(deck, track);
        rig.play(deck);
        rig.remote.send(Command::Seek { deck, frame: 1000.0 });
        rig.remote.send(Command::Cue { deck, down: true });
    }
    for _ in 0..50 {
        run(&mut rig.engine);
    }
    assert_eq!(measured, 0);
}

#[test]
fn lee_los_formatos_habituales() {
    for ext in ["mp3", "wav", "flac", "m4a", "ogg", "aiff"] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/datos/tono").with_extension(ext);
        let track = Track::load(&path).unwrap_or_else(|e| panic!("{ext}: {e}"));
        assert_eq!(track.sample_rate, 44_100, "{ext}");
        // symphonia 0.6.1 no entrega las etiquetas de los WAV: ahí vale el nombre del archivo.
        assert_eq!(track.title, if ext == "wav" { "tono" } else { "Tono de prueba" }, "{ext}");
        near(track.seconds(), 1.0, 0.08);

        let mut rig = Rig::new();
        rig.load(0, track);
        rig.remote.send(Command::Crossfader(0.0));
        rig.play(0);
        rig.render(0.2);
        // Nivel de los archivos de prueba, medido aparte con ffmpeg.
        near(amplitude(&rig.render(0.5), 440.0), 0.088, 0.005);
    }
}

#[test]
fn un_archivo_que_no_es_audio_da_un_error_claro() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    assert!(Track::load(&path).is_err());
    assert!(Track::load(Path::new("no-existe.mp3")).is_err());
}

/// Cuánto procesador gasta mezclar cuatro platos. `cargo test --release -- --ignored --nocapture`
#[test]
#[ignore = "medición, no comprobación"]
fn rendimiento() {
    let mut rig = Rig::new();
    for deck in 0..DECKS {
        rig.load(deck, tone(300.0, 40.0, 44_100, 0.2));
        rig.remote.send(Command::Tempo { deck, ratio: 1.03 });
        rig.play(deck);
    }
    let started = Instant::now();
    rig.render(30.0);
    let used = started.elapsed().as_secs_f64() / 30.0 * 100.0;
    println!("Cuatro platos: {used:.2} % de un núcleo");
}
