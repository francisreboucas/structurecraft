//! How a grid line looks on screen: its colour (the line's own, else the view's) and its line
//! type, the same in the plans, the elevations, the 3D view and the grid wizard's preview.

use app_api::core_bim::{GridLook, LinePattern};
use egui::{Color32, Painter, Pos2, Shape, Stroke};

/// The line's colour, or `default` when it has none.
pub fn color(look: &GridLook, default: Color32) -> Color32 {
    look.color
        .map_or(default, |[r, g, b]| Color32::from_rgb(r, g, b))
}

/// Draws a polyline in a line type.
pub fn draw(painter: &Painter, pts: &[Pos2], color: Color32, width: f32, pattern: LinePattern) {
    if pts.len() < 2 {
        return;
    }
    let stroke = Stroke::new(width, color);
    match pattern {
        LinePattern::Solid => {
            painter.add(Shape::line(pts.to_vec(), stroke));
        }
        LinePattern::DashDot => painter.extend(Shape::dashed_line(pts, stroke, 14.0, 5.0)),
        LinePattern::Dashed => painter.extend(Shape::dashed_line(pts, stroke, 6.0, 4.0)),
        LinePattern::Dotted => {
            painter.extend(Shape::dotted_line(pts, color, 4.0, (width * 0.8).max(0.8)))
        }
    }
}

/// Colours offered in the wizard, beside the custom one.
pub const PRESETS: [[u8; 3]; 8] = [
    [120, 132, 150],
    [70, 130, 230],
    [220, 60, 60],
    [40, 160, 90],
    [235, 150, 30],
    [150, 90, 210],
    [20, 160, 170],
    [60, 60, 60],
];
