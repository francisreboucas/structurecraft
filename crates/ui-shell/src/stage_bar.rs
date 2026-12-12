//! Stage bar (RFC 0015 §2): the steps of the design process as one strip under the title row,
//! each with its status derived from the model. The steps are the same for every domain; each
//! domain in use adds its own lines to a step's status (steel joints, concrete reinforcement…),
//! shown in the step's tooltip under the domain's name.
//!
//! Choosing a step only changes view state (the ribbon's task tab, the panels, what the viewport
//! draws): it never changes the model and never locks anything. **Free** is the window with
//! every tab at once, as before the stages.

use app_api::components::Discipline;
use app_api::i18n::Locale;
use app_api::stages::{StageId, StageState, StageStatus, StatusLine};
use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::commands::Action;

/// Height of the strip.
pub const HEIGHT: f32 = 46.0;

pub struct State<'a> {
    pub locale: Locale,
    /// The current stage; `None` is Free mode.
    pub stage: Option<StageId>,
    /// The status of each stage, in order (empty without a project).
    pub status: &'a [StageStatus],
}

fn tr(l: Locale, key: &str) -> String {
    app_api::i18n::tr(l, key, &[])
}

/// Colour of a state's marker.
fn state_color(t: &crate::theme::Tokens, s: StageState) -> Color32 {
    match s {
        StageState::Empty => t.text_faint,
        StageState::InProgress => t.accent,
        StageState::Done => t.ok,
        StageState::Stale => t.warn,
        StageState::Attention => t.error,
    }
}

/// The line under a step's name: the first warning, else what the domains say, else the first
/// common fact.
fn summary(l: Locale, s: &StageStatus) -> String {
    if let Some(w) = s.lines.iter().find(|x| x.warn) {
        return w.text(l);
    }
    let domain: Vec<String> = s
        .lines
        .iter()
        .filter_map(|x| {
            x.discipline
                .map(|d| format!("{} {}", tr(l, d.short_label()), x.text(l)))
        })
        .collect();
    if !domain.is_empty() && s.stage != StageId::Analytical {
        return domain.join(" · ");
    }
    s.lines.first().map(|x| x.text(l)).unwrap_or_default()
}

/// The tooltip of a step: question, state, common facts, then each domain's lines.
fn tooltip(ui: &mut Ui, l: Locale, s: &StageStatus, index: usize) {
    let t = crate::theme::of(ui);
    ui.set_max_width(360.0);
    ui.label(
        egui::RichText::new(format!("{}. {}", index + 1, tr(l, s.stage.label())))
            .strong()
            .size(13.0),
    );
    ui.label(egui::RichText::new(tr(l, s.stage.question())).color(t.text_weak));
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(tr(l, &format!("stage.state.{}", s.state.id())))
            .color(state_color(t, s.state)),
    );
    let line = |ui: &mut Ui, x: &StatusLine| {
        let col = if x.warn { t.error } else { t.text };
        ui.label(egui::RichText::new(format!("• {}", x.text(l))).color(col));
    };
    for x in s.lines.iter().filter(|x| x.discipline.is_none()) {
        line(ui, x);
    }
    for d in Discipline::ALL {
        let mine: Vec<_> = s.lines.iter().filter(|x| x.discipline == Some(d)).collect();
        if mine.is_empty() {
            continue;
        }
        ui.add_space(2.0);
        ui.label(egui::RichText::new(tr(l, d.short_label())).strong());
        for x in mine {
            line(ui, x);
        }
    }
    ui.add_space(4.0);
    ui.label(
        egui::RichText::new(format!("Alt+{} · Ctrl+[ / Ctrl+]", index + 1))
            .small()
            .color(t.text_weak),
    );
}

/// Paints the marker of a step: its number, a check when done, "!" when it needs attention,
/// "…" when it is out of date.
fn marker(ui: &Ui, c: egui::Pos2, index: usize, state: StageState, current: bool) {
    let t = crate::theme::of(ui);
    let p = ui.painter();
    let col = state_color(t, state);
    let r = 9.5;
    match state {
        StageState::Done => {
            p.circle_filled(c, r, col);
            let pts = vec![
                pos2(c.x - 4.0, c.y + 0.2),
                pos2(c.x - 1.2, c.y + 3.0),
                pos2(c.x + 4.2, c.y - 3.2),
            ];
            p.add(egui::Shape::line(pts, Stroke::new(1.8, Color32::WHITE)));
        }
        StageState::Attention | StageState::Stale => {
            p.circle_filled(c, r, col);
            let glyph = if state == StageState::Attention {
                "!"
            } else {
                "…"
            };
            p.text(
                c,
                Align2::CENTER_CENTER,
                glyph,
                FontId::proportional(12.0),
                Color32::WHITE,
            );
        }
        StageState::InProgress | StageState::Empty => {
            let fill = if current { t.accent } else { t.bg_panel };
            p.circle_filled(c, r, fill);
            p.circle_stroke(c, r, Stroke::new(1.4, col));
            p.text(
                c,
                Align2::CENTER_CENTER,
                (index + 1).to_string(),
                FontId::proportional(11.0),
                if current { Color32::WHITE } else { t.text_weak },
            );
        }
    }
}

/// Text that fits a width, with an ellipsis when cut.
fn fit(
    ui: &Ui,
    text: &str,
    font: FontId,
    width: f32,
    col: Color32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_string(), font, col);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// Draws the strip and returns the action chosen, if any.
pub fn show(ui: &mut Ui, st: &State) -> Option<Action> {
    let l = st.locale;
    let t = crate::theme::of(ui);
    let mut out = None;
    let full = ui.available_width();
    let (strip, _) = ui.allocate_exact_size(vec2(full, HEIGHT), Sense::hover());
    ui.painter().rect_filled(strip, 0.0, t.bg_panel);
    ui.painter().hline(
        strip.x_range(),
        strip.bottom() - 0.5,
        Stroke::new(1.0, t.border),
    );

    // ---- right: Next stage, and the Flow / Free switch
    let right_w = 300.0;
    let right = Rect::from_min_max(pos2(strip.right() - right_w, strip.top()), strip.max);
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(right.shrink2(vec2(8.0, 9.0)))
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    {
        let ui = &mut child;
        ui.spacing_mut().item_spacing.x = 6.0;
        // the switch: two segments
        let free = st.stage.is_none();
        let seg = |ui: &mut Ui, label: &str, on: bool| {
            let b = egui::Button::new(egui::RichText::new(label).size(12.0).color(if on {
                Color32::WHITE
            } else {
                t.text
            }))
            .fill(if on { t.accent } else { t.bg_input })
            .corner_radius(4.0)
            .min_size(vec2(54.0, 24.0));
            ui.add(b)
        };
        let r = seg(ui, &tr(l, "ui.stage.free"), free).on_hover_text(tr(l, "ui.stage.free_tip"));
        if r.clicked() && !free {
            out = Some(Action::Stage(None));
        }
        let r = seg(ui, &tr(l, "ui.stage.flow"), !free).on_hover_text(tr(l, "ui.stage.flow_tip"));
        if r.clicked() && free {
            out = Some(Action::Stage(Some(StageId::Structure)));
        }
        if let Some(next) = st.stage.and_then(StageId::next) {
            ui.add_space(6.0);
            let label = format!("{} ›", tr(l, next.label()));
            let b = egui::Button::new(egui::RichText::new(label).size(12.0).color(t.accent_text))
                .fill(t.accent_soft)
                .stroke(Stroke::new(1.0, t.accent))
                .corner_radius(4.0)
                .min_size(vec2(0.0, 24.0));
            let r = ui
                .add(b)
                .on_hover_text(format!("{} (Ctrl+])", tr(l, "ui.stage.next")));
            if r.clicked() {
                out = Some(Action::NextStage);
            }
        }
    }

    // ---- left: the steps
    let steps = Rect::from_min_max(
        pos2(strip.left() + 8.0, strip.top()),
        pos2(right.left() - 4.0, strip.bottom()),
    );
    let n = StageId::ALL.len() as f32;
    let w = steps.width() / n;
    for (i, stage) in StageId::ALL.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(steps.left() + w * i as f32, steps.top() + 3.0),
            vec2(w - 2.0, HEIGHT - 7.0),
        );
        let id = ui.id().with(("stage-step", i));
        let r = ui.interact(rect, id, Sense::click());
        let current = st.stage == Some(stage);
        let status = st.status.get(i);
        let state = status.map_or(StageState::Empty, |s| s.state);
        let p = ui.painter();
        if current {
            p.rect_filled(rect, 5.0, t.accent_soft);
            p.hline(
                rect.x_range().shrink(6.0),
                rect.bottom() - 1.0,
                Stroke::new(2.0, t.accent),
            );
        } else if r.hovered() {
            p.rect_filled(rect, 5.0, t.hover);
        }
        // the chevron between steps
        if i > 0 {
            let x = rect.left() - 1.0;
            let cy = rect.center().y;
            p.line_segment(
                [pos2(x - 3.0, cy - 6.0), pos2(x + 1.0, cy)],
                Stroke::new(1.2, t.border_strong),
            );
            p.line_segment(
                [pos2(x + 1.0, cy), pos2(x - 3.0, cy + 6.0)],
                Stroke::new(1.2, t.border_strong),
            );
        }
        let c = pos2(rect.left() + 18.0, rect.center().y);
        marker(ui, c, i, state, current);
        let text_x = rect.left() + 34.0;
        let text_w = (rect.right() - text_x - 6.0).max(10.0);
        let name = fit(
            ui,
            &tr(l, stage.label()),
            FontId::proportional(12.5),
            text_w,
            if current { t.accent_text } else { t.text },
        );
        let sub = status.map(|s| summary(l, s)).unwrap_or_default();
        let has_warn = status.is_some_and(|s| s.lines.iter().any(|x| x.warn));
        let sub = fit(
            ui,
            &sub,
            FontId::proportional(10.5),
            text_w,
            if has_warn {
                state_color(t, state)
            } else {
                t.text_weak
            },
        );
        let p = ui.painter();
        p.galley(pos2(text_x, rect.center().y - 15.0), name, t.text);
        p.galley(pos2(text_x, rect.center().y + 1.0), sub, t.text_weak);
        let r = r.on_hover_cursor(egui::CursorIcon::PointingHand);
        let r = if let Some(s) = status {
            r.on_hover_ui(|ui| tooltip(ui, l, s, i))
        } else {
            r
        };
        if r.clicked() && !current {
            out = Some(Action::Stage(Some(stage)));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(d: Option<Discipline>, key: &'static str, warn: bool) -> StatusLine {
        StatusLine {
            discipline: d,
            key,
            args: vec![("count", "3".into())],
            warn,
        }
    }

    #[test]
    fn summary_prefers_warnings_then_domains() {
        let l = Locale::EnUs;
        let mut s = StageStatus {
            stage: StageId::Structure,
            state: StageState::Done,
            lines: vec![
                line(None, "stage.line.combinations", false),
                line(Some(Discipline::Steel), "stage.line.elements", false),
                line(Some(Discipline::Concrete), "stage.line.elements", false),
            ],
        };
        assert_eq!(summary(l, &s), "Steel 3 elements · Concrete 3 elements");
        s.lines.push(line(None, "stage.line.errors", true));
        assert_eq!(summary(l, &s), "3 problems on elements");
    }
}
