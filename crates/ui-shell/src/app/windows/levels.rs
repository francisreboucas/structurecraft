//! Levels manager, modelled on ConstructCraft's Levels dialog: a section of the building on the
//! left (levels to scale, click one to pick it) and, on the right, the levels from the top down
//! with their name, elevation and height up to the next level, all edited in place. *Add above*
//! and *Add below* insert a level beside the picked one; *Delete* asks first and is refused
//! while elements use the level.
//!
//! Every edit is a `set_level` / `create_level` / `delete_level` command, applied at once so the
//! model follows; *Cancel* undoes all of them, *OK* keeps them.

use super::*;
use crate::app::dialog::{self, Choice, Footer, Spec};

/// Least distance kept between two levels (m), as in `set_level`.
const GAP: f64 = 0.01;
/// Storey height for a level added where there is no neighbour to go by (m).
const STOREY: f64 = 3.0;

impl StructureApp {
    pub(crate) fn level_window(&mut self, ctx: &egui::Context) {
        if !self.level_form.open {
            return;
        }
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            self.level_form.open = false;
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let (lu, lk) = self.unit(Quantity::Length);
        let fmt = self.fmt();
        // lowest first; drawn from the top down
        let mut levels: Vec<app_api::core_bim::Level> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let selected = self
            .level_form
            .selected
            .filter(|id| m.levels.contains_key(id))
            .or(levels.last().map(|lv| lv.id));
        self.level_form.selected = selected;
        let users = |id: Id| m.elements.values().filter(|e| e.level == Some(id)).count();

        let mut cmds: Vec<(String, Command)> = Vec::new();
        let mut pick: Option<Id> = None;
        let mut add: Option<bool> = None; // Some(true) above, Some(false) below
        let mut ask_delete = false;
        let title = t("ui.levels.title");
        let subtitle = t("ui.levels.subtitle");
        let spec = Spec {
            id: "levels-dialog",
            icon: Icon::Level,
            title: &title,
            subtitle: &subtitle,
            width: 820.0,
            modal: true,
        };
        let applied = self.level_form.applied;
        let choice = dialog::show(ctx, &spec, |ui| {
            if levels.is_empty() {
                ui.label(RichText::new(t("ui.levels.empty")).color(crate::theme::of(ui).text_weak));
                ui.add_space(8.0);
                if dialog::primary_button(ui, &t("ui.levels.add_first"), true).clicked() {
                    cmds.push((
                        tra(l, "ui.intent.level", &[("name", &t("ui.level.ground"))]),
                        Command::CreateLevel {
                            name: t("ui.level.ground"),
                            elevation: 0.0,
                        },
                    ));
                }
            } else {
                let height = (levels.len() as f32 * 44.0 + 34.0).clamp(240.0, 440.0);
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    if let Some(p) = section(ui, &levels, selected, &fmt, egui::vec2(220.0, height))
                    {
                        pick = Some(p);
                    }
                    ui.vertical(|ui| {
                        if let Some(p) =
                            table(ui, &levels, selected, height, (lu, lk), l, &mut cmds)
                        {
                            pick = Some(p);
                        }
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            if ui.button(t("ui.levels.add_above")).clicked() {
                                add = Some(true);
                            }
                            if ui.button(t("ui.levels.add_below")).clicked() {
                                add = Some(false);
                            }
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let Some(id) = selected else { return };
                                    let name = m.levels[&id].name.clone();
                                    let n = users(id);
                                    let tk = crate::theme::of(ui);
                                    let b = egui::Button::new(
                                        RichText::new(tra(
                                            l,
                                            "ui.levels.delete",
                                            &[("name", &name)],
                                        ))
                                        .color(if n == 0 { tk.error } else { tk.text_weak }),
                                    );
                                    let r = ui.add_enabled(n == 0, b).on_disabled_hover_text(tra(
                                        l,
                                        "ui.levels.in_use",
                                        &[("n", &n.to_string())],
                                    ));
                                    if r.clicked() {
                                        ask_delete = true;
                                    }
                                },
                            );
                        });
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(t("ui.levels.follow"))
                                .small()
                                .color(crate::theme::of(ui).text_weak),
                        );
                    });
                });
            }
            Footer {
                primary: t("ui.ok"),
                ready: Ok(()),
                note: (applied > 0)
                    .then(|| tra(l, "ui.levels.changes", &[("n", &applied.to_string())])),
                cancel: Some(t("ui.cancel")),
                danger: false,
            }
        });

        if let Some(p) = pick {
            self.level_form.selected = Some(p);
        }
        // add a level beside the picked one: halfway to the neighbour, or a storey away
        if let (Some(above), Some(sel)) = (add, selected) {
            let i = levels.iter().position(|lv| lv.id == sel).unwrap_or(0);
            let here = levels[i].elevation;
            let elevation = if above {
                match levels.get(i + 1) {
                    Some(next) if next.elevation - here >= 2.0 * GAP => {
                        (here + next.elevation) / 2.0
                    }
                    Some(_) => f64::NAN,
                    None => {
                        let storey = i
                            .checked_sub(1)
                            .map_or(STOREY, |j| here - levels[j].elevation);
                        here + storey.max(GAP)
                    }
                }
            } else {
                match i.checked_sub(1).map(|j| &levels[j]) {
                    Some(prev) if here - prev.elevation >= 2.0 * GAP => {
                        (here + prev.elevation) / 2.0
                    }
                    Some(_) => f64::NAN,
                    None => here - STOREY,
                }
            };
            if elevation.is_finite() {
                let name = free_level_name(&m, &t("ui.level.floor"));
                cmds.push((
                    tra(l, "ui.intent.level", &[("name", &name)]),
                    Command::CreateLevel {
                        name: name.clone(),
                        elevation: (elevation * 1000.0).round() / 1000.0,
                    },
                ));
                self.level_form.pick_name = Some(name);
            } else {
                self.error(t("ui.levels.no_room"));
            }
        }
        if ask_delete {
            self.level_form.delete = selected;
        }
        for (intent, cmd) in cmds {
            if self.run(&intent, vec![cmd]) {
                self.level_form.applied += 1;
            }
        }
        // select the level just added
        if let Some(name) = self.level_form.pick_name.take()
            && let Some(id) = self
                .session
                .as_ref()
                .and_then(|s| s.model().resolve_level(&name).ok())
        {
            self.level_form.selected = Some(id);
        }
        self.delete_level_confirm(ctx);
        match choice {
            Choice::Primary => {
                self.level_form.open = false;
            }
            Choice::Cancel => {
                // undo everything this dialog did
                let n = std::mem::take(&mut self.level_form.applied);
                let ctx = self.ctx("cancel level edits");
                if let Some(s) = self.session.as_mut() {
                    for _ in 0..n {
                        if s.undo(&ctx).is_err() {
                            break;
                        }
                    }
                }
                self.checks_rev = None;
                self.level_form.open = false;
            }
            Choice::Stay => {}
        }
        if !self.level_form.open {
            self.level_form.applied = 0;
        }
    }

    /// Confirmation before deleting a level, over the levels dialog.
    fn delete_level_confirm(&mut self, ctx: &egui::Context) {
        let Some(id) = self.level_form.delete else {
            return;
        };
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let Some(name) = self
            .session
            .as_ref()
            .and_then(|s| s.model().levels.get(&id).map(|lv| lv.name.clone()))
        else {
            self.level_form.delete = None;
            return;
        };
        let title = t("ui.levels.delete_title");
        let spec = Spec {
            id: "delete-level",
            icon: Icon::Delete,
            title: &title,
            subtitle: &name,
            width: 400.0,
            modal: true,
        };
        let choice = dialog::show(ctx, &spec, |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(tra(l, "ui.levels.delete_text", &[("name", &name)]))
                        .color(crate::theme::of(ui).text),
                )
                .wrap(),
            );
            Footer {
                primary: t("ui.action.delete_short"),
                ready: Ok(()),
                note: None,
                cancel: Some(t("ui.cancel")),
                danger: true,
            }
        });
        match choice {
            Choice::Primary => {
                self.level_form.delete = None;
                let intent = tra(l, "ui.intent.delete_level", &[("name", &name)]);
                if self.run(
                    &intent,
                    vec![Command::DeleteLevel {
                        level: id.to_string(),
                    }],
                ) {
                    self.level_form.applied += 1;
                    self.level_form.selected = None;
                }
            }
            Choice::Cancel => self.level_form.delete = None,
            Choice::Stay => {}
        }
    }
}

/// "Pavimento N" with the first N not taken.
fn free_level_name(m: &Model, base: &str) -> String {
    (1..)
        .map(|n| format!("{base} {n}"))
        .find(|n| !m.levels.values().any(|lv| &lv.name == n))
        .expect("unbounded")
}

/// A section of the building: the levels to scale (each gap at least a few points), the ground
/// hatched, a level head on each line. A click picks a level.
fn section(
    ui: &mut Ui,
    levels: &[app_api::core_bim::Level],
    selected: Option<Id>,
    fmt: &Formatter,
    size: egui::Vec2,
) -> Option<Id> {
    let tk = crate::theme::of(ui);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 8.0, tk.bg_input);
    painter.rect_stroke(
        rect,
        8.0,
        egui::Stroke::new(1.0, tk.border),
        egui::StrokeKind::Inside,
    );
    let n = levels.len();
    if n == 0 {
        return None;
    }
    const MIN: f32 = 34.0;
    let (top, bottom) = (rect.top() + 32.0, rect.bottom() - 34.0);
    let first = levels.first().map_or(0.0, |lv| lv.elevation);
    let span = (levels.last().map_or(0.0, |lv| lv.elevation) - first).max(1e-6);
    let mut ys: Vec<f32> = levels
        .iter()
        .map(|lv| {
            let k = ((lv.elevation - first) / span) as f32;
            if n == 1 {
                bottom
            } else {
                bottom - k * (bottom - top)
            }
        })
        .collect();
    for i in 1..n {
        if ys[i - 1] - ys[i] < MIN {
            ys[i] = ys[i - 1] - MIN;
        }
    }
    let shift = (top - ys.last().copied().unwrap_or(top)).max(0.0);
    for y in &mut ys {
        *y += shift;
    }
    let (x0, x1) = (rect.left() + 16.0, rect.right() - 16.0);
    // the building body between the lowest and the highest level
    let body = egui::Rect::from_min_max(
        egui::pos2(x0 + 18.0, ys.last().copied().unwrap_or(top)),
        egui::pos2(x1 - 60.0, ys[0]),
    );
    painter.rect_filled(body, 2.0, tk.bg_panel);
    painter.rect_stroke(
        body,
        2.0,
        egui::Stroke::new(1.5, tk.text_weak),
        egui::StrokeKind::Middle,
    );
    // the ground
    let ground = ys[0];
    painter.hline(rect.x_range(), ground, egui::Stroke::new(1.5, tk.text_weak));
    let mut x = rect.left() + 4.0;
    while x < rect.right() {
        painter.line_segment(
            [
                egui::pos2(x, ground + 2.0),
                egui::pos2(x - 8.0, ground + 10.0),
            ],
            egui::Stroke::new(1.0, tk.border),
        );
        x += 9.0;
    }
    let mut picked = None;
    for (i, lv) in levels.iter().enumerate() {
        let y = ys[i];
        let on = selected == Some(lv.id);
        let hit = egui::Rect::from_min_max(
            egui::pos2(rect.left(), y - 16.0),
            egui::pos2(rect.right(), y + 6.0),
        );
        let r = ui
            .interact(
                hit,
                ui.id().with(("level-line", lv.id)),
                egui::Sense::click(),
            )
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() {
            picked = Some(lv.id);
        }
        let color = if on {
            tk.accent
        } else if r.hovered() {
            tk.text
        } else {
            tk.text_weak
        };
        let stroke = egui::Stroke::new(if on { 2.0 } else { 1.0 }, color);
        // a dashed level line across the section
        let mut x = x0;
        while x < x1 - 28.0 {
            painter.line_segment(
                [egui::pos2(x, y), egui::pos2((x + 8.0).min(x1 - 28.0), y)],
                stroke,
            );
            x += 12.0;
        }
        // the level head: a triangle on the line, the name and elevation over it
        let head = egui::pos2(x1 - 20.0, y);
        let tri = vec![
            head,
            egui::pos2(head.x - 6.0, y - 9.0),
            egui::pos2(head.x + 6.0, y - 9.0),
        ];
        painter.add(egui::Shape::convex_polygon(
            tri,
            if on { tk.accent } else { tk.bg_input },
            stroke,
        ));
        let font = egui::FontId::proportional(11.5);
        let name = painter.layout(lv.name.clone(), font, color, size.x - 80.0);
        painter.galley(egui::pos2(x0, y - 4.0 - name.size().y), name, color);
        painter.text(
            egui::pos2(x1, y - 14.0),
            egui::Align2::RIGHT_BOTTOM,
            fmt.quantity(Quantity::Length, lv.elevation),
            egui::FontId::proportional(10.5),
            tk.text_weak,
        );
    }
    picked
}

/// The levels from the top down: name, elevation and height up to the next level, edited in
/// place. Values are taken when a field is left (or a drag ends), never at every key, so a
/// half-typed number never moves the levels. Returns the level a click picked.
#[allow(clippy::too_many_arguments)]
fn table(
    ui: &mut Ui,
    levels: &[app_api::core_bim::Level],
    selected: Option<Id>,
    height: f32,
    (lu, lk): (&str, f64),
    l: Locale,
    cmds: &mut Vec<(String, Command)>,
) -> Option<Id> {
    let tk = crate::theme::of(ui);
    let w = [24.0, 220.0, 130.0, 150.0];
    let mut picked = None;
    egui::Frame::new()
        .fill(tk.bg_input)
        .stroke(egui::Stroke::new(1.0, tk.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_width(w.iter().sum::<f32>() + 3.0 * 10.0 + 4.0);
            // header
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (k, key) in ["", "ui.props.name", "ui.form.elevation", "ui.levels.height"]
                    .into_iter()
                    .enumerate()
                {
                    ui.allocate_ui_with_layout(
                        egui::vec2(w[k], 20.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_width(w[k]);
                            if !key.is_empty() {
                                ui.label(
                                    RichText::new(tr(l, key))
                                        .size(crate::theme::text::SMALL)
                                        .strong()
                                        .color(tk.text_weak),
                                );
                            }
                        },
                    );
                }
            });
            ui.separator();
            egui::ScrollArea::vertical()
                .max_height(height - 40.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for (i, lv) in levels.iter().enumerate().rev() {
                        let on = selected == Some(lv.id);
                        let row = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.set_min_height(36.0);
                            // marker
                            let (rect, _) = ui
                                .allocate_exact_size(egui::vec2(w[0], 20.0), egui::Sense::hover());
                            let c = rect.center();
                            let color = if on { tk.accent } else { tk.text_weak };
                            let tri = vec![
                                c + egui::vec2(0.0, 5.0),
                                c + egui::vec2(-6.0, -4.0),
                                c + egui::vec2(6.0, -4.0),
                            ];
                            ui.painter().add(egui::Shape::convex_polygon(
                                tri,
                                color,
                                egui::Stroke::NONE,
                            ));
                            let mut focus = false;
                            // name
                            let key = egui::Id::new(("level-name", lv.id));
                            let mut name: String = ui
                                .data(|d| d.get_temp(key))
                                .unwrap_or_else(|| lv.name.clone());
                            let r =
                                ui.add_sized([w[1], 26.0], egui::TextEdit::singleline(&mut name));
                            focus |= r.gained_focus() || r.has_focus();
                            if r.has_focus() {
                                ui.data_mut(|d| d.insert_temp(key, name.clone()));
                            }
                            if r.lost_focus() {
                                ui.data_mut(|d| d.remove::<String>(key));
                                let n = name.trim();
                                if !n.is_empty() && n != lv.name {
                                    cmds.push((
                                        tra(l, "ui.intent.level_edit", &[("name", &lv.name)]),
                                        Command::SetLevel {
                                            level: lv.id.to_string(),
                                            name: Some(n.to_string()),
                                            elevation: None,
                                            height: None,
                                        },
                                    ));
                                }
                            }
                            // elevation, kept between the neighbours
                            let below = i.checked_sub(1).map(|j| levels[j].elevation);
                            let above = levels.get(i + 1).map(|x| x.elevation);
                            let lo = below.map_or(-1e6, |b| b + GAP) * lk;
                            let hi = above.map_or(1e6, |a| a - GAP) * lk;
                            if let Some(e) = length_cell(
                                ui,
                                ("level-elev", lv.id),
                                lv.elevation * lk,
                                lo..=hi,
                                lu,
                                w[2],
                                &mut focus,
                            ) {
                                cmds.push((
                                    tra(l, "ui.intent.level_edit", &[("name", &lv.name)]),
                                    Command::SetLevel {
                                        level: lv.id.to_string(),
                                        name: None,
                                        elevation: Some(e / lk),
                                        height: None,
                                    },
                                ));
                            }
                            // height up to the next level (the levels above move along)
                            match above {
                                Some(a) => {
                                    if let Some(h) = length_cell(
                                        ui,
                                        ("level-height", lv.id),
                                        (a - lv.elevation) * lk,
                                        GAP * lk..=1e6,
                                        lu,
                                        w[3],
                                        &mut focus,
                                    ) {
                                        cmds.push((
                                            tra(l, "ui.intent.level_edit", &[("name", &lv.name)]),
                                            Command::SetLevel {
                                                level: lv.id.to_string(),
                                                name: None,
                                                elevation: None,
                                                height: Some(h / lk),
                                            },
                                        ));
                                    }
                                }
                                None => {
                                    ui.add_sized(
                                        [w[3], 26.0],
                                        egui::Label::new(RichText::new("—").color(tk.text_weak)),
                                    );
                                }
                            }
                            focus
                        });
                        let r = row.response.interact(egui::Sense::click());
                        if on {
                            ui.painter().rect_filled(
                                r.rect.expand2(egui::vec2(4.0, 1.0)),
                                6.0,
                                tk.accent.gamma_multiply(0.10),
                            );
                        }
                        if row.inner || r.clicked() {
                            picked = Some(lv.id);
                        }
                    }
                });
        });
    picked
}

/// A length field that reports its value only when it is left or a drag ends.
#[allow(clippy::too_many_arguments)]
fn length_cell(
    ui: &mut Ui,
    salt: (&str, Id),
    stored: f64,
    range: std::ops::RangeInclusive<f64>,
    unit: &str,
    width: f32,
    focus: &mut bool,
) -> Option<f64> {
    let key = egui::Id::new(salt);
    let mut v: f64 = ui.data(|d| d.get_temp(key)).unwrap_or(stored);
    let r = ui.add_sized(
        [width, 26.0],
        egui::DragValue::new(&mut v)
            .range(range)
            .speed(0.01)
            .max_decimals(3)
            .update_while_editing(false)
            .suffix(format!(" {unit}")),
    );
    *focus |= r.gained_focus() || r.has_focus() || r.dragged();
    if r.changed() || r.dragged() || r.has_focus() {
        ui.data_mut(|d| d.insert_temp(key, v));
    }
    if r.drag_stopped() || r.lost_focus() {
        ui.data_mut(|d| d.remove::<f64>(key));
        if (v - stored).abs() > 1e-9 {
            return Some(v);
        }
    }
    None
}
