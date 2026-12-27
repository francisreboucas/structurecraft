//! Clashes within the structure: pairs of elements whose solids share space when they should
//! not, such as a brace through a beam or two footings on top of each other.
//!
//! Overlaps that belong to the model are left out: members that meet (an end of one inside the
//! other), the members and connections of a joint, a slab over what holds it, a column on its
//! footing, a pile in its cap, walls and columns cast together, the two braces of an X, and the
//! parts of one component. Roofs and plate elements are not looked at, nor connections against
//! each other.
//!
//! The solids are those of the 3D view ([`crate::model_solids`]). Candidates come from a sweep
//! over the bounding boxes; the exact intersection is made only for them.

use core_bim::{Element, ElementKind, Id, MemberKind, Model};
use glam::DVec3;
use serde::Serialize;

/// Overlaps no deeper than this (m) are contacts.
pub const DEFAULT_TOLERANCE: f64 = 0.001;
/// Overlaps smaller than this (m³, 1 cm³) are not reported.
const MIN_VOLUME: f64 = 1e-6;

/// Two elements that share space.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Clash {
    pub a: Id,
    pub b: Id,
    /// Marks of the elements.
    pub labels: [String; 2],
    /// The highest level at or below the clash.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<String>,
    /// Volume in common (m³).
    pub volume: f64,
    /// Mean depth of the overlap (m).
    pub depth: f64,
    /// Middle of the overlap (m).
    pub position: [f64; 3],
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct ClashReport {
    /// Largest volume first.
    pub clashes: Vec<Clash>,
    /// Pairs too complex to intersect, by their marks: look at them by hand.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub undecided: Vec<[String; 2]>,
}

type Mesh = Vec<Vec<DVec3>>;

struct Body<'a> {
    e: &'a Element,
    meshes: Vec<Mesh>,
    lo: DVec3,
    hi: DVec3,
}

/// A member's axis and how far its section reaches from it.
struct Bar {
    s: DVec3,
    t: DVec3,
    reach: f64,
    kind: MemberKind,
}

fn p3(p: &core_bim::Point3) -> DVec3 {
    DVec3::new(p.x, p.y, p.z)
}

fn bar(e: &Element) -> Option<Bar> {
    let a = e.axis()?;
    let s = crate::parts3d::sizes(e);
    Some(Bar {
        s: p3(&a.start),
        t: p3(&a.end),
        reach: s.d.hypot(s.bf) / 2.0,
        kind: e.member_kind()?,
    })
}

impl Bar {
    fn distance(&self, p: DVec3) -> f64 {
        let d = self.t - self.s;
        let u = ((p - self.s).dot(d) / d.length_squared().max(1e-18)).clamp(0.0, 1.0);
        (self.s + d * u).distance(p)
    }

    /// Whether an end of this member lies in the other.
    fn ends_in(&self, other: &Bar, tol: f64) -> bool {
        [self.s, self.t]
            .iter()
            .any(|p| other.distance(*p) <= other.reach + tol)
    }

    /// Length over which two parallel members run side by side; none when they are not parallel.
    fn alongside(&self, other: &Bar) -> Option<f64> {
        let d = (self.t - self.s).try_normalize()?;
        let o = (other.t - other.s).try_normalize()?;
        if d.dot(o).abs() < 0.9995 {
            return None;
        }
        let (a, b) = ((other.s - self.s).dot(d), (other.t - self.s).dot(d));
        Some(a.max(b).min(self.s.distance(self.t)) - a.min(b).max(0.0))
    }
}

/// Whether two members meet in a joint, so that their solids may share space there.
fn members_meet(a: &Bar, b: &Bar, tol: f64) -> bool {
    use MemberKind::{Brace, Wall};
    // one over the other along their length: drawn twice, or too close
    if a.alongside(b).is_some_and(|l| l > a.reach.max(b.reach)) {
        return false;
    }
    let monolithic = |x: &Bar, y: &Bar| x.kind == Wall && y.kind.is_vertical();
    a.ends_in(b, tol)
        || b.ends_in(a, tol)
        || (a.kind == Brace && b.kind == Brace)
        || monolithic(a, b)
        || monolithic(b, a)
}

/// Whether a member reaches the slab where it ends, or carries it.
fn member_and_slab_meet(m: &Bar, top: f64, thickness: f64, tol: f64) -> bool {
    let (lo, hi) = (m.s.z.min(m.t.z), m.s.z.max(m.t.z));
    // only one that goes through, from below the slab to above it, away from its ends
    m.kind.is_vertical() || !(lo < top - thickness - m.reach - tol && hi > top + m.reach + tol)
}

fn is_foundation(e: &Element) -> bool {
    matches!(
        e.kind,
        ElementKind::Footing { .. }
            | ElementKind::StripFooting { .. }
            | ElementKind::PileCap { .. }
    )
}

/// Whether the overlap of `a` and `b` belongs to the model.
fn belongs(model: &Model, a: &Body, b: &Body, tol: f64) -> bool {
    use ElementKind as K;
    let part = |e: &Element| crate::component_parts::part_of(e).map(|(id, _)| id.to_string());
    if part(a.e).is_some_and(|x| part(b.e) == Some(x)) {
        return true;
    }
    // the pair in one order only
    let either = |f: &dyn Fn(&Body, &Body) -> Option<bool>| f(a, b).or_else(|| f(b, a));
    if let (Some(x), Some(y)) = (bar(a.e), bar(b.e)) {
        return members_meet(&x, &y, tol);
    }
    either(&|x, y| match (&x.e.kind, &y.e.kind) {
        (K::Member { .. }, K::Slab { outline, thickness }) => {
            let top = outline.first()?.z;
            Some(member_and_slab_meet(&bar(x.e)?, top, *thickness, tol))
        }
        (K::Connection { members, .. }, K::Member { .. }) => {
            let m = bar(y.e)?;
            Some(
                members.contains(&y.e.id)
                    || members
                        .iter()
                        .filter_map(|id| model.elements.get(id).and_then(bar))
                        .any(|c| members_meet(&c, &m, tol)),
            )
        }
        // anchors in the concrete, plates under a slab, bolts of neighbouring joints
        (K::Connection { .. }, _) => Some(true),
        // a member that starts or ends in the foundation stands on it
        (K::Member { .. }, _) if is_foundation(y.e) => {
            let m = bar(x.e)?;
            let inside = |p: DVec3| {
                p.cmpge(y.lo - m.reach - tol).all() && p.cmple(y.hi + m.reach + tol).all()
            };
            Some(inside(m.s) || inside(m.t))
        }
        (K::Pile { .. }, K::PileCap { .. }) => {
            Some(concrete_domain::pile_cap::under(y.e, x.e, tol))
        }
        // strips cross at the corners of the building
        (K::StripFooting { .. }, K::StripFooting { .. }) => Some(true),
        _ => None,
    })
    .unwrap_or(false)
}

/// Volume, largest face and middle of a closed mesh.
fn measure(m: &Mesh) -> (f64, f64, DVec3) {
    let (mut volume, mut largest) = (0.0, 0.0f64);
    let (mut lo, mut hi) = (DVec3::INFINITY, DVec3::NEG_INFINITY);
    for f in m {
        let mut twice = DVec3::ZERO;
        for i in 1..f.len().saturating_sub(1) {
            twice += (f[i] - f[0]).cross(f[i + 1] - f[0]);
        }
        volume += f[0].dot(twice) / 6.0;
        largest = largest.max(twice.length() / 2.0);
        for p in f {
            (lo, hi) = (lo.min(*p), hi.max(*p));
        }
    }
    (volume.abs(), largest, (lo + hi) / 2.0)
}

/// The clashes of the model, ignoring overlaps up to `tolerance` (m) deep.
pub fn clashes(model: &Model, tolerance: f64) -> ClashReport {
    let mut bodies: Vec<Body> = model
        .elements
        .values()
        .filter(|e| !matches!(e.kind, ElementKind::Roof { .. } | ElementKind::Plate { .. }))
        .filter_map(|e| {
            let meshes: Vec<Mesh> = crate::model_solids::element_solids(model, e)
                .into_iter()
                .map(|s| s.faces.into_iter().map(|f| f.verts).collect())
                .collect();
            let mut points = meshes.iter().flatten().flatten().copied();
            let first = points.next()?;
            let (lo, hi) = points.fold((first, first), |(l, h), p| (l.min(p), h.max(p)));
            Some(Body { e, meshes, lo, hi })
        })
        .collect();
    bodies.sort_by(|a, b| a.lo.x.total_cmp(&b.lo.x));
    let mut out = ClashReport::default();
    for (i, a) in bodies.iter().enumerate() {
        for b in &bodies[i + 1..] {
            if b.lo.x > a.hi.x - tolerance {
                break;
            }
            let deep = (a.hi.min(b.hi) - a.lo.max(b.lo)).min_element() > tolerance;
            if !deep || belongs(model, a, b, tolerance) {
                continue;
            }
            // by mark, whatever the order of the sweep
            let (a, b) = if a.e.label() <= b.e.label() {
                (a, b)
            } else {
                (b, a)
            };
            let labels = [a.e.label(), b.e.label()];
            let (mut volume, mut depth, mut largest) = (0.0, 0.0f64, 0.0f64);
            let mut at = DVec3::ZERO;
            let mut failed = false;
            for (x, y) in a
                .meshes
                .iter()
                .flat_map(|x| b.meshes.iter().map(move |y| (x, y)))
            {
                if !solids::csg::bounds_overlap(x, y) {
                    continue;
                }
                let Some(common) = solids::csg::intersect(x, y) else {
                    failed = true;
                    continue;
                };
                let (v, face, middle) = measure(&common);
                if face <= 0.0 {
                    continue;
                }
                volume += v;
                depth = depth.max(v / face);
                if v > largest {
                    (largest, at) = (v, middle);
                }
            }
            if volume > MIN_VOLUME && depth > tolerance {
                let level = model
                    .levels
                    .values()
                    .filter(|l| l.elevation <= at.z + tolerance)
                    .max_by(|a, b| a.elevation.total_cmp(&b.elevation))
                    .map(|l| l.name.clone());
                out.clashes.push(Clash {
                    a: a.e.id,
                    b: b.e.id,
                    labels,
                    level,
                    volume,
                    depth,
                    position: at.to_array(),
                });
            } else if failed {
                out.undecided.push(labels);
            }
        }
    }
    out.clashes.sort_by(|a, b| {
        b.volume
            .total_cmp(&a.volume)
            .then_with(|| a.labels.cmp(&b.labels))
    });
    out.undecided.sort();
    out
}

/// Plain-text list for the terminal and agents.
pub fn clash_text(r: &ClashReport, f: &i18n::Formatter) -> String {
    let t = |k: &str| f.tr(k, &[]);
    let mut s = String::new();
    for c in &r.clashes {
        let [x, y, z] = c.position;
        s += &format!(
            "  {} × {}: {:.1} dm³, {:.0} mm · ({x:.3}, {y:.3}, {z:.3}) m{}\n",
            c.labels[0],
            c.labels[1],
            c.volume * 1e3,
            c.depth * 1e3,
            c.level
                .as_ref()
                .map_or(String::new(), |l| format!(" · {l}"))
        );
    }
    for [a, b] in &r.undecided {
        s += &format!("  {a} × {b}: {}\n", t("clash.undecided"));
    }
    if s.is_empty() {
        return format!("{}\n", t("clash.none"));
    }
    format!("{}: {}\n{s}", t("clash.title"), r.clashes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};
    use core_bim::Origin;

    fn of(cmds: Vec<Command>) -> ClashReport {
        let mut s = Session::new("t", "en-US");
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        clashes(s.model(), DEFAULT_TOLERANCE)
    }

    fn member(kind: &str, name: &str, a: [f64; 3], b: [f64; 3], side: f64) -> serde_json::Value {
        serde_json::json!({"op": "create_member", "kind": kind, "start": a, "end": b,
            "material": "C30", "section": {"type": "rectangular", "b": side, "h": side},
            "name": name, "level": "L0"})
    }

    /// The bundled examples have no clashes. The components go on the mixed frame.
    #[test]
    fn examples_are_clean() {
        let read = |t: &str| serde_json::from_str::<Vec<Command>>(t).unwrap();
        let frame = include_str!("../../../examples/mixed-frame.json");
        let mut components = read(frame);
        components.extend(read(include_str!("../../../examples/components.json")));
        for (name, cmds) in [
            ("mixed frame", read(frame)),
            ("components", components),
            (
                "foundations",
                read(include_str!("../../../examples/concrete-foundations.json")),
            ),
            (
                "flat slab",
                read(include_str!("../../../examples/flat-slab.json")),
            ),
            (
                "slab floor",
                read(include_str!("../../../examples/slab-floor.json")),
            ),
        ] {
            assert_eq!(of(cmds), ClashReport::default(), "{name}");
        }
    }

    /// A square brace of 0.10 m that crosses the middle of a 0.20 × 0.20 beam at right angles
    /// takes 0.10·0.10·0.20 = 2 dm³ of it. The members that meet at the columns are no clash,
    /// and a second column in the place of the first is one over its whole height.
    #[test]
    fn a_brace_through_a_beam_and_a_column_drawn_twice() {
        let mut cmds = vec![
            serde_json::json!({"op": "create_level", "name": "L0", "elevation": 0}),
            serde_json::json!({"op": "create_level", "name": "L1", "elevation": 3}),
            member("column", "P1", [0.0; 3], [0.0, 0.0, 3.0], 0.2),
            member("column", "P2", [4.0, 0.0, 0.0], [4.0, 0.0, 3.0], 0.2),
            member("beam", "V1", [0.0, 0.0, 3.0], [4.0, 0.0, 3.0], 0.2),
            member("brace", "D1", [2.0, -2.0, 3.0], [2.0, 2.0, 3.0], 0.1),
        ];
        let run = |c: &[serde_json::Value]| {
            of(serde_json::from_value(serde_json::Value::Array(c.to_vec())).unwrap())
        };
        let r = run(&cmds);
        assert_eq!(r.clashes.len(), 1, "{r:?}");
        let c = &r.clashes[0];
        assert_eq!(c.labels, ["D1", "V1"]);
        assert!((c.volume - 0.002).abs() < 1e-9, "{c:?}");
        assert!((DVec3::from_array(c.position) - DVec3::new(2.0, 0.0, 3.0)).length() < 1e-6);
        assert_eq!(c.level.as_deref(), Some("L1"));

        cmds.push(member(
            "column",
            "P3",
            [0.05, 0.0, 0.0],
            [0.05, 0.0, 3.0],
            0.2,
        ));
        let r = run(&cmds);
        let twice = r.clashes.iter().find(|c| c.labels == ["P1", "P3"]).unwrap();
        assert!((twice.volume - 0.15 * 0.2 * 3.0).abs() < 1e-9, "{twice:?}");
        assert_eq!(r.clashes.len(), 2, "{r:?}");
    }

    /// Footings of 1.50 m under columns 1 m apart overlap by 0.50 m.
    #[test]
    fn footings_on_top_of_each_other() {
        let footing = |c: &str| {
            serde_json::json!({"op": "create_footing", "column": c, "b": 1.5, "l": 1.5, "h": 0.5,
                "material": "C30", "soil_pressure": 200000})
        };
        let r = of(serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L0", "elevation": 0},
            member("column", "P1", [0.0; 3], [0.0, 0.0, 3.0], 0.3),
            member("column", "P2", [1.0, 0.0, 0.0], [1.0, 0.0, 3.0], 0.3),
            footing("P1"),
            footing("P2")
        ]))
        .unwrap());
        assert_eq!(r.clashes.len(), 1, "{r:?}");
        assert!((r.clashes[0].volume - 0.5 * 1.5 * 0.5).abs() < 1e-9);
    }
}
