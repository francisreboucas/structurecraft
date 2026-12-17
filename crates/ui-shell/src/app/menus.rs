//! Context menus (right click without dragging). Every item that the command registry knows is
//! drawn from it — same name and shortcut as in the ribbon and the palette; an item that cannot
//! run now stays visible, greyed, with the reason as its tooltip. Groups always come in the same
//! order: act → navigate → select → edit → destructive (Delete last, in the error color).

use super::*;
use crate::annot2d::NoteTool;

impl StructureApp {
    /// A registered command as a menu item; runs it when clicked.
    pub(crate) fn menu_cmd(&mut self, ui: &mut Ui, action: Action) {
        let ctx = ui.ctx().clone();
        let Some(spec) = commands::get(&action) else {
            return;
        };
        let avail = spec.available(&self.cmd_context());
        let mut b = egui::Button::new(spec.title(self.locale));
        if let Some(k) = spec.shortcut_text(&ctx) {
            b = b.shortcut_text(k);
        }
        let r = ui.add_enabled(avail.is_ok(), b);
        let r = match avail {
            Err(why) => r.on_disabled_hover_text(tr(self.locale, why)),
            Ok(()) => r,
        };
        if r.clicked() {
            ui.close();
            self.dispatch(&ctx, action);
        }
    }

    /// A plain item for actions the registry does not list (or that need a custom label).
    fn menu_item(&mut self, ui: &mut Ui, label: String, enabled: bool, action: Action) {
        if ui.add_enabled(enabled, egui::Button::new(label)).clicked() {
            ui.close();
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, action);
        }
    }

    /// The governing check (highest ratio) of an element, to open its calculation record.
    pub(crate) fn worst_check(&self, id: Id) -> Option<(Id, String, String)> {
        self.checks
            .iter()
            .filter(|c| c.element == id)
            .max_by(|a, b| a.utilization.total_cmp(&b.utilization))
            .map(|c| (c.element, c.code.clone(), c.check.clone()))
    }

    /// Menu of the model view: of the element under the pointer, of the active tool, or of
    /// empty space.
    pub(crate) fn model_menu(&mut self, ui: &mut Ui) {
        ui.set_min_width(220.0);
        if matches!(self.tool, Tool::Place(_)) {
            return self.tool_menu(ui);
        }
        if let Some(id) = self.menu_note {
            return self.annotation_menu(ui, id);
        }
        match self.menu_target {
            Some(id) => self.element_menu(ui, id, false),
            None => self.empty_menu(ui),
        }
    }

    /// Menu of one element (or of the whole selection it belongs to).
    pub(crate) fn element_menu(&mut self, ui: &mut Ui, id: Id, from_navigator: bool) {
        let l = self.locale;
        let n = self.multi.len();
        if n > 1 {
            ui.label(
                RichText::new(tra(l, "ui.menu.selection_count", &[("n", &n.to_string())]))
                    .small()
                    .weak(),
            );
            ui.separator();
        }
        if ui
            .button(RichText::new(tr(l, "ui.panel.properties")).strong())
            .clicked()
        {
            ui.close();
            self.request_panel(PanelOp::Show(Panel::Properties));
        }
        self.menu_cmd(ui, Action::TypeProperties);
        let worst = self.worst_check(id);
        let r = ui.add_enabled(
            worst.is_some(),
            egui::Button::new(tr(l, "ui.menu.check_report")),
        );
        let r = r.on_disabled_hover_text(tr(l, "ui.menu.no_checks"));
        if r.clicked() {
            ui.close();
            self.report_check = worst;
        }
        let has_results = self.results.is_some();
        ui.add_enabled_ui(has_results, |ui| {
            ui.menu_button(tr(l, "ui.menu.diagrams"), |ui| {
                for d in [Diagram::Moment, Diagram::Shear, Diagram::Axial] {
                    self.menu_cmd(ui, Action::Diagram(d));
                }
            });
        });
        ui.separator();
        let _ = from_navigator;
        self.menu_cmd(ui, Action::ZoomSelection);
        self.menu_cmd(ui, Action::Isolate);
        self.menu_cmd(ui, Action::Hide);
        ui.separator();
        ui.menu_button(tr(l, "ui.menu.select"), |ui| {
            self.menu_cmd(ui, Action::SelectSimilar);
            self.menu_cmd(ui, Action::SelectSameKind);
            self.menu_cmd(ui, Action::ClearSelection);
        });
        ui.separator();
        let ctx = ui.ctx().clone();
        let del = egui::Button::new(
            RichText::new(tr(l, "ui.action.delete")).color(crate::theme::of(ui).error),
        )
        .shortcut_text(
            commands::get(&Action::Delete)
                .and_then(|s| s.shortcut_text(&ctx))
                .unwrap_or_default(),
        );
        if ui.add(del).clicked() {
            ui.close();
            self.dispatch(&ctx, Action::Delete);
        }
    }

    /// Menu of empty space in the model view.
    fn empty_menu(&mut self, ui: &mut Ui) {
        let l = self.locale;
        ui.menu_button(tr(l, "ui.menu.create"), |ui| {
            for (kind, family) in [
                (MemberKind::Beam, MaterialFamily::Steel),
                (MemberKind::Column, MaterialFamily::Steel),
                (MemberKind::Brace, MaterialFamily::Steel),
                (MemberKind::Beam, MaterialFamily::Concrete),
                (MemberKind::Column, MaterialFamily::Concrete),
                (MemberKind::Wall, MaterialFamily::Concrete),
            ] {
                if kind == MemberKind::Beam && family == MaterialFamily::Concrete {
                    ui.separator();
                }
                self.menu_cmd(ui, Action::Member(kind, family));
            }
            ui.separator();
            self.menu_cmd(ui, Action::Load);
            self.menu_cmd(ui, Action::SupportDisplacement);
            ui.separator();
            self.menu_cmd(ui, Action::Level);
            self.menu_cmd(ui, Action::Grids);
            ui.separator();
            for t in [NoteTool::Dimension, NoteTool::Text, NoteTool::Tag] {
                self.menu_cmd(ui, Action::Annotate(t));
            }
        });
        ui.separator();
        self.menu_cmd(ui, Action::Fit);
        ui.menu_button(tr(l, "ui.menu.views"), |ui| {
            self.menu_cmd(ui, Action::ThreeD);
            for v in [View::Iso, View::Top, View::Front, View::Side] {
                self.menu_cmd(ui, Action::View(v));
            }
        });
        ui.menu_button(tr(l, "ui.menu.show"), |ui| {
            let v = self.view;
            for (on, a) in [
                (v.wireframe, Action::ToggleWireframe),
                (v.deformed, Action::ToggleDeformed),
                (v.show_grid, Action::ToggleGrid),
                (v.show_loads, Action::ToggleLoads),
                (v.show_labels, Action::ToggleLabels),
                (v.show_rebar, Action::ToggleRebar),
                (v.show_connections, Action::ToggleConnections),
            ] {
                let title = commands::get(&a).map(|s| s.title(l)).unwrap_or_default();
                let mut v = on;
                if ui.checkbox(&mut v, title).clicked() {
                    ui.close();
                    let ctx = ui.ctx().clone();
                    self.dispatch(&ctx, a);
                }
            }
        });
        ui.menu_button(tr(l, "ui.menu.color_by"), |ui| {
            self.menu_cmd(ui, Action::Color(ColorMode::Utilization));
            self.menu_cmd(ui, Action::Color(ColorMode::Material));
        });
        ui.separator();
        self.menu_cmd(ui, Action::ShowAll);
        self.menu_cmd(ui, Action::ClearSelection);
    }

    /// Menu while a placement tool is active.
    fn tool_menu(&mut self, ui: &mut Ui) {
        let l = self.locale;
        if self.pending.is_some() {
            self.menu_item(ui, tr(l, "ui.menu.undo_point"), true, Action::CancelPoint);
        }
        let b = egui::Button::new(tr(l, "ui.menu.cancel_tool")).shortcut_text("Esc");
        if ui.add(b).clicked() {
            ui.close();
            self.pending = None;
            self.tool = Tool::Select;
        }
    }

    /// Menu of a level row in the navigator.
    /// Context menu of a reference drawing (navigator).
    pub(crate) fn underlay_menu(&mut self, ui: &mut Ui, id: Id) {
        let l = self.locale;
        let Some(u) = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .cloned()
        else {
            return;
        };
        if ui.button(tr(l, "ui.menu.open_plan")).clicked() {
            ui.close();
            self.set_view(ViewKind::Plan(u.level));
            self.pick_underlay(id);
        }
        if ui
            .add_enabled(!u.locked, egui::Button::new(tr(l, "ui.underlay.align")))
            .clicked()
        {
            ui.close();
            self.start_align(id);
        }
        if ui.button(tr(l, "ui.underlay.reload")).clicked() {
            ui.close();
            self.reload_underlay(id);
        }
        let lock = if u.locked {
            "ui.underlay.unlock"
        } else {
            "ui.underlay.lock"
        };
        if ui.button(tr(l, lock)).clicked() {
            ui.close();
            self.edit_underlay(
                id,
                super::underlays::Patch {
                    locked: Some(!u.locked),
                    ..Default::default()
                }
                .cmd(id),
            );
        }
        ui.separator();
        if ui.button(tr(l, "ui.underlay.delete")).clicked() {
            ui.close();
            self.delete_underlay(id);
        }
    }

    pub(crate) fn level_menu(&mut self, ui: &mut Ui, level: Option<Id>) {
        let l = self.locale;
        if let Some(lid) = level {
            if ui
                .button(RichText::new(tr(l, "ui.menu.open_plan")).strong())
                .clicked()
            {
                ui.close();
                self.set_view(ViewKind::Plan(lid));
            }
            if ui.button(tr(l, "ui.action.import_underlay")).clicked() {
                ui.close();
                self.import_underlay(Some(lid));
            }
            ui.separator();
        }
        let ids: BTreeSet<Id> = self
            .session
            .as_ref()
            .map(|s| {
                s.model()
                    .elements
                    .values()
                    .filter(|e| e.level == level)
                    .map(|e| e.id)
                    .collect()
            })
            .unwrap_or_default();
        let any = !ids.is_empty();
        if ui
            .add_enabled(any, egui::Button::new(tr(l, "ui.menu.select_level")))
            .clicked()
        {
            ui.close();
            self.select_many(ids.clone());
        }
        if ui
            .add_enabled(any, egui::Button::new(tr(l, "ui.menu.isolate_level")))
            .clicked()
        {
            ui.close();
            self.select_many(ids);
            let ctx = ui.ctx().clone();
            self.dispatch(&ctx, Action::Isolate);
        }
        self.menu_cmd(ui, Action::ShowAll);
    }

    /// Menu of a row of the checks table.
    pub(crate) fn check_menu(&mut self, ui: &mut Ui, element: Id, code: &str, check: &str) {
        let l = self.locale;
        if ui
            .button(RichText::new(tr(l, "ui.menu.check_report")).strong())
            .clicked()
        {
            ui.close();
            self.report_check = Some((element, code.to_string(), check.to_string()));
        }
        if ui.button(tr(l, "ui.menu.select_in_model")).clicked() {
            ui.close();
            self.select(Some(element), false);
        }
        if ui
            .button(tr(l, "ui.rb.zoom_selection").replace('|', " "))
            .clicked()
        {
            ui.close();
            self.select(Some(element), false);
            self.fit_selection();
        }
        ui.separator();
        let alias = code.split(':').next().unwrap_or(code).to_string();
        if ui
            .button(tra(
                l,
                "ui.menu.filter_code",
                &[("code", &alias.to_uppercase())],
            ))
            .clicked()
        {
            ui.close();
            self.checks_filter = self
                .ws()
                .codes
                .iter()
                .copied()
                .find(|c| c.split(':').next() == Some(alias.as_str()));
        }
    }

    /// Menu of an issue row: go to the element.
    pub(crate) fn issue_menu(&mut self, ui: &mut Ui, element: Option<Id>, text: &str) {
        let l = self.locale;
        if ui
            .add_enabled(
                element.is_some(),
                egui::Button::new(RichText::new(tr(l, "ui.menu.go_to_element")).strong()),
            )
            .clicked()
        {
            ui.close();
            self.select(element, false);
            self.fit_selection();
        }
        if ui.button(tr(l, "ui.menu.copy_message")).clicked() {
            ui.close();
            ui.ctx().copy_text(text.to_string());
        }
    }

    /// The model drawn in the views: the session's, minus hidden elements (cached per
    /// revision and hidden set).
    pub(crate) fn refresh_visible_model(&mut self) {
        let Some(s) = &self.session else {
            self.visible = None;
            return;
        };
        if self.hidden.is_empty() {
            self.visible = None;
            return;
        }
        let rev = s.model().revision;
        if self
            .visible
            .as_ref()
            .is_some_and(|(r, h, _)| *r == rev && *h == self.hidden)
        {
            return;
        }
        let mut m = s.model().clone();
        m.elements.retain(|id, _| !self.hidden.contains(id));
        self.visible = Some((rev, self.hidden.clone(), m));
    }
}
