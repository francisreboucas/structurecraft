//! The window's own title bar: the window has no system title bar, so the first row of the
//! ribbon carries the app icon, the quick access toolbar, the window title (centered on the
//! window) and the window buttons at the right (minimize, maximize or restore, close).
//! Dragging the row's empty space moves the window and a double click maximizes or restores
//! it; the window edges resize it ([`resize_edges`]). On macOS the system's own buttons stay
//! at the left, over the row (`main.rs` asks for a full-size content view).

use app_api::i18n::Locale;
use egui::{
    Align, Align2, Color32, CursorIcon, Layout, Rect, ResizeDirection, Sense, Stroke, Ui,
    ViewportCommand, vec2,
};

/// Height of the title row.
pub const HEIGHT: f32 = 30.0;
/// Width of one window button.
const BUTTON_WIDTH: f32 = 46.0;
/// Room left at the start of the row for the macOS window buttons.
const MAC_BUTTONS: f32 = 70.0;
/// How far from the window edge the pointer resizes it.
const EDGE: f32 = 5.0;

/// The window has no system decorations: the app draws its buttons and handles moving and
/// resizing (on macOS the system still draws its buttons).
pub const fn own_buttons() -> bool {
    !cfg!(target_os = "macos")
}

/// The title row: the app icon, then `contents` (left to right), `title` centered in the
/// window where it fits, and the window buttons.
pub fn row(
    ui: &mut Ui,
    locale: Locale,
    logo: Option<egui::TextureId>,
    title: &str,
    contents: impl FnOnce(&mut Ui),
) {
    let ctx = ui.ctx().clone();
    let window = ctx.content_rect();
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::hover());
    // The row's ground, up to the window's top and sides: registered before the row's
    // widgets, which stay on top of it.
    let band = Rect::from_x_y_ranges(window.x_range(), window.top()..=row.bottom());
    let drag = ui.interact(band, ui.id().with("title-bar"), Sense::click_and_drag());
    if drag.double_clicked() {
        toggle_maximized(&ctx);
    } else if drag.drag_started_by(egui::PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    let buttons_left = if own_buttons() {
        window.right() - 3.0 * BUTTON_WIDTH
    } else {
        window.right()
    };
    let left = Rect::from_x_y_ranges(
        row.left()..=(buttons_left - 8.0).max(row.left()),
        row.y_range(),
    );
    let used = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(left)
                .layout(Layout::left_to_right(Align::Center)),
            |ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                if !own_buttons() {
                    ui.add_space(MAC_BUTTONS);
                }
                ui.add_space(2.0);
                logo_mark(ui, logo);
                ui.add_space(8.0);
                contents(ui);
            },
        )
        .response
        .rect;
    caption(ui, title, used.right() + 16.0..=buttons_left - 16.0, row);
    if own_buttons() {
        let buttons =
            Rect::from_x_y_ranges(buttons_left..=window.right(), window.top()..=row.bottom());
        window_buttons(ui, locale, buttons);
    }
}

/// The app icon at the start of the row.
fn logo_mark(ui: &mut Ui, logo: Option<egui::TextureId>) {
    let (mark, _) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::hover());
    if let Some(id) = logo {
        let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(id, mark, uv, Color32::WHITE);
    }
}

/// The title, centered on the window, or moved right of the row's buttons, or cut short, so
/// it stays within `room`.
fn caption(ui: &Ui, text: &str, room: std::ops::RangeInclusive<f32>, row: Rect) {
    let (min, max) = (*room.start(), *room.end());
    if max - min < 40.0 {
        return;
    }
    let ink = crate::theme::of(ui).text_weak;
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_string(),
        egui::FontId::proportional(12.5),
        ink,
    );
    job.wrap = egui::text::TextWrapping::truncate_at_width(max - min);
    let galley = ui.painter().layout_job(job);
    let width = galley.size().x;
    let center = ui.ctx().content_rect().center().x;
    let x = (center - width / 2.0).clamp(min, (max - width).max(min));
    let pos = Align2::LEFT_CENTER
        .align_size_within_rect(galley.size(), Rect::from_x_y_ranges(x..=max, row.y_range()));
    ui.painter().galley(pos.min, galley, ink);
}

fn maximized(ctx: &egui::Context) -> bool {
    ctx.input(|i| i.viewport().maximized.unwrap_or(false))
}

fn toggle_maximized(ctx: &egui::Context) {
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized(ctx)));
}

#[derive(Clone, Copy)]
enum Button {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Minimize, maximize (restore when maximized) and close, at the window's top right corner.
fn window_buttons(ui: &mut Ui, locale: Locale, rect: Rect) {
    let ctx = ui.ctx().clone();
    let t = crate::theme::of(ui);
    let middle = if maximized(&ctx) {
        Button::Restore
    } else {
        Button::Maximize
    };
    for (i, button) in [Button::Minimize, middle, Button::Close]
        .into_iter()
        .enumerate()
    {
        let x = rect.left() + i as f32 * BUTTON_WIDTH;
        let cell = Rect::from_x_y_ranges(x..=x + BUTTON_WIDTH, rect.y_range());
        let key = match button {
            Button::Minimize => "ui.window.minimize",
            Button::Maximize => "ui.window.maximize",
            Button::Restore => "ui.window.restore",
            Button::Close => "ui.window.close",
        };
        let label = app_api::i18n::tr(locale, key, &[]);
        let r = ui.interact(cell, ui.id().with(("window-button", i)), Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
        let close = matches!(button, Button::Close);
        let (fill, ink) = match (close, r.is_pointer_button_down_on(), r.hovered()) {
            (true, true, _) => (Color32::from_rgb(0x94, 0x1E, 0x13), Color32::WHITE),
            (true, false, true) => (Color32::from_rgb(0xC4, 0x2B, 0x1C), Color32::WHITE),
            (false, true, _) => (t.border, t.text),
            (false, false, true) => (t.bg_faint, t.text),
            _ => (Color32::TRANSPARENT, t.text),
        };
        let painter = ui.painter().with_clip_rect(cell);
        painter.rect_filled(cell, 0.0, fill);
        glyph(&painter, cell.center(), button, Stroke::new(1.0, ink));
        if r.on_hover_text(&label).clicked() {
            match button {
                Button::Minimize => ctx.send_viewport_cmd(ViewportCommand::Minimized(true)),
                Button::Maximize | Button::Restore => toggle_maximized(&ctx),
                Button::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
            }
        }
    }
}

/// The usual line drawings of the window buttons, 10 px across.
fn glyph(painter: &egui::Painter, c: egui::Pos2, button: Button, stroke: Stroke) {
    let h = 5.0;
    let square = |r: Rect| painter.rect_stroke(r, 1.0, stroke, egui::StrokeKind::Inside);
    match button {
        Button::Minimize => {
            painter.hline(c.x - h..=c.x + h, c.y.round() + 0.5, stroke);
        }
        Button::Maximize => {
            square(Rect::from_center_size(c, vec2(2.0 * h, 2.0 * h)));
        }
        Button::Restore => {
            square(Rect::from_min_size(c + vec2(-h, -h + 2.0), vec2(8.0, 8.0)));
            let back = [
                c + vec2(-h + 2.0, -h + 2.0),
                c + vec2(-h + 2.0, -h),
                c + vec2(h, -h),
                c + vec2(h, h - 2.0),
            ];
            painter.add(egui::Shape::line(back.to_vec(), stroke));
            painter.line_segment([c + vec2(h, h - 2.0), c + vec2(h - 2.0, h - 2.0)], stroke);
        }
        Button::Close => {
            painter.line_segment([c + vec2(-h, -h), c + vec2(h, h)], stroke);
            painter.line_segment([c + vec2(-h, h), c + vec2(h, -h)], stroke);
        }
    }
}

/// The window's edges and corners resize it (a window without system decorations has no
/// frame to drag), above every other widget.
pub fn resize_edges(ctx: &egui::Context) {
    if !own_buttons() || maximized(ctx) || ctx.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    let w = ctx.content_rect();
    let (c, e) = (2.0 * EDGE, EDGE);
    let (x0, x1, y0, y1) = (w.left(), w.right(), w.top(), w.bottom());
    let p = egui::pos2;
    let zones = [
        (
            ResizeDirection::NorthWest,
            Rect::from_min_max(p(x0, y0), p(x0 + c, y0 + c)),
        ),
        (
            ResizeDirection::NorthEast,
            Rect::from_min_max(p(x1 - c, y0), p(x1, y0 + c)),
        ),
        (
            ResizeDirection::SouthWest,
            Rect::from_min_max(p(x0, y1 - c), p(x0 + c, y1)),
        ),
        (
            ResizeDirection::SouthEast,
            Rect::from_min_max(p(x1 - c, y1 - c), p(x1, y1)),
        ),
        (
            ResizeDirection::North,
            Rect::from_min_max(p(x0 + c, y0), p(x1 - c, y0 + e)),
        ),
        (
            ResizeDirection::South,
            Rect::from_min_max(p(x0 + c, y1 - e), p(x1 - c, y1)),
        ),
        (
            ResizeDirection::West,
            Rect::from_min_max(p(x0, y0 + c), p(x0 + e, y1 - c)),
        ),
        (
            ResizeDirection::East,
            Rect::from_min_max(p(x1 - e, y0 + c), p(x1, y1 - c)),
        ),
    ];
    for (i, (direction, rect)) in zones.into_iter().enumerate() {
        let cursor = match direction {
            ResizeDirection::North | ResizeDirection::South => CursorIcon::ResizeVertical,
            ResizeDirection::East | ResizeDirection::West => CursorIcon::ResizeHorizontal,
            ResizeDirection::NorthWest | ResizeDirection::SouthEast => CursorIcon::ResizeNwSe,
            ResizeDirection::NorthEast | ResizeDirection::SouthWest => CursorIcon::ResizeNeSw,
        };
        egui::Area::new(egui::Id::new(("window-edge", i)))
            .order(egui::Order::Foreground)
            .fixed_pos(rect.min)
            .sense(Sense::hover())
            .constrain(false)
            .show(ctx, |ui| {
                let r = ui
                    .allocate_rect(rect, Sense::drag())
                    .on_hover_cursor(cursor);
                if r.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
                    ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
                }
            });
    }
}
