//! Reference drawings of the levels (DXF/DWG underlays): import, reload, edit, align and
//! delete. Each change is one command, so it is undone like any other.

use super::*;

impl StructureApp {
    /// The reference drawing picked in the navigator or the plan, while no element is selected.
    pub(crate) fn underlay_selected(&self) -> Option<Id> {
        let panels::TreeNode::Underlay(id) = self.tree_node else {
            return None;
        };
        (self.multi.is_empty()
            && self
                .session
                .as_ref()
                .is_some_and(|s| s.model().underlays.contains_key(&id)))
        .then_some(id)
    }

    /// Picks a reference drawing: no element selected, its properties in the panel.
    pub(crate) fn pick_underlay(&mut self, id: Id) {
        self.select(None, false);
        self.tree_node = panels::TreeNode::Underlay(id);
    }

    /// The level an import goes to: the one given, the current plan's, or the one picked in
    /// the navigator.
    fn import_level(&self, level: Option<Id>) -> Option<Id> {
        level
            .or(match self.view_kind {
                ViewKind::Plan(l) => Some(l),
                _ => None,
            })
            .or(match &self.tree_node {
                panels::TreeNode::Level(l) => Some(*l),
                panels::TreeNode::Underlay(u) => self
                    .session
                    .as_ref()
                    .and_then(|s| s.model().underlays.get(u))
                    .map(|u| u.level),
                _ => None,
            })
    }

    /// Asks for a DXF or DWG and lays it under a level's plan, then opens that plan with the
    /// drawing picked.
    pub(crate) fn import_underlay(&mut self, level: Option<Id>) {
        let l = self.locale;
        let Some(level) = self.import_level(level) else {
            return self.error(tr(l, "ui.underlay.need_level"));
        };
        let Some(path) = rfd::FileDialog::new()
            .add_filter("DXF / DWG", &["dxf", "dwg"])
            .pick_file()
        else {
            return;
        };
        let imported = match app_api::underlay_import::read(&path, None) {
            Ok(i) => i,
            Err(e) => return self.error(e),
        };
        let Some(s) = &self.session else { return };
        let m = s.model();
        let level_name = m
            .levels
            .get(&level)
            .map(|lv| lv.name.clone())
            .unwrap_or_default();
        let before: BTreeSet<Id> = m.underlays.keys().copied().collect();
        let count: usize = imported
            .layers
            .iter()
            .map(|x| x.polylines.len() + x.texts.len())
            .sum();
        let intent = tra(l, "ui.intent.import_underlay", &[("name", &imported.name)]);
        let ok = self.run(
            &intent,
            vec![Command::CreateUnderlay {
                level: level.to_string(),
                name: imported.name.clone(),
                source: imported.source.clone(),
                format: imported.format.clone(),
                unit_scale: imported.unit_scale,
                layers: imported.layers,
                offset: [0.0, 0.0],
                rotation: 0.0,
            }],
        );
        if !ok {
            return;
        }
        let new = self.session.as_ref().and_then(|s| {
            s.model()
                .underlays
                .keys()
                .find(|id| !before.contains(id))
                .copied()
        });
        let mut msg = tra(
            l,
            "ui.underlay.imported",
            &[
                ("name", &imported.name),
                ("level", &level_name),
                ("n", &count.to_string()),
            ],
        );
        if !imported.units_known {
            msg.push_str(" · ");
            msg.push_str(&tra(
                l,
                "ui.underlay.units_guess",
                &[("units", unit_name(imported.unit_scale))],
            ));
        }
        if imported.skipped > 0 {
            msg.push_str(" · ");
            msg.push_str(&tra(
                l,
                "ui.underlay.skipped",
                &[("n", &imported.skipped.to_string())],
            ));
        }
        self.info(msg);
        self.set_view(ViewKind::Plan(level));
        self.cam2d.fitted = None;
        if let Some(id) = new {
            self.pick_underlay(id);
        }
    }

    /// Reads the drawing's file again (in the units it was imported with), keeping its
    /// placement and which layers are shown. A file that moved is asked for.
    pub(crate) fn reload_underlay(&mut self, id: Id) {
        let l = self.locale;
        let Some(u) = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .cloned()
        else {
            return;
        };
        let mut path = PathBuf::from(&u.source);
        if !path.is_file() {
            self.info(tra(l, "ui.underlay.reload_missing", &[("file", &u.source)]));
            let Some(p) = rfd::FileDialog::new()
                .add_filter("DXF / DWG", &["dxf", "dwg"])
                .pick_file()
            else {
                return;
            };
            path = p;
        }
        let imported = match app_api::underlay_import::read(&path, Some(u.unit_scale)) {
            Ok(i) => i,
            Err(e) => return self.error(e),
        };
        let intent = tra(l, "ui.intent.underlay_edit", &[("name", &u.name)]);
        let cmd = Patch {
            source: Some(imported.source),
            layers: Some(imported.layers),
            ..Default::default()
        }
        .cmd(id);
        if self.run(&intent, vec![cmd]) {
            self.info(tra(l, "ui.underlay.reloaded", &[("name", &u.name)]));
        }
    }

    /// Runs one edit of a reference drawing.
    pub(crate) fn edit_underlay(&mut self, id: Id, cmd: Command) {
        let name = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .map(|u| u.name.clone())
            .unwrap_or_default();
        let intent = tra(self.locale, "ui.intent.underlay_edit", &[("name", &name)]);
        self.run(&intent, vec![cmd]);
    }

    pub(crate) fn delete_underlay(&mut self, id: Id) {
        let Some(name) = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .map(|u| u.name.clone())
        else {
            return;
        };
        let intent = tra(self.locale, "ui.intent.underlay_delete", &[("name", &name)]);
        if self.run(
            &intent,
            vec![Command::DeleteUnderlay {
                underlay: id.to_string(),
            }],
        ) {
            self.tree_node = panels::TreeNode::Project;
            if self.align.as_ref().is_some_and(|a| a.0 == id) {
                self.align = None;
            }
        }
    }

    /// Starts the align tool on a drawing, in its level's plan.
    pub(crate) fn start_align(&mut self, id: Id) {
        let Some(level) = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .map(|u| u.level)
        else {
            return;
        };
        if self.view_kind != ViewKind::Plan(level) {
            self.set_view(ViewKind::Plan(level));
        }
        self.pick_underlay(id);
        self.align = Some((id, Vec::new()));
        self.info(tr(self.locale, "ui.underlay.align_hint"));
    }

    /// A point of the align tool; the second pair applies at once.
    pub(crate) fn align_point(&mut self, p: [f64; 2]) {
        let Some((_, pts)) = self.align.as_mut() else {
            return;
        };
        pts.push(p);
        if pts.len() == 4 {
            self.finish_align();
        }
    }

    /// Applies the pairs picked so far (Enter): one pair moves, two also turn.
    pub(crate) fn finish_align(&mut self) {
        let Some((id, mut pts)) = self.align.take() else {
            return;
        };
        pts.truncate(pts.len() / 2 * 2);
        if pts.is_empty() {
            return;
        }
        let (from, to): (Vec<[f64; 2]>, Vec<[f64; 2]>) =
            pts.chunks(2).map(|c| (c[0], c[1])).unzip();
        let name = self
            .session
            .as_ref()
            .and_then(|s| s.model().underlays.get(&id))
            .map(|u| u.name.clone())
            .unwrap_or_default();
        let intent = tra(self.locale, "ui.intent.underlay_align", &[("name", &name)]);
        self.run(
            &intent,
            vec![Command::AlignUnderlay {
                underlay: id.to_string(),
                from,
                to,
            }],
        );
    }
}

/// The fields of a `set_underlay` to change; `cmd` makes the command.
#[derive(Default)]
pub(crate) struct Patch {
    pub name: Option<String>,
    pub level: Option<String>,
    pub offset: Option<[f64; 2]>,
    pub rotation: Option<f64>,
    pub opacity: Option<f64>,
    pub visible: Option<bool>,
    pub locked: Option<bool>,
    pub layers_visible: BTreeMap<String, bool>,
    pub source: Option<String>,
    pub unit_scale: Option<f64>,
    pub layers: Option<Vec<app_api::core_bim::UnderlayLayer>>,
}

impl Patch {
    pub(crate) fn cmd(self, id: Id) -> Command {
        Command::SetUnderlay {
            underlay: id.to_string(),
            name: self.name,
            level: self.level,
            offset: self.offset,
            rotation: self.rotation,
            opacity: self.opacity,
            visible: self.visible,
            locked: self.locked,
            layers_visible: self.layers_visible,
            source: self.source,
            unit_scale: self.unit_scale,
            layers: self.layers,
        }
    }
}

/// The units a drawing scale stands for ("mm", "cm", "m"…).
pub(crate) fn unit_name(scale: f64) -> &'static str {
    UNITS
        .iter()
        .find(|(k, _)| (k - scale).abs() < 1e-12)
        .map_or("?", |(_, n)| n)
}

/// Drawing units a reference drawing can be read in: metres per unit, name.
pub(crate) const UNITS: [(f64, &str); 6] = [
    (0.001, "mm"),
    (0.01, "cm"),
    (0.1, "dm"),
    (1.0, "m"),
    (0.0254, "in"),
    (0.3048, "ft"),
];
