//! Dialog design system: every dialog has the same anatomy, so people learn it once. It follows
//! ConstructCraft's dialogs, so the two apps feel like one family.
//!
//! ```text
//! ┌──────────────────────────────────────────────┐
//! │ Title   subtitle                          ×  │  header: the title in semibold, what it
//! ├──────────────────────────────────────────────┤  belongs to muted beside it
//! │ SECTION                                      │  body: sections of fields, each field's
//! │ Label                                        │  name above it, the input as wide as the
//! │ [ field                              ] unit  │  form and what it is for under it
//! │ hint under the field                         │
//! ├──────────────────────────────────────────────┤
//! │ note or the reason it cannot run  [OK] [Cancel] │  footer: the main action first and
//! └──────────────────────────────────────────────┘  Cancel last, on the right
//! ```
//!
//! Enter runs the primary action when it is ready; Esc and × cancel. Short tasks that block the
//! model (new project, new level, grid lines) are modal over a dimmed backdrop; placement tools
//! (members, loads) are non-modal so the model stays usable while they are open.

use super::*;
use crate::theme::semibold;

/// Width of the label column of a two-column grid inside a dialog (shortcuts, read-only facts).
pub(crate) const LABEL_W: f32 = 124.0;
/// Side padding of the header, the body and the footer.
const PAD: i8 = 24;
/// Corner radius of a dialog.
const RADIUS: u8 = 10;
/// Minimum size of a footer button.
const BUTTON: egui::Vec2 = egui::vec2(88.0, 30.0);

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
    pub title: &'a str,
    /// What the dialog belongs to or does, muted beside the title (empty: none).
    pub subtitle: &'a str,
    /// Width of the dialog.
    pub width: f32,
    pub modal: bool,
}

/// The frame of a dialog: the form's white ground, a soft shadow.
pub(crate) fn frame(ctx: &egui::Context) -> egui::Frame {
    let t = crate::theme::of_ctx(ctx);
    egui::Frame::new()
        .fill(t.bg_input)
        .stroke(egui::Stroke::new(1.0, t.border))
        .corner_radius(RADIUS)
        .shadow(egui::epaint::Shadow {
            offset: [0, 8],
            blur: 28,
            spread: 0,
            color: crate::theme::overlay::SHADOW,
        })
}

/// Draws a dialog; `body` fills the content and returns the footer it needs.
pub(crate) fn show(
    ctx: &egui::Context,
    spec: &Spec,
    body: impl FnOnce(&mut Ui) -> Footer,
) -> Choice {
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
        if header(ui, spec) {
            choice = Choice::Cancel;
        }
        let shown = egui::Frame::new()
            .inner_margin(egui::Margin {
                left: PAD,
                right: PAD,
                top: 16,
                bottom: 20,
            })
            .show(ui, |ui| {
                ui.set_width(spec.width - 2.0 * PAD as f32);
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
        let id = egui::Id::new(spec.id);
        let r = egui::Modal::new(id)
            .area(movable_area(ctx, id))
            .frame(frame(ctx))
            .backdrop_color(crate::theme::overlay::BACKDROP)
            .show(ctx, content);
        r.is_top_modal
    } else {
        egui::Window::new(spec.title)
            .id(egui::Id::new(spec.id))
            .title_bar(false)
            .resizable(false)
            .collapsible(false)
            .frame(frame(ctx))
            // moved by its header like the modal dialogs, from where it opens
            .movable(false)
            .current_pos(
                ctx.content_rect().left_top()
                    + egui::vec2(320.0, 190.0)
                    + drag_offset(ctx, egui::Id::new(spec.id)),
            )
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

/// Where dialog `id` was dragged to, from where it opens; it opens there again (zero) when it
/// was not shown the frame before.
pub(crate) fn drag_offset(ctx: &egui::Context, id: egui::Id) -> egui::Vec2 {
    let now = ctx.cumulative_frame_nr();
    match ctx.data(|d| d.get_temp::<(egui::Vec2, u64)>(id.with("drag"))) {
        Some((v, seen)) if seen + 1 >= now => v,
        _ => egui::Vec2::ZERO,
    }
}

/// The area of modal dialog `id`: centred, then wherever it was dragged.
pub(crate) fn movable_area(ctx: &egui::Context, id: egui::Id) -> egui::Area {
    egui::Modal::default_area(id).anchor(egui::Align2::CENTER_CENTER, drag_offset(ctx, id))
}

/// Lets dialog `id` be dragged by `rect`, as a window by its title bar. Call it every frame
/// the dialog shows, before the widgets on `rect` (they keep their clicks).
pub(crate) fn drag_handle(ui: &mut Ui, id: egui::Id, rect: egui::Rect) {
    let r = ui.interact(rect, id.with("drag-handle"), egui::Sense::drag());
    if r.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    let ctx = ui.ctx().clone();
    let mut offset = drag_offset(&ctx, id);
    if r.dragged() {
        // the title stays on the screen
        let half = ctx.content_rect().size() / 2.0;
        let room = egui::vec2(60.0, 40.0);
        offset = (offset + r.drag_delta()).clamp(-half + room, half - room);
    }
    let now = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| d.insert_temp(id.with("drag"), (offset, now)));
}

/// Title, muted subtitle, close button, and a line under them; the dialog is dragged by it.
/// Returns true when × was clicked.
fn header(ui: &mut Ui, spec: &Spec) -> bool {
    let t = crate::theme::of(ui);
    let mut close = false;
    // the handle is last frame's header (its height is known once laid out)
    let id = egui::Id::new(spec.id);
    let rect_key = id.with("header-rect");
    let last = ui.data(|d| d.get_temp::<egui::Rect>(rect_key));
    let guess = egui::Rect::from_min_size(ui.cursor().min, egui::vec2(ui.available_width(), 48.0));
    drag_handle(ui, id, last.unwrap_or(guess));
    let shown = egui::Frame::new()
        .inner_margin(egui::Margin {
            left: PAD,
            right: 14,
            top: 16,
            bottom: 12,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let title = RichText::new(spec.title)
                    .family(semibold())
                    .size(crate::theme::text::HEADING)
                    .color(t.text);
                ui.add(egui::Label::new(title).selectable(false));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if close_button(ui).clicked() {
                        close = true;
                    }
                    if !spec.subtitle.is_empty() {
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let sub = RichText::new(spec.subtitle).size(12.5).color(t.text_weak);
                            ui.add(egui::Label::new(sub).selectable(false).truncate());
                        });
                    }
                });
            });
        });
    let r = shown.response.rect;
    ui.data_mut(|d| d.insert_temp(rect_key, r));
    ui.painter()
        .hline(r.x_range(), r.bottom(), egui::Stroke::new(1.0, t.border));
    close
}

/// The × in a dialog header.
pub(crate) fn close_button(ui: &mut Ui) -> egui::Response {
    let t = crate::theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(egui::vec2(26.0, 26.0), egui::Sense::click());
    if r.hovered() {
        ui.painter()
            .rect_filled(rect, crate::theme::space::RADIUS as f32, t.hover);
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

/// Footer strip: note or reason on the left; the primary then the secondary button on the right.
fn footer_bar(ui: &mut Ui, width: f32, f: &Footer) -> Option<Choice> {
    let t = crate::theme::of(ui);
    let mut choice = None;
    let shown = egui::Frame::new()
        .fill(t.bg_faint)
        .corner_radius(egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: RADIUS,
            se: RADIUS,
        })
        .inner_margin(egui::Margin::symmetric(PAD, 14))
        .show(ui, |ui| {
            ui.set_width(width - 2.0 * PAD as f32);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                // the buttons take what their labels need; the note wraps in the rest, with a
                // gap before the buttons so it never runs under them
                let font = egui::TextStyle::Button.resolve(ui.style());
                let pad = 2.0 * ui.spacing().button_padding.x;
                let button_w = |label: &str| {
                    let w = ui
                        .painter()
                        .layout_no_wrap(label.to_string(), font.clone(), t.text)
                        .size()
                        .x;
                    (w + pad).max(BUTTON.x)
                };
                let buttons =
                    button_w(&f.primary) + f.cancel.as_deref().map_or(0.0, |c| button_w(c) + 8.0);
                let left_w = (width - 2.0 * PAD as f32 - buttons - 16.0).max(80.0);
                let text = match &f.ready {
                    Err(why) => Some(RichText::new(why).color(t.warn)),
                    Ok(()) => f
                        .note
                        .as_ref()
                        .map(|n| RichText::new(n).size(12.0).color(t.text_weak)),
                };
                ui.allocate_ui_with_layout(
                    egui::vec2(left_w, BUTTON.y),
                    egui::Layout::left_to_right(egui::Align::Center).with_main_wrap(true),
                    |ui| {
                        if let Some(text) = text {
                            ui.add(egui::Label::new(text).wrap());
                        }
                    },
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // right to left: Cancel is the last button, the main action before it
                    if let Some(c) = &f.cancel
                        && secondary_button(ui, c).clicked()
                    {
                        choice = Some(Choice::Cancel);
                    }
                    if primary_button_ex(ui, &f.primary, f.ready.is_ok(), f.danger)
                        .on_disabled_hover_text(f.ready.clone().err().unwrap_or_default())
                        .clicked()
                    {
                        choice = Some(Choice::Primary);
                    }
                });
            });
        });
    let r = shown.response.rect;
    ui.painter()
        .hline(r.x_range(), r.top(), egui::Stroke::new(1.0, t.border));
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
    let text = RichText::new(label).color(egui::Color32::WHITE);
    let b = egui::Button::new(text)
        .fill(if danger { t.error } else { t.accent })
        .stroke(egui::Stroke::NONE)
        .min_size(BUTTON);
    ui.add_enabled(enabled, b)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A plain footer button (Cancel, auxiliary actions): the field ground with a firm border.
pub(crate) fn secondary_button(ui: &mut Ui, label: &str) -> egui::Response {
    let t = crate::theme::of(ui);
    let fill = if ui.visuals().dark_mode {
        t.bg_faint
    } else {
        t.bg_input
    };
    ui.add(
        egui::Button::new(label)
            .fill(fill)
            .stroke(egui::Stroke::new(1.0, t.border_strong))
            .min_size(BUTTON),
    )
    .on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A group heading inside a dialog body: small muted capitals with room above.
pub(crate) fn section(ui: &mut Ui, title: &str) {
    let t = crate::theme::of(ui);
    ui.add_space(12.0);
    ui.add(
        egui::Label::new(
            RichText::new(title.to_uppercase())
                .family(semibold())
                .size(11.0)
                .color(t.text_faint),
        )
        .selectable(false),
    );
    ui.add_space(2.0);
}

/// A form field: its name above, the input (with its unit) under it, what it is for under that.
pub(crate) fn field<R>(
    ui: &mut Ui,
    label: &str,
    hint: Option<&str>,
    add: impl FnOnce(&mut Ui) -> R,
) -> R {
    let t = crate::theme::of(ui);
    let name = RichText::new(label)
        .family(semibold())
        .size(12.5)
        .color(t.text);
    ui.add(egui::Label::new(name).selectable(false));
    ui.add_space(-2.0);
    let r = ui
        .horizontal(|ui| {
            crate::theme::framed(ui);
            // inputs as tall as ConstructCraft's, a text field as wide as the form
            ui.spacing_mut().interact_size.y = crate::theme::space::FIELD;
            ui.spacing_mut().text_edit_width = ui.available_width();
            add(ui)
        })
        .inner;
    if let Some(h) = hint.filter(|h| !h.is_empty()) {
        ui.add_space(-2.0);
        ui.add(egui::Label::new(RichText::new(h).size(11.5).color(t.text_weak)).wrap());
    }
    ui.add_space(6.0);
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
    // the control's own id: two controls with the same labels (one per direction, say) must
    // not share their buttons' ids
    let base = ui.next_auto_id();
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
        let id = base.with(("segment", label));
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
