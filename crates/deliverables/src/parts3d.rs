//! The pieces of a steel connection in model coordinates: plates, angles, bolts with their
//! heads and nuts, anchor rods (straight, hooked, headed) with plate washers, stiffeners and
//! weld beads, each a hexahedron (eight corners, two quadrilateral faces joined edge to edge).
//! The desktop app draws them in the 3D view and in the thumbnails of the Applications and
//! Components panel; IFC export can map them to `IfcPlate` and `IfcMechanicalFastener` later.
//!
//! The geometry follows the connection's parameters exactly where they define it (plate
//! sizes, bolt positions, stiffener sizes), draws bolt heads and nuts as their standard
//! prescribes (hexagon, heavy hexagon or cylindrical socket head, with nominal sizes) and is
//! schematic elsewhere (a fillet weld is a small bar along its line).

use core_bim::{Element, ElementKind, Model};
use steel_domain::catalog::HeadShape;
use steel_domain::connection::{
    AnchorShape, BoltGroup, ConnectionSpec, ConnectionTemplate as T, MemberEnd, StiffenerLayout,
};
use steel_domain::fasteners::{self, BoltSide};
use steel_domain::holes::{self, HoleCode, HoleType, SlotDirection};
use steel_domain::welds::Weld;

use crate::component_parts::Sizes;

pub type P = [f64; 3];

/// What a piece is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    Plate,
    Bolt,
    Weld,
    /// A field weld, drawn darker than the shop welds.
    SiteWeld,
    Anchor,
}

/// The solid a piece's box stands for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    /// The box itself.
    Box,
    /// A cylinder between the centres of the end faces, as wide as the box's narrower side.
    Round,
    /// A hexagonal prism between the centres of the end faces, its width across flats the
    /// box's narrower side, two flats parallel to the first edge of the end face.
    Hex,
}

#[derive(Debug, Clone, Copy)]
pub struct Piece {
    pub kind: PieceKind,
    pub shape: Shape,
    /// Four corners of one face, then the four of the opposite face in the same order.
    pub corners: [P; 8],
}

impl Piece {
    fn with(mut self, shape: Shape) -> Piece {
        self.shape = shape;
        self
    }
}

/// Bolts and rods are round, the rest boxes.
fn default_shape(kind: PieceKind) -> Shape {
    match kind {
        PieceKind::Bolt | PieceKind::Anchor => Shape::Round,
        PieceKind::Plate | PieceKind::Weld | PieceKind::SiteWeld => Shape::Box,
    }
}

fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: P) -> P {
    let l = dot(a, a).sqrt();
    if l < 1e-12 { a } else { mul(a, 1.0 / l) }
}

/// A member's local frame at one end: the end point, `u` along the member away from that end,
/// `h` up the section's depth and `w` across it (the 3D view's convention).
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub o: P,
    pub u: P,
    pub h: P,
    pub w: P,
}

impl Frame {
    /// The point at (along u, across w, up h) from the origin.
    pub fn at(&self, u: f64, w: f64, h: f64) -> P {
        add(
            add(add(self.o, mul(self.u, u)), mul(self.w, w)),
            mul(self.h, h),
        )
    }

    /// A box with its centre at (u, w, h) and sizes along u, w and h.
    pub fn block(&self, kind: PieceKind, c: (f64, f64, f64), s: (f64, f64, f64)) -> Piece {
        let (cu, cw, ch) = c;
        let (su, sw, sh) = (s.0 / 2.0, s.1 / 2.0, s.2 / 2.0);
        let q = |du: f64| {
            [
                self.at(cu + du, cw - sw, ch - sh),
                self.at(cu + du, cw + sw, ch - sh),
                self.at(cu + du, cw + sw, ch + sh),
                self.at(cu + du, cw - sw, ch + sh),
            ]
        };
        let (a, b) = (q(-su), q(su));
        Piece {
            kind,
            shape: default_shape(kind),
            corners: [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]],
        }
    }

    /// A plate whose outline is a quadrilateral in the (u, h) plane, `t` thick along w,
    /// centred at `w`.
    pub fn plate_uh(&self, q: [(f64, f64); 4], w: f64, t: f64) -> Piece {
        let side = |dw: f64| q.map(|(u, h)| self.at(u, w + dw, h));
        let (a, b) = (side(-t / 2.0), side(t / 2.0));
        Piece {
            kind: PieceKind::Plate,
            shape: Shape::Box,
            corners: [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]],
        }
    }

    /// The same frame turned so that its `u` axis points along `dir` (for bolts and rods).
    fn along(&self, dir: P, at: P) -> Frame {
        let u = unit(dir);
        let mut h = if dot(u, self.h).abs() < 0.9 {
            self.h
        } else {
            self.w
        };
        h = unit(sub(h, mul(u, dot(h, u))));
        Frame {
            o: at,
            u,
            h,
            w: cross(u, h),
        }
    }
}

/// The local frame of a member at an end (the 3D view's section convention).
pub fn member_frame(e: &Element, end: MemberEnd) -> Option<Frame> {
    let a = e.axis()?;
    let (s, t) = (
        [a.start.x, a.start.y, a.start.z],
        [a.end.x, a.end.y, a.end.z],
    );
    let along = sub(t, s);
    if dot(along, along) < 1e-18 {
        return None;
    }
    let ax = unit(along);
    let z = [0.0, 0.0, 1.0];
    let mut h = sub(z, mul(ax, dot(z, ax)));
    if dot(h, h) < 1e-12 {
        h = [0.0, 1.0, 0.0];
    }
    let h = unit(h);
    let w = unit(cross(ax, h));
    let (sn, cs) = e.rotation().to_radians().sin_cos();
    let h = unit(add(mul(h, cs), mul(w, sn)));
    let w = unit(cross(ax, h));
    Some(match end {
        MemberEnd::Start => Frame { o: s, u: ax, h, w },
        // looking back along the member from its end
        MemberEnd::End => Frame {
            o: t,
            u: mul(ax, -1.0),
            h,
            w: mul(w, -1.0),
        },
    })
}

/// Section sizes of a member (its I shape when it has one).
pub fn sizes(e: &Element) -> Sizes {
    use analysis_engine::PropertyResolver;
    let Ok(p) = environment::resolver::DomainResolver.resolve(e) else {
        return Sizes::default();
    };
    match steel_domain::shape::IShape::from(&p.section) {
        Some(i) => Sizes {
            d: i.d,
            bf: i.bf,
            tw: i.tw,
            tf: i.tf,
        },
        None => Sizes {
            d: p.section.depth,
            bf: p.section.width,
            tw: p.section.web_thickness.unwrap_or(p.section.width),
            tf: p.section.flange_thickness.unwrap_or(p.section.depth / 2.0),
        },
    }
}

/// How far the support's face stands from the supported member's end point along `u`: half
/// the support's section measured along that direction (0 without a support).
pub(crate) fn face_offset(support: Option<&Element>, f: &Frame) -> f64 {
    let Some(s) = support else { return 0.0 };
    let Some(sf) = member_frame(s, MemberEnd::Start) else {
        return 0.0;
    };
    let z = sizes(s);
    let along = dot(f.u, sf.u).abs();
    if along > 0.9 {
        return 0.0; // in line (a splice): no face
    }
    dot(f.u, sf.h).abs() * z.d / 2.0 + dot(f.u, sf.w).abs() * z.bf / 2.0
}

/// A beam framing into the web of another horizontal I member: the supporting section seen
/// from the supported member's frame `f`, and the distance along `f.u` to its web face and to
/// its flange tips.
struct WebSupport {
    section: steel_domain::cuts::JointSection,
    web_face: f64,
    tip_face: f64,
}

fn root_radius(e: &Element, tf: f64) -> f64 {
    match e.section() {
        Some(core_bim::SectionRef::Catalog { designation }) => {
            steel_domain::catalog::root_radius(designation).unwrap_or(tf)
        }
        _ => 0.0,
    }
}

fn web_support(support: Option<&Element>, f: &Frame) -> Option<WebSupport> {
    let s = support?;
    let sf = member_frame(s, MemberEnd::Start)?;
    // a horizontal support, the member square to its web
    if sf.u[2].abs() > 0.5 || dot(f.u, sf.w).abs() < 0.9 {
        return None;
    }
    let z = sizes(s);
    if !(z.tf > 0.0 && z.tw > 0.0 && z.tw < z.bf) {
        return None;
    }
    let dz = dot(sub(sf.o, f.o), f.h);
    Some(WebSupport {
        section: steel_domain::cuts::JointSection {
            top: dz + z.d / 2.0,
            bottom: dz - z.d / 2.0,
            tf: z.tf,
            r: root_radius(s, z.tf),
            bf: z.bf,
            tw: z.tw,
        },
        web_face: z.tw / 2.0,
        tip_face: z.bf / 2.0,
    })
}

/// Where a connection's member stops and what it loses at that end: the face along `f.u`
/// (the support's web for a beam framing into a beam's web when its flanges clear the
/// supporting ones or are coped or cut back, else the flange tips), and the copes.
struct Joint {
    face: f64,
    copes: (
        Option<steel_domain::cuts::CopeSize>,
        Option<steel_domain::cuts::CopeSize>,
    ),
    flange_cut: bool,
    tip_face: f64,
}

fn joint(support: Option<&Element>, f: &Frame, spec: &ConnectionSpec, s: &Sizes) -> Joint {
    use steel_domain::cuts::{CopeKind, cope_sizes};
    let plain = Joint {
        face: face_offset(support, f),
        copes: (None, None),
        flange_cut: false,
        tip_face: face_offset(support, f),
    };
    if !matches!(
        spec.template,
        T::ShearTab { .. } | T::ClipAngle { .. } | T::EndPlate { .. }
    ) {
        return plain;
    }
    let Some(ws) = web_support(support, f) else {
        return plain;
    };
    let copes = spec.cope.unwrap_or_default();
    let rules = steel_domain::detailing::table(steel_domain::fasteners::BoltSystem::Metric)
        .map(|t| t.rules())
        .unwrap_or_default();
    let b = steel_domain::cuts::JointSection {
        top: s.d / 2.0,
        bottom: -s.d / 2.0,
        tf: s.tf,
        r: 0.0,
        bf: s.bf,
        tw: s.tw,
    };
    let need = cope_sizes(
        &b,
        &ws.section,
        &steel_domain::cuts::Copes::default(),
        &rules,
    );
    if copes.kind == CopeKind::FlangeCut {
        return Joint {
            face: ws.web_face,
            copes: (None, None),
            flange_cut: true,
            tip_face: ws.tip_face,
        };
    }
    let got = cope_sizes(&b, &ws.section, &copes, &rules);
    let covered = |need: Option<_>, got: Option<_>| need.is_none() || got.is_some();
    if covered(need.0, got.0) && covered(need.1, got.1) {
        Joint {
            face: ws.web_face,
            copes: got,
            flange_cut: false,
            tip_face: ws.tip_face,
        }
    } else {
        plain
    }
}

/// A hexahedron spanning `u0..u1`, `w0..w1`, `h0..h1` in frame `f`.
fn frame_box(
    f: &Frame,
    (u0, u1): (f64, f64),
    (w0, w1): (f64, f64),
    (h0, h1): (f64, f64),
) -> [P; 8] {
    let q = |u: f64| {
        [
            f.at(u, w0, h0),
            f.at(u, w1, h0),
            f.at(u, w1, h1),
            f.at(u, w0, h1),
        ]
    };
    let (a, b) = (q(u0), q(u1));
    [a[0], a[1], a[2], a[3], b[0], b[1], b[2], b[3]]
}

/// The cuts a connection makes in its members (RFC 0010 §6): copes or flange cuts of a beam
/// framing into a beam's web, weld access holes at welded splices, and a skewed end cut
/// where a member meets its support's face at an angle.
fn joint_cuts(
    spec: &ConnectionSpec,
    f: &Frame,
    s: &Sizes,
    j: &Joint,
    support: Option<&Element>,
) -> Vec<Cut> {
    let mut out = vec![];
    let past = 0.5; // how far a cutter reaches beyond the member's end
    let wide = (s.bf.max(s.d)).max(0.1);
    let (top, bottom) = (s.d / 2.0, -s.d / 2.0);
    if let Some(c) = j.copes.0 {
        out.push(Cut {
            kind: CutKind::Cope,
            corners: frame_box(
                f,
                (-past, j.face + c.length),
                (-wide, wide),
                (top - c.depth, top + 0.05),
            ),
            member: Some(0),
            size: (c.depth, c.length),
        });
    }
    if let Some(c) = j.copes.1 {
        out.push(Cut {
            kind: CutKind::Cope,
            corners: frame_box(
                f,
                (-past, j.face + c.length),
                (-wide, wide),
                (bottom - 0.05, bottom + c.depth),
            ),
            member: Some(0),
            size: (c.depth, c.length),
        });
    }
    if j.flange_cut {
        let reach = j.tip_face + END_CLEARANCE;
        for (h0, h1) in [
            (top - s.tf - 1e-4, top + 0.05),
            (bottom - 0.05, bottom + s.tf + 1e-4),
        ] {
            out.push(Cut {
                kind: CutKind::FlangeCut,
                corners: frame_box(f, (-past, reach), (-wide, wide), (h0, h1)),
                member: Some(0),
                size: (s.tf, reach - j.face),
            });
        }
    }
    if let T::WeldedSplice { .. } = spec.template {
        let rules = steel_domain::detailing::table(steel_domain::fasteners::BoltSystem::Metric)
            .map(|t| t.rules())
            .unwrap_or_default();
        let (len, height, _) = steel_domain::cuts::access_hole(s.tw, &rules);
        for sg in [-1.0, 1.0] {
            let inner = sg * (s.d / 2.0 - s.tf);
            let (h0, h1) = if sg > 0.0 {
                (inner - height, inner + 1e-4)
            } else {
                (inner - 1e-4, inner + height)
            };
            out.push(Cut {
                kind: CutKind::AccessHole,
                corners: frame_box(f, (-len, len), (-s.tw, s.tw), (h0, h1)),
                member: None,
                size: (height, len),
            });
        }
    }
    if let Some(c) = skew_cut(spec, f, s, support) {
        out.push(c);
    }
    out
}

/// The support face a member meets at an angle, when it does (more than about 10°): the
/// unit normal of the face pointing into the member, the cosine of the angle and the face's
/// distance from the member's end point along that normal.
fn skew(f: &Frame, support: Option<&Element>) -> Option<(P, f64, f64)> {
    let s = support?;
    let sf = member_frame(s, MemberEnd::Start)?;
    let z = sizes(s);
    let (ch, cw) = (dot(f.u, sf.h), dot(f.u, sf.w));
    let (axis, half, c) = if ch.abs() >= cw.abs() {
        (sf.h, z.d / 2.0, ch)
    } else {
        (sf.w, z.bf / 2.0, cw)
    };
    let n = if c >= 0.0 { axis } else { mul(axis, -1.0) };
    let cos = c.abs();
    (cos > 0.2 && cos < 0.985).then_some((n, cos, half))
}

fn skew_cut(spec: &ConnectionSpec, f: &Frame, s: &Sizes, support: Option<&Element>) -> Option<Cut> {
    if !matches!(
        spec.template,
        T::ShearTab { .. } | T::ClipAngle { .. } | T::SeatAngle { .. }
    ) {
        return None;
    }
    let (n, _, half) = skew(f, support)?;
    // everything on the support's side of the plane at the face plus the clearance
    let p = half + END_CLEARANCE;
    let t1 = unit(if dot(n, [0.0, 0.0, 1.0]).abs() < 0.9 {
        cross(n, [0.0, 0.0, 1.0])
    } else {
        cross(n, [1.0, 0.0, 0.0])
    });
    let t2 = cross(n, t1);
    let big = 2.0 * (s.d.max(s.bf) + 1.0);
    let g = Frame {
        o: add(f.o, mul(n, p - big / 2.0)),
        u: n,
        h: t2,
        w: t1,
    };
    Some(Cut {
        kind: CutKind::EndCut,
        corners: frame_box(
            &g,
            (-big / 2.0, big / 2.0),
            (-big / 2.0, big / 2.0),
            (-big / 2.0, big / 2.0),
        ),
        member: Some(0),
        size: (0.0, 0.0),
    })
}

/// The thickness of the support's ply a bolt crosses at its face: its flange when the face is
/// a flange, its web otherwise (m); a nominal 12 mm without a support.
pub(crate) fn support_ply(support: Option<&Element>, f: &Frame) -> f64 {
    let Some(s) = support else { return DEFAULT_PLY };
    let Some(sf) = member_frame(s, MemberEnd::Start) else {
        return DEFAULT_PLY;
    };
    let z = sizes(s);
    if dot(f.u, sf.h).abs() >= dot(f.u, sf.w).abs() {
        z.tf
    } else {
        z.tw
    }
}

/// The ply assumed behind a connection whose support is not known (m).
const DEFAULT_PLY: f64 = 0.012;

/// A bolt hole (RFC 0010): its axis from `from` to `to` through every ply the bolt crosses, its
/// size, and the direction its length runs in when it is a slot.
#[derive(Debug, Clone, Copy)]
pub struct Hole {
    pub from: P,
    pub to: P,
    pub width: f64,
    pub length: f64,
    pub slot: P,
    /// Whether it goes through the members the connection joins (bolts) or only through its
    /// own plates (anchor rods, which stand beside the column).
    pub in_members: bool,
}

/// A bolt as placed: its spec and the assembly its grip calls for.
#[derive(Debug, Clone)]
pub struct PlacedBolt {
    pub spec: steel_domain::connection::BoltSpec,
    pub assembly: fasteners::Assembly,
    /// The outer face of the plies on the head's side, and the unit axis from the head
    /// towards the nut.
    pub at: P,
    pub axis: P,
}

/// A weld line as drawn: what the bill of materials counts (RFC 0010 §9).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlacedWeld {
    /// A groove (complete or partial penetration) weld rather than a fillet.
    pub groove: bool,
    /// The fillet's leg, or the depth of the groove (m).
    pub size: f64,
    /// Welded length (m).
    pub length: f64,
    /// Cross-section of the weld metal (m²): leg²/2 for a fillet, the groove plus its cap.
    pub area: f64,
    pub site: bool,
    /// The pieces that draw it (`Parts::pieces[from..to]`).
    pub pieces: (usize, usize),
}

/// What a cut out of a member end is (RFC 0010 §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CutKind {
    /// A top or bottom cope of a beam framing into a beam's web.
    Cope,
    /// A flange cut back flush with the supporting flanges' tips.
    FlangeCut,
    /// A weld access hole in a web next to a flange welded through.
    AccessHole,
    /// A skewed end cut parallel to the support's face.
    EndCut,
}

/// A prism cut out of a member at a connection, as a hexahedron (corners as in [`Piece`]).
#[derive(Debug, Clone, Copy)]
pub struct Cut {
    pub kind: CutKind,
    pub corners: [P; 8],
    /// The member it cuts, by its index in the connection's members; every member when none.
    pub member: Option<usize>,
    /// Its size for drawings: depth (or height) and length (m).
    pub size: (f64, f64),
}

/// The pieces of a connection, the holes through them, the bolts and welds in them and the
/// cuts it makes in the members.
#[derive(Debug, Clone)]
pub struct Parts {
    pub pieces: Vec<Piece>,
    pub holes: Vec<Hole>,
    pub bolts: Vec<PlacedBolt>,
    pub welds: Vec<PlacedWeld>,
    pub cuts: Vec<Cut>,
    code: HoleCode,
}

impl Parts {
    pub fn new(code: HoleCode) -> Parts {
        Parts {
            pieces: vec![],
            holes: vec![],
            bolts: vec![],
            welds: vec![],
            cuts: vec![],
            code,
        }
    }

    fn push(&mut self, p: Piece) {
        self.pieces.push(p);
    }

    /// A hole for a bolt of diameter `d` from `from` to `to`, sized by the code's table; a slot
    /// runs along the member (`f.u`), or across it.
    fn hole(&mut self, f: &Frame, from: P, to: P, d: f64, hole: HoleType, in_members: bool) {
        let axis = unit(sub(to, from));
        let size = holes::size(self.code, d, &hole);
        let square = |v: P| sub(v, mul(axis, dot(v, axis)));
        let mut along = square(f.u);
        if dot(along, along) < 1e-6 {
            // the bolt runs along the member: "along" is up the section
            along = square(f.h);
        }
        let along = unit(along);
        let slot = match hole.slot() {
            Some(SlotDirection::Across) => unit(cross(axis, along)),
            _ => along,
        };
        self.holes.push(Hole {
            from,
            to,
            width: size.width,
            length: size.length,
            slot,
            in_members,
        });
    }
}

/// The holes of a base plate's anchor rods: oversized unless the group says otherwise, as rods
/// cast in the concrete need the tolerance.
pub fn anchor_hole(anchors: &BoltGroup) -> HoleType {
    anchors.hole.unwrap_or(HoleType::Oversized)
}

/// A bolt of group `g` clamping the plies from `from` to `to` (their outer faces), and its
/// hole: the assembly of RFC 0010 §3, its head on the `from` side (or the other one when the
/// group says so), washers as its standard and the group ask, one nut or two, and the shank
/// as long as the commercial length the grip calls for.
fn bolt(out: &mut Parts, f: &Frame, from: P, to: P, g: &BoltGroup) {
    let (from, to) = match g.head {
        Some(BoltSide::Second) => (to, from),
        _ => (from, to),
    };
    let dir = sub(to, from);
    let grip = dot(dir, dir).sqrt();
    if grip < 1e-9 {
        return;
    }
    let spec = &g.bolt;
    out.hole(f, from, to, spec.diameter, g.hole_type(), true);
    let a = fasteners::assembly(spec, grip);
    out.bolts.push(PlacedBolt {
        spec: spec.clone(),
        assembly: a,
        at: from,
        axis: mul(dir, 1.0 / grip),
    });
    let z = a.size;
    let d = spec.diameter;
    let g = f.along(dir, from);
    let washer = |out: &mut Parts, u: f64| {
        out.push(
            g.block(
                PieceKind::Bolt,
                (u + z.washer_t / 2.0, 0.0, 0.0),
                (z.washer_t, z.washer_od, z.washer_od),
            )
            .with(Shape::Round),
        );
    };
    // under the head
    let wh = if a.washers.head() { z.washer_t } else { 0.0 };
    if a.washers.head() {
        washer(out, -wh);
    }
    let shank0 = -wh;
    out.push(
        g.block(
            PieceKind::Bolt,
            (shank0 + a.length / 2.0, 0.0, 0.0),
            (a.length, d, d),
        )
        .with(Shape::Round),
    );
    let head_shape = match a.head {
        HeadShape::Socket => Shape::Round,
        HeadShape::Hex | HeadShape::HeavyHex => Shape::Hex,
    };
    out.push(
        g.block(
            PieceKind::Bolt,
            (shank0 - z.head_height / 2.0, 0.0, 0.0),
            (z.head_height, z.head_width, z.head_width),
        )
        .with(head_shape),
    );
    // under the nut, then the nuts
    let mut u = grip;
    if a.washers.nut() {
        washer(out, u);
        u += z.washer_t;
    }
    for _ in 0..a.nuts {
        out.push(
            g.block(
                PieceKind::Bolt,
                (u + z.nut_height / 2.0, 0.0, 0.0),
                (z.nut_height, z.nut_width, z.nut_width),
            )
            .with(Shape::Hex),
        );
        u += z.nut_height;
    }
}

/// A fillet weld in the corner along a→b whose two faces run from that line along `l1` and
/// `l2` (unit vectors): a triangular prism of leg `leg` (RFC 0010 §4.2).
fn fillet(out: &mut Parts, a: P, b: P, leg: f64, l1: P, l2: P, site: bool) {
    let dir = sub(b, a);
    let l = dot(dir, dir).sqrt();
    if l < 1e-9 || leg <= 0.0 {
        return;
    }
    let end = |p: P| [p, add(p, mul(l1, leg)), add(p, mul(l2, leg)), p];
    let (ea, eb) = (end(a), end(b));
    let first = out.pieces.len();
    out.push(Piece {
        kind: if site {
            PieceKind::SiteWeld
        } else {
            PieceKind::Weld
        },
        shape: Shape::Box,
        corners: [ea[0], ea[1], ea[2], ea[3], eb[0], eb[1], eb[2], eb[3]],
    });
    out.welds.push(PlacedWeld {
        groove: false,
        size: leg,
        length: l,
        area: leg * leg / 2.0,
        site,
        pieces: (first, out.pieces.len()),
    });
}

/// The fillets of weld `w` along a joint line: `line(side)` gives the corner line on each side
/// of the welded part (side ±1), `up` the direction along the welded part away from the joint
/// and `across` the one along the other part's face, away from the welded part on side +1.
/// Both sides unless the weld says one; intermittent welds in segments (staggered between
/// the sides when asked); all-round welds close the ends too.
fn fillets(out: &mut Parts, w: &Weld, line: impl Fn(f64) -> (P, P), up: P, across: P) {
    let leg = w.leg().unwrap_or(0.006);
    let site = w.site();
    let sides: &[f64] = match w.sides() {
        steel_domain::welds::WeldSides::One => &[1.0],
        steel_domain::welds::WeldSides::Both => &[1.0, -1.0],
    };
    let (intermittent, around) = match w {
        Weld::Fillet {
            intermittent,
            around,
            ..
        } => (*intermittent, *around),
        _ => (None, false),
    };
    for (k, &sg) in sides.iter().enumerate() {
        let (a, b) = line(sg);
        let l1 = up;
        let l2 = mul(across, sg);
        match intermittent {
            Some(i) => {
                let d = sub(b, a);
                let len = dot(d, d).sqrt();
                let dir = mul(d, 1.0 / len.max(1e-12));
                let shift = if i.staggered && k == 1 {
                    i.pitch / 2.0
                } else {
                    0.0
                };
                for (s0, s1) in i.segments(len) {
                    let (s0, s1) = ((s0 + shift).min(len), (s1 + shift).min(len));
                    fillet(
                        out,
                        add(a, mul(dir, s0)),
                        add(a, mul(dir, s1)),
                        leg,
                        l1,
                        l2,
                        site,
                    );
                }
            }
            None => fillet(out, a, b, leg, l1, l2, site),
        }
    }
    if around && sides.len() == 2 {
        // across the welded part's two ends
        let ((a1, b1), (a2, b2)) = (line(1.0), line(-1.0));
        let d = unit(sub(b1, a1));
        fillet(out, a1, a2, leg, up, mul(d, -1.0), site);
        fillet(out, b1, b2, leg, up, d, site);
    }
}

/// A column (or a member end) welded to a plate square to it all round its I profile: each
/// flange outside and inside, the web on both faces.
fn column_to_plate(out: &mut Parts, f: &Frame, s: &Sizes, w: &Weld) {
    for fl in [-1.0, 1.0] {
        fillets(
            out,
            w,
            |sg| {
                let h = fl * (s.d / 2.0 - if sg > 0.0 { 0.0 } else { s.tf });
                (f.at(0.0, -s.bf / 2.0, h), f.at(0.0, s.bf / 2.0, h))
            },
            f.u,
            mul(f.h, fl),
        );
    }
    let hw = s.d / 2.0 - s.tf;
    fillets(
        out,
        w,
        |sg| {
            (
                f.at(0.0, sg * s.tw / 2.0, -hw),
                f.at(0.0, sg * s.tw / 2.0, hw),
            )
        },
        f.u,
        f.w,
    );
}

/// A groove weld filling the joint of two parts butted along a→b, `depth` through the part
/// along `into` (from the prepared face), the groove opening along `gap` (unit vectors): the
/// filled groove and its cap, by the preparation `prep` (RFC 0010 §4.2).
#[allow(clippy::too_many_arguments)]
fn groove(
    out: &mut Parts,
    a: P,
    b: P,
    depth: f64,
    into: P,
    gap: P,
    prep: &steel_domain::welds::GroovePrep,
    site: bool,
) {
    use steel_domain::welds::{GROOVE_CAP, GrooveShape};
    let dir = sub(b, a);
    let l = dot(dir, dir).sqrt();
    if l < 1e-9 || depth <= 0.0 {
        return;
    }
    let kind = if site {
        PieceKind::SiteWeld
    } else {
        PieceKind::Weld
    };
    let first = out.pieces.len();
    // a quadrilateral section (offset across the gap, depth into the part) swept along a→b;
    // `at(x, z)` is the point x across the joint and z into the part from the face
    let at = |p: P, x: f64, z: f64| add(add(p, mul(gap, x)), mul(into, z));
    let mut quad = |sec: [(f64, f64); 4]| {
        let (ea, eb) = (sec.map(|(x, z)| at(a, x, z)), sec.map(|(x, z)| at(b, x, z)));
        out.push(Piece {
            kind,
            shape: Shape::Box,
            corners: [ea[0], ea[1], ea[2], ea[3], eb[0], eb[1], eb[2], eb[3]],
        });
    };
    let g = prep.root_gap / 2.0;
    let half = |d: f64| prep.opening(d) - prep.root_gap;
    match prep.shape {
        // one or both faces opened: the bevel on the + side of the gap, a V on both
        GrooveShape::SingleBevel | GrooveShape::SingleV | GrooveShape::Square => {
            let open = half(depth);
            let (lo, hi) = match prep.shape {
                GrooveShape::SingleV => (open / 2.0, open / 2.0),
                GrooveShape::Square => (0.0, 0.0),
                _ => (0.0, open),
            };
            quad([
                (-g - lo, -GROOVE_CAP),
                (g + hi, -GROOVE_CAP),
                (g, depth),
                (-g, depth),
            ]);
        }
        // opened from both faces: two halves meeting at mid-depth
        GrooveShape::DoubleBevel | GrooveShape::DoubleV => {
            let open = half(depth / 2.0);
            let (lo, hi) = match prep.shape {
                GrooveShape::DoubleV => (open / 2.0, open / 2.0),
                _ => (0.0, open),
            };
            quad([
                (-g - lo, -GROOVE_CAP),
                (g + hi, -GROOVE_CAP),
                (g, depth / 2.0),
                (-g, depth / 2.0),
            ]);
            quad([
                (-g, depth / 2.0),
                (g, depth / 2.0),
                (g + hi, depth + GROOVE_CAP),
                (-g - lo, depth + GROOVE_CAP),
            ]);
        }
    }
    if prep.backing {
        let wb = prep.opening(depth) + 0.02;
        quad([
            (-wb / 2.0, depth),
            (wb / 2.0, depth),
            (wb / 2.0, depth + 0.006),
            (-wb / 2.0, depth + 0.006),
        ]);
    }
    out.welds.push(PlacedWeld {
        groove: true,
        size: depth,
        length: l,
        area: prep.area(depth),
        site,
        pieces: (first, out.pieces.len()),
    });
}

/// Clearance between a beam end and the face it frames into (m).
const END_CLEARANCE: f64 = 0.012;

/// How much of a member to leave out of its drawing at its start and end (m): a member with a
/// connection stops at the face of its support (plus the clearance, or behind its end plate),
/// at half the gap of a splice, as the steel is cut, while its analytical axis runs on to the
/// support's axis. Members without connections are drawn whole.
pub fn trims(model: &Model, e: &Element) -> (f64, f64) {
    let Some(axis) = e.axis() else {
        return (0.0, 0.0);
    };
    let mut out = (0.0f64, 0.0f64);
    for c in model.elements.values() {
        let ElementKind::Connection {
            members, params, ..
        } = &c.kind
        else {
            continue;
        };
        if members.first() != Some(&e.id) {
            continue;
        }
        let Ok(spec) = ConnectionSpec::from_params(params) else {
            continue;
        };
        let end = spec.end(axis.start.z, axis.end.z);
        let Some(f) = member_frame(e, end) else {
            continue;
        };
        let support = members.get(1).and_then(|id| model.elements.get(id));
        let z = sizes(e);
        let s0 = joint(support, &f, &spec, &z).face;
        // a member meeting its support's face at an angle starts where the face (plus the
        // clearance) first reaches its section; the skewed end cut does the rest
        let skewed = match &spec.template {
            T::ShearTab { .. } | T::ClipAngle { .. } | T::SeatAngle { .. } => skew(&f, support)
                .map(|(n, cos, half)| {
                    let across = dot(f.w, n).abs() * z.bf / 2.0 + dot(f.h, n).abs() * z.d / 2.0;
                    ((half + END_CLEARANCE - across) / cos).max(0.0)
                }),
            _ => None,
        };
        let cut = match &spec.template {
            T::BasePlate { .. } | T::AnchorPlate { .. } => 0.0,
            T::EndPlate {
                plate_thickness, ..
            } => s0 + plate_thickness,
            T::BoltedSplice {
                gap, flange_bolts, ..
            } => {
                gap.unwrap_or_else(|| {
                    steel_domain::connection::splice_gap(flange_bolts.bolt.diameter)
                }) / 2.0
            }
            T::WeldedSplice { .. } => 0.0,
            // a brace stops short of the support, lapping its gusset or lug
            T::GussetPlate { .. } | T::RodEnd { .. } => s0 + 0.03,
            T::ShearTab { .. } | T::ClipAngle { .. } | T::SeatAngle { .. } => {
                skewed.unwrap_or(s0 + END_CLEARANCE)
            }
        };
        let slot = match end {
            MemberEnd::Start => &mut out.0,
            MemberEnd::End => &mut out.1,
        };
        *slot = slot.max(cut);
    }
    // never more than the member is long
    let l = axis.length();
    if out.0 + out.1 > 0.9 * l {
        return (0.0, 0.0);
    }
    out
}

/// The pieces of one connection element.
pub fn connection_pieces(model: &Model, conn: &Element) -> Vec<Piece> {
    connection_parts(model, conn).pieces
}

/// Whose table gives the holes of the model's bolts: its workspace's.
pub fn hole_code(model: &Model) -> HoleCode {
    environment::workspace::workspace(&model.info.workspace).holes
}

/// The pieces of one connection element and the holes through them.
/// The top and bottom copes connection `conn` makes in its member's end (RFC 0010 §6), for
/// the coped beam checks.
pub fn copes(
    model: &Model,
    conn: &Element,
) -> (
    Option<steel_domain::cuts::CopeSize>,
    Option<steel_domain::cuts::CopeSize>,
) {
    let ElementKind::Connection {
        members, params, ..
    } = &conn.kind
    else {
        return (None, None);
    };
    let Ok(spec) = ConnectionSpec::from_params(params) else {
        return (None, None);
    };
    let Some(m) = members.first().and_then(|id| model.elements.get(id)) else {
        return (None, None);
    };
    let Some(axis) = m.axis() else {
        return (None, None);
    };
    let Some(f) = member_frame(m, spec.end(axis.start.z, axis.end.z)) else {
        return (None, None);
    };
    let support = members.get(1).and_then(|id| model.elements.get(id));
    joint(support, &f, &spec, &sizes(m)).copes
}

pub fn connection_parts(model: &Model, conn: &Element) -> Parts {
    let code = hole_code(model);
    let ElementKind::Connection {
        members, params, ..
    } = &conn.kind
    else {
        return Parts::new(code);
    };
    let Ok(spec) = ConnectionSpec::from_params(params) else {
        return Parts::new(code);
    };
    let Some(m) = members.first().and_then(|id| model.elements.get(id)) else {
        return Parts::new(code);
    };
    let Some(axis) = m.axis() else {
        return Parts::new(code);
    };
    let end = spec.end(axis.start.z, axis.end.z);
    let Some(f) = member_frame(m, end) else {
        return Parts::new(code);
    };
    let support = members.get(1).and_then(|id| model.elements.get(id));
    let s = sizes(m);
    let j = joint(support, &f, &spec, &s);
    let mut out = parts(
        &spec.template,
        &f,
        s,
        j.face,
        support_ply(support, &f),
        code,
    );
    out.cuts = joint_cuts(&spec, &f, &s, &j, support);
    out
}

/// The pieces of a template at a member end with frame `f`, section `s` and the support's
/// face `s0` along `u`.
pub fn pieces(template: &T, f: &Frame, s: Sizes, s0: f64) -> Vec<Piece> {
    parts(template, f, s, s0, DEFAULT_PLY, HoleCode::named("nbr8800")).pieces
}

/// The gauge of an angle's leg `a` (m) from its heel, for bolts of diameter `d` (RFC 0010
/// §5.3): the detailing table's for the bolts' system, or 55 % of the leg without a table.
fn angle_gauge(a: f64, d: f64) -> f64 {
    steel_domain::detailing::table(steel_domain::fasteners::BoltSystem::of(d))
        .and_then(|t| t.angle(a))
        .map_or(0.55 * a, |(g, _)| g)
}

/// The pieces of a template and the holes through them, sized by `code`'s table; `ply` is the
/// thickness of the support's flange or web the bolts at its face go through.
pub fn parts(template: &T, f: &Frame, s: Sizes, s0: f64, ply: f64, code: HoleCode) -> Parts {
    use PieceKind::*;
    let mut out = Parts::new(code);
    let grid = |rows: u32, cols: u32, pitch: f64, gauge: f64| {
        let mut v = vec![];
        for i in 0..rows {
            for j in 0..cols {
                v.push((
                    (i as f64 - (rows - 1) as f64 / 2.0) * pitch,
                    (j as f64 - (cols - 1) as f64 / 2.0) * gauge,
                ));
            }
        }
        v
    };
    match template {
        T::ShearTab {
            plate_thickness: t,
            plate_height: hp,
            bolts,
            lever,
            weld: w,
            ..
        } => {
            let [_, wp, _] = template.plate_size();
            let wc = s.tw / 2.0 + t / 2.0;
            out.push(f.block(Plate, (s0 + wp / 2.0, wc, 0.0), (wp, *t, *hp)));
            let x0 = s0 + lever.unwrap_or(0.05);
            for (y, x) in grid(bolts.rows, bolts.cols, bolts.pitch, bolts.gauge) {
                let u = x0 + x + (bolts.cols - 1) as f64 * bolts.gauge / 2.0;
                bolt(
                    &mut out,
                    f,
                    f.at(u, wc + t / 2.0, y),
                    f.at(u, -s.tw / 2.0, y),
                    bolts,
                );
            }
            // the plate to the support face, both faces of the plate
            let lw = w.length().min(*hp) / 2.0;
            fillets(
                &mut out,
                w,
                |sg| {
                    let y = wc + sg * t / 2.0;
                    (f.at(s0, y, -lw), f.at(s0, y, lw))
                },
                f.u,
                f.w,
            );
        }
        T::EndPlate {
            plate_thickness: t,
            bolts,
            weld: w,
            ..
        } => {
            let [_, wp, hp] = template.plate_size();
            out.push(f.block(Plate, (s0 + t / 2.0, 0.0, 0.0), (*t, wp, hp)));
            for (y, x) in grid(bolts.rows, bolts.cols, bolts.pitch, bolts.gauge) {
                bolt(&mut out, f, f.at(s0 + t, x, y), f.at(s0 - ply, x, y), bolts);
            }
            // the beam to the plate: each flange outside and inside, the web on its faces
            let u = s0 + t;
            for fl in [-1.0, 1.0] {
                fillets(
                    &mut out,
                    w,
                    |sg| {
                        // side +1 outside the flange, −1 under it
                        let h = fl * (s.d / 2.0 - if sg > 0.0 { 0.0 } else { s.tf });
                        (f.at(u, -s.bf / 2.0, h), f.at(u, s.bf / 2.0, h))
                    },
                    f.u,
                    mul(f.h, fl),
                );
            }
            let hw = s.d / 2.0 - s.tf;
            fillets(
                &mut out,
                w,
                |sg| (f.at(u, sg * s.tw / 2.0, -hw), f.at(u, sg * s.tw / 2.0, hw)),
                f.u,
                f.w,
            );
        }
        T::ClipAngle {
            angle_leg: a,
            angle_thickness: t,
            angle_length: la,
            bolts,
            lever,
        } => {
            for sg in [-1.0, 1.0] {
                let wc = sg * (s.tw / 2.0 + t / 2.0);
                // the leg on the web and the leg on the support
                out.push(f.block(Plate, (s0 + a / 2.0, wc, 0.0), (*a, *t, *la)));
                out.push(f.block(
                    Plate,
                    (s0 + t / 2.0, sg * (s.tw / 2.0 + a / 2.0), 0.0),
                    (*t, *a, *la),
                ));
                for (y, _) in grid(bolts.rows, 1, bolts.pitch, 0.0) {
                    let ws = sg * (s.tw / 2.0 + angle_gauge(*a, bolts.bolt.diameter));
                    bolt(
                        &mut out,
                        f,
                        f.at(s0 + t, ws, y),
                        f.at(s0 - ply, ws, y),
                        bolts,
                    );
                }
            }
            let x0 = s0 + lever.unwrap_or_else(|| angle_gauge(*a, bolts.bolt.diameter));
            for (y, _) in grid(bolts.rows, 1, bolts.pitch, 0.0) {
                bolt(
                    &mut out,
                    f,
                    f.at(x0, -(s.tw / 2.0 + t), y),
                    f.at(x0, s.tw / 2.0 + t, y),
                    bolts,
                );
            }
        }
        T::SeatAngle {
            angle_leg: a,
            angle_thickness: t,
            angle_length: la,
            bolts,
            ..
        } => {
            let hb = -s.d / 2.0;
            out.push(f.block(Plate, (s0 + a / 2.0, 0.0, hb - t / 2.0), (*a, *la, *t)));
            out.push(f.block(Plate, (s0 + t / 2.0, 0.0, hb - a / 2.0), (*t, *la, *a)));
            for (i, x) in grid(bolts.rows, bolts.cols, bolts.pitch, bolts.gauge) {
                let y = hb - angle_gauge(*a, bolts.bolt.diameter) - i;
                bolt(&mut out, f, f.at(s0 + t, x, y), f.at(s0 - ply, x, y), bolts);
            }
        }
        T::GussetPlate {
            plate_thickness: t,
            b,
            l,
            bolts,
            weld: w,
            ..
        } => {
            // the gusset runs from the joint into the brace, bolted through the brace's slot
            let start = s0.max(0.0);
            out.push(f.plate_uh(
                [
                    (start, -b / 2.0),
                    (start + l, -b / 4.0),
                    (start + l, b / 4.0),
                    (start, b / 2.0),
                ],
                0.0,
                *t,
            ));
            let d0 = bolts.bolt.diameter + 0.002;
            for (i, x) in grid(bolts.rows, bolts.cols, bolts.pitch, bolts.gauge) {
                let u = start + l - 1.5 * d0 - (i + (bolts.rows - 1) as f64 * bolts.pitch / 2.0);
                bolt(
                    &mut out,
                    f,
                    f.at(u, -(t / 2.0 + 0.012), x),
                    f.at(u, t / 2.0 + 0.012, x),
                    bolts,
                );
            }
            fillets(
                &mut out,
                w,
                |sg| {
                    (
                        f.at(start, sg * t / 2.0, -b / 2.0),
                        f.at(start, sg * t / 2.0, b / 2.0),
                    )
                },
                f.u,
                f.w,
            );
        }
        T::RodEnd {
            plate_thickness: t,
            b,
            l,
            bolts,
            turnbuckle,
            weld: w,
            ..
        } => {
            let start = s0.max(0.0);
            out.push(f.block(Plate, (start + l / 2.0, 0.0, 0.0), (*l, *t, *b)));
            let d = bolts.bolt.diameter;
            let pin = start + l * 0.6;
            // the clevis: two cheeks either side of the lug
            for sg in [-1.0, 1.0] {
                out.push(f.block(
                    Anchor,
                    (pin + 0.02, sg * (t / 2.0 + 0.005), 0.0),
                    (0.07, 0.008, 2.2 * d),
                ));
            }
            bolt(
                &mut out,
                f,
                f.at(pin, -(t / 2.0 + 0.012), 0.0),
                f.at(pin, t / 2.0 + 0.012, 0.0),
                bolts,
            );
            if *turnbuckle {
                out.push(f.block(
                    Anchor,
                    (start + l + 0.35, 0.0, 0.0),
                    (0.2, 2.4 * d, 2.4 * d),
                ));
            }
            fillets(
                &mut out,
                w,
                |sg| {
                    (
                        f.at(start, sg * t / 2.0, -b / 2.0),
                        f.at(start, sg * t / 2.0, b / 2.0),
                    )
                },
                f.u,
                f.w,
            );
        }
        T::BasePlate {
            plate_thickness: t,
            b,
            l,
            anchors,
            anchor_shape,
            embedment,
            stiffeners,
            ..
        } => {
            // u is up the column; the plate's l runs along h (the depth), b along w
            out.push(f.block(Plate, (-t / 2.0, 0.0, 0.0), (*t, *b, *l)));
            let d = anchors.bolt.diameter;
            let z = HeadShape::of(&anchors.bolt.standard).sizes(d);
            let emb = embedment.unwrap_or_else(|| steel_domain::connection::embedment(d));
            for (y, x) in grid(anchors.rows, anchors.cols, anchors.pitch, anchors.gauge) {
                // the rod from a few threads above the nut down into the concrete
                let nuts = 1.0 + anchors.bolt.lock_nut as u8 as f64;
                let top = 0.012 + nuts * z.nut_height + 0.3 * d + t / 2.0;
                out.push(f.block(
                    Anchor,
                    ((top - emb) / 2.0 - t / 2.0, x, y),
                    (emb + top, d, d),
                ));
                // its hole through the base plate and the plate washer
                out.hole(
                    f,
                    f.at(0.012, x, y),
                    f.at(-t, x, y),
                    d,
                    anchor_hole(anchors),
                    false,
                );
                // plate washer and nut, and a lock nut when the rods have one
                out.push(f.block(Plate, (0.006, x, y), (0.012, 3.5 * d, 3.5 * d)));
                for k in 0..1 + anchors.bolt.lock_nut as usize {
                    out.push(
                        f.block(
                            Bolt,
                            (0.012 + (k as f64 + 0.5) * z.nut_height, x, y),
                            (z.nut_height, z.nut_width, z.nut_width),
                        )
                        .with(Shape::Hex),
                    );
                }
                let foot = -t - emb;
                // hooks turn away from the column's centre, along h
                let out_dir = if y >= 0.0 { 1.0 } else { -1.0 };
                match anchor_shape {
                    AnchorShape::JHook => {
                        let r = 2.5 * d;
                        out.push(f.block(Anchor, (foot, x, y + out_dir * r / 2.0), (d, d, r + d)));
                        out.push(f.block(
                            Anchor,
                            (foot + 1.5 * d, x, y + out_dir * r),
                            (3.0 * d, d, d),
                        ));
                    }
                    AnchorShape::LHook => {
                        out.push(f.block(
                            Anchor,
                            (foot, x, y + out_dir * 2.0 * d),
                            (d, d, 4.0 * d + d),
                        ));
                    }
                    AnchorShape::Headed => {
                        // a heavy hex head (or a nut) on the rod's end
                        out.push(
                            f.block(
                                Bolt,
                                (foot, x, y),
                                (z.head_height, z.head_width, z.head_width),
                            )
                            .with(Shape::Hex),
                        );
                    }
                    AnchorShape::Straight => {}
                }
            }
            // the column to the plate all round its profile (5 mm throat)
            column_to_plate(
                &mut out,
                f,
                &s,
                &steel_domain::welds::Weld::fillet(0.005, s.bf),
            );
            if let Some(st) = stiffeners {
                // chamfered stiffeners outside the flanges: full height at the column, a short
                // vertical edge at the plate's edge
                let places: Vec<f64> = match st.layout {
                    StiffenerLayout::Web => vec![0.0],
                    StiffenerLayout::Flanges => {
                        vec![-(s.bf / 2.0 - st.thickness), s.bf / 2.0 - st.thickness]
                    }
                    StiffenerLayout::Both => {
                        vec![0.0, -(s.bf / 2.0 - st.thickness), s.bf / 2.0 - st.thickness]
                    }
                };
                for wpos in places {
                    for sg in [-1.0, 1.0] {
                        let h0 = sg * s.d / 2.0;
                        let h1 = sg * (s.d / 2.0 + st.width);
                        let edge = (st.height * 0.25).min(0.05);
                        out.push(f.plate_uh(
                            [(0.0, h0), (0.0, h1), (edge, h1), (st.height, h0)],
                            wpos,
                            st.thickness,
                        ));
                        // up the column flange and along the base plate, both faces
                        let tt = st.thickness;
                        fillets(
                            &mut out,
                            &st.weld,
                            |k| {
                                let y = wpos + k * tt / 2.0;
                                (f.at(0.0, y, h0), f.at(st.height, y, h0))
                            },
                            mul(f.h, sg),
                            f.w,
                        );
                        fillets(
                            &mut out,
                            &st.weld,
                            |k| {
                                let y = wpos + k * tt / 2.0;
                                (f.at(0.0, y, h0), f.at(0.0, y, h1))
                            },
                            f.u,
                            f.w,
                        );
                    }
                }
            }
        }
        T::AnchorPlate {
            plate_thickness: t,
            b,
            l,
            anchors,
            ..
        } => {
            // on the concrete face at the member end; anchors go back into the concrete
            out.push(f.block(Plate, (-t / 2.0, 0.0, 0.0), (*t, *b, *l)));
            let d = anchors.bolt.diameter;
            for (y, x) in grid(anchors.rows, anchors.cols, anchors.pitch, anchors.gauge) {
                let len = 10.0 * d;
                out.push(f.block(Anchor, (-t - len / 2.0, x, y), (len, d, d)));
            }
            column_to_plate(
                &mut out,
                f,
                &s,
                &steel_domain::welds::Weld::fillet(0.004, s.bf),
            );
        }
        T::BoltedSplice {
            flange_plate_thickness: tp,
            flange_plate_length: lf,
            inner_plates,
            flange_bolts: fb,
            web_plate_thickness: twp,
            web_plate_height: hwp,
            web_plate_length: lw,
            web_bolts: wb,
            gap,
        } => {
            let g = gap.unwrap_or_else(|| steel_domain::connection::splice_gap(fb.bolt.diameter));
            let d0 = fb.bolt.diameter + steel_domain::connection::hole_clearance(fb.bolt.diameter);
            let wf = s.bf;
            for sg in [-1.0, 1.0] {
                let ho = sg * (s.d / 2.0 + tp / 2.0);
                out.push(f.block(Plate, (0.0, 0.0, ho), (*lf, wf, *tp)));
                if *inner_plates {
                    let wi = ((wf - s.tw) / 2.0 - 0.01).max(0.03);
                    let hi = sg * (s.d / 2.0 - s.tf - tp / 2.0);
                    for sw in [-1.0, 1.0] {
                        out.push(f.block(
                            Plate,
                            (0.0, sw * (s.tw / 2.0 + 0.01 + wi / 2.0), hi),
                            (*lf, wi, *tp),
                        ));
                    }
                }
                // flange bolts through outer plate, flange and inner plate, both sides of the gap
                let first = g / 2.0 + 1.5 * d0;
                for side in [-1.0, 1.0] {
                    for (i, x) in grid(fb.rows, fb.cols, fb.pitch, fb.gauge) {
                        let u = side * (first + i + (fb.rows - 1) as f64 * fb.pitch / 2.0);
                        let outer = sg * (s.d / 2.0 + tp);
                        let inner = sg * (s.d / 2.0 - s.tf - if *inner_plates { *tp } else { 0.0 });
                        bolt(&mut out, f, f.at(u, x, outer), f.at(u, x, inner), fb);
                    }
                }
            }
            for sw in [-1.0, 1.0] {
                out.push(f.block(
                    Plate,
                    (0.0, sw * (s.tw / 2.0 + twp / 2.0), 0.0),
                    (*lw, *twp, *hwp),
                ));
            }
            let d0w = wb.bolt.diameter + 0.002;
            for side in [-1.0, 1.0] {
                for (y, x) in grid(wb.rows, wb.cols, wb.pitch, wb.gauge) {
                    let u =
                        side * (g / 2.0 + 1.5 * d0w + x + (wb.cols - 1) as f64 * wb.gauge / 2.0);
                    bolt(
                        &mut out,
                        f,
                        f.at(u, -(s.tw / 2.0 + twp), y),
                        f.at(u, s.tw / 2.0 + twp, y),
                        wb,
                    );
                }
            }
        }
        T::WeldedSplice {
            stagger,
            flange_prep,
            web_prep,
            site,
        } => {
            use steel_domain::welds::{GroovePrep, GrooveShape};
            let st = stagger.unwrap_or(0.0);
            // complete penetration welds: the flanges bevelled from outside, the web from both
            // faces (RFC 0010 §7)
            let fp = flange_prep.unwrap_or(GroovePrep::of(GrooveShape::SingleBevel));
            let wp = web_prep.unwrap_or(GroovePrep::of(GrooveShape::DoubleBevel));
            for sg in [-1.0, 1.0] {
                let h = sg * s.d / 2.0;
                groove(
                    &mut out,
                    f.at(0.0, -s.bf / 2.0, h),
                    f.at(0.0, s.bf / 2.0, h),
                    s.tf,
                    mul(f.h, -sg),
                    f.u,
                    &fp,
                    *site,
                );
            }
            // the web seam: a Z from the top flange's joint to the bottom one's, offset by the
            // stagger in its middle
            let hw = s.d / 2.0 - s.tf;
            let tw = s.tw;
            let web = |out: &mut Parts, a: P, b: P, gap: P| {
                groove(out, a, b, tw, f.w, gap, &wp, *site);
            };
            let y0 = -tw / 2.0;
            web(&mut out, f.at(0.0, y0, hw), f.at(0.0, y0, 0.0), f.u);
            if st > 0.0 {
                web(&mut out, f.at(0.0, y0, 0.0), f.at(st, y0, 0.0), f.h);
            }
            web(&mut out, f.at(st, y0, 0.0), f.at(st, y0, -hw), f.u);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use core_bim::Origin;

    fn group(standard: &str, hole: Option<HoleType>) -> BoltGroup {
        BoltGroup {
            bolt: steel_domain::connection::BoltSpec::new(standard, 0.02),
            rows: 1,
            cols: 1,
            pitch: 0.0,
            gauge: 0.0,
            hole,
            head: None,
        }
    }

    fn frame() -> Frame {
        Frame {
            o: [0.0; 3],
            u: [1.0, 0.0, 0.0],
            h: [0.0, 0.0, 1.0],
            w: [0.0, -1.0, 0.0],
        }
    }

    /// Every bolt leaves a hole along its shank, sized by the code's table: standard by
    /// default, a slot along the member or across it when asked.
    #[test]
    fn bolts_leave_holes_of_their_type() {
        let f = frame();
        // a bolt across the member (along w)
        let (a, b) = ([0.1, 0.02, 0.0], [0.1, -0.02, 0.0]);
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        bolt(&mut parts, &f, a, b, &group("ASTM A325", None));
        let h = parts.holes[0];
        assert!((h.width - 0.0215).abs() < 1e-12 && (h.length - 0.0215).abs() < 1e-12);
        assert!(h.in_members && h.from == a && h.to == b);
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        let along = HoleType::LongSlot {
            direction: SlotDirection::Along,
        };
        bolt(&mut parts, &f, a, b, &group("ASTM A325", Some(along)));
        let h = parts.holes[0];
        assert!((h.length - 0.05).abs() < 1e-12);
        assert!((h.slot[0] - 1.0).abs() < 1e-12, "{:?}", h.slot);
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        let across = HoleType::ShortSlot {
            direction: SlotDirection::Across,
        };
        bolt(&mut parts, &f, a, b, &group("ASTM A325", Some(across)));
        assert!((parts.holes[0].slot[2].abs() - 1.0).abs() < 1e-12);
        // a bolt along the member (an end plate's): "along" is up the section
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        bolt(
            &mut parts,
            &f,
            [0.0; 3],
            [0.05, 0.0, 0.0],
            &group("ASTM A325", Some(along)),
        );
        assert!((parts.holes[0].slot[2] - 1.0).abs() < 1e-12);
    }

    /// A bolt is a round shank with a hexagonal head and nut sized by its standard (a socket
    /// head cap screw has a round head), a washer under the nut of preloadable bolts, and a
    /// shank as long as the commercial length the grip calls for.
    #[test]
    fn bolt_heads_follow_their_standard() {
        let f = Frame {
            o: [0.0; 3],
            u: [1.0, 0.0, 0.0],
            h: [0.0, 0.0, 1.0],
            w: [0.0, -1.0, 0.0],
        };
        let width = |p: &Piece| {
            let d = |a: P, b: P| dot(sub(a, b), sub(a, b)).sqrt();
            d(p.corners[1], p.corners[0]).min(d(p.corners[2], p.corners[1]))
        };
        let length = |p: &Piece| {
            let d = |a: P, b: P| dot(sub(a, b), sub(a, b)).sqrt();
            d(p.corners[4], p.corners[0])
        };
        for (standard, head, hw, washer, l) in [
            // 50 + 4 + 16 + 5 = 75 → 75 mm (EN 14399 sizes for a metric heavy hex)
            ("ASTM A325", Shape::Hex, 0.032, true, 0.075),
            // 50 + 18 + 5 = 73 → 75 mm
            ("ISO 4014 8.8", Shape::Hex, 0.030, false, 0.075),
            ("ISO 4762 8.8", Shape::Round, 0.030, false, 0.075),
        ] {
            let g = group(standard, None);
            let mut parts = Parts::new(HoleCode::named("nbr8800"));
            bolt(&mut parts, &f, [0.0; 3], [0.05, 0.0, 0.0], &g);
            let out = parts.pieces;
            let shapes: Vec<Shape> = out.iter().map(|p| p.shape).collect();
            let expected: Vec<Shape> = if washer {
                vec![Shape::Round, head, Shape::Round, Shape::Hex]
            } else {
                vec![Shape::Round, head, Shape::Hex]
            };
            assert_eq!(shapes, expected, "{standard}");
            assert!((width(&out[1]) - hw).abs() < 1e-9, "{standard}");
            assert!((width(&out[0]) - 0.02).abs() < 1e-9);
            assert!(
                (length(&out[0]) - l).abs() < 1e-9,
                "{standard} {}",
                length(&out[0])
            );
        }
        // the head goes to the other side when the group says so
        let mut g = group("ISO 4014 8.8", None);
        g.head = Some(BoltSide::Second);
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        bolt(&mut parts, &f, [0.0; 3], [0.05, 0.0, 0.0], &g);
        let c = |p: &Piece| p.corners.iter().map(|c| c[0]).sum::<f64>() / 8.0;
        assert!(c(&parts.pieces[1]) > 0.05, "head beyond the far ply");
        assert!(c(&parts.pieces[2]) < 0.0, "nut before the near ply");
    }

    /// RFC 0010 §4.2: a fillet is a wedge in the corner of the two faces, of volume a²·l/2
    /// with a the leg; one side draws one wedge, both two, an intermittent weld its segments,
    /// and a site weld is drawn as one.
    #[test]
    fn fillet_welds_are_wedges() {
        use steel_domain::welds::{Intermittent, WeldSides};
        let f = frame();
        let volume = |p: &Piece| {
            let faces = crate::model_solids::hexahedron_faces(&p.corners);
            let c: P = [0.0; 3];
            // the divergence theorem over fan triangles
            faces
                .iter()
                .map(|q| {
                    (1..q.len() - 1)
                        .map(|i| {
                            let (a, b, d) = (sub(q[0], c), sub(q[i], c), sub(q[i + 1], c));
                            dot(a, cross(b, d)) / 6.0
                        })
                        .sum::<f64>()
                })
                .sum::<f64>()
                .abs()
        };
        let line = |sg: f64| ([0.0, sg * 0.005, -0.1], [0.0, sg * 0.005, 0.1]);
        let w = Weld::fillet(0.005, 0.2);
        let leg = 0.005 * std::f64::consts::SQRT_2;
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        fillets(&mut parts, &w, line, f.u, f.w);
        assert_eq!(parts.pieces.len(), 2);
        for p in &parts.pieces {
            assert!(
                (volume(p) - leg * leg * 0.2 / 2.0).abs() < 1e-12,
                "{}",
                volume(p)
            );
        }
        assert_eq!(parts.welds.len(), 2);
        assert!((parts.welds[0].area - leg * leg / 2.0).abs() < 1e-15);
        // one side, intermittent, site
        let w = Weld::Fillet {
            throat: 0.005,
            length: 0.2,
            sides: Some(WeldSides::One),
            around: false,
            intermittent: Some(Intermittent {
                length: 0.05,
                pitch: 0.075,
                staggered: false,
            }),
            site: true,
        };
        let mut parts = Parts::new(HoleCode::named("nbr8800"));
        fillets(&mut parts, &w, line, f.u, f.w);
        // (0.2 − 0.05)/0.075 + 1 = 3 segments of 50 mm
        assert_eq!(parts.pieces.len(), 3);
        assert!(parts.pieces.iter().all(|p| p.kind == PieceKind::SiteWeld));
        let total: f64 = parts.welds.iter().map(|w| w.length).sum();
        assert!((total - 0.15).abs() < 1e-12);
        assert!(parts.welds.iter().all(|w| w.site));
    }

    /// A welded splice fills single-bevel grooves in its flanges and double-bevel ones in its
    /// web, billed by the groove's section.
    #[test]
    fn welded_splices_fill_their_grooves() {
        let f = frame();
        let s = Sizes {
            d: 0.3,
            bf: 0.15,
            tw: 0.008,
            tf: 0.012,
        };
        let t = T::WeldedSplice {
            stagger: None,
            flange_prep: None,
            web_prep: None,
            site: false,
        };
        let parts = parts(&t, &f, s, 0.0, 0.0, HoleCode::named("nbr8800"));
        assert!(parts.welds.iter().all(|w| w.groove));
        // two flanges, two web stretches (above and below the middle)
        assert_eq!(parts.welds.len(), 4);
        let flange = parts.welds[0];
        let prep = steel_domain::welds::GroovePrep::default();
        assert!((flange.size - 0.012).abs() < 1e-12);
        assert!((flange.area - prep.area(0.012)).abs() < 1e-15);
        assert!((flange.length - 0.15).abs() < 1e-12);
    }

    /// Every piece of every connection of the examples lies within a few centimetres of the
    /// members it joins (a wrong frame would throw a bolt or a weld across the model).
    #[test]
    fn pieces_stay_at_their_joint() {
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        for text in [
            include_str!("../../../examples/mixed-frame.json"),
            include_str!("../../../examples/components.json"),
        ] {
            let cmds: Vec<Command> = serde_json::from_str(text).unwrap();
            s.execute(&cmds, &h).unwrap();
        }
        let m = s.model();
        for c in m.elements.values() {
            let ElementKind::Connection { members, .. } = &c.kind else {
                continue;
            };
            let near: Vec<P> = members
                .iter()
                .filter_map(|id| m.elements.get(id)?.axis())
                .flat_map(|a| {
                    [
                        [a.start.x, a.start.y, a.start.z],
                        [a.end.x, a.end.y, a.end.z],
                    ]
                })
                .collect();
            let lo = (0..3).map(|i| near.iter().map(|p| p[i]).fold(f64::MAX, f64::min) - 1.0);
            let hi = (0..3).map(|i| near.iter().map(|p| p[i]).fold(f64::MIN, f64::max) + 1.0);
            let (lo, hi): (Vec<f64>, Vec<f64>) = (lo.collect(), hi.collect());
            for (k, p) in connection_pieces(m, c).iter().enumerate() {
                for q in p.corners {
                    for i in 0..3 {
                        assert!(
                            q[i] >= lo[i] && q[i] <= hi[i],
                            "{} piece {k} {:?}: {q:?} outside {lo:?}..{hi:?}",
                            c.label(),
                            p.kind
                        );
                    }
                }
            }
        }
    }
}
