//! The 3D view's solids, drawn by [`render3d::Renderer3D`] (ConstructCraft's offscreen
//! renderer) into a texture the viewport shows as an image, under its overlays (grid, marks,
//! grips, diagrams). As in ConstructCraft's `view3d.rs`, a base mesh follows the model (and the
//! colours of the view: material, utilization, a proposal's preview) and the selection is drawn
//! over it as a small highlight, so selecting does not rebuild or upload the scene; the
//! tessellation, the costly part, is rebuilt only when the geometry changes.

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};

use app_api::core_bim::{Id, Model};
use eframe::egui_wgpu::{self, wgpu};
use render3d::{CameraState, Renderer3D, SceneMesh, SolidStyle, Tessellation};
use solids::{ModelGeometry, VisualStyle};

use crate::viewport::{Camera, ColorMode};

/// What the solids are drawn from in one frame.
pub struct Frame<'a> {
    pub model: &'a Model,
    /// Identifies `model` as shown (revision and hidden elements): the geometry is rebuilt
    /// when it changes.
    pub model_key: u64,
    /// A proposal previewed over the model: its new and changed elements drawn see-through.
    pub ghost: Option<(&'a Model, u64)>,
    pub selection: &'a BTreeSet<Id>,
    pub color: ColorMode,
    pub utilization: &'a HashMap<Id, f64>,
    pub errors: &'a BTreeSet<Id>,
    /// Draw the reinforcement, the concrete see-through (RFC 0011 §8).
    pub rebar: bool,
    /// Draw the connections' plates and bolts.
    pub connections: bool,
}

/// The renderer and the meshes uploaded to it.
#[derive(Default)]
pub struct View3D {
    renderer: Option<Renderer3D>,
    texture: Option<egui::TextureId>,
    /// The solids shown, with the key they were built for (picking reads them).
    geometry: Option<(u64, ModelGeometry)>,
    tessellation: Option<(u64, Tessellation)>,
    /// The base mesh's key and where each solid sits in it.
    base: Option<u64>,
    spans: Vec<render3d::Span>,
    /// The base mesh and the selection hash the highlight was made for.
    highlight: Option<(u64, u64)>,
}

fn hash(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// The render camera of the viewport's orbit camera: the same eye, target and vertical field
/// of view, so the painter's overlays (projected by the viewport) land on the image.
pub fn camera_state(cam: &Camera) -> CameraState {
    CameraState {
        target: glam::DVec3::new(cam.target.x, cam.target.y, cam.target.z),
        // the viewport's yaw is the eye's azimuth from +X; render3d's 0 looks along +Y
        yaw_deg: -90.0 - cam.yaw.to_degrees(),
        pitch_deg: cam.pitch.to_degrees(),
        distance: cam.distance,
        projection: render3d::CameraProjection::Perspective,
    }
}

impl View3D {
    /// The solids last built (for picking).
    pub fn geometry(&self) -> Option<&ModelGeometry> {
        self.geometry.as_ref().map(|(_, g)| g)
    }

    /// The geometry of the frame: the model's solids, or with a preview the proposal's and the
    /// model's elements it deletes.
    fn geometry_key(f: &Frame) -> u64 {
        hash((f.model_key, f.ghost.map(|g| g.1), f.rebar, f.connections))
    }

    fn build_geometry(f: &Frame) -> ModelGeometry {
        let build = |m: &Model| {
            if f.rebar {
                app_api::model_solids::build_with_rebar(m)
            } else {
                app_api::model_solids::build(m)
            }
        };
        let mut geom = match f.ghost {
            None => build(f.model),
            Some((g, _)) => {
                let mut geom = build(g);
                for e in f.model.elements.values() {
                    if !g.elements.contains_key(&e.id) {
                        geom.solids
                            .extend(app_api::model_solids::element_solids(f.model, e));
                    }
                }
                geom
            }
        };
        if !f.connections {
            geom.solids
                .retain(|s| s.category != solids::Category::Connection);
        }
        geom
    }

    /// Each element's look: its material colours, the utilization ramp, or a preview's
    /// see-through additions (orange) and deletions (red); errors outlined in red.
    fn style(f: &Frame, id: Id) -> Option<SolidStyle> {
        use crate::theme::scene::{GHOST_DEL_EDGE, GHOST_NEW_EDGE, NOT_CHECKED};
        let rgb = |c: egui::Color32| [c.r(), c.g(), c.b()];
        let mut s = SolidStyle::default();
        if let Some((g, _)) = f.ghost {
            match (f.model.elements.get(&id), g.elements.get(&id)) {
                (Some(_), None) => {
                    s.color = Some(rgb(GHOST_DEL_EDGE));
                    s.transparency = Some(0.55);
                }
                (before, Some(after)) if before != Some(after) => {
                    s.color = Some(rgb(GHOST_NEW_EDGE));
                    s.transparency = Some(0.35);
                }
                _ => {}
            }
            return Some(s);
        }
        if f.color == ColorMode::Utilization {
            s.color = Some(match f.utilization.get(&id) {
                Some(u) => rgb(crate::viewport::utilization_color(*u)),
                None => rgb(NOT_CHECKED),
            });
        }
        if f.errors.contains(&id) {
            s.edges = Some(rgb(crate::theme::scene::ERROR_EDGE));
        }
        Some(s)
    }

    /// The image of the solids for a view of `rect` (points) seen by `cam`, uploading what
    /// changed; `None` without wgpu.
    pub fn render(
        &mut self,
        rs: &egui_wgpu::RenderState,
        rect: egui::Rect,
        pixels_per_point: f32,
        cam: &Camera,
        f: &Frame,
    ) -> Option<egui::TextureId> {
        let renderer = self
            .renderer
            .get_or_insert_with(|| Renderer3D::new(&rs.device));
        // the viewport paints its own background and grid under the image
        renderer.set_background(wgpu::Color::TRANSPARENT);
        renderer.set_light(None);
        let gkey = Self::geometry_key(f);
        if self.geometry.as_ref().is_none_or(|(k, _)| *k != gkey) {
            self.geometry = Some((gkey, Self::build_geometry(f)));
        }
        let geom = &self.geometry.as_ref()?.1;
        if self.tessellation.as_ref().is_none_or(|(k, _)| *k != gkey) {
            self.tessellation = Some((gkey, Tessellation::new(geom)));
            self.base = None;
        }
        let tess = &self.tessellation.as_ref()?.1;
        // the base mesh: geometry and colours (not the selection)
        let colors: Vec<(Id, u64)> = match (f.ghost.is_some(), f.color) {
            (false, ColorMode::Utilization) => f
                .utilization
                .iter()
                .map(|(id, u)| (*id, u.to_bits()))
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .collect(),
            _ => vec![],
        };
        let base_key = hash((gkey, f.color as u8, colors, f.errors));
        if self.base != Some(base_key) {
            let mut mesh = SceneMesh::build_styled(
                tess,
                &BTreeSet::new(),
                &mut |id| Self::style(f, id),
                solids::DetailLevel::Fine,
                VisualStyle::Textures,
            );
            renderer.upload(&rs.device, &mesh);
            self.spans = std::mem::take(&mut mesh.spans);
            self.base = Some(base_key);
            self.highlight = None;
        }
        // the selection, drawn over the base mesh
        let sel = hash(f.selection);
        if self.highlight != Some((base_key, sel)) {
            let highlight = (!f.selection.is_empty())
                .then(|| SceneMesh::highlight(tess, &self.spans, f.selection));
            renderer.set_highlight(&rs.device, highlight.as_ref());
            self.highlight = Some((base_key, sel));
        }
        let size = [
            (rect.width() * pixels_per_point).round().max(1.0) as u32,
            (rect.height() * pixels_per_point).round().max(1.0) as u32,
        ];
        let (view, recreated) = renderer.render(&rs.device, &rs.queue, size, &camera_state(cam))?;
        let mut r = rs.renderer.write();
        match self.texture {
            None => {
                self.texture =
                    Some(r.register_native_texture(&rs.device, view, wgpu::FilterMode::Linear));
            }
            Some(id) if recreated => {
                r.update_egui_texture_from_wgpu_texture(
                    &rs.device,
                    view,
                    wgpu::FilterMode::Linear,
                    id,
                );
            }
            Some(_) => {}
        }
        self.texture
    }
}

/// A picture of `model` by render3d, `size` pixels, seen from `yaw` and `pitch` (radians, as
/// the viewport's camera) and framing its solids, or only its connections' when `detail`,
/// with a margin around them; transparent where nothing is drawn. `None` without wgpu.
pub fn picture(
    rs: &egui_wgpu::RenderState,
    model: &Model,
    yaw: f64,
    pitch: f64,
    detail: bool,
    size: [usize; 2],
) -> Option<egui::ColorImage> {
    let geom = app_api::model_solids::build(model);
    let framed = ModelGeometry {
        solids: geom
            .solids
            .iter()
            .filter(|s| !detail || s.category == solids::Category::Connection)
            .cloned()
            .collect(),
    };
    let (lo, hi) = framed.bounds().or_else(|| geom.bounds())?;
    let mut cam = Camera {
        yaw,
        pitch,
        ..Camera::default()
    };
    let c = (lo + hi) * 0.5;
    cam.target = crate::viewport::V3::new(c.x, c.y, c.z);
    // the sphere round the framed solids inside the vertical field of view
    let radius = ((hi - lo).length() * 0.5).max(if detail { 0.12 } else { 0.5 });
    let margin = if detail { 2.2 } else { 1.1 };
    cam.distance = radius / (cam.fov * 0.5).sin() * margin;
    let tess = Tessellation::new(&geom);
    let mesh = SceneMesh::build_styled(
        &tess,
        &BTreeSet::new(),
        &mut |_| Some(SolidStyle::default()),
        solids::DetailLevel::Fine,
        VisualStyle::Textures,
    );
    let mut r = Renderer3D::new(&rs.device);
    r.set_background(wgpu::Color::TRANSPARENT);
    r.set_light(None);
    r.upload(&rs.device, &mesh);
    let px = [size[0] as u32, size[1] as u32];
    let rgba = r.render_to_rgba(&rs.device, &rs.queue, px, &camera_state(&cam))?;
    Some(egui::ColorImage::from_rgba_premultiplied(size, &rgba))
}

/// The 3D view's solids for one frame, as the viewport asks for them.
pub struct Live<'a> {
    pub view: &'a mut View3D,
    pub rs: Option<&'a egui_wgpu::RenderState>,
    pub frame: Frame<'a>,
    pub pixels_per_point: f32,
}

impl crate::viewport::SolidsView for Live<'_> {
    fn image(&mut self, rect: egui::Rect, cam: &Camera) -> Option<egui::TextureId> {
        let rs = self.rs?;
        self.view
            .render(rs, rect, self.pixels_per_point, cam, &self.frame)
    }

    fn pick(&self, ray: solids::Ray) -> Option<Id> {
        self.view.geometry()?.pick(ray, &[]).map(|(id, _)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The render camera sees from the same eye as the viewport's camera.
    #[test]
    fn cameras_agree() {
        let mut cam = Camera {
            target: crate::viewport::V3::new(1.0, 2.0, 3.0),
            distance: 10.0,
            ..Camera::default()
        };
        for (yaw, pitch) in [
            (-55.0f64, 28.0f64),
            (0.0, 10.0),
            (120.0, -20.0),
            (-90.0, 89.0),
        ] {
            cam.yaw = yaw.to_radians();
            cam.pitch = pitch.to_radians();
            let s = camera_state(&cam);
            let (cp, sp) = (cam.pitch.cos(), cam.pitch.sin());
            let ours = glam::DVec3::new(
                1.0 + 10.0 * cp * cam.yaw.cos(),
                2.0 + 10.0 * cp * cam.yaw.sin(),
                3.0 + 10.0 * sp,
            );
            assert!(
                (s.eye() - ours).length() < 1e-9,
                "{yaw} {pitch}: {:?} {ours:?}",
                s.eye()
            );
        }
    }
}
