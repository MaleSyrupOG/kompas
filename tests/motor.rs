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
    clock::Follower,
    controls,
    drums::{DrumControls, pattern},
    fx::{CHANNEL, Kind, Mode, SlotControls, UnitControls},
    eq::EqModel,
    engine::{Band, Command, DECKS, Engine, Output, Remote, Side, Tape},
    grid::{Grid, Marker},
    looper::{Reel, Source, Stage},
    kits::{self, KITS, Role},
    parts::PartControls,
    phones,
    preview::Sound,
    recorder::Recorder,
    remix::{self, CELLS, ColumnControls, Play, Shot},
    sequence::{self, Sequence, Step},
    stems::{PARTS, Stems},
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
        self.remote.send(Command::Load { deck, track, grid: None });
    }

    fn load_with_grid(&mut self, deck: usize, track: Arc<Track>, grid: &Grid) {
        self.remote.send(Command::Load { deck, track, grid: Some(Arc::new(grid.clone())) });
    }

    fn tempo(&self, deck: usize) -> f64 {
        self.remote.shared.decks[deck].tempo.get()
    }

    fn sync(&mut self, deck: usize) {
        self.remote.send(Command::Sync { deck, on: true });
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
    rig.remote.send(Command::Keylock { deck: 0, on: false });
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
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(EqModel::Total, 0.0) });
        let cut = amplitude(&rig.settled(), hz);
        assert!(cut < 0.01, "{band:?} deja pasar {cut}");
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(EqModel::Total, 1.0) });
        near(amplitude(&rig.settled(), hz), 0.5 * controls::db(6.0) as f64, 0.03);
        rig.remote.send(Command::Eq { deck: 0, band, gain: controls::eq(EqModel::Total, 0.5) });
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
    let (frames, _queue) = rtrb::RingBuffer::new(48_000);
    let (line, _receiver) = phones::line(RATE);
    let mut line = Some(line);
    let mut inputs = [44_100, 48_000].map(|rate| Some(Box::new(phones::line(rate).1)));
    let mut previews = [preview_of(700.0, 1.0, 44_100), preview_of(800.0, 1.0, 48_000)].map(Some);
    let mut tape = Some(Tape { frames, lost: Arc::default() });
    let mut stems = [0; DECKS].map(|_| Some(in_parts(2.0, 44_100).1));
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
    let mut remixed = remix_session().into_iter();
    for step in 0..76 {
        for deck in 0..DECKS {
            rig.remote.send(match step {
                5 => Command::Trigger { deck, frame: 9000.0, end: None },
                6 => Command::Play { deck, on: true },
                10 => Command::Loop { deck, beats: Some(0.25) },
                15 => Command::Key { deck, semitones: 3.0 },
                20 => Command::Reverse { deck, on: true },
                25 => Command::Jump { deck, beats: 1.0 },
                30 => Command::Reverse { deck, on: false },
                35 => Command::Loop { deck, beats: None },
                40 => Command::Filter { deck, amount: 0.5 },
                17 => Command::Stems { deck, stems: stems[deck].take().unwrap() },
                18 => Command::Part { deck, part: deck, controls: MUTED },
                41 => Command::Part { deck, part: 3, controls: PartControls { send: 0.5, filter: 0.3, filter_on: true, ..MUTED } },
                55 => Command::Part { deck, part: deck, controls: PartControls::default() },
                42 => Command::FxAssign { deck, unit: deck % 2, on: true },
                43 => Command::Fx { unit: 0, controls: unit(Kind::Roll, 0.5) },
                44 => Command::Fx { unit: 1, controls: unit(Kind::Reverb, 0.9) },
                45 => Command::CuePlay { deck, down: true },
                50 => Command::CuePlay { deck, down: false },
                51 => Command::ChannelFx { deck, kind: CHANNEL[deck * 2 + 1] },
                52 => Command::Boost(4.0),
                53 => Command::ChannelFx { deck, kind: CHANNEL[deck * 2] },
                46 => Command::Drums { unit: deck % 2, controls: drums(Role::Ride, u16::MAX) },
                54 if deck == 0 => Command::Record(Some(tape.take().unwrap())),
                58 if deck == 0 => Command::Record(None),
                59..=75 => remixed.next().unwrap(),
                12 if deck == 0 => Command::Phones(line.take()),
                13 | 22 if deck < 2 => Command::Preview(previews[deck].take()),
                16 if deck == 0 => Command::PreviewSeek(20_000.0),
                48 if deck == 0 => Command::Phones(None),
                3 | 47 if deck < 2 && inputs[deck].is_some() => Command::LiveInput(inputs[deck].take()),
                49 if deck == 0 => Command::LiveInput(None),
                _ => continue,
            });
        }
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

/// Pista con un golpe seco en cada tiempo de su rejilla.
fn clicks(grid: &Grid, seconds: f64, rate: u32, hz: f64) -> Arc<Track> {
    let mut samples = vec![[0i16; 2]; (seconds * rate as f64) as usize];
    let mut beat = grid.beat_at(0.0).ceil();
    while grid.frame_at(beat) < samples.len() as f64 {
        let start = grid.frame_at(beat).round().max(0.0) as usize;
        for i in 0..(rate as usize / 50) {
            let t = i as f64 / rate as f64;
            let v = (2.0 * PI * hz * t).sin() * (-t * 200.0).exp() * 0.8;
            if let Some(s) = samples.get_mut(start + i) {
                *s = [(v * 32767.0) as i16; 2];
            }
        }
        beat += 1.0;
    }
    Arc::new(Track::from_samples("golpes", samples, rate))
}

fn grid(bpm: f64, first: f64, rate: u32) -> Grid {
    Grid::constant(first * rate as f64, 60.0 / bpm * rate as f64)
}

/// Segundos en los que empieza cada golpe de una señal.
fn hits(audio: &[[f32; 2]]) -> Vec<f64> {
    let mut found: Vec<f64> = Vec::new();
    for (i, s) in audio.iter().enumerate() {
        let t = i as f64 / RATE as f64;
        if s[0].abs() > 0.12 && found.last().is_none_or(|last| t - last > 0.15) {
            found.push(t);
        }
    }
    found
}

#[test]
fn cambiar_el_tempo_conserva_el_tono() {
    for ratio in [0.92, 1.08, 1.4] {
        let mut rig = Rig::new();
        rig.load(0, tone(1000.0, 20.0, 44_100, 0.5));
        rig.remote.send(Command::Crossfader(0.0));
        rig.remote.send(Command::Tempo { deck: 0, ratio });
        rig.play(0);
        let out = rig.settled();
        near(amplitude(&out, 1000.0), 0.5, 0.02);
        near(amplitude(&out, 1000.0 * ratio), 0.0, 0.01);
        near(rig.position(0), 0.7 * 44_100.0 * ratio, 1.0);
    }
}

#[test]
fn conservar_el_tono_no_retrasa_los_golpes() {
    for ratio in [0.9, 1.06] {
        let grid = grid(120.0, 0.0, 44_100);
        let mut rig = Rig::new();
        rig.load(0, clicks(&grid, 20.0, 44_100, 1500.0));
        rig.remote.send(Command::Crossfader(0.0));
        rig.remote.send(Command::Tempo { deck: 0, ratio });
        rig.play(0);
        let times = hits(&rig.render(6.0));
        for (i, t) in times.iter().enumerate() {
            near(*t, i as f64 * 0.5 / ratio, 0.004);
        }
        assert!(times.len() >= 10, "solo {} golpes", times.len());
        // Tras un salto, el primer golpe también llega entero y a su hora.
        rig.remote.send(Command::Seek { deck: 0, frame: 44_100.0 * 9.9 });
        near(hits(&rig.render(0.4))[0], 0.1 / ratio, 0.004);
    }
}

#[test]
fn sincronizar_iguala_el_tempo_y_junta_los_golpes() {
    // Distinto BPM, distinto primer golpe, distinta frecuencia de muestreo.
    let (a, b) = (grid(124.0, 0.30, 44_100), grid(128.0, 0.11, 48_000));
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&a, 100.0, 44_100, 800.0), &a);
    rig.load_with_grid(1, clicks(&b, 100.0, 48_000, 2000.0), &b);
    rig.remote.send(Command::Tempo { deck: 0, ratio: 1.02 });
    rig.play(0);
    rig.render(3.21);
    rig.sync(1);
    rig.play(1);
    rig.render(60.0);
    assert_eq!(rig.remote.shared.master.load(Relaxed), 0);
    near(rig.tempo(1), 124.0 * 1.02 / 128.0, 1e-9);

    // Se oye cada plato por separado: los golpes deben caer a la vez.
    let mut heard = |side: f32| {
        rig.remote.send(Command::Crossfader(side));
        let start = rig.position(0);
        rig.render(0.2);
        let t0 = (rig.position(0) - start) / 44_100.0 / 1.02;
        let base = a.beat_at(rig.position(0));
        let beat = 60.0 / (124.0 * 1.02);
        assert!(t0 > 0.0);
        let times = hits(&rig.render(4.0));
        times.iter().map(|t| base + t / beat).map(|b| b - b.round()).collect::<Vec<f64>>()
    };
    for side in [0.0, 1.0] {
        for error in heard(side).iter().skip(1) {
            near(*error, 0.0, 0.01);
        }
    }
}

#[test]
fn un_tema_a_la_mitad_de_bpm_encaja_sin_forzarlo() {
    let (a, b) = (grid(174.0, 0.0, RATE), grid(86.0, 0.2, RATE));
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&a, 60.0, RATE, 800.0), &a);
    rig.load_with_grid(1, clicks(&b, 60.0, RATE, 800.0), &b);
    rig.play(0);
    rig.sync(1);
    rig.play(1);
    rig.render(10.0);
    near(rig.tempo(1), 87.0 / 86.0, 1e-9);
    let error = b.beat_at(rig.position(1)) - a.beat_at(rig.position(0)) / 2.0;
    near((error * 2.0).round() / 2.0, error, 0.005);
}

#[test]
fn el_empujon_deja_el_desfase_que_eliges_y_el_salto_no_lo_pierde() {
    let g = grid(120.0, 0.0, RATE);
    let mut rig = Rig::new();
    for deck in 0..2 {
        rig.load_with_grid(deck, clicks(&g, 60.0, RATE, 800.0), &g);
    }
    rig.play(0);
    rig.sync(1);
    rig.play(1);
    rig.render(1.0);
    let phase = |rig: &Rig| rig.remote.shared.decks[1].phase.get() as f64;
    near(phase(&rig), 0.0, 0.003);
    rig.remote.send(Command::Nudge { deck: 1, amount: 0.03 });
    rig.render(1.0);
    rig.remote.send(Command::Nudge { deck: 1, amount: 0.0 });
    rig.render(3.0);
    // Un 3 % durante un segundo a 120 son 0,06 golpes de adelanto.
    near(phase(&rig), -0.06, 0.004);
    rig.remote.send(Command::Seek { deck: 1, frame: 20.3 * RATE as f64 });
    rig.render(0.5);
    near(phase(&rig), -0.06, 0.004);
    near(rig.position(1), 20.8 * RATE as f64, 0.3 * RATE as f64);
}

#[test]
fn el_maestro_pasa_a_otro_plato_cuando_para() {
    let (a, b) = (grid(120.0, 0.0, RATE), grid(126.0, 0.0, RATE));
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&a, 60.0, RATE, 800.0), &a);
    rig.load_with_grid(1, clicks(&b, 60.0, RATE, 800.0), &b);
    rig.play(0);
    rig.sync(1);
    rig.play(1);
    rig.render(1.0);
    rig.remote.send(Command::Play { deck: 0, on: false });
    rig.render(1.0);
    assert_eq!(rig.remote.shared.master.load(Relaxed), 1);
    // Hereda el tempo de la mezcla, no vuelve de golpe al suyo.
    near(rig.tempo(1), 120.0 / 126.0, 1e-9);
    // Mover su tempo no lo suelta: ahora manda él.
    rig.remote.send(Command::Tempo { deck: 1, ratio: 1.0 });
    rig.render(0.1);
    assert!(rig.remote.shared.decks[1].synced.load(Relaxed));
    // En uno que sigue a otro, sí.
    rig.play(0);
    rig.sync(0);
    rig.render(0.5);
    near(rig.tempo(0), 126.0 / 120.0, 1e-9);
    rig.remote.send(Command::Tempo { deck: 0, ratio: 1.0 });
    rig.render(0.1);
    assert!(!rig.remote.shared.decks[0].synced.load(Relaxed));
}

#[test]
fn sigue_a_un_maestro_de_tempo_variable() {
    let m = |t: f64, beat: f64| Marker { frame: t * RATE as f64, beat };
    let live = Grid::from_markers(vec![m(0.0, 0.0), m(8.0, 16.0), m(16.0, 34.0), m(24.0, 50.0)]).unwrap();
    let fixed = grid(125.0, 0.1, RATE);
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&live, 30.0, RATE, 800.0), &live);
    rig.load_with_grid(1, clicks(&fixed, 40.0, RATE, 800.0), &fixed);
    rig.play(0);
    rig.sync(1);
    rig.play(1);
    let mut worst = 0.0f64;
    for _ in 0..230 {
        rig.render(0.1);
        worst = worst.max((rig.remote.shared.decks[1].phase.get() as f64).abs());
    }
    assert!(worst < 0.01, "se ha separado {worst} golpes");
}

#[test]
fn el_cue_se_ajusta_al_golpe() {
    let g = grid(120.0, 0.05, RATE);
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&g, 10.0, RATE, 800.0), &g);
    rig.remote.send(Command::Snap(true));
    rig.remote.send(Command::Seek { deck: 0, frame: 1.12 * RATE as f64 });
    rig.remote.send(Command::Cue { deck: 0, down: true });
    rig.render(0.02);
    near(rig.remote.shared.decks[0].cue.get(), 1.05 * RATE as f64, 0.01);
}

/// Cuánto procesador gasta mezclar cuatro platos. `cargo test --release -- --ignored --nocapture`
/// Un plato a 120 BPM y 48 kHz: 24 000 muestras por golpe.
const BEAT: f64 = 24_000.0;

/// Golpe a golpe, el tono va subiendo de 100 en 100 Hz desde 400: así se oye en qué
/// parte de la pista está.
fn staircase(beats: usize) -> Arc<Track> {
    let mut phase = 0.0;
    let samples = (0..beats * BEAT as usize)
        .map(|i| {
            phase += (400.0 + 100.0 * (i / BEAT as usize) as f64) / RATE as f64;
            [((2.0 * PI * phase).sin() * 0.5 * 32767.0) as i16; 2]
        })
        .collect();
    Arc::new(Track::from_samples("escalera", samples, RATE))
}

fn rig_with(track: Arc<Track>) -> Rig {
    let mut rig = Rig::new();
    rig.load_with_grid(0, track, &grid(120.0, 0.0, RATE));
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Snap(true));
    rig.remote.send(Command::Quantize(true));
    rig
}

fn region(rig: &Rig) -> [f64; 2] {
    rig.remote.shared.decks[0].region.each_ref().map(|v| v.get())
}

/// Mayor escalón entre muestras seguidas.
fn steepest(audio: &[[f32; 2]]) -> f32 {
    audio.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
}

#[test]
fn el_bucle_se_repite_y_al_salir_sigue_la_pista() {
    let mut rig = rig_with(staircase(40));
    rig.play(0);
    rig.render(2.1);
    rig.remote.send(Command::Loop { deck: 0, beats: Some(4.0) });
    rig.render(10.0);
    assert_eq!(region(&rig), [4.0 * BEAT, 8.0 * BEAT]);
    near(rig.position(0), 4.0 * BEAT + 0.2 * BEAT, 0.01);
    // Primer golpe del bucle: el quinto de la pista, a 800 Hz.
    near(amplitude(&rig.render(0.3), 800.0), 0.5, 0.02);
    // La mitad y el doble conservan el principio.
    rig.remote.send(Command::Loop { deck: 0, beats: Some(2.0) });
    rig.render(3.0);
    assert_eq!(region(&rig), [4.0 * BEAT, 6.0 * BEAT]);
    near(rig.position(0), 4.8 * BEAT, 0.01);
    rig.remote.send(Command::Loop { deck: 0, beats: None });
    rig.render(3.0);
    assert_eq!(region(&rig), [0.0, 0.0]);
    near(rig.position(0), 10.8 * BEAT, 0.01);
}

#[test]
fn los_bucles_suenan_seguidos_con_tono_conservado_y_sin_el() {
    // Los bucles de 1/8 de golpe cortan la onda de 100 Hz a medio ciclo.
    for keylock in [false, true] {
        let mut rig = rig_with(tone(110.0, 30.0, RATE, 0.5));
        rig.remote.send(Command::Keylock { deck: 0, on: keylock });
        rig.remote.send(Command::Tempo { deck: 0, ratio: 1.05 });
        rig.play(0);
        rig.render(1.0);
        let normal = steepest(&rig.render(0.5));
        let mut out = Vec::new();
        for beats in [Some(1.0), Some(0.125), Some(0.5), None, Some(4.0), Some(0.03125), None] {
            rig.remote.send(Command::Loop { deck: 0, beats });
            out.extend(rig.render(0.7));
        }
        let worst = steepest(&out);
        assert!(worst < normal * 3.0, "tono {keylock}: escalón de {worst}, y lo normal es {normal}");
        let quiet = out.chunks(960).map(|c| c.iter().fold(0.0f32, |a, s| a.max(s[0].abs()))).fold(1.0, f32::min);
        assert!(quiet > 0.2, "tono {keylock}: hueco con un pico de {quiet}");
    }
}

#[test]
fn salir_de_un_bucle_corto_no_pierde_el_golpe() {
    for (quantize, flux) in [(true, false), (false, true)] {
        let mut rig = rig_with(staircase(60));
        rig.remote.send(Command::Quantize(quantize));
        rig.remote.send(Command::Flux { deck: 0, on: flux });
        rig.play(0);
        rig.render(2.05);
        rig.remote.send(Command::Loop { deck: 0, beats: Some(0.125) });
        rig.render(3.33);
        rig.remote.send(Command::Loop { deck: 0, beats: None });
        rig.render(1.0);
        let without = 6.38 * RATE as f64;
        let here = rig.position(0);
        if flux {
            near(here, without, 1.0);
        } else {
            let beats = (without - here) / BEAT;
            near(beats, beats.round(), 0.001);
            assert!(beats.round() >= 6.0, "no ha llegado a repetir");
        }
    }
}

#[test]
fn el_bucle_manual_va_de_golpe_a_golpe() {
    let mut rig = rig_with(staircase(40));
    rig.play(0);
    rig.render(1.04);
    rig.remote.send(Command::LoopIn { deck: 0 });
    rig.render(1.44);
    rig.remote.send(Command::LoopOut { deck: 0 });
    rig.render(0.01);
    assert_eq!(region(&rig), [2.0 * BEAT, 5.0 * BEAT]);
    rig.render(5.0);
    assert!((2.0 * BEAT..5.0 * BEAT).contains(&rig.position(0)));
}

#[test]
fn la_inversa_suena_hacia_atras() {
    for ratio in [1.0, 1.05] {
        let mut rig = rig_with(staircase(40));
        rig.remote.send(Command::Tempo { deck: 0, ratio });
        rig.play(0);
        rig.render(5.0 / ratio);
        rig.remote.send(Command::Reverse { deck: 0, on: true });
        rig.render(3.1 / ratio);
        near(rig.position(0), 1.9 * RATE as f64, 500.0);
        // Cuarto golpe de la pista, a 700 Hz.
        near(amplitude(&rig.render(0.3), 700.0), 0.5, 0.03);
    }
}

#[test]
fn al_quitar_la_inversa_sigue_por_donde_iria() {
    let mut rig = rig_with(staircase(40));
    rig.play(0);
    rig.render(1.0);
    rig.remote.send(Command::Reverse { deck: 0, on: true });
    // Pasa del principio de la pista, pero no se para.
    rig.render(1.7);
    rig.remote.send(Command::Reverse { deck: 0, on: false });
    rig.render(1.0);
    near(rig.position(0), 3.7 * RATE as f64, 1.0);
    near(amplitude(&rig.render(0.25), 1100.0), 0.5, 0.03);
}

#[test]
fn los_puntos_guardados_saltan_a_tiempo() {
    let mut rig = rig_with(staircase(40));
    let press = |frame: f64, end| Command::Trigger { deck: 0, frame, end };
    // Parado: suena mientras se mantiene y vuelve al punto.
    rig.remote.send(press(10.0 * BEAT, None));
    rig.render(0.4);
    assert!(rig.playing(0));
    rig.remote.send(Command::Release { deck: 0 });
    rig.render(0.1);
    assert!(!rig.playing(0));
    assert_eq!(rig.position(0), 10.0 * BEAT);
    // Con PLAY mientras se mantiene, sigue.
    rig.remote.send(press(10.0 * BEAT, None));
    rig.render(0.4);
    rig.play(0);
    rig.remote.send(Command::Release { deck: 0 });
    rig.render(0.2);
    assert!(rig.playing(0));

    // Sonando: pulsado 0,2 golpes tarde, entra 0,2 golpes después del punto.
    rig.remote.send(press(20.0 * BEAT, None));
    rig.remote.send(Command::Release { deck: 0 });
    rig.render(0.5);
    near(rig.position(0), 21.2 * BEAT, 1.0);
    // Uno guardado como bucle, se repite.
    rig.remote.send(press(4.0 * BEAT, Some(6.0 * BEAT)));
    rig.remote.send(Command::Release { deck: 0 });
    rig.render(4.0);
    near(rig.position(0), 4.2 * BEAT, 1.0);
    // Con flux, al soltar vuelve a la pista.
    rig.remote.send(Command::Loop { deck: 0, beats: None });
    rig.remote.send(Command::Flux { deck: 0, on: true });
    rig.remote.send(press(30.0 * BEAT, None));
    rig.render(1.0);
    near(rig.position(0), 32.2 * BEAT, 1.0);
    rig.remote.send(Command::Release { deck: 0 });
    rig.render(0.5);
    near(rig.position(0), 7.2 * BEAT, 1.0);
}

#[test]
fn saltar_golpes_y_mover_el_bucle() {
    let mut rig = rig_with(staircase(80));
    rig.remote.send(Command::Jump { deck: 0, beats: 8.0 });
    rig.render(0.01);
    near(rig.position(0), 8.0 * BEAT, 0.01);
    rig.play(0);
    rig.render(0.35);
    rig.remote.send(Command::Jump { deck: 0, beats: 32.0 });
    rig.render(0.01);
    near(rig.position(0), 40.72 * BEAT, 0.01);
    rig.remote.send(Command::Loop { deck: 0, beats: Some(4.0) });
    rig.remote.send(Command::Jump { deck: 0, beats: -16.0 });
    rig.render(0.01);
    assert_eq!(region(&rig), [25.0 * BEAT, 29.0 * BEAT]);
    near(rig.position(0), 24.74 * BEAT, 0.01);
    // Más atrás de lo que hay: vuelve cerca del principio sin perder el golpe.
    rig.remote.send(Command::Loop { deck: 0, beats: None });
    rig.remote.send(Command::Jump { deck: 0, beats: -64.0 });
    rig.render(0.01);
    near(rig.position(0), 0.76 * BEAT, 0.01);
}

#[test]
fn los_demas_platos_no_notan_los_bucles_ni_la_inversa_del_maestro() {
    for flux in [false, true] {
        let g = grid(120.0, 0.0, RATE);
        let mut rig = rig_with(staircase(200));
        rig.load_with_grid(1, staircase(200), &g);
        rig.remote.send(Command::Flux { deck: 0, on: flux });
        rig.play(0);
        rig.render(1.3);
        rig.sync(1);
        rig.play(1);
        rig.render(1.0);
        let before = rig.position(1);
        let mut seconds = 0.0;
        for command in [
            Command::Loop { deck: 0, beats: Some(0.125) },
            Command::Loop { deck: 0, beats: None },
            Command::Reverse { deck: 0, on: true },
            Command::Reverse { deck: 0, on: false },
            Command::Loop { deck: 0, beats: Some(0.75) },
            Command::Loop { deck: 0, beats: None },
        ] {
            rig.remote.send(command);
            rig.render(1.37);
            seconds += 1.37;
        }
        // Ni una corrección: el plato B ha avanzado justo lo que ha durado todo.
        near(rig.position(1) - before, seconds * RATE as f64, 2.0);
        let gap = (rig.position(0) - rig.position(1)) / BEAT;
        near(gap, gap.round(), 0.001);
    }
}

#[test]
fn cup_vuelve_al_punto_y_suena_al_soltar() {
    let mut rig = rig_with(staircase(40));
    rig.play(0);
    rig.render(3.0);
    rig.remote.send(Command::CuePlay { deck: 0, down: true });
    rig.render(0.5);
    assert!(!rig.playing(0));
    assert_eq!(rig.position(0), 0.0);
    rig.remote.send(Command::CuePlay { deck: 0, down: false });
    rig.render(1.0);
    near(rig.position(0), 2.0 * BEAT, 0.01);
}

#[test]
fn key_cambia_el_tono_sin_cambiar_el_tempo() {
    let mut rig = rig_with(tone(440.0, 20.0, RATE, 0.5));
    rig.play(0);
    rig.render(0.5);
    for (semitones, hz) in [(12.0, 880.0), (-5.0, 440.0 * 2f64.powf(-5.0 / 12.0)), (0.0, 440.0)] {
        rig.remote.send(Command::Key { deck: 0, semitones });
        rig.render(0.5);
        near(amplitude(&rig.render(0.5), hz), 0.5, 0.05);
    }
    near(rig.position(0), 3.5 * RATE as f64, 1.0);
    // Sin conservar el tono, KEY no hace nada.
    rig.remote.send(Command::Key { deck: 0, semitones: 7.0 });
    rig.remote.send(Command::Keylock { deck: 0, on: false });
    rig.render(0.5);
    near(amplitude(&rig.render(0.5), 440.0), 0.5, 0.02);
}

#[test]
fn el_filtro_quita_agudos_o_graves_y_en_el_centro_no_toca_nada() {
    let level = |hz: f64, amount: f32, on: bool| {
        let mut rig = rig_with(tone(hz, 5.0, RATE, 0.4));
        rig.remote.send(Command::Filter { deck: 0, amount });
        rig.remote.send(Command::FilterOn { deck: 0, on });
        rig.play(0);
        amplitude(&rig.settled(), hz)
    };
    near(level(1000.0, 0.0, true), 0.4, 0.005);
    near(level(1000.0, -1.0, false), 0.4, 0.005);
    assert!(level(1000.0, -1.0, true) < 0.001);
    assert!(level(200.0, 1.0, true) < 0.001);
    near(level(60.0, -0.5, true), 0.4, 0.03);
    near(level(9000.0, 0.5, true), 0.4, 0.03);

    // Girarlo de golpe de un lado a otro no da chasquidos.
    let mut rig = rig_with(tone(300.0, 9.0, RATE, 0.3));
    rig.remote.send(Command::FilterOn { deck: 0, on: true });
    rig.play(0);
    let normal = steepest(&rig.render(0.3));
    let mut out = Vec::new();
    for amount in [-0.6, 0.5, 0.0, -0.8, 0.02, 0.7, -0.01] {
        rig.remote.send(Command::Filter { deck: 0, amount });
        out.extend(rig.render(0.2));
    }
    let worst = steepest(&out);
    assert!(worst < normal * 4.0, "escalón de {worst}, y lo normal es {normal}");
}

#[test]
fn el_reloj_propio_releva_al_maestro_y_manda_sobre_los_platos() {
    let mut rig = rig_with(staircase(200));
    let other = grid(126.0, 0.2, RATE);
    rig.load_with_grid(1, clicks(&other, 60.0, RATE, 900.0), &other);
    rig.play(0);
    rig.render(1.27);
    rig.sync(1);
    rig.play(1);
    rig.render(2.0);
    rig.remote.send(Command::Clock(true));
    rig.sync(0);
    let before = rig.position(0);
    rig.render(2.0);
    // El relevo no mueve a nadie.
    assert_eq!(rig.remote.shared.master.load(Relaxed), DECKS);
    near(rig.position(0) - before, 2.0 * RATE as f64, 2.0);
    rig.remote.send(Command::ClockTempo(123.0));
    rig.render(3.0);
    near(rig.tempo(0), 123.0 / 120.0, 1e-9);
    near(rig.tempo(1), 123.0 / 126.0, 1e-9);
    let gap = rig.position(0) / BEAT - other.beat_at(rig.position(1));
    near(gap, gap.round(), 0.003);
}

#[test]
fn el_reloj_midi_sale_de_lo_que_suena() {
    let mut rig = rig_with(staircase(60));
    rig.remote.send(Command::Seek { deck: 0, frame: BEAT * 5.25 });
    rig.play(0);
    rig.engine.set_time(100.0);
    rig.render(1.0);
    let song = rig.remote.shared.song.read().unwrap();
    near(song.at, 101.0, 1e-6);
    near(song.pace, 2.0, 1e-6);
    // Lleva la cuenta de los compases, no solo la de los golpes.
    near(song.beat, rig.position(0) / BEAT, 0.02);
}

#[test]
fn el_reloj_de_otro_aparato_lleva_los_platos() {
    let mut rig = rig_with(staircase(200));
    rig.sync(0);
    rig.play(0);
    rig.render(1.0);
    rig.remote.send(Command::ClockGuide);
    rig.engine.set_time(50.0);
    let mut follower = Follower::default();
    let (bpm, mut next) = (126.0, 50.0);
    let mut time = 50.0;
    follower.receive(&[0xFA], time);
    let mut play = |rig: &mut Rig, blocks: usize, on: bool| {
        for _ in 0..blocks {
            time += BLOCK as f64 / RATE as f64;
            while next < time {
                if on && let Some(moment) = follower.receive(&[0xF8], next) {
                    rig.remote.shared.outside.write(moment);
                }
                next += 60.0 / bpm / 24.0;
            }
            rig.render(BLOCK as f64 / RATE as f64);
        }
        time
    };
    let time = play(&mut rig, 2000, true);
    near(rig.tempo(0), 126.0 / 120.0, 1e-3);
    let theirs = (time - 50.0) * bpm / 60.0;
    let gap = rig.position(0) / BEAT - theirs;
    near(gap, gap.round(), 0.02);
    near(rig.remote.shared.song.read().unwrap().beat, theirs, 0.02);
    assert!(rig.remote.shared.guided.load(Relaxed));

    // Si la señal se corta, todo sigue igual.
    play(&mut rig, 500, false);
    near(rig.tempo(0), 126.0 / 120.0, 1e-3);
    rig.remote.send(Command::Clock(false));
    rig.render(0.1);
    assert!(!rig.remote.shared.guided.load(Relaxed));
}

#[test]
fn sin_auto_el_maestro_no_cambia_solo() {
    let g = grid(120.0, 0.0, RATE);
    let mut rig = rig_with(staircase(60));
    rig.load_with_grid(1, staircase(60), &g);
    rig.remote.send(Command::AutoMaster(false));
    rig.remote.send(Command::Master { deck: 0 });
    rig.play(1);
    rig.render(0.5);
    assert_eq!(rig.remote.shared.master.load(Relaxed), 0);
    rig.remote.send(Command::AutoMaster(true));
    rig.render(0.5);
    assert_eq!(rig.remote.shared.master.load(Relaxed), 1);
}

/// Unidad con un solo hueco encendido, en modo de tres efectos.
fn unit(kind: Kind, amount: f32) -> UnitControls {
    let mut controls = UnitControls::new([kind, Kind::Delay, Kind::Delay]);
    controls.slots[0] = SlotControls { kind, on: true, amount };
    controls.mix = 1.0;
    controls
}

fn with_fx(track: Arc<Track>, controls: UnitControls) -> Rig {
    let mut rig = rig_with(track);
    rig.remote.send(Command::Fx { unit: 0, controls });
    rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: true });
    rig
}

/// Diferencia media entre dos señales, respecto a la primera.
fn difference(a: &[[f32; 2]], b: &[[f32; 2]]) -> f64 {
    let power = |v: f32| (v as f64).powi(2);
    let change: f64 = a.iter().zip(b).map(|(a, b)| power(a[0] - b[0])).sum();
    (change / a.iter().map(|a| power(a[0])).sum::<f64>()).sqrt()
}

#[test]
fn cada_efecto_cambia_el_sonido_y_a_cero_no_hace_nada() {
    let heard = |track: Arc<Track>| {
        let mut plain = rig_with(track.clone());
        plain.play(0);
        (track, plain.render(4.0))
    };
    let (usual, low) = (heard(staircase(20)), heard(tone(80.0, 10.0, RATE, 0.4)));
    for kind in Kind::all() {
        // El que trabaja con los graves necesita graves.
        let (track, clean) = if kind == Kind::SubOctave { &low } else { &usual };
        for (amount, single) in [(0.0, false), (0.6, false), (1.0, false), (0.0, true)] {
            let mut controls = unit(kind, amount);
            controls.mode = if single { Mode::One } else { Mode::Three };
            let mut rig = with_fx(track.clone(), controls);
            rig.play(0);
            let out = rig.render(4.0);
            let change = difference(clean, &out);
            let peak = out.iter().flatten().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(peak <= 0.98 && peak.is_finite(), "{kind:?} al {amount}: pico de {peak}");
            if amount == 0.0 && !single {
                assert!(change < 1e-3, "{kind:?} apagado cambia un {change}");
            } else {
                assert!(change > 0.05, "{kind:?} al {amount} (solo: {single}) apenas se nota: {change}");
            }
            // Sin asignar el plato, no se oye.
            rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: false });
            rig.remote.send(Command::Fx { unit: 0, controls: UnitControls::new([Kind::Gater; 3]) });
        }
    }
}

#[test]
fn el_delay_repite_a_tiempo_y_sigue_sonando_al_parar() {
    let g = grid(120.0, 0.0, RATE);
    // Un único golpe corto al principio.
    let mut samples = vec![[0i16; 2]; 20 * RATE as usize];
    for (i, s) in samples.iter_mut().take(200).enumerate() {
        *s = [((i as f64 * 0.4).sin() * 20_000.0) as i16; 2];
    }
    let track = Arc::new(Track::from_samples("golpe", samples, RATE));
    let mut rig = with_fx(track.clone(), unit(Kind::Delay, 0.8));
    rig.load_with_grid(0, track, &g);
    rig.play(0);
    let mut out = rig.render(0.1);
    rig.remote.send(Command::Play { deck: 0, on: false });
    out.extend(rig.render(1.5));
    // Repite cada tres cuartos de golpe: a 120 BPM, 375 ms.
    let peak = |from: f64| {
        let start = (from * RATE as f64) as usize;
        out[start..start + 480].iter().fold(0.0f32, |a, s| a.max(s[0].abs()))
    };
    assert!(peak(0.375) > 0.1 && peak(0.75) > 0.03, "{} y {}", peak(0.375), peak(0.75));
    assert!(peak(0.30) < 1e-3 && peak(0.6) < 1e-3);
    // Al final se extingue del todo.
    rig.render(12.0);
    assert!(rig.render(0.5).iter().flatten().all(|v| v.abs() < 1e-4));
}

#[test]
fn el_gater_corta_al_ritmo() {
    let mut rig = with_fx(tone(1000.0, 10.0, RATE, 0.5), unit(Kind::Gater, 1.0));
    rig.play(0);
    rig.render(1.0);
    let out = rig.render(1.0);
    // Cuatro cortes por golpe: 62,5 ms abierto y 62,5 cerrado.
    for (i, part) in out.chunks(3000).enumerate() {
        let level = part[600..2400].iter().fold(0.0f32, |a, s| a.max(s[0].abs()));
        if i % 2 == 0 {
            assert!(level > 0.45, "tramo {i}: {level}");
        } else {
            assert!(level < 0.01, "tramo {i}: {level}");
        }
    }
}

#[test]
fn roll_repite_la_ultima_fraccion_y_al_soltar_la_pista_no_se_ha_movido() {
    let mut controls = unit(Kind::Roll, 0.2);
    controls.slots[0].on = false;
    let mut rig = with_fx(staircase(20), controls);
    rig.play(0);
    rig.render(2.05);
    controls.slots[0].on = true;
    rig.remote.send(Command::Fx { unit: 0, controls });
    rig.render(1.0);
    // Medio golpe, el que empezaba en el segundo 2, a 800 Hz. La pista va ya por el 6.
    near(amplitude(&rig.render(0.2), 800.0), 0.5, 0.05);
    controls.slots[0].on = false;
    rig.remote.send(Command::Fx { unit: 0, controls });
    rig.render(0.3);
    near(rig.position(0), 3.55 * RATE as f64, 0.01);
    near(amplitude(&rig.render(0.2), 1100.0), 0.5, 0.05);
}

#[test]
fn encender_y_apagar_efectos_no_da_chasquidos() {
    for kind in Kind::all() {
        let mut rig = with_fx(tone(200.0, 20.0, RATE, 0.2), unit(kind, 0.7));
        rig.play(0);
        let steady = steepest(&rig.render(1.5)[RATE as usize / 5..]);
        let mut rig = with_fx(tone(200.0, 20.0, RATE, 0.2), UnitControls::new([kind; 3]));
        rig.play(0);
        let normal = steepest(&rig.render(0.5));
        let mut out = Vec::new();
        for on in [true, false, true, false] {
            let mut controls = unit(kind, 0.7);
            controls.slots[0].on = on;
            rig.remote.send(Command::Fx { unit: 0, controls });
            out.extend(rig.render(0.33));
        }
        rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: false });
        out.extend(rig.render(0.3));
        let worst = steepest(&out);
        // Hay efectos que dan escalones mientras suenan: encenderlos no debe añadir más.
        let most = (normal * 6.0).max(steady * 1.3);
        assert!(worst < most, "{kind:?}: escalón de {worst}; sin él, {normal}, y encendido, {steady}");
    }
}

#[test]
#[ignore = "medición, no comprobación"]
fn rendimiento() {
    let mut rig = Rig::new();
    for deck in 0..DECKS {
        rig.load(deck, tone(300.0, 40.0, 44_100, 0.2));
        rig.remote.send(Command::Tempo { deck, ratio: 1.03 });
        rig.play(deck);
    }
    for (keylock, fx) in [(false, false), (true, false), (true, true)] {
        for deck in 0..DECKS {
            rig.remote.send(Command::Keylock { deck, on: keylock });
            for unit in 0..2 {
                rig.remote.send(Command::FxAssign { deck, unit, on: fx });
            }
        }
        for unit in 0..2 {
            let mut controls = UnitControls::new([Kind::Delay, Kind::Reverb, Kind::Flanger]);
            controls.slots.iter_mut().for_each(|s| s.on = true);
            rig.remote.send(Command::Fx { unit, controls });
        }
        let started = Instant::now();
        let mut worst = 0.0f64;
        for _ in 0..1500 {
            let block = Instant::now();
            rig.render(0.01);
            worst = worst.max(block.elapsed().as_secs_f64() / 0.01 * 100.0);
        }
        let used = started.elapsed().as_secs_f64() / 15.0 * 100.0;
        println!("Cuatro platos, tono fijo {keylock}, seis efectos cada uno {fx}: {used:.2} % de un núcleo; peor bloque, {worst:.0} %");
    }
    // Lo mismo con una parte quitada en cada plato.
    let (track, stems) = in_parts(40.0, 44_100);
    for deck in 0..DECKS {
        rig.load(deck, track.clone());
        rig.remote.send(Command::Stems { deck, stems: stems.clone() });
        rig.remote.send(Command::Part { deck, part: deck, controls: PartControls { send_on: false, ..MUTED } });
        rig.play(deck);
    }
    let started = Instant::now();
    rig.render(15.0);
    println!("Y con los stems sueltos: {:.2} % de un núcleo", started.elapsed().as_secs_f64() / 15.0 * 100.0);
    // Cuatro platos de remezcla con todas sus columnas sonando, y a otro tempo.
    for deck in 0..DECKS {
        rig.remote.send(Command::Remix { deck, grid: remix_grid(126.0) });
        rig.remote.send(Command::Fire { deck, column: 0, shot: looped(0, &track, 120.0) });
    }
    rig.render(0.1);
    for deck in 0..DECKS {
        for column in 0..remix::COLUMNS {
            rig.remote.send(Command::Fire { deck, column, shot: looped(1, &track, 120.0) });
        }
    }
    let started = Instant::now();
    let mut worst = 0.0f64;
    for _ in 0..1500 {
        let block = Instant::now();
        rig.render(0.01);
        worst = worst.max(block.elapsed().as_secs_f64() / 0.01 * 100.0);
    }
    let used = started.elapsed().as_secs_f64() / 15.0 * 100.0;
    println!("Dieciséis columnas de remezcla: {used:.2} % de un núcleo; peor bloque, {worst:.0} %");
}

#[test]
fn boost_sube_la_mezcla_sin_saturar_ni_deformarla() {
    let rms = |out: &[[f32; 2]]| (out.iter().map(|f| (f[0] as f64).powi(2)).sum::<f64>() / out.len() as f64).sqrt();
    let mut rig = Rig::new();
    rig.load(0, tone(100.0, 20.0, RATE, 0.7));
    rig.remote.send(Command::Assign { deck: 0, side: Side::Thru });
    rig.play(0);
    let before = rig.settled();
    near(amplitude(&before, 100.0), 0.7, 0.001);
    rig.remote.send(Command::Boost(controls::db(6.0)));
    rig.render(1.0);
    let after = rig.render(1.0);
    let peak = after.iter().flatten().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!((0.95..=0.9701).contains(&peak), "pico de {peak}");
    assert!(rms(&after) > rms(&before) * 1.3);
    // Recortar los picos llenaría de armónicos el tono: aquí apenas aparecen.
    let harmonics: f64 = (2..12).map(|n| amplitude(&after, 100.0 * n as f64).powi(2)).sum::<f64>().sqrt();
    assert!(harmonics < 0.01, "armónicos: {harmonics}");
    // Al quitarlo, todo vuelve a su sitio.
    rig.remote.send(Command::Boost(1.0));
    rig.render(5.0);
    near(amplitude(&rig.render(0.5), 100.0), 0.7, 0.002);
}

#[test]
fn el_limitador_no_deja_escapar_ningun_pico() {
    // Golpes secos y muy seguidos, subidos 9 dB.
    let mut rig = rig_with(clicks(&grid(180.0, 0.05, RATE), 10.0, RATE, 3000.0));
    rig.remote.send(Command::Boost(controls::db(9.0)));
    rig.remote.send(Command::Gain { deck: 0, gain: 4.0 });
    rig.play(0);
    let peak = rig.render(6.0).iter().flatten().fold(0.0f32, |a, b| a.max(b.abs()));
    assert!((0.9..=0.9701).contains(&peak), "pico de {peak}");
}

#[test]
fn se_graba_lo_que_suena_sin_que_influya_el_volumen_general() {
    let folder = std::env::temp_dir().join(format!("kompas-mezcla-{}", std::process::id()));
    let mut rig = rig_with(tone(440.0, 10.0, RATE, 0.5));
    rig.play(0);
    let loud = rig.settled();
    rig.remote.send(Command::MasterVolume(0.25));
    rig.render(0.2);
    let (recorder, tape) = Recorder::start(&folder, RATE).unwrap();
    rig.remote.send(Command::Record(Some(tape)));
    let room = rig.render(2.0);
    rig.remote.send(Command::Record(None));
    rig.render(0.5);
    let done = recorder.finish().unwrap();
    assert_eq!((done.files.len(), done.lost), (1, 0));
    let track = Track::load(&done.files[0]).unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!((track.sample_rate, track.samples.len()), (RATE, 2 * RATE as usize));
    let recorded: Vec<[f32; 2]> = track.samples.iter().map(|s| s.map(|v| v as f32 / 32768.0)).collect();
    near(amplitude(&recorded, 440.0), amplitude(&loud, 440.0), 0.001);
    near(amplitude(&room, 440.0), amplitude(&loud, 440.0) * 0.25, 0.001);
}

fn channel_fx(track: Arc<Track>, kind: Option<Kind>, amount: f32) -> Rig {
    let mut rig = rig_with(track);
    rig.remote.send(Command::ChannelFx { deck: 0, kind });
    rig.remote.send(Command::Filter { deck: 0, amount });
    rig.remote.send(Command::FilterOn { deck: 0, on: true });
    rig
}

#[test]
fn cada_efecto_de_canal_crece_hacia_los_dos_lados_y_en_el_centro_calla() {
    let track = staircase(20);
    let mut plain = rig_with(track.clone());
    plain.play(0);
    let clean = plain.render(4.0);
    let filtered = [-0.6, 0.6].map(|amount| {
        // El filtro solo, con el mismo recorrido que cuando acompaña a un efecto.
        let mut rig = channel_fx(track.clone(), None, amount * 0.65);
        rig.play(0);
        rig.render(4.0)
    });
    for kind in CHANNEL {
        let mut rig = channel_fx(track.clone(), kind, 0.0);
        rig.play(0);
        assert!(difference(&clean, &rig.render(4.0)) < 1e-6, "{kind:?} se oye en el centro");
        for (side, amount) in [-0.6, 0.6].into_iter().enumerate() {
            let mut rig = channel_fx(track.clone(), kind, amount);
            rig.play(0);
            let out = rig.render(4.0);
            assert!(difference(&clean, &out) > 0.05, "{kind:?} no hace nada a {amount}");
            if kind.is_some() {
                let change = difference(&filtered[side], &out);
                assert!(change > 0.02, "{kind:?} no añade nada al filtro a {amount}: {change}");
            }
            assert!(out.iter().flatten().all(|v| v.is_finite()));
        }
    }
}

#[test]
fn cambiar_de_efecto_mientras_suena_no_da_chasquidos() {
    let mut rig = channel_fx(tone(200.0, 30.0, RATE, 0.3), Some(Kind::Reverb), -0.4);
    rig.play(0);
    let normal = steepest(&rig.render(0.5));
    let mut out = Vec::new();
    for kind in [Some(Kind::Delay), Some(Kind::Flanger), None, Some(Kind::Phaser), Some(Kind::Reverb), None] {
        rig.remote.send(Command::ChannelFx { deck: 0, kind });
        out.extend(rig.render(0.4));
    }
    assert!(steepest(&out) < normal * 3.0, "{} frente a {normal}", steepest(&out));
}

#[test]
fn el_eco_del_canal_sigue_al_parar_y_el_ruido_calla() {
    let energy = |out: &[[f32; 2]]| out.iter().map(|f| f[0].abs()).fold(0.0f32, f32::max);
    for (kind, sounds) in [(Kind::Reverb, true), (Kind::Noise, false)] {
        let mut rig = channel_fx(tone(500.0, 30.0, RATE, 0.5), Some(kind), 0.5);
        rig.play(0);
        rig.render(1.0);
        rig.remote.send(Command::Play { deck: 0, on: false });
        rig.render(0.5);
        let tail = energy(&rig.render(0.3));
        assert_eq!(tail > 0.02, sounds, "{kind:?}: {tail}");
        // Al final se apaga del todo y deja de gastar procesador.
        rig.render(12.0);
        assert_eq!(energy(&rig.render(0.2)), 0.0, "{kind:?}");
    }
}

fn drums(role: Role, steps: u16) -> DrumControls {
    DrumControls { on: true, kit: kits::kit(0), role, steps, volume: 0.6, pitch: 0.0, decay: 1.0, duck: false }
}

/// Un plato en silencio a 125 BPM, que marca el tempo, con la batería de la unidad 1 asignada.
fn with_drums() -> Rig {
    let mut rig = Rig::new();
    rig.load_with_grid(0, tone(100.0, 60.0, RATE, 0.0), &grid(125.0, 0.1, RATE));
    rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: true });
    rig
}

fn loudest(audio: &[[f32; 2]]) -> f32 {
    audio.iter().flatten().fold(0.0, |a, v| a.max(v.abs()))
}

#[test]
fn la_bateria_va_a_tiempo_con_el_maestro() {
    let mut rig = with_drums();
    let grid = grid(125.0, 0.1, RATE);
    rig.play(0);
    rig.render(0.7);
    // Bombo en cada golpe.
    let controls = DrumControls { decay: 0.2, ..drums(Role::Kick, pattern(Role::Kick, 2)) };
    rig.remote.send(Command::Drums { unit: 0, controls });
    // El limitador retrasa toda la salida lo mismo.
    let delay = 0.002;
    for ratio in [1.0, 1.06] {
        rig.remote.send(Command::Tempo { deck: 0, ratio });
        rig.render(0.5);
        let start = rig.position(0);
        let found = hits(&rig.render(4.0));
        assert!((7..=10).contains(&found.len()), "{found:?}");
        for hit in found.iter().skip(1) {
            let beat = grid.beat_at(start + (hit - delay) * RATE as f64 * ratio);
            near(beat, beat.round(), 0.012);
        }
    }

    // Un salto del maestro que no pierde el compás tampoco se lo hace perder a la batería.
    rig.remote.send(Command::Quantize(true));
    rig.remote.send(Command::Jump { deck: 0, beats: 1.0 });
    let found = hits(&rig.render(3.0));
    for pair in found.windows(2) {
        near(pair[1] - pair[0], 60.0 / 125.0 / 1.06, 0.002);
    }
}

#[test]
fn la_bateria_suena_sola_y_empieza_al_momento() {
    let mut rig = with_drums();
    rig.render(0.3);
    let controls = DrumControls { decay: 0.2, ..drums(Role::Kick, 1) };
    rig.remote.send(Command::Drums { unit: 0, controls });
    let found = hits(&rig.render(4.3));
    // Sin nada que marque el tempo va a 120: un compás dura dos segundos.
    assert_eq!(found.len(), 3, "{found:?}");
    near(found[0], 0.002, 0.004);
    near(found[2] - found[1], 2.0, 0.001);
    assert_eq!(rig.remote.shared.steps[0].load(Relaxed), 2);

    // Al parar se apaga el último golpe, y no hay más.
    rig.remote.send(Command::Drums { unit: 0, controls: DrumControls { on: false, ..controls } });
    rig.render(1.5);
    assert_eq!(loudest(&rig.render(2.0)), 0.0);
    assert_eq!(rig.remote.shared.steps[0].load(Relaxed), 16);
}

#[test]
fn la_bateria_solo_suena_si_un_plato_pasa_por_ella_y_nunca_doble() {
    let level = |decks: &[usize]| {
        let mut rig = Rig::new();
        for deck in decks {
            rig.remote.send(Command::FxAssign { deck: *deck, unit: 1, on: true });
        }
        // Ni el volumen del canal ni el crossfader la bajan.
        rig.remote.send(Command::Volume { deck: 2, gain: 0.0 });
        rig.remote.send(Command::Crossfader(1.0));
        rig.render(0.1);
        rig.remote.send(Command::Drums { unit: 1, controls: drums(Role::Snare, 0x1111) });
        loudest(&rig.render(2.0))
    };
    assert_eq!(level(&[]), 0.0);
    let one = level(&[2]);
    assert!(one > 0.4, "{one}");
    near(level(&[0, 2, 3]) as f64, one as f64, 1e-4);
}

#[test]
fn duck_baja_el_plato_en_cada_golpe_y_luego_vuelve() {
    for duck in [false, true] {
        let mut rig = Rig::new();
        rig.load_with_grid(0, tone(1000.0, 60.0, RATE, 0.3), &grid(120.0, 0.0, RATE));
        rig.remote.send(Command::Crossfader(0.0));
        rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: true });
        rig.play(0);
        rig.render(1.9);
        // Un golpe por compás, muy corto, para que quede el hueco a la vista.
        let controls = DrumControls { decay: 0.0, volume: 0.5, duck, ..drums(Role::Kick, 1) };
        rig.remote.send(Command::Drums { unit: 0, controls });
        let out = rig.render(1.5);
        let at = |t: f64| amplitude(&out[(t * RATE as f64) as usize..][..RATE as usize / 50], 1000.0);
        near(at(0.02), 0.3, 0.005);
        let dipped = at(0.15);
        if duck { assert!(dipped < 0.2, "{dipped}") } else { near(dipped, 0.3, 0.005) }
        near(at(0.5), 0.3, 0.005);
    }
}

#[test]
fn pitch_y_decay_cambian_cada_golpe() {
    // Una percusión con una nota clara: la del kit latino.
    let render = |pitch: f32, decay: f32| {
        let mut rig = with_drums();
        rig.render(0.1);
        let controls = DrumControls { kit: kits::kit(4), pitch, decay, ..drums(Role::Percussion, 1) };
        rig.remote.send(Command::Drums { unit: 0, controls });
        rig.render(1.0)
    };
    let from = RATE as usize / 10;
    let note = |audio: &[[f32; 2]], hz: f64| amplitude(&audio[from..][..RATE as usize / 5], hz);
    let (plain, higher) = (render(0.0, 1.0), render(12.0, 1.0));
    assert!(note(&plain, 213.0) > note(&plain, 426.0) * 10.0);
    assert!(note(&higher, 426.0) > note(&higher, 213.0) * 10.0);
    let tail = |audio: &[[f32; 2]]| loudest(&audio[from..]);
    assert!(tail(&plain) > 0.05 && tail(&render(0.0, 0.1)) < 0.001);
}

#[test]
fn la_bateria_no_da_chasquidos_al_repetir_ni_al_parar() {
    // El bombo grave se corta a sí mismo en cada semicorchea.
    let mut rig = with_drums();
    let kit = kits::kit(1);
    let soft = DrumControls { kit, ..drums(Role::Kick, 1) };
    rig.remote.send(Command::Drums { unit: 0, controls: soft });
    let normal = steepest(&rig.render(1.0));
    rig.remote.send(Command::Drums { unit: 0, controls: DrumControls { steps: u16::MAX, ..soft } });
    let mut out = rig.render(2.0);
    rig.remote.send(Command::Drums { unit: 0, controls: DrumControls { on: false, volume: 0.3, decay: 0.3, ..soft } });
    out.extend(rig.render(0.05));
    rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: false });
    out.extend(rig.render(0.5));
    let worst = steepest(&out);
    assert!(worst < normal * 2.0, "escalón de {worst}, y lo normal es {normal}");
}

#[test]
fn las_dos_baterias_comparten_compas_y_todos_los_kits_suenan() {
    let mut rig = Rig::new();
    for unit in 0..2 {
        rig.remote.send(Command::FxAssign { deck: unit, unit, on: true });
    }
    rig.remote.send(Command::Drums { unit: 0, controls: drums(Role::Kick, 1) });
    rig.render(1.3);
    rig.remote.send(Command::Drums { unit: 1, controls: drums(Role::Clap, 1 << 4) });
    rig.render(1.0);
    let steps = rig.remote.shared.steps.each_ref().map(|s| s.load(Relaxed));
    assert_eq!(steps[0], steps[1]);
    for kit in 0..KITS {
        for role in Role::ALL {
            let mut rig = with_drums();
            rig.remote.send(Command::Drums { unit: 0, controls: DrumControls { kit: kits::kit(kit), ..drums(role, 1) } });
            let peak = loudest(&rig.render(0.4));
            assert!((0.2..0.98).contains(&peak), "{} {}: {peak}", kits::name(kit), role.name());
        }
    }
}

/// Canción de prueba para la escucha previa: un tono, leído desde un archivo de verdad.
fn preview_of(hz: f64, seconds: f64, rate: u32) -> Arc<Sound> {
    let path = std::env::temp_dir().join(format!("kompas-previa-{}-{hz}-{seconds}-{rate}.wav", std::process::id()));
    let track = tone(hz, seconds, rate, 0.4);
    let data: Vec<u8> = track.samples.iter().flatten().flat_map(|s| s.to_le_bytes()).collect();
    let mut file = b"RIFF".to_vec();
    file.extend((36 + data.len() as u32).to_le_bytes());
    file.extend(b"WAVEfmt \x10\0\0\0\x01\0\x02\0");
    file.extend(rate.to_le_bytes());
    file.extend((rate * 4).to_le_bytes());
    file.extend(b"\x04\0\x10\0data");
    file.extend((data.len() as u32).to_le_bytes());
    file.extend(data);
    std::fs::write(&path, file).unwrap();
    let sound = Sound::open(path.clone(), || {});
    let start = Instant::now();
    while sound.columns(0.99, 1.0).is_none() {
        assert!(sound.error().is_none() && start.elapsed().as_secs() < 20);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let _ = std::fs::remove_file(path);
    sound
}

fn pair(out: &[f32], channels: usize, from: usize) -> Vec<[f32; 2]> {
    out.chunks(channels).map(|f| [f[from], f[from + 1]]).collect()
}

#[test]
fn la_escucha_previa_solo_suena_en_los_auriculares() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 20.0, RATE, 0.4));
    rig.remote.send(Command::Crossfader(0.0));
    rig.play(0);
    rig.remote.send(Command::Preview(Some(preview_of(1000.0, 3.0, 44_100))));
    rig.render_channels(0.2, 4);
    let out = rig.render_channels(0.5, 4);
    near(amplitude(&pair(&out, 4, 0), 220.0), 0.4, 0.01);
    near(amplitude(&pair(&out, 4, 0), 1000.0), 0.0, 1e-4);
    near(amplitude(&pair(&out, 4, 2), 1000.0), 0.4, 0.01);
    near(amplitude(&pair(&out, 4, 2), 220.0), 0.0, 1e-4);
    // Parar, seguir y buscar otro punto, sin chasquidos.
    let mut all = Vec::new();
    for command in [Command::PreviewPlay(false), Command::PreviewPlay(true), Command::PreviewSeek(88_200.0), Command::Preview(None)] {
        rig.remote.send(command);
        all.extend(pair(&rig.render_channels(0.1, 4), 4, 2));
    }
    assert!(steepest(&all) < 0.06, "{}", steepest(&all));
    let tail = pair(&rig.render_channels(0.1, 4), 4, 2);
    assert!(tail.iter().flatten().all(|v| *v == 0.0));
    assert!(!rig.remote.shared.preview.1.load(Relaxed));
}

#[test]
fn la_escucha_previa_termina_y_se_puede_repetir() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Preview(Some(preview_of(500.0, 0.3, 48_000))));
    rig.render_channels(0.6, 4);
    let state = rig.remote.shared.clone();
    assert!(!state.preview.1.load(Relaxed) && state.preview.0.get() == 0.0);
    rig.remote.send(Command::PreviewPlay(true));
    rig.render_channels(0.1, 4);
    near(state.preview.0.get(), 4_800.0, 500.0);
}

#[test]
fn sin_auriculares_la_escucha_previa_suena_en_los_altavoces_pero_nunca_sobre_una_mezcla() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 20.0, RATE, 0.4));
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Preview(Some(preview_of(1000.0, 5.0, RATE))));
    near(amplitude(&rig.settled(), 1000.0), 0.4, 0.01);
    rig.play(0);
    let out = rig.settled();
    near(amplitude(&out, 1000.0), 0.0, 1e-4);
    near(amplitude(&out, 220.0), 0.4, 0.01);
    // Con un cable en Y ya hay auriculares: solo a la derecha.
    rig.remote.send(Command::Output(Output::Split));
    let split = rig.settled();
    let right: Vec<[f32; 2]> = split.iter().map(|s| [s[1]; 2]).collect();
    near(amplitude(&split, 1000.0), 0.0, 1e-4);
    near(amplitude(&right, 1000.0), 0.4, 0.01);
}

#[test]
fn los_auriculares_van_a_otro_dispositivo() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 20.0, RATE, 0.4));
    rig.load(1, tone(1000.0, 20.0, RATE, 0.4));
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Monitor { deck: 1, on: true });
    let (line, mut receiver) = phones::line(RATE);
    receiver.set_rate(44_100);
    rig.remote.send(Command::Phones(Some(line)));
    rig.play(0);
    rig.play(1);
    let mut heard = Vec::new();
    let mut main = Vec::new();
    for _ in 0..100 {
        main.extend(rig.render(0.01));
        let mut out = [0.0; 882];
        receiver.render(&mut out, 2);
        // Se mide como si fuera a 48 kHz: el tono sube en esa proporción.
        heard.extend(pair(&out, 2, 0));
    }
    let up = 48_000.0 / 44_100.0;
    near(amplitude(&main[24_000..], 220.0), 0.4, 0.01);
    near(amplitude(&main[24_000..], 1000.0), 0.0, 1e-4);
    near(amplitude(&heard[20_000..], 1000.0 * up), 0.4, 0.01);
    near(amplitude(&heard[20_000..], 220.0 * up), 0.0, 1e-3);
}

/// Un tono por parte: batería, bajo, otros y voz.
const PART_HZ: [f64; PARTS] = [3000.0, 110.0, 440.0, 1000.0];

/// Canción hecha de cuatro tonos, y sus partes.
fn in_parts(seconds: f64, rate: u32) -> (Arc<Track>, Arc<Stems>) {
    let parts = PART_HZ.map(|hz| tone(hz, seconds, rate, 0.1));
    let sum = |i: usize| -> i16 { parts.iter().map(|p| p.samples[i][0]).sum() };
    let samples = (0..parts[0].samples.len()).map(|i| [sum(i); 2]).collect();
    let track = Arc::new(Track::from_samples("partes", samples, rate));
    let stems = Stems::new(&track, [0, 1, 3].map(|p| parts[p].samples.clone()));
    (track, Arc::new(stems))
}

fn with_stems(rate: u32) -> Rig {
    let (track, stems) = in_parts(20.0, rate);
    let mut rig = Rig::new();
    rig.load(0, track);
    rig.remote.send(Command::Stems { deck: 0, stems });
    // Todo a la izquierda: el plato A suena a su nivel.
    rig.remote.send(Command::Crossfader(0.0));
    rig.play(0);
    rig
}

impl Rig {
    fn part(&mut self, part: usize, controls: PartControls) {
        self.remote.send(Command::Part { deck: 0, part, controls });
    }
}

const MUTED: PartControls =
    PartControls { volume: 1.0, muted: true, filter: 0.0, filter_on: false, send: 1.0, send_on: true };

#[test]
fn con_los_mandos_en_su_sitio_los_stems_no_cambian_nada() {
    let mut rig = with_stems(44_100);
    let mut plain = Rig::new();
    plain.load(0, in_parts(20.0, 44_100).0);
    plain.remote.send(Command::Crossfader(0.0));
    plain.play(0);
    assert!(rig.render(1.0) == plain.render(1.0));
    // Al tocar un mando y devolverlo, vuelve a sonar la canción tal cual.
    rig.part(2, MUTED);
    let changed = rig.render(0.5);
    assert!(difference(&changed, &plain.render(0.5)) > 0.01);
    rig.part(2, PartControls::default());
    rig.render(1.0);
    plain.render(1.0);
    assert!(rig.render(0.5) == plain.render(0.5));
}

#[test]
fn cada_parte_se_calla_y_baja_por_su_cuenta() {
    for (rate, tempo) in [(44_100, 1.0), (48_000, 1.0), (44_100, 1.06), (48_000, 0.92)] {
        for part in 0..PARTS {
            let mut rig = with_stems(rate);
            rig.remote.send(Command::Tempo { deck: 0, ratio: tempo });
            let whole = rig.settled();
            rig.part(part, MUTED);
            let without = rig.settled();
            rig.part(part, PartControls { volume: 0.5, ..PartControls::default() });
            let half = rig.settled();
            for (other, hz) in PART_HZ.into_iter().enumerate() {
                near(amplitude(&whole, hz), 0.1, 0.006);
                near(amplitude(&without, hz), if other == part { 0.0 } else { 0.1 }, 0.006);
                near(amplitude(&half, hz), if other == part { 0.05 } else { 0.1 }, 0.006);
            }
        }
    }
}

#[test]
fn el_filtro_de_una_parte_no_toca_las_demas() {
    let mut rig = with_stems(44_100);
    rig.part(0, PartControls { filter: -0.8, filter_on: true, ..PartControls::default() });
    rig.part(3, PartControls { filter: -0.8, filter_on: false, ..PartControls::default() });
    let out = rig.settled();
    assert!(amplitude(&out, PART_HZ[0]) < 0.01);
    for part in 1..PARTS {
        near(amplitude(&out, PART_HZ[part]), 0.1, 0.002);
    }
}

#[test]
fn cada_parte_decide_cuanto_va_a_los_efectos() {
    // Un eco se oye al parar: ahí solo está lo que ha entrado en el efecto.
    let tail = |sends: [PartControls; PARTS]| {
        let mut rig = with_stems(44_100);
        rig.remote.send(Command::Fx { unit: 0, controls: unit(Kind::Delay, 0.8) });
        rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: true });
        sends.into_iter().enumerate().for_each(|(part, controls)| rig.part(part, controls));
        rig.render(2.0);
        let dry = rig.render(0.5);
        rig.remote.send(Command::Play { deck: 0, on: false });
        rig.render(0.05);
        (dry, rig.render(0.25))
    };
    let off = PartControls { send_on: false, ..PartControls::default() };
    let (_, all) = tail([PartControls::default(); PARTS]);
    let (_, voice) = tail([off, off, off, PartControls::default()]);
    let (dry, none) = tail([off; PARTS]);
    let (_, half) = tail([off, off, off, PartControls { send: 0.5, ..PartControls::default() }]);
    let heard = |audio: &[[f32; 2]]| PART_HZ.map(|hz| amplitude(audio, hz));
    let (all, voice, none, half) = (heard(&all), heard(&voice), heard(&none), heard(&half));
    assert!(all.iter().all(|a| *a > 0.004), "{all:?}");
    near(voice[3], all[3], 0.1 * all[3]);
    near(half[3], all[3] / 2.0, 0.1 * all[3]);
    assert!(voice[..3].iter().chain(&none).all(|a| *a < 0.0005), "{voice:?} {none:?}");
    // Sin envío, la canción suena igual que siempre.
    PART_HZ.into_iter().for_each(|hz| near(amplitude(&dry, hz), 0.1, 0.003));
}

#[test]
fn tocar_las_partes_no_da_chasquidos() {
    for tempo in [1.0, 1.05] {
        let mut rig = with_stems(44_100);
        rig.remote.send(Command::Tempo { deck: 0, ratio: tempo });
        let limit = steepest(&rig.settled()) * 1.25;
        for (part, muted) in [(3, true), (0, true), (3, false), (0, false), (1, true), (1, false)] {
            rig.part(part, if muted { MUTED } else { PartControls::default() });
            let out = rig.render(0.3);
            assert!(steepest(&out) < limit, "{} con {limit}", steepest(&out));
        }
        // La vuelta a la canción entera, saltos y bucles con partes calladas.
        assert!(steepest(&rig.render(1.0)) < limit);
        rig.part(2, MUTED);
        rig.render(0.2);
        rig.remote.send(Command::Seek { deck: 0, frame: 200_000.0 });
        assert!(steepest(&rig.render(0.3)) < limit);
        rig.remote.send(Command::Loop { deck: 0, beats: Some(0.5) });
        let looped = rig.render(1.0);
        assert!(steepest(&looped) < limit);
        assert!(amplitude(&looped[24_000..], PART_HZ[2]) < 0.02, "lo callado vuelve en el bucle");
    }
}

#[test]
fn otra_cancion_empieza_sin_los_stems_de_la_anterior() {
    let mut rig = with_stems(44_100);
    rig.part(0, MUTED);
    rig.render(0.5);
    rig.remote.send(Command::Play { deck: 0, on: false });
    rig.render(0.1);
    rig.load(0, tone(PART_HZ[0], 5.0, 44_100, 0.2));
    rig.play(0);
    near(amplitude(&rig.settled(), PART_HZ[0]), 0.2, 0.002);
}

#[test]
fn una_parte_callada_antes_de_empezar_no_se_oye_ni_al_principio() {
    let (track, stems) = in_parts(5.0, 44_100);
    let mut rig = Rig::new();
    rig.load(0, track);
    rig.remote.send(Command::Stems { deck: 0, stems });
    (0..PARTS).for_each(|part| rig.part(part, MUTED));
    rig.render(0.1);
    rig.play(0);
    assert!(loudest(&rig.render(0.5)) < 1e-4);
}

fn remix_grid(bpm: f64) -> Arc<Grid> {
    Arc::new(Grid::constant(0.0, 60.0 / bpm * remix::RATE as f64))
}

/// Un sonido entero que se repite, a tantos golpes por minuto.
fn looped(cell: usize, sound: &Arc<Track>, bpm: f64) -> Shot {
    let play = Play {
        start: 0.0,
        end: sound.samples.len() as f64,
        beat: 60.0 / bpm * sound.sample_rate as f64,
        looped: true,
        reverse: false,
        synced: true,
        gain: 1.0,
        semitones: 0.0,
    };
    Shot { cell, sound: sound.clone(), play }
}

/// Sesenta y ocho órdenes que pasan por todo lo que hace un plato de remezcla. Los
/// sonidos no tienen más dueño que el motor.
fn remix_session() -> Vec<Command> {
    let sound = |hz: f64| tone(hz, 0.5, 44_100, 0.3);
    let once = |cell: usize, hz: f64| {
        let shot = looped(cell, &sound(hz), 120.0);
        Shot { play: Play { looped: false, reverse: cell == 1, ..shot.play }, ..shot }
    };
    let mut all = Vec::new();
    all.extend((0..DECKS).map(|deck| Command::Remix { deck, grid: remix_grid(130.0) }));
    all.extend((0..DECKS).map(|deck| Command::Quantum { deck, beats: None }));
    all.extend((0..DECKS).map(|deck| Command::Sequence { deck, sequence: Some(Box::new(Sequence::new(0.25))) }));
    all.extend((0..DECKS).map(|deck| Command::Fire { deck, column: 0, shot: looped(0, &sound(300.0), 120.0) }));
    all.extend((0..DECKS).map(|deck| Command::Fire { deck, column: deck, shot: once(1, 500.0) }));
    let play = Play { semitones: 2.0, reverse: true, ..looped(0, &sound(1.0), 120.0).play };
    all.extend((0..DECKS).map(|deck| Command::Retouch { deck, column: 0, cell: 0, play }));
    let controls = ColumnControls { filter: 0.5, fx: false, monitor: true, punch: true, ..ColumnControls::default() };
    all.extend((0..DECKS).map(|deck| Command::Column { deck, column: 0, controls }));
    all.extend((0..DECKS).map(|deck| Command::Fire { deck, column: 0, shot: looped(2, &sound(400.0), 125.0) }));
    all.extend((0..DECKS).map(|deck| Command::DubSequence { deck, on: true }));
    all.extend((0..DECKS).map(|deck| Command::Let { deck, column: deck, cell: 1 }));
    all.extend((0..DECKS).map(|deck| Command::Fill { deck, column: 0, cell: 2, shot: Some(looped(2, &sound(450.0), 125.0)) }));
    all.extend((0..DECKS).map(|deck| Command::Grid { deck, grid: Some(remix_grid(128.0)) }));
    all.extend((0..DECKS).map(|deck| Command::Play { deck, on: false }));
    all.extend((0..DECKS).map(|deck| Command::Play { deck, on: true }));
    all.extend((0..DECKS).map(|deck| Command::Hush { deck, column: 0 }));
    all.extend((0..DECKS).map(|deck| Command::Fire { deck, column: 3, shot: looped(3, &sound(700.0), 125.0) }));
    all.extend((0..DECKS).map(|deck| Command::Load { deck, track: sound(200.0), grid: None }));
    all
}

/// Plato de remezcla en B y, en A, una pista de golpes a 124 BPM que ya suena.
fn remix_rig(bpm: f64) -> Rig {
    let a = grid(124.0, 0.30, 44_100);
    let mut rig = Rig::new();
    rig.load_with_grid(0, clicks(&a, 100.0, 44_100, 800.0), &a);
    rig.play(0);
    rig.render(3.21);
    rig.remote.send(Command::Remix { deck: 1, grid: remix_grid(bpm) });
    rig
}

fn alone(rig: &mut Rig) {
    rig.remote.send(Command::Crossfader(1.0));
}

#[test]
fn un_sonido_lanzado_cae_a_tiempo_con_el_maestro_y_no_se_desvia() {
    // Bucles de distinto tempo y frecuencia, en un plato que a su vez sigue a otro.
    for (bpm, rate) in [(124.0, 48_000), (118.0, 44_100)] {
        let mut rig = remix_rig(100.0);
        rig.sync(1);
        rig.render(0.1);
        let sound = clicks(&grid(bpm, 0.0, rate), 240.0 / bpm, rate, 2000.0);
        rig.remote.send(Command::Fire { deck: 1, column: 2, shot: looped(5, &sound, bpm) });
        rig.render(0.01);
        assert!(rig.playing(1), "lanzar un sonido arranca el plato");
        rig.render(60.0);
        near(rig.tempo(1), 124.0 / 100.0, 1e-9);
        alone(&mut rig);
        rig.render(0.2);
        let base = grid(124.0, 0.30, 44_100).beat_at(rig.position(0));
        let found = hits(&rig.render(4.0));
        assert!(found.len() >= 7, "{found:?}");
        for t in found.iter().skip(1) {
            let beat = base + t * 124.0 / 60.0;
            near(beat - beat.round(), 0.0, 0.012);
        }
    }
}

#[test]
fn los_sonidos_esperan_su_golpe_y_se_relevan_en_la_misma_columna() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Quantum { deck: 0, beats: Some(1.0) });
    rig.remote.send(Command::Crossfader(0.0));
    let shown = |rig: &Rig| {
        let c = &rig.remote.shared.decks[0].columns[0];
        (c.cell.load(Relaxed), c.next.load(Relaxed), c.stopping.load(Relaxed))
    };
    let (low, high) = (tone(500.0, 2.0, RATE, 0.4), tone(2000.0, 2.0, RATE, 0.4));
    // Con el plato parado y vacío, el primero suena en el acto.
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot: looped(3, &low, 120.0) });
    let out = rig.render(0.2);
    assert_eq!(shown(&rig), (3, CELLS, false));
    near(amplitude(&out[2400..], 500.0), 0.4, 0.02);
    // El segundo espera al golpe, que llega a los 0,5 s.
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot: looped(4, &high, 120.0) });
    let out = rig.render(0.29);
    assert_eq!(shown(&rig), (3, 4, false));
    near(amplitude(&out, 2000.0), 0.0, 0.001);
    rig.render(0.02);
    let out = rig.render(0.2);
    assert_eq!(shown(&rig), (4, CELLS, false));
    near(amplitude(&out, 2000.0), 0.4, 0.02);
    near(amplitude(&out, 500.0), 0.0, 0.001);
    rig.remote.send(Command::Hush { deck: 0, column: 0 });
    rig.render(0.1);
    assert_eq!(shown(&rig), (4, CELLS, true));
    rig.render(0.3);
    assert_eq!(shown(&rig), (CELLS, CELLS, false));
    assert!(loudest(&rig.render(0.2)) < 1e-4);
}

#[test]
fn un_sonido_suelto_termina_solo_y_uno_sin_sincronizar_va_a_su_velocidad() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Tempo { deck: 0, ratio: 1.2 });
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Column { deck: 0, column: 0, controls: ColumnControls { keylock: false, ..Default::default() } });
    let sound = tone(1000.0, 1.0, 44_100, 0.4);
    let mut shot = looped(0, &sound, 120.0);
    (shot.play.looped, shot.play.synced) = (false, false);
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot: shot.clone() });
    let out = rig.render(1.5);
    near(amplitude(&out[4800..43_200], 1000.0), 0.4, 0.01);
    assert!(loudest(&out[..47_000]) > 0.3 && loudest(&out[48_400..]) < 1e-4);
    assert!(rig.playing(0), "el plato sigue contando");
    // Sincronizado y sin conservar el tono, va un 20 % más rápido y más agudo.
    shot.play.synced = true;
    rig.remote.send(Command::Quantum { deck: 0, beats: None });
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot });
    let out = rig.render(1.5);
    near(amplitude(&out[4800..33_600], 1200.0), 0.4, 0.01);
    assert!(loudest(&out[40_400..]) < 1e-4);
}

#[test]
fn una_columna_conserva_el_tono_y_lo_cambia_por_semitonos() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Tempo { deck: 0, ratio: 1.1 });
    rig.remote.send(Command::Crossfader(0.0));
    let sound = tone(1000.0, 4.0, 44_100, 0.4);
    let shot = looped(0, &sound, 120.0);
    let play = Play { semitones: 12.0, ..shot.play };
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot });
    let out = rig.settled();
    near(amplitude(&out, 1000.0), 0.4, 0.02);
    rig.remote.send(Command::Retouch { deck: 0, column: 0, cell: 0, play });
    let out = rig.settled();
    near(amplitude(&out, 2000.0), 0.4, 0.03);
    near(amplitude(&out, 1000.0), 0.0, 0.01);
}

#[test]
fn lanzar_parar_y_retocar_no_da_chasquidos() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Quantum { deck: 0, beats: None });
    rig.remote.send(Command::Crossfader(0.0));
    // Un número entero de ciclos, como un bucle bien cortado, y otro que no lo está.
    let sound = tone(100.0, 1.23, RATE, 0.4);
    let shot = looped(0, &sound, 120.0);
    let play = shot.play;
    let cut = Play { start: 2_120.0, end: play.end - 1_000.0, reverse: true, ..play };
    let once = Shot { cell: 1, play: Play { looped: false, end: 20_120.0, ..play }, ..shot.clone() };
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot: shot.clone() });
    rig.render(0.1);
    let normal = steepest(&rig.render(0.2));
    let mut out = Vec::new();
    for command in [
        Command::Fire { deck: 0, column: 0, shot: shot.clone() },
        Command::Retouch { deck: 0, column: 0, cell: 0, play: cut },
        Command::Play { deck: 0, on: false },
        Command::Play { deck: 0, on: true },
        Command::Let { deck: 0, column: 0, cell: 0 },
        Command::Fire { deck: 0, column: 0, shot: once },
        Command::Column { deck: 0, column: 0, controls: ColumnControls { muted: true, ..Default::default() } },
        Command::Column { deck: 0, column: 0, controls: ColumnControls::default() },
        Command::Fire { deck: 0, column: 0, shot },
        Command::Tempo { deck: 0, ratio: 1.05 },
        Command::Hush { deck: 0, column: 0 },
    ] {
        rig.remote.send(command);
        out.extend(rig.render(0.53));
    }
    let worst = steepest(&out);
    assert!(worst < normal * 3.0, "escalón de {worst}, y lo normal es {normal}");
}

#[test]
fn punch_entra_por_donde_iria() {
    // El sonido es un tono que sube de volumen, así que se sabe por dónde va.
    let ramp: Vec<[i16; 2]> =
        (0..RATE * 2).map(|i| [((i as f64 * 2.0 * PI * 500.0 / RATE as f64).sin() * i as f64 / 96_000.0 * 30_000.0) as i16; 2]).collect();
    let sound = Arc::new(Track::from_samples("rampa", ramp, RATE));
    for punch in [false, true] {
        let mut rig = Rig::new();
        rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
        rig.remote.send(Command::Crossfader(0.0));
        rig.remote.send(Command::Column { deck: 0, column: 0, controls: ColumnControls { punch, ..Default::default() } });
        rig.remote.send(Command::Fire { deck: 0, column: 0, shot: looped(0, &sound, 120.0) });
        rig.render(0.9);
        // Entra a los dos golpes, que son un segundo: la mitad del sonido.
        rig.remote.send(Command::Fire { deck: 0, column: 0, shot: looped(1, &sound, 120.0) });
        rig.render(0.15);
        let expected = if punch { 0.525 } else { 0.025 };
        near(loudest(&rig.render(0.01)) as f64, expected * 30_000.0 / 32_768.0, 0.03);
    }
}

#[test]
fn una_columna_puede_ir_sin_efectos_y_solo_a_los_auriculares() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Crossfader(1.0));
    let (low, high) = (tone(500.0, 2.0, RATE, 0.2), tone(2000.0, 2.0, RATE, 0.2));
    for (column, sound) in [&low, &high].into_iter().enumerate() {
        rig.remote.send(Command::Fire { deck: 0, column, shot: looped(0, sound, 120.0) });
    }
    rig.remote.send(Command::Column { deck: 0, column: 1, controls: ColumnControls { monitor: true, fx: false, ..Default::default() } });
    rig.render_channels(0.3, 4);
    let out = rig.render_channels(0.5, 4);
    let (main, phones) = (pair(&out, 4, 0), pair(&out, 4, 2));
    assert!(loudest(&main) < 1e-4, "el crossfader está al otro lado");
    near(amplitude(&phones, 2000.0), 0.2, 0.01);
    near(amplitude(&phones, 500.0), 0.0, 0.001);
    // Ring Mod al máximo se lleva la frecuencia original, pero no la de la columna sin efectos.
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::FxAssign { deck: 0, unit: 0, on: true });
    rig.remote.send(Command::Fx { unit: 0, controls: unit(Kind::RingMod, 0.5) });
    rig.render(0.3);
    let out = rig.render(0.5);
    near(amplitude(&out, 2000.0), 0.2, 0.02);
    assert!(amplitude(&out, 500.0) < 0.1);
}

#[test]
fn un_plato_de_remezcla_puede_ser_el_maestro_y_cambiar_de_tempo() {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(100.0) });
    let sound = tone(500.0, 2.4, RATE, 0.2);
    rig.remote.send(Command::Fire { deck: 0, column: 0, shot: looped(0, &sound, 100.0) });
    rig.render(0.5);
    let b = grid(110.0, 0.2, 44_100);
    rig.load_with_grid(1, clicks(&b, 30.0, 44_100, 900.0), &b);
    rig.sync(1);
    rig.play(1);
    rig.render(1.0);
    assert_eq!(rig.remote.shared.master.load(Relaxed), 0);
    near(rig.tempo(1), 100.0 / 110.0, 1e-9);
    rig.remote.send(Command::Grid { deck: 0, grid: Some(remix_grid(120.0)) });
    rig.render(3.0);
    near(rig.tempo(1), 120.0 / 110.0, 1e-9);
    near(rig.remote.shared.decks[1].phase.get() as f64, 0.0, 0.01);
}

/// Plato de remezcla a 120 BPM con cuantización de un cuarto de golpe.
fn sequence_rig() -> Rig {
    let mut rig = Rig::new();
    rig.remote.send(Command::Remix { deck: 0, grid: remix_grid(120.0) });
    rig.remote.send(Command::Quantum { deck: 0, beats: Some(0.25) });
    rig.remote.send(Command::Crossfader(0.0));
    rig
}

fn stage(rig: &Rig) -> sequence::Stage {
    rig.remote.shared.decks[0].sequence.stage()
}

/// Un golpe suelto.
fn hit(cell: usize) -> Shot {
    let sound = clicks(&grid(120.0, 0.0, RATE), 0.2, RATE, 2000.0);
    let shot = looped(cell, &sound, 120.0);
    Shot { play: Play { looped: false, synced: false, ..shot.play }, ..shot }
}

fn fire(rig: &mut Rig, column: usize, shot: Shot) {
    rig.remote.send(Command::Fire { deck: 0, column, shot });
}

/// Comprueba que los golpes de la salida caen donde se dice. El tramo empieza en el golpe `from`.
fn expect_hits(out: &[[f32; 2]], from: f64, beats: &[f64]) {
    let found: Vec<f64> = hits(out).iter().map(|t| from + t * 2.0).collect();
    assert_eq!(found.len(), beats.len(), "{found:?}, y se esperaban {beats:?}");
    found.iter().zip(beats).for_each(|(found, beat)| near(*found, *beat, 0.01));
}

#[test]
fn una_secuencia_repite_lo_que_se_lanzo_en_su_golpe() {
    use sequence::Stage::*;
    let mut rig = sequence_rig();
    rig.remote.send(Command::Sequence { deck: 0, sequence: Some(Box::new(Sequence::new(4.0))) });
    rig.render(0.3);
    assert_eq!(stage(&rig), Armed);
    fire(&mut rig, 0, hit(0));
    rig.render(0.7);
    assert_eq!(stage(&rig), First);
    // Al segundo va por el golpe 1,4 y entra en el 1,5. El otro, en el 3,25.
    fire(&mut rig, 1, hit(5));
    rig.render(0.88);
    fire(&mut rig, 0, hit(1));
    rig.render(0.37);
    assert_eq!(stage(&rig), First);
    // Desde el golpe 3,9, cuatro vueltas más.
    let out = rig.render(8.0);
    assert_eq!(stage(&rig), Playing);
    let laps = |steps: &[f64], laps: std::ops::Range<i32>| -> Vec<f64> {
        laps.flat_map(|lap| steps.iter().map(move |s| s + 4.0 * lap as f64)).collect()
    };
    expect_hits(&out, 3.9, &laps(&[0.0, 1.5, 3.25], 1..5));
    let seen: Vec<Step> = rig.remote.shared.decks[0].sequence.steps().collect();
    let step = |at, column, cell| Step { at, column, cell: Some(cell) };
    assert_eq!(seen, [step(0.0, 0, 0), step(1.5, 1, 5), step(3.25, 0, 1)]);

    // Encima se graba otro golpe, en el 2,75 de la vuelta, y se queda.
    rig.remote.send(Command::DubSequence { deck: 0, on: true });
    rig.render(1.35);
    assert_eq!(stage(&rig), Over);
    fire(&mut rig, 3, hit(2));
    rig.render(1.65);
    assert_eq!(stage(&rig), Playing);
    let out = rig.render(4.0);
    expect_hits(&out, 1.9, &laps(&[2.75, 3.25, 4.0, 5.5], 0..2));

    // Parada no suena, ni siquiera lo que ya estaba esperando.
    rig.remote.send(Command::RunSequence { deck: 0, on: false });
    assert!(hits(&rig.render(3.0)).is_empty());
    assert!(rig.playing(0));
    // Al volver empieza por el principio, en el siguiente cuarto de golpe: el 0 del plato es ahora el 1,9.
    rig.remote.send(Command::RunSequence { deck: 0, on: true });
    expect_hits(&rig.render(2.5), 3.9, &[4.0, 5.5, 6.75, 7.25, 8.0]);
    // Y con el plato parado, arranca también el plato.
    rig.remote.send(Command::RunSequence { deck: 0, on: false });
    rig.remote.send(Command::Play { deck: 0, on: false });
    assert!(hits(&rig.render(1.0)).is_empty());
    rig.remote.send(Command::RunSequence { deck: 0, on: true });
    assert_eq!(hits(&rig.render(1.9)).len(), 4);
    // Al borrarla no queda nada.
    rig.remote.send(Command::Sequence { deck: 0, sequence: None });
    assert!(hits(&rig.render(3.0)).is_empty());
    assert_eq!((stage(&rig), rig.remote.shared.decks[0].sequence.steps().count()), (Empty, 0));
}

#[test]
fn una_secuencia_recuerda_los_silencios_y_los_cambios_de_una_celda() {
    let mut rig = sequence_rig();
    let (low, high) = (tone(500.0, 2.0, RATE, 0.3), tone(1500.0, 2.0, RATE, 0.3));
    rig.remote.send(Command::Sequence { deck: 0, sequence: Some(Box::new(Sequence::new(4.0))) });
    let count = |rig: &Rig| rig.remote.shared.decks[0].sequence.steps().count();
    fire(&mut rig, 0, looped(0, &low, 120.0));
    // Una celda de las que se mantienen suena de 0,5 a 0,6 s.
    rig.render(0.45);
    let held = looped(3, &high, 120.0);
    fire(&mut rig, 1, held.clone());
    rig.render(0.15);
    rig.remote.send(Command::Let { deck: 0, column: 1, cell: 3 });
    rig.render(0.35);
    rig.remote.send(Command::Hush { deck: 0, column: 0 });
    rig.render(0.77);
    assert_eq!(count(&rig), 4);
    // Si se suelta antes de que llegue a sonar, no cuenta.
    fire(&mut rig, 1, held);
    rig.render(0.01);
    assert_eq!(count(&rig), 5);
    rig.remote.send(Command::Let { deck: 0, column: 1, cell: 3 });
    rig.render(0.27);
    assert_eq!(count(&rig), 4);
    // Van dos segundos: empieza la segunda vuelta.
    let lap = rig.render(2.0);
    near(amplitude(&lap[2400..45_000], 500.0), 0.3, 0.01);
    near(amplitude(&lap[25_000..28_600], 1500.0), 0.3, 0.02);
    near(amplitude(&lap[30_000..45_000], 1500.0), 0.0, 0.001);
    assert!(loudest(&lap[50_400..95_000]) < 1e-3, "se calla a la mitad");
    // Otro sonido en la celda cambia lo que lanza; sin ninguno, no lanza nada.
    rig.remote.send(Command::Fill { deck: 0, column: 0, cell: 0, shot: Some(looped(0, &high, 120.0)) });
    rig.render(2.0);
    let lap = rig.render(2.0);
    near(amplitude(&lap[2400..21_600], 1500.0), 0.3, 0.01);
    near(amplitude(&lap[2400..21_600], 500.0), 0.0, 0.001);
    rig.remote.send(Command::Fill { deck: 0, column: 0, cell: 0, shot: None });
    rig.render(2.0);
    let lap = rig.render(2.0);
    assert!(loudest(&lap[..21_600]) < 1e-3 && loudest(&lap[25_000..28_000]) > 0.2);
}

#[test]
fn una_secuencia_guardada_suena_igual_y_sigue_a_otro_plato() {
    let steps = [(0.0, Some(0)), (1.0, Some(0)), (2.5, Some(4)), (3.0, None)].map(|(at, cell)| Step { at, column: 2, cell });
    let saved = || Some(Box::new(Sequence::from_steps(4.0, &steps, |_, cell| Some(hit(cell)))));
    // En un plato recién cargado empieza por el primer golpe, también si no hay a quién seguir.
    for synced in [false, true] {
        let mut rig = sequence_rig();
        rig.remote.send(Command::Sequence { deck: 0, sequence: saved() });
        if synced {
            rig.sync(0);
        }
        rig.render(0.5);
        rig.remote.send(Command::RunSequence { deck: 0, on: true });
        let mut out = vec![[0.0; 2]; 4800];
        out.extend(rig.render(3.0));
        expect_hits(&out, -0.2, &[0.0, 1.0, 2.5, 4.0, 5.0]);
    }
    let mut rig = remix_rig(100.0);
    rig.sync(1);
    rig.remote.send(Command::Quantum { deck: 1, beats: Some(4.0) });
    rig.remote.send(Command::Sequence { deck: 1, sequence: saved() });
    rig.remote.send(Command::RunSequence { deck: 1, on: true });
    alone(&mut rig);
    rig.render(30.0);
    let base = grid(124.0, 0.30, 44_100).beat_at(rig.position(0));
    let found: Vec<f64> = hits(&rig.render(8.0)).iter().map(|t| base + t * 124.0 / 60.0).collect();
    assert!((11..=14).contains(&found.len()), "{found:?}");
    for beat in &found {
        let place = beat * 2.0;
        near(place - place.round(), 0.0, 0.024);
    }
    let gaps: Vec<f64> = found.windows(2).map(|w| ((w[1] - w[0]) * 2.0).round() / 2.0).collect();
    assert!(gaps.windows(3).all(|g| (g.iter().sum::<f64>() - 4.0).abs() < 1e-9), "{gaps:?}");
}

fn record_loop(rig: &mut Rig, beats: u32) {
    let reel = (rig.remote.shared.looper.stage() == Stage::Empty).then(|| Reel::for_beats(beats, 120.0, RATE));
    rig.remote.send(Command::LoopRecord { reel, beats });
}

#[test]
fn el_bucle_grabado_sigue_a_tiempo_sin_el_plato() {
    let beats = grid(120.0, 0.0, RATE);
    let mut rig = rig_with(clicks(&beats, 60.0, RATE, 900.0));
    rig.remote.send(Command::LoopMix(1.0));
    rig.play(0);
    rig.render(1.05);
    record_loop(&mut rig, 4);
    rig.render(1.0);
    assert_eq!(rig.remote.shared.looper.stage(), Stage::Recording);
    rig.render(1.5);
    assert_eq!(rig.remote.shared.looper.stage(), Stage::Ready);
    rig.remote.send(Command::Play { deck: 0, on: false });
    // Van 3,55 s, y los golpes caen cada medio segundo.
    let heard = hits(&rig.render(4.0));
    assert_eq!(heard.len(), 8, "{heard:?}");
    // El limitador retrasa todo 2 ms.
    heard.iter().enumerate().for_each(|(i, at)| near(*at, 0.452 + 0.5 * i as f64, 0.002));

    rig.remote.send(Command::LoopPlay(false));
    assert!(hits(&rig.render(1.0)).is_empty());
    rig.remote.send(Command::LoopPlay(true));
    let back = hits(&rig.render(1.0));
    assert_eq!(back.len(), 2);
    near(back[0], 0.452, 0.002);
    rig.remote.send(Command::LoopDelete);
    rig.render(0.5);
    assert_eq!(rig.remote.shared.looper.stage(), Stage::Empty);
    assert!(hits(&rig.render(1.0)).is_empty());
}

#[test]
fn graba_un_canal_bajado_los_auriculares_o_la_mezcla() {
    for (source, hz) in [(Source::Deck(1), 1000.0), (Source::Phones, 1700.0), (Source::Main, 220.0)] {
        let mut rig = rig_with(tone(220.0, 30.0, RATE, 0.3));
        rig.load(1, tone(1000.0, 30.0, RATE, 0.3));
        rig.load(2, tone(1700.0, 30.0, RATE, 0.3));
        for deck in [1, 2] {
            rig.remote.send(Command::Volume { deck, gain: 0.0 });
        }
        rig.remote.send(Command::Monitor { deck: 2, on: true });
        rig.remote.send(Command::LoopSource(source));
        rig.remote.send(Command::LoopMix(1.0));
        (0..3).for_each(|deck| rig.play(deck));
        rig.render(0.02);
        record_loop(&mut rig, 4);
        rig.render(2.1);
        (0..3).for_each(|deck| rig.remote.send(Command::Play { deck, on: false }));
        rig.render(0.3);
        let heard = rig.render(0.5);
        for tone in [220.0, 1000.0, 1700.0] {
            near(amplitude(&heard, tone), if tone == hz { 0.3 } else { 0.0 }, 0.01);
        }
    }
}

#[test]
fn la_grabadora_de_bucles_no_reserva_memoria_mientras_suena() {
    let mut rig = Rig::new();
    let mut out = vec![0.0; BLOCK * 2];
    let track = tone(300.0, 20.0, 44_100, 0.5);
    rig.load_with_grid(0, track, &grid(240.0, 0.0, 44_100));
    rig.play(0);
    let mut reels: Vec<Reel> = (0..3).map(|_| Reel::for_beats(4, 240.0, RATE)).collect();
    let (copy, _heard) = rtrb::RingBuffer::new(RATE as usize * 2);
    let mut copy = Some(copy);
    let mut measured = 0;
    for step in 0..600 {
        let command = match step {
            5 | 420 | 560 => Some(Command::LoopRecord { reel: reels.pop(), beats: 4 }),
            130 | 260 | 280 => Some(Command::LoopRecord { reel: None, beats: 4 }),
            240 | 250 => Some(Command::LoopUndo),
            300 => Some(Command::LoopSource(Source::Deck(0))),
            320 => copy.take().map(Command::LoopCopy),
            350 => Some(Command::Seek { deck: 0, frame: 30_000.0 }),
            400 | 550 => Some(Command::LoopDelete),
            _ => None,
        };
        command.into_iter().for_each(|c| rig.remote.send(c));
        let before = ALLOCATIONS.get();
        rig.engine.render(&mut out, 2);
        measured += ALLOCATIONS.get() - before;
        if step == 540 {
            assert_eq!(rig.remote.shared.looper.stage(), Stage::Ready);
        }
    }
    assert_eq!(measured, 0);
}

#[test]
fn la_entrada_en_directo_suena_solo_abierta_y_pasa_por_su_canal() {
    let mut rig = Rig::new();
    rig.load(0, tone(220.0, 5.0, RATE, 0.4));
    rig.remote.send(Command::Live { deck: 0 });
    // Un micrófono a 44,1 kHz con la tarjeta a 48, que entrega de 441 en 441 muestras.
    let (mut line, receiver) = phones::line(44_100);
    line.set_burst(441);
    rig.remote.send(Command::LiveInput(Some(Box::new(receiver))));
    rig.remote.send(Command::Crossfader(0.0));
    let mut n = 0;
    let mut feed = |rig: &mut Rig, seconds: f64| {
        let mut heard = Vec::new();
        for _ in 0..(seconds * 100.0) as usize {
            for _ in 0..441 {
                line.push([((n as f64 * 1000.0 / 44_100.0 * 2.0 * PI).sin() * 0.3) as f32; 2]);
                n += 1;
            }
            heard.extend(rig.render(0.01));
        }
        heard
    };
    let closed = feed(&mut rig, 0.5);
    assert!(closed.iter().all(|x| x[0].abs() < 1e-6));
    near(rig.remote.shared.live_level.get() as f64, 0.3, 0.01);

    rig.play(0);
    assert!(steps(&feed(&mut rig, 0.2)) < 0.05, "al abrir no hay chasquido");
    near(amplitude(&feed(&mut rig, 0.5), 1000.0), 0.3, 0.005);
    rig.remote.send(Command::Eq { deck: 0, band: Band::Mid, gain: 0.0 });
    feed(&mut rig, 0.2);
    near(amplitude(&feed(&mut rig, 0.5), 1000.0), 0.0, 0.01);
    rig.remote.send(Command::Eq { deck: 0, band: Band::Mid, gain: 1.0 });

    // Lo que tarda en oírse: se corta la entrada y se mira cuánto sigue saliendo.
    feed(&mut rig, 0.3);
    let rest = rig.render(0.2);
    let late = rest.iter().rposition(|x| x[0].abs() > 0.05).unwrap() as f64 / RATE as f64;
    assert!(late < 0.03, "llega {late} s tarde");

    feed(&mut rig, 0.3);
    rig.remote.send(Command::Play { deck: 0, on: false });
    assert!(steps(&feed(&mut rig, 0.2)) < 0.05, "al cerrar no hay chasquido");
    assert!(feed(&mut rig, 0.2).iter().all(|x| x[0].abs() < 1e-4));

    // Vuelve a ser un plato de pista.
    rig.remote.send(Command::Eject { deck: 0 });
    rig.load(0, tone(220.0, 5.0, RATE, 0.4));
    rig.play(0);
    near(amplitude(&rig.settled(), 220.0), 0.4, 0.01);
}

/// El mayor salto entre dos muestras seguidas.
fn steps(audio: &[[f32; 2]]) -> f32 {
    audio.windows(2).map(|w| (w[1][0] - w[0][0]).abs()).fold(0.0, f32::max)
}

#[test]
fn con_mesa_externa_cada_plato_sale_por_su_par() {
    let mut rig = Rig::new();
    let tones = [220.0, 500.0, 1000.0, 1700.0];
    for (deck, hz) in tones.into_iter().enumerate() {
        rig.load(deck, tone(hz, 20.0, RATE, 0.3));
        rig.remote.send(Command::Volume { deck, gain: 0.2 * deck as f32 });
        rig.play(deck);
    }
    rig.remote.send(Command::Crossfader(0.0));
    rig.remote.send(Command::Output(Output::External));
    let heard = |rig: &mut Rig, channels: usize, pair: usize| -> Vec<[f32; 2]> {
        rig.render_channels(0.2, channels);
        rig.render_channels(0.4, channels).chunks(channels).map(|f| [f[pair * 2], f[pair * 2 + 1]]).collect()
    };
    for pair in 0..DECKS {
        let sound = heard(&mut rig, 8, pair);
        for (deck, hz) in tones.into_iter().enumerate() {
            near(amplitude(&sound, hz), if deck == pair { 0.3 } else { 0.0 }, 0.003);
        }
    }
    // Con cuatro salidas caben dos platos; con dos, vuelve a ser una mezcla normal.
    near(amplitude(&heard(&mut rig, 4, 1), 500.0), 0.3, 0.003);
    // El limitador de la mezcla venía de oír los cuatro platos a todo volumen.
    rig.render(2.0);
    let mixed = heard(&mut rig, 2, 0);
    near(amplitude(&mixed, 220.0), 0.0, 0.003);
    near(amplitude(&mixed, 1000.0), 0.3 * 0.4, 0.003);
}
