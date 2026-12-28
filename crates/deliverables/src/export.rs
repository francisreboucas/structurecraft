//! Exports: IFC4 (physical model, ISO 10303-21) and DXF (plans and elevations, AutoCAD R12
//! ASCII).
//!
//! IFC: project → site → building → one storey per level; beams, columns and braces as
//! `IfcBeam` / `IfcColumn` / `IfcMember` with an extruded `IfcIShapeProfileDef` (rolled and
//! welded I), `IfcRectangleHollowProfileDef`, `IfcCircleHollowProfileDef`, `IfcCircleProfileDef`
//! (round bars) or `IfcRectangleProfileDef` (concrete, flat bars), placed along their axis with
//! the section rotation; slabs as `IfcSlab` with their outline extruded by the thickness; steel
//! plates as `IfcPlate` with their outline extruded along their normal;
//! a material per grade and a `StructureCraft` property set (mark, section, rotation). The bars
//! of reinforced concrete beams and columns are `IfcReinforcingBar`s, one per bar of the bar
//! schedule with its mark in `Tag`, swept disks placed in their host and aggregated to it. Grid
//! lines go in an `IfcGrid`. Units are SI (metre).
//!
//! DXF: the same drawing as the app's 2D views — grid lines with bubbles and names, members at
//! their true width, columns as sections, level lines in elevations — and the view's
//! annotations (RFC 0016), on separate layers.

use std::collections::BTreeMap;
use std::fmt::Write;

use core_bim::annotation::{layout, tag_point};
use core_bim::{
    AnnotationKind, AnnotationState, Element, GridDirection, MaterialFamily, MemberKind, Model,
    SectionRef, ViewPlane, ViewRef,
};
use i18n::{Formatter, Quantity};

use crate::drawing::{Drawing, TextAlign, Units};

use analysis_engine::PropertyResolver;
use environment::resolver::DomainResolver;

// ---------------------------------------------------------------------------------- geometry

type V3 = [f64; 3];

fn p3(p: &core_bim::Point3) -> V3 {
    [p.x, p.y, p.z]
}
fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn len(a: V3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn unit(a: V3) -> V3 {
    let l = len(a).max(1e-12);
    [a[0] / l, a[1] / l, a[2] / l]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// Member axis direction, section depth (`h`) and width (`w`) directions, rotation applied
/// (same convention as the solver and the app).
pub(crate) fn section_axes(a: V3, b: V3, rotation: f64) -> (V3, V3, V3) {
    let u = unit(sub(b, a));
    let mut h = [-u[0] * u[2], -u[1] * u[2], 1.0 - u[2] * u[2]];
    h = if len(h) < 1e-6 {
        [0.0, 1.0, 0.0]
    } else {
        unit(h)
    };
    let w = cross(u, h);
    let (s, c) = rotation.to_radians().sin_cos();
    let h = unit([
        h[0] * c + w[0] * s,
        h[1] * c + w[1] * s,
        h[2] * c + w[2] * s,
    ]);
    (u, h, cross(u, h))
}

/// Depth, width and, for I shapes, (web, flange) thickness (m); the flange thickness is the
/// catalog's or the parametric section's, else estimated from the area like the solver.
type SectionDims = (f64, f64, Option<(f64, f64)>);

fn section_dims(e: &Element) -> Option<SectionDims> {
    let s = DomainResolver.resolve(e).ok()?.section;
    let web = steel_domain::shape::IShape::from(&s).map(|i| (i.tw, i.tf));
    Some((s.depth, s.width, web))
}

// ---------------------------------------------------------------------------------- IFC

/// IFC GlobalId: 128 bits in 22 characters of the IFC base-64 alphabet.
pub fn ifc_guid(id: uuid::Uuid) -> String {
    const CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz_$";
    let n = id.as_u128();
    let mut out = String::with_capacity(22);
    out.push(CHARS[(n >> 126) as usize & 0x3] as char);
    for i in (0..21).rev() {
        out.push(CHARS[(n >> (i * 6)) as usize & 0x3f] as char);
    }
    out
}

/// STEP string literal: quotes doubled, backslashes doubled, non-ASCII as \X2\…\X0\.
fn step_str(s: &str) -> String {
    let mut out = String::from("'");
    for ch in s.chars() {
        match ch {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            c if c.is_ascii() && !c.is_ascii_control() => out.push(c),
            c => {
                let mut buf = [0u16; 2];
                out.push_str("\\X2\\");
                for u in c.encode_utf16(&mut buf) {
                    let _ = write!(out, "{u:04X}");
                }
                out.push_str("\\X0\\");
            }
        }
    }
    out.push('\'');
    out
}

fn real(v: f64) -> String {
    // STEP reals always carry a decimal point: 3 → "3.", 0.25 → "0.25"
    let s = format!("{v:.10}");
    let s = s.trim_end_matches('0');
    if s.contains('.') {
        s.to_string()
    } else {
        format!("{s}.")
    }
}

struct Step {
    lines: Vec<String>,
}

impl Step {
    fn add(&mut self, body: impl Into<String>) -> usize {
        self.lines.push(body.into());
        self.lines.len()
    }
    fn point(&mut self, p: V3) -> usize {
        self.add(format!(
            "IFCCARTESIANPOINT(({},{},{}))",
            real(p[0]),
            real(p[1]),
            real(p[2])
        ))
    }
    fn dir(&mut self, d: V3) -> usize {
        self.add(format!(
            "IFCDIRECTION(({},{},{}))",
            real(d[0]),
            real(d[1]),
            real(d[2])
        ))
    }
}

fn guid() -> String {
    step_str(&ifc_guid(uuid::Uuid::new_v4()))
}

/// What the connections' export needs from the rest of the file.
struct ConnectionCtx<'a> {
    body: usize,
    storeys: &'a BTreeMap<Option<core_bim::Id>, (usize, usize)>,
    first_storey: (usize, usize),
    levels: &'a [&'a core_bim::Level],
    member_ids: &'a BTreeMap<uuid::Uuid, usize>,
}

/// A unit vector square to `a`.
fn square_to(a: V3) -> V3 {
    unit(cross(
        a,
        if a[2].abs() < 0.9 {
            [0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0]
        },
    ))
}

/// A faceted solid of hexahedra (four corners of one face, then the opposite four in the same
/// order), each a closed shell; corners repeated at a wedge's ends are dropped from its faces.
fn hexahedra_brep(st: &mut Step, solids: &[[V3; 8]], dz: f64) -> Vec<usize> {
    const FACES: [[usize; 4]; 6] = [
        [0, 3, 2, 1],
        [4, 5, 6, 7],
        [0, 1, 5, 4],
        [1, 2, 6, 5],
        [2, 3, 7, 6],
        [3, 0, 4, 7],
    ];
    let mut out = vec![];
    for c in solids {
        let mut faces = vec![];
        for f in FACES {
            let mut loop_pts: Vec<V3> = vec![];
            for i in f {
                let p = c[i];
                let same = |q: &V3| len(sub(*q, p)) < 1e-9;
                if !loop_pts.last().is_some_and(same) {
                    loop_pts.push(p);
                }
            }
            while loop_pts.len() > 1 && len(sub(loop_pts[0], *loop_pts.last().unwrap())) < 1e-9 {
                loop_pts.pop();
            }
            if loop_pts.len() < 3 {
                continue;
            }
            let ids: Vec<String> = loop_pts
                .iter()
                .map(|p| format!("#{}", st.point([p[0], p[1], p[2] - dz])))
                .collect();
            let lp = st.add(format!("IFCPOLYLOOP(({}))", ids.join(",")));
            let fb = st.add(format!("IFCFACEOUTERBOUND(#{lp},.T.)"));
            faces.push(format!("#{}", st.add(format!("IFCFACE((#{fb}))"))));
        }
        if faces.len() < 4 {
            continue;
        }
        let shell = st.add(format!("IFCCLOSEDSHELL(({}))", faces.join(",")));
        out.push(st.add(format!("IFCFACETEDBREP(#{shell})")));
    }
    out
}

/// A property set of already formatted values (`IFCLABEL('x')`) on `id`.
fn property_set(st: &mut Step, id: usize, name: &str, props: &[(&str, String)]) {
    let list: Vec<String> = props
        .iter()
        .map(|(k, v)| {
            format!(
                "#{}",
                st.add(format!("IFCPROPERTYSINGLEVALUE('{k}',$,{v},$)"))
            )
        })
        .collect();
    let ps = st.add(format!(
        "IFCPROPERTYSET({},$,{},$,({}))",
        guid(),
        step_str(name),
        list.join(",")
    ));
    st.add(format!(
        "IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{id}),#{ps})",
        guid()
    ));
}

/// Whether the segment a→b passes through member `m`'s section box.
fn crosses_member(m: &Element, a: V3, b: V3) -> bool {
    let Some(f) = crate::parts3d::member_frame(m, steel_domain::connection::MemberEnd::Start)
    else {
        return false;
    };
    let Some(axis) = m.axis() else {
        return false;
    };
    let l = len(sub(p3(&axis.end), p3(&axis.start)));
    let z = crate::parts3d::sizes(m);
    let (hd, hw) = (z.d / 2.0 + 1e-4, z.bf / 2.0 + 1e-4);
    let dot = |x: V3, y: V3| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    (0..=10).any(|i| {
        let t = i as f64 / 10.0;
        let p = [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ];
        let v = sub(p, f.o);
        let u = dot(v, f.u);
        (-1e-4..=l + 1e-4).contains(&u) && dot(v, f.h).abs() <= hd && dot(v, f.w).abs() <= hw
    })
}

/// The connections (RFC 0010 §9): each an `IfcElementAssembly` of its plates (`IfcPlate`),
/// bolts (`IfcMechanicalFastener`, BOLT, with diameter, length, nuts and washers) and welds
/// (`IfcFastener`, WELD, with type, size, length and shop or site); the holes and cuts it
/// makes in the members as `IfcVoidingFeature`s voiding them (HOLE, a SLOT user type, CUTOUT
/// for copes, flange cuts and access holes, MITER for skewed ends).
fn connections_ifc(
    st: &mut Step,
    model: &Model,
    cx: &ConnectionCtx,
    contained: &mut BTreeMap<usize, Vec<usize>>,
    by_material: &mut BTreeMap<(String, &'static str), Vec<usize>>,
) {
    use crate::parts3d::{CutKind, PieceKind};
    let body = cx.body;
    for c in model.elements.values() {
        let core_bim::ElementKind::Connection { members, .. } = &c.kind else {
            continue;
        };
        let parts = crate::parts3d::connection_parts(model, c);
        if parts.pieces.is_empty() {
            continue;
        }
        let level = members
            .first()
            .and_then(|m| model.elements.get(m))
            .and_then(|m| m.level);
        let in_storey = level.is_some() && cx.storeys.contains_key(&level);
        let (storey, storey_plc) = if in_storey {
            cx.storeys[&level]
        } else {
            cx.first_storey
        };
        let elev = if in_storey {
            cx.levels
                .iter()
                .find(|lv| Some(lv.id) == level)
                .map(|lv| lv.elevation)
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let place = |st: &mut Step, p: V3, ax: V3, rd: V3| -> usize {
            let loc = st.point([p[0], p[1], p[2] - elev]);
            let a = st.dir(ax);
            let r = st.dir(rd);
            let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},#{a},#{r})"));
            st.add(format!("IFCLOCALPLACEMENT(#{storey_plc},#{a3})"))
        };
        let shape_of = |st: &mut Step, kind: &str, items: &[usize]| -> usize {
            let list: Vec<String> = items.iter().map(|i| format!("#{i}")).collect();
            let rep = st.add(format!(
                "IFCSHAPEREPRESENTATION(#{body},'Body','{kind}',({}))",
                list.join(",")
            ));
            st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"))
        };
        let mark = c.label();
        let mut parts_ids = vec![];
        // plates, each piece one plate
        let mut plates = vec![];
        for (i, piece) in parts.pieces.iter().enumerate() {
            if piece.kind != PieceKind::Plate {
                continue;
            }
            let breps = hexahedra_brep(st, &[piece.corners], elev);
            if breps.is_empty() {
                continue;
            }
            let shape = shape_of(st, "Brep", &breps);
            let plc = place(st, [0.0, 0.0, elev], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
            let id = st.add(format!(
                "IFCPLATE({},$,{},$,'connection plate',#{plc},#{shape},{},.USERDEFINED.)",
                guid(),
                step_str(&format!("{mark}/{}", i + 1)),
                step_str(&mark)
            ));
            plates.push(id);
        }
        by_material
            .entry((c.material.grade.clone(), "steel"))
            .or_default()
            .extend(plates.iter().copied());
        parts_ids.extend(plates);
        // bolts: the shank and the head, from the plies' face on the head's side
        for b in &parts.bolts {
            let a = &b.assembly;
            let z = a.size;
            let wh = if a.washers.head() { z.washer_t } else { 0.0 };
            let start = [
                b.at[0] - b.axis[0] * wh,
                b.at[1] - b.axis[1] * wh,
                b.at[2] - b.axis[2] * wh,
            ];
            let plc = place(st, start, b.axis, square_to(b.axis));
            let o = st.point([0.0; 3]);
            let zd = st.dir([0.0, 0.0, 1.0]);
            let shank_prof = st.add(format!(
                "IFCCIRCLEPROFILEDEF(.AREA.,$,$,{})",
                real(b.spec.diameter / 2.0)
            ));
            let pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{o},$,$)"));
            let shank = st.add(format!(
                "IFCEXTRUDEDAREASOLID(#{shank_prof},#{pos},#{zd},{})",
                real(a.length)
            ));
            let head_prof = st.add(format!(
                "IFCCIRCLEPROFILEDEF(.AREA.,$,$,{})",
                real(z.head_width / 2.0)
            ));
            let ho = st.point([0.0, 0.0, -z.head_height]);
            let hpos = st.add(format!("IFCAXIS2PLACEMENT3D(#{ho},$,$)"));
            let head = st.add(format!(
                "IFCEXTRUDEDAREASOLID(#{head_prof},#{hpos},#{zd},{})",
                real(z.head_height)
            ));
            let shape = shape_of(st, "SweptSolid", &[shank, head]);
            let name = format!(
                "{} {}",
                b.spec.standard,
                steel_domain::fasteners::length_label(b.spec.diameter, a.length)
            );
            let id = st.add(format!(
                "IFCMECHANICALFASTENER({},$,{},$,{},#{plc},#{shape},{},{},{},.BOLT.)",
                guid(),
                step_str(&name),
                step_str(&b.spec.standard),
                step_str(&mark),
                real(b.spec.diameter),
                real(a.length)
            ));
            let washers = a.washers.head() as u32 + a.washers.nut() as u32;
            property_set(
                st,
                id,
                "Pset_MechanicalFastenerBolt",
                &[
                    (
                        "ThreadDiameter",
                        format!("IFCPOSITIVELENGTHMEASURE({})", real(b.spec.diameter)),
                    ),
                    ("NutsCount", format!("IFCCOUNTMEASURE({})", a.nuts)),
                    ("WashersCount", format!("IFCCOUNTMEASURE({washers})")),
                ],
            );
            parts_ids.push(id);
        }
        // welds, drawn by their pieces
        for w in &parts.welds {
            let solids: Vec<[V3; 8]> = parts.pieces[w.pieces.0..w.pieces.1]
                .iter()
                .map(|p| p.corners)
                .collect();
            let breps = hexahedra_brep(st, &solids, elev);
            let shape = if breps.is_empty() {
                "$".to_string()
            } else {
                format!("#{}", shape_of(st, "Brep", &breps))
            };
            let plc = place(st, [0.0, 0.0, elev], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
            let kind = if w.groove { "groove" } else { "fillet" };
            let id = st.add(format!(
                "IFCFASTENER({},$,{},$,{},#{plc},{shape},{},.WELD.)",
                guid(),
                step_str(&format!("{kind} {:.0} mm", w.size * 1000.0)),
                step_str(kind),
                step_str(&mark)
            ));
            property_set(
                st,
                id,
                "StructureCraft_Weld",
                &[
                    ("Type", format!("IFCLABEL({})", step_str(kind))),
                    (
                        "Size",
                        format!("IFCPOSITIVELENGTHMEASURE({})", real(w.size)),
                    ),
                    (
                        "Length",
                        format!("IFCPOSITIVELENGTHMEASURE({})", real(w.length)),
                    ),
                    (
                        "Site",
                        format!("IFCBOOLEAN({})", if w.site { ".T." } else { ".F." }),
                    ),
                ],
            );
            parts_ids.push(id);
        }
        // the assembly
        let plc = place(st, [0.0, 0.0, elev], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let asm = st.add(format!(
            "IFCELEMENTASSEMBLY({},$,{},$,'connection',#{plc},$,{},.NOTDEFINED.,.USERDEFINED.)",
            step_str(&ifc_guid(c.id.0)),
            step_str(&mark),
            step_str(&mark)
        ));
        contained.entry(storey).or_default().push(asm);
        if !parts_ids.is_empty() {
            let list: Vec<String> = parts_ids.iter().map(|i| format!("#{i}")).collect();
            st.add(format!(
                "IFCRELAGGREGATES({},$,$,$,#{asm},({}))",
                guid(),
                list.join(",")
            ));
        }
        // the holes and cuts in the members
        let joined: Vec<(usize, &Element, usize)> = members
            .iter()
            .enumerate()
            .filter_map(|(i, m)| model.elements.get(m).map(|m| (i, m)))
            .filter_map(|(i, m)| cx.member_ids.get(&m.id.0).map(|id| (i, m, *id)))
            .collect();
        let void =
            |st: &mut Step, host: usize, kind: &str, user: &str, plc: usize, shape: usize| {
                let f = st.add(format!(
                    "IFCVOIDINGFEATURE({},$,{},$,{},#{plc},#{shape},$,{kind})",
                    guid(),
                    step_str(user),
                    if kind == ".USERDEFINED." {
                        step_str(user)
                    } else {
                        "$".to_string()
                    }
                ));
                st.add(format!("IFCRELVOIDSELEMENT({},$,$,$,#{host},#{f})", guid()));
            };
        for h in parts.holes.iter().filter(|h| h.in_members) {
            let (a, b) = (h.from, h.to);
            let depth = len(sub(b, a));
            if depth < 1e-9 {
                continue;
            }
            let axis = unit(sub(b, a));
            let slot = h.length > h.width + 1e-9;
            for (_, m, host) in &joined {
                if !crosses_member(m, a, b) {
                    continue;
                }
                let rd = if slot { h.slot } else { square_to(axis) };
                let plc = place(st, a, axis, rd);
                let prof = if slot {
                    st.add(format!(
                        "IFCROUNDEDRECTANGLEPROFILEDEF(.AREA.,$,$,{},{},{})",
                        real(h.length),
                        real(h.width),
                        real(h.width / 2.0 - 1e-6)
                    ))
                } else {
                    st.add(format!(
                        "IFCCIRCLEPROFILEDEF(.AREA.,$,$,{})",
                        real(h.width / 2.0)
                    ))
                };
                let o = st.point([0.0; 3]);
                let zd = st.dir([0.0, 0.0, 1.0]);
                let pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{o},$,$)"));
                let solid = st.add(format!(
                    "IFCEXTRUDEDAREASOLID(#{prof},#{pos},#{zd},{})",
                    real(depth)
                ));
                let shape = shape_of(st, "SweptSolid", &[solid]);
                if slot {
                    void(st, *host, ".USERDEFINED.", "SLOT", plc, shape);
                } else {
                    void(st, *host, ".HOLE.", "hole", plc, shape);
                }
            }
        }
        for cut in &parts.cuts {
            let (kind, name) = match cut.kind {
                CutKind::Cope => (".CUTOUT.", "cope"),
                CutKind::FlangeCut => (".CUTOUT.", "flange cut"),
                CutKind::AccessHole => (".CUTOUT.", "weld access hole"),
                CutKind::EndCut => (".MITER.", "end cut"),
            };
            for (i, _, host) in &joined {
                if cut.member.is_some_and(|m| m != *i) {
                    continue;
                }
                let breps = hexahedra_brep(st, &[cut.corners], elev);
                if breps.is_empty() {
                    continue;
                }
                let shape = shape_of(st, "Brep", &breps);
                let plc = place(st, [0.0, 0.0, elev], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
                void(st, *host, kind, name, plc, shape);
            }
        }
    }
}

/// The centreline of a bar as an `IfcIndexedPolyCurve`: its points and its segments, each a
/// line (two 1-based point indices) or an arc (start, a point on it, end).
struct Centreline {
    points: Vec<V3>,
    segments: Vec<Vec<usize>>,
}

impl Centreline {
    fn of(bar: &concrete_domain::bars::Bar) -> Centreline {
        use concrete_domain::bars::Segment;
        let mut points: Vec<V3> = vec![];
        let mut segments = vec![];
        let index = |points: &mut Vec<V3>, p: V3| -> usize {
            match points.last() {
                Some(q) if len(sub(*q, p)) < 1e-9 => points.len(),
                _ => {
                    points.push(p);
                    points.len()
                }
            }
        };
        for s in bar.centreline() {
            match s {
                Segment::Line { from, to } => {
                    let a = index(&mut points, from);
                    let b = index(&mut points, to);
                    segments.push(vec![a, b]);
                }
                Segment::Arc { from, mid, to, .. } => {
                    let a = index(&mut points, from);
                    let m = index(&mut points, mid);
                    let b = index(&mut points, to);
                    segments.push(vec![a, m, b]);
                }
            }
        }
        // A closed stirrup or tie ends where it starts: its two hooks would lie on each other
        // (and their volume count twice). The bent bar carries its closing leg past the first
        // hook, so that leg climbs one diameter out of the stirrup's plane, its hook with it.
        let n = segments.len();
        let closed = n >= 5
            && points.len() >= 2
            && len(sub(points[0], points[points.len() - 1])) < bar.diameter
            && segments[n - 3].len() == 2
            && segments[n - 2].len() == 3;
        let normal = bar
            .points
            .windows(3)
            .map(|w| cross(sub(w[1], w[0]), sub(w[2], w[1])))
            .find(|c| len(*c) > 1e-9)
            .map(unit);
        if let (true, Some(nv)) = (closed, normal) {
            let from = segments[n - 3][1] - 1;
            for p in &mut points[from..] {
                for (c, v) in p.iter_mut().zip(nv) {
                    *c += v * bar.diameter;
                }
            }
        }
        Centreline { points, segments }
    }
}

/// The model as an IFC4 file.
pub fn ifc(model: &Model, generator: &str) -> String {
    let mut st = Step { lines: vec![] };
    let origin = st.point([0.0; 3]);
    let z = st.dir([0.0, 0.0, 1.0]);
    let x = st.dir([1.0, 0.0, 0.0]);
    let wcs = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},#{z},#{x})"));
    let ctx = st.add(format!(
        "IFCGEOMETRICREPRESENTATIONCONTEXT($,'Model',3,1.E-05,#{wcs},$)"
    ));
    let body = st.add(format!(
        "IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Body','Model',*,*,*,*,#{ctx},$,.MODEL_VIEW.,$)"
    ));
    let axis_ctx = st.add(format!(
        "IFCGEOMETRICREPRESENTATIONSUBCONTEXT('Axis','Model',*,*,*,*,#{ctx},$,.GRAPH_VIEW.,$)"
    ));
    let u_len = st.add("IFCSIUNIT(*,.LENGTHUNIT.,$,.METRE.)");
    let u_area = st.add("IFCSIUNIT(*,.AREAUNIT.,$,.SQUARE_METRE.)");
    let u_vol = st.add("IFCSIUNIT(*,.VOLUMEUNIT.,$,.CUBIC_METRE.)");
    let u_ang = st.add("IFCSIUNIT(*,.PLANEANGLEUNIT.,$,.RADIAN.)");
    let units = st.add(format!(
        "IFCUNITASSIGNMENT((#{u_len},#{u_area},#{u_vol},#{u_ang}))"
    ));
    let project = st.add(format!(
        "IFCPROJECT({},$,{},$,$,$,$,(#{ctx}),#{units})",
        guid(),
        step_str(&model.info.name)
    ));
    let plc = |st: &mut Step, rel: Option<usize>, at: V3| {
        let p = st.point(at);
        let a = st.add(format!("IFCAXIS2PLACEMENT3D(#{p},$,$)"));
        let r = rel.map(|r| format!("#{r}")).unwrap_or_else(|| "$".into());
        st.add(format!("IFCLOCALPLACEMENT({r},#{a})"))
    };
    let site_plc = plc(&mut st, None, [0.0; 3]);
    let site = st.add(format!(
        "IFCSITE({},$,'Site',$,$,#{site_plc},$,$,.ELEMENT.,$,$,$,$,$)",
        guid()
    ));
    let bldg_plc = plc(&mut st, Some(site_plc), [0.0; 3]);
    let bldg = st.add(format!(
        "IFCBUILDING({},$,'Building',$,$,#{bldg_plc},$,$,.ELEMENT.,$,$,$)",
        guid()
    ));
    st.add(format!(
        "IFCRELAGGREGATES({},$,$,$,#{project},(#{site}))",
        guid()
    ));
    st.add(format!(
        "IFCRELAGGREGATES({},$,$,$,#{site},(#{bldg}))",
        guid()
    ));

    // storeys (a default one when the model has no levels)
    let mut levels: Vec<_> = model.levels.values().collect();
    levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
    let mut storeys: BTreeMap<Option<core_bim::Id>, (usize, usize)> = BTreeMap::new();
    if levels.is_empty() {
        let p = plc(&mut st, Some(bldg_plc), [0.0; 3]);
        let s = st.add(format!(
            "IFCBUILDINGSTOREY({},$,'Level 0',$,$,#{p},$,$,.ELEMENT.,0.)",
            guid()
        ));
        storeys.insert(None, (s, p));
    }
    for l in &levels {
        let p = plc(&mut st, Some(bldg_plc), [0.0, 0.0, l.elevation]);
        let s = st.add(format!(
            "IFCBUILDINGSTOREY({},$,{},$,$,#{p},$,$,.ELEMENT.,{})",
            guid(),
            step_str(&l.name),
            real(l.elevation)
        ));
        storeys.insert(Some(l.id), (s, p));
    }
    let storey_ids: Vec<String> = storeys.values().map(|(s, _)| format!("#{s}")).collect();
    st.add(format!(
        "IFCRELAGGREGATES({},$,$,$,#{bldg},({}))",
        guid(),
        storey_ids.join(",")
    ));
    let first_storey = *storeys.values().next().expect("at least one storey");

    // members
    let mut contained: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut by_material: BTreeMap<(String, &'static str), Vec<usize>> = BTreeMap::new();
    let mut psets = vec![];
    let mut hosts: Vec<(usize, usize, &Element, Option<crate::bars::Frame>)> = vec![];
    // each member's IFC entity, for the holes and cuts that void it
    let mut member_ids: BTreeMap<uuid::Uuid, usize> = BTreeMap::new();
    for e in model.elements.values() {
        let (Some(axis), Some(kind)) = (e.axis(), e.member_kind()) else {
            continue;
        };
        let Some((d, b, web)) = section_dims(e) else {
            continue;
        };
        let (a, bpt) = (p3(&axis.start), p3(&axis.end));
        let l = len(sub(bpt, a));
        if l < 1e-6 {
            continue;
        }
        let (u, _h, w) = section_axes(a, bpt, e.rotation());
        // profile X = section width, profile Y = depth: RefDirection = −w gives Y = u × (−w) = h
        let ref_dir = [-w[0], -w[1], -w[2]];
        let section = e.section().map(|s| s.to_string()).unwrap_or_default();
        let props = DomainResolver.resolve(e).ok().map(|p| p.section);
        let shape = props.map(|p| p.shape).unwrap_or_default();
        let wall = props.and_then(|p| steel_domain::shape::wall_thickness(&p));
        let channel = props.and_then(|p| p.channel);
        let round_bar = matches!(
            e.section(),
            Some(SectionRef::Parametric(
                core_bim::ParametricSection::RoundBar { .. }
            ))
        );
        let profile = match (e.material.family, web, e.section()) {
            (MaterialFamily::Steel, _, _)
                if shape == core_bim::ShapeClass::Rhs && wall.is_some() =>
            {
                st.add(format!(
                    "IFCRECTANGLEHOLLOWPROFILEDEF(.AREA.,{},$,{},{},{},$,$)",
                    step_str(&section),
                    real(b),
                    real(d),
                    real(wall.unwrap_or_default())
                ))
            }
            (MaterialFamily::Steel, _, _)
                if shape == core_bim::ShapeClass::Chs && wall.is_some() =>
            {
                st.add(format!(
                    "IFCCIRCLEHOLLOWPROFILEDEF(.AREA.,{},$,{},{})",
                    step_str(&section),
                    real(d / 2.0),
                    real(wall.unwrap_or_default())
                ))
            }
            (MaterialFamily::Steel, _, _) if channel.is_some() => {
                // IFC puts the web of a channel at −X; here it is at +X (X = −w): half a turn
                let c = channel.unwrap_or_default();
                let t = props.and_then(|p| p.web_thickness).unwrap_or_default();
                let zero = st.add("IFCCARTESIANPOINT((0.,0.))");
                let back = st.add("IFCDIRECTION((-1.,0.))");
                let pos = st.add(format!("IFCAXIS2PLACEMENT2D(#{zero},#{back})"));
                if c.lip > 0.0 {
                    st.add(format!(
                        "IFCCSHAPEPROFILEDEF(.AREA.,{},#{pos},{},{},{},{},{})",
                        step_str(&section),
                        real(d),
                        real(b),
                        real(t),
                        real(c.lip),
                        real(c.corner_radius)
                    ))
                } else {
                    st.add(format!(
                        "IFCUSHAPEPROFILEDEF(.AREA.,{},#{pos},{},{},{},{},{},$,$)",
                        step_str(&section),
                        real(d),
                        real(b),
                        real(t),
                        real(t),
                        real(c.corner_radius)
                    ))
                }
            }
            (MaterialFamily::Steel, _, _) if round_bar => st.add(format!(
                "IFCCIRCLEPROFILEDEF(.AREA.,{},$,{})",
                step_str(&section),
                real(d / 2.0)
            )),
            (MaterialFamily::Steel, Some((tw, tf)), _) => st.add(format!(
                "IFCISHAPEPROFILEDEF(.AREA.,{},$,{},{},{},{},$,$,$)",
                step_str(&section),
                real(b),
                real(d),
                real(tw),
                real(tf)
            )),
            (_, _, Some(SectionRef::Rectangular { b: rb, h: rh })) => st.add(format!(
                "IFCRECTANGLEPROFILEDEF(.AREA.,{},$,{},{})",
                step_str(&section),
                real(*rb),
                real(*rh)
            )),
            _ => st.add(format!(
                "IFCRECTANGLEPROFILEDEF(.AREA.,{},$,{},{})",
                step_str(&section),
                real(b),
                real(d)
            )),
        };
        let solid_pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
        let solid = st.add(format!(
            "IFCEXTRUDEDAREASOLID(#{profile},#{solid_pos},#{z},{})",
            real(l)
        ));
        let rep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',(#{solid}))"
        ));
        let p0 = st.point([0.0; 3]);
        let p1 = st.point([0.0, 0.0, l]);
        let axis_line = st.add(format!("IFCPOLYLINE((#{p0},#{p1}))"));
        let axis_rep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{axis_ctx},'Axis','Curve3D',(#{axis_line}))"
        ));
        let shape = st.add(format!(
            "IFCPRODUCTDEFINITIONSHAPE($,$,(#{axis_rep},#{rep}))"
        ));
        // placement relative to the storey: local origin at the member's start
        let (storey, storey_plc) = storeys.get(&e.level).copied().unwrap_or(first_storey);
        let elev = levels
            .iter()
            .find(|lv| Some(lv.id) == e.level)
            .map(|lv| lv.elevation)
            .unwrap_or(0.0);
        let loc = st.point([
            a[0],
            a[1],
            a[2] - if storeys.contains_key(&e.level) && e.level.is_some() {
                elev
            } else {
                0.0
            },
        ]);
        let ax = st.dir(u);
        let rd = st.dir(ref_dir);
        let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},#{ax},#{rd})"));
        let rel = if e.level.is_some() && storeys.contains_key(&e.level) {
            storey_plc
        } else {
            first_storey.1
        };
        let placement = st.add(format!("IFCLOCALPLACEMENT(#{rel},#{a3})"));
        let (entity, ptype) = match kind {
            MemberKind::Beam => ("IFCBEAM", ".BEAM."),
            MemberKind::Column => ("IFCCOLUMN", ".COLUMN."),
            MemberKind::Brace => ("IFCMEMBER", ".BRACE."),
            MemberKind::Wall => ("IFCWALL", ".SOLIDWALL."),
        };
        let guid_e = step_str(&ifc_guid(e.id.0));
        let id = st.add(format!(
            "{entity}({guid_e},$,{},$,{},#{placement},#{shape},{},{ptype})",
            step_str(&e.label()),
            step_str(&section),
            step_str(&e.label())
        ));
        contained
            .entry(if storeys.contains_key(&e.level) {
                storey
            } else {
                first_storey.0
            })
            .or_default()
            .push(id);
        let family = match e.material.family {
            MaterialFamily::Steel => "steel",
            MaterialFamily::Concrete => "concrete",
        };
        by_material
            .entry((e.material.grade.clone(), family))
            .or_default()
            .push(id);
        if e.material.family == MaterialFamily::Concrete {
            hosts.push((id, placement, e, None));
        }
        member_ids.insert(e.id.0, id);
        psets.push((id, e.label(), section, e.rotation()));
    }
    // footings, strip footings, pile caps and piles: a profile extruded upwards from their
    // bottom (a pile from its toe to its head)
    for e in model.elements.values() {
        use core_bim::ElementKind as K;
        // (profile, bottom centre, direction of the profile's X, height, entity, type, label)
        let (profile, bottom, ref_dir, h, entity, ptype, desc) = match &e.kind {
            K::Footing { position, b, l, h } | K::PileCap { position, b, l, h } => {
                let cap = matches!(e.kind, K::PileCap { .. });
                (
                    st.add(format!(
                        "IFCRECTANGLEPROFILEDEF(.AREA.,{},$,{},{})",
                        step_str(&e.label()),
                        real(*b),
                        real(*l)
                    )),
                    [position.x, position.y, position.z - h],
                    None,
                    *h,
                    "IFCFOOTING",
                    if cap { ".PILE_CAP." } else { ".PAD_FOOTING." },
                    format!("{} {b}x{l}x{h}", if cap { "pile cap" } else { "footing" }),
                )
            }
            K::StripFooting { axis, b, h } => {
                let (a, c) = (axis.start, axis.end);
                let len = axis.length();
                if len < 1e-9 {
                    continue;
                }
                (
                    st.add(format!(
                        "IFCRECTANGLEPROFILEDEF(.AREA.,{},$,{},{})",
                        step_str(&e.label()),
                        real(len),
                        real(*b)
                    )),
                    [(a.x + c.x) / 2.0, (a.y + c.y) / 2.0, a.z - h],
                    Some([(c.x - a.x) / len, (c.y - a.y) / len, 0.0]),
                    *h,
                    "IFCFOOTING",
                    ".STRIP_FOOTING.",
                    format!("strip footing {len:.3}x{b}x{h}"),
                )
            }
            K::Pile {
                position,
                diameter,
                length,
            } => (
                st.add(format!(
                    "IFCCIRCLEPROFILEDEF(.AREA.,{},$,{})",
                    step_str(&e.label()),
                    real(diameter / 2.0)
                )),
                [position.x, position.y, position.z - length],
                None,
                *length,
                "IFCPILE",
                ".NOTDEFINED.",
                format!("pile d{diameter} L{length}"),
            ),
            _ => continue,
        };
        let solid_pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
        let solid = st.add(format!(
            "IFCEXTRUDEDAREASOLID(#{profile},#{solid_pos},#{z},{})",
            real(h)
        ));
        let rep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',(#{solid}))"
        ));
        let shape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
        let in_storey = e.level.is_some() && storeys.contains_key(&e.level);
        let (storey, storey_plc) = if in_storey {
            storeys[&e.level]
        } else {
            first_storey
        };
        let elev = levels
            .iter()
            .find(|lv| Some(lv.id) == e.level)
            .map(|lv| lv.elevation)
            .unwrap_or(0.0);
        let loc = st.point([
            bottom[0],
            bottom[1],
            bottom[2] - if in_storey { elev } else { 0.0 },
        ]);
        let a3 = match ref_dir {
            Some(d) => {
                let rd = st.dir(d);
                st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},#{z},#{rd})"))
            }
            None => st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},$,$)")),
        };
        let placement = st.add(format!("IFCLOCALPLACEMENT(#{storey_plc},#{a3})"));
        let guid_e = step_str(&ifc_guid(e.id.0));
        // IfcPile has a tenth attribute (ConstructionType, deprecated)
        let tail = if entity == "IFCPILE" { ",$" } else { "" };
        let id = st.add(format!(
            "{entity}({guid_e},$,{},$,$,#{placement},#{shape},{},{ptype}{tail})",
            step_str(&e.label()),
            step_str(&e.label())
        ));
        contained.entry(storey).or_default().push(id);
        by_material
            .entry((e.material.grade.clone(), "concrete"))
            .or_default()
            .push(id);
        psets.push((id, e.label(), desc, 0.0));
        let x = ref_dir.unwrap_or([1.0, 0.0, 0.0]);
        hosts.push((
            id,
            placement,
            e,
            Some(crate::bars::Frame {
                o: bottom,
                x,
                y: [-x[1], x[0], 0.0],
                z: [0.0, 0.0, 1.0],
            }),
        ));
    }
    // slabs: the outline extruded upwards by the thickness from the slab's soffit
    for e in model.elements.values() {
        let core_bim::ElementKind::Slab { outline, thickness } = &e.kind else {
            continue;
        };
        if outline.len() < 3 {
            continue;
        }
        let mut pts: Vec<String> = outline
            .iter()
            .map(|p| {
                format!(
                    "#{}",
                    st.add(format!("IFCCARTESIANPOINT(({},{}))", real(p.x), real(p.y)))
                )
            })
            .collect();
        pts.push(pts[0].clone());
        let poly = st.add(format!("IFCPOLYLINE(({}))", pts.join(",")));
        let profile = st.add(format!(
            "IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,{},#{poly})",
            step_str(&e.label())
        ));
        let solid_pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
        let solid = st.add(format!(
            "IFCEXTRUDEDAREASOLID(#{profile},#{solid_pos},#{z},{})",
            real(*thickness)
        ));
        let rep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',(#{solid}))"
        ));
        let shape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
        let in_storey = e.level.is_some() && storeys.contains_key(&e.level);
        let (storey, storey_plc) = if in_storey {
            storeys[&e.level]
        } else {
            first_storey
        };
        let elev = levels
            .iter()
            .find(|lv| Some(lv.id) == e.level)
            .map(|lv| lv.elevation)
            .unwrap_or(0.0);
        let top = outline[0].z - if in_storey { elev } else { 0.0 };
        let loc = st.point([0.0, 0.0, top - thickness]);
        let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},$,$)"));
        let placement = st.add(format!("IFCLOCALPLACEMENT(#{storey_plc},#{a3})"));
        let guid_e = step_str(&ifc_guid(e.id.0));
        let id = st.add(format!(
            "IFCSLAB({guid_e},$,{},$,$,#{placement},#{shape},{},.FLOOR.)",
            step_str(&e.label()),
            step_str(&e.label())
        ));
        contained.entry(storey).or_default().push(id);
        by_material
            .entry((e.material.grade.clone(), "concrete"))
            .or_default()
            .push(id);
        psets.push((
            id,
            e.label(),
            format!("slab {:.0} mm", thickness * 1000.0),
            0.0,
        ));
        hosts.push((
            id,
            placement,
            e,
            Some(crate::bars::Frame {
                o: [0.0, 0.0, outline[0].z - thickness],
                ..crate::bars::Frame::WORLD
            }),
        ));
    }
    // reinforcement of concrete elements: one IfcReinforcingBar per bar, placed in its host and
    // aggregated to it, with the schedule's mark in Tag; one IfcReinforcingBarType per mark with
    // its shape code and dimensions; one IfcReinforcingMesh per sheet of welded mesh, its wires
    // as swept disks (RFC 0011 §9)
    let mut steel_grades: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    let marks = crate::drawings::project_marks(model);
    for (host, host_plc, e, host_frame) in &hosts {
        let mut parts = vec![];
        let eb = crate::bars::element_bars(model, e);
        // from the bars' frame to the host's placement (a member's bars are in its own)
        let at = |p: V3| -> V3 {
            match host_frame {
                Some(f) => f.to_local(eb.frame.to_world(p)),
                None => p,
            }
        };
        let along = |v: V3| -> V3 {
            match host_frame {
                Some(f) => f.dir_to_local(eb.frame.dir_to_world(v)),
                None => v,
            }
        };
        for (i, g) in eb.groups.iter().enumerate() {
            let mark = marks
                .get(&e.id)
                .and_then(|m| m.get(i).cloned())
                .unwrap_or_else(|| format!("N{}", i + 1));
            let m = crate::drawings::BarMark::of(e.label(), mark, g);
            let c = Centreline::of(&g.bar);
            let pts: Vec<String> = c
                .points
                .iter()
                .map(|p| at(*p))
                .map(|p| format!("({},{},{})", real(p[0]), real(p[1]), real(p[2])))
                .collect();
            let list = st.add(format!("IFCCARTESIANPOINTLIST3D(({}))", pts.join(",")));
            let segs: Vec<String> = c
                .segments
                .iter()
                .map(|s| {
                    let ix: Vec<String> = s.iter().map(|i| i.to_string()).collect();
                    let kind = if s.len() == 3 { "ARC" } else { "LINE" };
                    format!("IFC{kind}INDEX(({}))", ix.join(","))
                })
                .collect();
            let curve = st.add(format!(
                "IFCINDEXEDPOLYCURVE(#{list},({}),.F.)",
                segs.join(",")
            ));
            let solid = st.add(format!(
                "IFCSWEPTDISKSOLID(#{curve},{},$,$,$)",
                real(m.diameter / 2.0)
            ));
            let ptype = match m.shape.as_str() {
                "stirrup" => ".SHEAR.",
                "tie" => ".LIGATURE.",
                _ => ".MAIN.",
            };
            let surface = match concrete_domain::rebar::grade(&m.grade).map(|g| g.surface) {
                Some(concrete_domain::rebar::Surface::Plain) => ".PLAIN.",
                _ => ".TEXTURED.",
            };
            let name = step_str(&format!("{} {}", e.label(), m.mark));
            // 6 significant digits whatever the diameter (ϕ5 is 1.96350E-5 m²)
            let area = format!(
                "{:.5E}",
                std::f64::consts::PI * m.diameter * m.diameter / 4.0
            );
            let params: Vec<String> = m
                .dims
                .iter()
                .map(|d| format!("IFCLENGTHMEASURE({})", real(*d)))
                .collect();
            let bar_type = st.add(format!(
                "IFCREINFORCINGBARTYPE({},$,{},$,$,$,$,{},$,{ptype},{},{},{},{surface},{},({}))",
                guid(),
                name,
                step_str(&m.mark),
                real(m.diameter),
                area,
                real(m.length),
                step_str(&m.shape_code),
                params.join(",")
            ));
            let mut these = vec![];
            for o in &g.offsets {
                let loc = st.point(along(*o));
                let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},$,$)"));
                let plc = st.add(format!("IFCLOCALPLACEMENT(#{host_plc},#{a3})"));
                // a representation belongs to one product shape (IFC4 WR21): the swept solid
                // is shared, its representation is not
                let rep = st.add(format!(
                    "IFCSHAPEREPRESENTATION(#{body},'Body','AdvancedSweptSolid',(#{solid}))"
                ));
                let shape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
                these.push(st.add(format!(
                    "IFCREINFORCINGBAR({},$,{},$,{},#{plc},#{shape},{},{},{},{},{},{ptype},{surface})",
                    guid(),
                    name,
                    step_str(&m.role),
                    step_str(&m.mark),
                    step_str(&m.grade),
                    real(m.diameter),
                    area,
                    real(m.length),
                )));
            }
            let list: Vec<String> = these.iter().map(|i| format!("#{i}")).collect();
            st.add(format!(
                "IFCRELDEFINESBYTYPE({},$,$,$,({}),#{bar_type})",
                guid(),
                list.join(",")
            ));
            steel_grades
                .entry(m.grade.clone())
                .or_default()
                .extend(&these);
            parts.extend(these);
        }
        for (i, sh) in eb.sheets.iter().enumerate() {
            let Some((series, mesh)) = concrete_domain::mesh::find(&sh.mesh) else {
                continue;
            };
            let disks: Vec<String> = sh
                .wires
                .iter()
                .map(|w| {
                    let (a, b) = (st.point(at(w.from)), st.point(at(w.to)));
                    let line = st.add(format!("IFCPOLYLINE((#{a},#{b}))"));
                    format!(
                        "#{}",
                        st.add(format!(
                            "IFCSWEPTDISKSOLID(#{line},{},$,$,$)",
                            real(w.diameter / 2.0)
                        ))
                    )
                })
                .collect();
            let rep = st.add(format!(
                "IFCSHAPEREPRESENTATION(#{body},'Body','AdvancedSweptSolid',({}))",
                disks.join(",")
            ));
            let shape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
            let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
            let plc = st.add(format!("IFCLOCALPLACEMENT(#{host_plc},#{a3})"));
            let area = |d: f64| format!("{:.5E}", std::f64::consts::PI * d * d / 4.0);
            let (dl, dc) = (mesh.long.diameter * 1e-3, mesh.cross.diameter * 1e-3);
            let id = st.add(format!(
                "IFCREINFORCINGMESH({},$,{},$,{},#{plc},#{shape},{},{},{},{},{},{},{},{},{},{},.NOTDEFINED.)",
                guid(),
                step_str(&format!("{} M{}", e.label(), i + 1)),
                step_str(&sh.role),
                step_str(&format!("{} ({})", sh.mesh, series.id)),
                step_str(&sh.grade),
                real(sh.length),
                real(sh.width),
                real(dl),
                real(dc),
                area(dl),
                area(dc),
                real(mesh.long.spacing * 1e-3),
                real(mesh.cross.spacing * 1e-3),
            ));
            steel_grades.entry(sh.grade.clone()).or_default().push(id);
            parts.push(id);
        }
        if parts.is_empty() {
            continue;
        }
        let list: Vec<String> = parts.iter().map(|i| format!("#{i}")).collect();
        st.add(format!(
            "IFCRELAGGREGATES({},$,$,$,#{host},({}))",
            guid(),
            list.join(",")
        ));
    }
    for (grade, parts) in steel_grades {
        by_material
            .entry((grade, "steel"))
            .or_default()
            .extend(parts);
    }
    // steel plates: the outline in the plate's plane (x along the first edge, z the normal),
    // extruded along the normal by the thickness
    for e in model.elements.values() {
        let core_bim::ElementKind::Plate { outline, thickness } = &e.kind else {
            continue;
        };
        if outline.len() < 3 {
            continue;
        }
        let pts3: Vec<V3> = outline.iter().map(p3).collect();
        let mut nv = [0.0; 3];
        for i in 0..pts3.len() {
            let (pa, pb) = (pts3[i], pts3[(i + 1) % pts3.len()]);
            nv[0] += (pa[1] - pb[1]) * (pa[2] + pb[2]);
            nv[1] += (pa[2] - pb[2]) * (pa[0] + pb[0]);
            nv[2] += (pa[0] - pb[0]) * (pa[1] + pb[1]);
        }
        if len(nv) < 1e-9 || len(sub(pts3[1], pts3[0])) < 1e-9 {
            continue;
        }
        let n = unit(nv);
        let u = unit(sub(pts3[1], pts3[0]));
        let v = cross(n, u);
        let dot = |a: V3, b: V3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let mut pts: Vec<String> = pts3
            .iter()
            .map(|p| {
                let r = sub(*p, pts3[0]);
                format!(
                    "#{}",
                    st.add(format!(
                        "IFCCARTESIANPOINT(({},{}))",
                        real(dot(r, u)),
                        real(dot(r, v))
                    ))
                )
            })
            .collect();
        pts.push(pts[0].clone());
        let poly = st.add(format!("IFCPOLYLINE(({}))", pts.join(",")));
        let profile = st.add(format!(
            "IFCARBITRARYCLOSEDPROFILEDEF(.AREA.,{},#{poly})",
            step_str(&e.label())
        ));
        let solid_pos = st.add(format!("IFCAXIS2PLACEMENT3D(#{origin},$,$)"));
        let solid = st.add(format!(
            "IFCEXTRUDEDAREASOLID(#{profile},#{solid_pos},#{z},{})",
            real(*thickness)
        ));
        let rep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{body},'Body','SweptSolid',(#{solid}))"
        ));
        let shape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{rep}))"));
        let in_storey = e.level.is_some() && storeys.contains_key(&e.level);
        let (storey, storey_plc) = if in_storey {
            storeys[&e.level]
        } else {
            first_storey
        };
        let elev = levels
            .iter()
            .find(|lv| Some(lv.id) == e.level)
            .map(|lv| lv.elevation)
            .unwrap_or(0.0);
        let p0 = pts3[0];
        let loc = st.point([p0[0], p0[1], p0[2] - if in_storey { elev } else { 0.0 }]);
        let ax = st.dir(n);
        let rd = st.dir(u);
        let a3 = st.add(format!("IFCAXIS2PLACEMENT3D(#{loc},#{ax},#{rd})"));
        let placement = st.add(format!("IFCLOCALPLACEMENT(#{storey_plc},#{a3})"));
        let guid_e = step_str(&ifc_guid(e.id.0));
        let name = crate::bom::plate_name(model, *thickness);
        let id = st.add(format!(
            "IFCPLATE({guid_e},$,{},$,{},#{placement},#{shape},{},.SHEET.)",
            step_str(&e.label()),
            step_str(&name),
            step_str(&e.label())
        ));
        contained.entry(storey).or_default().push(id);
        by_material
            .entry((e.material.grade.clone(), "steel"))
            .or_default()
            .push(id);
        psets.push((id, e.label(), name, 0.0));
    }
    connections_ifc(
        &mut st,
        model,
        &ConnectionCtx {
            body,
            storeys: &storeys,
            first_storey,
            levels: &levels,
            member_ids: &member_ids,
        },
        &mut contained,
        &mut by_material,
    );
    for (storey, items) in &contained {
        let list: Vec<String> = items.iter().map(|i| format!("#{i}")).collect();
        st.add(format!(
            "IFCRELCONTAINEDINSPATIALSTRUCTURE({},$,$,$,({}),#{storey})",
            guid(),
            list.join(",")
        ));
    }
    for ((grade, family), items) in &by_material {
        let m = st.add(format!("IFCMATERIAL({},$,'{family}')", step_str(grade)));
        let list: Vec<String> = items.iter().map(|i| format!("#{i}")).collect();
        st.add(format!(
            "IFCRELASSOCIATESMATERIAL({},$,$,$,({}),#{m})",
            guid(),
            list.join(",")
        ));
    }
    for (id, mark, section, rotation) in psets {
        let p1 = st.add(format!(
            "IFCPROPERTYSINGLEVALUE('Mark',$,IFCLABEL({}),$)",
            step_str(&mark)
        ));
        let p2 = st.add(format!(
            "IFCPROPERTYSINGLEVALUE('Section',$,IFCLABEL({}),$)",
            step_str(&section)
        ));
        let p3_ = st.add(format!(
            "IFCPROPERTYSINGLEVALUE('Rotation',$,IFCPLANEANGLEMEASURE({}),$)",
            real(rotation.to_radians())
        ));
        let ps = st.add(format!(
            "IFCPROPERTYSET({},$,'StructureCraft',$,(#{p1},#{p2},#{p3_}))",
            guid()
        ));
        st.add(format!(
            "IFCRELDEFINESBYPROPERTIES({},$,$,$,(#{id}),#{ps})",
            guid()
        ));
    }

    // structural grid
    if !model.grids.is_empty() {
        let mut ax_lists: [Vec<String>; 2] = [vec![], vec![]];
        let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
        // free lines and arcs are not IFC grid axes here: only the orthogonal grid is written
        for g in model.grids.values().filter(|g| g.shape.is_none()) {
            let i = match g.direction {
                GridDirection::X => 0,
                GridDirection::Y => 1,
            };
            lo[i] = lo[i].min(g.offset);
            hi[i] = hi[i].max(g.offset);
        }
        for i in 0..2 {
            if lo[i] > hi[i] {
                lo[i] = 0.0;
                hi[i] = 0.0;
            }
        }
        for dir in [GridDirection::X, GridDirection::Y] {
            for g in model.grid_lines(dir) {
                let (pa, pb) = match dir {
                    GridDirection::X => ([g.offset, lo[1] - 2.0], [g.offset, hi[1] + 2.0]),
                    GridDirection::Y => ([lo[0] - 2.0, g.offset], [hi[0] + 2.0, g.offset]),
                };
                let a = st.add(format!(
                    "IFCCARTESIANPOINT(({},{}))",
                    real(pa[0]),
                    real(pa[1])
                ));
                let b = st.add(format!(
                    "IFCCARTESIANPOINT(({},{}))",
                    real(pb[0]),
                    real(pb[1])
                ));
                let line = st.add(format!("IFCPOLYLINE((#{a},#{b}))"));
                let gx = st.add(format!("IFCGRIDAXIS({},#{line},.T.)", step_str(&g.name)));
                ax_lists[if dir == GridDirection::X { 0 } else { 1 }].push(format!("#{gx}"));
            }
        }
        let gp = plc(&mut st, Some(first_storey.1), [0.0; 3]);
        let axes_all: Vec<String> = ax_lists.iter().flatten().cloned().collect();
        let gcurves = st.add(format!("IFCGEOMETRICCURVESET(({}))", {
            // the axes' curves, for viewers that draw the grid
            axes_all
                .iter()
                .map(|a| a.replace('#', ""))
                .filter_map(|i| i.parse::<usize>().ok())
                .map(|i| {
                    // IfcGridAxis(name, curve, sense): the curve is the entity just before
                    format!("#{}", i - 1)
                })
                .collect::<Vec<_>>()
                .join(",")
        }));
        let grep = st.add(format!(
            "IFCSHAPEREPRESENTATION(#{axis_ctx},'FootPrint','GeometricCurveSet',(#{gcurves}))"
        ));
        let gshape = st.add(format!("IFCPRODUCTDEFINITIONSHAPE($,$,(#{grep}))"));
        let u = if ax_lists[0].is_empty() {
            "$".to_string()
        } else {
            format!("({})", ax_lists[0].join(","))
        };
        let v = if ax_lists[1].is_empty() {
            "$".to_string()
        } else {
            format!("({})", ax_lists[1].join(","))
        };
        if !ax_lists[0].is_empty() && !ax_lists[1].is_empty() {
            let grid = st.add(format!(
                "IFCGRID({},$,'Grid',$,$,#{gp},#{gshape},{u},{v},$,$)",
                guid()
            ));
            st.add(format!(
                "IFCRELCONTAINEDINSPATIALSTRUCTURE({},$,$,$,(#{grid}),#{})",
                guid(),
                first_storey.0
            ));
        }
    }

    let mut out = String::new();
    out += "ISO-10303-21;\nHEADER;\n";
    out += "FILE_DESCRIPTION(('ViewDefinition [DesignTransferView]'),'2;1');\n";
    let _ = writeln!(
        out,
        "FILE_NAME({},'',(''),(''),{},{},'');",
        step_str(&format!("{}.ifc", model.info.name)),
        step_str(generator),
        step_str(generator)
    );
    out += "FILE_SCHEMA(('IFC4'));\nENDSEC;\nDATA;\n";
    for (i, l) in st.lines.iter().enumerate() {
        let _ = writeln!(out, "#{}={};", i + 1, l);
    }
    out += "ENDSEC;\nEND-ISO-10303-21;\n";
    out
}

// ---------------------------------------------------------------------------------- DXF

/// The plane of the 2D view being written.
#[derive(Debug, Clone, Copy, PartialEq)]
enum DxfView {
    /// Plan at an elevation (m).
    Plan(f64),
    /// Elevation along a grid line.
    Elevation(GridDirection, f64),
}

/// A view written as DXF.
#[derive(Debug, Clone, PartialEq)]
pub struct DxfExport {
    pub text: String,
    /// Annotations in it that no longer hold on to what they were made on (RFC 0016 §2).
    pub loose: usize,
}

/// A plan or an elevation as an R12 ASCII DXF (metres), layers GRID, LEVELS, MEMBERS, COLUMNS
/// and TEXT, and DIMENSIONS, NOTES and TAGS when the view has annotations. `fmt` writes the
/// dimensions. Fails when the view's level or grid line does not exist, or the line is a free
/// one.
pub fn dxf(model: &Model, view_ref: ViewRef, fmt: &Formatter) -> Result<DxfExport, String> {
    let v = view_drawing(model, view_ref, fmt, None)?;
    Ok(DxfExport {
        text: v.drawing.dxf(Units::Metres),
        loose: v.loose,
    })
}

/// A view as a drawing, in metres.
#[derive(Debug, Clone, PartialEq)]
pub struct ViewDrawing {
    pub drawing: Drawing,
    /// As in [`DxfExport`].
    pub loose: usize,
}

/// The drawing of a plan or an elevation. With `sheet`, the denominator of the scale at which
/// it is placed on a sheet (RFC 0017), its labels, bubbles and annotations are sized for that
/// scale, and the slabs, roofs, plates and foundations the view shows are outlined too, which
/// the DXF of a single view leaves out.
pub fn view_drawing(
    model: &Model,
    view_ref: ViewRef,
    fmt: &Formatter,
    sheet: Option<u32>,
) -> Result<ViewDrawing, String> {
    let scale = sheet.unwrap_or_else(|| model.view_scale(view_ref));
    // the labels' sizes in metres are those of a drawing at 1:50
    let k = sheet.map_or(1.0, |n| f64::from(n) / 50.0);
    let view = match ViewPlane::of(model, view_ref) {
        Some(ViewPlane::Plan { z }) => DxfView::Plan(z),
        Some(ViewPlane::Elevation { direction, offset }) => DxfView::Elevation(direction, offset),
        None => return Err("the view's level or orthogonal grid line does not exist".into()),
    };
    let value = |v: f64| fmt.quantity(Quantity::Length, v);
    let mut loose = 0;
    let mut drawn = vec![];
    for a in model.annotations_in(view_ref) {
        let Some(l) = layout(model, a, scale, &value) else {
            continue;
        };
        loose += usize::from(a.state(model) == AnnotationState::Loose);
        let layer = match a.kind {
            AnnotationKind::Dimension { .. } => "DIMENSIONS",
            AnnotationKind::Text { .. } => "NOTES",
            AnnotationKind::Tag { .. } => "TAGS",
        };
        drawn.push((layer, l));
    }
    // an element with a tag has no automatic label
    let tagged = model.tagged_in(view_ref);
    let mut layers = vec![
        ("GRID", 5),
        ("LEVELS", 3),
        ("MEMBERS", 7),
        ("COLUMNS", 1),
        ("TEXT", 2),
    ];
    if sheet.is_some() {
        layers.extend([("SLABS", 4), ("FOUNDATIONS", 8)]);
    }
    if !drawn.is_empty() {
        layers.extend([("DIMENSIONS", 6), ("NOTES", 4), ("TAGS", 2)]);
    }

    let mut d = Drawing::new(&layers);
    d.layers[0].dashed = true;

    let tol = 0.02;
    let to_view = |p: V3| -> [f64; 2] {
        match view {
            DxfView::Plan(_) => [p[0], p[1]],
            DxfView::Elevation(GridDirection::X, _) => [p[1], p[2]],
            DxfView::Elevation(GridDirection::Y, _) => [p[0], p[2]],
        }
    };
    let in_view = |p: V3| -> bool {
        match view {
            DxfView::Plan(z) => (p[2] - z).abs() < tol,
            DxfView::Elevation(GridDirection::X, o) => (p[0] - o).abs() < tol,
            DxfView::Elevation(GridDirection::Y, o) => (p[1] - o).abs() < tol,
        }
    };
    let normal: V3 = match view {
        DxfView::Plan(_) => [0.0, 0.0, 1.0],
        DxfView::Elevation(GridDirection::X, _) => [1.0, 0.0, 0.0],
        DxfView::Elevation(GridDirection::Y, _) => [0.0, 1.0, 0.0],
    };
    let bounds = |pts: &[[f64; 2]]| {
        pts.iter()
            .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
                (
                    [lo[0].min(p[0]), lo[1].min(p[1])],
                    [hi[0].max(p[0]), hi[1].max(p[1])],
                )
            })
    };
    let mut pts: Vec<[f64; 2]> = model
        .elements
        .values()
        .filter_map(|e| e.axis())
        .flat_map(|a| [to_view(p3(&a.start)), to_view(p3(&a.end))])
        .collect();
    let (elo, ehi) = bounds(&pts);
    for g in model.grids.values().filter(|g| g.shape.is_none()) {
        let v = match (view, g.direction) {
            (DxfView::Plan(_), GridDirection::X) => [g.offset, elo[1].min(ehi[1])],
            (DxfView::Plan(_), GridDirection::Y) => [elo[0].min(ehi[0]), g.offset],
            (DxfView::Elevation(GridDirection::X, _), GridDirection::Y) => [g.offset, 0.0],
            (DxfView::Elevation(GridDirection::Y, _), GridDirection::X) => [g.offset, 0.0],
            _ => continue,
        };
        pts.push(v);
    }
    let (mut lo, mut hi) = bounds(&pts);
    if lo[0] > hi[0] {
        (lo, hi) = ([-5.0, -5.0], [5.0, 5.0]);
    }
    let m = 1.5;
    let r = 0.3 * k;

    // free grid lines and arcs (plans): their polyline, a bubble at the end
    if matches!(view, DxfView::Plan(_)) {
        for g in model.grids.values().filter(|g| g.shape.is_some()) {
            let Some(pts) = g.curve().points() else {
                continue;
            };
            for w in pts.windows(2) {
                d.line("GRID", w[0], w[1]);
            }
            let (end, prev) = (pts[pts.len() - 1], pts[pts.len() - 2]);
            let dir = unit([end[0] - prev[0], end[1] - prev[1], 0.0]);
            let c = [end[0] + dir[0] * r, end[1] + dir[1] * r];
            d.circle("GRID", c, r);
            d.text("TEXT", c, r * 0.9, &g.name, true);
        }
    }
    // grid lines with bubbles
    for g in model.grids.values().filter(|g| g.shape.is_none()) {
        let (a, b) = match (view, g.direction) {
            (DxfView::Plan(_), GridDirection::X) => ([g.offset, lo[1] - m], [g.offset, hi[1] + m]),
            (DxfView::Plan(_), GridDirection::Y) => ([lo[0] - m, g.offset], [hi[0] + m, g.offset]),
            (DxfView::Elevation(GridDirection::X, _), GridDirection::Y)
            | (DxfView::Elevation(GridDirection::Y, _), GridDirection::X) => {
                ([g.offset, lo[1] - m / 2.0], [g.offset, hi[1] + m])
            }
            _ => continue,
        };
        d.line("GRID", a, b);
        for (end, other) in [(b, a), (a, b)] {
            let dir = unit([end[0] - other[0], end[1] - other[1], 0.0]);
            let c = [end[0] + dir[0] * r, end[1] + dir[1] * r];
            d.circle("GRID", c, r);
            d.text("TEXT", c, r * 0.9, &g.name, true);
            if matches!(view, DxfView::Elevation(..)) {
                break;
            }
        }
    }
    // level lines in elevations
    if matches!(view, DxfView::Elevation(..)) {
        for l in model.levels.values() {
            d.line("LEVELS", [lo[0] - m, l.elevation], [hi[0] + m, l.elevation]);
            d.text(
                "TEXT",
                [lo[0] - m, l.elevation + 0.1 * k],
                0.2 * k,
                &format!("{} {:+.3}", l.name, l.elevation),
                false,
            );
        }
    }
    if sheet.is_some() {
        for e in model.elements.values() {
            // where its tag would go: none for what the view does not show
            if let Some(at) = tag_point(model, view_ref, e) {
                areas(
                    &mut d,
                    e,
                    &|p| to_view(p3(p)),
                    at,
                    !tagged.contains(&e.id),
                    k,
                );
            }
        }
    }
    // members
    for e in model.elements.values() {
        let (Some(axis), Some(kind)) = (e.axis(), e.member_kind()) else {
            continue;
        };
        let Some((depth, width, _)) = section_dims(e) else {
            continue;
        };
        let (a, b) = (p3(&axis.start), p3(&axis.end));
        let (u, h, w) = section_axes(a, b, e.rotation());
        if in_view(a) && in_view(b) {
            // band across the axis within the view plane
            let n = unit(cross(normal, u));
            let half = ((depth * (h[0] * n[0] + h[1] * n[1] + h[2] * n[2])).abs()
                + (width * (w[0] * n[0] + w[1] * n[1] + w[2] * n[2])).abs())
                / 2.0;
            let off = [n[0] * half, n[1] * half, n[2] * half];
            let corners = [
                to_view([a[0] + off[0], a[1] + off[1], a[2] + off[2]]),
                to_view([b[0] + off[0], b[1] + off[1], b[2] + off[2]]),
                to_view([b[0] - off[0], b[1] - off[1], b[2] - off[2]]),
                to_view([a[0] - off[0], a[1] - off[1], a[2] - off[2]]),
            ];
            d.poly("MEMBERS", &corners);
            let mid = to_view([
                (a[0] + b[0]) / 2.0,
                (a[1] + b[1]) / 2.0,
                (a[2] + b[2]) / 2.0,
            ]);
            if tagged.contains(&e.id) {
                continue;
            }
            if sheet.is_some() {
                // along the member, clear of its edge
                let (p, q) = (to_view(a), to_view(b));
                let mut u = unit([q[0] - p[0], q[1] - p[1], 0.0]);
                if u[0] < -1e-6 || (u[0].abs() <= 1e-6 && u[1] < 0.0) {
                    u = u.map(|v| -v);
                }
                let clear = half + 0.14 * k;
                d.text_at(
                    "TEXT",
                    [mid[0] - u[1] * clear, mid[1] + u[0] * clear],
                    0.15 * k,
                    &e.label(),
                    u[1].atan2(u[0]).to_degrees(),
                    TextAlign::Centre,
                );
            } else {
                d.text(
                    "TEXT",
                    [mid[0], mid[1] + 0.15 * k],
                    0.15 * k,
                    &e.label(),
                    true,
                );
            }
        } else if let (DxfView::Plan(z), MemberKind::Column | MemberKind::Wall) = (view, kind) {
            let (zl, zh) = (a[2].min(b[2]), a[2].max(b[2]));
            if zl < z - tol && zh > z - tol {
                let c = [a[0], a[1]];
                let corner = |sh: f64, sw: f64| {
                    [
                        c[0] + h[0] * depth / 2.0 * sh + w[0] * width / 2.0 * sw,
                        c[1] + h[1] * depth / 2.0 * sh + w[1] * width / 2.0 * sw,
                    ]
                };
                let outline = [
                    corner(1.0, 1.0),
                    corner(1.0, -1.0),
                    corner(-1.0, -1.0),
                    corner(-1.0, 1.0),
                ];
                d.poly("COLUMNS", &outline);
                let label = match sheet {
                    None => [c[0] + 0.25, c[1] + 0.25],
                    // just outside the upper right corner
                    Some(_) => bounds(&outline).1.map(|v| v + 0.07 * k),
                };
                if !tagged.contains(&e.id) {
                    d.text("TEXT", label, 0.15 * k, &e.label(), false);
                }
            }
        }
    }
    for (layer, l) in drawn {
        for [a, b] in l.lines {
            d.line(layer, a, b);
        }
        for t in l.texts {
            d.text_at(layer, t.at, t.height, &t.text, t.rotation, t.align);
        }
    }
    Ok(ViewDrawing { drawing: d, loose })
}

/// The outline of a slab, roof, plate or foundation in a view, and its label.
fn areas(
    d: &mut Drawing,
    e: &Element,
    to_view: &dyn Fn(&core_bim::Point3) -> [f64; 2],
    at: [f64; 2],
    label: bool,
    k: f64,
) {
    use core_bim::{ElementKind as K, TagField};
    let box_at = |c: [f64; 2], b: f64, l: f64| {
        [
            [c[0] - b / 2.0, c[1] - l / 2.0],
            [c[0] + b / 2.0, c[1] + l / 2.0],
        ]
    };
    let layer = match &e.kind {
        K::Slab { outline, .. } | K::Roof { outline, .. } | K::Plate { outline, .. } => {
            let pts: Vec<[f64; 2]> = outline.iter().map(to_view).collect();
            d.poly("SLABS", &pts);
            "SLABS"
        }
        K::Footing { position, b, l, .. } | K::PileCap { position, b, l, .. } => {
            d.rect("FOUNDATIONS", box_at(to_view(position), *b, *l));
            "FOUNDATIONS"
        }
        K::StripFooting { axis, b, .. } => {
            let (p, q) = (to_view(&axis.start), to_view(&axis.end));
            let u = unit([q[0] - p[0], q[1] - p[1], 0.0]);
            let n = [-u[1] * b / 2.0, u[0] * b / 2.0];
            d.poly(
                "FOUNDATIONS",
                &[
                    [p[0] + n[0], p[1] + n[1]],
                    [q[0] + n[0], q[1] + n[1]],
                    [q[0] - n[0], q[1] - n[1]],
                    [p[0] - n[0], p[1] - n[1]],
                ],
            );
            "FOUNDATIONS"
        }
        K::Pile { diameter, .. } => {
            d.circle("FOUNDATIONS", at, diameter / 2.0);
            return;
        }
        K::Member { .. } | K::Connection { .. } => return,
    };
    if label {
        let lines = [TagField::Name, TagField::Section].map(|f| f.text(e));
        // under a column that stands on a foundation, whose own label is beside it
        let down = if layer == "FOUNDATIONS" { 0.4 * k } else { 0.0 };
        for (i, text) in lines.into_iter().flatten().enumerate() {
            let y = at[1] - down - 0.22 * k * i as f64;
            d.text("TEXT", [at[0], y], 0.15 * k, &text, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};

    fn model() -> Model {
        let mut s = Session::new("Pórtico 'teste'", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.extend(app_api::grid_commands("0 5 1", "0 8").unwrap());
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        s.model().clone()
    }

    #[test]
    fn guid_is_22_ifc_characters() {
        let g = ifc_guid(uuid::Uuid::from_u128(u128::MAX));
        assert_eq!(g.len(), 22);
        assert_eq!(&g[..1], "3");
        assert!(g[1..].chars().all(|c| c == '$'));
        assert_eq!(ifc_guid(uuid::Uuid::from_u128(0)), "0".repeat(22));
    }

    #[test]
    fn step_strings_escape_quotes_and_unicode() {
        assert_eq!(step_str("it's"), "'it''s'");
        assert_eq!(step_str("Pórtico"), "'P\\X2\\00F3\\X0\\rtico'");
    }

    #[test]
    fn ifc_has_every_member_and_resolvable_references() {
        let m = model();
        let text = ifc(&m, "test");
        assert!(text.starts_with("ISO-10303-21;"));
        assert_eq!(text.matches("=IFCBEAM(").count(), 2);
        assert_eq!(text.matches("=IFCCOLUMN(").count(), 4);
        assert!(text.contains("IFCGRID("));
        // every #n referenced is defined
        let defined = text.lines().filter(|l| l.starts_with('#')).count();
        for cap in text.split('#').skip(1) {
            let n: String = cap.chars().take_while(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = n.parse::<usize>() {
                assert!(n >= 1 && n <= defined, "#{n} undefined");
            }
        }
    }

    /// RFC 0010 §9: each connection is an assembly of its plates, one IfcMechanicalFastener
    /// per bolt and one IfcFastener per weld line, and voids the members with its holes.
    #[test]
    fn ifc_connections_have_fasteners_welds_and_voids() {
        let m = model();
        let (mut conns, mut bolts, mut welds, mut member_holes) = (0, 0, 0, 0);
        for c in m.elements.values() {
            if let core_bim::ElementKind::Connection { .. } = c.kind {
                let p = crate::parts3d::connection_parts(&m, c);
                if p.pieces.is_empty() {
                    continue;
                }
                conns += 1;
                bolts += p.bolts.len();
                welds += p.welds.len();
                member_holes += p.holes.iter().filter(|h| h.in_members).count();
            }
        }
        assert!(
            conns > 0 && bolts > 0 && welds > 0,
            "{conns} {bolts} {welds}"
        );
        let text = ifc(&m, "test");
        assert_eq!(text.matches("=IFCELEMENTASSEMBLY(").count(), conns);
        assert_eq!(text.matches("=IFCMECHANICALFASTENER(").count(), bolts);
        assert_eq!(text.matches("=IFCFASTENER(").count(), welds);
        assert!(text.contains(".BOLT.)") && text.contains(".WELD.)"));
        assert!(text.contains("'Pset_MechanicalFastenerBolt'"));
        // every bolt hole in a member voids at least that member
        let voids = text.matches("=IFCVOIDINGFEATURE(").count();
        assert!(
            voids >= member_holes && member_holes > 0,
            "{voids} {member_holes}"
        );
        assert_eq!(voids, text.matches("=IFCRELVOIDSELEMENT(").count());
    }

    /// The slab floor's beams, columns, slabs and footings carry bars: the IFC has one
    /// IfcReinforcingBar per bar of the schedule, tagged with the mark, aggregated to the host,
    /// in the grade.
    #[test]
    fn ifc_reinforcing_bars_match_the_bar_schedule() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        let m = s.model();
        let rows = crate::drawings::bar_schedule(m);
        assert!(rows.iter().any(|r| r.role == "bottom X"), "{rows:?}");
        assert!(rows.iter().any(|r| r.role == "stirrups"), "{rows:?}");
        assert!(rows.iter().any(|r| r.role == "ties"), "{rows:?}");
        let text = ifc(m, "test");
        let bars: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("=IFCREINFORCINGBAR("))
            .collect();
        let expected: u32 = rows.iter().map(|r| r.count).sum();
        assert_eq!(bars.len(), expected as usize);
        for r in &rows {
            let name = format!("'{} {}'", r.element, r.mark);
            let these: Vec<_> = bars.iter().filter(|l| l.contains(&name)).collect();
            // identical bars of an element (the top bars at both ends) share a mark
            let count: u32 = rows
                .iter()
                .filter(|o| o.element == r.element && o.mark == r.mark)
                .map(|o| o.count)
                .sum();
            assert_eq!(these.len(), count as usize, "{name}");
            let line = these[0];
            assert!(line.contains(&format!(",'{}','CA-50',", r.mark)), "{line}");
            assert!(line.contains(&format!(",{},", real(r.length))), "{line}");
            let ptype = match r.shape.as_str() {
                "stirrup" => ".SHEAR.",
                "tie" => ".LIGATURE.",
                _ => ".MAIN.",
            };
            assert!(line.ends_with(&format!("{ptype},.TEXTURED.);")), "{line}");
        }
        // aggregated to their hosts and given the rebar grade
        let parts: usize = text
            .lines()
            .filter(|l| l.contains("=IFCRELAGGREGATES("))
            .map(|l| l.matches('#').count() - 2)
            .sum();
        assert!(parts >= bars.len());
        assert!(text.contains("IFCMATERIAL('CA-50',$,'steel')"));
    }

    /// Bars sit inside their host: across the section within the cover, along it within the
    /// length; the hoops are centred on the member at their spacing.
    #[test]
    fn bars_lie_within_the_section() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        let mut seen = 0;
        for e in s.model().elements.values() {
            let core_bim::ElementKind::Member {
                axis,
                section: SectionRef::Rectangular { b, h },
                ..
            } = &e.kind
            else {
                continue;
            };
            let l = axis.length();
            for g in crate::bars::element_bars(s.model(), e).groups {
                let r = g.bar.diameter / 2.0;
                let closed = g.bar.shape.is_closed();
                for bar in g.bars() {
                    for seg in bar.centreline() {
                        let pts = match seg {
                            concrete_domain::bars::Segment::Line { from, to } => vec![from, to],
                            concrete_domain::bars::Segment::Arc { from, mid, to, .. } => {
                                vec![from, mid, to]
                            }
                        };
                        for q in pts {
                            assert!(q[0].abs() + r <= b / 2.0 - 0.02, "{} {q:?}", e.label());
                            assert!(q[1].abs() + r <= h / 2.0 - 0.02, "{} {q:?}", e.label());
                            // a hoop's thickness lies along the axis too; the longitudinal
                            // bars run on into the supports and a lap above the floor
                            if closed {
                                assert!(
                                    q[2] - r >= -1e-9 && q[2] + r <= l + 1e-9,
                                    "{} {q:?}",
                                    e.label()
                                );
                            } else {
                                assert!(q[2] >= -0.5 && q[2] <= l + 1.5, "{} {q:?}", e.label());
                            }
                        }
                    }
                }
                if closed {
                    let z = |o: &V3| g.bar.points[1][2] + o[2];
                    let (first, last) = (z(&g.offsets[0]), z(g.offsets.last().unwrap()));
                    assert!((first - (l - last)).abs() < 1e-9, "not centred");
                }
                seen += 1;
            }
        }
        assert!(seen >= 4, "{seen}");
    }

    #[test]
    fn dxf_plan_and_elevation() {
        let m = model();
        let upper = m.levels.values().find(|l| l.elevation == 3.0).unwrap();
        let fmt = Formatter::new(i18n::Locale::EnUs, i18n::UnitSystem::SiKn);
        let plan = dxf(&m, ViewRef::Plan(upper.id), &fmt).unwrap().text;
        assert!(!plan.contains("DIMENSIONS"), "no annotations, no layers");
        assert!(plan.contains("AC1009") && plan.trim_end().ends_with("EOF"));
        assert!(plan.contains("COLUMNS") && plan.contains("SB1"));
        let a = m.grids.values().find(|g| g.name == "A").unwrap();
        let elev = dxf(&m, ViewRef::Elevation(a.id), &fmt).unwrap().text;
        assert!(elev.contains("LEVELS") && elev.contains("SC1"));
        assert!(dxf(&m, ViewRef::Plan(core_bim::Id::new()), &fmt).is_err());
    }

    /// Annotations go on their own layers; the file is read back with our DXF reader, accents
    /// included (RFC 0016 §6).
    #[test]
    fn dxf_annotations_read_back() {
        let mut s = Session::new("t", "pt-BR");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.extend(app_api::grid_commands("0 6", "0 8").unwrap());
        let notes: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "rename", "element": "SB1", "name": "Viga-ç"},
            {"op": "create_dimension", "view": {"plan": "Level 1"},
                "a": {"on": "grid_crossing", "a": "1", "b": "A"},
                "b": {"on": "grid_crossing", "a": "1", "b": "B"}, "offset": 1.0},
            {"op": "create_text", "view": {"plan": "Level 1"}, "at": [1, 4],
                "text": "Viga de transição\nΔ = 2 cm 🏗", "leader": {"on": "point", "at": [0, 0]}},
            {"op": "create_tag", "view": {"plan": "Level 1"}, "element": "B1",
                "fields": ["name", "section", "material"]},
            {"op": "set_view_scale", "view": {"plan": "Level 1"}, "scale": 100},
        ]))
        .unwrap();
        cmds.extend(notes);
        let ctx = ExecContext::local_human(core_bim::Origin::Cli, "t");
        s.execute(&cmds, &ctx).unwrap();
        let level = s.model().resolve_level("Level 1").unwrap();
        let write = |s: &Session, units| {
            let fmt = Formatter::new(i18n::Locale::PtBr, units);
            dxf(s.model(), ViewRef::Plan(level), &fmt).unwrap()
        };
        let out = write(&s, i18n::UnitSystem::SiKn);
        assert!(out.text.is_ascii());
        assert_eq!(out.loose, 0);
        assert!(
            write(&s, i18n::UnitSystem::Imperial)
                .text
                .contains("26,25 ft")
        );

        let path = std::env::temp_dir().join(format!("stcad-{}.dxf", core_bim::Id::new()));
        std::fs::write(&path, &out.text).unwrap();
        let back = app_api::underlay_import::read(&path, None).unwrap();
        std::fs::remove_file(&path).ok();
        let layer = |n: &str| back.layers.iter().find(|l| l.name == n).unwrap();
        let texts =
            |n: &str| -> Vec<&str> { layer(n).texts.iter().map(|t| t.text.as_str()).collect() };
        assert_eq!(texts("DIMENSIONS"), ["8,000 m"]);
        let value = &layer("DIMENSIONS").texts[0];
        assert!((value.rotation - 90.0).abs() < 1e-6);
        assert!((value.height - 0.25).abs() < 1e-9, "2.5 mm at 1:100");
        // the dimension line, 1 m to the left of the way from A to B
        assert!(
            layer("DIMENSIONS")
                .polylines
                .iter()
                .any(|p| { p.contains(&[-1.0, 0.0]) && p.contains(&[-1.0, 8.0]) })
        );
        assert_eq!(texts("NOTES"), ["Viga de transição", "Δ = 2 cm 🏗"]);
        assert_eq!(texts("TAGS"), ["B1", "20x50", "C30"]);
        // the labels too; the element with a tag has none
        assert!(texts("TEXT").contains(&"Viga-ç"));
        assert!(!texts("TEXT").contains(&"B1"));

        s.execute(&[Command::DeleteGridLine { grid: "A".into() }], &ctx)
            .unwrap();
        assert_eq!(write(&s, i18n::UnitSystem::SiKn).loose, 1);
    }
}
