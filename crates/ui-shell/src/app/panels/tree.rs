use super::*;
use crate::app::sheets::TreeDrag;
use app_api::core_bim::{AnnotationState, ViewRef};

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
        // what was done on the annotations' rows
        let mut acts = NoteActs::default();
        // reference drawings shown or hidden with their eye: (drawing, visible)
        let mut underlay_eye: Option<(Id, bool)> = None;
        // annotations by view, in the order dimensions, texts, tags; those without a view last
        let mut notes: BTreeMap<Option<ViewRef>, Vec<NoteRow>> = BTreeMap::new();
        for a in m.annotations.values() {
            let there = match a.view {
                ViewRef::Plan(id) => m.levels.contains_key(&id),
                ViewRef::Elevation(id) => m.grids.contains_key(&id),
            };
            let (key, icon) = super::super::annotations::kind_of(a);
            let text = app_api::annotation_text(m, a, &f);
            let state = a.state(m);
            notes
                .entry(there.then_some(a.view))
                .or_default()
                .push(NoteRow {
                    id: a.id,
                    view: there.then_some(a.view),
                    icon,
                    label: text.lines().next().unwrap_or_default().to_string(),
                    // the row may cut a long text: the tip has all of it
                    tip: format!("{}: {text}", tr(l, key)),
                    state: match state {
                        AnnotationState::Loose | AnnotationState::Hidden => {
                            tr(l, super::super::annotations::state_key(state))
                        }
                        _ => String::new(),
                    },
                    loose: state == AnnotationState::Loose,
                    hidden: state == AnnotationState::Hidden,
                });
        }
        for rows in notes.values_mut() {
            rows.sort_by(|a, b| (a.icon as u8, &a.label).cmp(&(b.icon as u8, &b.label)));
        }
        let notes_t = tr(l, "ui.tree.annotations");
        let no_view_t = tr(l, "ui.tree.annotations_no_view");
        let sheets = m.sheet_set();
        let mut moved_sheet: Option<(Id, u32)> = None;
        let sheets_t = tr(l, "ui.tree.sheets");
        let no_sheets = tr(l, "ui.sheet.none");
        let views_t = tr(l, "ui.tree.views");
        let plans_t = tr(l, "ui.tree.plans");
        let elevations_t = tr(l, "ui.tree.elevations");
        let levels_t = tr(l, "ui.tree.levels");
        let grids_t = tr(l, "ui.tree.grids");
        let elements_t = tr(l, "ui.tree.elements");
        let cases_t = tr(l, "ui.props.load_cases");
        let no_grids = tr(l, "ui.tree.no_grids");
        let eye_tip = tr(l, "ui.tree.toggle_visibility");
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let searching = !filter.is_empty();
                // ---- the project, root of the tree
                let r = tree_row(
                    ui,
                    &Row {
                        icon: Some(Icon::Building),
                        label: &m.info.name,
                        selected: node == Some(TreeNode::Project),
                        strong: true,
                        ..Row::default()
                    },
                );
                if r.clicked() {
                    pick = Some(TreeNode::Project);
                }
                // ---- views
                let (open, _) = branch(
                    ui,
                    "views",
                    false,
                    false,
                    Row {
                        icon: Some(Icon::ViewIso),
                        label: &views_t,
                        ..Row::default()
                    },
                );
                if open {
                    let r = tree_row(
                        ui,
                        &Row {
                            lasts: &[false],
                            icon: Some(Icon::ViewIso),
                            label: "3D",
                            selected: view_kind == ViewKind::ThreeD,
                            ..Row::default()
                        },
                    );
                    if r.clicked() {
                        go = Some(ViewKind::ThreeD);
                    }
                    let (open, _) = branch(
                        ui,
                        "plans",
                        false,
                        false,
                        Row {
                            lasts: &[false],
                            icon: Some(Icon::PlanView),
                            label: &plans_t,
                            count: Some(levels.len()),
                            ..Row::default()
                        },
                    );
                    if open {
                        for (i, lv) in levels.iter().enumerate() {
                            let k = ViewKind::Plan(lv.id);
                            let r = tree_row(
                                ui,
                                &Row {
                                    lasts: &[false, i + 1 == levels.len()],
                                    icon: Some(Icon::PlanView),
                                    label: &lv.name,
                                    selected: view_kind == k,
                                    drag: true,
                                    ..Row::default()
                                },
                            );
                            r.dnd_set_drag_payload(TreeDrag::View(ViewRef::Plan(lv.id)));
                            if r.clicked() {
                                go = Some(k);
                            }
                            if let Some(rows) = notes.get(&Some(ViewRef::Plan(lv.id))) {
                                let at = [false, i + 1 == levels.len(), true];
                                note_rows(ui, &at, &notes_t, rows, &node, &mut acts);
                            }
                        }
                    }
                    if let Some(rows) = notes.get(&None) {
                        note_rows(ui, &[false], &no_view_t, rows, &node, &mut acts);
                    }
                    let (open, _) = branch(
                        ui,
                        "elevations",
                        false,
                        false,
                        Row {
                            lasts: &[true],
                            icon: Some(Icon::ElevationView),
                            label: &elevations_t,
                            count: Some(grids.len()),
                            ..Row::default()
                        },
                    );
                    if open {
                        if grids.is_empty() {
                            empty_row(ui, &[true, true], &no_grids);
                        }
                        for (i, g) in grids.iter().enumerate() {
                            let k = ViewKind::Elevation(g.id);
                            let label = tra(l, "ui.tree.axis", &[("name", &g.name)]);
                            let r = tree_row(
                                ui,
                                &Row {
                                    lasts: &[true, i + 1 == grids.len()],
                                    icon: Some(Icon::ElevationView),
                                    label: &label,
                                    selected: view_kind == k,
                                    drag: true,
                                    ..Row::default()
                                },
                            );
                            r.dnd_set_drag_payload(TreeDrag::View(ViewRef::Elevation(g.id)));
                            if r.clicked() {
                                go = Some(k);
                            }
                            if let Some(rows) = notes.get(&Some(ViewRef::Elevation(g.id))) {
                                let at = [true, i + 1 == grids.len(), true];
                                note_rows(ui, &at, &notes_t, rows, &node, &mut acts);
                            }
                        }
                    }
                }
                // ---- drawing sheets in the order of the set: click shows the properties,
                // double click opens it, a drag changes its place
                let (open, r) = branch(
                    ui,
                    "sheets",
                    true,
                    false,
                    Row {
                        icon: Some(Icon::Sheet),
                        label: &sheets_t,
                        count: Some(sheets.len()),
                        ..Row::default()
                    },
                );
                menus.push((r, RowMenu::Sheet(None)));
                if open {
                    if sheets.is_empty() {
                        empty_row(ui, &[true], &no_sheets);
                    }
                    for (i, s) in sheets.iter().enumerate() {
                        let r = tree_row(
                            ui,
                            &Row {
                                lasts: &[i + 1 == sheets.len()],
                                icon: Some(Icon::Sheet),
                                label: &s.number,
                                detail: &s.title,
                                selected: view_kind == ViewKind::Sheet(s.id)
                                    || node == Some(TreeNode::Sheet(s.id)),
                                drag: true,
                                ..Row::default()
                            },
                        );
                        r.dnd_set_drag_payload(TreeDrag::Sheet(s.id));
                        let from = |d: std::sync::Arc<TreeDrag>| match *d {
                            TreeDrag::Sheet(from) if from != s.id => Some(from),
                            _ => None,
                        };
                        // a line where the sheet dragged over it goes
                        if let Some(d) = r.dnd_hover_payload::<TreeDrag>().and_then(from) {
                            let above = sheets.iter().position(|x| x.id == d) > Some(i);
                            let y = if above { r.rect.top() } else { r.rect.bottom() };
                            let line = egui::Stroke::new(2.0, t.accent);
                            ui.painter().hline(r.rect.x_range(), y, line);
                        }
                        if let Some(d) = r.dnd_release_payload::<TreeDrag>().and_then(from) {
                            moved_sheet = Some((d, i as u32 + 1));
                        }
                        if r.double_clicked() {
                            go = Some(ViewKind::Sheet(s.id));
                        } else if r.clicked() {
                            pick = Some(TreeNode::Sheet(s.id));
                        }
                        menus.push((r, RowMenu::Sheet(Some(s.id))));
                    }
                }
                // ---- levels: click shows the properties, double click opens the plan
                let (open, _) = branch(
                    ui,
                    "levels",
                    false,
                    false,
                    Row {
                        icon: Some(Icon::Level),
                        label: &levels_t,
                        count: Some(levels.len()),
                        ..Row::default()
                    },
                );
                if open {
                    for (i, lv) in levels.iter().enumerate() {
                        let last = i + 1 == levels.len();
                        let elevation = f.quantity(Quantity::Length, lv.elevation);
                        let r = tree_row(
                            ui,
                            &Row {
                                lasts: &[last],
                                icon: Some(Icon::Level),
                                label: &lv.name,
                                detail: &elevation,
                                selected: node == Some(TreeNode::Level(lv.id)),
                                ..Row::default()
                            },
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
                        let nd = drawings.len();
                        for (j, u) in drawings.into_iter().enumerate() {
                            let format = u.format.to_uppercase();
                            let r = tree_row(
                                ui,
                                &Row {
                                    lasts: &[last, j + 1 == nd],
                                    icon: Some(Icon::PlanView),
                                    label: &u.name,
                                    detail: &format,
                                    selected: node == Some(TreeNode::Underlay(u.id)),
                                    dim: !u.visible,
                                    ..Row::default()
                                },
                            );
                            if row_eye(ui, &r, ("underlay-eye", u.id), u.visible, false) {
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
                    }
                }
                // ---- grid lines: click shows the properties, double click opens the elevation
                let (open, _) = branch(
                    ui,
                    "grids",
                    false,
                    false,
                    Row {
                        icon: Some(Icon::Axes),
                        label: &grids_t,
                        count: Some(grids.len()),
                        ..Row::default()
                    },
                );
                if open {
                    if grids.is_empty() {
                        empty_row(ui, &[true], &no_grids);
                    }
                    for (i, g) in grids.iter().enumerate() {
                        let axis = match g.direction {
                            GridDirection::X => "X",
                            GridDirection::Y => "Y",
                        };
                        let detail = format!("{axis} = {}", f.quantity(Quantity::Length, g.offset));
                        let label = tra(l, "ui.tree.axis", &[("name", &g.name)]);
                        let r = tree_row(
                            ui,
                            &Row {
                                lasts: &[i + 1 == grids.len()],
                                icon: Some(Icon::Axes),
                                label: &label,
                                detail: &detail,
                                selected: node == Some(TreeNode::Grid(g.id)),
                                ..Row::default()
                            },
                        );
                        if r.double_clicked() {
                            go = Some(ViewKind::Elevation(g.id));
                        } else if r.clicked() {
                            pick = Some(TreeNode::Grid(g.id));
                        }
                    }
                }
                // ---- elements, grouped as the toolbar says
                let (open, _) = branch(
                    ui,
                    "elements",
                    true,
                    false,
                    Row {
                        icon: Some(Icon::Beam),
                        label: &elements_t,
                        count: Some(order.len()),
                        ..Row::default()
                    },
                );
                if open {
                    let shown: Vec<_> = groups
                        .iter()
                        .filter(|g| !(g.2.is_empty() && searching))
                        .collect();
                    let ng = shown.len();
                    for (gi, (title, _, items, key)) in shown.into_iter().enumerate() {
                        let g_last = gi + 1 == ng;
                        let ids: Vec<Id> = items.iter().map(|e| e.id).collect();
                        let all_hidden =
                            !ids.is_empty() && ids.iter().all(|id| self.hidden.contains(id));
                        let gkey = ("group", self.nav_group.label(), key.clone());
                        if scroll_to.is_some_and(|id| ids.contains(&id)) {
                            ui.data_mut(|d| d.insert_persisted(open_id(&gkey), true));
                        }
                        let icon = match (key, items.first()) {
                            (GroupKey::Level(_), _) => Some(Icon::Level),
                            (_, Some(e)) => Some(kind_icon(e)),
                            _ => None,
                        };
                        let (open, r) = branch(
                            ui,
                            gkey.clone(),
                            true,
                            searching,
                            Row {
                                lasts: &[g_last],
                                icon,
                                label: title,
                                count: Some(items.len()),
                                dim: all_hidden,
                                ..Row::default()
                            },
                        );
                        if row_eye(ui, &r, ("group-eye", gkey), !all_hidden, ids.is_empty()) {
                            toggle_hidden.push((ids.clone(), all_hidden));
                        }
                        let r = r.on_hover_text(&eye_tip);
                        if let GroupKey::Level(lid) = key {
                            menus.push((r, RowMenu::Level(*lid)));
                        }
                        if !open {
                            continue;
                        }
                        let ni = items.len();
                        for (i, e) in items.iter().enumerate() {
                            let hidden = self.hidden.contains(&e.id);
                            let label = e.label();
                            let section = e.section().map(|s| s.to_string()).unwrap_or_default();
                            let r = tree_row(
                                ui,
                                &Row {
                                    lasts: &[g_last, i + 1 == ni],
                                    icon: Some(kind_icon(e)),
                                    label: &label,
                                    detail: &section,
                                    selected: self.multi.contains(&e.id),
                                    dim: hidden,
                                    drag: true,
                                    ..Row::default()
                                },
                            );
                            r.dnd_set_drag_payload(TreeDrag::Element(e.id));
                            if scroll_to == Some(e.id) {
                                r.scroll_to_me(Some(egui::Align::Center));
                            }
                            // the check status, only once there is one
                            let dot = match status_of(&e.id) {
                                0 => Some(t.error),
                                1 => Some(t.warn),
                                2 => Some(t.ok),
                                _ => None,
                            };
                            if let Some(c) = dot {
                                ui.painter().circle_filled(
                                    egui::pos2(r.rect.right() - 30.0, r.rect.center().y),
                                    3.0,
                                    c,
                                );
                            }
                            if row_eye(ui, &r, ("eye", e.id), !hidden, false) {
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
                    }
                }
                // ---- load cases: click shows the properties; NBR 8681 workspace: double click edits
                let (open, _) = branch(
                    ui,
                    "cases",
                    true,
                    false,
                    Row {
                        icon: Some(Icon::Load),
                        label: &cases_t,
                        count: Some(m.load_cases.len()),
                        ..Row::default()
                    },
                );
                if open {
                    let nc = m.load_cases.len();
                    for (i, c) in m.load_cases.values().enumerate() {
                        let n = m.member_loads.values().filter(|ld| ld.case == c.id).count()
                            + m.nodal_loads.values().filter(|ld| ld.case == c.id).count()
                            + m.panel_loads.values().filter(|ld| ld.case == c.id).count();
                        let detail =
                            format!("{} · {n}", tr(l, &format!("ui.nature.{}", c.nature.id())));
                        let r = tree_row(
                            ui,
                            &Row {
                                lasts: &[i + 1 == nc],
                                icon: Some(Icon::Load),
                                label: &c.id,
                                detail: &detail,
                                selected: node == Some(TreeNode::LoadCase(c.id.clone())),
                                ..Row::default()
                            },
                        );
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
                }
                ui.add_space(6.0);
            });
        if let Some(v) = acts.open {
            self.open_annotation_view(v);
        }
        if let Some(id) = acts.pick {
            pick = Some(TreeNode::Annotation(id));
        }
        for (r, id) in acts.menus {
            menus.push((r, RowMenu::Annotation(id)));
        }
        if let Some(k) = go {
            self.set_view(k);
        }
        if let Some(n) = pick {
            self.select(None, false);
            self.tree_node = n;
        }
        if let Some((id, to)) = moved_sheet {
            self.set_sheet(id, None, Some(to), Default::default());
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
                RowMenu::Annotation(id) => {
                    r.context_menu(|ui| self.annotation_menu(ui, id));
                }
                RowMenu::Sheet(id) => {
                    r.context_menu(|ui| self.sheet_menu(ui, id));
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
    Annotation(Id),
    /// A drawing sheet; the branch of the sheets without one.
    Sheet(Option<Id>),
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

pub(crate) fn kind_key(e: &app_api::core_bim::Element) -> &'static str {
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
        (_, ElementKind::Roof { .. }) => "ui.kind.roof",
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
        (_, ElementKind::Roof { .. }) => Icon::Roof,
        _ => Icon::Material,
    }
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
    /// An annotation of a plan or an elevation.
    Annotation(Id),
    /// A drawing sheet, and something placed on one.
    Sheet(Id),
    SheetItem(Id, Id),
}

// ------------------------------------------------------------------ rows
//
// One row style for the whole tree, after ConstructCraft's project browser: a faint chevron
// on the branches, thin guide lines down to the rows, small muted icons, the branches in
// semibold with their count faint after the name, and the row's actions (the eye) shown
// only on hover.

/// Left padding, the chevron's column and one indent per depth.
const PAD: f32 = 4.0;
const CHEVRON: f32 = 14.0;
const INDENT: f32 = 18.0;

/// What a row of the tree shows.
#[derive(Clone, Copy, Default)]
struct Row<'a> {
    /// One entry per depth: whether the branch there has ended, the last one being the row's
    /// own (for the guide lines).
    lasts: &'a [bool],
    /// `Some(open)` on a branch.
    expander: Option<bool>,
    icon: Option<Icon>,
    label: &'a str,
    /// A faint note after the name (a section, an elevation).
    detail: &'a str,
    /// A faint count after the name.
    count: Option<usize>,
    selected: bool,
    /// Hidden: drawn faint.
    dim: bool,
    strong: bool,
    /// Can be dragged: onto a sheet, or to another place in the set.
    drag: bool,
}

/// Left edge of the icon of a row at `depth`.
fn icon_x(left: f32, depth: usize) -> f32 {
    left + PAD + CHEVRON + depth as f32 * INDENT
}

fn tree_row(ui: &mut Ui, row: &Row) -> egui::Response {
    let t = crate::theme::of(ui);
    let depth = row.lasts.len();
    let (rect, r) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), crate::theme::space::ROW),
        if row.drag {
            egui::Sense::click_and_drag()
        } else {
            egui::Sense::click()
        },
    );
    r.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::WidgetType::SelectableLabel,
            true,
            row.selected,
            row.label,
        )
    });
    if !ui.is_rect_visible(rect) {
        return r;
    }
    let p = ui.painter();
    let bg = rect.shrink2(egui::vec2(2.0, 1.0));
    if row.selected {
        p.rect_filled(bg, 4.0, t.accent_soft);
    } else if r.hovered() {
        p.rect_filled(bg, 4.0, t.hover);
    }
    let cy = rect.center().y;
    let x = icon_x(rect.left(), depth);
    if let Some(open) = row.expander {
        // a nested branch's chevron stands between its guide line and its icon
        let cx = if depth == 0 {
            x - CHEVRON + 6.0
        } else {
            x - 6.0
        };
        let c = if r.hovered() {
            t.text_weak
        } else {
            t.text_faint
        };
        let pts = if open {
            vec![
                egui::pos2(cx - 3.5, cy - 1.5),
                egui::pos2(cx, cy + 2.0),
                egui::pos2(cx + 3.5, cy - 1.5),
            ]
        } else {
            vec![
                egui::pos2(cx - 1.5, cy - 3.5),
                egui::pos2(cx + 2.0, cy),
                egui::pos2(cx - 1.5, cy + 3.5),
            ]
        };
        p.add(egui::Shape::line(pts, egui::Stroke::new(1.3, c)));
    }
    let guide = egui::Stroke::new(1.0, t.border);
    for (d, last) in row.lasts.iter().enumerate() {
        let gx = icon_x(rect.left(), d) + 7.0;
        if d + 1 == depth {
            let bottom = if *last { cy } else { rect.bottom() };
            p.vline(gx, rect.top()..=bottom, guide);
            if row.expander.is_none() {
                p.hline(gx..=x - 2.0, cy, guide);
            }
        } else if !last {
            p.vline(gx, rect.top()..=rect.bottom(), guide);
        }
    }
    let (ink, icon_ink) = if row.selected {
        (t.accent_text, t.accent_text)
    } else if row.dim {
        (t.text_faint, t.text_faint)
    } else if row.expander.is_some() || row.strong {
        (t.text, t.text_weak)
    } else {
        // the leaves' icons recede: the names carry the list
        (t.text, t.text_faint)
    };
    if let Some(icon) = row.icon {
        let tones = icons::Tones {
            ink: icon_ink,
            tint: icon_ink,
        };
        icons::paint(
            p,
            egui::pos2(x + 7.0, cy),
            icon,
            icons::IconSize::Small,
            tones,
            None,
        );
    }
    // the name and what follows it stay clear of the eye and the status at the right
    let clip = egui::Rect::from_min_max(rect.min, egui::pos2(rect.right() - 38.0, rect.bottom()));
    let p = p.with_clip_rect(clip);
    let mut x = x + 22.0;
    let family = if row.strong || row.expander.is_some() {
        crate::theme::semibold()
    } else {
        egui::FontFamily::Proportional
    };
    let g = p.layout_no_wrap(row.label.to_string(), egui::FontId::new(13.0, family), ink);
    let w = g.size().x;
    p.galley(egui::pos2(x, cy - g.size().y / 2.0), g, ink);
    x += w;
    let small = egui::FontId::proportional(11.5);
    if let Some(n) = row.count {
        x += 6.0;
        let r = p.text(
            egui::pos2(x, cy),
            egui::Align2::LEFT_CENTER,
            n.to_string(),
            small.clone(),
            t.text_faint,
        );
        x = r.right();
    }
    if !row.detail.is_empty() {
        p.text(
            egui::pos2(x + 8.0, cy),
            egui::Align2::LEFT_CENTER,
            row.detail,
            small,
            t.text_faint,
        );
    }
    r
}

/// An annotation in the navigator.
struct NoteRow {
    id: Id,
    /// `None` when its view is gone.
    view: Option<ViewRef>,
    icon: Icon,
    label: String,
    tip: String,
    /// "Loose" or "hidden", else empty.
    state: String,
    loose: bool,
    hidden: bool,
}

#[derive(Default)]
struct NoteActs {
    pick: Option<Id>,
    open: Option<ViewRef>,
    menus: Vec<(egui::Response, Id)>,
}

/// The annotations of a view, in a branch of their own: a click picks one, a double click
/// opens its view too. A dot marks the loose ones, on the branch as well.
fn note_rows(
    ui: &mut Ui,
    lasts: &[bool],
    title: &str,
    rows: &[NoteRow],
    node: &Option<TreeNode>,
    acts: &mut NoteActs,
) {
    let warn = crate::theme::of(ui).warn;
    let dot = |ui: &Ui, r: &egui::Response| {
        ui.painter().circle_filled(
            egui::pos2(r.rect.right() - 12.0, r.rect.center().y),
            3.0,
            warn,
        );
    };
    let (open, r) = branch(
        ui,
        ("annotations", rows[0].view.map(|v| v.id())),
        false,
        false,
        Row {
            lasts,
            icon: Some(Icon::Labels),
            label: title,
            count: Some(rows.len()),
            ..Row::default()
        },
    );
    if rows.iter().any(|n| n.loose) {
        dot(ui, &r);
    }
    if !open {
        return;
    }
    let mut at = lasts.to_vec();
    at.push(false);
    for (i, n) in rows.iter().enumerate() {
        at[lasts.len()] = i + 1 == rows.len();
        let r = tree_row(
            ui,
            &Row {
                lasts: &at,
                icon: Some(n.icon),
                label: &n.label,
                detail: &n.state,
                selected: *node == Some(TreeNode::Annotation(n.id)),
                dim: n.hidden,
                ..Row::default()
            },
        );
        if n.loose {
            dot(ui, &r);
        }
        if r.clicked() || r.double_clicked() {
            acts.pick = Some(n.id);
        }
        if r.double_clicked() {
            acts.open = n.view;
        }
        let r = r.on_hover_text(&n.tip);
        acts.menus.push((r, n.id));
    }
}

/// Where a branch's open state is kept.
fn open_id(key: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    egui::Id::new(("nav-open", key))
}

/// A branch of the tree: a click on its row opens or closes it. `force` shows it open (while
/// searching) without touching the state kept for it.
fn branch(
    ui: &mut Ui,
    key: impl std::hash::Hash + std::fmt::Debug,
    default: bool,
    force: bool,
    row: Row,
) -> (bool, egui::Response) {
    let id = open_id(key);
    let mut open = force || ui.data_mut(|d| *d.get_persisted_mut_or(id, default));
    let r = tree_row(
        ui,
        &Row {
            expander: Some(open),
            ..row
        },
    );
    if !force && r.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    (open, r)
}

/// A faint line where a branch has nothing to list.
fn empty_row(ui: &mut Ui, lasts: &[bool], text: &str) {
    let t = crate::theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), crate::theme::space::ROW),
        egui::Sense::hover(),
    );
    ui.painter().text(
        egui::pos2(icon_x(rect.left(), lasts.len()) + 2.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        text,
        egui::FontId::proportional(12.0),
        t.text_faint,
    );
}

/// The visibility eye at the right end of row `r`: drawn on hover, or always while hidden.
/// Returns whether it was clicked. `off`: nothing to show or hide.
fn row_eye(
    ui: &mut Ui,
    r: &egui::Response,
    key: impl std::hash::Hash + std::fmt::Debug,
    visible: bool,
    off: bool,
) -> bool {
    if off {
        return false;
    }
    let t = crate::theme::of(ui);
    let rect = egui::Rect::from_center_size(
        egui::pos2(r.rect.right() - 12.0, r.rect.center().y),
        egui::vec2(18.0, 18.0),
    );
    let eye = ui.interact(rect, ui.id().with(key), egui::Sense::click());
    if !visible || r.hovered() || eye.hovered() {
        let c = if eye.hovered() { t.text } else { t.text_weak };
        paint_eye(ui.painter(), rect.center(), visible, c);
    }
    eye.clicked()
}
