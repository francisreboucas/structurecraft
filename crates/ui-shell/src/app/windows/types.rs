//! Type Properties dialog, after ConstructCraft's: the category, a type selector with
//! *Duplicate* and *Rename*, and the type's parameters (material, section) in sections. Every
//! edit goes to all the members of the type at once (`set_member_type`); *Cancel* undoes the
//! dialog's changes, *OK* keeps them.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

/// State of the open dialog.
#[derive(Debug, Default)]
pub(crate) struct TypeForm {
    /// The type shown (`None`: closed).
    pub ty: Option<Id>,
    /// Name being typed while renaming, and whether the field still has to take the focus.
    pub rename: Option<String>,
    pub rename_focus: bool,
    /// Transactions applied since the dialog opened (Cancel undoes them).
    pub applied: usize,
}

impl StructureApp {
    /// Open the dialog on the selected member's type, else on the first type.
    pub(crate) fn open_type_properties(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let ty = self
            .selected
            .and_then(|id| m.elements.get(&id))
            .and_then(|e| e.member_type)
            .or_else(|| m.member_types.keys().next().copied());
        self.type_form = TypeForm {
            ty,
            ..Default::default()
        };
        if ty.is_none() {
            self.info(tr(self.locale, "ui.types.none_yet"));
        }
    }

    pub(crate) fn type_window(&mut self, ctx: &egui::Context) {
        let Some(tid) = self.type_form.ty else { return };
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            self.type_form.ty = None;
            return;
        };
        let Some(ty) = m.member_types.get(&tid).cloned() else {
            self.type_form.ty = None;
            return;
        };
        let ws = self.ws();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let kind_key = match ty.kind {
            MemberKind::Beam => "ui.kind.beam",
            MemberKind::Column => "ui.kind.column",
            MemberKind::Brace => "ui.kind.brace",
            MemberKind::Wall => "ui.kind.wall",
        };
        let icon = match ty.kind {
            MemberKind::Beam => Icon::Beam,
            MemberKind::Column => Icon::Column,
            MemberKind::Brace => Icon::Brace,
            MemberKind::Wall => Icon::Wall,
        };
        let mut siblings: Vec<(Id, String)> = m
            .member_types
            .values()
            .filter(|x| x.kind == ty.kind)
            .map(|x| (x.id, x.name.clone()))
            .collect();
        siblings.sort_by(|a, b| a.1.cmp(&b.1));
        let users: Vec<Id> = m.instances_of(tid).map(|e| e.id).collect();
        let selected_same_kind: Vec<String> = self
            .multi
            .iter()
            .filter_map(|id| m.elements.get(id))
            .filter(|e| e.member_kind() == Some(ty.kind))
            .map(|e| e.id.to_string())
            .collect();
        let profiles: Vec<String> = ws.profiles().iter().map(|p| p.to_string()).collect();
        let fmt = self.fmt();

        let mut cmds: Vec<(String, Command)> = Vec::new();
        let mut switch_to: Option<Id> = None;
        let mut duplicate = false;
        let mut select_users = false;
        let mut delete = false;
        let title = t("ui.types.title");
        let subtitle = format!("{} · {}", tr(l, kind_key), ty.name);
        let spec = Spec {
            id: "type-dialog",
            icon,
            title: &title,
            subtitle: &subtitle,
            width: 580.0,
            modal: true,
        };
        let applied = self.type_form.applied;
        let form = &mut self.type_form;
        let set = |name: Option<String>, material: Option<String>, section: Option<SectionRef>| {
            (
                tra(l, "ui.intent.type_edit", &[("name", &ty.name)]),
                Command::SetMemberType {
                    member_type: ty.id.to_string(),
                    name,
                    material,
                    section,
                },
            )
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            // ---- category, type selector, Duplicate / Rename
            dialog::field(ui, &t("ui.types.category"), None, |ui| {
                ui.label(RichText::new(tr(l, kind_key)).color(tk.text));
            });
            dialog::field(ui, &t("ui.types.type"), None, |ui| {
                let w = 270.0;
                match form.rename.take() {
                    Some(mut name) => {
                        let r = ui.add_sized([w, 24.0], egui::TextEdit::singleline(&mut name));
                        let starting = std::mem::take(&mut form.rename_focus);
                        if starting {
                            r.request_focus();
                        }
                        let (enter, esc) =
                            ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
                        if !esc {
                            if enter || (!starting && !r.has_focus()) {
                                let n = name.trim();
                                if !n.is_empty() && n != ty.name {
                                    cmds.push(set(Some(n.to_string()), None, None));
                                }
                            } else {
                                form.rename = Some(name);
                            }
                        }
                    }
                    None => {
                        let mut picked = tid;
                        egui::ComboBox::from_id_salt("type-switch")
                            .width(w)
                            .selected_text(&ty.name)
                            .show_ui(ui, |ui| {
                                for (id, name) in &siblings {
                                    ui.selectable_value(&mut picked, *id, name);
                                }
                            });
                        if picked != tid {
                            switch_to = Some(picked);
                        }
                    }
                }
                if ui.button(t("ui.types.duplicate")).clicked() {
                    duplicate = true;
                }
                if ui.button(t("ui.types.rename")).clicked() {
                    form.rename = Some(ty.name.clone());
                    form.rename_focus = true;
                }
            });

            // ---- parameters
            dialog::section(ui, &t("ui.types.parameters"));
            dialog::field(ui, &t("ui.props.material"), None, |ui| {
                let mut grade = ty.material.grade.clone();
                let grades: Vec<String> = match ty.material.family {
                    MaterialFamily::Steel => {
                        ws.steel_grades.iter().map(|g| g.to_string()).collect()
                    }
                    MaterialFamily::Concrete => {
                        ws.concrete_classes.iter().map(|g| g.to_string()).collect()
                    }
                };
                egui::ComboBox::from_id_salt("type-grade")
                    .width(160.0)
                    .selected_text(&grade)
                    .show_ui(ui, |ui| {
                        for g in &grades {
                            ui.selectable_value(&mut grade, g.clone(), g);
                        }
                    });
                if grade != ty.material.grade {
                    cmds.push(set(None, Some(grade), None));
                }
                ui.label(
                    RichText::new(match ty.material.family {
                        MaterialFamily::Steel => t("ui.form.steel"),
                        MaterialFamily::Concrete => t("ui.form.concrete"),
                    })
                    .color(tk.text_weak),
                );
            });
            dialog::field(ui, &t("ui.props.section"), None, |ui| match &ty.section {
                SectionRef::Catalog { .. } | SectionRef::Parametric(_) => {
                    let now = ty.section.to_string();
                    let mut d = now.clone();
                    if dialog::section_combo(
                        ui,
                        "type-profile",
                        200.0,
                        &mut d,
                        &profiles,
                        &t("ui.form.search_profile"),
                        &fmt,
                    ) && d != now
                    {
                        cmds.push(set(None, None, Some(dialog::steel_section(&d))));
                    }
                }
                SectionRef::Rectangular { b, h } => {
                    let key = egui::Id::new(("type-bh", tid));
                    let (mut bc, mut hc): (f64, f64) = ui
                        .data(|d| d.get_temp(key))
                        .unwrap_or((b * 100.0, h * 100.0));
                    ui.label(RichText::new("b").weak());
                    let rb = ui.add_sized(
                        [76.0, 24.0],
                        egui::DragValue::new(&mut bc)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                    ui.label(RichText::new("h").weak());
                    let rh = ui.add_sized(
                        [76.0, 24.0],
                        egui::DragValue::new(&mut hc)
                            .range(5.0..=300.0)
                            .suffix(" cm"),
                    );
                    ui.data_mut(|d| d.insert_temp(key, (bc, hc)));
                    let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                    if done(&rb) || done(&rh) {
                        ui.data_mut(|d| d.remove::<(f64, f64)>(key));
                        let (nb, nh) = (bc / 100.0, hc / 100.0);
                        if (nb - b).abs() > 1e-9 || (nh - h).abs() > 1e-9 {
                            cmds.push(set(
                                None,
                                None,
                                Some(SectionRef::Rectangular { b: nb, h: nh }),
                            ));
                        }
                    }
                }
            });

            // ---- the section drawn to scale with its properties
            dialog::section(ui, &t("ui.section.preview"));
            let w = ui.available_width();
            crate::app::section_preview::section_card(ui, &ty.section, &fmt, w);

            // ---- use
            dialog::section(ui, &t("ui.types.use"));
            dialog::field(
                ui,
                &t("ui.types.members"),
                Some(&t("ui.types.members_hint")),
                |ui| {
                    ui.label(
                        RichText::new(tra(l, "ui.types.count", &[("n", &users.len().to_string())]))
                            .color(tk.text),
                    );
                    if ui
                        .add_enabled(!users.is_empty(), egui::Button::new(t("ui.types.select")))
                        .clicked()
                    {
                        select_users = true;
                    }
                    let del = ui
                        .add_enabled(
                            users.is_empty(),
                            egui::Button::new(RichText::new(t("ui.types.delete")).color(
                                if users.is_empty() {
                                    tk.error
                                } else {
                                    tk.text_weak
                                },
                            )),
                        )
                        .on_disabled_hover_text(t("ui.types.delete_in_use"));
                    if del.clicked() {
                        delete = true;
                    }
                },
            );
            Footer {
                primary: t("ui.ok"),
                ready: Ok(()),
                note: (applied > 0)
                    .then(|| tra(l, "ui.levels.changes", &[("n", &applied.to_string())])),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });

        if duplicate {
            let name = free_type_name(&m, &tra(l, "ui.types.copy_of", &[("name", &ty.name)]));
            cmds.push((
                tra(l, "ui.intent.type_duplicate", &[("name", &ty.name)]),
                Command::DuplicateMemberType {
                    member_type: ty.id.to_string(),
                    name: name.clone(),
                    elements: selected_same_kind,
                },
            ));
            self.type_form.rename = Some(name);
            self.type_form.rename_focus = true;
        }
        if delete {
            cmds.push((
                tra(l, "ui.intent.type_delete", &[("name", &ty.name)]),
                Command::DeleteMemberType {
                    member_type: ty.id.to_string(),
                },
            ));
        }
        let duplicated = duplicate;
        for (intent, cmd) in cmds {
            if self.run(&intent, vec![cmd]) {
                self.type_form.applied += 1;
            }
        }
        // after a duplicate, show the copy (being renamed)
        if duplicated
            && let Some(name) = &self.type_form.rename
            && let Some(id) = self
                .session
                .as_ref()
                .and_then(|s| s.model().resolve_type(name).ok())
        {
            self.type_form.ty = Some(id);
        }
        if delete {
            self.type_form.ty = self
                .session
                .as_ref()
                .and_then(|s| s.model().member_types.keys().next().copied());
        }
        if let Some(p) = switch_to {
            self.type_form.ty = Some(p);
        }
        if select_users {
            self.select_many(users.into_iter().collect());
        }
        // while renaming, Esc only cancels the rename
        let renaming = self.type_form.rename.is_some();
        match choice {
            Choice::Primary => {
                if let Some(name) = self.type_form.rename.take() {
                    let n = name.trim().to_string();
                    if !n.is_empty() && n != ty.name {
                        let intent = tra(l, "ui.intent.type_edit", &[("name", &ty.name)]);
                        let cmd = Command::SetMemberType {
                            member_type: ty.id.to_string(),
                            name: Some(n),
                            material: None,
                            section: None,
                        };
                        if self.run(&intent, vec![cmd]) {
                            self.type_form.applied += 1;
                        }
                    }
                }
                self.type_form = TypeForm::default();
            }
            Choice::Cancel if renaming => self.type_form.rename = None,
            Choice::Cancel => {
                let n = std::mem::take(&mut self.type_form.applied);
                let ctx = self.ctx("cancel type edits");
                if let Some(s) = self.session.as_mut() {
                    for _ in 0..n {
                        if s.undo(&ctx).is_err() {
                            break;
                        }
                    }
                }
                self.checks_rev = None;
                self.type_form = TypeForm::default();
            }
            Choice::Stay => {}
        }
    }
}

/// `base`, or `base (2)`, `base (3)`… — the first name no type has.
fn free_type_name(m: &Model, base: &str) -> String {
    let taken = |n: &str| m.member_types.values().any(|t| t.name == n);
    if !taken(base) {
        return base.to_string();
    }
    (2..)
        .map(|k| format!("{base} ({k})"))
        .find(|n| !taken(n))
        .expect("unbounded")
}
