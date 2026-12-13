//! The roof tool (RFC 0015, Steel group): a roof's outline picked corner by corner in the 3D
//! view or a plan, with the placement snapping (grid crossings, member ends), or made over the
//! selected members. A roof is a load panel: its loads go to the members under it.

use super::properties::{category, hint_card, label, panel_header, value_width};
use super::*;
use app_api::core_bim::{ElementKind, Model, RoofPlane, RoofSpan};

/// How the roofing spans, as the tool offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SpanChoice {
    /// To the nearest member (bays bounded by beams).
    #[default]
    TwoWay,
    /// Along X or Y in plan, to the member either side (sheeting on purlins).
    AlongX,
    AlongY,
}

impl SpanChoice {
    pub(crate) fn span(self) -> RoofSpan {
        match self {
            SpanChoice::TwoWay => RoofSpan::TwoWay,
            SpanChoice::AlongX => RoofSpan::OneWay([1.0, 0.0]),
            SpanChoice::AlongY => RoofSpan::OneWay([0.0, 1.0]),
        }
    }

    pub(crate) fn of(span: RoofSpan) -> Option<SpanChoice> {
        match span {
            RoofSpan::TwoWay => Some(SpanChoice::TwoWay),
            RoofSpan::OneWay(d) if d[1].abs() < 1e-9 => Some(SpanChoice::AlongX),
            RoofSpan::OneWay(d) if d[0].abs() < 1e-9 => Some(SpanChoice::AlongY),
            RoofSpan::OneWay(_) => None,
        }
    }

    pub(crate) const ALL: [(SpanChoice, &'static str); 3] = [
        (SpanChoice::TwoWay, "ui.roof.span.two_way"),
        (SpanChoice::AlongX, "ui.roof.span.x"),
        (SpanChoice::AlongY, "ui.roof.span.y"),
    ];
}

/// The active roof tool: the corners picked so far.
#[derive(Debug, Clone, Default)]
pub(crate) struct RoofTool {
    pub points: Vec<[f64; 3]>,
    pub span: SpanChoice,
}

/// How near (m) a click must come to the first corner to close the outline.
const CLOSE: f64 = 1e-3;

impl StructureApp {
    /// Makes the roof tool active: corners are clicked with the placement snapping.
    pub(crate) fn open_roof_tool(&mut self) {
        if self.session.is_none() {
            return;
        }
        self.comp_tool = None;
        self.found_tool = None;
        let span = self.roof_tool.as_ref().map(|r| r.span).unwrap_or_default();
        self.roof_tool = Some(RoofTool {
            points: vec![],
            span,
        });
        self.tool = Tool::Place(MemberKind::Beam);
        self.pending = None;
        self.request_panel(PanelOp::Show(Panel::Properties));
    }

    /// Leaves the roof tool.
    pub(crate) fn close_roof_tool(&mut self) {
        self.roof_tool = None;
        self.pending = None;
        if matches!(self.tool, Tool::Place(_)) {
            self.tool = Tool::Select;
        }
    }

    /// A corner clicked: a click on the first one (with three or more) closes the outline.
    pub(crate) fn roof_point(&mut self, p: [f64; 3]) {
        let Some(tool) = self.roof_tool.as_mut() else {
            return;
        };
        let same = |a: &[f64; 3]| (0..3).map(|i| (a[i] - p[i]).powi(2)).sum::<f64>() < CLOSE;
        if tool.points.len() >= 3 && tool.points.first().is_some_and(same) {
            return self.finish_roof();
        }
        if tool.points.iter().any(same) {
            return;
        }
        tool.points.push(p);
        self.pending = Some(p);
    }

    /// Creates the roof of the corners picked (three or more).
    pub(crate) fn finish_roof(&mut self) {
        let Some(tool) = self.roof_tool.clone() else {
            return;
        };
        if tool.points.len() < 3 {
            return self.error(tr(self.locale, "ui.roof.err.corners"));
        }
        self.create_roof(tool.points, tool.span);
    }

    /// A roof over the selected members: the outline is the convex hull of their ends, on the
    /// plane they lie in.
    pub(crate) fn roof_over_selection(&mut self) {
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let span = self.roof_tool.as_ref().map(|r| r.span).unwrap_or_default();
        match hull_of_selection(&m, &self.multi) {
            Some(pts) => self.create_roof(pts, span),
            None => self.error(tr(self.locale, "ui.roof.err.selection")),
        }
    }

    fn create_roof(&mut self, points: Vec<[f64; 3]>, span: SpanChoice) {
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let name = next_roof_name(&m);
        // the roof belongs to the highest level at or below its lowest corner
        let low = points.iter().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        let level = m
            .levels
            .values()
            .filter(|l| l.elevation <= low + 0.02)
            .max_by(|a, b| a.elevation.total_cmp(&b.elevation))
            .map(|l| l.name.clone());
        let intent = tra(self.locale, "ui.intent.roof", &[("element", &name)]);
        let cmd = Command::CreateRoof {
            outline: points,
            span: span.span(),
            material: None,
            name: Some(name),
            level,
        };
        if self.run(&intent, vec![cmd])
            && let Some(t) = self.roof_tool.as_mut()
        {
            t.points.clear();
            self.pending = None;
        }
    }

    /// The tool's panel: what to click, the span, the roof over the selection, done.
    pub(crate) fn roof_settings(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(mut tool) = self.roof_tool.clone() else {
            return;
        };
        panel_header(
            ui,
            Icon::Roof,
            &t("ui.roof.title"),
            &t("ui.roof.subtitle"),
            "",
        );
        let n = tool.points.len();
        let hint = if n < 3 {
            tra(l, "ui.roof.hint_corner", &[("n", &(n + 1).to_string())])
        } else {
            tra(l, "ui.roof.hint_close", &[("n", &n.to_string())])
        };
        hint_card(ui, &hint);
        let mut finish = false;
        let mut over = false;
        let mut close = false;
        let mut undo = false;
        let selected = self.multi.len();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                category(ui, "roof-span", &t("ui.roof.span"), true, false, |ui| {
                    label(ui, &t("ui.roof.span"));
                    egui::ComboBox::from_id_salt("roof-span")
                        .width(value_width(ui))
                        .selected_text(t(SpanChoice::ALL
                            .iter()
                            .find(|c| c.0 == tool.span)
                            .map_or("", |c| c.1)))
                        .show_ui(ui, |ui| {
                            for (c, k) in SpanChoice::ALL {
                                ui.selectable_value(&mut tool.span, c, t(k));
                            }
                        });
                    ui.end_row();
                    label(ui, "");
                    ui.label(
                        RichText::new(t(match tool.span {
                            SpanChoice::TwoWay => "ui.roof.span.two_way_hint",
                            _ => "ui.roof.span.one_way_hint",
                        }))
                        .small()
                        .weak(),
                    );
                    ui.end_row();
                });
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    finish = ui
                        .add_enabled(n >= 3, egui::Button::new(t("ui.roof.finish")))
                        .clicked();
                    undo = ui
                        .add_enabled(n > 0, egui::Button::new(t("ui.roof.undo_corner")))
                        .clicked();
                });
                ui.add_space(4.0);
                over = ui
                    .add_enabled(
                        selected >= 2,
                        egui::Button::new(t("ui.roof.over_selection")),
                    )
                    .on_hover_text(t("ui.roof.over_selection_tip"))
                    .clicked();
                ui.add_space(12.0);
                close = ui.button(t("ui.tool.finish")).clicked();
            });
        // Enter closes the outline
        if n >= 3 && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            finish = true;
        }
        if undo {
            tool.points.pop();
        }
        self.pending = tool.points.last().copied();
        let span = tool.span;
        self.roof_tool = Some(tool);
        if finish {
            self.finish_roof();
        } else if over {
            self.roof_over_selection();
        } else if close {
            self.close_roof_tool();
        }
        if let Some(t) = self.roof_tool.as_mut() {
            t.span = span;
        }
    }

    /// The corners of the active roof tool, for the previews.
    pub(crate) fn roof_preview(&self) -> Option<Vec<[f64; 3]>> {
        self.roof_tool.as_ref().map(|t| t.points.clone())
    }
}

/// "TE1", "TE2"…: the next free roof mark.
fn next_roof_name(m: &Model) -> String {
    let used: BTreeSet<&str> = m
        .elements
        .values()
        .filter_map(|e| e.name.as_deref())
        .collect();
    (1..)
        .map(|k| format!("TE{k}"))
        .find(|n| !used.contains(n.as_str()))
        .expect("an unused mark")
}

/// The convex hull (in plan) of the selected members' ends, if they lie in one plane that is
/// not vertical: the outline of a roof over them.
fn hull_of_selection(m: &Model, sel: &BTreeSet<Id>) -> Option<Vec<[f64; 3]>> {
    let mut pts: Vec<[f64; 3]> = sel
        .iter()
        .filter_map(|id| m.elements.get(id))
        .filter(|e| matches!(e.kind, ElementKind::Member { .. }))
        .filter_map(|e| e.axis())
        .flat_map(|a| {
            [
                [a.start.x, a.start.y, a.start.z],
                [a.end.x, a.end.y, a.end.z],
            ]
        })
        .collect();
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6);
    if pts.len() < 3 {
        return None;
    }
    // Andrew's monotone chain, counter-clockwise
    let cross = |o: &[f64; 3], a: &[f64; 3], b: &[f64; 3]| {
        (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
    };
    let mut lower: Vec<[f64; 3]> = vec![];
    for p in &pts {
        while lower.len() >= 2 && cross(&lower[lower.len() - 2], &lower[lower.len() - 1], p) <= 1e-9
        {
            lower.pop();
        }
        lower.push(*p);
    }
    let mut upper: Vec<[f64; 3]> = vec![];
    for p in pts.iter().rev() {
        while upper.len() >= 2 && cross(&upper[upper.len() - 2], &upper[upper.len() - 1], p) <= 1e-9
        {
            upper.pop();
        }
        upper.push(*p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    if lower.len() < 3 {
        return None;
    }
    let outline: Vec<app_api::core_bim::Point3> = lower
        .iter()
        .map(|p| app_api::core_bim::Point3::new(p[0], p[1], p[2]))
        .collect();
    RoofPlane::of(&outline)?;
    Some(lower)
}
