//! Roofs (RFC 0015): load panels that are not analysed themselves. Their panel loads are
//! sampled over the roof, each sample sent to the members that hold it (two-way: whole to the
//! nearest; one-way: along the span to the member either side, by the lever rule), and what
//! each member gets is applied to it as distributed loads in at most [`MAX_PIECES`] pieces.

use core_bim::{
    Element, ElementKind, Id, LoadDirection, PanelLoad, PanelLoadDirection, PanelLoadKind,
    RoofPlane, RoofSpan,
};

use crate::{ActionKind, AnalyticalModel, MemberAction};

/// How far a member's ends may lie from the roof's plane to hold it (m): purlins sit under the
/// roofing by about half their depth.
pub const SUPPORT_GAP: f64 = 0.30;

/// The most pieces a member's share of one load is applied in.
pub const MAX_PIECES: usize = 24;

/// A member that holds a roof: its analysis bar seen in plan, from its i end.
#[derive(Debug, Clone, PartialEq)]
pub struct Support {
    pub element: Id,
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// The bar's length (m), along which the loads are placed.
    pub length: f64,
}

/// A roof ready to share its loads out: its plane, plan outline, span and supports.
#[derive(Debug, Clone)]
pub struct Roof {
    pub element: Id,
    pub plane: RoofPlane,
    pub outline: Vec<[f64; 2]>,
    pub span: RoofSpan,
    pub supports: Vec<Support>,
    /// Sampling cell (m).
    pub h: f64,
}

/// What a load gave: the member actions, and whether some of it went to a support on one side
/// only (a cantilevered edge) or to the nearest support for want of one along the span.
#[derive(Debug, Default)]
pub struct Shared {
    pub actions: Vec<MemberAction>,
    pub cantilever: bool,
    pub fallback: bool,
}

impl Roof {
    /// The roof of `e` with the members of `am` that hold it; `None` for an element that is not
    /// a roof or whose outline is not a plane polygon.
    pub fn of(e: &Element, am: &AnalyticalModel) -> Option<Roof> {
        let ElementKind::Roof { outline, span } = &e.kind else {
            return None;
        };
        let plane = RoofPlane::of(outline)?;
        let poly: Vec<[f64; 2]> = outline.iter().map(|p| [p.x, p.y]).collect();
        let (lo, hi) = bounds(&poly);
        let extent = (hi[0] - lo[0]).min(hi[1] - lo[1]);
        let h = (extent / 40.0).clamp(0.05, 0.25);
        let mut supports = vec![];
        let mut seen = std::collections::BTreeSet::new();
        for bar in am.bars.iter().filter(|b| b.strip.is_none()) {
            if bar.element == e.id || !seen.insert(bar.element) {
                continue;
            }
            let (p, q) = (am.nodes[bar.n1].position, am.nodes[bar.n2].position);
            let (a, b) = ([p.x, p.y], [q.x, q.y]);
            if dist(a, b) < 0.01 {
                continue; // vertical: columns do not hold the roofing
            }
            if plane.distance(p).abs() > SUPPORT_GAP || plane.distance(q).abs() > SUPPORT_GAP {
                continue;
            }
            // some of it under the outline
            let inside = (0..=10).any(|k| {
                let t = k as f64 / 10.0;
                in_polygon(&poly, lerp(a, b, t), 0.02)
            });
            if inside {
                supports.push(Support {
                    element: bar.element,
                    a,
                    b,
                    length: bar.length,
                });
            }
        }
        Some(Roof {
            element: e.id,
            plane,
            outline: poly,
            span: *span,
            supports,
            h,
        })
    }

    /// The member actions of one of the roof's loads (point, line or pressure); empty without
    /// supports.
    pub fn share(&self, l: &PanelLoad) -> Shared {
        let mut out = Shared::default();
        if self.supports.is_empty() {
            return out;
        }
        let samples = self.samples(l);
        let unit = match l.direction {
            PanelLoadDirection::Normal => {
                let n = self.plane.normal;
                [-n[0], -n[1], -n[2]]
            }
            PanelLoadDirection::Gravity => [0.0, 0.0, -1.0],
            PanelLoadDirection::X => [1.0, 0.0, 0.0],
            PanelLoadDirection::Y => [0.0, 1.0, 0.0],
            PanelLoadDirection::Z => [0.0, 0.0, 1.0],
        };
        // per support, the force (N) in each piece along it
        let pieces: Vec<usize> = self
            .supports
            .iter()
            .map(|s| ((s.length / self.h).ceil() as usize).clamp(1, MAX_PIECES))
            .collect();
        let mut acc: Vec<Vec<f64>> = pieces.iter().map(|n| vec![0.0; *n]).collect();
        for (p, f) in samples {
            for (k, t, frac) in self.paths(p, &mut out) {
                let n = pieces[k];
                let i = ((t * n as f64).floor() as usize).min(n - 1);
                acc[k][i] += f * frac;
            }
        }
        let dirs = [
            (LoadDirection::X, unit[0]),
            (LoadDirection::Y, unit[1]),
            (LoadDirection::Z, unit[2]),
        ];
        for (k, s) in self.supports.iter().enumerate() {
            let w = s.length / pieces[k] as f64;
            for (i, f) in acc[k].iter().enumerate() {
                if f.abs() < 1e-9 {
                    continue;
                }
                for (dir, c) in dirs {
                    if c.abs() < 1e-12 {
                        continue;
                    }
                    let q = f / w * c;
                    out.actions.push(MemberAction {
                        element: s.element,
                        case: l.case.clone(),
                        direction: dir,
                        kind: ActionKind::Distributed {
                            a: i as f64 * w,
                            b: (i + 1) as f64 * w,
                            q1: q,
                            q2: q,
                        },
                    });
                }
            }
        }
        out
    }

    /// The load as forces (N, signed along its direction) at plan points.
    fn samples(&self, l: &PanelLoad) -> Vec<([f64; 2], f64)> {
        // per surface area, or per plan area when projected
        let stretch = if l.projected {
            1.0
        } else {
            self.plane.stretch()
        };
        match l.kind {
            PanelLoadKind::Point => l
                .points
                .first()
                .map(|p| vec![(*p, l.q)])
                .unwrap_or_default(),
            PanelLoadKind::Line => {
                let (Some(a), Some(b)) = (l.points.first(), l.points.get(1)) else {
                    return vec![];
                };
                let plan = dist(*a, *b);
                let dz = self.plane.z(b[0], b[1]) - self.plane.z(a[0], a[1]);
                let length = if l.projected { plan } else { plan.hypot(dz) };
                let n = ((plan / self.h).ceil() as usize).max(1);
                let q2 = l.q2.unwrap_or(l.q);
                (0..n)
                    .map(|i| {
                        let t = (i as f64 + 0.5) / n as f64;
                        (lerp(*a, *b, t), (l.q + (q2 - l.q) * t) * length / n as f64)
                    })
                    .collect()
            }
            _ => {
                let poly: &[[f64; 2]] = if l.points.len() >= 3 {
                    &l.points
                } else {
                    &self.outline
                };
                let (lo, hi) = bounds(poly);
                let h = self.h;
                let (nx, ny) = (
                    ((hi[0] - lo[0]) / h).ceil().max(1.0) as usize,
                    ((hi[1] - lo[1]) / h).ceil().max(1.0) as usize,
                );
                let (hx, hy) = ((hi[0] - lo[0]) / nx as f64, (hi[1] - lo[1]) / ny as f64);
                let mut pts = vec![];
                for i in 0..nx {
                    for j in 0..ny {
                        let c = [lo[0] + (i as f64 + 0.5) * hx, lo[1] + (j as f64 + 0.5) * hy];
                        if in_polygon(poly, c, 0.0) && in_polygon(&self.outline, c, 1e-6) {
                            pts.push(c);
                        }
                    }
                }
                if pts.is_empty() {
                    return vec![];
                }
                // the whole force, q × the polygon's area, shared evenly by the cells inside
                let total = l.q * area(poly) * stretch;
                let each = total / pts.len() as f64;
                pts.into_iter().map(|p| (p, each)).collect()
            }
        }
    }

    /// Where a sample at `p` goes: (support, position 0–1 along it, share).
    fn paths(&self, p: [f64; 2], out: &mut Shared) -> Vec<(usize, f64, f64)> {
        // the nearest support; equally shared by those as near (on a bay's diagonals)
        let nearest = || {
            let all: Vec<(usize, f64, f64)> = self
                .supports
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let t = project(p, s.a, s.b);
                    (k, t, dist(p, lerp(s.a, s.b, t)))
                })
                .collect();
            let best = all.iter().map(|x| x.2).fold(f64::MAX, f64::min);
            let near: Vec<(usize, f64)> = all
                .iter()
                .filter(|x| x.2 <= best + 1e-9)
                .map(|x| (x.0, x.1))
                .collect();
            let share = 1.0 / near.len().max(1) as f64;
            near.into_iter()
                .map(|(k, t)| (k, t, share))
                .collect::<Vec<_>>()
        };
        let RoofSpan::OneWay(d) = self.span else {
            return nearest();
        };
        let len = d[0].hypot(d[1]);
        let d = [d[0] / len, d[1] / len];
        // the nearest crossing ahead (s > 0) and behind (s < 0) along the span
        // (support, position along it, distance along the span)
        let mut ahead: Option<(usize, f64, f64)> = None;
        let mut behind: Option<(usize, f64, f64)> = None;
        for (k, sp) in self.supports.iter().enumerate() {
            let e = [sp.b[0] - sp.a[0], sp.b[1] - sp.a[1]];
            let den = d[0] * e[1] - d[1] * e[0];
            if den.abs() < 1e-9 {
                continue; // along the span: it does not catch the strip
            }
            let w = [sp.a[0] - p[0], sp.a[1] - p[1]];
            let s = (w[0] * e[1] - w[1] * e[0]) / den;
            let t = (w[0] * d[1] - w[1] * d[0]) / den;
            if !(-1e-6..=1.0 + 1e-6).contains(&t) {
                continue;
            }
            let t = t.clamp(0.0, 1.0);
            if s.abs() < 1e-9 {
                return vec![(k, t, 1.0)];
            }
            let slot = if s > 0.0 { &mut ahead } else { &mut behind };
            if slot.is_none_or(|(_, _, best)| s.abs() < best) {
                *slot = Some((k, t, s.abs()));
            }
        }
        match (ahead, behind) {
            (Some((ka, ta, sa)), Some((kb, tb, sb))) => {
                vec![(ka, ta, sb / (sa + sb)), (kb, tb, sa / (sa + sb))]
            }
            (Some((k, t, _)), None) | (None, Some((k, t, _))) => {
                out.cantilever = true;
                vec![(k, t, 1.0)]
            }
            (None, None) => {
                out.fallback = true;
                nearest()
            }
        }
    }
}

fn dist(a: [f64; 2], b: [f64; 2]) -> f64 {
    (b[0] - a[0]).hypot(b[1] - a[1])
}

fn lerp(a: [f64; 2], b: [f64; 2], t: f64) -> [f64; 2] {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
}

/// Position (0–1) of the point of segment a–b nearest to `p`.
fn project(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let e = [b[0] - a[0], b[1] - a[1]];
    let l2 = e[0] * e[0] + e[1] * e[1];
    if l2 <= 0.0 {
        return 0.0;
    }
    (((p[0] - a[0]) * e[0] + (p[1] - a[1]) * e[1]) / l2).clamp(0.0, 1.0)
}

fn bounds(poly: &[[f64; 2]]) -> ([f64; 2], [f64; 2]) {
    poly.iter()
        .fold(([f64::MAX; 2], [f64::MIN; 2]), |(lo, hi), p| {
            (
                [lo[0].min(p[0]), lo[1].min(p[1])],
                [hi[0].max(p[0]), hi[1].max(p[1])],
            )
        })
}

fn area(poly: &[[f64; 2]]) -> f64 {
    let n = poly.len();
    (0..n)
        .map(|i| {
            let (a, b) = (poly[i], poly[(i + 1) % n]);
            a[0] * b[1] - b[0] * a[1]
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

/// Point in polygon, its edges included within `tol`.
fn in_polygon(poly: &[[f64; 2]], p: [f64; 2], tol: f64) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + 1) % n]);
        if tol > 0.0 && dist(p, lerp(a, b, project(p, a, b))) <= tol {
            return true;
        }
        if (a[1] > p[1]) != (b[1] > p[1]) {
            let x = a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
            if p[0] < x {
                inside = !inside;
            }
        }
    }
    inside
}

#[cfg(test)]
mod tests {
    use super::*;
    use core_bim::Point3;

    fn roof(outline: &[[f64; 3]], span: RoofSpan, supports: Vec<Support>) -> Roof {
        let pts: Vec<Point3> = outline
            .iter()
            .map(|p| Point3::new(p[0], p[1], p[2]))
            .collect();
        let plane = RoofPlane::of(&pts).unwrap();
        let poly: Vec<[f64; 2]> = outline.iter().map(|p| [p[0], p[1]]).collect();
        Roof {
            element: Id::new(),
            plane,
            outline: poly,
            span,
            supports,
            h: 0.05,
        }
    }

    fn support(a: [f64; 2], b: [f64; 2], length: f64) -> Support {
        Support {
            element: Id::new(),
            a,
            b,
            length,
        }
    }

    /// Total force (N) along a direction for each support, by its element.
    fn totals(r: &Roof, out: &Shared, dir: LoadDirection) -> Vec<f64> {
        r.supports
            .iter()
            .map(|s| {
                out.actions
                    .iter()
                    .filter(|a| a.element == s.element && a.direction == dir)
                    .map(|a| match a.kind {
                        ActionKind::Distributed { a, b, q1, q2 } => (q1 + q2) / 2.0 * (b - a),
                        _ => 0.0,
                    })
                    .sum()
            })
            .collect()
    }

    fn pressure(case: &str, q: f64) -> PanelLoad {
        PanelLoad {
            direction: PanelLoadDirection::Gravity,
            ..PanelLoad::new(Id::new(), case, PanelLoadKind::Pressure, q)
        }
    }

    /// Two-way on a square bay bounded by four beams: each takes a quarter of the load, as the
    /// 45° envelope.
    #[test]
    fn two_way_square_bay_gives_each_edge_a_quarter() {
        let sq = [
            [0.0, 0.0, 3.0],
            [6.0, 0.0, 3.0],
            [6.0, 6.0, 3.0],
            [0.0, 6.0, 3.0],
        ];
        let r = roof(
            &sq,
            RoofSpan::TwoWay,
            vec![
                support([0.0, 0.0], [6.0, 0.0], 6.0),
                support([6.0, 0.0], [6.0, 6.0], 6.0),
                support([6.0, 6.0], [0.0, 6.0], 6.0),
                support([0.0, 6.0], [0.0, 0.0], 6.0),
            ],
        );
        let out = r.share(&pressure("Q", 1000.0));
        let t = totals(&r, &out, LoadDirection::Z);
        let total: f64 = t.iter().sum();
        assert!((total + 36_000.0).abs() < 1e-6, "{total}");
        for f in &t {
            assert!((f + 9_000.0).abs() < 150.0, "{t:?}");
        }
    }

    /// One-way across three parallel purlins 2 m apart: the inner one takes twice the outer.
    #[test]
    fn one_way_purlins_take_their_tributary_widths() {
        let rect = [
            [0.0, 0.0, 3.0],
            [6.0, 0.0, 3.0],
            [6.0, 4.0, 3.0],
            [0.0, 4.0, 3.0],
        ];
        let r = roof(
            &rect,
            RoofSpan::OneWay([0.0, 1.0]),
            vec![
                support([0.0, 0.0], [6.0, 0.0], 6.0),
                support([0.0, 2.0], [6.0, 2.0], 6.0),
                support([0.0, 4.0], [6.0, 4.0], 6.0),
            ],
        );
        let out = r.share(&pressure("G", 500.0));
        let t = totals(&r, &out, LoadDirection::Z);
        assert!((t[0] + 3_000.0).abs() < 1e-6, "{t:?}");
        assert!((t[1] + 6_000.0).abs() < 1e-6, "{t:?}");
        assert!((t[2] + 3_000.0).abs() < 1e-6, "{t:?}");
        assert!(!out.cantilever && !out.fallback);
    }

    /// On a sloped roof a projected gravity load is the plan load; a normal one acts on the
    /// sloped area, perpendicular to the roof.
    #[test]
    fn sloped_roof_projected_and_normal_loads() {
        // rises 3 m over 4 m: slope 36.87°, sloped length 5 m
        let r = roof(
            &[
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 3.0],
                [4.0, 6.0, 3.0],
                [0.0, 6.0, 0.0],
            ],
            RoofSpan::OneWay([1.0, 0.0]),
            vec![
                support([0.0, 0.0], [0.0, 6.0], 6.0),
                support([4.0, 0.0], [4.0, 6.0], 6.0),
            ],
        );
        let projected = PanelLoad {
            projected: true,
            ..pressure("Q", 250.0)
        };
        let out = r.share(&projected);
        let z: f64 = totals(&r, &out, LoadDirection::Z).iter().sum();
        assert!((z + 250.0 * 24.0).abs() < 1e-6, "{z}");
        let normal = PanelLoad::new(Id::new(), "W", PanelLoadKind::Pressure, -1000.0);
        let out = r.share(&normal);
        let x: f64 = totals(&r, &out, LoadDirection::X).iter().sum();
        let z: f64 = totals(&r, &out, LoadDirection::Z).iter().sum();
        // suction on 30 m² of roof, away from it: up and towards −x (the normal is (−0.6, 0, 0.8))
        assert!((z - 30_000.0 * 0.8).abs() < 1e-6, "{z}");
        assert!((x + 30_000.0 * 0.6).abs() < 1e-6, "{x}");
    }

    /// A point load between two purlins is shared by the lever rule.
    #[test]
    fn one_way_point_load_by_the_lever_rule() {
        let rect = [
            [0.0, 0.0, 3.0],
            [6.0, 0.0, 3.0],
            [6.0, 3.0, 3.0],
            [0.0, 3.0, 3.0],
        ];
        let r = roof(
            &rect,
            RoofSpan::OneWay([0.0, 1.0]),
            vec![
                support([0.0, 0.0], [6.0, 0.0], 6.0),
                support([0.0, 3.0], [6.0, 3.0], 6.0),
            ],
        );
        let p = PanelLoad {
            points: vec![[3.0, 1.0]],
            direction: PanelLoadDirection::Gravity,
            ..PanelLoad::new(Id::new(), "Q", PanelLoadKind::Point, 900.0)
        };
        let t = totals(&r, &r.share(&p), LoadDirection::Z);
        assert!(
            (t[0] + 600.0).abs() < 1e-9 && (t[1] + 300.0).abs() < 1e-9,
            "{t:?}"
        );
    }
}
