//! Geometric primitives and tolerances (formerly the `geom-kernel` crate).
//!
//! Global convention: SI units internally (m), Z up. Unit conversions happen only
//! at the edges (UI/CLI/MCP via the `i18n` crate).
//!
//! Phase 2+: solids (lightweight B-rep or meshes), work planes, sections/views, snaps.

use serde::{Deserialize, Serialize};

/// Modeling tolerances. Centralized so that every module agrees on what
/// "the same point" means (critical when deriving the analytical model).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tolerance {
    /// Distance below which two points are considered coincident (m).
    pub length: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self { length: 1e-4 } // 0.1 mm
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Point3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn distance(&self, o: &Point3) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2) + (self.z - o.z).powi(2)).sqrt()
    }

    pub fn approx_eq(&self, o: &Point3, tol: &Tolerance) -> bool {
        self.distance(o) <= tol.length
    }
}

impl From<[f64; 3]> for Point3 {
    fn from(a: [f64; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }
}

/// Axis of a member (beam, column, brace).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Line3 {
    pub start: Point3,
    pub end: Point3,
}

impl Line3 {
    pub const fn new(start: Point3, end: Point3) -> Self {
        Self { start, end }
    }

    pub fn length(&self) -> f64 {
        self.start.distance(&self.end)
    }

    /// Negligible horizontal projection => vertical member.
    pub fn is_vertical(&self, tol: &Tolerance) -> bool {
        let dx = self.end.x - self.start.x;
        let dy = self.end.y - self.start.y;
        (dx * dx + dy * dy).sqrt() <= tol.length
    }

    pub fn lower(&self) -> Point3 {
        if self.start.z <= self.end.z {
            self.start
        } else {
            self.end
        }
    }

    pub fn upper(&self) -> Point3 {
        if self.start.z <= self.end.z {
            self.end
        } else {
            self.start
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_basics() {
        let l = Line3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 3.0));
        assert!((l.length() - 3.0).abs() < 1e-12);
        assert!(l.is_vertical(&Tolerance::default()));
        assert_eq!(l.upper().z, 3.0);
    }
}
