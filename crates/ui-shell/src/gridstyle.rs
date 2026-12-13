//! How a grid line looks on screen: its colour (the line's own, else the view's) and its line
//! type, the same in the plans, the elevations, the 3D view and the grid wizard's preview.

use app_api::core_bim::{GridLook, LinePattern};
use egui::{Color32, Painter, Pos2, Shape, Stroke};

/// The line's colour, or `default` when it has none.
/// A grid crossing's name, from its lines: the numbered (X) ones first, then the lettered
/// (Y) ones, then the free lines, as engineers write it ("2/B").
pub fn node_name(model: &app_api::core_bim::Model, node: &app_api::core_bim::GridNode) -> String {
    use app_api::core_bim::GridDirection;
    let mut lines: Vec<(u8, &str)> = node
        .lines
        .iter()
        .filter_map(|id| model.grids.get(id))
        .map(|g| {
            let rank = match (g.shape.is_some(), g.direction) {
                (false, GridDirection::X) => 0,
                (false, GridDirection::Y) => 1,
                (true, _) => 2,
            };
            (rank, g.name.as_str())
        })
        .collect();
    lines.sort();
    lines.dedup_by(|a, b| a.1 == b.1);
    lines.iter().map(|l| l.1).collect::<Vec<_>>().join("/")
}

/// How near (px) the pointer must come to a grid crossing for it to take the snap, ahead of
/// every other point: the crossings are the main reference of every view.
pub const NODE_SNAP_PX: f32 = 18.0;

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
