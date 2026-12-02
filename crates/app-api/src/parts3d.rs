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
    AnchorShape, BoltSpec, ConnectionSpec, ConnectionTemplate as T, MemberEnd, StiffenerLayout,
};

use crate::components::Sizes;

pub type P = [f64; 3];

/// What a piece is, for its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PieceKind {
    Plate,
    Bolt,
    Weld,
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
        PieceKind::Plate | PieceKind::Weld => Shape::Box,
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
    let Ok(p) = crate::resolver::DomainResolver.resolve(e) else {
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

/// A bolt through plies from `from` to `to`: shank, head on the `from` side and nut on the
/// other, shaped and sized as its standard prescribes; the shank stands a few threads past the
/// nut.
fn bolt(out: &mut Vec<Piece>, f: &Frame, from: P, to: P, spec: &BoltSpec) {
    let dir = sub(to, from);
    let l = dot(dir, dir).sqrt();
    if l < 1e-9 {
        return;
    }
    let d = spec.diameter;
    let g = f.along(dir, from);
    let head = HeadShape::of(&spec.standard);
    let z = head.sizes(d);
    let tail = z.nut_height + 0.3 * d;
    out.push(g.block(
        PieceKind::Bolt,
        ((l + tail) / 2.0, 0.0, 0.0),
        (l + tail, d, d),
    ));
    let head_shape = match head {
        HeadShape::Socket => Shape::Round,
        HeadShape::Hex | HeadShape::HeavyHex => Shape::Hex,
    };
    out.push(
        g.block(
            PieceKind::Bolt,
            (-z.head_height / 2.0, 0.0, 0.0),
            (z.head_height, z.head_width, z.head_width),
        )
        .with(head_shape),
    );
    out.push(nut(&g, l, &z));
}

/// The hexagonal nut whose bearing face is at `u` along `g`.
fn nut(g: &Frame, u: f64, z: &steel_domain::catalog::FastenerSizes) -> Piece {
    g.block(
        PieceKind::Bolt,
        (u + z.nut_height / 2.0, 0.0, 0.0),
        (z.nut_height, z.nut_width, z.nut_width),
    )
    .with(Shape::Hex)
}

/// A fillet weld bead along the segment a→b.
fn weld(out: &mut Vec<Piece>, f: &Frame, a: P, b: P, size: f64) {
    let dir = sub(b, a);
    let l = dot(dir, dir).sqrt();
    if l < 1e-9 {
        return;
    }
    let g = f.along(dir, a);
    out.push(g.block(PieceKind::Weld, (l / 2.0, 0.0, 0.0), (l, size, size)));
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
        let s0 = face_offset(support, &f);
        let cut = match &spec.template {
            T::BasePlate { .. } | T::AnchorPlate { .. } => 0.0,
            T::EndPlate {
                plate_thickness, ..
            } => s0 + plate_thickness,
            T::BoltedSplice { gap, .. } => {
                gap.unwrap_or(steel_domain::connection::SPLICE_GAP) / 2.0
            }
            T::WeldedSplice { .. } => 0.0,
            // a brace stops short of the support, lapping its gusset or lug
            T::GussetPlate { .. } | T::RodEnd { .. } => s0 + 0.03,
            T::ShearTab { .. } | T::ClipAngle { .. } | T::SeatAngle { .. } => s0 + END_CLEARANCE,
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
    let ElementKind::Connection {
        members, params, ..
    } = &conn.kind
    else {
        return vec![];
    };
    let Ok(spec) = ConnectionSpec::from_params(params) else {
        return vec![];
    };
    let Some(m) = members.first().and_then(|id| model.elements.get(id)) else {
        return vec![];
    };
    let Some(axis) = m.axis() else { return vec![] };
    let end = spec.end(axis.start.z, axis.end.z);
    let Some(f) = member_frame(m, end) else {
        return vec![];
    };
    let support = members.get(1).and_then(|id| model.elements.get(id));
    pieces(&spec.template, &f, sizes(m), face_offset(support, &f))
}

/// The pieces of a template at a member end with frame `f`, section `s` and the support's
/// face `s0` along `u` (the panel's thumbnails call this directly).
pub fn pieces(template: &T, f: &Frame, s: Sizes, s0: f64) -> Vec<Piece> {
    use PieceKind::*;
    let mut out = vec![];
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
                    &bolts.bolt,
                );
            }
            weld(
                &mut out,
                f,
                f.at(s0, wc + t / 2.0, -hp / 2.0),
                f.at(s0, wc + t / 2.0, hp / 2.0),
                0.006,
            );
        }
        T::EndPlate {
            plate_thickness: t,
            bolts,
            ..
        } => {
            let [_, wp, hp] = template.plate_size();
            out.push(f.block(Plate, (s0 + t / 2.0, 0.0, 0.0), (*t, wp, hp)));
            for (y, x) in grid(bolts.rows, bolts.cols, bolts.pitch, bolts.gauge) {
                bolt(
                    &mut out,
                    f,
                    f.at(s0 + t + 0.012, x, y),
                    f.at(s0 - 0.015, x, y),
                    &bolts.bolt,
                );
            }
            let u = s0 + t;
            for sg in [-1.0, 1.0] {
                weld(
                    &mut out,
                    f,
                    f.at(u, -s.bf / 2.0, sg * s.d / 2.0),
                    f.at(u, s.bf / 2.0, sg * s.d / 2.0),
                    0.006,
                );
            }
            weld(
                &mut out,
                f,
                f.at(u, 0.0, -s.d / 2.0 + s.tf),
                f.at(u, 0.0, s.d / 2.0 - s.tf),
                0.005,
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
                    let ws = sg * (s.tw / 2.0 + 0.55 * a);
                    bolt(
                        &mut out,
                        f,
                        f.at(s0 + t + 0.01, ws, y),
                        f.at(s0 - 0.012, ws, y),
                        &bolts.bolt,
                    );
                }
            }
            let x0 = s0 + lever.unwrap_or(0.6 * a);
            for (y, _) in grid(bolts.rows, 1, bolts.pitch, 0.0) {
                bolt(
                    &mut out,
                    f,
                    f.at(x0, -(s.tw / 2.0 + t), y),
                    f.at(x0, s.tw / 2.0 + t, y),
                    &bolts.bolt,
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
                let y = hb - 0.55 * a - i;
                bolt(
                    &mut out,
                    f,
                    f.at(s0 + t + 0.01, x, y),
                    f.at(s0 - 0.012, x, y),
                    &bolts.bolt,
                );
            }
        }
        T::GussetPlate {
            plate_thickness: t,
            b,
            l,
            bolts,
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
                    &bolts.bolt,
                );
            }
            weld(
                &mut out,
                f,
                f.at(start, t / 2.0, -b / 2.0),
                f.at(start, t / 2.0, b / 2.0),
                0.006,
            );
        }
        T::RodEnd {
            plate_thickness: t,
            b,
            l,
            bolts,
            turnbuckle,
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
                &bolts.bolt,
            );
            if *turnbuckle {
                out.push(f.block(
                    Anchor,
                    (start + l + 0.35, 0.0, 0.0),
                    (0.2, 2.4 * d, 2.4 * d),
                ));
            }
            weld(
                &mut out,
                f,
                f.at(start, t / 2.0, -b / 2.0),
                f.at(start, t / 2.0, b / 2.0),
                0.006,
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
            let emb = embedment.unwrap_or(steel_domain::connection::EMBEDMENT_DIAMETERS * d);
            for (y, x) in grid(anchors.rows, anchors.cols, anchors.pitch, anchors.gauge) {
                // the rod from a few threads above the nut down into the concrete
                let top = 0.012 + z.nut_height + 0.3 * d + t / 2.0;
                out.push(f.block(
                    Anchor,
                    ((top - emb) / 2.0 - t / 2.0, x, y),
                    (emb + top, d, d),
                ));
                // plate washer and nut
                out.push(f.block(Plate, (0.006, x, y), (0.012, 3.5 * d, 3.5 * d)));
                out.push(
                    f.block(
                        Bolt,
                        (0.012 + z.nut_height / 2.0, x, y),
                        (z.nut_height, z.nut_width, z.nut_width),
                    )
                    .with(Shape::Hex),
                );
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
            // column to plate fillet welds
            for sg in [-1.0, 1.0] {
                weld(
                    &mut out,
                    f,
                    f.at(0.0, -s.bf / 2.0, sg * s.d / 2.0),
                    f.at(0.0, s.bf / 2.0, sg * s.d / 2.0),
                    0.007,
                );
            }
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
                        weld(
                            &mut out,
                            f,
                            f.at(0.0, wpos + st.thickness / 2.0, h0),
                            f.at(st.height, wpos + st.thickness / 2.0, h0),
                            0.005,
                        );
                        weld(
                            &mut out,
                            f,
                            f.at(0.0, wpos + st.thickness / 2.0, h0),
                            f.at(0.0, wpos + st.thickness / 2.0, h1),
                            0.005,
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
            for sg in [-1.0, 1.0] {
                weld(
                    &mut out,
                    f,
                    f.at(0.0, -s.bf / 2.0, sg * s.d / 2.0),
                    f.at(0.0, s.bf / 2.0, sg * s.d / 2.0),
                    0.006,
                );
            }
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
            let g = gap.unwrap_or(steel_domain::connection::SPLICE_GAP);
            let d0 = fb.bolt.diameter + 0.002;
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
                        bolt(&mut out, f, f.at(u, x, outer), f.at(u, x, inner), &fb.bolt);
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
                        &wb.bolt,
                    );
                }
            }
        }
        T::WeldedSplice { stagger } => {
            let st = stagger.unwrap_or(0.0);
            let bead = 0.008;
            for sg in [-1.0, 1.0] {
                let h = sg * (s.d / 2.0 + 0.001);
                weld(
                    &mut out,
                    f,
                    f.at(0.0, -s.bf / 2.0, h),
                    f.at(0.0, s.bf / 2.0, h),
                    bead,
                );
            }
            // the web seam: a Z from the top flange's joint to the bottom one's, offset by the
            // stagger in its middle
            let hw = s.d / 2.0 - s.tf;
            let ww = s.tw / 2.0 + 0.001;
            weld(&mut out, f, f.at(0.0, ww, hw), f.at(0.0, ww, 0.0), bead);
            weld(&mut out, f, f.at(0.0, ww, 0.0), f.at(st, ww, 0.0), bead);
            weld(&mut out, f, f.at(st, ww, 0.0), f.at(st, ww, -hw), bead);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};
    use core_bim::Origin;

    /// A bolt is a round shank with a hexagonal head and nut sized by its standard; a socket
    /// head cap screw has a round head.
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
        for (standard, head, hw) in [
            ("ASTM A325", Shape::Hex, 1.5 * 0.02 + 0.003175),
            ("ISO 4014 8.8", Shape::Hex, 1.5 * 0.02),
            ("ISO 4762 8.8", Shape::Round, 1.5 * 0.02),
        ] {
            let spec = BoltSpec {
                standard: standard.into(),
                diameter: 0.02,
            };
            let mut out = vec![];
            bolt(&mut out, &f, [0.0; 3], [0.05, 0.0, 0.0], &spec);
            let shapes: Vec<Shape> = out.iter().map(|p| p.shape).collect();
            assert_eq!(shapes, [Shape::Round, head, Shape::Hex], "{standard}");
            assert!((width(&out[1]) - hw).abs() < 1e-9, "{standard}");
            assert!((width(&out[0]) - 0.02).abs() < 1e-9);
        }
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
