//! Ventana de MIDI: mandar el tempo de la mezcla a otros aparatos, o seguir el suyo.

use std::{
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};

use eframe::egui::{self, ComboBox, DragValue, Rect, RichText, pos2, vec2};

use super::{App, theme::*, widgets::*};
use crate::language::tr;
use crate::{
    clock::{self, Transport},
    engine::Command,
    midi::{self, ClockIn, ClockOut},
};

/// Los puertos que hay, los que están en uso y por qué no se ha podido abrir alguno.
#[derive(Default)]
pub(super) struct Ports {
    pub open: bool,
    outputs: Vec<String>,
    inputs: Vec<String>,
    out: Option<(String, ClockOut)>,
    into: Option<(String, ClockIn)>,
    problems: [Option<String>; 2],
}

impl App {
    /// Mira qué puertos hay y abre los elegidos que falten. Los que ya funcionan siguen igual.
    pub(super) fn open_midi(&mut self) {
        let (to, from) = (self.settings.midi_out.clone(), self.settings.midi_in.clone());
        if self.midi.open || to.is_some() || from.is_some() {
            (self.midi.outputs, self.midi.inputs) = (midi::outputs(), midi::inputs());
        }
        self.midi.problems = [None, None];
        if self.midi.out.as_ref().map(|(port, _)| port) != to.as_ref() {
            self.midi.out = None;
            if let Some(port) = to {
                match ClockOut::open(&port, self.remote.shared.clone()) {
                    Ok(out) => {
                        out.set_delay(self.settings.midi_delay);
                        self.midi.out = Some((port, out));
                    }
                    Err(problem) => self.midi.problems[0] = Some(problem),
                }
            }
        }
        if self.midi.into.as_ref().map(|(port, _)| port) != from.as_ref() {
            self.midi.into = None;
            if let Some(port) = from {
                match ClockIn::open(&port, self.remote.shared.clone()) {
                    Ok(into) => self.midi.into = Some((port, into)),
                    Err(problem) => self.midi.problems[1] = Some(problem),
                }
            }
        }
        if self.midi.into.is_none() && self.remote.shared.guided.load(Relaxed) {
            self.send(Command::Clock(false));
        }
    }

    /// Se ha desenchufado el aparato al que se mandaba el reloj.
    pub(super) fn check_midi(&mut self) {
        if self.midi.out.as_ref().is_some_and(|(_, out)| out.failed()) {
            self.midi.out = None;
            self.midi.problems[0] = Some(tr("El puerto MIDI no responde").into());
            self.say(tr("El puerto MIDI ha dejado de responder. Cuando vuelva, pulsa Buscar en la ventana de MIDI."));
        }
    }

    /// Se puede seguir el tempo de otro aparato.
    pub(super) fn hears_clock(&self) -> bool {
        self.midi.into.is_some()
    }

    /// Los aparatos van a arrancar: hay que redibujar cuando lo hagan.
    pub(super) fn midi_waits(&self) -> bool {
        self.midi.out.as_ref().is_some_and(|(_, out)| out.transport() == Transport::Waiting)
    }

    /// Golpes por minuto que llegan de fuera, si están llegando.
    fn heard_tempo(&self) -> Option<f64> {
        let outside = self.remote.shared.outside.read()?;
        (clock::now() - outside.at < clock::LOST).then_some(outside.pace * 60.0)
    }

    /// Botón que arranca y para los aparatos, junto al tempo de la mezcla. Solo está si hay a quién mandárselo.
    pub(super) fn midi_button(&mut self, ui: &mut egui::Ui, number: Rect) {
        let Some((_, out)) = &self.midi.out else { return };
        let transport = out.transport();
        let cell = Rect::from_min_size(pos2(number.left(), number.center().y - 9.0), vec2(18.0, 18.0));
        let ink = if transport == Transport::Waiting { YELLOW } else { GREEN };
        let help = tr("Arrancar los aparatos MIDI en el próximo compás, o pararlos. Con Mayús, volver a colocarlos");
        let response = button(ui, cell, "", transport != Transport::Stopped, ink).on_hover_text(help);
        let on = transport != Transport::Stopped;
        play_icon(ui.painter(), cell.center(), 8.0, on, if on { BACKGROUND } else { TEXT });
        if response.clicked() {
            if on && !ui.input(|i| i.modifiers.shift) {
                out.stop();
            } else {
                out.start();
            }
            self.awake_until = Instant::now() + Duration::from_millis(300);
        }
    }

    pub(super) fn midi_window(&mut self, ctx: &egui::Context) {
        let mut open = self.midi.open;
        egui::Window::new("MIDI")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([200.0, 60.0])
            .show(ctx, |ui| self.midi_panel(ui));
        self.midi.open = open;
    }

    fn midi_panel(&mut self, ui: &mut egui::Ui) {
        let (mut to, mut from) = (self.settings.midi_out.clone(), self.settings.midi_in.clone());
        let ports = |ui: &mut egui::Ui, id: &str, chosen: &mut Option<String>, ports: &[String]| {
            let shown = chosen.clone().unwrap_or(tr("Nadie").into());
            ComboBox::from_id_salt(id).width(400.0).selected_text(shown).show_ui(ui, |ui| {
                ui.selectable_value(chosen, None, tr("Nadie"));
                for port in ports {
                    ui.selectable_value(chosen, Some(port.clone()), port);
                }
            });
        };
        let small = |text: &str| RichText::new(text).color(DIM).small();

        ui.label(tr("Mandar el tempo de la mezcla a"));
        ports(ui, "salida", &mut to, &self.midi.outputs);
        if let Some((_, out)) = &self.midi.out {
            ui.horizontal(|ui| {
                if ui.button(tr("Arrancar en el próximo compás")).clicked() {
                    out.start();
                }
                if ui.add_enabled(out.transport() != Transport::Stopped, egui::Button::new(tr("Parar"))).clicked() {
                    out.stop();
                }
                ui.label(small(match out.transport() {
                    Transport::Stopped => tr("Parados. El tempo ya les llega."),
                    Transport::Waiting => tr("Esperando al compás…"),
                    Transport::Running => tr("En marcha."),
                }));
            });
            ui.horizontal(|ui| {
                ui.label(tr("Retraso"));
                let field = DragValue::new(&mut self.settings.midi_delay).range(-200..=200).speed(0.3).suffix(" ms");
                let response = ui.add(field).on_hover_text(tr("Si el otro aparato suena antes que los platos, súbelo. Si suena después, bájalo de cero"));
                if response.changed() {
                    out.set_delay(self.settings.midi_delay);
                }
                if response.drag_stopped() || response.lost_focus() {
                    self.settings.save();
                }
            });
        } else if let Some(problem) = &self.midi.problems[0] {
            ui.label(RichText::new(format!("{problem}.")).color(ACCENT).small());
        }

        ui.add_space(10.0);
        ui.label(tr("Seguir el tempo de"));
        ports(ui, "entrada", &mut from, &self.midi.inputs);
        if self.midi.into.is_some() {
            let guided = self.remote.shared.guided.load(Relaxed);
            let text = match self.heard_tempo() {
                Some(bpm) if guided => trf!("Llegan {} BPM, y los platos con SYNC los siguen.", format_args!("{bpm:.1}")),
                Some(bpm) => trf!("Llegan {} BPM. Pulsa EXT, encima de la mesa, para seguirlos.", format_args!("{bpm:.1}")),
                None => tr("No llega ningún tempo. Comprueba que el otro aparato manda MIDI Clock.").into(),
            };
            ui.label(small(&text));
            // Mientras la ventana está abierta, lo que llega se ve cambiar.
            ui.ctx().request_repaint_after(Duration::from_millis(250));
        } else if let Some(problem) = &self.midi.problems[1] {
            ui.label(RichText::new(format!("{problem}.")).color(ACCENT).small());
        }

        ui.add_space(10.0);
        if self.midi.outputs.is_empty() && self.midi.inputs.is_empty() {
            ui.label(small(tr("No hay puertos MIDI en este PC. Aparecen al conectar un aparato.")));
        }
        ui.label(small(tr("Para otro programa de este mismo PC hace falta un puerto virtual, como los de loopMIDI.")));
        let again = ui.button(tr("Buscar")).on_hover_text(tr("Volver a buscar puertos MIDI")).clicked();
        if (&to, &from) != (&self.settings.midi_out, &self.settings.midi_in) {
            let follow = from.is_some() && from != self.settings.midi_in;
            (self.settings.midi_out, self.settings.midi_in) = (to, from);
            self.settings.save();
            self.open_midi();
            if follow && self.midi.into.is_some() {
                self.send(Command::ClockGuide);
            }
        } else if again {
            self.open_midi();
        }
    }
}
