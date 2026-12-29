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
pub(super) struct Filter(pub(super) String);

impl Filter {
    pub(super) fn active(&self) -> bool {
        !self.0.is_empty()
    }
    fn matches(&self, label: &str) -> bool {
        self.0.is_empty() || label.to_lowercase().contains(&self.0)
    }
    /// A category is shown when its name or one of its fields matches.
    pub(super) fn shows(&self, title: &str, fields: &[&str]) -> bool {
        self.matches(title) || fields.iter().any(|f| self.matches(f))
    }
    /// Inside a category whose own name matches, every field shows.
    pub(super) fn row(&self, title: &str, label: &str) -> bool {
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
    // a faint band behind the header separates the categories
    let band = ui.painter().add(egui::Shape::Noop);
    let (toggle, header, _) = state
        .show_header(ui, |ui| {
            ui.label(
                RichText::new(title)
                    .family(crate::theme::semibold())
                    .color(t.text),
            );
            ui.allocate_space(egui::vec2(ui.available_width(), 0.0));
        })
        .body(|ui| {
            // the columns split the panel's width exactly (labels about 40 %): every field
            // fills the value column, so fields line up on both edges and none reaches past
            // the panel's margin
            ui.add_space(2.0);
            let avail = ui.available_width();
            let label_w = (avail * 0.4).clamp(64.0, 120.0).floor();
            let value_w = (avail - label_w - GRID_GAP).max(48.0).floor();
            ui.data_mut(|d| d.insert_temp(cols_id(), (label_w, value_w)));
            // egui grids never shrink a column (each cell is at least last frame's width) and
            // their state outlives the session: a new panel width starts a new grid state
            egui::Grid::new(("props-grid-v2", key, avail.round() as i32))
                .num_columns(2)
                .spacing([GRID_GAP, 4.0])
                .min_row_height(crate::theme::space::FIELD)
                .min_col_width(label_w)
                .max_col_width(value_w)
                .show(ui, add);
            ui.add_space(4.0);
        });
    let r = toggle.rect.union(header.response.rect);
    let r = egui::Rect::from_x_y_ranges(ui.max_rect().x_range(), r.y_range().expand(1.0));
    ui.painter()
        .set(band, egui::Shape::rect_filled(r, 3.0, t.bg_faint));
    ui.add_space(2.0);
}

/// Gap between the label and value columns.
const GRID_GAP: f32 = 10.0;

/// Label cell of a property row: exactly the label column wide (wraps when longer).
pub(super) fn label(ui: &mut Ui, text: &str) {
    let w = cols(ui).0;
    let col = crate::theme::of(ui).text_weak;
    ui.allocate_ui_with_layout(
        egui::vec2(w, crate::theme::space::FIELD),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            ui.add(egui::Label::new(RichText::new(text).color(col)).wrap());
        },
    );
}

/// A read-only value (wraps in a narrow panel).
pub(super) fn value(ui: &mut Ui, text: impl Into<String>) {
    ui.add(egui::Label::new(text.into()).wrap());
}

/// Where `category` keeps the widths of its columns for the fields inside it.
fn cols_id() -> egui::Id {
    egui::Id::new("props-cols")
}

/// Label and value column widths of the category being drawn.
fn cols(ui: &Ui) -> (f32, f32) {
    ui.data(|d| d.get_temp(cols_id())).unwrap_or((100.0, 140.0))
}

/// The width of the value column: what a field fills.
pub(super) fn value_width(ui: &Ui) -> f32 {
    cols(ui).1
}

/// A field width: `preferred`, or the value column's width when it is narrower.
pub(super) fn fit(ui: &Ui, preferred: f32) -> f32 {
    preferred.min(value_width(ui)).max(40.0)
}

/// A length field in the user's units.
fn metres<'a>(v: &'a mut f64, step: f64, unit: &str) -> egui::DragValue<'a> {
    egui::DragValue::new(v)
        .speed(step)
        .max_decimals(3)
        .suffix(unit.to_string())
}

/// Two points (m) that are not the same one.
fn apart(a: [f64; 2], b: [f64; 2]) -> bool {
    (a[0] - b[0]).hypot(a[1] - b[1]) > 1e-6
}

/// Gap between a field and the button that trails it.
const TRAIL_GAP: f32 = 4.0;

/// A field filling the value column with a trailing button (`…` opens the full picker or
/// editor, `+90°` steps); `field` gets the width left for it. Returns whether the button was
/// clicked.
pub(super) fn with_button(
    ui: &mut Ui,
    button: &str,
    tip: &str,
    field: impl FnOnce(&mut Ui, f32),
) -> bool {
    let w = value_width(ui);
    let bw = if button.chars().count() > 1 {
        44.0
    } else {
        26.0
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = TRAIL_GAP;
        sized(ui, (w - bw - TRAIL_GAP).max(40.0), field);
        ui.add_sized([bw, crate::theme::space::FIELD], egui::Button::new(button))
            .on_hover_text(tip)
            .clicked()
    })
    .inner
}

/// Draws `field` in a box exactly `w` wide (a combo box's width is only its minimum: the box
/// keeps a long selected text from widening it past the column).
pub(super) fn sized(ui: &mut Ui, w: f32, field: impl FnOnce(&mut Ui, f32)) {
    ui.allocate_ui_with_layout(
        egui::vec2(w, crate::theme::space::FIELD),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_width(w);
            field(ui, w);
        },
    );
}

/// Two numbers side by side ("b × h"), together filling the value column.
pub(super) fn pair(
    ui: &mut Ui,
    a: egui::DragValue<'_>,
    b: egui::DragValue<'_>,
) -> (egui::Response, egui::Response) {
    let w = value_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = TRAIL_GAP;
        let half = ((w - 12.0 - 2.0 * TRAIL_GAP) / 2.0).floor();
        let h = crate::theme::space::FIELD;
        let ra = ui.add_sized([half, h], a);
        ui.add_sized([12.0, h], egui::Label::new("×"));
        let rb = ui.add_sized([half, h], b);
        (ra, rb)
    })
    .inner
}

/// Three equal cells filling the value column (X, Y, Z); `cell` draws cell `i` at width `w`.
pub(super) fn xyz(ui: &mut Ui, mut cell: impl FnMut(&mut Ui, usize, f32)) {
    let w = value_width(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = TRAIL_GAP;
        let third = ((w - 2.0 * TRAIL_GAP) / 3.0).floor();
        for i in 0..3 {
            cell(ui, i, third);
        }
    });
}

/// A number filling the value column.
pub(super) fn number(ui: &mut Ui, d: egui::DragValue<'_>) -> egui::Response {
    let w = value_width(ui);
    ui.add_sized([w, crate::theme::space::FIELD], d)
}

/// The header of a side panel: kind icon, title and a muted subtitle (`tip` on hover).
pub(super) fn panel_header(ui: &mut Ui, icon: Icon, title: &str, subtitle: &str, tip: &str) {
    let t = crate::theme::of(ui);
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        // the kind's icon on a bordered tile, as ConstructCraft's properties
        let (r, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), egui::Sense::hover());
        ui.painter().rect(
            r,
            6.0,
            t.bg_input,
            egui::Stroke::new(1.0, t.border),
            egui::StrokeKind::Inside,
        );
        let tones = icons::Tones::of(ui.visuals(), true, false);
        icons::paint(
            ui.painter(),
            r.center(),
            icon,
            icons::IconSize::Medium,
            tones,
            None,
        );
        ui.add_space(2.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add_space(3.0);
            ui.add(
                egui::Label::new(
                    RichText::new(title)
                        .family(crate::theme::semibold())
                        .size(14.0)
                        .color(t.text),
                )
                .truncate(),
            );
            let r = ui.add(
                egui::Label::new(RichText::new(subtitle).size(12.0).color(t.text_faint)).truncate(),
            );
            if !tip.is_empty() {
                r.on_hover_text(tip);
            }
        });
    });
    ui.add_space(6.0);
}

/// A short instruction under a panel's header: plain small text on a faint card with an
/// accent bar on its left.
pub(super) fn hint_card(ui: &mut Ui, text: &str) {
    let t = crate::theme::of(ui);
    let r = egui::Frame::new()
        .fill(t.bg_faint)
        .corner_radius(crate::theme::space::RADIUS)
        .inner_margin(egui::Margin {
            left: 11,
            right: 8,
            top: 5,
            bottom: 5,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.add(egui::Label::new(RichText::new(text).small().color(t.text)).wrap());
        })
        .response;
    let bar = egui::Rect::from_min_size(r.rect.min, egui::vec2(3.0, r.rect.height()));
    ui.painter().rect_filled(bar, 1.5, t.tool);
    ui.add_space(6.0);
}

/// The kind of an element: i18n key and icon.
fn kind_of(e: &app_api::core_bim::Element) -> (&'static str, Icon) {
    match (e.member_kind(), &e.kind) {
        (Some(MemberKind::Beam), _) => ("ui.kind.beam", Icon::Beam),
        (Some(MemberKind::Column), _) => ("ui.kind.column", Icon::Column),
        (Some(MemberKind::Brace), _) => ("ui.kind.brace", Icon::Brace),
        (Some(MemberKind::Wall), _) => ("ui.kind.wall", Icon::Wall),
        (_, ElementKind::Connection { .. }) => ("ui.kind.connection", Icon::Connect),
        (_, ElementKind::Footing { .. }) => ("ui.kind.footing", Icon::Footing),
        (_, ElementKind::StripFooting { .. }) => ("ui.kind.strip_footing", Icon::StripFooting),
        (_, ElementKind::PileCap { .. }) => ("ui.kind.pile_cap", Icon::PileCap),
        (_, ElementKind::Pile { .. }) => ("ui.kind.pile", Icon::PileCap),
        _ => ("ui.kind.other", Icon::Material),
    }
}

impl StructureApp {
    /// Fixed header: kind icon, title, subtitle, then the field search box.
    pub(super) fn props_header(
        &mut self,
        ui: &mut Ui,
        icon: Icon,
        title: &str,
        subtitle: &str,
        tip: &str,
    ) {
        ui.add(
            egui::TextEdit::singleline(&mut self.props_filter)
                .hint_text(tr(self.locale, "ui.props.filter"))
                .margin(egui::Margin::symmetric(8, 5))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(8.0);
        panel_header(ui, icon, title, subtitle, tip);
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
                                    .width(value_width(ui))
                                    .truncate()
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
        // only what the panel shows: the session's summary also schedules the reinforcement
        // and checks its anchorages, far too much for every frame
        let m = s.model();
        let name = m.info.name.clone();
        let revision = m.revision;
        let design_codes = s.active_codes();
        let load_cases: Vec<String> = m.load_cases.keys().cloned().collect();
        let mut element_counts: BTreeMap<String, usize> = BTreeMap::new();
        for v in s.elements() {
            *element_counts.entry(v.category).or_insert(0) += 1;
        }
        let ws_name = s.workspace().title_in(l.tag()).to_string();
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
            Icon::Properties,
            &name,
            &format!("{} · rev {}", file, revision),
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
                        ("ui.props.name", name.clone()),
                        ("ui.ws.title", ws_name.clone()),
                        ("ui.ws.combinations", combos.to_string()),
                        (
                            "ui.props.codes",
                            if design_codes.is_empty() {
                                "—".to_string()
                            } else {
                                design_codes.join(", ")
                            },
                        ),
                        ("ui.props.load_cases", load_cases.join(", ")),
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
                    // one row per kind ("connection:steel.shear_tab" and
                    // "connection:steel.base_plate" are both connections), the variants on hover
                    let mut kinds: BTreeMap<&str, (usize, Vec<String>)> = BTreeMap::new();
                    for (k, n) in &element_counts {
                        let (kind, variant) = k.split_once(':').unwrap_or((k, ""));
                        let e = kinds.entry(kind).or_default();
                        e.0 += n;
                        if !variant.is_empty() {
                            e.1.push(format!("{variant} · {n}"));
                        }
                    }
                    for (kind, (n, variants)) in kinds {
                        let name = tr(l, &format!("ui.kind.{kind}"));
                        if filter.row(&cat, &name) {
                            label(ui, &name);
                            let r = ui.label(n.to_string());
                            if !variants.is_empty() {
                                r.on_hover_text(variants.join("\n"));
                            }
                            ui.end_row();
                        }
                    }
                });
                ui.add_space(6.0);
                hint_card(ui, &tr(l, "ui.props.hint"));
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
        // the roof tool shows its span and what to click
        if self.roof_tool.is_some() && matches!(self.tool, Tool::Place(_)) && self.session.is_some()
        {
            return self.roof_settings(ui);
        }
        // a component tool shows its picks and parameters
        if self.comp_tool.is_some() && self.session.is_some() {
            return self.component_settings(ui);
        }
        // a foundation tool shows its sizes and acts on the selection
        if self.found_tool.is_some() && self.session.is_some() {
            return self.foundation_settings(ui);
        }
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
            return self.node_properties(ui);
        };
        let id = e.id;
        let (kind_key, icon) = kind_of(&e);
        let level_name = e
            .level
            .and_then(|lid| m.levels.get(&lid))
            .map(|lv| lv.name.clone())
            .unwrap_or_else(|| "—".into());
        // one row per load, in words: "point 20.00 kN at 2.500 m · local z" under its case
        let length = e.axis().map(|a| a.length());
        let mut loads: Vec<(String, String)> = m
            .member_loads
            .values()
            .filter(|ld| ld.element == id)
            .map(|ld| {
                (
                    ld.case.clone(),
                    app_api::report::member_load_text(ld, length, &f),
                )
            })
            .collect();
        // a column's base: its settlements and rotations (RFC 0008)
        if e.member_kind().is_some_and(|k| k.is_vertical())
            && let Some(base) = e.axis().map(|a| a.lower())
        {
            let tol = app_api::core_bim::Tolerance::default();
            for d in m
                .imposed_displacements
                .values()
                .filter(|d| d.position.approx_eq(&base, &tol))
            {
                let entity = app_api::core_bim::Entity::ImposedDisplacement(d.clone());
                if let Some((case, target, text)) = app_api::report::load_parts(m, &entity, &f) {
                    loads.push((case, format!("{target} · {text}")));
                }
            }
        }
        // a slab's or a wall's panel loads (RFC 0008), and a slab's whole-slab pressures
        for ld in m.panel_loads.values().filter(|ld| ld.element == id) {
            loads.push((ld.case.clone(), app_api::report::panel_load_text(ld, &f)));
        }
        if let Some(o) = e
            .ext
            .get(app_api::SLAB_LOADS_EXT)
            .and_then(|v| v.as_object())
        {
            for (case, q) in o.iter().filter_map(|(c, v)| v.as_f64().map(|q| (c, q))) {
                loads.push((
                    case.clone(),
                    tra(
                        l,
                        "report.slab_pressure",
                        &[("q", &f.quantity(Quantity::Pressure, q))],
                    ),
                ));
            }
        }
        loads.sort();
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
        // a connection or a component part: edit it in the component panel
        self.edit_component_buttons(ui, &e);
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let t = crate::theme::of(ui);

        let mut open_type = false;
        let mut assign = false;
        let mut open_panel: Option<Id> = None;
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
                // (the kind is in the header's subtitle)
                let fields = [
                    tr(l, "ui.props.mark"),
                    type_label.clone(),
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
                                            .desired_width(value_width(ui));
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
                            if e.member_kind().is_some() && filter.row(&cat, &fields[1]) {
                                label(ui, &fields[1]);
                                match &current_type {
                                    Some((current_id, current_name)) => {
                                        let mut picked = *current_id;
                                        // the type, and "…" for its properties
                                        if with_button(
                                            ui,
                                            "…",
                                            &tr(l, "ui.cmd.type_properties"),
                                            |ui, w| {
                                                egui::ComboBox::from_id_salt("elem-type")
                                                    .width(w)
                                                    .truncate()
                                                    .selected_text(current_name)
                                                    .show_ui(ui, |ui| {
                                                        for (tid, name) in &kind_types {
                                                            ui.selectable_value(
                                                                &mut picked,
                                                                *tid,
                                                                name,
                                                            );
                                                        }
                                                    });
                                            },
                                        ) {
                                            open_type = true;
                                        }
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
                                    }
                                    None => {
                                        ui.horizontal(|ui| {
                                            ui.label(
                                                RichText::new(tr(l, "ui.types.untyped"))
                                                    .italics()
                                                    .weak(),
                                            );
                                            if ui.small_button(tr(l, "ui.types.assign")).clicked() {
                                                assign = true;
                                            }
                                        });
                                    }
                                }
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
                                    // typed or searched here; the full catalog tree with "…"
                                    if with_button(
                                        ui,
                                        "…",
                                        &tr(l, "ui.pick.profile_title"),
                                        |ui, w| {
                                            super::super::dialog::section_combo(
                                                ui,
                                                "sec",
                                                w,
                                                &mut chosen,
                                                &profiles,
                                                &tr(l, "ui.form.search_profile"),
                                                &f,
                                            );
                                        },
                                    ) {
                                        self.profile_picker =
                                            Some(crate::app::windows::pickers::ProfilePicker::new(
                                                crate::app::windows::pickers::PickFor::Element(id),
                                                &now,
                                            ));
                                    }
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
                                    let (rb, rh) = pair(
                                        ui,
                                        egui::DragValue::new(&mut self.section_buf.1)
                                            .range(5.0..=300.0)
                                            .speed(1.0)
                                            .suffix(" cm"),
                                        egui::DragValue::new(&mut self.section_buf.2)
                                            .range(5.0..=300.0)
                                            .speed(1.0)
                                            .suffix(" cm"),
                                    );
                                    let done =
                                        |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                                    let (nb, nh) =
                                        (self.section_buf.1 / 100.0, self.section_buf.2 / 100.0);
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
                                }
                                None => value(ui, "—"),
                            }
                            ui.end_row();
                            // the section drawn to scale with its properties
                            if let Some(sec) = &section {
                                label(ui, "");
                                let w = value_width(ui);
                                crate::app::section_preview::section_sketch(ui, sec, &f, w);
                                ui.end_row();
                            }
                        }
                        if e.axis().is_some() && filter.row(&cat, &fields[1]) {
                            label(ui, &fields[1]);
                            {
                                if self.rot_buf.0 != Some(id) {
                                    self.rot_buf = (Some(id), e.rotation());
                                }
                                // the angle, and +90° to turn a quarter (as when placing)
                                let mut r = None;
                                let quarter = with_button(ui, "+90°", "+90°", |ui, w| {
                                    r = Some(
                                        ui.add_sized(
                                            [w, crate::theme::space::FIELD],
                                            egui::DragValue::new(&mut self.rot_buf.1)
                                                .range(0.0..=359.9)
                                                .speed(1.0)
                                                .max_decimals(1)
                                                .suffix("°"),
                                        ),
                                    );
                                });
                                let mut target = None;
                                if r.is_some_and(|r| r.drag_stopped() || r.lost_focus())
                                    && (self.rot_buf.1 - e.rotation()).abs() > 1e-9
                                {
                                    target = Some(self.rot_buf.1);
                                }
                                if quarter {
                                    target = Some((e.rotation() + 90.0) % 360.0);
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
                            }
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
                            // the ends as a small X / Y / Z table (unit in the header row)
                            let ends = [(1usize, 0), (2, 1)]
                                .into_iter()
                                .filter(|(k, _)| filter.row(&cat, &fields[*k]))
                                .collect::<Vec<_>>();
                            if !ends.is_empty() {
                                label(ui, &format!("({lu})"));
                                xyz(ui, |ui, i, w| {
                                    use crate::theme::scene::{AXIS_X, AXIS_Y, AXIS_Z};
                                    let (axis, col) =
                                        [("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)][i];
                                    ui.add_sized(
                                        [w, crate::theme::space::FIELD],
                                        egui::Label::new(RichText::new(axis).strong().color(col)),
                                    );
                                });
                                ui.end_row();
                            }
                            for (k, which) in ends {
                                label(ui, &fields[k]);
                                let pt = if which == 0 {
                                    &mut self.axis_buf.1
                                } else {
                                    &mut self.axis_buf.2
                                };
                                xyz(ui, |ui, i, w| {
                                    let mut x = pt[i] * lk;
                                    if ui
                                        .add_sized(
                                            [w, crate::theme::space::FIELD],
                                            egui::DragValue::new(&mut x)
                                                .speed(0.05)
                                                .max_decimals(3),
                                        )
                                        .changed()
                                    {
                                        pt[i] = x / lk;
                                    }
                                });
                                ui.end_row();
                            }
                            if (self.axis_buf.1, self.axis_buf.2) != (s0, e0) {
                                label(ui, "");
                                ui.horizontal(|ui| {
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
                                changed |= {
                                    let w = value_width(ui);
                                    release_combo(ui, "rel-start", l, &mut rel.start, w)
                                };
                                ui.end_row();
                            }
                            if filter.row(&cat, &fields[1]) {
                                label(ui, &fields[1]);
                                changed |= {
                                    let w = value_width(ui);
                                    release_combo(ui, "rel-end", l, &mut rel.end, w)
                                };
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
                    // the effective lengths only where a check reads them (RFC 0020, 5.5)
                    let channel =
                        app_api::PropertyResolver::resolve(&app_api::resolver::DomainResolver, &e)
                            .is_ok_and(|p| p.section.channel.is_some());
                    if e.material.family == MaterialFamily::Steel
                        && (filter.shows(&cat, &[&f_lb, "cb"])
                            || channel && filter.shows(&cat, &["KxLx", "KyLy", "KzLz"]))
                    {
                        category(ui, "design", &cat, false, filter.active(), |ui| {
                            let br = app_api::steel_domain::nbr8800::bracing(&e);
                            // a length in the user's unit; 0 stands for the member's length
                            let length = |ui: &mut Ui, name: &str, hint: &str, v: Option<f64>| {
                                label(ui, name);
                                let mut user = v.unwrap_or(0.0) * lk;
                                let r = number(
                                    ui,
                                    egui::DragValue::new(&mut user)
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
                                .on_hover_text(tr(l, hint));
                                ui.end_row();
                                (r, user / lk)
                            };
                            let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                            // (key, new value, value when the key is absent)
                            let mut set: Vec<(&str, f64, f64)> = vec![];
                            let (r, v) = length(ui, &f_lb, "ui.props.lb_hint", br.lb);
                            if done(&r) && (v - br.lb.unwrap_or(0.0)).abs() > 1e-9 {
                                set.push(("lb", v, 0.0));
                            }
                            let mut cb = br.cb.unwrap_or(1.0);
                            label(ui, "Cb");
                            let r = number(
                                ui,
                                egui::DragValue::new(&mut cb).range(1.0..=3.0).speed(0.01),
                            );
                            ui.end_row();
                            if done(&r) && (cb - br.cb.unwrap_or(1.0)).abs() > 1e-9 {
                                set.push(("cb", cb, 1.0));
                            }
                            if channel {
                                for (name, key, hint, old) in [
                                    ("KxLx", "kx_lx", "ui.props.kx_lx_hint", br.kx_lx),
                                    ("KyLy", "ky_ly", "ui.props.ky_ly_hint", br.ky_ly),
                                    ("KzLz", "kz_lz", "ui.props.kz_lz_hint", br.kz_lz),
                                ] {
                                    let (r, v) = length(ui, name, hint, old);
                                    if done(&r) && (v - old.unwrap_or(0.0)).abs() > 1e-9 {
                                        set.push((key, v, 0.0));
                                    }
                                }
                            }
                            if !set.is_empty() {
                                let ext = app_api::steel_domain::nbr8800::DESIGN_EXT;
                                let mut v = e
                                    .ext
                                    .get(ext)
                                    .and_then(|v| v.as_object().cloned())
                                    .unwrap_or_default();
                                for (key, new, absent) in set {
                                    if new == absent {
                                        v.remove(key);
                                    } else {
                                        v.insert(key.into(), new.into());
                                    }
                                }
                                cmds.push((
                                    tra(l, "ui.intent.bracing", &[("element", &e.label())]),
                                    Command::SetExtension {
                                        element: id.to_string(),
                                        key: ext.into(),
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
                                let lines: Vec<String> = spec
                                    .template
                                    .bolt_lines()
                                    .iter()
                                    .map(|(g, n)| {
                                        format!(
                                            "{} × ϕ{:.0} {}",
                                            n,
                                            g.bolt.diameter * 1000.0,
                                            g.bolt.standard
                                        )
                                    })
                                    .collect();
                                value(
                                    ui,
                                    if lines.is_empty() {
                                        "—".to_string()
                                    } else {
                                        lines.join(" + ")
                                    },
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
                                    .width(value_width(ui) - 24.0)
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

                // ---- roof (RFC 0015): how it spans, its slope and area, a load
                if let ElementKind::Roof { outline, span } = &e.kind {
                    let cat = tr(l, "ui.roof.title");
                    if filter.shows(&cat, &[]) {
                        category(ui, "roof", &cat, true, filter.active(), |ui| {
                            label(ui, &tr(l, "ui.roof.span"));
                            let current = super::SpanChoice::of(*span);
                            let mut chosen = current;
                            egui::ComboBox::from_id_salt("roof-span-props")
                                .width(value_width(ui))
                                .selected_text(match current {
                                    Some(c) => tr(
                                        l,
                                        super::SpanChoice::ALL
                                            .iter()
                                            .find(|x| x.0 == c)
                                            .map_or("", |x| x.1),
                                    ),
                                    None => tr(l, "ui.roof.span.custom"),
                                })
                                .show_ui(ui, |ui| {
                                    for (c, k) in super::SpanChoice::ALL {
                                        ui.selectable_value(&mut chosen, Some(c), tr(l, k));
                                    }
                                });
                            if chosen != current
                                && let Some(c) = chosen
                            {
                                cmds.push((
                                    tra(l, "ui.intent.roof_span", &[("element", &e.label())]),
                                    Command::SetRoof {
                                        element: id.to_string(),
                                        outline: None,
                                        span: Some(c.span()),
                                    },
                                ));
                            }
                            ui.end_row();
                            if let Some(plane) = app_api::core_bim::RoofPlane::of(outline) {
                                let plan: Vec<[f64; 2]> =
                                    outline.iter().map(|p| [p.x, p.y]).collect();
                                let n = plan.len();
                                let area = (0..n)
                                    .map(|i| {
                                        let (a, b) = (plan[i], plan[(i + 1) % n]);
                                        a[0] * b[1] - b[0] * a[1]
                                    })
                                    .sum::<f64>()
                                    .abs()
                                    / 2.0;
                                label(ui, &tr(l, "ui.roof.slope"));
                                value(
                                    ui,
                                    format!(
                                        "{}° · {} %",
                                        f.number(plane.slope().to_degrees(), 1),
                                        f.number(plane.gx.hypot(plane.gy) * 100.0, 1)
                                    ),
                                );
                                ui.end_row();
                                label(ui, &tr(l, "ui.roof.area"));
                                value(
                                    ui,
                                    tra(
                                        l,
                                        "ui.roof.area_value",
                                        &[
                                            ("area", &f.number(area * plane.stretch(), 2)),
                                            ("plan", &f.number(area, 2)),
                                        ],
                                    ),
                                );
                                ui.end_row();
                            }
                            label(ui, "");
                            if ui.button(tr(l, "ui.roof.add_load")).clicked() {
                                open_panel = Some(id);
                            }
                            ui.end_row();
                        });
                    }
                }

                // ---- loads
                let cat = tr(l, "ui.props.loads");
                if (e.axis().is_some()
                    || matches!(e.kind, ElementKind::Slab { .. } | ElementKind::Roof { .. }))
                    && filter.shows(&cat, &[])
                {
                    category(ui, "loads", &cat, false, filter.active(), |ui| {
                        if loads.is_empty() {
                            label(ui, "");
                            ui.label(RichText::new(tr(l, "ui.props.no_loads")).small().weak());
                            ui.end_row();
                        }
                        for (case, text) in &loads {
                            label(ui, case);
                            value(ui, text.clone());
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
                                        Command::uniform_load(
                                            &id.to_string(),
                                            &self.load_buf.0,
                                            q,
                                            Default::default(),
                                        ),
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
        if let Some(id) = open_panel {
            self.open_panel_form(id);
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

impl StructureApp {
    /// Nothing selected: the project tree's current object (a level, a grid line or a load
    /// case), or the project when there is none or it is gone.
    fn node_properties(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        match self.tree_node.clone() {
            TreeNode::Level(id) if m.levels.contains_key(&id) => self.level_properties(ui, id),
            TreeNode::Grid(id) if m.grids.contains_key(&id) => self.grid_properties(ui, id),
            TreeNode::LoadCase(c) if m.load_cases.contains_key(&c) => self.case_properties(ui, &c),
            TreeNode::Underlay(id) if m.underlays.contains_key(&id) => {
                self.underlay_properties(ui, id)
            }
            TreeNode::Annotation(id) if m.annotations.contains_key(&id) => {
                self.annotation_properties(ui, id)
            }
            TreeNode::SheetItem(id, item)
                if m.sheets
                    .get(&id)
                    .is_some_and(|s| s.items.iter().any(|i| i.id == item)) =>
            {
                self.sheet_item_properties(ui, id, item)
            }
            TreeNode::Sheet(id) | TreeNode::SheetItem(id, _) if m.sheets.contains_key(&id) => {
                self.sheet_properties(ui, id)
            }
            _ => self.project_properties(ui),
        }
    }

    /// A level: name, elevation and height up to the next level, edited in place.
    fn level_properties(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        let (lu, lk) = self.unit(Quantity::Length);
        let lu = lu.to_string();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(lv) = m.levels.get(&id).cloned() else {
            return;
        };
        let mut sorted: Vec<_> = m.levels.values().map(|x| x.elevation).collect();
        sorted.sort_by(f64::total_cmp);
        let below = sorted.iter().copied().rfind(|e| *e < lv.elevation);
        let above = sorted.iter().copied().find(|e| *e > lv.elevation);
        let n_elements = m.elements.values().filter(|e| e.level == Some(id)).count();
        if self.level_buf.0 != Some(id) {
            self.level_buf = (
                Some(id),
                lv.name.clone(),
                lv.elevation * lk,
                above.map_or(0.0, |a| (a - lv.elevation) * lk),
            );
        }
        let f = self.fmt();
        self.props_header(
            ui,
            Icon::Level,
            &lv.name,
            &format!(
                "{} · {}",
                tr(l, "ui.props.level"),
                f.quantity(Quantity::Length, lv.elevation)
            ),
            "",
        );
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut cmd: Option<Command> = None;
        let mut act: Option<Action> = None;
        let mut go: Option<ViewKind> = None;
        // levels must stay apart; the command refuses anything else and says why
        const GAP: f64 = 0.01;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = tr(l, "ui.props.cat.identity");
                let f_name = tr(l, "ui.props.name");
                if filter.shows(&cat, &[&f_name]) {
                    category(ui, "level-identity", &cat, true, filter.active(), |ui| {
                        label(ui, &f_name);
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.level_buf.1)
                                .desired_width(value_width(ui)),
                        );
                        let n = self.level_buf.1.trim().to_string();
                        if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                            self.level_buf.1 = lv.name.clone();
                            r.surrender_focus();
                        } else if r.lost_focus() && !n.is_empty() && n != lv.name {
                            cmd = Some(Command::SetLevel {
                                level: id.to_string(),
                                name: Some(n),
                                elevation: None,
                                height: None,
                            });
                        }
                        ui.end_row();
                    });
                }
                let cat = tr(l, "ui.props.cat.geometry");
                let (f_elev, f_height) = (tr(l, "ui.props.elevation"), tr(l, "ui.levels.height"));
                if filter.shows(&cat, &[&f_elev, &f_height]) {
                    category(ui, "level-geometry", &cat, true, filter.active(), |ui| {
                        if filter.row(&cat, &f_elev) {
                            label(ui, &f_elev);
                            let lo = below.map_or(-1e6, |b| b + GAP) * lk;
                            let hi = above.map_or(1e6, |a| a - GAP) * lk;
                            let r = number(
                                ui,
                                egui::DragValue::new(&mut self.level_buf.2)
                                    .range(lo..=hi)
                                    .speed(0.01 * lk)
                                    .suffix(format!(" {lu}")),
                            );
                            if (r.drag_stopped() || r.lost_focus())
                                && (self.level_buf.2 / lk - lv.elevation).abs() > 1e-9
                            {
                                cmd = Some(Command::SetLevel {
                                    level: id.to_string(),
                                    name: None,
                                    elevation: Some(self.level_buf.2 / lk),
                                    height: None,
                                });
                            }
                            ui.end_row();
                        }
                        if let Some(a) = above
                            && filter.row(&cat, &f_height)
                        {
                            label(ui, &f_height);
                            let r = number(
                                ui,
                                egui::DragValue::new(&mut self.level_buf.3)
                                    .range(GAP * lk..=1e6)
                                    .speed(0.01 * lk)
                                    .suffix(format!(" {lu}")),
                            );
                            if (r.drag_stopped() || r.lost_focus())
                                && (self.level_buf.3 / lk - (a - lv.elevation)).abs() > 1e-9
                            {
                                cmd = Some(Command::SetLevel {
                                    level: id.to_string(),
                                    name: None,
                                    elevation: None,
                                    height: Some(self.level_buf.3 / lk),
                                });
                            }
                            ui.end_row();
                        }
                    });
                }
                let cat = tr(l, "ui.props.cat.contents");
                let f_el = tr(l, "ui.tree.elements");
                if filter.shows(&cat, &[&f_el]) {
                    category(ui, "level-contents", &cat, true, filter.active(), |ui| {
                        label(ui, &f_el);
                        value(ui, n_elements.to_string());
                        ui.end_row();
                    });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(l, "ui.menu.open_plan")).clicked() {
                        go = Some(ViewKind::Plan(id));
                    }
                    if ui.button(tr(l, "ui.rb.level")).clicked() {
                        act = Some(Action::Level);
                    }
                });
            });
        if let Some(c) = cmd {
            let intent = tra(l, "ui.intent.level_edit", &[("name", &lv.name)]);
            // the fields read the model again next frame
            self.level_buf.0 = None;
            self.run(&intent, vec![c]);
        }
        if let Some(k) = go {
            self.set_view(k);
        }
        if let Some(a) = act {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, a);
        }
    }

    /// A grid line: name, direction and position; edited in the Axes window.
    fn grid_properties(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        let Some(s) = &self.session else { return };
        let Some(g) = s.model().grids.get(&id).cloned() else {
            return;
        };
        let f = self.fmt();
        let axis = match g.direction {
            GridDirection::X => "X",
            GridDirection::Y => "Y",
        };
        let title = tra(l, "ui.tree.axis", &[("name", &g.name)]);
        let position = format!("{axis} = {}", f.quantity(Quantity::Length, g.offset));
        self.props_header(ui, Icon::Axes, &title, &position, "");
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut act: Option<Action> = None;
        let mut go: Option<ViewKind> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = tr(l, "ui.props.cat.identity");
                let rows = [
                    (tr(l, "ui.props.name"), g.name.clone()),
                    (tr(l, "ui.props.direction"), axis.to_string()),
                    (tr(l, "ui.props.position"), position.clone()),
                ];
                let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
                if filter.shows(&cat, &names) {
                    category(ui, "grid-identity", &cat, true, filter.active(), |ui| {
                        for (k, v) in &rows {
                            if filter.row(&cat, k) {
                                label(ui, k);
                                value(ui, v.clone());
                                ui.end_row();
                            }
                        }
                    });
                }
                ui.add_space(6.0);
                hint_card(ui, &tr(l, "ui.props.grid_hint"));
                ui.horizontal_wrapped(|ui| {
                    if ui.button(tr(l, "ui.menu.open_elevation")).clicked() {
                        go = Some(ViewKind::Elevation(id));
                    }
                    if ui.button(tr(l, "ui.rb.axes")).clicked() {
                        act = Some(Action::Grids);
                    }
                });
            });
        if let Some(k) = go {
            self.set_view(k);
        }
        if let Some(a) = act {
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, a);
        }
    }

    /// A load case: nature, description, NBR 8681 category and how many loads it holds.
    fn case_properties(&mut self, ui: &mut Ui, case: &str) {
        let l = self.locale;
        let editable = self.nbr8681();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(c) = m.load_cases.get(case).cloned() else {
            return;
        };
        let n = m.member_loads.values().filter(|ld| ld.case == c.id).count()
            + m.nodal_loads.values().filter(|ld| ld.case == c.id).count()
            + m.panel_loads.values().filter(|ld| ld.case == c.id).count();
        let nature = tr(l, &format!("ui.nature.{}", c.nature.id()));
        self.props_header(ui, Icon::Load, &c.id, &nature, &c.description);
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut edit = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = tr(l, "ui.props.cat.identity");
                let mut rows = vec![
                    (tr(l, "ui.props.name"), c.id.clone()),
                    (tr(l, "report.nature"), nature.clone()),
                ];
                if !c.description.is_empty() {
                    rows.push((tr(l, "ui.props.description"), c.description.clone()));
                }
                if let Some(cat) = c.category {
                    rows.push((tr(l, "ui.case.category"), format!("{cat:?}")));
                }
                if let Some(g) = &c.exclusive_group {
                    rows.push((tr(l, "load_case.exclusive_group"), g.clone()));
                }
                rows.push((tr(l, "ui.props.loads"), n.to_string()));
                let names: Vec<&str> = rows.iter().map(|r| r.0.as_str()).collect();
                if filter.shows(&cat, &names) {
                    category(ui, "case-identity", &cat, true, filter.active(), |ui| {
                        for (k, v) in &rows {
                            if filter.row(&cat, k) {
                                label(ui, k);
                                value(ui, v.clone());
                                ui.end_row();
                            }
                        }
                    });
                }
                if editable {
                    ui.add_space(6.0);
                    if ui.button(tr(l, "ui.case.edit")).clicked() {
                        edit = true;
                    }
                }
            });
        if edit {
            self.open_case_edit(case);
        }
    }

    /// An annotation: its fields, what a dimension measures, what each point is on, and
    /// *Reattach* for the loose ones.
    fn annotation_properties(&mut self, ui: &mut Ui, id: Id) {
        use super::super::annotations::{anchor_name, direction_key, kind_of, state_key};
        use app_api::core_bim::annotation::{TEXT_HEIGHTS, resolve_anchor};
        use app_api::core_bim::{
            AnnotationKind as K, AnnotationState, DimensionDirection, TagField, ViewRef,
        };
        let l = self.locale;
        let t = crate::theme::of(ui);
        let (lu, lk) = self.unit(Quantity::Length);
        let lu = format!(" {lu}");
        let fmt = self.fmt();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(a) = m.annotations.get(&id).cloned() else {
            return;
        };
        let state = a.state(m);
        let text = app_api::annotation_text(m, &a, &fmt);
        let view = match a.view {
            ViewRef::Plan(v) => m.levels.get(&v).map(|v| {
                let plan = tr(l, "ui.rb.plan");
                format!("{plan} {}", v.name)
            }),
            ViewRef::Elevation(v) => m.grids.get(&v).map(|v| {
                let elevation = tr(l, "ui.rb.elevation");
                format!("{elevation} {}", v.name)
            }),
        }
        .unwrap_or("—".into());
        let element = match &a.kind {
            K::Tag { element, .. } => Some(
                m.elements
                    .get(element)
                    .map_or("—".to_string(), |e| e.label()),
            ),
            _ => None,
        };
        // what each point is on, and whether it can be attached again
        let mut points: Vec<(String, bool)> = a
            .anchors()
            .into_iter()
            .map(|p| {
                let loose = resolve_anchor(m, a.view, p).1 == AnnotationState::Loose;
                let name = if loose {
                    tr(l, "ui.note.state.loose")
                } else {
                    anchor_name(m, l, p)
                };
                (name, loose)
            })
            .collect();
        if let (K::Tag { .. }, AnnotationState::Loose) = (&a.kind, state) {
            points.push((tr(l, "ui.note.state.loose"), true));
        }
        let has_view = app_api::core_bim::ViewPlane::of(m, a.view).is_some();
        let key = (id, m.revision);
        if self.note_buf.0 != Some(key) {
            let (text, v) = match &a.kind {
                K::Dimension { offset, .. } => (String::new(), [*offset, 0.0]),
                K::Text { at, text, .. } => (text.clone(), *at),
                K::Tag { offset, .. } => (String::new(), *offset),
            };
            self.note_buf = (Some(key), text, [v[0] * lk, v[1] * lk, a.text_height]);
        }
        let (kind, icon) = kind_of(&a);
        let kind = tr(l, kind);
        let title = element
            .clone()
            .or_else(|| text.lines().next().map(str::to_string))
            .unwrap_or_default();
        self.props_header(ui, icon, &title, &format!("{kind} · {view}"), "");
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut after = a.clone();
        let mut reattach: Option<usize> = None;
        let mut delete = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let cat = kind.clone();
                let f: Vec<String> = [
                    "ui.note.value",
                    "ui.note.content",
                    "ui.note.element",
                    "ui.note.direction",
                    "ui.note.offset",
                    "ui.note.position",
                    "ui.note.fields",
                    "ui.note.leader",
                    "ui.note.text_height",
                ]
                .map(|k| tr(l, k))
                .to_vec();
                let names: Vec<&str> = f.iter().map(String::as_str).collect();
                if filter.shows(&cat, &names) {
                    category(ui, "note-fields", &cat, true, filter.active(), |ui| {
                        let step = 0.05 * lk;
                        let done = |r: &egui::Response| r.drag_stopped() || r.lost_focus();
                        match &mut after.kind {
                            K::Dimension {
                                direction, offset, ..
                            } => {
                                if filter.row(&cat, &f[0]) {
                                    label(ui, &f[0]);
                                    value(ui, text.clone());
                                    ui.end_row();
                                }
                                if filter.row(&cat, &f[3]) {
                                    label(ui, &f[3]);
                                    egui::ComboBox::from_id_salt("note-direction")
                                        .width(value_width(ui))
                                        .selected_text(tr(l, direction_key(*direction)))
                                        .show_ui(ui, |ui| {
                                            for d in [
                                                DimensionDirection::Aligned,
                                                DimensionDirection::Horizontal,
                                                DimensionDirection::Vertical,
                                            ] {
                                                ui.selectable_value(
                                                    direction,
                                                    d,
                                                    tr(l, direction_key(d)),
                                                );
                                            }
                                        });
                                    ui.end_row();
                                }
                                if filter.row(&cat, &f[4]) {
                                    label(ui, &f[4]);
                                    let r = number(ui, metres(&mut self.note_buf.2[0], step, &lu));
                                    let v = self.note_buf.2[0] / lk;
                                    if done(&r) && (v - *offset).abs() > 1e-6 {
                                        *offset = v;
                                    }
                                    ui.end_row();
                                }
                            }
                            K::Text { at, text, leader } => {
                                if filter.row(&cat, &f[1]) {
                                    label(ui, &f[1]);
                                    let r = ui.add(
                                        egui::TextEdit::multiline(&mut self.note_buf.1)
                                            .desired_rows(3)
                                            .desired_width(value_width(ui)),
                                    );
                                    let n = self.note_buf.1.trim_end();
                                    if r.lost_focus() && !n.trim().is_empty() && n != text {
                                        *text = n.to_string();
                                    }
                                    ui.end_row();
                                }
                                if filter.row(&cat, &f[5]) {
                                    let mut left = false;
                                    for (i, axis) in ["X", "Y"].into_iter().enumerate() {
                                        label(ui, &format!("{} {axis}", f[5]));
                                        let r =
                                            number(ui, metres(&mut self.note_buf.2[i], step, &lu));
                                        left |= done(&r);
                                        ui.end_row();
                                    }
                                    let v = [self.note_buf.2[0] / lk, self.note_buf.2[1] / lk];
                                    if left && apart(v, *at) {
                                        *at = v;
                                    }
                                }
                                if leader.is_some() && filter.row(&cat, &f[7]) {
                                    label(ui, &f[7]);
                                    let mut on = true;
                                    if ui.checkbox(&mut on, "").changed() {
                                        *leader = None;
                                    }
                                    ui.end_row();
                                }
                            }
                            K::Tag {
                                offset,
                                fields,
                                leader,
                                ..
                            } => {
                                if filter.row(&cat, &f[2]) {
                                    label(ui, &f[2]);
                                    value(ui, element.clone().unwrap_or_default());
                                    ui.end_row();
                                }
                                if filter.row(&cat, &f[6]) {
                                    label(ui, &f[6]);
                                    ui.vertical(|ui| {
                                        for (field, key) in TagField::ALL.into_iter().zip([
                                            "ui.props.name",
                                            "ui.props.section",
                                            "ui.props.material",
                                        ]) {
                                            let mut on = fields.contains(&field);
                                            // a tag shows at least one
                                            let only = on && fields.len() == 1;
                                            let r = ui.add_enabled(
                                                !only,
                                                egui::Checkbox::new(&mut on, tr(l, key)),
                                            );
                                            if r.changed() {
                                                *fields = TagField::ALL
                                                    .into_iter()
                                                    .filter(|x| {
                                                        if *x == field {
                                                            on
                                                        } else {
                                                            fields.contains(x)
                                                        }
                                                    })
                                                    .collect();
                                            }
                                        }
                                    });
                                    ui.end_row();
                                }
                                if filter.row(&cat, &f[4]) {
                                    let mut left = false;
                                    for (i, axis) in ["X", "Y"].into_iter().enumerate() {
                                        label(ui, &format!("{} {axis}", f[4]));
                                        let r =
                                            number(ui, metres(&mut self.note_buf.2[i], step, &lu));
                                        left |= done(&r);
                                        ui.end_row();
                                    }
                                    let v = [self.note_buf.2[0] / lk, self.note_buf.2[1] / lk];
                                    if left && apart(v, *offset) {
                                        *offset = v;
                                    }
                                }
                                if filter.row(&cat, &f[7]) {
                                    label(ui, &f[7]);
                                    ui.checkbox(leader, "");
                                    ui.end_row();
                                }
                            }
                        }
                        if filter.row(&cat, &f[8]) {
                            label(ui, &f[8]);
                            let r = number(
                                ui,
                                egui::DragValue::new(&mut self.note_buf.2[2])
                                    .range(TEXT_HEIGHTS)
                                    .speed(0.1)
                                    .max_decimals(2)
                                    .suffix(" mm"),
                            );
                            let v = self.note_buf.2[2];
                            if done(&r) && (v - after.text_height).abs() > 1e-6 {
                                after.text_height = v;
                            }
                            ui.end_row();
                        }
                    });
                }
                let cat = tr(l, "ui.note.attachment");
                let f_state = tr(l, "ui.note.state");
                if filter.shows(&cat, &[&f_state]) {
                    category(ui, "note-points", &cat, true, filter.active(), |ui| {
                        label(ui, &f_state);
                        let loose = state == AnnotationState::Loose;
                        let color = if loose { t.warn } else { t.text };
                        ui.label(RichText::new(tr(l, state_key(state))).color(color));
                        ui.end_row();
                        for (i, (name, loose)) in points.iter().enumerate() {
                            let n = match &a.kind {
                                K::Dimension { .. } => {
                                    tra(l, "ui.note.point", &[("n", &(i + 1).to_string())])
                                }
                                K::Text { .. } => tr(l, "ui.note.leader"),
                                K::Tag { .. } => tr(l, "ui.note.element"),
                            };
                            label(ui, &n);
                            if !loose {
                                value(ui, name.clone());
                            } else if ui
                                .add_enabled(has_view, egui::Button::new(tr(l, "ui.note.reattach")))
                                .on_hover_text(tr(l, "ui.note.hint.reattach"))
                                .clicked()
                            {
                                reattach = Some(i);
                            }
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(6.0);
                delete = ui.button(tr(l, "ui.note.delete")).clicked();
            });
        if delete {
            return self.delete_annotation(id);
        }
        if let Some(i) = reattach {
            return self.start_reattach(id, i);
        }
        if let Some(cmd) = crate::annot2d::edit(&a, &after) {
            // the fields read the model again next frame, also when the edit is refused
            self.note_buf.0 = None;
            self.edit_annotation(cmd);
        }
    }

    /// A reference drawing: name, level, file, units, placement, opacity, layers; and the
    /// align, reload and delete commands.
    fn underlay_properties(&mut self, ui: &mut Ui, id: Id) {
        use super::underlays::{Patch as P, UNITS, unit_name};
        let l = self.locale;
        let (lu, lk) = self.unit(Quantity::Length);
        let lu = lu.to_string();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(u) = m.underlays.get(&id).cloned() else {
            return;
        };
        let mut levels: Vec<(Id, String)> = m
            .levels
            .values()
            .map(|lv| (lv.id, lv.name.clone()))
            .collect();
        levels.sort_by(|a, b| a.1.cmp(&b.1));
        let level_name = m
            .levels
            .get(&u.level)
            .map_or("—".to_string(), |lv| lv.name.clone());
        if self.underlay_buf.0 != Some(id) {
            self.underlay_buf = (
                Some(id),
                u.name.clone(),
                [u.offset[0] * lk, u.offset[1] * lk, u.rotation],
            );
        }
        self.props_header(
            ui,
            Icon::PlanView,
            &u.name,
            &format!("{} · {level_name}", tr(l, "ui.underlay.kind")),
            &u.source,
        );
        let filter = Filter(self.props_filter.trim().to_lowercase());
        let mut change: Option<P> = None;
        let mut act: Option<u8> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // ---- identity: name, level, file, format, units
                let cat = tr(l, "ui.props.cat.identity");
                let f = [
                    tr(l, "ui.props.name"),
                    tr(l, "ui.props.level"),
                    tr(l, "ui.underlay.source"),
                    tr(l, "ui.underlay.format"),
                    tr(l, "ui.underlay.units"),
                    tr(l, "ui.underlay.primitives"),
                ];
                let names: Vec<&str> = f.iter().map(String::as_str).collect();
                if filter.shows(&cat, &names) {
                    category(ui, "underlay-identity", &cat, true, filter.active(), |ui| {
                        if filter.row(&cat, &f[0]) {
                            label(ui, &f[0]);
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.underlay_buf.1)
                                    .desired_width(value_width(ui)),
                            );
                            let n = self.underlay_buf.1.trim().to_string();
                            if r.has_focus() && ui.input(|i| i.key_pressed(Key::Escape)) {
                                self.underlay_buf.1 = u.name.clone();
                                r.surrender_focus();
                            } else if r.lost_focus() && !n.is_empty() && n != u.name {
                                change = Some(P {
                                    name: Some(n),
                                    ..Default::default()
                                });
                            }
                            ui.end_row();
                        }
                        if filter.row(&cat, &f[1]) {
                            label(ui, &f[1]);
                            egui::ComboBox::from_id_salt("underlay-level")
                                .width(value_width(ui))
                                .selected_text(&level_name)
                                .show_ui(ui, |ui| {
                                    for (lid, name) in &levels {
                                        if ui.selectable_label(*lid == u.level, name).clicked()
                                            && *lid != u.level
                                        {
                                            change = Some(P {
                                                level: Some(lid.to_string()),
                                                ..Default::default()
                                            });
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                        if filter.row(&cat, &f[2]) {
                            label(ui, &f[2]);
                            let file = std::path::Path::new(&u.source)
                                .file_name()
                                .map_or(u.source.clone(), |n| n.to_string_lossy().to_string());
                            ui.add(egui::Label::new(file).truncate())
                                .on_hover_text(&u.source);
                            ui.end_row();
                        }
                        if filter.row(&cat, &f[3]) {
                            label(ui, &f[3]);
                            value(ui, u.format.to_uppercase());
                            ui.end_row();
                        }
                        if filter.row(&cat, &f[4]) {
                            label(ui, &f[4]);
                            // new units scale the geometry about the drawing's origin
                            egui::ComboBox::from_id_salt("underlay-units")
                                .width(value_width(ui))
                                .selected_text(unit_name(u.unit_scale))
                                .show_ui(ui, |ui| {
                                    for (k, name) in UNITS {
                                        let on = (k - u.unit_scale).abs() < 1e-12;
                                        if ui.selectable_label(on, name).clicked() && !on {
                                            let r = k / u.unit_scale;
                                            let mut layers = u.layers.clone();
                                            for layer in &mut layers {
                                                for p in layer.polylines.iter_mut().flatten() {
                                                    *p = [p[0] * r, p[1] * r];
                                                }
                                                for t in &mut layer.texts {
                                                    t.at = [t.at[0] * r, t.at[1] * r];
                                                    t.height *= r;
                                                }
                                            }
                                            change = Some(P {
                                                unit_scale: Some(k),
                                                layers: Some(layers),
                                                ..Default::default()
                                            });
                                        }
                                    }
                                });
                            ui.end_row();
                        }
                        if filter.row(&cat, &f[5]) {
                            label(ui, &f[5]);
                            value(ui, u.primitive_count().to_string());
                            ui.end_row();
                        }
                    });
                }
                // ---- placement: origin, rotation, opacity, shown, locked
                let cat = tr(l, "ui.underlay.cat.placement");
                let f = [
                    tr(l, "ui.underlay.offset_x"),
                    tr(l, "ui.underlay.offset_y"),
                    tr(l, "ui.underlay.rotation"),
                    tr(l, "ui.underlay.opacity"),
                    tr(l, "ui.underlay.visible"),
                    tr(l, "ui.underlay.locked"),
                ];
                let names: Vec<&str> = f.iter().map(String::as_str).collect();
                if filter.shows(&cat, &names) {
                    category(
                        ui,
                        "underlay-placement",
                        &cat,
                        true,
                        filter.active(),
                        |ui| {
                            for (k, field) in f.iter().take(3).enumerate() {
                                if !filter.row(&cat, field) {
                                    continue;
                                }
                                label(ui, field);
                                let (suffix, speed) = if k == 2 {
                                    ("°".to_string(), 0.5)
                                } else {
                                    (format!(" {lu}"), 0.05 * lk)
                                };
                                let r = number(
                                    ui,
                                    egui::DragValue::new(&mut self.underlay_buf.2[k])
                                        .speed(speed)
                                        .suffix(suffix),
                                );
                                if r.drag_stopped() || r.lost_focus() {
                                    let b = self.underlay_buf.2;
                                    let offset = [b[0] / lk, b[1] / lk];
                                    if (offset[0] - u.offset[0]).abs() > 1e-9
                                        || (offset[1] - u.offset[1]).abs() > 1e-9
                                    {
                                        change = Some(P {
                                            offset: Some(offset),
                                            ..Default::default()
                                        });
                                    } else if (b[2] - u.rotation).abs() > 1e-9 {
                                        change = Some(P {
                                            rotation: Some(b[2]),
                                            ..Default::default()
                                        });
                                    }
                                }
                                ui.end_row();
                            }
                            if filter.row(&cat, &f[3]) {
                                label(ui, &f[3]);
                                let mut o = u.opacity;
                                let r = ui.add(
                                    egui::Slider::new(&mut o, 0.05..=1.0)
                                        .custom_formatter(|v, _| format!("{:.0} %", v * 100.0)),
                                );
                                if (r.drag_stopped() || (r.changed() && !r.dragged()))
                                    && (o - u.opacity).abs() > 1e-6
                                {
                                    change = Some(P {
                                        opacity: Some(o),
                                        ..Default::default()
                                    });
                                }
                                ui.end_row();
                            }
                            for (k, on) in [(4, u.visible), (5, u.locked)] {
                                if !filter.row(&cat, &f[k]) {
                                    continue;
                                }
                                label(ui, &f[k]);
                                let mut v = on;
                                if ui.checkbox(&mut v, "").changed() {
                                    change = Some(if k == 4 {
                                        P {
                                            visible: Some(v),
                                            ..Default::default()
                                        }
                                    } else {
                                        P {
                                            locked: Some(v),
                                            ..Default::default()
                                        }
                                    });
                                }
                                ui.end_row();
                            }
                        },
                    );
                }
                // ---- layers: shown or hidden one by one
                let cat = tr(l, "ui.underlay.layers");
                let layer_names: Vec<&str> = u.layers.iter().map(|x| x.name.as_str()).collect();
                if filter.shows(&cat, &layer_names) {
                    category(ui, "underlay-layers", &cat, false, filter.active(), |ui| {
                        for layer in &u.layers {
                            if !filter.row(&cat, &layer.name) {
                                continue;
                            }
                            let mut v = layer.visible;
                            let text = match layer.color {
                                Some([r, g, b]) => RichText::new(&layer.name)
                                    .color(egui::Color32::from_rgb(r, g, b)),
                                None => RichText::new(&layer.name),
                            };
                            if ui.checkbox(&mut v, text).changed() {
                                change = Some(P {
                                    layers_visible: [(layer.name.clone(), v)].into(),
                                    ..Default::default()
                                });
                            }
                            value(ui, (layer.polylines.len() + layer.texts.len()).to_string());
                            ui.end_row();
                        }
                    });
                }
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(!u.locked, egui::Button::new(tr(l, "ui.underlay.align")))
                        .on_hover_text(tr(l, "ui.underlay.align_hint"))
                        .clicked()
                    {
                        act = Some(0);
                    }
                    if ui.button(tr(l, "ui.underlay.reload")).clicked() {
                        act = Some(1);
                    }
                    if ui.button(tr(l, "ui.underlay.delete")).clicked() {
                        act = Some(2);
                    }
                });
            });
        if let Some(c) = change {
            // the fields read the model again next frame
            self.underlay_buf.0 = None;
            self.edit_underlay(id, c.cmd(id));
        }
        match act {
            Some(0) => self.start_align(id),
            Some(1) => self.reload_underlay(id),
            Some(2) => self.delete_underlay(id),
            _ => {}
        }
    }
}
