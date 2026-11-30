//! Creation dialogs: member, level, load, new project and grid lines. They share the anatomy
//! of [`dialog`]: header, sections of label · field rows, and a footer whose primary button is
//! disabled with its reason while the input cannot be applied.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

impl StructureApp {
    // ------------------------------------------------------------------ member

    pub(crate) fn member_window(&mut self, ctx: &egui::Context) {
        if !self.member_form.open {
            return;
        }
        let ws = self.ws();
        let marks = ws.marks;
        let Some(s) = &self.session else { return };
        let m = s.model().clone();
        let (lu, lk) = self.unit(Quantity::Length);
        let f_len = self.fmt();
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let kind_word = |k: MemberKind| match k {
            MemberKind::Beam => t("ui.kind.beam"),
            MemberKind::Column => t("ui.kind.column"),
            MemberKind::Brace => t("ui.kind.brace"),
        };
        let icon = match self.member_form.kind {
            MemberKind::Beam => Icon::Beam,
            MemberKind::Column => Icon::Column,
            MemberKind::Brace => Icon::Brace,
        };
        let f = &self.member_form;
        let (grade, section) = match f.family {
            MaterialFamily::Steel => (f.steel_grade.clone(), f.profile.clone()),
            MaterialFamily::Concrete => (
                f.concrete_class.clone(),
                format!("{:.0}×{:.0} cm", f.b_cm, f.h_cm),
            ),
        };
        let family_word = match f.family {
            MaterialFamily::Steel => t("ui.form.steel"),
            MaterialFamily::Concrete => t("ui.form.concrete"),
        };
        let subtitle = format!("{} · {grade} · {section}", kind_word(f.kind));
        let title = format!("{} — {family_word}", t("ui.form.member.title"));
        // concrete is placed as beams and columns only (as in the Concrete tab)
        let kinds: Vec<MemberKind> = match f.family {
            MaterialFamily::Steel => vec![MemberKind::Beam, MemberKind::Column, MemberKind::Brace],
            MaterialFamily::Concrete => vec![MemberKind::Beam, MemberKind::Column],
        };
        let profiles: Vec<String> = ws.profiles().iter().map(|p| p.to_string()).collect();
        let column_mode = self.member_form.kind == MemberKind::Column && !levels.is_empty();
        let mut draw_in_plan = false;
        let spec = Spec {
            id: "member-dialog",
            icon,
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: false,
        };
        let f = &mut self.member_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            let options: Vec<_> = kinds
                .iter()
                .map(|&k| {
                    let icon = match k {
                        MemberKind::Beam => Icon::Beam,
                        MemberKind::Column => Icon::Column,
                        MemberKind::Brace => Icon::Brace,
                    };
                    (k, Some(icon), kind_word(k))
                })
                .collect();
            dialog::segmented(ui, &mut f.kind, &options);

            dialog::section(ui, &t("ui.form.sec.material"));
            let same_kind: Vec<&app_api::core_bim::MemberType> = m
                .member_types
                .values()
                .filter(|x| x.kind == f.kind && x.material.family == f.family)
                .collect();
            if !same_kind.is_empty() {
                let (grade, section) = match f.family {
                    MaterialFamily::Steel => {
                        (f.steel_grade.clone(), dialog::steel_section(&f.profile))
                    }
                    MaterialFamily::Concrete => (
                        f.concrete_class.clone(),
                        SectionRef::Rectangular {
                            b: f.b_cm / 100.0,
                            h: f.h_cm / 100.0,
                        },
                    ),
                };
                let current = same_kind
                    .iter()
                    .find(|x| x.material.grade == grade && x.section == section)
                    .map(|x| x.name.clone())
                    .unwrap_or_else(|| t("ui.types.new_from_section"));
                dialog::field(
                    ui,
                    &t("ui.types.type"),
                    Some(&t("ui.types.pick_hint")),
                    |ui| {
                        egui::ComboBox::from_id_salt("member-type")
                            .width(260.0)
                            .selected_text(current)
                            .show_ui(ui, |ui| {
                                for x in &same_kind {
                                    if ui.selectable_label(false, &x.name).clicked() {
                                        f.family = x.material.family;
                                        match (&x.section, x.material.family) {
                                            (SectionRef::Catalog { designation }, _) => {
                                                f.steel_grade = x.material.grade.clone();
                                                f.profile = designation.clone();
                                            }
                                            (SectionRef::Rectangular { b, h }, _) => {
                                                f.concrete_class = x.material.grade.clone();
                                                f.b_cm = b * 100.0;
                                                f.h_cm = h * 100.0;
                                            }
                                            (SectionRef::Parametric(p), _) => {
                                                f.steel_grade = x.material.grade.clone();
                                                f.profile = p.to_string();
                                            }
                                        }
                                    }
                                }
                            });
                    },
                );
            }
            dialog::field(ui, &t("ui.props.material"), None, |ui| {
                match f.family {
                    MaterialFamily::Steel => {
                        egui::ComboBox::from_id_salt("grade")
                            .width(120.0)
                            .selected_text(&f.steel_grade)
                            .show_ui(ui, |ui| {
                                for g in ws.steel_grades.iter().copied() {
                                    ui.selectable_value(&mut f.steel_grade, g.to_string(), g);
                                }
                            });
                    }
                    MaterialFamily::Concrete => {
                        egui::ComboBox::from_id_salt("class")
                            .width(120.0)
                            .selected_text(&f.concrete_class)
                            .show_ui(ui, |ui| {
                                for c in ws.concrete_classes {
                                    ui.selectable_value(&mut f.concrete_class, c.to_string(), *c);
                                }
                            });
                    }
                }
            });
            dialog::field(ui, &t("ui.props.section"), None, |ui| match f.family {
                MaterialFamily::Steel => {
                    dialog::section_combo(
                        ui,
                        "profile",
                        200.0,
                        &mut f.profile,
                        &profiles,
                        &t("ui.form.search_profile"),
                        &f_len,
                    );
                }
                MaterialFamily::Concrete => {
                    ui.label(RichText::new("b").weak());
                    ui.add_sized(
                        [76.0, 24.0],
                        egui::DragValue::new(&mut f.b_cm)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                    ui.label(RichText::new("h").weak());
                    ui.add_sized(
                        [76.0, 24.0],
                        egui::DragValue::new(&mut f.h_cm)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                }
            });
            let preview = match f.family {
                MaterialFamily::Steel => dialog::steel_section(&f.profile),
                MaterialFamily::Concrete => SectionRef::Rectangular {
                    b: f.b_cm / 100.0,
                    h: f.h_cm / 100.0,
                },
            };
            let w = ui.available_width();
            super::super::section_preview::section_card(ui, &preview, &f_len, w);

            dialog::section(ui, &t("ui.form.sec.orientation"));
            dialog::field(ui, &t("ui.props.rotation"), None, |ui| {
                ui.add_sized(
                    [76.0, 24.0],
                    egui::DragValue::new(&mut f.rotation)
                        .range(0.0..=359.9)
                        .speed(1.0)
                        .suffix("°"),
                );
                for q in [0.0, 90.0] {
                    if ui
                        .selectable_label(f.rotation == q, format!("{q:.0}°"))
                        .clicked()
                    {
                        f.rotation = q;
                    }
                }
            });
            dialog::field(
                ui,
                &t("ui.form.ends"),
                Some(&t("ui.form.pinned_hint")),
                |ui| ui.checkbox(&mut f.pinned, t("ui.form.pinned")),
            );

            dialog::section(ui, &t("ui.form.sec.position"));
            let level_combo = |ui: &mut Ui, id: &str, v: &mut Option<Id>, none: bool| {
                let sel = v
                    .and_then(|i| levels.iter().find(|lv| lv.id == i))
                    .map(|lv| {
                        format!(
                            "{}  ({})",
                            lv.name,
                            f_len.quantity(Quantity::Length, lv.elevation)
                        )
                    })
                    .unwrap_or_else(|| "—".into());
                egui::ComboBox::from_id_salt(id)
                    .width(200.0)
                    .selected_text(sel)
                    .show_ui(ui, |ui| {
                        if none {
                            ui.selectable_value(v, None, "—");
                        }
                        for lv in levels.iter().rev() {
                            ui.selectable_value(
                                v,
                                Some(lv.id),
                                format!(
                                    "{}  ({})",
                                    lv.name,
                                    f_len.quantity(Quantity::Length, lv.elevation)
                                ),
                            );
                        }
                    });
            };
            if column_mode {
                dialog::field(ui, &t("ui.form.position"), None, |ui| {
                    dialog::coords(ui, &mut f.start, 2, lu, lk)
                });
                dialog::field(ui, &t("ui.form.base"), None, |ui| {
                    level_combo(ui, "base", &mut f.base_level, false)
                });
                let height = match (
                    f.base_level.and_then(|i| m.levels.get(&i)),
                    f.top_level.and_then(|i| m.levels.get(&i)),
                ) {
                    (Some(b), Some(tp)) => Some(tp.elevation - b.elevation),
                    _ => None,
                };
                let hint = height.map(|h| {
                    tra(
                        l,
                        "ui.form.height_hint",
                        &[("h", &f_len.quantity(Quantity::Length, h))],
                    )
                });
                dialog::field(ui, &t("ui.form.top"), hint.as_deref(), |ui| {
                    level_combo(ui, "top", &mut f.top_level, false)
                });
            } else {
                dialog::field(ui, &t("ui.props.start"), None, |ui| {
                    dialog::coords(ui, &mut f.start, 3, lu, lk)
                });
                let len = ((f.end[0] - f.start[0]).powi(2)
                    + (f.end[1] - f.start[1]).powi(2)
                    + (f.end[2] - f.start[2]).powi(2))
                .sqrt();
                let hint = tra(
                    l,
                    "ui.form.length_hint",
                    &[("l", &f_len.quantity(Quantity::Length, len))],
                );
                dialog::field(ui, &t("ui.props.end"), Some(&hint), |ui| {
                    dialog::coords(ui, &mut f.end, 3, lu, lk)
                });
                dialog::field(ui, &t("ui.props.level"), None, |ui| {
                    level_combo(ui, "lvl", &mut f.level, true)
                });
            }

            dialog::section(ui, &t("ui.form.sec.identity"));
            let taken = {
                let n = f.name.trim();
                !n.is_empty() && m.elements.values().any(|e| e.name.as_deref() == Some(n))
            };
            dialog::field(
                ui,
                &t("ui.props.mark"),
                Some(&t("ui.form.mark_hint")),
                |ui| {
                    ui.add_sized(
                        [200.0, 24.0],
                        egui::TextEdit::singleline(&mut f.name)
                            .hint_text(next_mark(&m, f.kind, marks)),
                    )
                },
            );
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.checkbox(&mut f.keep_open, t("ui.form.keep_open"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !levels.is_empty()
                        && ui
                            .link(t("ui.form.draw_in_plan"))
                            .on_hover_text(t("ui.form.draw_in_plan_hint"))
                            .clicked()
                    {
                        draw_in_plan = true;
                    }
                });
            });

            // what would stop the placement
            let ready = if column_mode {
                match (
                    f.base_level.and_then(|i| m.levels.get(&i)),
                    f.top_level.and_then(|i| m.levels.get(&i)),
                ) {
                    (Some(b), Some(tp)) if tp.elevation > b.elevation => Ok(()),
                    _ => Err(t("ui.err.column_levels")),
                }
            } else if (0..3).all(|i| (f.end[i] - f.start[i]).abs() < 1e-6) {
                Err(t("ui.form.err.zero_length"))
            } else {
                Ok(())
            };
            let ready = ready.and_then(|()| {
                if taken {
                    Err(t("ui.form.err.mark_taken"))
                } else {
                    Ok(())
                }
            });
            Footer {
                primary: tra(
                    l,
                    "ui.form.place",
                    &[("kind", &kind_word(f.kind).to_lowercase())],
                ),
                ready,
                note: Some(t("ui.form.member.hint")),
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        if draw_in_plan {
            let kind = self.member_form.kind;
            let target = self.member_form.level.or(self.member_form.base_level);
            if let Some(lid) = target.or_else(|| levels.last().map(|lv| lv.id)) {
                self.set_view(ViewKind::Plan(lid));
            }
            self.tool = Tool::Place(kind);
            self.member_form.open = false;
            return;
        }
        match choice {
            Choice::Cancel => self.member_form.open = false,
            Choice::Primary => self.place_member_from_form(&m, &levels, marks),
            Choice::Stay => {}
        }
    }

    fn place_member_from_form(
        &mut self,
        m: &Model,
        levels: &[app_api::core_bim::Level],
        marks: [&str; 3],
    ) {
        let f = &self.member_form;
        let lvl = |id: Option<Id>| id.and_then(|i| m.levels.get(&i));
        let (start, end, level) = if f.kind == MemberKind::Column && !levels.is_empty() {
            let (Some(b), Some(tp)) = (lvl(f.base_level), lvl(f.top_level)) else {
                return;
            };
            (
                [f.start[0], f.start[1], b.elevation],
                [f.start[0], f.start[1], tp.elevation],
                Some(b.name.clone()),
            )
        } else {
            (f.start, f.end, lvl(f.level).map(|lv| lv.name.clone()))
        };
        let (material, section) = match f.family {
            MaterialFamily::Steel => (f.steel_grade.clone(), dialog::steel_section(&f.profile)),
            MaterialFamily::Concrete => (
                f.concrete_class.clone(),
                SectionRef::Rectangular {
                    b: f.b_cm / 100.0,
                    h: f.h_cm / 100.0,
                },
            ),
        };
        // an empty mark takes the suggested one
        let name = Some(f.name.trim().to_string())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| next_mark(m, f.kind, marks));
        let intent = tra(self.locale, "ui.intent.member", &[("element", &name)]);
        let kind = f.kind;
        let keep = f.keep_open;
        let cmd = Command::CreateMember {
            member_type: None,
            kind,
            start,
            end,
            material,
            section,
            name: Some(name.clone()),
            level,
            rotation: f.rotation,
            releases: f.pinned.then_some(app_api::core_bim::Releases::PINNED),
        };
        if self.run(&intent, vec![cmd]) {
            let model = self.session.as_ref().map(|s| s.model().clone());
            if let Some(m) = model {
                self.member_form.name = next_mark(&m, kind, marks);
                let id = m
                    .elements
                    .values()
                    .find(|e| e.name.as_deref() == Some(name.as_str()))
                    .map(|e| e.id);
                self.select(id, false);
            }
            self.member_form.open = keep;
        }
    }

    // ------------------------------------------------------------------ load

    pub(crate) fn load_window(&mut self, ctx: &egui::Context) {
        if !self.load_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        use app_api::core_bim::{LoadDirection, LoadNature};
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let (fu, fk) = self.unit(Quantity::Force);
        let (len_u, len_k) = self.unit(Quantity::Length);
        let nature_word = |n: LoadNature| match n {
            LoadNature::Permanent => t("ui.nature.permanent"),
            LoadNature::Variable => t("ui.nature.variable"),
            LoadNature::Wind => t("ui.nature.wind"),
            LoadNature::Accidental => t("ui.nature.accidental"),
        };
        let mut members: Vec<_> = m
            .elements
            .values()
            .filter(|e| e.member_kind().is_some())
            .collect();
        members.sort_by_key(|e| e.label());
        let labels: Vec<String> = members.iter().map(|e| e.label()).collect();
        let selected_member = self
            .selected
            .filter(|id| m.elements.get(id).and_then(|e| e.member_kind()).is_some());
        let mut create_case = false;
        let title = t("ui.form.load.title");
        let target = if self.load_form.nodal {
            t("ui.load.nodal")
        } else {
            self.load_form
                .element
                .and_then(|i| m.elements.get(&i))
                .map(|e| e.label())
                .unwrap_or_else(|| "—".into())
        };
        let subtitle = format!("{} {} · {target}", t("ui.form.case"), self.load_form.case);
        let spec = Spec {
            id: "load-dialog",
            icon: Icon::Load,
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: false,
        };
        let f = &mut self.load_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            dialog::segmented(
                ui,
                &mut f.nodal,
                &[
                    (false, Some(Icon::Beam), t("ui.load.member")),
                    (true, Some(Icon::Load), t("ui.load.nodal")),
                ],
            );

            dialog::section(ui, &t("ui.form.sec.case"));
            dialog::field(ui, &t("ui.form.case"), None, |ui| {
                let sel = m
                    .load_cases
                    .get(&f.case)
                    .map(|c| format!("{} — {}", f.case, nature_word(c.nature)))
                    .unwrap_or_else(|| f.case.clone());
                egui::ComboBox::from_id_salt("lc")
                    .width(200.0)
                    .selected_text(sel)
                    .show_ui(ui, |ui| {
                        for (k, c) in &m.load_cases {
                            ui.selectable_value(
                                &mut f.case,
                                k.clone(),
                                format!("{k} — {}", nature_word(c.nature)),
                            );
                        }
                    });
                if ui
                    .selectable_label(f.adding_case, format!("+ {}", t("ui.load.new_case")))
                    .clicked()
                {
                    f.adding_case = !f.adding_case;
                }
            });
            if f.adding_case {
                dialog::field(ui, "", None, |ui| {
                    ui.add_sized(
                        [64.0, 24.0],
                        egui::TextEdit::singleline(&mut f.new_case).hint_text("W1"),
                    );
                    let mut n = f.new_nature.unwrap_or(LoadNature::Wind);
                    if dialog::segmented(
                        ui,
                        &mut n,
                        &[
                            (
                                LoadNature::Permanent,
                                None,
                                nature_word(LoadNature::Permanent),
                            ),
                            (
                                LoadNature::Variable,
                                None,
                                nature_word(LoadNature::Variable),
                            ),
                            (LoadNature::Wind, None, nature_word(LoadNature::Wind)),
                        ],
                    ) || f.new_nature.is_none()
                    {
                        f.new_nature = Some(n);
                    }
                    let ok = !f.new_case.trim().is_empty()
                        && !m.load_cases.contains_key(f.new_case.trim());
                    if ui
                        .add_enabled(ok, egui::Button::new(t("ui.form.create")))
                        .clicked()
                    {
                        create_case = true;
                    }
                });
            }

            dialog::section(ui, &t("ui.form.sec.application"));
            if !f.nodal {
                dialog::field(ui, &t("ui.form.element"), None, |ui| {
                    let mut current = f
                        .element
                        .and_then(|i| m.elements.get(&i))
                        .map(|e| e.label())
                        .unwrap_or_default();
                    if dialog::search_combo(
                        ui,
                        "lel",
                        160.0,
                        &mut current,
                        &labels,
                        &t("ui.form.search_element"),
                    ) {
                        f.element = members.iter().find(|e| e.label() == current).map(|e| e.id);
                    }
                    if ui
                        .add_enabled(
                            selected_member.is_some() && selected_member != f.element,
                            egui::Button::new(t("ui.form.use_selection")),
                        )
                        .clicked()
                    {
                        f.element = selected_member;
                    }
                });
                dialog::field(ui, &t("ui.load.direction"), None, |ui| {
                    dialog::segmented(
                        ui,
                        &mut f.direction,
                        &[
                            (LoadDirection::Gravity, None, t("ui.load.gravity")),
                            (LoadDirection::X, None, "X".into()),
                            (LoadDirection::Y, None, "Y".into()),
                        ],
                    );
                });
                dialog::field(
                    ui,
                    &t("ui.form.load.q"),
                    Some(&t("ui.form.load.hint")),
                    |ui| {
                        ui.add_sized(
                            [120.0, 24.0],
                            egui::DragValue::new(&mut f.q)
                                .speed(0.1)
                                .suffix(format!(" {lu}")),
                        )
                    },
                );
            } else {
                dialog::field(
                    ui,
                    &t("ui.load.position"),
                    Some(&t("ui.load.nodal_hint")),
                    |ui| dialog::coords(ui, &mut f.position, 3, len_u, len_k),
                );
                dialog::field(ui, &t("ui.load.force"), None, |ui| {
                    use crate::theme::scene::{AXIS_X, AXIS_Y, AXIS_Z};
                    for (i, (axis, col)) in [("Fx", AXIS_X), ("Fy", AXIS_Y), ("Fz", AXIS_Z)]
                        .into_iter()
                        .enumerate()
                    {
                        ui.label(RichText::new(axis).strong().color(col));
                        ui.add_sized(
                            [78.0, 24.0],
                            egui::DragValue::new(&mut f.force[i])
                                .speed(0.1)
                                .suffix(format!(" {fu}")),
                        );
                    }
                });
            }
            ui.add_space(6.0);
            ui.checkbox(&mut f.keep_open, t("ui.form.keep_open"));
            let ready = if f.nodal {
                if f.force.iter().all(|v| *v == 0.0) {
                    Err(t("ui.form.err.zero_force"))
                } else {
                    Ok(())
                }
            } else if f.element.is_none() {
                Err(t("ui.form.err.no_member"))
            } else if f.q == 0.0 {
                Err(t("ui.form.err.zero_load"))
            } else {
                Ok(())
            };
            let ready = ready.and_then(|()| {
                if m.load_cases.contains_key(&f.case) {
                    Ok(())
                } else {
                    Err(t("ui.form.err.no_case"))
                }
            });
            Footer {
                primary: t("ui.form.load.submit"),
                ready,
                note: None,
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        if create_case {
            let id = self.load_form.new_case.trim().to_string();
            let nature = self.load_form.new_nature.unwrap_or(LoadNature::Wind);
            let intent = tra(l, "ui.intent.load_case", &[("case", &id)]);
            if self.run(
                &intent,
                vec![Command::CreateLoadCase {
                    id: id.clone(),
                    nature,
                    description: String::new(),
                }],
            ) {
                self.load_form.case = id;
                self.load_form.new_case.clear();
                self.load_form.adding_case = false;
            }
        }
        match choice {
            Choice::Cancel => self.load_form.open = false,
            Choice::Primary => {
                let f = &self.load_form;
                let keep = f.keep_open;
                let ok = if f.nodal {
                    let intent = tra(l, "ui.intent.nodal_load", &[("case", &f.case)]);
                    let cmd = Command::AddNodalLoad {
                        position: f.position,
                        case: f.case.clone(),
                        force: [f.force[0] / fk, f.force[1] / fk, f.force[2] / fk],
                        moment: [0.0; 3],
                    };
                    self.run(&intent, vec![cmd])
                } else if let Some(el) = f.element {
                    let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
                    let intent = tra(l, "ui.intent.load", &[("element", &label)]);
                    let cmd = Command::AddMemberLoad {
                        element: el.to_string(),
                        case: f.case.clone(),
                        q: f.q / lk,
                        direction: f.direction,
                    };
                    self.run(&intent, vec![cmd])
                } else {
                    false
                };
                if ok {
                    self.load_form.open = keep;
                }
            }
            Choice::Stay => {}
        }
    }

    // ------------------------------------------------------------------ new project

    pub(crate) fn new_window(&mut self, ctx: &egui::Context) {
        if !self.new_form.open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        if self.new_form.name.is_empty() {
            self.new_form.name = t("ui.new.default_name");
        }
        let title = t("ui.new.title");
        let subtitle = t("ui.new.subtitle");
        let spec = Spec {
            id: "new-dialog",
            icon: Icon::New,
            title: &title,
            subtitle: &subtitle,
            width: 560.0,
            modal: true,
        };
        let mut ws_choice = self.new_workspace.clone();
        let mut quick = false;
        let f = &mut self.new_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            let r = dialog::field(ui, &t("ui.props.name"), None, |ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut f.name)
                        .desired_width(ui.available_width())
                        .min_size(egui::vec2(0.0, crate::theme::space::FIELD)),
                )
            });
            if f.focus {
                r.request_focus();
                // select the default name so typing replaces it
                if let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), r.id) {
                    let all = egui::text::CCursorRange::two(
                        egui::text::CCursor::new(0),
                        egui::text::CCursor::new(f.name.chars().count()),
                    );
                    st.cursor.set_char_range(Some(all));
                    st.store(ui.ctx(), r.id);
                }
                f.focus = false;
            }
            dialog::section(ui, &t("ui.new.region"));
            let tk = crate::theme::of(ui);
            let gap = 10.0;
            let margin = 10.0;
            // two equal columns spanning the dialog body
            let card_w = ((ui.available_width() - gap) / 2.0 - 2.0 * margin).floor();
            let cards = app_api::workspace::WORKSPACES;
            for pair in cards.chunks(2) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for w in pair {
                        let on = ws_choice == w.id;
                        let frame = egui::Frame::new()
                            .inner_margin(egui::Margin::same(margin as i8))
                            .corner_radius(8)
                            .fill(if on {
                                tk.accent.gamma_multiply(0.14)
                            } else {
                                tk.bg_input
                            })
                            .stroke(egui::Stroke::new(
                                if on { 1.5 } else { 1.0 },
                                if on { tk.accent } else { tk.border },
                            ));
                        let r = frame
                            .show(ui, |ui| {
                                ui.set_width(card_w);
                                ui.set_min_height(86.0);
                                ui.vertical(|ui| {
                                    ui.label(
                                        RichText::new(tr(l, w.name_key)).strong().color(tk.text),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(tr(l, w.description_key))
                                                .small()
                                                .color(tk.text_weak),
                                        )
                                        .wrap(),
                                    );
                                    let codes = if w.codes.is_empty() {
                                        tr(l, "ui.ws.planned")
                                    } else {
                                        w.codes
                                            .iter()
                                            .map(|c| {
                                                c.split(':').next().unwrap_or(c).to_uppercase()
                                            })
                                            .collect::<Vec<_>>()
                                            .join(" · ")
                                    };
                                    ui.label(
                                        RichText::new(codes)
                                            .small()
                                            .color(if on { tk.accent } else { tk.text_weak }),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand);
                        if r.clicked() {
                            ws_choice = w.id.to_string();
                        }
                        if r.double_clicked() {
                            ws_choice = w.id.to_string();
                            quick = true;
                        }
                    }
                });
                ui.add_space(gap - ui.spacing().item_spacing.y);
            }
            Footer {
                primary: t("ui.new.submit"),
                ready: if f.name.trim().is_empty() {
                    Err(t("ui.form.err.name_empty"))
                } else {
                    Ok(())
                },
                note: Some(t("ui.new.note")),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        self.new_workspace = ws_choice;
        let choice = if quick && !self.new_form.name.trim().is_empty() {
            Choice::Primary
        } else {
            choice
        };
        match choice {
            Choice::Cancel => self.new_form.open = false,
            Choice::Primary => {
                self.new_form.open = false;
                let name = self.new_form.name.trim().to_string();
                self.action_new(&name);
            }
            Choice::Stay => {}
        }
    }

    // ------------------------------------------------------------------ grid

    pub(crate) fn grid_window(&mut self, ctx: &egui::Context) {
        if !self.grid_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let fmt = self.fmt();
        let mut delete = None;
        let title = t("ui.grid.title");
        let subtitle = t("ui.grid.subtitle");
        let spec = Spec {
            id: "grid-dialog",
            icon: Icon::Axes,
            title: &title,
            subtitle: &subtitle,
            width: 560.0,
            modal: true,
        };
        let f = &mut self.grid_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            let mut parsed: Vec<Result<Vec<f64>, String>> = Vec::new();
            for (key, text, dir) in [
                ("ui.grid.x", &mut f.x, GridDirection::X),
                ("ui.grid.y", &mut f.y, GridDirection::Y),
            ] {
                let p = app_api::parse_spacing(text).map_err(|e| e.to_string());
                let hint = match &p {
                    Ok(v) if !v.is_empty() => Some(format!(
                        "{}…{} · {} · {}",
                        app_api::grid_name(dir, 0),
                        app_api::grid_name(dir, v.len() - 1),
                        tra(l, "ui.grid.count", &[("n", &v.len().to_string())]),
                        fmt.quantity(Quantity::Length, v.last().copied().unwrap_or(0.0)),
                    )),
                    Ok(_) => None,
                    Err(_) => None,
                };
                dialog::field(ui, &t(key), hint.as_deref(), |ui| {
                    let mut edit = egui::TextEdit::singleline(text)
                        .hint_text("0 3*6 4.5")
                        .font(egui::TextStyle::Monospace);
                    if p.is_err() {
                        edit = edit.background_color(tk.error.gamma_multiply(0.15));
                    }
                    ui.add_sized([300.0, 24.0], edit);
                });
                if let Err(e) = &p {
                    ui.horizontal(|ui| {
                        ui.add_space(dialog::LABEL_W + 8.0);
                        ui.label(RichText::new(e).small().color(tk.error));
                    });
                }
                parsed.push(p);
            }
            ui.horizontal(|ui| {
                ui.add_space(dialog::LABEL_W + 8.0);
                ui.label(RichText::new(t("ui.grid.help")).small().color(tk.text_weak));
            });
            // live preview of the new grid lines, to scale
            dialog::section(ui, &t("ui.grid.preview"));
            grid_preview(
                ui,
                parsed.first().and_then(|p| p.as_ref().ok()),
                parsed.get(1).and_then(|p| p.as_ref().ok()),
            );
            if !m.grids.is_empty() {
                dialog::section(ui, &t("ui.grid.existing"));
                for d in [GridDirection::X, GridDirection::Y] {
                    ui.horizontal_wrapped(|ui| {
                        for g in m.grid_lines(d) {
                            let text = format!(
                                "{}  {}  ×",
                                g.name,
                                fmt.quantity(Quantity::Length, g.offset)
                            );
                            if ui
                                .add(egui::Button::new(text).corner_radius(12))
                                .on_hover_text(t("ui.grid.delete_hint"))
                                .clicked()
                            {
                                delete = Some(g.name.clone());
                            }
                        }
                    });
                }
            }
            let ready = match (&parsed[0], &parsed[1]) {
                (Err(e), _) | (_, Err(e)) => Err(e.clone()),
                (Ok(x), Ok(y)) if x.is_empty() && y.is_empty() => Err(t("ui.grid.err.empty")),
                _ => Ok(()),
            };
            Footer {
                primary: t("ui.grid.create"),
                ready,
                note: None,
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        if let Some(name) = delete {
            let intent = tra(l, "ui.intent.delete_grid", &[("name", &name)]);
            self.run(&intent, vec![Command::DeleteGridLine { grid: name }]);
        }
        match choice {
            Choice::Cancel => self.grid_form.open = false,
            Choice::Primary => match app_api::grid_commands(&self.grid_form.x, &self.grid_form.y) {
                Ok(cmds) if !cmds.is_empty() => {
                    if self.run(&tr(l, "ui.intent.grid"), cmds) {
                        self.grid_form.open = false;
                    }
                }
                Ok(_) => {}
                Err(e) => self.error(e),
            },
            Choice::Stay => {}
        }
    }
}

/// Plan sketch of the grid lines being created (X lines vertical, Y lines horizontal).
fn grid_preview(ui: &mut Ui, xs: Option<&Vec<f64>>, ys: Option<&Vec<f64>>) {
    let tk = crate::theme::of(ui);
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 170.0), egui::Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, 8.0, tk.bg_input);
    p.rect_stroke(
        rect,
        8.0,
        egui::Stroke::new(1.0, tk.border),
        egui::StrokeKind::Inside,
    );
    let xs: &[f64] = xs.map_or(&[], |v| v.as_slice());
    let ys: &[f64] = ys.map_or(&[], |v| v.as_slice());
    let span = |v: &[f64]| v.last().copied().unwrap_or(0.0) - v.first().copied().unwrap_or(0.0);
    let (sx, sy) = (span(xs).max(1.0), span(ys).max(1.0));
    let inner = rect.shrink2(egui::vec2(40.0, 30.0));
    let k = (inner.width() / sx as f32).min(inner.height() / sy as f32);
    let origin = egui::pos2(
        inner.center().x - sx as f32 * k / 2.0,
        inner.center().y + sy as f32 * k / 2.0,
    );
    let x0 = xs.first().copied().unwrap_or(0.0);
    let y0 = ys.first().copied().unwrap_or(0.0);
    let (top, bottom) = (origin.y - sy as f32 * k - 12.0, origin.y + 12.0);
    let (left, right) = (origin.x - 12.0, origin.x + sx as f32 * k + 12.0);
    let line = egui::Stroke::new(1.0, crate::theme::scene::GRID);
    let font = egui::FontId::proportional(10.5);
    for (i, x) in xs.iter().enumerate() {
        let px = origin.x + (*x - x0) as f32 * k;
        p.line_segment([egui::pos2(px, top), egui::pos2(px, bottom)], line);
        let c = egui::pos2(px, top - 9.0);
        p.circle_stroke(c, 8.0, line);
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            app_api::grid_name(GridDirection::X, i),
            font.clone(),
            tk.text,
        );
    }
    for (i, y) in ys.iter().enumerate() {
        let py = origin.y - (*y - y0) as f32 * k;
        p.line_segment([egui::pos2(left, py), egui::pos2(right, py)], line);
        let c = egui::pos2(left - 9.0, py);
        p.circle_stroke(c, 8.0, line);
        p.text(
            c,
            egui::Align2::CENTER_CENTER,
            app_api::grid_name(GridDirection::Y, i),
            font.clone(),
            tk.text,
        );
    }
    if xs.is_empty() && ys.is_empty() {
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "—",
            font,
            tk.text_weak,
        );
    }
}
