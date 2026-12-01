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
