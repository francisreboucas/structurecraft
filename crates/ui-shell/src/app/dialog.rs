//! Dialog design system: every dialog has the same anatomy, so people learn it once.
//!
//! ```text
//! ┌──────────────────────────────────────────────┐
//! │ [icon]  Title                             ×  │  header: what this is, in one line
//! │         one-line subtitle                    │
//! ├──────────────────────────────────────────────┤
//! │ SECTION                                      │  body: sections of label · field rows,
//! │ Label        [ field              ] unit     │  labels in a fixed column, hints under
//! │              hint under the field            │  the field they explain
//! ├──────────────────────────────────────────────┤
//! │ note or the reason it cannot run   [Cancel] [Primary] │  footer: primary on the right,
//! └──────────────────────────────────────────────┘  disabled with its reason when invalid
//! ```
//!
//! Enter runs the primary action when it is ready; Esc cancels. Short tasks that block the
//! model (new project, new level, grid lines) are modal over a dimmed backdrop; placement tools
//! (members, loads) are non-modal so the model stays usable while they are open.

use super::*;

/// Width of the label column of a form row.
pub(crate) const LABEL_W: f32 = 124.0;

/// What the user did with a dialog this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Stay,
    Cancel,
    Primary,
}

/// The footer a dialog body asks for.
pub(crate) struct Footer {
    /// Label of the primary button ("Place beam", "Create grid").
    pub primary: String,
    /// `Err(reason)`: the primary button is disabled and the reason shown beside it.
    pub ready: Result<(), String>,
    /// A quiet note on the left when there is nothing wrong (a tip, what happens next).
    pub note: Option<String>,
    /// Label of the secondary button (`None`: no secondary button, only the primary).
    pub cancel: Option<String>,
    /// The primary action destroys something: drawn in the error color.
    pub danger: bool,
}

/// The fixed part of a dialog.
pub(crate) struct Spec<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub title: &'a str,
    pub subtitle: &'a str,
    pub width: f32,
    pub modal: bool,
}

/// Draws a dialog; `body` fills the content and returns the footer it needs.
pub(crate) fn show(
    ctx: &egui::Context,
    spec: &Spec,
    body: impl FnOnce(&mut Ui) -> Footer,
) -> Choice {
    let t = crate::theme::of_ctx(ctx);
    let frame = egui::Frame::new()
        .fill(t.bg_panel)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(10)
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: crate::theme::overlay::SHADOW,
        });
    // A single-line field gives up the focus in the frame Enter is pressed in, so the focus is
    // read before the body: an Enter that confirms a field must not also press the primary.
    let focus_before = ctx.memory(|m| m.focused().is_some());
    // A body that outgrew the dialog's width last frame takes the header and the footer with
    // it; the body is laid out at the nominal width every frame, so the dialog narrows again.
    let width_key = egui::Id::new((spec.id, "body-width"));
    let last: f32 = ctx.data(|d| d.get_temp(width_key)).unwrap_or(0.0);
    let content_w = spec.width.max(last);
    let mut choice = Choice::Stay;
    let mut footer_ready = Ok(());
    let content = |ui: &mut Ui| {
        ui.set_width(content_w);
        ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
        if header(ui, spec, content_w) {
            choice = Choice::Cancel;
        }
        let shown = egui::Frame::new()
            .inner_margin(egui::Margin::symmetric(18, 14))
            .show(ui, |ui| {
                ui.set_width(spec.width - 36.0);
                body(ui)
            });
        let measured = shown.response.rect.width();
        let footer = shown.inner;
        ui.ctx().data_mut(|d| d.insert_temp(width_key, measured));
        if (content_w - spec.width.max(measured)).abs() > 0.5 {
            // lay the header and the footer out again at once, so a dialog never shows them
            // narrower than its body
            ui.ctx().request_discard("dialog width");
        }
        if let Some(c) = footer_bar(ui, content_w, &footer) {
            choice = c;
        }
        footer_ready = footer.ready.clone();
    };
    let top = if spec.modal {
        let r = egui::Modal::new(egui::Id::new(spec.id))
            .frame(frame)
            .backdrop_color(crate::theme::overlay::BACKDROP)
            .show(ctx, content);
        if r.backdrop_response.clicked() && choice == Choice::Stay {
            choice = Choice::Cancel;
        }
        r.is_top_modal
    } else {
        egui::Window::new(spec.title)
            .id(egui::Id::new(spec.id))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame)
            .default_pos(ctx.content_rect().left_top() + egui::vec2(320.0, 190.0))
            .show(ctx, content);
        // a modal dialog over it takes the keyboard
        ctx.memory(|m| m.top_modal_layer()).is_none()
    };
    // keyboard: Enter runs the primary action, Esc cancels — on the topmost dialog only, and
    // not while a popup (a combo list) is open
    if top && choice == Choice::Stay && !egui::Popup::is_any_open(ctx) {
        let no_text_focus = !focus_before && ctx.memory(|m| m.focused().is_none());
        let (enter, esc) = ctx.input(|i| {
            (
                i.key_pressed(Key::Enter) && !i.modifiers.shift,
                i.key_pressed(Key::Escape),
            )
        });
        if esc {
            choice = Choice::Cancel;
        } else if enter && no_text_focus && footer_ready.is_ok() {
            choice = Choice::Primary;
        }
    }
    choice
}

/// Icon tile, title and subtitle, close button. Returns true when × was clicked.
fn header(ui: &mut Ui, spec: &Spec, width: f32) -> bool {
    let t = crate::theme::of(ui);
    let mut close = false;
    egui::Frame::new()
        .inner_margin(egui::Margin {
            left: 18,
            right: 12,
            top: 14,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(width - 30.0);
            ui.horizontal(|ui| {
                let (tile, _) =
                    ui.allocate_exact_size(egui::vec2(36.0, 36.0), egui::Sense::hover());
                ui.painter()
                    .rect_filled(tile, 8.0, t.accent.gamma_multiply(0.16));
                let tones = icons::Tones::of(ui.visuals(), true, true);
                icons::paint(
                    ui.painter(),
                    tile.center(),
                    spec.icon,
                    icons::IconSize::Medium,
                    tones,
                    None,
                );
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(
                        RichText::new(spec.title)
                            .size(crate::theme::text::HEADING + 1.0)
                            .strong()
                            .color(t.text),
                    );
                    ui.label(RichText::new(spec.subtitle).color(t.text_weak));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if close_button(ui).clicked() {
                        close = true;
                    }
                });
            });
        });
    let r = ui.min_rect();
    ui.painter().hline(
        r.x_range(),
        ui.cursor().top(),
        egui::Stroke::new(1.0, t.border),
    );
    close
}

/// The × in a dialog header.
fn close_button(ui: &mut Ui) -> egui::Response {
    let t = crate::theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if r.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.bg_faint);
    }
    let c = rect.center();
    let s = egui::Stroke::new(1.4, if r.hovered() { t.text } else { t.text_weak });
    let d = 4.5;
    ui.painter()
        .line_segment([c + egui::vec2(-d, -d), c + egui::vec2(d, d)], s);
    ui.painter()
        .line_segment([c + egui::vec2(-d, d), c + egui::vec2(d, -d)], s);
    r.on_hover_text("Esc")
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Footer strip: note or reason on the left, secondary and primary buttons on the right.
fn footer_bar(ui: &mut Ui, width: f32, f: &Footer) -> Option<Choice> {
    let t = crate::theme::of(ui);
    let mut choice = None;
    let r = ui.min_rect();
    ui.painter().hline(
        r.x_range(),
        ui.cursor().top(),
        egui::Stroke::new(1.0, t.border),
    );
    egui::Frame::new()
        .fill(t.bg_faint)
        .corner_radius(egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 10,
            se: 10,
        })
        .inner_margin(egui::Margin::symmetric(18, 12))
        .show(ui, |ui| {
            ui.set_width(width - 36.0);
            ui.horizontal(|ui| {
                let left_w = width - 36.0 - 230.0;
                let text = match &f.ready {
                    Err(why) => Some(RichText::new(why).color(t.warn)),
                    Ok(()) => f
                        .note
                        .as_ref()
                        .map(|n| RichText::new(n).small().color(t.text_weak)),
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, 32.0),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        if let Some(text) = text {
                            ui.add(egui::Label::new(text).wrap());
                        }
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button_ex(ui, &f.primary, f.ready.is_ok(), f.danger)
                        .on_disabled_hover_text(f.ready.clone().err().unwrap_or_default())
                        .clicked()
                    {
                        choice = Some(Choice::Primary);
                    }
                    if let Some(c) = &f.cancel
                        && ui
                            .add(egui::Button::new(c).min_size(egui::vec2(84.0, 30.0)))
                            .clicked()
                    {
                        choice = Some(Choice::Cancel);
                    }
                });
            });
        });
    choice
}

/// The filled accent button of a dialog footer.
pub(crate) fn primary_button(ui: &mut Ui, label: &str, enabled: bool) -> egui::Response {
    primary_button_ex(ui, label, enabled, false)
}

/// The primary button, in the error color when it destroys something.
pub(crate) fn primary_button_ex(
    ui: &mut Ui,
    label: &str,
    enabled: bool,
    danger: bool,
) -> egui::Response {
    let t = crate::theme::of(ui);
    let text = RichText::new(label).strong().color(egui::Color32::WHITE);
    let b = egui::Button::new(text)
        .fill(if danger { t.error } else { t.accent })
        .stroke(egui::Stroke::NONE)
        .min_size(egui::vec2(112.0, 30.0));
    ui.add_enabled(enabled, b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A section title inside a dialog body.
pub(crate) fn section(ui: &mut Ui, title: &str) {
    let t = crate::theme::of(ui);
    ui.add_space(6.0);
    ui.label(
        RichText::new(title.to_uppercase())
            .size(crate::theme::text::SMALL)
            .strong()
            .color(t.text_weak),
    );
    ui.add_space(2.0);
}

/// A form row: the label in a fixed column, the field beside it, an optional hint under the
/// field (aligned with it).
pub(crate) fn field<R>(
    ui: &mut Ui,
    label: &str,
    hint: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let t = crate::theme::of(ui);
    let r = ui
        .horizontal(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(LABEL_W, crate::theme::space::FIELD),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(LABEL_W);
                    ui.label(RichText::new(label).color(t.text_weak));
                },
            );
            add(ui)
        })
        .inner;
    if let Some(h) = hint {
        ui.horizontal(|ui| {
            ui.add_space(LABEL_W + ui.spacing().item_spacing.x);
            ui.add(egui::Label::new(RichText::new(h).small().color(t.text_weak)).wrap());
        });
    }
    r
}

/// A segmented control: mutually exclusive options as joined buttons, the chosen one filled.
/// Returns true when the value changed.
pub(crate) fn segmented<T: PartialEq + Copy>(
    ui: &mut Ui,
    value: &mut T,
    options: &[(T, Option<Icon>, String)],
) -> bool {
    let t = crate::theme::of(ui);
    let font = egui::TextStyle::Body.resolve(ui.style());
    let mut changed = false;
    let h = 28.0;
    let widths: Vec<f32> = options
        .iter()
        .map(|(_, icon, label)| {
            let w = ui
                .painter()
                .layout_no_wrap(label.clone(), font.clone(), t.text)
                .size()
                .x;
            w + 22.0 + if icon.is_some() { 22.0 } else { 0.0 }
        })
        .collect();
    let total: f32 = widths.iter().sum();
    let (outer, _) = ui.allocate_exact_size(egui::vec2(total, h), egui::Sense::hover());
    ui.painter().rect_filled(outer, 7.0, t.bg_input);
    ui.painter().rect_stroke(
        outer,
        7.0,
        egui::Stroke::new(1.0, t.border),
        egui::StrokeKind::Inside,
    );
    let mut x = outer.left();
    for ((v, icon, label), w) in options.iter().zip(widths) {
        let rect = egui::Rect::from_min_size(egui::pos2(x, outer.top()), egui::vec2(w, h));
        x += w;
        let id = ui.id().with(("segment", label));
        let r = ui
            .interact(rect, id, egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        let on = *value == *v;
        if on {
            ui.painter().rect_filled(rect.shrink(2.0), 5.0, t.accent);
        } else if r.hovered() {
            ui.painter().rect_filled(rect.shrink(2.0), 5.0, t.bg_faint);
        }
        let ink = if on { egui::Color32::WHITE } else { t.text };
        let mut tx = rect.left() + 11.0;
        if let Some(icon) = icon {
            let mut tones = icons::Tones::of(ui.visuals(), true, false);
            if on {
                tones.ink = egui::Color32::WHITE;
                tones.tint = egui::Color32::WHITE;
            }
            icons::paint(
                ui.painter(),
                egui::pos2(tx + 8.0, rect.center().y),
                *icon,
                icons::IconSize::Small,
                tones,
                None,
            );
            tx += 22.0;
        }
        ui.painter().text(
            egui::pos2(tx, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            font.clone(),
            ink,
        );
        if r.clicked() && !on {
            *value = *v;
            changed = true;
        }
    }
    changed
}

/// A number with its unit, in user units (`k` converts from SI). Returns true when changed.
pub(crate) fn number(
    ui: &mut Ui,
    si: &mut f64,
    unit: &str,
    k: f64,
    speed: f64,
    width: f32,
) -> bool {
    let mut v = *si * k;
    let r = ui.add_sized(
        [width, crate::theme::space::FIELD],
        egui::DragValue::new(&mut v)
            .speed(speed)
            .max_decimals(3)
            .suffix(format!(" {unit}")),
    );
    if r.changed() {
        *si = v / k;
        return true;
    }
    false
}

/// X, Y (and Z) of a point, each with its axis color.
pub(crate) fn coords(ui: &mut Ui, p: &mut [f64; 3], n: usize, unit: &str, k: f64) {
    use crate::theme::scene::{AXIS_X, AXIS_Y, AXIS_Z};
    for (i, (axis, col)) in [("X", AXIS_X), ("Y", AXIS_Y), ("Z", AXIS_Z)]
        .into_iter()
        .enumerate()
        .take(n)
    {
        ui.label(RichText::new(axis).strong().color(col));
        number(ui, &mut p[i], unit, k, 0.05, 82.0);
    }
}

/// A steel section from what the user picked or typed: a catalog designation, else a parametric
/// designation ("PS 500x250x8x16", RFC 0003), else the text as a catalog designation (which the
/// session then refuses as an unknown profile).
pub(crate) fn steel_section(text: &str) -> SectionRef {
    let text = text.trim();
    if app_api::steel_domain::catalog::lookup(text).is_none()
        && let Some(p) = app_api::core_bim::ParametricSection::parse(text)
    {
        return SectionRef::Parametric(p);
    }
    SectionRef::Catalog {
        designation: text.to_string(),
    }
}

/// A steel section picker: the catalog profiles with a search field that also takes a
/// parametric designation ("PS 500x250x8x16", "RHS 200x100x8", "CHS 168.3x6.4", "FB 100x12.5",
/// "RB 25"; mm). A typed designation that parses is offered as the first item, or the reason it
/// is not a valid section is shown.
pub(crate) fn section_combo(
    ui: &mut Ui,
    id: &str,
    width: f32,
    value: &mut String,
    items: &[String],
    hint: &str,
    f: &app_api::i18n::Formatter,
) -> bool {
    let card = |ui: &mut Ui, d: &str| {
        super::section_preview::section_card(ui, &steel_section(d), f, 380.0)
    };
    let mut changed = false;
    let query_id = egui::Id::new((id, "query"));
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(300.0)
        .truncate()
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            let mut q: String = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
            let r = ui.add(
                egui::TextEdit::singleline(&mut q)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if !r.has_focus() && q.is_empty() {
                r.request_focus();
            }
            ui.separator();
            if app_api::steel_domain::catalog::lookup(&q).is_none()
                && let Some(p) = app_api::core_bim::ParametricSection::parse(&q)
            {
                match p.validate() {
                    Ok(()) => {
                        let d = p.to_string();
                        let pick = ui
                            .selectable_label(*value == d, RichText::new(&d).strong())
                            .on_hover_ui(|ui| card(ui, &d));
                        if pick.clicked()
                            || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        {
                            *value = d;
                            changed = true;
                            q.clear();
                            ui.close();
                        }
                    }
                    Err(e) => {
                        ui.label(RichText::new(e).color(crate::theme::of(ui).error));
                    }
                }
                ui.separator();
            }
            let ql = q.to_lowercase();
            let mut shown = 0;
            for it in items.iter().filter(|i| i.to_lowercase().contains(&ql)) {
                shown += 1;
                if ui
                    .selectable_label(value == it, it)
                    .on_hover_ui(|ui| card(ui, it))
                    .clicked()
                {
                    *value = it.clone();
                    changed = true;
                    ui.close();
                }
            }
            if shown == 0 {
                ui.weak("—");
            }
            ui.data_mut(|d| d.insert_temp(query_id, q));
        });
    changed
}

/// A combo box with a search field at the top of its list (long catalogs: profiles, elements).
pub(crate) fn search_combo(
    ui: &mut Ui,
    id: &str,
    width: f32,
    value: &mut String,
    items: &[String],
    hint: &str,
) -> bool {
    let mut changed = false;
    let query_id = egui::Id::new((id, "query"));
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .height(300.0)
        .selected_text(value.as_str())
        .show_ui(ui, |ui| {
            let mut q: String = ui.data(|d| d.get_temp(query_id)).unwrap_or_default();
            let r = ui.add(
                egui::TextEdit::singleline(&mut q)
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            );
            if !r.has_focus() && q.is_empty() {
                r.request_focus();
            }
            ui.separator();
            let ql = q.to_lowercase();
            let mut shown = 0;
            for it in items.iter().filter(|i| i.to_lowercase().contains(&ql)) {
                shown += 1;
                if ui.selectable_label(value == it, it).clicked() {
                    *value = it.clone();
                    changed = true;
                    ui.close();
                }
            }
            if shown == 0 {
                ui.weak("—");
            }
            ui.data_mut(|d| d.insert_temp(query_id, q));
        });
    changed
}
