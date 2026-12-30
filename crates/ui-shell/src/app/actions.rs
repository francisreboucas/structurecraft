use super::*;

impl StructureApp {
    /// Selects `id` (or clears with `None`). `additive` (Ctrl/Shift) toggles it in the set.
    pub(crate) fn select(&mut self, id: Option<Id>, additive: bool) {
        match (id, additive) {
            (Some(id), true) => {
                if !self.multi.insert(id) {
                    self.multi.remove(&id);
                    self.selected = self.multi.iter().next_back().copied();
                } else {
                    self.selected = Some(id);
                }
            }
            (Some(id), false) => {
                self.multi = BTreeSet::from([id]);
                self.selected = Some(id);
            }
            (None, true) => {}
            (None, false) => {
                self.multi.clear();
                self.selected = None;
            }
        }
    }

    pub(crate) fn select_many(&mut self, ids: BTreeSet<Id>) {
        self.selected = ids.iter().next().copied();
        self.multi = ids;
    }

    /// Same kind and section as the primary selection ("select similar").
    pub(crate) fn select_similar(&mut self, same_section: bool) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(e) = self.selected.and_then(|id| m.elements.get(&id)) else {
            return;
        };
        let (kind, section) = (e.member_kind(), e.section().cloned());
        let ids = m
            .elements
            .values()
            .filter(|o| {
                o.member_kind() == kind && (!same_section || o.section().cloned() == section)
            })
            .map(|o| o.id)
            .collect();
        let primary = self.selected;
        self.select_many(ids);
        self.selected = primary;
    }

    /// Opens the contextual Selection tab when something gets selected and goes back when
    /// the selection is cleared.
    pub(crate) fn follow_selection(&mut self) {
        self.multi.retain(|id| {
            self.session
                .as_ref()
                .is_some_and(|s| s.model().elements.contains_key(id))
        });
        if self.selected.is_some_and(|id| !self.multi.contains(&id)) {
            self.selected = self.multi.iter().next().copied();
        }
        let has = !self.multi.is_empty();
        if has && self.ribbon_tab != ribbon::Tab::Selection && self.tab_before_selection.is_none() {
            self.tab_before_selection = Some(self.ribbon_tab);
            self.ribbon_tab = ribbon::Tab::Selection;
        } else if !has {
            if self.ribbon_tab == ribbon::Tab::Selection {
                self.ribbon_tab = self.tab_before_selection.unwrap_or_default();
            }
            self.tab_before_selection = None;
        }
        // the sheet's tab is there with a sheet
        if self.ribbon_tab == ribbon::Tab::Sheet && self.open_sheet().is_none() {
            self.ribbon_tab = self.sheets.tab_back.take().unwrap_or_default();
        }
    }

    pub(crate) fn fit_selection(&mut self) {
        let Some(s) = &self.session else { return };
        let mut sub_model = s.model().clone();
        sub_model.elements.retain(|id, _| self.multi.contains(id));
        if let Some((min, max)) = viewport::bounds(&sub_model) {
            self.cam.fit(min, max);
        }
    }

    pub(crate) fn set_view(&mut self, kind: ViewKind) {
        if kind != self.view_kind {
            self.follow_sheet(self.view_kind, kind);
            self.view_kind = kind;
            self.cam2d.fitted = None;
            self.pending = None;
            self.cam2d.drag = None;
            // the points picked are of the view being left
            match self.note_tool.as_mut() {
                Some(t) if kind.is_2d() => t.points.clear(),
                _ => self.note_tool = None,
            }
            if !kind.is_2d() {
                self.tool = Tool::Select;
            }
        }
    }

    /// Next/previous level (plans) or grid line (elevations) for PageUp/PageDown.
    pub(crate) fn step_view(&mut self, up: bool) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let next = match self.view_kind {
            ViewKind::Plan(id) => {
                let mut v: Vec<_> = m.levels.values().collect();
                v.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
                let i = v.iter().position(|l| l.id == id).unwrap_or(0);
                let j = if up {
                    (i + 1).min(v.len().saturating_sub(1))
                } else {
                    i.saturating_sub(1)
                };
                v.get(j).map(|l| ViewKind::Plan(l.id))
            }
            ViewKind::Elevation(id) => {
                let g = m.grids.get(&id).map(|g| g.direction);
                let v = g.map(|d| m.grid_lines(d)).unwrap_or_default();
                let i = v.iter().position(|l| l.id == id).unwrap_or(0);
                let j = if up {
                    (i + 1).min(v.len().saturating_sub(1))
                } else {
                    i.saturating_sub(1)
                };
                v.get(j).map(|l| ViewKind::Elevation(l.id))
            }
            ViewKind::Sheet(id) => {
                let set = m.sheet_set();
                let i = set.iter().position(|s| s.id == id).unwrap_or(0);
                // down the set is the next sheet, as in a file
                let j = if up { i.saturating_sub(1) } else { i + 1 };
                set.get(j).map(|s| ViewKind::Sheet(s.id))
            }
            ViewKind::ThreeD => None,
        };
        if let Some(k) = next {
            self.set_view(k);
        }
    }

    /// Runs the new axes of a direct edit as one transaction.
    pub(crate) fn apply_axes(&mut self, edits: Vec<view2d::AxisEdit>) {
        if edits.is_empty() {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let label = if edits.len() == 1 {
            m.elements
                .get(&edits[0].0)
                .map(|e| e.label())
                .unwrap_or_default()
        } else {
            tra(
                self.locale,
                "ui.sel.count",
                &[("n", &edits.len().to_string())],
            )
        };
        let intent = tra(self.locale, "ui.intent.move", &[("element", &label)]);
        let cmds = edits
            .into_iter()
            .map(|(id, start, end)| Command::SetAxis {
                element: id.to_string(),
                start,
                end,
            })
            .collect();
        self.run(&intent, cmds);
    }

    pub(crate) fn open_path(&mut self, p: &Path) {
        match Session::open(p) {
            Ok(s) => {
                self.set_session(s);
                self.remember(p);
                self.info(tra(
                    self.locale,
                    "ui.status.opened",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    pub(crate) fn file_dialog(&self) -> rfd::FileDialog {
        rfd::FileDialog::new().add_filter(
            tr(self.locale, "ui.file.filter"),
            &[app_api::core_bim::FILE_EXTENSION],
        )
    }

    pub(crate) fn action_open(&mut self) {
        if let Some(p) = self.file_dialog().pick_file() {
            self.open_path(&p);
        }
    }

    pub(crate) fn action_new(&mut self, name: &str) {
        let Some(p) = self
            .file_dialog()
            .set_file_name(format!("{name}.stcad"))
            .save_file()
        else {
            return;
        };
        let p = app_api::project_path(&p);
        if p.exists() {
            // the system dialog already confirmed the overwrite
            let _ = std::fs::remove_file(&p);
        }
        let created = match self.new_form.template.take() {
            Some(t) => Session::create_from_template(&p, name, self.locale.tag(), &t),
            None => Session::create_in(&p, name, self.locale.tag(), &self.new_workspace),
        };
        match created {
            Ok(s) => {
                self.set_session(s);
                self.remember(&p);
                self.home.prefs.steps.project = true;
                self.info(tra(
                    self.locale,
                    "ui.status.created",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    pub(crate) fn action_save_as(&mut self) {
        let name = self
            .session
            .as_ref()
            .map(|s| s.model().info.name.clone())
            .unwrap_or_default();
        let Some(p) = self
            .file_dialog()
            .set_file_name(format!("{name}.stcad"))
            .save_file()
        else {
            return;
        };
        let Some(s) = self.session.as_mut() else {
            return;
        };
        match s.save_as(&p, true) {
            Ok(p) => {
                self.remember(&p);
                self.info(tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &p.display().to_string())],
                ));
            }
            Err(e) => self.api_error(&e),
        }
    }

    /// Opens example `i` as an unsaved project to explore.
    pub(crate) fn action_example(&mut self, i: usize) {
        match home::example_session(i, &self.new_workspace, self.locale) {
            Some(s) => {
                self.set_session(s);
                self.home.prefs.steps.example = true;
                self.info(tr(self.locale, "ui.status.example"));
            }
            None => self.error(tr(self.locale, "ui.home.example_failed")),
        }
    }

    pub(crate) fn action_undo(&mut self) {
        let ctx = self.ctx("undo");
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let _ = s.refresh();
        match s.undo(&ctx) {
            Ok(m) => self.info(format!("↶ {m}")),
            Err(e) => self.api_error(&e),
        }
    }

    pub(crate) fn action_redo(&mut self) {
        let ctx = self.ctx("redo");
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let _ = s.refresh();
        match s.redo(&ctx) {
            Ok(m) => self.info(format!("↷ {m}")),
            Err(e) => self.api_error(&e),
        }
    }

    pub(crate) fn action_delete(&mut self) {
        if let Some(id) = self.underlay_selected() {
            return self.delete_underlay(id);
        }
        if let Some(id) = self.annotation_selected() {
            return self.delete_annotation(id);
        }
        if let Some((id, item)) = self.sheet_selected() {
            return self.delete_sheet_selected(id, item);
        }
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let ids: Vec<Id> = self
            .multi
            .iter()
            .copied()
            .filter(|id| m.elements.contains_key(id))
            .collect();
        if ids.is_empty() {
            return;
        }
        let label = if ids.len() == 1 {
            m.elements[&ids[0]].label()
        } else {
            tra(
                self.locale,
                "ui.sel.count",
                &[("n", &ids.len().to_string())],
            )
        };
        let intent = tra(self.locale, "ui.intent.delete", &[("element", &label)]);
        let cmds = ids
            .iter()
            .map(|id| Command::DeleteElement {
                element: id.to_string(),
            })
            .collect();
        if self.run(&intent, cmds) {
            self.select(None, false);
        }
    }

    pub(crate) fn fit(&mut self) {
        if let Some((min, max)) = self
            .session
            .as_ref()
            .and_then(|s| viewport::view_bounds(s.model()))
        {
            self.cam.fit(min, max);
        }
        // a fixed view for screenshots and docs: STCAD_VIEW="x,y,z,distance,yaw°,pitch°"
        if let Some(v) = std::env::var("STCAD_VIEW").ok().and_then(|s| {
            let n: Vec<f64> = s.split(',').filter_map(|t| t.trim().parse().ok()).collect();
            (n.len() == 6).then_some(n)
        }) {
            self.cam.target = viewport::V3::new(v[0], v[1], v[2]);
            self.cam.distance = v[3];
            self.cam.yaw = v[4].to_radians();
            self.cam.pitch = v[5].to_radians();
            self.cam.anim = None;
        }
    }

    pub(crate) fn open_load_form(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        // a slab or a wall selected: a load on its panel (RFC 0008)
        if let Some(e) = self.selected.and_then(|id| m.elements.get(&id))
            && app_api::core_bim::panel_outline(e).is_some()
        {
            return self.open_panel_form(e.id);
        }
        let member = self
            .selected
            .filter(|id| m.elements.get(id).and_then(|e| e.member_kind()).is_some())
            .or_else(|| {
                m.elements
                    .values()
                    .find(|e| e.member_kind() == Some(MemberKind::Beam))
                    .map(|e| e.id)
            });
        self.load_form.element = member;
        // a column selected suggests a horizontal load and its top joint
        if let Some(e) = member.and_then(|id| m.elements.get(&id))
            && let Some(a) = e.axis()
        {
            if e.member_kind() == Some(MemberKind::Column) {
                if self.load_form.direction == app_api::core_bim::LoadDirection::Gravity {
                    self.load_form.direction = app_api::core_bim::LoadDirection::X;
                }
                let top = if a.start.z > a.end.z { a.start } else { a.end };
                self.load_form.position = [top.x, top.y, top.z];
            } else {
                self.load_form.direction = app_api::core_bim::LoadDirection::Gravity;
                self.load_form.position = [a.end.x, a.end.y, a.end.z];
            }
        }
        if self.load_form.case.is_empty() {
            self.load_form.case = "Q".into();
        }
        self.load_form.open = true;
    }

    /// The panel load dialog on a slab or a wall: the point at its centre, the free surface at
    /// a wall's top, the case of the last load.
    pub(crate) fn open_panel_form(&mut self, element: Id) {
        use app_api::core_bim::{ElementKind, PanelLoadKind, WallFrame};
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(e) = m.elements.get(&element) else {
            return;
        };
        let f = &mut self.panel_form;
        if f.element != Some(element) {
            let outline = app_api::core_bim::panel_outline(e).unwrap_or_default();
            let n = outline.len().max(1) as f64;
            let c = outline
                .iter()
                .fold([0.0, 0.0], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n]);
            f.at = c;
            f.from = outline.first().copied().unwrap_or(c);
            f.to = outline.get(1).copied().unwrap_or(c);
            if let Some(w) = WallFrame::of(e) {
                f.z0 = w.top;
            }
        }
        f.element = Some(element);
        // a slab takes no hydrostatic load in the dialog
        if matches!(e.kind, ElementKind::Slab { .. }) && f.kind == PanelLoadKind::Hydrostatic {
            f.kind = PanelLoadKind::Pressure;
        }
        if f.case.is_empty() || !m.load_cases.contains_key(&f.case) {
            f.case = if self.load_form.case.is_empty() {
                "Q".into()
            } else {
                self.load_form.case.clone()
            };
        }
        f.open = true;
    }

    /// The support displacement dialog, on the selected column's base (or the one picked last).
    pub(crate) fn open_imposed_form(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let column = self
            .selected
            .and_then(|id| m.elements.get(&id))
            .filter(|e| e.member_kind().is_some_and(|k| k.is_vertical()));
        if let Some(e) = column
            && let Some(a) = e.axis()
        {
            let p = a.lower();
            self.imposed_form.base = Some(e.id);
            self.imposed_form.position = [p.x, p.y, p.z];
        }
        // a case of indirect actions, else the permanent one
        if !m.load_cases.contains_key(&self.imposed_form.case) {
            self.imposed_form.case = m
                .load_cases
                .iter()
                .find(|(_, c)| c.category == Some(app_api::core_bim::LoadCategory::Indirect))
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| "G".into());
        }
        self.imposed_form.open = true;
    }

    pub(crate) fn open_level_form(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.level_form = LevelForm {
            open: true,
            ..Default::default()
        };
    }

    /// Facts the command registry needs to decide what is available.
    pub(crate) fn cmd_context(&self) -> commands::Context {
        commands::Context {
            has_project: self.session.is_some(),
            // a reference drawing or an annotation picked in the navigator or a view counts as
            // a selection
            selection: self.multi.len().max(usize::from(
                self.underlay_selected().is_some()
                    || self.annotation_selected().is_some()
                    || self.sheet_selected().is_some(),
            )),
            hidden: self.hidden.len(),
            view_2d: self.view_kind.is_2d(),
            sheet: self.open_sheet().is_some(),
            sheets: self
                .session
                .as_ref()
                .is_some_and(|s| !s.model().sheets.is_empty()),
        }
    }

    /// Keyboard shortcuts, all from the command registry. Shortcuts with more modifiers are
    /// tried first (Ctrl+Shift+Z before Ctrl+Z, since egui matches Shift loosely); single keys
    /// never fire while a text field has focus; a command that cannot run leaves its keys alone.
    pub(crate) fn shortcuts(&mut self, ctx: &egui::Context) {
        // the palette counts as typing from the frame it opens (its field gets focus a frame
        // later, and the first letters must not run single-key commands)
        let typing = ctx.memory(|m| m.focused().is_some())
            || self.palette.open
            || self.prefs.is_some()
            || self.building.is_some()
            || self.type_form.ty.is_some()
            || self.backstage.is_some()
            // Home over a project: letters go to its search, Esc back to the project
            || self.home.open
            || self.new_form.open
            || self.level_form.open
            || self.grid_form.open;
        if !typing
            && !self.dialog_open()
            && self.session.is_some()
            && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            if self.note_back() || self.sheet_back() {
                // one step of an annotation tool, or of placing on a sheet
            } else if self.roof_tool.is_some() {
                self.close_roof_tool();
            } else if self.pending.is_some() {
                self.pending = None;
            } else if self.found_tool.is_some() {
                self.found_tool = None;
            } else if self.tool != Tool::Select {
                self.tool = Tool::Select;
            } else {
                self.select(None, false);
                match self.tree_node {
                    panels::TreeNode::Annotation(_) => {
                        self.tree_node = panels::TreeNode::Project;
                    }
                    panels::TreeNode::SheetItem(id, _) => {
                        self.tree_node = panels::TreeNode::Sheet(id);
                    }
                    _ => {}
                }
                self.ghost = None;
            }
        }
        let c = self.cmd_context();
        let mut keyed: Vec<(&KeyboardShortcut, &commands::Spec)> = commands::all()
            .iter()
            .flat_map(|s| s.keys.iter().map(move |k| (k, s)))
            .collect();
        let weight = |m: Modifiers| {
            [m.command || m.ctrl, m.shift, m.alt]
                .iter()
                .filter(|b| **b)
                .count()
        };
        keyed.sort_by_key(|(k, _)| std::cmp::Reverse(weight(k.modifiers)));
        for (k, s) in keyed {
            if (typing && !s.global) || s.available(&c).is_err() {
                continue;
            }
            if ctx.input_mut(|i| i.consume_shortcut(k)) {
                self.dispatch(ctx, s.action.clone());
                return;
            }
        }
    }

    pub(crate) fn ribbon(&mut self, ui: &mut Ui) {
        let logo = self.logo_small(ui.ctx(), 20.0).id();
        let (proposals, issues) = self
            .session
            .as_ref()
            .map(|s| (s.proposal_count(), self.issues.len()))
            .unwrap_or((0, 0));
        let state = ribbon::State {
            locale: self.locale,
            cmd: self.cmd_context(),
            units: self.units,
            theme: self.theme,
            has_results: self.results.is_some(),
            has_checks: self
                .selected
                .is_some_and(|id| self.checks.iter().any(|c| c.element == id)),
            properties_open: self.panel_open(Panel::Properties),
            quick_access: &self.quick_access,
            collapsed: self.ribbon_collapsed,
            backstage: self.backstage.is_some(),
            home: (self.session.is_none() || self.home.open) && self.backstage.is_none(),
            open_panels: Panel::TOGGLABLE
                .into_iter()
                .filter(|p| self.panel_open(*p))
                .collect(),
            has_session: self.session.is_some(),
            has_selection: self.selected.is_some(),
            view: &self.view,
            proposals,
            issues,
            recent: &self.recent,
            checks_filter: self.checks_filter,
            selection: self.multi.len(),
            nbr8681: self.session.is_some() && self.nbr8681(),
            has_building: self
                .session
                .as_ref()
                .is_some_and(|s| s.model().building.is_some()),
            detailed: self.session.as_ref().is_none_or(|s| {
                s.model().detailing.level_of_detail == app_api::core_bim::LevelOfDetail::Detailed
            }),
            codes: self
                .session
                .as_ref()
                .map(|s| s.active_codes())
                .unwrap_or_default(),
            solver: self
                .session
                .as_ref()
                .map(|s| s.solver())
                .unwrap_or_default(),
            slabs: self
                .session
                .as_ref()
                .map(|s| s.slab_model())
                .unwrap_or_default(),
            view_kind: self.view_kind,
            levels: self
                .session
                .as_ref()
                .map(|s| {
                    let mut v: Vec<_> = s.model().levels.values().collect();
                    v.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
                    v.into_iter().map(|l| (l.id, l.name.clone())).collect()
                })
                .unwrap_or_default(),
            grids: self
                .session
                .as_ref()
                .map(|s| {
                    let m = s.model();
                    [GridDirection::X, GridDirection::Y]
                        .into_iter()
                        .flat_map(|d| m.grid_lines(d))
                        .map(|g| (g.id, g.name.clone()))
                        .collect()
                })
                .unwrap_or_default(),
            sheets: self
                .session
                .as_ref()
                .map(|s| {
                    let set = s.model().sheet_set();
                    set.iter().map(|s| (s.id, s.number.clone())).collect()
                })
                .unwrap_or_default(),
            images: self
                .session
                .as_ref()
                .map(|s| s.model().images.keys().cloned().collect())
                .unwrap_or_default(),
            sheet_color: self.sheets.color,
            annotating: self.note_tool.as_ref().map(|t| t.tool),
            placing: matches!(self.tool, Tool::Place(_)),
            title: &self.title,
            logo: Some(logo),
        };
        if let Some(action) = ribbon::show(ui, &mut self.ribbon_tab, &state) {
            let ctx = ui.ctx().clone();
            // a command from the ribbon works on the project: leave Home for it, except the
            // commands about the app itself
            if !matches!(
                action,
                Action::Home
                    | Action::New
                    | Action::Open
                    | Action::FileMenu
                    | Action::Preferences
                    | Action::Help
                    | Action::About
                    | Action::Language(_)
                    | Action::Theme(_)
                    | Action::Units(_)
            ) {
                self.home.open = false;
            }
            self.dispatch(&ctx, action);
        }
    }

    pub(crate) fn dispatch(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Home => self.toggle_home(),
            Action::New => {
                self.new_form.template = None;
                self.new_form.open = true;
                self.new_form.focus = true;
            }
            Action::Open => self.action_open(),
            Action::OpenRecent(p) => self.open_path(&p),
            Action::Example => self.action_example(0),
            Action::SaveAs => self.action_save_as(),
            Action::Close => {
                self.home_snapshot();
                self.session = None;
                self.home.open = false;
                self.home.stale();
            }
            Action::Quit => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Action::Undo => self.action_undo(),
            Action::Redo => self.action_redo(),
            Action::Delete => self.action_delete(),
            Action::Palette => {
                self.palette.open = !self.palette.open;
                self.palette.query.clear();
                self.palette.cursor = 0;
                self.palette.focus = true;
            }
            Action::Theme(p) => {
                self.theme = p;
                ctx.set_theme(p);
            }
            Action::LevelUp => self.step_view(true),
            Action::LevelDown => self.step_view(false),
            Action::Level => self.open_level_form(),
            Action::ImportUnderlay => self.import_underlay(None),
            Action::GridTool(t) => self.start_grid_tool(t),
            Action::Annotate(t) => self.start_note(t),
            Action::SectorGrid => self.sector_form.open = true,
            Action::Truss => self.open_truss(),
            Action::Roof => self.open_roof_tool(),
            Action::Brace(p) => {
                self.found_tool = None;
                self.brace_action(p);
            }
            Action::GridFromDxf => self.grid_from_dxf(),
            Action::Member(kind, family) => {
                self.found_tool = None;
                self.member_action(kind, family)
            }
            Action::Foundation(kind) => self.foundation_action(kind),
            Action::Grids => self.open_grid_wizard(),
            Action::Building => self.open_building(),
            Action::ThreeD => self.set_view(ViewKind::ThreeD),
            Action::Plan(id) => self.set_view(ViewKind::Plan(id)),
            Action::Elevation(id) => self.set_view(ViewKind::Elevation(id)),
            Action::Sheet(id) => self.set_view(ViewKind::Sheet(id)),
            Action::NewSheet => self.open_new_sheet(false),
            Action::GenerateSheets => self.open_new_sheet(true),
            Action::RenumberSheets => self.open_renumber(),
            Action::SheetLibrary => self.open_sheet_library(),
            Action::SheetRevision => self.open_sheet_revision(),
            Action::ExportSheets => self.open_sheet_export(),
            Action::SheetView(v) => self.start_placing(app_api::ContentInput::view(v)),
            Action::SheetDetail => self.sheet_detail_action(),
            Action::SheetTable(table) => self.start_placing(app_api::ContentInput {
                table: Some(table),
                ..Default::default()
            }),
            Action::SheetNote => match self.open_sheet() {
                Some(id) => self.open_note_form(id, None),
                None => self.error(tr(self.locale, "ui.cmd.need_sheet")),
            },
            Action::SheetImage(name) => self.sheet_image_action(name),
            Action::ToggleSheetColor => self.sheets.color = !self.sheets.color,
            Action::Load => self.open_load_form(),
            Action::SupportDisplacement => self.open_imposed_form(),
            Action::CombinationSettings => self.open_combo_settings(),
            Action::RoofWind => self.open_roof_wind(),
            Action::ShowAnalysis => self.request_panel(PanelOp::Show(Panel::Analysis)),
            Action::ShowChecks(code) => {
                self.request_panel(PanelOp::Show(Panel::Checks));
                self.checks_filter = code;
                self.view.color = ColorMode::Utilization;
            }
            Action::ShowIssues => self.request_panel(PanelOp::Show(Panel::Issues)),
            Action::ShowHistory => self.request_panel(PanelOp::Show(Panel::History)),
            Action::ShowScript => self.request_panel(PanelOp::Show(Panel::Script)),
            Action::ShowProposals => self.request_panel(PanelOp::Show(Panel::Proposals)),
            Action::Hide => {
                self.hidden.extend(self.multi.iter().copied());
                self.select(None, false);
            }
            Action::Isolate => {
                if let Some(s) = &self.session {
                    self.hidden = s
                        .model()
                        .elements
                        .keys()
                        .filter(|id| !self.multi.contains(id))
                        .copied()
                        .collect();
                }
            }
            Action::ShowAll => self.hidden.clear(),
            Action::CancelPoint => self.pending = None,
            Action::CheckReport => {
                if let Some(id) = self.selected {
                    self.report_check = self.worst_check(id);
                }
            }
            Action::ToggleQuickAccess(key) => {
                if let Some(i) = self.quick_access.iter().position(|k| *k == key) {
                    self.quick_access.remove(i);
                } else {
                    self.quick_access.push(key);
                }
            }
            Action::ToggleRibbon => self.ribbon_collapsed = !self.ribbon_collapsed,
            Action::FileMenu => {
                self.backstage = match self.backstage {
                    Some(_) => None,
                    None => Some(backstage::Page::Recent),
                }
            }
            Action::TypeProperties => {
                // a project from before types: give its members types first
                let untyped = self.session.as_ref().is_some_and(|s| {
                    s.model().member_types.is_empty()
                        && s.model()
                            .elements
                            .values()
                            .any(|e| e.member_kind().is_some())
                });
                if untyped {
                    self.dispatch(ctx, Action::AssignTypes);
                }
                self.open_type_properties();
            }
            Action::AssignTypes => {
                let intent = tr(self.locale, "ui.intent.assign_types");
                self.run(&intent, vec![Command::AssignMemberTypes {}]);
            }
            Action::Preferences => {
                self.backstage = None;
                self.open_preferences(preferences::Section::General);
            }
            Action::Rename => {
                if self.multi.len() == 1 {
                    self.focus_mark = true;
                    self.request_panel(PanelOp::Show(Panel::Properties));
                }
            }
            Action::ShowPanel(p) => self.request_panel(PanelOp::Show(p)),
            Action::TogglePanel(p) => self.request_panel(PanelOp::Toggle(p)),
            Action::Layout(l) => self.request_panel(PanelOp::Layout(l)),
            Action::ConnectAgent => self.connect_open = true,
            Action::View(v) => self.cam.set_view(v),
            Action::Fit => {
                if self.view_kind == ViewKind::ThreeD {
                    self.fit();
                } else if self.open_sheet().is_some() {
                    self.sheets.fit();
                } else {
                    self.cam2d.fitted = None;
                }
            }
            Action::Color(c) => self.view.color = c,
            Action::ToggleGrid => self.view.show_grid = !self.view.show_grid,
            Action::ToggleLoads => self.view.show_loads = !self.view.show_loads,
            Action::ToggleLabels => self.view.show_labels = !self.view.show_labels,
            Action::ToggleRebar => self.view.show_rebar = !self.view.show_rebar,
            Action::ToggleConnections => self.view.show_connections = !self.view.show_connections,
            Action::ToggleWireframe => self.view.wireframe = !self.view.wireframe,
            Action::ToggleDeformed => self.view.deformed = !self.view.deformed,
            Action::ToggleDetail => {
                use app_api::core_bim::LevelOfDetail;
                let next = match self
                    .session
                    .as_ref()
                    .map(|s| s.model().detailing.level_of_detail)
                {
                    Some(LevelOfDetail::Schematic) => LevelOfDetail::Detailed,
                    _ => LevelOfDetail::Schematic,
                };
                let patch = app_api::DetailingPatch {
                    level_of_detail: Some(next),
                    ..Default::default()
                };
                self.run(
                    "level of detail",
                    vec![app_api::Command::SetDetailingSettings(patch)],
                );
            }
            Action::Language(l) => self.locale = l,
            Action::Units(u) => self.units = u,
            Action::Help => self.help_open = true,
            Action::About => self.about_open = true,
            Action::Solver(k) => {
                if let Some(s) = self.session.as_mut() {
                    s.set_solver(k);
                    self.checks_rev = None;
                }
            }
            Action::Slabs(k) => {
                if let Some(s) = self.session.as_mut() {
                    s.set_slab_model(k);
                    self.checks_rev = None;
                }
            }
            Action::ExportReport => self.export_report(ctx),
            Action::ExportIfc => self.export_ifc(),
            Action::ExportDxf => self.export_dxf(),
            Action::SelectSimilar => self.select_similar(true),
            Action::SelectSameKind => self.select_similar(false),
            Action::ClearSelection => self.select(None, false),
            Action::ZoomSelection => self.fit_selection(),
            Action::Diagram(d) => {
                self.view.diagram = if self.view.diagram == d {
                    viewport::Diagram::None
                } else {
                    d
                };
            }
        }
    }

    /// Saves the model as IFC4.
    pub(crate) fn export_ifc(&mut self) {
        let Some(s) = &self.session else { return };
        let name = s.model().info.name.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("IFC", &["ifc"])
            .set_file_name(format!("{name}.ifc"))
            .save_file()
        else {
            return;
        };
        let text = app_api::export::ifc(
            s.model(),
            &format!("StructureCraft {}", env!("CARGO_PKG_VERSION")),
        );
        match std::fs::write(&path, text) {
            Ok(()) => self.info(tra(
                self.locale,
                "ui.status.saved",
                &[("file", &path.display().to_string())],
            )),
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Saves the current plan or elevation as DXF.
    pub(crate) fn export_dxf(&mut self) {
        use app_api::core_bim::ViewRef;
        let Some(s) = &self.session else { return };
        let m = s.model();
        let (view, label) = match self.view_kind {
            ViewKind::Plan(id) => match m.levels.get(&id) {
                Some(l) => (ViewRef::Plan(id), l.name.clone()),
                None => return,
            },
            ViewKind::Elevation(id) => match m.grids.get(&id) {
                Some(g) => (ViewRef::Elevation(id), g.name.clone()),
                None => return,
            },
            ViewKind::ThreeD | ViewKind::Sheet(_) => {
                return self.error(tr(self.locale, "ui.err.dxf_needs_2d"));
            }
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DXF", &["dxf"])
            .set_file_name(format!("{} - {label}.dxf", m.info.name))
            .save_file()
        else {
            return;
        };
        let dxf = match app_api::export::dxf(m, view, &self.fmt()) {
            Ok(d) => d,
            Err(e) => return self.error(e),
        };
        match std::fs::write(&path, dxf.text) {
            Ok(()) => {
                let mut msg = tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &path.display().to_string())],
                );
                if dxf.loose > 0 {
                    msg.push_str(" · ");
                    msg.push_str(&tra(
                        self.locale,
                        "note.dxf_loose",
                        &[("n", &dxf.loose.to_string())],
                    ));
                }
                self.info(msg)
            }
            Err(e) => self.error(e.to_string()),
        }
    }

    /// Saves the HTML design report (every code) and opens it in the browser.
    pub(crate) fn export_report(&mut self, ctx: &egui::Context) {
        let fmt = self.fmt();
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let name = s.model().info.name.clone();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("HTML", &["html"])
            .set_file_name(format!("{name} - report.html"))
            .save_file()
        else {
            return;
        };
        let checks = s.check_all();
        let generator = format!("StructureCraft {}", env!("CARGO_PKG_VERSION"));
        let html = app_api::report::html_report(
            s.model(),
            &checks,
            &fmt,
            &app_api::report::trace(s, &generator),
        );
        match std::fs::write(&path, html) {
            Ok(()) => {
                self.info(tra(
                    self.locale,
                    "ui.status.saved",
                    &[("file", &path.display().to_string())],
                ));
                let url = format!("file:///{}", path.display().to_string().replace('\\', "/"));
                ctx.open_url(egui::OpenUrl::new_tab(url));
            }
            Err(e) => self.error(e.to_string()),
        }
    }
}
