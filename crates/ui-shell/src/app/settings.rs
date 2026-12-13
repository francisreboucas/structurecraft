//! Building blocks of settings pages, after ConstructCraft's `settings.rs`: a sidebar of pages
//! beside the page shown, a page title with what the page holds, groups of setting rows (name
//! and what it does on the left, the control on the right, a divider between rows), switches
//! and the picture cards of the theme.

use egui::{
    Align, Align2, Color32, CornerRadius, FontId, Layout, Rect, RichText, Sense, Stroke, Ui,
    UiBuilder, pos2, vec2,
};

use crate::icons::{self, Icon, IconSize};
use crate::theme::{self, Tokens};

/// Width of the sidebar of pages.
pub(crate) const SIDEBAR_WIDTH: f32 = 212.0;
const PAGE_PAD_X: f32 = 28.0;
const PAGE_PAD_TOP: f32 = 22.0;
/// Space between a setting's text and its control.
const GAP: f32 = 24.0;
const ROW_PAD_Y: f32 = 11.0;
/// Width a control is first given, before its own width is known.
const CONTROL_GUESS: f32 = 160.0;

/// Which side of a [`sidebar_layout`] is being drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pane {
    Sidebar,
    Page,
}

/// A body made of a sidebar of pages under `title` beside the page, both `height` tall.
pub(crate) fn sidebar_layout(
    ui: &mut Ui,
    id: egui::Id,
    title: &str,
    height: f32,
    mut pane: impl FnMut(&mut Ui, Pane),
) {
    let t = theme::of(ui);
    let rect = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
    // the strip along the top (the titles) moves the dialog, as a window's title bar
    crate::app::dialog::drag_handle(
        ui,
        id,
        Rect::from_min_size(rect.min, vec2(rect.width(), 44.0)),
    );
    let side = Rect::from_min_max(rect.min, pos2(rect.left() + SIDEBAR_WIDTH, rect.bottom()));
    let page_rect = Rect::from_min_max(pos2(side.right(), rect.top()), rect.max);
    ui.painter().rect_filled(
        page_rect,
        CornerRadius {
            ne: 10,
            ..CornerRadius::ZERO
        },
        t.bg_panel,
    );
    ui.painter().rect_filled(
        side,
        CornerRadius {
            nw: 10,
            ..CornerRadius::ZERO
        },
        t.bg_faint,
    );
    ui.painter()
        .vline(side.right(), side.y_range(), Stroke::new(1.0, t.border));
    ui.painter().text(
        pos2(side.left() + 20.0, side.top() + 26.0),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(16.0),
        t.text,
    );
    let items = Rect::from_min_max(side.min + vec2(10.0, 52.0), side.max - vec2(10.0, 10.0));
    let mut sidebar = ui.new_child(
        UiBuilder::new()
            .max_rect(items)
            .layout(Layout::top_down(Align::Min)),
    );
    sidebar.spacing_mut().item_spacing.y = 2.0;
    pane(&mut sidebar, Pane::Sidebar);
    let content = Rect::from_min_max(
        pos2(side.right() + PAGE_PAD_X, rect.top() + PAGE_PAD_TOP),
        pos2(rect.right() - PAGE_PAD_X / 2.0, rect.bottom()),
    );
    let mut page = ui.new_child(
        UiBuilder::new()
            .max_rect(content)
            .layout(Layout::top_down(Align::Min)),
    );
    page.set_clip_rect(content.intersect(ui.clip_rect()));
    page.spacing_mut().item_spacing.y = 0.0;
    pane(&mut page, Pane::Page);
    ui.allocate_rect(rect, Sense::hover());
}

/// An item of the sidebar: icon and name, the page shown highlighted.
pub(crate) fn nav_item(ui: &mut Ui, icon: Icon, label: &str, selected: bool) -> egui::Response {
    let t = theme::of(ui);
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    let painter = ui.painter();
    if selected {
        painter.rect_filled(rect, 6.0, t.accent.gamma_multiply(0.16));
    } else if r.hovered() {
        painter.rect_filled(rect, 6.0, t.border.gamma_multiply(0.6));
    }
    let tones = icons::Tones::of(ui.visuals(), true, selected);
    icons::paint(
        painter,
        pos2(rect.left() + 20.0, rect.center().y),
        icon,
        IconSize::Small,
        tones,
        None,
    );
    let color = if selected { t.accent } else { t.text };
    painter.text(
        pos2(rect.left() + 38.0, rect.center().y),
        Align2::LEFT_CENTER,
        label,
        FontId::proportional(13.0),
        color,
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The page: its title and what it holds, a divider, then `add` in a scroll area.
pub(crate) fn page(
    ui: &mut Ui,
    id: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    description: &str,
    add: impl FnOnce(&mut Ui),
) {
    let t = theme::of(ui);
    let width = ui.available_width() - PAGE_PAD_X / 2.0;
    ui.label(RichText::new(title).size(19.0).strong().color(t.text));
    ui.add_space(4.0);
    ui.allocate_ui(vec2(width, 0.0), |ui| {
        ui.set_width(width);
        ui.add(egui::Label::new(RichText::new(description).size(12.5).color(t.text_weak)).wrap());
    });
    ui.add_space(14.0);
    let (line, _) = ui.allocate_exact_size(vec2(width, 1.0), Sense::hover());
    ui.painter()
        .hline(line.x_range(), line.center().y, Stroke::new(1.0, t.border));
    egui::ScrollArea::vertical()
        .id_salt(("settings-page", id))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
            ui.add_space(20.0);
        });
}

/// A group heading: small muted capitals with space above.
pub(crate) fn group(ui: &mut Ui, title: &str) {
    let t = theme::of(ui);
    ui.add_space(22.0);
    ui.label(
        RichText::new(title.to_uppercase())
            .size(11.0)
            .strong()
            .color(t.text_weak),
    );
    ui.add_space(2.0);
}

/// A thin line across the page, between settings.
pub(crate) fn divider(ui: &mut Ui) {
    let t = theme::of(ui);
    let (line, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter()
        .hline(line.x_range(), line.center().y, Stroke::new(1.0, t.border));
}

/// A setting: its name and what it does (wrapped) on the left, `control` on the right, then
/// a divider.
pub(crate) fn setting<R>(
    ui: &mut Ui,
    title: &str,
    description: Option<&str>,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let pad = if description.is_some_and(|d| !d.is_empty()) {
        ROW_PAD_Y
    } else {
        8.0
    };
    let out = row(ui, title, description, pad, control);
    divider(ui);
    out
}

/// A row of a long list (commands and their keys): a setting with less space around it.
pub(crate) fn list_row<R>(ui: &mut Ui, title: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let out = row(ui, title, None, 4.0, control);
    divider(ui);
    out
}

fn row<R>(
    ui: &mut Ui,
    title: &str,
    description: Option<&str>,
    pad: f32,
    control: impl FnOnce(&mut Ui) -> R,
) -> R {
    let t = theme::of(ui);
    let id = ui.id().with(("setting", title));
    let full = ui.available_width();
    // the control's width last frame leaves the rest to the text
    let reserved = ui
        .data(|d| d.get_temp::<f32>(id))
        .unwrap_or(CONTROL_GUESS)
        .min(full * 0.62);
    let text_width = (full - reserved - GAP).max(60.0);
    let painter = ui.painter();
    let name = painter.layout(
        title.to_string(),
        FontId::proportional(13.5),
        t.text,
        text_width,
    );
    let what = description.filter(|d| !d.is_empty()).map(|d| {
        painter.layout(
            d.to_string(),
            FontId::proportional(12.0),
            t.text_weak,
            text_width,
        )
    });
    let text_height = name.size().y + what.as_ref().map_or(0.0, |g| 3.0 + g.size().y);
    let top = ui.cursor().min;
    let band = text_height.max(28.0);
    let control_rect = Rect::from_min_size(
        pos2(top.x + full - reserved.max(1.0), top.y + pad),
        vec2(reserved, band),
    );
    let right = Rect::from_min_max(
        pos2(top.x, control_rect.top()),
        pos2(top.x + full, control_rect.bottom()),
    );
    let mut child = ui.new_child(
        UiBuilder::new()
            .max_rect(right)
            .layout(Layout::right_to_left(Align::Center)),
    );
    let out = control(&mut child);
    let used = child.min_rect();
    let width = used.width().ceil();
    if (width - reserved).abs() > 1.0 && width.is_finite() {
        ui.data_mut(|d| d.insert_temp(id, width));
        ui.ctx().request_discard("setting control width");
    }
    let height = band.max(used.height()) + 2.0 * pad;
    let rect = Rect::from_min_size(top, vec2(full, height));
    let mut y = rect.center().y - text_height / 2.0;
    let name_height = name.size().y;
    ui.painter().galley(pos2(top.x, y), name, t.text);
    y += name_height + 3.0;
    if let Some(what) = what {
        ui.painter().galley(pos2(top.x, y), what, t.text_weak);
    }
    ui.allocate_rect(rect, Sense::hover());
    out
}

/// A text under the settings, in small muted type.
pub(crate) fn note(ui: &mut Ui, text: &str) {
    let t = theme::of(ui);
    ui.add_space(8.0);
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(t.text_weak)).wrap());
    ui.add_space(8.0);
}

/// An on/off switch.
pub(crate) fn switch(ui: &mut Ui, on: &mut bool) -> egui::Response {
    let t = theme::of(ui);
    let (rect, mut r) = ui.allocate_exact_size(vec2(36.0, 20.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    let k = ui.ctx().animate_bool_responsive(r.id, *on);
    let off = if r.hovered() { t.text_weak } else { t.border };
    let fill = lerp(off, t.accent, k);
    let painter = ui.painter();
    painter.rect_filled(rect, rect.height() / 2.0, fill);
    let knob = pos2(
        egui::lerp(rect.left() + 10.0..=rect.right() - 10.0, k),
        rect.center().y,
    );
    painter.circle_filled(knob, 8.0, Color32::WHITE);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A setting turned on and off by a switch.
pub(crate) fn switch_setting(
    ui: &mut Ui,
    title: &str,
    description: Option<&str>,
    on: &mut bool,
) -> egui::Response {
    setting(ui, title, description, |ui| switch(ui, on))
}

fn lerp(a: Color32, b: Color32, k: f32) -> Color32 {
    let k = k.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * k).round() as u8;
    Color32::from_rgb(mix(a.r(), b.r()), mix(a.g(), b.g()), mix(a.b(), b.b()))
}

/// The three theme choices as pictures of the window in each theme; the chosen one ticked.
pub(crate) fn theme_cards(
    ui: &mut Ui,
    value: &mut egui::ThemePreference,
    labels: [&str; 3],
) -> bool {
    let t = theme::of(ui);
    let order = [
        egui::ThemePreference::Light,
        egui::ThemePreference::Dark,
        egui::ThemePreference::System,
    ];
    let gap = 16.0;
    let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
    let height = (width * 0.56).round();
    let label_height = 25.0;
    let (rect, _) = ui.allocate_exact_size(
        vec2(ui.available_width(), height + label_height + 4.0),
        Sense::hover(),
    );
    let mut changed = false;
    for (i, choice) in order.into_iter().enumerate() {
        let card = Rect::from_min_size(
            pos2(rect.left() + i as f32 * (width + gap), rect.top() + 2.0),
            vec2(width, height),
        );
        let hit = Rect::from_min_max(card.min, pos2(card.right(), card.bottom() + label_height));
        let r = ui
            .interact(hit, ui.id().with(("theme-card", i)), Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        if r.clicked() && *value != choice {
            *value = choice;
            changed = true;
        }
        let selected = *value == choice;
        let painter = ui.painter();
        match choice {
            egui::ThemePreference::Light => mini_window(painter, card, &theme::LIGHT),
            egui::ThemePreference::Dark => mini_window(painter, card, &theme::DARK),
            egui::ThemePreference::System => {
                mini_window(painter, card, &theme::LIGHT);
                let right = Rect::from_min_max(pos2(card.center().x, card.top()), card.max);
                mini_window(
                    &painter.with_clip_rect(right.intersect(painter.clip_rect())),
                    card,
                    &theme::DARK,
                );
            }
        }
        let outline = if selected {
            Stroke::new(2.0, t.accent)
        } else if r.hovered() {
            Stroke::new(1.0, t.text_weak)
        } else {
            Stroke::new(1.0, t.border)
        };
        painter.rect_stroke(
            card.expand(if selected { 2.0 } else { 0.0 }),
            9.0,
            outline,
            egui::StrokeKind::Outside,
        );
        if selected {
            let c = card.right_bottom() - vec2(16.0, 16.0);
            painter.circle_filled(c, 10.0, t.accent);
            let tick = Stroke::new(2.0, Color32::WHITE);
            painter.line_segment([c + vec2(-4.5, 0.0), c + vec2(-1.2, 3.3)], tick);
            painter.line_segment([c + vec2(-1.2, 3.3), c + vec2(4.8, -3.2)], tick);
        }
        painter.text(
            pos2(card.left() + 2.0, card.bottom() + 10.0),
            Align2::LEFT_TOP,
            labels[i],
            FontId::proportional(13.0),
            t.text,
        );
    }
    changed
}

/// A small window in a theme's colors: a title strip, a sidebar and lines of text.
fn mini_window(painter: &egui::Painter, rect: Rect, p: &Tokens) {
    painter.rect_filled(rect, 8.0, p.bg_app);
    let window = rect.shrink2(vec2(rect.width() * 0.07, rect.height() * 0.1));
    painter.rect_filled(window, 5.0, p.bg_panel);
    let side = Rect::from_min_max(
        window.min,
        pos2(window.left() + window.width() * 0.3, window.bottom()),
    );
    painter.rect_filled(
        side,
        CornerRadius {
            nw: 5,
            sw: 5,
            ..CornerRadius::ZERO
        },
        p.bg_faint,
    );
    painter.vline(side.right(), side.y_range(), Stroke::new(1.0, p.border));
    for k in 0..3 {
        painter.circle_filled(
            pos2(window.left() + 8.0 + k as f32 * 6.0, window.top() + 8.0),
            2.0,
            p.text_weak,
        );
    }
    let bar = |x: f32, y: f32, w: f32, color: Color32| {
        painter.rect_filled(Rect::from_min_size(pos2(x, y), vec2(w, 3.0)), 1.5, color);
    };
    let step = (window.height() - 22.0) / 6.0;
    for k in 0..5 {
        let y = window.top() + 20.0 + k as f32 * step;
        let w = side.width() - 14.0 - if k % 2 == 1 { 8.0 } else { 0.0 };
        bar(
            side.left() + 7.0,
            y,
            w.max(4.0),
            if k == 1 { p.accent } else { p.border },
        );
    }
    let main = Rect::from_min_max(
        pos2(side.right() + 10.0, window.top() + 12.0),
        window.max - vec2(10.0, 8.0),
    );
    bar(
        main.left(),
        main.top() + 2.5,
        main.width() * 0.35,
        p.text_weak,
    );
    for k in 0..4 {
        let y = main.top() + 16.0 + k as f32 * step;
        if y + 3.0 > main.bottom() {
            break;
        }
        bar(
            main.left(),
            y,
            main.width() * [0.9, 0.75, 0.82, 0.6][k],
            p.border,
        );
    }
}
