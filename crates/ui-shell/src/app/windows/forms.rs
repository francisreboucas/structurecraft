//! Creation dialogs: member, level, load, new project and grid lines. They share the anatomy
//! of [`dialog`]: header, sections of label · field rows, and a footer whose primary button is
//! disabled with its reason while the input cannot be applied.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

impl StructureApp {
    // ------------------------------------------------------------------ load

    pub(crate) fn load_window(&mut self, ctx: &egui::Context) {
        if !self.load_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        use app_api::core_bim::{LoadDirection, LoadNature, MemberLoadKind};
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let fmt = self.fmt();
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let (fu, fk) = self.unit(Quantity::Force);
        let (mu, mk) = self.unit(Quantity::Moment);
        let (len_u, len_k) = self.unit(Quantity::Length);
        let (tu, temp_k) = self.unit(Quantity::TemperatureDifference);
        let nature_word = |n: LoadNature| match n {
            LoadNature::Permanent => t("ui.nature.permanent"),
            LoadNature::Variable => t("ui.nature.variable"),
            LoadNature::Wind => t("ui.nature.wind"),
            LoadNature::Accidental => t("ui.nature.accidental"),
        };
        let kind_word = |k: MemberLoadKind| t(&format!("ui.load.kind.{}", k.name()));
        let dir_word = |d: LoadDirection| match d {
            LoadDirection::Gravity => t("ui.load.gravity"),
            other => t(&format!("ui.load.dir.{}", other.name())),
        };
        let mut members: Vec<_> = m
            .elements
            .values()
            .filter(|e| e.member_kind().is_some())
            .collect();
        members.sort_by_cached_key(|e| e.label());
        let labels: Vec<String> = members.iter().map(|e| e.label()).collect();
        let selected_member = self
            .selected
            .filter(|id| m.elements.get(id).and_then(|e| e.member_kind()).is_some());
        let mut create_case = false;
        // NBR 8681 workspace: the new case takes a category and overrides (RFC 0007)
        let nbr = self.nbr8681();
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
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: false,
        };
        // the member's length, for the positions (SI)
        let length = self
            .load_form
            .element
            .and_then(|i| m.elements.get(&i))
            .and_then(|e| e.axis())
            .map(|a| a.length());
        let f = &mut self.load_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            let inline_error = |ui: &mut Ui, e: &str| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).small().color(tk.error));
                });
            };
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
                        && !m.load_cases.contains_key(f.new_case.trim())
                        && (!nbr || f.new_fields.values().is_ok());
                    if ui
                        .add_enabled(ok, egui::Button::new(t("ui.form.create")))
                        .clicked()
                    {
                        create_case = true;
                    }
                });
                if nbr {
                    let nature = f.new_nature.unwrap_or(LoadNature::Wind);
                    super::cases::case_fields_ui(ui, &mut f.new_fields, nature, l, "new-case");
                }
            }

            dialog::section(ui, &t("ui.form.sec.application"));
            // the first problem with the input, for the footer
            let mut problem: Option<String> = None;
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
                dialog::field(ui, &t("ui.load.kind"), None, |ui| {
                    egui::ComboBox::from_id_salt("lkind")
                        .width(160.0)
                        .selected_text(kind_word(f.kind))
                        .show_ui(ui, |ui| {
                            for k in [
                                MemberLoadKind::Uniform,
                                MemberLoadKind::Point,
                                MemberLoadKind::Moment,
                                MemberLoadKind::Trapezoidal,
                                MemberLoadKind::Temperature,
                            ] {
                                ui.selectable_value(&mut f.kind, k, kind_word(k));
                            }
                        });
                });
                // a moment's direction is its axis, and gravity is not one
                if f.kind == MemberLoadKind::Moment && f.direction == LoadDirection::Gravity {
                    f.direction = LoadDirection::LocalZ;
                }
                let span = length.map(|v| fmt.quantity(Quantity::Length, v));
                let span = span.as_deref().unwrap_or("—");
                // a position typed in display units: None when empty, Err with the reason
                let position = |text: &str| -> Result<Option<f64>, String> {
                    let text = text.trim();
                    if text.is_empty() {
                        return Ok(None);
                    }
                    let v: f64 = text
                        .replace(',', ".")
                        .parse()
                        .map_err(|_| t("ui.load.err.number"))?;
                    let si = v / len_k;
                    match length {
                        Some(len) if !(-1e-4..=len + 1e-4).contains(&si) || !v.is_finite() => {
                            Err(tra(l, "ui.load.err.range", &[("l", span)]))
                        }
                        _ => Ok(Some(si)),
                    }
                };
                let pos_edit = |ui: &mut Ui, text: &mut String, hint: &str, bad: bool| {
                    let mut edit = egui::TextEdit::singleline(text).hint_text(hint);
                    if bad {
                        edit = edit.background_color(tk.error.gamma_multiply(0.15));
                    }
                    ui.add_sized([72.0, 24.0], edit);
                    ui.label(len_u);
                };
                let value = |ui: &mut Ui, v: &mut f64, unit: &str| {
                    ui.add_sized(
                        [120.0, 24.0],
                        egui::DragValue::new(v)
                            .speed(0.1)
                            .suffix(format!(" {unit}")),
                    )
                };
                match f.kind {
                    MemberLoadKind::Uniform => {
                        dialog::field(
                            ui,
                            &t("ui.load.f.q"),
                            Some(&t("ui.load.hint.uniform")),
                            |ui| value(ui, &mut f.q, lu),
                        );
                        if f.q == 0.0 {
                            problem.get_or_insert(t("ui.form.err.zero_load"));
                        }
                    }
                    MemberLoadKind::Point | MemberLoadKind::Moment => {
                        let (key, unit) = if f.kind == MemberLoadKind::Point {
                            ("ui.load.f.p", fu)
                        } else {
                            ("ui.load.f.m", mu)
                        };
                        dialog::field(ui, &t(key), None, |ui| value(ui, &mut f.q, unit));
                        let a = position(&f.a).and_then(|a| a.ok_or(t("ui.load.err.a_required")));
                        let bad = a.is_err() && !f.a.trim().is_empty();
                        dialog::field(
                            ui,
                            &t("ui.load.f.a"),
                            Some(&tra(l, "ui.load.hint.a", &[("l", span)])),
                            |ui| pos_edit(ui, &mut f.a, "", bad),
                        );
                        if let Err(e) = &a {
                            if !f.a.trim().is_empty() {
                                inline_error(ui, e);
                            }
                            problem.get_or_insert(e.clone());
                        }
                        if f.q == 0.0 {
                            problem.get_or_insert(t("ui.form.err.zero_load"));
                        }
                    }
                    MemberLoadKind::Temperature => {
                        for (i, (key, hint)) in [
                            ("ui.load.f.dt", "ui.load.hint.dt"),
                            ("ui.load.f.dt_y", "ui.load.hint.dt_y"),
                            ("ui.load.f.dt_z", "ui.load.hint.dt_z"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            dialog::field(ui, &t(key), Some(&t(hint)), |ui| {
                                value(ui, &mut f.dt[i], tu)
                            });
                        }
                        if f.dt.iter().all(|v| *v == 0.0) {
                            problem.get_or_insert(t("ui.form.err.zero_temperature"));
                        }
                    }
                    MemberLoadKind::Trapezoidal => {
                        let a = position(&f.a);
                        let b = position(&f.b);
                        dialog::field(ui, &t("ui.load.f.q1"), None, |ui| {
                            value(ui, &mut f.q, lu);
                            ui.label("a");
                            pos_edit(ui, &mut f.a, "0", a.is_err());
                        });
                        if let Err(e) = &a {
                            inline_error(ui, e);
                            problem.get_or_insert(e.clone());
                        }
                        let order = match (&a, &b) {
                            (Ok(a), Ok(b)) => {
                                a.unwrap_or(0.0) < b.or(length).unwrap_or(f64::INFINITY) - 1e-4
                            }
                            _ => true,
                        };
                        dialog::field(
                            ui,
                            &t("ui.load.f.q2"),
                            Some(&tra(l, "ui.load.hint.ab", &[("l", span)])),
                            |ui| {
                                value(ui, &mut f.q2, lu);
                                ui.label("b");
                                pos_edit(ui, &mut f.b, span, b.is_err() || !order);
                            },
                        );
                        match &b {
                            Err(e) => {
                                inline_error(ui, e);
                                problem.get_or_insert(e.clone());
                            }
                            Ok(_) if !order => {
                                let e = t("ui.load.err.order");
                                inline_error(ui, &e);
                                problem.get_or_insert(e);
                            }
                            Ok(_) => {}
                        }
                        if f.q == 0.0 && f.q2 == 0.0 {
                            problem.get_or_insert(t("ui.form.err.zero_load"));
                        }
                    }
                }
                let hint = if f.kind == MemberLoadKind::Moment {
                    Some(t("ui.load.hint.axis"))
                } else if f.direction.is_local() {
                    Some(t("ui.load.hint.local"))
                } else {
                    None
                };
                // temperature has no direction: its faces are the section's
                if f.kind != MemberLoadKind::Temperature {
                    dialog::field(ui, &t("ui.load.direction"), hint.as_deref(), |ui| {
                        egui::ComboBox::from_id_salt("ldir")
                            .width(160.0)
                            .selected_text(dir_word(f.direction))
                            .show_ui(ui, |ui| {
                                for d in LoadDirection::ALL {
                                    if d == LoadDirection::Gravity
                                        && f.kind == MemberLoadKind::Moment
                                    {
                                        continue;
                                    }
                                    if d == LoadDirection::LocalX {
                                        ui.separator();
                                    }
                                    ui.selectable_value(&mut f.direction, d, dir_word(d));
                                }
                            });
                    });
                }
                if f.kind.is_distributed() && !f.direction.is_local() {
                    dialog::field(ui, "", Some(&t("ui.load.projected_hint")), |ui| {
                        ui.checkbox(&mut f.projected, t("ui.load.projected"))
                    });
                }
                if f.element.is_none() {
                    problem = Some(t("ui.form.err.no_member"));
                }
            } else {
                dialog::field(
                    ui,
                    &t("ui.load.position"),
                    Some(&t("ui.load.nodal_hint")),
                    |ui| dialog::coords(ui, &mut f.position, 3, len_u, len_k),
                );
                use crate::theme::scene::{AXIS_X, AXIS_Y, AXIS_Z};
                for (key, values, names, unit) in [
                    ("ui.load.force", &mut f.force, ["Fx", "Fy", "Fz"], fu),
                    ("ui.load.moment", &mut f.moment, ["Mx", "My", "Mz"], mu),
                ] {
                    dialog::field(ui, &t(key), None, |ui| {
                        for (i, (axis, col)) in
                            names.into_iter().zip([AXIS_X, AXIS_Y, AXIS_Z]).enumerate()
                        {
                            ui.label(RichText::new(axis).strong().color(col));
                            ui.add_sized(
                                [78.0, 24.0],
                                egui::DragValue::new(&mut values[i])
                                    .speed(0.1)
                                    .suffix(format!(" {unit}")),
                            );
                        }
                    });
                }
                if f.force.iter().chain(&f.moment).all(|v| *v == 0.0) {
                    problem = Some(t("ui.form.err.zero_force"));
                }
            }
            ui.add_space(6.0);
            ui.checkbox(&mut f.keep_open, t("ui.form.keep_open"));
            let ready = match problem {
                Some(p) => Err(p),
                None if !m.load_cases.contains_key(&f.case) => Err(t("ui.form.err.no_case")),
                None => Ok(()),
            };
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
            let cmd = if nbr {
                self.load_form.new_fields.create(&id, nature)
            } else {
                Ok(Command::create_load_case(id.clone(), nature, String::new()))
            };
            match cmd {
                Ok(cmd) => {
                    if self.run(&intent, vec![cmd]) {
                        self.load_form.case = id;
                        self.load_form.new_case.clear();
                        self.load_form.new_fields = Default::default();
                        self.load_form.adding_case = false;
                    }
                }
                Err(k) => self.error(tr(l, k)),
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
                        force: f.force.map(|v| v / fk),
                        moment: f.moment.map(|v| v / mk),
                    };
                    self.run(&intent, vec![cmd])
                } else if let Some(el) = f.element {
                    let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
                    let intent = tra(l, "ui.intent.load", &[("element", &label)]);
                    let pos = |s: &str| {
                        s.trim()
                            .replace(',', ".")
                            .parse::<f64>()
                            .ok()
                            .map(|v| v / len_k)
                    };
                    let temperature = f.kind == MemberLoadKind::Temperature;
                    let (q, a, b, q2) = match f.kind {
                        MemberLoadKind::Uniform => (Some(f.q / lk), None, None, None),
                        MemberLoadKind::Point => (Some(f.q / fk), pos(&f.a), None, None),
                        MemberLoadKind::Moment => (Some(f.q / mk), pos(&f.a), None, None),
                        MemberLoadKind::Trapezoidal => {
                            (Some(f.q / lk), pos(&f.a), pos(&f.b), Some(f.q2 / lk))
                        }
                        MemberLoadKind::Temperature => (None, None, None, None),
                    };
                    // a temperature given in user units, K in the model; zero components left out
                    let dt = |i: usize| (temperature && f.dt[i] != 0.0).then(|| f.dt[i] / temp_k);
                    let cmd = Command::AddMemberLoad {
                        element: el.to_string(),
                        case: f.case.clone(),
                        q,
                        direction: if temperature {
                            LoadDirection::Gravity
                        } else {
                            f.direction
                        },
                        kind: f.kind,
                        a,
                        b,
                        q2,
                        projected: f.projected
                            && f.kind.is_distributed()
                            && !f.direction.is_local(),
                        dt: dt(0),
                        dt_y: dt(1),
                        dt_z: dt(2),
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

    // ------------------------------------------------------------------ panel load

    /// A load on a slab or a wall (RFC 0008): the kind and its fields, positions in the panel's
    /// coordinates ([x, y] on a slab, [s, z] on a wall) checked inline, and the case.
    pub(crate) fn panel_load_window(&mut self, ctx: &egui::Context) {
        if !self.panel_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        use app_api::core_bim::{Element, ElementKind, LoadNature, PanelLoadKind, WallFrame};
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let fmt = self.fmt();
        let (fu, fk) = self.unit(Quantity::Force);
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let (pu, pk) = self.unit(Quantity::Pressure);
        let (gu, gk) = self.unit(Quantity::UnitWeight);
        let (len_u, len_k) = self.unit(Quantity::Length);
        let (tu, temp_k) = self.unit(Quantity::TemperatureDifference);
        let nature_word = |n: LoadNature| t(&format!("ui.nature.{}", n.id()));
        let mut panels: Vec<&Element> = m
            .elements
            .values()
            .filter(|e| app_api::core_bim::panel_outline(e).is_some())
            .collect();
        panels.sort_by_cached_key(|e| e.label());
        let labels: Vec<String> = panels.iter().map(|e| e.label()).collect();
        let selected_panel = self
            .selected
            .filter(|id| panels.iter().any(|e| e.id == *id));
        let element = self
            .panel_form
            .element
            .and_then(|id| m.elements.get(&id))
            .cloned();
        let slab = element
            .as_ref()
            .is_some_and(|e| matches!(e.kind, ElementKind::Slab { .. }));
        let wall = element.as_ref().and_then(WallFrame::of);
        let title = t("ui.pload.title");
        let target = element.as_ref().map_or_else(|| "—".into(), |e| e.label());
        let subtitle = format!("{} {} · {target}", t("ui.form.case"), self.panel_form.case);
        let spec = Spec {
            id: "panel-load-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: false,
        };
        let tol = app_api::core_bim::Tolerance::default();
        // a point (m) on the panel: inside the slab's outline, or the wall's rectangle
        let on = |p: [f64; 2]| {
            element
                .as_ref()
                .is_some_and(|e| app_api::core_bim::on_panel(e, p, &tol))
        };
        let outside = match wall {
            Some(w) => tra(
                l,
                "ui.pload.err.outside_wall",
                &[
                    ("l", &fmt.quantity(Quantity::Length, w.length)),
                    ("z0", &fmt.quantity(Quantity::Length, w.base)),
                    ("z1", &fmt.quantity(Quantity::Length, w.top)),
                ],
            ),
            None => t("ui.pload.err.outside_slab"),
        };
        let f = &mut self.panel_form;
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            let inline_error = |ui: &mut Ui, e: &str| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(e).small().color(tk.error));
                });
            };
            dialog::section(ui, &t("ui.form.sec.case"));
            dialog::field(ui, &t("ui.form.case"), None, |ui| {
                let sel = m
                    .load_cases
                    .get(&f.case)
                    .map(|c| format!("{} — {}", f.case, nature_word(c.nature)))
                    .unwrap_or_else(|| f.case.clone());
                egui::ComboBox::from_id_salt("pcase")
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
            });

            dialog::section(ui, &t("ui.form.sec.application"));
            dialog::field(ui, &t("ui.form.element"), None, |ui| {
                let mut current = element.as_ref().map(|e| e.label()).unwrap_or_default();
                if dialog::search_combo(
                    ui,
                    "pel",
                    160.0,
                    &mut current,
                    &labels,
                    &t("ui.form.search_element"),
                ) {
                    f.element = panels.iter().find(|e| e.label() == current).map(|e| e.id);
                }
                if ui
                    .add_enabled(
                        selected_panel.is_some() && selected_panel != f.element,
                        egui::Button::new(t("ui.form.use_selection")),
                    )
                    .clicked()
                {
                    f.element = selected_panel;
                }
            });
            // a slab takes no hydrostatic load here: its uniform pressure is a pressure
            let kinds: Vec<PanelLoadKind> = PanelLoadKind::ALL
                .into_iter()
                .filter(|k| !(slab && *k == PanelLoadKind::Hydrostatic))
                .collect();
            if !kinds.contains(&f.kind) {
                f.kind = PanelLoadKind::Pressure;
            }
            dialog::field(ui, &t("ui.load.kind"), None, |ui| {
                egui::ComboBox::from_id_salt("pkind")
                    .width(160.0)
                    .selected_text(t(&format!("ui.pload.kind.{}", f.kind.name())))
                    .show_ui(ui, |ui| {
                        for k in &kinds {
                            ui.selectable_value(
                                &mut f.kind,
                                *k,
                                t(&format!("ui.pload.kind.{}", k.name())),
                            );
                        }
                    });
            });
            let mut problem: Option<String> = None;
            let value = |ui: &mut Ui, v: &mut f64, unit: &str| {
                ui.add_sized(
                    [120.0, 24.0],
                    egui::DragValue::new(v)
                        .speed(0.1)
                        .suffix(format!(" {unit}")),
                )
            };
            // a point's two coordinates (m): X, Y on a slab, s, z on a wall
            let names = if slab { ["X", "Y"] } else { ["s", "z"] };
            let point = |ui: &mut Ui, p: &mut [f64; 2]| {
                for (i, n) in names.iter().enumerate() {
                    ui.label(RichText::new(*n).strong());
                    dialog::number(ui, &mut p[i], len_u, len_k, 0.05, 82.0);
                }
            };
            let where_hint = t(if slab {
                "ui.pload.hint.slab"
            } else {
                "ui.pload.hint.wall"
            });
            match f.kind {
                PanelLoadKind::Point => {
                    dialog::field(ui, &t("ui.load.f.p"), None, |ui| value(ui, &mut f.q, fu));
                    dialog::field(ui, &t("ui.pload.f.position"), Some(&where_hint), |ui| {
                        point(ui, &mut f.at)
                    });
                    if !on(f.at) {
                        inline_error(ui, &outside);
                        problem.get_or_insert(outside.clone());
                    }
                    if f.q == 0.0 {
                        problem.get_or_insert(t("ui.form.err.zero_load"));
                    }
                }
                PanelLoadKind::Line => {
                    dialog::field(ui, &t("ui.load.f.q"), None, |ui| value(ui, &mut f.q, lu));
                    for (key, p, hint) in [
                        ("ui.pload.f.start", &mut f.from, Some(&where_hint)),
                        ("ui.pload.f.end", &mut f.to, None),
                    ] {
                        dialog::field(ui, &t(key), hint.map(|h| h.as_str()), |ui| point(ui, p));
                        if !on(*p) {
                            inline_error(ui, &outside);
                            problem.get_or_insert(outside.clone());
                        }
                    }
                    if (f.to[0] - f.from[0]).hypot(f.to[1] - f.from[1]) <= tol.length {
                        let e = t("ui.pload.err.same");
                        inline_error(ui, &e);
                        problem.get_or_insert(e);
                    }
                    if f.q == 0.0 {
                        problem.get_or_insert(t("ui.form.err.zero_load"));
                    }
                }
                PanelLoadKind::Pressure | PanelLoadKind::Hydrostatic => {
                    if f.kind == PanelLoadKind::Pressure {
                        dialog::field(ui, &t("ui.pload.f.p"), None, |ui| value(ui, &mut f.q, pu));
                        if f.q == 0.0 {
                            problem.get_or_insert(t("ui.form.err.zero_load"));
                        }
                    } else {
                        dialog::field(
                            ui,
                            &t("ui.pload.f.p0"),
                            Some(&t("ui.pload.hint.hydrostatic")),
                            |ui| value(ui, &mut f.q, pu),
                        );
                        dialog::field(ui, &t("ui.pload.f.gamma"), None, |ui| {
                            value(ui, &mut f.gamma, gu)
                        });
                        dialog::field(ui, &t("ui.pload.f.z0"), None, |ui| {
                            dialog::number(ui, &mut f.z0, len_u, len_k, 0.05, 120.0)
                        });
                        if f.q == 0.0 && f.gamma == 0.0 {
                            problem.get_or_insert(t("ui.form.err.zero_load"));
                        }
                    }
                    let mut whole = !f.partial;
                    dialog::field(ui, "", None, |ui| {
                        ui.checkbox(&mut whole, t("ui.pload.whole"))
                    });
                    f.partial = !whole;
                    if f.partial {
                        let hint = tra(l, "ui.pload.hint.polygon", &[("u", len_u)]);
                        let parsed = parse_polygon(&f.polygon, len_k);
                        let bad = match &parsed {
                            Err(_) => Some(t("ui.pload.err.polygon")),
                            Ok(pts) if pts.iter().any(|p| !on(*p)) => Some(outside.clone()),
                            Ok(pts) if polygon_area(pts) <= tol.length * tol.length => {
                                Some(t("ui.pload.err.area"))
                            }
                            Ok(_) => None,
                        };
                        let typed = !f.polygon.trim().is_empty();
                        dialog::field(ui, &t("ui.pload.f.polygon"), Some(&hint), |ui| {
                            let mut edit =
                                egui::TextEdit::singleline(&mut f.polygon).hint_text(if slab {
                                    "0,0 2,0 2,1.5 0,1.5"
                                } else {
                                    "0,0 2,0 2,3 0,3"
                                });
                            if bad.is_some() && typed {
                                edit = edit.background_color(tk.error.gamma_multiply(0.15));
                            }
                            ui.add_sized([280.0, 24.0], edit);
                        });
                        if let Some(e) = bad {
                            if typed {
                                inline_error(ui, &e);
                            }
                            problem.get_or_insert(e);
                        }
                    }
                }
                PanelLoadKind::Temperature => {
                    for (i, (key, hint)) in [
                        ("ui.load.f.dt", "ui.pload.hint.dt"),
                        ("ui.pload.f.dt_t", "ui.pload.hint.dt_t"),
                    ]
                    .into_iter()
                    .enumerate()
                    {
                        dialog::field(ui, &t(key), Some(&t(hint)), |ui| {
                            value(ui, &mut f.dt[i], tu)
                        });
                    }
                    if f.dt.iter().all(|v| *v == 0.0) {
                        problem.get_or_insert(t("ui.form.err.zero_temperature"));
                    }
                }
            }
            if f.element.is_none() {
                problem = Some(t("ui.pload.err.panel"));
            }
            ui.add_space(6.0);
            ui.checkbox(&mut f.keep_open, t("ui.form.keep_open"));
            let ready = match problem {
                Some(p) => Err(p),
                None if !m.load_cases.contains_key(&f.case) => Err(t("ui.form.err.no_case")),
                None => Ok(()),
            };
            Footer {
                primary: t("ui.form.load.submit"),
                ready,
                note: None,
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => self.panel_form.open = false,
            Choice::Primary => {
                let f = &self.panel_form;
                let Some(el) = f.element else { return };
                let keep = f.keep_open;
                let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
                let intent = tra(l, "ui.intent.load", &[("element", &label)]);
                let area = if f.partial {
                    parse_polygon(&f.polygon, len_k).unwrap_or_default()
                } else {
                    vec![]
                };
                let nonzero = |v: f64| (v != 0.0).then_some(v / temp_k);
                let (q, points, gamma, z0, dt, dt_t) = match f.kind {
                    PanelLoadKind::Point => (Some(f.q / fk), vec![f.at], None, None, None, None),
                    PanelLoadKind::Line => {
                        (Some(f.q / lk), vec![f.from, f.to], None, None, None, None)
                    }
                    PanelLoadKind::Pressure => (Some(f.q / pk), area, None, None, None, None),
                    PanelLoadKind::Hydrostatic => (
                        Some(f.q / pk),
                        area,
                        Some(f.gamma / gk),
                        Some(f.z0),
                        None,
                        None,
                    ),
                    PanelLoadKind::Temperature => {
                        (None, vec![], None, None, nonzero(f.dt[0]), nonzero(f.dt[1]))
                    }
                };
                let cmd = Command::AddPanelLoad {
                    element: el.to_string(),
                    case: f.case.clone(),
                    kind: f.kind,
                    direction: Default::default(),
                    q,
                    q2: None,
                    points,
                    gamma,
                    z0,
                    dt,
                    dt_t,
                };
                if self.run(&intent, vec![cmd]) {
                    self.panel_form.open = keep;
                }
            }
            Choice::Stay => {}
        }
    }

    // ------------------------------------------------------------------ support displacement

    /// Settlements and rotations of a column base (RFC 0008): the base picked from the columns
    /// or its point typed, the case, translations in mm and rotations in mrad.
    pub(crate) fn imposed_window(&mut self, ctx: &egui::Context) {
        if !self.imposed_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let fmt = self.fmt();
        let (len_u, len_k) = self.unit(Quantity::Length);
        // the analysis's supports: the lower ends of columns and walls at the lowest of them
        let tol = app_api::core_bim::Tolerance::default();
        let mut bases: Vec<(String, Id, app_api::core_bim::Point3)> = m
            .elements
            .values()
            .filter(|e| e.member_kind().is_some_and(|k| k.is_vertical()))
            .filter_map(|e| Some((e.label(), e.id, e.axis()?.lower())))
            .collect();
        let low = bases.iter().map(|b| b.2.z).fold(f64::INFINITY, f64::min);
        bases.retain(|b| b.2.z <= low + tol.length);
        bases.sort_by(|a, b| a.0.cmp(&b.0));
        let labels: Vec<String> = bases.iter().map(|b| b.0.clone()).collect();
        let selected_base = self.selected.filter(|id| bases.iter().any(|b| b.1 == *id));
        let title = t("ui.imposed.title");
        let f = &mut self.imposed_form;
        let at = app_api::core_bim::Point3::new(f.position[0], f.position[1], f.position[2]);
        let on_base = bases.iter().find(|b| b.2.approx_eq(&at, &tol));
        let target = on_base.map_or_else(
            || {
                let c = |v: f64| fmt.quantity(Quantity::Length, v);
                format!("({}; {}; {})", c(at.x), c(at.y), c(at.z))
            },
            |b| tra(l, "load.base", &[("element", &b.0)]),
        );
        let subtitle = format!("{} {} · {target}", t("ui.form.case"), f.case);
        let spec = Spec {
            id: "imposed-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 520.0,
            modal: false,
        };
        let off_base = on_base.is_none();
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            dialog::section(ui, &t("ui.form.sec.case"));
            dialog::field(ui, &t("ui.form.case"), None, |ui| {
                egui::ComboBox::from_id_salt("icase")
                    .width(200.0)
                    .selected_text(f.case.clone())
                    .show_ui(ui, |ui| {
                        for k in m.load_cases.keys() {
                            ui.selectable_value(&mut f.case, k.clone(), k);
                        }
                    });
            });

            dialog::section(ui, &t("ui.form.sec.application"));
            dialog::field(ui, &t("ui.imposed.base"), None, |ui| {
                let mut current = f
                    .base
                    .and_then(|id| bases.iter().find(|b| b.1 == id))
                    .map(|b| b.0.clone())
                    .unwrap_or_default();
                if dialog::search_combo(
                    ui,
                    "ibase",
                    160.0,
                    &mut current,
                    &labels,
                    &t("ui.form.search_element"),
                ) && let Some(b) = bases.iter().find(|b| b.0 == current)
                {
                    f.base = Some(b.1);
                    f.position = [b.2.x, b.2.y, b.2.z];
                }
                if ui
                    .add_enabled(
                        selected_base.is_some() && selected_base != f.base,
                        egui::Button::new(t("ui.form.use_selection")),
                    )
                    .clicked()
                    && let Some(b) = bases.iter().find(|b| Some(b.1) == selected_base)
                {
                    f.base = Some(b.1);
                    f.position = [b.2.x, b.2.y, b.2.z];
                }
            });
            dialog::field(
                ui,
                &t("ui.load.position"),
                Some(&t("ui.imposed.position_hint")),
                |ui| dialog::coords(ui, &mut f.position, 3, len_u, len_k),
            );
            if off_base {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(t("ui.imposed.off_base"))
                            .small()
                            .color(tk.error),
                    );
                });
            }

            dialog::section(ui, &t("ui.imposed.sec.movement"));
            use crate::theme::scene::{AXIS_X, AXIS_Y, AXIS_Z};
            for (key, hint, values, names, unit) in [
                (
                    "ui.imposed.translation",
                    "ui.imposed.translation_hint",
                    &mut f.translation,
                    ["ux", "uy", "uz"],
                    "mm",
                ),
                (
                    "ui.imposed.rotation",
                    "ui.imposed.rotation_hint",
                    &mut f.rotation,
                    ["rx", "ry", "rz"],
                    "mrad",
                ),
            ] {
                dialog::field(ui, &t(key), Some(&t(hint)), |ui| {
                    for (i, (axis, col)) in
                        names.into_iter().zip([AXIS_X, AXIS_Y, AXIS_Z]).enumerate()
                    {
                        ui.label(RichText::new(axis).strong().color(col));
                        dialog::number(ui, &mut values[i], unit, 1e3, 0.1, 82.0);
                    }
                });
            }
            ui.add_space(6.0);
            ui.checkbox(&mut f.keep_open, t("ui.form.keep_open"));
            let ready = if !m.load_cases.contains_key(&f.case) {
                Err(t("ui.form.err.no_case"))
            } else if f.translation.iter().chain(&f.rotation).all(|v| *v == 0.0) {
                Err(t("ui.form.err.zero_displacement"))
            } else {
                Ok(())
            };
            Footer {
                primary: t("ui.imposed.submit"),
                ready,
                note: None,
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        // a typed position away from the picked base lets it go
        let now = app_api::core_bim::Point3::new(f.position[0], f.position[1], f.position[2]);
        if let Some(b) = f.base.and_then(|id| bases.iter().find(|b| b.1 == id))
            && !b.2.approx_eq(&now, &tol)
        {
            f.base = None;
        }
        match choice {
            Choice::Cancel => self.imposed_form.open = false,
            Choice::Primary => {
                let f = &self.imposed_form;
                let keep = f.keep_open;
                let intent = tra(l, "ui.intent.imposed", &[("case", &f.case)]);
                let cmd = Command::AddImposedDisplacement {
                    position: f.position,
                    case: f.case.clone(),
                    translation: f.translation,
                    rotation: f.rotation,
                };
                if self.run(&intent, vec![cmd]) {
                    self.imposed_form.open = keep;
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
            let tk = crate::theme::of(ui);
            // an office template brings the region with its other settings
            if let Some(tpl) = f.template.clone() {
                dialog::section(ui, &t("ui.new.template"));
                let name = tpl
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                ui.label(RichText::new(name).strong().color(tk.text))
                    .on_hover_text(tpl.display().to_string());
                ui.add(
                    egui::Label::new(
                        RichText::new(t("ui.new.template_hint"))
                            .small()
                            .color(tk.text_weak),
                    )
                    .wrap(),
                );
                if ui.link(t("ui.new.template_drop")).clicked() {
                    f.template = None;
                }
                ui.add_space(8.0);
                return Footer {
                    primary: t("ui.new.submit"),
                    ready: if f.name.trim().is_empty() {
                        Err(t("ui.form.err.name_empty"))
                    } else {
                        Ok(())
                    },
                    note: None,
                    cancel: Some(t("ui.cancel")),
                    danger: false,
                };
            }
            dialog::section(ui, &t("ui.new.region"));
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
                                    ui.label(RichText::new(codes).small().color(if on {
                                        tk.accent
                                    } else {
                                        tk.text_weak
                                    }));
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
            Choice::Cancel => {
                self.new_form.open = false;
                self.new_form.template = None;
            }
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
                        .font(egui::TextStyle::Monospace)
                        .margin(egui::Margin::symmetric(8, 6))
                        .desired_width(f32::INFINITY);
                    if p.is_err() {
                        edit = edit.background_color(tk.error.gamma_multiply(0.15));
                    }
                    ui.add(edit);
                });
                if let Err(e) = &p {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(e).small().color(tk.error));
                    });
                }
                parsed.push(p);
            }
            ui.horizontal(|ui| {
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

/// A polygon typed as "x,y x,y …" in user length units (`k` from SI), in m; at least three
/// corners.
fn parse_polygon(text: &str, k: f64) -> Result<Vec<[f64; 2]>, ()> {
    let pts: Vec<[f64; 2]> = text
        .split_whitespace()
        .map(|t| {
            let v: Vec<f64> = t
                .split([',', ';'])
                .map(|x| x.trim().parse::<f64>())
                .collect::<Result<_, _>>()
                .map_err(|_| ())?;
            match v[..] {
                [a, b] if a.is_finite() && b.is_finite() => Ok([a / k, b / k]),
                _ => Err(()),
            }
        })
        .collect::<Result<_, _>>()?;
    if pts.len() < 3 {
        return Err(());
    }
    Ok(pts)
}

/// The area of a polygon (shoelace).
fn polygon_area(p: &[[f64; 2]]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| p[i][0] * p[(i + 1) % n][1] - p[(i + 1) % n][0] * p[i][1])
        .sum::<f64>()
        .abs()
        / 2.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::core_bim::{LoadDirection, MemberLoadKind, Origin};

    /// The texts of a few frames of the load dialog, drawn without a window.
    fn texts(app: &mut StructureApp, ctx: &egui::Context) -> Vec<String> {
        fn collect(s: &egui::Shape, out: &mut Vec<String>) {
            match s {
                egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, out)),
                _ => {}
            }
        }
        let mut out = vec![];
        // the dialog settles its width over a couple of frames
        for _ in 0..3 {
            let mut full = ctx.run_ui(egui::RawInput::default(), |ui| {
                app.load_window(ui.ctx());
                app.panel_load_window(ui.ctx());
                app.imposed_window(ui.ctx());
            });
            out.clear();
            for c in &full.shapes {
                collect(&c.shape, &mut out);
            }
            // no renderer takes the font atlas here
            full.textures_delta.clear();
        }
        out
    }

    /// The member load dialog of RFC 0008 shows the fields of each kind, the projected option
    /// only for distributed loads in global directions, positions checked inline, and the
    /// moments of a nodal load.
    #[test]
    fn load_dialog_shows_the_fields_of_each_kind() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = StructureApp::new(
            &cc,
            Args {
                file: None,
                lang: Some(Locale::EnUs),
            },
        );
        let mut s = Session::new("t", "en-US");
        let beam: Command = serde_json::from_value(serde_json::json!({
            "op": "create_member", "kind": "beam", "start": [0, 0, 3], "end": [6, 0, 3],
            "material": "A572-50", "section": {"type": "catalog", "designation": "W250x25.3"},
            "name": "B1"}))
        .unwrap();
        s.execute(&[beam], &ExecContext::local_human(Origin::Gui, "beam"))
            .unwrap();
        app.session = Some(s);
        app.open_load_form();
        let has = |t: &[String], x: &str| t.iter().any(|s| s.contains(x));

        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Intensity q") && has(&t, "Projected"), "{t:?}");
        assert!(has(&t, "Uniform") && has(&t, "Gravity"), "{t:?}");

        app.load_form.kind = MemberLoadKind::Point;
        app.load_form.q = 20.0;
        app.load_form.a = "7".into();
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Force P") && has(&t, "Position a"), "{t:?}");
        assert!(!has(&t, "Projected"), "{t:?}");
        assert!(has(&t, "Must be between 0 and 6.000 m."), "{t:?}");

        app.load_form.kind = MemberLoadKind::Moment;
        app.load_form.a = "2,5".into();
        let t = texts(&mut app, &ctx);
        assert_eq!(app.load_form.direction, LoadDirection::LocalZ);
        assert!(has(&t, "Moment M") && has(&t, "Local z"), "{t:?}");
        assert!(!has(&t, "Must be between"), "{t:?}");

        app.load_form.kind = MemberLoadKind::Trapezoidal;
        app.load_form.direction = LoadDirection::Gravity;
        app.load_form.a = "4".into();
        app.load_form.b = "2".into();
        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "q1 at a") && has(&t, "q2 at b") && has(&t, "Projected"),
            "{t:?}"
        );
        assert!(has(&t, "b must be greater than a."), "{t:?}");

        // temperature: three differences, no direction and no projected option
        app.load_form.kind = MemberLoadKind::Temperature;
        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "ΔT uniform") && has(&t, "ΔT through depth") && has(&t, "ΔT through width"),
            "{t:?}"
        );
        assert!(!has(&t, "Direction") && !has(&t, "Projected"), "{t:?}");
        assert!(has(&t, "Type at least one temperature change"), "{t:?}");

        app.load_form.nodal = true;
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Mx") && has(&t, "Mz") && has(&t, "Fx"), "{t:?}");
    }

    /// The panel load dialog (RFC 0008) opens on the selected slab or wall from the load
    /// action, shows the fields of each kind (no hydrostatic load on a slab), checks positions
    /// against the panel inline and adds the load.
    #[test]
    fn panel_load_dialog_shows_the_fields_of_each_kind() {
        use app_api::core_bim::PanelLoadKind;
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = StructureApp::new(
            &cc,
            Args {
                file: None,
                lang: Some(Locale::EnUs),
            },
        );
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            {"op": "create_slab", "level": "L1", "name": "L1A", "thickness": 0.12,
             "outline": [[0, 0], [6, 0], [6, 5], [0, 5]], "material": "C30"},
            {"op": "create_wall", "start": [10, 0], "end": [14, 0], "base": 0, "top": 3,
             "thickness": 0.2, "material": "C30", "name": "PAR1"}
        ]))
        .unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Gui, "panels"))
            .unwrap();
        app.selected = s.model().resolve("L1A").ok();
        app.session = Some(s);
        app.open_load_form();
        assert!(app.panel_form.open && !app.load_form.open);
        assert_eq!(app.panel_form.at, [3.0, 2.5], "the slab's centre");
        let has = |t: &[String], x: &str| t.iter().any(|s| s.contains(x));

        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "Panel load") && has(&t, "Pressure on area"),
            "{t:?}"
        );
        assert!(has(&t, "Whole panel") && !has(&t, "Polygon"), "{t:?}");
        app.panel_form.partial = true;
        app.panel_form.polygon = "0,0 2,0 9,1".into();
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Polygon") && has(&t, "Outside the slab"), "{t:?}");

        app.panel_form.kind = PanelLoadKind::Point;
        app.panel_form.at = [7.0, 1.0];
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Force P") && has(&t, "Outside the slab"), "{t:?}");

        // a slab takes no hydrostatic load: the dialog falls back to a pressure
        app.panel_form.kind = PanelLoadKind::Hydrostatic;
        texts(&mut app, &ctx);
        assert_eq!(app.panel_form.kind, PanelLoadKind::Pressure);

        app.panel_form.kind = PanelLoadKind::Temperature;
        let t = texts(&mut app, &ctx);
        assert!(
            has(&t, "ΔT uniform") && has(&t, "ΔT through thickness"),
            "{t:?}"
        );

        // on the wall: along and elevation, the surface at its top, a hydrostatic load
        let wall = app.session.as_ref().unwrap().model().resolve("PAR1").ok();
        app.selected = wall;
        app.open_load_form();
        assert_eq!(app.panel_form.z0, 3.0);
        app.panel_form.kind = PanelLoadKind::Line;
        app.panel_form.from = [1.0, 0.5];
        app.panel_form.to = [1.0, 3.5];
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Outside the wall"), "{t:?}");
        app.panel_form.kind = PanelLoadKind::Hydrostatic;
        app.panel_form.case = "Q".into();
        app.panel_form.gamma = 10.0;
        app.panel_form.partial = false;
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Unit weight") && has(&t, "kN/m³"), "{t:?}");
        // the primary action adds it
        let f = &app.panel_form;
        assert!(f.element == wall && f.q == 0.0);
        let cmd = Command::AddPanelLoad {
            element: wall.unwrap().to_string(),
            case: "Q".into(),
            kind: PanelLoadKind::Hydrostatic,
            direction: Default::default(),
            q: Some(0.0),
            q2: None,
            points: vec![],
            gamma: Some(f.gamma * 1e3),
            z0: Some(f.z0),
            dt: None,
            dt_t: None,
        };
        assert!(app.run("water", vec![cmd]));
        assert_eq!(app.session.as_ref().unwrap().model().panel_loads.len(), 1);
        assert_eq!(
            parse_polygon("0,0 2;0  2,1.5", 1.0),
            Ok(vec![[0.0, 0.0], [2.0, 0.0], [2.0, 1.5]])
        );
        assert!(
            parse_polygon("0,0 2,0", 1.0).is_err() && parse_polygon("0,0 a,1 2,2", 1.0).is_err()
        );
    }

    /// The support displacement dialog (RFC 0008) opens on the selected column's base and
    /// takes translations in mm and rotations in mrad.
    #[test]
    fn support_displacement_dialog_picks_the_column_base() {
        let ctx = egui::Context::default();
        let cc = eframe::CreationContext::_new_kittest(ctx.clone());
        let mut app = StructureApp::new(
            &cc,
            Args {
                file: None,
                lang: Some(Locale::EnUs),
            },
        );
        let mut s = Session::new("t", "en-US");
        let col: Command = serde_json::from_value(serde_json::json!({
            "op": "create_member", "kind": "column", "start": [6, 0, 0], "end": [6, 0, 3],
            "material": "A572-50", "section": {"type": "catalog", "designation": "W200x46.1"},
            "name": "P3"}))
        .unwrap();
        s.execute(&[col], &ExecContext::local_human(Origin::Gui, "column"))
            .unwrap();
        app.selected = s.model().resolve("P3").ok();
        app.session = Some(s);
        app.open_imposed_form();
        assert_eq!(app.imposed_form.position, [6.0, 0.0, 0.0]);
        let has = |t: &[String], x: &str| t.iter().any(|s| s.contains(x));
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "P3 base") && has(&t, "Column base"), "{t:?}");
        assert!(has(&t, "Translation") && has(&t, "mrad"), "{t:?}");
        assert!(has(&t, "Type at least one translation"), "{t:?}");
        // typed away from the base: warned, and the pick lets go
        app.imposed_form.position = [3.0, 0.0, 0.0];
        let t = texts(&mut app, &ctx);
        assert!(has(&t, "Not at a column base"), "{t:?}");
        assert_eq!(app.imposed_form.base, None);
    }
}
