//! Reference drawings of a level (underlays): the architect's DXF or DWG plan, laid under
//! the level's plan view to model on. An underlay belongs to one level and shows only in that
//! level's plan, never in 3D, in the analysis or in the deliverables.
//!
//! Its geometry is copied into the project at import (so the project opens the same on any
//! machine) as polylines and texts per layer, in metres in the drawing's own frame. The
//! placement (`offset`, `rotation`) maps that frame onto the model's plan: a point `p` of the
//! drawing lands at `offset + R(rotation) · p`. Moving or aligning an underlay changes only its
//! placement; the source path is kept to reload a revised drawing.

use serde::{Deserialize, Serialize};

use crate::Id;

/// A reference drawing laid under one level's plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Underlay {
    pub id: Id,
    /// The level whose plan shows it.
    pub level: Id,
    /// Shown in the navigator and the properties; the file name by default.
    pub name: String,
    /// The file it was read from, as given at import (to reload a revision).
    pub source: String,
    /// "dxf" or "dwg".
    pub format: String,
    /// Metres per drawing unit used at import (1 for metres, 0.001 for millimetres).
    pub unit_scale: f64,
    /// Where the drawing's origin lands in the model's plan (m).
    pub offset: [f64; 2],
    /// Counter-clockwise rotation of the drawing about its origin (degrees).
    pub rotation: f64,
    /// 0 (invisible) to 1 (opaque).
    pub opacity: f64,
    pub visible: bool,
    /// A locked underlay cannot be picked, moved or aligned in the view.
    pub locked: bool,
    pub layers: Vec<UnderlayLayer>,
}

/// One layer of a reference drawing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnderlayLayer {
    pub name: String,
    pub visible: bool,
    /// The layer's colour in the drawing, if it has a true or indexed one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    /// Open polylines in the drawing frame (m); arcs and circles come as short chords.
    pub polylines: Vec<Vec<[f64; 2]>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub texts: Vec<UnderlayText>,
}

/// A single-line text of a reference drawing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct UnderlayText {
    /// Insertion point, drawing frame (m).
    pub at: [f64; 2],
    /// Cap height (m).
    pub height: f64,
    /// Counter-clockwise, degrees, in the drawing frame.
    pub rotation: f64,
    pub text: String,
}

impl Underlay {
    /// The model plan point of a drawing point.
    pub fn to_model(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        [
            self.offset[0] + c * p[0] - s * p[1],
            self.offset[1] + s * p[0] + c * p[1],
        ]
    }

    /// The drawing point of a model plan point (inverse of [`Underlay::to_model`]).
    pub fn to_drawing(&self, p: [f64; 2]) -> [f64; 2] {
        let (s, c) = self.rotation.to_radians().sin_cos();
        let (x, y) = (p[0] - self.offset[0], p[1] - self.offset[1]);
        [c * x + s * y, -s * x + c * y]
    }

    /// Visible polylines in model plan coordinates.
    pub fn model_polylines(&self) -> impl Iterator<Item = Vec<[f64; 2]>> + '_ {
        self.layers
            .iter()
            .filter(|l| l.visible)
            .flat_map(|l| l.polylines.iter())
            .map(|pl| pl.iter().map(|p| self.to_model(*p)).collect())
    }

    /// Snap points of the visible layers, model plan coordinates: every vertex and the
    /// midpoint of every segment.
    pub fn snap_points(&self) -> Vec<[f64; 2]> {
        let mut out = Vec::new();
        for pl in self.model_polylines() {
            for w in pl.windows(2) {
                out.push([(w[0][0] + w[1][0]) / 2.0, (w[0][1] + w[1][1]) / 2.0]);
            }
            out.extend(pl);
        }
        out
    }

    /// Bounding box of the visible geometry in model plan coordinates, if any.
    pub fn extent(&self) -> Option<([f64; 2], [f64; 2])> {
        let mut lo = [f64::INFINITY; 2];
        let mut hi = [f64::NEG_INFINITY; 2];
        for p in self.model_polylines().flatten().chain(
            self.layers
                .iter()
                .filter(|l| l.visible)
                .flat_map(|l| l.texts.iter())
                .map(|t| self.to_model(t.at)),
        ) {
            for k in 0..2 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        lo[0].is_finite().then_some((lo, hi))
    }

    /// Number of polylines and texts, all layers.
    pub fn primitive_count(&self) -> usize {
        self.layers
            .iter()
            .map(|l| l.polylines.len() + l.texts.len())
            .sum()
    }

    /// Placement that takes the drawing points `from` (model plan, as currently placed) onto
    /// `to`: with one pair a move; with two pairs also a rotation about the first, the second
    /// pair setting the direction. Returns the new `(offset, rotation)`.
    pub fn aligned(&self, from: &[[f64; 2]], to: &[[f64; 2]]) -> Option<([f64; 2], f64)> {
        let (&a, &b) = (from.first()?, to.first()?);
        let mut rotation = self.rotation;
        if let (Some(a2), Some(b2)) = (from.get(1), to.get(1)) {
            let da = (a2[1] - a[1]).atan2(a2[0] - a[0]);
            let db = (b2[1] - b[1]).atan2(b2[0] - b[0]);
            if (a2[0] - a[0]).hypot(a2[1] - a[1]) > 1e-9
                && (b2[0] - b[0]).hypot(b2[1] - b[1]) > 1e-9
            {
                rotation = normalize_deg(self.rotation + (db - da).to_degrees());
            }
        }
        // the drawing point under `a` must land on `b` with the new rotation
        let p = self.to_drawing(a);
        let turned = Underlay {
            rotation,
            offset: [0.0, 0.0],
            ..self.clone_placement()
        };
        let q = turned.to_model(p);
        Some(([b[0] - q[0], b[1] - q[1]], rotation))
    }

    /// The placement alone (no geometry): cheap to build for transforms.
    fn clone_placement(&self) -> Underlay {
        Underlay {
            id: self.id,
            level: self.level,
            name: String::new(),
            source: String::new(),
            format: String::new(),
            unit_scale: self.unit_scale,
            offset: self.offset,
            rotation: self.rotation,
            opacity: self.opacity,
            visible: self.visible,
            locked: self.locked,
            layers: Vec::new(),
        }
    }
}

/// An angle in (-180, 180] degrees.
pub fn normalize_deg(a: f64) -> f64 {
    let r = a.rem_euclid(360.0);
    if r > 180.0 { r - 360.0 } else { r }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(offset: [f64; 2], rotation: f64) -> Underlay {
        Underlay {
            id: Id::new(),
            level: Id::new(),
            name: "A".into(),
            source: "a.dxf".into(),
            format: "dxf".into(),
            unit_scale: 1.0,
            offset,
            rotation,
            opacity: 0.6,
            visible: true,
            locked: false,
            layers: vec![UnderlayLayer {
                name: "0".into(),
                visible: true,
                color: None,
                polylines: vec![vec![[0.0, 0.0], [2.0, 0.0]]],
                texts: vec![],
            }],
        }
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-9 && (a[1] - b[1]).abs() < 1e-9
    }

    #[test]
    fn placement_round_trips() {
        let x = u([3.0, -1.0], 30.0);
        let p = [1.5, 2.5];
        assert!(close(x.to_drawing(x.to_model(p)), p));
        assert!(close(u([1.0, 1.0], 90.0).to_model([1.0, 0.0]), [1.0, 2.0]));
    }

    #[test]
    fn snap_points_hold_vertices_and_midpoints() {
        let pts = u([10.0, 0.0], 0.0).snap_points();
        for p in [[10.0, 0.0], [11.0, 0.0], [12.0, 0.0]] {
            assert!(pts.iter().any(|q| close(*q, p)), "{p:?}");
        }
    }

    #[test]
    fn one_pair_moves_two_pairs_also_turn() {
        let x = u([0.0, 0.0], 0.0);
        let (off, rot) = x.aligned(&[[2.0, 0.0]], &[[5.0, 5.0]]).unwrap();
        assert!(close(off, [3.0, 5.0]) && rot == 0.0);
        // the segment (0,0)-(2,0) onto (1,1)-(1,3): a quarter turn, origin on (1,1)
        let (off, rot) = x
            .aligned(&[[0.0, 0.0], [2.0, 0.0]], &[[1.0, 1.0], [1.0, 3.0]])
            .unwrap();
        let y = Underlay {
            offset: off,
            rotation: rot,
            ..x.clone()
        };
        assert!((rot - 90.0).abs() < 1e-9);
        assert!(close(y.to_model([0.0, 0.0]), [1.0, 1.0]));
        assert!(close(y.to_model([2.0, 0.0]), [1.0, 3.0]));
    }
}
