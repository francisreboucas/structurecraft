//! Annotations in the 2D views (RFC 0016): what their tools snap to and say it is, how they
//! are drawn and hit, and what dragging one makes of it. `view2d` calls this; the drawing
//! itself comes from `core_bim::annotation::layout`, the same the DXF export uses.

use app_api::core_bim::annotation::{
    Layout, TextAlign, dimension_offset, measure, resolve_anchor, tag_point,
};
use app_api::core_bim::{
    Anchor, AnchorTarget, Annotation, AnnotationKind, DimensionDirection, ElementKind, End,
    GridDirection, Id, Model, ViewPlane, ViewRef,
};
use app_api::{Command, LeaderInput, OffsetInput};
use egui::{Align2, Color32, FontId, Pos2, Rect, Shape, Stroke, Vec2};

use crate::theme::scene::SNAP;
use crate::view2d::{Screen, node_mark, seg_dist};

/// The annotation tools.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoteTool {
    /// Two points, then the place of the line.
    Dimension,
    /// A click, or a drag from the point the leader goes to.
    Text,
    /// An element.
    Tag,
    /// A new target for a point of an annotation (for a tag, another element).
    Reattach { annotation: Id, point: usize },
}

/// An annotation tool as the view draws it.
#[derive(Debug, Clone, Copy)]
pub struct NoteToolView<'a> {
    pub tool: NoteTool,
    /// The tool picks an element, not a point.
    pub element: bool,
    /// The points of the dimension picked so far.
    pub points: &'a [Anchor],
}

/// What a click of an annotation tool gives.
#[derive(Debug, Clone, PartialEq)]
pub enum NotePick {
    Point(Anchor),
    /// Where the dimension's line goes.
    Line {
        direction: DimensionDirection,
        offset: f64,
    },
    Text {
        at: [f64; 2],
        leader: Option<Anchor>,
    },
    Element(Id),
}

/// The part of an annotation a drag moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotePart {
    /// A dimension's line, a text, a tag.
    Body,
    /// One of its points ([`Annotation::anchors`]).
    Point(usize),
}

/// A snapped point: what it holds on to, and its name for the pointer's label.
#[derive(Debug, Clone, PartialEq)]
pub struct Snap {
    pub anchor: Anchor,
    pub name: String,
    /// A crossing of the grid (or a grid line at a level): the main references.
    pub node: bool,
}

/// Points further than this from the pointer (px) are not snapped to.
const POINT_PX: f32 = 12.0;
const LINE_PX: f32 = 7.0;
/// Font size over the height of its capitals (IBM Plex Sans).
const CAPITALS: f32 = 0.698;

/// The view of an annotation shown by a 2D view.
pub fn view_ref(kind: crate::view2d::ViewKind) -> Option<ViewRef> {
    use crate::view2d::ViewKind as K;
    match kind {
        K::ThreeD | K::Sheet(_) => None,
        K::Plan(id) => Some(ViewRef::Plan(id)),
        K::Elevation(id) => Some(ViewRef::Elevation(id)),
    }
}

/// `v` rounded to `step`.
fn round_to(v: f64, step: f64) -> f64 {
    (v / step).round() * step
}

/// `p` rounded to whole millimetres of paper, so that notes line up.
pub fn on_paper(model: &Model, view: ViewRef, p: [f64; 2]) -> [f64; 2] {
    let mm = model.paper(view, 1.0);
    p.map(|v| round_to(v, mm))
}

/// What the pointer snaps to: a crossing of the grid first, then the nearest member end (or
/// end of a free grid line, or vertex of a reference drawing in `loose`), then a grid line or
/// a level, else a free point on the 5 cm lattice.
pub(crate) fn snap(
    model: &Model,
    view: ViewRef,
    sc: &Screen,
    pointer: Pos2,
    loose: &[[f64; 2]],
) -> Snap {
    let v = sc.view(pointer);
    let lattice = v.map(|x| round_to(x, 0.05));
    let free = Snap {
        anchor: Anchor::free(lattice),
        name: String::new(),
        node: false,
    };
    let Some(plane) = ViewPlane::of(model, view) else {
        return free;
    };
    let near = |found: Vec<(Anchor, String)>, reach: f32| {
        found
            .into_iter()
            .map(|(a, n)| (sc.pos(a.at).distance(pointer), a, n))
            .filter(|(d, _, _)| *d < reach)
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, a, n)| (a, n))
    };
    let on = |target: AnchorTarget, at: [f64; 2]| Anchor {
        target: Some(target),
        at,
    };
    // the grid lines that cross an elevation
    let crossing = match plane {
        ViewPlane::Plan { .. } => vec![],
        ViewPlane::Elevation { direction, .. } => model.grid_lines(match direction {
            GridDirection::X => GridDirection::Y,
            GridDirection::Y => GridDirection::X,
        }),
    };

    let nodes: Vec<(Anchor, String)> = match plane {
        ViewPlane::Plan { z } => model
            .grid_nodes_at(z)
            .into_iter()
            .filter(|n| n.lines.len() > 1)
            .map(|n| {
                let name = crate::gridstyle::node_name(model, &n);
                let (a, b) = (n.lines[0], n.lines[1]);
                (on(AnchorTarget::GridCrossing { a, b }, n.at), name)
            })
            .collect(),
        ViewPlane::Elevation { .. } => crossing
            .iter()
            .flat_map(|g| model.levels.values().map(move |l| (g, l)))
            .filter(|(g, l)| model.grid_shows_at(g, l.elevation))
            .map(|(g, l)| {
                let (grid, level) = (g.id, l.id);
                (
                    on(
                        AnchorTarget::GridLevel { grid, level },
                        [g.offset, l.elevation],
                    ),
                    format!("{} · {}", g.name, l.name),
                )
            })
            .collect(),
    };
    if let Some((anchor, name)) = near(nodes, crate::gridstyle::NODE_SNAP_PX) {
        return Snap {
            anchor,
            name,
            node: true,
        };
    }

    let mut points: Vec<(Anchor, String)> = vec![];
    for e in model.elements.values() {
        let Some(axis) = e.axis().filter(|_| tag_point(model, view, e).is_some()) else {
            continue;
        };
        for (end, p) in [(End::Start, &axis.start), (End::End, &axis.end)] {
            // a column in a plan is one point
            if end == End::End && !plane.contains(p) {
                continue;
            }
            let element = e.id;
            points.push((
                on(AnchorTarget::MemberEnd { element, end }, plane.project(p)),
                e.label(),
            ));
        }
    }
    if let ViewPlane::Plan { z } = plane {
        for g in model.grids.values() {
            if g.shape.is_some()
                && model.grid_shows_at(g, z)
                && let Some(p) = g.curve().points()
            {
                for at in [p[0], p[p.len() - 1]] {
                    points.push((on(AnchorTarget::Grid { grid: g.id }, at), g.name.clone()));
                }
            }
        }
    }
    points.extend(loose.iter().map(|p| (Anchor::free(*p), String::new())));
    if let Some((anchor, name)) = near(points, POINT_PX) {
        return Snap {
            anchor,
            name,
            node: false,
        };
    }

    // the lines: how far the pointer is from each, and the point on it by the lattice
    let mut lines: Vec<(f32, Anchor, String)> = vec![];
    match plane {
        ViewPlane::Plan { z } => {
            for g in model.grids.values().filter(|g| model.grid_shows_at(g, z)) {
                let c = g.curve();
                lines.push((
                    sc.pos(c.nearest(v)).distance(pointer),
                    on(AnchorTarget::Grid { grid: g.id }, c.nearest(lattice)),
                    g.name.clone(),
                ));
            }
        }
        ViewPlane::Elevation { .. } => {
            for g in crossing {
                lines.push((
                    (sc.pos([g.offset, v[1]]).x - pointer.x).abs(),
                    on(AnchorTarget::Grid { grid: g.id }, [g.offset, lattice[1]]),
                    g.name.clone(),
                ));
            }
            for l in model.levels.values() {
                lines.push((
                    (sc.pos([v[0], l.elevation]).y - pointer.y).abs(),
                    on(
                        AnchorTarget::Level { level: l.id },
                        [lattice[0], l.elevation],
                    ),
                    l.name.clone(),
                ));
            }
        }
    }
    lines
        .into_iter()
        .filter(|(d, _, _)| *d < LINE_PX)
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(free, |(_, anchor, name)| Snap {
            anchor,
            name,
            node: false,
        })
}

/// The mark of a snapped point, with the name of what it is on.
pub(crate) fn snap_mark(painter: &egui::Painter, c: Pos2, s: &Snap) {
    if s.node {
        return node_mark(painter, c, &s.name);
    }
    painter.circle_stroke(c, 6.0, Stroke::new(1.5, SNAP));
    if !s.name.is_empty() {
        painter.circle_filled(c, 2.5, SNAP);
        painter.text(
            c + Vec2::new(12.0, -12.0),
            Align2::LEFT_BOTTOM,
            &s.name,
            FontId::proportional(12.0),
            SNAP,
        );
    }
}

/// The direction of a dimension whose line goes through `p`: along its points, or with
/// `square` (Shift) horizontal or vertical, whichever side of them the pointer is on.
pub fn direction(a: [f64; 2], b: [f64; 2], p: [f64; 2], square: bool) -> DimensionDirection {
    use DimensionDirection::{Aligned, Horizontal, Vertical};
    if !square {
        return Aligned;
    }
    // how far past the points' box the pointer is, each way
    let past = |k: usize| (p[k] - (a[k] + b[k]) / 2.0).abs() - (a[k] - b[k]).abs() / 2.0;
    let (first, other) = if past(1) >= past(0) {
        (Horizontal, Vertical)
    } else {
        (Vertical, Horizontal)
    };
    // never the one that measures nothing
    if measure(a, b, first) < 1e-3 {
        other
    } else {
        first
    }
}

/// A slab, roof, plate or foundation shown in the view at `v`: the smallest one there.
/// (Members are picked by their axis, as everywhere in the view.)
pub fn surface_at(model: &Model, view: ViewRef, v: [f64; 2]) -> Option<Id> {
    let plane = ViewPlane::of(model, view)?;
    let mut best: Option<(f64, Id)> = None;
    for e in model.elements.values() {
        if tag_point(model, view, e).is_none() {
            continue;
        }
        let outline: Vec<[f64; 2]> = match &e.kind {
            ElementKind::Slab { outline, .. }
            | ElementKind::Roof { outline, .. }
            | ElementKind::Plate { outline, .. } => {
                outline.iter().map(|p| plane.project(p)).collect()
            }
            ElementKind::Footing {
                position: p, b, l, ..
            }
            | ElementKind::PileCap {
                position: p, b, l, ..
            } => {
                let (x, y) = (b / 2.0, l / 2.0);
                [[-x, -y], [x, -y], [x, y], [-x, y]]
                    .map(|d| [p.x + d[0], p.y + d[1]])
                    .to_vec()
            }
            ElementKind::StripFooting { axis, b, .. } => {
                let (s, t) = (plane.project(&axis.start), plane.project(&axis.end));
                let len = (t[0] - s[0]).hypot(t[1] - s[1]).max(1e-9);
                let n = [
                    -(t[1] - s[1]) / len * b / 2.0,
                    (t[0] - s[0]) / len * b / 2.0,
                ];
                vec![
                    [s[0] + n[0], s[1] + n[1]],
                    [t[0] + n[0], t[1] + n[1]],
                    [t[0] - n[0], t[1] - n[1]],
                    [s[0] - n[0], s[1] - n[1]],
                ]
            }
            ElementKind::Pile {
                position: p,
                diameter,
                ..
            } => (0..16)
                .map(|k| {
                    let (s, c) = (std::f64::consts::TAU * k as f64 / 16.0).sin_cos();
                    [p.x + c * diameter / 2.0, p.y + s * diameter / 2.0]
                })
                .collect(),
            _ => continue,
        };
        let (mut inside, mut area) = (false, 0.0);
        for (i, a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            area += a[0] * b[1] - b[0] * a[1];
            if (a[1] > v[1]) != (b[1] > v[1])
                && v[0] < (b[0] - a[0]) * (v[1] - a[1]) / (b[1] - a[1]) + a[0]
            {
                inside = !inside;
            }
        }
        let area = area.abs();
        if inside && best.is_none_or(|(x, _)| area < x) {
            best = Some((area, e.id));
        }
    }
    best.map(|b| b.1)
}

/// Draws an annotation. Its sizes are the view's scale times the zoom: texts too small to
/// read are left out, their lines stay.
pub(crate) fn draw(painter: &egui::Painter, sc: &Screen, l: &Layout, color: Color32) {
    for [a, b] in &l.lines {
        painter.line_segment([sc.pos(*a), sc.pos(*b)], Stroke::new(1.0, color));
    }
    for t in &l.texts {
        let capitals = (t.height * sc.cam.scale) as f32;
        // half pixels, so that zooming does not make a font for every step
        let size = ((capitals / CAPITALS * 2.0).round() / 2.0).min(200.0);
        if size < 5.0 {
            continue;
        }
        let at = sc.pos(t.at);
        if !sc.rect.expand(400.0).contains(at) {
            continue;
        }
        let galley = painter.layout_no_wrap(t.text.clone(), FontId::proportional(size), color);
        let baseline = galley
            .rows
            .first()
            .and_then(|r| r.glyphs.first().map(|g| r.pos.y + g.pos.y))
            .unwrap_or(galley.size().y * 0.79);
        let w = galley.size().x;
        // the text's point, from the top left corner of its box
        let hold = match t.align {
            TextAlign::LowerLeft => Vec2::new(0.0, baseline),
            TextAlign::LowerCentre => Vec2::new(w / 2.0, baseline),
            TextAlign::LowerRight => Vec2::new(w, baseline),
            TextAlign::Centre => Vec2::new(w / 2.0, baseline - size * CAPITALS / 2.0),
        };
        let angle = -(t.rotation.to_radians() as f32);
        let (s, c) = angle.sin_cos();
        let turned = Vec2::new(hold.x * c - hold.y * s, hold.x * s + hold.y * c);
        painter.add(egui::epaint::TextShape::new(at - turned, galley, color).with_angle(angle));
    }
}

/// Distance (px) from `p` to an annotation: 0 over its texts.
pub(crate) fn distance(sc: &Screen, l: &Layout, p: Pos2) -> f32 {
    let lines = l
        .lines
        .iter()
        .map(|[a, b]| seg_dist(p, sc.pos(*a), sc.pos(*b)));
    let texts = l.texts.iter().map(|t| {
        let c = t.corners().map(|v| sc.pos(v));
        // the box's own axes
        let (u, v) = (c[1] - c[0], c[3] - c[0]);
        let d = p - c[0];
        let out = |axis: Vec2| {
            let len = axis.length().max(1e-3);
            let k = d.dot(axis) / len;
            (-k).max(k - len).max(0.0)
        };
        out(u).hypot(out(v))
    });
    lines.chain(texts).fold(f32::INFINITY, f32::min)
}

/// The grips of a selected annotation: its points.
pub(crate) fn grips(model: &Model, a: &Annotation) -> Vec<[f64; 2]> {
    a.anchors()
        .into_iter()
        .map(|p| resolve_anchor(model, a.view, p).0)
        .collect()
}

/// The annotation with one part dragged from `from` to `to` (the pointer, view coordinates);
/// `snapped` is what a dragged point lands on.
pub fn dragged(
    model: &Model,
    a: &Annotation,
    part: NotePart,
    from: [f64; 2],
    to: [f64; 2],
    snapped: &Anchor,
) -> Annotation {
    let mut out = a.clone();
    let at = |p: &Anchor| resolve_anchor(model, a.view, p).0;
    let moved = |p: [f64; 2]| {
        on_paper(
            model,
            a.view,
            [p[0] + to[0] - from[0], p[1] + to[1] - from[1]],
        )
    };
    match (&mut out.kind, part) {
        (
            AnnotationKind::Dimension {
                a: pa,
                b: pb,
                direction,
                offset,
            },
            NotePart::Body,
        ) => {
            let (p, q) = (at(pa), at(pb));
            let k =
                dimension_offset(p, q, *direction, to) - dimension_offset(p, q, *direction, from);
            *offset = round_to(*offset + k, model.paper(a.view, 1.0));
        }
        (
            AnnotationKind::Dimension {
                a: pa,
                b: pb,
                direction,
                offset,
            },
            NotePart::Point(i),
        ) => {
            if i == 0 {
                // the line stays where it is, though its offset is taken from this point
                let (old, new) = (at(pa), at(snapped));
                match direction {
                    DimensionDirection::Aligned => {}
                    DimensionDirection::Horizontal => *offset += old[1] - new[1],
                    DimensionDirection::Vertical => *offset += old[0] - new[0],
                }
                *pa = *snapped;
            } else {
                *pb = *snapped;
            }
        }
        (AnnotationKind::Text { at, .. }, NotePart::Body) => *at = moved(*at),
        (AnnotationKind::Text { leader, .. }, NotePart::Point(_)) => *leader = Some(*snapped),
        (AnnotationKind::Tag { offset, .. }, _) => *offset = moved(*offset),
    }
    out
}

/// The command that turns `before` into `after` (two states of one annotation); `None` when
/// nothing changed.
pub fn edit(before: &Annotation, after: &Annotation) -> Option<Command> {
    fn changed<T: Clone + PartialEq>(x: &T, y: &T) -> Option<T> {
        (x != y).then(|| y.clone())
    }
    if before == after {
        return None;
    }
    let mut p = Patch {
        text_height: changed(&before.text_height, &after.text_height),
        ..Patch::default()
    };
    match (&before.kind, &after.kind) {
        (
            AnnotationKind::Dimension {
                a,
                b,
                direction,
                offset,
            },
            AnnotationKind::Dimension {
                a: a2,
                b: b2,
                direction: d2,
                offset: o2,
            },
        ) => {
            p.a = changed(a, a2);
            p.b = changed(b, b2);
            p.direction = changed(direction, d2);
            p.offset = changed(offset, o2).map(OffsetInput::Across);
        }
        (
            AnnotationKind::Text { at, text, leader },
            AnnotationKind::Text {
                at: at2,
                text: t2,
                leader: l2,
            },
        ) => {
            p.at = changed(at, at2);
            p.text = changed(text, t2);
            p.leader = changed(leader, l2).map(|l| match l {
                Some(l) => LeaderInput::To(l.into()),
                None => LeaderInput::Shown(false),
            });
        }
        (
            AnnotationKind::Tag {
                offset,
                fields,
                leader,
                ..
            },
            AnnotationKind::Tag {
                offset: o2,
                fields: f2,
                leader: l2,
                ..
            },
        ) => {
            p.offset = changed(offset, o2).map(OffsetInput::From);
            p.fields = changed(fields, f2);
            p.leader = changed(leader, l2).map(LeaderInput::Shown);
        }
        _ => return None,
    }
    Some(Command::SetAnnotation {
        annotation: before.id.to_string(),
        text_height: p.text_height,
        a: p.a.map(Into::into),
        b: p.b.map(Into::into),
        direction: p.direction,
        offset: p.offset,
        at: p.at,
        text: p.text,
        fields: p.fields,
        leader: p.leader,
    })
}

#[derive(Default)]
struct Patch {
    text_height: Option<f64>,
    a: Option<Anchor>,
    b: Option<Anchor>,
    direction: Option<DimensionDirection>,
    offset: Option<OffsetInput>,
    at: Option<[f64; 2]>,
    text: Option<String>,
    fields: Option<Vec<app_api::core_bim::TagField>>,
    leader: Option<LeaderInput>,
}

/// A dashed line between two points of the view (a leader or a dimension being made).
pub(crate) fn dashed(painter: &egui::Painter, a: Pos2, b: Pos2) {
    painter.extend(Shape::dashed_line(
        &[a, b],
        Stroke::new(1.5, SNAP),
        6.0,
        4.0,
    ));
}

/// The squares on the points of the selected annotation.
pub(crate) fn draw_grips(painter: &egui::Painter, sc: &Screen, points: &[[f64; 2]]) {
    for p in points {
        let r = Rect::from_center_size(sc.pos(*p), Vec2::splat(8.0));
        painter.rect_filled(r, 1.0, SNAP);
        painter.rect_stroke(
            r,
            1.0,
            Stroke::new(1.0, crate::theme::scene::OUTLINE),
            egui::StrokeKind::Outside,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view2d::Cam2D;
    use app_api::core_bim::Origin;
    use app_api::{ExecContext, Session};
    use serde_json::{Value, json};

    fn session(extra: Value) -> Session {
        let mut s = Session::new("t", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.extend(app_api::grid_commands("0 6", "0 8").unwrap());
        cmds.extend(serde_json::from_value::<Vec<Command>>(extra).unwrap());
        s.execute(&cmds, &ExecContext::local_human(Origin::Gui, "t"))
            .unwrap();
        s
    }

    fn screen(center: [f64; 2]) -> Screen {
        Screen {
            rect: Rect::from_min_size(Pos2::ZERO, Vec2::new(800.0, 600.0)),
            cam: Cam2D {
                center,
                scale: 50.0,
                ..Cam2D::default()
            },
        }
    }

    #[test]
    fn the_snap_says_what_it_is_on() {
        let s = session(json!([]));
        let m = s.model();
        let sc = screen([3.0, 4.0]);
        let plan = ViewRef::Plan(m.resolve_level("Level 1").unwrap());
        let (g1, ga) = (m.resolve_grid("1").unwrap(), m.resolve_grid("A").unwrap());
        let at = |view, p: [f64; 2], off: [f32; 2]| {
            snap(m, view, &sc, sc.pos(p) + Vec2::from(off), &[[2.0, 2.0]])
        };
        // a crossing, ahead of the column and the beam that end there
        let x = at(plan, [0.0, 0.0], [5.0, 5.0]);
        assert!(x.node);
        assert_eq!(x.name, "1/A");
        // the two lines, in either order
        let Some(AnchorTarget::GridCrossing { a, b }) = x.anchor.target else {
            panic!("{:?}", x.anchor);
        };
        assert!((a, b) == (g1, ga) || (a, b) == (ga, g1));
        // the concrete beam ends at (5, 8), on line B between the crossings
        let end = at(plan, [5.0, 8.0], [4.0, 0.0]);
        assert_eq!(
            end.anchor
                .target
                .map(|t| matches!(t, AnchorTarget::MemberEnd { .. })),
            Some(true)
        );
        assert_eq!(end.anchor.at, [5.0, 8.0]);
        // a grid line: the point is on it
        let line = at(plan, [0.0, 4.03], [4.0, 0.0]);
        assert_eq!(line.anchor.target, Some(AnchorTarget::Grid { grid: g1 }));
        assert_eq!(line.anchor.at[0], 0.0);
        assert!((line.anchor.at[1] - 4.05).abs() < 1e-9);
        // a vertex of the reference drawing, and nothing
        assert_eq!(
            at(plan, [2.0, 2.0], [3.0, 0.0]).anchor,
            Anchor::free([2.0, 2.0])
        );
        assert_eq!(at(plan, [3.0, 5.0], [0.0, 0.0]).anchor.target, None);

        let elevation = ViewRef::Elevation(ga);
        let level = m.resolve_level("Level 1").unwrap();
        let node = at(elevation, [0.0, 3.0], [3.0, 3.0]);
        assert_eq!(
            node.anchor.target,
            Some(AnchorTarget::GridLevel { grid: g1, level })
        );
        let on_level = at(elevation, [3.0, 3.0], [0.0, 3.0]);
        assert_eq!(on_level.anchor.target, Some(AnchorTarget::Level { level }));
        assert_eq!(on_level.anchor.at[1], 3.0);
    }

    #[test]
    fn shift_squares_the_dimension_to_the_side_of_the_pointer() {
        use DimensionDirection::*;
        let (a, b) = ([0.0, 0.0], [4.0, 3.0]);
        assert_eq!(direction(a, b, [2.0, 9.0], false), Aligned);
        assert_eq!(direction(a, b, [2.0, 9.0], true), Horizontal);
        assert_eq!(direction(a, b, [2.0, -5.0], true), Horizontal);
        assert_eq!(direction(a, b, [-5.0, 1.0], true), Vertical);
        // two points at one height have no vertical dimension
        assert_eq!(direction(a, [4.0, 0.0], [9.0, 0.0], true), Horizontal);
    }

    /// What a drag makes goes through the commands and gives the annotation the view showed.
    #[test]
    fn a_drag_becomes_one_command() {
        let mut s = session(json!([
            {"op": "create_dimension", "view": {"plan": "Level 1"}, "offset": 1,
                "direction": "horizontal",
                "a": {"on": "grid", "grid": "1", "at": [0, 1]},
                "b": {"on": "grid", "grid": "2", "at": [6, 2]}},
            {"op": "create_text", "view": {"plan": "Level 1"}, "at": [1, 1], "text": "x",
                "leader": {"on": "point", "at": [0, 0]}},
            {"op": "create_tag", "view": {"plan": "Level 1"}, "element": "SB1",
                "offset": [0, 0.5]},
        ]));
        let ids: Vec<Id> = s.model().annotations.keys().copied().collect();
        let end = Anchor::free([2.0, 5.0]);
        for id in ids {
            for part in [NotePart::Body, NotePart::Point(0)] {
                let m = s.model();
                let before = m.annotations[&id].clone();
                if part != NotePart::Body && before.anchors().is_empty() {
                    continue;
                }
                let after = dragged(m, &before, part, [0.0, 0.0], [0.52, 0.48], &end);
                let cmd = edit(&before, &after).expect("it moved");
                let ctx = ExecContext::local_human(Origin::Gui, "t");
                s.execute(&[cmd], &ctx).unwrap();
                assert_eq!(s.model().annotations[&id], after, "{part:?}");
                assert_eq!(edit(&after, &after), None);
            }
        }
        // the point moved up to y = 5 and the line stayed at y = 2.5
        let d = s
            .model()
            .annotations
            .values()
            .find(|a| matches!(a.kind, AnnotationKind::Dimension { .. }))
            .unwrap();
        let AnnotationKind::Dimension { offset, .. } = d.kind else {
            unreachable!()
        };
        assert!((5.0 + offset - 2.5).abs() < 1e-9, "{offset}");
        assert_eq!(d.measured(s.model()), Some(4.0));
    }

    #[test]
    fn annotations_are_hit_on_their_texts_and_lines() {
        let s = session(json!([
            {"op": "create_text", "view": {"plan": "Level 1"}, "at": [1, 1], "text": "Note"},
        ]));
        let m = s.model();
        let a = m.annotations.values().next().unwrap();
        let l =
            app_api::core_bim::annotation::layout(m, a, m.view_scale(a.view), &|_| String::new())
                .unwrap();
        let sc = screen([3.0, 4.0]);
        assert_eq!(distance(&sc, &l, sc.pos([1.1, 1.05])), 0.0);
        assert!(distance(&sc, &l, sc.pos([1.1, 2.0])) > 20.0);
    }

    #[test]
    fn surfaces_are_picked_for_tags() {
        let s = session(json!([
            {"op": "create_slab", "outline": [[0, 0], [6, 0], [6, 8], [0, 8]],
                "thickness": 0.12, "material": "C30", "name": "L1", "level": "Level 1"},
        ]));
        let m = s.model();
        let plan = ViewRef::Plan(m.resolve_level("Level 1").unwrap());
        assert_eq!(surface_at(m, plan, [3.0, 4.0]), m.resolve("L1").ok());
        assert_eq!(surface_at(m, plan, [9.0, 4.0]), None);
    }
}
