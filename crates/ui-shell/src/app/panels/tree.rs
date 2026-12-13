use super::*;

impl StructureApp {
    /// Project navigator: a tree of the project's objects. Under the project: its views (3D, a
    /// plan per level, an elevation per grid line), levels, grid lines, elements and load
    /// cases. Clicking a level, grid line or load case shows its properties; clicking a view
    /// opens it. Elements are grouped by level, kind, section or check status, with a
    /// visibility eye per row and per group. Click selects (Ctrl toggles, Shift selects a
    /// range), double click zooms to it; with the pointer over the panel, ↑/↓ move the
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
        // the other objects of the project: views, levels, grid lines and load cases
        let mut levels: Vec<_> = m.levels.values().collect();
        levels.sort_by(|a, b| b.elevation.total_cmp(&a.elevation));
        let grids: Vec<_> = [GridDirection::X, GridDirection::Y]
            .into_iter()
            .flat_map(|d| m.grid_lines(d))
            .collect();
        let view_kind = self.view_kind;
        // a tree object is current while no element is selected
        let node = if self.multi.is_empty() {
            Some(self.tree_node.clone())
        } else {
            None
        };
        let mut pick: Option<TreeNode> = None;
        let mut go: Option<ViewKind> = None;
        // reference drawings shown or hidden with their eye: (drawing, visible)
        let mut underlay_eye: Option<(Id, bool)> = None;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // ---- the project, root of the tree
                let r = node_row(
                    ui,
                    Icon::Building,
                    &m.info.name,
                    "",
                    node == Some(TreeNode::Project),
                );
                if r.clicked() {
                    pick = Some(TreeNode::Project);
                }
                ui.indent("nav-project", |ui| {
                    // ---- views
                    section(
                        ui,
                        "nav-views",
                        Icon::ViewIso,
                        &tr(l, "ui.tree.views"),
                        None,
                        false,
                        |ui| {
                            if node_row(ui, Icon::ViewIso, "3D", "", view_kind == ViewKind::ThreeD)
                                .clicked()
                            {
                                go = Some(ViewKind::ThreeD);
                            }
                            section(
                                ui,
                                "nav-plans",
                                Icon::PlanView,
                                &tr(l, "ui.tree.plans"),
                                Some(levels.len()),
                                false,
                                |ui| {
                                    for lv in &levels {
                                        let k = ViewKind::Plan(lv.id);
                                        if node_row(
                                            ui,
                                            Icon::PlanView,
                                            &lv.name,
                                            "",
                                            view_kind == k,
                                        )
                                        .clicked()
                                        {
                                            go = Some(k);
                                        }
                                    }
                                },
                            );
                            section(
                                ui,
                                "nav-elevations",
                                Icon::ElevationView,
                                &tr(l, "ui.tree.elevations"),
                                Some(grids.len()),
                                false,
                                |ui| {
                                    if grids.is_empty() {
                                        ui.weak(tr(l, "ui.tree.no_grids"));
                                    }
                                    for g in &grids {
                                        let k = ViewKind::Elevation(g.id);
                                        let label = tra(l, "ui.tree.axis", &[("name", &g.name)]);
                                        if node_row(
                                            ui,
                                            Icon::ElevationView,
                                            &label,
                                            "",
                                            view_kind == k,
                                        )
                                        .clicked()
                                        {
                                            go = Some(k);
                                        }
                                    }
                                },
                            );
                        },
                    );
                    // ---- levels: click shows the properties, double click opens the plan
                    section(
                        ui,
                        "nav-levels",
                        Icon::Level,
                        &tr(l, "ui.tree.levels"),
                        Some(levels.len()),
                        false,
                        |ui| {
                            for lv in &levels {
                                let current = node == Some(TreeNode::Level(lv.id));
                                let r = node_row(
                                    ui,
                                    Icon::Level,
                                    &lv.name,
                                    &f.quantity(Quantity::Length, lv.elevation),
                                    current,
                                );
                                if r.double_clicked() {
                                    go = Some(ViewKind::Plan(lv.id));
                                } else if r.clicked() {
                                    pick = Some(TreeNode::Level(lv.id));
                                }
                                menus.push((r, RowMenu::Level(Some(lv.id))));
                                // the level's reference drawings, one step in
                                let mut drawings: Vec<_> =
                                    m.underlays.values().filter(|u| u.level == lv.id).collect();
                                drawings.sort_by(|a, b| a.name.cmp(&b.name));
                                if drawings.is_empty() {
                                    continue;
                                }
                                ui.indent(("nav-underlays", lv.id), |ui| {
                                    for u in drawings {
                                        let current = node == Some(TreeNode::Underlay(u.id));
                                        let r = node_row(
                                            ui,
                                            Icon::PlanView,
                                            &u.name,
                                            &u.format.to_uppercase(),
                                            current,
                                        );
                                        let eye_rect = egui::Rect::from_center_size(
                                            egui::pos2(r.rect.right() - 12.0, r.rect.center().y),
                                            egui::vec2(18.0, 18.0),
                                        );
                                        let eye_r = ui.interact(
                                            eye_rect,
                                            ui.id().with(("underlay-eye", u.id)),
                                            egui::Sense::click(),
                                        );
                                        if !u.visible || r.hovered() || eye_r.hovered() {
                                            paint_eye(
                                                ui.painter(),
                                                eye_rect.center(),
                                                u.visible,
                                                if eye_r.hovered() { t.text } else { t.text_weak },
                                            );
                                        }
                                        if eye_r.clicked() {
                                            underlay_eye = Some((u.id, !u.visible));
                                        } else if r.double_clicked() {
                                            go = Some(ViewKind::Plan(lv.id));
                                            pick = Some(TreeNode::Underlay(u.id));
                                        } else if r.clicked() {
                                            pick = Some(TreeNode::Underlay(u.id));
                                        }
                                        let r = r.on_hover_text(&u.source);
                                        menus.push((r, RowMenu::Underlay(u.id)));
                                    }
                                });
                            }
                        },
                    );
                    // ---- grid lines: click shows the properties, double click opens the elevation
                    section(
                        ui,
                        "nav-grids",
                        Icon::Axes,
                        &tr(l, "ui.tree.grids"),
                        Some(grids.len()),
                        false,
                        |ui| {
                            if grids.is_empty() {
                                ui.weak(tr(l, "ui.tree.no_grids"));
                            }
                            for g in &grids {
                                let current = node == Some(TreeNode::Grid(g.id));
                                let axis = match g.direction {
                                    GridDirection::X => "X",
                                    GridDirection::Y => "Y",
                                };
                                let detail =
                                    format!("{axis} = {}", f.quantity(Quantity::Length, g.offset));
                                let label = tra(l, "ui.tree.axis", &[("name", &g.name)]);
                                let r = node_row(ui, Icon::Axes, &label, &detail, current);
                                if r.double_clicked() {
                                    go = Some(ViewKind::Elevation(g.id));
                                } else if r.clicked() {
                                    pick = Some(TreeNode::Grid(g.id));
                                }
                            }
                        },
                    );
                    // ---- elements, grouped as the toolbar says
                    section(
                        ui,
                        "nav-elements",
                        Icon::Beam,
                        &tr(l, "ui.tree.elements"),
                        Some(order.len()),
                        true,
                        |ui| {
                            for (title, detail, items, key) in &groups {
                                if items.is_empty() && !filter.is_empty() {
                                    continue;
                                }
                                let ids: Vec<Id> = items.iter().map(|e| e.id).collect();
                                let all_hidden = !ids.is_empty()
                                    && ids.iter().all(|id| self.hidden.contains(id));
                                let cid = egui::Id::new((
                                    "nav-group",
                                    self.nav_group.label(),
                                    key.clone(),
                                ));
                                let mut state =
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            cid,
                            true,
                        );
                                if !filter.is_empty()
                                    || scroll_to.is_some_and(|id| ids.contains(&id))
                                {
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
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if eye(ui, !all_hidden)
                                                .on_hover_text(tr(l, "ui.tree.toggle_visibility"))
                                                .clicked()
                                            {
                                                toggle_hidden.push((ids.clone(), !all_hidden));
                                            }
                                        },
                                    );
                                    r
                                });
                                let (_, header, _) = head.body(|ui| {
                                    let n_items = items.len();
                                    for (i, e) in items.iter().enumerate() {
                                        let hidden = self.hidden.contains(&e.id);
                                        let selected = self.multi.contains(&e.id);
                                        let (rect, r) = ui.allocate_exact_size(
                                            egui::vec2(
                                                ui.available_width(),
                                                crate::theme::space::ROW,
                                            ),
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
                                        let bottom =
                                            if i + 1 == n_items { cy } else { rect.bottom() };
                                        p.vline(gx, rect.top()..=bottom, guide);
                                        p.hline(gx..=rect.left() - 2.0, cy, guide);
                                        let dot = match status_of(&e.id) {
                                            0 => t.error,
                                            1 => t.warn,
                                            2 => t.ok,
                                            _ => t.border,
                                        };
                                        p.circle_filled(
                                            egui::pos2(rect.left() + 6.0, cy),
                                            3.5,
                                            dot,
                                        );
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
                                        p.galley(
                                            egui::pos2(x, cy - name.size().y / 2.0),
                                            name,
                                            ink,
                                        );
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
                        },
                    );
                    // ---- load cases: click shows the properties; NBR 8681 workspace: double click edits
                    section(
                        ui,
                        "nav-cases",
                        Icon::Load,
                        &tr(l, "ui.props.load_cases"),
                        Some(m.load_cases.len()),
                        true,
                        |ui| {
                            for c in m.load_cases.values() {
                                let n = m
                                    .member_loads
                                    .values()
                                    .filter(|ld| ld.case == c.id)
                                    .count()
                                    + m.nodal_loads.values().filter(|ld| ld.case == c.id).count()
                                    + m.panel_loads.values().filter(|ld| ld.case == c.id).count();
                                let current = node == Some(TreeNode::LoadCase(c.id.clone()));
                                let detail = format!(
                                    "{} · {n}",
                                    tr(l, &format!("ui.nature.{}", c.nature.id()))
                                );
                                let r = node_row(ui, Icon::Load, &c.id, &detail, current);
                                if edit_cases && r.double_clicked() {
                                    edit_case = Some(c.id.clone());
                                } else if r.clicked() {
                                    pick = Some(TreeNode::LoadCase(c.id.clone()));
                                }
                                if edit_cases {
                                    let r = r.on_hover_text(tr(l, "ui.case.edit_hint"));
                                    menus.push((r, RowMenu::LoadCase(c.id.clone())));
                                } else if !c.description.is_empty() {
                                    r.on_hover_text(&c.description);
                                }
                            }
                        },
                    );
                });
            });
        if let Some(k) = go {
            self.set_view(k);
        }
        if let Some(n) = pick {
            self.select(None, false);
            self.tree_node = n;
        }
        if let Some((id, visible)) = underlay_eye {
            self.edit_underlay(
                id,
                super::underlays::Patch {
                    visible: Some(visible),
                    ..Default::default()
                }
                .cmd(id),
            );
        }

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
                RowMenu::Underlay(id) => {
                    r.context_menu(|ui| self.underlay_menu(ui, id));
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
    /// A level's reference drawing.
    Underlay(Id),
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

/// An object of the project tree that is not an element: its properties show in the
/// Properties panel while no element is selected.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum TreeNode {
    /// The project itself (name, codes, contents).
    #[default]
    Project,
    Level(Id),
    Grid(Id),
    LoadCase(String),
    /// A level's reference drawing (DXF/DWG).
    Underlay(Id),
}

/// A row of the project tree: icon, name and a muted detail, highlighted when current.
fn node_row(ui: &mut Ui, icon: Icon, name: &str, detail: &str, current: bool) -> egui::Response {
    let t = crate::theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), crate::theme::space::ROW),
        egui::Sense::click(),
    );
    let p = ui.painter();
    if current {
        p.rect_filled(rect, 3.0, t.accent_soft);
    } else if r.hovered() {
        p.rect_filled(rect, 3.0, t.hover);
    }
    let ink = if current { t.accent_text } else { t.text };
    let cy = rect.center().y;
    icons::paint(
        p,
        egui::pos2(rect.left() + 10.0, cy),
        icon,
        icons::IconSize::Small,
        icons::Tones::of(ui.visuals(), true, false),
        None,
    );
    let galley = p.layout_no_wrap(
        name.to_string(),
        egui::TextStyle::Body.resolve(ui.style()),
        ink,
    );
    let x = rect.left() + 24.0;
    let w = galley.size().x;
    p.galley(egui::pos2(x, cy - galley.size().y / 2.0), galley, ink);
    if !detail.is_empty() {
        p.text(
            egui::pos2(x + w + 8.0, cy),
            egui::Align2::LEFT_CENTER,
            detail,
            egui::TextStyle::Small.resolve(ui.style()),
            t.text_weak,
        );
    }
    r
}

/// A branch of the project tree: icon, title and count over its rows, which fold away.
fn section(
    ui: &mut Ui,
    id: &str,
    icon: Icon,
    title: &str,
    count: Option<usize>,
    open: bool,
    body: impl FnOnce(&mut Ui),
) {
    let t = crate::theme::of(ui);
    egui::collapsing_header::CollapsingState::load_with_default_open(
        ui.ctx(),
        egui::Id::new(id),
        open,
    )
    .show_header(ui, |ui| {
        let (rect, _) = ui.allocate_exact_size(egui::vec2(16.0, 16.0), egui::Sense::hover());
        icons::paint(
            ui.painter(),
            rect.center(),
            icon,
            icons::IconSize::Small,
            icons::Tones::of(ui.visuals(), true, false),
            None,
        );
        ui.label(
            RichText::new(title)
                .family(crate::theme::semibold())
                .color(t.text),
        );
        if let Some(n) = count {
            count_badge(ui, n);
        }
    })
    .body(body);
}
