//! Long tables in a scroll area: only the rows in view are laid out and painted, the rest is
//! empty space of the same height, so a table of thousands of rows costs what a screenful
//! costs. The tables are `egui::Grid`s; the columns are given the width of their widest cell
//! up front (in the header), so they do not move as other rows scroll into view.

use egui::Ui;

/// Space between the columns and the rows of the result tables.
pub(crate) const SPACING: [f32; 2] = [14.0, 4.0];

/// The width of `text` in the body font, on one line.
pub(crate) fn text_width(ui: &Ui, text: &str) -> f32 {
    let font = egui::TextStyle::Body.resolve(ui.style());
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), font, egui::Color32::PLACEHOLDER)
            .size()
            .x
    })
}

/// The widest of `cells` (the cells of one column), no less than `least`.
pub(crate) fn column_width<'a>(ui: &Ui, cells: impl Iterator<Item = &'a str>, least: f32) -> f32 {
    cells.fold(least, |w, c| w.max(text_width(ui, c)))
}

/// A header cell that holds its column at least `width` wide.
pub(crate) fn header(ui: &mut Ui, text: &str, width: f32) {
    ui.horizontal(|ui| {
        ui.set_min_width(width);
        ui.label(egui::RichText::new(text).strong());
    });
}

/// The data rows of a grid, of `total`: `row` is called for those in view and ends each with
/// `ui.end_row()`. Call it inside the grid, after the header row; the grid needs
/// `spacing(SPACING)`, `min_row_height(row_height(ui))` and cells no taller than that. `id` remembers the height
/// the rows turned out to have, which places the rows of the next frame.
pub(crate) fn rows(ui: &mut Ui, id: egui::Id, total: usize, mut row: impl FnMut(&mut Ui, usize)) {
    if total == 0 {
        return;
    }
    let gap = SPACING[1];
    let pitch = ui
        .data(|d| d.get_temp::<f32>(id))
        .filter(|p| *p > 1.0)
        .unwrap_or(row_height(ui) + gap);
    let top = ui.cursor().top();
    let clip = ui.clip_rect();
    let first = (((clip.top() - top) / pitch).floor().max(0.0) as usize).min(total);
    let last = ((((clip.bottom() - top) / pitch).ceil().max(0.0) as usize) + 1).clamp(first, total);
    let blank = |ui: &mut Ui, rows: usize| {
        ui.allocate_space(egui::vec2(0.0, rows as f32 * pitch - gap));
        ui.end_row();
    };
    // the rows above: one blank row, or two when that keeps the stripes of the rows in view
    match first {
        0 => {}
        n if n % 2 == 1 => blank(ui, n),
        n => {
            blank(ui, 1);
            blank(ui, n - 1);
        }
    }
    let y0 = ui.cursor().top();
    for i in first..last {
        row(ui, i);
    }
    if last > first {
        let seen = (ui.cursor().top() - y0) / (last - first) as f32;
        if (seen - pitch).abs() > 0.01 {
            ui.data_mut(|d| d.insert_temp(id, seen));
            ui.ctx().request_repaint();
        }
    }
    if last < total {
        blank(ui, total - last);
    }
}

/// The height of a row of the result tables: that of a button, their tallest cell.
pub(crate) fn row_height(ui: &Ui) -> f32 {
    ui.spacing().interact_size.y
}
