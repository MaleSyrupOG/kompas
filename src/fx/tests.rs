//! Cada efecto, por su cuenta y con sonidos fáciles de medir.

use std::time::Instant;

use super::*;

const RATE: f32 = 48_000.0;
/// A 120 golpes por minuto.
const STEP: f64 = 2.0 / RATE as f64;

fn sine(hz: f32, level: f32) -> impl Fn(usize) -> Frame {
    move |n| [level * (TAU * (hz as f64 * n as f64 / RATE as f64).fract() as f32).sin(); 2]
}

/// Lo que sale con los tres mandos en `params`. Se enciende en la muestra `from`.
fn run(kind: Kind, params: [f32; 3], seconds: f32, from: usize, input: impl Fn(usize) -> Frame) -> Vec<Frame> {
    let mut slot = Slot::new(RATE);
    slot.set(kind, false, params, 1.0);
    let mut out: Vec<Frame> = (0..(seconds * RATE) as usize).map(input).collect();
    for (i, part) in out.chunks_mut(SLICE).enumerate() {
        if i == from / SLICE {
            slot.set(kind, true, params, 1.0);
        }
        slot.process(part, Beat { at: (i * SLICE) as f64 * STEP, step: STEP });
    }
    out
}

/// Amplitud de una frecuencia en un canal.
fn level(out: &[Frame], channel: usize, hz: f64) -> f32 {
    let (mut re, mut im, mut total) = (0.0, 0.0, 0.0);
    for (n, x) in out.iter().enumerate() {
        let (sin, cos) = (std::f64::consts::TAU * hz * n as f64 / RATE as f64).sin_cos();
        let window = 1.0 - (std::f64::consts::TAU * n as f64 / out.len() as f64).cos();
        (re, im, total) = (re + x[channel] as f64 * cos * window, im + x[channel] as f64 * sin * window, total + window);
    }
    (2.0 * re.hypot(im) / total) as f32
}

fn power(out: &[Frame]) -> f32 {
    (out.iter().map(|x| x[0] * x[0]).sum::<f32>() / out.len() as f32).sqrt()
}

fn at(seconds: f32) -> usize {
    (seconds * RATE) as usize
}

#[test]
fn los_efectos_tienen_nombres_distintos() {
    let mut names: Vec<_> = Kind::all().flat_map(|k| [k.name().to_string(), format!("{}.", k.short())]).collect();
    let count = names.len();
    names.sort();
    names.dedup();
    assert_eq!(names.len(), count);
    assert!(Kind::all().all(|k| k.short().len() <= 6 && k.defaults().iter().all(|v| (0.0..=1.0).contains(v))));
}

#[test]
fn pitch_y_shifter_mueven_el_tono() {
    // Siete semitonos hacia arriba y doce hacia abajo.
    for (turn, hz) in [(0.5 + 7.0 / 24.0, 600.0 * 2f64.powf(7.0 / 12.0)), (0.0, 300.0)] {
        let out = run(Kind::Pitch, [turn, 0.5, 1.0], 2.0, 0, sine(600.0, 0.5));
        let near = (0..40).map(|i| level(&out[at(1.0)..], 0, hz - 20.0 + i as f64)).fold(0.0, f32::max);
        let old = level(&out[at(1.0)..], 0, 600.0);
        assert!(near > 0.2 && old < 0.05, "a {hz:.0} Hz hay {near}, y en el sitio de antes {old}");
    }
    // 250 Hz más, sin que aparezcan 250 menos. El otro canal, al revés.
    let out = run(Kind::Shifter, [0.75, 0.0, 1.0], 2.0, 0, sine(1000.0, 0.5));
    for (channel, hz, image) in [(0, 1250.0, 750.0), (1, 750.0, 1250.0)] {
        let (new, wrong) = (level(&out[at(1.0)..], channel, hz), level(&out[at(1.0)..], channel, image));
        assert!((new - 0.5).abs() < 0.02 && wrong < 0.005, "{new} y {wrong}");
    }
}

#[test]
fn reverse_suena_hacia_atras_y_slicer_repite_a_tiempo() {
    // Un golpe seco a un cuarto del trozo sale a tres cuartos del siguiente.
    let click = |n: usize| if n % at(0.5) == at(0.125) { [0.8; 2] } else { [0.0; 2] };
    let out = run(Kind::Reverse, [0.3, 1.0, 1.0], 3.0, at(1.0), click);
    let loudest = |part: &[Frame]| (0..part.len()).max_by(|a, b| part[*a][0].total_cmp(&part[*b][0])).unwrap();
    let found = loudest(&out[at(2.0)..at(2.5)]) as f32 / RATE;
    assert!((found - 0.375).abs() < 0.002, "el golpe suena a los {found} s");

    // Con el primer orden, cada segundo cuarto de golpe repite el anterior.
    let notes = |n: usize| sine([300.0, 500.0, 700.0, 900.0][n / at(0.125) % 4], 0.5)(n);
    let out = run(Kind::Slicer, [0.0, 0.5, 1.0], 3.0, at(1.0), notes);
    for (step, hz) in [(16, 300.0), (17, 300.0), (18, 700.0), (19, 700.0)] {
        let part = &out[at(step as f32 * 0.125 + 0.01)..at(step as f32 * 0.125 + 0.115)];
        assert!(level(part, 0, hz) > 0.4, "en el paso {step} no suenan {hz} Hz");
    }
}

#[test]
fn freeze_se_queda_con_lo_que_sonaba_y_brake_para() {
    let change = |n: usize| if n < at(1.1) { sine(400.0, 0.5)(n) } else { sine(900.0, 0.5)(n) };
    let out = run(Kind::Freeze, [0.5, 0.0, 1.0], 4.0, at(1.0), change);
    // Los trozos se cruzan, así que la nota se reparte entre las frecuencias de al lado.
    let around = |hz: f64| (-20..=20).map(|i| level(&out[at(2.0)..], 0, hz + i as f64)).fold(0.0, f32::max);
    let (kept, new) = (around(400.0), around(900.0));
    assert!(kept > 0.1 && new < 0.01, "suenan {kept} de lo de antes y {new} de lo nuevo");

    let out = run(Kind::Brake, [0.5, 0.4, 1.0], 3.0, at(1.0), sine(600.0, 0.5));
    let [before, during, after] = [(0.5, 0.9), (1.2, 1.3), (1.6, 3.0)].map(|(a, b)| power(&out[at(a)..at(b)]));
    assert!((before - 0.354).abs() < 0.01 && during > 0.2 && after < 1e-4, "{before}, {during} y {after}");
    // A medio frenar suena más grave.
    assert!(level(&out[at(1.2)..at(1.3)], 0, 600.0) < 0.1);
}

#[test]
fn duck_echo_se_aparta_mientras_hay_musica() {
    let burst = |n: usize| if n < at(1.0) { sine(500.0, 0.5)(n) } else { [0.0; 2] };
    let [free, ducked] = [0.0, 1.0].map(|duck| run(Kind::DuckEcho, [0.2, 0.6, duck], 2.0, 0, burst));
    let dry = power(&(at(0.6)..at(0.9)).map(burst).collect::<Vec<_>>());
    let extra = |out: &[Frame]| (power(&out[at(0.6)..at(0.9)]) / dry - 1.0).abs();
    assert!(extra(&free) > 0.2 && extra(&ducked) < extra(&free) * 0.4, "{} y {}", extra(&free), extra(&ducked));
    // En el hueco, el eco sale igual.
    let tail = [&free, &ducked].map(|out| power(&out[at(1.6)..at(1.9)]));
    assert!(tail[0] > 0.005 && (tail[1] / tail[0] - 1.0).abs() < 0.2, "{tail:?}");
}

#[test]
fn los_ecos_nuevos_se_apagan() {
    for kind in [Kind::TapeEcho, Kind::DuckEcho, Kind::Shimmer] {
        let burst = |n: usize| if n < at(0.5) { sine(500.0, 0.5)(n) } else { [0.0; 2] };
        let out = run(kind, [0.5, 1.0, 1.0], 60.0, 0, burst);
        let (soon, late) = (power(&out[at(1.0)..at(2.0)]), power(&out[at(59.0)..]));
        assert!(soon > 0.01 && late < 0.02 * soon, "{kind:?}: {soon} y, al minuto, {late}");
    }
}

#[test]
fn filter_corta_y_formant_y_resonator_resuenan_donde_toca() {
    let pair = |n: usize| [0, 1].map(|c| sine(100.0, 0.2)(n)[c] + sine(6000.0, 0.2)(n)[c]);
    for (turn, bass, treble) in [(0.2, true, false), (0.8, false, true), (0.5, true, true)] {
        let out = run(Kind::Filter, [turn, 0.2, 0.0], 1.0, 0, pair);
        for (hz, there) in [(100.0, bass), (6000.0, treble)] {
            let found = level(&out[at(0.5)..], 0, hz);
            assert!(if there { found > 0.14 } else { found < 0.03 }, "en {turn}, {hz} Hz: {found}");
        }
    }
    // La A resuena en 750 Hz y la I, en 300.
    for (vowel, own, other) in [(0.0, 750.0, 300.0), (0.5, 300.0, 750.0)] {
        let [own, other] = [own, other]
            .map(|hz| level(&run(Kind::Formant, [vowel, 0.0, 1.0], 1.0, 0, sine(hz, 0.3))[at(0.5)..], 0, hz as f64));
        assert!(own > other * 3.0, "{own} y {other}");
    }
    let near = |hz: f32| level(&run(Kind::Resonator, [0.0, 0.8, 1.0], 2.0, 0, sine(hz, 0.2))[at(1.0)..], 0, hz as f64);
    assert!(near(220.0) > near(250.0) * 2.0, "{} y {}", near(220.0), near(250.0));
}

#[test]
fn width_abre_lo_mono_y_a_cero_junta_los_canales() {
    let wide = run(Kind::Width, [1.0, 0.3, 1.0], 1.0, 0, sine(1000.0, 0.4));
    let gap = |out: &[Frame]| out[at(0.5)..].iter().map(|x| (x[0] - x[1]).abs()).fold(0.0, f32::max);
    assert!(gap(&wide) > 0.1);
    // Quien lo oiga en mono oye lo mismo que antes.
    let plain = sine(1000.0, 0.4);
    let mono = wide.iter().enumerate().skip(at(0.5)).map(|(n, x)| (x[0] + x[1]) / 2.0 - plain(n)[0]);
    assert!(mono.fold(0.0f32, |a, v| a.max(v.abs())) < 1e-3);
    let apart = |n: usize| [sine(1000.0, 0.4)(n)[0], sine(700.0, 0.4)(n)[0]];
    assert!(gap(&run(Kind::Width, [0.0, 0.0, 1.0], 1.0, 0, apart)) < 0.02);
}

#[test]
fn glue_acerca_lo_flojo_a_lo_fuerte_y_punch_marca_los_golpes() {
    let steps = |n: usize| sine(500.0, if n / at(0.5) % 2 == 0 { 0.6 } else { 0.1 })(n);
    let ratio = |out: &[Frame]| power(&out[at(2.3)..at(2.5)]) / power(&out[at(2.8)..at(3.0)]);
    let out = run(Kind::Glue, [1.0, 0.2, 0.5], 3.0, 0, steps);
    assert!(ratio(&out) < 2.0 && power(&out[at(2.8)..]) > 0.071, "la diferencia queda en {}", ratio(&out));

    let hits = |n: usize| {
        let since = (n % at(0.5)) as f32 / RATE;
        sine(200.0, 0.5 * (-since * 12.0).exp())(n)
    };
    let sharp = |out: &[Frame]| power(&out[at(2.0)..at(2.02)]) / power(&out[at(2.1)..at(2.2)]);
    let plain = sharp(&(0..at(3.0)).map(hits).collect::<Vec<_>>());
    let punched = sharp(&run(Kind::Punch, [0.8, 0.3, 0.5], 3.0, 0, hits));
    assert!(punched > plain * 1.4, "{punched} frente a {plain}");
}

/// La frecuencia que más suena, entre unas cuantas.
fn strongest(out: &[Frame], from: f64, to: f64, step: f64) -> f64 {
    let count = ((to - from) / step) as usize;
    (0..=count).map(|i| from + i as f64 * step).max_by(|a, b| level(out, 0, *a).total_cmp(&level(out, 0, *b))).unwrap()
}

#[test]
fn climb_echo_sube_en_cada_vuelta_y_llega_a_tiempo() {
    // Ecos de medio golpe, un cuarto de segundo, siete semitonos más agudos cada uno.
    let burst = |n: usize| if n < at(0.12) { sine(400.0, 0.5)(n) } else { [0.0; 2] };
    let out = run(Kind::ClimbEcho, [0.5, 0.9, 0.5 + 7.0 / 24.0], 3.0, 0, burst);
    for turn in 1..=3 {
        let start = 0.25 * turn as f32;
        let hz = 400.0 * 2f64.powf(turn as f64 * 7.0 / 12.0);
        let found = strongest(&out[at(start + 0.02)..at(start + 0.11)], 300.0, 1800.0, 10.0);
        assert!((found / hz - 1.0).abs() < 0.05, "la vuelta {turn} suena a {found} Hz en vez de {hz}");
        assert!(power(&out[at(start - 0.06)..at(start - 0.04)]) < power(&out[at(start + 0.04)..at(start + 0.06)]) * 0.5);
    }
}

#[test]
fn bounce_repite_cada_vez_mas_deprisa_y_stretch_conserva_el_tono() {
    // Un golpe seco al principio de cada dos: los botes duran la mitad cada vez.
    let click = |n: usize| if n % at(1.0) < 40 { [0.8; 2] } else { [0.0; 2] };
    let out = run(Kind::Bounce, [0.0, 1.0, 0.5], 3.0, at(1.0), click);
    for start in [0.5f32, 0.75, 0.875] {
        let near = &out[at(2.0 + start - 0.004)..at(2.0 + start + 0.004)];
        assert!(near.iter().any(|x| x[0] > 0.3), "no bota a los {start} s");
    }
    assert!(power(&out[at(2.55)..at(2.7)]) < 1e-3);

    // A la mitad de velocidad, la nota es la misma, pero cada cambio llega tarde.
    let notes = |n: usize| sine([400.0, 700.0][n / at(0.25) % 2], 0.5)(n);
    let out = run(Kind::Stretch, [0.5 / 0.85, 0.3, 0.2], 4.0, at(1.0), notes);
    for (from, to, hz) in [(2.05, 2.45, 400.0), (2.6, 2.95, 700.0)] {
        let found = strongest(&out[at(from)..at(to)], 200.0, 900.0, 10.0);
        assert!((found - hz).abs() <= 20.0, "entre {from} y {to} s suenan {found} Hz en vez de {hz}");
    }
}

#[test]
fn backspin_vuelve_atras_y_se_para() {
    // La nota sube sin parar: al ir hacia atrás, baja.
    let climb = |n: usize| {
        let t = n as f64 / RATE as f64;
        [0.5 * (std::f64::consts::TAU * (300.0 * t + 100.0 * t * t)).sin() as f32; 2]
    };
    let out = run(Kind::Backspin, [0.4, 0.0, 1.0], 3.0, at(1.0), climb);
    let [early, later] = [(1.02, 1.07), (1.2, 1.25)].map(|(a, b)| strongest(&out[at(a)..at(b)], 60.0, 900.0, 10.0));
    assert!(early > later * 1.2, "{early} y luego {later}");
    assert!(power(&out[at(2.1)..]) < 1e-4);
}

#[test]
fn barber_no_deja_de_subir_y_vibrato_tiembla_sin_desafinar() {
    let noise = |n: usize| [((n * 7919) % 1000) as f32 / 1000.0 - 0.5; 2];
    let out = run(Kind::Barber, [0.9, 1.0, 0.0], 5.0, 0, noise);
    // Dos vueltas seguidas suenan igual: no se nota dónde empieza.
    let [a, b] = [(1.0, 2.0), (3.0, 4.0)].map(|(a, b)| power(&out[at(a)..at(b)]));
    assert!((a / b - 1.0).abs() < 0.05, "{a} y {b}");

    let out = run(Kind::Vibrato, [0.6, 0.0, 0.0], 2.0, 0, sine(500.0, 0.5));
    assert!((level(&out[at(1.0)..], 0, 500.0) - 0.5).abs() < 0.01);
    let out = run(Kind::Vibrato, [0.6, 1.0, 0.0], 2.0, 0, sine(500.0, 0.5));
    assert!(level(&out[at(1.0)..], 0, 500.0) < 0.45);
    assert!((power(&out[at(1.0)..]) - 0.354).abs() < 0.01);
}

#[test]
fn los_que_anaden_sonido_siguen_a_la_musica() {
    // Una octava por debajo, y nada si no hay graves.
    let out = run(Kind::SubOctave, [0.5, 0.0, 0.8], 2.0, 0, sine(90.0, 0.4));
    assert!(level(&out[at(1.0)..], 0, 45.0) > 0.1, "{}", level(&out[at(1.0)..], 0, 45.0));
    let out = run(Kind::SubOctave, [0.5, 0.0, 0.8], 2.0, 0, sine(2000.0, 0.4));
    assert!(level(&out[at(1.0)..], 0, 1000.0) < 0.01);

    // Exciter añade agudos que no estaban.
    let out = run(Kind::Exciter, [0.4, 0.5, 0.8], 1.0, 0, sine(4000.0, 0.3));
    let new = [8000.0, 12_000.0].map(|hz| level(&out[at(0.5)..], 0, hz));
    assert!(new.iter().any(|v| *v > 0.01), "{new:?}");

    // Riser crece hasta el compás, y sin música calla, como Laser.
    let out = run(Kind::Riser, [0.99, 0.0, 1.0], 4.0, 0, sine(60.0, 0.4));
    let above = |a: f32, b: f32| level(&out[at(a)..at(b)], 0, 3000.0).max(power(&out[at(a)..at(b)]) - 0.283);
    assert!(above(3.6, 3.95) > above(2.1, 2.5) * 2.0, "{} y {}", above(3.6, 3.95), above(2.1, 2.5));
    for kind in [Kind::Riser, Kind::Laser] {
        let brief = |n: usize| if n < at(1.0) { sine(60.0, 0.4)(n) } else { [0.0; 2] };
        let out = run(kind, [0.5, 0.5, 1.0], 8.0, 0, brief);
        assert!(power(&out[at(7.0)..]) < 1e-4, "{kind:?}: {}", power(&out[at(7.0)..]));
    }
}

#[test]
#[ignore = "medición, no comprobación"]
fn lo_que_gasta_cada_efecto() {
    let noise = |n: usize| [((n * 7919) % 1000) as f32 / 1000.0 - 0.5; 2];
    let input: Vec<Frame> = (0..at(10.0)).map(noise).collect();
    for kind in Kind::all() {
        let mut slot = Slot::new(RATE);
        slot.set(kind, true, kind.defaults(), 1.0);
        let mut out = input.clone();
        let started = Instant::now();
        for (i, part) in out.chunks_mut(SLICE).enumerate() {
            slot.process(part, Beat { at: (i * SLICE) as f64 * STEP, step: STEP });
        }
        println!("{:<12} {:.2} % de un núcleo", kind.name(), started.elapsed().as_secs_f64() * 10.0);
    }
}
