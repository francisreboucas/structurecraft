//! The grid wizard (Axes → Grid): four steps with the grid drawn to scale above them all the
//! way. 1 Name, levels and colour · 2 Origin · 3 Which lines, their type and length ·
//! 4 Spans (a count and a length, or one by one) and rotation. Nothing has to be typed as an
//! expression: a sequence ("3*6 4.5") is only an advanced shortcut for the spans.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use crate::gridgen::{
    DirectionSpec, Directions, GridError, GridSpec, LineLength, PlanLine, Spans, parse_spans,
};
use app_api::core_bim::LinePattern;

const STEPS: usize = 4;

/// One direction as the wizard edits it (m).
#[derive(Debug, Clone)]
pub(crate) struct DirForm {
    pub regular: bool,
    pub count: usize,
    pub length: f64,
    /// The irregular spans, one by one.
    pub list: Vec<f64>,
    /// The advanced field: spans typed as a sequence.
    pub typed: String,
    pub fixed: bool,
    pub line_length: f64,
    pub before: f64,
    pub pattern: LinePattern,
}

impl DirForm {
    fn new(count: usize, length: f64) -> Self {
        Self {
            regular: true,
            count,
            length,
            list: vec![length; count],
            typed: String::new(),
            fixed: false,
            line_length: 20.0,
            before: 2.0,
            pattern: LinePattern::DashDot,
        }
    }

    fn spec(&self) -> DirectionSpec {
        DirectionSpec {
            spans: if self.regular {
                Spans::Regular {
                    count: self.count,
                    length: self.length,
                }
            } else {
                Spans::Irregular(self.list.clone())
            },
            length: if self.fixed {
                LineLength::Fixed {
                    length: self.line_length,
                    before: self.before,
                }
            } else {
                LineLength::Auto
            },
            pattern: self.pattern,
        }
    }
}

/// The wizard's state, kept between openings.
#[derive(Debug, Clone)]
pub(crate) struct GridForm {
    pub open: bool,
    pub step: usize,
    pub name: String,
    pub prefix: String,
    /// `None`: the view's grid colour.
    pub color: Option<[u8; 3]>,
    pub base_level: Option<String>,
    pub top_level: Option<String>,
    pub origin: [f64; 2],
    pub rotation: f64,
    pub directions: Directions,
    pub x: DirForm,
    pub y: DirForm,
}

impl Default for GridForm {
    fn default() -> Self {
        Self {
            open: false,
            step: 0,
            name: String::new(),
            prefix: String::new(),
            color: None,
            base_level: None,
            top_level: None,
            origin: [0.0, 0.0],
            rotation: 0.0,
            directions: Directions::Both,
            x: DirForm::new(3, 6.0),
            y: DirForm::new(2, 5.0),
        }
    }
}

impl GridForm {
    fn spec(&self) -> GridSpec {
        GridSpec {
            name: self.name.clone(),
            prefix: self.prefix.trim().to_string(),
            color: self.color,
            base_level: self.base_level.clone(),
            top_level: self.top_level.clone(),
            origin: self.origin,
            rotation: self.rotation,
            directions: self.directions,
            x: self.x.spec(),
            y: self.y.spec(),
        }
    }
}

impl StructureApp {
    /// Opens the wizard on its first step, with a name no grid has yet and, when the lines
    /// would repeat names already in the model, a prefix that keeps them apart.
    pub(crate) fn open_grid_wizard(&mut self) {
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let groups: BTreeSet<String> = m
            .grids
            .values()
            .filter_map(|g| g.look.group.clone())
            .collect();
        let names: BTreeSet<String> = m.grids.values().map(|g| g.name.clone()).collect();
        let base = tr(self.locale, "ui.gridw.default_name");
        let f = &mut self.grid_form;
        f.open = true;
        f.step = 0;
        if f.name.trim().is_empty() || groups.contains(f.name.trim()) {
            f.name = (1..)
                .map(|i| format!("{base} {i}"))
                .find(|n| !groups.contains(n))
                .expect("infinite");
        }
        let clash = |p: &str| names.contains(&format!("{p}1")) || names.contains(&format!("{p}A"));
        if clash(f.prefix.trim()) {
            f.prefix = (2..)
                .map(|i| format!("G{i}-"))
                .find(|p| !clash(p))
                .expect("infinite");
        }
        // levels that are gone are no limit any more
        for l in [&mut f.base_level, &mut f.top_level] {
            if l.as_ref()
                .is_some_and(|n| !m.levels.values().any(|x| &x.name == n))
            {
                *l = None;
            }
        }
    }

    pub(crate) fn grid_window(&mut self, ctx: &egui::Context) {
        if !self.grid_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let fmt = self.fmt();
        let (lu, lk) = self.unit(Quantity::Length);
        let mut levels: Vec<(String, f64)> = m
            .levels
            .values()
            .map(|x| (x.name.clone(), x.elevation))
            .collect();
        levels.sort_by(|a, b| a.1.total_cmp(&b.1));
        let names: BTreeSet<String> = m.grids.values().map(|g| g.name.clone()).collect();
        let mut delete = None;
        let title = t("ui.gridw.title");
        let subtitle = t("ui.gridw.subtitle");
        let spec = Spec {
            id: "grid-dialog",
            title: &title,
            subtitle: &subtitle,
            width: 600.0,
            modal: true,
        };
        let f = &mut self.grid_form;
        let mut back = false;
        let mut made: Result<Vec<Command>, String> = Err(String::new());
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            let steps = [
                "ui.gridw.step_name",
                "ui.gridw.step_origin",
                "ui.gridw.step_lines",
                "ui.gridw.step_spans",
            ];
            let opts: Vec<(usize, Option<Icon>, String)> = steps
                .iter()
                .enumerate()
                .map(|(i, k)| (i, None, format!("{}  {}", i + 1, t(k))))
                .collect();
            dialog::segmented(ui, &mut f.step, &opts);
            ui.add_space(8.0);

            let spec = f.spec();
            let lines = spec.lines();
            preview(ui, lines.as_ref().ok(), &m, f.color, f.origin, &fmt, tk);
            if let Err(k) = &lines {
                ui.label(RichText::new(t(k)).small().color(tk.error));
            }
            made = spec.commands(&|n| names.contains(n)).map_err(|e| match e {
                GridError::Key(k) => t(k),
                GridError::Taken(n) => tra(l, "ui.gridw.err_taken", &[("name", &n)]),
            });
            ui.add_space(4.0);

            match f.step {
                0 => step_name(ui, f, &levels, &m, &mut delete, l, &fmt),
                1 => step_origin(ui, f, lu, lk, l),
                2 => step_lines(ui, f, lu, lk, l),
                _ => step_spans(ui, f, lu, lk, l, &fmt),
            }
            if f.step > 0 {
                ui.add_space(4.0);
                if dialog::secondary_button(ui, &t("ui.gridw.back")).clicked() {
                    back = true;
                }
            }
            let last = f.step + 1 == STEPS;
            let z = |n: &Option<String>| {
                n.as_ref()
                    .and_then(|n| levels.iter().find(|x| &x.0 == n))
                    .map(|x| x.1)
            };
            let levels_bad =
                matches!((z(&f.base_level), z(&f.top_level)), (Some(a), Some(b)) if a > b);
            let ready = match f.step {
                0 if f.name.trim().is_empty() => Err(t("ui.gridw.err_name")),
                0 | 3 if levels_bad => Err(t("ui.gridw.err_levels")),
                0..=2 => Ok(()),
                _ => made.as_ref().map(|_| ()).map_err(|e| e.clone()),
            };
            Footer {
                primary: t(if last {
                    "ui.gridw.create"
                } else {
                    "ui.gridw.next"
                }),
                ready,
                note: lines
                    .as_ref()
                    .ok()
                    .map(|v| tra(l, "ui.grid.count", &[("n", &v.len().to_string())])),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        if let Some(name) = delete {
            let intent = tra(l, "ui.intent.delete_grid", &[("name", &name)]);
            self.run(&intent, vec![Command::DeleteGridLine { grid: name }]);
        }
        if back {
            self.grid_form.step = self.grid_form.step.saturating_sub(1);
        }
        match choice {
            Choice::Cancel => self.grid_form.open = false,
            Choice::Primary if self.grid_form.step + 1 < STEPS => self.grid_form.step += 1,
            Choice::Primary => match made {
                Ok(cmds) => {
                    let intent = tra(
                        l,
                        "ui.intent.grid_named",
                        &[("name", self.grid_form.name.trim())],
                    );
                    if self.run(&intent, cmds) {
                        self.grid_form.open = false;
                    }
                }
                Err(e) if !e.is_empty() => self.error(e),
                Err(_) => {}
            },
            Choice::Stay => {}
        }
    }
}

// ---------------------------------------------------------------------------- the steps

fn step_name(
    ui: &mut Ui,
    f: &mut GridForm,
    levels: &[(String, f64)],
    m: &Model,
    delete: &mut Option<String>,
    l: Locale,
    fmt: &Formatter,
) {
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    dialog::field(
        ui,
        &t("ui.gridw.name"),
        Some(&t("ui.gridw.name_hint")),
        |ui| {
            ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(260.0));
        },
    );
    dialog::field(
        ui,
        &t("ui.gridw.prefix"),
        Some(&t("ui.gridw.prefix_hint")),
        |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut f.prefix)
                    .hint_text(t("ui.gridw.prefix_none"))
                    .desired_width(90.0),
            );
            let p = f.prefix.trim();
            ui.label(
                RichText::new(tra(
                    l,
                    "ui.gridw.prefix_example",
                    &[("a", &format!("{p}1")), ("b", &format!("{p}A"))],
                ))
                .small()
                .color(tk.text_weak),
            );
        },
    );
    dialog::field(
        ui,
        &t("ui.gridw.levels"),
        Some(&t("ui.gridw.levels_hint")),
        |ui| {
            let combo = |ui: &mut Ui, id: &str, value: &mut Option<String>, none: &str| {
                egui::ComboBox::from_id_salt(id)
                    .width(170.0)
                    .selected_text(value.clone().unwrap_or_else(|| t(none)))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(value, None, t(none));
                        for (n, z) in levels {
                            ui.selectable_value(
                                value,
                                Some(n.clone()),
                                format!("{n}  ({})", fmt.quantity(Quantity::Length, *z)),
                            );
                        }
                    });
            };
            ui.label(t("ui.gridw.from"));
            combo(ui, "gridw-base", &mut f.base_level, "ui.gridw.level_lowest");
            ui.label(t("ui.gridw.to"));
            combo(ui, "gridw-top", &mut f.top_level, "ui.gridw.level_highest");
        },
    );
    let z = |n: &Option<String>| {
        n.as_ref()
            .and_then(|n| levels.iter().find(|x| &x.0 == n))
            .map(|x| x.1)
    };
    if let (Some(a), Some(b)) = (z(&f.base_level), z(&f.top_level))
        && a > b
    {
        ui.label(
            RichText::new(t("ui.gridw.err_levels"))
                .small()
                .color(tk.error),
        );
    }
    dialog::field(
        ui,
        &t("ui.gridw.color"),
        Some(&t("ui.gridw.color_hint")),
        |ui| {
            let swatch = |ui: &mut Ui, c: Option<[u8; 3]>, on: bool| {
                let (rect, r) =
                    ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
                let fill = c.map_or(crate::theme::scene::GRID, |[r, g, b]| {
                    egui::Color32::from_rgb(r, g, b)
                });
                ui.painter().rect_filled(rect.shrink(3.0), 4.0, fill);
                if c.is_none() {
                    // the view's colour: a slash marks "no colour of its own"
                    ui.painter().line_segment(
                        [rect.shrink(5.0).left_bottom(), rect.shrink(5.0).right_top()],
                        egui::Stroke::new(1.5, tk.bg_input),
                    );
                }
                let ring = if on { tk.accent } else { tk.border };
                ui.painter().rect_stroke(
                    rect,
                    5.0,
                    egui::Stroke::new(if on { 2.0 } else { 1.0 }, ring),
                    egui::StrokeKind::Inside,
                );
                r.on_hover_cursor(egui::CursorIcon::PointingHand)
            };
            if swatch(ui, None, f.color.is_none())
                .on_hover_text(t("ui.gridw.color_default"))
                .clicked()
            {
                f.color = None;
            }
            for c in crate::gridstyle::PRESETS {
                if swatch(ui, Some(c), f.color == Some(c)).clicked() {
                    f.color = Some(c);
                }
            }
            let mut c = f.color.unwrap_or([120, 132, 150]);
            if egui::color_picker::color_edit_button_srgb(ui, &mut c)
                .on_hover_text(t("ui.gridw.color_custom"))
                .changed()
            {
                f.color = Some(c);
            }
        },
    );
    if !m.grids.is_empty() {
        egui::CollapsingHeader::new(tra(
            l,
            "ui.gridw.existing",
            &[("n", &m.grids.len().to_string())],
        ))
        .id_salt("gridw-existing")
        .default_open(false)
        .show(ui, |ui| {
            ui.label(
                RichText::new(t("ui.grid.delete_hint"))
                    .small()
                    .color(tk.text_weak),
            );
            let mut all: Vec<_> = m.grids.values().collect();
            all.sort_by(|a, b| a.look.group.cmp(&b.look.group).then(a.name.cmp(&b.name)));
            ui.horizontal_wrapped(|ui| {
                for g in all {
                    let text = match &g.look.group {
                        Some(gr) => format!("{}  ·  {gr}  ×", g.name),
                        None => format!("{}  ×", g.name),
                    };
                    if ui
                        .add(egui::Button::new(text).corner_radius(12))
                        .on_hover_text(t("ui.grid.delete_hint"))
                        .clicked()
                    {
                        *delete = Some(g.name.clone());
                    }
                }
            });
        });
    }
}

fn step_origin(ui: &mut Ui, f: &mut GridForm, lu: &str, lk: f64, l: Locale) {
    let t = |k: &str| tr(l, k);
    dialog::field(
        ui,
        &t("ui.gridw.origin"),
        Some(&t("ui.gridw.origin_hint")),
        |ui| {
            use crate::theme::scene::{AXIS_X, AXIS_Y};
            for (i, (axis, col)) in [("X", AXIS_X), ("Y", AXIS_Y)].into_iter().enumerate() {
                ui.label(RichText::new(axis).strong().color(col));
                dialog::number(ui, &mut f.origin[i], lu, lk, 0.05, 110.0);
            }
            if dialog::secondary_button(ui, &t("ui.gridw.origin_zero")).clicked() {
                f.origin = [0.0, 0.0];
            }
        },
    );
}

fn pattern_options(l: Locale) -> Vec<(LinePattern, Option<Icon>, String)> {
    [
        (LinePattern::DashDot, "ui.gridw.pattern_dash_dot"),
        (LinePattern::Dashed, "ui.gridw.pattern_dashed"),
        (LinePattern::Dotted, "ui.gridw.pattern_dotted"),
        (LinePattern::Solid, "ui.gridw.pattern_solid"),
    ]
    .into_iter()
    .map(|(p, k)| (p, None, tr(l, k)))
    .collect()
}

/// The section title of a direction: "X lines (1, 2, 3…)".
fn dir_title(l: Locale, d: GridDirection, key: &str) -> String {
    let names = match d {
        GridDirection::X => "1, 2, 3…",
        GridDirection::Y => "A, B, C…",
    };
    let axis = match d {
        GridDirection::X => "X",
        GridDirection::Y => "Y",
    };
    tra(l, key, &[("axis", axis), ("names", names)])
}

fn step_lines(ui: &mut Ui, f: &mut GridForm, lu: &str, lk: f64, l: Locale) {
    let t = |k: &str| tr(l, k);
    dialog::field(
        ui,
        &t("ui.gridw.which"),
        Some(&t("ui.gridw.which_hint")),
        |ui| {
            dialog::segmented(
                ui,
                &mut f.directions,
                &[
                    (Directions::XOnly, None, t("ui.gridw.x_only")),
                    (Directions::YOnly, None, t("ui.gridw.y_only")),
                    (Directions::Both, None, t("ui.gridw.both")),
                ],
            );
        },
    );
    for d in [GridDirection::X, GridDirection::Y] {
        if !f.directions.has(d) {
            continue;
        }
        let df = match d {
            GridDirection::X => &mut f.x,
            GridDirection::Y => &mut f.y,
        };
        dialog::section(ui, &dir_title(l, d, "ui.gridw.lines_of"));
        dialog::field(ui, &t("ui.gridw.pattern"), None, |ui| {
            dialog::segmented(ui, &mut df.pattern, &pattern_options(l));
        });
        dialog::field(
            ui,
            &t("ui.gridw.length"),
            Some(&t(if df.fixed {
                "ui.gridw.length_fixed_hint"
            } else {
                "ui.gridw.length_auto_hint"
            })),
            |ui| {
                dialog::segmented(
                    ui,
                    &mut df.fixed,
                    &[
                        (false, None, t("ui.gridw.length_auto")),
                        (true, None, t("ui.gridw.length_fixed")),
                    ],
                );
            },
        );
        if df.fixed {
            ui.horizontal(|ui| {
                dialog::field(ui, &t("ui.gridw.line_length"), None, |ui| {
                    dialog::number(ui, &mut df.line_length, lu, lk, 0.1, 120.0);
                });
                ui.add_space(12.0);
                dialog::field(ui, &t("ui.gridw.before"), None, |ui| {
                    dialog::number(ui, &mut df.before, lu, lk, 0.1, 120.0);
                });
            });
        }
    }
}

fn step_spans(ui: &mut Ui, f: &mut GridForm, lu: &str, lk: f64, l: Locale, fmt: &Formatter) {
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    for d in [GridDirection::X, GridDirection::Y] {
        if !f.directions.has(d) {
            continue;
        }
        let df = match d {
            GridDirection::X => &mut f.x,
            GridDirection::Y => &mut f.y,
        };
        dialog::section(ui, &dir_title(l, d, "ui.gridw.spans_of"));
        let was = df.regular;
        dialog::segmented(
            ui,
            &mut df.regular,
            &[
                (true, None, t("ui.gridw.regular")),
                (false, None, t("ui.gridw.irregular")),
            ],
        );
        if was && !df.regular {
            // start the list from what the regular spans were
            df.list = vec![df.length; df.count.max(1)];
        }
        ui.add_space(4.0);
        if df.regular {
            ui.horizontal(|ui| {
                dialog::field(ui, &t("ui.gridw.count"), None, |ui| {
                    ui.add_sized(
                        [90.0, crate::theme::space::FIELD],
                        egui::DragValue::new(&mut df.count)
                            .range(1..=200)
                            .speed(0.1),
                    );
                });
                ui.add_space(12.0);
                dialog::field(ui, &t("ui.gridw.span_length"), None, |ui| {
                    dialog::number(ui, &mut df.length, lu, lk, 0.05, 120.0);
                });
            });
        } else {
            let mut remove = None;
            egui::Grid::new(("gridw-list", d as u8))
                .num_columns(3)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for (i, s) in df.list.iter_mut().enumerate() {
                        ui.label(tra(l, "ui.gridw.span_n", &[("n", &(i + 1).to_string())]));
                        dialog::number(ui, s, lu, lk, 0.05, 110.0);
                        if ui
                            .small_button("×")
                            .on_hover_text(t("ui.gridw.remove_span"))
                            .clicked()
                        {
                            remove = Some(i);
                        }
                        ui.end_row();
                    }
                });
            if let Some(i) = remove {
                df.list.remove(i);
            }
            if dialog::secondary_button(ui, &t("ui.gridw.add_span")).clicked() {
                let last = df.list.last().copied().unwrap_or(6.0);
                df.list.push(last);
            }
            egui::CollapsingHeader::new(t("ui.gridw.typed"))
                .id_salt(("gridw-typed", d as u8))
                .default_open(false)
                .show(ui, |ui| {
                    ui.label(
                        RichText::new(t("ui.gridw.typed_hint"))
                            .small()
                            .color(tk.text_weak),
                    );
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut df.typed)
                                .hint_text("3*6 4,5")
                                .font(egui::TextStyle::Monospace)
                                .desired_width(200.0),
                        );
                        let parsed = parse_spans(&df.typed);
                        let ok = parsed.as_ref().is_ok_and(|v| !v.is_empty());
                        if ui
                            .add_enabled(ok, egui::Button::new(t("ui.gridw.apply")))
                            .clicked()
                            && let Ok(v) = parsed.as_ref()
                        {
                            // typed in the user's unit
                            df.list = v.iter().map(|s| s / lk).collect();
                        }
                        if let Err(bad) = parsed {
                            ui.label(
                                RichText::new(tra(l, "ui.gridw.typed_bad", &[("text", &bad)]))
                                    .small()
                                    .color(tk.error),
                            );
                        }
                    });
                });
        }
        let spans = df.spec().spans.list();
        let total: f64 = spans.iter().sum();
        ui.label(
            RichText::new(tra(
                l,
                "ui.gridw.summary",
                &[
                    ("n", &spans.len().to_string()),
                    ("lines", &(spans.len() + 1).to_string()),
                    ("total", &fmt.quantity(Quantity::Length, total)),
                ],
            ))
            .small()
            .color(tk.text_weak),
        );
    }
    dialog::section(ui, &t("ui.gridw.rotation_title"));
    dialog::field(
        ui,
        &t("ui.gridw.rotation"),
        Some(&t("ui.gridw.rotation_hint")),
        |ui| {
            ui.add_sized(
                [110.0, crate::theme::space::FIELD],
                egui::DragValue::new(&mut f.rotation)
                    .range(-360.0..=360.0)
                    .speed(0.5)
                    .max_decimals(2)
                    .suffix("°"),
            );
            for a in [0.0, 30.0, 45.0, 90.0] {
                if ui.small_button(format!("{a}°")).clicked() {
                    f.rotation = a;
                }
            }
        },
    );
}

// ---------------------------------------------------------------------------- the preview

/// The new grid in plan, to scale, over the grid lines already in the model (faint).
fn preview(
    ui: &mut Ui,
    lines: Option<&Vec<PlanLine>>,
    m: &Model,
    color: Option<[u8; 3]>,
    origin: [f64; 2],
    fmt: &Formatter,
    tk: &crate::theme::Tokens,
) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 200.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 8.0, tk.bg_input);
    p.rect_stroke(
        rect,
        8.0,
        egui::Stroke::new(1.0, tk.border),
        egui::StrokeKind::Inside,
    );
    let Some(lines) = lines.filter(|v| !v.is_empty()) else {
        p.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "—",
            egui::FontId::proportional(12.0),
            tk.text_weak,
        );
        return;
    };
    // the extent: the new lines and the finite old ones
    let mut pts: Vec<[f64; 2]> = lines.iter().flat_map(|l| [l.a, l.b]).collect();
    pts.push(origin);
    for g in m.grids.values() {
        if let Some(v) = g.curve().points() {
            pts.extend(v);
        } else {
            let o = g.offset;
            match g.direction {
                GridDirection::X => pts.push([o, origin[1]]),
                GridDirection::Y => pts.push([origin[0], o]),
            }
        }
    }
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in &pts {
        for i in 0..2 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    let inner = rect.shrink2(egui::vec2(34.0, 30.0));
    let (sx, sy) = ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0));
    let k = (inner.width() as f64 / sx).min(inner.height() as f64 / sy);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let at = |q: [f64; 2]| {
        egui::pos2(
            inner.center().x + ((q[0] - c[0]) * k) as f32,
            inner.center().y - ((q[1] - c[1]) * k) as f32,
        )
    };
    // old lines, faint
    let faint = tk.text_weak.gamma_multiply(0.35);
    for g in m.grids.values() {
        let seg = match g.curve().points() {
            Some(v) => v.into_iter().map(at).collect::<Vec<_>>(),
            None => match g.direction {
                GridDirection::X => vec![at([g.offset, lo[1]]), at([g.offset, hi[1]])],
                GridDirection::Y => vec![at([lo[0], g.offset]), at([hi[0], g.offset])],
            },
        };
        p.add(egui::Shape::line(seg, egui::Stroke::new(1.0, faint)));
    }
    // the new ones, in their colour and line type, a bubble at each end
    let ink = color.map_or(crate::theme::scene::GRID, |[r, g, b]| {
        egui::Color32::from_rgb(r, g, b)
    });
    let font = egui::FontId::proportional(10.5);
    for line in lines {
        let (a, b) = (at(line.a), at(line.b));
        crate::gridstyle::draw(&p, &[a, b], ink, 1.4, line.pattern);
        let dir = (b - a).normalized();
        for (end, out) in [(b, dir), (a, -dir)] {
            let cpos = end + out * 9.0;
            p.circle(cpos, 8.5, tk.bg_input, egui::Stroke::new(1.2, ink));
            p.text(
                cpos,
                egui::Align2::CENTER_CENTER,
                &line.name,
                font.clone(),
                tk.text,
            );
        }
    }
    // the origin
    let o = at(origin);
    p.line_segment(
        [o - egui::vec2(6.0, 0.0), o + egui::vec2(6.0, 0.0)],
        egui::Stroke::new(1.5, tk.accent),
    );
    p.line_segment(
        [o - egui::vec2(0.0, 6.0), o + egui::vec2(0.0, 6.0)],
        egui::Stroke::new(1.5, tk.accent),
    );
    p.text(
        o + egui::vec2(8.0, 4.0),
        egui::Align2::LEFT_TOP,
        format!(
            "({}, {})",
            fmt.quantity(Quantity::Length, origin[0]),
            fmt.quantity(Quantity::Length, origin[1])
        ),
        egui::FontId::proportional(10.0),
        tk.accent,
    );
}
