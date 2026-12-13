//! The truss wizard (Steel group): four steps, Type → Geometry → Position → Sections, with the
//! truss drawn to scale above them all the way. It creates the chords as beams and the web as
//! braces, cut at every joint, in one undoable step.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};
use crate::truss::{Member3, Role, TrussShape, TrussSpec, TrussWeb};

/// Sections the wizard starts with, whatever the workspace's catalog: chords, then the web.
pub(crate) const DEFAULT_SECTIONS: [&str; 2] = ["RHS 150x100x6", "CHS 88.9x4"];

const STEPS: usize = 4;

/// The wizard's state, kept between openings so the next truss starts from the last one.
#[derive(Debug, Clone)]
pub(crate) struct TrussForm {
    pub open: bool,
    pub step: usize,
    pub shape: TrussShape,
    pub web: TrussWeb,
    pub height: f64,
    pub end_height: f64,
    pub panels: usize,
    /// The bottom chord, from `start` to `end` (m).
    pub start: [f64; 3],
    pub end: [f64; 3],
    pub top: String,
    pub bottom: String,
    pub diagonal: String,
    pub vertical: String,
    pub grade: String,
    /// Diagonals and verticals pinned at both ends; the chords run through.
    pub web_pinned: bool,
}

impl Default for TrussForm {
    fn default() -> Self {
        Self {
            open: false,
            step: 0,
            shape: TrussShape::Parallel,
            web: TrussWeb::Pratt,
            height: 1.5,
            end_height: 0.0,
            panels: 8,
            start: [0.0, 0.0, 0.0],
            end: [12.0, 0.0, 0.0],
            top: DEFAULT_SECTIONS[0].into(),
            bottom: DEFAULT_SECTIONS[0].into(),
            diagonal: DEFAULT_SECTIONS[1].into(),
            vertical: DEFAULT_SECTIONS[1].into(),
            grade: String::new(),
            web_pinned: true,
        }
    }
}

impl TrussForm {
    fn spec(&self) -> TrussSpec {
        TrussSpec {
            shape: self.shape,
            web: self.web,
            height: self.height,
            end_height: if self.shape == TrussShape::Parallel {
                self.height
            } else {
                self.end_height
            },
            panels: self.panels,
        }
    }

    fn span(&self) -> f64 {
        (0..3)
            .map(|i| (self.end[i] - self.start[i]).powi(2))
            .sum::<f64>()
            .sqrt()
    }

    /// Moves the end along the span's direction (along X when there is none yet).
    fn set_span(&mut self, l: f64) {
        let now = self.span();
        let u = if now > 1e-9 {
            [0, 1, 2].map(|i| (self.end[i] - self.start[i]) / now)
        } else {
            [1.0, 0.0, 0.0]
        };
        self.end = [0, 1, 2].map(|i| self.start[i] + u[i] * l);
    }

    fn section_of(&self, r: Role) -> &str {
        match r {
            Role::Top => &self.top,
            Role::Bottom => &self.bottom,
            Role::Diagonal => &self.diagonal,
            Role::Vertical => &self.vertical,
        }
    }
}

impl StructureApp {
    /// Opens the wizard on its first step; a selected beam gives the bottom chord.
    pub(crate) fn open_truss(&mut self) {
        let ws = self.ws();
        let axis = self.selected_beam_axis();
        let f = &mut self.truss_form;
        f.open = true;
        f.step = 0;
        if let Some((a, b)) = axis {
            f.start = a;
            f.end = b;
        }
        if !ws.steel_grades.contains(&f.grade.as_str()) {
            f.grade = ws
                .steel_grades
                .first()
                .copied()
                .unwrap_or("A36")
                .to_string();
        }
    }

    /// The axis of the one beam selected, if that is the selection.
    fn selected_beam_axis(&self) -> Option<([f64; 3], [f64; 3])> {
        let m = self.session.as_ref()?.model();
        if self.multi.len() != 1 {
            return None;
        }
        let e = m.elements.get(&self.selected?)?;
        if e.member_kind()? != MemberKind::Beam {
            return None;
        }
        let a = e.axis()?;
        Some((
            [a.start.x, a.start.y, a.start.z],
            [a.end.x, a.end.y, a.end.z],
        ))
    }

    pub(crate) fn truss_window(&mut self, ctx: &egui::Context) {
        if !self.truss_form.open {
            return;
        }
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let ws = self.ws();
        let fmt = self.fmt();
        let (lu, lk) = self.unit(Quantity::Length);
        let profiles: Vec<String> = ws.profiles().iter().map(|p| p.to_string()).collect();
        let beam_axis = self.selected_beam_axis();
        let title = t("ui.truss.title");
        let subtitle = t("ui.truss.subtitle");
        let spec = Spec {
            id: "truss-wizard",
            title: &title,
            subtitle: &subtitle,
            width: 560.0,
            modal: true,
        };
        let f = &mut self.truss_form;
        let mut back = false;
        let mut placed: Result<Vec<Member3>, String> = Err(String::new());
        let choice = dialog::show(ctx, &spec, |ui| {
            let tk = crate::theme::of(ui);
            // ---- the steps, which can also be clicked
            let names = [
                "ui.truss.step_type",
                "ui.truss.step_geometry",
                "ui.truss.step_position",
                "ui.truss.step_sections",
            ];
            let opts: Vec<(usize, Option<Icon>, String)> = names
                .iter()
                .enumerate()
                .map(|(i, k)| (i, None, format!("{}  {}", i + 1, t(k))))
                .collect();
            dialog::segmented(ui, &mut f.step, &opts);
            ui.add_space(8.0);

            // ---- the truss to scale
            let spec = f.spec();
            let span = f.span();
            let members = spec.members(span);
            sketch(
                ui,
                members.as_ref().map_err(|k| t(k)),
                span,
                f.height,
                &fmt,
                tk,
            );
            placed = crate::truss::place(&spec, f.start, f.end).map_err(t);
            ui.add_space(4.0);

            match f.step {
                0 => {
                    dialog::field(
                        ui,
                        &t("ui.truss.shape"),
                        Some(&t("ui.truss.shape_hint")),
                        |ui| {
                            let opts: Vec<_> = TrussShape::ALL
                                .iter()
                                .map(|s| (*s, None, t(s.key())))
                                .collect();
                            dialog::segmented(ui, &mut f.shape, &opts);
                        },
                    );
                    dialog::field(ui, &t("ui.truss.web"), Some(&t(web_hint(f.web))), |ui| {
                        let opts: Vec<_> = TrussWeb::ALL
                            .iter()
                            .map(|w| (*w, None, t(w.key())))
                            .collect();
                        dialog::segmented(ui, &mut f.web, &opts);
                    });
                }
                1 => {
                    let mut len = span;
                    dialog::field(
                        ui,
                        &t("ui.truss.span"),
                        Some(&t("ui.truss.span_hint")),
                        |ui| {
                            if dialog::number(ui, &mut len, lu, lk, 0.05, 120.0) {
                                f.set_span(len.max(0.0));
                            }
                        },
                    );
                    let h_key = match f.shape {
                        TrussShape::Parallel => "ui.truss.height",
                        TrussShape::Gable => "ui.truss.height_ridge",
                        TrussShape::Mono => "ui.truss.height_high",
                    };
                    dialog::field(ui, &t(h_key), None, |ui| {
                        dialog::number(ui, &mut f.height, lu, lk, 0.01, 120.0);
                    });
                    if f.shape != TrussShape::Parallel {
                        dialog::field(
                            ui,
                            &t("ui.truss.end_height"),
                            Some(&t("ui.truss.end_height_hint")),
                            |ui| {
                                dialog::number(ui, &mut f.end_height, lu, lk, 0.01, 120.0);
                            },
                        );
                    }
                    dialog::field(
                        ui,
                        &t("ui.truss.panels"),
                        Some(&t("ui.truss.panels_hint")),
                        |ui| {
                            ui.add_sized(
                                [120.0, crate::theme::space::FIELD],
                                egui::DragValue::new(&mut f.panels)
                                    .range(2..=200)
                                    .speed(0.1),
                            );
                            if span > 0.0 && f.panels > 0 {
                                ui.label(
                                    RichText::new(tra(
                                        l,
                                        "ui.truss.panel_width",
                                        &[(
                                            "w",
                                            &fmt.quantity(Quantity::Length, span / f.panels as f64),
                                        )],
                                    ))
                                    .small()
                                    .color(tk.text_weak),
                                );
                            }
                        },
                    );
                }
                2 => {
                    dialog::field(ui, &t("ui.truss.start"), None, |ui| {
                        dialog::coords(ui, &mut f.start, 3, lu, lk)
                    });
                    dialog::field(
                        ui,
                        &t("ui.truss.end"),
                        Some(&t("ui.truss.position_hint")),
                        |ui| dialog::coords(ui, &mut f.end, 3, lu, lk),
                    );
                    if let Some((a, b)) = beam_axis
                        && dialog::secondary_button(ui, &t("ui.truss.from_beam")).clicked()
                    {
                        f.start = a;
                        f.end = b;
                    }
                }
                _ => {
                    let has_verticals = members
                        .as_ref()
                        .is_ok_and(|m| m.iter().any(|x| x.0 == Role::Vertical));
                    for (key, role, id) in [
                        ("ui.truss.top", Role::Top, "truss-top"),
                        ("ui.truss.bottom", Role::Bottom, "truss-bottom"),
                        ("ui.truss.diagonal", Role::Diagonal, "truss-diagonal"),
                        ("ui.truss.vertical", Role::Vertical, "truss-vertical"),
                    ] {
                        if role == Role::Vertical && !has_verticals {
                            continue;
                        }
                        let value = match role {
                            Role::Top => &mut f.top,
                            Role::Bottom => &mut f.bottom,
                            Role::Diagonal => &mut f.diagonal,
                            Role::Vertical => &mut f.vertical,
                        };
                        dialog::field(ui, &t(key), None, |ui| {
                            dialog::section_combo(
                                ui,
                                id,
                                260.0,
                                value,
                                &profiles,
                                &t("ui.form.search_profile"),
                                &fmt,
                            );
                        });
                    }
                    dialog::field(ui, &t("ui.props.material"), None, |ui| {
                        egui::ComboBox::from_id_salt("truss-grade")
                            .width(160.0)
                            .selected_text(&f.grade)
                            .show_ui(ui, |ui| {
                                for g in ws.steel_grades {
                                    ui.selectable_value(&mut f.grade, g.to_string(), *g);
                                }
                            });
                    });
                    dialog::field(ui, "", None, |ui| {
                        ui.checkbox(&mut f.web_pinned, t("ui.truss.web_pinned"))
                    });
                }
            }
            if f.step > 0 {
                ui.add_space(4.0);
                if dialog::secondary_button(ui, &t("ui.truss.back")).clicked() {
                    back = true;
                }
            }
            let last = f.step + 1 == STEPS;
            // a step can be left once what it sets is right; the last one needs everything
            let ready = match f.step {
                0 => Ok(()),
                1 => members.as_ref().map(|_| ()).map_err(|k| t(k)),
                _ => placed.as_ref().map(|_| ()).map_err(|e| e.clone()),
            };
            Footer {
                primary: t(if last {
                    "ui.truss.create"
                } else {
                    "ui.truss.next"
                }),
                ready,
                note: placed
                    .as_ref()
                    .ok()
                    .map(|m| tra(l, "ui.truss.count", &[("n", &m.len().to_string())])),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });
        if back {
            self.truss_form.step = self.truss_form.step.saturating_sub(1);
        }
        match choice {
            Choice::Cancel => self.truss_form.open = false,
            Choice::Primary if self.truss_form.step + 1 < STEPS => self.truss_form.step += 1,
            Choice::Primary => {
                if let Ok(members) = placed {
                    self.create_truss(members);
                }
            }
            Choice::Stay => {}
        }
    }

    fn create_truss(&mut self, members: Vec<Member3>) {
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let ws = self.ws();
        let f = self.truss_form.clone();
        let chords = members
            .iter()
            .filter(|x| matches!(x.0, Role::Top | Role::Bottom))
            .count();
        let mut beam_marks = next_marks(&m, MemberKind::Beam, ws.marks, chords).into_iter();
        let mut brace_marks =
            next_marks(&m, MemberKind::Brace, ws.marks, members.len() - chords).into_iter();
        let mut levels: Vec<_> = m.levels.values().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let base_z = f.start[2].min(f.end[2]);
        let level = levels
            .iter()
            .rev()
            .find(|l| l.elevation <= base_z + 0.02)
            .map(|l| l.name.clone());
        let mut names = vec![];
        let cmds: Vec<Command> = members
            .iter()
            .map(|(role, a, b)| {
                let chord = matches!(role, Role::Top | Role::Bottom);
                let name = if chord {
                    beam_marks.next()
                } else {
                    brace_marks.next()
                };
                names.extend(name.clone());
                Command::CreateMember {
                    member_type: None,
                    kind: if chord {
                        MemberKind::Beam
                    } else {
                        MemberKind::Brace
                    },
                    start: *a,
                    end: *b,
                    material: f.grade.clone(),
                    section: dialog::steel_section(f.section_of(*role)),
                    name,
                    level: level.clone(),
                    rotation: 0.0,
                    releases: (!chord && f.web_pinned)
                        .then_some(app_api::core_bim::Releases::PINNED),
                }
            })
            .collect();
        let range = match (names.first(), names.last()) {
            (Some(a), Some(b)) if a != b => format!("{a}…{b}"),
            (Some(a), _) => a.clone(),
            _ => String::new(),
        };
        let intent = tra(self.locale, "ui.intent.truss", &[("elements", &range)]);
        if self.run(&intent, cmds) {
            self.truss_form.open = false;
        }
    }
}

fn web_hint(w: TrussWeb) -> &'static str {
    match w {
        TrussWeb::Pratt => "ui.truss.web_pratt_hint",
        TrussWeb::Howe => "ui.truss.web_howe_hint",
        TrussWeb::Warren => "ui.truss.web_warren_hint",
        TrussWeb::WarrenVerticals => "ui.truss.web_warren_verticals_hint",
    }
}

/// The truss in elevation, to scale: chords strong, web lighter, with its span and height.
fn sketch(
    ui: &mut Ui,
    members: Result<&Vec<crate::truss::Member2>, String>,
    span: f64,
    height: f64,
    fmt: &Formatter,
    tk: &crate::theme::Tokens,
) {
    let w = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(w, 150.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, tk.bg_faint);
    let members = match members {
        Ok(m) => m,
        Err(e) => {
            p.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                e,
                egui::FontId::proportional(12.5),
                tk.error,
            );
            return;
        }
    };
    let inner = rect.shrink2(egui::vec2(28.0, 26.0));
    let k = (inner.width() as f64 / span.max(1e-9)).min(inner.height() as f64 / height.max(1e-9));
    let x0 = inner.center().x - (span * k) as f32 / 2.0;
    let y0 = inner.center().y + (height * k) as f32 / 2.0;
    let at = |q: [f64; 2]| egui::pos2(x0 + (q[0] * k) as f32, y0 - (q[1] * k) as f32);
    for (role, a, b) in members {
        let (wd, c) = match role {
            Role::Top | Role::Bottom => (2.5, tk.accent),
            Role::Diagonal => (1.5, tk.text),
            Role::Vertical => (1.5, tk.text_weak),
        };
        p.line_segment([at(*a), at(*b)], egui::Stroke::new(wd, c));
    }
    for (_, a, b) in members {
        for q in [a, b] {
            p.circle_filled(at(*q), 2.0, tk.text);
        }
    }
    // supports and dimensions
    for x in [0.0, span] {
        let c = at([x, 0.0]);
        p.add(egui::Shape::convex_polygon(
            vec![c, c + egui::vec2(-6.0, 9.0), c + egui::vec2(6.0, 9.0)],
            egui::Color32::TRANSPARENT,
            egui::Stroke::new(1.2, tk.text_weak),
        ));
    }
    p.text(
        at([span / 2.0, 0.0]) + egui::vec2(0.0, 12.0),
        egui::Align2::CENTER_TOP,
        fmt.quantity(Quantity::Length, span),
        egui::FontId::proportional(11.5),
        tk.text_weak,
    );
    p.text(
        egui::pos2(rect.right() - 6.0, at([span, height]).y),
        egui::Align2::RIGHT_CENTER,
        format!("h {}", fmt.quantity(Quantity::Length, height)),
        egui::FontId::proportional(11.5),
        tk.text_weak,
    );
}
