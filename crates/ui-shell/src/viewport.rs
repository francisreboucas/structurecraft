//! Viewport 3D desenhado com o `Painter` do egui.
//!
//! Barras viram sólidos extrudados ao longo do eixo (perfil I para aço de catálogo, retângulo
//! para concreto), ordenados por profundidade (algoritmo do pintor). Basta para modelos de
//! pórticos com milhares de barras; um renderizador wgpu dedicado fica para quando houver
//! lajes, ligações e cortes (ver `docs/ARQUITETURA.md`).

use std::collections::HashMap;

use app_api::PropertyResolver;
use app_api::core_bim::{Element, Id, MaterialFamily, MemberKind, Model, SectionProperties};
use app_api::i18n::{Formatter, Quantity};
use app_api::resolver::DomainResolver;
use egui::{Align2, Color32, FontId, PointerButton, Pos2, Rect, Sense, Shape, Stroke, Ui, Vec2};

// ------------------------------------------------------------------ vetores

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

// ------------------------------------------------------------------ câmera

/// Câmera em órbita (Z para cima), perspectiva.
#[derive(Debug, Clone, Copy)]
pub struct Camera {
    pub target: V3,
    /// Azimute (rad) a partir de +X.
    pub yaw: f64,
    /// Elevação (rad).
    pub pitch: f64,
    pub distance: f64,
    pub fov: f64,
}

impl Default for Camera {
    fn default() -> Self {
        let mut c = Self {
            target: V3::default(),
            yaw: 0.0,
            pitch: 0.0,
            distance: 20.0,
            fov: 40f64.to_radians(),
        };
        c.set_view(View::Iso);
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

impl Camera {
    pub fn set_view(&mut self, v: View) {
        let (yaw, pitch) = match v {
            View::Iso => (-55f64, 28f64),
            View::Front => (-90.0, 0.0),
            View::Side => (0.0, 0.0),
            View::Top => (-90.0, 89.0),
        };
        self.yaw = yaw.to_radians();
        self.pitch = pitch.to_radians();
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

    /// Enquadra a caixa [min, max].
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

    /// Ponto de tela e profundidade; `None` atrás da câmera.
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

// ------------------------------------------------------------------ cena

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorMode {
    Material,
    Utilization,
}

#[derive(Debug, Clone, Copy)]
pub struct ViewOptions {
    pub color: ColorMode,
    pub show_loads: bool,
    pub show_labels: bool,
    pub show_grid: bool,
}

impl Default for ViewOptions {
    fn default() -> Self {
        Self {
            color: ColorMode::Material,
            show_loads: true,
            show_labels: true,
            show_grid: true,
        }
    }
}

pub struct Scene<'a> {
    pub model: &'a Model,
    /// Modelo como ficaria com uma proposta aplicada (pré-visualização "fantasma").
    pub ghost: Option<&'a Model>,
    pub utilization: &'a HashMap<Id, f64>,
    pub selected: Option<Id>,
    pub fmt: &'a Formatter,
}

#[derive(Default)]
pub struct ViewportOutput {
    /// `Some(None)`: clique no vazio (limpa a seleção).
    pub clicked: Option<Option<Id>>,
    pub fit_requested: bool,
}

pub const STEEL: Color32 = Color32::from_rgb(112, 146, 182);
pub const CONCRETE: Color32 = Color32::from_rgb(178, 172, 162);
const SELECTED: Color32 = Color32::from_rgb(255, 196, 0);
const GHOST_NEW: Color32 = Color32::from_rgba_premultiplied(200, 110, 20, 150);
const GHOST_DEL: Color32 = Color32::from_rgba_premultiplied(160, 20, 20, 120);
const BG_TOP: Color32 = Color32::from_rgb(38, 44, 54);

/// Cor da taxa de utilização: verde → amarelo → laranja → vermelho.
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

/// Caixa envolvente dos eixos das barras.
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

/// Sólido de uma barra: lista de quadriláteros 3D (cada caixa = 6 faces).
fn member_boxes(e: &Element) -> Vec<[V3; 8]> {
    let Some(axis) = e.axis() else { return vec![] };
    let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
    let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
    let u = b.sub(a).norm();
    if b.sub(a).len() < 1e-9 {
        return vec![];
    }
    // "altura" da seção: perpendicular ao eixo mais próxima de Z (vigas); pilares usam Y.
    let mut h = Z.sub(u.mul(Z.dot(u)));
    if h.len() < 1e-6 {
        h = V3::new(0.0, 1.0, 0.0);
    }
    let h = h.norm();
    let w = u.cross(h).norm();
    let props: Option<SectionProperties> = DomainResolver.resolve(e).ok().map(|p| p.section);
    let (d, bf) = props.map(|s| (s.depth, s.width)).unwrap_or((0.2, 0.2));
    // retângulo [w0,w1]×[h0,h1] no plano da seção, extrudado de a até b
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
            // espessura de mesa estimada pela área: A = 2·bf·tf + (d − 2tf)·tw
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
            // normal para fora da caixa
            let mid = p.iter().fold(V3::default(), |s, q| s.add(*q)).mul(0.25);
            let n = if n.dot(mid.sub(center)) < 0.0 {
                n.mul(-1.0)
            } else {
                n
            };
            if n.dot(mid.sub(pr.eye)) >= 0.0 {
                continue; // face de costas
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

/// Desenha o viewport e trata navegação e seleção.
pub fn show(ui: &mut Ui, cam: &mut Camera, opts: &ViewOptions, scene: &Scene) -> ViewportOutput {
    let mut out = ViewportOutput::default();
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);

    // ---- navegação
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

    // ---- fundo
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
        // pavimentos: contorno tracejado + nome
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

    // ---- sólidos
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
        } else if scene.selected == Some(e.id) {
            (SELECTED, Stroke::new(1.0, Color32::from_rgb(255, 230, 120)))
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

    // ---- cargas e marcas
    let shown = scene.ghost.unwrap_or(model);
    if opts.show_loads {
        for l in shown.member_loads.values() {
            let Some(e) = shown.elements.get(&l.element) else {
                continue;
            };
            let (Some(axis), Some(MemberKind::Beam)) = (e.axis(), e.member_kind()) else {
                continue;
            };
            let col = if l.case == "G" {
                Color32::from_rgb(200, 160, 110)
            } else {
                Color32::from_rgb(110, 170, 240)
            };
            let lift = if l.case == "G" { 0.45 } else { 0.85 };
            let a = V3::new(axis.start.x, axis.start.y, axis.start.z);
            let b = V3::new(axis.end.x, axis.end.y, axis.end.z);
            let top = |t: f64, dz: f64| a.add(b.sub(a).mul(t)).add(Z.mul(dz));
            let s = Stroke::new(1.2, col);
            for i in 0..=6 {
                let t = i as f64 / 6.0;
                if let (Some((p, _)), Some((q, _))) =
                    (pr.project(top(t, lift)), pr.project(top(t, 0.18)))
                {
                    painter.arrow(p, q - p, s);
                }
            }
            if let (Some((p, _)), Some((q, _))) =
                (pr.project(top(0.0, lift)), pr.project(top(1.0, lift)))
            {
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

    gizmo(&painter, &pr, rect);

    // ---- seleção por clique: barra cujo eixo projetado está mais perto do cursor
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

fn gizmo(painter: &egui::Painter, pr: &Projector, rect: Rect) {
    let o = Pos2::new(rect.left() + 42.0, rect.bottom() - 42.0);
    for (v, c, n) in [
        (X, Color32::from_rgb(230, 80, 80), "X"),
        (V3::new(0.0, 1.0, 0.0), Color32::from_rgb(90, 200, 90), "Y"),
        (Z, Color32::from_rgb(90, 140, 240), "Z"),
    ] {
        let d = Vec2::new(v.dot(pr.r) as f32, -v.dot(pr.u) as f32) * 28.0;
        painter.line_segment([o, o + d], Stroke::new(2.0, c));
        painter.text(
            o + d * 1.25,
            Align2::CENTER_CENTER,
            n,
            FontId::proportional(11.0),
            c,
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
    fn utilization_ramp() {
        assert_eq!(utilization_color(0.5), Color32::from_rgb(80, 175, 95));
        assert_eq!(utilization_color(1.2), Color32::from_rgb(214, 50, 48));
    }
}
