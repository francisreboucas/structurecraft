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
use app_api::core_bim::annotation::{
    DEFAULT_TEXT_HEIGHT, Layout, MIN_DIMENSION, dimension_offset, layout, resolve_anchor, tag_point,
};
use app_api::core_bim::{
    Annotation, AnnotationKind, AnnotationState, Element, GridCurve, GridDirection, GridLine,
    GridShape, Id, Level, MaterialFamily, MemberKind, Model, Underlay,
};
use app_api::i18n::{Formatter, Quantity};
use app_api::resolver::DomainResolver;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

use app_api::AnalysisResults;

use crate::annot2d::{self, NotePart, NotePick, NoteTool, NoteToolView};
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
    /// A drawing sheet (RFC 0017), which `sheet_view` draws.
    Sheet(Id),
}

impl ViewKind {
    /// A plan or an elevation.
    pub fn is_2d(self) -> bool {
        matches!(self, ViewKind::Plan(_) | ViewKind::Elevation(_))
    }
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
    /// Corner where a window over the grid crossings started (placement tools, screen).
    pub window: Option<Pos2>,
    /// Where a drag of the text tool began: the point its leader goes to.
    pub leader: Option<app_api::core_bim::Anchor>,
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
    /// A level's reference drawing (translation of its placement).
    Underlay(Id),
    /// An annotation, or one of its points; `anchor` and `current` are the pointer's, not
    /// snapped.
    Note(Id, NotePart),
}

impl Default for Cam2D {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            scale: 40.0,
            fitted: None,
            drag: None,
            window: None,
            leader: None,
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
    /// What is drawn: the project without its hidden elements.
    pub model: &'a Model,
    /// The whole project: annotations are resolved in it, so that hiding an element does not
    /// make them loose.
    pub full: &'a Model,
    pub kind: ViewKind,
    pub selection: &'a BTreeSet<Id>,
    pub errors: &'a BTreeSet<Id>,
    pub utilization: &'a HashMap<Id, f64>,
    pub color: ColorMode,
    pub fmt: &'a Formatter,
    pub tool: Tool,
    /// First point of a two-click placement, in world coordinates.
    pub pending: Option<[f64; 3]>,
    /// A brace pattern and the corners of its panel picked so far (model points).
    pub brace: Option<(crate::bracing::BracePattern, &'a [[f64; 3]])>,
    /// The roof tool's corners so far (RFC 0015).
    pub roof: Option<&'a [[f64; 3]]>,
    pub diagram: Diagram,
    pub results: Option<&'a AnalysisResults>,
    pub legend: &'a Legend,
    /// The reference drawing selected (from the navigator or a click), if any.
    pub underlay: Option<Id>,
    /// Align tool on a reference drawing: the points picked so far (from, to, from, to).
    pub align: Option<(Id, &'a [[f64; 2]])>,
    /// A grid tool and what it has picked so far.
    pub grid_tool: Option<GridToolView<'a>>,
    /// The annotation selected (from the navigator or a click), if any.
    pub annotation: Option<Id>,
    /// An annotation tool and what it has picked so far.
    pub note: Option<NoteToolView<'a>>,
    /// Draw the analysis model: members as lines, joints, supports and, with `loads`, the loads
    /// on them.
    pub wireframe: bool,
    pub loads: bool,
    /// The deformed shape, when it is shown.
    pub deformed: Option<crate::stick::DeformedView<'a>>,
    /// The solver takes the bases without a condition of their own as pinned.
    pub pinned: bool,
}

/// The grid tools that work by clicking in a plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GridTool {
    /// Two points.
    Line,
    /// A grid line, then a point the new line goes through.
    Parallel,
    /// A grid line, then a point: the new line runs from the line to the point, square to it.
    Perpendicular,
    /// The centre, the start (radius and start angle), the end angle (counter-clockwise).
    Arc,
}

/// A grid tool as the view draws it.
#[derive(Debug, Clone, Copy)]
pub struct GridToolView<'a> {
    pub tool: GridTool,
    pub points: &'a [[f64; 2]],
    pub line: Option<Id>,
}

/// A click of a grid tool: the point (snapped) and the grid line under the pointer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridPick {
    pub point: [f64; 2],
    pub line: Option<Id>,
}

/// What a grid tool makes: a free line or arc, or an orthogonal axis (parallel to one).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridMade {
    Shape(GridShape),
    Axis(GridDirection, f64),
}

/// The grid line a tool makes with the points picked, the base line and `p` as the last
/// point (the pointer for the preview, the click for the command); `None` until it has
/// enough, or when the points make nothing (two at the same place).
pub fn grid_tool_result(
    model: &Model,
    tool: GridTool,
    points: &[[f64; 2]],
    line: Option<Id>,
    p: [f64; 2],
) -> Option<GridMade> {
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let base = line.and_then(|id| model.grids.get(&id));
    let made = match tool {
        GridTool::Line => {
            let a = *points.first()?;
            GridMade::Shape(GridShape::Line { start: a, end: p })
        }
        GridTool::Parallel => match (base?.shape, base?.curve()) {
            (None, _) => GridMade::Axis(
                base?.direction,
                match base?.direction {
                    GridDirection::X => p[0],
                    GridDirection::Y => p[1],
                },
            ),
            (Some(GridShape::Line { start, end }), GridCurve::Line { dir, .. }) => {
                // shifted square to the line onto the point
                let n = [-dir[1], dir[0]];
                let k = (p[0] - start[0]) * n[0] + (p[1] - start[1]) * n[1];
                GridMade::Shape(GridShape::Line {
                    start: [start[0] + n[0] * k, start[1] + n[1] * k],
                    end: [end[0] + n[0] * k, end[1] + n[1] * k],
                })
            }
            (
                Some(GridShape::Arc {
                    center,
                    start_angle,
                    end_angle,
                    ..
                }),
                _,
            ) => GridMade::Shape(GridShape::Arc {
                center,
                radius: dist(center, p),
                start_angle,
                end_angle,
            }),
            _ => return None,
        },
        GridTool::Perpendicular => {
            let foot = match base?.curve() {
                GridCurve::Line { point, dir, .. } => {
                    let t = (p[0] - point[0]) * dir[0] + (p[1] - point[1]) * dir[1];
                    [point[0] + dir[0] * t, point[1] + dir[1] * t]
                }
                GridCurve::Arc { center, radius, .. } => {
                    let d = dist(center, p).max(1e-9);
                    [
                        center[0] + (p[0] - center[0]) / d * radius,
                        center[1] + (p[1] - center[1]) / d * radius,
                    ]
                }
            };
            GridMade::Shape(GridShape::Line {
                start: foot,
                end: p,
            })
        }
        GridTool::Arc => {
            let (c, s) = (*points.first()?, *points.get(1)?);
            let a0 = (s[1] - c[1]).atan2(s[0] - c[0]).to_degrees();
            let mut a1 = (p[1] - c[1]).atan2(p[0] - c[0]).to_degrees();
            while a1 <= a0 + 1e-6 {
                a1 += 360.0;
            }
            GridMade::Shape(GridShape::Arc {
                center: c,
                radius: dist(c, s),
                start_angle: a0,
                end_angle: a1,
            })
        }
    };
    match made {
        GridMade::Shape(s) if s.validate().is_err() => None,
        m => Some(m),
    }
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
    /// A click on a reference drawing's line (no element under the pointer).
    pub underlay_clicked: Option<Id>,
    /// A reference drawing dragged to a new offset (m).
    pub underlay_moved: Option<(Id, [f64; 2])>,
    /// A point picked by the align tool (plan, m, snapped).
    pub align_point: Option<[f64; 2]>,
    /// A click of the active grid tool.
    pub grid_pick: Option<GridPick>,
    /// Grid crossings caught by a window of the column or beam tool (plan, m).
    pub grid_window: Option<Vec<[f64; 2]>>,
    /// Ctrl+click on a grid line with the beam tool: beams all along it.
    pub grid_line: Option<Id>,
    /// A click of the annotation tool on.
    pub note_pick: Option<NotePick>,
    /// A click on an annotation, a double click on a text, a right click.
    pub note_clicked: Option<Id>,
    pub note_edit: Option<Id>,
    pub note_context: Option<Id>,
    /// An annotation dragged: the command that leaves it there.
    pub note_moved: Option<app_api::Command>,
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
            ViewKind::ThreeD | ViewKind::Sheet(_) => None,
            ViewKind::Plan(l) => model.levels.get(&l).map(|l| Frame::Plan { z: l.elevation }),
            // elevations are along the orthogonal axes only
            ViewKind::Elevation(g) => {
                model
                    .grids
                    .get(&g)
                    .filter(|g| g.shape.is_none())
                    .map(|g| Frame::Elev {
                        dir: g.direction,
                        offset: g.offset,
                    })
            }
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

pub(crate) struct Screen {
    pub rect: Rect,
    pub cam: Cam2D,
}

impl Screen {
    pub fn pos(&self, v: [f64; 2]) -> Pos2 {
        let c = self.rect.center();
        Pos2::new(
            c.x + ((v[0] - self.cam.center[0]) * self.cam.scale) as f32,
            c.y - ((v[1] - self.cam.center[1]) * self.cam.scale) as f32,
        )
    }

    pub fn view(&self, p: Pos2) -> [f64; 2] {
        let c = self.rect.center();
        [
            self.cam.center[0] + (p.x - c.x) as f64 / self.cam.scale,
            self.cam.center[1] - (p.y - c.y) as f64 / self.cam.scale,
        ]
    }
}

/// Where a point of the view shown in `rect` is on the screen.
pub fn to_screen(cam: &Cam2D, rect: Rect, v: [f64; 2]) -> Pos2 {
    let cam = cam.clone();
    Screen { rect, cam }.pos(v)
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

/// The grid's crossings a view uses: in a plan, those of the lines on its level.
fn nodes_in(model: &Model, frame: Frame) -> Vec<app_api::core_bim::GridNode> {
    match frame {
        Frame::Plan { z } => model.grid_nodes_at(z),
        Frame::Elev { .. } => model.grid_nodes(),
    }
}

/// The grid's crossings of a view, with their names: the main reference points. In a plan,
/// the crossings of the lines on its level; in an elevation, where each crossing line meets a
/// level, both lines being there.
fn ref_nodes(model: &Model, frame: Frame) -> Vec<([f64; 2], String)> {
    match frame {
        Frame::Plan { .. } => nodes_in(model, frame)
            .into_iter()
            .map(|n| {
                let name = crate::gridstyle::node_name(model, &n);
                (n.at, name)
            })
            .collect(),
        Frame::Elev { dir, offset } => {
            let own = model
                .grid_lines(dir)
                .into_iter()
                .find(|g| (g.offset - offset).abs() < 1e-9);
            let cross = match dir {
                GridDirection::X => GridDirection::Y,
                GridDirection::Y => GridDirection::X,
            };
            let mut v = vec![];
            for g in model.grid_lines(cross) {
                for l in model.levels.values() {
                    let z = l.elevation;
                    if model.grid_shows_at(g, z) && own.is_none_or(|o| model.grid_shows_at(o, z)) {
                        let name = match own {
                            Some(o) => format!("{}/{} · {}", o.name, g.name, l.name),
                            None => format!("{} · {}", g.name, l.name),
                        };
                        v.push(([g.offset, z], name));
                    }
                }
            }
            v
        }
    }
}

/// Snap candidates in view coordinates: grid intersections (plans), grid × level
/// intersections (elevations) and the ends of the members shown.
fn snap_points(model: &Model, frame: Frame) -> Vec<[f64; 2]> {
    let mut pts = vec![];
    match frame {
        Frame::Plan { .. } => {
            // every crossing of the grid (free lines and arcs included) and the free lines' ends
            pts.extend(nodes_in(model, frame).into_iter().map(|n| n.at));
            for g in model.grids.values().filter(|g| {
                g.shape.is_some() && matches!(frame, Frame::Plan { z } if model.grid_shows_at(g, z))
            }) {
                if let Some(p) = g.curve().points() {
                    pts.push(p[0]);
                    pts.push(p[p.len() - 1]);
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
            for g in model.grids.values().filter(|g| g.shape.is_some()) {
                pts.extend(g.curve().points().unwrap_or_default());
            }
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
    // a plan also fits its reference drawings
    let (min, max) = match (extent(model, frame), underlays_extent(model, kind)) {
        (Some(a), Some(b)) => (
            [a.0[0].min(b.0[0]), a.0[1].min(b.0[1])],
            [a.1[0].max(b.1[0]), a.1[1].max(b.1[1])],
        ),
        (a, b) => a.or(b).unwrap_or(([-5.0, -5.0], [5.0, 5.0])),
    };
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
        Moving::Underlay(_) | Moving::Note(..) => {}
    }
    out
}

/// The reference drawings a view shows: in a plan, the visible ones of its level.
fn plan_underlays(model: &Model, kind: ViewKind) -> Vec<&Underlay> {
    match kind {
        ViewKind::Plan(level) => model
            .underlays
            .values()
            .filter(|u| u.level == level && u.visible)
            .collect(),
        _ => vec![],
    }
}

/// Draws a reference drawing shifted by `delta` (m): its layers' lines, faded by its
/// opacity, and its texts large enough to read. `tint` replaces the colours (selection,
/// drag preview).
fn draw_underlay(
    painter: &egui::Painter,
    sc: &Screen,
    u: &Underlay,
    delta: [f64; 2],
    tint: Option<Color32>,
) {
    let clip = sc.rect.expand(4.0);
    let alpha = u.opacity.clamp(0.0, 1.0) as f32;
    for layer in u.layers.iter().filter(|l| l.visible) {
        let base = tint.unwrap_or_else(|| {
            layer
                .color
                .map_or(UNDERLAY, |[r, g, b]| Color32::from_rgb(r, g, b))
        });
        let stroke = Stroke::new(1.0, base.gamma_multiply(alpha));
        for pl in &layer.polylines {
            let pts: Vec<Pos2> = pl
                .iter()
                .map(|p| {
                    let m = u.to_model(*p);
                    sc.pos([m[0] + delta[0], m[1] + delta[1]])
                })
                .collect();
            // lines wholly off screen cost nothing to skip
            if !Rect::from_points(&pts).intersects(clip) {
                continue;
            }
            painter.add(Shape::line(pts, stroke));
        }
        for t in &layer.texts {
            let size = (t.height * sc.cam.scale) as f32;
            if !(6.0..=200.0).contains(&size) {
                continue;
            }
            let m = u.to_model(t.at);
            let at = sc.pos([m[0] + delta[0], m[1] + delta[1]]);
            if !clip.contains(at) {
                continue;
            }
            let galley = painter.layout_no_wrap(
                t.text.clone(),
                FontId::proportional(size),
                base.gamma_multiply(alpha),
            );
            // the insertion point is the text's lower left corner
            let angle = -((t.rotation + u.rotation).to_radians() as f32);
            let up = Vec2::new(angle.sin(), -angle.cos()) * -galley.size().y;
            painter.add(
                egui::epaint::TextShape::new(at + up, galley, base.gamma_multiply(alpha))
                    .with_angle(angle),
            );
        }
    }
}

/// Draws a grid curve (an orthogonal axis across the whole view).
fn draw_grid_curve(painter: &egui::Painter, sc: &Screen, c: &GridCurve, stroke: Stroke) {
    let pts: Vec<Pos2> = match c.points() {
        Some(p) => p.iter().map(|p| sc.pos(*p)).collect(),
        None => {
            let GridCurve::Line { point, dir, .. } = *c else {
                return;
            };
            let far = (sc.rect.width() + sc.rect.height()) as f64 / sc.cam.scale;
            let mid = sc.view(sc.rect.center());
            let t = (mid[0] - point[0]) * dir[0] + (mid[1] - point[1]) * dir[1];
            [t - far, t + far]
                .iter()
                .map(|t| sc.pos(c.at(*t)))
                .collect()
        }
    };
    painter.add(Shape::line(pts, stroke));
}

/// The grid line within 6 px of `p`, the nearest one.
fn grid_hit(model: &Model, sc: &Screen, p: Pos2) -> Option<Id> {
    model
        .grids
        .values()
        .map(|g| {
            let c = g.curve();
            let d = match c.points() {
                Some(pts) => pts
                    .windows(2)
                    .map(|w| seg_dist(p, sc.pos(w[0]), sc.pos(w[1])))
                    .fold(f32::INFINITY, f32::min),
                None => {
                    let v = sc.view(p);
                    let GridCurve::Line { point, dir, .. } = c else {
                        return (g.id, f32::INFINITY);
                    };
                    let off = ((v[0] - point[0]) * dir[1] - (v[1] - point[1]) * dir[0]).abs();
                    (off * sc.cam.scale) as f32
                }
            };
            (g.id, d)
        })
        .filter(|(_, d)| *d < 6.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

/// Distance (px) from `p` to the nearest visible line of a reference drawing.
fn underlay_distance(sc: &Screen, u: &Underlay, p: Pos2) -> f32 {
    let mut best = f32::INFINITY;
    for pl in u.model_polylines() {
        for w in pl.windows(2) {
            best = best.min(seg_dist(p, sc.pos(w[0]), sc.pos(w[1])));
        }
    }
    best
}

/// Extent of the reference drawings of a plan (m).
fn underlays_extent(model: &Model, kind: ViewKind) -> Option<([f64; 2], [f64; 2])> {
    plan_underlays(model, kind)
        .into_iter()
        .filter_map(|u| u.extent())
        .reduce(|a, b| {
            (
                [a.0[0].min(b.0[0]), a.0[1].min(b.0[1])],
                [a.1[0].max(b.1[0]), a.1[1].max(b.1[1])],
            )
        })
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

/// A grid bubble ringed in the line's colour.
fn bubble_in(painter: &egui::Painter, c: Pos2, name: &str, ring: Color32) {
    painter.circle(c, 11.0, BG_2D, Stroke::new(1.3, ring));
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

/// A member's colour in the wireframe: faint under its deformed shape.
fn stick_color(e: &Element, scene: &Scene2D) -> Color32 {
    if scene.selection.contains(&e.id) {
        return SELECTED;
    }
    if scene.errors.contains(&e.id) {
        return ERROR_EDGE;
    }
    let c = match scene.color {
        ColorMode::Utilization => member_color(e, scene),
        ColorMode::Material => STICK,
    };
    if scene.deformed.is_some() {
        c.gamma_multiply(0.4)
    } else {
        c
    }
}

/// The loads on the members and joints of the view, at a fixed size on the screen. What acts
/// square to the view (gravity in a plan) is written without an arrow.
fn loads_2d(painter: &egui::Painter, sc: &Screen, frame: Frame, its: &[Item], scene: &Scene2D) {
    use app_api::core_bim::MemberLoadKind as K;
    const ARROW: f32 = 26.0;
    let model = scene.model;
    let case_color = |case: &str| match case {
        "G" => LOAD_DEAD,
        "Q" => LOAD_LIVE,
        _ => LOAD_OTHER,
    };
    // a world direction on the screen; `None` when it is nearly square to the view
    let on_screen = |u: [f64; 3]| -> Option<Vec2> {
        let v = frame.to_view(u);
        (v[0].hypot(v[1]) > 0.2).then(|| Vec2::new(v[0] as f32, -v[1] as f32).normalized())
    };
    // the turn of a moment as seen in the view: 1 counter-clockwise, −1 clockwise, 0 none
    let turn = |m: [f64; 3]| -> f32 {
        let towards = match frame {
            Frame::Plan { .. } => m[2],
            Frame::Elev {
                dir: GridDirection::X,
                ..
            } => m[0],
            Frame::Elev {
                dir: GridDirection::Y,
                ..
            } => -m[1],
        };
        if towards.abs() > 0.2 * (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt() {
            towards.signum() as f32
        } else {
            0.0
        }
    };
    let arc = |c: Pos2, turn: f32, s: Stroke| {
        let pts: Vec<Pos2> = (0..=18)
            .map(|k| {
                let t = turn * (k as f32 / 18.0 * 1.5 * std::f32::consts::PI);
                c + Vec2::new(t.cos(), -t.sin()) * 13.0
            })
            .collect();
        let v = (pts[18] - pts[16]).normalized() * 10.0;
        painter.arrow(pts[18] - v * 0.5, v, s);
        painter.add(Shape::line(pts, s));
    };
    // beside the arrows' tails, on the side they come from
    let text = |p: Pos2, away: Vec2, label: String, col: Color32| {
        let g = painter.layout_no_wrap(label, FontId::proportional(11.0), col);
        let half = g.size() / 2.0;
        let c = p + away * (half.x * away.x.abs() + half.y * away.y.abs() + 4.0);
        painter.galley(c - half, g, col);
    };
    let up = Vec2::new(0.0, -1.0);
    // the loads of one member stack up, so that they do not cover one another
    let mut stacked: HashMap<Id, f32> = HashMap::new();
    let shown: BTreeSet<Id> = its
        .iter()
        .filter_map(|it| match it {
            Item::Band { e, .. } => Some(e.id),
            _ => None,
        })
        .collect();
    for l in model.member_loads.values() {
        let Some(e) = model
            .elements
            .get(&l.element)
            .filter(|e| shown.contains(&e.id))
        else {
            continue;
        };
        let (Some((i, j)), Some(axes)) = (app_api::member_ends(e), app_api::element_axes(e)) else {
            continue;
        };
        let (pa, pb) = (sc.pos(frame.to_view(p3(&i))), sc.pos(frame.to_view(p3(&j))));
        let length = i.distance(&j).max(1e-9);
        let at = |x: f64| pa.lerp(pb, (x / length).clamp(0.0, 1.0) as f32);
        let col = case_color(&l.case);
        let s = Stroke::new(1.3, col);
        let unit = l.direction.unit(&axes);
        let dir = on_screen(unit);
        let label = |v: String| format!("{} {v}", l.case);
        match l.kind {
            K::Point => {
                let p = at(l.a.unwrap_or(0.0));
                let value = label(scene.fmt.quantity(Quantity::Force, l.q.abs()));
                match dir.map(|d| d * l.q.signum() as f32) {
                    Some(d) => {
                        painter.arrow(p - d * 40.0, d * 40.0, Stroke::new(2.0, col));
                        text(p - d * 40.0, -d, value, col);
                    }
                    None => text(p, up, value, col),
                }
            }
            K::Moment => {
                let p = at(l.a.unwrap_or(0.0));
                let turn = turn(unit.map(|u| u * l.q));
                if turn != 0.0 {
                    arc(p, turn, s);
                }
                let value = label(scene.fmt.quantity(Quantity::Moment, l.q.abs()));
                text(p + up * 13.0, up, value, col);
            }
            K::Uniform | K::Trapezoidal => {
                let (x0, x1) = l.span(length).unwrap_or((0.0, length));
                let (x0, x1) = (x0.clamp(0.0, length), x1.clamp(0.0, length));
                let (q1, q2) = l.values();
                let qmax = q1.abs().max(q2.abs());
                if x1 <= x0 || qmax <= 0.0 {
                    continue;
                }
                let q_text = |q: f64| scene.fmt.quantity(Quantity::LinearLoad, q);
                let value = label(if q1 == q2 {
                    q_text(q1)
                } else {
                    format!("{} → {}", q_text(q1), q_text(q2))
                });
                let Some(d) = dir else {
                    text(at((x0 + x1) / 2.0), up, value, col);
                    continue;
                };
                let base = stacked.entry(e.id).or_insert(0.0);
                let px = at(x0).distance(at(x1));
                let n = ((px / 30.0).round() as usize).clamp(2, 40);
                let mut tails = vec![];
                for k in 0..=n {
                    let t = k as f64 / n as f64;
                    let q = q1 + (q2 - q1) * t;
                    let d = d * q.signum() as f32;
                    let head = at(x0 + (x1 - x0) * t) - d * *base;
                    let long = ARROW * (q.abs() / qmax) as f32;
                    if long > 4.0 {
                        painter.arrow(head - d * long, d * long, s);
                    }
                    tails.push(head - d * long);
                }
                let side = -d * (q1 + q2).signum() as f32;
                text(tails[n / 2], side, value, col);
                painter.add(Shape::line(tails, s));
                *base += ARROW + 18.0;
            }
            K::Temperature => text(at(length / 2.0), up, format!("{} ΔT", l.case), col),
        }
    }
    for l in model.nodal_loads.values() {
        let at = p3(&l.position);
        if frame.off_plane(at) > TOL {
            continue;
        }
        let p = sc.pos(frame.to_view(at));
        let col = case_color(&l.case);
        let size = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let (f, m) = (size(l.force), size(l.moment));
        if m > 0.0 {
            let turn = turn(l.moment);
            if turn != 0.0 {
                arc(p, turn, Stroke::new(1.5, col));
            }
            let value = format!("{} {}", l.case, scene.fmt.quantity(Quantity::Moment, m));
            text(p - up * 13.0, -up, value, col);
        }
        if f > 0.0 {
            let value = format!("{} {}", l.case, scene.fmt.quantity(Quantity::Force, f));
            match on_screen(l.force.map(|v| v / f)) {
                Some(d) => {
                    painter.arrow(p - d * 44.0, d * 40.0, Stroke::new(2.0, col));
                    // a level force runs along its level's line: the value goes under it
                    let under = if d.y.abs() < 0.1 { 10.0 } else { 0.0 };
                    text(p - d * 44.0 - up * under, -d, value, col);
                }
                None => text(p, Vec2::new(0.7, -0.7), value, col),
            }
        }
    }
}

pub(crate) fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// The member under `p`, the nearest one within reach. Each hit is an element and its axis on
/// the screen (one point for a column in a plan).
fn element_hit(hits: &[(Id, Pos2, Pos2)], p: Pos2) -> Option<Id> {
    hits.iter()
        .map(|(id, a, b)| {
            let d = if a == b {
                (a.distance(p) - 6.0).max(0.0)
            } else {
                seg_dist(p, *a, *b)
            };
            (*id, d)
        })
        .filter(|(_, d)| *d < 9.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|x| x.0)
}

/// Draws a 2D view and handles navigation, selection and placement clicks.
pub fn show(ui: &mut Ui, cam: &mut Cam2D, scene: &Scene2D) -> Output2D {
    let mut out = Output2D::default();
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let model = scene.model;
    let (Some(frame), Some(view)) = (Frame::of(model, scene.kind), annot2d::view_ref(scene.kind))
    else {
        return out;
    };
    // an element with a tag has no automatic label
    let tagged = scene.full.tagged_in(view);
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
    if resp.double_clicked() && scene.note.is_none() {
        out.fit_requested = true;
    }
    let sc = Screen {
        rect,
        cam: cam.clone(),
    };
    painter.rect_filled(rect, 0.0, BG_2D);

    // ---- reference drawings of the level (plans), under everything; the selected one in
    // the selection colour, the one being dragged where it goes
    let underlays = plan_underlays(model, scene.kind);
    let dragging_underlay = match cam.drag.as_ref().map(|d| &d.moving) {
        Some(Moving::Underlay(id)) => Some(*id),
        _ => None,
    };
    for u in &underlays {
        let selected = scene.underlay == Some(u.id) || scene.align.is_some_and(|a| a.0 == u.id);
        if dragging_underlay == Some(u.id) {
            draw_underlay(
                &painter,
                &sc,
                u,
                [0.0, 0.0],
                Some(UNDERLAY.gamma_multiply(0.4)),
            );
        } else {
            draw_underlay(&painter, &sc, u, [0.0, 0.0], selected.then_some(SELECTED));
        }
    }

    let (min, max) = extent(model, frame).unwrap_or(([-5.0, -5.0], [5.0, 5.0]));
    let margin = 1.5;
    let font = FontId::proportional(11.0);

    // ---- grid lines with bubbles and spacing
    // each line in its own colour and line type
    let styled = |g: &GridLine, pts: &[Pos2]| {
        let c = crate::gridstyle::color(&g.look, GRID);
        crate::gridstyle::draw(&painter, pts, c, 1.0, g.look.pattern);
        c
    };
    match frame {
        Frame::Plan { z } => {
            // only the lines that show on this level
            let on = |g: &&GridLine| model.grid_shows_at(g, z);
            let xs: Vec<&GridLine> = model
                .grid_lines(GridDirection::X)
                .into_iter()
                .filter(on)
                .collect();
            let ys: Vec<&GridLine> = model
                .grid_lines(GridDirection::Y)
                .into_iter()
                .filter(on)
                .collect();
            for g in &xs {
                let a = sc.pos([g.offset, min[1] - margin]);
                let b = sc.pos([g.offset, max[1] + margin]);
                let c = styled(g, &[a, b]);
                bubble_in(&painter, b - Vec2::new(0.0, 13.0), &g.name, c);
                bubble_in(&painter, a + Vec2::new(0.0, 13.0), &g.name, c);
            }
            for g in &ys {
                let a = sc.pos([min[0] - margin, g.offset]);
                let b = sc.pos([max[0] + margin, g.offset]);
                let c = styled(g, &[a, b]);
                bubble_in(&painter, a - Vec2::new(13.0, 0.0), &g.name, c);
                bubble_in(&painter, b + Vec2::new(13.0, 0.0), &g.name, c);
            }
            spacing(&painter, &sc, scene.fmt, &xs, true, max[1] + margin, &font);
            spacing(&painter, &sc, scene.fmt, &ys, false, min[0] - margin, &font);
            // free lines and arcs, a bubble past the end
            for g in model
                .grids
                .values()
                .filter(|g| g.shape.is_some() && model.grid_shows_at(g, z))
            {
                let Some(pts) = g.curve().points() else {
                    continue;
                };
                let screen: Vec<Pos2> = pts.iter().map(|p| sc.pos(*p)).collect();
                let c = styled(g, &screen);
                let (end, prev) = (screen[screen.len() - 1], screen[screen.len() - 2]);
                let dir = (end - prev).normalized();
                bubble_in(&painter, end + dir * 13.0, &g.name, c);
            }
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
                // between its levels, when it has them
                let (lo, hi) = model.grid_span(g);
                let (z0, z1) = (
                    if lo.is_finite() {
                        (lo - margin * 0.5).max(bottom)
                    } else {
                        bottom
                    },
                    if hi.is_finite() {
                        (hi + margin).min(top)
                    } else {
                        top
                    },
                );
                if z1 <= z0 {
                    continue;
                }
                let a = sc.pos([g.offset, z0]);
                let b = sc.pos([g.offset, z1]);
                let c = styled(g, &[a, b]);
                bubble_in(&painter, b - Vec2::new(0.0, 13.0), &g.name, c);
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
            if !tagged.contains(&e.id) {
                painter.text(
                    pts[0] + Vec2::new(4.0, -4.0),
                    Align2::LEFT_BOTTOM,
                    e.label(),
                    font.clone(),
                    color,
                );
            }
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
            if !tagged.contains(&e.id) {
                painter.text(
                    c.to_pos2(),
                    Align2::CENTER_CENTER,
                    format!("{} h={:.0}", e.label(), thickness * 100.0),
                    font.clone(),
                    color,
                );
            }
        }
    }

    // ---- roofs of this level (plans): dashed outline, its mark and slope
    if let (Frame::Plan { z }, ViewKind::Plan(lid)) = (frame, scene.kind) {
        for e in model.elements.values() {
            let app_api::core_bim::ElementKind::Roof { outline, .. } = &e.kind else {
                continue;
            };
            if e.level != Some(lid) {
                continue;
            }
            let pts: Vec<Pos2> = outline
                .iter()
                .map(|p| sc.pos(frame.to_view([p.x, p.y, z])))
                .collect();
            if pts.len() < 3 {
                continue;
            }
            let color = if scene.selection.contains(&e.id) {
                SELECTED
            } else {
                ROOF_2D
            };
            let mut ring = pts.clone();
            ring.push(pts[0]);
            painter.extend(Shape::dashed_line(&ring, Stroke::new(1.4, color), 8.0, 4.0));
            let c = pts.iter().fold(Vec2::ZERO, |s, p| s + p.to_vec2()) / pts.len() as f32;
            let slope = app_api::core_bim::RoofPlane::of(outline)
                .map(|pl| format!(" · {:.0}%", pl.gx.hypot(pl.gy) * 100.0))
                .unwrap_or_default();
            if !tagged.contains(&e.id) {
                painter.text(
                    c.to_pos2(),
                    Align2::CENTER_CENTER,
                    format!("{}{slope}", e.label()),
                    font.clone(),
                    color,
                );
            }
        }
    }

    // ---- members
    let its = items(model, frame);
    let mut hits: Vec<(Id, Pos2, Pos2)> = vec![];
    if scene.wireframe && matches!(frame, Frame::Elev { .. }) {
        for (at, kind) in crate::stick::supports(model, scene.pinned) {
            if frame.off_plane(at) < TOL {
                crate::stick::draw_support_2d(&painter, sc.pos(frame.to_view(at)), kind);
            }
        }
    }
    for it in &its {
        match it {
            Item::Band { e, a, b, .. } if scene.wireframe => {
                let (pa, pb) = (sc.pos(*a), sc.pos(*b));
                painter.line_segment([pa, pb], Stroke::new(3.0, stick_color(e, scene)));
                let dir = (pb - pa).normalized();
                let rel = e.releases();
                for (end, p, d) in [(rel.start, pa, dir), (rel.end, pb, -dir)] {
                    if !end.is_rigid() {
                        painter.circle(p + d * 9.0, 4.0, BG_2D, Stroke::new(1.5, INK));
                    }
                }
                if let Some(name) = e.name.as_ref().filter(|_| !tagged.contains(&e.id)) {
                    // under beams and right of columns: the loads come from the other side
                    let mut n = Vec2::new(-dir.y, dir.x);
                    if n.y < -0.1 || (n.y.abs() <= 0.1 && n.x < 0.0) {
                        n = -n;
                    }
                    painter.text(
                        pa.lerp(pb, 0.5) + n * 12.0,
                        Align2::CENTER_CENTER,
                        name,
                        font.clone(),
                        INK,
                    );
                }
                hits.push((e.id, pa, pb));
            }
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
                if let Some(name) = e.name.as_ref().filter(|_| !tagged.contains(&e.id)) {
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
                if let Some(name) = e.name.as_ref().filter(|_| !tagged.contains(&e.id)) {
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

    if scene.wireframe {
        for it in &its {
            if let Item::Band { a, b, .. } = it {
                for p in [a, b] {
                    painter.circle_filled(sc.pos(*p), 4.0, JOINT);
                }
            }
        }
        if scene.loads {
            loads_2d(&painter, &sc, frame, &its, scene);
        }
    }
    if let Some(d) = scene.deformed {
        let lines = crate::stick::draw_deformed(
            &painter,
            &|p| Some(sc.pos(frame.to_view(p))),
            model,
            d,
            its.iter().filter_map(|it| match it {
                Item::Band { e, .. } => Some(e.id),
                _ => None,
            }),
            &|id| {
                if scene.selection.contains(&id) {
                    SELECTED
                } else {
                    DEFORMED
                }
            },
            scene.fmt,
        );
        // the deformed line of a member picks it too
        for (id, line) in lines {
            hits.extend(line.windows(2).map(|w| (id, w[0], w[1])));
        }
    }
    diagrams_2d(&painter, &sc, &its, scene);

    // ---- annotations: the selected one in the selection colour, loose ones in the warning
    // one; the tags of hidden elements are hidden with them
    let value = |v: f64| app_api::annotations::dimension_text(scene.fmt, v);
    let notes: Vec<(&Annotation, Layout)> = scene
        .full
        .annotations_in(view)
        .filter(|a| match &a.kind {
            AnnotationKind::Tag { element, .. } => {
                model.elements.contains_key(element) || !scene.full.elements.contains_key(element)
            }
            _ => true,
        })
        .filter_map(|a| {
            Some((
                a,
                layout(scene.full, a, scene.full.view_scale(a.view), &value)?,
            ))
        })
        .collect();
    let dragged_note = match cam.drag.as_ref().map(|d| &d.moving) {
        Some(Moving::Note(id, _)) => Some(*id),
        _ => None,
    };
    for (a, l) in &notes {
        let mut color = if scene.annotation == Some(a.id) {
            SELECTED
        } else if a.state(scene.full) == AnnotationState::Loose {
            NOTE_LOOSE
        } else {
            NOTE
        };
        if dragged_note == Some(a.id) {
            color = color.gamma_multiply(0.4);
        }
        annot2d::draw(&painter, &sc, l, color);
    }
    let note_at = |p: Pos2| -> Option<&Annotation> {
        notes
            .iter()
            .map(|(a, l)| (*a, annot2d::distance(&sc, l, p)))
            .filter(|(_, d)| *d < 5.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|x| x.0)
    };
    if resp.double_clicked()
        && scene.note.is_none()
        && scene.tool == Tool::Select
        && let Some(a) = resp.interact_pointer_pos().and_then(note_at)
    {
        out.fit_requested = false;
        if matches!(a.kind, AnnotationKind::Text { .. }) {
            out.note_edit = Some(a.id);
        }
    }

    // ---- snapping and placement
    let pointer = resp.hover_pos().or_else(|| resp.interact_pointer_pos());
    // the reference drawings' vertices and midpoints snap too (computed only under the pointer)
    let underlay_snaps: Vec<[f64; 2]> = if pointer.is_some() {
        underlays.iter().flat_map(|u| u.snap_points()).collect()
    } else {
        vec![]
    };
    let nodes = ref_nodes(model, frame);
    // the grid's crossings come first: within reach they win over any nearer point
    let node_at = |p: Pos2| -> Option<&([f64; 2], String)> {
        nodes
            .iter()
            .map(|n| (n, sc.pos(n.0).distance(p)))
            .filter(|(_, d)| *d < crate::gridstyle::NODE_SNAP_PX)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(n, _)| n)
    };
    let snap_at = |p: Pos2| -> [f64; 2] {
        if let Some(n) = node_at(p) {
            return n.0;
        }
        let near = snap_points(model, frame)
            .into_iter()
            .chain(underlay_snaps.iter().copied())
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
    let snapped_node: Option<&String> = pointer.and_then(node_at).map(|n| &n.1);
    if let Some(v) = snapped {
        out.hover = Some(frame.to_world(v));
    }
    // ---- the grid's crossings are reference points: shown while placing columns or beams,
    // or while a grid tool is on (plans)
    let plan = matches!(frame, Frame::Plan { .. });
    let placing_grid =
        plan && matches!(
            scene.tool,
            Tool::Place(MemberKind::Column | MemberKind::Beam)
        ) && scene.align.is_none()
            && scene.grid_tool.is_none();
    // every placing tool shows them, in plans and elevations alike
    let picks_points = scene
        .note
        .is_some_and(|n| !n.element && n.tool != NoteTool::Text);
    if matches!(scene.tool, Tool::Place(_)) || (plan && scene.grid_tool.is_some()) || picks_points {
        for n in &nodes {
            painter.circle_stroke(sc.pos(n.0), 3.5, Stroke::new(1.2, GRID));
        }
    }
    // ---- grid tools: the base line, the points picked and the line the next click makes
    if let Some(gt) = scene.grid_tool
        && plan
    {
        let needs_line = matches!(gt.tool, GridTool::Parallel | GridTool::Perpendicular);
        if let Some(id) = gt.line
            && let Some(g) = model.grids.get(&id)
        {
            draw_grid_curve(&painter, &sc, &g.curve(), Stroke::new(2.0, SELECTED));
        } else if needs_line
            && let Some(p) = pointer
            && let Some(id) = grid_hit(model, &sc, p)
        {
            draw_grid_curve(
                &painter,
                &sc,
                &model.grids[&id].curve(),
                Stroke::new(2.0, SNAP),
            );
        }
        for p in gt.points {
            painter.circle_stroke(sc.pos(*p), 5.0, Stroke::new(1.5, SELECTED));
        }
        if let Some(v) = snapped {
            let c = sc.pos(v);
            painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
            if let Some(made) = grid_tool_result(model, gt.tool, gt.points, gt.line, v) {
                let curve = match made {
                    GridMade::Shape(s) => s.curve(),
                    GridMade::Axis(d, offset) => GridLine {
                        id: Id::new(),
                        name: String::new(),
                        direction: d,
                        offset,
                        shape: None,
                        look: Default::default(),
                    }
                    .curve(),
                };
                draw_grid_curve(&painter, &sc, &curve, Stroke::new(1.5, SNAP));
            }
        }
        if resp.clicked_by(PointerButton::Primary)
            && let (Some(v), Some(p)) = (snapped, resp.interact_pointer_pos())
        {
            out.grid_pick = Some(GridPick {
                point: v,
                line: grid_hit(model, &sc, p),
            });
        }
    }
    // ---- placing on the grid: a window catches the crossings inside it; with the beam tool,
    // Ctrl+click on a grid line runs beams all along it
    if placing_grid {
        if resp.drag_started_by(PointerButton::Primary) {
            cam.window = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| resp.interact_pointer_pos());
        }
        if let (Some(a), Some(b)) = (cam.window, pointer) {
            let r = Rect::from_two_pos(a, b);
            painter.rect_filled(r, 0.0, SNAP.gamma_multiply(0.08));
            painter.rect_stroke(r, 0.0, Stroke::new(1.0, SNAP), egui::StrokeKind::Inside);
            for n in nodes_in(model, frame) {
                let c = sc.pos(n.at);
                if r.contains(c) {
                    painter.circle_filled(c, 4.0, SNAP);
                }
            }
        }
        if resp.drag_stopped()
            && let Some(a) = cam.window.take()
            && let Some(b) = pointer
        {
            let r = Rect::from_two_pos(a, b);
            out.grid_window = Some(
                nodes_in(model, frame)
                    .into_iter()
                    .map(|n| n.at)
                    .filter(|p| r.contains(sc.pos(*p)))
                    .collect(),
            );
        }
        if scene.tool == Tool::Place(MemberKind::Beam)
            && resp.clicked_by(PointerButton::Primary)
            && ui.input(|i| i.modifiers.command)
            && let Some(p) = resp.interact_pointer_pos()
        {
            out.grid_line = grid_hit(model, &sc, p);
        }
    }
    // ---- annotation tools
    if scene.note.is_none_or(|n| n.tool != NoteTool::Text) {
        cam.leader = None;
    }
    if let (Some(note), Some(p)) = (scene.note, pointer) {
        let clicked = resp.clicked_by(PointerButton::Primary);
        let snap = annot2d::snap(model, view, &sc, p, &underlay_snaps);
        let v = sc.view(p);
        if note.element {
            let hit = element_hit(&hits, p).or_else(|| annot2d::surface_at(model, view, v));
            if let Some(e) = hit.and_then(|id| model.elements.get(&id)) {
                if let Some(at) = tag_point(model, view, e) {
                    painter.circle_stroke(sc.pos(at), 8.0, Stroke::new(1.5, SNAP));
                }
                painter.text(
                    p + Vec2::new(12.0, -12.0),
                    Align2::LEFT_BOTTOM,
                    e.label(),
                    FontId::proportional(12.0),
                    SNAP,
                );
                if clicked {
                    out.note_pick = Some(NotePick::Element(e.id));
                }
            }
        } else {
            match (note.tool, note.points) {
                (NoteTool::Dimension, [a, b]) => {
                    // the points again, as the model has them now
                    let [pa, pb] = [a, b].map(|x| resolve_anchor(scene.full, view, x).0);
                    let direction = annot2d::direction(pa, pb, v, ui.input(|i| i.modifiers.shift));
                    let offset =
                        dimension_offset(pa, pb, direction, annot2d::on_paper(model, view, v));
                    let preview = Annotation {
                        id: Id::new(),
                        view,
                        text_height: DEFAULT_TEXT_HEIGHT,
                        kind: AnnotationKind::Dimension {
                            a: *a,
                            b: *b,
                            direction,
                            offset,
                        },
                    };
                    if let Some(l) = layout(
                        scene.full,
                        &preview,
                        scene.full.view_scale(preview.view),
                        &value,
                    ) {
                        annot2d::draw(&painter, &sc, &l, SNAP);
                    }
                    annot2d::draw_grips(&painter, &sc, &[pa, pb]);
                    if clicked {
                        out.note_pick = Some(NotePick::Line { direction, offset });
                    }
                }
                (NoteTool::Text, _) => {
                    if resp.drag_started_by(PointerButton::Primary) {
                        let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(p);
                        cam.leader =
                            Some(annot2d::snap(model, view, &sc, press, &underlay_snaps).anchor);
                    }
                    match &cam.leader {
                        Some(a) => annot2d::dashed(&painter, sc.pos(a.at), p),
                        None => annot2d::snap_mark(&painter, sc.pos(snap.anchor.at), &snap),
                    }
                    if clicked || (resp.drag_stopped() && cam.leader.is_some()) {
                        out.note_pick = Some(NotePick::Text {
                            at: annot2d::on_paper(model, view, v),
                            leader: cam.leader.take(),
                        });
                    }
                }
                (_, points) => {
                    let c = sc.pos(snap.anchor.at);
                    annot2d::snap_mark(&painter, c, &snap);
                    let first = points
                        .first()
                        .map(|a| resolve_anchor(scene.full, view, a).0);
                    if let Some(a) = first {
                        annot2d::draw_grips(&painter, &sc, &[a]);
                        annot2d::dashed(&painter, sc.pos(a), c);
                    }
                    // a second click on the same place measures nothing
                    let apart = first.is_none_or(|a| {
                        (a[0] - snap.anchor.at[0]).hypot(a[1] - snap.anchor.at[1]) >= MIN_DIMENSION
                    });
                    if clicked && apart {
                        out.note_pick = Some(NotePick::Point(snap.anchor));
                    }
                }
            }
        }
    }
    // ---- direct editing: grips on the selection, drag a grip or a member
    // ---- align tool: clicks pick from → to pairs (snapped); arrows show the pairs so far
    if let Some((_, picked)) = scene.align {
        let pts: Vec<Pos2> = picked.iter().map(|p| sc.pos(*p)).collect();
        for pair in pts.chunks(2) {
            painter.circle_stroke(pair[0], 5.0, Stroke::new(1.5, SELECTED));
            if let Some(to) = pair.get(1) {
                painter.arrow(pair[0], *to - pair[0], Stroke::new(1.5, SNAP));
                painter.circle_filled(*to, 3.5, SNAP);
            }
        }
        if let Some(v) = snapped {
            let c = sc.pos(v);
            painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
            if pts.len() % 2 == 1 {
                let from = pts[pts.len() - 1];
                painter.extend(Shape::dashed_line(
                    &[from, c],
                    Stroke::new(1.5, SNAP),
                    6.0,
                    4.0,
                ));
            }
        }
        if resp.clicked_by(PointerButton::Primary) {
            out.align_point = snapped;
        }
    }
    if scene.tool == Tool::Select
        && scene.align.is_none()
        && scene.grid_tool.is_none()
        && scene.note.is_none()
    {
        let alone = ui.input(|i| i.modifiers.alt);
        let gs = grips(model, frame, &its, scene.selection, alone);
        for (p, _) in &gs {
            let r = Rect::from_center_size(sc.pos(*p), Vec2::splat(8.0));
            painter.rect_filled(r, 1.0, SNAP);
            painter.rect_stroke(r, 1.0, Stroke::new(1.0, OUTLINE), egui::StrokeKind::Outside);
        }
        // the points of the annotation selected, when it is in this view
        let note_grips = notes
            .iter()
            .find(|(a, _)| scene.annotation == Some(a.id))
            .map(|(a, _)| (a.id, annot2d::grips(scene.full, a)))
            .filter(|_| dragged_note.is_none());
        if let Some((_, points)) = &note_grips {
            annot2d::draw_grips(&painter, &sc, points);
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
            } else if let Some((id, part)) = note_grips
                .and_then(|(id, points)| {
                    let i = points
                        .iter()
                        .position(|p| sc.pos(*p).distance(press) < 8.0)?;
                    Some((id, NotePart::Point(i)))
                })
                .or_else(|| note_at(press).map(|a| (a.id, NotePart::Body)))
            {
                if scene.annotation != Some(id) {
                    out.note_clicked = Some(id);
                }
                let at = sc.view(press);
                cam.drag = Some(Drag {
                    moving: Moving::Note(id, part),
                    anchor: at,
                    current: at,
                });
            } else if let Some(id) = element_hit(&hits, press) {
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
            } else if let Some(u) = underlays
                .iter()
                .find(|u| scene.underlay == Some(u.id) && !u.locked)
                && underlay_distance(&sc, u, press) < 8.0
            {
                // the selected drawing, grabbed on one of its lines
                cam.drag = Some(Drag {
                    moving: Moving::Underlay(u.id),
                    anchor: at,
                    current: at,
                });
            }
        }
        if let (Some(drag), Some(at), Some(p)) = (cam.drag.as_mut(), snapped, pointer) {
            drag.current = match drag.moving {
                Moving::Note(..) => sc.view(p),
                _ => at,
            };
        }
        // an annotation where the drag would leave it
        let moved_note = cam.drag.as_ref().and_then(|drag| {
            let Moving::Note(id, part) = drag.moving else {
                return None;
            };
            let before = scene.full.annotations.get(&id)?;
            let p = sc.pos(drag.current);
            let snap = annot2d::snap(model, view, &sc, p, &underlay_snaps);
            let (from, to) = (drag.anchor, drag.current);
            let after = annot2d::dragged(scene.full, before, part, from, to, &snap.anchor);
            if let Some(l) = layout(
                scene.full,
                &after,
                scene.full.view_scale(after.view),
                &value,
            ) {
                annot2d::draw(&painter, &sc, &l, SNAP);
            }
            if matches!(part, NotePart::Point(_)) {
                annot2d::snap_mark(&painter, sc.pos(snap.anchor.at), &snap);
            }
            annot2d::edit(before, &after)
        });
        if let Some(drag) = &cam.drag
            && let Moving::Underlay(id) = drag.moving
            && let Some(u) = underlays.iter().find(|u| u.id == id)
        {
            let delta = [
                drag.current[0] - drag.anchor[0],
                drag.current[1] - drag.anchor[1],
            ];
            draw_underlay(&painter, &sc, u, delta, Some(SNAP));
        }
        if let Some(drag) = &cam.drag
            && !matches!(drag.moving, Moving::Note(..))
        {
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
            if let Moving::Note(..) = drag.moving {
                out.note_moved = moved_note;
            } else if let Moving::Underlay(id) = drag.moving {
                if let Some(u) = model.underlays.get(&id) {
                    out.underlay_moved = Some((
                        id,
                        [
                            u.offset[0] + drag.current[0] - drag.anchor[0],
                            u.offset[1] + drag.current[1] - drag.anchor[1],
                        ],
                    ));
                }
            } else {
                out.edit = Some(dragged_axes(model, frame, &drag));
            }
        }
    }

    if let Tool::Place(kind) = scene.tool {
        if let Some(v) = snapped {
            let c = sc.pos(v);
            if let Some(name) = snapped_node {
                node_mark(&painter, c, name);
            } else {
                painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
                painter.line_segment(
                    [c - Vec2::new(10.0, 0.0), c + Vec2::new(10.0, 0.0)],
                    Stroke::new(1.0, SNAP),
                );
                painter.line_segment(
                    [c - Vec2::new(0.0, 10.0), c + Vec2::new(0.0, 10.0)],
                    Stroke::new(1.0, SNAP),
                );
            }
            if let Some(pts) = scene.roof {
                roof_outline_preview(
                    &painter,
                    &|p| Some(sc.pos(frame.to_view(p))),
                    pts,
                    Some(frame.to_world(v)),
                );
            }
            if let Some((pattern, pts)) = scene.brace {
                crate::bracing::draw_preview(
                    &painter,
                    &|p| Some(sc.pos(frame.to_view(p))),
                    pattern,
                    pts,
                    Some(frame.to_world(v)),
                    SNAP,
                );
            } else if let Some(start) = scene.pending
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
        if resp.clicked_by(PointerButton::Primary)
            && out.grid_line.is_none()
            && !(placing_grid && ui.input(|i| i.modifiers.command))
        {
            out.point = snapped.map(|v| frame.to_world(v));
        }
    }
    let secondary = resp.clicked_by(PointerButton::Secondary);
    if ((resp.clicked_by(PointerButton::Primary)
        && !matches!(scene.tool, Tool::Place(_))
        && scene.align.is_none()
        && scene.grid_tool.is_none()
        && scene.note.is_none())
        || secondary)
        && out.clicked.is_none()
        && let Some(p) = resp.interact_pointer_pos()
    {
        // annotations lie over the elements
        let note = note_at(p).map(|a| a.id);
        let best = element_hit(&hits, p).filter(|_| note.is_none());
        if secondary {
            out.context = Some(best);
            out.note_context = note;
        } else if note.is_some() {
            out.note_clicked = note;
        } else {
            out.clicked = Some(best);
            // no element there: an unlocked reference drawing whose line is under the pointer
            if best.is_none() {
                out.underlay_clicked = underlays
                    .iter()
                    .filter(|u| !u.locked)
                    .map(|u| (u.id, underlay_distance(&sc, u, p)))
                    .filter(|(_, d)| *d < 6.0)
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|x| x.0);
            }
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

/// The target of a grid crossing the pointer has snapped to, unlike the ordinary snap's
/// circle: a diamond with a dot, crosshairs reaching past it and the crossing's name ("2/B").
pub(crate) fn node_mark(painter: &egui::Painter, c: Pos2, name: &str) {
    let ink = NODE_TARGET;
    let r = 9.0;
    let diamond = vec![
        c + Vec2::new(0.0, -r),
        c + Vec2::new(r, 0.0),
        c + Vec2::new(0.0, r),
        c + Vec2::new(-r, 0.0),
    ];
    painter.add(egui::Shape::convex_polygon(
        diamond,
        ink.gamma_multiply(0.18),
        Stroke::new(2.0, ink),
    ));
    painter.circle_filled(c, 2.5, ink);
    let thin = Stroke::new(1.2, ink);
    for d in [Vec2::X, -Vec2::X, Vec2::Y, -Vec2::Y] {
        painter.line_segment([c + d * (r + 3.0), c + d * (r + 11.0)], thin);
    }
    let g = painter.layout_no_wrap(name.to_string(), FontId::proportional(12.0), Color32::BLACK);
    let b = Rect::from_min_size(c + Vec2::new(14.0, -30.0), g.size() + Vec2::new(10.0, 4.0));
    painter.rect_filled(b, 3.0, ink);
    painter.galley(b.min + Vec2::new(5.0, 2.0), g, Color32::BLACK);
}

/// The roof tool's outline so far: its sides, the first corner marked (a click on it closes
/// the outline) and, dashed, the side that would close it from the pointer.
pub(crate) fn roof_outline_preview(
    painter: &egui::Painter,
    to_screen: &dyn Fn([f64; 3]) -> Option<Pos2>,
    pts: &[[f64; 3]],
    hover: Option<[f64; 3]>,
) {
    let screen: Vec<Pos2> = pts.iter().filter_map(|p| to_screen(*p)).collect();
    if screen.len() != pts.len() {
        return;
    }
    let stroke = Stroke::new(2.0, SNAP);
    for w in screen.windows(2) {
        painter.line_segment([w[0], w[1]], stroke);
    }
    for c in &screen {
        painter.circle_filled(*c, 3.0, SNAP);
    }
    if let Some(first) = screen.first() {
        painter.circle_stroke(*first, 7.0, Stroke::new(1.5, SNAP));
        if screen.len() >= 2
            && let Some(h) = hover.and_then(to_screen)
        {
            painter.extend(Shape::dashed_line(
                &[h, *first],
                Stroke::new(1.0, SNAP),
                6.0,
                4.0,
            ));
        }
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
