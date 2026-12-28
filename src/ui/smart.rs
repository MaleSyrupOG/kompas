//! Ventana con las condiciones de una lista inteligente. Lo que se cambia se ve al momento.

use eframe::egui::{self, ComboBox, DragValue, RichText, TextEdit};

use super::{App, theme::*};
use crate::language::tr;
use crate::{
    library::Source,
    smart::{Field, Match, Rule, Rules, Want},
    tonality::Key,
};

/// Condiciones que caben en la ventana.
const MOST: usize = 8;

impl App {
    pub(super) fn smart_window(&mut self, ctx: &egui::Context) {
        let Some(list) = self.smart else { return };
        let Some(rules) = self.library.lists.get(list).and_then(|l| l.rules.clone()) else {
            self.smart = None;
            return;
        };
        // Al pasar a ver otra cosa, la ventana ya no pinta nada.
        let mut open = self.library.source == Source::List(list);
        let mut edited = rules.clone();
        let count = self.library.lists[list].tracks.len();
        egui::Window::new(trf!("Lista inteligente: {}", self.library.lists[list].name))
            .id(egui::Id::unique("lista inteligente"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_pos([420.0, 300.0])
            .show(ctx, |ui| controls(ui, &mut edited, count));
        if edited != rules
            && let Err(error) = self.library.set_rules(list, edited)
        {
            self.say(trf!("No se puede guardar la lista: {}.", error));
        }
        if !open {
            self.smart = None;
        }
    }
}

fn controls(ui: &mut egui::Ui, rules: &mut Rules, count: usize) {
    ui.horizontal(|ui| {
        ui.label(tr("Entran las canciones que cumplen"));
        choose(ui, "cuántas", 130.0, &mut rules.all, &[(true, tr("todas")), (false, tr("alguna"))]);
        ui.label(tr("de estas condiciones:"));
    });
    ui.add_space(4.0);
    let mut removed = None;
    for (i, rule) in rules.rules.iter_mut().enumerate() {
        ui.push_id(i, |ui| {
            ui.horizontal(|ui| {
                if row(ui, rule) {
                    removed = Some(i);
                }
            })
        });
    }
    if let Some(i) = removed {
        rules.rules.remove(i);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.add_enabled(rules.rules.len() < MOST, egui::Button::new(tr("Añadir condición"))).clicked() {
            // La primera que aún no se use.
            let unused = Field::ALL.into_iter().find(|f| rules.rules.iter().all(|r| r.field != *f));
            rules.rules.push(Rule::new(unused.unwrap_or(Field::Genre)));
        }
        let text = match count {
            1 => tr("1 canción").into(),
            _ => trf!("{} canciones", count),
        };
        ui.label(RichText::new(text).color(DIM));
    });
}

/// Menú con unas pocas opciones.
fn choose<T: PartialEq + Copy>(ui: &mut egui::Ui, id: &str, width: f32, value: &mut T, options: &[(T, &str)]) {
    let shown = options.iter().find(|(v, _)| v == value).map_or("", |(_, name)| name);
    ComboBox::from_id_salt(id).width(width).selected_text(shown).show_ui(ui, |ui| {
        for (option, name) in options {
            ui.selectable_value(value, *option, *name);
        }
    });
}

/// Una condición. Devuelve si se quita.
fn row(ui: &mut egui::Ui, rule: &mut Rule) -> bool {
    let mut field = rule.field;
    ComboBox::from_id_salt("campo").width(165.0).height(300.0).selected_text(field.name()).show_ui(ui, |ui| {
        for option in Field::ALL {
            ui.selectable_value(&mut field, option, option.name());
        }
    });
    if field != rule.field {
        // Entre dos campos de texto se conserva lo escrito.
        let keep = matches!((&rule.want, field.start()), (Want::Text(..), Want::Text(..)));
        *rule = Rule { field, want: if keep { rule.want.clone() } else { field.start() } };
    }
    match &mut rule.want {
        Want::Text(how, text) => {
            let options = [(Match::Has, tr("contiene")), (Match::Lacks, tr("no contiene")), (Match::Is, tr("es"))];
            choose(ui, "prueba", 130.0, how, &options);
            ui.add(TextEdit::singleline(text).desired_width(220.0));
        }
        Want::Number(from, to) => {
            let mut shape = (from.is_some(), to.is_some());
            choose(ui, "prueba", 130.0, &mut shape, &[((true, true), tr("entre")), ((true, false), tr("desde")), ((false, true), tr("hasta"))]);
            let either = from.or(*to).unwrap_or(0.0);
            (*from, *to) = (shape.0.then(|| from.unwrap_or(either)), shape.1.then(|| to.unwrap_or(either)));
            let field = rule.field;
            let number = |ui: &mut egui::Ui, value: &mut f32| {
                let (most, speed, decimals) = match field {
                    Field::Bpm => (250.0, 0.2, 2),
                    Field::Minutes => (600.0, 0.05, 1),
                    Field::Rating => (5.0, 0.03, 0),
                    _ => (9999.0, 0.1, 0),
                };
                ui.add(DragValue::new(value).range(0.0..=most).speed(speed).max_decimals(decimals));
            };
            if let Some(from) = from {
                number(ui, from);
            }
            if from.is_some() && to.is_some() {
                ui.label(tr("y"));
            }
            if let Some(to) = to {
                number(ui, to);
            }
            if rule.field == Field::Rating {
                ui.label(tr("estrellas"));
            }
        }
        Want::Key { key, near } => {
            choose(ui, "prueba", 130.0, near, &[(true, tr("combina con")), (false, tr("es"))]);
            let name = |key: Key| RichText::new(format!("{}  {}", key.code(), key.name())).color(key_color(key));
            ComboBox::from_id_salt("tono").width(150.0).height(300.0).selected_text(name(*key)).show_ui(ui, |ui| {
                for option in (1..=12).flat_map(|n| ["m", "d"].map(|mode| format!("{n}{mode}"))) {
                    if let Some(option) = Key::from_code(&option) {
                        ui.selectable_value(key, option, name(option));
                    }
                }
            });
        }
        Want::Days { days, inside } => {
            let options = if rule.field == Field::Played {
                [(true, tr("en los últimos")), (false, tr("hace al menos"))]
            } else {
                [(true, tr("de los últimos")), (false, tr("de hace al menos"))]
            };
            choose(ui, "prueba", 130.0, inside, &options);
            ui.add(DragValue::new(days).range(1..=3650).speed(0.2));
            ui.label(match (rule.field, *days) {
                (Field::Played, 1) if !*inside => tr("día, o nunca"),
                (Field::Played, _) if !*inside => tr("días, o nunca"),
                (_, 1) => tr("día"),
                _ => tr("días"),
            });
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.button("×").on_hover_text(tr("Quitar esta condición")).clicked()
    })
    .inner
}
