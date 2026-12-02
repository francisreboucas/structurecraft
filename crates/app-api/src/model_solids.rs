//! The model as solids for the 3D view (the `ModelGeometry::build` of ConstructCraft's cc_geom,
//! for this model): one [`Solid`] per member — its section's rings swept along the axis, cut
//! back to the supports' faces where a connection says so (`parts3d::trims`) — per slab,
//! footing and plate, and per kind of piece of each connection (plates, bolts, welds, anchors).
//! Sides on the arcs of a section are smooth facets, which the renderer shades together and
//! outlines only where they turn away from the eye.

use core_bim::{Element, ElementKind, MaterialFamily, MemberKind, Model};
use glam::{DVec2, DVec3};
use solids::{Category, ElementId, ModelGeometry, Solid};

use crate::parts3d::{self, Frame, PieceKind, Shape};
use crate::section_outline;

/// Colours of the solids (the renderer lights them; views may override them).
pub mod colors {
    pub const STEEL: [u8; 3] = [112, 146, 182];
    pub const CONCRETE: [u8; 3] = [178, 172, 162];
    pub const PLATE: [u8; 3] = [176, 184, 196];
    pub const BOLT: [u8; 3] = [214, 140, 40];
    pub const WELD: [u8; 3] = [150, 70, 50];
    pub const ANCHOR: [u8; 3] = [95, 100, 110];
    pub const PANEL: [u8; 3] = [208, 214, 220];
}

/// Sides of a section whose turn at both ends is below this, degrees: facets of an arc, drawn
/// as one smooth surface (ConstructCraft's `section::smooth_sides`).
const SMOOTH_TURN_DEG: f64 = 30.0;
/// A smooth side is at most this many times as long as its shorter neighbor.
const SMOOTH_LENGTH_RATIO: f64 = 2.0;

/// Whether each side of a closed ring (from point `i` to `i + 1`) is a facet of an arc: the
/// ring turns by less than [`SMOOTH_TURN_DEG`] at both ends, and the side is at most
/// [`SMOOTH_LENGTH_RATIO`] times as long as the shorter of its neighbors (so a long flat side
/// between two fillets stays flat).
pub fn smooth_sides(ring: &[DVec2]) -> Vec<bool> {
    let n = ring.len();
    if n < 3 {
        return vec![false; n];
    }
    let side = |i: usize| ring[(i + 1) % n] - ring[i % n];
    let dir = |i: usize| side(i).normalize_or_zero();
    let len = |i: usize| side(i).length();
    let gentle = |a: DVec2, b: DVec2| {
        a != DVec2::ZERO && b != DVec2::ZERO && a.dot(b) > SMOOTH_TURN_DEG.to_radians().cos()
    };
    (0..n)
        .map(|i| {
            let (prev, next) = (i + n - 1, i + 1);
            gentle(dir(prev), dir(i))
                && gentle(dir(i), dir(next))
                && len(i) <= SMOOTH_LENGTH_RATIO * len(prev).min(len(next))
        })
        .collect()
}

fn v3(p: [f64; 3]) -> DVec3 {
    DVec3::from_array(p)
}

/// The category of an element in the 3D view.
pub fn category(e: &Element) -> Category {
    match &e.kind {
        ElementKind::Member { kind, .. } => match kind {
            MemberKind::Beam => Category::Beam,
            MemberKind::Column => Category::Column,
            MemberKind::Brace => Category::Brace,
            MemberKind::Wall => Category::Wall,
        },
        ElementKind::Slab { .. } => Category::Slab,
        ElementKind::Footing { .. }
        | ElementKind::StripFooting { .. }
        | ElementKind::PileCap { .. } => Category::Footing,
        ElementKind::Pile { .. } => Category::Pile,
        ElementKind::Plate { .. } if crate::components::cladding_panel(e).is_some() => {
            Category::Panel
        }
        ElementKind::Plate { .. } => Category::Plate,
        ElementKind::Connection { .. } => Category::Connection,
    }
}

fn family_color(e: &Element) -> [u8; 3] {
    match e.material.family {
        MaterialFamily::Steel => colors::STEEL,
        MaterialFamily::Concrete => colors::CONCRETE,
    }
}

/// Sweeps the section `rings` (outer counter-clockwise, holes clockwise; x across, y up)
/// along the frame `f` from `u0` to `u1`: the cap triangles, then one side per edge of each
/// ring, smooth on the arcs of a `curved` section (ConstructCraft's `BeamGeom::add_to`).
fn sweep(s: &mut Solid, f: &Frame, rings: &[Vec<DVec2>], curved: bool, u0: f64, u1: f64) {
    let at = |u: f64, p: DVec2| v3(f.at(u, p.x, p.y));
    let Some((outer, holes)) = rings.split_first() else {
        return;
    };
    let caps = solids::polygon::triangulate_with_holes(outer, holes);
    if caps.is_empty() {
        return;
    }
    // a counter-clockwise ring faces along w × h: +u in a right-handed frame, −u in the
    // left-handed one of members (w = u × h), where every polygon is wound the other way
    let flip = v3(f.w).cross(v3(f.h)).dot(v3(f.u)) < 0.0;
    let wound = |mut q: Vec<DVec3>| {
        if flip {
            q.reverse();
        }
        q
    };
    for t in &caps {
        s.add_polygons([wound(t.iter().rev().map(|p| at(u0, *p)).collect())]);
        s.add_polygons([wound(t.iter().map(|p| at(u1, *p)).collect())]);
    }
    for ring in rings {
        let smooth = if curved {
            smooth_sides(ring)
        } else {
            vec![false; ring.len()]
        };
        let n = ring.len();
        for (i, flag) in smooth.into_iter().enumerate() {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            let before = s.faces.len();
            s.add_polygons([wound(vec![at(u0, a), at(u0, b), at(u1, b), at(u1, a)])]);
            for face in s.faces.iter_mut().skip(before) {
                face.smooth = flag;
            }
        }
    }
}

/// The solid of a member: its section swept along its axis, cut back at connected ends.
pub fn member_solid(model: &Model, e: &Element) -> Option<Solid> {
    let ElementKind::Member { section, .. } = &e.kind else {
        return None;
    };
    let axis = e.axis()?;
    let f = parts3d::member_frame(e, steel_domain::connection::MemberEnd::Start)?;
    let r = section_outline::rings(section)?;
    let ring = |pts: &[[f64; 2]]| {
        pts.iter()
            .map(|p| DVec2::from_array(*p))
            .collect::<Vec<_>>()
    };
    let mut rings = vec![ring(&r.outer)];
    rings.extend(r.holes.iter().map(|h| ring(h)));
    let (ts, te) = parts3d::trims(model, e);
    let len = axis.length();
    if len - ts - te <= 1e-6 {
        return None;
    }
    let mut s = Solid::new(e.id, category(e), family_color(e));
    sweep(&mut s, &f, &rings, r.curved, ts, len - te);
    (!s.faces.is_empty()).then_some(s)
}

/// A prism of a plane polygon `outline` (any winding) offset by `thickness` along its normal.
fn plate_prism(s: &mut Solid, outline: &[DVec3], thickness: f64) {
    if outline.len() < 3 {
        return;
    }
    // Newell normal of the outline's winding
    let mut n = DVec3::ZERO;
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        n += DVec3::new(
            (a.y - b.y) * (a.z + b.z),
            (a.z - b.z) * (a.x + b.x),
            (a.x - b.x) * (a.y + b.y),
        );
    }
    let Some(n) = n.try_normalize() else { return };
    let off = n * thickness;
    // bottom against the normal, top along it, sides outward
    s.add_polygons([outline.iter().rev().copied().collect::<Vec<_>>()]);
    s.add_polygons([outline.iter().map(|p| *p + off).collect::<Vec<_>>()]);
    for i in 0..outline.len() {
        let (a, b) = (outline[i], outline[(i + 1) % outline.len()]);
        s.add_polygons([vec![a, b, b + off, a + off]]);
    }
}

/// The six faces of a hexahedron given by two quadrilaterals (corners 0–3, then 4–7 in the
/// same order), wound outward.
fn hexahedron(c: &[[f64; 3]; 8]) -> Vec<Vec<DVec3>> {
    let p: Vec<DVec3> = c.iter().map(|q| v3(*q)).collect();
    let center = p.iter().copied().sum::<DVec3>() / 8.0;
    [
        [0, 1, 2, 3],
        [4, 7, 6, 5],
        [0, 4, 5, 1],
        [1, 5, 6, 2],
        [2, 6, 7, 3],
        [3, 7, 4, 0],
    ]
    .iter()
    .filter_map(|f| {
        let mut q: Vec<DVec3> = f.iter().map(|&i| p[i]).collect();
        q.dedup_by(|a, b| a.distance(*b) < 1e-12);
        if q.len() > 2 && q[0].distance(q[q.len() - 1]) < 1e-12 {
            q.pop();
        }
        if q.len() < 3 {
            return None;
        }
        let mid = q.iter().copied().sum::<DVec3>() / q.len() as f64;
        let n = (q[1] - q[0]).cross(q[q.len() - 1] - q[0]);
        if n.dot(mid - center) < 0.0 {
            q.reverse();
        }
        Some(q)
    })
    .collect()
}

/// The solids of a connection: its pieces grouped by kind, each as its shape (boxes, rods and
/// shanks as cylinders, bolt heads and nuts as hexagonal prisms).
pub fn connection_solids(model: &Model, e: &Element) -> Vec<Solid> {
    let pieces = parts3d::connection_pieces(model, e);
    let mut by_kind: Vec<(PieceKind, Solid)> = vec![];
    for p in pieces {
        let color = match p.kind {
            PieceKind::Plate => colors::PLATE,
            PieceKind::Bolt => colors::BOLT,
            PieceKind::Weld => colors::WELD,
            PieceKind::Anchor => colors::ANCHOR,
        };
        let i = match by_kind.iter().position(|(k, _)| *k == p.kind) {
            Some(i) => i,
            None => {
                by_kind.push((p.kind, Solid::new(e.id, Category::Connection, color)));
                by_kind.len() - 1
            }
        };
        let s = &mut by_kind[i].1;
        let c = p.corners;
        if p.shape != Shape::Box {
            // a cylinder or a hexagonal prism between the centres of the box's end faces, as
            // wide as its narrower side
            let mid = |r: std::ops::Range<usize>| r.map(|k| v3(c[k])).sum::<DVec3>() / 4.0;
            let (a, b) = (mid(0..4), mid(4..8));
            let d = v3(c[1]).distance(v3(c[0])).min(v3(c[2]).distance(v3(c[1])));
            if a.distance(b) > 1e-6 && d > 1e-6 {
                if p.shape == Shape::Hex {
                    let flat = v3(c[1]) - v3(c[0]);
                    s.add_polygons(solids::parts::hex_prism(a, b, d, flat));
                } else {
                    let before = s.faces.len();
                    s.add_polygons(solids::parts::cylinder(a, b, d / 2.0));
                    s.smooth_curved(before);
                }
                continue;
            }
        }
        s.add_polygons(hexahedron(&c));
    }
    by_kind.into_iter().map(|(_, s)| s).collect()
}

/// The solids of one element.
pub fn element_solids(model: &Model, e: &Element) -> Vec<Solid> {
    match &e.kind {
        ElementKind::Member { .. } => member_solid(model, e).into_iter().collect(),
        ElementKind::Connection { .. } => connection_solids(model, e),
        ElementKind::Plate { outline, thickness } => {
            let color = if crate::components::cladding_panel(e).is_some() {
                colors::PANEL
            } else {
                colors::STEEL
            };
            let mut s = Solid::new(e.id, category(e), color);
            let pts: Vec<DVec3> = outline.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect();
            plate_prism(&mut s, &pts, *thickness);
            vec![s]
        }
        ElementKind::Slab { outline, thickness } => {
            let Some(top) = outline.first().map(|p| p.z) else {
                return vec![];
            };
            let ring: Vec<DVec2> = outline.iter().map(|p| DVec2::new(p.x, p.y)).collect();
            let ring = solids::polygon::ccw(&ring);
            let mut s = Solid::new(e.id, Category::Slab, family_color(e));
            s.add_prism(&ring, |_| top - thickness, |_| top);
            vec![s]
        }
        ElementKind::Footing { position, b, l, h } | ElementKind::PileCap { position, b, l, h } => {
            let mut s = Solid::new(e.id, Category::Footing, family_color(e));
            s.add_box(
                DVec2::new(position.x, position.y),
                DVec2::X,
                DVec2::Y,
                -b / 2.0,
                b / 2.0,
                -l / 2.0,
                l / 2.0,
                position.z - h,
                position.z,
            );
            vec![s]
        }
        ElementKind::StripFooting { axis, b, h } => {
            let (a, z) = (DVec2::new(axis.start.x, axis.start.y), axis.start.z);
            let d = DVec2::new(axis.end.x, axis.end.y) - a;
            let len = d.length();
            if len < 1e-9 {
                return vec![];
            }
            let u = d / len;
            let mut s = Solid::new(e.id, Category::Footing, family_color(e));
            s.add_box(a, u, u.perp(), 0.0, len, -b / 2.0, b / 2.0, z - h, z);
            vec![s]
        }
        ElementKind::Pile {
            position,
            diameter,
            length,
        } => {
            const SIDES: usize = 24;
            let c = DVec2::new(position.x, position.y);
            let ring: Vec<DVec2> = (0..SIDES)
                .map(|k| {
                    let t = std::f64::consts::TAU * k as f64 / SIDES as f64;
                    c + diameter / 2.0 * DVec2::new(t.cos(), t.sin())
                })
                .collect();
            let mut s = Solid::new(e.id, Category::Pile, family_color(e));
            s.add_prism(&ring, |_| position.z - length, |_| position.z);
            vec![s]
        }
    }
}

/// The model's solids.
pub fn build(model: &Model) -> ModelGeometry {
    ModelGeometry {
        solids: model
            .elements
            .values()
            .flat_map(|e| element_solids(model, e))
            .collect(),
    }
}

/// The element ids of a geometry's solids (each once).
pub fn elements(g: &ModelGeometry) -> std::collections::BTreeSet<ElementId> {
    g.solids.iter().map(|s| s.element).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};
    use core_bim::Origin;

    fn example() -> Session {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        s
    }

    /// Every element of the example frame gets closed solids: a member's volume is its
    /// section's area (the fillets as chords) times its length as cut, the beam's fin plate
    /// and end plate cut it back to the column faces; connections give one solid per kind of
    /// piece.
    #[test]
    fn example_frame_is_solids() {
        let s = example();
        let m = s.model();
        let g = build(m);
        let sb1 = m.resolve("SB1").unwrap();
        let beam = g.solids.iter().find(|x| x.element == sb1).unwrap();
        let rings = section_outline::rings(&m.elements[&sb1].section().unwrap().clone()).unwrap();
        let area = solids::polygon::area(
            &rings
                .outer
                .iter()
                .map(|p| DVec2::from_array(*p))
                .collect::<Vec<_>>(),
        );
        let (ts, te) = parts3d::trims(m, &m.elements[&sb1]);
        let expect = area * (6.0 - ts - te);
        assert!(
            (beam.volume() - expect).abs() / expect < 1e-6,
            "{} vs {expect}",
            beam.volume()
        );
        // the fillets' facets are smooth: outlines only at the flange and web edges
        assert!(beam.faces.iter().any(|f| f.smooth));
        // every element is drawn
        for e in m.elements.values() {
            assert!(
                g.solids.iter().any(|x| x.element == e.id),
                "{} has no solid",
                e.label()
            );
        }
        // the fin plate: a plate solid, a bolt solid of cylinders, a weld solid
        let cn1 = m.resolve("CN1").unwrap();
        let kinds: Vec<[u8; 3]> = g
            .solids
            .iter()
            .filter(|x| x.element == cn1)
            .map(|x| x.color)
            .collect();
        assert!(kinds.contains(&colors::PLATE) && kinds.contains(&colors::BOLT));
        for x in &g.solids {
            assert!(x.volume() > 0.0, "{:?} {:?}", x.category, x.element);
        }
    }

    /// Every solid of both examples (connections, components, cladding) lies within a metre of
    /// its elements' extent: a wrong frame or outline would throw a face across the view.
    #[test]
    fn solids_stay_at_their_elements() {
        let mut s = example();
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/components.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let m = s.model();
        let mut lo = DVec3::splat(f64::MAX);
        let mut hi = DVec3::splat(f64::MIN);
        for e in m.elements.values() {
            let pts: Vec<DVec3> = match &e.kind {
                ElementKind::Member { axis, .. } => vec![
                    DVec3::new(axis.start.x, axis.start.y, axis.start.z),
                    DVec3::new(axis.end.x, axis.end.y, axis.end.z),
                ],
                ElementKind::Plate { outline, .. } | ElementKind::Slab { outline, .. } => {
                    outline.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect()
                }
                ElementKind::Footing { position, .. }
                | ElementKind::PileCap { position, .. }
                | ElementKind::Pile { position, .. } => {
                    vec![DVec3::new(position.x, position.y, position.z)]
                }
                ElementKind::StripFooting { axis, .. } => vec![
                    DVec3::new(axis.start.x, axis.start.y, axis.start.z),
                    DVec3::new(axis.end.x, axis.end.y, axis.end.z),
                ],
                ElementKind::Connection { .. } => vec![],
            };
            for p in pts {
                lo = lo.min(p);
                hi = hi.max(p);
            }
        }
        let g = build(m);
        assert!(g.solids.len() > 50);
        for x in &g.solids {
            let (a, b) = x.bounds().unwrap();
            assert!(
                a.cmpge(lo - 1.0).all() && b.cmple(hi + 1.0).all(),
                "{:?} {:?}: {a:?}..{b:?} outside {lo:?}..{hi:?}",
                x.category,
                x.element
            );
            assert!(x.volume() > 0.0, "{:?} {:?}", x.category, x.element);
        }
    }

    /// The smooth-side rule of ConstructCraft: a circle's facets are smooth, a rectangle's
    /// sides are not.
    #[test]
    fn arcs_are_smooth_and_corners_are_not() {
        let circle: Vec<DVec2> = (0..24)
            .map(|i| DVec2::from_angle(i as f64 / 24.0 * std::f64::consts::TAU))
            .collect();
        assert!(smooth_sides(&circle).iter().all(|s| *s));
        let square = [
            DVec2::new(0.0, 0.0),
            DVec2::new(1.0, 0.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(0.0, 1.0),
        ];
        assert!(smooth_sides(&square).iter().all(|s| !*s));
    }
}
