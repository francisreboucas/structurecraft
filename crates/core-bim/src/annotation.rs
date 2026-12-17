//! Annotations of plans and elevations (RFC 0016): dimensions, texts and tags.
//!
//! An annotation belongs to a view and holds on to the model by its anchors: its points and
//! values are worked out at each drawing and never stored. Sizes are millimetres on paper,
//! turned into model lengths by the view's scale. [`layout`] gives what both the 2D views and
//! the DXF draw.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
    BimError, Element, ElementKind, Entity, EntityKey, GridCurve, GridDirection, Id, Model, Op,
    Point3, SectionRef,
};

/// The scale of a view without settings: 1:50.
pub const DEFAULT_SCALE: u32 = 50;
/// Largest denominator of a view's scale.
pub const MAX_SCALE: u32 = 10_000;
/// Text height of a new annotation, on paper (mm).
pub const DEFAULT_TEXT_HEIGHT: f64 = 2.5;
/// Text heights an annotation may have, on paper (mm).
pub const TEXT_HEIGHTS: std::ops::RangeInclusive<f64> = 1.0..=20.0;
/// Longest text of a note, in characters.
pub const MAX_TEXT: usize = 2000;
/// Shortest length a dimension measures (m).
pub const MIN_DIMENSION: f64 = 1e-3;

/// How far from a view's plane a point still lies in it (m), as the 2D views take it.
const IN_PLANE: f64 = 0.02;
/// Distance between the lines of a text, in text heights.
const LINE_PITCH: f64 = 1.5;
/// Mean width of a character, in text heights. The fonts that draw the texts are not known
/// here: this places leaders and is enough to pick a text with the pointer.
const CHAR_WIDTH: f64 = 0.65;

/// A 2D view of the model: the plan of a level or the elevation of an orthogonal grid line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "view", content = "id", rename_all = "snake_case")]
pub enum ViewRef {
    /// The plan of a level.
    Plan(Id),
    /// The elevation along an orthogonal grid line.
    Elevation(Id),
}

impl ViewRef {
    /// The level or the grid line of the view.
    pub fn id(self) -> Id {
        match self {
            ViewRef::Plan(id) | ViewRef::Elevation(id) => id,
        }
    }
}

/// What is set for a view. A view without settings is at 1:50.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewSettings {
    pub view: ViewRef,
    /// The denominator of the scale: 50 is 1:50. From 1 to 10 000.
    pub scale: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Annotation {
    pub id: Id,
    pub view: ViewRef,
    /// Text height on paper (mm), from 1 to 20.
    pub text_height: f64,
    pub kind: AnnotationKind,
}

/// What an annotation says. Every `[f64; 2]` is in metres in the view: `[x, y]` in plans,
/// `[y, z]` in the elevation of an X line and `[x, z]` in that of a Y line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AnnotationKind {
    /// The distance between two points, always measured from the model.
    Dimension {
        a: Anchor,
        b: Anchor,
        direction: DimensionDirection,
        /// Signed distance from `a` to the dimension line (m), across the measured direction:
        /// up for a horizontal dimension, to the right for a vertical one, to the left of the
        /// way from `a` to `b` for an aligned one.
        offset: f64,
    },
    Text {
        /// Lower left corner of the first line.
        at: [f64; 2],
        /// 1 to 2000 characters; line breaks allowed.
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leader: Option<Anchor>,
    },
    /// An element's data, read from the element.
    Tag {
        element: Id,
        /// Centre of the tag, relative to the element's reference point (m).
        offset: [f64; 2],
        /// At least one, without repeats; one line each.
        fields: Vec<TagField>,
        leader: bool,
    },
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum DimensionDirection {
    /// Along the line between the two points.
    #[default]
    Aligned,
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TagField {
    Name,
    Section,
    Material,
}

impl TagField {
    pub const ALL: [TagField; 3] = [TagField::Name, TagField::Section, TagField::Material];
}

/// A point of an annotation.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Anchor {
    /// What the point holds on to; `None` for a free point.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<AnchorTarget>,
    /// The point when it was last set (view coordinates).
    pub at: [f64; 2],
}

impl Anchor {
    pub fn free(at: [f64; 2]) -> Anchor {
        Anchor { target: None, at }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum End {
    Start,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum AnchorTarget {
    /// The start or the end of a member's axis.
    MemberEnd { element: Id, end: End },
    /// The point of the line nearest to `at`.
    Grid { grid: Id },
    /// The crossing nearest to `at` (arcs have two); plans.
    GridCrossing { a: Id, b: Id },
    /// Where a grid line meets a level; elevations.
    GridLevel { grid: Id, level: Id },
    /// `at` moved to the level's height; elevations.
    Level { level: Id },
}

impl AnchorTarget {
    /// The entities it holds on to.
    fn ids(&self) -> [Option<Id>; 2] {
        match *self {
            AnchorTarget::MemberEnd { element, .. } => [Some(element), None],
            AnchorTarget::Grid { grid } => [Some(grid), None],
            AnchorTarget::GridCrossing { a, b } => [Some(a), Some(b)],
            AnchorTarget::GridLevel { grid, level } => [Some(grid), Some(level)],
            AnchorTarget::Level { level } => [Some(level), None],
        }
    }
}

/// Whether an annotation's points hold on to the model. Derived, never stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationState {
    /// It holds on to nothing.
    Free,
    Attached,
    /// Something it held on to is gone, or gives no point any more.
    Loose,
    /// A tag whose element does not show in the view: not drawn.
    Hidden,
}

/// The plane of a 2D view: maps points of the model to the view.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ViewPlane {
    Plan {
        z: f64,
    },
    /// The vertical plane of an orthogonal grid line.
    Elevation {
        direction: GridDirection,
        offset: f64,
    },
}

impl ViewPlane {
    /// `None` when the level or the grid line is gone, or the line is a free one.
    pub fn of(model: &Model, view: ViewRef) -> Option<ViewPlane> {
        match view {
            ViewRef::Plan(l) => model
                .levels
                .get(&l)
                .map(|l| ViewPlane::Plan { z: l.elevation }),
            ViewRef::Elevation(g) => {
                let g = model.grids.get(&g).filter(|g| g.shape.is_none())?;
                Some(ViewPlane::Elevation {
                    direction: g.direction,
                    offset: g.offset,
                })
            }
        }
    }

    pub fn is_plan(self) -> bool {
        matches!(self, ViewPlane::Plan { .. })
    }

    /// The point in view coordinates (m), projected onto the view.
    pub fn project(self, p: &Point3) -> [f64; 2] {
        match self {
            ViewPlane::Plan { .. } => [p.x, p.y],
            ViewPlane::Elevation { direction, .. } => match direction {
                GridDirection::X => [p.y, p.z],
                GridDirection::Y => [p.x, p.z],
            },
        }
    }

    /// Whether the point lies in the plane (within 2 cm, as the 2D views take it).
    pub fn contains(self, p: &Point3) -> bool {
        let d = match self {
            ViewPlane::Plan { z } => p.z - z,
            ViewPlane::Elevation { direction, offset } => match direction {
                GridDirection::X => p.x - offset,
                GridDirection::Y => p.y - offset,
            },
        };
        d.abs() < IN_PLANE
    }

    /// Where a grid line cuts the plane of an elevation: its horizontal coordinates (two for
    /// some arcs). None in plans, and for lines parallel to the view.
    fn cuts(self, curve: &GridCurve) -> Vec<f64> {
        let ViewPlane::Elevation { direction, offset } = self else {
            return vec![];
        };
        let (point, dir, k) = match direction {
            GridDirection::X => ([offset, 0.0], [0.0, 1.0], 1),
            GridDirection::Y => ([0.0, offset], [1.0, 0.0], 0),
        };
        GridCurve::Line {
            point,
            dir,
            t0: f64::NEG_INFINITY,
            t1: f64::INFINITY,
        }
        .intersect(curve)
        .into_iter()
        .map(|p| p[k])
        .collect()
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn nearest(points: impl IntoIterator<Item = [f64; 2]>, at: [f64; 2]) -> Option<[f64; 2]> {
    points
        .into_iter()
        .min_by(|a, b| dist(*a, at).total_cmp(&dist(*b, at)))
}

/// The points a target gives in a view: none when it is gone or gives no point there, two for
/// some arcs. `at` places the targets that only fix one coordinate.
pub fn target_points(
    model: &Model,
    view: ViewRef,
    target: &AnchorTarget,
    at: [f64; 2],
) -> Vec<[f64; 2]> {
    let Some(plane) = ViewPlane::of(model, view) else {
        return vec![];
    };
    let curve = |grid: &Id| model.grids.get(grid).map(|g| g.curve());
    // levels are lines in elevations only
    let height = |level: &Id| {
        let l = model.levels.get(level).filter(|_| !plane.is_plan())?;
        Some(l.elevation)
    };
    match target {
        AnchorTarget::MemberEnd { element, end } => model
            .elements
            .get(element)
            .and_then(|e| e.axis())
            .map(|axis| {
                plane.project(match end {
                    End::Start => &axis.start,
                    End::End => &axis.end,
                })
            })
            .into_iter()
            .collect(),
        AnchorTarget::Grid { grid } => match curve(grid) {
            Some(c) if plane.is_plan() => vec![c.nearest(at)],
            Some(c) => plane.cuts(&c).into_iter().map(|u| [u, at[1]]).collect(),
            None => vec![],
        },
        AnchorTarget::GridCrossing { a, b } => match (curve(a), curve(b)) {
            (Some(a), Some(b)) if plane.is_plan() => a.intersect(&b),
            _ => vec![],
        },
        AnchorTarget::GridLevel { grid, level } => match (curve(grid), height(level)) {
            (Some(c), Some(z)) => plane.cuts(&c).into_iter().map(|u| [u, z]).collect(),
            _ => vec![],
        },
        AnchorTarget::Level { level } => height(level).map(|z| [at[0], z]).into_iter().collect(),
    }
}

/// An anchor's point in its view, and whether it is free, attached or loose. Of several points
/// it takes the nearest to its last one; a loose anchor stays at its last one.
pub fn resolve_anchor(
    model: &Model,
    view: ViewRef,
    anchor: &Anchor,
) -> ([f64; 2], AnnotationState) {
    match &anchor.target {
        None => (anchor.at, AnnotationState::Free),
        Some(t) => match nearest(target_points(model, view, t, anchor.at), anchor.at) {
            Some(p) => (p, AnnotationState::Attached),
            None => (anchor.at, AnnotationState::Loose),
        },
    }
}

/// The reference point of an element's tag in a view; `None` when the element does not show
/// there. The middle of a member that lies in the view, the axis of a column cut by or rising
/// from the plan, the middle of the outline's bounding box of a slab, roof or plate, the
/// position of a footing, a cap or a pile.
pub fn tag_point(model: &Model, view: ViewRef, e: &Element) -> Option<[f64; 2]> {
    let plane = ViewPlane::of(model, view)?;
    let middle = |a: &Point3, b: &Point3| {
        let (a, b) = (plane.project(a), plane.project(b));
        [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]
    };
    let of_outline = |outline: &[Point3]| {
        let (lo, hi) = outline.iter().map(|p| plane.project(p)).fold(
            ([f64::INFINITY; 2], [f64::NEG_INFINITY; 2]),
            |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            },
        );
        (lo[0] <= hi[0]).then_some([(lo[0] + hi[0]) / 2.0, (lo[1] + hi[1]) / 2.0])
    };
    let in_plan = |p: &Point3| plane.is_plan() && plane.contains(p);
    match &e.kind {
        ElementKind::Member { kind, axis, .. } => {
            if plane.contains(&axis.start) && plane.contains(&axis.end) {
                return Some(middle(&axis.start, &axis.end));
            }
            let ViewPlane::Plan { z } = plane else {
                return None;
            };
            let (lo, hi) = (axis.lower().z, axis.upper().z);
            let cut = lo < z - IN_PLANE && hi > z - IN_PLANE;
            let rises = (lo - z).abs() < IN_PLANE;
            (kind.is_vertical() && (cut || rises)).then(|| plane.project(&axis.start))
        }
        ElementKind::Slab { outline, .. } => {
            in_plan(outline.first()?).then(|| of_outline(outline))?
        }
        // a roof shows in the plan of its level, whatever its height
        ElementKind::Roof { outline, .. } => {
            (matches!(view, ViewRef::Plan(l) if e.level == Some(l))).then(|| of_outline(outline))?
        }
        ElementKind::Plate { outline, .. } => outline
            .iter()
            .all(|p| plane.contains(p))
            .then(|| of_outline(outline))?,
        ElementKind::Footing { position, .. } | ElementKind::PileCap { position, .. } => {
            in_plan(position).then(|| plane.project(position))
        }
        ElementKind::StripFooting { axis, .. } => {
            in_plan(&axis.start).then(|| middle(&axis.start, &axis.end))
        }
        // a pile shows with the cap over it
        ElementKind::Pile { position: p, .. } => {
            let covers = |c: &Element| match &c.kind {
                ElementKind::PileCap {
                    position: c,
                    b,
                    l,
                    h,
                } => {
                    in_plan(c)
                        && (p.x - c.x).abs() <= b / 2.0 + 1e-3
                        && (p.y - c.y).abs() <= l / 2.0 + 1e-3
                        && p.z >= c.z - h - 1e-3
                        && p.z <= c.z + 1e-3
                }
                _ => false,
            };
            model
                .elements
                .values()
                .any(covers)
                .then(|| plane.project(p))
        }
        ElementKind::Connection { .. } => None,
    }
}

impl TagField {
    /// What the field says about an element; `None` when the element has no such data (the
    /// section of a roof). Sizes are in centimetres, as sections are named.
    pub fn text(self, e: &Element) -> Option<String> {
        let cm = |v: f64| {
            let s = format!("{:.1}", v * 100.0);
            s.strip_suffix(".0").map(String::from).unwrap_or(s)
        };
        match self {
            TagField::Name => Some(e.label()),
            TagField::Material => Some(e.material.grade.clone()).filter(|g| !g.is_empty()),
            TagField::Section => match &e.kind {
                ElementKind::Member { section, .. } => Some(match section {
                    SectionRef::Rectangular { b, h } => format!("{}x{}", cm(*b), cm(*h)),
                    s => s.to_string(),
                }),
                ElementKind::Slab { thickness, .. } => Some(format!("h={}", cm(*thickness))),
                ElementKind::Footing { b, l, h, .. } | ElementKind::PileCap { b, l, h, .. } => {
                    Some(format!("{}x{}x{}", cm(*b), cm(*l), cm(*h)))
                }
                ElementKind::StripFooting { b, h, .. } => Some(format!("{}x{}", cm(*b), cm(*h))),
                ElementKind::Pile { diameter, .. } => Some(format!("ø{}", cm(*diameter))),
                ElementKind::Plate { thickness, .. } => Some(format!("t={}", cm(*thickness))),
                ElementKind::Roof { .. } | ElementKind::Connection { .. } => None,
            },
        }
    }
}

impl Annotation {
    /// Its points: the two of a dimension, the leader's of a text.
    pub fn anchors(&self) -> Vec<&Anchor> {
        match &self.kind {
            AnnotationKind::Dimension { a, b, .. } => vec![a, b],
            AnnotationKind::Text { leader, .. } => leader.iter().collect(),
            AnnotationKind::Tag { .. } => vec![],
        }
    }

    fn anchors_mut(&mut self) -> Vec<&mut Anchor> {
        match &mut self.kind {
            AnnotationKind::Dimension { a, b, .. } => vec![a, b],
            AnnotationKind::Text { leader, .. } => leader.iter_mut().collect(),
            AnnotationKind::Tag { .. } => vec![],
        }
    }

    pub fn state(&self, model: &Model) -> AnnotationState {
        if ViewPlane::of(model, self.view).is_none() {
            return AnnotationState::Loose;
        }
        if let AnnotationKind::Tag { element, .. } = &self.kind {
            return match model.elements.get(element) {
                None => AnnotationState::Loose,
                Some(e) if tag_point(model, self.view, e).is_none() => AnnotationState::Hidden,
                Some(_) => AnnotationState::Attached,
            };
        }
        let states: Vec<_> = self
            .anchors()
            .into_iter()
            .map(|a| resolve_anchor(model, self.view, a).1)
            .collect();
        [AnnotationState::Loose, AnnotationState::Attached]
            .into_iter()
            .find(|s| states.contains(s))
            .unwrap_or(AnnotationState::Free)
    }

    /// What a dimension measures now (m); `None` for the other kinds.
    pub fn measured(&self, model: &Model) -> Option<f64> {
        let AnnotationKind::Dimension {
            a, b, direction, ..
        } = &self.kind
        else {
            return None;
        };
        let a = resolve_anchor(model, self.view, a).0;
        let b = resolve_anchor(model, self.view, b).0;
        Some(measure(a, b, *direction))
    }
}

/// The distance between two points in a dimension's direction (m).
pub fn measure(a: [f64; 2], b: [f64; 2], direction: DimensionDirection) -> f64 {
    match direction {
        DimensionDirection::Aligned => dist(a, b),
        DimensionDirection::Horizontal => (b[0] - a[0]).abs(),
        DimensionDirection::Vertical => (b[1] - a[1]).abs(),
    }
}

/// The unit vectors of a dimension: along what it measures, and across it, where its offset
/// is positive.
fn axes(a: [f64; 2], b: [f64; 2], direction: DimensionDirection) -> ([f64; 2], [f64; 2]) {
    match direction {
        DimensionDirection::Horizontal => ([1.0, 0.0], [0.0, 1.0]),
        DimensionDirection::Vertical => ([0.0, 1.0], [1.0, 0.0]),
        DimensionDirection::Aligned => {
            let l = dist(a, b);
            let d = if l < 1e-9 {
                [1.0, 0.0]
            } else {
                [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
            };
            (d, [-d[1], d[0]])
        }
    }
}

/// The offset that makes a dimension's line pass through `p`.
pub fn dimension_offset(
    a: [f64; 2],
    b: [f64; 2],
    direction: DimensionDirection,
    p: [f64; 2],
) -> f64 {
    let (_, n) = axes(a, b, direction);
    (p[0] - a[0]) * n[0] + (p[1] - a[1]) * n[1]
}

// -------------------------------------------------------------------------------- layout

/// Where a text sits about its point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextAlign {
    LowerLeft,
    /// Centred, the baseline on the point.
    LowerCentre,
    /// Ending at the point.
    LowerRight,
    /// Centred both ways.
    Centre,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutText {
    pub text: String,
    /// View coordinates (m).
    pub at: [f64; 2],
    /// Height of the capitals (m).
    pub height: f64,
    /// Degrees, counter-clockwise.
    pub rotation: f64,
    pub align: TextAlign,
}

impl LayoutText {
    /// The corners of the text's box, its width estimated from the number of characters.
    pub fn corners(&self) -> [[f64; 2]; 4] {
        let (w, h) = (text_width(&self.text, self.height), self.height);
        let (x, y) = match self.align {
            TextAlign::LowerLeft => (0.0, 0.0),
            TextAlign::LowerCentre => (-w / 2.0, 0.0),
            TextAlign::LowerRight => (-w, 0.0),
            TextAlign::Centre => (-w / 2.0, -h / 2.0),
        };
        let (s, c) = self.rotation.to_radians().sin_cos();
        [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
            .map(|[u, v]| [self.at[0] + u * c - v * s, self.at[1] + u * s + v * c])
    }
}

/// What an annotation draws, in view coordinates (m).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Layout {
    pub lines: Vec<[[f64; 2]; 2]>,
    pub texts: Vec<LayoutText>,
}

fn text_width(s: &str, height: f64) -> f64 {
    s.chars().count() as f64 * CHAR_WIDTH * height
}

/// The lines and texts of an annotation, in view coordinates; `None` when it is not drawn (a
/// tag whose element does not show in the view, a view that is gone). `scale` is the denominator
/// that sizes it: the view's own, or that of the sheet it is placed on. `value` writes a
/// dimension's length (m) in the reader's units. Proportions are multiples of the text height.
pub fn layout(
    model: &Model,
    annotation: &Annotation,
    scale: u32,
    value: &dyn Fn(f64) -> String,
) -> Option<Layout> {
    let view = annotation.view;
    ViewPlane::of(model, view)?;
    let h = annotation.text_height * f64::from(scale) / 1000.0;
    let point = |a: &Anchor| resolve_anchor(model, view, a).0;
    Some(match &annotation.kind {
        AnnotationKind::Dimension {
            a,
            b,
            direction,
            offset,
        } => {
            let (a, b) = (point(a), point(b));
            let text = value(measure(a, b, *direction));
            dimension_layout(a, b, *direction, *offset, h, text)
        }
        AnnotationKind::Text { at, text, leader } => {
            text_layout(*at, text, leader.as_ref().map(point), h)
        }
        AnnotationKind::Tag {
            element,
            offset,
            fields,
            leader,
        } => match model.elements.get(element) {
            Some(e) => {
                let p = tag_point(model, view, e)?;
                let mut lines: Vec<String> = fields.iter().filter_map(|f| f.text(e)).collect();
                if lines.is_empty() {
                    lines.push(e.label());
                }
                let centre = [p[0] + offset[0], p[1] + offset[1]];
                tag_layout(centre, lines, leader.then_some(p), h)
            }
            // a merge can bring a tag without its element: at its offset from the origin
            None => tag_layout(*offset, vec!["?".into()], None, h),
        },
    })
}

/// Extension lines, the dimension line, an oblique tick at each end and the value centred
/// above the line, reading from below or from the right.
fn dimension_layout(
    a: [f64; 2],
    b: [f64; 2],
    direction: DimensionDirection,
    offset: f64,
    h: f64,
    text: String,
) -> Layout {
    let mut out = Layout::default();
    let (d, n) = axes(a, b, direction);
    let across = |p: [f64; 2], k: f64| [p[0] + n[0] * k, p[1] + n[1] * k];
    let rise = (b[0] - a[0]) * n[0] + (b[1] - a[1]) * n[1];
    let ends = [(a, offset), (b, offset - rise)];
    for (p, k) in ends {
        // from just off the point to just past the dimension line
        if k.abs() > 0.4 * h {
            let s = k.signum();
            out.lines
                .push([across(p, s * 0.4 * h), across(p, k + s * 0.5 * h)]);
        }
    }
    let [pa, pb] = ends.map(|(p, k)| across(p, k));
    out.lines.push([pa, pb]);
    let mut angle = d[1].atan2(d[0]).to_degrees();
    if angle > 90.0 + 1e-6 {
        angle -= 180.0;
    } else if angle <= -90.0 + 1e-6 {
        angle += 180.0;
    }
    let (s, c) = angle.to_radians().sin_cos();
    // the ticks, at 45° to the line as it reads
    let t = [(c - s) * 0.5 * h, (s + c) * 0.5 * h];
    for p in [pa, pb] {
        out.lines
            .push([[p[0] - t[0], p[1] - t[1]], [p[0] + t[0], p[1] + t[1]]]);
    }
    out.texts.push(LayoutText {
        text,
        at: [
            (pa[0] + pb[0]) / 2.0 - s * 0.4 * h,
            (pa[1] + pb[1]) / 2.0 + c * 0.4 * h,
        ],
        height: h,
        rotation: angle,
        align: TextAlign::LowerCentre,
    });
    out
}

/// The lines of a text from its lower left corner down, and a leader from the first one to
/// `tip`, ending in an arrow.
fn text_layout(at: [f64; 2], text: &str, tip: Option<[f64; 2]>, h: f64) -> Layout {
    let mut out = Layout::default();
    for (i, line) in text.lines().enumerate() {
        if !line.trim().is_empty() {
            out.texts.push(LayoutText {
                text: line.trim_end().to_string(),
                at: [at[0], at[1] - i as f64 * LINE_PITCH * h],
                height: h,
                rotation: 0.0,
                align: TextAlign::LowerLeft,
            });
        }
    }
    let Some(tip) = tip else { return out };
    let w = text_width(text.lines().next().unwrap_or_default().trim_end(), h);
    // from the side of the first line nearer to the point
    let x = if tip[0] < at[0] + w / 2.0 {
        at[0] - 0.5 * h
    } else {
        at[0] + w + 0.5 * h
    };
    let from = [x, at[1] + h / 2.0];
    let l = dist(from, tip);
    if l > 1e-9 {
        out.lines.push([from, tip]);
        let back = [(from[0] - tip[0]) / l * h, (from[1] - tip[1]) / l * h];
        for turn in [18.0f64, -18.0] {
            let (s, c) = turn.to_radians().sin_cos();
            let barb = [
                tip[0] + back[0] * c - back[1] * s,
                tip[1] + back[0] * s + back[1] * c,
            ];
            out.lines.push([tip, barb]);
        }
    }
    out
}

/// The lines of a tag centred on `centre`, and a leader from its edge to `point`.
fn tag_layout(centre: [f64; 2], lines: Vec<String>, point: Option<[f64; 2]>, h: f64) -> Layout {
    let mut out = Layout::default();
    let n = lines.len() as f64;
    let w = lines.iter().map(|l| text_width(l, h)).fold(0.0, f64::max);
    for (i, text) in lines.into_iter().enumerate() {
        let up = ((n - 1.0) / 2.0 - i as f64) * LINE_PITCH * h;
        out.texts.push(LayoutText {
            text,
            at: [centre[0], centre[1] + up],
            height: h,
            rotation: 0.0,
            align: TextAlign::Centre,
        });
    }
    if let Some(p) = point {
        let half = [
            w / 2.0 + 0.4 * h,
            ((n - 1.0) * LINE_PITCH + 1.0) * h / 2.0 + 0.4 * h,
        ];
        let v = [p[0] - centre[0], p[1] - centre[1]];
        let k = (v[0].abs() / half[0]).max(v[1].abs() / half[1]);
        // none while the point is under the tag
        if k > 1.0 {
            out.lines
                .push([[centre[0] + v[0] / k, centre[1] + v[1] / k], p]);
        }
    }
    out
}

impl Model {
    /// The denominator of a view's scale: 50 is 1:50.
    pub fn view_scale(&self, view: ViewRef) -> u32 {
        self.view_settings
            .get(&view.id())
            .map_or(DEFAULT_SCALE, |s| s.scale)
    }

    /// A size on paper (mm) as a length of the model in a view (m).
    pub fn paper(&self, view: ViewRef, mm: f64) -> f64 {
        mm * self.view_scale(view) as f64 / 1000.0
    }

    pub fn annotations_in(&self, view: ViewRef) -> impl Iterator<Item = &Annotation> {
        self.annotations.values().filter(move |a| a.view == view)
    }

    /// An annotation by UUID or a unique prefix of at least 4 characters.
    pub fn resolve_annotation(&self, r: &str) -> Result<Id, BimError> {
        let needle = r.trim().to_ascii_lowercase().replace('-', "");
        let mut hits = self
            .annotations
            .keys()
            .filter(|id| needle.len() >= 4 && id.0.simple().to_string().starts_with(&needle));
        match (hits.next(), hits.next()) {
            (Some(id), None) => Ok(*id),
            (Some(_), Some(_)) => Err(BimError::AmbiguousRef(r.to_string())),
            _ => Err(BimError::UnknownAnnotation(r.to_string())),
        }
    }

    /// The elements with a tag in a view: they lose their automatic label there.
    pub fn tagged_in(&self, view: ViewRef) -> BTreeSet<Id> {
        self.annotations_in(view)
            .filter_map(|a| match &a.kind {
                AnnotationKind::Tag { element, .. } => Some(*element),
                _ => None,
            })
            .collect()
    }

    /// What the deletions among `ops` do to the annotations, to apply before them: the tags of
    /// a deleted element go with it, as do the annotations and settings of a deleted level's
    /// plan and of a deleted grid line's elevation; other anchors on what is deleted take
    /// their last point and become loose.
    pub fn annotation_effects(&self, ops: &[Op]) -> Vec<Op> {
        if self.annotations.is_empty() && self.view_settings.is_empty() {
            return vec![];
        }
        let gone = crate::sheet::deleted(ops);
        if gone.is_empty() {
            return vec![];
        }
        let mut out = vec![];
        for a in self.annotations.values() {
            let before = || Entity::Annotation(a.clone());
            let tag_gone =
                matches!(&a.kind, AnnotationKind::Tag { element, .. } if gone.contains(element));
            if tag_gone || gone.contains(&a.view.id()) {
                out.push(Op::Delete { before: before() });
                continue;
            }
            let mut after = a.clone();
            for anchor in after.anchors_mut() {
                let held = anchor.target.map_or([None; 2], |t| t.ids());
                if held.iter().flatten().any(|id| gone.contains(id)) {
                    anchor.at = resolve_anchor(self, a.view, anchor).0;
                }
            }
            if after != *a {
                out.push(Op::Update {
                    before: before(),
                    after: Entity::Annotation(after),
                });
            }
        }
        for s in self.view_settings.values() {
            if gone.contains(&s.view.id()) {
                out.push(Op::Delete {
                    before: Entity::ViewSettings(s.clone()),
                });
            }
        }
        out
    }
}

impl Op {
    /// Whether it touches only what is written on the drawings (annotations, the views'
    /// settings, and the sheets with what they use), which the analysis and the checks do not
    /// read.
    pub fn is_drawing_only(&self) -> bool {
        matches!(
            self.key(),
            EntityKey::Annotation(_)
                | EntityKey::ViewSettings(_)
                | EntityKey::Sheet(_)
                | EntityKey::TitleBlock(_)
                | EntityKey::Image(_)
                | EntityKey::Variable(_)
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Laid out at the view's own scale.
    fn layout(m: &Model, a: &Annotation, value: &dyn Fn(f64) -> String) -> Option<Layout> {
        super::layout(m, a, m.view_scale(a.view), value)
    }
    use crate::{
        Document, GridLine, GridShape, Level, Line3, MaterialFamily, MaterialRef, MemberKind,
    };

    struct Fixture {
        m: Model,
        /// Grid lines 1 (x = 0), 2 (x = 6), A (y = 0) and a full circle of radius 5.
        g1: Id,
        g2: Id,
        ga: Id,
        arc: Id,
        /// Levels at 0 and 3 m.
        l0: Id,
        l1: Id,
        beam: Id,
        column: Id,
    }

    fn fixture() -> Fixture {
        let mut m = Model::new("t", "en-US");
        let mut grid = |name: &str, direction, offset, shape| {
            let g = GridLine {
                id: Id::new(),
                name: name.into(),
                direction,
                offset,
                shape,
                look: Default::default(),
            };
            let id = g.id;
            m.grids.insert(id, g);
            id
        };
        let g1 = grid("1", GridDirection::X, 0.0, None);
        let g2 = grid("2", GridDirection::X, 6.0, None);
        let ga = grid("A", GridDirection::Y, 0.0, None);
        let arc = grid(
            "R",
            GridDirection::X,
            0.0,
            Some(GridShape::Arc {
                center: [0.0, 0.0],
                radius: 5.0,
                start_angle: 0.0,
                end_angle: 360.0,
            }),
        );
        let mut level = |name: &str, elevation| {
            let l = Level {
                id: Id::new(),
                name: name.into(),
                elevation,
            };
            let id = l.id;
            m.levels.insert(id, l);
            id
        };
        let (l0, l1) = (level("L0", 0.0), level("L1", 3.0));
        let mut member = |name: &str, kind, a: [f64; 3], b: [f64; 3]| {
            let e = Element {
                id: Id::new(),
                name: Some(name.into()),
                level: Some(l1),
                material: MaterialRef {
                    family: MaterialFamily::Concrete,
                    grade: "C30".into(),
                },
                kind: ElementKind::Member {
                    kind,
                    axis: Line3 {
                        start: Point3::new(a[0], a[1], a[2]),
                        end: Point3::new(b[0], b[1], b[2]),
                    },
                    section: SectionRef::Rectangular { b: 0.2, h: 0.5 },
                    rotation: 0.0,
                    releases: Default::default(),
                },
                member_type: None,
                ext: Default::default(),
            };
            let id = e.id;
            m.elements.insert(id, e);
            id
        };
        let beam = member("B1", MemberKind::Beam, [0.0, 0.0, 3.0], [6.0, 0.0, 3.0]);
        let column = member("C1", MemberKind::Column, [0.0, 0.0, 0.0], [0.0, 0.0, 3.0]);
        Fixture {
            m,
            g1,
            g2,
            ga,
            arc,
            l0,
            l1,
            beam,
            column,
        }
    }

    fn on(target: AnchorTarget, at: [f64; 2]) -> Anchor {
        Anchor {
            target: Some(target),
            at,
        }
    }

    fn annotation(view: ViewRef, kind: AnnotationKind) -> Annotation {
        Annotation {
            id: Id::new(),
            view,
            text_height: 2.5,
            kind,
        }
    }

    fn tag(view: ViewRef, element: Id) -> Annotation {
        annotation(
            view,
            AnnotationKind::Tag {
                element,
                offset: [0.0, 1.0],
                fields: vec![TagField::Name, TagField::Section],
                leader: true,
            },
        )
    }

    fn metres(v: f64) -> String {
        format!("{v:.3} m")
    }

    #[test]
    fn targets_give_their_points_in_the_views_that_allow_them() {
        use AnchorTarget as T;
        use AnnotationState::{Attached, Loose};
        let f = fixture();
        let (plan, elev) = (ViewRef::Plan(f.l1), ViewRef::Elevation(f.ga));
        let point = |view, t, at| resolve_anchor(&f.m, view, &on(t, at));

        let end = T::MemberEnd {
            element: f.beam,
            end: End::End,
        };
        assert_eq!(point(plan, end, [9.0, 9.0]), ([6.0, 0.0], Attached));
        assert_eq!(point(elev, end, [9.0, 9.0]), ([6.0, 3.0], Attached));

        let grid = T::Grid { grid: f.g2 };
        assert_eq!(point(plan, grid, [5.0, -1.0]), ([6.0, -1.0], Attached));
        assert_eq!(point(elev, grid, [5.0, 1.0]), ([6.0, 1.0], Attached));
        // the elevation's own line is not a line of it
        let own = T::Grid { grid: f.ga };
        assert_eq!(point(elev, own, [5.0, 1.0]), ([5.0, 1.0], Loose));

        let crossing = T::GridCrossing { a: f.g2, b: f.ga };
        assert_eq!(point(plan, crossing, [0.0, 0.0]), ([6.0, 0.0], Attached));
        assert_eq!(point(elev, crossing, [0.0, 0.0]).1, Loose);

        let grid_level = T::GridLevel {
            grid: f.g2,
            level: f.l1,
        };
        assert_eq!(point(elev, grid_level, [0.0, 0.0]), ([6.0, 3.0], Attached));
        assert_eq!(point(plan, grid_level, [0.0, 0.0]).1, Loose);
        let level = T::Level { level: f.l1 };
        assert_eq!(point(elev, level, [2.0, 0.0]), ([2.0, 3.0], Attached));
        assert_eq!(point(plan, level, [2.0, 0.0]).1, Loose);
    }

    #[test]
    fn crossings_of_an_arc_keep_the_nearer_one_until_they_stop_crossing() {
        let mut f = fixture();
        let plan = ViewRef::Plan(f.l1);
        let t = AnchorTarget::GridCrossing { a: f.arc, b: f.g1 };
        let lower = on(t, [0.0, -5.0]);
        let p = |m: &Model| resolve_anchor(m, plan, &lower);
        assert!((p(&f.m).0[1] + 5.0).abs() < 1e-9);
        f.m.grids.get_mut(&f.g1).unwrap().offset = 3.0;
        assert!(dist(p(&f.m).0, [3.0, -4.0]) < 1e-9);
        f.m.grids.get_mut(&f.g1).unwrap().offset = 8.0;
        assert_eq!(p(&f.m), ([0.0, -5.0], AnnotationState::Loose));
    }

    #[test]
    fn a_dimension_follows_a_moved_axis_and_member() {
        let mut f = fixture();
        let dim = annotation(
            ViewRef::Plan(f.l1),
            AnnotationKind::Dimension {
                a: on(
                    AnchorTarget::MemberEnd {
                        element: f.beam,
                        end: End::Start,
                    },
                    [0.0, 0.0],
                ),
                b: on(AnchorTarget::Grid { grid: f.g2 }, [6.0, -1.0]),
                direction: DimensionDirection::Horizontal,
                offset: -1.0,
            },
        );
        assert_eq!(dim.measured(&f.m), Some(6.0));
        assert_eq!(dim.state(&f.m), AnnotationState::Attached);
        f.m.grids.get_mut(&f.g2).unwrap().offset = 7.5;
        assert_eq!(dim.measured(&f.m), Some(7.5));
        if let ElementKind::Member { axis, .. } = &mut f.m.elements.get_mut(&f.beam).unwrap().kind {
            axis.start.x = 1.0;
        }
        assert_eq!(dim.measured(&f.m), Some(6.5));
    }

    #[test]
    fn tags_show_where_their_element_does() {
        let f = fixture();
        let at = |view, id: &Id| tag_point(&f.m, view, &f.m.elements[id]);
        let (l0, l1) = (ViewRef::Plan(f.l0), ViewRef::Plan(f.l1));
        let (ga, g2) = (ViewRef::Elevation(f.ga), ViewRef::Elevation(f.g2));
        assert_eq!(at(l1, &f.beam), Some([3.0, 0.0]));
        assert_eq!(at(l0, &f.beam), None);
        assert_eq!(at(ga, &f.beam), Some([3.0, 3.0]));
        assert_eq!(at(g2, &f.beam), None);
        // cut by the upper plan, rising from the lower one
        assert_eq!(at(l1, &f.column), Some([0.0, 0.0]));
        assert_eq!(at(l0, &f.column), Some([0.0, 0.0]));
        assert_eq!(at(ga, &f.column), Some([0.0, 1.5]));
        assert_eq!(at(g2, &f.column), None);
        assert_eq!(tag(l0, f.beam).state(&f.m), AnnotationState::Hidden);
        assert!(layout(&f.m, &tag(l0, f.beam), &metres).is_none());
    }

    #[test]
    fn sizes_follow_the_scale_and_points_do_not() {
        let mut f = fixture();
        let view = ViewRef::Plan(f.l1);
        let dim = annotation(
            view,
            AnnotationKind::Dimension {
                a: Anchor::free([0.0, 0.0]),
                b: Anchor::free([6.0, 0.5]),
                direction: DimensionDirection::Horizontal,
                offset: -1.0,
            },
        );
        let at_50 = layout(&f.m, &dim, &metres).unwrap();
        assert!((at_50.texts[0].height - 0.125).abs() < 1e-12);
        assert_eq!(at_50.texts[0].text, "6.000 m");
        // extension lines, the line, two ticks
        assert_eq!(at_50.lines.len(), 5);
        assert_eq!(at_50.lines[2], [[0.0, -1.0], [6.0, -1.0]]);
        f.m.view_settings
            .insert(f.l1, ViewSettings { view, scale: 100 });
        let at_100 = layout(&f.m, &dim, &metres).unwrap();
        assert!((at_100.texts[0].height - 0.25).abs() < 1e-12);
        assert_eq!(at_100.lines[2], at_50.lines[2]);
    }

    #[test]
    fn values_read_from_below_or_from_the_right() {
        let f = fixture();
        let read = |b: [f64; 2], direction| {
            let dim = annotation(
                ViewRef::Plan(f.l1),
                AnnotationKind::Dimension {
                    a: Anchor::free([0.0, 0.0]),
                    b: Anchor::free(b),
                    direction,
                    offset: 0.0,
                },
            );
            layout(&f.m, &dim, &metres).unwrap().texts.remove(0)
        };
        use DimensionDirection::{Aligned, Vertical};
        for (b, angle) in [
            ([4.0, 0.0], 0.0),
            ([-4.0, 0.0], 0.0),
            ([0.0, 4.0], 90.0),
            ([0.0, -4.0], 90.0),
            ([4.0, 4.0], 45.0),
            ([-4.0, -4.0], 45.0),
            ([-4.0, 4.0], -45.0),
        ] {
            let t = read(b, Aligned);
            assert!((t.rotation - angle).abs() < 1e-9, "{b:?}: {}", t.rotation);
        }
        let t = read([1.0, 4.0], Vertical);
        assert!((t.rotation - 90.0).abs() < 1e-9);
        // above the line as it reads: to the left of a vertical one
        assert!(t.at[0] < 0.0 && (t.at[1] - 2.0).abs() < 1e-9, "{:?}", t.at);
    }

    #[test]
    fn texts_and_tags_have_lines_and_leaders() {
        let f = fixture();
        let view = ViewRef::Plan(f.l1);
        let note = annotation(
            view,
            AnnotationKind::Text {
                at: [2.0, 2.0],
                text: "Viga de transição\nver detalhe".into(),
                leader: Some(Anchor::free([0.0, 0.0])),
            },
        );
        let l = layout(&f.m, &note, &metres).unwrap();
        assert_eq!(l.texts.len(), 2);
        assert!((l.texts[0].at[1] - l.texts[1].at[1] - 1.5 * 0.125).abs() < 1e-12);
        assert_eq!(l.lines.len(), 3, "the leader and its arrow");
        assert_eq!(l.lines[0][1], [0.0, 0.0]);

        let t = layout(&f.m, &tag(view, f.beam), &metres).unwrap();
        let texts: Vec<_> = t.texts.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(texts, ["B1", "20x50"]);
        assert_eq!(t.lines.len(), 1);
        assert_eq!(t.lines[0][1], [3.0, 0.0]);

        // a tag without its element (a merge): loose, at its offset from the origin
        let lost = tag(view, Id::new());
        assert_eq!(lost.state(&f.m), AnnotationState::Loose);
        let l = layout(&f.m, &lost, &metres).unwrap();
        assert_eq!((l.texts[0].text.as_str(), l.texts[0].at), ("?", [0.0, 1.0]));
    }

    #[test]
    fn annotations_survive_saving_and_opening() {
        let mut f = fixture();
        assert!(
            !Document::new(f.m.clone())
                .to_ron()
                .unwrap()
                .contains("annotations"),
            "a model without annotations is written as before"
        );
        let (plan, elev) = (ViewRef::Plan(f.l1), ViewRef::Elevation(f.ga));
        let dim = |view, a, b| {
            annotation(
                view,
                AnnotationKind::Dimension {
                    a: on(a, [0.1, 0.2]),
                    b: on(b, [0.3, 0.4]),
                    direction: DimensionDirection::Aligned,
                    offset: 0.7,
                },
            )
        };
        use AnchorTarget as T;
        let all = vec![
            dim(
                plan,
                T::MemberEnd {
                    element: f.beam,
                    end: End::Start,
                },
                T::Grid { grid: f.g2 },
            ),
            dim(
                plan,
                T::GridCrossing { a: f.g1, b: f.ga },
                T::Grid { grid: f.g1 },
            ),
            dim(
                elev,
                T::GridLevel {
                    grid: f.g1,
                    level: f.l0,
                },
                T::Level { level: f.l1 },
            ),
            annotation(
                plan,
                AnnotationKind::Text {
                    at: [1.0, 2.0],
                    text: "Viga de \"transição\"\nlinha 2".into(),
                    leader: Some(Anchor::free([0.0, 0.5])),
                },
            ),
            annotation(
                elev,
                AnnotationKind::Text {
                    at: [1.0, 2.0],
                    text: "x".into(),
                    leader: None,
                },
            ),
            tag(plan, f.column),
        ];
        let mut doc = Document::new(std::mem::replace(&mut f.m, Model::new("x", "en-US")));
        let mut ops: Vec<Op> = all
            .into_iter()
            .map(|a| Op::Insert {
                after: Entity::Annotation(a),
            })
            .collect();
        ops.push(Op::Insert {
            after: Entity::ViewSettings(ViewSettings {
                view: elev,
                scale: 75,
            }),
        });
        let meta = crate::TxMeta {
            id: Id::new(),
            author: crate::Author::Human { user: "t".into() },
            proposed_by: None,
            origin: crate::Origin::Cli,
            intent: "annotate".into(),
            timestamp_ms: 0,
            base_revision: doc.model.revision,
            kind: crate::TxKind::Normal,
            merged_by: None,
        };
        doc.commit(meta, ops).unwrap();
        let text = doc.to_ron().unwrap();
        // the model and the journal both
        let back = Document::from_ron(&text).unwrap();
        assert_eq!(back.model, doc.model);
        assert_eq!(back.journal, doc.journal);
        assert_eq!(back.to_ron().unwrap(), text);
        for tx in &doc.journal {
            let line = serde_json::to_string(tx).unwrap();
            assert_eq!(
                &serde_json::from_str::<crate::Transaction>(&line).unwrap(),
                tx
            );
        }
    }
}
