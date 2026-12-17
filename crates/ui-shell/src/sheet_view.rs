//! The sheet view (RFC 0017 §8): the paper as it will be printed, drawn from the same
//! `Drawing` the PDF and the DXF are written from, with the items picked and moved on it.
//!
//! Places are millimetres from the paper's lower left corner, as in the project. Texts are
//! stretched to the width they have in the PDF, so what fits here fits there.

use std::collections::HashMap;
use std::sync::Arc;

use app_api::core_bim::{Id, ImageFile};
use app_api::deliverables::drawing::{DASHES, Drawing, Item, Rect, Shape, Text, line_width, rgb};
use app_api::deliverables::{drawing, fonts, images, sheets::Composed};
use egui::{Color32, PointerButton, Pos2, Sense, Stroke, Ui, Vec2, pos2, vec2};

use crate::theme::scene::{BG_2D, PAPER, PAPER_INK, SELECTED};

/// How near an edge catches the one being moved (points).
const CATCH: f64 = 7.0;
/// Texts with capitals lower than this are drawn as a line (points).
const LEGIBLE: f64 = 2.5;

type P = [f64; 2];

/// Pan and zoom: the point of the paper at the centre (mm) and points per millimetre.
#[derive(Debug, Clone, Default)]
pub struct Cam {
    pub center: P,
    pub scale: f64,
    /// The sheet and its size when it was last fitted.
    pub fitted: Option<(Id, P)>,
    /// The panel it was fitted to, until the user pans or zooms: the sheet follows its size.
    room: Option<Vec2>,
    drag: Option<Drag>,
}

#[derive(Debug, Clone)]
enum Drag {
    /// An item, from where the pointer took it.
    Item { item: Id, from: P },
    /// A corner of the window a view is being cropped to.
    Window(P),
}

/// Something about to be placed, drawn under the pointer.
#[derive(Debug, Clone)]
pub struct Ghost {
    pub drawing: Drawing,
    pub size: P,
}

pub struct Scene<'a> {
    pub id: Id,
    pub composed: &'a Composed,
    /// The frame's corners (mm).
    pub frame: Rect,
    pub selected: Option<Id>,
    /// What a click places, or what is being dragged onto the sheet.
    pub ghost: Option<&'a Ghost>,
    /// The item being cropped with a window.
    pub crop: Option<Id>,
    pub color: bool,
}

#[derive(Default)]
pub struct Output {
    /// `Some(None)`: a click on empty paper.
    pub clicked: Option<Option<Id>>,
    pub opened: Option<Id>,
    /// An item dragged to a new place.
    pub moved: Option<(Id, P)>,
    /// Where the ghost was left by a click.
    pub placed: Option<P>,
    /// Where the ghost would be left now.
    pub ghost_at: Option<P>,
    /// The window drawn over the item being cropped.
    pub window: Option<Rect>,
    pub context: Option<Option<Id>>,
    pub response: Option<egui::Response>,
}

/// Paper to screen.
#[derive(Clone, Copy)]
pub struct Screen {
    /// Where the paper's origin is.
    pub origin: Pos2,
    /// Points per millimetre.
    pub scale: f64,
}

impl Screen {
    fn of(cam: &Cam, rect: egui::Rect) -> Screen {
        let c = rect.center();
        Screen {
            origin: pos2(
                c.x - (cam.center[0] * cam.scale) as f32,
                c.y + (cam.center[1] * cam.scale) as f32,
            ),
            scale: cam.scale,
        }
    }

    /// The paper centred in `rect`, with room around it.
    pub fn fit(size: P, rect: egui::Rect, room: f32) -> Screen {
        let k = f64::from((rect.width() - 2.0 * room).max(10.0)) / size[0];
        let scale = k.min(f64::from((rect.height() - 2.0 * room).max(10.0)) / size[1]);
        let half = vec2((size[0] * scale) as f32, -(size[1] * scale) as f32) / 2.0;
        Screen {
            origin: rect.center() - half,
            scale,
        }
    }

    pub fn pos(&self, p: P) -> Pos2 {
        self.origin + vec2((p[0] * self.scale) as f32, -(p[1] * self.scale) as f32)
    }

    fn paper(&self, p: Pos2) -> P {
        [
            f64::from(p.x - self.origin.x) / self.scale,
            f64::from(self.origin.y - p.y) / self.scale,
        ]
    }

    fn rect(&self, [a, b]: Rect) -> egui::Rect {
        egui::Rect::from_two_pos(self.pos(a), self.pos(b))
    }
}

// --------------------------------------------------------------------------------- painting

/// The project's images as textures; one is made again when its file changes.
#[derive(Default)]
pub struct Textures(HashMap<String, (String, Option<egui::TextureHandle>)>);

impl Textures {
    fn get(
        &mut self,
        ctx: &egui::Context,
        files: &std::collections::BTreeMap<String, ImageFile>,
        name: &str,
    ) -> Option<egui::TextureId> {
        let f = files.get(name)?;
        let known = self.0.get(name).is_some_and(|(png, _)| *png == f.png);
        if !known {
            let t = images::pixels(f).ok().map(|p| {
                let size = [p.width as usize, p.height as usize];
                let image = egui::ColorImage::from_rgba_unmultiplied(size, &p.rgba);
                ctx.load_texture(format!("sheet-image-{name}"), image, Default::default())
            });
            self.0.insert(name.into(), (f.png.clone(), t));
        }
        self.0.get(name)?.1.as_ref().map(egui::TextureHandle::id)
    }
}

/// How a drawing is painted.
pub struct Look<'a> {
    pub color: bool,
    /// Everything in this colour instead.
    pub tint: Option<Color32>,
    pub files: &'a std::collections::BTreeMap<String, ImageFile>,
}

/// Paints shapes of `d`, moved by `by` (mm).
pub fn paint<'a>(
    painter: &egui::Painter,
    sc: &Screen,
    d: &Drawing,
    items: impl Iterator<Item = &'a Item>,
    by: P,
    look: &Look,
    textures: &mut Textures,
) {
    let clip = painter.clip_rect();
    let at = |p: &P| sc.pos([p[0] + by[0], p[1] + by[1]]);
    let seen = |pts: &[Pos2]| clip.intersects(egui::Rect::from_points(pts).expand(1.0));
    for i in items {
        let layer = d.layer(i.layer);
        let ink = look.tint.unwrap_or_else(|| {
            if look.color {
                let [r, g, b] = rgb(layer.map_or(7, |l| l.color));
                Color32::from_rgb(r, g, b)
            } else {
                PAPER_INK
            }
        });
        let width = (line_width(i.layer) * sc.scale) as f32;
        // thinner than a pixel would fade to nothing
        let stroke = Stroke::new(width.max(0.6), ink);
        let line = |pts: Vec<Pos2>, closed: bool| {
            if !seen(&pts) {
                return;
            }
            if layer.is_some_and(|l| l.dashed) {
                let mm = |k: usize| ((DASHES[k] * sc.scale) as f32).max(0.5);
                let mut pts = pts;
                if closed {
                    pts.push(pts[0]);
                }
                // dashes too small to tell apart
                if mm(1) < 1.0 {
                    painter.add(egui::Shape::line(pts, stroke));
                    return;
                }
                painter.extend(egui::Shape::dashed_line_with_offset(
                    &pts,
                    stroke,
                    &[mm(0), mm(2)],
                    &[mm(1), mm(3)],
                    0.0,
                ));
            } else if closed {
                painter.add(egui::Shape::closed_line(pts, stroke));
            } else {
                painter.add(egui::Shape::line(pts, stroke));
            }
        };
        match &i.shape {
            Shape::Line(a, b) => line(vec![at(a), at(b)], false),
            Shape::Polyline { points, closed } if !points.is_empty() => {
                line(points.iter().map(at).collect(), *closed);
            }
            Shape::Polyline { .. } => {}
            Shape::Circle { centre, radius } => {
                let r = (*radius * sc.scale) as f32;
                if layer.is_some_and(|l| l.dashed) {
                    let pts = drawing::arc_points(*centre, *radius, 0.0, 360.0);
                    line(pts.iter().map(at).collect(), true);
                } else if clip.expand(r).contains(at(centre)) {
                    painter.circle_stroke(at(centre), r, stroke);
                }
            }
            Shape::Arc {
                centre,
                radius,
                start,
                end,
            } => {
                let pts = drawing::arc_points(*centre, *radius, *start, *end);
                line(pts.iter().map(at).collect(), false);
            }
            Shape::Fill(points) => {
                let pts: Vec<Pos2> = points.iter().map(at).collect();
                if seen(&pts) {
                    painter.add(egui::Shape::convex_polygon(pts, ink, Stroke::NONE));
                }
            }
            Shape::Text(t) => text(painter, t, &at, sc.scale, ink),
            Shape::Image { name, at: a, size } => {
                let b = [a[0] + size[0], a[1] + size[1]];
                let r = egui::Rect::from_two_pos(at(a), at(&b));
                if !clip.intersects(r) {
                    continue;
                }
                if let Some(id) = textures.get(painter.ctx(), look.files, name) {
                    let uv = egui::Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                    painter.image(id, r, uv, look.tint.map_or(Color32::WHITE, |_| ink));
                } else {
                    painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Inside);
                }
            }
        }
    }
}

fn text(painter: &egui::Painter, t: &Text, at: &impl Fn(&P) -> Pos2, scale: f64, ink: Color32) {
    let corners = t.corners().map(|p| at(&p));
    let box_ = egui::Rect::from_points(&corners);
    if t.text.trim().is_empty() || !painter.clip_rect().intersects(box_.expand(4.0)) {
        return;
    }
    if t.height * scale < LEGIBLE {
        let half = |a: Pos2, b: Pos2| a.lerp(b, 0.4);
        let pts = [half(corners[0], corners[3]), half(corners[1], corners[2])];
        let thick = (t.height * scale * 0.5) as f32;
        painter.line_segment(pts, Stroke::new(thick.max(0.4), ink.gamma_multiply(0.45)));
        return;
    }
    // laid out at one of a few sizes, so that zooming does not fill the font's texture
    let size = (t.height * scale / fonts::CAP_HEIGHT) as f32;
    let font_size = 2f32.powf((size.log2() * 3.0).ceil() / 3.0).clamp(6.0, 90.0);
    let family = if t.bold {
        crate::theme::semibold()
    } else {
        egui::FontFamily::Proportional
    };
    let clean: String = t
        .text
        .chars()
        .map(|c| match c {
            c if c.is_control() => ' ',
            'ϕ' | 'φ' => 'Ø',
            c => c,
        })
        .collect();
    let galley = painter.layout_no_wrap(clean, egui::FontId::new(font_size, family), ink);
    if galley.size().x <= 0.0 {
        return;
    }
    let k = vec2(
        corners[0].distance(corners[1]) / galley.size().x,
        size / font_size,
    );
    let mut g = (*galley).clone();
    let mut baseline = 0.0;
    for r in &mut g.rows {
        let mut row = (*r.row).clone();
        if let Some(c) = row.glyphs.first() {
            baseline = (r.pos.y + c.pos.y) * k.y;
        }
        let sized = |p: Pos2| pos2(p.x * k.x, p.y * k.y);
        for v in &mut row.visuals.mesh.vertices {
            v.pos = sized(v.pos);
        }
        let b = row.visuals.mesh_bounds;
        row.visuals.mesh_bounds = egui::Rect::from_min_max(sized(b.min), sized(b.max));
        row.size = row.size * k;
        r.pos = sized(r.pos);
        r.row = Arc::new(row);
    }
    g.rect = egui::Rect::from_min_size(Pos2::ZERO, galley.size() * k);
    g.mesh_bounds = egui::Rect::from_min_max(
        pos2(g.mesh_bounds.min.x * k.x, g.mesh_bounds.min.y * k.y),
        pos2(g.mesh_bounds.max.x * k.x, g.mesh_bounds.max.y * k.y),
    );
    let angle = -t.rotation.to_radians() as f32;
    let down = egui::emath::Rot2::from_angle(angle) * vec2(0.0, baseline);
    let mut shape = egui::epaint::TextShape::new(corners[0] - down, Arc::new(g), ink);
    shape.angle = angle;
    painter.add(shape);
}

/// The whole sheet on its paper.
pub fn paint_sheet(
    painter: &egui::Painter,
    sc: &Screen,
    c: &Composed,
    look: &Look,
    textures: &mut Textures,
) {
    paper(painter, sc, c);
    let all = c.drawing.items.iter();
    paint(painter, sc, &c.drawing, all, [0.0; 2], look, textures);
}

fn paper(painter: &egui::Painter, sc: &Screen, c: &Composed) {
    let r = sc.rect([[0.0; 2], [c.width, c.height]]);
    let shadow = r.translate(vec2(3.0, 4.0));
    painter.rect_filled(shadow, 0.0, crate::theme::overlay::SHADOW);
    painter.rect_filled(r, 0.0, PAPER);
}

// -------------------------------------------------------------------------------- snapping

/// The place of a box that its edges catch: those of the frame and of the other items. The
/// second value has the line caught on each axis. A free axis is rounded to the millimetre.
pub fn snap(at: P, size: P, others: &[Rect], frame: Rect, reach: f64) -> (P, [Option<f64>; 2]) {
    let mut out = at.map(f64::round);
    let mut lines = [None; 2];
    for k in 0..2 {
        let mut best = reach;
        for edge in others
            .iter()
            .chain([&frame])
            .flat_map(|r| [r[0][k], r[1][k]])
        {
            for own in [0.0, size[k]] {
                let d = (at[k] + own - edge).abs();
                if d < best {
                    best = d;
                    out[k] = edge - own;
                    lines[k] = Some(edge);
                }
            }
        }
    }
    (out, lines)
}

// ------------------------------------------------------------------------------------ view

/// The item at a point: the smallest of those there, so that one over another is reached.
fn hit(boxes: &[(Id, Rect)], p: P) -> Option<Id> {
    let area = |r: &Rect| (r[1][0] - r[0][0]) * (r[1][1] - r[0][1]);
    boxes
        .iter()
        .filter(|(_, r)| (0..2).all(|k| p[k] >= r[0][k] && p[k] <= r[1][k]))
        .min_by(|a, b| area(&a.1).total_cmp(&area(&b.1)))
        .map(|(id, _)| *id)
}

pub fn show(
    ui: &mut Ui,
    cam: &mut Cam,
    scene: &Scene,
    files: &std::collections::BTreeMap<String, ImageFile>,
    textures: &mut Textures,
) -> Output {
    let mut out = Output::default();
    let rect = ui.available_rect_before_wrap();
    let resp = ui.allocate_rect(rect, Sense::click_and_drag());
    let painter = ui.painter_at(rect);
    let c = scene.composed;
    let size = [c.width, c.height];
    let resized = cam.drag.is_none() && cam.room.is_some_and(|r| r != rect.size());
    if cam.fitted != Some((scene.id, size)) || resized {
        cam.scale = Screen::fit(size, rect, 24.0).scale;
        cam.center = [c.width / 2.0, c.height / 2.0];
        cam.fitted = Some((scene.id, size));
        cam.room = Some(rect.size());
        cam.drag = None;
    }
    if resp.dragged_by(PointerButton::Middle) || resp.dragged_by(PointerButton::Secondary) {
        let d = resp.drag_delta();
        cam.room = None;
        cam.center[0] -= f64::from(d.x) / cam.scale;
        cam.center[1] += f64::from(d.y) / cam.scale;
    }
    let pointer = ui
        .input(|i| i.pointer.latest_pos())
        .filter(|p| rect.contains(*p));
    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
    if let Some(p) = resp.hover_pos().filter(|_| scroll != 0.0) {
        let before = Screen::of(cam, rect).paper(p);
        cam.room = None;
        cam.scale = (cam.scale * (f64::from(scroll) * 0.0015).exp()).clamp(0.05, 60.0);
        let after = Screen::of(cam, rect).paper(p);
        for k in 0..2 {
            cam.center[k] += before[k] - after[k];
        }
    }
    let sc = Screen::of(cam, rect);
    let at = pointer.map(|p| sc.paper(p));
    let under = at.and_then(|p| hit(&c.boxes, p));
    let free = ui.input(|i| i.modifiers.alt);
    let reach = if free { 0.0 } else { CATCH / cam.scale };
    let box_of = |id: Id| c.boxes.iter().find(|(i, _)| *i == id).map(|(_, r)| *r);

    // ---- what is being dragged
    let pressed = resp
        .drag_started_by(PointerButton::Primary)
        .then(|| ui.input(|i| i.pointer.press_origin()))
        .flatten()
        .map(|p| sc.paper(p));
    if let Some(p) = pressed {
        cam.drag = if scene.crop.is_some() {
            Some(Drag::Window(p))
        } else if scene.ghost.is_none() {
            // the one picked is moved even under another
            let picked = scene
                .selected
                .filter(|id| box_of(*id).is_some_and(|r| hit(&[(*id, r)], p).is_some()));
            let item = picked.or_else(|| hit(&c.boxes, p));
            item.map(|item| Drag::Item { item, from: p })
        } else {
            None
        };
        if let Some(Drag::Item { item, .. }) = &cam.drag {
            out.clicked = Some(Some(*item));
        }
    }
    let mut moving: Option<(Id, P, P)> = None;
    let mut lines = [None; 2];
    match (
        &cam.drag,
        at.or(resp.interact_pointer_pos().map(|p| sc.paper(p))),
    ) {
        (Some(Drag::Item { item, from }), Some(p)) => {
            if let Some([a, b]) = box_of(*item) {
                let others: Vec<Rect> = c
                    .boxes
                    .iter()
                    .filter(|(id, _)| id != item)
                    .map(|(_, r)| *r)
                    .collect();
                let to = [a[0] + p[0] - from[0], a[1] + p[1] - from[1]];
                let size = [b[0] - a[0], b[1] - a[1]];
                let (to, caught) = snap(to, size, &others, scene.frame, reach);
                lines = caught;
                moving = Some((*item, a, to));
            }
        }
        (Some(Drag::Window(from)), Some(p)) => {
            let w: Rect = [
                [from[0].min(p[0]), from[1].min(p[1])],
                [from[0].max(p[0]), from[1].max(p[1])],
            ];
            out.window = Some(w);
        }
        _ => {}
    }
    let window = out.window;
    if resp.drag_stopped_by(PointerButton::Primary) {
        if let Some((item, from, to)) = moving
            && from != to
        {
            out.moved = Some((item, to));
        }
        cam.drag = None;
    } else {
        // the window is an answer only when it is finished
        out.window = None;
        if !resp.dragged_by(PointerButton::Primary) {
            cam.drag = None;
        }
    }

    // ---- paper and drawings; the one moving where it goes
    painter.rect_filled(rect, 0.0, BG_2D);
    let look = Look {
        color: scene.color,
        tint: None,
        files,
    };
    let part = moving.and_then(|(id, ..)| {
        let n = c.boxes.iter().position(|(i, _)| *i == id)?;
        c.parts.get(n).cloned()
    });
    paper(&painter, &sc, c);
    let items = c.drawing.items.iter().enumerate();
    let still = items
        .filter(|(n, _)| part.as_ref().is_none_or(|r| !r.contains(n)))
        .map(|(_, i)| i);
    paint(&painter, &sc, &c.drawing, still, [0.0; 2], &look, textures);
    let accent = crate::theme::of(ui).accent;
    let tinted = Look {
        tint: Some(accent),
        ..look
    };
    if let (Some((_, from, to)), Some(part)) = (moving, part) {
        let by = [to[0] - from[0], to[1] - from[1]];
        let items = c.drawing.items[part].iter();
        paint(&painter, &sc, &c.drawing, items, by, &tinted, textures);
    }

    // ---- the ghost, its middle at the pointer
    if let (Some(g), Some(p)) = (scene.ghost, at) {
        let others: Vec<Rect> = c.boxes.iter().map(|(_, r)| *r).collect();
        let to = [p[0] - g.size[0] / 2.0, p[1] - g.size[1] / 2.0];
        let (to, caught) = snap(to, g.size, &others, scene.frame, reach);
        lines = caught;
        let all = g.drawing.items.iter();
        paint(&painter, &sc, &g.drawing, all, to, &tinted, textures);
        let end = [to[0] + g.size[0], to[1] + g.size[1]];
        outline(&painter, sc.rect([to, end]), accent, 1.0);
        out.ghost_at = Some(to);
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }

    // ---- what is picked and what the pointer is over
    if let Some(r) = scene.selected.and_then(box_of) {
        let r = match moving {
            Some((id, from, to)) if Some(id) == scene.selected => {
                let by = [to[0] - from[0], to[1] - from[1]];
                r.map(|p| [p[0] + by[0], p[1] + by[1]])
            }
            _ => r,
        };
        outline(&painter, sc.rect(r), accent, 2.0);
    }
    let idle = cam.drag.is_none() && scene.ghost.is_none() && resp.hovered();
    if let Some(r) = under.filter(|_| idle).and_then(box_of) {
        if scene.crop.is_none() {
            outline(&painter, sc.rect(r), accent.gamma_multiply(0.6), 1.0);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if cam.drag.is_some() && moving.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    if scene.crop.is_some() && resp.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    if let Some(w) = window {
        outline(&painter, sc.rect(w), SELECTED, 1.5);
    }
    let guide = Stroke::new(1.0, SELECTED);
    if let Some(x) = lines[0] {
        painter.vline(sc.pos([x, 0.0]).x, rect.y_range(), guide);
    }
    if let Some(y) = lines[1] {
        painter.hline(rect.x_range(), sc.pos([0.0, y]).y, guide);
    }

    // ---- clicks
    if resp.double_clicked() && scene.ghost.is_none() && scene.crop.is_none() {
        match under {
            Some(id) => out.opened = Some(id),
            None => cam.fitted = None,
        }
    }
    if resp.clicked() && scene.crop.is_none() {
        if scene.ghost.is_some() {
            out.placed = out.ghost_at;
        } else {
            out.clicked = Some(under);
        }
    }
    if resp.secondary_clicked() {
        out.context = Some(under);
    }
    out.response = Some(resp);
    out
}

fn outline(painter: &egui::Painter, r: egui::Rect, color: Color32, width: f32) {
    let r = r.expand(2.0);
    painter.rect_stroke(r, 0.0, Stroke::new(width, color), egui::StrokeKind::Outside);
}

/// Room a preview takes of a given width, for a paper of this size.
pub fn preview_size(size: P, max: Vec2) -> Vec2 {
    let k = (f64::from(max.x) / size[0]).min(f64::from(max.y) / size[1]);
    vec2((size[0] * k) as f32, (size[1] * k) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_catch_the_frame_and_the_other_items() {
        let frame = [[20.0, 10.0], [831.0, 584.0]];
        let other = [[100.0, 100.0], [200.0, 180.0]];
        // the left edge on the frame's; the top edge on the other's bottom
        let (at, lines) = snap([22.0, 59.0], [50.0, 40.0], &[other], frame, 3.0);
        assert_eq!((at, lines), ([20.0, 60.0], [Some(20.0), Some(100.0)]));
        // the nearest of two wins; far from both it goes to the millimetre
        let (at, lines) = snap([150.4, 300.2], [49.0, 40.0], &[other], frame, 3.0);
        assert_eq!((at, lines), ([151.0, 300.0], [Some(200.0), None]));
        let (at, lines) = snap([22.0, 59.0], [50.0, 40.0], &[other], frame, 0.0);
        assert_eq!((at, lines), ([22.0, 59.0], [None, None]));
    }

    #[test]
    fn the_smallest_item_at_a_point_is_hit() {
        let (a, b) = (Id::new(), Id::new());
        let boxes = [
            (a, [[10.0, 10.0], [30.0, 30.0]]),
            (b, [[0.0, 0.0], [100.0, 100.0]]),
        ];
        assert_eq!(hit(&boxes, [20.0, 20.0]), Some(a));
        assert_eq!(hit(&boxes, [50.0, 50.0]), Some(b));
        assert_eq!(hit(&boxes, [150.0, 50.0]), None);
    }

    #[test]
    fn the_screen_goes_there_and_back() {
        let r = egui::Rect::from_min_size(pos2(10.0, 20.0), vec2(500.0, 400.0));
        let sc = Screen::fit([841.0, 594.0], r, 10.0);
        let p = sc.paper(sc.pos([100.0, 250.0]));
        assert!((p[0] - 100.0).abs() < 1e-3 && (p[1] - 250.0).abs() < 1e-3);
        assert!(r.contains(sc.pos([0.0, 0.0])) && r.contains(sc.pos([841.0, 594.0])));
        assert!((sc.pos([420.5, 297.0]) - r.center()).length() < 0.01);
    }
}
