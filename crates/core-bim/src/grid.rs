//! Free grid lines and the grid's intersections.
//!
//! A grid line is either an axis of the orthogonal grid (`GridLine::shape` is `None`: infinite,
//! parallel to X or Y at its `offset`) or a free one: a straight segment in any direction or an
//! arc (`GridShape`), made by the parallel, perpendicular, sector and arc tools. Every crossing
//! of two grid lines is a reference point of the grid (`Model::grid_nodes`): columns are placed
//! on them, and beams run between consecutive ones along a line.

use serde::{Deserialize, Serialize};

use crate::{GridDirection, GridLine, Id, Model};

/// The geometry of a free grid line, in plan (m, degrees counter-clockwise from +X).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum GridShape {
    /// A straight segment from `start` to `end`.
    Line { start: [f64; 2], end: [f64; 2] },
    /// An arc of a circle from `start_angle` to `end_angle`, counter-clockwise; a full circle
    /// when they are 360° apart.
    Arc {
        center: [f64; 2],
        radius: f64,
        start_angle: f64,
        end_angle: f64,
    },
}

/// A grid line as plan geometry: what intersections and drawing need.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GridCurve {
    /// A line through `point` along the unit vector `dir`, between parameters `t0` and `t1`
    /// (`±∞` for the orthogonal axes).
    Line {
        point: [f64; 2],
        dir: [f64; 2],
        t0: f64,
        t1: f64,
    },
    /// An arc, angles in radians, `a1 > a0`.
    Arc {
        center: [f64; 2],
        radius: f64,
        a0: f64,
        a1: f64,
    },
}

/// A crossing of two grid lines: a reference point for columns and beam ends.
#[derive(Debug, Clone, PartialEq)]
pub struct GridNode {
    pub at: [f64; 2],
    /// Every grid line through the point (two or more).
    pub lines: Vec<Id>,
}

const EPS: f64 = 1e-7;

impl GridShape {
    /// Checks a shape: finite numbers, a segment of some length, a positive radius and an
    /// arc of some angle.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            GridShape::Line { start, end } => {
                if !start.iter().chain(&end).all(|v| v.is_finite()) {
                    return Err("grid line points must be finite".into());
                }
                if (end[0] - start[0]).hypot(end[1] - start[1]) < 1e-3 {
                    return Err("a grid line needs two distinct points".into());
                }
            }
            GridShape::Arc {
                center,
                radius,
                start_angle,
                end_angle,
            } => {
                if !(center.iter().all(|v| v.is_finite())
                    && radius.is_finite()
                    && start_angle.is_finite()
                    && end_angle.is_finite())
                {
                    return Err("arc values must be finite".into());
                }
                if radius < 1e-3 {
                    return Err("an arc needs a positive radius".into());
                }
                let sweep = end_angle - start_angle;
                if !(0.01..=360.0 + 1e-9).contains(&sweep) {
                    return Err("an arc sweeps more than 0° and up to 360° counter-clockwise from its start angle".into());
                }
            }
        }
        Ok(())
    }

    pub fn curve(&self) -> GridCurve {
        match *self {
            GridShape::Line { start, end } => {
                let len = (end[0] - start[0]).hypot(end[1] - start[1]);
                GridCurve::Line {
                    point: start,
                    dir: [(end[0] - start[0]) / len, (end[1] - start[1]) / len],
                    t0: 0.0,
                    t1: len,
                }
            }
            GridShape::Arc {
                center,
                radius,
                start_angle,
                end_angle,
            } => GridCurve::Arc {
                center,
                radius,
                a0: start_angle.to_radians(),
                a1: end_angle.to_radians(),
            },
        }
    }
}

impl GridLine {
    /// Its plan geometry: a free shape, or an orthogonal axis (infinite).
    pub fn curve(&self) -> GridCurve {
        match &self.shape {
            Some(s) => s.curve(),
            None => match self.direction {
                GridDirection::X => GridCurve::Line {
                    point: [self.offset, 0.0],
                    dir: [0.0, 1.0],
                    t0: f64::NEG_INFINITY,
                    t1: f64::INFINITY,
                },
                GridDirection::Y => GridCurve::Line {
                    point: [0.0, self.offset],
                    dir: [1.0, 0.0],
                    t0: f64::NEG_INFINITY,
                    t1: f64::INFINITY,
                },
            },
        }
    }
}

impl GridCurve {
    /// The point at parameter `t` (a length along a line, an angle in radians on an arc).
    pub fn at(&self, t: f64) -> [f64; 2] {
        match *self {
            GridCurve::Line { point, dir, .. } => [point[0] + dir[0] * t, point[1] + dir[1] * t],
            GridCurve::Arc { center, radius, .. } => {
                [center[0] + radius * t.cos(), center[1] + radius * t.sin()]
            }
        }
    }

    /// A finite curve as a polyline (arcs in chords of at most 3°); `None` for the infinite
    /// orthogonal axes.
    pub fn points(&self) -> Option<Vec<[f64; 2]>> {
        match *self {
            GridCurve::Line { t0, t1, .. } if t0.is_finite() && t1.is_finite() => {
                Some(vec![self.at(t0), self.at(t1)])
            }
            GridCurve::Line { .. } => None,
            GridCurve::Arc { a0, a1, .. } => {
                let n = (((a1 - a0).to_degrees() / 3.0).ceil() as usize).clamp(2, 240);
                Some(
                    (0..=n)
                        .map(|k| self.at(a0 + (a1 - a0) * k as f64 / n as f64))
                        .collect(),
                )
            }
        }
    }

    /// The parameter of a point on the curve, if it lies on it (within `tol`, m).
    pub fn param(&self, p: [f64; 2], tol: f64) -> Option<f64> {
        match *self {
            GridCurve::Line { point, dir, t0, t1 } => {
                let (dx, dy) = (p[0] - point[0], p[1] - point[1]);
                let t = dx * dir[0] + dy * dir[1];
                let off = (dx * dir[1] - dy * dir[0]).abs();
                (off <= tol && t >= t0 - tol && t <= t1 + tol).then_some(t)
            }
            GridCurve::Arc {
                center,
                radius,
                a0,
                a1,
            } => {
                let (dx, dy) = (p[0] - center[0], p[1] - center[1]);
                if (dx.hypot(dy) - radius).abs() > tol {
                    return None;
                }
                let a = angle_in(dy.atan2(dx), a0);
                let slack = tol / radius;
                (a <= a1 + slack).then_some(a)
            }
        }
    }

    /// Points where two grid curves cross.
    pub fn intersect(&self, other: &GridCurve) -> Vec<[f64; 2]> {
        let raw = match (self, other) {
            (
                GridCurve::Line {
                    point: p, dir: d, ..
                },
                GridCurve::Line {
                    point: q, dir: e, ..
                },
            ) => {
                let den = d[0] * e[1] - d[1] * e[0];
                if den.abs() < EPS {
                    vec![]
                } else {
                    let t = ((q[0] - p[0]) * e[1] - (q[1] - p[1]) * e[0]) / den;
                    vec![[p[0] + d[0] * t, p[1] + d[1] * t]]
                }
            }
            (GridCurve::Line { point, dir, .. }, GridCurve::Arc { center, radius, .. })
            | (GridCurve::Arc { center, radius, .. }, GridCurve::Line { point, dir, .. }) => {
                line_circle(*point, *dir, *center, *radius)
            }
            (
                GridCurve::Arc {
                    center: c1,
                    radius: r1,
                    ..
                },
                GridCurve::Arc {
                    center: c2,
                    radius: r2,
                    ..
                },
            ) => circle_circle(*c1, *r1, *c2, *r2),
        };
        // keep the points that lie within both curves' extents
        raw.into_iter()
            .filter(|p| self.param(*p, 1e-6).is_some() && other.param(*p, 1e-6).is_some())
            .collect()
    }
}

/// `a` moved by whole turns into `[a0, a0 + 2π)`.
fn angle_in(a: f64, a0: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    a0 + (a - a0).rem_euclid(tau)
}

fn line_circle(p: [f64; 2], d: [f64; 2], c: [f64; 2], r: f64) -> Vec<[f64; 2]> {
    let (fx, fy) = (p[0] - c[0], p[1] - c[1]);
    let b = fx * d[0] + fy * d[1];
    let k = fx * fx + fy * fy - r * r;
    let disc = b * b - k;
    if disc < -EPS {
        return vec![];
    }
    let s = disc.max(0.0).sqrt();
    let mut out = vec![[p[0] + d[0] * (-b - s), p[1] + d[1] * (-b - s)]];
    if s > EPS {
        out.push([p[0] + d[0] * (-b + s), p[1] + d[1] * (-b + s)]);
    }
    out
}

fn circle_circle(c1: [f64; 2], r1: f64, c2: [f64; 2], r2: f64) -> Vec<[f64; 2]> {
    let (dx, dy) = (c2[0] - c1[0], c2[1] - c1[1]);
    let d = dx.hypot(dy);
    if d < EPS || d > r1 + r2 + EPS || d < (r1 - r2).abs() - EPS {
        return vec![];
    }
    let a = (r1 * r1 - r2 * r2 + d * d) / (2.0 * d);
    let h = (r1 * r1 - a * a).max(0.0).sqrt();
    let (mx, my) = (c1[0] + a * dx / d, c1[1] + a * dy / d);
    let mut out = vec![[mx - h * dy / d, my + h * dx / d]];
    if h > EPS {
        out.push([mx + h * dy / d, my - h * dx / d]);
    }
    out
}

impl Model {
    /// The crossings of the grid lines, each once, with every line through it; sorted by Y
    /// then X.
    pub fn grid_nodes(&self) -> Vec<GridNode> {
        let lines: Vec<(Id, GridCurve)> = self.grids.values().map(|g| (g.id, g.curve())).collect();
        let mut nodes: Vec<GridNode> = Vec::new();
        for (i, (a, ca)) in lines.iter().enumerate() {
            for (b, cb) in &lines[i + 1..] {
                for p in ca.intersect(cb) {
                    match nodes
                        .iter_mut()
                        .find(|n| (n.at[0] - p[0]).hypot(n.at[1] - p[1]) < 1e-4)
                    {
                        Some(n) => {
                            for id in [a, b] {
                                if !n.lines.contains(id) {
                                    n.lines.push(*id);
                                }
                            }
                        }
                        None => nodes.push(GridNode {
                            at: p,
                            lines: vec![*a, *b],
                        }),
                    }
                }
            }
        }
        nodes.sort_by(|a, b| {
            a.at[1]
                .total_cmp(&b.at[1])
                .then(a.at[0].total_cmp(&b.at[0]))
        });
        nodes
    }

    /// The crossings along one grid line, in order along it.
    pub fn grid_nodes_on(&self, line: Id) -> Vec<[f64; 2]> {
        let Some(curve) = self.grids.get(&line).map(|g| g.curve()) else {
            return vec![];
        };
        let mut pts: Vec<(f64, [f64; 2])> = self
            .grid_nodes()
            .into_iter()
            .filter(|n| n.lines.contains(&line))
            .filter_map(|n| curve.param(n.at, 1e-4).map(|t| (t, n.at)))
            .collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        pts.into_iter().map(|p| p.1).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(m: &mut Model, name: &str, direction: GridDirection, offset: f64) -> Id {
        let g = GridLine {
            id: Id::new(),
            name: name.into(),
            direction,
            offset,
            shape: None,
        };
        let id = g.id;
        m.grids.insert(id, g);
        id
    }

    fn free(m: &mut Model, name: &str, shape: GridShape) -> Id {
        let g = GridLine {
            id: Id::new(),
            name: name.into(),
            direction: GridDirection::X,
            offset: 0.0,
            shape: Some(shape),
        };
        let id = g.id;
        m.grids.insert(id, g);
        id
    }

    fn close(a: [f64; 2], b: [f64; 2]) -> bool {
        (a[0] - b[0]).hypot(a[1] - b[1]) < 1e-6
    }

    #[test]
    fn an_orthogonal_grid_has_a_node_at_every_crossing() {
        let mut m = Model::new("t", "en-US");
        for (k, x) in [0.0, 5.0, 11.0].into_iter().enumerate() {
            axis(&mut m, &format!("{}", k + 1), GridDirection::X, x);
        }
        let a = axis(&mut m, "A", GridDirection::Y, 0.0);
        axis(&mut m, "B", GridDirection::Y, 6.0);
        let nodes = m.grid_nodes();
        assert_eq!(nodes.len(), 6);
        assert!(close(nodes[0].at, [0.0, 0.0]) && close(nodes[5].at, [11.0, 6.0]));
        let on_a = m.grid_nodes_on(a);
        assert_eq!(on_a.len(), 3);
        assert!(close(on_a[1], [5.0, 0.0]));
    }

    #[test]
    fn segments_cross_only_within_their_ends() {
        let mut m = Model::new("t", "en-US");
        free(
            &mut m,
            "D1",
            GridShape::Line {
                start: [0.0, 0.0],
                end: [4.0, 4.0],
            },
        );
        axis(&mut m, "1", GridDirection::X, 2.0);
        axis(&mut m, "2", GridDirection::X, 9.0);
        let nodes = m.grid_nodes();
        assert_eq!(nodes.len(), 1);
        assert!(close(nodes[0].at, [2.0, 2.0]));
    }

    #[test]
    fn arcs_cross_lines_and_radial_lines() {
        let mut m = Model::new("t", "en-US");
        let arc = free(
            &mut m,
            "R1",
            GridShape::Arc {
                center: [0.0, 0.0],
                radius: 10.0,
                start_angle: 0.0,
                end_angle: 90.0,
            },
        );
        for (k, a) in [0.0_f64, 45.0, 90.0].into_iter().enumerate() {
            let r = a.to_radians();
            free(
                &mut m,
                &format!("S{k}"),
                GridShape::Line {
                    start: [0.0, 0.0],
                    end: [12.0 * r.cos(), 12.0 * r.sin()],
                },
            );
        }
        // the radial lines meet at the centre too
        let nodes = m.grid_nodes();
        assert_eq!(nodes.len(), 4, "{nodes:?}");
        let on_arc = m.grid_nodes_on(arc);
        assert_eq!(on_arc.len(), 3);
        let s = 10.0 / 2f64.sqrt();
        assert!(close(on_arc[0], [10.0, 0.0]) && close(on_arc[1], [s, s]));
        // a line across the arc's open side misses it
        free(
            &mut m,
            "X",
            GridShape::Line {
                start: [-20.0, -5.0],
                end: [20.0, -5.0],
            },
        );
        assert!(m.grid_nodes_on(arc).len() == 3);
    }

    #[test]
    fn shapes_are_checked() {
        assert!(
            GridShape::Line {
                start: [0.0, 0.0],
                end: [0.0, 0.0]
            }
            .validate()
            .is_err()
        );
        assert!(
            GridShape::Arc {
                center: [0.0, 0.0],
                radius: 5.0,
                start_angle: 90.0,
                end_angle: 30.0
            }
            .validate()
            .is_err()
        );
    }
}
