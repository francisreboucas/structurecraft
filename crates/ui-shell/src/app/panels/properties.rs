//! Properties panel: a property grid in collapsible categories (Identity, Section, Geometry,
//! End releases, Design, Reinforcement, Connection, Loads, Checks), with a fixed header (kind
//! icon, name, selection count) and a search box that filters fields by name.
//!
//! Fields apply on Enter or when they lose focus; Esc puts back the stored value. A field that
//! would be rejected shows its reason under it and is not sent. With several elements selected,
//! only the fields they share are shown; a value that differs between them reads ‹varies›, and
//! an edit applies to all of them as one transaction (one undo).

use super::*;

/// Field filter of the properties panel (case-insensitive, on the field and category names).
struct Filter(String);

impl Filter {
    fn active(&self) -> bool {
        !self.0.is_empty()
    }
    fn matches(&self, label: &str) -> bool {
        self.0.is_empty() || label.to_lowercase().contains(&self.0)
    }
    /// A category is shown when its name or one of its fields matches.
    fn shows(&self, title: &str, fields: &[&str]) -> bool {
        self.matches(title) || fields.iter().any(|f| self.matches(f))
    }
    /// Inside a category whose own name matches, every field shows.
    fn row(&self, title: &str, label: &str) -> bool {
        self.matches(title) || self.matches(label)
    }
}

/// A collapsible category with a two-column grid. Its open state is remembered per category
/// (so it is the same for every element), and it is forced open while filtering.
pub(super) fn category(
    ui: &mut Ui,
    key: &str,
    title: &str,
    default_open: bool,
    filtering: bool,
    add: impl FnOnce(&mut Ui),
) {
    let id = egui::Id::new(("props-category", key));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        id,
        default_open,
    );
    if filtering {
        state.set_open(true);
    }
    let t = crate::theme::of(ui);
    state
        .show_header(ui, |ui| {
            ui.label(RichText::new(title).strong().color(t.text));
        })
        .body(|ui| {
            // the columns share the panel's width (labels about 40 %), so a narrow panel wraps
            // and shrinks its fields instead of pushing them past its edge
            let avail = ui.available_width();
            let label_w = (avail * 0.4).clamp(64.0, 110.0);
            let value_w = (avail - label_w - GRID_GAP).max(64.0);
            ui.data_mut(|d| d.insert_temp(value_width_id(), value_w));
            // egui grids never shrink a column (each cell is at least last frame's width) and
            // their state outlives the session: a new panel width starts a new grid state
            egui::Grid::new(("props-grid", key, avail.round() as i32))
                .num_columns(2)
                .spacing([GRID_GAP, 6.0])
                .min_col_width(label_w)
                .max_col_width(value_w)
                .show(ui, add);
        });
    ui.add_space(2.0);
}

/// Gap between the label and value columns.
const GRID_GAP: f32 = 12.0;

/// Label cell of a property row (wraps in a narrow panel).
pub(super) fn label(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(crate::theme::of(ui).text_weak)).wrap());
}

/// A read-only value (wraps in a narrow panel).
fn value(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

/// Where `category` keeps the width of its value column for the fields inside it.
fn value_width_id() -> egui::Id {
    egui::Id::new("props-value-width")
}

/// A field width: `preferred`, or the value column's width when it is narrower.
pub(super) fn fit(ui: &Ui, preferred: f32) -> f32 {
    let col: f32 = ui
        .data(|d| d.get_temp(value_width_id()))
        .unwrap_or(preferred);
    preferred.min(col).max(40.0)
}

/// The kind of an element: i18n key and icon.
fn kind_of(e: &app_api::core_bim::Element) -> (&'static str, Icon) {
    match e.member_kind() {
        Some(MemberKind::Beam) => ("ui.kind.beam", Icon::Beam),
        Some(MemberKind::Column) => ("ui.kind.column", Icon::Column),
        Some(MemberKind::Brace) => ("ui.kind.brace", Icon::Brace),
        None if matches!(e.kind, ElementKind::Connection { .. }) => {
            ("ui.kind.connection", Icon::Connect)
        }
        None => ("ui.kind.other", Icon::Material),
    }
}

impl StructureApp {
    /// Fixed header: kind icon, title, subtitle, then the field search box.
    fn props_header(&mut self, ui: &mut Ui, icon: Icon, title: &str, subtitle: &str, tip: &str) {
        let t = crate::theme::of(ui);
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
                ui.label(RichText::new(title).heading().strong());
                ui.label(RichText::new(subtitle).small().color(t.text_weak))
                    .on_hover_text(tip);
            });
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.props_filter)
                .hint_text(tr(self.locale, "ui.props.filter"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(4.0);
    }

    /// Properties of several selected elements: what they share, ‹varies› where they differ,
    /// and edits that apply to all of them in one transaction.
    pub(crate) fn multi_properties(&mut self, ui: &mut Ui) {
        let ws = self.ws();
        let l = self.locale;
        let Some(s) = &self.session else { return };
        let m = s.model();
        let sel: Vec<_> = self
            .multi
            .iter()
            .filter_map(|id| m.elements.get(id))
            .cloned()
            .collect();
        let n = sel.len().to_string();
        let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
        for e in &sel {
            *kinds.entry(kind_of(e).0).or_default() += 1;
        }
        let summary = kinds
            .iter()
            .map(|(k, c)| format!("{c} {}", tr(l, k).to_lowercase()))
            .collect::<Vec<_>>()
            .join(" · ");
        let icon = if kinds.len() == 1 {
            sel.first().map_or(Icon::SelectSimilar, |e| kind_of(e).1)
        } else {
            Icon::SelectSimilar
        };
        let level_names: BTreeSet<String> = sel
            .iter()
            .map(|e| {
                e.level
                    .and_then(|id| m.levels.get(&id))
                    .map_or("—".to_string(), |lv| lv.name.clone())
            })
            .collect();
        let materials: BTreeSet<String> = sel.iter().map(|e| e.material.grade.clone()).collect();
        let sections: BTreeSet<String> = sel
            .iter()
            .filter_map(|e| e.section().map(|s| s.to_string()))
            .collect();
        let worst = self
            .checks
            .iter()
            .filter(|c| self.multi.contains(&c.element))
            .max_by(|a, b| a.utilization.total_cmp(&b.utilization))
            .cloned();
        let title = tra(l, "ui.sel.count", &[("n", &n)]);
        self.props_header(ui, icon, &title, &summary, &summary);
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let varies = tr(l, "ui.sel.varies");
        let one_or_varies = |set: &BTreeSet<String>| {
            if set.len() == 1 {
                set.iter().next().cloned().unwrap_or_default()
            } else {
                varies.clone()
            }
        };
        let all_steel = sel
            .iter()
            .all(|e| matches!(e.section(), Some(SectionRef::Catalog { .. })));
        let all_rect = sel
            .iter()
            .all(|e| matches!(e.section(), Some(SectionRef::Rectangular { .. })));
        let mut new_section: Option<SectionRef> = None;
        let mut batch: Option<(String, Vec<Command>)> = None;

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = tr(l, "ui.props.cat.identity");
                let (f_mat, f_lvl) = (tr(l, "ui.props.material"), tr(l, "ui.props.level"));
                if filter.shows(&cat, &[&f_mat, &f_lvl]) {
                    category(ui, "identity", &cat, true, filter.active(), |ui| {
                        if filter.row(&cat, &f_mat) {
                            label(ui, &f_mat);
                            value(ui, one_or_varies(&materials));
                            ui.end_row();
                        }
                        if filter.row(&cat, &f_lvl) {
                            label(ui, &f_lvl);
                            value(ui, one_or_varies(&level_names));
                            ui.end_row();
                        }
                    });
                }
                let cat = tr(l, "ui.props.cat.section");
                let (f_sec, f_rot) = (tr(l, "ui.props.section"), tr(l, "ui.props.rotation"));
                if filter.shows(&cat, &[&f_sec, &f_rot]) {
                    category(ui, "section", &cat, true, filter.active(), |ui| {
                        if filter.row(&cat, &f_sec) {
                            label(ui, &f_sec);
                            if all_steel {
                                egui::ComboBox::from_id_salt("multi-sec")
                                    .selected_text(one_or_varies(&sections))
                                    .show_ui(ui, |ui| {
                                        for d in ws.profiles() {
                                            if ui.selectable_label(false, d).clicked() {
                                                new_section = Some(SectionRef::Catalog {
                                                    designation: d.to_string(),
                                                });
                                            }
                                        }
                                    });
                            } else if all_rect {
                                ui.horizontal_wrapped(|ui| {
                                    ui.add(
                                        egui::DragValue::new(&mut self.section_buf.1)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                    ui.label("×");
                                    ui.add(
                                        egui::DragValue::new(&mut self.section_buf.2)
                                            .range(5.0..=300.0)
                                            .suffix(" cm"),
                                    );
                                    if ui.button(tr(l, "ui.apply")).clicked() {
                                        new_section = Some(SectionRef::Rectangular {
                                            b: self.section_buf.1 / 100.0,
                                            h: self.section_buf.2 / 100.0,
                                        });
                                    }
                                })
                                .response
                                .on_hover_text(one_or_varies(&sections));
                            } else {
                                ui.label(RichText::new(tr(l, "ui.sel.mixed")).italics().weak());
                            }
                            ui.end_row();
                        }
                        if filter.row(&cat, &f_rot) {
                            label(ui, &f_rot);
                            if ui.button(tr(l, "ui.sel.rotate90")).clicked() {
                                batch = Some((
                                    tra(
                                        l,
                                        "ui.intent.rotate",
                                        &[("element", &title), ("deg", "+90")],
                                    ),
                                    sel.iter()
                                        .map(|e| Command::SetRotation {
                                            element: e.id.to_string(),
                                            degrees: e.rotation() + 90.0,
                                        })
                                        .collect(),
                                ));
                            }
                            ui.end_row();
                        }
                    });
                }
                let cat = tr(l, "ui.props.cat.releases");
                if filter.shows(&cat, &[]) {
                    category(ui, "releases", &cat, false, filter.active(), |ui| {
                        label(ui, &tr(l, "ui.props.cat.releases"));
                        ui.horizontal_wrapped(|ui| {
                            for (key, r) in [
                                ("ui.sel.pin_all", app_api::core_bim::Releases::PINNED),
                                ("ui.sel.rigid_all", app_api::core_bim::Releases::default()),
                            ] {
                                if ui.button(tr(l, key)).clicked() {
                                    batch = Some((
                                        tra(l, "ui.intent.releases", &[("element", &title)]),
                                        sel.iter()
                                            .map(|e| Command::SetReleases {
                                                element: e.id.to_string(),
                                                releases: r,
                                            })
                                            .collect(),
                                    ));
                                }
                            }
                        });
                        ui.end_row();
                    });
                }
                let cat = tr(l, "ui.props.checks");
                if let Some(c) = &worst
                    && filter.shows(&cat, &[])
                {
                    category(ui, "checks", &cat, true, filter.active(), |ui| {
                        label(ui, &tr(l, "ui.props.worst"));
                        ui.horizontal_wrapped(|ui| {
                            ratio_bar(ui, c.utilization, 70.0);
                            if ui
                                .link(format!("{} · {}", c.element_label, tr(l, &c.check)))
                                .clicked()
                            {
                                self.report_check =
                                    Some((c.element, c.code.clone(), c.check.clone()));
                            }
                        });
                        ui.end_row();
                    });
                }
            });
        if let Some((intent, cmds)) = batch {
            self.run(&intent, cmds);
            return;
        }
        if let Some(sec) = new_section {
            let intent = tra(
                l,
                "ui.intent.section",
                &[("element", &title), ("section", &sec.to_string())],
            );
            let cmds = sel
                .iter()
                .map(|e| Command::SetSection {
                    element: e.id.to_string(),
                    section: sec.clone(),
                })
                .collect();
            self.run(&intent, cmds);
        }
    }

    /// Nothing selected: the project, with links to change what can be changed.
    fn project_properties(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let Some(s) = &self.session else { return };
        let sum = s.summary();
        let ws_name = tr(l, s.workspace().name_key);
        let combos = s.workspace().combinations_name;
        let path = s
            .path()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| tr(l, "ui.status.unsaved"));
        let file = s
            .path()
            .and_then(|p| p.file_name())
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_else(|| tr(l, "ui.status.unsaved"));
        self.props_header(
            ui,
            Icon::Settings,
            &sum.name,
            &format!("{} · rev {}", file, sum.revision),
            &path,
        );
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut act = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = tr(l, "ui.props.project");
                category(ui, "project", &cat, true, filter.active(), |ui| {
                    for (k, v) in [
                        ("ui.props.name", sum.name.clone()),
                        ("ui.ws.title", ws_name.clone()),
                        ("ui.ws.combinations", combos.to_string()),
                        (
                            "ui.props.codes",
                            if sum.design_codes.is_empty() {
                                "—".to_string()
                            } else {
                                sum.design_codes.join(", ")
                            },
                        ),
                        ("ui.props.load_cases", sum.load_cases.join(", ")),
                    ] {
                        let name = tr(l, k);
                        if filter.row(&cat, &name) {
                            label(ui, &name);
                            value(ui, v);
                            ui.end_row();
                        }
                    }
                });
                let cat = tr(l, "ui.props.cat.contents");
                category(ui, "contents", &cat, true, filter.active(), |ui| {
                    for (k, n) in &sum.element_counts {
                        let name = tr(l, &format!("ui.kind.{}", k.split(':').next().unwrap_or(k)));
                        if filter.row(&cat, &name) {
                            label(ui, &name);
                            value(ui, n.to_string());
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new(tr(l, "ui.props.hint")).small().weak());
                ui.add_space(4.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(l, "ui.rb.axes")).clicked() {
                        act = Some(Action::Grids);
                    }
                    if ui.button(tr(l, "ui.rb.level")).clicked() {
                        act = Some(Action::Level);
                    }
                    if ui.button(tr(l, "ui.cmd.checks")).clicked() {
                        act = Some(Action::ShowChecks(None));
                    }
                });
            });
        if let Some(a) = act {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, a);
        }
    }

    pub(crate) fn properties(&mut self, ui: &mut Ui) {
        // while a placement tool is active the panel shows its settings
        if let Tool::Place(kind) = self.tool
            && self.session.is_some()
        {
            return self.place_settings(ui, kind);
        }
        let ws = self.ws();
        if self.multi.len() > 1 {
            return self.multi_properties(ui);
        }
        let Some(s) = &self.session else { return };
        let m = s.model();
        let f = self.fmt();
        let l = self.locale;
        let Some(e) = self.selected.and_then(|id| m.elements.get(&id)).cloned() else {
            return self.project_properties(ui);
        };
        let id = e.id;
        let (kind_key, icon) = kind_of(&e);
        let level_name = e
            .level
            .and_then(|lid| m.levels.get(&lid))
            .map(|lv| lv.name.clone())
            .unwrap_or_else(|| "—".into());
        let loads: Vec<(String, f64)> = m
            .member_loads
            .values()
            .filter(|ld| ld.element == id)
            .map(|ld| (ld.case.clone(), ld.q))
            .collect();
        let cases: Vec<String> = m.load_cases.keys().cloned().collect();
        let connects: Vec<String> = match &e.kind {
            ElementKind::Connection { members, .. } => members
                .iter()
                .map(|i| m.elements.get(i).map_or(i.short(), |x| x.label()))
                .collect(),
            _ => vec![],
        };
        let type_label = tr(l, "ui.types.type");
        let mut kind_types: Vec<(Id, String)> = m
            .member_types
            .values()
            .filter(|x| Some(x.kind) == e.member_kind())
            .map(|x| (x.id, x.name.clone()))
            .collect();
        kind_types.sort_by(|a, b| a.1.cmp(&b.1));
        let current_type: Option<(Id, String)> = e
            .member_type
            .and_then(|ty| m.member_types.get(&ty))
            .map(|x| (x.id, x.name.clone()));
        let subtitle = format!("{} · {}", tr(l, kind_key), level_name);
        self.props_header(ui, icon, &e.label(), &subtitle, &e.id.to_string());
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let t = crate::theme::of(ui);

        let mut open_type = false;
        let mut assign = false;
        let mut cmds: Vec<(String, Command)> = vec![];
        if self.rename_buf.0 != Some(id) {
            self.rename_buf = (Some(id), e.name.clone().unwrap_or_default());
        }
        let section = e.section().cloned();
        if self.section_buf.0 != Some(id) {
            let (b, h) = match &section {
                Some(SectionRef::Rectangular { b, h }) => (b * 100.0, h * 100.0),
                _ => (20.0, 50.0),
            };
            self.section_buf = (Some(id), b, h);
        }
        let (lu, lk) = {
            let (label, k, _) = self.units.unit(Quantity::Length);
            (label, k)
        };
        let focus_mark = std::mem::take(&mut self.focus_mark);

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // ---- identity
                let cat = tr(l, "ui.props.cat.identity");
                let fields = [
                    tr(l, "ui.props.mark"),
                    tr(l, "ui.props.kind"),
                    tr(l, "ui.props.level"),
                    tr(l, "ui.props.material"),
                ];
                let fr: Vec<&str> = fields.iter().map(String::as_str).collect();
                if filter.shows(&cat, &fr) {
                    category(
                        ui,
                        "identity",
                        &cat,
                        true,
                        filter.active() || focus_mark,
                        |ui| {
                            if filter.row(&cat, &fields[0]) {
                                label(ui, &fields[0]);
                                ui.vertical(|ui| {
                                    let stored = e.name.clone().unwrap_or_default();
                                    let empty = self.rename_buf.1.trim().is_empty();
                                    let mut edit =
                                        egui::TextEdit::singleline(&mut self.rename_buf.1)
                                            .desired_width(f32::INFINITY);
                                    if empty {
                                        edit = edit.background_color(t.error.gamma_multiply(0.15));
                                    }
                                    let r = ui.add(edit);
                                    if focus_mark {
                                        r.request_focus();
                                    }
                                    if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                                        self.rename_buf.1 = stored.clone();
                                        r.surrender_focus();
                                    }
                                    if empty {
                                        ui.label(
                                            RichText::new(tr(l, "ui.props.mark_empty"))
                                                .small()
                                                .color(t.error),
                                        );
                                    } else if r.lost_focus() && self.rename_buf.1.trim() != stored {
                                        let n = self.rename_buf.1.trim().to_string();
                                        cmds.push((
                                            tra(
                                                l,
                                                "ui.intent.rename",
                                                &[("element", &e.label()), ("name", &n)],
                                            ),
                                            Command::Rename {
                                                element: id.to_string(),
                                                name: n,
                                            },
                                        ));
                                    }
                                });
                                ui.end_row();
                            }
                            if filter.row(&cat, &fields[1]) {
                                label(ui, &fields[1]);
                                value(ui, tr(l, kind_key));
                                ui.end_row();
                            }
                            if e.member_kind().is_some() && filter.row(&cat, &type_label) {
                                label(ui, &type_label);
                                ui.horizontal_wrapped(|ui| match &current_type {
                                    Some((current_id, current_name)) => {
                                        let mut picked = *current_id;
                                        egui::ComboBox::from_id_salt("elem-type")
                                            .width(fit(ui, 150.0))
                                            .truncate()
                                            .selected_text(current_name)
                                            .show_ui(ui, |ui| {
                                                for (tid, name) in &kind_types {
                                                    ui.selectable_value(&mut picked, *tid, name);
                                                }
                                            });
                                        if picked != *current_id {
                                            cmds.push((
                                                tra(
                                                    l,
                                                    "ui.intent.element_type",
                                                    &[("element", &e.label())],
                                                ),
                                                Command::SetElementType {
                                                    element: id.to_string(),
                                                    member_type: picked.to_string(),
                                                },
                                            ));
                                        }
                                        if ui
                                            .small_button(tr(l, "ui.types.edit"))
                                            .on_hover_text(tr(l, "ui.cmd.type_properties"))
                                            .clicked()
                                        {
                                            open_type = true;
                                        }
                                    }
                                    None => {
                                        ui.label(
                                            RichText::new(tr(l, "ui.types.untyped"))
                                                .italics()
                                                .weak(),
                                        );
                                        if ui.small_button(tr(l, "ui.types.assign")).clicked() {
                                            assign = true;
                                        }
                                    }
                                });
                                ui.end_row();
                            }
                            if filter.row(&cat, &fields[2]) {
                                label(ui, &fields[2]);
                                value(ui, level_name.clone());
                                ui.end_row();
                            }
                            if filter.row(&cat, &fields[3]) {
                                label(ui, &fields[3]);
                                value(ui, e.material.grade.clone());
                                ui.end_row();
                            }
                        },
                    );
                }

                // ---- section and orientation
                let cat = tr(l, "ui.props.cat.section");
                let fields = [tr(l, "ui.props.section"), tr(l, "ui.props.rotation")];
                let fr: Vec<&str> = fields.iter().map(String::as_str).collect();
                if section.is_some() && filter.shows(&cat, &fr) {
                    category(ui, "section", &cat, true, filter.active(), |ui| {
                        if filter.row(&cat, &fields[0]) {
                            label(ui, &fields[0]);
                            match &section {
                                Some(
                                    sec @ (SectionRef::Catalog { .. } | SectionRef::Parametric(_)),
                                ) => {
                                    let now = sec.to_string();
                                    let mut chosen = now.clone();
                                    let profiles: Vec<String> =
                                        ws.profiles().iter().map(|p| p.to_string()).collect();
                                    let w = fit(ui, 180.0) - 30.0;
                                    ui.horizontal(|ui| {
                                        super::super::dialog::section_combo(
                                            ui,
                                            "sec",
                                            w,
                                            &mut chosen,
                                            &profiles,
                                            &tr(l, "ui.form.search_profile"),
                                            &f,
                                        );
                                        // the full catalog tree
                                        if ui
                                            .button("…")
                                            .on_hover_text(tr(l, "ui.pick.profile_title"))
                                            .clicked()
                                        {
                                            self.profile_picker = Some(
                                                crate::app::windows::pickers::ProfilePicker::new(
                                                    crate::app::windows::pickers::PickFor::Element(
                                                        id,
                                                    ),
                                                    &now,
                                                ),
                                            );
                                        }
                                    });
                                    if chosen != now {
                                        cmds.push((
                                            tra(
                                                l,
                                                "ui.intent.section",
                                                &[("element", &e.label()), ("section", &chosen)],
                                            ),
                                            Command::SetSection {
                                                element: id.to_string(),
                                                section: super::super::dialog::steel_section(
                                                    &chosen,
                                                ),
                                            },
                                        ));
                                    }
                                }
                                Some(SectionRef::Rectangular { b, h }) => {
                                    ui.horizontal_wrapped(|ui| {
                                        let rb = ui.add(
                                            egui::DragValue::new(&mut self.section_buf.1)
                                                .range(5.0..=300.0)
                                                .speed(1.0)
                                                .suffix(" cm"),
                                        );
                                        ui.label("×");
                                        let rh = ui.add(
                                            egui::DragValue::new(&mut self.section_buf.2)
                                                .range(5.0..=300.0)
                                                .speed(1.0)
                                                .suffix(" cm"),
                                        );
                                        let done =
                                            |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                                        let (nb, nh) = (
                                            self.section_buf.1 / 100.0,
                                            self.section_buf.2 / 100.0,
                                        );
                                        if (done(&rb) || done(&rh))
                                            && ((nb - b).abs() > 1e-9 || (nh - h).abs() > 1e-9)
                                        {
                                            let sec = SectionRef::Rectangular { b: nb, h: nh };
                                            cmds.push((
                                                tra(
                                                    l,
                                                    "ui.intent.section",
                                                    &[
                                                        ("element", &e.label()),
                                                        ("section", &sec.to_string()),
                                                    ],
                                                ),
                                                Command::SetSection {
                                                    element: id.to_string(),
                                                    section: sec,
                                                },
                                            ));
                                        }
                                    });
                                }
                                None => value(ui, "—"),
                            }
                            ui.end_row();
                            // the section drawn to scale with its properties
                            if let Some(sec) = &section {
                                label(ui, "");
                                let w = fit(ui, 160.0);
                                crate::app::section_preview::section_sketch(ui, sec, &f, w);
                                ui.end_row();
                            }
                        }
                        if e.axis().is_some() && filter.row(&cat, &fields[1]) {
                            label(ui, &fields[1]);
                            ui.horizontal_wrapped(|ui| {
                                if self.rot_buf.0 != Some(id) {
                                    self.rot_buf = (Some(id), e.rotation());
                                }
                                let r = ui.add(
                                    egui::DragValue::new(&mut self.rot_buf.1)
                                        .range(0.0..=359.9)
                                        .speed(1.0)
                                        .max_decimals(1)
                                        .suffix("°"),
                                );
                                let mut target = None;
                                if (r.drag_stopped() || r.lost_focus())
                                    && (self.rot_buf.1 - e.rotation()).abs() > 1e-9
                                {
                                    target = Some(self.rot_buf.1);
                                }
                                for q in [0.0, 90.0] {
                                    if ui.small_button(format!("{q:.0}°")).clicked() {
                                        target = Some(q);
                                    }
                                }
                                if let Some(deg) = target {
                                    self.rot_buf.1 = deg;
                                    cmds.push((
                                        tra(
                                            l,
                                            "ui.intent.rotate",
                                            &[
                                                ("element", &e.label()),
                                                ("deg", &format!("{deg:.0}")),
                                            ],
                                        ),
                                        Command::SetRotation {
                                            element: id.to_string(),
                                            degrees: deg,
                                        },
                                    ));
                                }
                            });
                            ui.end_row();
                        }
                    });
                }

                // ---- geometry
                if let Some(a) = e.axis() {
                    let cat = tr(l, "ui.props.cat.geometry");
                    let fields = [
                        tr(l, "ui.props.length"),
                        tr(l, "ui.props.start"),
                        tr(l, "ui.props.end"),
                    ];
                    let fr: Vec<&str> = fields.iter().map(String::as_str).collect();
                    if filter.shows(&cat, &fr) {
                        let (s0, e0) = (
                            [a.start.x, a.start.y, a.start.z],
                            [a.end.x, a.end.y, a.end.z],
                        );
                        if self.axis_buf.0 != Some(id) || self.axis_buf.3 != (s0, e0) {
                            self.axis_buf = (Some(id), s0, e0, (s0, e0));
                        }
                        category(ui, "geometry", &cat, false, filter.active(), |ui| {
                            if filter.row(&cat, &fields[0]) {
                                label(ui, &fields[0]);
                                value(ui, f.quantity(Quantity::Length, a.length()));
                                ui.end_row();
                            }
                            for (k, which) in [(1usize, 0), (2, 1)] {
                                if !filter.row(&cat, &fields[k]) {
                                    continue;
                                }
                                label(ui, &fields[k]);
                                ui.horizontal_wrapped(|ui| {
                                    let pt = if which == 0 {
                                        &mut self.axis_buf.1
                                    } else {
                                        &mut self.axis_buf.2
                                    };
                                    for v in pt.iter_mut() {
                                        let mut x = *v * lk;
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut x)
                                                    .speed(0.05)
                                                    .max_decimals(3)
                                                    .suffix(format!(" {lu}")),
                                            )
                                            .changed()
                                        {
                                            *v = x / lk;
                                        }
                                    }
                                });
                                ui.end_row();
                            }
                            if (self.axis_buf.1, self.axis_buf.2) != (s0, e0) {
                                ui.label("");
                                ui.horizontal_wrapped(|ui| {
                                    if ui.button(tr(l, "ui.apply")).clicked() {
                                        cmds.push((
                                            tra(l, "ui.intent.move", &[("element", &e.label())]),
                                            Command::SetAxis {
                                                element: id.to_string(),
                                                start: self.axis_buf.1,
                                                end: self.axis_buf.2,
                                            },
                                        ));
                                    }
                                    if ui.button(tr(l, "ui.cancel")).clicked() {
                                        self.axis_buf.0 = None;
                                    }
                                });
                                ui.end_row();
                            }
                        });
                    }

                    // ---- end releases
                    let cat = tr(l, "ui.props.cat.releases");
                    let fields = [
                        tr(l, "ui.props.release_start"),
                        tr(l, "ui.props.release_end"),
                    ];
                    let fr: Vec<&str> = fields.iter().map(String::as_str).collect();
                    if filter.shows(&cat, &fr) {
                        category(ui, "releases", &cat, false, filter.active(), |ui| {
                            let mut rel = e.releases();
                            let mut changed = false;
                            if filter.row(&cat, &fields[0]) {
                                label(ui, &fields[0]);
                                changed |= release_combo(ui, "rel-start", l, &mut rel.start);
                                ui.end_row();
                            }
                            if filter.row(&cat, &fields[1]) {
                                label(ui, &fields[1]);
                                changed |= release_combo(ui, "rel-end", l, &mut rel.end);
                                ui.end_row();
                            }
                            if changed {
                                cmds.push((
                                    tra(l, "ui.intent.releases", &[("element", &e.label())]),
                                    Command::SetReleases {
                                        element: id.to_string(),
                                        releases: rel,
                                    },
                                ));
                            }
                        });
                    }

                    // ---- steel design parameters (lateral-torsional buckling, NBR 8800 Annex G)
                    let cat = tr(l, "ui.props.cat.design");
                    let f_lb = tr(l, "ui.props.lb");
                    if e.material.family == MaterialFamily::Steel
                        && filter.shows(&cat, &[&f_lb, "cb"])
                    {
                        category(ui, "design", &cat, false, filter.active(), |ui| {
                            let br = app_api::steel_domain::nbr8800::bracing(&e);
                            let mut cb = br.cb.unwrap_or(1.0);
                            label(ui, &f_lb);
                            let mut lb_user = br.lb.unwrap_or(0.0) * lk;
                            let r1 = ui
                                .add(
                                    egui::DragValue::new(&mut lb_user)
                                        .range(0.0..=100.0)
                                        .speed(0.05)
                                        .suffix(format!(" {lu}"))
                                        .custom_formatter(|v, _| {
                                            if v == 0.0 {
                                                "L".into()
                                            } else {
                                                format!("{v:.2}")
                                            }
                                        }),
                                )
                                .on_hover_text(tr(l, "ui.props.lb_hint"));
                            let lb = lb_user / lk;
                            ui.end_row();
                            label(ui, "Cb");
                            let r2 =
                                ui.add(egui::DragValue::new(&mut cb).range(1.0..=3.0).speed(0.01));
                            ui.end_row();
                            let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                            if (done(&r1) && (lb - br.lb.unwrap_or(0.0)).abs() > 1e-9)
                                || (done(&r2) && (cb - br.cb.unwrap_or(1.0)).abs() > 1e-9)
                            {
                                let mut v = serde_json::Map::new();
                                if lb > 0.0 {
                                    v.insert("lb".into(), lb.into());
                                }
                                if cb != 1.0 {
                                    v.insert("cb".into(), cb.into());
                                }
                                cmds.push((
                                    tra(l, "ui.intent.bracing", &[("element", &e.label())]),
                                    Command::SetExtension {
                                        element: id.to_string(),
                                        key: app_api::steel_domain::nbr8800::DESIGN_EXT.into(),
                                        value: serde_json::Value::Object(v),
                                    },
                                ));
                            }
                        });
                    }
                }

                // ---- reinforcement (concrete)
                let cat = tr(l, "ui.props.reinforcement");
                let beam_bars = concrete_domain::reinforcement::get(&e);
                let column_bars = concrete_domain::reinforcement::column(&e);
                if (beam_bars.is_some() || column_bars.is_some()) && filter.shows(&cat, &[]) {
                    category(ui, "reinforcement", &cat, false, filter.active(), |ui| {
                        let bars = |b: &concrete_domain::reinforcement::BarSet| {
                            format!("{} ϕ{:.0}", b.count, b.diameter * 1000.0)
                        };
                        if let Some(r) = &beam_bars {
                            label(ui, &tr(l, "ui.props.bottom"));
                            value(ui, bars(&r.bottom));
                            ui.end_row();
                            if let Some(top) = &r.top {
                                label(ui, &tr(l, "ui.props.top"));
                                value(ui, bars(top));
                                ui.end_row();
                            }
                            label(ui, &tr(l, "ui.props.stirrups"));
                            value(
                                ui,
                                format!(
                                    "ϕ{:.1} c/{:.0} cm",
                                    r.stirrup_diameter * 1000.0,
                                    r.stirrup_spacing * 100.0
                                ),
                            );
                            ui.end_row();
                            label(ui, &tr(l, "ui.props.cover_label"));
                            value(ui, format!("{:.1} cm", r.cover * 100.0));
                            ui.end_row();
                        }
                        if let Some(c) = &column_bars {
                            label(ui, &tr(l, "ui.props.longitudinal"));
                            value(ui, bars(&c.bars));
                            ui.end_row();
                            label(ui, &tr(l, "ui.props.ties"));
                            value(
                                ui,
                                format!(
                                    "ϕ{:.1} c/{:.0} cm",
                                    c.tie_diameter * 1000.0,
                                    c.tie_spacing * 100.0
                                ),
                            );
                            ui.end_row();
                            label(ui, &tr(l, "ui.props.cover_label"));
                            value(ui, format!("{:.1} cm", c.cover * 100.0));
                            ui.end_row();
                        }
                    });
                }

                // ---- connection
                if let ElementKind::Connection {
                    template, params, ..
                } = &e.kind
                {
                    let cat = tr(l, "ui.props.connection");
                    if filter.shows(&cat, &[]) {
                        category(ui, "connection", &cat, true, filter.active(), |ui| {
                            label(ui, &tr(l, "ui.props.template"));
                            value(ui, template.clone());
                            ui.end_row();
                            label(ui, &tr(l, "ui.props.connects"));
                            value(ui, connects.join(", "));
                            ui.end_row();
                            use app_api::steel_domain::connection::ConnectionSpec;
                            if let Ok(spec) = ConnectionSpec::from_params(params) {
                                let [t, w, h] = spec.template.plate_size();
                                let g = spec.template.bolts();
                                // the catalog plate it is cut from, and the piece's size
                                label(ui, &tr(l, "ui.props.plate"));
                                let r = ui.add(
                                    egui::Label::new(format!(
                                        "{} · {} × {} mm",
                                        app_api::bom::plate_name_in(ws, t),
                                        app_api::steel_domain::catalog::mm_text(w),
                                        app_api::steel_domain::catalog::mm_text(h)
                                    ))
                                    .wrap(),
                                );
                                if let Some((s, p)) =
                                    ws.plates().and_then(|s| s.plate(t).map(|p| (s, p)))
                                {
                                    r.on_hover_ui(|ui| {
                                        crate::app::section_preview::plate_card(ui, p, s, l)
                                    });
                                }
                                ui.end_row();
                                let key = if spec.template.anchored() {
                                    "ui.props.anchors"
                                } else {
                                    "ui.props.bolts"
                                };
                                label(ui, &tr(l, key));
                                value(
                                    ui,
                                    format!(
                                        "{} × ϕ{:.0} {}",
                                        g.rows * g.cols,
                                        g.bolt.diameter * 1000.0,
                                        g.bolt.standard
                                    ),
                                );
                                ui.end_row();
                            }
                        });
                    }
                }

                // ---- steel plate: one of the workspace's catalog plates
                if let ElementKind::Plate { thickness, .. } = &e.kind {
                    let cat = tr(l, "ui.props.plate");
                    if filter.shows(&cat, &[]) {
                        category(ui, "plate", &cat, true, filter.active(), |ui| {
                            label(ui, &tr(l, "ui.props.plate"));
                            let series = ws.plates();
                            let mut chosen = *thickness;
                            ui.horizontal_wrapped(|ui| {
                                let r = egui::ComboBox::from_id_salt("plate-t")
                                    .width(fit(ui, 130.0))
                                    .selected_text(app_api::bom::plate_name_in(ws, chosen))
                                    .show_ui(ui, |ui| {
                                        let Some(s) = series else { return };
                                        for p in s.plates() {
                                            ui.selectable_value(
                                                &mut chosen,
                                                p.thickness(),
                                                &p.designation,
                                            )
                                            .on_hover_ui(|ui| {
                                                crate::app::section_preview::plate_card(ui, p, s, l)
                                            });
                                        }
                                    })
                                    .response;
                                if let Some((s, p)) =
                                    series.and_then(|s| s.plate(*thickness).map(|p| (s, p)))
                                {
                                    r.on_hover_ui(|ui| {
                                        crate::app::section_preview::plate_card(ui, p, s, l)
                                    });
                                } else if series.is_some() {
                                    // a thickness from before the catalog: offer to pick one
                                    ui.label(RichText::new("⚠").color(crate::theme::of(ui).warn))
                                        .on_hover_text(tr(l, "ui.props.plate_nonstandard"));
                                }
                            });
                            if (chosen - thickness).abs() > 1e-9 {
                                cmds.push((
                                    tra(
                                        l,
                                        "ui.intent.plate_thickness",
                                        &[
                                            ("element", &e.label()),
                                            ("plate", &app_api::bom::plate_name_in(ws, chosen)),
                                        ],
                                    ),
                                    Command::SetPlateThickness {
                                        element: id.to_string(),
                                        thickness: chosen,
                                    },
                                ));
                            }
                            ui.end_row();
                        });
                    }
                }

                // ---- loads
                let cat = tr(l, "ui.props.loads");
                if e.axis().is_some() && filter.shows(&cat, &[]) {
                    category(ui, "loads", &cat, false, filter.active(), |ui| {
                        if loads.is_empty() {
                            label(ui, "");
                            ui.label(RichText::new(tr(l, "ui.props.no_loads")).small().weak());
                            ui.end_row();
                        }
                        for (case, q) in &loads {
                            label(ui, case);
                            value(ui, f.quantity(Quantity::LinearLoad, *q));
                            ui.end_row();
                        }
                        if e.member_kind() == Some(MemberKind::Beam) {
                            let (ul, k) = self.unit(Quantity::LinearLoad);
                            egui::ComboBox::from_id_salt("lcase")
                                .width(60.0)
                                .selected_text(&self.load_buf.0)
                                .show_ui(ui, |ui| {
                                    for c in &cases {
                                        ui.selectable_value(&mut self.load_buf.0, c.clone(), c);
                                    }
                                });
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::DragValue::new(&mut self.load_buf.1)
                                        .speed(0.1)
                                        .suffix(format!(" {ul}")),
                                );
                                let ok = self.load_buf.1 != 0.0;
                                if ui
                                    .add_enabled(ok, egui::Button::new(tr(l, "ui.add")))
                                    .clicked()
                                {
                                    let q = self.load_buf.1 / k;
                                    cmds.push((
                                        tra(l, "ui.intent.load", &[("element", &e.label())]),
                                        Command::AddMemberLoad {
                                            element: id.to_string(),
                                            case: self.load_buf.0.clone(),
                                            q,
                                            direction: Default::default(),
                                        },
                                    ));
                                }
                            });
                            ui.end_row();
                        }
                    });
                }

                // ---- design checks of this element
                let mine: Vec<_> = self
                    .checks
                    .iter()
                    .filter(|c| c.element == id)
                    .cloned()
                    .collect();
                let cat = tr(l, "ui.props.checks");
                if !mine.is_empty() && filter.shows(&cat, &[]) {
                    category(ui, "checks", &cat, true, filter.active(), |ui| {
                        for c in &mine {
                            ratio_bar(ui, c.utilization, 64.0);
                            let r = ui.link(tr(l, &c.check)).on_hover_text(format!(
                                "{} / {} · {} {} · {}",
                                f.quantity(c.quantity, c.demand),
                                f.quantity(c.quantity, c.capacity),
                                c.code.to_uppercase(),
                                c.clause,
                                c.combination
                            ));
                            if r.clicked() {
                                self.report_check =
                                    Some((c.element, c.code.clone(), c.check.clone()));
                            }
                            ui.end_row();
                        }
                    });
                }
            });

        for (intent, c) in cmds {
            self.run(&intent, vec![c]);
        }
        let ctx = ui.ctx().clone();
        if assign {
            self.dispatch(&ctx, Action::AssignTypes);
        }
        if open_type {
            self.dispatch(&ctx, Action::TypeProperties);
        }
    }
}
