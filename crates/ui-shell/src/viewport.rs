//! 3D viewport drawn with egui's `Painter`.
//!
//! Members become solids extruded along their axis (I-shape for catalog steel, rectangle
//! for concrete), sorted by depth (painter's algorithm). This is enough for frame models
//! with thousands of members; a dedicated wgpu renderer is deferred until there are
//! slabs, connections and sections (see `docs/ARCHITECTURE.md`).

use std::collections::{BTreeSet, HashMap};

use crate::theme::scene::{self, *};
use app_api::AnalysisResults;
use app_api::PropertyResolver;
use app_api::core_bim::ShapeClass;
use app_api::core_bim::{
    Element, GridDirection, Id, LimitState, MaterialFamily, MemberKind, Model, SectionProperties,
};
use app_api::i18n::{Formatter, Quantity};
use app_api::resolver::DomainResolver;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

// ------------------------------------------------------------------ vectors

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct V3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl V3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }
    fn add(self, o: V3) -> V3 {
        V3::new(self.x + o.x, self.y + o.y, self.z + o.z)
    }
    fn sub(self, o: V3) -> V3 {
        V3::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    fn mul(self, k: f64) -> V3 {
        V3::new(self.x * k, self.y * k, self.z * k)
    }
    fn dot(self, o: V3) -> f64 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn cross(self, o: V3) -> V3 {
        V3::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    fn len(self) -> f64 {
        self.dot(self).sqrt()
    }
    fn norm(self) -> V3 {
        let l = self.len();
        if l < 1e-12 { self } else { self.mul(1.0 / l) }
    }
}

const Z: V3 = V3::new(0.0, 0.0, 1.0);
const X: V3 = V3::new(1.0, 0.0, 0.0);

// ------------------------------------------------------------------ camera

/// Orbit camera (Z up), perspective.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub target: V3,
    /// Azimuth (rad) from +X.
    pub yaw: f64,
    /// Elevation (rad).
    pub pitch: f64,
    pub distance: f64,
    pub fov: f64,
    /// View being animated to: (yaw, pitch).
    pub anim: Option<(f64, f64)>,
}

impl Default for Camera {
    fn default() -> Self {
        let mut c = Self {
            target: V3::default(),
            yaw: 0.0,
            pitch: 0.0,
            distance: 20.0,
            fov: 40f64.to_radians(),
            anim: None,
        };
        (c.yaw, c.pitch) = View::Iso.angles();
        c
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Iso,
    Front,
    Side,
    Top,
}

impl View {
    /// Camera (yaw, pitch) of the view, in radians.
    pub fn angles(self) -> (f64, f64) {
        let (yaw, pitch): (f64, f64) = match self {
            View::Iso => (-55.0, 28.0),
            View::Front => (-90.0, 0.0),
            View::Side => (0.0, 0.0),
            View::Top => (-90.0, 89.0),
        };
        (yaw.to_radians(), pitch.to_radians())
    }
}

impl Camera {
    /// Turns the camera to a standard view (animated).
    pub fn set_view(&mut self, v: View) {
        self.animate_to(v.angles());
    }

    /// Starts a smooth turn to (yaw, pitch), taking the short way round.
    pub fn animate_to(&mut self, (yaw, pitch): (f64, f64)) {
        let tau = std::f64::consts::TAU;
        let d = (yaw - self.yaw).rem_euclid(tau);
        let d = if d > std::f64::consts::PI { d - tau } else { d };
        self.anim = Some((self.yaw + d, pitch));
    }

    /// Advances the animation by `dt` seconds; true while it is running.
    pub fn step(&mut self, dt: f64) -> bool {
        let Some((yaw, pitch)) = self.anim else {
            return false;
        };
        let k = 1.0 - (-dt * 14.0).exp();
        self.yaw += (yaw - self.yaw) * k;
        self.pitch += (pitch - self.pitch) * k;
        if (yaw - self.yaw).abs() < 1e-3 && (pitch - self.pitch).abs() < 1e-3 {
            (self.yaw, self.pitch) = (yaw, pitch);
            self.anim = None;
        }
        true
    }

    fn eye(&self) -> V3 {
        let (cp, sp) = (self.pitch.cos(), self.pitch.sin());
        self.target
            .add(V3::new(cp * self.yaw.cos(), cp * self.yaw.sin(), sp).mul(self.distance))
    }

    fn basis(&self) -> (V3, V3, V3) {
        let f = self.target.sub(self.eye()).norm();
        let mut r = f.cross(Z);
        if r.len() < 1e-9 {
            r = X;
        }
        let r = r.norm();
        let u = r.cross(f);
        (r, u, f)
    }

    /// Frames the box [min, max].
    pub fn fit(&mut self, min: V3, max: V3) {
        self.target = min.add(max).mul(0.5);
        let radius = (max.sub(min).len() * 0.5).max(1.0);
        self.distance = radius / (self.fov * 0.5).sin() * 1.15;
    }
}

struct Projector {
    eye: V3,
    r: V3,
    u: V3,
    f: V3,
    center: Pos2,
    scale: f64,
}

impl Projector {
    fn new(cam: &Camera, rect: Rect) -> Self {
        let (r, u, f) = cam.basis();
        Self {
            eye: cam.eye(),
            r,
            u,
            f,
            center: rect.center(),
            scale: (rect.height() as f64 * 0.5) / (cam.fov * 0.5).tan(),
        }
    }

    /// Ray (origin, unit direction) through a screen point.
    fn ray(&self, p: Pos2) -> (V3, V3) {
        let x = (p.x - self.center.x) as f64 / self.scale;
        let y = (self.center.y - p.y) as f64 / self.scale;
        (
            self.eye,
            self.f.add(self.r.mul(x)).add(self.u.mul(y)).norm(),
        )
    }

    /// Screen point and depth; `None` behind the camera.
    fn project(&self, p: V3) -> Option<(Pos2, f64)> {
        let d = p.sub(self.eye);
        let z = d.dot(self.f);
        if z < 0.05 {
            return None;
        }
        let x = d.dot(self.r) / z * self.scale;
        let y = d.dot(self.u) / z * self.scale;
        Some((
            Pos2::new(self.center.x + x as f32, self.center.y - y as f32),
            z,
        ))
    }
}

// ------------------------------------------------------------------ scene

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Material,
    Utilization,
}

/// Internal-force diagram drawn on the members (governing ULS combination).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Diagram {
    None,
    Moment,
    Shear,
    Axial,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewOptions {
    pub color: ColorMode,
    pub diagram: Diagram,
    pub show_loads: bool,
    pub show_labels: bool,
    pub show_grid: bool,
    /// Draw the model as solids with a depth buffer (each pixel shows the nearest surface)
    /// instead of sorting whole faces.
    pub solids: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            color: ColorMode::Material,
            diagram: Diagram::None,
            show_loads: true,
            show_labels: true,
            show_grid: true,
            solids: false,
        }
    }
}

pub struct Scene<'a> {
    pub model: &'a Model,
    /// The model as it would be with a proposal applied ("ghost" preview).
    pub ghost: Option<&'a Model>,
    pub utilization: &'a HashMap<Id, f64>,
    pub selection: &'a BTreeSet<Id>,
    /// Elements with consistency errors (outlined in red).
    pub errors: &'a BTreeSet<Id>,
    pub results: Option<&'a AnalysisResults>,
    pub fmt: &'a Formatter,
    /// Translated legend texts: utilization title, "not checked", diagram titles (M, V, N).
    pub legend: Legend,
    /// The placement tool, when one is active: the pointer snaps to the grid guides and a click
    /// places a member.
    pub place: Option<PlaceTool>,
    /// The depth-buffered pass is available (wgpu with a depth buffer).
    pub gpu: bool,
}

/// A placement tool in the 3D view.
pub struct PlaceTool {
    pub kind: MemberKind,
    /// First point of a two-click member (beams, braces).
    pub pending: Option<[f64; 3]>,
    /// For columns: (level elevation, base z, top z): where a click on each level puts the
    /// column, with the tool's level ties and offsets.
    pub column_spans: Vec<(f64, f64, f64)>,
}

#[derive(Default, Clone)]
pub struct Legend {
    pub utilization: String,
    pub not_checked: String,
    pub moment: String,
    pub shear: String,
    pub axial: String,
}

#[derive(Default)]
pub struct ViewportOutput {
    /// `Some(None)`: click on empty space (clears the selection).
    pub clicked: Option<Option<Id>>,
    pub fit_requested: bool,
    /// New axes from a finished grip drag (one transaction).
    pub edit: Option<Vec<crate::view2d::AxisEdit>>,
    /// Right click without dragging: the element under the pointer (`Some(None)`: empty space).
    pub context: Option<Option<Id>>,
    /// The view's response, to attach the context menu to.
    pub response: Option<egui::Response>,
    /// Placement: the snapped point under the pointer, and the one clicked.
    pub hover: Option<[f64; 3]>,
    pub point: Option<[f64; 3]>,
}

/// A grip being dragged in the 3D view: the node, the member ends at it and the plane of the
/// motion (horizontal through the node; vertical while Shift is held).
#[derive(Debug, Clone)]
pub struct GripDrag {
    origin: V3,
    ends: Vec<(Id, usize)>,
}

/// Utilization ratio color: green → yellow → orange → red.
pub fn utilization_color(u: f64) -> Color32 {
    scene::utilization(u)
}

/// Bounding box of the member axes.
pub fn bounds(model: &Model) -> Option<(V3, V3)> {
    let mut it = model.elements.values().filter_map(|e| e.axis());
    let a = it.next()?;
    let to = |p: &app_api::core_bim::Point3| V3::new(p.x, p.y, p.z);
    let (mut min, mut max) = (to(&a.start), to(&a.start));
    let mut grow = |p: V3| {
        min = V3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
        max = V3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
    };
    grow(to(&a.end));
    for l in it {
        grow(to(&l.start));
        grow(to(&l.end));
    }
    Some((min, max))
}

/// What "fit" frames: the members and, when there is a structural grid, the grid as drawn on
/// every level (its lines run 2 m past the outer axes).
pub fn view_bounds(model: &Model) -> Option<(V3, V3)> {
    let members = bounds(model);
    if model.grids.is_empty() {
        return members;
    }
    let g = Guides::of(model, members);
    let (z0, z1) = (g.zs[0], *g.zs.last().unwrap_or(&g.zs[0]));
    let (mut min, mut max) = (V3::new(g.x.0, g.y.0, z0), V3::new(g.x.1, g.y.1, z1));
    if let Some((a, b)) = members {
        min = V3::new(min.x.min(a.x), min.y.min(a.y), min.z.min(a.z));
        max = V3::new(max.x.max(b.x), max.y.max(b.y), max.z.max(b.z));
    }
    Some((min, max))
}

struct Face {
    pts: Vec<Pos2>,
    depth: f64,
    fill: Color32,
    stroke: Stroke,
    /// Edges (i → i + 1) not to outline: the seams where a long member was cut.
    hide: u8,
}

/// A box, its colour, and whether its first and last faces are cuts inside a longer solid.
type Boxed = ([V3; 8], Color32, (bool, bool));

/// Which edges of a box face (by corner indices) lie on a cut, as a mask, and whether the
/// whole face is a cut.
fn seams(f: [usize; 4], cut: (bool, bool)) -> (bool, u8) {
    let on = |a: usize, b: usize| (a < 4 && b < 4 && cut.0) || (a >= 4 && b >= 4 && cut.1);
    let whole = (f.iter().all(|&i| i < 4) && cut.0) || (f.iter().all(|&i| i >= 4) && cut.1);
    let mut mask = 0u8;
    for j in 0..4 {
        if on(f[j], f[(j + 1) % 4]) {
            mask |= 1 << j;
        }
    }
    (whole, mask)
}

/// Paints a face: filled, outlined except along its seams.
fn paint_face(painter: &egui::Painter, pts: Vec<Pos2>, fill: Color32, stroke: Stroke, hide: u8) {
    // a face with a collapsed edge (the centre of a round bar's slice) would make the
    // outline's join at that edge shoot across the view: drop repeated corners first
    let mut q: Vec<Pos2> = Vec::with_capacity(pts.len());
    let mut kept: Vec<usize> = vec![];
    for (i, p) in pts.iter().enumerate() {
        if q.last().is_none_or(|l: &Pos2| l.distance(*p) > 0.01) {
            q.push(*p);
            kept.push(i);
        }
    }
    while q.len() > 1 && q[0].distance(q[q.len() - 1]) <= 0.01 {
        q.pop();
        kept.pop();
    }
    if q.len() < 3 {
        return;
    }
    let collapsed = q.len() != pts.len();
    let pts = q;
    // which outline edges survive (an edge i → i + 1 of the kept corners was hidden when the
    // original edge from that corner was)
    let hide = if collapsed {
        kept.iter().enumerate().fold(0u8, |m, (j, &i)| {
            if hide & (1 << i) != 0 {
                m | (1 << j)
            } else {
                m
            }
        })
    } else {
        hide
    };
    // a sliver (a thin rod's face seen edge-on, under a pixel wide) is not filled: the
    // anti-aliasing fringe of a needle-sharp corner reaches far past it. Outlines are separate
    // segments, which have no corner joins to overshoot.
    let n = pts.len();
    let area = (0..n)
        .map(|i| {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f32>()
        .abs()
        / 2.0;
    let longest = (0..n)
        .map(|i| pts[i].distance(pts[(i + 1) % n]))
        .fold(0.0f32, f32::max);
    if area >= longest.max(1.0) {
        painter.add(Shape::convex_polygon(pts.clone(), fill, Stroke::NONE));
    } else if stroke.width > 0.0 {
        // keep the sliver visible as a line in its own colour
        painter.line_segment(
            [
                pts[0],
                pts[(0..n)
                    .max_by(|&i, &j| pts[0].distance(pts[i]).total_cmp(&pts[0].distance(pts[j])))
                    .unwrap_or(0)],
            ],
            Stroke::new(1.0, fill),
        );
    }
    if stroke.width <= 0.0 {
        return;
    }
    for j in 0..n {
        if hide & (1 << j) == 0 {
            painter.line_segment([pts[j], pts[(j + 1) % pts.len()]], stroke);
        }
    }
}

/// Solid of a member: list of 3D boxes (each box = 6 faces).
fn member_boxes(e: &Element) -> Vec<[V3; 8]> {
    // footings: B × L × H below the column base
    if let app_api::core_bim::ElementKind::Footing {
        position: p,
        b,
        l,
        h,
    } = &e.kind
    {
        let (x0, x1, y0, y1) = (p.x - b / 2.0, p.x + b / 2.0, p.y - l / 2.0, p.y + l / 2.0);
        let (zt, zb) = (p.z, p.z - h);
        let f = |x: f64| {
            [
                V3::new(x, y0, zb),
                V3::new(x, y1, zb),
                V3::new(x, y1, zt),
                V3::new(x, y0, zt),
            ]
        };
        let (a, c) = (f(x0), f(x1));
        return vec![[a[0], a[1], a[2], a[3], c[0], c[1], c[2], c[3]]];
    }
    // steel plates: the outline as a fan of triangles (degenerate quads) extruded along the
    // plate's normal by its thickness
    if let app_api::core_bim::ElementKind::Plate { outline, thickness } = &e.kind {
        let pts: Vec<V3> = outline.iter().map(|p| V3::new(p.x, p.y, p.z)).collect();
        if pts.len() < 3 {
            return vec![];
        }
        let mut n = V3::default();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            n = n.add(V3::new(
                (a.y - b.y) * (a.z + b.z),
                (a.z - b.z) * (a.x + b.x),
                (a.x - b.x) * (a.y + b.y),
            ));
        }
        if n.len() < 1e-12 {
            return vec![];
        }
        let off = n.norm().mul(*thickness);
        return (1..pts.len() - 1)
            .map(|i| {
                let (p0, p1, p2) = (pts[0], pts[i], pts[i + 1]);
                [
                    p0,
                    p1,
                    p2,
                    p2,
                    p0.add(off),
                    p1.add(off),
                    p2.add(off),
                    p2.add(off),
                ]
            })
            .collect();
    }
    // slabs: the box of the outline (top at the level, thickness downwards)
    if let app_api::core_bim::ElementKind::Slab { outline, thickness } = &e.kind {
        let Some(first) = outline.first() else {
            return vec![];
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for p in outline {
            x0 = x0.min(p.x);
            y0 = y0.min(p.y);
            x1 = x1.max(p.x);
            y1 = y1.max(p.y);
        }
        let (zt, zb) = (first.z, first.z - thickness);
        let f = |x: f64| {
            [
                V3::new(x, y0, zb),
                V3::new(x, y1, zb),
                V3::new(x, y1, zt),
                V3::new(x, y0, zt),
            ]
        };
        let (a, b) = (f(x0), f(x1));
        return vec![[a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]];
    }
    let Some(axis) = e.axis() else { return vec![] };
    let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
    let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
    let u = b.sub(a).norm();
    if b.sub(a).len() < 1e-9 {
        return vec![];
    }
    // section "height": the perpendicular to the axis closest to Z (beams); columns use Y.
    let mut h = Z.sub(u.mul(Z.dot(u)));
    if h.len() < 1e-6 {
        h = V3::new(0.0, 1.0, 0.0);
    }
    let h = h.norm();
    let w = u.cross(h).norm();
    // section rotation about the axis (same convention as the solver's local axes)
    let (s, c) = e.rotation().to_radians().sin_cos();
    let h = h.mul(c).add(w.mul(s)).norm();
    let w = u.cross(h).norm();
    let props: Option<SectionProperties> = DomainResolver.resolve(e).ok().map(|p| p.section);
    let (d, bf) = props.map(|s| (s.depth, s.width)).unwrap_or((0.2, 0.2));
    // rectangle [w0,w1]×[h0,h1] in the section plane, extruded from a to b
    let quad = |w0: f64, w1: f64, h0: f64, h1: f64| -> [V3; 8] {
        let c = |p: V3, wv: f64, hv: f64| p.add(w.mul(wv)).add(h.mul(hv));
        [
            c(a, w0, h0),
            c(a, w1, h0),
            c(a, w1, h1),
            c(a, w0, h1),
            c(b, w0, h0),
            c(b, w1, h0),
            c(b, w1, h1),
            c(b, w0, h1),
        ]
    };
    // any quadrilateral (w, h) in the section plane, extruded from a to b
    let prism = |q: [(f64, f64); 4]| -> [V3; 8] {
        let c = |p: V3, (wv, hv): (f64, f64)| p.add(w.mul(wv)).add(h.mul(hv));
        [
            c(a, q[0]),
            c(a, q[1]),
            c(a, q[2]),
            c(a, q[3]),
            c(b, q[0]),
            c(b, q[1]),
            c(b, q[2]),
            c(b, q[3]),
        ]
    };
    // a ring between radii ri and ro as 16 segments (ri = 0: a solid round)
    let ring = |ro: f64, ri: f64| -> Vec<[V3; 8]> {
        const N: usize = 16;
        (0..N)
            .map(|k| {
                let t0 = k as f64 / N as f64 * std::f64::consts::TAU;
                let t1 = (k + 1) as f64 / N as f64 * std::f64::consts::TAU;
                let p = |r: f64, t: f64| (r * t.cos(), r * t.sin());
                prism([p(ro, t0), p(ro, t1), p(ri, t1), p(ri, t0)])
            })
            .collect()
    };
    let Some(s) = props.filter(|_| e.material.family == MaterialFamily::Steel) else {
        return vec![quad(-bf / 2.0, bf / 2.0, -d / 2.0, d / 2.0)];
    };
    let wall = app_api::steel_domain::shape::wall_thickness(&s);
    match (
        app_api::steel_domain::shape::IShape::from(&s),
        s.shape,
        wall,
    ) {
        (Some(i), _, _) => {
            let (tw, tf) = (i.tw, i.tf);
            vec![
                quad(-bf / 2.0, bf / 2.0, d / 2.0 - tf, d / 2.0),
                quad(-bf / 2.0, bf / 2.0, -d / 2.0, -d / 2.0 + tf),
                quad(-tw / 2.0, tw / 2.0, -d / 2.0 + tf, d / 2.0 - tf),
            ]
        }
        (None, ShapeClass::Rhs, Some(t)) => vec![
            quad(-bf / 2.0, bf / 2.0, d / 2.0 - t, d / 2.0),
            quad(-bf / 2.0, bf / 2.0, -d / 2.0, -d / 2.0 + t),
            quad(-bf / 2.0, -bf / 2.0 + t, -d / 2.0 + t, d / 2.0 - t),
            quad(bf / 2.0 - t, bf / 2.0, -d / 2.0 + t, d / 2.0 - t),
        ],
        (None, ShapeClass::Chs, Some(t)) => ring(d / 2.0, d / 2.0 - t),
        // a solid square-bounded section lighter than its box is a round bar
        (None, ShapeClass::Solid, _) if (d - bf).abs() < 1e-9 && s.area < 0.8 * d * bf => {
            ring(d / 2.0, 0.0)
        }
        _ => vec![quad(-bf / 2.0, bf / 2.0, -d / 2.0, d / 2.0)],
    }
}

const BOX_FACES: [[usize; 4]; 6] = [
    [0, 1, 2, 3],
    [4, 7, 6, 5],
    [0, 4, 5, 1],
    [1, 5, 6, 2],
    [2, 6, 7, 3],
    [3, 7, 4, 0],
];

fn shade(c: Color32, k: f32) -> Color32 {
    let f = |v: u8| ((v as f32) * k).clamp(0.0, 255.0) as u8;
    Color32::from_rgba_premultiplied(f(c.r()), f(c.g()), f(c.b()), c.a())
}

fn push_element(faces: &mut Vec<Face>, pr: &Projector, e: &Element, fill: Color32, edge: Stroke) {
    push_boxes(
        faces,
        pr,
        member_boxes(e)
            .into_iter()
            .map(|b| (b, fill, (false, false))),
        edge,
    );
}

/// The colour of a connection piece.
pub fn piece_color(k: app_api::parts3d::PieceKind) -> Color32 {
    use app_api::parts3d::PieceKind as K;
    match k {
        K::Plate => PLATE,
        K::Bolt => BOLT,
        K::Weld => WELD,
        K::Anchor => ANCHOR,
    }
}

/// A connection's pieces as boxes with their colours (all `fill` when it is set: selection,
/// utilization, ghost).
fn connection_boxes(model: &Model, e: &Element, fill: Option<Color32>) -> Vec<Boxed> {
    app_api::parts3d::connection_pieces(model, e)
        .into_iter()
        .map(|p| {
            (
                p.corners.map(|c| V3::new(c[0], c[1], c[2])),
                fill.unwrap_or_else(|| piece_color(p.kind)),
                (false, false),
            )
        })
        .collect()
}

/// Shaded faces of hexahedra (back faces culled).
fn push_boxes(
    faces: &mut Vec<Face>,
    pr: &Projector,
    boxes: impl IntoIterator<Item = Boxed>,
    edge: Stroke,
) {
    let light = V3::new(0.35, -0.55, 0.75).norm();
    for (bx, fill, cut) in boxes {
        let center = bx
            .iter()
            .fold(V3::default(), |s, p| s.add(*p))
            .mul(1.0 / 8.0);
        for f in BOX_FACES {
            let (whole, hide) = seams(f, cut);
            if whole {
                continue;
            }
            let p: Vec<V3> = f.iter().map(|&i| bx[i]).collect();
            let n = p[1].sub(p[0]).cross(p[3].sub(p[0])).norm();
            // outward normal of the box
            let mid = p.iter().fold(V3::default(), |s, q| s.add(*q)).mul(0.25);
            let n = if n.dot(mid.sub(center)) < 0.0 {
                n.mul(-1.0)
            } else {
                n
            };
            if n.dot(mid.sub(pr.eye)) >= 0.0 {
                continue; // back face
            }
            let Some(proj) = p.iter().map(|q| pr.project(*q)).collect::<Option<Vec<_>>>() else {
                continue;
            };
            let k = 0.55 + 0.45 * n.dot(light).max(0.0) as f32;
            faces.push(Face {
                depth: proj.iter().map(|x| x.1).sum::<f64>() / 4.0,
                pts: proj.into_iter().map(|x| x.0).collect(),
                fill: shade(fill, k),
                stroke: edge,
                hide,
            });
        }
    }
}

fn seg_dist(p: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
    (a + ab * t).distance(p)
}

/// Draws the viewport and handles navigation and selection.
pub fn show(
    ui: &mut Ui,
    cam: &mut Camera,
    opts: &ViewOptions,
    scene: &Scene,
    grip: &mut Option<GripDrag>,
) -> ViewportOutput {
    let mut out = ViewportOutput::default();
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let nav = nav_gizmo_input(ui, rect, cam);
    if let Some(a) = nav.fit {
        out.fit_requested = a;
    }
    let dt = ui.input(|i| i.stable_dt).min(0.1) as f64;
    if cam.step(dt) {
        ui.ctx().request_repaint();
    }

    // ---- navigation
    let shift = ui.input(|i| i.modifiers.shift);
    if resp.dragged_by(PointerButton::Middle)
        || (shift && resp.dragged_by(PointerButton::Secondary))
    {
        let d = resp.drag_delta();
        let (r, u, _) = cam.basis();
        let k = cam.distance * (cam.fov * 0.5).tan() * 2.0 / rect.height() as f64;
        cam.target = cam
            .target
            .add(r.mul(-d.x as f64 * k))
            .add(u.mul(d.y as f64 * k));
    } else if resp.dragged_by(PointerButton::Secondary) {
        cam.anim = None;
        let d = resp.drag_delta();
        cam.yaw -= d.x as f64 * 0.008;
        cam.pitch = (cam.pitch + d.y as f64 * 0.008).clamp(-1.55, 1.55);
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll != 0.0 {
            cam.distance = (cam.distance * (-scroll as f64 * 0.0015).exp()).clamp(0.5, 5_000.0);
        }
    }
    if resp.double_clicked() {
        out.fit_requested = true;
    }

    // ---- background
    painter.add(Shape::rect_filled(rect, 0.0, BG_3D));
    let pr = Projector::new(cam, rect);
    let model = scene.model;
    let bb = bounds(scene.ghost.unwrap_or(model)).or_else(|| bounds(model));

    let guides = Guides::of(model, bb);
    if opts.show_grid {
        // the ground mesh and the level outlines cover what the structural grid covers (its
        // lines run 2 m past the outer axes), or the model with a margin when there is no grid
        let ((x0, x1), (y0, y1)) = if model.grids.is_empty() {
            let (min, max) = bb.unwrap_or((V3::new(-5.0, -5.0, 0.0), V3::new(5.0, 5.0, 0.0)));
            (
                ((min.x - 3.0).floor(), (max.x + 3.0).ceil()),
                ((min.y - 3.0).floor(), (max.y + 3.0).ceil()),
            )
        } else {
            (guides.x, guides.y)
        };
        let line = |p: V3, q: V3, s: Stroke| {
            if let (Some((a, _)), Some((b, _))) = (pr.project(p), pr.project(q)) {
                painter.line_segment([a, b], s);
            }
        };
        let thin = Stroke::new(1.0, GROUND_GRID);
        let mut x = x0;
        while x <= x1 {
            line(V3::new(x, y0, 0.0), V3::new(x, y1, 0.0), thin);
            x += 1.0;
        }
        let mut y = y0;
        while y <= y1 {
            line(V3::new(x0, y, 0.0), V3::new(x1, y, 0.0), thin);
            y += 1.0;
        }
        // levels: dashed outline + name
        for lv in model.levels.values() {
            let z = lv.elevation;
            let c = [
                V3::new(x0, y0, z),
                V3::new(x1, y0, z),
                V3::new(x1, y1, z),
                V3::new(x0, y1, z),
            ];
            let s = Stroke::new(1.0, LEVEL_OUTLINE);
            for i in 0..4 {
                if let (Some((a, _)), Some((b, _))) = (pr.project(c[i]), pr.project(c[(i + 1) % 4]))
                {
                    painter.extend(Shape::dashed_line(&[a, b], s, 6.0, 5.0));
                }
            }
            if let Some((p, _)) = pr.project(c[0]) {
                painter.text(
                    p + Vec2::new(4.0, -4.0),
                    Align2::LEFT_BOTTOM,
                    format!("{} ({})", lv.name, scene.fmt.quantity(Quantity::Length, z)),
                    FontId::proportional(12.0),
                    LEVEL_LABEL,
                );
            }
        }
    }

    // ---- structural grid as a guide on every level: bubbles on the lowest one, the grid
    // repeated on the others, and vertical guides at its crossings
    if opts.show_grid && !model.grids.is_empty() {
        let line = |a: V3, b: V3, s: Stroke, dash: f32, gap: f32| {
            if let (Some((pa, _)), Some((pb, _))) = (pr.project(a), pr.project(b)) {
                painter.extend(Shape::dashed_line(&[pa, pb], s, dash, gap));
            }
        };
        let (zmin, zmax) = (guides.zs[0], *guides.zs.last().unwrap_or(&guides.zs[0]));
        if zmax > zmin {
            for &x in &guides.gx {
                for &y in &guides.gy {
                    line(
                        V3::new(x, y, zmin),
                        V3::new(x, y, zmax),
                        Stroke::new(1.0, GRID_VERTICAL),
                        4.0,
                        4.0,
                    );
                }
            }
        }
        for (k, &z) in guides.zs.iter().enumerate() {
            let col = if k == 0 { GRID } else { GRID_UPPER };
            for g in model.grids.values() {
                let (a, b) = guides.line(g.direction, g.offset, z);
                line(a, b, Stroke::new(1.0, col), 12.0, 5.0);
                if k == 0
                    && let (Some((pa, _)), Some((pb, _))) = (pr.project(a), pr.project(b))
                {
                    for c in [pa, pb] {
                        painter.circle(c, 10.0, BG_3D, Stroke::new(1.2, col));
                        painter.text(
                            c,
                            Align2::CENTER_CENTER,
                            &g.name,
                            FontId::proportional(11.0),
                            INK,
                        );
                    }
                }
            }
        }
    }

    // ---- solids
    let mut faces = Vec::new();
    let connected: BTreeSet<Id> = model
        .elements
        .values()
        .filter_map(|e| match &e.kind {
            app_api::core_bim::ElementKind::Connection { members, .. } => Some(members.clone()),
            _ => None,
        })
        .flatten()
        .collect();
    let edge = Stroke::new(0.6, EDGE_SHADE);
    let changed = |id: &Id| -> bool {
        scene
            .ghost
            .is_some_and(|g| g.elements.get(id) != model.elements.get(id))
    };
    for e in model.elements.values() {
        let base = match (opts.color, scene.utilization.get(&e.id)) {
            (ColorMode::Utilization, Some(u)) => utilization_color(*u),
            (ColorMode::Utilization, None) => NOT_CHECKED,
            _ => match e.material.family {
                MaterialFamily::Steel => STEEL,
                MaterialFamily::Concrete => CONCRETE,
            },
        };
        // cladding panels read as panels, not as steel
        let base = if opts.color != ColorMode::Utilization
            && app_api::components::cladding_panel(e).is_some()
        {
            PANEL
        } else {
            base
        };
        let (fill, stroke) = if scene.ghost.is_some() && changed(&e.id) {
            if scene.ghost.is_some_and(|g| !g.elements.contains_key(&e.id)) {
                (GHOST_DEL, Stroke::new(1.0, GHOST_DEL_EDGE))
            } else {
                (base.gamma_multiply(0.35), edge)
            }
        } else if scene.selection.contains(&e.id) {
            (SELECTED, Stroke::new(1.0, SELECTED_EDGE))
        } else if scene.errors.contains(&e.id) {
            (base, Stroke::new(2.0, ERROR_EDGE))
        } else {
            (base, edge)
        };
        if matches!(e.kind, app_api::core_bim::ElementKind::Connection { .. }) {
            // its pieces in their own colours, unless selected, checked or previewed
            let plain = fill == base && opts.color != ColorMode::Utilization;
            let boxes = connection_boxes(model, e, (!plain).then_some(fill));
            push_boxes(&mut faces, &pr, boxes, stroke);
        } else if connected.contains(&e.id) {
            // members with connections stop at their supports' faces, as the steel is cut,
            // and are drawn in short pieces so their connections sort in front
            let (ts, te) = app_api::parts3d::trims(model, e);
            let boxes = member_boxes(e)
                .into_iter()
                .map(|b| trim_box(b, ts, te))
                .flat_map(|b| split_box(b, 0.25, 48))
                .map(|(b, cut)| (b, fill, cut));
            push_boxes(&mut faces, &pr, boxes, stroke);
        } else {
            push_element(&mut faces, &pr, e, fill, stroke);
        }
    }
    if let Some(g) = scene.ghost {
        for e in g.elements.values().filter(|e| changed(&e.id)) {
            let stroke = Stroke::new(1.0, GHOST_NEW_EDGE);
            if matches!(e.kind, app_api::core_bim::ElementKind::Connection { .. }) {
                push_boxes(
                    &mut faces,
                    &pr,
                    connection_boxes(g, e, Some(GHOST_NEW)),
                    stroke,
                );
            } else {
                push_element(&mut faces, &pr, e, GHOST_NEW, stroke);
            }
        }
    }
    if opts.solids && scene.gpu {
        // solids with a depth buffer: each pixel shows the nearest surface
        let light = V3::new(0.35, -0.55, 0.75).norm();
        let draw = crate::gpu3d::Draw {
            scene: std::sync::Arc::new(gpu_scene(model, scene, opts)),
            view_proj: view_proj(&pr, rect),
            light: f3(light),
        };
        painter.add(eframe::egui_wgpu::Callback::new_paint_callback(rect, draw));
    } else {
        faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));
        for f in faces {
            paint_face(&painter, f.pts, f.fill, f.stroke, f.hide);
        }
    }

    // ---- hinges: a ring near each released end
    for e in model.elements.values() {
        let (Some(axis), rel) = (e.axis(), e.releases()) else {
            continue;
        };
        if rel.is_rigid() {
            continue;
        }
        let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
        let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
        let l = b.sub(a).len().max(1e-9);
        let inset = (0.25 / l).min(0.2);
        for (end, t) in [(rel.start, inset), (rel.end, 1.0 - inset)] {
            if end.is_rigid() {
                continue;
            }
            if let Some((p, _)) = pr.project(a.add(b.sub(a).mul(t))) {
                painter.circle(p, 4.5, NODE_FILL, Stroke::new(1.6, INK));
            }
        }
    }

    // ---- connections without pieces to draw: a diamond near the connected end
    for e in model.elements.values() {
        let app_api::core_bim::ElementKind::Connection {
            members, params, ..
        } = &e.kind
        else {
            continue;
        };
        if !app_api::parts3d::connection_pieces(model, e).is_empty() {
            continue;
        }
        let (Some(axis), Ok(spec)) = (
            members
                .first()
                .and_then(|m| model.elements.get(m))
                .and_then(|m| m.axis()),
            app_api::steel_domain::connection::ConnectionSpec::from_params(params),
        ) else {
            continue;
        };
        let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
        let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
        let l = b.sub(a).len().max(1e-9);
        let inset = (0.12 / l).min(0.1);
        let t = match spec.end(axis.start.z, axis.end.z) {
            app_api::steel_domain::connection::MemberEnd::Start => inset,
            app_api::steel_domain::connection::MemberEnd::End => 1.0 - inset,
        };
        if let Some((p, _)) = pr.project(a.add(b.sub(a).mul(t))) {
            let selected = scene.selection.contains(&e.id);
            let r = if selected { 7.0 } else { 5.0 };
            let fill = scene
                .utilization
                .get(&e.id)
                .map_or(CONNECTION, |u| utilization_color(*u));
            let pts = vec![
                p + Vec2::new(0.0, -r),
                p + Vec2::new(r, 0.0),
                p + Vec2::new(0.0, r),
                p + Vec2::new(-r, 0.0),
            ];
            let stroke = Stroke::new(if selected { 2.0 } else { 1.2 }, INK);
            painter.add(Shape::convex_polygon(pts, fill, stroke));
        }
    }

    // ---- grips on the ends of the selected members: drag to move the node (Shift: vertical)
    let snap = |v: f64| (v / 0.05).round() * 0.05;
    let node_ends = |p: V3| -> Vec<(Id, usize)> {
        let mut v = vec![];
        for e in model.elements.values() {
            if let Some(a) = e.axis() {
                for (k, q) in [(0usize, a.start), (1, a.end)] {
                    if V3::new(q.x, q.y, q.z).sub(p).len() < 1e-6 {
                        v.push((e.id, k));
                    }
                }
            }
        }
        v
    };
    let mut grips: Vec<V3> = vec![];
    for id in scene.selection {
        if let Some(a) = model.elements.get(id).and_then(|e| e.axis()) {
            for q in [a.start, a.end] {
                let p = V3::new(q.x, q.y, q.z);
                if !grips.iter().any(|g| g.sub(p).len() < 1e-6) {
                    grips.push(p);
                }
            }
        }
    }
    let pointer = ui.input(|i| i.pointer.interact_pos());
    if resp.drag_started_by(PointerButton::Primary)
        && let Some(pp) = pointer
        && let Some(g) = grips
            .iter()
            .filter_map(|g| pr.project(*g).map(|(s, _)| (*g, s.distance(pp))))
            .filter(|(_, d)| *d < 9.0)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(g, _)| g)
    {
        *grip = Some(GripDrag {
            origin: g,
            ends: node_ends(g),
        });
    }
    let target = |drag: &GripDrag, pp: Pos2, vertical: bool| -> Option<V3> {
        let (o, d) = pr.ray(pp);
        let p = drag.origin;
        if vertical {
            // vertical plane through the node facing the camera: only z changes
            let n = V3::new(pr.f.x, pr.f.y, 0.0);
            let n = if n.len() < 1e-6 { X } else { n.norm() };
            let den = d.dot(n);
            if den.abs() < 1e-9 {
                return None;
            }
            let t = p.sub(o).dot(n) / den;
            (t > 0.0).then(|| V3::new(p.x, p.y, snap(o.add(d.mul(t)).z)))
        } else {
            if d.z.abs() < 1e-9 {
                return None;
            }
            let t = (p.z - o.z) / d.z;
            (t > 0.0).then(|| {
                let q = o.add(d.mul(t));
                V3::new(snap(q.x), snap(q.y), p.z)
            })
        }
    };
    let vertical = ui.input(|i| i.modifiers.shift);
    if let (Some(drag), Some(pp)) = (grip.as_ref(), pointer) {
        if let Some(to) = target(drag, pp, vertical)
            && let (Some((a, _)), Some((b, _))) = (pr.project(drag.origin), pr.project(to))
        {
            painter.line_segment([a, b], Stroke::new(1.5, SELECTED));
            painter.circle_filled(b, 5.0, SELECTED);
            painter.text(
                b + Vec2::new(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                format!("{:.2}, {:.2}, {:.2}", to.x, to.y, to.z),
                FontId::proportional(12.0),
                INK,
            );
        }
        if resp.drag_stopped() {
            if let Some(to) = target(drag, pp, vertical)
                && to.sub(drag.origin).len() > 1e-6
            {
                let edits: Vec<crate::view2d::AxisEdit> = drag
                    .ends
                    .iter()
                    .filter_map(|(id, k)| {
                        let a = model.elements.get(id)?.axis()?;
                        let (mut s, mut e) = (
                            [a.start.x, a.start.y, a.start.z],
                            [a.end.x, a.end.y, a.end.z],
                        );
                        if *k == 0 {
                            s = [to.x, to.y, to.z];
                        } else {
                            e = [to.x, to.y, to.z];
                        }
                        Some((*id, s, e))
                    })
                    .collect();
                out.edit = Some(edits);
            }
            *grip = None;
        }
    } else if grip.is_some() && !resp.dragged() {
        *grip = None;
    }
    for g in &grips {
        if let Some((p, _)) = pr.project(*g) {
            painter.rect_filled(Rect::from_center_size(p, Vec2::splat(8.0)), 1.0, SELECTED);
            painter.rect_stroke(
                Rect::from_center_size(p, Vec2::splat(8.0)),
                1.0,
                Stroke::new(1.0, OUTLINE),
                egui::StrokeKind::Inside,
            );
        }
    }

    // ---- loads and marks
    let shown = scene.ghost.unwrap_or(model);
    if opts.show_loads {
        let case_color = |case: &str| match case {
            "G" => LOAD_DEAD,
            "Q" => LOAD_LIVE,
            _ => LOAD_OTHER,
        };
        for l in shown.member_loads.values() {
            let Some(e) = shown.elements.get(&l.element) else {
                continue;
            };
            let Some(axis) = e.axis() else { continue };
            let col = case_color(&l.case);
            let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
            let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
            // arrows point along the load; their tails sit on a line offset against it
            let v = l.direction.vector(l.q.signum());
            let dir = V3::new(v[0], v[1], v[2]);
            let lift = if l.case == "G" { 0.45 } else { 0.85 };
            let tail = |t: f64| a.add(b.sub(a).mul(t)).sub(dir.mul(lift));
            let head = |t: f64| a.add(b.sub(a).mul(t)).sub(dir.mul(0.18));
            let s = Stroke::new(1.2, col);
            for i in 0..=6 {
                let t = i as f64 / 6.0;
                if let (Some((p, _)), Some((q, _))) = (pr.project(tail(t)), pr.project(head(t))) {
                    painter.arrow(p, q - p, s);
                }
            }
            if let (Some((p, _)), Some((q, _))) = (pr.project(tail(0.0)), pr.project(tail(1.0))) {
                painter.line_segment([p, q], s);
                painter.text(
                    p.lerp(q, 0.5) + Vec2::new(0.0, -3.0),
                    Align2::CENTER_BOTTOM,
                    format!(
                        "{} {}",
                        l.case,
                        scene.fmt.quantity(Quantity::LinearLoad, l.q)
                    ),
                    FontId::proportional(11.0),
                    col,
                );
            }
        }
        // concentrated loads: one arrow of fixed length per load, pointing along the force
        for l in shown.nodal_loads.values() {
            let f = V3::new(l.force[0], l.force[1], l.force[2]);
            if f.len() <= 0.0 {
                continue;
            }
            let at = V3::new(l.position.x, l.position.y, l.position.z);
            let col = case_color(&l.case);
            if let (Some((p, _)), Some((q, _))) =
                (pr.project(at.sub(f.norm().mul(1.2))), pr.project(at))
            {
                painter.arrow(p, q - p, Stroke::new(2.2, col));
                painter.text(
                    p + Vec2::new(0.0, -4.0),
                    Align2::CENTER_BOTTOM,
                    format!(
                        "{} {}",
                        l.case,
                        scene.fmt.quantity(Quantity::Force, f.len())
                    ),
                    FontId::proportional(11.0),
                    col,
                );
            }
        }
    }
    if opts.show_labels {
        // a component is labelled once, by its mark, on its first member
        let mut labelled: BTreeSet<String> = BTreeSet::new();
        for e in shown.elements.values() {
            let (Some(axis), Some(name)) = (e.axis(), e.name.as_ref()) else {
                continue;
            };
            let comp = app_api::components::part_of(e)
                .and_then(|(_, v)| v.get("name").and_then(|n| n.as_str()).map(String::from));
            let name = match comp {
                Some(c) if !labelled.insert(c.clone()) => continue,
                Some(c) => c,
                None => name.clone(),
            };
            let name = &name;
            let m = V3::new(
                (axis.start.x + axis.end.x) / 2.0,
                (axis.start.y + axis.end.y) / 2.0,
                (axis.start.z + axis.end.z) / 2.0,
            );
            if let Some((p, _)) = pr.project(m) {
                let galley = painter.layout_no_wrap(name.clone(), FontId::proportional(12.0), INK);
                let r = Rect::from_center_size(p, galley.size() + Vec2::new(8.0, 2.0));
                painter.rect_filled(r, 3.0, LABEL_BG);
                painter.galley(r.min + Vec2::new(4.0, 1.0), galley, INK);
            }
        }
    }

    if opts.diagram != Diagram::None
        && let Some(res) = scene.results
    {
        diagrams(&painter, &pr, model, res, opts.diagram, scene, bb);
    }
    draw_legend(
        &painter,
        rect,
        opts.color,
        opts.diagram,
        &scene.legend,
        scene.fmt,
    );
    nav_gizmo_draw(&painter, &pr, rect, &nav);

    // ---- placement: snap to the grid guides and member ends, preview, click to place
    if let Some(tool) = &scene.place {
        let hover = resp
            .hover_pos()
            .and_then(|pos| snap_to_guides(&pr, model, &guides, pos));
        if let Some(h) = hover {
            out.hover = Some([h.x, h.y, h.z]);
            draw_placement(&painter, &pr, tool, h, scene.fmt);
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.clicked_by(PointerButton::Primary) {
            out.point = out.hover;
        }
    }

    // ---- click selection: the member whose projected axis is closest to the cursor
    // (a right click without dragging asks for the context menu of that member)
    let secondary = resp.clicked_by(PointerButton::Secondary);
    if ((resp.clicked_by(PointerButton::Primary) && scene.place.is_none()) || secondary)
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let mut best: Option<(f32, f64, Id)> = None;
        for e in model.elements.values() {
            let Some(axis) = e.axis() else { continue };
            let (Some((a, da)), Some((b, db))) = (
                pr.project(V3::new(axis.start.x, axis.start.y, axis.start.z)),
                pr.project(V3::new(axis.end.x, axis.end.y, axis.end.z)),
            ) else {
                continue;
            };
            let d = seg_dist(pos, a, b);
            let depth = (da + db) / 2.0;
            if d < 10.0
                && best.is_none_or(|(bd, bz, _)| d < bd - 2.0 || (d < bd + 2.0 && depth < bz))
            {
                best = Some((d, depth, e.id));
            }
        }
        // connection pieces and plates under the cursor win over the members around them
        let mut inside = |pts: Vec<(Pos2, f64)>, id: Id| {
            if pts.len() < 3 {
                return;
            }
            let r = Rect::from_points(&pts.iter().map(|p| p.0).collect::<Vec<_>>());
            let depth = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
            if r.expand(2.0).contains(pos) && best.is_none_or(|(bd, bz, _)| bd > 0.5 || depth < bz)
            {
                best = Some((0.0, depth, id));
            }
        };
        for e in model.elements.values() {
            match &e.kind {
                app_api::core_bim::ElementKind::Connection { .. } => {
                    for p in app_api::parts3d::connection_pieces(model, e) {
                        let pts = p
                            .corners
                            .iter()
                            .filter_map(|c| pr.project(V3::new(c[0], c[1], c[2])))
                            .collect();
                        inside(pts, e.id);
                    }
                }
                app_api::core_bim::ElementKind::Plate { outline, .. } => {
                    let pts: Vec<(Pos2, f64)> = outline
                        .iter()
                        .filter_map(|c| pr.project(V3::new(c.x, c.y, c.z)))
                        .collect();
                    // a plate: only inside its outline, not its bounding box
                    let poly: Vec<Pos2> = pts.iter().map(|p| p.0).collect();
                    if poly.len() >= 3 && point_in_polygon(pos, &poly) {
                        inside(pts, e.id);
                    }
                }
                _ => {}
            }
        }
        if secondary {
            out.context = Some(best.map(|b| b.2));
        } else {
            out.clicked = Some(best.map(|b| b.2));
        }
    }
    out.response = Some(resp);
    out
}

/// The grid guides of the 3D view: the levels' elevations (0 without levels), the grid
/// offsets and the extent the grid lines are drawn over.
struct Guides {
    zs: Vec<f64>,
    gx: Vec<f64>,
    gy: Vec<f64>,
    x: (f64, f64),
    y: (f64, f64),
}

impl Guides {
    fn of(model: &Model, bb: Option<(V3, V3)>) -> Self {
        let (min, max) = bb.unwrap_or((V3::new(-5.0, -5.0, 0.0), V3::new(5.0, 5.0, 0.0)));
        let offsets = |d: GridDirection| -> Vec<f64> {
            let mut v: Vec<f64> = model
                .grids
                .values()
                .filter(|g| g.direction == d)
                .map(|g| g.offset)
                .collect();
            v.sort_by(f64::total_cmp);
            v
        };
        let (gx, gy) = (offsets(GridDirection::X), offsets(GridDirection::Y));
        let lo = |v: &[f64], m: f64| v.iter().copied().fold(m, f64::min) - 2.0;
        let hi = |v: &[f64], m: f64| v.iter().copied().fold(m, f64::max) + 2.0;
        let mut zs: Vec<f64> = model.levels.values().map(|l| l.elevation).collect();
        zs.sort_by(f64::total_cmp);
        if zs.is_empty() {
            zs.push(0.0);
        }
        Self {
            x: (lo(&gx, min.x), hi(&gx, max.x)),
            y: (lo(&gy, min.y), hi(&gy, max.y)),
            gx,
            gy,
            zs,
        }
    }

    /// The ends of a grid line at height `z`.
    fn line(&self, d: GridDirection, offset: f64, z: f64) -> (V3, V3) {
        match d {
            GridDirection::X => (V3::new(offset, self.y.0, z), V3::new(offset, self.y.1, z)),
            GridDirection::Y => (V3::new(self.x.0, offset, z), V3::new(self.x.1, offset, z)),
        }
    }
}

/// Snap radius for points and lines (px).
const SNAP_POINT_PX: f32 = 14.0;
const SNAP_LINE_PX: f32 = 8.0;

/// The point the pointer snaps to: a grid crossing on a level or a member end (the nearest
/// within 14 px), else a point along a grid line on a level (within 8 px, rounded to 5 cm along
/// it). Nothing away from the guides: in 3D a free point has no depth.
fn snap_to_guides(pr: &Projector, model: &Model, g: &Guides, pos: Pos2) -> Option<V3> {
    let mut points: Vec<V3> = vec![];
    for &z in &g.zs {
        for &x in &g.gx {
            for &y in &g.gy {
                points.push(V3::new(x, y, z));
            }
        }
    }
    for e in model.elements.values() {
        if let Some(a) = e.axis() {
            points.push(V3::new(a.start.x, a.start.y, a.start.z));
            points.push(V3::new(a.end.x, a.end.y, a.end.z));
        }
    }
    let best = points
        .into_iter()
        .filter_map(|p| pr.project(p).map(|(s, d)| (p, s.distance(pos), d)))
        .filter(|(_, px, _)| *px <= SNAP_POINT_PX)
        .min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)));
    if let Some((p, _, _)) = best {
        return Some(p);
    }
    // along a grid line: the point of the line closest to the pointer's ray
    let (o, d) = pr.ray(pos);
    let mut found: Option<(f32, V3)> = None;
    for &z in &g.zs {
        for gl in model.grids.values() {
            let (a, b) = g.line(gl.direction, gl.offset, z);
            let u = b.sub(a);
            let w0 = o.sub(a);
            let (bb, cc, dd, ee) = (d.dot(u), u.dot(u), d.dot(w0), u.dot(w0));
            let den = cc - bb * bb;
            if den.abs() < 1e-9 {
                continue;
            }
            let t = ((ee - bb * dd) / den).clamp(0.0, 1.0);
            let mut p = a.add(u.mul(t));
            // round along the line to 5 cm
            match gl.direction {
                GridDirection::X => p.y = (p.y * 20.0).round() / 20.0,
                GridDirection::Y => p.x = (p.x * 20.0).round() / 20.0,
            }
            if let Some((s, _)) = pr.project(p) {
                let px = s.distance(pos);
                if px <= SNAP_LINE_PX && found.is_none_or(|(f, _)| px < f) {
                    found = Some((px, p));
                }
            }
        }
    }
    found.map(|(_, p)| p)
}

/// The snapped point and what the next click would place: a column's axis between its levels,
/// or the line from the first point of a beam or brace, with its length.
fn draw_placement(painter: &egui::Painter, pr: &Projector, tool: &PlaceTool, h: V3, f: &Formatter) {
    let Some((c, _)) = pr.project(h) else { return };
    let thin = Stroke::new(1.0, SNAP);
    painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
    painter.line_segment([c - Vec2::new(10.0, 0.0), c + Vec2::new(10.0, 0.0)], thin);
    painter.line_segment([c - Vec2::new(0.0, 10.0), c + Vec2::new(0.0, 10.0)], thin);
    let segment = |a: V3, b: V3| {
        if let (Some((pa, _)), Some((pb, _))) = (pr.project(a), pr.project(b)) {
            painter.line_segment([pa, pb], Stroke::new(2.0, SNAP));
            painter.text(
                pa.lerp(pb, 0.5) + Vec2::new(6.0, -6.0),
                Align2::LEFT_BOTTOM,
                f.quantity(Quantity::Length, b.sub(a).len()),
                FontId::proportional(12.0),
                SNAP,
            );
        }
    };
    match (tool.kind, tool.pending) {
        (MemberKind::Column, _) => {
            if let Some((_, zb, zt)) = tool
                .column_spans
                .iter()
                .find(|(z, _, _)| (z - h.z).abs() < 0.02)
            {
                segment(V3::new(h.x, h.y, *zb), V3::new(h.x, h.y, *zt));
            }
        }
        (_, Some(a)) => segment(V3::new(a[0], a[1], a[2]), h),
        _ => {}
    }
}

/// Governing ULS value of a member for a diagram (signed as computed by the solver).
pub(crate) fn governing(res: &AnalysisResults, id: Id, d: Diagram) -> Option<f64> {
    let pick = |r: &app_api::MemberResult| match d {
        Diagram::Moment => r.m_max,
        Diagram::Shear => r.shear(),
        Diagram::Axial => r.n,
        Diagram::None => 0.0,
    };
    res.for_element(id)
        .filter(|r| r.limit_state == LimitState::Uls)
        .map(pick)
        .max_by(|a, b| a.abs().total_cmp(&b.abs()))
}

/// Diagram profile of a member for the governing ULS combination: values at parameters
/// t ∈ [0, 1] along the member and the index of the largest one. The frame solver's stations
/// give the real shape (hogging at supports included); solvers that only report extremes fall
/// back to the simple-span shape of the governing value.
pub(crate) fn profile(
    res: &AnalysisResults,
    id: Id,
    d: Diagram,
    beam: bool,
) -> Option<(Vec<(f64, f64)>, usize)> {
    let val = |r: &app_api::MemberResult| match d {
        Diagram::Moment => r.m_max,
        Diagram::Shear => r.shear(),
        Diagram::Axial => r.n,
        Diagram::None => 0.0,
    };
    let r = res
        .for_element(id)
        .filter(|r| r.limit_state == LimitState::Uls)
        .max_by(|a, b| val(a).abs().total_cmp(&val(b).abs()))?;
    let pts: Vec<(f64, f64)> = if r.stations.len() >= 2 {
        let l = r.length.max(1e-9);
        // columns and braces: draw the bending axis with the larger moment or shear (a
        // column bending about its weak axis carries them in my and vz)
        let mx = |f: fn(&app_api::Station) -> f64| {
            r.stations.iter().map(|s| f(s).abs()).fold(0.0, f64::max)
        };
        let minor = !beam
            && match d {
                Diagram::Moment => mx(|s| s.my) > mx(|s| s.mz),
                Diagram::Shear => mx(|s| s.vz) > mx(|s| s.vy),
                _ => false,
            };
        r.stations
            .iter()
            .map(|s| {
                let v = match d {
                    Diagram::Moment if minor => s.my,
                    Diagram::Moment => s.mz,
                    Diagram::Shear if minor => s.vz,
                    Diagram::Shear => s.vy,
                    _ => s.n,
                };
                (s.x / l, v)
            })
            .collect()
    } else {
        let v = val(r);
        (0..=24)
            .map(|i| {
                let t = i as f64 / 24.0;
                let shape = match d {
                    Diagram::Moment if beam => 4.0 * t * (1.0 - t),
                    Diagram::Shear if beam => 1.0 - 2.0 * t,
                    _ => 1.0,
                };
                (t, v * shape)
            })
            .collect()
    };
    if pts.iter().all(|p| p.1.abs() < 1e-9) {
        return None;
    }
    let peak = pts
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.1.abs().total_cmp(&b.1.1.abs()))
        .map(|(i, _)| i)
        .unwrap_or(0);
    Some((pts, peak))
}

/// Internal-force diagrams: M as a parabola and V as a line from +V to −V on beams (exact for
/// the simple-span solver), N as a constant band on columns. The largest value in the model
/// is drawn at 12 % of the model size.
fn diagrams(
    painter: &egui::Painter,
    pr: &Projector,
    model: &Model,
    res: &AnalysisResults,
    d: Diagram,
    scene: &Scene,
    bb: Option<(V3, V3)>,
) {
    let profiles: Vec<_> = model
        .elements
        .values()
        .filter_map(|e| {
            let beam = e.member_kind() == Some(MemberKind::Beam);
            profile(res, e.id, d, beam).map(|(p, k)| (e.id, p, k))
        })
        .collect();
    let vmax = profiles
        .iter()
        .flat_map(|(_, p, _)| p.iter().map(|x| x.1.abs()))
        .fold(0.0, f64::max);
    if vmax <= 0.0 {
        return;
    }
    let size = bb.map(|(a, b)| b.sub(a).len()).unwrap_or(10.0).max(3.0);
    let k = size * 0.12 / vmax;
    let (color, q) = match d {
        Diagram::Moment => (DIAGRAM_MOMENT, Quantity::Moment),
        Diagram::Shear => (DIAGRAM_SHEAR, Quantity::Force),
        _ => (DIAGRAM_AXIAL, Quantity::Force),
    };
    let fill = color.gamma_multiply(0.25);
    let stroke = Stroke::new(1.5, color);
    for (id, prof, peak_i) in profiles {
        let Some(e) = model.elements.get(&id) else {
            continue;
        };
        let Some(axis) = e.axis() else { continue };
        let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
        let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
        let u = b.sub(a).norm();
        // offset direction: positive (sagging) moments below beams, hogging above; sideways
        // (camera right, perpendicular to the axis) for columns and braces
        let side = if e.member_kind() == Some(MemberKind::Beam) {
            Z.mul(-1.0)
        } else {
            let r = pr.r.sub(u.mul(pr.r.dot(u)));
            if r.len() < 1e-6 { X } else { r.norm() }
        };
        let pts: Vec<(V3, V3)> = prof
            .iter()
            .map(|(t, v)| {
                let base = a.add(b.sub(a).mul(*t));
                (base, base.add(side.mul(v * k)))
            })
            .collect();
        for w in pts.windows(2) {
            // two triangles keep the strips convex where the diagram crosses zero
            for tri in [[w[0].0, w[1].0, w[1].1], [w[0].0, w[1].1, w[0].1]] {
                if let Some(q2) = tri
                    .iter()
                    .map(|p| pr.project(*p).map(|x| x.0))
                    .collect::<Option<Vec<_>>>()
                {
                    painter.add(Shape::convex_polygon(q2, fill, Stroke::NONE));
                }
            }
        }
        let outline: Option<Vec<Pos2>> = pts
            .iter()
            .map(|(_, o)| pr.project(*o).map(|x| x.0))
            .collect();
        if let Some(line) = outline {
            painter.add(Shape::line(line, stroke));
        }
        // the peak value, and the other end's value when it differs in sign (hogging)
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
            if let Some((p, _)) = pr.project(pts[i].1) {
                painter.text(
                    p + Vec2::new(4.0, 2.0),
                    Align2::LEFT_TOP,
                    scene.fmt.quantity(q, prof[i].1),
                    FontId::proportional(11.0),
                    color,
                );
            }
        }
    }
}

/// Legend in the bottom-right corner: utilization ramp and/or the diagram shown.
pub(crate) fn draw_legend(
    painter: &egui::Painter,
    rect: Rect,
    color: ColorMode,
    diagram: Diagram,
    legend: &Legend,
    fmt: &Formatter,
) {
    let mut rows: Vec<(Color32, String)> = vec![];
    let mut title = String::new();
    if color == ColorMode::Utilization {
        title = legend.utilization.clone();
        let f = |v: f64| fmt.number(v, 2);
        rows = vec![
            (utilization_color(0.5), format!("≤ {}", f(0.7))),
            (utilization_color(0.8), format!("{} – {}", f(0.7), f(0.9))),
            (utilization_color(0.95), format!("{} – {}", f(0.9), f(1.0))),
            (utilization_color(1.5), format!("> {}", f(1.0))),
            (NOT_CHECKED, legend.not_checked.clone()),
        ];
    }
    let diagram = match diagram {
        Diagram::Moment => Some((DIAGRAM_MOMENT, legend.moment.clone())),
        Diagram::Shear => Some((DIAGRAM_SHEAR, legend.shear.clone())),
        Diagram::Axial => Some((DIAGRAM_AXIAL, legend.axial.clone())),
        Diagram::None => None,
    };
    if rows.is_empty() && diagram.is_none() {
        return;
    }
    let line_h = 17.0;
    let n = rows.len() + usize::from(!title.is_empty()) + usize::from(diagram.is_some());
    let size = Vec2::new(190.0, n as f32 * line_h + 12.0);
    let r = Rect::from_min_size(rect.right_bottom() - size - Vec2::new(12.0, 12.0), size);
    painter.rect_filled(r, 4.0, LEGEND_BG);
    let mut y = r.top() + 6.0;
    let font = FontId::proportional(12.0);
    if !title.is_empty() {
        painter.text(
            Pos2::new(r.left() + 8.0, y),
            Align2::LEFT_TOP,
            &title,
            font.clone(),
            INK,
        );
        y += line_h;
    }
    for (c, text) in rows {
        let sw = Rect::from_min_size(Pos2::new(r.left() + 8.0, y + 2.0), Vec2::new(14.0, 11.0));
        painter.rect_filled(sw, 2.0, c);
        painter.text(
            Pos2::new(sw.right() + 8.0, y),
            Align2::LEFT_TOP,
            text,
            font.clone(),
            INK_SOFT,
        );
        y += line_h;
    }
    if let Some((c, text)) = diagram {
        let sw = Rect::from_min_size(Pos2::new(r.left() + 8.0, y + 2.0), Vec2::new(14.0, 11.0));
        painter.rect_filled(sw, 2.0, c.gamma_multiply(0.6));
        painter.text(
            Pos2::new(sw.right() + 8.0, y),
            Align2::LEFT_TOP,
            text,
            font,
            INK_SOFT,
        );
    }
}

// ------------------------------------------------------------------ navigation gizmo

const GIZMO_R: f32 = 48.0;
const AXIS_R: f32 = 10.0;

/// Gizmo axes: direction, color, label, camera (yaw, pitch) that looks from that side.
fn gizmo_axes() -> [(V3, Color32, &'static str, (f64, f64)); 6] {
    let red = AXIS_X;
    let green = AXIS_Y;
    let blue = AXIS_Z;
    let deg = |y: f64, p: f64| (y.to_radians(), p.to_radians());
    [
        (X, red, "X", deg(0.0, 0.0)),
        (V3::new(0.0, 1.0, 0.0), green, "Y", deg(90.0, 0.0)),
        (Z, blue, "Z", deg(-90.0, 89.0)),
        (X.mul(-1.0), red, "-X", deg(180.0, 0.0)),
        (V3::new(0.0, -1.0, 0.0), green, "-Y", deg(-90.0, 0.0)),
        (Z.mul(-1.0), blue, "-Z", deg(-90.0, -89.0)),
    ]
}

/// What the gizmo did this frame, and what to highlight when drawing it.
#[derive(Default)]
struct NavState {
    hovered_axis: Option<usize>,
    hovered: bool,
    hovered_button: Option<usize>,
    /// `Some(true)`: zoom to fit was asked.
    fit: Option<bool>,
}

fn gizmo_center(rect: Rect) -> Pos2 {
    Pos2::new(rect.right() - GIZMO_R - 16.0, rect.top() + GIZMO_R + 16.0)
}

/// Home (isometric) and fit buttons under the gizmo.
fn gizmo_buttons(rect: Rect) -> [Rect; 2] {
    let c = gizmo_center(rect);
    let y = c.y + GIZMO_R + 18.0;
    [
        Rect::from_center_size(Pos2::new(c.x - 15.0, y), Vec2::splat(26.0)),
        Rect::from_center_size(Pos2::new(c.x + 15.0, y), Vec2::splat(26.0)),
    ]
}

/// Screen offsets of the gizmo axes for the current camera, with their depth (+ = away).
fn gizmo_layout(cam: &Camera) -> Vec<(usize, Vec2, f64)> {
    let (r, u, f) = cam.basis();
    gizmo_axes()
        .iter()
        .enumerate()
        .map(|(i, (v, ..))| {
            let d = Vec2::new(v.dot(r) as f32, -v.dot(u) as f32) * (GIZMO_R - AXIS_R - 2.0);
            (i, d, v.dot(f))
        })
        .collect()
}

/// Handles the gizmo: clicking an axis turns the camera to look from that side, dragging on
/// the gizmo orbits, and the buttons go home (isometric) or zoom to fit.
fn nav_gizmo_input(ui: &mut Ui, rect: Rect, cam: &mut Camera) -> NavState {
    let mut st = NavState::default();
    let c = gizmo_center(rect);
    let area = Rect::from_center_size(c, Vec2::splat(GIZMO_R * 2.0));
    let resp = ui.interact(area, ui.id().with("nav-gizmo"), Sense::click_and_drag());
    let pointer = ui.input(|i| i.pointer.hover_pos());
    let inside = pointer.is_some_and(|p| p.distance(c) <= GIZMO_R);
    st.hovered = inside || resp.dragged();
    if let Some(p) = pointer {
        // front-most axis under the pointer
        let mut best: Option<(usize, f64)> = None;
        for (i, d, depth) in gizmo_layout(cam) {
            if p.distance(c + d) <= AXIS_R + 2.0 && best.is_none_or(|b| depth < b.1) {
                best = Some((i, depth));
            }
        }
        st.hovered_axis = best.map(|b| b.0);
    }
    if resp.dragged_by(PointerButton::Primary) || resp.dragged_by(PointerButton::Secondary) {
        cam.anim = None;
        let d = resp.drag_delta();
        cam.yaw -= d.x as f64 * 0.012;
        cam.pitch = (cam.pitch + d.y as f64 * 0.012).clamp(-1.55, 1.55);
    } else if resp.clicked()
        && let Some(i) = st.hovered_axis
    {
        cam.animate_to(gizmo_axes()[i].3);
    }
    for (k, b) in gizmo_buttons(rect).into_iter().enumerate() {
        let r = ui.interact(b, ui.id().with(("nav-button", k)), Sense::click());
        if r.hovered() {
            st.hovered_button = Some(k);
        }
        let r = r.on_hover_text(if k == 0 {
            "Home (isometric)"
        } else {
            "Zoom to fit (F)"
        });
        if r.clicked() {
            if k == 0 {
                cam.set_view(View::Iso);
            }
            st.fit = Some(true);
        }
    }
    if st.hovered || st.hovered_button.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    st
}

fn nav_gizmo_draw(painter: &egui::Painter, pr: &Projector, rect: Rect, st: &NavState) {
    let c = gizmo_center(rect);
    let bg = if st.hovered { GIZMO_HOVER } else { GIZMO_IDLE };
    painter.circle_filled(c, GIZMO_R, bg);
    let (r, u, f) = (pr.r, pr.u, pr.f);
    let mut axes: Vec<(usize, Vec2, f64)> = gizmo_axes()
        .iter()
        .enumerate()
        .map(|(i, (v, ..))| {
            let d = Vec2::new(v.dot(r) as f32, -v.dot(u) as f32) * (GIZMO_R - AXIS_R - 2.0);
            (i, d, v.dot(f))
        })
        .collect();
    // far axes first so the near ones are drawn on top
    axes.sort_by(|a, b| b.2.total_cmp(&a.2));
    let defs = gizmo_axes();
    for (i, d, depth) in axes {
        let (_, color, label, _) = defs[i];
        let positive = i < 3;
        let p = c + d;
        let hot = st.hovered_axis == Some(i);
        // axes pointing away are dimmer
        let fade = if depth > 0.0 { 0.55 } else { 1.0 };
        let col = color.gamma_multiply(fade);
        if positive {
            painter.line_segment([c, p], Stroke::new(2.0, col));
            painter.circle_filled(p, AXIS_R, col);
            painter.text(
                p,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.0),
                INK_DARK,
            );
        } else {
            painter.circle_filled(p, AXIS_R - 2.0, col.gamma_multiply(0.35));
            painter.circle_stroke(p, AXIS_R - 2.0, Stroke::new(1.5, col));
            if hot {
                painter.text(
                    p,
                    Align2::CENTER_CENTER,
                    label,
                    FontId::proportional(10.0),
                    INK,
                );
            }
        }
        if hot {
            painter.circle_stroke(p, AXIS_R + 2.0, Stroke::new(1.5, INK));
        }
    }
    for (k, b) in gizmo_buttons(rect).into_iter().enumerate() {
        let fill = if st.hovered_button == Some(k) {
            GIZMO_BUTTON_HOVER
        } else {
            GIZMO_BUTTON
        };
        painter.rect_filled(b, 5.0, fill);
        let icon = if k == 0 {
            crate::icons::Icon::ViewIso
        } else {
            crate::icons::Icon::ZoomFit
        };
        let tones = crate::icons::Tones {
            ink: GIZMO_INK,
            tint: GIZMO_TINT,
        };
        crate::icons::paint(
            painter,
            b.center(),
            icon,
            crate::icons::IconSize::Small,
            tones,
            None,
        );
    }
}

/// Whether `p` lies inside the polygon (even-odd rule).
fn point_in_polygon(p: Pos2, poly: &[Pos2]) -> bool {
    let mut inside = false;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ------------------------------------------------------------------ thumbnails

/// A model drawn flat for a thumbnail: shaded faces in an orthographic view, already sorted
/// back to front, in projected model units (y down), with the rectangle to frame.
pub struct Thumb {
    pub faces: Vec<(Vec<Pos2>, Color32, u8)>,
    pub frame: Rect,
}

impl Thumb {
    /// Paints the thumbnail fitted into `rect` (clipped to it).
    pub fn paint(&self, painter: &egui::Painter, rect: Rect, edge: Color32) {
        if self.frame.width() <= 0.0 || self.frame.height() <= 0.0 {
            return;
        }
        let k = (rect.width() / self.frame.width()).min(rect.height() / self.frame.height());
        let off = rect.center() - self.frame.center().to_vec2() * k;
        let p = painter.with_clip_rect(rect);
        let stroke = Stroke::new(0.5, edge);
        for (pts, fill, hide) in &self.faces {
            let q: Vec<Pos2> = pts.iter().map(|v| off + v.to_vec2() * k).collect();
            paint_face(&p, q, *fill, stroke, *hide);
        }
    }
}

/// Draws `model` for a thumbnail seen from (`yaw`, `pitch`) (radians, as the camera's). The
/// frame covers the connections' pieces when `focus_connections` (a detail), else everything.
pub fn thumbnail(model: &Model, yaw: f64, pitch: f64, focus_connections: bool) -> Thumb {
    let cam = Camera {
        yaw,
        pitch,
        ..Camera::default()
    };
    let (r, u, f) = cam.basis();
    let light = V3::new(0.35, -0.55, 0.75).norm();
    let mut faces: Vec<(f64, Vec<Pos2>, Color32, u8)> = vec![];
    let mut frame: Option<Rect> = None;
    let mut focus: Option<Rect> = None;
    let proj = |p: V3| Pos2::new(p.dot(r) as f32, -(p.dot(u)) as f32);
    for e in model.elements.values() {
        let conn = matches!(e.kind, app_api::core_bim::ElementKind::Connection { .. });
        let boxes: Vec<Boxed> = if conn {
            connection_boxes(model, e, None)
        } else {
            let fill = if app_api::components::cladding_panel(e).is_some() {
                PANEL
            } else {
                match e.material.family {
                    MaterialFamily::Steel => STEEL,
                    MaterialFamily::Concrete => CONCRETE,
                }
            };
            let (ts, te) = app_api::parts3d::trims(model, e);
            member_boxes(e)
                .into_iter()
                .map(|b| trim_box(b, ts, te))
                .flat_map(|b| split_box(b, 0.08, 40))
                .map(|(b, cut)| (b, fill, cut))
                .collect()
        };
        for (bx, fill, cut) in boxes {
            let center = bx
                .iter()
                .fold(V3::default(), |s, p| s.add(*p))
                .mul(1.0 / 8.0);
            let pts: Vec<Pos2> = bx.iter().map(|p| proj(*p)).collect();
            let r = Rect::from_points(&pts);
            frame = Some(frame.map_or(r, |f| f.union(r)));
            if conn {
                focus = Some(focus.map_or(r, |f| f.union(r)));
            }
            for fc in BOX_FACES {
                let (whole, hide) = seams(fc, cut);
                if whole {
                    continue;
                }
                let p: Vec<V3> = fc.iter().map(|&i| bx[i]).collect();
                let n = p[1].sub(p[0]).cross(p[3].sub(p[0])).norm();
                let mid = p.iter().fold(V3::default(), |s, q| s.add(*q)).mul(0.25);
                let n = if n.dot(mid.sub(center)) < 0.0 {
                    n.mul(-1.0)
                } else {
                    n
                };
                if n.dot(f) >= 0.0 {
                    continue;
                }
                let k = 0.55 + 0.45 * n.dot(light).max(0.0) as f32;
                faces.push((
                    mid.dot(f),
                    p.iter().map(|q| proj(*q)).collect(),
                    shade(fill, k),
                    hide,
                ));
            }
        }
    }
    faces.sort_by(|a, b| b.0.total_cmp(&a.0));
    let frame = match (focus_connections, focus) {
        // a detail: the connection and a little of the members around it
        (true, Some(c)) => {
            let s = c.size().max_elem().max(0.25);
            Rect::from_center_size(c.center(), egui::vec2(s, s) * 2.2)
        }
        _ => frame.unwrap_or(Rect::NOTHING),
    };
    Thumb {
        faces: faces.into_iter().map(|(_, p, c, h)| (p, c, h)).collect(),
        frame: frame.expand(frame.size().max_elem() * 0.04),
    }
}

/// Shortens a box extruded from its first face (corners 0–3) to its second (4–7) by `ts` at
/// the first and `te` at the second (m).
fn trim_box(mut b: [V3; 8], ts: f64, te: f64) -> [V3; 8] {
    if ts <= 0.0 && te <= 0.0 {
        return b;
    }
    let along = b[4].sub(b[0]);
    let len = along.len();
    if len <= ts + te + 1e-6 {
        return b;
    }
    let u = along.mul(1.0 / len);
    for i in 0..4 {
        b[i] = b[i].add(u.mul(ts));
        b[i + 4] = b[i + 4].sub(u.mul(te));
    }
    b
}

/// Cuts a box extruded from its first face (corners 0–3) to its second (4–7) into pieces no
/// longer than `seg`, so that the painter's sort sees short faces: a long web no longer hides
/// the plate bolted to it.
fn split_box(b: [V3; 8], seg: f64, max: usize) -> Vec<([V3; 8], (bool, bool))> {
    let len = b[4].sub(b[0]).len();
    let n = ((len / seg).ceil() as usize).clamp(1, max);
    if n == 1 {
        return vec![(b, (false, false))];
    }
    let at = |i: usize, k: usize| b[i].add(b[i + 4].sub(b[i]).mul(k as f64 / n as f64));
    (0..n)
        .map(|k| {
            (
                [
                    at(0, k),
                    at(1, k),
                    at(2, k),
                    at(3, k),
                    at(0, k + 1),
                    at(1, k + 1),
                    at(2, k + 1),
                    at(3, k + 1),
                ],
                (k > 0, k + 1 < n),
            )
        })
        .collect()
}

// ------------------------------------------------------------------ solids view (depth buffer)

fn rgba(c: Color32) -> [f32; 4] {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    [
        r as f32 / 255.0,
        g as f32 / 255.0,
        b as f32 / 255.0,
        a as f32 / 255.0,
    ]
}

fn f3(v: V3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// The colour an element is drawn in: utilization, material or cladding, the selection over it.
fn element_fill(e: &Element, scene: &Scene, opts: &ViewOptions) -> Color32 {
    if scene.selection.contains(&e.id) {
        return SELECTED;
    }
    match (opts.color, scene.utilization.get(&e.id)) {
        (ColorMode::Utilization, Some(u)) => utilization_color(*u),
        (ColorMode::Utilization, None) => NOT_CHECKED,
        _ if app_api::components::cladding_panel(e).is_some() => PANEL,
        _ => match e.material.family {
            MaterialFamily::Steel => STEEL,
            MaterialFamily::Concrete => CONCRETE,
        },
    }
}

/// The world → clip matrix of the projector (column-major, depth 0..1), so that the GPU pass
/// lands exactly where the painter's overlays expect it.
fn view_proj(pr: &Projector, rect: Rect) -> [[f32; 4]; 4] {
    let sx = pr.scale / (rect.width() as f64 / 2.0);
    let sy = pr.scale / (rect.height() as f64 / 2.0);
    let (near, far) = (0.05, 1.0e5);
    let a = far / (far - near);
    let b = -near * far / (far - near);
    let rows = [
        [
            pr.r.x * sx,
            pr.r.y * sx,
            pr.r.z * sx,
            -pr.r.dot(pr.eye) * sx,
        ],
        [
            pr.u.x * sy,
            pr.u.y * sy,
            pr.u.z * sy,
            -pr.u.dot(pr.eye) * sy,
        ],
        [
            pr.f.x * a,
            pr.f.y * a,
            pr.f.z * a,
            -pr.f.dot(pr.eye) * a + b,
        ],
        [pr.f.x, pr.f.y, pr.f.z, -pr.f.dot(pr.eye)],
    ];
    let mut cols = [[0.0f32; 4]; 4];
    for (i, row) in rows.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            cols[j][i] = *v as f32;
        }
    }
    cols
}

/// The model as triangles and edges for the depth-buffered pass: every element's boxes, as
/// the painter draws them.
fn gpu_scene(model: &Model, scene: &Scene, opts: &ViewOptions) -> crate::gpu3d::Scene {
    let mut out = crate::gpu3d::Scene::default();
    let edge = rgba(SOLID_EDGE);
    for e in model.elements.values() {
        let fill = element_fill(e, scene, opts);
        let boxes: Vec<([V3; 8], Color32)> =
            if matches!(e.kind, app_api::core_bim::ElementKind::Connection { .. }) {
                let plain =
                    !scene.selection.contains(&e.id) && opts.color != ColorMode::Utilization;
                connection_boxes(model, e, (!plain).then_some(fill))
                    .into_iter()
                    .map(|(b, c, _)| (b, c))
                    .collect()
            } else {
                let (ts, te) = app_api::parts3d::trims(model, e);
                member_boxes(e)
                    .into_iter()
                    .map(|b| (trim_box(b, ts, te), fill))
                    .collect()
            };
        for (bx, fill) in boxes {
            let color = rgba(fill);
            let center = bx
                .iter()
                .fold(V3::default(), |s, p| s.add(*p))
                .mul(1.0 / 8.0);
            for fc in BOX_FACES {
                let p: Vec<V3> = fc.iter().map(|&i| bx[i]).collect();
                let mid = p.iter().fold(V3::default(), |s, q| s.add(*q)).mul(0.25);
                let mut n = p[1].sub(p[0]).cross(p[3].sub(p[0]));
                if n.len() < 1e-12 {
                    n = p[2].sub(p[1]).cross(p[3].sub(p[1]));
                }
                let n = n.norm();
                let n = if n.dot(mid.sub(center)) < 0.0 {
                    n.mul(-1.0)
                } else {
                    n
                };
                let nn = [f3(n); 3];
                out.push_triangle([f3(p[0]), f3(p[1]), f3(p[2])], nn, color);
                out.push_triangle([f3(p[0]), f3(p[2]), f3(p[3])], nn, color);
            }
            for (i, j) in [
                (0, 1),
                (1, 2),
                (2, 3),
                (3, 0),
                (4, 5),
                (5, 6),
                (6, 7),
                (7, 4),
                (0, 4),
                (1, 5),
                (2, 6),
                (3, 7),
            ] {
                if bx[i].sub(bx[j]).len() > 1e-9 {
                    out.push_line(f3(bx[i]), f3(bx[j]), edge);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The solids of the example models stay within their elements' extent: a wrong section
    /// frame or outline would draw a band across the view.
    #[test]
    fn solids_stay_at_their_elements() {
        let mut s = app_api::Session::new("t", "en-US");
        let h = app_api::ExecContext::local_human(app_api::core_bim::Origin::Cli, "t");
        for text in [
            include_str!("../../../examples/mixed-frame.json"),
            include_str!("../../../examples/components.json"),
        ] {
            let cmds: Vec<app_api::Command> = serde_json::from_str(text).unwrap();
            s.execute(&cmds, &h).unwrap();
        }
        let m = s.model();
        let (lo, hi) = bounds(m).unwrap();
        for e in m.elements.values() {
            let (ts, te) = app_api::parts3d::trims(m, e);
            let cut = member_boxes(e)
                .into_iter()
                .map(|b| trim_box(b, ts, te))
                .flat_map(|b| split_box(b, 0.25, 48))
                .map(|(b, _)| b);
            for b in member_boxes(e).into_iter().chain(cut) {
                for p in b {
                    assert!(
                        p.x > lo.x - 1.0
                            && p.x < hi.x + 1.0
                            && p.y > lo.y - 1.0
                            && p.y < hi.y + 1.0
                            && p.z > lo.z - 1.0
                            && p.z < hi.z + 1.0,
                        "{}: {p:?} outside {lo:?}..{hi:?}",
                        e.label()
                    );
                }
            }
        }
    }

    /// The pointer snaps to a grid crossing on any level, else along a grid line of a level
    /// (to 5 cm), and to nothing away from the guides.
    #[test]
    fn placement_snaps_to_the_grid_on_every_level() {
        use app_api::{Command, ExecContext, Session};
        let mut s = Session::new("t", "en-US");
        let mut cmds = vec![
            Command::CreateLevel {
                name: "L0".into(),
                elevation: 0.0,
            },
            Command::CreateLevel {
                name: "L1".into(),
                elevation: 3.0,
            },
        ];
        for (n, d, o) in [
            ("1", GridDirection::X, 0.0),
            ("2", GridDirection::X, 6.0),
            ("A", GridDirection::Y, 0.0),
            ("B", GridDirection::Y, 5.0),
        ] {
            cmds.push(Command::CreateGridLine {
                name: n.into(),
                direction: d,
                offset: o,
            });
        }
        s.execute(
            &cmds,
            &ExecContext::local_human(app_api::core_bim::Origin::Cli, "t"),
        )
        .unwrap();
        let m = s.model();
        let mut cam = Camera::default();
        cam.fit(V3::new(0.0, 0.0, 0.0), V3::new(6.0, 5.0, 3.0));
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let pr = Projector::new(&cam, rect);
        let g = Guides::of(m, bounds(m));
        assert_eq!(g.zs, vec![0.0, 3.0]);
        // a crossing of the upper level
        let c = V3::new(6.0, 5.0, 3.0);
        let (at, _) = pr.project(c).unwrap();
        let hit = snap_to_guides(&pr, m, &g, at + Vec2::new(3.0, 2.0)).unwrap();
        assert!(hit.sub(c).len() < 1e-9, "{hit:?}");
        // along grid line 1 on the upper level, halfway between A and B
        let mid = V3::new(0.0, 2.5, 3.0);
        let (at, _) = pr.project(mid).unwrap();
        let hit = snap_to_guides(&pr, m, &g, at).unwrap();
        assert!(hit.x.abs() < 1e-9 && (hit.z - 3.0).abs() < 1e-9, "{hit:?}");
        assert!((hit.y - 2.5).abs() <= 0.05 + 1e-9, "{hit:?}");
        assert!(((hit.y * 20.0).round() - hit.y * 20.0).abs() < 1e-9);
        // nothing in an empty corner
        assert!(snap_to_guides(&pr, m, &g, Pos2::new(2.0, 2.0)).is_none());
    }

    #[test]
    fn projection_centers_target_and_rejects_points_behind() {
        let mut cam = Camera::default();
        cam.fit(V3::new(0.0, 0.0, 0.0), V3::new(6.0, 0.0, 3.0));
        let rect = Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0));
        let pr = Projector::new(&cam, rect);
        let (p, _) = pr.project(cam.target).unwrap();
        assert!((p - rect.center()).length() < 1e-3);
        let behind = cam.eye().add(cam.eye().sub(cam.target));
        assert!(pr.project(behind).is_none());
    }

    #[test]
    fn view_animation_takes_the_short_way_and_settles() {
        let mut cam = Camera {
            yaw: 170f64.to_radians(),
            ..Default::default()
        };
        cam.animate_to(((-170f64).to_radians(), 0.0));
        let (target, _) = cam.anim.unwrap();
        // 20° the short way, not 340° back
        assert!((target - cam.yaw).abs() < 21f64.to_radians());
        for _ in 0..200 {
            cam.step(1.0 / 60.0);
        }
        assert!(cam.anim.is_none());
        assert!((cam.yaw - target).abs() < 1e-9);
    }

    #[test]
    fn weak_axis_column_shear_is_drawn() {
        // a column bending about its weak axis: its shear is all in vz, v_max is zero
        let id = Id::new();
        let st = |x: f64| app_api::Station {
            x,
            n: 0.0,
            vy: 0.0,
            vz: 5_000.0,
            my: 5_000.0 * x,
            mz: 0.0,
            t: 0.0,
            dy: 0.0,
            dz: 0.0,
        };
        let res = AnalysisResults {
            model_revision: 0,
            solver: String::new(),
            combinations: vec![],
            members: vec![app_api::MemberResult {
                element: id,
                combination: "ULS".into(),
                limit_state: LimitState::Uls,
                n: 0.0,
                v_max: 0.0,
                m_max: 0.0,
                deflection: 0.0,
                length: 3.0,
                m_pos: 0.0,
                m_neg: 0.0,
                m_minor: 15_000.0,
                v_minor: 5_000.0,
                stations: vec![st(0.0), st(3.0)],
                strip: None,
            }],
            warnings: vec![],
            nodes: vec![],
        };
        assert_eq!(governing(&res, id, Diagram::Shear), Some(5_000.0));
        let (pts, _) = profile(&res, id, Diagram::Shear, false).expect("a diagram");
        assert!(pts.iter().all(|p| (p.1 - 5_000.0).abs() < 1e-9), "{pts:?}");
    }

    #[test]
    fn utilization_ramp() {
        assert_eq!(utilization_color(0.5), UTIL_OK);
        assert_eq!(utilization_color(1.2), UTIL_FAIL);
    }
}
