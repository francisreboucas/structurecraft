//! The side panel of a placement tool (Tekla style): while Beam, Column or Brace is active,
//! the properties panel shows the tool's settings instead of the selection — a preset on top
//! (load, save, save as, delete), then General (mark, section, material), Position (rotation),
//! Tie to levels and End releases. Nothing opens in front of the model: the settings apply to
//! the next click.

use super::properties::{category, fit, label};
use super::*;
use crate::app::placing::STANDARD;

impl StructureApp {
    pub(crate) fn place_settings(&mut self, ui: &mut Ui, kind: MemberKind) {
        let ws = self.ws();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let family = self.place_family();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let f_len = self.fmt();
        let (lu, lk) = self.unit(Quantity::Length);
        let tk = crate::theme::of(ui);

        // ---- header: what is being placed and what to click
        let title_key = match (family, kind) {
            (MaterialFamily::Steel, MemberKind::Column) => "ui.place.steel_column",
            (MaterialFamily::Steel, MemberKind::Beam) => "ui.place.steel_beam",
            (MaterialFamily::Steel, MemberKind::Brace) => "ui.place.steel_brace",
            (MaterialFamily::Concrete, MemberKind::Column) => "ui.place.concrete_column",
            (MaterialFamily::Concrete, _) => "ui.place.concrete_beam",
        };
        let icon = match kind {
            MemberKind::Beam => Icon::Beam,
            MemberKind::Column => Icon::Column,
            MemberKind::Brace => Icon::Brace,
        };
        let hint = match (kind, self.view_kind, self.pending.is_some()) {
            (_, ViewKind::ThreeD, _) => "ui.place.hint_3d",
            (MemberKind::Column, ViewKind::Plan(_), _) => "ui.tool.hint_column",
            (_, _, false) => "ui.tool.hint_start",
            (_, _, true) => "ui.tool.hint_end",
        };
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::hover());
            let tones = icons::Tones::of(ui.visuals(), true, false);
            icons::paint(
                ui.painter(),
                r.center(),
                icon,
                icons::IconSize::Medium,
                tones,
                None,
            );
            ui.vertical(|ui| {
                ui.label(RichText::new(t(title_key)).heading().strong());
                ui.label(RichText::new(t(hint)).small().color(tk.tool));
            });
        });
        ui.add_space(4.0);

        // ---- preset: load, save, save as, delete
        let names = self.placing.preset_names(kind, family);
        let active = self.placing.active_preset(kind, family);
        let modified = self.placing.modified(kind, family, ws);
        let mut load = None;
        let mut save = false;
        let mut delete = false;
        ui.horizontal(|ui| {
            let shown = if modified {
                format!("{active} *")
            } else {
                active.clone()
            };
            egui::ComboBox::from_id_salt("place-preset")
                .width((ui.available_width() - 90.0).max(80.0))
                .selected_text(shown)
                .show_ui(ui, |ui| {
                    for n in &names {
                        if ui.selectable_label(*n == active, n).clicked() {
                            load = Some(n.clone());
                        }
                    }
                });
            if ui
                .button(t("ui.place.save_short"))
                .on_hover_text(tra(l, "ui.place.save", &[("preset", &active)]))
                .clicked()
            {
                save = true;
            }
            ui.menu_button("…", |ui| {
                if ui.button(t("ui.place.save_as")).clicked() {
                    self.placing.save_as = Some(String::new());
                    ui.close();
                }
                if ui
                    .add_enabled(active != STANDARD, egui::Button::new(t("ui.place.delete")))
                    .clicked()
                {
                    delete = true;
                    ui.close();
                }
                if ui.button(t("ui.place.reset")).clicked() {
                    load = Some(active.clone());
                    ui.close();
                }
            });
        });
        let mut save_as = None;
        if let Some(name) = &mut self.placing.save_as {
            ui.horizontal(|ui| {
                let r = ui.add(
                    egui::TextEdit::singleline(name)
                        .hint_text(t("ui.place.preset_name"))
                        .desired_width((ui.available_width() - 90.0).max(80.0)),
                );
                r.request_focus();
                let ok = !name.trim().is_empty();
                if ui.add_enabled(ok, egui::Button::new("OK")).clicked()
                    || (ok && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    save_as = Some(name.trim().to_string());
                }
                if ui.button("✕").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    save_as = Some(String::new());
                }
            });
        }
        ui.add_space(4.0);

        // ---- the settings
        let profiles: Vec<String> = ws.profiles().iter().map(|p| p.to_string()).collect();
        let next_prefix = self.placing.settings(kind, family, ws).mark_prefix.clone();
        let next = self.next_place_mark(kind, &next_prefix);
        let mut go_plan = None;
        let mut finish = false;
        let mut pick_profile: Option<String> = None;
        let mut pick_material: Option<String> = None;
        let st = self.placing.settings(kind, family, ws);
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                category(
                    ui,
                    "place-general",
                    &t("ui.place.general"),
                    true,
                    false,
                    |ui| {
                        label(ui, &t("ui.place.mark"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut st.mark_prefix)
                                    .hint_text(next.trim_end_matches(char::is_numeric))
                                    .desired_width(fit(ui, 60.0)),
                            );
                            ui.label(
                                RichText::new(tra(l, "ui.place.next", &[("mark", &next)]))
                                    .small()
                                    .weak(),
                            );
                        });
                        ui.end_row();
                        label(ui, &t("ui.props.section"));
                        match family {
                            MaterialFamily::Steel => {
                                // typed or searched here; the full catalog tree with "…"
                                ui.horizontal(|ui| {
                                    dialog::section_combo(
                                        ui,
                                        "place-profile",
                                        fit(ui, 200.0) - 30.0,
                                        &mut st.profile,
                                        &profiles,
                                        &t("ui.form.search_profile"),
                                        &f_len,
                                    );
                                    if ui
                                        .button("…")
                                        .on_hover_text(t("ui.pick.profile_title"))
                                        .clicked()
                                    {
                                        pick_profile = Some(st.profile.clone());
                                    }
                                });
                            }
                            MaterialFamily::Concrete => {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut st.b_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                    ui.label("×");
                                    ui.add(
                                        egui::DragValue::new(&mut st.h_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                });
                            }
                        }
                        ui.end_row();
                        label(ui, &t("ui.props.material"));
                        let grades: &[&str] = match family {
                            MaterialFamily::Steel => ws.steel_grades,
                            MaterialFamily::Concrete => ws.concrete_classes,
                        };
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("place-grade")
                                .width(fit(ui, 170.0) - 30.0)
                                .selected_text(&st.grade)
                                .show_ui(ui, |ui| {
                                    for g in grades {
                                        ui.selectable_value(&mut st.grade, g.to_string(), *g);
                                    }
                                });
                            if ui
                                .button("…")
                                .on_hover_text(t("ui.pick.material_title"))
                                .clicked()
                            {
                                pick_material = Some(st.grade.clone());
                            }
                        });
                        ui.end_row();
                    },
                );
                // the section to scale, so the choice is visible without opening anything
                let w = ui.available_width();
                crate::app::section_preview::section_sketch(
                    ui,
                    &st.section(family),
                    &f_len,
                    w * 0.5,
                );

                category(
                    ui,
                    "place-position",
                    &t("ui.place.position"),
                    true,
                    false,
                    |ui| {
                        label(ui, &t("ui.props.rotation"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::DragValue::new(&mut st.rotation)
                                    .range(0.0..=359.9)
                                    .speed(1.0)
                                    .suffix("°"),
                            );
                            if ui.button("+90°").clicked() {
                                st.rotation = (st.rotation + 90.0) % 360.0;
                            }
                        });
                        ui.end_row();
                    },
                );

                if kind != MemberKind::Brace {
                    category(
                        ui,
                        "place-levels",
                        &t("ui.place.levels"),
                        true,
                        false,
                        |ui| {
                            let level_row =
                                |ui: &mut Ui,
                                 id: &str,
                                 name: &str,
                                 level: &mut Option<String>,
                                 offset: &mut f64| {
                                    label(ui, name);
                                    egui::ComboBox::from_id_salt(id)
                                        .width(fit(ui, 150.0))
                                        .selected_text(
                                            level.clone().unwrap_or_else(|| t("ui.place.auto")),
                                        )
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(level, None, t("ui.place.auto"));
                                            for lv in levels.iter().rev() {
                                                ui.selectable_value(
                                                    level,
                                                    Some(lv.name.clone()),
                                                    format!(
                                                        "{}  ({})",
                                                        lv.name,
                                                        f_len.quantity(
                                                            Quantity::Length,
                                                            lv.elevation
                                                        )
                                                    ),
                                                );
                                            }
                                        });
                                    ui.end_row();
                                    // the offset from that level, on its own row
                                    label(ui, &t("ui.place.offset"));
                                    dialog::number(ui, offset, lu, lk, 0.01, fit(ui, 90.0));
                                    ui.end_row();
                                };
                            if kind == MemberKind::Column {
                                level_row(
                                    ui,
                                    "place-top",
                                    &t("ui.place.top_level"),
                                    &mut st.top_level,
                                    &mut st.top_offset,
                                );
                                level_row(
                                    ui,
                                    "place-base",
                                    &t("ui.place.base_level"),
                                    &mut st.base_level,
                                    &mut st.base_offset,
                                );
                            } else {
                                level_row(
                                    ui,
                                    "place-level",
                                    &t("ui.props.level"),
                                    &mut st.top_level,
                                    &mut st.top_offset,
                                );
                            }
                        },
                    );
                }

                category(ui, "place-ends", &t("ui.place.ends"), true, false, |ui| {
                    label(ui, &t("ui.place.pinned"));
                    ui.checkbox(&mut st.pinned, t("ui.place.both_ends"));
                    ui.end_row();
                });

                ui.add_space(8.0);
                if self.view_kind == ViewKind::ThreeD {
                    // clicking in 3D comes with the grid guides; until then, a plan or elevation
                    ui.label(RichText::new(t("ui.place.open_plan_hint")).small().weak());
                    ui.horizontal_wrapped(|ui| {
                        for lv in levels.iter().rev() {
                            if ui.button(&lv.name).clicked() {
                                go_plan = Some(lv.id);
                            }
                        }
                    });
                    ui.add_space(4.0);
                }
                if ui.button(t("ui.tool.finish")).clicked() {
                    finish = true;
                }
            });

        if let Some(n) = load {
            self.placing.load_preset(kind, family, &n, ws);
        }
        if save {
            self.placing.save_preset(kind, family, &active);
        }
        if delete {
            self.placing.delete_preset(kind, family, &active);
            self.placing.load_preset(kind, family, STANDARD, ws);
        }
        if let Some(n) = save_as {
            if !n.is_empty() {
                self.placing.save_preset(kind, family, &n);
            }
            self.placing.save_as = None;
        }
        if let Some(d) = pick_profile {
            self.pick_profile(
                crate::app::windows::pickers::PickFor::Place(kind, family),
                &d,
            );
        }
        if let Some(g) = pick_material {
            self.pick_material(
                crate::app::windows::pickers::PickFor::Place(kind, family),
                family,
                &g,
            );
        }
        if let Some(lid) = go_plan {
            self.set_view(ViewKind::Plan(lid));
        }
        if finish {
            self.tool = Tool::Select;
            self.pending = None;
        }
    }
}
