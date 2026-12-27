//! 3D viewport drawn with egui's `Painter`.
//!
//! Members become solids extruded along their axis (I-shape for catalog steel, rectangle
//! for concrete), sorted by depth (painter's algorithm). This is enough for frame models
//! with thousands of members; a dedicated wgpu renderer is deferred until there are
//! slabs, connections and sections (see `docs/ARCHITECTURE.md`).

use std::collections::{BTreeSet, HashMap};

use crate::stick::{self, DeformedView};
use crate::theme::scene::{self, *};
use app_api::AnalysisResults;
use app_api::core_bim::{GridDirection, Id, LimitState, MemberKind, Model};
use app_api::i18n::{Formatter, Quantity};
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

/// A concentrated moment: a curved arrow of 270° around `axis` (unit, right-hand rule) at `c`,
/// with its head at the end. Returns a point on the arc for its label.
fn moment_arc(
    painter: &egui::Painter,
    pr: &Projector,
    c: V3,
    axis: V3,
    col: Color32,
) -> Option<Pos2> {
    let helper = if axis.cross(Z).len() > 0.1 { Z } else { X };
    let e1 = axis.cross(helper).norm();
    let e2 = axis.cross(e1).norm();
    let r = 0.35;
    let n = 24;
    let end = 1.5 * std::f64::consts::PI;
    let pts: Vec<Pos2> = (0..=n)
        .map(|k| {
            let th = end * k as f64 / n as f64;
            c.add(e1.mul(r * th.cos())).add(e2.mul(r * th.sin()))
        })
        .filter_map(|p| pr.project(p))
        .map(|(p, _)| p)
        .collect();
    if pts.len() != n + 1 {
        return None;
    }
    painter.add(Shape::line(pts.clone(), Stroke::new(2.0, col)));
    let tip = pts[n];
    let v = (tip - pts[n - 2]).normalized() * 28.0;
    painter.arrow(tip - v, v, Stroke::new(2.0, col));
    Some(pts[n / 3])
}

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
            // render3d's field of view, so the image and the overlays agree
            fov: render3d::VIEW_FOV_DEG.to_radians(),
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
    /// Draw the bars of concrete elements, the concrete see-through (RFC 0011 §8).
    pub show_rebar: bool,
    /// Draw the connections: their plates and bolts, or the marker of those without pieces.
    pub show_connections: bool,
    /// Draw the analysis model (members as lines, joints, supports) instead of the solids.
    pub wireframe: bool,
    /// Draw the deformed shape.
    pub deformed: bool,
    /// How many times the displacements are magnified; `None`: chosen from the model's size.
    pub deformed_scale: Option<f64>,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            color: ColorMode::Material,
            diagram: Diagram::None,
            show_loads: true,
            show_labels: true,
            show_grid: true,
            show_rebar: false,
            show_connections: true,
            wireframe: false,
            deformed: false,
            deformed_scale: None,
        }
    }
}

/// Members shorter than this on screen (px) carry no hinge rings and no name, unless selected:
/// they show as one zooms in.
const HINGE_MIN_PX: f32 = 160.0;
const LABEL_MIN_PX: f32 = 36.0;
/// How near (px) a click must land to a connection's marker to pick it.
const CONNECTION_PICK_PX: f32 = 9.0;

/// The spots the texts over the view already hold: a text that would cover another is left
/// out, so names and load values never pile up into an unreadable heap. The first placed wins.
#[derive(Default)]
struct FreeSpots(std::cell::RefCell<Vec<Rect>>);

impl FreeSpots {
    /// Takes `r` if nothing placed is there (with a small gap).
    fn take(&self, r: Rect) -> bool {
        let mut v = self.0.borrow_mut();
        let around = r.expand(2.0);
        if v.iter().any(|o| o.intersects(around)) {
            return false;
        }
        v.push(r);
        true
    }

    /// `painter.text`, unless the spot is taken.
    fn text(
        &self,
        painter: &egui::Painter,
        pos: Pos2,
        align: Align2,
        text: impl ToString,
        font: FontId,
        color: Color32,
    ) -> bool {
        let g = painter.layout_no_wrap(text.to_string(), font, color);
        let r = align.anchor_size(pos, g.size());
        if !self.take(r) {
            return false;
        }
        painter.galley(r.min, g, color);
        true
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
    /// The deformed shape, when it is shown.
    pub deformed: Option<DeformedView<'a>>,
    /// The solver takes the bases without a condition of their own as pinned.
    pub pinned: bool,
}

/// The solids of the view (render3d): their image for the camera as it is once this frame's
/// navigation is applied, and the element a ray meets first.
pub trait SolidsView {
    fn image(&mut self, rect: Rect, cam: &Camera) -> Option<egui::TextureId>;
    fn pick(&self, ray: solids::Ray) -> Option<Id>;
}

/// A placement tool in the 3D view.
pub struct PlaceTool {
    pub kind: MemberKind,
    /// First point of a two-click member (beams, braces).
    pub pending: Option<[f64; 3]>,
    /// For columns: (level elevation, base z, top z): where a click on each level puts the
    /// column, with the tool's level ties and offsets.
    pub column_spans: Vec<(f64, f64, f64)>,
    /// A brace pattern and the corners of its panel picked so far.
    pub brace: Option<(crate::bracing::BracePattern, Vec<[f64; 3]>)>,
    /// The roof tool's corners so far (RFC 0015).
    pub roof: Option<Vec<[f64; 3]>>,
}

#[derive(Default, Clone)]
pub struct Legend {
    pub utilization: String,
    pub not_checked: String,
    pub moment: String,
    pub shear: String,
    pub axial: String,
    /// The deformed shape's row, with its scale and largest displacement; empty without it.
    pub deformed: String,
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
    /// Elements caught by a selection window (left drag on empty space).
    pub window: Option<BTreeSet<Id>>,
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
    solids: &mut dyn SolidsView,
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
        // each line on the levels it shows on, in its colour (fainter above the lowest
        // level) and line type; its bubbles on the lowest of them
        let mut bubbled: std::collections::HashSet<Id> = std::collections::HashSet::new();
        for (k, &z) in guides.zs.iter().enumerate() {
            for g in model.grids.values() {
                if !model.grid_shows_at(g, z) {
                    continue;
                }
                let base = if k == 0 { GRID } else { GRID_UPPER };
                let col = match g.look.color {
                    Some(_) if k > 0 => crate::gridstyle::color(&g.look, base).gamma_multiply(0.55),
                    _ => crate::gridstyle::color(&g.look, base),
                };
                let pts: Vec<V3> = match g.curve().points() {
                    Some(p) => p.iter().map(|q| V3::new(q[0], q[1], z)).collect(),
                    None => {
                        let (a, b) = guides.line(g.direction, g.offset, z);
                        vec![a, b]
                    }
                };
                let screen: Option<Vec<Pos2>> =
                    pts.iter().map(|p| pr.project(*p).map(|q| q.0)).collect();
                let Some(screen) = screen else { continue };
                crate::gridstyle::draw(&painter, &screen, col, 1.0, g.look.pattern);
                if !bubbled.insert(g.id) {
                    continue;
                }
                // free lines: one bubble past the end; axes: one at each end
                let ends: Vec<Pos2> = if g.shape.is_some() {
                    vec![screen[screen.len() - 1]]
                } else {
                    vec![screen[0], screen[screen.len() - 1]]
                };
                for c in ends {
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

    // ---- solids: the image of render3d (depth-buffered, MSAA), under the overlays; or the
    // analysis model as lines
    if opts.wireframe {
        draw_wireframe(&painter, &pr, opts, scene, bb);
    } else if let Some(t) = solids.image(rect, cam) {
        painter.image(
            t,
            rect,
            Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }

    // ---- the deformed shape, over the model
    let deformed_lines = match scene.deformed.filter(|_| scene.ghost.is_none()) {
        Some(d) => stick::draw_deformed(
            &painter,
            &|p| pr.project(V3::new(p[0], p[1], p[2])).map(|s| s.0),
            model,
            d,
            model.elements.keys().copied(),
            &|id| {
                if scene.selection.contains(&id) {
                    SELECTED
                } else {
                    DEFORMED
                }
            },
            scene.fmt,
        ),
        None => vec![],
    };

    // ---- hinges: a ring near each released end. Each stands for the connection at that end
    // (when the model has one): a click on it selects the connection, and they hide with it.
    let end_connections = connections_by_end(model);
    let mut markers: Vec<(Id, Pos2)> = vec![];
    for e in model.elements.values().filter(|_| opts.show_connections) {
        let (Some(axis), rel) = (e.axis(), e.releases()) else {
            continue;
        };
        if rel.is_rigid() {
            continue;
        }
        let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
        let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
        // a ring on a member a few pixels long only adds noise: they show as one zooms in
        let on_screen = match (pr.project(a), pr.project(b)) {
            (Some((pa, _)), Some((pb, _))) => pa.distance(pb),
            _ => 0.0,
        };
        if on_screen < HINGE_MIN_PX && !scene.selection.contains(&e.id) {
            continue;
        }
        let l = b.sub(a).len().max(1e-9);
        let inset = (0.25 / l).min(0.2);
        for (k, end, t) in [(0usize, rel.start, inset), (1, rel.end, 1.0 - inset)] {
            if end.is_rigid() {
                continue;
            }
            if let Some((p, _)) = pr.project(a.add(b.sub(a).mul(t))) {
                let conn = end_connections.get(&(e.id, k)).copied();
                if let Some(c) = conn {
                    markers.push((c, p));
                }
                if conn.is_some_and(|c| scene.selection.contains(&c)) {
                    painter.circle(p, 6.5, SELECTED, Stroke::new(2.0, INK));
                } else {
                    painter.circle(p, 4.5, NODE_FILL, Stroke::new(1.6, INK));
                }
            }
        }
    }

    // ---- connections without pieces to draw: a diamond near the connected end
    for e in model.elements.values().filter(|_| opts.show_connections) {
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
            markers.push((e.id, p));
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
    // texts over the view take a free spot or are left out, so they never pile up
    let free = FreeSpots::default();
    if opts.show_loads {
        let case_color = |case: &str| match case {
            "G" => LOAD_DEAD,
            "Q" => LOAD_LIVE,
            _ => LOAD_OTHER,
        };
        for l in shown.member_loads.values() {
            use app_api::core_bim::MemberLoadKind;
            let Some(e) = shown.elements.get(&l.element) else {
                continue;
            };
            // positions run from the member's i end; local directions use its analysis axes
            let (Some((i, j)), Some(axes)) = (app_api::member_ends(e), app_api::element_axes(e))
            else {
                continue;
            };
            let col = case_color(&l.case);
            let a = V3::new(i.x, i.y, i.z);
            let b = V3::new(j.x, j.y, j.z);
            let length = b.sub(a).len();
            let at = |x: f64| a.add(b.sub(a).mul(x / length.max(1e-12)));
            let u = l.direction.unit(&axes);
            let unit = V3::new(u[0], u[1], u[2]);
            let s = Stroke::new(1.2, col);
            let text = |p: Pos2, label: String| {
                free.text(
                    &painter,
                    p + Vec2::new(0.0, -3.0),
                    Align2::CENTER_BOTTOM,
                    format!("{} {label}", l.case),
                    FontId::proportional(11.0),
                    col,
                );
            };
            match l.kind {
                MemberLoadKind::Point => {
                    // one arrow at a, like a concentrated load at a joint
                    let dir = unit.mul(l.q.signum());
                    let p = at(l.a.unwrap_or(0.0).clamp(0.0, length));
                    if let (Some((t, _)), Some((h, _))) =
                        (pr.project(p.sub(dir.mul(1.2))), pr.project(p))
                    {
                        painter.arrow(t, h - t, Stroke::new(2.2, col));
                        text(t, scene.fmt.quantity(Quantity::Force, l.q.abs()));
                    }
                }
                MemberLoadKind::Moment => {
                    let c = at(l.a.unwrap_or(0.0).clamp(0.0, length));
                    if let Some(p) = moment_arc(&painter, &pr, c, unit.mul(l.q.signum()), col) {
                        text(p, scene.fmt.quantity(Quantity::Moment, l.q.abs()));
                    }
                }
                MemberLoadKind::Uniform | MemberLoadKind::Trapezoidal => {
                    // a row of arrows along the load, as long as its intensity, their tails
                    // joined by a line
                    let (x0, x1) = l.span(length).unwrap_or((0.0, length));
                    let (x0, x1) = (x0.clamp(0.0, length), x1.clamp(0.0, length));
                    let (q1, q2) = l.values();
                    let qmax = q1.abs().max(q2.abs());
                    if x1 <= x0 || qmax <= 0.0 {
                        continue;
                    }
                    let lift = if l.case == "G" { 0.45 } else { 0.85 };
                    let n = ((6.0 * (x1 - x0) / length.max(1e-12)).round() as usize).max(2);
                    let mut tails = vec![];
                    for k in 0..=n {
                        let x = x0 + (x1 - x0) * k as f64 / n as f64;
                        let q = q1 + (q2 - q1) * (x - x0) / (x1 - x0);
                        let dir = unit.mul(q.signum());
                        // the arrow of the largest intensity spans `lift`, as uniform loads do
                        let len = (lift - 0.18) * q.abs() / qmax;
                        let p = at(x);
                        let tail = p.sub(dir.mul(0.18 + len));
                        if let Some((tp, _)) = pr.project(tail) {
                            tails.push(tp);
                        }
                        if len > 0.05
                            && let (Some((tp, _)), Some((hp, _))) =
                                (pr.project(tail), pr.project(p.sub(dir.mul(0.18))))
                        {
                            painter.arrow(tp, hp - tp, s);
                        }
                    }
                    if tails.len() == n + 1 {
                        painter.add(Shape::line(tails.clone(), s));
                        let label = if l.kind == MemberLoadKind::Uniform || q1 == q2 {
                            scene.fmt.quantity(Quantity::LinearLoad, q1)
                        } else {
                            format!(
                                "{} → {}",
                                scene.fmt.quantity(Quantity::LinearLoad, q1),
                                scene.fmt.quantity(Quantity::LinearLoad, q2)
                            )
                        };
                        text(tails[n / 2], label);
                    }
                }
                MemberLoadKind::Temperature => {
                    // a small "ΔT" at mid-member
                    if let Some((p, _)) = pr.project(at(length / 2.0)) {
                        free.text(
                            &painter,
                            p + Vec2::new(0.0, -4.0),
                            Align2::CENTER_BOTTOM,
                            "ΔT",
                            FontId::proportional(11.0),
                            col,
                        );
                    }
                }
            }
        }
        // panel loads (RFC 0008): an arrow at a point, a row of arrows along a line, a
        // translucent fill of the loaded area with a few arrows, a triangle of arrows growing
        // with depth for water or soil on a wall, "ΔT" at the panel's centre
        for l in shown.panel_loads.values() {
            use app_api::core_bim::{ElementKind, PanelLoadDirection, PanelLoadKind, WallFrame};
            let Some(e) = shown.elements.get(&l.element) else {
                continue;
            };
            // the global point of panel coordinates and the direction of `normal`
            let (slab_z, wall) = match &e.kind {
                ElementKind::Slab { outline, .. } => (outline.first().map(|p| p.z), None),
                _ => (None, WallFrame::of(e)),
            };
            // a roof (RFC 0015): plan points on its plane, `normal` pressing on its top face
            let roof = match &e.kind {
                ElementKind::Roof { outline, .. } => app_api::core_bim::RoofPlane::of(outline),
                _ => None,
            };
            let to3 = |p: [f64; 2]| -> V3 {
                if let Some(r) = roof {
                    return V3::new(p[0], p[1], r.z(p[0], p[1]));
                }
                match (slab_z, wall) {
                    (Some(z), _) => V3::new(p[0], p[1], z),
                    (_, Some(w)) => {
                        let q = w.point(p);
                        V3::new(q.x, q.y, q.z)
                    }
                    _ => V3::new(p[0], p[1], 0.0),
                }
            };
            let normal = match wall {
                _ if roof.is_some() => {
                    let n = roof.map(|r| r.normal).unwrap_or([0.0, 0.0, 1.0]);
                    V3::new(-n[0], -n[1], -n[2])
                }
                Some(w) => {
                    let n = w.normal();
                    V3::new(n[0], n[1], n[2])
                }
                None if slab_z.is_some() => V3::new(0.0, 0.0, -1.0),
                None => continue,
            };
            let dir = match l.direction {
                PanelLoadDirection::Normal => normal,
                PanelLoadDirection::Gravity => V3::new(0.0, 0.0, -1.0),
                PanelLoadDirection::X => X,
                PanelLoadDirection::Y => V3::new(0.0, 1.0, 0.0),
                PanelLoadDirection::Z => V3::new(0.0, 0.0, 1.0),
            };
            let col = case_color(&l.case);
            let s = Stroke::new(1.2, col);
            let text = |p: Pos2, label: String| {
                free.text(
                    &painter,
                    p + Vec2::new(0.0, -3.0),
                    Align2::CENTER_BOTTOM,
                    format!("{} {label}", l.case),
                    FontId::proportional(11.0),
                    col,
                );
            };
            // an arrow ending at `p` along the load, `len` long; its tail on screen
            let arrow = |p: V3, q: f64, len: f64, stroke: Stroke| -> Option<Pos2> {
                let d = dir.mul(if q < 0.0 { -1.0 } else { 1.0 });
                let (tail, head) = (pr.project(p.sub(d.mul(len)))?, pr.project(p)?);
                if len > 0.05 {
                    painter.arrow(tail.0, head.0 - tail.0, stroke);
                }
                Some(tail.0)
            };
            let outline: Vec<[f64; 2]> = if l.points.is_empty() {
                app_api::core_bim::panel_outline(e).unwrap_or_default()
            } else {
                l.points.clone()
            };
            let centre = {
                let n = outline.len().max(1) as f64;
                outline
                    .iter()
                    .fold([0.0, 0.0], |c, p| [c[0] + p[0] / n, c[1] + p[1] / n])
            };
            let lift = if l.case == "G" { 0.45 } else { 0.85 };
            match l.kind {
                PanelLoadKind::Point => {
                    if let Some(p) = l.points.first()
                        && let Some(t) = arrow(to3(*p), l.q, 1.2, Stroke::new(2.2, col))
                    {
                        text(t, scene.fmt.quantity(Quantity::Force, l.q.abs()));
                    }
                }
                PanelLoadKind::Line => {
                    let (Some(a), Some(b)) = (l.points.first(), l.points.get(1)) else {
                        continue;
                    };
                    let (q1, q2) = (l.q, l.q2.unwrap_or(l.q));
                    let qmax = q1.abs().max(q2.abs());
                    if qmax <= 0.0 {
                        continue;
                    }
                    let n = 6;
                    let mut tails = vec![];
                    for k in 0..=n {
                        let u = k as f64 / n as f64;
                        let q = q1 + (q2 - q1) * u;
                        let p = to3([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]);
                        tails.extend(arrow(p, q, 0.18 + (lift - 0.18) * q.abs() / qmax, s));
                    }
                    if tails.len() == n + 1 {
                        painter.add(Shape::line(tails.clone(), s));
                        let label = if q1 == q2 {
                            scene.fmt.quantity(Quantity::LinearLoad, q1)
                        } else {
                            format!(
                                "{} → {}",
                                scene.fmt.quantity(Quantity::LinearLoad, q1),
                                scene.fmt.quantity(Quantity::LinearLoad, q2)
                            )
                        };
                        text(tails[n / 2], label);
                    }
                }
                PanelLoadKind::Hydrostatic if wall.is_some() => {
                    // arrows down the face at the area's centre, growing with depth below z0
                    let (lo, hi) = outline.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
                        (lo.min(p[1]), hi.max(p[1]))
                    });
                    let top = l.z0.unwrap_or(hi).min(hi);
                    if top <= lo {
                        continue;
                    }
                    let pmax = l.pressure_at(lo).abs().max(l.pressure_at(top).abs());
                    if pmax <= 0.0 {
                        continue;
                    }
                    let n = 6;
                    let mut tails = vec![];
                    for k in 0..=n {
                        let z = top - (top - lo) * k as f64 / n as f64;
                        let p = l.pressure_at(z);
                        tails.extend(arrow(
                            to3([centre[0], z]),
                            p,
                            (lift + 0.4) * p.abs() / pmax,
                            s,
                        ));
                    }
                    if tails.len() == n + 1 {
                        painter.add(Shape::line(tails.clone(), s));
                        if let Some(edge) = pr.project(to3([centre[0], lo])) {
                            painter.line_segment([tails[n], edge.0], s);
                        }
                        text(
                            tails[0],
                            format!(
                                "γ {}",
                                scene
                                    .fmt
                                    .quantity(Quantity::UnitWeight, l.gamma.unwrap_or(0.0))
                            ),
                        );
                    }
                }
                PanelLoadKind::Pressure | PanelLoadKind::Hydrostatic => {
                    // the loaded area filled in the load colour, outlined, with a few arrows
                    let p = l.pressure_at(slab_z.unwrap_or(0.0));
                    let screen: Option<Vec<Pos2>> = outline
                        .iter()
                        .map(|q| pr.project(to3(*q)).map(|x| x.0))
                        .collect();
                    if let Some(pts) = screen {
                        let flat: Vec<solids::DVec2> = outline
                            .iter()
                            .map(|q| solids::DVec2::new(q[0], q[1]))
                            .collect();
                        let mut mesh = egui::Mesh::default();
                        let fill = col.gamma_multiply(0.22);
                        for q in &pts {
                            mesh.colored_vertex(*q, fill);
                        }
                        for t in solids::polygon::triangulate(&flat) {
                            mesh.add_triangle(t[0] as u32, t[1] as u32, t[2] as u32);
                        }
                        painter.add(Shape::mesh(mesh));
                        painter.add(Shape::closed_line(pts, s));
                    }
                    let mut first = None;
                    for q in std::iter::once(centre).chain(
                        outline
                            .iter()
                            .take(4)
                            .map(|v| [(v[0] + centre[0]) / 2.0, (v[1] + centre[1]) / 2.0]),
                    ) {
                        let t = arrow(to3(q), p, lift, s);
                        first = first.or(t);
                    }
                    if let Some(t) = first {
                        text(t, scene.fmt.quantity(Quantity::Pressure, p.abs()));
                    }
                }
                PanelLoadKind::Temperature => {
                    if let Some((p, _)) = pr.project(to3(centre)) {
                        free.text(
                            &painter,
                            p + Vec2::new(0.0, -4.0),
                            Align2::CENTER_BOTTOM,
                            format!("{} ΔT", l.case),
                            FontId::proportional(11.0),
                            col,
                        );
                    }
                }
            }
        }
        // support movements: a short double-headed arrow at the base, along the translation
        // (or the rotation's axis when it only turns)
        for d in shown.imposed_displacements.values() {
            let t = V3::new(d.translation[0], d.translation[1], d.translation[2]);
            let r = V3::new(d.rotation[0], d.rotation[1], d.rotation[2]);
            let dir = if t.len() > 0.0 {
                t.norm()
            } else if r.len() > 0.0 {
                r.norm()
            } else {
                continue;
            };
            let base = V3::new(d.position.x, d.position.y, d.position.z);
            let col = case_color(&d.case);
            if let (Some((a, _)), Some((m, _)), Some((b, _))) = (
                pr.project(base),
                pr.project(base.add(dir.mul(0.3))),
                pr.project(base.add(dir.mul(0.6))),
            ) {
                let s = Stroke::new(2.2, col);
                painter.arrow(m, b - m, s);
                painter.arrow(m, a - m, s);
            }
        }
        // concentrated loads: one arrow of fixed length per load, pointing along the force,
        // and a curved arrow around the axis of a moment
        for l in shown.nodal_loads.values() {
            let f = V3::new(l.force[0], l.force[1], l.force[2]);
            let at = V3::new(l.position.x, l.position.y, l.position.z);
            let col = case_color(&l.case);
            let m = V3::new(l.moment[0], l.moment[1], l.moment[2]);
            if m.len() > 0.0
                && let Some(p) = moment_arc(&painter, &pr, at, m.norm(), col)
            {
                free.text(
                    &painter,
                    p + Vec2::new(0.0, -3.0),
                    Align2::CENTER_BOTTOM,
                    format!(
                        "{} {}",
                        l.case,
                        scene.fmt.quantity(Quantity::Moment, m.len())
                    ),
                    FontId::proportional(11.0),
                    col,
                );
            }
            if f.len() <= 0.0 {
                continue;
            }
            if let (Some((p, _)), Some((q, _))) =
                (pr.project(at.sub(f.norm().mul(1.2))), pr.project(at))
            {
                painter.arrow(p, q - p, Stroke::new(2.2, col));
                free.text(
                    &painter,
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
        // (selected, depth, where, name)
        let mut wanted: Vec<(bool, f64, Pos2, String)> = vec![];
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
            let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
            let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
            let selected = scene.selection.contains(&e.id);
            let (Some((pa, _)), Some((pb, _)), Some((p, depth))) = (
                pr.project(a),
                pr.project(b),
                pr.project(a.add(b.sub(a).mul(0.5))),
            ) else {
                continue;
            };
            // a member too short on screen to carry a name is left for the zoom
            if pa.distance(pb) < LABEL_MIN_PX && !selected {
                continue;
            }
            wanted.push((selected, depth, p, name));
        }
        wanted.sort_by(|x, y| y.0.cmp(&x.0).then(x.1.total_cmp(&y.1)));
        for (_, _, p, name) in wanted {
            let galley = painter.layout_no_wrap(name, FontId::proportional(12.0), INK);
            let r = Rect::from_center_size(p, galley.size() + Vec2::new(8.0, 2.0));
            if free.take(r) {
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
        // the grid's crossings, the main reference points, show while placing
        for (p, _) in level_nodes(model, &guides) {
            if let Some((s, _)) = pr.project(p) {
                painter.circle_stroke(s, 3.0, Stroke::new(1.0, GRID.gamma_multiply(0.8)));
            }
        }
        if let Some((h, node)) = hover {
            out.hover = Some([h.x, h.y, h.z]);
            let on_node = node.is_some();
            if let (Some(name), Some((s, _))) = (node, pr.project(h)) {
                crate::view2d::node_mark(&painter, s, &name);
            }
            draw_placement(&painter, &pr, tool, h, on_node, scene.fmt);
            if let Some(pts) = &tool.roof {
                crate::view2d::roof_outline_preview(
                    &painter,
                    &|p| pr.project(V3::new(p[0], p[1], p[2])).map(|s| s.0),
                    pts,
                    Some([h.x, h.y, h.z]),
                );
            }
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        }
        if resp.clicked_by(PointerButton::Primary) {
            out.point = out.hover;
        }
    }

    // ---- selection window: a left drag that starts away from the grips. Left to right
    // catches the elements wholly inside; right to left (crossing) those it touches.
    let window_id = resp.id.with("window3d");
    if scene.place.is_none() && grip.is_none() && resp.drag_started_by(PointerButton::Primary) {
        let start = ui
            .input(|i| i.pointer.press_origin())
            .or_else(|| resp.interact_pointer_pos());
        ui.data_mut(|d| d.insert_temp(window_id, start));
    }
    let window_start = ui.data(|d| d.get_temp::<Option<Pos2>>(window_id)).flatten();
    if let Some(a) = window_start {
        if let Some(b) = pointer {
            let r = Rect::from_two_pos(a, b);
            let crossing = b.x < a.x;
            painter.rect_filled(r, 0.0, SELECTED.gamma_multiply(0.08));
            if crossing {
                let c = [
                    r.left_top(),
                    r.right_top(),
                    r.right_bottom(),
                    r.left_bottom(),
                    r.left_top(),
                ];
                painter.extend(Shape::dashed_line(&c, Stroke::new(1.0, SELECTED), 6.0, 4.0));
            } else {
                painter.rect_stroke(r, 0.0, Stroke::new(1.0, SELECTED), egui::StrokeKind::Inside);
            }
            if resp.drag_stopped() {
                out.window = Some(window_select(model, &pr, &markers, r, crossing));
            }
        }
        if resp.drag_stopped() || !resp.dragged() {
            ui.data_mut(|d| d.remove::<Option<Pos2>>(window_id));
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
        // the deformed line of a member picks it too
        for (id, line) in &deformed_lines {
            let d = line
                .windows(2)
                .map(|w| seg_dist(pos, w[0], w[1]))
                .fold(f32::INFINITY, f32::min);
            if d < 10.0 && best.is_none_or(|(bd, _, _)| d < bd) {
                best = Some((d, 0.0, *id));
            }
        }
        if opts.wireframe {
            // slabs, roofs and plates have no axis: their outline picks them
            for e in model.elements.values().filter(|_| best.is_none()) {
                let (pts, closed) = window_points(e);
                let pts: Option<Vec<Pos2>> =
                    pts.iter().map(|p| pr.project(*p).map(|q| q.0)).collect();
                if let Some(p) = pts.filter(|p| closed && p.len() >= 3)
                    && (0..p.len()).any(|i| seg_dist(pos, p[i], p[(i + 1) % p.len()]) < 6.0)
                {
                    best = Some((6.0, 0.0, e.id));
                    break;
                }
            }
        } else {
            // the solid under the cursor (the nearest face along the ray, as ConstructCraft
            // picks) wins over the members whose axes pass near it
            let c = rect.center();
            let ray = render3d::pick_ray(
                &crate::view3d::camera_state(cam),
                rect.width() / rect.height(),
                (pos.x - c.x) / (rect.width() / 2.0),
                (c.y - pos.y) / (rect.height() / 2.0),
            );
            if let Some(id) = solids.pick(ray) {
                best = Some((0.0, 0.0, id));
            }
        }
        // a connection's marker is drawn over everything: within reach it takes the click
        if let Some((id, _)) = markers
            .iter()
            .map(|(id, p)| (*id, p.distance(pos)))
            .filter(|(_, d)| *d <= CONNECTION_PICK_PX)
            .min_by(|a, b| a.1.total_cmp(&b.1))
        {
            best = Some((0.0, 0.0, id));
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

/// The analysis model as lines: members along their axes with a joint at each end, supports at
/// the bases, and the outlines of what has no axis (slabs, roofs, walls' faces). With the
/// deformed shape on, the members are faint so that it stands out.
fn draw_wireframe(
    painter: &egui::Painter,
    pr: &Projector,
    opts: &ViewOptions,
    scene: &Scene,
    bb: Option<(V3, V3)>,
) {
    let project = |p: [f64; 3]| pr.project(V3::new(p[0], p[1], p[2])).map(|s| s.0);
    let shown = scene.ghost.unwrap_or(scene.model);
    let size = bb.map(|(a, b)| b.sub(a).len()).unwrap_or(10.0);
    for (at, kind) in stick::supports(shown, scene.pinned) {
        stick::draw_support_3d(painter, &project, at, kind, (size * 0.06).clamp(0.3, 1.0));
    }
    let faded = scene.deformed.is_some() && scene.ghost.is_none();
    let color = |e: &app_api::core_bim::Element| -> Color32 {
        if let Some(g) = scene.ghost {
            return match (scene.model.elements.get(&e.id), g.elements.get(&e.id)) {
                (Some(_), None) => GHOST_DEL_EDGE,
                (before, Some(after)) if before != Some(after) => GHOST_NEW_EDGE,
                _ => STICK,
            };
        }
        if scene.selection.contains(&e.id) {
            SELECTED
        } else if scene.errors.contains(&e.id) {
            ERROR_EDGE
        } else {
            let c = match (opts.color, scene.utilization.get(&e.id)) {
                (ColorMode::Utilization, Some(u)) => utilization_color(*u),
                (ColorMode::Utilization, None) => NOT_CHECKED,
                _ => STICK,
            };
            if faded { c.gamma_multiply(0.4) } else { c }
        }
    };
    // what a proposal deletes is drawn with what it leaves
    let deleted = scene
        .model
        .elements
        .values()
        .filter(|e| scene.ghost.is_some_and(|g| !g.elements.contains_key(&e.id)));
    let mut joints: BTreeSet<[i64; 3]> = BTreeSet::new();
    let mut dots: Vec<Pos2> = vec![];
    for e in shown.elements.values().chain(deleted) {
        let col = color(e);
        if let Some(axis) = e.axis() {
            let ends = [axis.start, axis.end];
            let screen = ends.map(|p| project([p.x, p.y, p.z]));
            if let [Some(a), Some(b)] = screen {
                painter.line_segment([a, b], Stroke::new(2.5, col));
            }
            for (p, s) in ends.iter().zip(screen) {
                // one dot a joint (to the millimetre)
                let key = [p.x, p.y, p.z].map(|v| (v * 1e3).round() as i64);
                if joints.insert(key) {
                    dots.extend(s);
                }
            }
        }
        let outline: Vec<V3> = match app_api::core_bim::WallFrame::of(e) {
            Some(w) => app_api::core_bim::panel_outline(e)
                .unwrap_or_default()
                .into_iter()
                .map(|p| {
                    let q = w.point(p);
                    V3::new(q.x, q.y, q.z)
                })
                .collect(),
            None => match window_points(e) {
                (pts, true) => pts,
                _ => vec![],
            },
        };
        let pts: Option<Vec<Pos2>> = outline
            .iter()
            .map(|p| pr.project(*p).map(|q| q.0))
            .collect();
        if let Some(p) = pts.filter(|p| p.len() >= 3) {
            painter.add(Shape::closed_line(
                p,
                Stroke::new(1.2, col.gamma_multiply(0.7)),
            ));
        }
    }
    let dot = if faded {
        JOINT.gamma_multiply(0.5)
    } else {
        JOINT
    };
    for p in dots {
        painter.circle_filled(p, 3.5, dot);
    }
}

/// Each connection by the member end it sits at: (its first member, 0 start / 1 end).
fn connections_by_end(model: &Model) -> std::collections::HashMap<(Id, usize), Id> {
    use app_api::steel_domain::connection::{ConnectionSpec, MemberEnd};
    let mut map = std::collections::HashMap::new();
    for e in model.elements.values() {
        let app_api::core_bim::ElementKind::Connection {
            members, params, ..
        } = &e.kind
        else {
            continue;
        };
        let (Some(m), Ok(spec)) = (members.first(), ConnectionSpec::from_params(params)) else {
            continue;
        };
        let Some(axis) = model.elements.get(m).and_then(|m| m.axis()) else {
            continue;
        };
        let k = match spec.end(axis.start.z, axis.end.z) {
            MemberEnd::Start => 0,
            MemberEnd::End => 1,
        };
        map.entry((*m, k)).or_insert(e.id);
    }
    map
}

/// The points of an element a selection window looks at, and whether they close a polygon
/// (slabs and plates). Connections are left to their markers.
fn window_points(e: &app_api::core_bim::Element) -> (Vec<V3>, bool) {
    use app_api::core_bim::ElementKind as K;
    let v = |p: &app_api::core_bim::Point3| V3::new(p.x, p.y, p.z);
    match &e.kind {
        K::Member { axis, .. } | K::StripFooting { axis, .. } => {
            (vec![v(&axis.start), v(&axis.end)], false)
        }
        K::Slab { outline, .. } | K::Plate { outline, .. } | K::Roof { outline, .. } => {
            (outline.iter().map(v).collect(), true)
        }
        K::Footing { position, .. } | K::PileCap { position, .. } => (vec![v(position)], false),
        K::Pile {
            position, length, ..
        } => {
            let top = v(position);
            (vec![top, top.sub(V3::new(0.0, 0.0, *length))], false)
        }
        _ => (vec![], false),
    }
}

fn segment_hits_rect(a: Pos2, b: Pos2, r: Rect) -> bool {
    if r.contains(a) || r.contains(b) {
        return true;
    }
    let cross = |p: Pos2, q: Pos2, u: Pos2, w: Pos2| {
        let d = |o: Pos2, x: Pos2, y: Pos2| (x - o).x * (y - o).y - (x - o).y * (y - o).x;
        let (d1, d2) = (d(p, q, u), d(p, q, w));
        let (d3, d4) = (d(u, w, p), d(u, w, q));
        d1 * d2 < 0.0 && d3 * d4 < 0.0
    };
    let c = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    (0..4).any(|i| cross(a, b, c[i], c[(i + 1) % 4]))
}

fn polygon_contains(poly: &[Pos2], p: Pos2) -> bool {
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.y > p.y) != (b.y > p.y) && p.x < (b.x - a.x) * (p.y - a.y) / (b.y - a.y) + a.x {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// The elements a selection window catches: wholly inside it, or (`crossing`) touching it.
/// An element with a point behind the camera is never wholly inside.
fn window_select(
    model: &Model,
    pr: &Projector,
    markers: &[(Id, Pos2)],
    r: Rect,
    crossing: bool,
) -> BTreeSet<Id> {
    let mut ids = BTreeSet::new();
    for e in model.elements.values() {
        let (pts, closed) = window_points(e);
        if pts.is_empty() {
            continue;
        }
        let proj: Vec<Option<Pos2>> = pts.iter().map(|p| pr.project(*p).map(|q| q.0)).collect();
        let hit = if crossing {
            let s: Vec<Pos2> = proj.iter().flatten().copied().collect();
            let n = s.len();
            let edges = if closed { n } else { n.saturating_sub(1) };
            s.iter().any(|p| r.contains(*p))
                || (0..edges).any(|i| segment_hits_rect(s[i], s[(i + 1) % n], r))
                || (closed && n >= 3 && polygon_contains(&s, r.center()))
        } else {
            proj.iter().all(|p| p.is_some_and(|p| r.contains(p)))
        };
        if hit {
            ids.insert(e.id);
        }
    }
    ids.extend(
        markers
            .iter()
            .filter(|(_, p)| r.contains(*p))
            .map(|(id, _)| *id),
    );
    ids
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
                .filter(|g| g.shape.is_none() && g.direction == d)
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

/// The grid's crossings on every level (each line only between its levels), with their names.
fn level_nodes(model: &Model, g: &Guides) -> Vec<(V3, String)> {
    let mut v = vec![];
    for &z in &g.zs {
        for n in model.grid_nodes_at(z) {
            let name = crate::gridstyle::node_name(model, &n);
            v.push((V3::new(n.at[0], n.at[1], z), name));
        }
    }
    v
}

/// The point the pointer snaps to, and the grid crossing's name when it is one. The grid's
/// crossings on the levels come first (within 18 px they win over any nearer point); then a
/// member end (the nearest within 14 px); else a point along a grid line on a level (within
/// 8 px, rounded to 5 cm along it). Nothing away from the guides: in 3D a free point has no
/// depth.
fn snap_to_guides(
    pr: &Projector,
    model: &Model,
    g: &Guides,
    pos: Pos2,
) -> Option<(V3, Option<String>)> {
    let node = level_nodes(model, g)
        .into_iter()
        .filter_map(|(p, n)| pr.project(p).map(|(s, d)| (p, n, s.distance(pos), d)))
        .filter(|(.., px, _)| *px <= crate::gridstyle::NODE_SNAP_PX)
        .min_by(|a, b| a.2.total_cmp(&b.2).then(a.3.total_cmp(&b.3)));
    if let Some((p, name, ..)) = node {
        return Some((p, Some(name)));
    }
    let mut points: Vec<V3> = vec![];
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
        return Some((p, None));
    }
    // along a grid line: the point of the line closest to the pointer's ray
    let (o, d) = pr.ray(pos);
    let mut found: Option<(f32, V3)> = None;
    for &z in &g.zs {
        for gl in model.grids.values().filter(|gl| gl.shape.is_none()) {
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
    found.map(|(_, p)| (p, None))
}

/// The snapped point and what the next click would place: a column's axis between its levels,
/// or the line from the first point of a beam or brace, with its length.
fn draw_placement(
    painter: &egui::Painter,
    pr: &Projector,
    tool: &PlaceTool,
    h: V3,
    on_node: bool,
    f: &Formatter,
) {
    let Some((c, _)) = pr.project(h) else { return };
    // a grid crossing has its own target (see `view2d::node_mark`)
    if !on_node {
        let thin = Stroke::new(1.0, SNAP);
        painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
        painter.line_segment([c - Vec2::new(10.0, 0.0), c + Vec2::new(10.0, 0.0)], thin);
        painter.line_segment([c - Vec2::new(0.0, 10.0), c + Vec2::new(0.0, 10.0)], thin);
    }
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
    if let Some((pattern, pts)) = &tool.brace {
        crate::bracing::draw_preview(
            painter,
            &|p| pr.project(V3::new(p[0], p[1], p[2])).map(|q| q.0),
            *pattern,
            pts,
            Some([h.x, h.y, h.z]),
            SNAP,
        );
        return;
    }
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
    // every strip goes into one plain mesh, drawn under the outlines and the values
    let mut mesh = egui::epaint::Mesh::default();
    let mut over: Vec<Shape> = vec![];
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
            let quad = [w[0].0, w[1].0, w[1].1, w[0].1]
                .iter()
                .map(|p| pr.project(*p).map(|x| x.0))
                .collect::<Option<Vec<_>>>();
            if let Some(q) = quad {
                strip_quad(&mut mesh, [q[0], q[1], q[2], q[3]], fill);
            }
        }
        let outline: Option<Vec<Pos2>> = pts
            .iter()
            .map(|(_, o)| pr.project(*o).map(|x| x.0))
            .collect();
        if let Some(line) = outline.map(dedup_px)
            && line.len() >= 2
        {
            over.push(Shape::line(line, stroke));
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
                let galley = painter.layout_no_wrap(
                    scene.fmt.quantity(q, prof[i].1),
                    FontId::proportional(11.0),
                    color,
                );
                over.push(Shape::galley(p + Vec2::new(4.0, 2.0), galley, color));
            }
        }
    }
    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
    painter.extend(over);
}

/// One segment of a diagram strip (base start, base end, offset end, offset start, on screen)
/// as two plain triangles. Not `Shape::convex_polygon`: its anti-aliased edge pushes each
/// vertex out by 1/sin of half its angle, so the sliver triangles of a strip near zero, or
/// seen edge-on, threw spikes across the whole view.
pub(crate) fn strip_quad(mesh: &mut egui::epaint::Mesh, q: [Pos2; 4], fill: Color32) {
    let i = mesh.vertices.len() as u32;
    for p in q {
        mesh.colored_vertex(p, fill);
    }
    // two triangles cover the strip also where the diagram crosses zero (a crossed quad)
    mesh.add_triangle(i, i + 1, i + 2);
    mesh.add_triangle(i, i + 2, i + 3);
}

/// The points without those that repeat the one before (within a tenth of a pixel): a line
/// through the same point three times has no direction there, and egui draws it to infinity.
pub(crate) fn dedup_px(pts: Vec<Pos2>) -> Vec<Pos2> {
    let mut out: Vec<Pos2> = Vec::with_capacity(pts.len());
    for p in pts {
        if out.last().is_none_or(|q| q.distance(p) > 0.1) {
            out.push(p);
        }
    }
    out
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
    let last: Vec<(Color32, String)> = diagram
        .map(|(c, t)| (c.gamma_multiply(0.6), t))
        .into_iter()
        .chain((!legend.deformed.is_empty()).then(|| (DEFORMED, legend.deformed.clone())))
        .collect();
    if rows.is_empty() && last.is_empty() {
        return;
    }
    let line_h = 17.0;
    let n = rows.len() + usize::from(!title.is_empty()) + last.len();
    // as wide as the longest of the rows below the ramp
    let wide = last
        .iter()
        .map(|(_, t)| {
            let g = painter.layout_no_wrap(t.clone(), FontId::proportional(12.0), INK);
            g.size().x + 38.0
        })
        .fold(190.0, f32::max);
    let size = Vec2::new(wide, n as f32 * line_h + 12.0);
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
    for (c, text) in last {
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
#[cfg(test)]
mod tests {

    /// The bug of the 3D diagrams: a sliver strip (a value near zero, or a strip seen almost
    /// edge-on) tessellated as an anti-aliased convex polygon puts a vertex hundreds of pixels
    /// away; as a plain mesh every vertex stays on the strip. Repeated outline points go.
    #[test]
    fn diagram_strips_stay_where_they_are_drawn() {
        use egui::epaint::{Mesh, TessellationOptions, Tessellator};
        let sliver = [
            Pos2::new(100.0, 100.0),
            Pos2::new(400.0, 100.0),
            Pos2::new(400.0, 100.05),
            Pos2::new(100.0, 100.0),
        ];
        let far = |m: &Mesh| {
            m.vertices
                .iter()
                .map(|v| (v.pos.x - 250.0).abs().max((v.pos.y - 100.0).abs()))
                .fold(0.0, f32::max)
        };
        let mut tess = Tessellator::new(1.0, TessellationOptions::default(), [1, 1], vec![]);
        let mut old = Mesh::default();
        tess.tessellate_shape(
            Shape::convex_polygon(sliver[..3].to_vec(), Color32::RED, Stroke::NONE),
            &mut old,
        );
        assert!(far(&old) > 1000.0, "the old way spiked: {}", far(&old));
        let mut mesh = Mesh::default();
        strip_quad(&mut mesh, sliver, Color32::RED);
        let mut new = Mesh::default();
        tess.tessellate_shape(Shape::mesh(mesh), &mut new);
        assert!(far(&new) <= 151.0, "{}", far(&new));
        assert_eq!(new.indices.len(), 6);

        let line = dedup_px(vec![
            Pos2::new(0.0, 0.0),
            Pos2::new(0.0, 0.0),
            Pos2::new(0.0, 0.05),
            Pos2::new(5.0, 0.0),
        ]);
        assert_eq!(line, vec![Pos2::new(0.0, 0.0), Pos2::new(5.0, 0.0)]);
    }

    use super::*;

    /// Panel loads (RFC 0008) are drawn on their slab or wall with their values: an arrow at a
    /// point, a row along a line, a filled area, water against a wall, "ΔT".
    #[test]
    fn panel_loads_are_drawn() {
        use app_api::{Command, ExecContext, Session};
        struct NoSolids;
        impl SolidsView for NoSolids {
            fn image(&mut self, _: Rect, _: &Camera) -> Option<egui::TextureId> {
                None
            }
            fn pick(&self, _: solids::Ray) -> Option<Id> {
                None
            }
        }
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            {"op": "create_slab", "level": "L1", "name": "L1A", "thickness": 0.12,
             "outline": [[0, 0], [6, 0], [6, 5], [0, 5]], "material": "C30"},
            {"op": "create_wall", "start": [10, 0], "end": [14, 0], "base": 0, "top": 3,
             "thickness": 0.2, "material": "C30", "name": "PAR1"},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "kind": "point",
             "q": 10000, "points": [[2.5, 2]]},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "kind": "line",
             "q": 5000, "points": [[0, 4], [6, 4]]},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "q": 3000,
             "points": [[0, 0], [2, 0], [2, 1.5], [0, 1.5]]},
            {"op": "add_panel_load", "element": "PAR1", "case": "Q", "kind": "hydrostatic",
             "gamma": 10000, "z0": 3},
            {"op": "add_panel_load", "element": "PAR1", "case": "Q", "kind": "temperature",
             "dt": 10}
        ]))
        .unwrap();
        s.execute(
            &cmds,
            &ExecContext::local_human(app_api::core_bim::Origin::Cli, "t"),
        )
        .unwrap();
        let m = s.model();
        let mut cam = Camera::default();
        cam.fit(V3::new(0.0, 0.0, 0.0), V3::new(14.0, 5.0, 3.0));
        let fmt = Formatter::new(app_api::i18n::Locale::EnUs, app_api::i18n::UnitSystem::SiKn);
        let (u, sel, err) = (HashMap::new(), BTreeSet::new(), BTreeSet::new());
        let scene = Scene {
            model: m,
            ghost: None,
            utilization: &u,
            selection: &sel,
            errors: &err,
            results: None,
            fmt: &fmt,
            legend: Legend::default(),
            place: None,
            deformed: None,
            pinned: false,
        };
        let ctx = egui::Context::default();
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(1200.0, 800.0))),
            ..Default::default()
        };
        let mut full = ctx.run_ui(input, |ui| {
            show(
                ui,
                &mut cam,
                &ViewOptions::default(),
                &scene,
                &mut None,
                &mut NoSolids,
            );
        });
        full.textures_delta.clear();
        fn collect(s: &Shape, out: &mut Vec<String>, meshes: &mut usize) {
            match s {
                Shape::Text(t) => out.push(t.galley.text().to_string()),
                Shape::Mesh(_) => *meshes += 1,
                Shape::Vec(v) => v.iter().for_each(|s| collect(s, out, meshes)),
                _ => {}
            }
        }
        let (mut texts, mut meshes) = (vec![], 0);
        for c in &full.shapes {
            collect(&c.shape, &mut texts, &mut meshes);
        }
        for want in [
            "Q 10.00 kN",
            "Q 5.00 kN/m",
            "Q 3.00 kPa",
            "Q γ 10.00 kN/m³",
            "Q ΔT",
        ] {
            assert!(texts.iter().any(|t| t == want), "{want} not in {texts:?}");
        }
        assert!(meshes >= 1, "the loaded area is filled");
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
                look: None,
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
        let (hit, name) = snap_to_guides(&pr, m, &g, at + Vec2::new(3.0, 2.0)).unwrap();
        assert!(name.is_some(), "a crossing is named");
        assert!(hit.sub(c).len() < 1e-9, "{hit:?}");
        // along grid line 1 on the upper level, halfway between A and B
        let mid = V3::new(0.0, 2.5, 3.0);
        let (at, _) = pr.project(mid).unwrap();
        let (hit, _) = snap_to_guides(&pr, m, &g, at).unwrap();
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
            reactions: vec![],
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
