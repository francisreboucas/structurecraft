//! The analysis model as the views draw it: members as lines along their axes (the wireframe),
//! joints, supports, and the deformed shape magnified by a scale. Shared by the 3D view and the
//! plans and elevations, which only differ in how they project a point.

use std::collections::{BTreeSet, HashMap};

use app_api::core_bim::{Id, LimitState, Model, Point3, Tolerance};
use app_api::environment::resolver::DomainResolver;
use app_api::{AnalysisResults, BaseSupport, PropertyResolver, element_axes, member_ends};
use egui::{Color32, Painter, Pos2, Shape, Stroke, Vec2};

/// A point or vector in world coordinates (m).
pub type P3 = [f64; 3];

/// The scales offered in the menu of the deformed shape, besides the automatic one.
pub const SCALES: [f64; 8] = [1.0, 10.0, 20.0, 50.0, 100.0, 200.0, 500.0, 1000.0];
/// The scales one can type or slide to.
pub const SCALE_RANGE: std::ops::RangeInclusive<f64> = 1.0..=10_000.0;
/// With the automatic scale the largest displacement is drawn at most this share of the model.
const AUTO_SHARE: f64 = 0.08;

fn p3(p: &Point3) -> P3 {
    [p.x, p.y, p.z]
}

fn lerp(a: P3, b: P3, t: f64) -> P3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

fn len(a: P3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}

// ------------------------------------------------------------------ supports

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupportKind {
    Fixed,
    Pinned,
    Springs,
}

/// The supports as the analysis takes them: the bases of the columns and walls on the lowest
/// level, each with its own condition or else the solver's (`pinned`).
pub fn supports(model: &Model, pinned: bool) -> Vec<(P3, SupportKind)> {
    let tol = Tolerance::default();
    let bases: Vec<_> = model
        .elements
        .values()
        .filter(|e| {
            e.member_kind().is_some_and(|k| k.is_vertical())
                && e.ext
                    .get(app_api::components::NON_STRUCTURAL)
                    .and_then(|v| v.as_bool())
                    != Some(true)
        })
        .filter_map(|e| Some((e, member_ends(e)?.0)))
        .collect();
    let lowest = bases.iter().map(|b| b.1.z).fold(f64::INFINITY, f64::min);
    bases
        .into_iter()
        .filter(|(_, p)| p.z <= lowest + tol.length)
        .map(|(e, p)| {
            let kind = match DomainResolver.base_support(e, model) {
                Some(BaseSupport::Fixed) => SupportKind::Fixed,
                Some(BaseSupport::Pinned) => SupportKind::Pinned,
                Some(BaseSupport::Springs(_)) => SupportKind::Springs,
                None if pinned => SupportKind::Pinned,
                None => SupportKind::Fixed,
            };
            (p3(&p), kind)
        })
        .collect()
}

// ------------------------------------------------------------------ deformed shape

/// The displacements of the members in one combination.
#[derive(Debug, Clone, Default)]
pub struct Deformed {
    pub combination: String,
    /// For each member, the displacement (m, global) at parameters t ∈ [0, 1] from its i end.
    members: HashMap<Id, Vec<(f64, P3)>>,
    /// The largest displacement of the members (m).
    pub max: f64,
    /// The automatic scale for it.
    auto: f64,
}

/// The joints' displacements, looked up by position.
struct Joints<'a> {
    cells: HashMap<[i64; 3], Vec<(&'a Point3, P3)>>,
    tol: Tolerance,
}

impl<'a> Joints<'a> {
    const CELL: f64 = 1e-3;

    fn key(p: &Point3) -> [i64; 3] {
        [p.x, p.y, p.z].map(|v| (v / Self::CELL).floor() as i64)
    }

    fn of(res: &'a AnalysisResults, combination: &str) -> Self {
        let mut cells: HashMap<_, Vec<_>> = HashMap::new();
        for n in res.nodes.iter().filter(|n| n.combination == combination) {
            cells
                .entry(Self::key(&n.position))
                .or_default()
                .push((&n.position, [n.u[0], n.u[1], n.u[2]]));
        }
        Self {
            cells,
            tol: Tolerance::default(),
        }
    }

    fn at(&self, p: &Point3) -> Option<P3> {
        let k = Self::key(p);
        for dx in -1..=1 {
            for dy in -1..=1 {
                for dz in -1..=1 {
                    let hit = self
                        .cells
                        .get(&[k[0] + dx, k[1] + dy, k[2] + dz])
                        .and_then(|c| c.iter().find(|(q, _)| q.approx_eq(p, &self.tol)));
                    if let Some((_, u)) = hit {
                        return Some(*u);
                    }
                }
            }
        }
        None
    }
}

/// The combinations whose displacements the results hold, the service ones first; empty with a
/// solver that gives none.
pub fn combinations(res: &AnalysisResults) -> Vec<String> {
    let with: BTreeSet<&str> = res.nodes.iter().map(|n| n.combination.as_str()).collect();
    let (mut sls, uls): (Vec<_>, Vec<_>) = res
        .combinations
        .iter()
        .filter(|c| with.contains(c.name.as_str()))
        .partition(|c| c.limit_state != LimitState::Uls);
    sls.extend(uls);
    sls.into_iter().map(|c| c.name.clone()).collect()
}

/// The combinations to choose from when none is chosen: the service ones (quasi-permanent,
/// frequent and rare), or all when there is none.
fn candidates(res: &AnalysisResults) -> Vec<String> {
    let names = combinations(res);
    let service: Vec<String> = names
        .iter()
        .filter(|n| {
            res.combinations
                .iter()
                .any(|c| c.name == **n && c.limit_state != LimitState::Uls)
        })
        .cloned()
        .collect();
    if service.is_empty() { names } else { service }
}

/// The largest 1, 2 or 5 × 10ⁿ not above `v`.
fn round_down(v: f64) -> f64 {
    let p = 10f64.powf(v.log10().floor());
    let m = v / p;
    let m = if m >= 5.0 {
        5.0
    } else if m >= 2.0 {
        2.0
    } else {
        1.0
    };
    m * p
}

impl Deformed {
    /// The deformed shape in `combination`, or in the service one that moves the most when it
    /// is `None` or not among the results. `None` when the solver gives no joint displacements.
    pub fn new(model: &Model, res: &AnalysisResults, combination: Option<&str>) -> Option<Self> {
        if let Some(c) = combination.filter(|c| res.nodes.iter().any(|n| n.combination == *c)) {
            return Some(Self::of(model, res, c.into()));
        }
        candidates(res)
            .into_iter()
            .map(|c| Self::of(model, res, c))
            .max_by(|a, b| a.max.total_cmp(&b.max))
    }

    fn of(model: &Model, res: &AnalysisResults, combination: String) -> Self {
        let joints = Joints::of(res, &combination);
        let mut members = HashMap::new();
        let mut max: f64 = 0.0;
        for r in &res.members {
            if r.combination != combination || r.strip.is_some() || r.stations.len() < 2 {
                continue;
            }
            let Some(e) = model.elements.get(&r.element) else {
                continue;
            };
            // a member moved since the analysis has no joints there: it is drawn undeformed
            let (Some((i, j)), Some(axes)) = (member_ends(e), element_axes(e)) else {
                continue;
            };
            let (Some(ui), Some(uj)) = (joints.at(&i), joints.at(&j)) else {
                continue;
            };
            let length = r.length.max(1e-9);
            let line: Vec<(f64, P3)> = r
                .stations
                .iter()
                .map(|s| {
                    // the stations' dy and dz are measured from the chord between the ends
                    let t = (s.x / length).clamp(0.0, 1.0);
                    let chord = lerp(ui, uj, t);
                    let d =
                        std::array::from_fn(|k| chord[k] + axes[1][k] * s.dy + axes[2][k] * s.dz);
                    (t, d)
                })
                .collect();
            max = line.iter().map(|p| len(p.1)).fold(max, f64::max);
            members.insert(r.element, line);
        }
        let size = crate::viewport::bounds(model)
            .map(|(a, b)| len([b.x - a.x, b.y - a.y, b.z - a.z]))
            .unwrap_or(0.0);
        let auto = if max > 1e-9 && size > 0.0 {
            round_down(size * AUTO_SHARE / max).clamp(*SCALE_RANGE.start(), *SCALE_RANGE.end())
        } else {
            1.0
        };
        Self {
            combination,
            members,
            max,
            auto,
        }
    }

    /// The scale in use: the one chosen, or the automatic one.
    pub fn scale(&self, chosen: Option<f64>) -> f64 {
        chosen.unwrap_or(self.auto)
    }

    /// The member's deformed axis at `scale`; `None` for what the analysis gives no
    /// displacements of.
    pub fn line(&self, model: &Model, id: Id, scale: f64) -> Option<Vec<P3>> {
        let (i, j) = member_ends(model.elements.get(&id)?)?;
        let (i, j) = (p3(&i), p3(&j));
        Some(
            self.members
                .get(&id)?
                .iter()
                .map(|(t, d)| {
                    let p = lerp(i, j, *t);
                    std::array::from_fn(|k| p[k] + d[k] * scale)
                })
                .collect(),
        )
    }

    /// Among `ids`, the point that moves the most: the member, the index in its line and the
    /// displacement (m).
    pub fn peak(&self, ids: impl Iterator<Item = Id>) -> Option<(Id, usize, f64)> {
        ids.filter_map(|id| {
            let (k, d) = self
                .members
                .get(&id)?
                .iter()
                .map(|p| len(p.1))
                .enumerate()
                .max_by(|a, b| a.1.total_cmp(&b.1))?;
            Some((id, k, d))
        })
        .max_by(|a, b| a.2.total_cmp(&b.2))
        .filter(|p| p.2 > 1e-9)
    }
}

/// What the views need to draw the deformed shape.
#[derive(Clone, Copy)]
pub struct DeformedView<'a> {
    pub shape: &'a Deformed,
    pub scale: f64,
}

/// The factor as it is shown: `×200`, `×12.5`.
pub fn scale_text(fmt: &app_api::i18n::Formatter, scale: f64) -> String {
    let whole = (scale - scale.round()).abs() < 0.05;
    format!("×{}", fmt.number(scale, if whole { 0 } else { 1 }))
}

/// Draws the deformed axes of `ids` and writes the largest displacement among them. Returns the
/// lines on the screen, for picking.
pub fn draw_deformed(
    painter: &Painter,
    project: &dyn Fn(P3) -> Option<Pos2>,
    model: &Model,
    view: DeformedView,
    ids: impl Iterator<Item = Id>,
    color: &dyn Fn(Id) -> Color32,
    fmt: &app_api::i18n::Formatter,
) -> Vec<(Id, Vec<Pos2>)> {
    let mut out = vec![];
    for id in ids {
        let Some(line) = view.shape.line(model, id, view.scale) else {
            continue;
        };
        let screen: Option<Vec<Pos2>> = line.iter().map(|p| project(*p)).collect();
        let Some(screen) = screen.map(crate::viewport::dedup_px) else {
            continue;
        };
        if screen.len() >= 2 {
            painter.add(Shape::line(screen.clone(), Stroke::new(2.5, color(id))));
            out.push((id, screen));
        }
    }
    if let Some((id, k, d)) = view.shape.peak(out.iter().map(|x| x.0))
        && let Some(p) = view
            .shape
            .line(model, id, view.scale)
            .and_then(|l| project(l[k]))
    {
        use crate::theme::scene::{DEFORMED, LABEL_BG};
        painter.circle_filled(p, 3.5, DEFORMED);
        let text = painter.layout_no_wrap(
            fmt.quantity(app_api::i18n::Quantity::Deflection, d),
            egui::FontId::proportional(12.0),
            DEFORMED,
        );
        // under the point: the member's mark is on its axis
        let at = p + Vec2::new(8.0, 8.0);
        painter.rect_filled(
            egui::Rect::from_min_size(at, text.size()).expand2(Vec2::new(4.0, 1.0)),
            3.0,
            LABEL_BG,
        );
        painter.galley(at, text, DEFORMED);
    }
    out
}

// ------------------------------------------------------------------ support symbols

/// Parallel strokes across the quad, from its edge `q0q1` to its edge `q3q2`, slanted.
fn hatch(painter: &Painter, q: [Pos2; 4], stroke: Stroke) {
    const N: usize = 5;
    for k in 0..N {
        let t = (k as f32 + 0.15) / N as f32;
        let a = q[3].lerp(q[2], t);
        let b = q[0].lerp(q[1], t + 0.7 / N as f32);
        painter.line_segment([a, b], stroke);
    }
}

/// A support in the 3D view under the joint `at`, `size` metres wide: a hatched block where it
/// is fixed, a pyramid where it turns freely, a spring where the ground gives.
pub fn draw_support_3d(
    painter: &Painter,
    project: &dyn Fn(P3) -> Option<Pos2>,
    at: P3,
    kind: SupportKind,
    size: f64,
) {
    use crate::theme::scene::{SUPPORT, SUPPORT_FILL};
    let stroke = Stroke::new(1.0, SUPPORT);
    let h = size / 2.0;
    let corner = |sx: f64, sy: f64, z: f64| project([at[0] + sx * h, at[1] + sy * h, at[2] + z]);
    // a face seen from outside (its corners counter-clockwise there) turns the other way on the
    // screen, whose y points down; the solid is convex, so those faces are all one sees
    let face = |pts: &[Option<Pos2>]| -> Option<Vec<Pos2>> {
        let p: Vec<Pos2> = pts.iter().copied().collect::<Option<_>>()?;
        let area: f32 = (0..p.len())
            .map(|i| {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                a.x * b.y - b.x * a.y
            })
            .sum();
        (area < 0.0).then(|| {
            painter.add(Shape::convex_polygon(p.clone(), SUPPORT_FILL, stroke));
            p
        })
    };
    const RING: [(f64, f64); 4] = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let block = |top: f64, bottom: f64| {
        face(&RING.map(|(x, y)| corner(x, y, top)));
        face(&[3, 2, 1, 0].map(|i: usize| corner(RING[i].0, RING[i].1, bottom)));
        for i in 0..4 {
            let (a, b) = (RING[i], RING[(i + 1) % 4]);
            let side = face(&[
                corner(a.0, a.1, bottom),
                corner(b.0, b.1, bottom),
                corner(b.0, b.1, top),
                corner(a.0, a.1, top),
            ]);
            if let Some(s) = side {
                hatch(painter, [s[3], s[2], s[1], s[0]], stroke);
            }
        }
    };
    match kind {
        SupportKind::Fixed => block(0.0, -0.4 * size),
        SupportKind::Pinned => {
            face(&[3, 2, 1, 0].map(|i: usize| corner(RING[i].0, RING[i].1, -0.8 * size)));
            for i in 0..4 {
                let (a, b) = (RING[i], RING[(i + 1) % 4]);
                face(&[
                    corner(a.0, a.1, -0.8 * size),
                    corner(b.0, b.1, -0.8 * size),
                    corner(0.0, 0.0, 0.0),
                ]);
            }
        }
        SupportKind::Springs => {
            block(-0.9 * size, -1.1 * size);
            let coil: Option<Vec<Pos2>> = (0..=8)
                .map(|k| {
                    let x = match k {
                        0 | 8 => 0.0,
                        k if k % 2 == 0 => -0.45,
                        _ => 0.45,
                    };
                    corner(x, 0.0, -0.9 * size * k as f64 / 8.0)
                })
                .collect();
            if let Some(c) = coil {
                painter.add(Shape::line(c, Stroke::new(1.5, SUPPORT)));
            }
        }
    }
}

/// A support in an elevation, under the joint at `p` on the screen.
pub fn draw_support_2d(painter: &Painter, p: Pos2, kind: SupportKind) {
    use crate::theme::scene::SUPPORT;
    let stroke = Stroke::new(1.3, SUPPORT);
    let at = |x: f32, y: f32| p + Vec2::new(x, y);
    // the ground: strokes under a line
    let ground = |y: f32| {
        painter.line_segment([at(-15.0, y), at(15.0, y)], stroke);
        hatch(
            painter,
            [
                at(-15.0, y),
                at(15.0, y),
                at(15.0, y + 8.0),
                at(-20.0, y + 8.0),
            ],
            stroke,
        );
    };
    match kind {
        SupportKind::Fixed => {
            painter.rect_filled(
                egui::Rect::from_min_max(at(-15.0, 0.0), at(15.0, 8.0)),
                0.0,
                SUPPORT,
            );
            ground(8.0);
        }
        SupportKind::Pinned => {
            painter.add(Shape::closed_line(
                vec![at(0.0, 0.0), at(10.0, 16.0), at(-10.0, 16.0)],
                stroke,
            ));
            ground(16.0);
        }
        SupportKind::Springs => {
            let coil = (0..=8)
                .map(|k| {
                    let x = match k {
                        0 | 8 => 0.0,
                        k if k % 2 == 0 => -6.0,
                        _ => 6.0,
                    };
                    at(x, 20.0 * k as f32 / 8.0)
                })
                .collect();
            painter.add(Shape::line(coil, stroke));
            ground(20.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session, SolverKind};

    /// A portal frame (columns 4 m, beam 6 m) under a line load and a push at its top.
    fn portal(solver: SolverKind) -> Session {
        let mut s = Session::new_in("t", "en-US", "brazil");
        s.set_solver(solver);
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L0", "elevation": 0.0},
            {"op": "create_level", "name": "L1", "elevation": 4.0},
            {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 4],
             "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.3},
             "name": "P1"},
            // drawn top to bottom: the results still run from its lower end
            {"op": "create_member", "kind": "column", "start": [6, 0, 4], "end": [6, 0, 0],
             "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.3},
             "name": "P2"},
            {"op": "create_member", "kind": "beam", "start": [0, 0, 4], "end": [6, 0, 4],
             "material": "C30", "section": {"type": "rectangular", "b": 0.2, "h": 0.4},
             "name": "V1"},
            {"op": "add_nodal_load", "position": [0, 0, 4], "case": "G",
             "force": [10000, 0, 0]}
        ]))
        .unwrap();
        s.execute(
            &cmds,
            &ExecContext::local_human(app_api::core_bim::Origin::Cli, "t"),
        )
        .unwrap();
        s.analyze();
        s
    }

    fn named(m: &Model, name: &str) -> Id {
        let e = m
            .elements
            .values()
            .find(|e| e.name.as_deref() == Some(name));
        e.unwrap().id
    }

    /// The members' deformed lines meet at the joints, stay at the fixed bases, follow the push
    /// and sag, and their displacements grow with the scale.
    #[test]
    fn deformed_members_stay_joined() {
        let s = portal(SolverKind::Frame);
        let (m, res) = (s.model(), s.current_analysis().unwrap());
        let d = Deformed::new(m, &res, None).unwrap();
        let state = res
            .combinations
            .iter()
            .find(|c| c.name == d.combination)
            .unwrap()
            .limit_state;
        assert_ne!(state, LimitState::Uls);
        // no other service combination moves the members more
        for c in candidates(&res) {
            assert!(Deformed::new(m, &res, Some(&c)).unwrap().max <= d.max);
        }
        let line = |n: &str, k: f64| d.line(m, named(m, n), k).unwrap();
        let near = |a: P3, b: P3| len([a[0] - b[0], a[1] - b[1], a[2] - b[2]]) < 1e-9;
        let k = 300.0;
        let (p1, p2, v1) = (line("P1", k), line("P2", k), line("V1", k));
        assert!(near(p1[0], [0.0, 0.0, 0.0]) && near(p2[0], [6.0, 0.0, 0.0]));
        assert!(near(*p1.last().unwrap(), v1[0]));
        assert!(near(*p2.last().unwrap(), *v1.last().unwrap()));
        assert!(v1[0][0] > 0.01, "the top follows the push: {:?}", v1[0]);
        let mid = v1[v1.len() / 2][2];
        assert!(mid < v1[0][2] && mid < 4.0, "the beam sags: {mid}");
        // linear in the scale, and the axis itself at zero
        let one = line("V1", 1.0);
        assert!(((v1[0][0]) - one[0][0] * k).abs() < 1e-9);
        assert!(line("V1", 0.0).iter().all(|p| (p[2] - 4.0).abs() < 1e-12));
    }

    #[test]
    fn the_automatic_scale_keeps_the_shape_readable() {
        let s = portal(SolverKind::Frame);
        let d = Deformed::new(s.model(), &s.current_analysis().unwrap(), None).unwrap();
        let size = (36.0f64 + 16.0).sqrt();
        let drawn = d.max * d.scale(None);
        assert!(drawn <= size * AUTO_SHARE + 1e-9 && drawn > size * AUTO_SHARE / 2.6);
        assert_eq!(d.scale(Some(42.0)), 42.0);
        assert_eq!(
            [0.7, 1.0, 3.9, 49.0, 730.0].map(round_down),
            [0.5, 1.0, 2.0, 20.0, 500.0]
        );
    }

    /// A chosen combination is used; one the results no longer have falls back, and a solver
    /// without joint displacements has no deformed shape.
    #[test]
    fn the_combination_is_the_one_chosen() {
        let s = portal(SolverKind::Frame);
        let res = s.current_analysis().unwrap();
        let names = combinations(&res);
        let last = names.last().unwrap();
        let d = Deformed::new(s.model(), &res, Some(last)).unwrap();
        assert_eq!(&d.combination, last);
        assert!(Deformed::new(s.model(), &res, Some("gone")).is_some());
        let s = portal(SolverKind::SimpleSpan);
        let res = s.current_analysis().unwrap();
        assert!(combinations(&res).is_empty());
        assert!(Deformed::new(s.model(), &res, None).is_none());
    }

    #[test]
    fn supports_follow_the_bases_and_the_solver() {
        let s = portal(SolverKind::Frame);
        let kinds = |pinned| -> Vec<SupportKind> {
            supports(s.model(), pinned).iter().map(|x| x.1).collect()
        };
        assert_eq!(kinds(false), [SupportKind::Fixed; 2]);
        assert_eq!(kinds(true), [SupportKind::Pinned; 2]);
        assert!(supports(s.model(), false).iter().all(|x| x.0[2] == 0.0));
    }
}
