//! Design of slabs analysed by the grillage or with shell elements (one result row per direction and combination, with
//! moments per metre of width): flexure of the bottom and top reinforcement in X and Y, checked
//! per metre with each code's section strength, and deflection relative to the supports. The
//! bars come from `concrete.slab_reinforcement`; without them each code's minimum is assumed.
//!
//! A member tagged [`STRIP_EXT`] is a strip of a one-way slab (RFC 0012: the flights and
//! landings of a concrete stair): it is checked the same way, its moments divided by its width
//! and its bars along it being the X layers.

use analysis_engine::{MemberResult, grillage::StripDir};
use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;
use serde::{Deserialize, Serialize};

pub const EXT_KEY: &str = "concrete.slab_reinforcement";
/// Extension (`true`) on a rectangular member that is a strip of a one-way slab, `b` wide and
/// `h` thick (RFC 0012): it takes slab reinforcement and slab checks instead of a beam's.
pub const STRIP_EXT: &str = "concrete.slab_strip";

/// Whether a member is a one-way slab strip ([`STRIP_EXT`]).
pub fn is_strip(e: &Element) -> bool {
    e.member_kind().is_some() && e.ext.get(STRIP_EXT).and_then(|v| v.as_bool()) == Some(true)
}

/// Whether an element is designed as a slab: a slab, or a one-way slab strip.
pub fn is_slab_like(e: &Element) -> bool {
    matches!(e.kind, ElementKind::Slab { .. }) || is_strip(e)
}

/// A layer of bars: diameter and spacing (m); or one direction of a welded mesh,
/// `{"mesh": "Q 138"}` (RFC 0011 §7), whose diameter and spacing are its wires': the long
/// wires as read, the cross wires once [`BarLayer::cross`] turns the layer (Y layers of slabs,
/// horizontal layers of walls).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "RawLayer")]
pub struct BarLayer {
    pub diameter: f64,
    pub spacing: f64,
    pub mesh: Option<MeshName>,
}

#[derive(Deserialize)]
struct RawLayer {
    diameter: Option<f64>,
    spacing: Option<f64>,
    mesh: Option<String>,
}

impl TryFrom<RawLayer> for BarLayer {
    type Error = String;
    fn try_from(r: RawLayer) -> Result<Self, String> {
        match (r.mesh, r.diameter, r.spacing) {
            (Some(m), None, None) => MeshName::of(&m)
                .map(BarLayer::of_mesh)
                .ok_or_else(|| format!("{m:?} is not a welded mesh of the catalogs")),
            (Some(_), _, _) => {
                Err("a mesh layer takes its wires from the mesh: give only its name".into())
            }
            (None, Some(diameter), Some(spacing)) => Ok(BarLayer::bars(diameter, spacing)),
            _ => Err("a layer needs a diameter and a spacing, or a mesh".into()),
        }
    }
}

impl Serialize for BarLayer {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        match self.mesh {
            Some(m) => {
                let mut map = s.serialize_map(Some(1))?;
                map.serialize_entry("mesh", m.name())?;
                map.end()
            }
            None => {
                let mut map = s.serialize_map(Some(2))?;
                map.serialize_entry("diameter", &self.diameter)?;
                map.serialize_entry("spacing", &self.spacing)?;
                map.end()
            }
        }
    }
}

impl BarLayer {
    /// Loose bars of diameter `d` every `s` (m).
    pub fn bars(diameter: f64, spacing: f64) -> BarLayer {
        BarLayer {
            diameter,
            spacing,
            mesh: None,
        }
    }
    /// A mesh's long wires.
    pub fn of_mesh(m: MeshName) -> BarLayer {
        let w = m.mesh().long;
        BarLayer {
            diameter: w.diameter * 1e-3,
            spacing: w.spacing * 1e-3,
            mesh: Some(m),
        }
    }
    /// The layer across this one: a mesh's cross wires (loose bars stay as they are).
    pub fn cross(self) -> BarLayer {
        match self.mesh {
            Some(m) => {
                let w = m.mesh().cross;
                BarLayer {
                    diameter: w.diameter * 1e-3,
                    spacing: w.spacing * 1e-3,
                    mesh: Some(m),
                }
            }
            None => self,
        }
    }
    /// Area per metre of width (m²/m).
    pub fn area(&self) -> f64 {
        std::f64::consts::PI * self.diameter.powi(2) / 4.0 / self.spacing
    }
    /// The grade of a mesh's wires (CA-60); loose bars take the element's.
    pub fn mesh_grade(&self) -> Option<&'static crate::rebar::RebarGrade> {
        self.mesh
            .and_then(|m| crate::rebar::grade(&m.series().grade))
    }
}

/// A welded mesh of the catalogs, by its name ("Q 138").
#[derive(Clone, Copy)]
pub struct MeshName(&'static crate::mesh::MeshSeries, &'static crate::mesh::Mesh);

impl PartialEq for MeshName {
    fn eq(&self, o: &Self) -> bool {
        std::ptr::eq(self.1, o.1)
    }
}

impl std::fmt::Debug for MeshName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.1.name)
    }
}

impl MeshName {
    pub fn of(name: &str) -> Option<MeshName> {
        crate::mesh::find(name).map(|(s, m)| MeshName(s, m))
    }
    /// A mesh of a series.
    pub fn in_series(
        s: &'static crate::mesh::MeshSeries,
        m: &'static crate::mesh::Mesh,
    ) -> MeshName {
        MeshName(s, m)
    }
    pub fn name(self) -> &'static str {
        &self.1.name
    }
    pub fn series(self) -> &'static crate::mesh::MeshSeries {
        self.0
    }
    pub fn mesh(self) -> &'static crate::mesh::Mesh {
        self.1
    }
}

/// Slab reinforcement: the X bars run along X (they carry the X-strip moments) and sit in the
/// outer layer; the Y bars sit on top of them (bottom) or under them (top).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlabReinforcement {
    pub bottom_x: BarLayer,
    pub bottom_y: BarLayer,
    #[serde(default)]
    pub top_x: Option<BarLayer>,
    #[serde(default)]
    pub top_y: Option<BarLayer>,
    pub cover: f64,
    /// Reinforcing steel grade ("CA-50"); the workspace's when omitted (RFC 0011).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<String>,
    /// How far the top bars reach past their supports (RFC 0011 §6.3); the project's
    /// `slab_top_bars` setting when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_bars: Option<core_bim::TopBarRule>,
}

/// A slab's reinforcement; mesh layers in Y are the mesh's cross wires.
pub fn get(e: &Element) -> Option<SlabReinforcement> {
    e.ext
        .get(EXT_KEY)
        .and_then(|v| serde_json::from_value::<SlabReinforcement>(v.clone()).ok())
        .map(|mut r| {
            r.bottom_y = r.bottom_y.cross();
            r.top_y = r.top_y.map(BarLayer::cross);
            r
        })
}

/// Why a slab or wall reinforcement's meshes cannot be laid: the two directions of a face must
/// be the same mesh (its long and cross wires), or both bars.
pub fn mesh_pairs(pairs: &[(&str, Option<BarLayer>, Option<BarLayer>)]) -> Result<(), String> {
    for (face, a, b) in pairs {
        let (ma, mb) = (a.and_then(|l| l.mesh), b.and_then(|l| l.mesh));
        if (ma.is_some() || mb.is_some()) && ma != mb {
            return Err(format!(
                "a welded mesh covers both directions of the {face} face: name the same mesh in both"
            ));
        }
    }
    Ok(())
}

/// What a design code supplies to check a slab.
pub struct Rules<'a> {
    pub code: &'a str,
    pub flexure_clause: &'a str,
    /// Minimum reinforcement per metre for thickness h and effective depth d, with its formula.
    pub as_min: &'a dyn Fn(f64, f64) -> (f64, &'static str),
    /// Moment strength per metre for effective depth d, area per metre and the steel's fyk,
    /// with its record.
    pub strength: &'a dyn Fn(f64, f64, f64) -> (f64, Vec<S>),
    /// fyk of the element's bars (Pa); a mesh layer has its wires'.
    pub fyk: f64,
    pub deflection_ratio: f64,
    pub deflection_clause: &'a str,
}

/// Assumed distance from the face to the centre of the outer bars without reinforcement data.
const DEFAULT_COVER: f64 = 0.025;
const DEFAULT_BAR: f64 = 0.008;

pub fn check(ctx: &CheckContext, rules: &Rules) -> Vec<CheckResult> {
    // a slab's thickness, or a one-way strip's thickness and width
    let (h, width) = match (&ctx.element.kind, ctx.element.section()) {
        (ElementKind::Slab { thickness, .. }, _) => (*thickness, None),
        (_, Some(core_bim::SectionRef::Rectangular { b, h })) if is_strip(ctx.element) => {
            (*h, Some(*b))
        }
        _ => return vec![],
    };
    let per_metre = width.unwrap_or(1.0);
    let basis = if width.is_some() {
        "note.slab_strip"
    } else if ctx.results.iter().any(|r| r.strip.is_some_and(|s| s.shell)) {
        "note.slab_shell"
    } else {
        "note.slab_grillage"
    };
    let rebar = get(ctx.element);
    let mut out = vec![];
    // a strip's whole-member rows act along it (X); a slab's come per grillage direction
    let in_dir = |r: &MemberResult, dir: StripDir| match width {
        Some(_) => dir == StripDir::X && r.strip.is_none(),
        None => r.strip.map(|s| s.dir) == Some(dir),
    };
    let row = |dir: StripDir, ls: LimitState, f: &dyn Fn(&MemberResult) -> f64| {
        ctx.results
            .iter()
            .filter(|r| r.limit_state == ls && in_dir(r, dir))
            .max_by(|a, b| f(a).total_cmp(&f(b)))
            .copied()
    };
    for (dir, top, key) in [
        (StripDir::X, false, "check.slab_bottom_x"),
        (StripDir::Y, false, "check.slab_bottom_y"),
        (StripDir::X, true, "check.slab_top_x"),
        (StripDir::Y, true, "check.slab_top_y"),
    ] {
        let pick = |r: &MemberResult| if top { -r.m_neg } else { r.m_pos };
        let Some(r) = row(dir, LimitState::Uls, &pick) else {
            continue;
        };
        let m = pick(r) / per_metre;
        if m <= 0.0 {
            continue;
        }
        // effective depth: X bars in the outer layer, Y bars next to them
        let (layer, other, cover) = match &rebar {
            Some(rb) => {
                let (l, o) = match (dir, top) {
                    (StripDir::X, false) => (Some(rb.bottom_x), None),
                    (StripDir::Y, false) => (Some(rb.bottom_y), Some(rb.bottom_x)),
                    (StripDir::X, true) => (rb.top_x, None),
                    (StripDir::Y, true) => (rb.top_y, rb.top_x),
                };
                (l, o, rb.cover)
            }
            None => (None, None, DEFAULT_COVER),
        };
        let dia = layer.map_or(DEFAULT_BAR, |l| l.diameter);
        let inner = if dir == StripDir::Y {
            other.map_or(DEFAULT_BAR, |o| o.diameter)
        } else {
            0.0
        };
        let d = h - cover - inner - dia / 2.0;
        let (as_min, min_formula) = (rules.as_min)(h, d);
        let mut notes: Vec<&str> = vec![basis];
        let (as_, label, formula) = match layer {
            Some(l) => {
                if l.area() < as_min {
                    notes.push("note.below_minimum_steel");
                }
                (l.area(), "step.as_slab", "π·ϕ²/4 / s")
            }
            None => {
                notes.push(if rebar.is_some() {
                    "note.no_bars_at_face"
                } else {
                    "note.slab_as_min_assumed"
                });
                (
                    if rebar.is_some() { 0.0 } else { as_min },
                    "step.as_min",
                    min_formula,
                )
            }
        };
        let fyk = layer
            .and_then(|l| l.mesh_grade())
            .map_or(rules.fyk, |g| g.fyk_pa());
        let (m_rd, rec) = if as_ > 0.0 {
            (rules.strength)(d, as_, fyk)
        } else {
            (0.0, vec![])
        };
        let mut steps = vec![
            S::q(
                "m",
                "step.m_slab",
                "per metre of width",
                m,
                Quantity::Moment,
            ),
            S::q("h", "step.height", "", h, Quantity::SectionLength),
            S::q("d", "step.effective_depth", "", d, Quantity::SectionLength),
            S::q("As,min", "step.as_min", min_formula, as_min, Quantity::Area),
            S::q("As", label, formula, as_, Quantity::Area),
        ];
        if let Some(m) = layer.and_then(|l| l.mesh) {
            notes.push("note.welded_mesh");
            steps.push(S::q("fyk", "step.fy", m.name(), fyk, Quantity::Stress));
        }
        steps.extend(rec);
        out.push(
            ctx.result(
                rules.code,
                rules.flexure_clause,
                key,
                &r.combination,
                Quantity::Moment,
                m,
                m_rd,
                &notes,
            )
            .with_steps(steps),
        );
    }
    // deflection relative to the supports, the worse direction
    let worst = [StripDir::X, StripDir::Y]
        .into_iter()
        .filter_map(|dir| {
            row(dir, LimitState::Sls, &|r: &MemberResult| {
                r.deflection / r.length.max(1e-9)
            })
        })
        .max_by(|a, b| (a.deflection / a.length).total_cmp(&(b.deflection / b.length)));
    if let Some(r) = worst {
        let lim = r.length / rules.deflection_ratio;
        out.push(
            ctx.result(
                rules.code,
                rules.deflection_clause,
                "check.deflection",
                &r.combination,
                Quantity::Deflection,
                r.deflection,
                lim,
                &["note.elastic_uncracked", basis],
            )
            .with_steps(vec![
                S::q("L", "step.span", "strip span", r.length, Quantity::Length),
                S::q(
                    "δ",
                    "step.deflection",
                    "relative to the strip ends",
                    r.deflection,
                    Quantity::Deflection,
                ),
                S::q(
                    "δlim",
                    "step.deflection_limit",
                    "",
                    lim,
                    Quantity::Deflection,
                ),
            ]),
        );
    }
    out
}

/// Punching of a flat slab around a supporting column (no beams framing into its top): the
/// force is the column's axial force at the slab minus that of the column above; the control
/// perimeter of each code is cut to the part inside the slab (edge and corner columns), and the
/// slab load inside it is not deducted (conservative). d and ρ come from the top bars.
pub fn punching(
    f: crate::footing::Family,
    code: &str,
    ctx: &CheckContext,
    slab: &Element,
    above: Option<&CheckContext>,
) -> Vec<CheckResult> {
    use crate::footing::{Family, Punch, column_plan, punching as punch};
    let ElementKind::Slab {
        outline,
        thickness: h,
    } = &slab.kind
    else {
        return vec![];
    };
    let Some(c) = crate::material::grade(&slab.material.grade) else {
        return vec![];
    };
    let Some(axis) = ctx.element.axis() else {
        return vec![];
    };
    let top = axis.upper();
    let poly: Vec<(f64, f64)> = outline.iter().map(|p| (p.x, p.y)).collect();
    let rebar = get(slab);
    let cover = rebar.as_ref().map_or(DEFAULT_COVER, |r| r.cover);
    let (tx, ty) = rebar.as_ref().map_or((None, None), |r| (r.top_x, r.top_y));
    let dx = h - cover - tx.map_or(DEFAULT_BAR, |l| l.diameter) / 2.0;
    let dy = h
        - cover
        - tx.map_or(DEFAULT_BAR, |l| l.diameter)
        - ty.map_or(DEFAULT_BAR, |l| l.diameter) / 2.0;
    let d = (dx + dy) / 2.0;
    let rho = match (tx, ty) {
        (Some(x), Some(y)) => (x.area() / dx * (y.area() / dy)).sqrt(),
        _ => 0.0015,
    };
    let (cx, cy, _, _) = column_plan(
        ctx.element,
        ctx.props.section.depth,
        ctx.props.section.width,
    );
    // force transferred by the slab in each ULS combination
    let force = |r: &MemberResult| {
        let below = r.stations.last().map_or(r.n, |s| s.n);
        let up = above
            .and_then(|a| a.results.iter().find(|x| x.combination == r.combination))
            .map_or(0.0, |x| x.stations.first().map_or(x.n, |s| s.n));
        below - up
    };
    let Some(r) = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls)
        .max_by(|a, b| force(a).total_cmp(&force(b)))
    else {
        return vec![];
    };
    let n = force(r);
    if n <= 0.0 {
        return vec![];
    }
    // part of the control perimeter inside the slab: sample the rounded rectangle around the column
    let dist = match f {
        Family::Aci318 | Family::Is456 => d / 2.0,
        Family::Ec2 | Family::Nbr6118 => 2.0 * d,
    };
    let samples = 144;
    let inside_count = (0..samples)
        .filter(|k| {
            let t = *k as f64 / samples as f64 * std::f64::consts::TAU;
            let (sx, sy) = (t.cos(), t.sin());
            // point on the offset outline in direction t (rectangle grown by `dist`)
            let rx = cx / 2.0 + dist;
            let ry = cy / 2.0 + dist;
            let k = (sx.abs() / rx).max(sy.abs() / ry).max(1e-12);
            analysis_engine::grillage::inside((top.x + sx / k, top.y + sy / k), &poly)
        })
        .count();
    let fraction = (inside_count as f64 / samples as f64).max(0.25);
    let p = Punch {
        cx,
        cy,
        d,
        rho,
        q: 0.0,
        n,
        fck: c.fck,
    };
    let (demand, cap, clause, mut steps) = punch(f, &p);
    let effective = demand / fraction;
    steps.insert(
        0,
        S::q(
            "F",
            "step.v_punch",
            "N(column below) − N(column above)",
            n,
            Quantity::Force,
        ),
    );
    steps.insert(
        1,
        S::q(
            "d",
            "step.effective_depth",
            "top bars, (dx + dy)/2",
            d,
            Quantity::SectionLength,
        ),
    );
    steps.push(S::number(
        "k",
        "step.perimeter_fraction",
        "part of the perimeter inside the slab",
        fraction,
        2,
    ));
    steps.push(S::q(
        "v,eff",
        "step.v_stress",
        "v / k",
        effective,
        Quantity::Stress,
    ));
    steps.push(S::q("vRd", "step.v_stress_rd", "", cap, Quantity::Stress));
    let mut notes = vec!["note.punching_slab"];
    if rebar
        .as_ref()
        .is_none_or(|r| r.top_x.is_none() || r.top_y.is_none())
    {
        notes.push("note.punching_rho_min");
    }
    vec![
        ctx.result(
            code,
            clause,
            "check.slab_punching",
            &r.combination,
            Quantity::Stress,
            effective,
            cap,
            &notes,
        )
        .with_steps(steps)
        .on(slab),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layer_area_per_metre() {
        // ϕ10 every 150 mm: 78.54/0.15 = 523.6 mm²/m
        let l = BarLayer::bars(0.010, 0.15);
        assert!((l.area() - 523.6e-6).abs() < 1e-8);
    }

    /// RFC 0011 §7.2: a mesh layer reads its wires from the catalog, the cross wires across.
    #[test]
    fn mesh_layers_read_their_wires() {
        let l: BarLayer = serde_json::from_value(serde_json::json!({"mesh": "L 196"})).unwrap();
        assert_eq!(l.mesh.unwrap().name(), "L 196");
        assert!(l.area() > l.cross().area());
        assert_eq!(l.mesh_grade().unwrap().name, "CA-60");
        assert_eq!(
            serde_json::to_value(l).unwrap(),
            serde_json::json!({"mesh": "L 196"})
        );
        for bad in [
            serde_json::json!({"mesh": "Q 999"}),
            serde_json::json!({"mesh": "Q 138", "diameter": 0.004}),
            serde_json::json!({"diameter": 0.008}),
        ] {
            assert!(serde_json::from_value::<BarLayer>(bad).is_err());
        }
        let b = BarLayer::bars(0.008, 0.15);
        assert_eq!(
            serde_json::to_value(b).unwrap(),
            serde_json::json!({"diameter": 0.008, "spacing": 0.15})
        );
    }
}
