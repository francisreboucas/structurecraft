//! 2D views: a plan per level and an elevation per grid line.
//!
//! Plans show the members at the level (beams as their width in plan, columns below the level
//! as filled sections, columns rising from it as dashed outlines), the grid with bubbles and
//! the spacing between axes. Elevations show the members lying in the grid line's plane, the
//! level lines and the crossing grid lines. Both views snap to grid intersections (plans) or
//! grid × level intersections (elevations) and member ends, which is what member placement by
//! clicking uses.

use std::collections::{BTreeSet, HashMap};

use crate::theme::scene::*;
use app_api::PropertyResolver;
use app_api::core_bim::{
    Element, GridDirection, GridLine, Id, Level, MaterialFamily, MemberKind, Model,
};
use app_api::i18n::{Formatter, Quantity};
use app_api::resolver::DomainResolver;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

use app_api::AnalysisResults;

use crate::viewport::{
    ColorMode, Diagram, Legend, draw_legend, governing, profile, utilization_color,
};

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
#[derive(Debug, Clone)]
pub struct Cam2D {
    pub center: [f64; 2],
    pub scale: f64,
    /// View the camera was last fitted to (refit when the view changes).
    pub fitted: Option<ViewKind>,
    /// Direct edit in progress (grip or body drag).
    pub drag: Option<Drag>,
}

/// A direct edit being dragged: what moves, from where (snapped, view coordinates) and
/// where the pointer is now (snapped).
#[derive(Debug, Clone, PartialEq)]
pub struct Drag {
    pub moving: Moving,
    pub anchor: [f64; 2],
    pub current: [f64; 2],
}

#[derive(Debug, Clone, PartialEq)]
pub enum Moving {
    /// Member ends (element, 0 = start / 1 = end): a grip, with the coincident ends of the
    /// other members shown in the view unless Alt is held.
    Ends(Vec<(Id, usize)>),
    /// Whole members (translation).
    Members(Vec<Id>),
}

impl Default for Cam2D {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            scale: 40.0,
            fitted: None,
            drag: None,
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
    pub diagram: Diagram,
    pub results: Option<&'a AnalysisResults>,
    pub legend: &'a Legend,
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
    /// New axes (element, start, end) from a finished direct edit.
    pub edit: Option<Vec<AxisEdit>>,
    /// Right click without dragging: the element under the pointer (`Some(None)`: empty space).
    pub context: Option<Option<Id>>,
    /// The view's response, to attach the context menu to.
    pub response: Option<egui::Response>,
}

/// New axis of a member: (element, start, end) in world coordinates.
pub type AxisEdit = (Id, [f64; 3], [f64; 3]);

/// A grip: its point (view coordinates) and the member ends it moves.
type Grip = ([f64; 2], Vec<(Id, usize)>);

const TOL: f64 = 0.02;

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

/// Section depth (`h`) and width (`w`) directions of a member, with its rotation, in the
/// solver's convention.
fn section_dirs(a: [f64; 3], b: [f64; 3], rotation: f64) -> ([f64; 3], [f64; 3]) {
    let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2))
        .sqrt()
        .max(1e-12);
    let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l, (b[2] - a[2]) / l];
    let cross = |p: [f64; 3], q: [f64; 3]| {
        [
            p[1] * q[2] - p[2] * q[1],
            p[2] * q[0] - p[0] * q[2],
            p[0] * q[1] - p[1] * q[0],
        ]
    };
    let mut h = [-u[0] * u[2], -u[1] * u[2], 1.0 - u[2] * u[2]];
    let n = (h[0] * h[0] + h[1] * h[1] + h[2] * h[2]).sqrt();
    h = if n < 1e-6 {
        [0.0, 1.0, 0.0]
    } else {
        [h[0] / n, h[1] / n, h[2] / n]
    };
    let w = cross(u, h);
    let (s, c) = rotation.to_radians().sin_cos();
    let h = [
        h[0] * c + w[0] * s,
        h[1] * c + w[1] * s,
        h[2] * c + w[2] * s,
    ];
    (h, cross(u, h))
}

/// Thickness of a member's band in a view whose plane has normal `p`: the section's extent
/// across the axis, within the view plane.
fn band_width(a: [f64; 3], b: [f64; 3], rotation: f64, d: f64, w: f64, p: [f64; 3]) -> f64 {
    let (h, wd) = section_dirs(a, b, rotation);
    let l = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2))
        .sqrt()
        .max(1e-12);
    let u = [(b[0] - a[0]) / l, (b[1] - a[1]) / l, (b[2] - a[2]) / l];
    let n = [
        p[1] * u[2] - p[2] * u[1],
        p[2] * u[0] - p[0] * u[2],
        p[0] * u[1] - p[1] * u[0],
    ];
    let dot = |x: [f64; 3], y: [f64; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    (d * dot(h, n)).abs() + (w * dot(wd, n)).abs()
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
        /// Plan directions of the section depth and width (rotation applied).
        hv: [f64; 2],
        wv: [f64; 2],
        w: f64,
        d: f64,
    },
    /// Column rising from the plan: dashed outline.
    Above {
        e: &'a Element,
        at: [f64; 2],
        hv: [f64; 2],
        wv: [f64; 2],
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
                        width: band_width(a, b, e.rotation(), d, w, [0.0, 0.0, 1.0]),
                    });
                } else if e.member_kind().is_some_and(MemberKind::is_vertical) {
                    let at = [a[0], a[1]];
                    let (h3, w3) = section_dirs(a, b, e.rotation());
                    let (hv, wv) = ([h3[0], h3[1]], [w3[0], w3[1]]);
                    if lo < z - TOL && hi > z - TOL {
                        out.push(Item::Cut {
                            e,
                            at,
                            hv,
                            wv,
                            w,
                            d,
                        });
                    } else if (lo - z).abs() < TOL {
                        out.push(Item::Above {
                            e,
                            at,
                            hv,
                            wv,
                            w,
                            d,
                        });
                    }
                }
            }
            Frame::Elev { dir, .. } => {
                if frame.off_plane(a) < TOL && frame.off_plane(b) < TOL {
                    // band thickness: beam depth, or the column dimension seen in this view
                    let p = match dir {
                        GridDirection::X => [1.0, 0.0, 0.0],
                        GridDirection::Y => [0.0, 1.0, 0.0],
                    };
                    let width = band_width(a, b, e.rotation(), d, w, p);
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

/// New axes of the members a drag moves, in world coordinates.
fn dragged_axes(model: &Model, frame: Frame, drag: &Drag) -> Vec<AxisEdit> {
    let (a, b) = (frame.to_world(drag.anchor), frame.to_world(drag.current));
    let delta = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let shift = |p: [f64; 3]| [p[0] + delta[0], p[1] + delta[1], p[2] + delta[2]];
    let axis = |id: &Id| {
        model
            .elements
            .get(id)
            .and_then(|e| e.axis())
            .map(|ax| (p3(&ax.start), p3(&ax.end)))
    };
    let mut out: Vec<AxisEdit> = vec![];
    match &drag.moving {
        Moving::Members(ids) => {
            for id in ids {
                if let Some((s, e)) = axis(id) {
                    out.push((*id, shift(s), shift(e)));
                }
            }
        }
        Moving::Ends(ends) => {
            for (id, which) in ends {
                let Some((s, e)) = axis(id) else { continue };
                let entry = match out.iter_mut().find(|x| x.0 == *id) {
                    Some(x) => x,
                    None => {
                        out.push((*id, s, e));
                        out.last_mut().expect("just pushed")
                    }
                };
                if *which == 0 {
                    entry.1 = shift(s);
                } else {
                    entry.2 = shift(e);
                }
            }
        }
    }
    out
}

/// Grips of the selected members in a view: (view point, ends it moves).
fn grips(
    model: &Model,
    frame: Frame,
    its: &[Item],
    selection: &BTreeSet<Id>,
    alone: bool,
) -> Vec<Grip> {
    let mut out = vec![];
    for it in its {
        match it {
            Item::Band { e, a, b, .. } if selection.contains(&e.id) => {
                for (which, p) in [(0usize, *a), (1usize, *b)] {
                    let mut ends = vec![(e.id, which)];
                    if !alone {
                        // coincident ends of the other members shown in this view
                        for other in its {
                            if let Item::Band {
                                e: o, a: oa, b: ob, ..
                            } = other
                                && o.id != e.id
                            {
                                for (w2, q) in [(0usize, *oa), (1usize, *ob)] {
                                    if (q[0] - p[0]).abs() < 1e-6 && (q[1] - p[1]).abs() < 1e-6 {
                                        ends.push((o.id, w2));
                                    }
                                }
                            }
                        }
                    }
                    out.push((p, ends));
                }
            }
            Item::Cut { e, at, .. } | Item::Above { e, at, .. } if selection.contains(&e.id) => {
                out.push((*at, vec![(e.id, 0), (e.id, 1)]));
            }
            _ => {}
        }
    }
    let _ = (model, frame);
    out
}

/// Internal-force diagrams on the members of a 2D view, in screen space (the largest value
/// in the view is drawn 60 px from the member).
fn diagrams_2d(painter: &egui::Painter, sc: &Screen, its: &[Item], scene: &Scene2D) {
    let Some(res) = scene.results else { return };
    let d = scene.diagram;
    if d == Diagram::None {
        return;
    }
    let vals: Vec<(&Item, f64)> = its
        .iter()
        .filter_map(|it| {
            let e = match it {
                Item::Band { e, .. } | Item::Cut { e, .. } | Item::Above { e, .. } => e,
            };
            governing(res, e.id, d)
                .filter(|v| v.abs() > 1e-9)
                .map(|v| (it, v))
        })
        .collect();
    let vmax = vals
        .iter()
        .map(|(it, v)| match it {
            Item::Band { e, .. } => {
                profile(res, e.id, d, e.member_kind() == Some(MemberKind::Beam))
                    .map(|(p, _)| p.iter().map(|x| x.1.abs()).fold(0.0, f64::max))
                    .unwrap_or(v.abs())
            }
            _ => v.abs(),
        })
        .fold(0.0, f64::max);
    if vmax <= 0.0 {
        return;
    }
    let (color, q) = match d {
        Diagram::Moment => (DIAGRAM_MOMENT, Quantity::Moment),
        Diagram::Shear => (DIAGRAM_SHEAR, Quantity::Force),
        _ => (DIAGRAM_AXIAL, Quantity::Force),
    };
    let font = FontId::proportional(11.0);
    for (it, v) in vals {
        match it {
            Item::Band { e, a, b, .. } => {
                let (pa, pb) = (sc.pos(*a), sc.pos(*b));
                let dir = (pb - pa).normalized();
                let mut n = Vec2::new(-dir.y, dir.x);
                let beam = e.member_kind() == Some(MemberKind::Beam);
                // beams: positive values drawn below (screen down); others: to the right
                if (beam && n.y < 0.0) || (!beam && n.x < 0.0) {
                    n = -n;
                }
                let Some((prof, peak_i)) = profile(res, e.id, d, beam) else {
                    continue;
                };
                let pts: Vec<(Pos2, Pos2)> = prof
                    .iter()
                    .map(|(t, val)| {
                        let base = pa.lerp(pb, *t as f32);
                        (base, base + n * (val / vmax) as f32 * 60.0)
                    })
                    .collect();
                // plain triangles: anti-aliased slivers spike across the view (see
                // `viewport::strip_quad`)
                let mut mesh = egui::epaint::Mesh::default();
                for w in pts.windows(2) {
                    crate::viewport::strip_quad(
                        &mut mesh,
                        [w[0].0, w[1].0, w[1].1, w[0].1],
                        color.gamma_multiply(0.25),
                    );
                }
                painter.add(Shape::mesh(mesh));
                let line = crate::viewport::dedup_px(pts.iter().map(|p| p.1).collect());
                if line.len() >= 2 {
                    painter.add(Shape::line(line, Stroke::new(1.5, color)));
                }
                let mut labels = vec![peak_i];
                if let Some((i_min, _)) = prof
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.1 * prof[peak_i].1 < 0.0)
                    .max_by(|x, y| x.1.1.abs().total_cmp(&y.1.1.abs()))
                {
                    labels.push(i_min);
                }
                for i in labels {
                    let off = (pts[i].1 - pts[i].0).normalized() * 9.0;
                    painter.text(
                        pts[i].1 + off,
                        Align2::CENTER_CENTER,
                        scene.fmt.quantity(q, prof[i].1),
                        font.clone(),
                        color,
                    );
                }
                let _ = v;
            }
            Item::Cut { at, .. } | Item::Above { at, .. } => {
                // columns seen end-on in plan: the value next to the section
                painter.text(
                    sc.pos(*at) + Vec2::new(8.0, 8.0),
                    Align2::LEFT_TOP,
                    scene.fmt.quantity(q, v),
                    font.clone(),
                    color,
                );
            }
        }
    }
}

fn bubble(painter: &egui::Painter, c: Pos2, name: &str) {
    painter.circle(c, 11.0, BG_2D, Stroke::new(1.3, GRID));
    painter.text(
        c,
        Align2::CENTER_CENTER,
        name,
        FontId::proportional(12.0),
        INK,
    );
}

fn member_color(e: &Element, scene: &Scene2D) -> Color32 {
    if scene.selection.contains(&e.id) {
        return SELECTED;
    }
    match (scene.color, scene.utilization.get(&e.id)) {
        (ColorMode::Utilization, Some(u)) => utilization_color(*u),
        (ColorMode::Utilization, None) => NOT_CHECKED,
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
            let before = Screen {
                rect,
                cam: cam.clone(),
            }
            .view(p);
            cam.scale = (cam.scale * (scroll as f64 * 0.0015).exp()).clamp(2.0, 2000.0);
            let after = Screen {
                rect,
                cam: cam.clone(),
            }
            .view(p);
            cam.center[0] += before[0] - after[0];
            cam.center[1] += before[1] - after[1];
        }
    }
    if resp.double_clicked() {
        out.fit_requested = true;
    }
    let sc = Screen {
        rect,
        cam: cam.clone(),
    };
    painter.rect_filled(rect, 0.0, BG_2D);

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
                    Stroke::new(1.0, LEVEL_2D),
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
                    LEVEL_2D,
                );
            }
        }
    }

    // ---- foundations whose top is at this level (plans): footings, pile caps and strip
    // footings as their outline and mark, the piles under a cap as dashed circles
    if let Frame::Plan { z } = frame {
        use app_api::core_bim::ElementKind as K;
        for e in model.elements.values() {
            // the corners in plan (m) and the top of the foundation
            let (corners, top): (Vec<[f64; 2]>, f64) = match &e.kind {
                K::Footing {
                    position: p, b, l, ..
                }
                | K::PileCap {
                    position: p, b, l, ..
                } => (
                    vec![
                        [p.x - b / 2.0, p.y - l / 2.0],
                        [p.x + b / 2.0, p.y - l / 2.0],
                        [p.x + b / 2.0, p.y + l / 2.0],
                        [p.x - b / 2.0, p.y + l / 2.0],
                    ],
                    p.z,
                ),
                K::StripFooting { axis, b, .. } => {
                    let (s0, s1) = (axis.start, axis.end);
                    let len = (s1.x - s0.x).hypot(s1.y - s0.y);
                    if len < 1e-9 {
                        continue;
                    }
                    let (nx, ny) = (
                        -(s1.y - s0.y) / len * b / 2.0,
                        (s1.x - s0.x) / len * b / 2.0,
                    );
                    (
                        vec![
                            [s0.x + nx, s0.y + ny],
                            [s1.x + nx, s1.y + ny],
                            [s1.x - nx, s1.y - ny],
                            [s0.x - nx, s0.y - ny],
                        ],
                        s0.z,
                    )
                }
                _ => continue,
            };
            if (top - z).abs() > 1e-3 {
                continue;
            }
            let pts: Vec<Pos2> = corners
                .iter()
                .map(|c| sc.pos(frame.to_view([c[0], c[1], top])))
                .collect();
            let color = member_color(e, scene);
            painter.add(Shape::convex_polygon(
                pts.clone(),
                color.gamma_multiply(0.10),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(
                pts.clone(),
                Stroke::new(1.0, color.gamma_multiply(0.7)),
            ));
            painter.text(
                pts[0] + Vec2::new(4.0, -4.0),
                Align2::LEFT_BOTTOM,
                e.label(),
                font.clone(),
                color,
            );
            if matches!(e.kind, K::PileCap { .. }) {
                for p in model
                    .elements
                    .values()
                    .filter(|p| app_api::concrete_domain::pile_cap::under(e, p, 1e-3))
                {
                    let K::Pile {
                        position, diameter, ..
                    } = &p.kind
                    else {
                        continue;
                    };
                    let c = sc.pos(frame.to_view([position.x, position.y, top]));
                    let r = (sc.pos(frame.to_view([position.x + diameter / 2.0, position.y, top]))
                        - c)
                        .length();
                    let pc = member_color(p, scene);
                    let ring: Vec<Pos2> = (0..=32)
                        .map(|k| {
                            let t = std::f32::consts::TAU * k as f32 / 32.0;
                            c + Vec2::new(t.cos(), t.sin()) * r
                        })
                        .collect();
                    painter.extend(Shape::dashed_line(
                        &ring,
                        Stroke::new(1.0, pc.gamma_multiply(0.8)),
                        4.0,
                        3.0,
                    ));
                }
            }
        }
    }
    // ---- slabs at this level (plans): light fill, outline and mark
    if let Frame::Plan { z } = frame {
        for e in model.elements.values() {
            let app_api::core_bim::ElementKind::Slab { outline, thickness } = &e.kind else {
                continue;
            };
            if outline.first().is_none_or(|p| (p.z - z).abs() > 1e-3) {
                continue;
            }
            let pts: Vec<Pos2> = outline
                .iter()
                .map(|p| sc.pos(frame.to_view(p3(p))))
                .collect();
            let color = member_color(e, scene);
            painter.add(Shape::convex_polygon(
                pts.clone(),
                color.gamma_multiply(0.12),
                Stroke::NONE,
            ));
            painter.add(Shape::closed_line(
                pts.clone(),
                Stroke::new(1.0, color.gamma_multiply(0.8)),
            ));
            let c = pts.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / pts.len() as f32;
            painter.text(
                c.to_pos2(),
                Align2::CENTER_CENTER,
                format!("{} h={:.0}", e.label(), thickness * 100.0),
                font.clone(),
                color,
            );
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
                    Stroke::new(2.0, ERROR_EDGE)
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
                let rel = e.releases();
                for (end, p, q) in [(rel.start, pa, pb), (rel.end, pb, pa)] {
                    if !end.is_rigid() {
                        let c = p + (q - p).normalized() * 9.0;
                        painter.circle(c, 4.0, BG_2D, Stroke::new(1.5, INK));
                    }
                }
                if let Some(name) = &e.name {
                    painter.text(
                        pa.lerp(pb, 0.5) + n.normalized() * 10.0,
                        Align2::CENTER_CENTER,
                        name,
                        font.clone(),
                        INK,
                    );
                }
                hits.push((e.id, pa, pb));
            }
            Item::Cut {
                e,
                at,
                hv,
                wv,
                w,
                d,
            }
            | Item::Above {
                e,
                at,
                hv,
                wv,
                w,
                d,
            } => {
                let c = sc.pos(*at);
                // section outline turned by the member's rotation (at least 6 px)
                let (hd, wd) = (
                    (*d).max(6.0 / cam.scale) / 2.0,
                    (*w).max(6.0 / cam.scale) / 2.0,
                );
                let corner = |sh: f64, sw: f64| {
                    sc.pos([
                        at[0] + hv[0] * hd * sh + wv[0] * wd * sw,
                        at[1] + hv[1] * hd * sh + wv[1] * wd * sw,
                    ])
                };
                let poly = vec![
                    corner(1.0, 1.0),
                    corner(1.0, -1.0),
                    corner(-1.0, -1.0),
                    corner(-1.0, 1.0),
                ];
                let r = Rect::from_points(&poly);
                let color = member_color(e, scene);
                if matches!(it, Item::Cut { .. }) {
                    painter.add(Shape::convex_polygon(
                        poly,
                        color,
                        Stroke::new(1.0, OUTLINE),
                    ));
                } else {
                    let mut pts = poly.clone();
                    pts.push(poly[0]);
                    painter.extend(Shape::dashed_line(&pts, Stroke::new(1.2, color), 4.0, 3.0));
                }
                let _ = c;
                if let Some(name) = &e.name {
                    painter.text(
                        r.right_top() + Vec2::new(3.0, -2.0),
                        Align2::LEFT_BOTTOM,
                        name,
                        font.clone(),
                        INK,
                    );
                }
                hits.push((e.id, c, c));
            }
        }
    }

    diagrams_2d(&painter, &sc, &its, scene);

    // ---- snapping and placement
    let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
    let snap_at = |p: Pos2| -> [f64; 2] {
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
    };
    let snapped: Option<[f64; 2]> = pointer.map(snap_at);
    if let Some(v) = snapped {
        out.hover = Some(frame.to_world(v));
    }
    // ---- direct editing: grips on the selection, drag a grip or a member
    if scene.tool == Tool::Select {
        let alone = ui.input(|i| i.modifiers.alt);
        let gs = grips(model, frame, &its, scene.selection, alone);
        for (p, _) in &gs {
            let r = Rect::from_center_size(sc.pos(*p), Vec2::splat(8.0));
            painter.rect_filled(r, 1.0, SNAP);
            painter.rect_stroke(r, 1.0, Stroke::new(1.0, OUTLINE), egui::StrokeKind::Outside);
        }
        // the drag starts once the pointer has moved: test grips and members where the
        // button went down
        if resp.drag_started_by(PointerButton::Primary)
            && let Some(press) = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos())
        {
            let at = snap_at(press);
            let grip = gs
                .iter()
                .map(|(p, ends)| (sc.pos(*p).distance(press), p, ends))
                .filter(|(d, _, _)| *d < 8.0)
                .min_by(|a, b| a.0.total_cmp(&b.0));
            if let Some((_, p, ends)) = grip {
                cam.drag = Some(Drag {
                    moving: Moving::Ends(ends.clone()),
                    anchor: *p,
                    current: *p,
                });
            } else if let Some((id, _)) = hits
                .iter()
                .map(|(id, a, b)| {
                    let d = if a == b {
                        (a.distance(press) - 6.0).max(0.0)
                    } else {
                        seg_dist(press, *a, *b)
                    };
                    (*id, d)
                })
                .filter(|(_, d)| *d < 9.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
            {
                let ids: Vec<Id> = if scene.selection.contains(&id) {
                    hits.iter()
                        .map(|h| h.0)
                        .filter(|i| scene.selection.contains(i))
                        .collect()
                } else {
                    out.clicked = Some(Some(id));
                    vec![id]
                };
                cam.drag = Some(Drag {
                    moving: Moving::Members(ids),
                    anchor: at,
                    current: at,
                });
            }
        }
        if let (Some(drag), Some(at)) = (cam.drag.as_mut(), snapped) {
            drag.current = at;
        }
        if let Some(drag) = &cam.drag {
            for (_, s3, e3) in dragged_axes(model, frame, drag) {
                let (pa, pb) = (sc.pos(frame.to_view(s3)), sc.pos(frame.to_view(e3)));
                if (pa - pb).length() < 1.0 {
                    painter.rect_stroke(
                        Rect::from_center_size(pa, Vec2::splat(12.0)),
                        0.0,
                        Stroke::new(1.5, SNAP),
                        egui::StrokeKind::Outside,
                    );
                } else {
                    painter.extend(Shape::dashed_line(
                        &[pa, pb],
                        Stroke::new(2.0, SNAP),
                        6.0,
                        4.0,
                    ));
                }
            }
            let c = sc.pos(drag.current);
            painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
            let a = drag.anchor;
            let dist = ((drag.current[0] - a[0]).powi(2) + (drag.current[1] - a[1]).powi(2)).sqrt();
            painter.text(
                c + Vec2::new(10.0, -10.0),
                Align2::LEFT_BOTTOM,
                scene.fmt.quantity(Quantity::Length, dist),
                FontId::proportional(12.0),
                SNAP,
            );
        }
        if resp.drag_stopped()
            && let Some(drag) = cam.drag.take()
            && drag.current != drag.anchor
        {
            out.edit = Some(dragged_axes(model, frame, &drag));
        }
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
    }
    let secondary = resp.clicked_by(PointerButton::Secondary);
    if ((resp.clicked_by(PointerButton::Primary) && !matches!(scene.tool, Tool::Place(_)))
        || secondary)
        && out.clicked.is_none()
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
        if secondary {
            out.context = Some(best.map(|b| b.0));
        } else {
            out.clicked = Some(best.map(|b| b.0));
        }
    }
    draw_legend(
        &painter,
        rect,
        scene.color,
        scene.diagram,
        scene.legend,
        scene.fmt,
    );
    out.response = Some(resp);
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
    fn dragging_a_shared_node_moves_every_end_at_it() {
        let m = model();
        let a = m.grids.values().find(|g| g.name == "A").unwrap();
        let frame = Frame::Elev {
            dir: a.direction,
            offset: a.offset,
        };
        let its = items(&m, frame);
        let beam = m
            .elements
            .values()
            .find(|e| e.name.as_deref() == Some("SB1"))
            .unwrap();
        let sel = BTreeSet::from([beam.id]);
        let gs = grips(&m, frame, &its, &sel, false);
        // the beam's start grip at (0, 3) also carries the top of column SC1
        let (p, ends) = gs.iter().find(|(p, _)| *p == [0.0, 3.0]).unwrap();
        assert_eq!(ends.len(), 2);
        let drag = Drag {
            moving: Moving::Ends(ends.clone()),
            anchor: *p,
            current: [0.0, 3.5],
        };
        let new = dragged_axes(&m, frame, &drag);
        assert_eq!(new.len(), 2);
        for (_, s, e) in &new {
            assert!(s[2] == 3.5 || e[2] == 3.5);
        }
        // Alt: only the beam
        assert_eq!(grips(&m, frame, &its, &sel, true)[0].1.len(), 1);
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
