//! 3D viewport drawn with egui's `Painter`.
//!
//! Members become solids extruded along their axis (I-shape for catalog steel, rectangle
//! for concrete), sorted by depth (painter's algorithm). This is enough for frame models
//! with thousands of members; a dedicated wgpu renderer is deferred until there are
//! slabs, connections and sections (see `docs/ARCHITECTURE.md`).

use std::collections::{BTreeSet, HashMap};

use app_api::AnalysisResults;
use app_api::PropertyResolver;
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
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            color: ColorMode::Material,
            diagram: Diagram::None,
            show_loads: true,
            show_labels: true,
            show_grid: true,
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
}

/// A grip being dragged in the 3D view: the node, the member ends at it and the plane of the
/// motion (horizontal through the node; vertical while Shift is held).
#[derive(Debug, Clone)]
pub struct GripDrag {
    origin: V3,
    ends: Vec<(Id, usize)>,
}

pub const STEEL: Color32 = Color32::from_rgb(112, 146, 182);
pub const CONCRETE: Color32 = Color32::from_rgb(178, 172, 162);
const SELECTED: Color32 = Color32::from_rgb(255, 196, 0);
const GHOST_NEW: Color32 = Color32::from_rgba_premultiplied(200, 110, 20, 150);
const GHOST_DEL: Color32 = Color32::from_rgba_premultiplied(160, 20, 20, 120);
const BG_TOP: Color32 = Color32::from_rgb(38, 44, 54);

/// Utilization ratio color: green → yellow → orange → red.
pub fn utilization_color(u: f64) -> Color32 {
    if u > 1.0 {
        Color32::from_rgb(214, 50, 48)
    } else if u > 0.9 {
        Color32::from_rgb(235, 130, 40)
    } else if u > 0.7 {
        Color32::from_rgb(222, 200, 60)
    } else {
        Color32::from_rgb(80, 175, 95)
    }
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

struct Face {
    pts: Vec<Pos2>,
    depth: f64,
    fill: Color32,
    stroke: Stroke,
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
    match (
        e.material.family,
        props.and_then(|s| s.web_thickness.map(|tw| (s, tw))),
    ) {
        (MaterialFamily::Steel, Some((s, tw))) if s.width > tw => {
            // flange thickness estimated from the area: A = 2·bf·tf + (d − 2tf)·tw
            let tf = ((s.area - d * tw) / (2.0 * (bf - tw))).clamp(0.002, d / 4.0);
            vec![
                quad(-bf / 2.0, bf / 2.0, d / 2.0 - tf, d / 2.0),
                quad(-bf / 2.0, bf / 2.0, -d / 2.0, -d / 2.0 + tf),
                quad(-tw / 2.0, tw / 2.0, -d / 2.0 + tf, d / 2.0 - tf),
            ]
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
    let light = V3::new(0.35, -0.55, 0.75).norm();
    for bx in member_boxes(e) {
        let center = bx
            .iter()
            .fold(V3::default(), |s, p| s.add(*p))
            .mul(1.0 / 8.0);
        for f in BOX_FACES {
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
    painter.add(Shape::rect_filled(rect, 0.0, BG_TOP));
    let pr = Projector::new(cam, rect);
    let model = scene.model;
    let bb = bounds(scene.ghost.unwrap_or(model)).or_else(|| bounds(model));

    if opts.show_grid {
        let (min, max) = bb.unwrap_or((V3::new(-5.0, -5.0, 0.0), V3::new(5.0, 5.0, 0.0)));
        let (x0, x1) = ((min.x - 3.0).floor(), (max.x + 3.0).ceil());
        let (y0, y1) = ((min.y - 3.0).floor(), (max.y + 3.0).ceil());
        let line = |p: V3, q: V3, s: Stroke| {
            if let (Some((a, _)), Some((b, _))) = (pr.project(p), pr.project(q)) {
                painter.line_segment([a, b], s);
            }
        };
        let thin = Stroke::new(1.0, Color32::from_rgb(52, 60, 72));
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
            let s = Stroke::new(1.0, Color32::from_rgb(90, 120, 150));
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
                    Color32::from_rgb(140, 170, 200),
                );
            }
        }
    }

    // ---- structural grid at ground level, with bubbles at both ends
    if opts.show_grid && !model.grids.is_empty() {
        let (min, max) = bb.unwrap_or((V3::new(-5.0, -5.0, 0.0), V3::new(5.0, 5.0, 0.0)));
        let gx: Vec<f64> = model
            .grids
            .values()
            .filter(|g| g.direction == GridDirection::X)
            .map(|g| g.offset)
            .collect();
        let gy: Vec<f64> = model
            .grids
            .values()
            .filter(|g| g.direction == GridDirection::Y)
            .map(|g| g.offset)
            .collect();
        let lo = |v: &[f64], m: f64| v.iter().copied().fold(m, f64::min) - 2.0;
        let hi = |v: &[f64], m: f64| v.iter().copied().fold(m, f64::max) + 2.0;
        let (x0, x1) = (lo(&gx, min.x), hi(&gx, max.x));
        let (y0, y1) = (lo(&gy, min.y), hi(&gy, max.y));
        let col = Color32::from_rgb(120, 150, 185);
        for g in model.grids.values() {
            let (a, b) = match g.direction {
                GridDirection::X => (V3::new(g.offset, y0, 0.0), V3::new(g.offset, y1, 0.0)),
                GridDirection::Y => (V3::new(x0, g.offset, 0.0), V3::new(x1, g.offset, 0.0)),
            };
            if let (Some((pa, _)), Some((pb, _))) = (pr.project(a), pr.project(b)) {
                painter.extend(Shape::dashed_line(
                    &[pa, pb],
                    Stroke::new(1.0, col),
                    12.0,
                    5.0,
                ));
                for c in [pa, pb] {
                    painter.circle(c, 10.0, BG_TOP, Stroke::new(1.2, col));
                    painter.text(
                        c,
                        Align2::CENTER_CENTER,
                        &g.name,
                        FontId::proportional(11.0),
                        Color32::WHITE,
                    );
                }
            }
        }
    }

    // ---- solids
    let mut faces = Vec::new();
    let edge = Stroke::new(0.6, Color32::from_black_alpha(90));
    let changed = |id: &Id| -> bool {
        scene
            .ghost
            .is_some_and(|g| g.elements.get(id) != model.elements.get(id))
    };
    for e in model.elements.values() {
        let base = match (opts.color, scene.utilization.get(&e.id)) {
            (ColorMode::Utilization, Some(u)) => utilization_color(*u),
            (ColorMode::Utilization, None) => Color32::from_gray(120),
            _ => match e.material.family {
                MaterialFamily::Steel => STEEL,
                MaterialFamily::Concrete => CONCRETE,
            },
        };
        let (fill, stroke) = if scene.ghost.is_some() && changed(&e.id) {
            if scene.ghost.is_some_and(|g| !g.elements.contains_key(&e.id)) {
                (GHOST_DEL, Stroke::new(1.0, Color32::from_rgb(230, 60, 60)))
            } else {
                (base.gamma_multiply(0.35), edge)
            }
        } else if scene.selection.contains(&e.id) {
            (SELECTED, Stroke::new(1.0, Color32::from_rgb(255, 230, 120)))
        } else if scene.errors.contains(&e.id) {
            (base, Stroke::new(2.0, Color32::from_rgb(235, 60, 50)))
        } else {
            (base, edge)
        };
        push_element(&mut faces, &pr, e, fill, stroke);
    }
    if let Some(g) = scene.ghost {
        for e in g.elements.values().filter(|e| changed(&e.id)) {
            push_element(
                &mut faces,
                &pr,
                e,
                GHOST_NEW,
                Stroke::new(1.0, Color32::from_rgb(255, 170, 60)),
            );
        }
    }
    faces.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    for f in faces {
        painter.add(Shape::convex_polygon(f.pts, f.fill, f.stroke));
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
                painter.circle(
                    p,
                    4.5,
                    Color32::from_gray(30),
                    Stroke::new(1.6, Color32::WHITE),
                );
            }
        }
    }

    // ---- connections: a diamond near the connected end, colored by utilization
    for e in model.elements.values() {
        let app_api::core_bim::ElementKind::Connection {
            members, params, ..
        } = &e.kind
        else {
            continue;
        };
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
                .map_or(Color32::from_rgb(240, 150, 40), |u| utilization_color(*u));
            let pts = vec![
                p + Vec2::new(0.0, -r),
                p + Vec2::new(r, 0.0),
                p + Vec2::new(0.0, r),
                p + Vec2::new(-r, 0.0),
            ];
            let stroke = Stroke::new(if selected { 2.0 } else { 1.2 }, Color32::WHITE);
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
            painter.line_segment([a, b], Stroke::new(1.5, Color32::from_rgb(255, 196, 0)));
            painter.circle_filled(b, 5.0, Color32::from_rgb(255, 196, 0));
            painter.text(
                b + Vec2::new(8.0, -8.0),
                Align2::LEFT_BOTTOM,
                format!("{:.2}, {:.2}, {:.2}", to.x, to.y, to.z),
                FontId::proportional(12.0),
                Color32::WHITE,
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
            painter.rect_filled(
                Rect::from_center_size(p, Vec2::splat(8.0)),
                1.0,
                Color32::from_rgb(255, 196, 0),
            );
            painter.rect_stroke(
                Rect::from_center_size(p, Vec2::splat(8.0)),
                1.0,
                Stroke::new(1.0, Color32::BLACK),
                egui::StrokeKind::Inside,
            );
        }
    }

    // ---- loads and marks
    let shown = scene.ghost.unwrap_or(model);
    if opts.show_loads {
        let case_color = |case: &str| match case {
            "G" => Color32::from_rgb(200, 160, 110),
            "Q" => Color32::from_rgb(110, 170, 240),
            _ => Color32::from_rgb(120, 220, 180),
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
        for e in shown.elements.values() {
            let (Some(axis), Some(name)) = (e.axis(), e.name.as_ref()) else {
                continue;
            };
            let m = V3::new(
                (axis.start.x + axis.end.x) / 2.0,
                (axis.start.y + axis.end.y) / 2.0,
                (axis.start.z + axis.end.z) / 2.0,
            );
            if let Some((p, _)) = pr.project(m) {
                let galley = painter.layout_no_wrap(
                    name.clone(),
                    FontId::proportional(12.0),
                    Color32::WHITE,
                );
                let r = Rect::from_center_size(p, galley.size() + Vec2::new(8.0, 2.0));
                painter.rect_filled(r, 3.0, Color32::from_black_alpha(150));
                painter.galley(r.min + Vec2::new(4.0, 1.0), galley, Color32::WHITE);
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

    // ---- click selection: the member whose projected axis is closest to the cursor
    if resp.clicked_by(PointerButton::Primary)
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
        out.clicked = Some(best.map(|b| b.2));
    }
    out
}

/// Governing ULS value of a member for a diagram (signed as computed by the solver).
pub(crate) fn governing(res: &AnalysisResults, id: Id, d: Diagram) -> Option<f64> {
    let pick = |r: &app_api::MemberResult| match d {
        Diagram::Moment => r.m_max,
        Diagram::Shear => r.v_max,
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
        Diagram::Shear => r.v_max,
        Diagram::Axial => r.n,
        Diagram::None => 0.0,
    };
    let r = res
        .for_element(id)
        .filter(|r| r.limit_state == LimitState::Uls)
        .max_by(|a, b| val(a).abs().total_cmp(&val(b).abs()))?;
    let pts: Vec<(f64, f64)> = if r.stations.len() >= 2 {
        let l = r.length.max(1e-9);
        // columns and braces: draw the bending axis with the larger moment
        let minor = !beam && d == Diagram::Moment && {
            let mx = |f: fn(&app_api::Station) -> f64| {
                r.stations.iter().map(|s| f(s).abs()).fold(0.0, f64::max)
            };
            mx(|s| s.my) > mx(|s| s.mz)
        };
        r.stations
            .iter()
            .map(|s| {
                let v = match d {
                    Diagram::Moment if minor => s.my,
                    Diagram::Moment => s.mz,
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
        Diagram::Moment => (Color32::from_rgb(240, 110, 90), Quantity::Moment),
        Diagram::Shear => (Color32::from_rgb(110, 200, 140), Quantity::Force),
        _ => (Color32::from_rgb(200, 140, 240), Quantity::Force),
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
            (Color32::from_gray(120), legend.not_checked.clone()),
        ];
    }
    let diagram = match diagram {
        Diagram::Moment => Some((Color32::from_rgb(240, 110, 90), legend.moment.clone())),
        Diagram::Shear => Some((Color32::from_rgb(110, 200, 140), legend.shear.clone())),
        Diagram::Axial => Some((Color32::from_rgb(200, 140, 240), legend.axial.clone())),
        Diagram::None => None,
    };
    if rows.is_empty() && diagram.is_none() {
        return;
    }
    let line_h = 17.0;
    let n = rows.len() + usize::from(!title.is_empty()) + usize::from(diagram.is_some());
    let size = Vec2::new(190.0, n as f32 * line_h + 12.0);
    let r = Rect::from_min_size(rect.right_bottom() - size - Vec2::new(12.0, 12.0), size);
    painter.rect_filled(r, 4.0, Color32::from_black_alpha(160));
    let mut y = r.top() + 6.0;
    let font = FontId::proportional(12.0);
    if !title.is_empty() {
        painter.text(
            Pos2::new(r.left() + 8.0, y),
            Align2::LEFT_TOP,
            &title,
            font.clone(),
            Color32::WHITE,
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
            Color32::from_gray(220),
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
            Color32::from_gray(220),
        );
    }
}

// ------------------------------------------------------------------ navigation gizmo

const GIZMO_R: f32 = 48.0;
const AXIS_R: f32 = 10.0;

/// Gizmo axes: direction, color, label, camera (yaw, pitch) that looks from that side.
fn gizmo_axes() -> [(V3, Color32, &'static str, (f64, f64)); 6] {
    let red = Color32::from_rgb(232, 76, 76);
    let green = Color32::from_rgb(110, 200, 80);
    let blue = Color32::from_rgb(70, 140, 245);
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
    let bg = if st.hovered {
        Color32::from_white_alpha(28)
    } else {
        Color32::from_white_alpha(10)
    };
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
                Color32::from_gray(20),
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
                    Color32::WHITE,
                );
            }
        }
        if hot {
            painter.circle_stroke(p, AXIS_R + 2.0, Stroke::new(1.5, Color32::WHITE));
        }
    }
    for (k, b) in gizmo_buttons(rect).into_iter().enumerate() {
        let fill = if st.hovered_button == Some(k) {
            Color32::from_white_alpha(40)
        } else {
            Color32::from_white_alpha(14)
        };
        painter.rect_filled(b, 5.0, fill);
        let icon = if k == 0 {
            crate::icons::Icon::ViewIso
        } else {
            crate::icons::Icon::ZoomFit
        };
        let tones = crate::icons::Tones {
            ink: Color32::from_gray(225),
            tint: Color32::from_rgb(90, 150, 230),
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn utilization_ramp() {
        assert_eq!(utilization_color(0.5), Color32::from_rgb(80, 175, 95));
        assert_eq!(utilization_color(1.2), Color32::from_rgb(214, 50, 48));
    }
}
