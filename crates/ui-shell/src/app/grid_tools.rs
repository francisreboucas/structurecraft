//! The grid tools of the Axes menu: a line by two points, parallel, perpendicular, arc (all by
//! clicking in a plan), the sector wizard and grid lines from a DXF/DWG layer. The rectangular
//! wizard is the grid dialog (`windows/forms.rs`).

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use crate::view2d::{GridMade, GridPick, GridTool};
use app_api::core_bim::GridShape;

/// The grid tool on and what it has picked so far.
#[derive(Debug, Clone)]
pub(crate) struct GridToolState {
    pub tool: GridTool,
    pub points: Vec<[f64; 2]>,
    /// The base line of the parallel and perpendicular tools.
    pub line: Option<Id>,
}

/// The sector (radial) grid wizard.
#[derive(Debug, Clone)]
pub(crate) struct SectorForm {
    pub open: bool,
    pub center: [f64; 2],
    /// Radii in the spacing syntax (`5 3*4`: 5, 9, 13, 17).
    pub radii: String,
    /// Angles in the spacing syntax (`0 4*30`: 0…120°).
    pub angles: String,
    pub prefix: String,
}

impl Default for SectorForm {
    fn default() -> Self {
        Self {
            open: false,
            center: [0.0, 0.0],
            radii: "5 3*4".into(),
            angles: "0 4*30".into(),
            prefix: String::new(),
        }
    }
}

/// Grid lines from a DXF/DWG: the layers read, the one chosen.
#[derive(Debug, Clone)]
pub(crate) struct GridDxf {
    pub name: String,
    pub unit_scale: f64,
    pub layers: Vec<app_api::core_bim::UnderlayLayer>,
    pub layer: usize,
    /// Shorter straight lines are left out (m).
    pub min_len: f64,
}

/// What a straight line of a drawing becomes in the grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum DxfGridLine {
    Axis(GridDirection, f64),
    Free([f64; 2], [f64; 2]),
}

/// The grid lines in a layer of a drawing: its straight segments at least `min_len` long (m),
/// scaled to metres; lines square to X or Y become orthogonal axes; duplicates go.
pub(crate) fn dxf_grid_lines(
    layer: &app_api::core_bim::UnderlayLayer,
    unit_scale: f64,
    min_len: f64,
) -> Vec<DxfGridLine> {
    let mut out: Vec<DxfGridLine> = Vec::new();
    for pl in &layer.polylines {
        for w in pl.windows(2) {
            let a = [w[0][0] * unit_scale, w[0][1] * unit_scale];
            let b = [w[1][0] * unit_scale, w[1][1] * unit_scale];
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let len = dx.hypot(dy);
            if len < min_len.max(1e-3) {
                continue;
            }
            let line = if dx.abs() < 1e-4 * len {
                DxfGridLine::Axis(GridDirection::X, (a[0] + b[0]) / 2.0)
            } else if dy.abs() < 1e-4 * len {
                DxfGridLine::Axis(GridDirection::Y, (a[1] + b[1]) / 2.0)
            } else {
                DxfGridLine::Free(a, b)
            };
            let close = |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3;
            let dup = out.iter().any(|o| match (o, &line) {
                (DxfGridLine::Axis(d, x), DxfGridLine::Axis(e, y)) => {
                    d == e && (x - y).abs() < 1e-3
                }
                (DxfGridLine::Free(p, q), DxfGridLine::Free(r, s)) => {
                    (close(*p, *r) && close(*q, *s)) || (close(*p, *s) && close(*q, *r))
                }
                _ => false,
            });
            if !dup {
                out.push(line);
            }
        }
    }
    out
}

/// `n` grid names from `name(i)`, i = 0, 1…, skipping the names in use.
fn fresh_names(
    used: &mut BTreeSet<String>,
    name: impl Fn(usize) -> String,
    n: usize,
) -> Vec<String> {
    let mut out = Vec::with_capacity(n);
    let mut i = 0;
    while out.len() < n {
        let s = name(i);
        i += 1;
        if used.insert(s.clone()) {
            out.push(s);
        }
    }
    out
}

impl StructureApp {
    fn grid_names_in_use(&self) -> BTreeSet<String> {
        self.session
            .as_ref()
            .map(|s| s.model().grids.values().map(|g| g.name.clone()).collect())
            .unwrap_or_default()
    }

    /// Turns a grid tool on: in the plan of the current level (or the first one).
    pub(crate) fn start_grid_tool(&mut self, tool: GridTool) {
        let l = self.locale;
        let Some(s) = &self.session else { return };
        if !matches!(self.view_kind, ViewKind::Plan(_)) {
            let mut levels: Vec<_> = s.model().levels.values().collect();
            levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
            let Some(first) = levels.first().map(|lv| lv.id) else {
                return self.error(tr(l, "ui.grid.need_level"));
            };
            self.set_view(ViewKind::Plan(first));
        }
        self.tool = Tool::Select;
        self.pending = None;
        self.align = None;
        self.grid_tool = Some(GridToolState {
            tool,
            points: vec![],
            line: None,
        });
        let key = match tool {
            GridTool::Line => "ui.grid.hint.line",
            GridTool::Parallel => "ui.grid.hint.parallel",
            GridTool::Perpendicular => "ui.grid.hint.perpendicular",
            GridTool::Arc => "ui.grid.hint.arc",
        };
        self.info(tr(l, key));
    }

    /// A click of the grid tool on.
    pub(crate) fn grid_pick(&mut self, pick: GridPick) {
        let l = self.locale;
        let Some(st) = self.grid_tool.as_mut() else {
            return;
        };
        let needs_line = matches!(st.tool, GridTool::Parallel | GridTool::Perpendicular);
        if needs_line && st.line.is_none() {
            match pick.line {
                Some(id) => st.line = Some(id),
                None => self.info(tr(l, "ui.grid.hint.pick_line")),
            }
            return;
        }
        let wanted = match st.tool {
            GridTool::Line => 1,
            GridTool::Arc => 2,
            _ => 0,
        };
        if st.points.len() < wanted {
            st.points.push(pick.point);
            return;
        }
        let (tool, points, line) = (st.tool, st.points.clone(), st.line);
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let Some(made) = crate::view2d::grid_tool_result(&m, tool, &points, line, pick.point)
        else {
            return self.info(tr(l, "ui.grid.hint.nothing"));
        };
        let mut used = self.grid_names_in_use();
        let cmd = match made {
            GridMade::Axis(direction, offset) => Command::CreateGridLine {
                name: fresh_names(&mut used, |i| app_api::grid_name(direction, i), 1).remove(0),
                direction,
                offset,
                look: None,
            },
            GridMade::Shape(shape) => {
                let letter = if matches!(shape, GridShape::Arc { .. }) {
                    "R"
                } else {
                    "G"
                };
                Command::CreateGridCurve {
                    name: fresh_names(&mut used, |i| format!("{letter}{}", i + 1), 1).remove(0),
                    shape,
                    look: None,
                }
            }
        };
        if self.run(&tr(l, "ui.intent.grid_line"), vec![cmd])
            && let Some(st) = self.grid_tool.as_mut()
        {
            // the parallel tool keeps its base line: one click per new parallel
            st.points.clear();
            if st.tool != GridTool::Parallel {
                st.line = None;
            }
        }
    }

    /// Columns at the grid crossings caught by a window.
    pub(crate) fn place_at_nodes(&mut self, nodes: Vec<[f64; 2]>) {
        let l = self.locale;
        if nodes.is_empty() {
            return self.info(tr(l, "ui.grid.place_none"));
        }
        match self.tool {
            Tool::Place(MemberKind::Column) => self.place_on_grid(nodes, vec![]),
            // beams: along every grid line, between consecutive crossings inside the window
            Tool::Place(MemberKind::Beam) => {
                let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
                    return;
                };
                let inside = |p: &[f64; 2]| {
                    nodes
                        .iter()
                        .any(|q| (p[0] - q[0]).hypot(p[1] - q[1]) < 1e-4)
                };
                let mut segs = vec![];
                for id in m.grids.keys() {
                    let on = m.grid_nodes_on(*id);
                    for w in on.windows(2) {
                        if inside(&w[0]) && inside(&w[1]) {
                            segs.push((w[0], w[1]));
                        }
                    }
                }
                self.place_on_grid(vec![], segs);
            }
            _ => {}
        }
    }

    /// Beams all along one grid line, between consecutive crossings.
    pub(crate) fn beams_on_grid_line(&mut self, line: Id) {
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let on = m.grid_nodes_on(line);
        let segs = on.windows(2).map(|w| (w[0], w[1])).collect();
        self.place_on_grid(vec![], segs);
    }

    // ------------------------------------------------------------------ sector wizard

    pub(crate) fn sector_window(&mut self, ctx: &egui::Context) {
        if !self.sector_form.open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.grid.sector.title");
        let subtitle = t("ui.grid.sector.subtitle");
        let spec = Spec {
            id: "sector-grid-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 480.0,
            modal: true,
        };
        let f = &mut self.sector_form;
        let mut result: Result<Vec<Command>, String> = Err(String::new());
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            dialog::field(ui, &t("ui.grid.sector.center"), None, |ui| {
                for v in &mut f.center {
                    ui.add(
                        egui::DragValue::new(v)
                            .speed(0.05)
                            .suffix(" m")
                            .max_decimals(3),
                    );
                }
            });
            for (key, text, hint) in [
                ("ui.grid.sector.radii", &mut f.radii, "5 3*4"),
                ("ui.grid.sector.angles", &mut f.angles, "0 4*30"),
            ] {
                dialog::field(ui, &t(key), None, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .hint_text(hint)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(f32::INFINITY),
                    );
                });
            }
            dialog::field(ui, &t("ui.grid.sector.prefix"), None, |ui| {
                ui.add(egui::TextEdit::singleline(&mut f.prefix).desired_width(80.0));
            });
            ui.label(
                RichText::new(t("ui.grid.sector.help"))
                    .small()
                    .color(tk.text_weak),
            );
            result = app_api::parse_spacing(&f.radii)
                .and_then(|r| app_api::parse_spacing(&f.angles).map(|a| (r, a)))
                .map_err(|e| e.to_string())
                .and_then(|(r, a)| {
                    if a.last().is_some_and(|x| *x > 360.0 + 1e-9) {
                        return Err(t("ui.grid.sector.err_angle"));
                    }
                    app_api::sector_grid_commands(f.prefix.trim(), f.center, &r, &a)
                });
            if let Err(e) = &result
                && !e.is_empty()
            {
                ui.label(RichText::new(e).small().color(tk.error));
            }
            Footer {
                primary: t("ui.grid.create"),
                ready: result.as_ref().map(|_| ()).map_err(|e| e.clone()),
                note: result
                    .as_ref()
                    .ok()
                    .map(|c| tra(l, "ui.grid.count", &[("n", &c.len().to_string())])),
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => self.sector_form.open = false,
            Choice::Primary => {
                if let Ok(cmds) = result {
                    // names already in use stop the whole wizard: say which
                    let used = self.grid_names_in_use();
                    if let Some(name) = cmds.iter().find_map(|c| match c {
                        Command::CreateGridCurve { name, .. } if used.contains(name) => {
                            Some(name.clone())
                        }
                        _ => None,
                    }) {
                        return self.error(tra(l, "ui.grid.sector.err_name", &[("name", &name)]));
                    }
                    if self.run(&tr(l, "ui.intent.grid"), cmds) {
                        self.sector_form.open = false;
                    }
                }
            }
            Choice::Stay => {}
        }
    }

    // ------------------------------------------------------------------ from a DXF/DWG

    /// Reads a DXF/DWG and opens the choice of the layer holding the grid.
    pub(crate) fn grid_from_dxf(&mut self) {
        if self.session.is_none() {
            return;
        }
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
        // the layer with "grid", "eixo" or "axis" in its name, else the one with most lines
        let layer = imported
            .layers
            .iter()
            .position(|x| {
                let n = x.name.to_lowercase();
                ["grid", "eixo", "axis", "axes", "grade"]
                    .iter()
                    .any(|k| n.contains(k))
            })
            .or_else(|| {
                (0..imported.layers.len()).max_by_key(|i| imported.layers[*i].polylines.len())
            })
            .unwrap_or(0);
        self.grid_dxf = Some(GridDxf {
            name: imported.name,
            unit_scale: imported.unit_scale,
            layers: imported.layers,
            layer,
            min_len: 2.0,
        });
    }

    pub(crate) fn grid_dxf_window(&mut self, ctx: &egui::Context) {
        let Some(g) = self.grid_dxf.as_mut() else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let title = t("ui.grid.dxf.title");
        let subtitle = g.name.clone();
        let spec = Spec {
            id: "grid-dxf-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 460.0,
            modal: true,
        };
        let mut lines = vec![];
        let choice = dialog::show(ctx, &spec, |ui| {
            dialog::field(ui, &t("ui.grid.dxf.layer"), None, |ui| {
                let current = g
                    .layers
                    .get(g.layer)
                    .map_or("", |x| x.name.as_str())
                    .to_string();
                egui::ComboBox::from_id_salt("grid-dxf-layer")
                    .selected_text(current)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        for (i, x) in g.layers.iter().enumerate() {
                            ui.selectable_value(&mut g.layer, i, &x.name);
                        }
                    });
            });
            dialog::field(ui, &t("ui.grid.dxf.min_len"), None, |ui| {
                ui.add(
                    egui::DragValue::new(&mut g.min_len)
                        .speed(0.1)
                        .range(0.0..=1000.0)
                        .suffix(" m"),
                );
            });
            dialog::field(ui, &t("ui.underlay.units"), None, |ui| {
                egui::ComboBox::from_id_salt("grid-dxf-units")
                    .selected_text(super::underlays::unit_name(g.unit_scale))
                    .show_ui(ui, |ui| {
                        for (scale, name) in super::underlays::UNITS {
                            ui.selectable_value(&mut g.unit_scale, scale, name);
                        }
                    });
            });
            if let Some(layer) = g.layers.get(g.layer) {
                lines = dxf_grid_lines(layer, g.unit_scale, g.min_len);
            }
            let n = lines.len().to_string();
            Footer {
                primary: t("ui.grid.create"),
                ready: if lines.is_empty() {
                    Err(t("ui.grid.dxf.none"))
                } else {
                    Ok(())
                },
                note: Some(tra(l, "ui.grid.count", &[("n", &n)])),
                cancel: Some(t("ui.close")),
                danger: false,
            }
        });
        match choice {
            Choice::Cancel => self.grid_dxf = None,
            Choice::Primary => {
                let mut used = self.grid_names_in_use();
                // orthogonal axes named in order across them (1, 2… along X; A, B… along Y)
                let mut cmds = vec![];
                for dir in [GridDirection::X, GridDirection::Y] {
                    let mut offs: Vec<f64> = lines
                        .iter()
                        .filter_map(|x| match x {
                            DxfGridLine::Axis(d, o) if *d == dir => Some(*o),
                            _ => None,
                        })
                        .collect();
                    offs.sort_by(f64::total_cmp);
                    let names = fresh_names(&mut used, |i| app_api::grid_name(dir, i), offs.len());
                    for (offset, name) in offs.into_iter().zip(names) {
                        cmds.push(Command::CreateGridLine {
                            name,
                            direction: dir,
                            offset,
                            look: None,
                        });
                    }
                }
                let free: Vec<_> = lines
                    .iter()
                    .filter_map(|x| match x {
                        DxfGridLine::Free(a, b) => Some((*a, *b)),
                        _ => None,
                    })
                    .collect();
                let names = fresh_names(&mut used, |i| format!("G{}", i + 1), free.len());
                for ((start, end), name) in free.into_iter().zip(names) {
                    cmds.push(Command::CreateGridCurve {
                        name,
                        shape: GridShape::Line { start, end },
                        look: None,
                    });
                }
                if self.run(&tr(l, "ui.intent.grid"), cmds) {
                    self.grid_dxf = None;
                }
            }
            Choice::Stay => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::core_bim::UnderlayLayer;

    #[test]
    fn a_drawing_layer_gives_axes_and_free_lines() {
        let layer = UnderlayLayer {
            name: "EIXOS".into(),
            visible: true,
            color: None,
            // mm: two vertical lines (one twice), a horizontal one, a skew one, a short tick
            polylines: vec![
                vec![[0.0, -1000.0], [0.0, 9000.0]],
                vec![[6000.0, -1000.0], [6000.0, 9000.0]],
                vec![[6000.0, 9000.0], [6000.0, -1000.0]],
                vec![[-1000.0, 0.0], [7000.0, 0.0]],
                vec![[0.0, 0.0], [6000.0, 8000.0]],
                vec![[0.0, 0.0], [100.0, 0.0]],
            ],
            texts: vec![],
        };
        let lines = dxf_grid_lines(&layer, 0.001, 1.0);
        assert_eq!(lines.len(), 4, "{lines:?}");
        assert!(lines.contains(&DxfGridLine::Axis(GridDirection::X, 6.0)));
        assert!(lines.contains(&DxfGridLine::Axis(GridDirection::Y, 0.0)));
        assert!(lines.contains(&DxfGridLine::Free([0.0, 0.0], [6.0, 8.0])));
    }

    #[test]
    fn fresh_names_skip_the_ones_in_use() {
        let mut used: BTreeSet<String> = ["1", "3"].iter().map(|s| s.to_string()).collect();
        let n = fresh_names(&mut used, |i| (i + 1).to_string(), 3);
        assert_eq!(n, ["2", "4", "5"]);
    }
}
