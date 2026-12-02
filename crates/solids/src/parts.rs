//! The parts of steel and timber connections: plates are oriented boxes
//! ([`Block`]), bolts and washers cylinders ([`Rod`]). Their faces go into a
//! [`crate::Solid`] with [`crate::Solid::add_polygons`].

use glam::DVec3;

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
