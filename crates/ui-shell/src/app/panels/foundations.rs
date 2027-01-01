//! The foundation tools of the Concrete group (Model tab) (RFC 0006): Footing, Strip footing and Pile cap.
//! They work on the selection: pick the columns (or the walls, for a strip footing), set the
//! sizes in the side panel and Apply; one foundation is made under each of them. Nothing opens
//! in front of the model.

use app_api::core_bim::{Element, Model};

use super::properties::{category, hint_card, label, panel_header, value_width};
use super::*;

/// Which foundation the tool makes.
pub(crate) use crate::commands::Foundation as FoundationKind;

/// The settings of the foundation tools (kept while the app runs).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FoundationSettings {
    pub grade: String,
    /// Isolated footing: B × L × H (cm).
    pub footing: [f64; 3],
    /// Allowable soil pressure (kPa), footings and strip footings.
    pub soil_kpa: f64,
    /// Coefficient of friction with the soil, footings and strip footings; 0: not given.
    pub friction: f64,
    /// Strip footing: width and height (cm), and how far it goes past the ends (cm).
    pub strip: [f64; 2],
    pub overhang_cm: f64,
    /// Pile cap: number of piles (1–4), their diameter (cm), length (m), allowable load
    /// (kN), the cap's height (cm) and the edge distance from a pile's side (cm).
    pub piles: usize,
    pub pile_d_cm: f64,
    pub pile_len: f64,
    pub pile_kn: f64,
    pub cap_h_cm: f64,
    pub edge_cm: f64,
}

impl FoundationSettings {
    pub(crate) fn new(ws: &Workspace) -> Self {
        Self {
            grade: ws
                .concrete_classes
                .get(2)
                .or(ws.concrete_classes.first())
                .copied()
                .unwrap_or("C30")
                .to_string(),
            footing: [160.0, 160.0, 50.0],
            soil_kpa: 200.0,
            friction: 0.0,
            strip: [80.0, 40.0],
            overhang_cm: 40.0,
            piles: 2,
            pile_d_cm: 40.0,
            pile_len: 12.0,
            pile_kn: 600.0,
            cap_h_cm: 70.0,
            edge_cm: 15.0,
        }
    }

    /// The pile centres from the column (m) at three diameters apart, and the cap's B × L.
    pub(crate) fn cap_layout(&self) -> (Vec<[f64; 2]>, f64, f64) {
        let d = self.pile_d_cm / 100.0;
        let s = 3.0 * d;
        let pts: Vec<[f64; 2]> = match self.piles {
            1 => vec![[0.0, 0.0]],
            2 => vec![[-s / 2.0, 0.0], [s / 2.0, 0.0]],
            3 => {
                let r = s / 3f64.sqrt();
                vec![[-s / 2.0, -r / 2.0], [s / 2.0, -r / 2.0], [0.0, r]]
            }
            _ => vec![
                [-s / 2.0, -s / 2.0],
                [s / 2.0, -s / 2.0],
                [-s / 2.0, s / 2.0],
                [s / 2.0, s / 2.0],
            ],
        };
        let edge = self.edge_cm / 100.0 + d / 2.0;
        let span = |f: fn(&[f64; 2]) -> f64| {
            let (lo, hi) = pts
                .iter()
                .map(f)
                .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(v), b.max(v)));
            hi - lo + 2.0 * edge
        };
        let round = |v: f64| (v * 20.0).ceil() / 20.0;
        let (b, l) = (round(span(|p| p[0])), round(span(|p| p[1])));
        (pts, b, l)
    }
}

/// The active foundation tool.
#[derive(Debug, Clone)]
pub(crate) struct FoundationTool {
    pub kind: FoundationKind,
}

/// A wall's base line: its two ends in plan and the elevation of its base.
fn wall_line(e: &Element) -> Option<([f64; 2], [f64; 2], f64)> {
    let (_, len, _) = app_api::concrete_domain::wall::dims(e)?;
    let axis = e.axis()?;
    let base = axis.lower();
    let (s, c) = e.rotation().to_radians().sin_cos();
    let (dx, dy) = (-s * len / 2.0, c * len / 2.0);
    Some((
        [base.x - dx, base.y - dy],
        [base.x + dx, base.y + dy],
        base.z,
    ))
}

/// The commands that make the foundations of `kind` under the selection, or the i18n key of
/// what is missing.
pub(crate) fn foundation_commands(
    m: &Model,
    sel: &[Id],
    kind: FoundationKind,
    st: &FoundationSettings,
    marks: (&str, &str, &str),
) -> Result<Vec<Command>, &'static str> {
    let picked: Vec<&Element> = sel.iter().filter_map(|id| m.elements.get(id)).collect();
    let columns: Vec<&Element> = picked
        .iter()
        .copied()
        .filter(|e| e.member_kind() == Some(MemberKind::Column))
        .collect();
    let mut taken: Vec<String> = vec![];
    let mut mark = |prefix: &str| {
        let mut i = 1;
        loop {
            let n = format!("{prefix}{i}");
            if !m
                .elements
                .values()
                .any(|e| e.name.as_deref() == Some(n.as_str()))
                && !taken.contains(&n)
            {
                taken.push(n.clone());
                return n;
            }
            i += 1;
        }
    };
    let mut out = vec![];
    match kind {
        FoundationKind::Footing | FoundationKind::PileCap => {
            if columns.is_empty() {
                return Err("ui.found.pick_columns");
            }
            for c in columns {
                out.push(match kind {
                    FoundationKind::Footing => Command::CreateFooting {
                        column: c.id.to_string(),
                        b: st.footing[0] / 100.0,
                        l: st.footing[1] / 100.0,
                        h: st.footing[2] / 100.0,
                        material: st.grade.clone(),
                        soil_pressure: st.soil_kpa * 1e3,
                        friction: (st.friction > 0.0).then_some(st.friction),
                        name: Some(mark(marks.0)),
                    },
                    _ => {
                        let (piles, b, l) = st.cap_layout();
                        Command::CreatePileCap {
                            column: c.id.to_string(),
                            b,
                            l,
                            h: st.cap_h_cm / 100.0,
                            material: st.grade.clone(),
                            piles,
                            pile_diameter: st.pile_d_cm / 100.0,
                            pile_length: st.pile_len,
                            pile_capacity: st.pile_kn * 1e3,
                            name: Some(mark(marks.2)),
                        }
                    }
                });
            }
        }
        FoundationKind::StripFooting => {
            let over = st.overhang_cm / 100.0;
            let mut lines: Vec<([f64; 2], [f64; 2], f64)> =
                picked.iter().filter_map(|e| wall_line(e)).collect();
            // no wall: one strip through the selected columns' bases
            if lines.is_empty() && columns.len() >= 2 {
                let bases: Vec<[f64; 3]> = columns
                    .iter()
                    .filter_map(|c| c.axis().map(|a| a.lower()))
                    .map(|p| [p.x, p.y, p.z])
                    .collect();
                let (a, b) = bases
                    .iter()
                    .flat_map(|p| bases.iter().map(move |q| (*p, *q)))
                    .max_by(|x, y| {
                        let d = |(p, q): &([f64; 3], [f64; 3])| (q[0] - p[0]).hypot(q[1] - p[1]);
                        d(x).total_cmp(&d(y))
                    })
                    .expect("two bases");
                lines.push(([a[0], a[1]], [b[0], b[1]], a[2]));
            }
            if lines.is_empty() {
                return Err("ui.found.pick_walls");
            }
            for (a, b, z) in lines {
                let len = (b[0] - a[0]).hypot(b[1] - a[1]);
                if len < 1e-6 {
                    continue;
                }
                let (ux, uy) = ((b[0] - a[0]) / len, (b[1] - a[1]) / len);
                out.push(Command::CreateStripFooting {
                    start: [a[0] - ux * over, a[1] - uy * over],
                    end: [b[0] + ux * over, b[1] + uy * over],
                    z,
                    b: st.strip[0] / 100.0,
                    h: st.strip[1] / 100.0,
                    material: st.grade.clone(),
                    soil_pressure: st.soil_kpa * 1e3,
                    friction: (st.friction > 0.0).then_some(st.friction),
                    name: Some(mark(marks.1)),
                    level: None,
                });
            }
        }
    }
    Ok(out)
}

impl StructureApp {
    /// The Footing, Strip footing and Pile cap buttons: show the tool's settings in the side
    /// panel; it acts on the selection.
    pub(crate) fn foundation_action(&mut self, kind: FoundationKind) {
        if self.session.is_none() {
            return;
        }
        if self.found_settings.is_none() {
            self.found_settings = Some(FoundationSettings::new(self.ws()));
        }
        self.tool = Tool::Select;
        self.pending = None;
        self.comp_tool = None;
        self.found_tool = Some(FoundationTool { kind });
        self.request_panel(PanelOp::Show(Panel::Properties));
    }

    /// Marks of footings, strip footings and pile caps in the workspace's language.
    fn foundation_marks(&self) -> (&'static str, &'static str, &'static str) {
        if self.ws().marks[1] == "P" {
            ("S", "SC", "B")
        } else {
            ("F", "SF", "PC")
        }
    }

    /// The side panel of a foundation tool.
    pub(crate) fn foundation_settings(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let ws = self.ws();
        let Some(tool) = self.found_tool.clone() else {
            return;
        };
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let (title, icon) = match tool.kind {
            FoundationKind::Footing => ("ui.found.footing", Icon::Footing),
            FoundationKind::StripFooting => ("ui.found.strip_footing", Icon::StripFooting),
            FoundationKind::PileCap => ("ui.found.pile_cap", Icon::PileCap),
        };
        panel_header(ui, icon, &t(title), &t("ui.found.subtitle"), "");
        let sel: Vec<Id> = self.multi.iter().copied().collect();
        let marks = self.foundation_marks();
        let mut st = self
            .found_settings
            .clone()
            .unwrap_or_else(|| FoundationSettings::new(ws));
        let plan = foundation_commands(&m, &sel, tool.kind, &st, marks);
        let hint = match &plan {
            Ok(cmds) => tra(l, "ui.found.ready", &[("count", &cmds.len().to_string())]),
            Err(key) => t(key),
        };
        hint_card(
            ui,
            &format!("{} {hint}", if plan.is_ok() { "✔" } else { "○" }),
        );
        let mut apply = false;
        let mut close = false;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                category(
                    ui,
                    "found-material",
                    &t("ui.place.general"),
                    true,
                    false,
                    |ui| {
                        label(ui, &t("ui.props.material"));
                        egui::ComboBox::from_id_salt("found-grade")
                            .width(value_width(ui))
                            .selected_text(&st.grade)
                            .show_ui(ui, |ui| {
                                for g in ws.concrete_classes {
                                    ui.selectable_value(&mut st.grade, g.to_string(), *g);
                                }
                            });
                        ui.end_row();
                    },
                );
                let num = |ui: &mut Ui,
                           v: &mut f64,
                           range: std::ops::RangeInclusive<f64>,
                           suffix: &str| {
                    ui.add_sized(
                        [value_width(ui), crate::theme::space::FIELD],
                        egui::DragValue::new(v).range(range).suffix(suffix),
                    );
                    ui.end_row();
                };
                let friction = |ui: &mut Ui, v: &mut f64| {
                    ui.add_sized(
                        [value_width(ui), crate::theme::space::FIELD],
                        egui::DragValue::new(v)
                            .range(0.0..=1.0)
                            .speed(0.01)
                            .max_decimals(2),
                    )
                    .on_hover_text(t("ui.found.friction_hint"));
                    ui.end_row();
                };
                category(
                    ui,
                    "found-size",
                    &t("ui.found.size"),
                    true,
                    false,
                    |ui| match tool.kind {
                        FoundationKind::Footing => {
                            label(ui, "B");
                            num(ui, &mut st.footing[0], 40.0..=1000.0, " cm");
                            label(ui, "L");
                            num(ui, &mut st.footing[1], 40.0..=1000.0, " cm");
                            label(ui, "H");
                            num(ui, &mut st.footing[2], 20.0..=300.0, " cm");
                            label(ui, &t("ui.found.soil"));
                            num(ui, &mut st.soil_kpa, 20.0..=2000.0, " kPa");
                            label(ui, &t("ui.found.friction"));
                            friction(ui, &mut st.friction);
                        }
                        FoundationKind::StripFooting => {
                            label(ui, &t("ui.found.width"));
                            num(ui, &mut st.strip[0], 30.0..=500.0, " cm");
                            label(ui, "H");
                            num(ui, &mut st.strip[1], 20.0..=200.0, " cm");
                            label(ui, &t("ui.found.overhang"));
                            num(ui, &mut st.overhang_cm, 0.0..=300.0, " cm");
                            label(ui, &t("ui.found.soil"));
                            num(ui, &mut st.soil_kpa, 20.0..=2000.0, " kPa");
                            label(ui, &t("ui.found.friction"));
                            friction(ui, &mut st.friction);
                        }
                        FoundationKind::PileCap => {
                            label(ui, &t("ui.found.piles"));
                            ui.horizontal(|ui| {
                                for n in 1..=4usize {
                                    ui.selectable_value(&mut st.piles, n, n.to_string());
                                }
                            });
                            ui.end_row();
                            label(ui, &t("ui.found.pile_diameter"));
                            num(ui, &mut st.pile_d_cm, 20.0..=200.0, " cm");
                            label(ui, &t("ui.found.pile_length"));
                            num(ui, &mut st.pile_len, 2.0..=80.0, " m");
                            label(ui, &t("ui.found.pile_capacity"));
                            num(ui, &mut st.pile_kn, 10.0..=20000.0, " kN");
                            label(ui, "H");
                            num(ui, &mut st.cap_h_cm, 30.0..=400.0, " cm");
                            label(ui, &t("ui.found.edge"));
                            num(ui, &mut st.edge_cm, 5.0..=100.0, " cm");
                            let (_, b, l2) = st.cap_layout();
                            label(ui, "B × L");
                            ui.label(format!("{:.0} × {:.0} cm", b * 100.0, l2 * 100.0));
                            ui.end_row();
                        }
                    },
                );
                ui.add_space(8.0);
                let w = ui.available_width();
                if ui
                    .add_enabled(
                        plan.is_ok(),
                        egui::Button::new(t("ui.found.apply")).min_size(egui::vec2(w, 28.0)),
                    )
                    .clicked()
                {
                    apply = true;
                }
                if ui
                    .add_sized([w, 28.0], egui::Button::new(t("ui.tool.finish")))
                    .clicked()
                {
                    close = true;
                }
            });
        self.found_settings = Some(st.clone());
        if apply && let Ok(cmds) = foundation_commands(&m, &sel, tool.kind, &st, marks) {
            let intent = t(title);
            self.run(&intent, cmds);
        }
        if close {
            self.found_tool = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two piles 3 d apart: a 40 cm pile, 15 cm edge → B = 1.2 + 2·0.35 = 1.90 m, L = 0.70 m.
    #[test]
    fn cap_layout_sizes_the_cap() {
        let mut s = FoundationSettings::new(app_api::workspace::workspace("br-abnt"));
        s.piles = 2;
        let (p, b, l) = s.cap_layout();
        assert_eq!(p.len(), 2);
        assert!((b - 1.9).abs() < 1e-9 && (l - 0.7).abs() < 1e-9, "{b} {l}");
        s.piles = 4;
        let (p, b, l) = s.cap_layout();
        assert_eq!(p.len(), 4);
        assert!((b - l).abs() < 1e-9);
    }

    /// A wall gives a strip footing along its base line, past each end by the overhang.
    #[test]
    fn strip_footing_follows_the_wall() {
        use app_api::core_bim::Origin;
        use app_api::{ExecContext, Session};
        let mut s = Session::new("t", "pt-BR");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_wall", "start": [0, 0], "end": [4, 0], "base": 0, "top": 3,
             "thickness": 0.2, "material": "C30", "name": "PAR1"}
        ]))
        .unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let m = s.model().clone();
        let wall = m.elements.values().next().unwrap().id;
        let st = FoundationSettings::new(app_api::workspace::workspace("br-abnt"));
        let out = foundation_commands(
            &m,
            &[wall],
            FoundationKind::StripFooting,
            &st,
            ("S", "SC", "B"),
        )
        .unwrap();
        let Command::CreateStripFooting { start, end, .. } = &out[0] else {
            panic!("{out:?}")
        };
        let (lo, hi) = if start[0] < end[0] {
            (start, end)
        } else {
            (end, start)
        };
        assert!(
            (lo[0] + 0.4).abs() < 1e-9 && (hi[0] - 4.4).abs() < 1e-9,
            "{start:?} {end:?}"
        );
        assert!(lo[1].abs() < 1e-9 && hi[1].abs() < 1e-9);
        assert!(
            foundation_commands(&m, &[], FoundationKind::PileCap, &st, ("S", "SC", "B")).is_err()
        );
    }
}
