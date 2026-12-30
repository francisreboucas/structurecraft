//! Slabs by the grillage analogy (the TQS/CYPECAD approach for floors): a horizontal slab of any
//! polygonal outline becomes a grid of nodes at about [`TARGET_SPACING`], with lines snapped to
//! its vertices and to the columns and beam ends on it, and strips running edge to edge in X and
//! Y inside the outline. Each strip is a bar of width equal to its share of the slab (half at the edges) and
//! the slab thickness; the frame solver splits strips and the supporting beams at the grid
//! nodes, so they work together. Self-weight and area loads (`slab.loads` = {case: Pa}) are
//! applied at the nodes by tributary area. Panel loads (RFC 0008) are lumped onto the nodes:
//! the grid snaps to point loads and to the ends of line loads, a point elsewhere is shared
//! among the corners of its cell with bilinear weights, a line load is cut at the grid lines
//! and applied at two Gauss points per part, and a pressure loads each node with the part of
//! its tributary cell inside its polygon. After solving, the strip results are folded into two
//! rows per combination (X and Y) with moments and shears per metre of width.

use core_bim::{
    Element, ElementKind, Id, MemberKind, MemberProperties, PanelLoad, PanelLoadDirection,
    PanelLoadKind, Point3, SectionProperties, Tolerance,
};
use serde::{Deserialize, Serialize};

use crate::shell::{PlateProps, SlabModel};
use crate::{AnalysisResults, AnalyticalModel, Bar, MemberResult};

/// Target distance between grid lines (m).
pub const TARGET_SPACING: f64 = 0.5;
/// Area loads on a slab: {"G": 1500, "Q": 2000} in Pa, by load case.
pub const LOADS_EXT: &str = "slab.loads";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StripDir {
    X,
    Y,
}

/// Grillage strip data of a bar (bars that model slabs).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StripInfo {
    pub dir: StripDir,
    /// Width of slab the strip represents (m).
    pub width: f64,
    /// Span of the slab in the strip direction (m).
    pub span: f64,
    /// Coordinate of the strip across its direction (y for X strips, x for Y strips).
    #[serde(default)]
    pub offset: f64,
    /// The row comes from shell elements instead of strips (RFC 0023).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub shell: bool,
}

/// The grid of one slab: its nodes with their tributary areas, for loading, and its grid
/// lines and outline, to place panel loads in its cells (RFC 0008).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlabGrid {
    pub element: Id,
    pub thickness: f64,
    pub unit_weight: f64,
    pub nodes: Vec<(Point3, f64)>,
    /// Grid line coordinates in X and in Y, ascending.
    #[serde(default)]
    pub xs: Vec<f64>,
    #[serde(default)]
    pub ys: Vec<f64>,
    /// The node of each grid point (`j * xs.len() + i`), `None` outside the slab.
    #[serde(default)]
    pub at: Vec<Option<usize>>,
    /// Plan outline and elevation of the slab.
    #[serde(default)]
    pub outline: Vec<(f64, f64)>,
    #[serde(default)]
    pub z: f64,
    /// Set when the slab is analysed with shell elements (RFC 0023).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plate: Option<crate::shell::PlateProps>,
}

impl SlabGrid {
    /// The tributary cell of grid point (i, j): halfway to its neighbours.
    fn cell(&self, i: usize, j: usize) -> (f64, f64, f64, f64) {
        let lo = |c: &[f64], k: usize| {
            if k == 0 {
                c[0]
            } else {
                (c[k - 1] + c[k]) / 2.0
            }
        };
        let hi = |c: &[f64], k: usize| {
            if k + 1 == c.len() {
                c[k]
            } else {
                (c[k] + c[k + 1]) / 2.0
            }
        };
        (
            lo(&self.xs, i),
            lo(&self.ys, j),
            hi(&self.xs, i),
            hi(&self.ys, j),
        )
    }

    /// The node nearest to a plan point (the first of equals).
    fn nearest(&self, q: (f64, f64)) -> usize {
        self.nodes
            .iter()
            .enumerate()
            .min_by(|(_, m), (_, n)| {
                let dm = (m.0.x - q.0).powi(2) + (m.0.y - q.1).powi(2);
                let dn = (n.0.x - q.0).powi(2) + (n.0.y - q.1).powi(2);
                dm.total_cmp(&dn)
            })
            .map(|(i, _)| i)
            .unwrap_or(0)
    }

    /// The node at grid point (i, j), or the nearest one when the point lies outside the slab.
    fn node(&self, i: usize, j: usize) -> usize {
        self.at
            .get(j * self.xs.len() + i)
            .copied()
            .flatten()
            .unwrap_or_else(|| self.nearest((self.xs[i], self.ys[j])))
    }

    /// The area of `poly` each node takes: the part of its tributary cell inside the polygon;
    /// a cell whose grid point lies outside the slab gives its part to the nearest node. With
    /// the slab's own outline these are the nodes' tributary areas.
    pub fn areas(&self, poly: &[(f64, f64)]) -> Vec<f64> {
        let mut out = vec![0.0; self.nodes.len()];
        let nx = self.xs.len();
        for j in 0..self.ys.len() {
            for i in 0..nx {
                let (x0, y0, x1, y1) = self.cell(i, j);
                let a = clipped_area(poly, x0, y0, x1, y1);
                match self.at.get(j * nx + i).copied().flatten() {
                    Some(k) => out[k] += a,
                    None if a > 0.0 => out[self.nearest((self.xs[i], self.ys[j]))] += a,
                    None => {}
                }
            }
        }
        out
    }

    /// The shares of a force at a plan point among the nodes: the corners of its grid cell with
    /// bilinear weights, which keep the force and its moments (a corner outside the slab hands
    /// its share to the nearest node); all of it on the node when the point is one.
    pub fn point_shares(&self, p: (f64, f64)) -> Vec<(usize, f64)> {
        fn locate(c: &[f64], v: f64) -> (usize, f64) {
            if c.len() < 2 {
                return (0, 0.0);
            }
            let k = c
                .partition_point(|g| *g <= v)
                .saturating_sub(1)
                .min(c.len() - 2);
            let t = ((v - c[k]) / (c[k + 1] - c[k])).clamp(0.0, 1.0);
            // on a grid line (within the model tolerance): no share across it
            let snap = 1e-4 / (c[k + 1] - c[k]);
            let t = if t <= snap {
                0.0
            } else if t >= 1.0 - snap {
                1.0
            } else {
                t
            };
            (k, t)
        }
        let (i, u) = locate(&self.xs, p.0);
        let (j, v) = locate(&self.ys, p.1);
        let mut out: Vec<(usize, f64)> = vec![];
        for (di, dj, w) in [
            (0, 0, (1.0 - u) * (1.0 - v)),
            (1, 0, u * (1.0 - v)),
            (0, 1, (1.0 - u) * v),
            (1, 1, u * v),
        ] {
            if w <= 0.0 || i + di >= self.xs.len() || j + dj >= self.ys.len() {
                continue;
            }
            let k = self.node(i + di, j + dj);
            match out.iter_mut().find(|x| x.0 == k) {
                Some(x) => x.1 += w,
                None => out.push((k, w)),
            }
        }
        out
    }

    /// The nodal forces of a line load from `p1` (intensity `q1`, per metre of the segment) to
    /// `p2` (`q2`): the segment is cut at the grid lines it crosses and each part applied at
    /// its two Gauss points, exact in force and moments for a linear intensity.
    pub fn line_forces(&self, p1: (f64, f64), p2: (f64, f64), q1: f64, q2: f64) -> Vec<f64> {
        let mut out = vec![0.0; self.nodes.len()];
        let d = (p2.0 - p1.0, p2.1 - p1.1);
        let len = d.0.hypot(d.1);
        if len <= 0.0 {
            return out;
        }
        let mut ts = vec![0.0, 1.0];
        for (lines, o, dd) in [(&self.xs, p1.0, d.0), (&self.ys, p1.1, d.1)] {
            if dd.abs() > 1e-12 {
                ts.extend(
                    lines
                        .iter()
                        .map(|c| (c - o) / dd)
                        .filter(|t| *t > 0.0 && *t < 1.0),
                );
            }
        }
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-12);
        let g = 1.0 / 3f64.sqrt();
        for w in ts.windows(2) {
            let (m, h) = ((w[0] + w[1]) / 2.0, (w[1] - w[0]) / 2.0);
            for t in [m - g * h, m + g * h] {
                let f = (q1 + (q2 - q1) * t) * len * h;
                for (k, s) in self.point_shares((p1.0 + t * d.0, p1.1 + t * d.1)) {
                    out[k] += f * s;
                }
            }
        }
        out
    }

    /// The vertical nodal forces (N, global +Z) of a panel load on this slab (RFC 0008):
    /// `normal` and `gravity` act downward, `z` upward; a `hydrostatic` load is the uniform
    /// pressure at the slab's elevation. `Err` says why a load is left out (in-plane
    /// directions; temperature is not a force).
    pub fn panel_forces(&self, l: &PanelLoad) -> Result<Vec<(Point3, f64)>, String> {
        let sign = match l.direction {
            PanelLoadDirection::Normal | PanelLoadDirection::Gravity => -1.0,
            PanelLoadDirection::Z => 1.0,
            PanelLoadDirection::X | PanelLoadDirection::Y => {
                return Err(
                    "a load in the slab's plane is not analysed (the grillage has no in-plane stiffness)"
                        .into(),
                );
            }
        };
        let pt = |k: usize| -> Result<(f64, f64), String> {
            l.points
                .get(k)
                .map(|p| (p[0], p[1]))
                .ok_or_else(|| format!("a {} load needs its points", l.kind.name()))
        };
        let forces: Vec<f64> = match l.kind {
            PanelLoadKind::Point => {
                let mut f = vec![0.0; self.nodes.len()];
                for (k, s) in self.point_shares(pt(0)?) {
                    f[k] += l.q * s;
                }
                f
            }
            PanelLoadKind::Line => self.line_forces(pt(0)?, pt(1)?, l.q, l.q2.unwrap_or(l.q)),
            PanelLoadKind::Pressure | PanelLoadKind::Hydrostatic => {
                let p = l.pressure_at(self.z);
                let areas: Vec<f64> = if l.points.is_empty() {
                    self.nodes.iter().map(|n| n.1).collect()
                } else {
                    let poly: Vec<(f64, f64)> = l.points.iter().map(|p| (p[0], p[1])).collect();
                    self.areas(&poly)
                };
                areas.into_iter().map(|a| p * a).collect()
            }
            PanelLoadKind::Temperature => {
                return Err("a temperature load is not a force".into());
            }
        };
        Ok(self
            .nodes
            .iter()
            .zip(forces)
            .filter(|(_, f)| *f != 0.0)
            .map(|(n, f)| (n.0, sign * f))
            .collect())
    }
}

/// Rectangular, horizontal, axis-aligned outline → (x0, y0, x1, y1, z).
pub fn rectangle(outline: &[Point3], tol: &Tolerance) -> Option<(f64, f64, f64, f64, f64)> {
    if outline.len() < 4 {
        return None;
    }
    let z = outline[0].z;
    if outline.iter().any(|p| (p.z - z).abs() > tol.length) {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in outline {
        x0 = x0.min(p.x);
        y0 = y0.min(p.y);
        x1 = x1.max(p.x);
        y1 = y1.max(p.y);
    }
    let on_corner = |p: &Point3| {
        ((p.x - x0).abs() <= tol.length || (p.x - x1).abs() <= tol.length)
            && ((p.y - y0).abs() <= tol.length || (p.y - y1).abs() <= tol.length)
    };
    let distinct = outline.iter().filter(|p| on_corner(p)).count();
    (distinct == outline.len()
        && outline.len() == 4
        && x1 - x0 > tol.length
        && y1 - y0 > tol.length)
        .then_some((x0, y0, x1, y1, z))
}

/// Divisions of a length for the target spacing (at least 4).
fn divisions(l: f64) -> usize {
    ((l / TARGET_SPACING).ceil() as usize).max(4)
}

/// Plan polygon of a horizontal slab outline: its points and elevation.
pub fn polygon(outline: &[Point3], tol: &Tolerance) -> Option<(Vec<(f64, f64)>, f64)> {
    if outline.len() < 3 {
        return None;
    }
    let z = outline[0].z;
    if outline.iter().any(|p| (p.z - z).abs() > tol.length) {
        return None;
    }
    let pts: Vec<(f64, f64)> = outline.iter().map(|p| (p.x, p.y)).collect();
    (area(&pts) > tol.length * tol.length).then_some((pts, z))
}

pub(crate) fn area(p: &[(f64, f64)]) -> f64 {
    let n = p.len();
    (0..n)
        .map(|i| p[i].0 * p[(i + 1) % n].1 - p[(i + 1) % n].0 * p[i].1)
        .sum::<f64>()
        .abs()
        / 2.0
}

/// Inside or on the boundary of a polygon (ray casting, boundary within `eps`).
pub fn inside(q: (f64, f64), poly: &[(f64, f64)]) -> bool {
    let eps = 1e-7;
    let n = poly.len();
    let mut c = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        // on the edge?
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let l2 = dx * dx + dy * dy;
        if l2 > 0.0 {
            let t = (((q.0 - a.0) * dx + (q.1 - a.1) * dy) / l2).clamp(0.0, 1.0);
            let (px, py) = (a.0 + t * dx - q.0, a.1 + t * dy - q.1);
            if px * px + py * py < eps * eps {
                return true;
            }
        }
        if (a.1 > q.1) != (b.1 > q.1) && q.0 < a.0 + (q.1 - a.1) / (b.1 - a.1) * (b.0 - a.0) {
            c = !c;
        }
    }
    c
}

/// Parts of the line `y = c` (`along_x`) or `x = c` inside the polygon, as (from, to) intervals.
pub(crate) fn intervals(poly: &[(f64, f64)], c: f64, along_x: bool) -> Vec<(f64, f64)> {
    let u = |p: (f64, f64)| if along_x { p.0 } else { p.1 };
    let v = |p: (f64, f64)| if along_x { p.1 } else { p.0 };
    let n = poly.len();
    let mut cut = vec![];
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        let (av, bv) = (v(a), v(b));
        if (av - c).abs() < 1e-9 && (bv - c).abs() < 1e-9 {
            cut.push(u(a));
            cut.push(u(b));
        } else if (av - c) * (bv - c) <= 0.0 && (av - bv).abs() > 1e-12 {
            let t = (c - av) / (bv - av);
            cut.push(u(a) + t * (u(b) - u(a)));
        }
    }
    cut.sort_by(|a, b| a.total_cmp(b));
    cut.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
    let mut out: Vec<(f64, f64)> = vec![];
    for w in cut.windows(2) {
        let m = (w[0] + w[1]) / 2.0;
        let q = if along_x { (m, c) } else { (c, m) };
        if w[1] - w[0] > 1e-9 && inside(q, poly) {
            match out.last_mut() {
                Some(last) if (last.1 - w[0]).abs() < 1e-9 => last.1 = w[1],
                _ => out.push((w[0], w[1])),
            }
        }
    }
    out
}

/// Area of the polygon inside the rectangle [x0, x1] × [y0, y1].
fn clipped_area(poly: &[(f64, f64)], x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    area(&clip(poly, x0, y0, x1, y1))
}

/// The polygon inside the rectangle [x0, x1] × [y0, y1] (Sutherland–Hodgman); no points when
/// they do not overlap.
pub(crate) fn clip(poly: &[(f64, f64)], x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<(f64, f64)> {
    let mut pts = poly.to_vec();
    let planes: [(usize, f64, bool); 4] =
        [(0, x0, true), (0, x1, false), (1, y0, true), (1, y1, false)];
    for (axis, c, keep_above) in planes {
        let coord = |p: (f64, f64)| if axis == 0 { p.0 } else { p.1 };
        let ins = |p: (f64, f64)| {
            if keep_above {
                coord(p) >= c
            } else {
                coord(p) <= c
            }
        };
        let mut next = vec![];
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if ins(a) {
                next.push(a);
            }
            if ins(a) != ins(b) {
                let t = (c - coord(a)) / (coord(b) - coord(a));
                next.push((a.0 + t * (b.0 - a.0), a.1 + t * (b.1 - a.1)));
            }
        }
        pts = next;
        if pts.is_empty() {
            break;
        }
    }
    pts
}

/// Grid line coordinates over [lo, hi]: even divisions near the target spacing, plus the snap
/// coordinates (polygon vertices, columns, beams), which win over nearby even lines.
fn grid_lines(lo: f64, hi: f64, snaps: &[f64]) -> Vec<f64> {
    let n = divisions(hi - lo);
    let step = (hi - lo) / n as f64;
    let mut cand: Vec<(f64, u8)> = (0..=n).map(|i| (lo + i as f64 * step, 0)).collect();
    cand.extend(
        snaps
            .iter()
            .filter(|s| **s >= lo - 1e-9 && **s <= hi + 1e-9)
            .map(|s| (s.clamp(lo, hi), 1)),
    );
    cand.sort_by(|a, b| a.0.total_cmp(&b.0));
    let gap = 0.3 * step.min(TARGET_SPACING);
    let mut out: Vec<(f64, u8)> = vec![];
    for (c, p) in cand {
        match out.last_mut() {
            Some(last) if c - last.0 < gap => {
                if p > last.1 || (p == last.1 && p == 1) {
                    // a snap line replaces an even one; two snaps keep the first unless far
                    if p > last.1 {
                        *last = (c, p);
                    }
                }
            }
            _ => out.push((c, p)),
        }
    }
    // the bounding lines always stay
    if let Some(f) = out.first_mut() {
        f.0 = lo;
    }
    if let Some(l) = out.last_mut() {
        l.0 = hi;
    }
    out.into_iter().map(|x| x.0).collect()
}

/// Width each line represents: half the distance to each neighbour.
fn widths(c: &[f64]) -> Vec<f64> {
    (0..c.len())
        .map(|k| {
            let a = if k == 0 {
                c[0]
            } else {
                (c[k - 1] + c[k]) / 2.0
            };
            let b = if k + 1 == c.len() {
                c[k]
            } else {
                (c[k] + c[k + 1]) / 2.0
            };
            b - a
        })
        .collect()
}

/// Adds a slab to the analytical model: its grid of joints and, for a grillage, its strips (the
/// shell elements are made by `shell::mesh` once every slab has its joints). `props` are those
/// of a 1 m strip; `snap` holds plan points where the slab must have nodes (column tops, beam
/// ends).
pub fn add_slab(
    am: &mut AnalyticalModel,
    e: &Element,
    props: &MemberProperties,
    tol: &Tolerance,
    snap: &[(f64, f64)],
    model: SlabModel,
) -> Result<(), String> {
    let ElementKind::Slab { outline, thickness } = &e.kind else {
        return Err("not a slab".into());
    };
    let (poly, z) = polygon(outline, tol)
        .ok_or("the slab outline must be a horizontal polygon with an area")?;
    let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
    for p in &poly {
        x0 = x0.min(p.0);
        y0 = y0.min(p.1);
        x1 = x1.max(p.0);
        y1 = y1.max(p.1);
    }
    let inside_snaps: Vec<(f64, f64)> =
        snap.iter().copied().filter(|q| inside(*q, &poly)).collect();
    let sx: Vec<f64> = poly
        .iter()
        .map(|p| p.0)
        .chain(inside_snaps.iter().map(|q| q.0))
        .collect();
    let sy: Vec<f64> = poly
        .iter()
        .map(|p| p.1)
        .chain(inside_snaps.iter().map(|q| q.1))
        .collect();
    let xs = grid_lines(x0, x1, &sx);
    let ys = grid_lines(y0, y1, &sy);
    let (wx, wy) = (widths(&xs), widths(&ys));
    // nodes at the grid points inside the slab; each takes the slab area of its cell, and cells
    // whose point falls outside give their area to the nearest node (the load is conserved)
    let mut at = vec![None; xs.len() * ys.len()];
    let mut nodes: Vec<(Point3, f64)> = vec![];
    for (j, y) in ys.iter().enumerate() {
        for (i, x) in xs.iter().enumerate() {
            if inside((*x, *y), &poly) {
                at[j * xs.len() + i] = Some(nodes.len());
                nodes.push((Point3::new(*x, *y, z), 0.0));
            }
        }
    }
    if nodes.is_empty() {
        return Err("the slab is too small for its grid".into());
    }
    let mut grid = SlabGrid {
        element: e.id,
        thickness: *thickness,
        unit_weight: props.unit_weight,
        nodes,
        xs: xs.clone(),
        ys: ys.clone(),
        at,
        outline: poly.clone(),
        z,
        plate: (model == SlabModel::Shell).then(|| PlateProps::of(props, *thickness)),
    };
    let areas = grid.areas(&poly);
    for (n, a) in grid.nodes.iter_mut().zip(areas) {
        n.1 = a;
        am.node_at(n.0, tol);
    }
    let strip = |width: f64| MemberProperties {
        section: scale(&props.section, width),
        e_modulus: props.e_modulus,
        unit_weight: props.unit_weight,
        thermal_expansion: props.thermal_expansion,
    };
    let mut k = 0;
    for (j, y) in ys.iter().enumerate() {
        for (a, b) in intervals(&poly, *y, true) {
            let n1 = am.node_at(Point3::new(a, *y, z), tol);
            let n2 = am.node_at(Point3::new(b, *y, z), tol);
            if model == SlabModel::Shell {
                continue;
            }
            let info = StripInfo {
                offset: *y,
                shell: false,
                dir: StripDir::X,
                width: wy[j],
                span: b - a,
            };
            am.bars
                .push(strip_bar(e, n1, n2, b - a, strip(wy[j]), info, k));
            k += 1;
        }
    }
    let mut k = 0;
    for (i, x) in xs.iter().enumerate() {
        for (a, b) in intervals(&poly, *x, false) {
            let n1 = am.node_at(Point3::new(*x, a, z), tol);
            let n2 = am.node_at(Point3::new(*x, b, z), tol);
            if model == SlabModel::Shell {
                continue;
            }
            let info = StripInfo {
                offset: *x,
                shell: false,
                dir: StripDir::Y,
                width: wx[i],
                span: b - a,
            };
            am.bars
                .push(strip_bar(e, n1, n2, b - a, strip(wx[i]), info, k));
            k += 1;
        }
    }
    am.slabs.push(grid);
    Ok(())
}

fn strip_bar(
    e: &Element,
    n1: usize,
    n2: usize,
    length: f64,
    props: MemberProperties,
    info: StripInfo,
    k: usize,
) -> Bar {
    let dir = if info.dir == StripDir::X { "x" } else { "y" };
    Bar {
        element: e.id,
        label: format!("{}:{dir}{k}", e.label()),
        kind: MemberKind::Beam,
        n1,
        n2,
        length,
        props,
        rotation: 0.0,
        releases: Default::default(),
        strip: Some(info),
    }
}

/// Section of a strip `width` wide from the 1 m strip.
fn scale(s: &SectionProperties, width: f64) -> SectionProperties {
    let h = s.depth;
    SectionProperties {
        area: width * h,
        i_major: width * h.powi(3) / 12.0,
        i_minor: h * width.powi(3) / 12.0,
        w_el_major: width * h * h / 6.0,
        z_pl_major: width * h * h / 4.0,
        depth: h,
        width,
        web_thickness: None,
        ..Default::default()
    }
}

/// Width over which strip moments and shears are averaged for design (m): the grillage
/// concentrates moment in the strip that runs over a point support, a peak the plate does not
/// have; codes design per metre over a band.
pub const AVERAGING_WIDTH: f64 = 1.0;

/// Folds the strip rows of every slab into one row per combination and direction: moments and
/// shears per metre of width averaged over [`AVERAGING_WIDTH`] around each strip (the worst
/// band governs), and the deflection of the strip with the largest deflection/span ratio.
pub fn aggregate(results: &mut AnalysisResults) {
    let (strips, mut rest): (Vec<MemberResult>, Vec<MemberResult>) =
        std::mem::take(&mut results.members)
            .into_iter()
            .partition(|r| r.strip.is_some_and(|s| !s.shell));
    let mut groups: Vec<((Id, String, StripDir), Vec<MemberResult>)> = vec![];
    for r in strips {
        let key = (
            r.element,
            r.combination.clone(),
            r.strip.expect("partitioned").dir,
        );
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(r),
            None => groups.push((key, vec![r])),
        }
    }
    for ((element, combination, dir), list) in groups {
        let band = |r: &MemberResult| {
            let s = r.strip.expect("strip");
            (s.offset - s.width / 2.0, s.offset + s.width / 2.0)
        };
        let (mut mp, mut mn, mut v) = (0.0f64, 0.0f64, 0.0f64);
        for r in &list {
            let c = r.strip.expect("strip").offset;
            let (lo, hi) = (c - AVERAGING_WIDTH / 2.0, c + AVERAGING_WIDTH / 2.0);
            let (mut sp, mut sn, mut sv, mut sw) = (0.0, 0.0, 0.0, 0.0);
            for q in &list {
                let (a, b) = band(q);
                let overlap = (hi.min(b) - lo.max(a)).max(0.0);
                if overlap <= 0.0 {
                    continue;
                }
                let f = overlap / (b - a).max(1e-9);
                sp += q.m_pos * f;
                sn += q.m_neg * f;
                sv += q.v_max * f;
                sw += overlap;
            }
            if sw > 0.0 {
                mp = mp.max(sp / sw);
                mn = mn.min(sn / sw);
                v = v.max(sv / sw);
            }
        }
        let worst = list
            .iter()
            .max_by(|a, b| {
                let ra = a.deflection / a.strip.map_or(1.0, |s| s.span.max(1e-9));
                let rb = b.deflection / b.strip.map_or(1.0, |s| s.span.max(1e-9));
                ra.total_cmp(&rb)
            })
            .expect("non-empty group");
        let span = worst.strip.map_or(worst.length, |s| s.span);
        rest.push(MemberResult {
            element,
            combination,
            limit_state: worst.limit_state,
            n: 0.0,
            v_max: v,
            m_max: if mp >= -mn { mp } else { mn },
            deflection: worst.deflection,
            length: span,
            m_pos: mp,
            m_neg: mn,
            m_minor: 0.0,
            v_minor: 0.0,
            stations: vec![],
            strip: Some(StripInfo {
                dir,
                width: 1.0,
                span,
                offset: 0.0,
                shell: false,
            }),
        });
    }
    results.members = rest;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rectangles_only() {
        let t = Tolerance::default();
        let p = |x, y| Point3::new(x, y, 3.0);
        assert_eq!(
            rectangle(&[p(0.0, 0.0), p(5.0, 0.0), p(5.0, 4.0), p(0.0, 4.0)], &t),
            Some((0.0, 0.0, 5.0, 4.0, 3.0))
        );
        assert!(rectangle(&[p(0.0, 0.0), p(5.0, 0.0), p(4.0, 4.0), p(0.0, 4.0)], &t).is_none());
        assert_eq!(divisions(5.0), 10);
        assert_eq!(divisions(1.0), 4);
    }

    /// Simply supported square plate under uniform load (Timoshenko & Woinowsky-Krieger,
    /// Table 8): Mx = My = 0.0368·q·a² for ν = 0 and (1 + ν)·0.0368·q·a² = 0.0442·q·a² for
    /// ν = 0.2. The grillage (strip torsion G·t³/6, no Poisson coupling of bending) must fall
    /// between the two.
    #[test]
    fn simply_supported_square_plate() {
        use crate::frame3d::FrameSolver;
        use crate::{LoadSet, NodalForce, Solver};
        use core_bim::{Combination, LimitState, MaterialFamily, MaterialRef};
        let (a, t, q) = (6.0, 0.15, 10e3);
        let p = |x, y| Point3::new(x, y, 0.0);
        let slab = Element {
            member_type: None,
            id: Id::new(),
            name: Some("S1".into()),
            level: None,
            material: MaterialRef {
                family: MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Slab {
                outline: vec![p(0.0, 0.0), p(a, 0.0), p(a, a), p(0.0, a)],
                thickness: t,
            },
            ext: Default::default(),
        };
        let props = MemberProperties {
            section: SectionProperties {
                area: t,
                i_major: t.powi(3) / 12.0,
                i_minor: t / 12.0,
                w_el_major: t * t / 6.0,
                z_pl_major: t * t / 4.0,
                depth: t,
                width: 1.0,
                web_thickness: None,
                ..Default::default()
            },
            e_modulus: 30e9,
            unit_weight: 25e3,
            thermal_expansion: 1e-5,
        };
        let mut am = AnalyticalModel::default();
        add_slab(
            &mut am,
            &slab,
            &props,
            &Tolerance::default(),
            &[],
            SlabModel::Grillage,
        )
        .unwrap();
        for n in am.nodes.iter_mut() {
            let (x, y) = (n.position.x, n.position.y);
            n.support =
                x.abs() < 1e-9 || y.abs() < 1e-9 || (x - a).abs() < 1e-9 || (y - a).abs() < 1e-9;
        }
        let mut loads = LoadSet::new();
        for (pt, area) in &am.slabs[0].nodes {
            loads.nodal.push(NodalForce {
                position: *pt,
                case: "Q".into(),
                force: [0.0, 0.0, -q * area],
                moment: [0.0; 3],
            });
        }
        let combo = Combination {
            name: "c".into(),
            limit_state: LimitState::Uls,
            factors: vec![("Q".into(), 1.0)],
        };
        let r = FrameSolver {
            pinned_bases: true,
            ..Default::default()
        }
        .solve(&am, &loads, &[combo]);
        let x = r
            .members
            .iter()
            .find(|m| m.strip.map(|s| s.dir) == Some(StripDir::X))
            .unwrap();
        let (low, high) = (0.0368 * q * a * a, 0.0442 * q * a * a);
        assert!(
            x.m_pos > 0.97 * low && x.m_pos < 1.03 * high,
            "{} not in [{low}, {high}]",
            x.m_pos
        );
        assert_eq!(r.members.len(), 2, "one row per direction");
    }

    /// An L-shaped slab: every strip lies inside the outline and the nodes carry the whole area.
    #[test]
    fn l_shaped_slab_conserves_area() {
        let p = |x, y| Point3::new(x, y, 3.0);
        let outline = vec![
            p(0.0, 0.0),
            p(6.0, 0.0),
            p(6.0, 3.0),
            p(3.0, 3.0),
            p(3.0, 5.0),
            p(0.0, 5.0),
        ];
        let slab = Element {
            member_type: None,
            id: Id::new(),
            name: Some("SL".into()),
            level: None,
            material: core_bim::MaterialRef {
                family: core_bim::MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Slab {
                outline: outline.clone(),
                thickness: 0.12,
            },
            ext: Default::default(),
        };
        let props = MemberProperties {
            section: scale(
                &SectionProperties {
                    area: 0.12,
                    i_major: 0.0,
                    i_minor: 0.0,
                    w_el_major: 0.0,
                    z_pl_major: 0.0,
                    depth: 0.12,
                    width: 1.0,
                    web_thickness: None,
                    ..Default::default()
                },
                1.0,
            ),
            e_modulus: 30e9,
            unit_weight: 25e3,
            thermal_expansion: 1e-5,
        };
        let mut am = AnalyticalModel::default();
        // a column top inside the slab must become a node
        add_slab(
            &mut am,
            &slab,
            &props,
            &Tolerance::default(),
            &[(1.7, 1.3)],
            SlabModel::Grillage,
        )
        .unwrap();
        let total: f64 = am.slabs[0].nodes.iter().map(|n| n.1).sum();
        assert!((total - 24.0).abs() < 1e-9, "area {total}"); // 6 × 5 − 3 × 2
        let poly: Vec<(f64, f64)> = outline.iter().map(|q| (q.x, q.y)).collect();
        for b in &am.bars {
            let (a, c) = (am.nodes[b.n1].position, am.nodes[b.n2].position);
            let mid = ((a.x + c.x) / 2.0, (a.y + c.y) / 2.0);
            assert!(inside(mid, &poly), "strip {} outside", b.label);
        }
        assert!(
            am.nodes
                .iter()
                .any(|n| (n.position.x - 1.7).abs() < 1e-9 && (n.position.y - 1.3).abs() < 1e-9)
        );
        assert_eq!(intervals(&poly, 4.0, true), vec![(0.0, 3.0)]);
        assert_eq!(intervals(&poly, 3.0, true), vec![(0.0, 6.0)]);
    }

    /// The grid of a slab with this outline (z = 3 m, t = 0.12 m), snapped to `snap`.
    fn grid_of(outline: &[(f64, f64)], snap: &[(f64, f64)]) -> (AnalyticalModel, SlabGrid) {
        let slab = Element {
            member_type: None,
            id: Id::new(),
            name: Some("L1".into()),
            level: None,
            material: core_bim::MaterialRef {
                family: core_bim::MaterialFamily::Concrete,
                grade: "C30".into(),
            },
            kind: ElementKind::Slab {
                outline: outline.iter().map(|p| Point3::new(p.0, p.1, 3.0)).collect(),
                thickness: 0.12,
            },
            ext: Default::default(),
        };
        let t: f64 = 0.12;
        let props = MemberProperties {
            section: SectionProperties {
                area: t,
                i_major: t.powi(3) / 12.0,
                i_minor: t / 12.0,
                w_el_major: t * t / 6.0,
                z_pl_major: t * t / 4.0,
                depth: t,
                width: 1.0,
                web_thickness: None,
                ..Default::default()
            },
            e_modulus: 30e9,
            unit_weight: 25e3,
            thermal_expansion: 1e-5,
        };
        let mut am = AnalyticalModel::default();
        add_slab(
            &mut am,
            &slab,
            &props,
            &Tolerance::default(),
            snap,
            SlabModel::Grillage,
        )
        .unwrap();
        let g = am.slabs[0].clone();
        (am, g)
    }

    /// Resultant (downward positive) and its first moments about the axes of nodal forces.
    fn resultant(f: &[(Point3, f64)]) -> (f64, f64, f64) {
        f.iter().fold((0.0, 0.0, 0.0), |(s, mx, my), (p, fz)| {
            (s - fz, mx - fz * p.x, my - fz * p.y)
        })
    }

    fn panel(kind: PanelLoadKind, q: f64, points: &[[f64; 2]]) -> PanelLoad {
        PanelLoad {
            points: points.to_vec(),
            ..PanelLoad::new(Id::new(), "Q", kind, q)
        }
    }

    /// RFC 0008 benchmark 17: point and line loads anywhere on a slab are lumped onto the grid
    /// nodes keeping their resultant and its moments exactly (bilinear shares, two Gauss points
    /// per part of a line); a polygon pressure keeps its resultant, with its centroid within
    /// the grid's resolution; a point load where the grid snapped to it falls on one node.
    #[test]
    fn panel_loads_on_a_slab_keep_resultant_and_moments() {
        let rect = [(0.0, 0.0), (6.0, 0.0), (6.0, 5.0), (0.0, 5.0)];
        let (_, g) = grid_of(&rect, &[]);
        let close = |a: f64, b: f64| (a - b).abs() <= 1e-9 * b.abs().max(1.0);
        // a point inside a cell
        let (p, x, y) = (10e3, 2.37, 1.83);
        let f = g
            .panel_forces(&panel(PanelLoadKind::Point, p, &[[x, y]]))
            .unwrap();
        assert_eq!(f.len(), 4, "shared among the corners of its cell");
        let (s, mx, my) = resultant(&f);
        assert!(
            close(s, p) && close(mx, p * x) && close(my, p * y),
            "{s} {mx} {my}"
        );
        // a linearly varying line load across many cells
        let ((x1, y1), (x2, y2), q1, q2): ((f64, f64), (f64, f64), f64, f64) =
            ((0.3, 0.7), (5.1, 4.2), 1000.0, 3000.0);
        let mut l = panel(PanelLoadKind::Line, q1, &[[x1, y1], [x2, y2]]);
        l.q2 = Some(q2);
        let f = g.panel_forces(&l).unwrap();
        let len = (x2 - x1).hypot(y2 - y1);
        let first = |c1: f64, c2: f64| {
            len * (q1 * c1 + (q1 * (c2 - c1) + (q2 - q1) * c1) / 2.0 + (q2 - q1) * (c2 - c1) / 3.0)
        };
        let (s, mx, my) = resultant(&f);
        assert!(close(s, (q1 + q2) / 2.0 * len), "{s}");
        assert!(
            close(mx, first(x1, x2)) && close(my, first(y1, y2)),
            "{mx} {my}"
        );
        // a pressure on a triangle: resultant q·A, centroid within a tenth of the spacing
        let tri = [[1.0, 1.0], [4.0, 1.5], [2.0, 4.0]];
        let q = 2000.0;
        let f = g
            .panel_forces(&panel(PanelLoadKind::Pressure, q, &tri))
            .unwrap();
        let area = 0.5 * ((4.0 - 1.0) * (4.0 - 1.0) - (2.0 - 1.0) * (1.5 - 1.0));
        let (cx, cy) = (7.0 / 3.0, 6.5 / 3.0);
        let (s, mx, my) = resultant(&f);
        assert!(close(s, q * area), "{s} vs {}", q * area);
        assert!(
            (mx / s - cx).abs() < 0.05 && (my / s - cy).abs() < 0.05,
            "centroid ({}, {}) vs ({cx}, {cy})",
            mx / s,
            my / s
        );
        // upward (z) loads change sign; in-plane ones are refused
        let mut up = panel(PanelLoadKind::Point, p, &[[x, y]]);
        up.direction = PanelLoadDirection::Z;
        assert!(close(resultant(&g.panel_forces(&up).unwrap()).0, -p));
        up.direction = PanelLoadDirection::X;
        assert!(g.panel_forces(&up).is_err());
        // the grid snaps to a point load: one node takes it all
        let (_, g) = grid_of(&rect, &[(x, y)]);
        let f = g
            .panel_forces(&panel(PanelLoadKind::Point, p, &[[x, y]]))
            .unwrap();
        assert_eq!(f.len(), 1, "{f:?}");
        assert!((f[0].0.x - x).abs() < 1e-9 && (f[0].0.y - y).abs() < 1e-9);
        // an L-shaped slab keeps the resultant of a load near its re-entrant corner
        let l_shape = [
            (0.0, 0.0),
            (6.0, 0.0),
            (6.0, 3.0),
            (3.0, 3.0),
            (3.0, 5.0),
            (0.0, 5.0),
        ];
        let (_, g) = grid_of(&l_shape, &[]);
        for load in [
            panel(PanelLoadKind::Point, p, &[[3.1, 2.9]]),
            panel(PanelLoadKind::Line, q1, &[[0.2, 4.8], [5.9, 0.1]]),
        ] {
            let s = resultant(&g.panel_forces(&load).unwrap()).0;
            let want = if load.kind == PanelLoadKind::Point {
                p
            } else {
                q1 * (5.7f64).hypot(4.7)
            };
            assert!(close(s, want), "{s} vs {want}");
        }
    }

    /// RFC 0008 benchmark 18: a `pressure` without a polygon gives exactly the nodal forces of
    /// `slab.loads` (the tributary areas), and a `hydrostatic` load on a slab equals the
    /// pressure p0 + γ·(z0 − z) at its elevation (nothing when the slab is above z0).
    #[test]
    fn whole_slab_pressure_and_hydrostatic_on_a_slab() {
        let (_, g) = grid_of(&[(0.0, 0.0), (6.0, 0.0), (6.0, 5.0), (0.0, 5.0)], &[]);
        let q = 3500.0;
        let f = g
            .panel_forces(&panel(PanelLoadKind::Pressure, q, &[]))
            .unwrap();
        assert_eq!(f.len(), g.nodes.len());
        for ((p, fz), (n, a)) in f.iter().zip(&g.nodes) {
            assert_eq!(p, n);
            assert_eq!(*fz, -q * a, "node by node, as slab.loads");
        }
        // water 2.5 m deep over the slab at z = 3: p0 + γ·(z0 − z)
        let (p0, gamma, z0) = (1500.0, 10e3, 5.5);
        let mut water = panel(
            PanelLoadKind::Hydrostatic,
            p0,
            &[[1.0, 1.0], [5.0, 1.0], [5.0, 4.0]],
        );
        water.gamma = Some(gamma);
        water.z0 = Some(z0);
        let mut same = water.clone();
        same.kind = PanelLoadKind::Pressure;
        same.q = p0 + gamma * (z0 - 3.0);
        same.gamma = None;
        same.z0 = None;
        assert_eq!(
            g.panel_forces(&water).unwrap(),
            g.panel_forces(&same).unwrap()
        );
        water.z0 = Some(2.0);
        assert!(
            g.panel_forces(&water).unwrap().is_empty(),
            "the slab is above the water"
        );
    }
}
