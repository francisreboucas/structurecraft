use super::*;

impl StructureApp {
    /// Views panel: the 3D view, a plan per level and an elevation per grid line.
    pub(crate) fn views_panel(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let mut go = None;
        ui.vertical(|ui| {
            if ui
                .selectable_label(self.view_kind == ViewKind::ThreeD, "3D")
                .clicked()
            {
                go = Some(ViewKind::ThreeD);
            }
            let mut levels: Vec<_> = m.levels.values().collect();
            levels.sort_by(|a, b| b.elevation.total_cmp(&a.elevation));
            egui::CollapsingHeader::new(tr(self.locale, "ui.tree.plans"))
                .id_salt("plans")
                .default_open(true)
                .show(ui, |ui| {
                    for l in levels {
                        let k = ViewKind::Plan(l.id);
                        if ui.selectable_label(self.view_kind == k, &l.name).clicked() {
                            go = Some(k);
                        }
                    }
                });
            egui::CollapsingHeader::new(tr(self.locale, "ui.tree.elevations"))
                .id_salt("elevations")
                .default_open(false)
                .show(ui, |ui| {
                    if m.grids.is_empty() {
                        ui.weak(tr(self.locale, "ui.tree.no_grids"));
                    }
                    for d in [GridDirection::X, GridDirection::Y] {
                        for g in m.grid_lines(d) {
                            let k = ViewKind::Elevation(g.id);
                            let label = tra(self.locale, "ui.tree.axis", &[("name", &g.name)]);
                            if ui.selectable_label(self.view_kind == k, label).clicked() {
                                go = Some(k);
                            }
                        }
                    }
                });
        });
        if let Some(k) = go {
            self.set_view(k);
        }
    }

    /// Project navigator: the model's elements grouped by level, kind, section or check
    /// status, with a visibility eye per row and per group. Click selects (Ctrl toggles, Shift
    /// selects a range), double click zooms to it; with the pointer over the panel, ↑/↓ move the
    /// selection, Enter zooms, Space hides or shows, F2 renames and Ctrl+F searches.
    pub(crate) fn navigator(&mut self, ui: &mut Ui) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let l = self.locale;
        let t = crate::theme::of(ui);
        let f = self.fmt();

        // ---- toolbar: search + group by
        let hovered = ui.ui_contains_pointer();
        let search_id = egui::Id::new("navigator-search");
        if hovered && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            ui.memory_mut(|mem| mem.request_focus(search_id));
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let combo_w = 104.0;
            ui.add(
                egui::TextEdit::singleline(&mut self.tree_filter)
                    .id(search_id)
                    .hint_text(tr(l, "ui.tree.filter"))
                    .desired_width(ui.available_width() - combo_w - 4.0),
            )
            .on_hover_text(tr(l, "ui.tree.filter_tip"));
            egui::ComboBox::from_id_salt("nav-group")
                .width(combo_w)
                .selected_text(tr(l, self.nav_group.label()))
                .show_ui(ui, |ui| {
                    for g in NavGroup::ALL {
                        ui.selectable_value(&mut self.nav_group, g, tr(l, g.label()));
                    }
                })
                .response
                .on_hover_text(tr(l, "ui.tree.group_by"));
        });
        ui.add_space(6.0);

        // ---- groups
        let filter = self.tree_filter.trim().to_lowercase();
        let status_of = |id: &Id| -> u8 {
            let ratio = self.utilization.get(id).copied();
            if self.errors.contains(id) || ratio.is_some_and(|u| u > 1.0) {
                0
            } else if ratio.is_some_and(|u| u > 0.9) {
                1
            } else if ratio.is_some() {
                2
            } else {
                3
            }
        };
        // (name, muted detail, elements, key)
        let mut groups: Vec<(String, String, Vec<&app_api::core_bim::Element>, GroupKey)> =
            Vec::new();
        let matches = |e: &app_api::core_bim::Element| {
            filter.is_empty()
                || e.label().to_lowercase().contains(&filter)
                || e.section()
                    .is_some_and(|s| s.to_string().to_lowercase().contains(&filter))
        };
        let elements: Vec<_> = m.elements.values().filter(|e| matches(e)).collect();
        match self.nav_group {
            NavGroup::Level => {
                let mut levels: Vec<_> = m.levels.values().collect();
                levels.sort_by(|a, b| b.elevation.total_cmp(&a.elevation));
                for lv in levels {
                    let items: Vec<_> = elements
                        .iter()
                        .copied()
                        .filter(|e| e.level == Some(lv.id))
                        .collect();
                    groups.push((
                        lv.name.clone(),
                        f.quantity(Quantity::Length, lv.elevation),
                        items,
                        GroupKey::Level(Some(lv.id)),
                    ));
                }
                let loose: Vec<_> = elements
                    .iter()
                    .copied()
                    .filter(|e| e.level.is_none())
                    .collect();
                if !loose.is_empty() {
                    groups.push((
                        tr(l, "ui.tree.no_level"),
                        String::new(),
                        loose,
                        GroupKey::Level(None),
                    ));
                }
            }
            NavGroup::Kind => {
                let mut by: BTreeMap<&str, Vec<_>> = BTreeMap::new();
                for e in &elements {
                    by.entry(kind_key(e)).or_default().push(*e);
                }
                for (k, items) in by {
                    groups.push((
                        tr(l, k),
                        String::new(),
                        items,
                        GroupKey::Other(k.to_string()),
                    ));
                }
            }
            NavGroup::Section => {
                let mut by: BTreeMap<String, Vec<_>> = BTreeMap::new();
                for e in &elements {
                    let k = e.section().map_or("—".to_string(), |s| s.to_string());
                    by.entry(k).or_default().push(*e);
                }
                for (k, items) in by {
                    groups.push((k.clone(), String::new(), items, GroupKey::Other(k)));
                }
            }
            NavGroup::Status => {
                let names = [
                    "ui.tree.status.fail",
                    "ui.tree.status.high",
                    "ui.tree.status.ok",
                    "ui.tree.status.unchecked",
                ];
                for (k, name) in names.iter().enumerate() {
                    let items: Vec<_> = elements
                        .iter()
                        .copied()
                        .filter(|e| status_of(&e.id) as usize == k)
                        .collect();
                    if !items.is_empty() {
                        groups.push((
                            tr(l, name),
                            String::new(),
                            items,
                            GroupKey::Other(name.to_string()),
                        ));
                    }
                }
            }
        }
        for g in &mut groups {
            g.2.sort_by_cached_key(|e| e.label());
        }
        // flat order of the rows, for Shift ranges and the arrow keys
        let order: Vec<Id> = groups
            .iter()
            .flat_map(|g| g.2.iter().map(|e| e.id))
            .collect();

        let mut clicked: Option<(Id, egui::Modifiers)> = None;
        let mut zoom = false;
        let mut toggle_hidden: Vec<(Vec<Id>, bool)> = Vec::new();
        let mut menus: Vec<(egui::Response, RowMenu)> = Vec::new();
        // NBR 8681 workspace: load cases have a category and overrides to edit (RFC 0007)
        let edit_cases = self.nbr8681();
        let mut edit_case: Option<String> = None;
        let scroll_to = self.nav_scroll_to.take();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (title, detail, items, key) in &groups {
                    if items.is_empty() && !filter.is_empty() {
                        continue;
                    }
                    let ids: Vec<Id> = items.iter().map(|e| e.id).collect();
                    let all_hidden =
                        !ids.is_empty() && ids.iter().all(|id| self.hidden.contains(id));
                    let cid = egui::Id::new(("nav-group", self.nav_group.label(), key.clone()));
                    let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            cid,
                            true,
                        );
                    if !filter.is_empty() || scroll_to.is_some_and(|id| ids.contains(&id)) {
                        state.set_open(true);
                    }
                    let head = state.show_header(ui, |ui| {
                        let r = ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .family(crate::theme::semibold())
                                    .color(t.text),
                            )
                            .sense(egui::Sense::click()),
                        );
                        count_badge(ui, items.len());
                        if !detail.is_empty() {
                            ui.label(RichText::new(detail).small().color(t.text_weak));
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if eye(ui, !all_hidden)
                                .on_hover_text(tr(l, "ui.tree.toggle_visibility"))
                                .clicked()
                            {
                                toggle_hidden.push((ids.clone(), !all_hidden));
                            }
                        });
                        r
                    });
                    let (_, header, _) = head.body(|ui| {
                        let n_items = items.len();
                        for (i, e) in items.iter().enumerate() {
                            let hidden = self.hidden.contains(&e.id);
                            let selected = self.multi.contains(&e.id);
                            let (rect, r) = ui.allocate_exact_size(
                                egui::vec2(ui.available_width(), crate::theme::space::ROW),
                                egui::Sense::click(),
                            );
                            if scroll_to == Some(e.id) {
                                r.scroll_to_me(Some(egui::Align::Center));
                            }
                            let p = ui.painter();
                            if selected {
                                p.rect_filled(rect, 3.0, t.accent_soft);
                            } else if r.hovered() {
                                p.rect_filled(rect, 3.0, t.hover);
                            }
                            let ink = if hidden {
                                t.text_faint
                            } else if selected {
                                t.accent_text
                            } else {
                                t.text
                            };
                            let cy = rect.center().y;
                            // tree guide: a line down from the group, a tick to each item
                            let gx = rect.left() - 9.0;
                            let guide = egui::Stroke::new(1.0, t.border_strong);
                            let bottom = if i + 1 == n_items { cy } else { rect.bottom() };
                            p.vline(gx, rect.top()..=bottom, guide);
                            p.hline(gx..=rect.left() - 2.0, cy, guide);
                            let dot = match status_of(&e.id) {
                                0 => t.error,
                                1 => t.warn,
                                2 => t.ok,
                                _ => t.border,
                            };
                            p.circle_filled(egui::pos2(rect.left() + 6.0, cy), 3.5, dot);
                            let tones = icons::Tones::of(ui.visuals(), !hidden, false);
                            icons::paint(
                                p,
                                egui::pos2(rect.left() + 22.0, cy),
                                kind_icon(e),
                                icons::IconSize::Small,
                                tones,
                                None,
                            );
                            let name = p.layout_no_wrap(
                                e.label(),
                                egui::TextStyle::Body.resolve(ui.style()),
                                ink,
                            );
                            let x = rect.left() + 36.0;
                            let name_w = name.size().x;
                            p.galley(egui::pos2(x, cy - name.size().y / 2.0), name, ink);
                            if let Some(sec) = e.section() {
                                p.text(
                                    egui::pos2(x + name_w + 8.0, cy),
                                    egui::Align2::LEFT_CENTER,
                                    sec.to_string(),
                                    egui::TextStyle::Small.resolve(ui.style()),
                                    t.text_weak,
                                );
                            }
                            // eye at the right edge
                            let eye_rect = egui::Rect::from_center_size(
                                egui::pos2(rect.right() - 12.0, cy),
                                egui::vec2(18.0, 18.0),
                            );
                            let eye_r = ui.interact(
                                eye_rect,
                                ui.id().with(("eye", e.id)),
                                egui::Sense::click(),
                            );
                            if hidden || r.hovered() || eye_r.hovered() {
                                paint_eye(
                                    ui.painter(),
                                    eye_rect.center(),
                                    !hidden,
                                    if eye_r.hovered() { t.text } else { t.text_weak },
                                );
                            }
                            if eye_r.clicked() {
                                toggle_hidden.push((vec![e.id], !hidden));
                            } else if r.double_clicked() {
                                clicked = Some((e.id, egui::Modifiers::NONE));
                                zoom = true;
                            } else if r.clicked() {
                                clicked = Some((e.id, ui.input(|i| i.modifiers)));
                            }
                            let r = r.on_hover_text(format!(
                                "{} · {}",
                                tr(l, kind_key(e)),
                                e.id.short()
                            ));
                            menus.push((r, RowMenu::Element(e.id)));
                        }
                    });
                    if let GroupKey::Level(lid) = key {
                        menus.push((header.inner, RowMenu::Level(*lid)));
                    }
                }
                // loads and grid lines: read-only summaries with shortcuts to their editors
                ui.add_space(4.0);
                ui.separator();
                let n_loads = m.member_loads.len();
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    egui::Id::new("nav-loads"),
                    true,
                )
                .show_header(ui, |ui| {
                    ui.label(RichText::new(tr(l, "ui.props.loads")).strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add_space(18.0 + 4.0);
                        count_badge(ui, n_loads);
                    });
                })
                .body(|ui| {
                    for c in m.load_cases.keys() {
                        let n = m.member_loads.values().filter(|ld| &ld.case == c).count();
                        let (rect, r) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), crate::theme::space::ROW),
                            if edit_cases {
                                egui::Sense::click()
                            } else {
                                egui::Sense::hover()
                            },
                        );
                        if edit_cases {
                            if r.double_clicked() {
                                edit_case = Some(c.clone());
                            }
                            let r = r.on_hover_text(tr(l, "ui.case.edit_hint"));
                            menus.push((r, RowMenu::LoadCase(c.clone())));
                        }
                        let p = ui.painter();
                        let cy = rect.center().y;
                        p.text(
                            egui::pos2(rect.left() + 6.0, cy),
                            egui::Align2::LEFT_CENTER,
                            c,
                            egui::TextStyle::Body.resolve(ui.style()),
                            t.text,
                        );
                        p.text(
                            egui::pos2(rect.right() - 30.0, cy),
                            egui::Align2::RIGHT_CENTER,
                            n.to_string(),
                            egui::TextStyle::Small.resolve(ui.style()),
                            t.text_weak,
                        );
                    }
                });
            });

        // ---- keyboard (pointer over the panel, nothing being typed)
        let typing = ui.ctx().memory(|mem| mem.focused().is_some());
        if hovered && !typing && !order.is_empty() {
            let (up, down, enter, space) = ui.input_mut(|i| {
                (
                    i.consume_key(Modifiers::NONE, Key::ArrowUp),
                    i.consume_key(Modifiers::NONE, Key::ArrowDown),
                    i.consume_key(Modifiers::NONE, Key::Enter),
                    i.consume_key(Modifiers::NONE, Key::Space),
                )
            });
            if up || down {
                let at = self
                    .selected
                    .and_then(|id| order.iter().position(|x| *x == id));
                let next = match (at, down) {
                    (None, _) => 0,
                    (Some(i), true) => (i + 1).min(order.len() - 1),
                    (Some(i), false) => i.saturating_sub(1),
                };
                clicked = Some((order[next], egui::Modifiers::NONE));
                self.nav_scroll_to = Some(order[next]);
            }
            if enter {
                zoom = true;
            }
            if space && !self.multi.is_empty() {
                let ids: Vec<Id> = self.multi.iter().copied().collect();
                let show = ids.iter().all(|id| self.hidden.contains(id));
                toggle_hidden.push((ids, !show));
            }
        }

        for (ids, show) in toggle_hidden {
            for id in ids {
                if show {
                    self.hidden.remove(&id);
                } else {
                    self.hidden.insert(id);
                }
            }
        }
        if let Some((id, mods)) = clicked {
            if mods.shift
                && let Some(anchor) = self.selected
                && let (Some(a), Some(b)) = (
                    order.iter().position(|x| *x == anchor),
                    order.iter().position(|x| *x == id),
                )
            {
                let (lo, hi) = (a.min(b), a.max(b));
                let ids: BTreeSet<Id> = order[lo..=hi].iter().copied().collect();
                self.select_many(ids);
                self.selected = Some(anchor);
            } else {
                self.select(Some(id), mods.command);
            }
            self.nav_seen = self.selected;
        }
        if zoom {
            self.fit_selection();
        }
        for (r, what) in menus {
            match what {
                RowMenu::Element(id) => {
                    if r.secondary_clicked() && !self.multi.contains(&id) {
                        self.select(Some(id), false);
                        self.nav_seen = self.selected;
                    }
                    r.context_menu(|ui| {
                        ui.set_min_width(220.0);
                        self.element_menu(ui, id, true)
                    });
                }
                RowMenu::Level(lid) => {
                    r.context_menu(|ui| {
                        ui.set_min_width(220.0);
                        self.level_menu(ui, lid)
                    });
                }
                RowMenu::LoadCase(case) => {
                    r.context_menu(|ui| {
                        if ui.button(tr(self.locale, "ui.case.edit")).clicked() {
                            ui.close();
                            edit_case = Some(case.clone());
                        }
                    });
                }
            }
        }
        if let Some(c) = edit_case {
            self.open_case_edit(&c);
        }
    }

    /// Scrolls the navigator to an element selected elsewhere (viewport, tables).
    pub(crate) fn follow_selection_in_navigator(&mut self) {
        if self.selected != self.nav_seen {
            self.nav_scroll_to = self.selected;
            self.nav_seen = self.selected;
        }
    }
}

/// What a navigator row's context menu is about.
enum RowMenu {
    Element(Id),
    Level(Option<Id>),
    /// A load case (NBR 8681 workspace: edit its category and overrides).
    LoadCase(String),
}

/// Identity of a navigator group (for its open/closed state).
#[derive(Debug, Clone, Hash, PartialEq, Eq)]
enum GroupKey {
    Level(Option<Id>),
    Other(String),
}

/// How the navigator groups elements.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum NavGroup {
    #[default]
    Level,
    Kind,
    Section,
    Status,
}

impl NavGroup {
    const ALL: [NavGroup; 4] = [
        NavGroup::Level,
        NavGroup::Kind,
        NavGroup::Section,
        NavGroup::Status,
    ];
    fn label(self) -> &'static str {
        match self {
            NavGroup::Level => "ui.tree.by_level",
            NavGroup::Kind => "ui.tree.by_kind",
            NavGroup::Section => "ui.tree.by_section",
            NavGroup::Status => "ui.tree.by_status",
        }
    }
}

fn kind_key(e: &app_api::core_bim::Element) -> &'static str {
    match (e.member_kind(), &e.kind) {
        (Some(MemberKind::Beam), _) => "ui.kind.beam",
        (Some(MemberKind::Column), _) => "ui.kind.column",
        (Some(MemberKind::Brace), _) => "ui.kind.brace",
        (Some(MemberKind::Wall), _) => "ui.kind.wall",
        (_, ElementKind::Connection { .. }) => "ui.kind.connection",
        (_, ElementKind::Footing { .. }) => "ui.kind.footing",
        (_, ElementKind::StripFooting { .. }) => "ui.kind.strip_footing",
        (_, ElementKind::PileCap { .. }) => "ui.kind.pile_cap",
        (_, ElementKind::Pile { .. }) => "ui.kind.pile",
        _ => "ui.kind.other",
    }
}

fn kind_icon(e: &app_api::core_bim::Element) -> Icon {
    match (e.member_kind(), &e.kind) {
        (Some(MemberKind::Column), _) => Icon::Column,
        (Some(MemberKind::Brace), _) => Icon::Brace,
        (Some(MemberKind::Beam), _) => Icon::Beam,
        (Some(MemberKind::Wall), _) => Icon::Wall,
        (_, ElementKind::Connection { .. }) => Icon::Connect,
        (_, ElementKind::Footing { .. }) => Icon::Footing,
        (_, ElementKind::StripFooting { .. }) => Icon::StripFooting,
        (_, ElementKind::PileCap { .. } | ElementKind::Pile { .. }) => Icon::PileCap,
        _ => Icon::Material,
    }
}

/// The number of elements of a group, muted, at the right of its header.
fn count_badge(ui: &mut Ui, n: usize) {
    let t = crate::theme::of(ui);
    ui.label(RichText::new(n.to_string()).small().color(t.text_faint));
}

/// A clickable visibility eye (open: shown, struck through: hidden).
fn eye(ui: &mut Ui, visible: bool) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(egui::vec2(18.0, 18.0), egui::Sense::click());
    let t = crate::theme::of(ui);
    let col = if r.hovered() { t.text } else { t.text_weak };
    paint_eye(ui.painter(), rect.center(), visible, col);
    r
}

fn paint_eye(p: &egui::Painter, c: egui::Pos2, visible: bool, col: egui::Color32) {
    let s = egui::Stroke::new(1.2, col);
    let pts: Vec<egui::Pos2> = (0..=16)
        .map(|k| {
            let a = std::f32::consts::PI * k as f32 / 16.0;
            egui::pos2(c.x - 6.5 * a.cos(), c.y - 3.8 * a.sin())
        })
        .chain((0..=16).map(|k| {
            let a = std::f32::consts::PI * k as f32 / 16.0;
            egui::pos2(c.x + 6.5 * a.cos(), c.y + 3.8 * a.sin())
        }))
        .collect();
    p.add(egui::Shape::closed_line(pts, s));
    p.circle_filled(c, 1.8, col);
    if !visible {
        p.line_segment([c + egui::vec2(-6.0, 5.0), c + egui::vec2(6.0, -5.0)], s);
    }
}
