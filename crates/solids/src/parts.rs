//! The parts of steel and timber connections: plates are oriented boxes
//! ([`Block`]), bolts and washers cylinders ([`Rod`]). Their faces go into a
//! [`crate::Solid`] with [`crate::Solid::add_polygons`].

use glam::{DVec2, DVec3};

/// Sides of the polygon approximating a cylinder's section.
const SIDES: usize = 12;

/// A box: its center, two square unit axes `x` and `y` (the third is
/// `x × y`) and its size along the three.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub center: DVec3,
    pub x: DVec3,
    pub y: DVec3,
    pub size: DVec3,
}

impl Block {
    pub fn z(&self) -> DVec3 {
        self.x.cross(self.y)
    }

    pub fn volume(&self) -> f64 {
        self.size.x * self.size.y * self.size.z
    }

    /// The six faces, wound outward.
    pub fn faces(&self) -> Vec<Vec<DVec3>> {
        let (x, y, z) = (
            self.x * (self.size.x / 2.0),
            self.y * (self.size.y / 2.0),
            self.z() * (self.size.z / 2.0),
        );
        let p = |i: f64, j: f64, k: f64| self.center + x * i + y * j + z * k;
        vec![
            vec![
                p(-1.0, -1.0, 1.0),
                p(1.0, -1.0, 1.0),
                p(1.0, 1.0, 1.0),
                p(-1.0, 1.0, 1.0),
            ],
            vec![
                p(-1.0, -1.0, -1.0),
                p(-1.0, 1.0, -1.0),
                p(1.0, 1.0, -1.0),
                p(1.0, -1.0, -1.0),
            ],
            vec![
                p(1.0, -1.0, -1.0),
                p(1.0, 1.0, -1.0),
                p(1.0, 1.0, 1.0),
                p(1.0, -1.0, 1.0),
            ],
            vec![
                p(-1.0, -1.0, -1.0),
                p(-1.0, -1.0, 1.0),
                p(-1.0, 1.0, 1.0),
                p(-1.0, 1.0, -1.0),
            ],
            vec![
                p(-1.0, 1.0, -1.0),
                p(-1.0, 1.0, 1.0),
                p(1.0, 1.0, 1.0),
                p(1.0, 1.0, -1.0),
            ],
            vec![
                p(-1.0, -1.0, -1.0),
                p(1.0, -1.0, -1.0),
                p(1.0, -1.0, 1.0),
                p(-1.0, -1.0, 1.0),
            ],
        ]
    }
}

/// A cylinder from `a` to `b`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rod {
    pub a: DVec3,
    pub b: DVec3,
    pub diameter: f64,
}

impl Rod {
    pub fn length(&self) -> f64 {
        self.a.distance(self.b)
    }

    /// The faces of the closed cylinder.
    pub fn faces(&self) -> Vec<Vec<DVec3>> {
        cylinder(self.a, self.b, self.diameter / 2.0)
    }
}

/// A bolt (or anchor bolt) and its washers.
#[derive(Debug, Clone, PartialEq)]
pub struct Bolt {
    pub shank: Rod,
    pub washers: Vec<Rod>,
}

impl Bolt {
    /// The faces of the shank and the washers.
    pub fn faces(&self) -> Vec<Vec<DVec3>> {
        std::iter::once(&self.shank)
            .chain(&self.washers)
            .flat_map(Rod::faces)
            .collect()
    }
}

/// A plate: one box, or several for a bent plate (a hanger's base and sides).
#[derive(Debug, Clone, PartialEq)]
pub struct Plate {
    pub blocks: Vec<Block>,
}

impl Plate {
    pub fn volume(&self) -> f64 {
        self.blocks.iter().map(Block::volume).sum()
    }

    /// The faces of every block.
    pub fn faces(&self) -> Vec<Vec<DVec3>> {
        self.blocks.iter().flat_map(Block::faces).collect()
    }
}

/// The faces of a closed frustum from `a` (radius `ra`) to `b` (radius `rb`).
pub fn frustum(a: DVec3, b: DVec3, ra: f64, rb: f64) -> Vec<Vec<DVec3>> {
    let Some(axis) = (b - a).try_normalize() else {
        return Vec::new();
    };
    let u = axis.any_orthonormal_vector();
    let v = axis.cross(u);
    let ring = |c: DVec3, r: f64| -> Vec<DVec3> {
        (0..SIDES)
            .map(|i| {
                let t = i as f64 / SIDES as f64 * std::f64::consts::TAU;
                c + (u * t.cos() + v * t.sin()) * r
            })
            .collect()
    };
    let (bottom, top) = (ring(a, ra), ring(b, rb));
    let mut faces = Vec::with_capacity(SIDES + 2);
    // Caps wound to face outwards: the bottom against the axis, the top along it.
    faces.push(bottom.iter().rev().copied().collect());
    faces.push(top.clone());
    for i in 0..SIDES {
        let j = (i + 1) % SIDES;
        faces.push(vec![bottom[i], bottom[j], top[j], top[i]]);
    }
    faces
}

/// The faces of a closed hexagonal prism from `a` to `b` (a bolt head or a nut), `across_flats`
/// wide, with two flats parallel to `flat` (projected square to the axis).
pub fn hex_prism(a: DVec3, b: DVec3, across_flats: f64, flat: DVec3) -> Vec<Vec<DVec3>> {
    let Some(axis) = (b - a).try_normalize() else {
        return Vec::new();
    };
    let u = (flat - axis * flat.dot(axis))
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector());
    let v = axis.cross(u);
    // corners on the circumscribed circle, at 0°, 60°, … from u: the flats between 60° and
    // 120° and between 240° and 300° are parallel to u
    let r = across_flats / 3f64.sqrt();
    let ring = |c: DVec3| -> Vec<DVec3> {
        (0..6)
            .map(|i| {
                let t = i as f64 * std::f64::consts::FRAC_PI_3;
                c + (u * t.cos() + v * t.sin()) * r
            })
            .collect()
    };
    let (bottom, top) = (ring(a), ring(b));
    let mut faces = Vec::with_capacity(8);
    faces.push(bottom.iter().rev().copied().collect());
    faces.push(top.clone());
    for i in 0..6 {
        let j = (i + 1) % 6;
        faces.push(vec![bottom[i], bottom[j], top[j], top[i]]);
    }
    faces
}

/// The faces of a closed cylinder of `radius` from `a` to `b`.
pub fn cylinder(a: DVec3, b: DVec3, radius: f64) -> Vec<Vec<DVec3>> {
    frustum(a, b, radius, radius)
}

/// Sides of the polygon approximating a bolt hole (a half-circle of a slot takes half).
pub const HOLE_SIDES: usize = 16;

/// The outline of a bolt hole around `center`, square to `axis`: a circle `width` across, or
/// a slot `length` long along `slot` (projected square to the axis) when longer than wide.
/// Counter-clockwise seen from the tip of `axis`.
pub fn hole_ring(center: DVec3, axis: DVec3, width: f64, length: f64, slot: DVec3) -> Vec<DVec3> {
    let Some(n) = axis.try_normalize() else {
        return Vec::new();
    };
    let u = (slot - n * slot.dot(n))
        .try_normalize()
        .unwrap_or_else(|| n.any_orthonormal_vector());
    let v = n.cross(u);
    let r = width / 2.0;
    let half = ((length - width) / 2.0).max(0.0);
    let at = |c: DVec3, t: f64| c + (u * t.cos() + v * t.sin()) * r;
    if half < 1e-9 {
        return (0..HOLE_SIDES)
            .map(|i| at(center, i as f64 * std::f64::consts::TAU / HOLE_SIDES as f64))
            .collect();
    }
    // two half-circles joined by straight sides: the end at +u from -90° to 90°, then the
    // end at -u from 90° to 270°
    let k = HOLE_SIDES / 2;
    let mut ring = Vec::with_capacity(2 * (k + 1));
    for (c, from) in [
        (center + u * half, -std::f64::consts::FRAC_PI_2),
        (center - u * half, std::f64::consts::FRAC_PI_2),
    ] {
        for i in 0..=k {
            ring.push(at(c, from + i as f64 * std::f64::consts::PI / k as f64));
        }
    }
    ring
}

/// Unit normal of a polygon's winding (Newell's method), if it has an area.
fn ring_normal(ring: &[DVec3]) -> Option<DVec3> {
    let n = ring.len();
    (0..n)
        .map(|i| {
            let (a, b) = (ring[i], ring[(i + 1) % n]);
            DVec3::new(
                (a.y - b.y) * (a.z + b.z),
                (a.z - b.z) * (a.x + b.x),
                (a.x - b.x) * (a.y + b.y),
            )
        })
        .sum::<DVec3>()
        .try_normalize()
}

/// The faces of a closed prism: the plane polygon `ring` (any winding) swept by `along`.
pub fn prism(ring: &[DVec3], along: DVec3) -> Vec<Vec<DVec3>> {
    let Some(n) = ring_normal(ring) else {
        return Vec::new();
    };
    let ring: Vec<DVec3> = if n.dot(along) < 0.0 {
        ring.iter().rev().copied().collect()
    } else {
        ring.to_vec()
    };
    let mut faces = Vec::with_capacity(ring.len() + 2);
    faces.push(ring.iter().rev().copied().collect());
    faces.push(ring.iter().map(|p| *p + along).collect());
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        faces.push(vec![a, b, b + along, a + along]);
    }
    faces
}

/// The faces of a plate: the plane polygon `outline` (any winding) with the holes `holes`
/// (rings in or near its plane, projected onto it) swept by `along`, its thickness. Holes not
/// wholly inside the outline are left out.
pub fn plate_with_holes(outline: &[DVec3], holes: &[Vec<DVec3>], along: DVec3) -> Vec<Vec<DVec3>> {
    let Some(mut n) = ring_normal(outline) else {
        return Vec::new();
    };
    let mut outline = outline.to_vec();
    if n.dot(along) < 0.0 {
        outline.reverse();
        n = -n;
    }
    let o = outline[0];
    let Some(e1) = (outline[1] - o).try_normalize() else {
        return prism(&outline, along);
    };
    let e2 = n.cross(e1);
    let to2 = |p: DVec3| DVec2::new((p - o).dot(e1), (p - o).dot(e2));
    let to3 = |p: DVec2| o + e1 * p.x + e2 * p.y;
    let outer: Vec<DVec2> = outline.iter().map(|p| to2(*p)).collect();
    // each hole clockwise, as the walls below expect
    let inner: Vec<Vec<DVec2>> = holes
        .iter()
        .map(|h| h.iter().map(|p| to2(*p)).collect::<Vec<_>>())
        .filter(|h| h.len() >= 3 && h.iter().all(|p| crate::polygon::contains(&outer, *p)))
        .map(|mut h| {
            if crate::polygon::signed_area(&h) > 0.0 {
                h.reverse();
            }
            h
        })
        .collect();
    let tris = crate::polygon::triangulate_with_holes(&outer, &inner);
    if tris.is_empty() {
        return prism(&outline, along);
    }
    let mut faces = Vec::with_capacity(2 * tris.len() + outer.len() + inner.len() * HOLE_SIDES);
    for t in &tris {
        faces.push(t.iter().rev().map(|p| to3(*p)).collect());
        faces.push(t.iter().map(|p| to3(*p) + along).collect());
    }
    // the outline's sides face out of it, a hole's walls into the hole
    for ring in std::iter::once(&outer).chain(&inner) {
        for i in 0..ring.len() {
            let (a, b) = (to3(ring[i]), to3(ring[(i + 1) % ring.len()]));
            faces.push(vec![a, b, b + along, a + along]);
        }
    }
    faces
}

/// A straight hole to drill through a solid: its axis from `from` to `to` and its section (as
/// [`hole_ring`]).
#[derive(Debug, Clone, Copy)]
pub struct Drill {
    pub from: DVec3,
    pub to: DVec3,
    pub width: f64,
    pub length: f64,
    pub slot: DVec3,
}

/// The faces of the closed solid `faces` with the holes `drills` through it, without a boolean:
/// each plane face a hole's axis crosses square to it gets the hole's outline as a hole of its
/// own, and walls join where the hole goes in to where it comes out. Holes that cross none of
/// the faces leave the solid as it is. `None` when a hole cannot be drilled so (its outline
/// over a face's edge, a slanted face, an entry without an exit): then a boolean is needed.
/// Each polygon comes with the face it is part of, or `None` for the holes' walls.
pub fn drill(faces: &[Vec<DVec3>], drills: &[Drill]) -> Option<Vec<(Option<usize>, Vec<DVec3>)>> {
    // per face, the hole outlines cut in it
    let mut cut_in: Vec<Vec<Vec<DVec3>>> = vec![Vec::new(); faces.len()];
    let mut walls: Vec<Vec<DVec3>> = Vec::new();
    for d in drills {
        let Some(axis) = (d.to - d.from).try_normalize() else {
            continue;
        };
        let reach = (d.to - d.from).length();
        // where the axis crosses each face: (distance along it, face, going in)
        let mut hits: Vec<(f64, usize, bool)> = Vec::new();
        for (fi, face) in faces.iter().enumerate() {
            let Some(n) = ring_normal(face) else { continue };
            let cos = n.dot(axis);
            let t = (face[0] - d.from).dot(n) / cos;
            if cos.abs() < 1e-9 || !(0.0..=reach).contains(&t) {
                continue;
            }
            let p = d.from + axis * t;
            let (e1, e2) = crate::plane_axes(n);
            let to2 = |q: DVec3| DVec2::new((q - p).dot(e1), (q - p).dot(e2));
            let poly: Vec<DVec2> = face.iter().map(|q| to2(*q)).collect();
            if !crate::polygon::contains(&poly, DVec2::ZERO) {
                continue;
            }
            if cos.abs() < 1.0 - 1e-6 {
                return None; // a slanted face: its outline would not be the hole's
            }
            let ring = hole_ring(p, axis, d.width, d.length, d.slot);
            if !ring
                .iter()
                .all(|q| crate::polygon::contains(&poly, to2(*q)))
            {
                return None; // over the face's edge
            }
            hits.push((t, fi, cos < 0.0));
        }
        hits.sort_by(|a, b| a.0.total_cmp(&b.0));
        if !hits.len().is_multiple_of(2) {
            return None;
        }
        for pair in hits.chunks(2) {
            let [(t0, f0, true), (t1, f1, false)] = pair else {
                return None;
            };
            let a = hole_ring(d.from + axis * *t0, axis, d.width, d.length, d.slot);
            let b = hole_ring(d.from + axis * *t1, axis, d.width, d.length, d.slot);
            for i in 0..a.len() {
                let j = (i + 1) % a.len();
                // counter-clockwise about the axis: this way round faces into the hole
                walls.push(vec![a[i], b[i], b[j], a[j]]);
            }
            cut_in[*f0].push(a);
            cut_in[*f1].push(b);
        }
    }
    let mut out = Vec::with_capacity(faces.len() + walls.len());
    for (fi, (face, holes)) in faces.iter().zip(cut_in).enumerate() {
        if holes.is_empty() {
            out.push((Some(fi), face.clone()));
            continue;
        }
        let n = ring_normal(face)?;
        let o = face[0];
        let e1 = (face[1] - o).try_normalize()?;
        let e2 = n.cross(e1);
        let to2 = |q: DVec3| DVec2::new((q - o).dot(e1), (q - o).dot(e2));
        let to3 = |q: DVec2| o + e1 * q.x + e2 * q.y;
        let outer: Vec<DVec2> = face.iter().map(|q| to2(*q)).collect();
        let inner: Vec<Vec<DVec2>> = holes
            .iter()
            .map(|h| {
                let mut h: Vec<DVec2> = h.iter().map(|q| to2(*q)).collect();
                if crate::polygon::signed_area(&h) > 0.0 {
                    h.reverse();
                }
                h
            })
            .collect();
        let tris = crate::polygon::triangulate_with_holes(&outer, &inner);
        if tris.is_empty() {
            return None;
        }
        out.extend(
            tris.iter()
                .map(|t| (Some(fi), t.iter().map(|q| to3(*q)).collect())),
        );
    }
    out.extend(walls.into_iter().map(|w| (None, w)));
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Category, ElementId, Solid};

    #[test]
    fn a_hex_prism_is_closed_and_outward() {
        let mut s = Solid::new(
            ElementId(uuid::Uuid::from_u128(1)),
            Category::Connection,
            [0; 3],
        );
        let (a, b, sw) = (DVec3::ZERO, DVec3::new(0.0, 0.0, 0.02), 0.03);
        s.add_polygons(hex_prism(a, b, sw, DVec3::X));
        assert_eq!(s.faces.len(), 8);
        // area of a hexagon s wide across flats: (√3 / 2) s²
        let v = 3f64.sqrt() / 2.0 * sw * sw * 0.02;
        assert!((s.volume() - v).abs() < 1e-12, "{} vs {v}", s.volume());
    }

    fn solid(faces: Vec<Vec<DVec3>>) -> Solid {
        let mut s = Solid::new(
            ElementId(uuid::Uuid::from_u128(1)),
            Category::Connection,
            [0; 3],
        );
        s.add_polygons(faces);
        s
    }

    /// Area of a plane ring.
    fn ring_area(r: &[DVec3]) -> f64 {
        let n = r.len();
        (0..n)
            .map(|i| r[i].cross(r[(i + 1) % n]))
            .sum::<DVec3>()
            .length()
            / 2.0
    }

    /// A round hole is a regular polygon of its width; a slot is as long as asked, along its
    /// direction, and as wide as the bolt's hole.
    #[test]
    fn hole_rings_are_round_or_slotted() {
        let c = DVec3::new(1.0, 2.0, 3.0);
        let round = hole_ring(c, DVec3::Z, 0.022, 0.022, DVec3::X);
        assert_eq!(round.len(), HOLE_SIDES);
        assert!(round.iter().all(|p| (p.distance(c) - 0.011).abs() < 1e-12));
        let slot = hole_ring(c, DVec3::Z, 0.022, 0.05, DVec3::X);
        let xs = slot.iter().map(|p| p.x - c.x);
        let (lo, hi) = xs.fold((f64::MAX, f64::MIN), |(a, b), x| (a.min(x), b.max(x)));
        assert!((hi - lo - 0.05).abs() < 1e-12 && (hi + lo).abs() < 1e-12);
        let ys = slot.iter().map(|p| p.y - c.y);
        let (lo, hi) = ys.fold((f64::MAX, f64::MIN), |(a, b), y| (a.min(y), b.max(y)));
        assert!((hi - lo - 0.022).abs() < 1e-12);
        // counter-clockwise about the axis
        assert!(ring_normal(&slot).unwrap().dot(DVec3::Z) > 0.99);
    }

    /// Drilling a web-like slab: the volume drops by the holes, it stays closed and outward,
    /// a hole that misses changes nothing, and a hole over an edge or through a slanted face
    /// asks for a boolean.
    #[test]
    fn drilling_through_plane_faces() {
        let slab = Block {
            center: DVec3::ZERO,
            x: DVec3::X,
            y: DVec3::Y,
            size: DVec3::new(0.4, 0.3, 0.008),
        }
        .faces();
        let drill = |c: DVec3, len: f64| Drill {
            from: c + DVec3::Z * 0.02,
            to: c - DVec3::Z * 0.03,
            width: 0.022,
            length: len,
            slot: DVec3::X,
        };
        let holes = [
            drill(DVec3::ZERO, 0.022),
            drill(DVec3::new(0.1, 0.05, 0.0), 0.05),
        ];
        let drilled = super::drill(&slab, &holes).unwrap();
        // the two faces holed, in triangles; the walls of the round hole and of the slot
        assert_eq!(
            drilled.iter().filter(|(f, _)| f.is_none()).count(),
            HOLE_SIDES + HOLE_SIDES + 2
        );
        let s = solid(drilled.into_iter().map(|(_, p)| p).collect());
        let open: f64 = holes
            .iter()
            .map(|d| ring_area(&hole_ring(DVec3::ZERO, DVec3::Z, d.width, d.length, d.slot)))
            .sum();
        let v = (0.4 * 0.3 - open) * 0.008;
        assert!((s.volume() - v).abs() < 1e-12, "{} vs {v}", s.volume());
        // a hole beside the slab
        let missed = super::drill(&slab, &[drill(DVec3::new(0.5, 0.0, 0.0), 0.022)]).unwrap();
        assert!(missed.iter().enumerate().all(|(i, (f, _))| *f == Some(i)));
        let s = solid(missed.into_iter().map(|(_, p)| p).collect());
        assert!((s.volume() - 0.4 * 0.3 * 0.008).abs() < 1e-12);
        // over the edge
        assert!(super::drill(&slab, &[drill(DVec3::new(0.195, 0.0, 0.0), 0.022)]).is_none());
        // slanted
        let mut tilted = drill(DVec3::ZERO, 0.022);
        tilted.to += DVec3::X * 0.01;
        assert!(super::drill(&slab, &[tilted]).is_none());
    }

    /// A prism is closed and outward whichever way its ring winds.
    #[test]
    fn a_prism_is_closed_and_outward() {
        let sq = [
            DVec3::ZERO,
            DVec3::new(0.0, 0.2, 0.0),
            DVec3::new(0.1, 0.2, 0.0),
            DVec3::new(0.1, 0.0, 0.0),
        ];
        for along in [DVec3::Z * 0.01, -DVec3::Z * 0.01] {
            let s = solid(prism(&sq, along));
            assert!((s.volume() - 0.1 * 0.2 * 0.01).abs() < 1e-12);
        }
    }

    /// A plate with holes has the volume of its outline less its holes' and stays closed and
    /// outward; a hole crossing the outline is left out.
    #[test]
    fn a_plate_keeps_its_holes() {
        let outline = [
            DVec3::ZERO,
            DVec3::new(0.2, 0.0, 0.0),
            DVec3::new(0.2, 0.3, 0.0),
            DVec3::new(0.0, 0.3, 0.0),
        ];
        let holes = vec![
            hole_ring(
                DVec3::new(0.05, 0.05, 0.0),
                DVec3::Z,
                0.022,
                0.022,
                DVec3::X,
            ),
            hole_ring(DVec3::new(0.1, 0.2, 0.0), -DVec3::Z, 0.022, 0.06, DVec3::Y),
            // across the edge: left out
            hole_ring(DVec3::new(0.2, 0.1, 0.0), DVec3::Z, 0.022, 0.022, DVec3::X),
        ];
        let t = 0.012;
        let holed: f64 = holes[..2].iter().map(|h| ring_area(h)).sum();
        for along in [DVec3::Z * t, -DVec3::Z * t] {
            let s = solid(plate_with_holes(&outline, &holes, along));
            let v = (0.2 * 0.3 - holed) * t;
            assert!((s.volume() - v).abs() < 1e-12, "{} vs {v}", s.volume());
            // the walls of two holes and the four sides
            let walls = s.faces.iter().filter(|f| f.normal.z.abs() < 1e-9).count();
            assert_eq!(walls, 4 + HOLE_SIDES + HOLE_SIDES + 2);
        }
    }

    #[test]
    fn a_block_is_closed_and_outward() {
        let b = Block {
            center: DVec3::new(1.0, 2.0, 3.0),
            x: DVec3::new(0.6, 0.8, 0.0),
            y: DVec3::Z,
            size: DVec3::new(0.3, 0.2, 0.01),
        };
        let mut s = Solid::new(
            ElementId(uuid::Uuid::from_u128(1)),
            Category::Connection,
            [0; 3],
        );
        s.add_polygons(b.faces());
        assert_eq!(s.faces.len(), 6);
        assert!(
            (s.volume() - 0.3 * 0.2 * 0.01).abs() < 1e-12,
            "{}",
            s.volume()
        );
    }
}
