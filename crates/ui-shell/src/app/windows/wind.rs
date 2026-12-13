//! Wind on roofs (RFC 0015 phase 2): the dialog under Loads that turns the building's wind data
//! into normal pressures on the roofs, one load per face and zone in each wind case.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use std::collections::BTreeMap;

/// The roof wind dialog's state.
#[derive(Debug, Clone, Default)]
pub(crate) struct WindForm {
    pub open: bool,
    /// Each wind case with the direction the wind blows towards (degrees from +X).
    pub cases: Vec<(String, f64)>,
    /// The internal coefficients considered: the worse is taken for each face.
    pub cpi: [f64; 2],
}

impl StructureApp {
    pub(crate) fn open_roof_wind(&mut self) {
        let Some(s) = &self.session else { return };
        // the wind cases the project has (W…, V…), at 0°, 90°, 180°, 270°
        let cases = s
            .model()
            .load_cases
            .keys()
            .filter(|k| k.starts_with('W') || k.starts_with('V'))
            .take(4)
            .enumerate()
            .map(|(i, k)| (k.clone(), i as f64 * 90.0))
            .collect();
        self.wind_form = WindForm {
            open: true,
            cases,
            cpi: [0.2, -0.3],
        };
    }

    pub(crate) fn wind_window(&mut self, ctx: &egui::Context) {
        if !self.wind_form.open {
            return;
        }
        let Some(s) = &self.session else {
            self.wind_form.open = false;
            return;
        };
        let m = s.model();
        let l = self.locale;
        let fmt = self.fmt();
        let t = |k: &str| tr(l, k);
        let ids: Vec<String> = m.load_cases.keys().cloned().collect();
        let wind = m
            .building
            .as_ref()
            .map(|b| b.actions.wind.clone())
            .unwrap_or_default();
        let title = t("ui.wind.title");
        let subtitle = t("ui.wind.subtitle");
        let spec = Spec {
            id: "roof-wind-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 600.0,
            modal: true,
        };
        let labels: BTreeMap<_, _> = m.elements.values().map(|e| (e.id, e.label())).collect();
        let f = &mut self.wind_form;
        let mut edit_building = false;
        let mut ready: Result<(), String> = Ok(());
        let choice = dialog::show(ctx, &spec, |ui| {
            dialog::section(ui, &t("ui.wind.data"));
            match (wind.speed, wind.terrain, wind.class) {
                (Some(v0), Some(cat), Some(class)) => {
                    const ROMAN: [&str; 5] = ["I", "II", "III", "IV", "V"];
                    let text = tra(
                        l,
                        "ui.wind.data_value",
                        &[
                            ("v0", &fmt.number(v0, 1)),
                            ("cat", ROMAN[(cat.clamp(1, 5) - 1) as usize]),
                            ("class", &format!("{class:?}")),
                            ("s1", &fmt.number(wind.s1.unwrap_or(1.0), 2)),
                            ("s3", &fmt.number(wind.s3.unwrap_or(1.0), 2)),
                        ],
                    );
                    ui.horizontal(|ui| {
                        ui.label(text);
                        if ui.small_button(t("ui.wind.edit_data")).clicked() {
                            edit_building = true;
                        }
                    });
                }
                _ => {
                    ui.horizontal(|ui| {
                        ui.colored_label(crate::theme::of(ui).error, t("ui.wind.no_data"));
                        if ui.small_button(t("ui.wind.edit_data")).clicked() {
                            edit_building = true;
                        }
                    });
                }
            }

            dialog::section(ui, &t("ui.wind.cases"));
            ui.label(
                RichText::new(t("ui.wind.cases_hint"))
                    .size(11.5)
                    .color(crate::theme::of(ui).text_weak),
            );
            let mut remove = None;
            for (i, (case, angle)) in f.cases.iter_mut().enumerate() {
                ui.horizontal(|ui| {
                    egui::ComboBox::from_id_salt(("wind-case", i))
                        .width(120.0)
                        .selected_text(case.as_str())
                        .show_ui(ui, |ui| {
                            for k in &ids {
                                ui.selectable_value(case, k.clone(), k);
                            }
                        });
                    dialog::number(ui, angle, "°", 1.0, 1.0, 90.0);
                    if dialog::close_button(ui).clicked() {
                        remove = Some(i);
                    }
                });
            }
            if let Some(i) = remove {
                f.cases.remove(i);
            }
            if ui.button(format!("+ {}", t("ui.wind.add_case"))).clicked()
                && let Some(k) = ids.first()
            {
                let next = f.cases.last().map_or(0.0, |c| (c.1 + 90.0) % 360.0);
                f.cases.push((k.clone(), next));
            }

            dialog::section(ui, &t("ui.wind.cpi"));
            dialog::field(ui, "", Some(&t("ui.wind.cpi_hint")), |ui| {
                dialog::number(ui, &mut f.cpi[0], "", 1.0, 0.05, 80.0);
                dialog::number(ui, &mut f.cpi[1], "", 1.0, 0.05, 80.0);
            });

            dialog::section(ui, &t("ui.wind.result"));
            let map: BTreeMap<String, f64> = f.cases.iter().cloned().collect();
            ready = if map.len() < f.cases.len() {
                Err(t("ui.wind.err.repeated"))
            } else {
                match app_api::wind::roof_wind(m, &map, &f.cpi, &[]) {
                    Ok(w) => {
                        ui.label(tra(
                            l,
                            "ui.wind.q_value",
                            &[
                                ("z", &fmt.quantity(Quantity::Length, w.z)),
                                ("s2", &fmt.number(w.s2, 3)),
                                ("vk", &fmt.number(w.vk, 1)),
                                ("q", &fmt.quantity(Quantity::Pressure, w.q)),
                                ("hb", &fmt.number(w.h_over_b, 2)),
                            ],
                        ));
                        egui::ScrollArea::vertical()
                            .max_height(220.0)
                            .show(ui, |ui| {
                                egui::Grid::new("wind-faces").striped(true).show(ui, |ui| {
                                    for k in [
                                        "ui.wind.col.case",
                                        "ui.wind.col.roof",
                                        "ui.wind.col.zone",
                                        "Ce",
                                        "Ci",
                                        "ui.wind.col.q",
                                    ] {
                                        let h = if k.starts_with("ui.") { t(k) } else { k.into() };
                                        ui.strong(h);
                                    }
                                    ui.end_row();
                                    for face in &w.faces {
                                        ui.label(&face.case);
                                        ui.label(
                                            labels.get(&face.roof).cloned().unwrap_or_default(),
                                        );
                                        ui.label(face.zone);
                                        ui.label(fmt.number(face.cpe, 2));
                                        ui.label(fmt.number(face.cpi, 2));
                                        ui.label(fmt.quantity(Quantity::Pressure, face.q));
                                        ui.end_row();
                                    }
                                });
                            });
                        if w.verified {
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(tra(
                                    l,
                                    "ui.wind.tables",
                                    &[("standard", &w.standard)],
                                ))
                                .size(11.5)
                                .color(crate::theme::of(ui).text_weak),
                            );
                        } else {
                            ui.add_space(4.0);
                            ui.colored_label(
                                crate::theme::of(ui).warn,
                                tra(l, "ui.wind.unverified", &[("standard", &w.standard)]),
                            );
                        }
                        Ok(())
                    }
                    Err(e) => {
                        ui.colored_label(crate::theme::of(ui).error, &e);
                        Err(e)
                    }
                }
            };
            Footer {
                primary: t("ui.wind.generate"),
                ready: ready.clone(),
                note: Some(t("ui.wind.replaces")),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        if edit_building {
            self.wind_form.open = false;
            self.open_building();
            return;
        }
        match choice {
            Choice::Cancel => self.wind_form.open = false,
            Choice::Primary if ready.is_ok() => {
                let f = &self.wind_form;
                let cmd = Command::GenerateRoofWind {
                    cases: f.cases.iter().cloned().collect(),
                    cpi: f.cpi.to_vec(),
                    roofs: vec![],
                };
                if self.run(&t("ui.intent.roof_wind"), vec![cmd]) {
                    self.wind_form.open = false;
                }
            }
            _ => {}
        }
    }
}
