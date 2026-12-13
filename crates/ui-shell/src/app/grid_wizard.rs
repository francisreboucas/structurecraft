//! The grid wizard (Axes → Grid): one screen, the form on the left and the grid drawn to scale
//! on the right, with its spans dimensioned. What everyone needs comes first: a name and the
//! spans of each set of lines, read as a sentence ("4 spans of 6.00 m"); the origin, the
//! rotation, the levels, the colour, the line type and length and the name prefix wait under
//! More options. Nothing has to be typed as an expression: a sequence ("3*6 4.5") is only an
//! advanced shortcut for spans that differ.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use crate::gridgen::{
    DirectionSpec, Directions, GridError, GridSpec, LineLength, PlanLine, Spans, parse_spans,
};
use app_api::core_bim::LinePattern;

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
    /// Opens the wizard, with a name no grid has yet and no name prefix.
    pub(crate) fn open_grid_wizard(&mut self) {
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return;
        };
        let groups: BTreeSet<String> = m
            .grids
            .values()
            .filter_map(|g| g.look.group.clone())
            .collect();
        let base = tr(self.locale, "ui.gridw.default_name");
        let f = &mut self.grid_form;
        f.open = true;
        if f.name.trim().is_empty() || groups.contains(f.name.trim()) {
            f.name = (1..)
                .map(|i| format!("{base} {i}"))
                .find(|n| !groups.contains(n))
                .expect("infinite");
        }
        // the prefix starts empty: one is set only when the names would repeat
        f.prefix.clear();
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
            width: 940.0,
            modal: true,
        };
        let ctx_form = Ctx {
            levels: &levels,
            m: &m,
            lu,
            lk,
            l,
            fmt: &fmt,
        };
        let f = &mut self.grid_form;
        let mut made: Result<Vec<Command>, String> = Err(String::new());
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            let spec = f.spec();
            let lines = spec.lines();
            made = spec.commands(&|n| names.contains(n)).map_err(|e| match e {
                GridError::Key(k) => t(k),
                GridError::Taken(n) => tra(l, "ui.gridw.err_taken", &[("name", &n)]),
            });
            ui.horizontal_top(|ui| {
                // ---- the form
                ui.vertical(|ui| {
                    ui.set_width(FORM_W);
                    egui::ScrollArea::vertical()
                        .id_salt("gridw-form")
                        .max_height(PREVIEW_H)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            ui.set_width(FORM_W - 14.0);
                            form(ui, f, &ctx_form, &mut delete);
                        });
                });
                ui.add_space(16.0);
                // ---- the grid, to scale
                ui.vertical(|ui| {
                    preview(ui, lines.as_ref().ok(), &m, f, &fmt, tk);
                    // what blocks the grid is said once, in the footer
                });
            });
            let z = |n: &Option<String>| {
                n.as_ref()
                    .and_then(|n| levels.iter().find(|x| &x.0 == n))
                    .map(|x| x.1)
            };
            let levels_bad =
                matches!((z(&f.base_level), z(&f.top_level)), (Some(a), Some(b)) if a > b);
            let ready = if f.name.trim().is_empty() {
                Err(t("ui.gridw.err_name"))
            } else if levels_bad {
                Err(t("ui.gridw.err_levels"))
            } else {
                made.as_ref().map(|_| ()).map_err(|e| e.clone())
            };
            Footer {
                primary: t("ui.gridw.create"),
                ready,
                note: lines.as_ref().ok().map(|v| note(f, v.len(), &fmt, l)),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        if let Some(name) = delete {
            let intent = tra(l, "ui.intent.delete_grid", &[("name", &name)]);
            self.run(&intent, vec![Command::DeleteGridLine { grid: name }]);
        }
        match choice {
            Choice::Cancel => self.grid_form.open = false,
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

/// The width of the form column and the height of the preview.
const FORM_W: f32 = 400.0;
const PREVIEW_H: f32 = 470.0;

/// What the form reads from the app.
struct Ctx<'a> {
    levels: &'a [(String, f64)],
    m: &'a Model,
    lu: &'a str,
    lk: f64,
    l: Locale,
    fmt: &'a Formatter,
}

/// The footer's summary: "7 grid lines · 18.00 m × 10.00 m".
fn note(f: &GridForm, n: usize, fmt: &Formatter, l: Locale) -> String {
    let total = |d: &DirForm| fmt.quantity(Quantity::Length, d.spec().spans.list().iter().sum());
    let size = match f.directions {
        Directions::Both => format!("{} × {}", total(&f.x), total(&f.y)),
        Directions::XOnly => total(&f.x),
        Directions::YOnly => total(&f.y),
    };
    tra(
        l,
        "ui.gridw.note",
        &[("n", &n.to_string()), ("size", &size)],
    )
}

// ---------------------------------------------------------------------------- the form

fn form(ui: &mut Ui, f: &mut GridForm, c: &Ctx, delete: &mut Option<String>) {
    let t = |k: &str| tr(c.l, k);
    dialog::field(ui, &t("ui.gridw.name"), None, |ui| {
        ui.add(egui::TextEdit::singleline(&mut f.name).desired_width(ui.available_width()));
    });
    ui.add_space(6.0);
    for d in [GridDirection::X, GridDirection::Y] {
        direction_card(ui, f, d, c);
        ui.add_space(8.0);
    }
    egui::CollapsingHeader::new(RichText::new(t("ui.gridw.more")).strong())
        .id_salt("gridw-more")
        .default_open(false)
        .show(ui, |ui| more_options(ui, f, c, delete));
}

/// The set of lines of direction `d`: on or off, and its spans as a sentence.
fn direction_card(ui: &mut Ui, f: &mut GridForm, d: GridDirection, c: &Ctx) {
    let l = c.l;
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    let (title, names, hint) = match d {
        GridDirection::X => ("ui.gridw.x_title", "1, 2, 3…", "ui.gridw.x_hint"),
        GridDirection::Y => ("ui.gridw.y_title", "A, B, C…", "ui.gridw.y_hint"),
    };
    let other = match d {
        GridDirection::X => GridDirection::Y,
        GridDirection::Y => GridDirection::X,
    };
    let mut on = f.directions.has(d);
    let other_on = f.directions.has(other);
    egui::Frame::new()
        .fill(tk.bg_input)
        .stroke(egui::Stroke::new(
            1.0,
            if on { tk.border_strong } else { tk.border },
        ))
        .corner_radius(8)
        .inner_margin(egui::Margin::same(12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                // the last set left on cannot be turned off
                let r = ui.add_enabled(
                    !on || other_on,
                    egui::Checkbox::new(&mut on, RichText::new(t(title)).strong()),
                );
                r.on_disabled_hover_text(t("ui.gridw.one_needed"));
                ui.label(RichText::new(names).color(tk.text_weak));
            });
            ui.label(RichText::new(t(hint)).small().color(tk.text_faint));
            if !on {
                return;
            }
            let df = match d {
                GridDirection::X => &mut f.x,
                GridDirection::Y => &mut f.y,
            };
            ui.add_space(6.0);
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
            ui.add_space(6.0);
            if df.regular {
                // "4 spans of 6.00 m"
                ui.horizontal(|ui| {
                    ui.add_sized(
                        [64.0, crate::theme::space::FIELD],
                        egui::DragValue::new(&mut df.count)
                            .range(1..=200)
                            .speed(0.1),
                    );
                    ui.label(t("ui.gridw.spans_of_len"));
                    dialog::number(ui, &mut df.length, c.lu, c.lk, 0.05, 110.0);
                });
            } else {
                let mut remove = None;
                let many = df.list.len() > 1;
                egui::Grid::new(("gridw-list", d as u8))
                    .num_columns(3)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        for (i, s) in df.list.iter_mut().enumerate() {
                            ui.label(tra(l, "ui.gridw.span_n", &[("n", &(i + 1).to_string())]));
                            dialog::number(ui, s, c.lu, c.lk, 0.05, 110.0);
                            if many
                                && ui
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
                if ui.link(t("ui.gridw.add_span")).clicked() {
                    let last = df.list.last().copied().unwrap_or(6.0);
                    df.list.push(last);
                }
                typed_spans(ui, df, d, c.lk, l);
            }
            let spans = df.spec().spans.list();
            let total: f64 = spans.iter().sum();
            ui.add_space(4.0);
            ui.label(
                RichText::new(tra(
                    l,
                    "ui.gridw.summary",
                    &[
                        ("lines", &(spans.len() + 1).to_string()),
                        ("total", &c.fmt.quantity(Quantity::Length, total)),
                    ],
                ))
                .small()
                .color(tk.text_weak),
            );
        });
    let has = |x: GridDirection| if x == d { on } else { f.directions.has(x) };
    f.directions = match (has(GridDirection::X), has(GridDirection::Y)) {
        (true, true) => Directions::Both,
        (true, false) => Directions::XOnly,
        (false, true) => Directions::YOnly,
        (false, false) => f.directions,
    };
}

/// The advanced shortcut: the spans typed as a sequence ("3*6 4.5").
fn typed_spans(ui: &mut Ui, df: &mut DirForm, d: GridDirection, lk: f64, l: Locale) {
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    egui::CollapsingHeader::new(RichText::new(t("ui.gridw.typed")).small())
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
                        .desired_width(180.0),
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

/// What not everyone needs: origin, rotation, levels, colour, line type and length, prefix
/// and the grid lines already in the model.
fn more_options(ui: &mut Ui, f: &mut GridForm, c: &Ctx, delete: &mut Option<String>) {
    let l = c.l;
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    let (lu, lk) = (c.lu, c.lk);
    dialog::field(
        ui,
        &t("ui.gridw.origin"),
        Some(&t("ui.gridw.origin_hint")),
        |ui| {
            use crate::theme::scene::{AXIS_X, AXIS_Y};
            for (i, (axis, col)) in [("X", AXIS_X), ("Y", AXIS_Y)].into_iter().enumerate() {
                ui.label(RichText::new(axis).strong().color(col));
                dialog::number(ui, &mut f.origin[i], lu, lk, 0.05, 100.0);
            }
        },
    );
    dialog::field(
        ui,
        &t("ui.gridw.rotation"),
        Some(&t("ui.gridw.rotation_hint")),
        |ui| {
            ui.add_sized(
                [90.0, crate::theme::space::FIELD],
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
    dialog::field(
        ui,
        &t("ui.gridw.levels"),
        Some(&t("ui.gridw.levels_hint")),
        |ui| {
            let combo = |ui: &mut Ui, id: &str, value: &mut Option<String>, none: &str| {
                egui::ComboBox::from_id_salt(id)
                    .width(130.0)
                    .selected_text(value.clone().unwrap_or_else(|| t(none)))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(value, None, t(none));
                        for (n, z) in c.levels {
                            ui.selectable_value(
                                value,
                                Some(n.clone()),
                                format!("{n}  ({})", c.fmt.quantity(Quantity::Length, *z)),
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
    dialog::field(ui, &t("ui.gridw.color"), None, |ui| {
        let swatch = |ui: &mut Ui, c: Option<[u8; 3]>, on: bool| {
            let (rect, r) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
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
    });
    // one line type and one length for the whole grid
    dialog::field(ui, &t("ui.gridw.pattern"), None, |ui| {
        let mut p = f.x.pattern;
        if dialog::segmented(ui, &mut p, &pattern_options(l)) {
            f.x.pattern = p;
            f.y.pattern = p;
        }
    });
    let mut fixed = f.x.fixed;
    dialog::field(
        ui,
        &t("ui.gridw.length"),
        Some(&t(if fixed {
            "ui.gridw.length_fixed_hint"
        } else {
            "ui.gridw.length_auto_hint"
        })),
        |ui| {
            dialog::segmented(
                ui,
                &mut fixed,
                &[
                    (false, None, t("ui.gridw.length_auto")),
                    (true, None, t("ui.gridw.length_fixed")),
                ],
            );
        },
    );
    f.x.fixed = fixed;
    f.y.fixed = fixed;
    if fixed {
        ui.horizontal(|ui| {
            dialog::field(ui, &t("ui.gridw.line_length"), None, |ui| {
                dialog::number(ui, &mut f.x.line_length, lu, lk, 0.1, 100.0);
            });
            ui.add_space(12.0);
            dialog::field(ui, &t("ui.gridw.before"), None, |ui| {
                dialog::number(ui, &mut f.x.before, lu, lk, 0.1, 100.0);
            });
        });
        f.y.line_length = f.x.line_length;
        f.y.before = f.x.before;
    }
    prefix_field(ui, f, l);
    if !c.m.grids.is_empty() {
        dialog::field(
            ui,
            &tra(
                l,
                "ui.gridw.existing",
                &[("n", &c.m.grids.len().to_string())],
            ),
            Some(&t("ui.grid.delete_hint")),
            |ui| {
                let mut all: Vec<_> = c.m.grids.values().collect();
                all.sort_by(|a, b| a.look.group.cmp(&b.look.group).then(a.name.cmp(&b.name)));
                ui.horizontal_wrapped(|ui| {
                    for g in all {
                        let r =
                            ui.add(egui::Button::new(format!("{}  ×", g.name)).corner_radius(12));
                        let r = match &g.look.group {
                            Some(gr) => r.on_hover_text(gr),
                            None => r,
                        };
                        if r.clicked() {
                            *delete = Some(g.name.clone());
                        }
                    }
                });
            },
        );
    }
}

/// The prefix put before every line's name ("B-1", "B-A").
fn prefix_field(ui: &mut Ui, f: &mut GridForm, l: Locale) {
    let t = |k: &str| tr(l, k);
    let tk = crate::theme::of(ui);
    dialog::field(
        ui,
        &t("ui.gridw.prefix"),
        Some(&t("ui.gridw.prefix_hint")),
        |ui| {
            ui.add(
                egui::TextEdit::singleline(&mut f.prefix)
                    .hint_text(t("ui.gridw.prefix_none"))
                    .desired_width(80.0),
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

// ---------------------------------------------------------------------------- the preview

/// The new grid in plan, to scale, its spans dimensioned, over the grid lines already in the
/// model (faint; those under a new line are left out).
fn preview(
    ui: &mut Ui,
    lines: Option<&Vec<PlanLine>>,
    m: &Model,
    f: &GridForm,
    fmt: &Formatter,
    tk: &crate::theme::Tokens,
) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, PREVIEW_H), egui::Sense::hover());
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
    let origin = f.origin;
    // the extent: the new lines (the old ones only add faint context)
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for q in lines.iter().flat_map(|l| [l.a, l.b]).chain([origin]) {
        for i in 0..2 {
            lo[i] = lo[i].min(q[i]);
            hi[i] = hi[i].max(q[i]);
        }
    }
    // room for the bubbles and the dimensions
    let inner = rect.shrink2(egui::vec2(80.0, 66.0));
    let (sx, sy) = ((hi[0] - lo[0]).max(1.0), (hi[1] - lo[1]).max(1.0));
    let k = (inner.width() as f64 / sx).min(inner.height() as f64 / sy);
    let c = [(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0];
    let at = |q: [f64; 2]| {
        egui::pos2(
            inner.center().x + ((q[0] - c[0]) * k) as f32,
            inner.center().y - ((q[1] - c[1]) * k) as f32,
        )
    };
    // old lines, faint, but not those a new line covers
    let faint = tk.text_weak.gamma_multiply(0.3);
    let covered = |d: GridDirection, o: f64| {
        lines
            .iter()
            .any(|n| n.direction == d && n.axis.is_some_and(|a| (a - o).abs() < 1e-6))
    };
    for g in m.grids.values() {
        let seg = match g.curve().points() {
            Some(v) => v.into_iter().map(at).collect::<Vec<_>>(),
            None if covered(g.direction, g.offset) => continue,
            None => match g.direction {
                GridDirection::X => vec![at([g.offset, lo[1]]), at([g.offset, hi[1]])],
                GridDirection::Y => vec![at([lo[0], g.offset]), at([hi[0], g.offset])],
            },
        };
        p.add(egui::Shape::line(seg, egui::Stroke::new(1.0, faint)));
    }
    // the new ones, in their colour and line type, a bubble at each end
    let ink = f.color.map_or(crate::theme::scene::GRID, |[r, g, b]| {
        egui::Color32::from_rgb(r, g, b)
    });
    let font = egui::FontId::proportional(10.5);
    // one bubble size for all, wide enough for the longest name ("G2-12")
    let radius = lines
        .iter()
        .map(|l| {
            p.layout_no_wrap(l.name.clone(), font.clone(), tk.text)
                .size()
                .x
                / 2.0
                + 4.0
        })
        .fold(9.5_f32, f32::max);
    // the outermost bubbles, where the dimensions go
    let (mut top, mut left) = (f32::MAX, f32::MAX);
    for line in lines {
        let (a, b) = (at(line.a), at(line.b));
        crate::gridstyle::draw(&p, &[a, b], ink, 1.4, line.pattern);
        let dir = (b - a).normalized();
        for (end, out) in [(b, dir), (a, -dir)] {
            let cpos = end + out * (radius + 1.0);
            match line.direction {
                GridDirection::X => top = top.min(cpos.y - radius),
                GridDirection::Y => left = left.min(cpos.x - radius),
            }
            p.circle(cpos, radius, tk.bg_input, egui::Stroke::new(1.2, ink));
            p.text(
                cpos,
                egui::Align2::CENTER_CENTER,
                &line.name,
                font.clone(),
                tk.text,
            );
        }
    }
    // the spans, dimensioned along the top (numbered lines) and the left (lettered lines);
    // unrotated only
    if f.rotation.abs() < 1e-9 {
        let dim = egui::Stroke::new(1.0, tk.text_weak);
        let dfont = egui::FontId::proportional(10.5);
        let tick = |a: egui::Pos2| {
            p.line_segment([a + egui::vec2(-3.0, 3.0), a + egui::vec2(3.0, -3.0)], dim);
        };
        let xs: Vec<f64> = lines
            .iter()
            .filter(|l| l.direction == GridDirection::X)
            .map(|l| l.a[0])
            .collect();
        let ys: Vec<f64> = lines
            .iter()
            .filter(|l| l.direction == GridDirection::Y)
            .map(|l| l.a[1])
            .collect();
        if xs.len() > 1 {
            let y = (top - 12.0).max(rect.top() + 18.0);
            for w in xs.windows(2) {
                let (a, b) = (at([w[0], hi[1]]), at([w[1], hi[1]]));
                let (a, b) = (egui::pos2(a.x, y), egui::pos2(b.x, y));
                p.line_segment([a, b], dim);
                tick(a);
                tick(b);
                if b.x - a.x > 30.0 {
                    p.text(
                        egui::pos2((a.x + b.x) / 2.0, y - 2.0),
                        egui::Align2::CENTER_BOTTOM,
                        fmt.quantity(Quantity::Length, w[1] - w[0]),
                        dfont.clone(),
                        tk.text_weak,
                    );
                }
            }
        }
        if ys.len() > 1 {
            let x = (left - 12.0).max(rect.left() + 18.0);
            for w in ys.windows(2) {
                let (a, b) = (at([lo[0], w[0]]), at([lo[0], w[1]]));
                let (a, b) = (egui::pos2(x, a.y), egui::pos2(x, b.y));
                p.line_segment([a, b], dim);
                tick(a);
                tick(b);
                if (a.y - b.y).abs() > 30.0 {
                    let g = p.layout_no_wrap(
                        fmt.quantity(Quantity::Length, w[1] - w[0]),
                        dfont.clone(),
                        tk.text_weak,
                    );
                    let mid =
                        egui::pos2(x - 2.0 - g.size().y, (a.y + b.y) / 2.0 + g.size().x / 2.0);
                    p.add(
                        egui::epaint::TextShape::new(mid, g, tk.text_weak)
                            .with_angle(-std::f32::consts::FRAC_PI_2),
                    );
                }
            }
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
}
