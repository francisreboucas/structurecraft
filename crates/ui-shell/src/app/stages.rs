//! Stages of the workflow in the window (RFC 0015 §1–2).
//!
//! A stage is a preset of **view state**, never of the model: the ribbon's task tab, the
//! panels, what the viewport draws and which catalog items are offered. The user can tune a
//! stage (move panels, switch layers); the tuning is kept per stage and "Reset stage" puts the
//! preset back. **Free** mode (`stage: None`) is the window with every tab at once.
//!
//! Stage changes are queued and applied at the start of a frame, while the dock tree is in
//! place (it is taken out while the panels are drawn).

use app_api::components::{Category, Discipline};
use app_api::stages::{self, Facts, StageId};

use super::*;

/// Storage key of the current stage ("structure"…, or "free").
pub(crate) const STAGE_KEY: &str = "stage";
/// Storage key of each stage's panel arrangement (a JSON map of stage id → dock).
pub(crate) const STAGE_DOCKS_KEY: &str = "dock.stages.v1";

/// The key a stage's tuning is kept under.
pub(crate) fn key(stage: Option<StageId>) -> &'static str {
    stage.map_or("free", StageId::id)
}

pub(crate) fn parse(id: &str) -> Option<Option<StageId>> {
    if id == "free" {
        Some(None)
    } else {
        StageId::from_id(id).map(Some)
    }
}

/// The panel layout of a stage, and the panels it brings to the front.
fn panel_preset(stage: Option<StageId>) -> (Layout, &'static [Panel]) {
    match stage {
        None => (Layout::Modeling, &[]),
        Some(StageId::Structure) => (Layout::Modeling, &[Panel::Navigator, Panel::Properties]),
        Some(StageId::Loads) => (Layout::Modeling, &[Panel::Navigator, Panel::Properties]),
        Some(StageId::Analytical) => (Layout::Modeling, &[Panel::Properties, Panel::Issues]),
        Some(StageId::Analysis) => (Layout::Analysis, &[Panel::Checks, Panel::Analysis]),
        Some(StageId::Detailing) => (Layout::Modeling, &[Panel::Components, Panel::Checks]),
        Some(StageId::Documents) => (Layout::Review, &[Panel::Issues]),
    }
}

/// What the viewport draws in a stage. The grid and the labels are the user's and are kept.
fn view_preset(stage: Option<StageId>, current: &ViewOptions) -> ViewOptions {
    let mut v = *current;
    let Some(stage) = stage else {
        return v;
    };
    v.diagram = Diagram::None;
    v.show_rebar = false;
    v.show_loads = false;
    v.color = ColorMode::Material;
    match stage {
        StageId::Structure | StageId::Analytical => {}
        StageId::Loads => v.show_loads = true,
        StageId::Analysis | StageId::Documents => v.color = ColorMode::Utilization,
        StageId::Detailing => v.show_rebar = true,
    }
    v
}

impl StructureApp {
    /// Asks for a stage (or Free mode); applied at the start of the next frame.
    pub(crate) fn request_stage(&mut self, target: Option<StageId>, ctx: &egui::Context) {
        self.stage_request = Some(target);
        ctx.request_repaint();
    }

    /// The stage after (or before) the current one; Free mode goes to the first stage.
    pub(crate) fn step_stage(&mut self, forward: bool, ctx: &egui::Context) {
        let target = match self.stage {
            None => Some(StageId::Structure),
            Some(s) if forward => Some(s.next().unwrap_or(s)),
            Some(s) => Some(s.previous().unwrap_or(s)),
        };
        self.request_stage(target, ctx);
    }

    /// Puts the current stage's panels and display back as its preset.
    pub(crate) fn reset_stage(&mut self) {
        let k = key(self.stage);
        self.stage_docks.remove(k);
        self.stage_views.remove(k);
        self.apply_panel_preset(self.stage);
        self.view = view_preset(self.stage, &self.view);
    }

    fn apply_panel_preset(&mut self, stage: Option<StageId>) {
        let (layout, front) = panel_preset(stage);
        if stage.is_some() {
            self.dock = Some(layout.build());
        }
        for p in front {
            self.request_panel(PanelOp::Show(*p));
        }
    }

    /// Applies a queued stage change: keeps the tuning of the stage being left, restores (or
    /// presets) the one of the stage entered, and shows its task tab.
    pub(crate) fn apply_stage_request(&mut self) {
        let Some(target) = self.stage_request.take() else {
            return;
        };
        if self.dock.is_none() {
            // drawn right now: try again next frame
            self.stage_request = Some(target);
            return;
        }
        if target != self.stage {
            if let Some(d) = &self.dock {
                self.stage_docks.insert(key(self.stage), d.clone());
            }
            self.stage_views.insert(key(self.stage), self.view);
            let k = key(target);
            match self.stage_docks.get(k) {
                Some(d) => self.dock = Some(d.clone()),
                None => self.apply_panel_preset(target),
            }
            self.view = match self.stage_views.get(k) {
                Some(v) => *v,
                None => view_preset(target, &self.view),
            };
            self.stage = target;
        }
        self.ribbon_tab = if target.is_some() {
            ribbon::Tab::Stage
        } else {
            ribbon::Tab::Model
        };
        self.tab_before_selection = None;
        if self.ribbon_collapsed {
            self.ribbon_collapsed = false;
        }
    }

    /// Recomputes the status of the stages when the model, its results or its checks change,
    /// and, once the analysis of a project just opened has arrived, goes to its first stage
    /// that is not done.
    pub(crate) fn sync_stages(&mut self) {
        let Some(s) = &self.session else {
            self.stage_status.clear();
            self.disciplines.clear();
            self.code_disciplines.clear();
            return;
        };
        let running = self.analyzing();
        let k = (
            s.model().revision,
            self.checks_gen,
            running,
            self.issues_rev,
        );
        if self.stage_status_key != Some(k) {
            let facts = Facts {
                issues: &self.issues,
                checks: &self.checks,
                running,
            };
            self.stage_status = stages::status(s, &facts);
            self.disciplines = stages::disciplines(s);
            self.code_disciplines = stages::code_disciplines(s);
            self.stage_status_key = Some(k);
        }
        if self.stage_open_pending && !running {
            self.stage_open_pending = false;
            if self.stage.is_some() {
                let first = stages::first_unfinished(&self.stage_status);
                self.stage_request = Some(Some(first));
            }
        }
    }

    /// In a stage, the components panel lists only the domains the project uses.
    pub(crate) fn stage_shows_discipline(&self, d: Discipline) -> bool {
        self.stage.is_none() || d == Discipline::General || self.disciplines.contains(&d)
    }

    /// In a stage, the components panel lists what the stage is about: assemblies while the
    /// structure is laid out, joining details while it is detailed (RFC 0015 §3).
    pub(crate) fn stage_shows_category(&self, c: Category) -> bool {
        match (self.stage, c.joins()) {
            (_, None) => true,
            (Some(StageId::Structure), Some(joins)) => !joins,
            (Some(StageId::Detailing), Some(joins)) => joins,
            _ => true,
        }
    }

    /// Restores the stage and each stage's panels from the app settings.
    pub(crate) fn load_stage_settings(&mut self, get: &dyn Fn(&str) -> Option<String>) {
        if let Some(stage) = get(STAGE_KEY).as_deref().and_then(parse) {
            self.stage = stage;
        }
        if let Some(map) = get(STAGE_DOCKS_KEY)
            .and_then(|j| serde_json::from_str::<BTreeMap<String, String>>(&j).ok())
        {
            for (id, json) in map {
                if let (Some(stage), Some(dock)) = (parse(&id), workspace::load(&json)) {
                    self.stage_docks.insert(key(stage), dock);
                }
            }
        }
        self.ribbon_tab = if self.stage.is_some() {
            ribbon::Tab::Stage
        } else {
            ribbon::Tab::Model
        };
    }

    pub(crate) fn save_stage_settings(&self, storage: &mut dyn eframe::Storage) {
        storage.set_string(STAGE_KEY, key(self.stage).into());
        let map: BTreeMap<&str, String> = self
            .stage_docks
            .iter()
            .filter(|(k, _)| **k != key(self.stage))
            .filter_map(|(k, d)| workspace::save(d).map(|j| (*k, j)))
            .collect();
        storage.set_string(
            STAGE_DOCKS_KEY,
            serde_json::to_string(&map).unwrap_or_default(),
        );
    }

    /// Designs the reinforcement of the concrete elements with the project's concrete code,
    /// as a proposal the user reviews and applies in the Proposals panel (RFC 0011).
    pub(crate) fn design_reinforcement(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let code = s
            .active_codes()
            .into_iter()
            .find(|c| concrete_domain::bending::code_of(c).is_some());
        let Some(code) = code else {
            return self.error(tr(self.locale, "ui.err.no_concrete_code"));
        };
        let d = match app_api::detailing::design(s, code) {
            Ok(d) => d,
            Err(e) => return self.error(e.to_string()),
        };
        if d.commands.is_empty() && d.unresolved.is_empty() {
            return;
        }
        let ctx = ExecContext::local_human(Origin::Gui, "design reinforcement");
        if !d.commands.is_empty()
            && let Err(e) = s.preview(&d.commands, &ctx)
        {
            return self.error(e.to_string());
        }
        let l = self.locale;
        let count = d.designed.len().to_string();
        self.info(tra(
            l,
            "ui.status.reinforcement_proposed",
            &[("count", &count)],
        ));
        if !d.unresolved.is_empty() {
            let list = d
                .unresolved
                .iter()
                .take(6)
                .cloned()
                .collect::<Vec<_>>()
                .join("; ");
            let n = d.unresolved.len().to_string();
            self.error(tra(
                l,
                "ui.status.reinforcement_unresolved",
                &[("count", &n), ("list", &list)],
            ));
        }
        self.request_panel(PanelOp::Show(Panel::Proposals));
    }

    /// Saves the bending schedule of every reinforced element (CSV).
    pub(crate) fn export_bar_schedule(&mut self) {
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("CSV", &["csv"])
            .set_file_name(format!("{} - bending schedule.csv", m.info.name))
            .save_file()
        else {
            return;
        };
        let rows = app_api::schedule::bending_schedule(m, false);
        self.write_file(&path, app_api::schedule::schedule_csv(&rows));
    }

    /// Saves the bill of materials (text).
    pub(crate) fn export_material_list(&mut self) {
        let fmt = self.fmt();
        let Some(s) = &self.session else { return };
        let m = s.model();
        let Some(path) = rfd::FileDialog::new()
            .add_filter("TXT", &["txt"])
            .set_file_name(format!("{} - bill of materials.txt", m.info.name))
            .save_file()
        else {
            return;
        };
        let list = app_api::bom::material_list(m);
        self.write_file(&path, app_api::bom::material_text(&list, &fmt));
    }

    fn write_file(&mut self, path: &Path, text: String) {
        match std::fs::write(path, text) {
            Ok(()) => self.info(tra(
                self.locale,
                "ui.status.saved",
                &[("file", &path.display().to_string())],
            )),
            Err(e) => self.error(e.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_keys_round_trip() {
        assert_eq!(parse(key(None)), Some(None));
        for s in StageId::ALL {
            assert_eq!(parse(key(Some(s))), Some(Some(s)));
        }
        assert_eq!(parse("nope"), None);
    }

    #[test]
    fn presets_follow_the_stage() {
        let v = ViewOptions::default();
        assert!(view_preset(Some(StageId::Loads), &v).show_loads);
        assert!(!view_preset(Some(StageId::Structure), &v).show_loads);
        assert_eq!(
            view_preset(Some(StageId::Analysis), &v).color,
            ColorMode::Utilization
        );
        assert!(view_preset(Some(StageId::Detailing), &v).show_rebar);
        // Free mode keeps what the user had
        let mut mine = v;
        mine.show_rebar = true;
        assert!(view_preset(None, &mine).show_rebar);
    }
}
