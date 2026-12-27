//! Formwork areas of the cast-in-place concrete: the faces of each element that need a form,
//! less what other concrete covers. The rule, which every list states (`bom.formwork_rule`):
//!
//! - beams: the soffit, both sides and free ends; columns: the sides over their height; walls:
//!   both faces and the free ends; slabs: the soffit and the free edges; footings, strip
//!   footings and pile caps: the sides;
//! - a face is deducted where another concrete element meets it (a slab on a beam's side, a
//!   beam on a column), whatever the size of the contact, and counted once where the faces of
//!   two elements lie in one plane over the same place;
//! - beams hang from the level of their axis, flush with the top of the slab;
//! - piles and the parts of components (stairs, tanks) are not counted; the latter are reported.

use core_bim::{Element, ElementKind, MaterialFamily, MemberKind, Model, SectionRef};
use glam::{DVec2, DVec3};
use serde::Serialize;

/// Formwork of one type of element.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct FormworkLine {
    /// "beams", "columns", "walls", "slabs"… as the concrete lines.
    pub kind: String,
    /// m².
    pub area: f64,
    /// m² of formwork per m³ of the concrete of these elements.
    pub m2_per_m3: f64,
}

/// Formwork areas by type of element.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Formwork {
    pub lines: Vec<FormworkLine>,
    /// m².
    pub total: f64,
    /// m² per m³ of the concrete counted.
    pub m2_per_m3: f64,
    /// Parts of components (stairs, tanks) left out, and their concrete (m³).
    #[serde(skip_serializing_if = "is_zero")]
    pub not_counted: usize,
    #[serde(skip_serializing_if = "is_nil")]
    pub not_counted_m3: f64,
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

fn is_nil(v: &f64) -> bool {
    *v == 0.0
}

/// How far off a face its contact with other concrete is looked for (m).
const REACH: f64 = 1e-3;
/// Pieces smaller than this (m²) are rounding.
const SLIVER: f64 = 1e-9;

/// The half-space `n·p ≤ d`.
type Plane = (DVec3, f64);

struct Body {
    kind: &'static str,
    volume: f64,
    counted: bool,
    /// Faces that need a form, convex, with their outward normals.
    formed: Vec<(Vec<DVec3>, DVec3)>,
    /// The concrete as convex parts.
    parts: Vec<Vec<Plane>>,
    lo: DVec3,
    hi: DVec3,
}

/// The type of a concrete element as the lists name it, and its gross volume (m³).
pub fn concrete_volume(e: &Element) -> Option<(&'static str, f64)> {
    Some(match &e.kind {
        ElementKind::Member {
            kind,
            axis,
            section: SectionRef::Rectangular { b, h },
            ..
        } if e.material.family == MaterialFamily::Concrete => (
            match kind {
                MemberKind::Beam => "beams",
                MemberKind::Column => "columns",
                MemberKind::Brace => "braces",
                MemberKind::Wall => "walls",
            },
            b * h * axis.length(),
        ),
        ElementKind::Slab { outline, thickness } => {
            let ring: Vec<DVec2> = outline.iter().map(|p| DVec2::new(p.x, p.y)).collect();
            ("slabs", solids::polygon::area(&ring) * thickness)
        }
        ElementKind::Footing { b, l, h, .. } => ("footings", b * l * h),
        ElementKind::StripFooting { axis, b, h } => ("strip_footings", axis.length() * b * h),
        ElementKind::PileCap { b, l, h, .. } => ("pile_caps", b * l * h),
        ElementKind::Pile {
            diameter, length, ..
        } => (
            "piles",
            std::f64::consts::PI * diameter * diameter / 4.0 * length,
        ),
        _ => return None,
    })
}

/// The six faces of a hexahedron: `a` is one end, `b` the other, corner by corner.
fn box_faces(a: [DVec3; 4], b: [DVec3; 4]) -> Vec<(Vec<DVec3>, DVec3)> {
    let centre = a.iter().chain(&b).sum::<DVec3>() / 8.0;
    let mut faces = vec![a.to_vec(), b.to_vec()];
    faces.extend((0..4).map(|i| vec![a[i], a[(i + 1) % 4], b[(i + 1) % 4], b[i]]));
    faces
        .into_iter()
        .map(|f| {
            let n = (f[1] - f[0]).cross(f[2] - f[1]).normalize_or_zero();
            let out = if n.dot(f[0] - centre) < 0.0 { -n } else { n };
            (f, out)
        })
        .collect()
}

fn planes(faces: &[(Vec<DVec3>, DVec3)]) -> Vec<Plane> {
    faces.iter().map(|(f, n)| (*n, n.dot(f[0]))).collect()
}

/// An upright box: centre of its top, plan axis `u`, sizes along `u`, across it and down.
fn upright(top: DVec3, u: DVec3, l: f64, b: f64, h: f64) -> Vec<(Vec<DVec3>, DVec3)> {
    let v = DVec3::Z.cross(u);
    let end = |s: f64| {
        let c = top + u * (s * l / 2.0);
        let (side, down) = (v * (b / 2.0), DVec3::Z * h);
        [c - side - down, c + side - down, c + side, c - side]
    };
    box_faces(end(-1.0), end(1.0))
}

fn body(e: &Element) -> Option<Body> {
    let (kind, volume) = concrete_volume(e)?;
    let p3 = |p: &core_bim::Point3| DVec3::new(p.x, p.y, p.z);
    let side = |n: &DVec3| n.z.abs() < 0.5;
    let (mut formed, parts) = match &e.kind {
        ElementKind::Member {
            kind,
            axis,
            section: SectionRef::Rectangular { b, h },
            ..
        } => {
            let f = crate::parts3d::member_frame(e, steel_domain::connection::MemberEnd::Start)?;
            let up = DVec3::from_array(f.h);
            let drop = if *kind == MemberKind::Beam && e.rotation() == 0.0 {
                up * (-h / 2.0)
            } else {
                DVec3::ZERO
            };
            let end = |u: f64| {
                [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
                    .map(|(x, y)| DVec3::from_array(f.at(u, x * b / 2.0, y * h / 2.0)) + drop)
            };
            let faces = box_faces(end(0.0), end(axis.length()));
            let solid = planes(&faces);
            let formed = if kind.is_vertical() {
                faces[2..].to_vec()
            } else {
                // the soffit, the sides and the ends; not the top
                faces.into_iter().filter(|(_, n)| n.z < 0.5).collect()
            };
            (formed, vec![solid])
        }
        ElementKind::Slab { outline, thickness } => {
            let top = outline.first()?.z;
            let ring: Vec<DVec2> = outline.iter().map(|p| DVec2::new(p.x, p.y)).collect();
            let ring = solids::polygon::ccw(&ring);
            let at = |p: DVec2, z: f64| DVec3::new(p.x, p.y, z);
            let bottom = top - thickness;
            let mut formed = vec![];
            let mut parts = vec![];
            for t in solids::polygon::triangulate(&ring) {
                let t = solids::polygon::ccw(&t.map(|i| ring[i]));
                formed.push((t.iter().map(|p| at(*p, bottom)).collect(), -DVec3::Z));
                let mut solid = vec![(DVec3::Z, top), (-DVec3::Z, -bottom)];
                for i in 0..3 {
                    let d = (t[(i + 1) % 3] - t[i]).normalize_or_zero();
                    let n = DVec3::new(d.y, -d.x, 0.0);
                    solid.push((n, n.dot(at(t[i], 0.0))));
                }
                parts.push(solid);
            }
            for i in 0..ring.len() {
                let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
                let d = (b - a).normalize_or_zero();
                formed.push((
                    vec![at(a, bottom), at(b, bottom), at(b, top), at(a, top)],
                    DVec3::new(d.y, -d.x, 0.0),
                ));
            }
            (formed, parts)
        }
        ElementKind::Footing { position, b, l, h } | ElementKind::PileCap { position, b, l, h } => {
            let faces = upright(p3(position), DVec3::X, *b, *l, *h);
            let solid = planes(&faces);
            (
                faces.into_iter().filter(|(_, n)| side(n)).collect(),
                vec![solid],
            )
        }
        ElementKind::StripFooting { axis, b, h } => {
            let (s, t) = (p3(&axis.start), p3(&axis.end));
            let flat = DVec3::new(t.x - s.x, t.y - s.y, 0.0);
            let u = flat.try_normalize()?;
            let faces = upright((s + t) / 2.0, u, flat.length(), *b, *h);
            let solid = planes(&faces);
            (
                faces.into_iter().filter(|(_, n)| side(n)).collect(),
                vec![solid],
            )
        }
        // cast against the soil
        _ => return None,
    };
    formed.retain(|(f, n)| *n != DVec3::ZERO && area(f) > SLIVER);
    let all = || formed.iter().flat_map(|(f, _)| f.iter().copied());
    let lo = all().fold(DVec3::INFINITY, DVec3::min) - REACH * 2.0;
    let hi = all().fold(DVec3::NEG_INFINITY, DVec3::max) + REACH * 2.0;
    Some(Body {
        kind,
        volume,
        counted: crate::component_parts::part_of(e).is_none(),
        formed,
        parts,
        lo,
        hi,
    })
}

/// Area of a plane polygon.
fn area(f: &[DVec3]) -> f64 {
    (1..f.len().saturating_sub(1))
        .map(|i| (f[i] - f[0]).cross(f[i + 1] - f[0]))
        .sum::<DVec3>()
        .length()
        / 2.0
}

/// Cuts a convex polygon by a plane: the parts inside (`n·p ≤ d`) and outside.
fn split(f: &[DVec3], (n, d): Plane) -> (Vec<DVec3>, Vec<DVec3>) {
    let (mut inside, mut outside) = (vec![], vec![]);
    for i in 0..f.len() {
        let (a, b) = (f[i], f[(i + 1) % f.len()]);
        let (da, db) = (n.dot(a) - d, n.dot(b) - d);
        if da <= 0.0 {
            inside.push(a);
        }
        if da >= 0.0 {
            outside.push(a);
        }
        if (da < 0.0 && db > 0.0) || (da > 0.0 && db < 0.0) {
            let p = a + (b - a) * (da / (da - db));
            inside.push(p);
            outside.push(p);
        }
    }
    (inside, outside)
}

/// The convex polygons left of `pieces` outside the convex solid `by`, looked at `shift` off
/// their plane.
fn uncovered(pieces: Vec<Vec<DVec3>>, by: &[Plane], shift: DVec3) -> Vec<Vec<DVec3>> {
    let mut out = vec![];
    for piece in pieces {
        let mut left = vec![];
        let mut rest = piece.clone();
        for (n, d) in by {
            let (inside, outside) = split(&rest, (*n, d - n.dot(shift)));
            if area(&outside) > SLIVER {
                left.push(outside);
            }
            rest = inside;
            if area(&rest) <= SLIVER {
                break;
            }
        }
        if area(&rest) <= SLIVER {
            // nothing of it is covered: keep it whole
            out.push(piece);
        } else {
            out.extend(left);
        }
    }
    out
}

/// The formwork of the model's concrete.
pub fn formwork(model: &Model) -> Formwork {
    // where faces of two elements lie in one plane over the same place, the first type counts it
    const ORDER: [&str; 8] = [
        "columns",
        "walls",
        "beams",
        "braces",
        "slabs",
        "footings",
        "strip_footings",
        "pile_caps",
    ];
    let rank = |k: &str| ORDER.iter().position(|o| *o == k).unwrap_or(ORDER.len());
    let mut bodies: Vec<Body> = model.elements.values().filter_map(body).collect();
    bodies.sort_by_key(|b| rank(b.kind));
    // the bodies in the order of their low x, to look only at those near each one
    let mut by_x: Vec<usize> = (0..bodies.len()).collect();
    by_x.sort_by(|a, b| bodies[*a].lo.x.total_cmp(&bodies[*b].lo.x));
    let mut near: Vec<Vec<usize>> = vec![vec![]; bodies.len()];
    for (k, &i) in by_x.iter().enumerate() {
        for &j in &by_x[k + 1..] {
            if bodies[j].lo.x > bodies[i].hi.x {
                break;
            }
            let (a, b) = (&bodies[i], &bodies[j]);
            if a.lo.cmple(b.hi).all() && b.lo.cmple(a.hi).all() {
                near[i].push(j);
                near[j].push(i);
            }
        }
    }
    let mut out = Formwork::default();
    let mut sums: Vec<(f64, f64)> = vec![(0.0, 0.0); ORDER.len()];
    for (i, b) in bodies.iter().enumerate() {
        if !b.counted {
            out.not_counted += 1;
            out.not_counted_m3 += b.volume;
            continue;
        }
        let sum = &mut sums[rank(b.kind)];
        sum.1 += b.volume;
        for (face, n) in &b.formed {
            let mut pieces = vec![face.clone()];
            for &j in &near[i] {
                for part in &bodies[j].parts {
                    // concrete against the face
                    pieces = uncovered(pieces, part, *n * REACH);
                    // or a face in the same plane, counted with the other element
                    if j < i && bodies[j].counted {
                        pieces = uncovered(pieces, part, *n * -REACH);
                    }
                }
            }
            sum.0 += pieces.iter().map(|p| area(p)).sum::<f64>();
        }
    }
    let per = |a: f64, v: f64| if v > 0.0 { a / v } else { 0.0 };
    for (kind, (a, v)) in ORDER.iter().zip(&sums).filter(|(_, s)| s.1 > 0.0) {
        out.lines.push(FormworkLine {
            kind: kind.to_string(),
            area: *a,
            m2_per_m3: per(*a, *v),
        });
    }
    out.total = sums.iter().map(|s| s.0).sum();
    out.m2_per_m3 = per(out.total, sums.iter().map(|s| s.1).sum());
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use core_bim::Origin;

    fn model(v: serde_json::Value) -> Session {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> = serde_json::from_value(v).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        s
    }

    fn of(f: &Formwork, kind: &str) -> f64 {
        f.lines
            .iter()
            .find(|l| l.kind == kind)
            .map_or(0.0, |l| l.area)
    }

    /// The slab floor by hand: columns 0.25 × 0.40 × 3 m, beams 0.20 × 0.50 on the 5 × 4 m
    /// perimeter, a 0.12 m slab to the axes and footings 1.20 × 1.20 × 0.50.
    ///
    /// - column: 1.30·3 − two beams 2·(0.20·0.50) − the slab beside them 0.12·(0.10 + 0.025)
    ///   = 3.685 m²;
    /// - beams of 5 m, clear 4.75 m: 4.75·(0.20 + 0.50 + 0.38) = 5.13 m²; of 4 m, clear 3.60 m:
    ///   3.60·1.08 = 3.888 m²;
    /// - slab: 4.80·3.80 less the corners of the columns, 4·0.025·0.10 = 18.23 m²; its edges
    ///   are inside the beams;
    /// - footings: 4·1.20·0.50 = 2.40 m² each.
    #[test]
    fn slab_floor_by_hand() {
        let s =
            model(serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap());
        let f = formwork(s.model());
        for (kind, by_hand) in [
            ("columns", 4.0 * 3.685),
            ("beams", 2.0 * 5.13 + 2.0 * 3.888),
            ("slabs", 18.23),
            ("footings", 4.0 * 2.4),
        ] {
            assert!((of(&f, kind) - by_hand).abs() < 1e-6, "{kind}: {f:?}");
        }
        let total = 14.74 + 18.036 + 18.23 + 9.6;
        assert!((f.total - total).abs() < 1e-6);
        // over 1.2 + 1.8 + 2.4 + 2.88 m³
        assert!((f.m2_per_m3 - total / 8.28).abs() < 1e-6);
    }

    /// A free cantilever slab has its soffit and four edges; a column as wide as the beam that
    /// ends on it shares its planes, counted once; a wall has both faces and its two ends.
    #[test]
    fn free_edges_shared_planes_and_walls() {
        let f = formwork(
            model(serde_json::json!([
                {"op": "create_level", "name": "L0", "elevation": 0},
                {"op": "create_level", "name": "L1", "elevation": 3},
                {"op": "create_slab", "level": "L1", "outline": [[10, 0], [12, 0], [12, 1], [10, 1]],
                 "thickness": 0.1, "material": "C30", "name": "S1"},
                {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.2}, "name": "P1", "level": "L0"},
                {"op": "create_member", "kind": "beam", "start": [0, 0, 3], "end": [2, 0, 3],
                 "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.4}, "name": "V1", "level": "L1"},
                {"op": "create_wall", "start": [20, 0], "end": [23, 0], "base": 0, "top": 3,
                 "thickness": 0.2, "material": "C30", "name": "PAR1"}
            ]))
            .model(),
        );
        assert!((of(&f, "slabs") - (2.0 + 0.1 * 6.0)).abs() < 1e-6, "{f:?}");
        // the column less the beam's end; the beam clear of the column, with its free end
        assert!(
            (of(&f, "columns") - (0.8 * 3.0 - 0.2 * 0.4)).abs() < 1e-6,
            "{f:?}"
        );
        assert!(
            (of(&f, "beams") - (1.9 * 1.0 + 0.2 * 0.4)).abs() < 1e-6,
            "{f:?}"
        );
        assert!(
            (of(&f, "walls") - 2.0 * (3.0 + 0.2) * 3.0).abs() < 1e-6,
            "{f:?}"
        );
    }

    /// The parts of a water tank are reported, not counted.
    #[test]
    fn components_are_left_out() {
        let s = model(serde_json::json!([
            {"op": "create_level", "name": "L0", "elevation": 0},
            {"op": "create_component", "spec": {"component": "water_tank",
             "start": [0, 0, 5], "end": [3, 3, 7]}}
        ]));
        let f = formwork(s.model());
        assert!(f.lines.is_empty() && f.total == 0.0, "{f:?}");
        assert!(f.not_counted > 0 && f.not_counted_m3 > 0.0, "{f:?}");
    }
}
