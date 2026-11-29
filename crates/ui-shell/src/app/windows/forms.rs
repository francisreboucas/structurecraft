use super::*;

impl StructureApp {
    pub(crate) fn member_window(&mut self, ctx: &egui::Context) {
        let ws = self.ws();
        let marks = self.ws().marks;
        if !self.member_form.open {
            return;
        }
        let Some(s) = &self.session else { return };
        let m = s.model().clone();
        let mut open = true;
        let mut submit = false;
        let (lu, lk) = self.unit(Quantity::Length);
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let title = tr(self.locale, "ui.form.member.title");
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let f = &mut self.member_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("mform")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(t("ui.form.kind"));
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut f.kind, MemberKind::Beam, t("ui.kind.beam"));
                            ui.radio_value(&mut f.kind, MemberKind::Column, t("ui.kind.column"));
                            ui.radio_value(&mut f.kind, MemberKind::Brace, t("ui.kind.brace"));
                        });
                        ui.end_row();
                        ui.label(t("ui.props.material"));
                        ui.horizontal(|ui| {
                            ui.radio_value(
                                &mut f.family,
                                MaterialFamily::Steel,
                                t("ui.form.steel"),
                            );
                            ui.radio_value(
                                &mut f.family,
                                MaterialFamily::Concrete,
                                t("ui.form.concrete"),
                            );
                            match f.family {
                                MaterialFamily::Steel => {
                                    egui::ComboBox::from_id_salt("grade")
                                        .selected_text(&f.steel_grade)
                                        .show_ui(ui, |ui| {
                                            for g in ws.steel_grades.iter().copied() {
                                                ui.selectable_value(
                                                    &mut f.steel_grade,
                                                    g.to_string(),
                                                    g,
                                                );
                                            }
                                        });
                                }
                                MaterialFamily::Concrete => {
                                    egui::ComboBox::from_id_salt("class")
                                        .selected_text(&f.concrete_class)
                                        .show_ui(ui, |ui| {
                                            for c in ws.concrete_classes {
                                                ui.selectable_value(
                                                    &mut f.concrete_class,
                                                    c.to_string(),
                                                    *c,
                                                );
                                            }
                                        });
                                }
                            }
                        });
                        ui.end_row();
                        ui.label(t("ui.props.section"));
                        match f.family {
                            MaterialFamily::Steel => {
                                egui::ComboBox::from_id_salt("profile")
                                    .selected_text(&f.profile)
                                    .show_ui(ui, |ui| {
                                        for d in ws.profiles() {
                                            ui.selectable_value(&mut f.profile, d.to_string(), d);
                                        }
                                    });
                            }
                            MaterialFamily::Concrete => {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut f.b_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                    ui.label("×");
                                    ui.add(
                                        egui::DragValue::new(&mut f.h_cm)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                });
                            }
                        }
                        ui.end_row();
                        ui.label(t("ui.props.rotation"));
                        ui.horizontal(|ui| {
                            ui.add(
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
                            ui.checkbox(&mut f.pinned, t("ui.form.pinned"));
                        });
                        ui.end_row();
                        let coord = |ui: &mut Ui, p: &mut [f64; 3], with_z: bool| {
                            ui.horizontal(|ui| {
                                let n = if with_z { 3 } else { 2 };
                                for (i, axis) in ["x", "y", "z"].iter().enumerate().take(n) {
                                    let mut v = p[i] * lk;
                                    ui.label(*axis);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut v)
                                                .speed(0.05)
                                                .suffix(format!(" {lu}")),
                                        )
                                        .changed()
                                    {
                                        p[i] = v / lk;
                                    }
                                }
                            });
                        };
                        if f.kind == MemberKind::Column && !levels.is_empty() {
                            ui.label(t("ui.form.position"));
                            coord(ui, &mut f.start, false);
                            ui.end_row();
                            let pick = |ui: &mut Ui, id: &str, v: &mut Option<Id>| {
                                let sel = v
                                    .and_then(|i| levels.iter().find(|l| l.id == i))
                                    .map(|l| l.name.clone())
                                    .unwrap_or_default();
                                egui::ComboBox::from_id_salt(id).selected_text(sel).show_ui(
                                    ui,
                                    |ui| {
                                        for l in &levels {
                                            ui.selectable_value(v, Some(l.id), &l.name);
                                        }
                                    },
                                );
                            };
                            ui.label(t("ui.form.base"));
                            pick(ui, "base", &mut f.base_level);
                            ui.end_row();
                            ui.label(t("ui.form.top"));
                            pick(ui, "top", &mut f.top_level);
                            ui.end_row();
                        } else {
                            ui.label(t("ui.props.start"));
                            coord(ui, &mut f.start, true);
                            ui.end_row();
                            ui.label(t("ui.props.end"));
                            coord(ui, &mut f.end, true);
                            ui.end_row();
                            ui.label(t("ui.props.level"));
                            let sel = f
                                .level
                                .and_then(|i| levels.iter().find(|l| l.id == i))
                                .map(|l| l.name.clone())
                                .unwrap_or_else(|| "—".into());
                            egui::ComboBox::from_id_salt("lvl")
                                .selected_text(sel)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut f.level, None, "—");
                                    for l in &levels {
                                        ui.selectable_value(&mut f.level, Some(l.id), &l.name);
                                    }
                                });
                            ui.end_row();
                        }
                        ui.label(t("ui.props.mark"));
                        ui.text_edit_singleline(&mut f.name);
                        ui.end_row();
                    });
                ui.separator();
                ui.horizontal(|ui| {
                    if ui
                        .button(RichText::new(t("ui.form.member.submit")).strong())
                        .clicked()
                    {
                        submit = true;
                    }
                    ui.weak(t("ui.form.member.hint"));
                });
            });
        self.member_form.open = open;
        if !submit {
            return;
        }
        let f = &self.member_form;
        let lvl = |id: Option<Id>| id.and_then(|i| m.levels.get(&i));
        let (start, end, level) = if f.kind == MemberKind::Column && !levels.is_empty() {
            let (Some(b), Some(tp)) = (lvl(f.base_level), lvl(f.top_level)) else {
                return;
            };
            if tp.elevation <= b.elevation {
                return self.error(tr(self.locale, "ui.err.column_levels"));
            }
            (
                [f.start[0], f.start[1], b.elevation],
                [f.start[0], f.start[1], tp.elevation],
                Some(b.name.clone()),
            )
        } else {
            (f.start, f.end, lvl(f.level).map(|l| l.name.clone()))
        };
        let (material, section) = match f.family {
            MaterialFamily::Steel => (
                f.steel_grade.clone(),
                SectionRef::Catalog {
                    designation: f.profile.clone(),
                },
            ),
            MaterialFamily::Concrete => (
                f.concrete_class.clone(),
                SectionRef::Rectangular {
                    b: f.b_cm / 100.0,
                    h: f.h_cm / 100.0,
                },
            ),
        };
        let name = Some(f.name.trim().to_string()).filter(|n| !n.is_empty());
        let label = name
            .clone()
            .unwrap_or_else(|| tr(self.locale, "ui.kind.member"));
        let intent = tra(self.locale, "ui.intent.member", &[("element", &label)]);
        let kind = f.kind;
        let (rotation, pinned) = (f.rotation, f.pinned);
        let cmd = Command::CreateMember {
            kind,
            start,
            end,
            material,
            section,
            name,
            level,
            rotation,
            releases: pinned.then_some(app_api::core_bim::Releases::PINNED),
        };
        if self.run(&intent, vec![cmd]) {
            let model = self.session.as_ref().map(|s| s.model().clone());
            if let Some(m) = model {
                self.member_form.name = next_mark(&m, kind, marks);
                // select the newly created one
                let id = m
                    .elements
                    .values()
                    .find(|e| Some(e.label()) == Some(label.clone()))
                    .map(|e| e.id);
                self.select(id, false);
            }
        }
    }

    pub(crate) fn level_window(&mut self, ctx: &egui::Context) {
        if !self.level_form.open {
            return;
        }
        let (lu, lk) = self.unit(Quantity::Length);
        let mut open = true;
        let mut submit = false;
        let title = tr(self.locale, "ui.form.level.title");
        let (ln, le, lb) = (
            tr(self.locale, "ui.props.name"),
            tr(self.locale, "ui.form.elevation"),
            tr(self.locale, "ui.form.level.submit"),
        );
        let f = &mut self.level_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                egui::Grid::new("lform").num_columns(2).show(ui, |ui| {
                    ui.label(ln);
                    ui.text_edit_singleline(&mut f.name);
                    ui.end_row();
                    ui.label(le);
                    let mut v = f.elevation * lk;
                    if ui
                        .add(
                            egui::DragValue::new(&mut v)
                                .speed(0.05)
                                .suffix(format!(" {lu}")),
                        )
                        .changed()
                    {
                        f.elevation = v / lk;
                    }
                    ui.end_row();
                });
                if ui.button(RichText::new(lb).strong()).clicked() {
                    submit = true;
                }
            });
        self.level_form.open = open;
        if submit && !self.level_form.name.trim().is_empty() {
            let name = self.level_form.name.trim().to_string();
            let intent = tra(self.locale, "ui.intent.level", &[("name", &name)]);
            if self.run(
                &intent,
                vec![Command::CreateLevel {
                    name,
                    elevation: self.level_form.elevation,
                }],
            ) {
                self.level_form.open = false;
            }
        }
    }

    pub(crate) fn load_window(&mut self, ctx: &egui::Context) {
        if !self.load_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        use app_api::core_bim::{LoadDirection, LoadNature};
        let l = self.locale;
        let (lu, lk) = self.unit(Quantity::LinearLoad);
        let (fu, fk) = self.unit(Quantity::Force);
        let (len_u, len_k) = self.unit(Quantity::Length);
        let mut open = true;
        let mut submit = false;
        let mut create_case = false;
        let f = &mut self.load_form;
        let mut members: Vec<_> = m
            .elements
            .values()
            .filter(|e| e.member_kind().is_some())
            .collect();
        members.sort_by_key(|e| e.label());
        egui::Window::new(tr(l, "ui.form.load.title"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut f.nodal, false, tr(l, "ui.load.member"));
                    ui.selectable_value(&mut f.nodal, true, tr(l, "ui.load.nodal"));
                });
                ui.separator();
                egui::Grid::new("ldform")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(tr(l, "ui.form.case"));
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt("lc")
                                .selected_text(&f.case)
                                .show_ui(ui, |ui| {
                                    for (k, c) in &m.load_cases {
                                        let nature = match c.nature {
                                            LoadNature::Permanent => tr(l, "ui.nature.permanent"),
                                            LoadNature::Variable => tr(l, "ui.nature.variable"),
                                            LoadNature::Wind => tr(l, "ui.nature.wind"),
                                            LoadNature::Accidental => tr(l, "ui.nature.accidental"),
                                        };
                                        ui.selectable_value(
                                            &mut f.case,
                                            k.clone(),
                                            format!("{k} — {nature}"),
                                        );
                                    }
                                });
                        });
                        ui.end_row();
                        ui.label(tr(l, "ui.load.new_case"));
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut f.new_case)
                                    .desired_width(50.0)
                                    .hint_text("W1"),
                            );
                            let nature = f.new_nature.unwrap_or(LoadNature::Wind);
                            egui::ComboBox::from_id_salt("nature")
                                .selected_text(match nature {
                                    LoadNature::Permanent => tr(l, "ui.nature.permanent"),
                                    LoadNature::Variable => tr(l, "ui.nature.variable"),
                                    LoadNature::Wind => tr(l, "ui.nature.wind"),
                                    LoadNature::Accidental => tr(l, "ui.nature.accidental"),
                                })
                                .show_ui(ui, |ui| {
                                    for (n, k) in [
                                        (LoadNature::Permanent, "ui.nature.permanent"),
                                        (LoadNature::Variable, "ui.nature.variable"),
                                        (LoadNature::Wind, "ui.nature.wind"),
                                    ] {
                                        if ui.selectable_label(nature == n, tr(l, k)).clicked() {
                                            f.new_nature = Some(n);
                                        }
                                    }
                                });
                            if ui
                                .add_enabled(
                                    !f.new_case.trim().is_empty(),
                                    egui::Button::new(tr(l, "ui.add")),
                                )
                                .clicked()
                            {
                                create_case = true;
                            }
                        });
                        ui.end_row();
                        if !f.nodal {
                            ui.label(tr(l, "ui.form.element"));
                            let sel = f
                                .element
                                .and_then(|i| m.elements.get(&i))
                                .map(|e| e.label())
                                .unwrap_or_default();
                            egui::ComboBox::from_id_salt("lel")
                                .selected_text(sel)
                                .show_ui(ui, |ui| {
                                    for e in &members {
                                        ui.selectable_value(&mut f.element, Some(e.id), e.label());
                                    }
                                });
                            ui.end_row();
                            ui.label(tr(l, "ui.load.direction"));
                            ui.horizontal(|ui| {
                                ui.radio_value(
                                    &mut f.direction,
                                    LoadDirection::Gravity,
                                    tr(l, "ui.load.gravity"),
                                );
                                ui.radio_value(&mut f.direction, LoadDirection::X, "X");
                                ui.radio_value(&mut f.direction, LoadDirection::Y, "Y");
                            });
                            ui.end_row();
                            ui.label(tr(l, "ui.form.load.q"));
                            ui.add(
                                egui::DragValue::new(&mut f.q)
                                    .speed(0.1)
                                    .suffix(format!(" {lu}")),
                            );
                            ui.end_row();
                        } else {
                            ui.label(tr(l, "ui.load.position"));
                            ui.horizontal(|ui| {
                                for (i, axis) in ["x", "y", "z"].iter().enumerate() {
                                    let mut v = f.position[i] * len_k;
                                    ui.label(*axis);
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut v)
                                                .speed(0.05)
                                                .suffix(format!(" {len_u}")),
                                        )
                                        .changed()
                                    {
                                        f.position[i] = v / len_k;
                                    }
                                }
                            });
                            ui.end_row();
                            ui.label(tr(l, "ui.load.force"));
                            ui.horizontal(|ui| {
                                for (i, axis) in ["Fx", "Fy", "Fz"].iter().enumerate() {
                                    ui.label(*axis);
                                    ui.add(
                                        egui::DragValue::new(&mut f.force[i])
                                            .speed(0.1)
                                            .suffix(format!(" {fu}")),
                                    );
                                }
                            });
                            ui.end_row();
                        }
                    });
                ui.weak(tr(
                    l,
                    if f.nodal {
                        "ui.load.nodal_hint"
                    } else {
                        "ui.form.load.hint"
                    },
                ));
                if ui
                    .button(RichText::new(tr(l, "ui.form.load.submit")).strong())
                    .clicked()
                {
                    submit = true;
                }
            });
        self.load_form.open = open;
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
            }
        }
        if !submit {
            return;
        }
        let f = &self.load_form;
        if f.nodal {
            if f.force.iter().all(|v| *v == 0.0) {
                return;
            }
            let intent = tra(l, "ui.intent.nodal_load", &[("case", &f.case)]);
            let cmd = Command::AddNodalLoad {
                position: f.position,
                case: f.case.clone(),
                force: [f.force[0] / fk, f.force[1] / fk, f.force[2] / fk],
                moment: [0.0; 3],
            };
            self.run(&intent, vec![cmd]);
        } else if let Some(el) = f.element
            && f.q != 0.0
        {
            let label = m.elements.get(&el).map(|e| e.label()).unwrap_or_default();
            let intent = tra(l, "ui.intent.load", &[("element", &label)]);
            let cmd = Command::AddMemberLoad {
                element: el.to_string(),
                case: f.case.clone(),
                q: f.q / lk,
                direction: f.direction,
            };
            self.run(&intent, vec![cmd]);
        }
    }

    pub(crate) fn new_window(&mut self, ctx: &egui::Context) {
        if !self.new_form.open {
            return;
        }
        if self.new_form.name.is_empty() {
            self.new_form.name = tr(self.locale, "ui.new.default_name");
        }
        let mut open = true;
        let mut submit = false;
        let (title, ln, lb) = (
            tr(self.locale, "ui.new.title"),
            tr(self.locale, "ui.props.name"),
            tr(self.locale, "ui.new.submit"),
        );
        let locale = self.locale;
        let lw = tr(locale, "ui.ws.title");
        let mut ws_choice = self.new_workspace.clone();
        let f = &mut self.new_form;
        egui::Window::new(title)
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(ln);
                    ui.text_edit_singleline(&mut f.name);
                });
                ui.horizontal(|ui| {
                    ui.label(&lw);
                    let current = app_api::workspace::workspace(&ws_choice);
                    egui::ComboBox::from_id_salt("new-ws")
                        .selected_text(tr(locale, current.name_key))
                        .show_ui(ui, |ui| {
                            for w in app_api::workspace::WORKSPACES {
                                ui.selectable_value(
                                    &mut ws_choice,
                                    w.id.to_string(),
                                    tr(locale, w.name_key),
                                );
                            }
                        });
                });
                ui.weak(tr(
                    locale,
                    app_api::workspace::workspace(&ws_choice).description_key,
                ));
                if ui.button(RichText::new(lb).strong()).clicked() {
                    submit = true;
                }
            });
        self.new_workspace = ws_choice;
        self.new_form.open = open && !submit;
        if submit {
            let name = self.new_form.name.trim().to_string();
            self.action_new(&name);
        }
    }

    pub(crate) fn grid_window(&mut self, ctx: &egui::Context) {
        if !self.grid_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let mut open = true;
        let mut create = None;
        let mut delete = None;
        let f = &mut self.grid_form;
        egui::Window::new(tr(l, "ui.grid.title"))
            .open(&mut open)
            .resizable(false)
            .collapsible(false)
            .show(ctx, |ui| {
                ui.label(tr(l, "ui.grid.help"));
                egui::Grid::new("gridform")
                    .num_columns(3)
                    .spacing([8.0, 6.0])
                    .show(ui, |ui| {
                        for (key, text, dir) in [
                            ("ui.grid.x", &mut f.x, GridDirection::X),
                            ("ui.grid.y", &mut f.y, GridDirection::Y),
                        ] {
                            ui.label(tr(l, key));
                            ui.add(egui::TextEdit::singleline(text).desired_width(180.0));
                            match app_api::parse_spacing(text) {
                                Ok(v) if !v.is_empty() => {
                                    let first = app_api::grid_name(dir, 0);
                                    let last = app_api::grid_name(dir, v.len() - 1);
                                    ui.weak(format!(
                                        "{first}…{last}: {} → {:.2} m",
                                        v.len(),
                                        v.last().copied().unwrap_or(0.0)
                                    ));
                                }
                                Ok(_) => {
                                    ui.weak("—");
                                }
                                Err(e) => {
                                    ui.colored_label(crate::theme::of(ui).error, e);
                                }
                            }
                            ui.end_row();
                        }
                    });
                if ui
                    .button(RichText::new(tr(l, "ui.grid.create")).strong())
                    .clicked()
                {
                    create = Some(app_api::grid_commands(&f.x, &f.y));
                }
                if !m.grids.is_empty() {
                    ui.separator();
                    ui.label(RichText::new(tr(l, "ui.grid.existing")).strong());
                    for d in [GridDirection::X, GridDirection::Y] {
                        ui.horizontal_wrapped(|ui| {
                            for g in m.grid_lines(d) {
                                let r = ui
                                    .button(format!("{}  {:.2}", g.name, g.offset))
                                    .on_hover_text(tr(l, "ui.grid.delete_hint"));
                                if r.clicked() {
                                    delete = Some(g.name.clone());
                                }
                            }
                        });
                    }
                }
            });
        self.grid_form.open = open;
        match create {
            Some(Ok(cmds)) if !cmds.is_empty() => {
                if self.run(&tr(l, "ui.intent.grid"), cmds) {
                    self.grid_form.open = false;
                }
            }
            Some(Err(e)) => self.error(e),
            _ => {}
        }
        if let Some(name) = delete {
            let intent = tra(l, "ui.intent.delete_grid", &[("name", &name)]);
            self.run(&intent, vec![Command::DeleteGridLine { grid: name }]);
        }
    }
}
