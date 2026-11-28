//! 2D views: a plan per level and an elevation per grid line.
//!
//! Plans show the members at the level (beams as their width in plan, columns below the level
//! as filled sections, columns rising from it as dashed outlines), the grid with bubbles and
//! the spacing between axes. Elevations show the members lying in the grid line's plane, the
//! level lines and the crossing grid lines. Both views snap to grid intersections (plans) or
//! grid × level intersections (elevations) and member ends, which is what member placement by
//! clicking uses.

use std::collections::{BTreeSet, HashMap};

use app_api::PropertyResolver;
use app_api::core_bim::{
    Element, GridDirection, GridLine, Id, Level, MaterialFamily, MemberKind, Model,
};
use app_api::i18n::{Formatter, Quantity};
use app_api::resolver::DomainResolver;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

use crate::viewport::{CONCRETE, ColorMode, STEEL, utilization_color};

/// Which view the central area shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    ThreeD,
    /// Plan of a level.
    Plan(Id),
    /// Elevation along a grid line.
    Elevation(Id),
}

/// Pan and zoom of a 2D view: `center` in view coordinates (m), `scale` in px per m.
#[derive(Debug, Clone, Copy)]
pub struct Cam2D {
    pub center: [f64; 2],
    pub scale: f64,
    /// View the camera was last fitted to (refit when the view changes).
    pub fitted: Option<ViewKind>,
}

impl Default for Cam2D {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            scale: 40.0,
            fitted: None,
        }
    }
}

/// Member placement tool (clicks create members through commands).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Place(MemberKind),
}

/// A placement the user completed with clicks, in world coordinates (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub kind: MemberKind,
    pub start: [f64; 3],
    pub end: [f64; 3],
}

pub struct Scene2D<'a> {
    pub model: &'a Model,
    pub kind: ViewKind,
    pub selection: &'a BTreeSet<Id>,
    pub errors: &'a BTreeSet<Id>,
    pub utilization: &'a HashMap<Id, f64>,
    pub color: ColorMode,
    pub fmt: &'a Formatter,
    pub tool: Tool,
    /// First point of a two-click placement, in world coordinates.
    pub pending: Option<[f64; 3]>,
}

#[derive(Default)]
pub struct Output2D {
    /// `Some(None)`: click on empty space.
    pub clicked: Option<Option<Id>>,
    /// A click of the placement tool at a world point (snapped).
    pub point: Option<[f64; 3]>,
    /// The pointer position in world coordinates (snapped), for the status bar.
    pub hover: Option<[f64; 3]>,
    pub fit_requested: bool,
}

const TOL: f64 = 0.02;
const BG: Color32 = Color32::from_rgb(34, 38, 46);
const GRID: Color32 = Color32::from_rgb(120, 150, 185);
const LEVEL: Color32 = Color32::from_rgb(110, 170, 150);
const SELECTED: Color32 = Color32::from_rgb(255, 196, 0);
const SNAP: Color32 = Color32::from_rgb(80, 220, 255);

fn p3(p: &app_api::core_bim::Point3) -> [f64; 3] {
    [p.x, p.y, p.z]
}

/// Section depth and width (m) of a member, with a fallback for unresolved sections.
fn dims(e: &Element) -> (f64, f64) {
    DomainResolver
        .resolve(e)
        .map(|p| (p.section.depth, p.section.width))
        .unwrap_or((0.2, 0.2))
}

/// Maps world points to view coordinates (m) and back, for one 2D view.
#[derive(Clone, Copy)]
enum Frame {
    /// Plan at elevation z.
    Plan { z: f64 },
    /// Elevation in the plane of a grid line: X lines (x = offset) look along +X, so the
    /// horizontal axis is world Y; Y lines (y = offset) look along −Y with world X horizontal.
    Elev { dir: GridDirection, offset: f64 },
}

impl Frame {
    fn of(model: &Model, kind: ViewKind) -> Option<Frame> {
        match kind {
            ViewKind::ThreeD => None,
            ViewKind::Plan(l) => model.levels.get(&l).map(|l| Frame::Plan { z: l.elevation }),
            ViewKind::Elevation(g) => model.grids.get(&g).map(|g| Frame::Elev {
                dir: g.direction,
                offset: g.offset,
            }),
        }
    }

    fn to_view(self, p: [f64; 3]) -> [f64; 2] {
        match self {
            Frame::Plan { .. } => [p[0], p[1]],
            Frame::Elev {
                dir: GridDirection::X,
                ..
            } => [p[1], p[2]],
            Frame::Elev {
                dir: GridDirection::Y,
                ..
            } => [p[0], p[2]],
        }
    }

    fn to_world(self, v: [f64; 2]) -> [f64; 3] {
        match self {
            Frame::Plan { z } => [v[0], v[1], z],
            Frame::Elev {
                dir: GridDirection::X,
                offset,
            } => [offset, v[0], v[1]],
            Frame::Elev {
                dir: GridDirection::Y,
                offset,
            } => [v[0], offset, v[1]],
        }
    }

    /// Distance of a world point from the view plane (elevations) or level (plans).
    fn off_plane(self, p: [f64; 3]) -> f64 {
        match self {
            Frame::Plan { z } => (p[2] - z).abs(),
            Frame::Elev {
                dir: GridDirection::X,
                offset,
            } => (p[0] - offset).abs(),
            Frame::Elev {
                dir: GridDirection::Y,
                offset,
            } => (p[1] - offset).abs(),
        }
    }
}

struct Screen {
    rect: Rect,
    cam: Cam2D,
}

impl Screen {
    fn pos(&self, v: [f64; 2]) -> Pos2 {
        let c = self.rect.center();
        Pos2::new(
            c.x + ((v[0] - self.cam.center[0]) * self.cam.scale) as f32,
            c.y - ((v[1] - self.cam.center[1]) * self.cam.scale) as f32,
        )
    }

    fn view(&self, p: Pos2) -> [f64; 2] {
        let c = self.rect.center();
        [
            self.cam.center[0] + (p.x - c.x) as f64 / self.cam.scale,
            self.cam.center[1] - (p.y - c.y) as f64 / self.cam.scale,
        ]
    }
}

/// Members to draw in a view, with how to draw them.
enum Item<'a> {
    /// Beam in plan or any member lying in an elevation's plane: a band along its axis.
    Band {
        e: &'a Element,
        a: [f64; 2],
        b: [f64; 2],
        width: f64,
    },
    /// Column cut by the plan (below the level): filled section.
    Cut {
        e: &'a Element,
        at: [f64; 2],
        w: f64,
        d: f64,
    },
    /// Column rising from the plan: dashed outline.
    Above {
        e: &'a Element,
        at: [f64; 2],
        w: f64,
        d: f64,
    },
}

fn items(model: &Model, frame: Frame) -> Vec<Item<'_>> {
    let mut out = vec![];
    for e in model.elements.values() {
        let Some(axis) = e.axis() else { continue };
        let (a, b) = (p3(&axis.start), p3(&axis.end));
        let (d, w) = dims(e);
        match frame {
            Frame::Plan { z } => {
                let (lo, hi) = (a[2].min(b[2]), a[2].max(b[2]));
                if (a[2] - z).abs() < TOL && (b[2] - z).abs() < TOL {
                    out.push(Item::Band {
                        e,
                        a: [a[0], a[1]],
                        b: [b[0], b[1]],
                        width: w,
                    });
                } else if e.member_kind() == Some(MemberKind::Column) {
                    let at = [a[0], a[1]];
                    if lo < z - TOL && hi > z - TOL {
                        out.push(Item::Cut { e, at, w, d });
                    } else if (lo - z).abs() < TOL {
                        out.push(Item::Above { e, at, w, d });
                    }
                }
            }
            Frame::Elev { dir, .. } => {
                if frame.off_plane(a) < TOL && frame.off_plane(b) < TOL {
                    // band thickness: beam depth, or the column dimension seen in this view
                    let width = match (e.member_kind(), dir) {
                        (Some(MemberKind::Column), GridDirection::X) => d,
                        (Some(MemberKind::Column), GridDirection::Y) => w,
                        (Some(MemberKind::Brace), _) => w.min(0.15),
                        _ => d,
                    };
                    out.push(Item::Band {
                        e,
                        a: frame.to_view(a),
                        b: frame.to_view(b),
                        width,
                    });
                }
            }
        }
    }
    out
}

/// Snap candidates in view coordinates: grid intersections (plans), grid × level
/// intersections (elevations) and the ends of the members shown.
fn snap_points(model: &Model, frame: Frame) -> Vec<[f64; 2]> {
    let mut pts = vec![];
    match frame {
        Frame::Plan { .. } => {
            for x in model.grid_lines(GridDirection::X) {
                for y in model.grid_lines(GridDirection::Y) {
                    pts.push([x.offset, y.offset]);
                }
            }
        }
        Frame::Elev { dir, .. } => {
            let cross = match dir {
                GridDirection::X => GridDirection::Y,
                GridDirection::Y => GridDirection::X,
            };
            for g in model.grid_lines(cross) {
                for l in model.levels.values() {
                    pts.push([g.offset, l.elevation]);
                }
            }
        }
    }
    for it in items(model, frame) {
        match it {
            Item::Band { a, b, .. } => {
                pts.push(a);
                pts.push(b);
            }
            Item::Cut { at, .. } | Item::Above { at, .. } => pts.push(at),
        }
    }
    pts
}

/// Extent of what a view shows (view coordinates), for fitting.
fn extent(model: &Model, frame: Frame) -> Option<([f64; 2], [f64; 2])> {
    let mut pts = snap_points(model, frame);
    match frame {
        Frame::Plan { .. } => {
            for e in model.elements.values().filter_map(|e| e.axis()) {
                pts.push([e.start.x, e.start.y]);
                pts.push([e.end.x, e.end.y]);
            }
        }
        Frame::Elev { .. } => {
            for l in model.levels.values() {
                pts.push([0.0, l.elevation]);
            }
        }
    }
    let first = *pts.first()?;
    let (mut min, mut max) = (first, first);
    for p in pts {
        min = [min[0].min(p[0]), min[1].min(p[1])];
        max = [max[0].max(p[0]), max[1].max(p[1])];
    }
    Some((min, max))
}

/// Fits the camera to the view's content.
pub fn fit(cam: &mut Cam2D, model: &Model, kind: ViewKind, rect: Rect) {
    let Some(frame) = Frame::of(model, kind) else {
        return;
    };
    let (min, max) = extent(model, frame).unwrap_or(([-5.0, -5.0], [5.0, 5.0]));
    // the grid and level lines run 1.5 m past the content (see `show`)
    let span = [
        (max[0] - min[0]).max(1.0) + 3.5,
        (max[1] - min[1]).max(1.0) + 3.5,
    ];
    cam.center = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0];
    // room for bubbles and spacing values (about 80 px on each side)
    let (w, h) = (
        (rect.width() as f64 - 120.0).max(100.0),
        (rect.height() as f64 - 120.0).max(100.0),
    );
    cam.scale = (w / span[0]).min(h / span[1]).clamp(2.0, 2000.0);
    cam.fitted = Some(kind);
}

fn bubble(painter: &egui::Painter, c: Pos2, name: &str) {
    painter.circle(c, 11.0, BG, Stroke::new(1.3, GRID));
    painter.text(
        c,
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(12.0),
        Color32::WHITE,
    );
}

fn member_color(e: &Element, scene: &Scene2D) -> Color32 {
    if scene.selection.contains(&e.id) {
        return SELECTED;
    }
    match (scene.color, scene.utilization.get(&e.id)) {
        (ColorMode::Utilization, Some(u)) => utilization_color(*u),
        (ColorMode::Utilization, None) => Color32::from_gray(120),
        _ => match e.material.family {
            MaterialFamily::Steel => STEEL,
            MaterialFamily::Concrete => CONCRETE,
        },
    }
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Draws a 2D view and handles navigation, selection and placement clicks.
pub fn show(ui: &mut Ui, cam: &mut Cam2D, scene: &Scene2D) -> Output2D {
    let mut out = Output2D::default();
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let model = scene.model;
    let Some(frame) = Frame::of(model, scene.kind) else {
        return out;
    };
    if cam.fitted != Some(scene.kind) {
        fit(cam, model, scene.kind, rect);
    }

    // ---- navigation: drag with middle or right button pans, the wheel zooms at the cursor
    if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) {
        let d = resp.drag_delta();
        cam.center[0] -= d.x as f64 / cam.scale;
        cam.center[1] += d.y as f64 / cam.scale;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0
            && let Some(p) = resp.hover_pos()
        {
            let before = Screen { rect, cam: *cam }.view(p);
            cam.scale = (cam.scale * (scroll as f64 * 0.0015).exp()).clamp(2.0, 2000.0);
            let after = Screen { rect, cam: *cam }.view(p);
            cam.center[0] += before[0] - after[0];
            cam.center[1] += before[1] - after[1];
        }
    }
    if resp.double_clicked() {
        out.fit_requested = true;
    }
    let sc = Screen { rect, cam: *cam };
    painter.rect_filled(rect, 0.0, BG);

    let (min, max) = extent(model, frame).unwrap_or(([-5.0, -5.0], [5.0, 5.0]));
    let margin = 1.5;
    let font = FontId::proportional(11.0);

    // ---- grid lines (dash-dot) with bubbles and spacing
    let dash = |a: Pos2, b: Pos2, color: Color32| {
        painter.extend(Shape::dashed_line(
            &[a, b],
            Stroke::new(1.0, color),
            14.0,
            5.0,
        ));
    };
    match frame {
        Frame::Plan { .. } => {
            let xs = model.grid_lines(GridDirection::X);
            let ys = model.grid_lines(GridDirection::Y);
            for g in &xs {
                let a = sc.pos([g.offset, min[1] - margin]);
                let b = sc.pos([g.offset, max[1] + margin]);
                dash(a, b, GRID);
                bubble(&painter, b - Vec2::new(0.0, 13.0), &g.name);
                bubble(&painter, a + Vec2::new(0.0, 13.0), &g.name);
            }
            for g in &ys {
                let a = sc.pos([min[0] - margin, g.offset]);
                let b = sc.pos([max[0] + margin, g.offset]);
                dash(a, b, GRID);
                bubble(&painter, a - Vec2::new(13.0, 0.0), &g.name);
                bubble(&painter, b + Vec2::new(13.0, 0.0), &g.name);
            }
            spacing(&painter, &sc, scene.fmt, &xs, true, max[1] + margin, &font);
            spacing(&painter, &sc, scene.fmt, &ys, false, min[0] - margin, &font);
        }
        Frame::Elev { dir, .. } => {
            let cross = match dir {
                GridDirection::X => GridDirection::Y,
                GridDirection::Y => GridDirection::X,
            };
            let top = max[1] + margin;
            let bottom = min[1] - margin * 0.5;
            let lines = model.grid_lines(cross);
            for g in &lines {
                let a = sc.pos([g.offset, bottom]);
                let b = sc.pos([g.offset, top]);
                dash(a, b, GRID);
                bubble(&painter, b - Vec2::new(0.0, 13.0), &g.name);
            }
            spacing(&painter, &sc, scene.fmt, &lines, true, top, &font);
            let mut levels: Vec<&Level> = model.levels.values().collect();
            levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
            for l in levels {
                let a = sc.pos([min[0] - margin, l.elevation]);
                let b = sc.pos([max[0] + margin, l.elevation]);
                painter.extend(Shape::dashed_line(
                    &[a, b],
                    Stroke::new(1.0, LEVEL),
                    8.0,
                    4.0,
                ));
                let label = format!(
                    "{}  {}",
                    l.name,
                    scene.fmt.quantity(Quantity::Length, l.elevation)
                );
                painter.text(
                    a + Vec2::new(0.0, -3.0),
                    Align2::LEFT_BOTTOM,
                    label,
                    font.clone(),
                    LEVEL,
                );
            }
        }
    }

    // ---- members
    let its = items(model, frame);
    let mut hits: Vec<(Id, Pos2, Pos2)> = vec![];
    for it in &its {
        match it {
            Item::Band { e, a, b, width } => {
                let (pa, pb) = (sc.pos(*a), sc.pos(*b));
                let dir = (pb - pa).normalized();
                let n = Vec2::new(-dir.y, dir.x) * ((*width * cam.scale) as f32 / 2.0).max(1.5);
                let color = member_color(e, scene);
                let stroke = if scene.errors.contains(&e.id) {
                    Stroke::new(2.0, Color32::from_rgb(235, 60, 50))
                } else {
                    Stroke::new(1.0, color)
                };
                painter.add(Shape::convex_polygon(
                    vec![pa + n, pb + n, pb - n, pa - n],
                    color.gamma_multiply(0.35),
                    stroke,
                ));
                if e.member_kind() == Some(MemberKind::Brace) {
                    painter.line_segment([pa, pb], Stroke::new(1.0, color));
                }
                if let Some(name) = &e.name {
                    painter.text(
                        pa.lerp(pb, 0.5) + n.normalized() * 10.0,
                        Align2::CENTER_CENTER,
                        name,
                        font.clone(),
                        Color32::WHITE,
                    );
                }
                hits.push((e.id, pa, pb));
            }
            Item::Cut { e, at, w, d } | Item::Above { e, at, w, d } => {
                let c = sc.pos(*at);
                let size = Vec2::new((*w * cam.scale) as f32, (*d * cam.scale) as f32)
                    .max(Vec2::splat(6.0));
                let r = Rect::from_center_size(c, size);
                let color = member_color(e, scene);
                if matches!(it, Item::Cut { .. }) {
                    painter.rect_filled(r, 0.0, color);
                    painter.rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.0, Color32::BLACK),
                        egui::StrokeKind::Inside,
                    );
                } else {
                    let pts = [
                        r.left_top(),
                        r.right_top(),
                        r.right_bottom(),
                        r.left_bottom(),
                        r.left_top(),
                    ];
                    painter.extend(Shape::dashed_line(&pts, Stroke::new(1.2, color), 4.0, 3.0));
                }
                if let Some(name) = &e.name {
                    painter.text(
                        r.right_top() + Vec2::new(3.0, -2.0),
                        Align2::LEFT_BOTTOM,
                        name,
                        font.clone(),
                        Color32::WHITE,
                    );
                }
                hits.push((e.id, c, c));
            }
        }
    }

    // ---- snapping and placement
    let pointer = resp.hover_pos();
    let snapped: Option<[f64; 2]> = pointer.map(|p| {
        let near = snap_points(model, frame)
            .into_iter()
            .map(|v| (v, sc.pos(v).distance(p)))
            .filter(|(_, d)| *d < 12.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        match near {
            Some((v, _)) => v,
            None => {
                let v = sc.view(p);
                [(v[0] * 20.0).round() / 20.0, (v[1] * 20.0).round() / 20.0]
            }
        }
    });
    if let Some(v) = snapped {
        out.hover = Some(frame.to_world(v));
    }
    if let Tool::Place(kind) = scene.tool {
        if let Some(v) = snapped {
            let c = sc.pos(v);
            painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
            painter.line_segment(
                [c - Vec2::new(10.0, 0.0), c + Vec2::new(10.0, 0.0)],
                Stroke::new(1.0, SNAP),
            );
            painter.line_segment(
                [c - Vec2::new(0.0, 10.0), c + Vec2::new(0.0, 10.0)],
                Stroke::new(1.0, SNAP),
            );
            if let Some(start) = scene.pending
                && kind != MemberKind::Column
            {
                let a = frame.to_view(start);
                let pa = sc.pos(a);
                painter.line_segment([pa, c], Stroke::new(2.0, SNAP));
                let len = ((v[0] - a[0]).powi(2) + (v[1] - a[1]).powi(2)).sqrt();
                painter.text(
                    pa.lerp(c, 0.5) + Vec2::new(0.0, -10.0),
                    Align2::CENTER_BOTTOM,
                    scene.fmt.quantity(Quantity::Length, len),
                    FontId::proportional(12.0),
                    SNAP,
                );
            }
        }
        if resp.clicked_by(PointerButton::Primary) {
            out.point = snapped.map(|v| frame.to_world(v));
        }
    } else if resp.clicked_by(PointerButton::Primary)
        && let Some(p) = resp.interact_pointer_pos()
    {
        let best = hits
            .iter()
            .map(|(id, a, b)| {
                let d = if a == b {
                    (a.distance(p) - 6.0).max(0.0)
                } else {
                    seg_dist(p, *a, *b)
                };
                (*id, d)
            })
            .filter(|(_, d)| *d < 9.0)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        out.clicked = Some(best.map(|b| b.0));
    }
    out
}

/// Spacing values between consecutive grid lines, written beyond the bubbles.
fn spacing(
    painter: &egui::Painter,
    sc: &Screen,
    fmt: &Formatter,
    lines: &[&GridLine],
    along_x: bool,
    at: f64,
    font: &FontId,
) {
    for w in lines.windows(2) {
        let mid = (w[0].offset + w[1].offset) / 2.0;
        let text = fmt.number(w[1].offset - w[0].offset, 2);
        let (p, align) = if along_x {
            (
                sc.pos([mid, at]) - Vec2::new(0.0, 30.0),
                Align2::CENTER_BOTTOM,
            )
        } else {
            (
                sc.pos([at, mid]) - Vec2::new(30.0, 0.0),
                Align2::RIGHT_CENTER,
            )
        };
        painter.text(p, align, text, font.clone(), GRID);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn model() -> Model {
        let mut s = app_api::Session::new("t", "en-US");
        let mut cmds: Vec<app_api::Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.extend(app_api::grid_commands("0 6", "0 8").unwrap());
        s.execute(
            &cmds,
            &app_api::ExecContext::local_human(app_api::core_bim::Origin::Gui, "t"),
        )
        .unwrap();
        s.model().clone()
    }

    #[test]
    fn plan_shows_beams_at_level_and_columns_below() {
        let m = model();
        let upper = m.levels.values().find(|l| l.elevation > 1.0).unwrap();
        let its = items(&m, Frame::Plan { z: upper.elevation });
        let bands = its
            .iter()
            .filter(|i| matches!(i, Item::Band { .. }))
            .count();
        let cuts = its.iter().filter(|i| matches!(i, Item::Cut { .. })).count();
        assert_eq!((bands, cuts), (2, 4));
        let ground = m.levels.values().find(|l| l.elevation < 1.0).unwrap();
        let above = items(
            &m,
            Frame::Plan {
                z: ground.elevation,
            },
        )
        .iter()
        .filter(|i| matches!(i, Item::Above { .. }))
        .count();
        assert_eq!(above, 4);
    }

    #[test]
    fn elevation_shows_members_in_the_grid_plane() {
        let m = model();
        let a = m.grids.values().find(|g| g.name == "A").unwrap();
        let its = items(
            &m,
            Frame::Elev {
                dir: a.direction,
                offset: a.offset,
            },
        );
        // steel frame at y = 0: two columns and a beam
        assert_eq!(its.len(), 3);
    }

    #[test]
    fn plan_snaps_to_grid_intersections() {
        let m = model();
        let pts = snap_points(&m, Frame::Plan { z: 3.0 });
        for p in [[0.0, 0.0], [6.0, 0.0], [0.0, 8.0], [6.0, 8.0]] {
            assert!(pts.contains(&p), "{p:?}");
        }
    }

    #[test]
    fn frames_round_trip() {
        for f in [
            Frame::Plan { z: 3.0 },
            Frame::Elev {
                dir: GridDirection::X,
                offset: 6.0,
            },
            Frame::Elev {
                dir: GridDirection::Y,
                offset: 8.0,
            },
        ] {
            let w = f.to_world([1.5, 2.5]);
            assert_eq!(f.to_view(w), [1.5, 2.5]);
            assert!(f.off_plane(w) < 1e-12);
        }
    }
}
