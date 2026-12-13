//! The model as solids for the 3D view (the `ModelGeometry::build` of ConstructCraft's cc_geom,
//! for this model): one [`Solid`] per member — its section's rings swept along the axis, cut
//! back to the supports' faces where a connection says so (`parts3d::trims`) — per slab,
//! footing and plate, and per kind of piece of each connection (plates, bolts, welds, anchors).
//! Sides on the arcs of a section are smooth facets, which the renderer shades together and
//! outlines only where they turn away from the eye.

use core_bim::{Element, ElementKind, MaterialFamily, MemberKind, Model};
use glam::{DVec2, DVec3};
use solids::parts::Drill;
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
    /// Field welds, darker than the shop welds (RFC 0010 §4.2).
    pub const SITE_WELD: [u8; 3] = [95, 40, 30];
    pub const ANCHOR: [u8; 3] = [95, 100, 110];
    pub const PANEL: [u8; 3] = [208, 214, 220];
    pub const ROOF: [u8; 3] = [120, 160, 200];
    /// Reinforcement by role (RFC 0011 §8): main bars, top bars, stirrups and ties, starter
    /// bars, mesh.
    pub const REBAR_MAIN: [u8; 3] = [196, 64, 52];
    pub const REBAR_TOP: [u8; 3] = [52, 96, 196];
    pub const REBAR_TRANSVERSE: [u8; 3] = [46, 150, 82];
    pub const REBAR_STARTER: [u8; 3] = [224, 140, 30];
    pub const REBAR_MESH: [u8; 3] = [130, 60, 160];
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
        ElementKind::Plate { .. } if crate::component_parts::cladding_panel(e).is_some() => {
            Category::Panel
        }
        ElementKind::Plate { .. } => Category::Plate,
        ElementKind::Connection { .. } => Category::Connection,
        ElementKind::Roof { .. } => Category::Roof,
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
/// ring, smooth on the arcs of a `curved` section (ConstructCraft's `BeamGeom::add_to`). The
/// caps at `u0` and `u1` are left out where `caps` says (where the member goes on in another
/// piece of the same solid).
fn sweep(
    s: &mut Solid,
    f: &Frame,
    rings: &[Vec<DVec2>],
    curved: bool,
    (u0, u1): (f64, f64),
    caps: (bool, bool),
) {
    let at = |u: f64, p: DVec2| v3(f.at(u, p.x, p.y));
    let Some((outer, holes)) = rings.split_first() else {
        return;
    };
    let tris = solids::polygon::triangulate_with_holes(outer, holes);
    if tris.is_empty() {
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
    let (cap0, cap1) = caps;
    for t in &tris {
        if cap0 {
            s.add_polygons([wound(t.iter().rev().map(|p| at(u0, *p)).collect())]);
        }
        if cap1 {
            s.add_polygons([wound(t.iter().map(|p| at(u1, *p)).collect())]);
        }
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
    let (u0, u1) = (ts, len - te);
    // a schematic view (RFC 0010 §8) leaves the members uncut
    let spans = if schematic(model) {
        vec![]
    } else {
        hole_spans(model, e, &f, u0, u1)
    };
    // copes and other cuts need the boolean; holes alone are drilled
    let has_cuts = spans.iter().any(|x| !x.3.is_empty());
    if !spans.is_empty() && !has_cuts {
        // the holes of its connections drilled straight through the plane faces they cross
        // (webs and flanges, square to the bolts): quick, and the faces keep their smoothness
        let mut whole = Solid::new(e.id, category(e), family_color(e));
        sweep(&mut whole, &f, &rings, r.curved, (u0, u1), (true, true));
        let polys: Vec<Vec<DVec3>> = whole.faces.iter().map(|q| q.verts.clone()).collect();
        let drills: Vec<Drill> = spans.iter().flat_map(|x| x.2.iter().copied()).collect();
        if let Some(drilled) = solids::parts::drill(&polys, &drills) {
            for (from, poly) in drilled {
                let before = s.faces.len();
                s.add_polygons([poly]);
                // the walls of a hole are curved
                let smooth = from.is_none_or(|i| whole.faces[i].smooth);
                for face in s.faces.iter_mut().skip(before) {
                    face.smooth = smooth;
                }
            }
            return (!s.faces.is_empty()).then_some(s);
        }
    }
    // otherwise the member in pieces along its axis: plain stretches, and stretches with the
    // holes cut out of them by a boolean; the pieces share no caps, so they read as one body
    let mut at = u0;
    for (lo, hi, drills, prisms) in spans {
        if lo > at + 1e-9 {
            sweep(&mut s, &f, &rings, r.curved, (at, lo), (at == u0, false));
        }
        let caps = (lo == u0, hi == u1);
        let mut piece = Solid::new(e.id, category(e), family_color(e));
        sweep(&mut piece, &f, &rings, r.curved, (lo, hi), (true, true));
        let polys: Vec<Vec<DVec3>> = piece.faces.iter().map(|q| q.verts.clone()).collect();
        // only the holes that reach this member (those of a connection's other members pass by)
        let cutters: Vec<Vec<DVec3>> = drills
            .iter()
            .map(|d| {
                let ring =
                    solids::parts::hole_ring(d.from, d.to - d.from, d.width, d.length, d.slot);
                solids::parts::prism(&ring, d.to - d.from)
            })
            .chain(prisms.iter().map(hexahedron))
            .filter(|p| solids::csg::bounds_overlap(&polys, p))
            .flatten()
            .collect();
        let cut = if cutters.is_empty() {
            None
        } else {
            solids::csg::subtract(&polys, &cutters)
        };
        match cut {
            Some(cut) => {
                // the caps between pieces come out of the cut too: leave them out
                let inner = |q: &Vec<DVec3>, u: f64| {
                    q.iter()
                        .all(|p| ((*p - v3(f.o)).dot(v3(f.u)) - u).abs() < 1e-7)
                };
                let before = s.faces.len();
                s.add_polygons(
                    cut.into_iter()
                        .filter(|q| !(!caps.0 && inner(q, lo)) && !(!caps.1 && inner(q, hi))),
                );
                s.smooth_curved(before);
            }
            // nothing to cut, or past the cut's budget: the stretch uncut
            None => sweep(&mut s, &f, &rings, r.curved, (lo, hi), caps),
        }
        at = hi;
    }
    if u1 > at + 1e-9 {
        sweep(&mut s, &f, &rings, r.curved, (at, u1), (at == u0, true));
    }
    (!s.faces.is_empty()).then_some(s)
}

/// How far along the member a stretch cut for holes reaches past the holes (m).
const HOLE_SPAN_MARGIN: f64 = 0.03;
/// How far a hole's cutter reaches past the bolt's ends: a little before its head, more past
/// its nut, through the support it bears on (m).
const HOLE_CUT_BEFORE: f64 = 0.003;
const HOLE_CUT_AFTER: f64 = 0.02;

/// The stretches of member `e` (frame `f`, drawn from `u0` to `u1` along its axis) that the
/// bolts of its connections go through or their cuts reach (copes, flange cuts, access holes,
/// skewed ends), in order, each with its holes and its cutting prisms.
type Prism = [[f64; 3]; 8];
type Span = (f64, f64, Vec<Drill>, Vec<Prism>);

fn hole_spans(model: &Model, e: &Element, f: &Frame, u0: f64, u1: f64) -> Vec<Span> {
    let (o, u) = (v3(f.o), v3(f.u));
    let mut cuts: Vec<(f64, f64, Option<Drill>, Option<Prism>)> = vec![];
    for c in model.elements.values() {
        let ElementKind::Connection { members, .. } = &c.kind else {
            continue;
        };
        let Some(index) = members.iter().position(|m| *m == e.id) else {
            continue;
        };
        let parts = parts3d::connection_parts(model, c);
        for h in parts.holes {
            if !h.in_members {
                continue;
            }
            let (a, b) = (v3(h.from), v3(h.to));
            let Some(axis) = (b - a).try_normalize() else {
                continue;
            };
            let (a, b) = (a - axis * HOLE_CUT_BEFORE, b + axis * HOLE_CUT_AFTER);
            let reach = h.length / 2.0;
            let (ua, ub) = ((a - o).dot(u), (b - o).dot(u));
            let (lo, hi) = (ua.min(ub) - reach, ua.max(ub) + reach);
            if hi < u0 || lo > u1 {
                continue;
            }
            let drill = Drill {
                from: a,
                to: b,
                width: h.width,
                length: h.length,
                slot: v3(h.slot),
            };
            cuts.push((lo, hi, Some(drill), None));
        }
        for cut in parts.cuts {
            if cut.member.is_some_and(|m| m != index) {
                continue;
            }
            let along = cut.corners.iter().map(|p| (v3(*p) - o).dot(u));
            let (lo, hi) = along.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
            if hi < u0 || lo > u1 {
                continue;
            }
            cuts.push((lo, hi, None, Some(cut.corners)));
        }
    }
    cuts.sort_by(|x, y| x.0.total_cmp(&y.0));
    // stretches around the holes and cuts, merged where they meet
    let mut spans: Vec<Span> = vec![];
    for (lo, hi, drill, prism) in cuts {
        let (lo, hi) = (
            (lo - HOLE_SPAN_MARGIN).max(u0),
            (hi + HOLE_SPAN_MARGIN).min(u1),
        );
        if hi <= lo {
            continue;
        }
        let last = match spans.last_mut() {
            Some(last) if lo <= last.1 => {
                last.1 = last.1.max(hi);
                last
            }
            _ => {
                spans.push((lo, hi, vec![], vec![]));
                spans.last_mut().expect("just pushed")
            }
        };
        last.2.extend(drill);
        last.3.extend(prism);
    }
    spans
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
/// Whether the model is drawn schematically (RFC 0010 §8): plates without holes, members uncut.
fn schematic(model: &Model) -> bool {
    model.detailing.level_of_detail == core_bim::LevelOfDetail::Schematic
}

pub fn connection_solids(model: &Model, e: &Element) -> Vec<Solid> {
    let mut parts = parts3d::connection_parts(model, e);
    if schematic(model) {
        parts.holes.clear();
    }
    let mut by_kind: Vec<(PieceKind, Solid)> = vec![];
    for p in parts.pieces {
        let color = match p.kind {
            PieceKind::Plate => colors::PLATE,
            PieceKind::Bolt => colors::BOLT,
            PieceKind::Weld => colors::WELD,
            PieceKind::SiteWeld => colors::SITE_WELD,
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
        if p.kind == PieceKind::Plate {
            let (outline, along) = plate_of(&c);
            let rings = holes_through(&parts.holes, &outline, along);
            if !rings.is_empty() {
                let before = s.faces.len();
                s.add_polygons(solids::parts::plate_with_holes(&outline, &rings, along));
                s.smooth_curved(before);
                continue;
            }
        }
        s.add_polygons(hexahedron(&c));
    }
    by_kind.into_iter().map(|(_, s)| s).collect()
}

/// A plate piece as one of its faces (its outline) and the vector across its thinnest side
/// (its thickness), from that face to the opposite one.
fn plate_of(c: &[[f64; 3]; 8]) -> (Vec<DVec3>, DVec3) {
    let p: Vec<DVec3> = c.iter().map(|q| v3(*q)).collect();
    let face = |ix: [usize; 4]| ix.map(|i| p[i]);
    let centre = |f: &[DVec3; 4]| f.iter().copied().sum::<DVec3>() / 4.0;
    // the three pairs of opposite faces of the hexahedron
    let pairs = [
        ([0, 1, 2, 3], [4, 5, 6, 7]),
        ([0, 1, 5, 4], [3, 2, 6, 7]),
        ([0, 4, 7, 3], [1, 5, 6, 2]),
    ];
    let mut best: Option<(f64, [DVec3; 4], DVec3)> = None;
    for (a, b) in pairs {
        let (fa, fb) = (face(a), face(b));
        let n = (fa[1] - fa[0]).cross(fa[3] - fa[0]).normalize_or_zero();
        if n == DVec3::ZERO {
            continue;
        }
        let gap = (centre(&fb) - centre(&fa)).dot(n);
        if best.is_none_or(|(g, _, _)| gap.abs() < g) {
            best = Some((gap.abs(), fa, n * gap));
        }
    }
    match best {
        Some((_, fa, along)) => (fa.to_vec(), along),
        None => (p[0..4].to_vec(), p[4] - p[0]),
    }
}

/// The rings of the holes that cross a plate (outline and thickness `along`): those whose
/// axis runs through its thickness, square to it within 18°, between their two ends, each
/// drawn in the outline's plane.
fn holes_through(holes: &[parts3d::Hole], outline: &[DVec3], along: DVec3) -> Vec<Vec<DVec3>> {
    let Some(n) = along.try_normalize() else {
        return vec![];
    };
    let o = outline[0];
    let mid = o + along / 2.0;
    holes
        .iter()
        .filter_map(|h| {
            let (a, b) = (v3(h.from), v3(h.to));
            let dir = b - a;
            let axis = dir.try_normalize()?;
            if axis.dot(n).abs() < 0.95 {
                return None;
            }
            // where the axis crosses the plate's middle, within the bolt's ends
            let t = (mid - a).dot(n) / dir.dot(n);
            if !(-1e-3..=1.0 + 1e-3).contains(&t) {
                return None;
            }
            let at_face = a + dir * ((o - a).dot(n) / dir.dot(n));
            Some(solids::parts::hole_ring(
                at_face,
                axis,
                h.width,
                h.length,
                v3(h.slot),
            ))
        })
        .collect()
}

/// The solids of one element.
pub fn element_solids(model: &Model, e: &Element) -> Vec<Solid> {
    match &e.kind {
        ElementKind::Member { .. } => member_solid(model, e).into_iter().collect(),
        ElementKind::Connection { .. } => connection_solids(model, e),
        ElementKind::Roof { outline, .. } => {
            // a thin see-through sheet on the roof's plane, its top face upward
            let mut pts: Vec<DVec3> = outline.iter().map(|p| DVec3::new(p.x, p.y, p.z)).collect();
            let plan: Vec<DVec2> = pts.iter().map(|p| DVec2::new(p.x, p.y)).collect();
            let area2: f64 = (0..plan.len())
                .map(|i| plan[i].perp_dot(plan[(i + 1) % plan.len()]))
                .sum();
            if area2 < 0.0 {
                pts.reverse();
            }
            let mut s = Solid::new(e.id, Category::Roof, colors::ROOF);
            s.transparency = 0.6;
            plate_prism(&mut s, &pts, 0.02);
            vec![s]
        }
        ElementKind::Plate { outline, thickness } => {
            let color = if crate::component_parts::cladding_panel(e).is_some() {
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

/// The colour of a bar group's role.
fn rebar_color(role: &str) -> [u8; 3] {
    if role.starts_with("top") || role == "hangers" {
        colors::REBAR_TOP
    } else if role.contains("stirrup") || role.contains("ties") {
        colors::REBAR_TRANSVERSE
    } else if role.starts_with("starter") {
        colors::REBAR_STARTER
    } else if role.starts_with("mesh") {
        colors::REBAR_MESH
    } else {
        colors::REBAR_MAIN
    }
}

/// Above this many bars the reinforcement is drawn schematically whatever the level of detail
/// (RFC 0011 §8).
pub const SCHEMATIC_BARS: usize = 50_000;

/// A tube of `sides` round the polyline `pts`, radius `r`: one prism per straight piece, the
/// arcs cut in pieces of at most 22.5°.
fn tube(s: &mut Solid, pts: &[DVec3], r: f64, sides: usize, smooth: bool) {
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let Some(axis) = (b - a).try_normalize() else {
            continue;
        };
        let helper = if axis.z.abs() < 0.9 {
            DVec3::Z
        } else {
            DVec3::X
        };
        let u = axis.cross(helper).normalize();
        let v = axis.cross(u);
        let ring: Vec<DVec3> = (0..sides)
            .map(|k| {
                let t = std::f64::consts::TAU * (k as f64 + 0.5) / sides as f64;
                a + (u * t.cos() + v * t.sin()) * r
            })
            .collect();
        let before = s.faces.len();
        s.add_polygons(solids::parts::prism(&ring, b - a));
        if smooth {
            s.smooth_curved(before);
        }
    }
}

/// The centreline of a bar as a polyline: its legs, and its arcs in pieces of at most 22.5°.
pub fn bar_polyline(bar: &concrete_domain::bars::Bar) -> Vec<[f64; 3]> {
    use concrete_domain::bars::Segment;
    let mut out: Vec<[f64; 3]> = vec![];
    let mut push = |p: [f64; 3]| {
        if out.last().is_none_or(|q: &[f64; 3]| {
            (q[0] - p[0]).abs() + (q[1] - p[1]).abs() + (q[2] - p[2]).abs() > 1e-9
        }) {
            out.push(p);
        }
    };
    for seg in bar.centreline() {
        match seg {
            Segment::Line { from, to } => {
                push(from);
                push(to);
            }
            Segment::Arc {
                from,
                mid,
                to,
                angle,
                ..
            } => {
                // the circle through the three points
                let (a, m, b) = (v3(from), v3(mid), v3(to));
                let (u, v) = (m - a, b - a);
                let w = u.cross(v);
                if w.length_squared() < 1e-24 {
                    push(from);
                    push(to);
                    continue;
                }
                let centre = a
                    + (v.cross(w) * u.length_squared() + w.cross(u) * v.length_squared())
                        / (2.0 * w.length_squared());
                let n = w;
                let pieces = ((angle / 22.5f64.to_radians()).ceil() as usize).max(1);
                // a → mid → b turns positively about n
                let ra = a - centre;
                let axis = n.normalize();
                for k in 0..=pieces {
                    let t = angle * k as f64 / pieces as f64;
                    let p = centre + glam::DQuat::from_axis_angle(axis, t) * ra;
                    push(p.to_array());
                }
            }
        }
    }
    out
}

/// The reinforcement of the model's concrete elements as solids (RFC 0011 §8): one solid per
/// element and colour, each bar a tube along its centreline with its bends. Picking a bar
/// picks its element.
pub fn rebar_solids(model: &Model) -> Vec<Solid> {
    let all: Vec<(&Element, crate::bars::ElementBars)> = model
        .elements
        .values()
        .filter(|e| e.material.family == MaterialFamily::Concrete)
        .map(|e| (e, crate::bars::element_bars(model, e)))
        .collect();
    let bars: usize = all
        .iter()
        .flat_map(|(_, eb)| &eb.groups)
        .map(|g| g.offsets.len())
        .sum();
    // a smooth octagon in the detailed level, a square in the schematic one
    let sides = if schematic(model) || bars > SCHEMATIC_BARS {
        4
    } else {
        8
    };
    let smooth = sides > 4;
    let mut out = vec![];
    for (e, eb) in all {
        let mut by_color: Vec<([u8; 3], Solid)> = vec![];
        for g in &eb.groups {
            let color = rebar_color(&g.role);
            let i = match by_color.iter().position(|(c, _)| *c == color) {
                Some(i) => i,
                None => {
                    by_color.push((color, Solid::new(e.id, Category::Rebar, color)));
                    by_color.len() - 1
                }
            };
            let line: Vec<DVec3> = bar_polyline(&g.bar)
                .into_iter()
                .map(|p| v3(eb.frame.to_world(p)))
                .collect();
            for o in &g.offsets {
                let shift = v3(eb.frame.dir_to_world(*o));
                let pts: Vec<DVec3> = line.iter().map(|p| *p + shift).collect();
                tube(
                    &mut by_color[i].1,
                    &pts,
                    g.bar.diameter / 2.0,
                    sides,
                    smooth,
                );
            }
        }
        // welded mesh: every wire, square (meshes have many thin wires)
        if !eb.sheets.is_empty() {
            let mut s = Solid::new(e.id, Category::Rebar, colors::REBAR_MESH);
            for w in eb.sheets.iter().flat_map(|s| &s.wires) {
                let pts = [v3(eb.frame.to_world(w.from)), v3(eb.frame.to_world(w.to))];
                tube(&mut s, &pts, w.diameter / 2.0, 4, false);
            }
            by_color.push((colors::REBAR_MESH, s));
        }
        out.extend(by_color.into_iter().map(|(_, s)| s));
    }
    out
}

/// The model's solids with its reinforcement (RFC 0011 §8): the concrete see-through so the
/// bars show inside it.
pub fn build_with_rebar(model: &Model) -> ModelGeometry {
    let mut g = build(model);
    let concrete: std::collections::BTreeSet<ElementId> = model
        .elements
        .values()
        .filter(|e| e.material.family == MaterialFamily::Concrete)
        .map(|e| e.id)
        .collect();
    for s in &mut g.solids {
        if concrete.contains(&s.element) {
            s.transparency = s.transparency.max(0.7);
        }
    }
    g.solids.extend(rebar_solids(model));
    g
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

/// The faces of a hexahedron piece, as arrays (for tests of the pieces' volumes).
#[cfg(test)]
pub(crate) fn hexahedron_faces(c: &[[f64; 3]; 8]) -> Vec<Vec<[f64; 3]>> {
    hexahedron(c)
        .into_iter()
        .map(|q| q.into_iter().map(|p| p.to_array()).collect())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};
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
        // less the holes of the fin plate's bolts through the web (RFC 0010): 16-gons
        let cn1 = m.resolve("CN1").unwrap();
        let holes = parts3d::connection_parts(m, &m.elements[&cn1]).holes;
        assert!(!holes.is_empty());
        let n = solids::parts::HOLE_SIDES as f64;
        let hole = |w: f64| n / 2.0 * (w / 2.0).powi(2) * (std::f64::consts::TAU / n).sin();
        let tw = parts3d::sizes(&m.elements[&sb1]).tw;
        let holed: f64 = holes.iter().map(|h| hole(h.width) * tw).sum();
        let expect = area * (6.0 - ts - te) - holed;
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
        // the stretch cut for the holes joins the rest without caps: the only faces square to
        // the axis are the two ends
        let f = parts3d::member_frame(
            &m.elements[&sb1],
            steel_domain::connection::MemberEnd::Start,
        )
        .unwrap();
        let (o, u) = (v3(f.o), v3(f.u));
        for face in &beam.faces {
            if face.normal.dot(u).abs() > 0.999 {
                let at = (face.verts[0] - o).dot(u);
                assert!(
                    (at - ts).abs() < 1e-7 || (at - (6.0 - te)).abs() < 1e-7,
                    "a cap inside the beam at {at}"
                );
            }
        }
        // the fin plate is a plate with the same holes
        let plate = g
            .solids
            .iter()
            .find(|x| x.element == cn1 && x.color == colors::PLATE)
            .unwrap();
        let spec =
            steel_domain::connection::ConnectionSpec::from_params(match &m.elements[&cn1].kind {
                ElementKind::Connection { params, .. } => params,
                _ => unreachable!(),
            })
            .unwrap();
        let [t, w, h] = spec.template.plate_size();
        let expect = t * w * h - holes.iter().map(|x| hole(x.width) * t).sum::<f64>();
        assert!(
            (plate.volume() - expect).abs() / expect < 1e-9,
            "{} vs {expect}",
            plate.volume()
        );
        // the fin plate: a plate solid, a bolt solid of cylinders, a weld solid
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
                ElementKind::Plate { outline, .. }
                | ElementKind::Slab { outline, .. }
                | ElementKind::Roof { outline, .. } => {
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

#[cfg(test)]
mod cuts {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use core_bim::Origin;

    /// A W310 framing into a W530 girder's web with a shear tab (RFC 0010 §6): `cope` given,
    /// the beam's solid and its volume.
    fn beam_into_girder(cope: Option<serde_json::Value>, beam_at: [f64; 2]) -> (Session, f64) {
        let mut spec = serde_json::json!({
            "template": "shear_tab", "at": "start", "plate_thickness": 0.010,
            "plate_height": 0.22,
            "bolts": {"bolt": {"standard": "ASTM A325", "diameter": 0.01905},
                      "rows": 3, "cols": 1, "pitch": 0.075, "gauge": 0.0},
            "weld": {"type": "fillet", "throat": 0.005, "length": 0.22}});
        if let Some(c) = cope {
            spec["cope"] = c;
        }
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            {"op": "create_member", "kind": "beam", "start": [0, 0, 3], "end": [8, 0, 3],
             "material": "A572-50", "section": {"type": "catalog", "designation": "W530x85"},
             "name": "G1", "level": "L1"},
            // the tops level: the axes are at the sections' centres
            {"op": "create_member", "kind": "beam", "start": [beam_at[0], 0, 3.1125],
             "end": [beam_at[1], 6, 3.1125], "material": "A572-50",
             "section": {"type": "catalog", "designation": "W310x38.7"},
             "name": "B1", "level": "L1"},
            {"op": "create_connection", "members": ["B1", "G1"], "material": "A36",
             "name": "CN1", "spec": spec},
        ]))
        .unwrap();
        let mut s = Session::new_in("t", "en-US", "br-abnt");
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let m = s.model();
        let b1 = m.elements.values().find(|e| e.label() == "B1").unwrap();
        let v = member_solid(m, b1).map(|x| x.volume()).unwrap_or(0.0);
        (s, v)
    }

    /// The beam goes on to the girder's web when it is coped, and loses the cope; without a
    /// cope it stops at the girder's flange tips, as before.
    #[test]
    fn a_beam_into_a_girder_is_coped() {
        let (s, coped) = beam_into_girder(None, [4.0, 4.0]);
        let m = s.model();
        let b1 = m.elements.values().find(|e| e.label() == "B1").unwrap();
        // the web face (10.3 / 2 mm) plus 12 mm, not the flange tip (83 mm) plus 12 mm
        let (t0, _) = parts3d::trims(m, b1);
        assert!((t0 - (0.0103 / 2.0 + 0.012)).abs() < 1e-6, "{t0}");
        let cn1 = m.elements.values().find(|e| e.label() == "CN1").unwrap();
        let cuts = parts3d::connection_parts(m, cn1).cuts;
        assert_eq!(
            cuts.len(),
            1,
            "a top cope only: both tops at the same level"
        );
        // 16.5 + 12 + 6 = 34.5 → 35 mm deep; 83 − 5.15 + 12 = 89.85 → 90 mm long
        let (depth, length) = cuts[0].size;
        assert!(
            (depth - 0.035).abs() < 1e-9 && (length - 0.090).abs() < 1e-9,
            "{depth} {length}"
        );
        // its volume: the uncut member minus the cope's corner of flange and web
        let (_, plain) = beam_into_girder(
            Some(serde_json::json!({"top": "none", "bottom": "none"})),
            [4.0, 4.0],
        );
        assert!(coped > 0.0 && plain > 0.0);
        let lost = plain - coped;
        // the coped beam is longer (from the web, not the flange tips) by 83 − 5.15 mm of
        // full section, less the cope (flange 165 × 9.7 and web 5.8 × 30.3, ~78 mm long)
        let area = 4.97e-3;
        let longer = (0.165 / 2.0 - 0.0103 / 2.0) * area;
        let reach = 0.090 + 0.0103 / 2.0 - (0.0103 / 2.0 + 0.012);
        let cope = reach * (0.165 * 0.0097 + 0.0058 * (0.035 - 0.0097));
        assert!(
            (lost - (cope - longer)).abs() < 0.03 * cope,
            "lost {lost}, cope {cope}, longer {longer}"
        );
        // and the shop drawing of the beam dimensions it
        let dxf = crate::drawings::detail_dxf(m, b1).unwrap();
        assert!(dxf.contains("cope 35x90"), "the cope on the elevation");
    }

    /// A flange cut leaves the web full depth to the girder's web.
    #[test]
    fn flange_cuts_keep_the_web() {
        let (s, _) = beam_into_girder(Some(serde_json::json!({"kind": "flange_cut"})), [4.0, 4.0]);
        let m = s.model();
        let cn1 = m.elements.values().find(|e| e.label() == "CN1").unwrap();
        let cuts = parts3d::connection_parts(m, cn1).cuts;
        assert_eq!(cuts.len(), 2);
        assert!(cuts.iter().all(|c| c.kind == parts3d::CutKind::FlangeCut));
    }

    /// A beam meeting its support at an angle is cut parallel to the support's face.
    #[test]
    fn skewed_beams_get_an_end_cut() {
        // B1 runs at about 34° off square to the girder
        let (s, v) = beam_into_girder(
            Some(serde_json::json!({"top": "none", "bottom": "none"})),
            [4.0, 8.0],
        );
        let m = s.model();
        let cn1 = m.elements.values().find(|e| e.label() == "CN1").unwrap();
        let cuts = parts3d::connection_parts(m, cn1).cuts;
        assert!(cuts.iter().any(|c| c.kind == parts3d::CutKind::EndCut));
        assert!(v > 0.0);
    }
}

#[cfg(test)]
mod perf {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use core_bim::Origin;

    /// RFC 0010's budget: a frame of 12 × 12 columns with 264 beams, each with an 8-bolt shear
    /// tab at both ends (4 224 bolts, all drilled through the plates and the beams' webs),
    /// builds its solids in under a second. Run with `cargo test --release -- --ignored`.
    #[test]
    #[ignore]
    fn a_frame_of_shear_tabs_builds_within_budget() {
        let n = 12;
        let x = |i: usize| i as f64 * 6.0;
        let mut cmds =
            vec![serde_json::json!({"op": "create_level", "name": "L0", "elevation": 0.0})];
        for i in 0..n {
            for j in 0..n {
                cmds.push(serde_json::json!({"op": "create_member", "kind": "column",
                    "start": [x(i), x(j), 0.0], "end": [x(i), x(j), 3.0], "material": "A572-50",
                    "section": {"type": "catalog", "designation": "W250x25.3"},
                    "name": format!("C{i}_{j}")}));
            }
        }
        let mut beams = 0;
        for i in 0..n {
            for j in 0..n {
                for (a, b) in [(i + 1, j), (i, j + 1)] {
                    if a >= n || b >= n {
                        continue;
                    }
                    beams += 1;
                    let name = format!("B{beams}");
                    cmds.push(serde_json::json!({"op": "create_member", "kind": "beam",
                        "start": [x(i), x(j), 3.0], "end": [x(a), x(b), 3.0], "material": "A572-50",
                        "section": {"type": "catalog", "designation": "W410x38.8"}, "name": name}));
                    for (at, col) in [("start", format!("C{i}_{j}")), ("end", format!("C{a}_{b}"))]
                    {
                        cmds.push(serde_json::json!({"op": "create_connection",
                            "members": [name, col], "material": "A36",
                            "spec": {"template": "shear_tab", "at": at, "plate_thickness": 0.01,
                                "plate_height": 0.3, "lever": 0.05,
                                "bolts": {"bolt": {"standard": "ASTM A325", "diameter": 0.02},
                                    "rows": 4, "cols": 2, "pitch": 0.07, "gauge": 0.07},
                                "weld": {"type": "fillet", "throat": 0.005, "length": 0.3}}}));
                    }
                }
            }
        }
        let cmds: Vec<Command> = cmds
            .into_iter()
            .map(|c| serde_json::from_value(c).unwrap())
            .collect();
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        for chunk in cmds.chunks(400) {
            s.execute(chunk, &h).unwrap();
        }
        let m = s.model();
        let t = std::time::Instant::now();
        let g = build(m);
        let took = t.elapsed();
        assert!(!g.solids.is_empty());
        if !cfg!(debug_assertions) {
            assert!(took.as_secs_f64() < 1.0, "{beams} beams built in {took:?}");
        }
    }

    /// RFC 0011 §8: with the reinforcement shown, every reinforced concrete element gets bar
    /// solids (picking them picks the element) and its concrete turns see-through; the bars'
    /// tubes follow the centrelines, bends included.
    #[test]
    fn reinforcement_is_drawn_inside_see_through_concrete() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let m = s.model();
        let g = build_with_rebar(m);
        let rebar: Vec<&Solid> = g
            .solids
            .iter()
            .filter(|s| s.category == Category::Rebar)
            .collect();
        for e in m.elements.values() {
            let has_bars = !crate::bars::element_bars(m, e).is_empty();
            assert_eq!(
                rebar.iter().any(|s| s.element == e.id),
                has_bars,
                "{}",
                e.label()
            );
        }
        assert!(
            g.solids
                .iter()
                .filter(|s| s.category != Category::Rebar)
                .all(|s| s.transparency >= 0.7)
        );
        // a beam's stirrups: one tube piece per straight leg or arc piece of each stirrup
        let b1 = m.elements.values().find(|e| e.label() == "B1").unwrap();
        let eb = crate::bars::element_bars(m, b1);
        let st = eb.groups.iter().find(|g| g.role == "stirrups").unwrap();
        let pieces = bar_polyline(&st.bar).len() - 1;
        let green = rebar
            .iter()
            .find(|s| s.element == b1.id && s.color == colors::REBAR_TRANSVERSE)
            .unwrap();
        // eight sides and two caps per piece
        assert_eq!(green.faces.len(), st.offsets.len() * pieces * (8 + 2));
        // the bends are drawn as arcs
        assert!(bar_polyline(&st.bar).len() > st.bar.points.len());
        // the bars lie in the beam: within its section (centred on the axis at z = 3) and
        // reaching into the columns at its ends
        let (lo, hi) = rebar
            .iter()
            .filter(|s| s.element == b1.id)
            .flat_map(|s| s.faces.iter().flat_map(|f| f.verts.iter().copied()))
            .fold(
                (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)),
                |(a, b), p| (a.min(p), b.max(p)),
            );
        assert!(lo.z >= 2.75 && hi.z <= 3.25, "{lo} {hi}");
        assert!(lo.x >= -0.1 && hi.x <= 5.1, "{lo} {hi}");
        assert!(lo.y >= -0.1 - 1e-6 && hi.y <= 0.1 + 1e-6, "{lo} {hi}");
    }

    /// RFC 0011 §8: the bars of a 10-storey building of 6 × 6 columns (about 50 000 bars)
    /// are generated and drawn in under 2 s (release builds).
    #[test]
    fn a_building_s_reinforcement_builds_quickly() {
        let mut cmds = vec![];
        let (n, span, storey) = (6, 5.0, 3.0);
        let col = serde_json::json!({"bars": {"count": 6, "diameter": 0.016},
            "tie_diameter": 0.005, "tie_spacing": 0.19, "cover": 0.03});
        let beam = serde_json::json!({"bottom": {"count": 3, "diameter": 0.0125},
            "top": {"count": 2, "diameter": 0.010}, "stirrup_diameter": 0.005,
            "stirrup_spacing": 0.15, "cover": 0.03});
        let slab = serde_json::json!({"bottom_x": {"diameter": 0.008, "spacing": 0.15},
            "bottom_y": {"diameter": 0.008, "spacing": 0.15},
            "top_x": {"diameter": 0.008, "spacing": 0.20},
            "top_y": {"diameter": 0.008, "spacing": 0.20}, "cover": 0.025});
        for k in 0..10 {
            let (z0, z1) = (k as f64 * storey, (k + 1) as f64 * storey);
            cmds.push(
                serde_json::json!({"op": "create_level", "name": format!("L{k}"), "elevation": z1}),
            );
            for i in 0..n {
                for j in 0..n {
                    let (x, y) = (i as f64 * span, j as f64 * span);
                    let name = format!("P{k}_{i}_{j}");
                    cmds.push(serde_json::json!({"op": "create_member", "kind": "column",
                        "start": [x, y, z0], "end": [x, y, z1], "material": "C30",
                        "section": {"type": "rectangular", "b": 0.30, "h": 0.40}, "name": name}));
                    cmds.push(serde_json::json!({"op": "set_extension", "element": name,
                        "key": "concrete.column_reinforcement", "value": col}));
                    for (di, dj, d) in [(1, 0, "x"), (0, 1, "y")] {
                        if i + di >= n || j + dj >= n {
                            continue;
                        }
                        let name = format!("V{k}_{i}_{j}{d}");
                        let (x1, y1) = ((i + di) as f64 * span, (j + dj) as f64 * span);
                        cmds.push(serde_json::json!({"op": "create_member", "kind": "beam",
                            "start": [x, y, z1], "end": [x1, y1, z1], "material": "C30",
                            "section": {"type": "rectangular", "b": 0.20, "h": 0.50}, "name": name}));
                        cmds.push(serde_json::json!({"op": "set_extension", "element": name,
                            "key": "concrete.reinforcement", "value": beam}));
                    }
                    if i + 1 < n && j + 1 < n {
                        let name = format!("L{k}_{i}_{j}");
                        cmds.push(
                            serde_json::json!({"op": "create_slab", "level": format!("L{k}"),
                            "outline": [[x, y], [x + span, y], [x + span, y + span], [x, y + span]],
                            "thickness": 0.12, "material": "C30", "name": name}),
                        );
                        cmds.push(serde_json::json!({"op": "set_extension", "element": name,
                            "key": "concrete.slab_reinforcement", "value": slab}));
                    }
                }
            }
        }
        let cmds: Vec<Command> = cmds
            .into_iter()
            .map(|c| serde_json::from_value(c).unwrap())
            .collect();
        let mut s = Session::new("t", "en-US");
        let h = ExecContext::local_human(Origin::Cli, "t");
        for chunk in cmds.chunks(400) {
            s.execute(chunk, &h).unwrap();
        }
        let m = s.model();
        let t = std::time::Instant::now();
        let solids = rebar_solids(m);
        let took = t.elapsed();
        let bars: usize = m
            .elements
            .values()
            .flat_map(|e| crate::bars::element_bars(m, e).groups)
            .map(|g| g.offsets.len())
            .sum();
        assert!(bars > 40_000, "{bars}");
        assert!(!solids.is_empty());
        if !cfg!(debug_assertions) {
            assert!(took.as_secs_f64() < 2.0, "{bars} bars built in {took:?}");
        }
    }
}
