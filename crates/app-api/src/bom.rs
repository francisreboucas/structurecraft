//! Material lists (quantity takeoff): steel members by grade and profile, concrete volume by class
//! and element type, reinforcement by diameter, connection plates and bolts. Net quantities:
//! member lengths between nodes, bars without laps, anchorages or hooks, no waste.

use std::collections::BTreeMap;

use core_bim::{ElementKind, MaterialFamily, MemberKind, Model, SectionRef};
use serde::Serialize;

use crate::resolver::DomainResolver;
use analysis_engine::PropertyResolver;

/// Density of steel (kg/m³), for members, plates and bars.
const STEEL_DENSITY: f64 = 7850.0;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SteelLine {
    pub grade: String,
    pub profile: String,
    pub count: usize,
    /// Total length (m).
    pub length: f64,
    pub kg_per_m: f64,
    pub mass: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct ConcreteLine {
    pub class: String,
    /// "beams", "columns", "braces", "slabs" or "footings".
    pub kind: String,
    /// m³.
    pub volume: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct RebarLine {
    /// Bar diameter (m).
    pub diameter: f64,
    /// Total length (m).
    pub length: f64,
    pub mass: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlateLine {
    pub connection: String,
    pub grade: String,
    /// Thickness × width × height (m).
    pub size: [f64; 3],
    pub mass: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct BoltLine {
    pub standard: String,
    pub diameter: f64,
    pub count: u32,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Totals {
    pub steel_kg: f64,
    pub plates_kg: f64,
    pub concrete_m3: f64,
    pub rebar_kg: f64,
    /// Reinforcement rate of the elements that have bars (kg/m³ of all concrete).
    pub rebar_kg_per_m3: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct MaterialList {
    pub steel: Vec<SteelLine>,
    pub concrete: Vec<ConcreteLine>,
    pub rebar: Vec<RebarLine>,
    pub plates: Vec<PlateLine>,
    pub bolts: Vec<BoltLine>,
    pub totals: Totals,
}

fn bar_kg_per_m(d: f64) -> f64 {
    std::f64::consts::PI * d * d / 4.0 * STEEL_DENSITY
}

/// Builds the material list of a model. Sums start from +0.0 (an empty `f64` sum is −0.0).
pub fn material_list(model: &Model) -> MaterialList {
    let mut steel: BTreeMap<(String, String), SteelLine> = BTreeMap::new();
    let mut concrete: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut rebar: BTreeMap<u64, f64> = BTreeMap::new(); // diameter in µm → length
    let mut plates = vec![];
    let mut bolts: BTreeMap<(String, u64), u32> = BTreeMap::new();
    let mut add_bars = |d: f64, length: f64| {
        if d > 0.0 && length > 0.0 {
            *rebar.entry((d * 1e6).round() as u64).or_default() += length;
        }
    };
    for e in model.elements.values() {
        match &e.kind {
            ElementKind::Member {
                kind,
                axis,
                section,
                ..
            } => {
                let l = axis.length();
                match (e.material.family, section) {
                    (MaterialFamily::Steel, SectionRef::Catalog { designation }) => {
                        let area = DomainResolver
                            .resolve(e)
                            .map(|p| p.section.area)
                            .unwrap_or(0.0);
                        let line = steel
                            .entry((e.material.grade.clone(), designation.clone()))
                            .or_insert(SteelLine {
                                grade: e.material.grade.clone(),
                                profile: designation.clone(),
                                count: 0,
                                length: 0.0,
                                kg_per_m: area * STEEL_DENSITY,
                                mass: 0.0,
                            });
                        line.count += 1;
                        line.length += l;
                        line.mass += area * STEEL_DENSITY * l;
                    }
                    (MaterialFamily::Concrete, SectionRef::Rectangular { b, h }) => {
                        let kind_name = match kind {
                            MemberKind::Beam => "beams",
                            MemberKind::Column => "columns",
                            MemberKind::Brace => "braces",
                        };
                        *concrete
                            .entry((e.material.grade.clone(), kind_name.into()))
                            .or_default() += b * h * l;
                        if let Some(r) = concrete_domain::reinforcement::get(e) {
                            add_bars(r.bottom.diameter, r.bottom.count as f64 * l);
                            if let Some(t) = r.top {
                                add_bars(t.diameter, t.count as f64 * l);
                            }
                            let n = (l / r.stirrup_spacing).floor() + 1.0;
                            let per =
                                2.0 * ((b - 2.0 * r.cover).max(0.0) + (h - 2.0 * r.cover).max(0.0));
                            add_bars(r.stirrup_diameter, n * per);
                        }
                        if let Some(c) = concrete_domain::reinforcement::column(e) {
                            add_bars(c.bars.diameter, c.bars.count as f64 * l);
                            let n = (l / c.tie_spacing).floor() + 1.0;
                            let per =
                                2.0 * ((b - 2.0 * c.cover).max(0.0) + (h - 2.0 * c.cover).max(0.0));
                            add_bars(c.tie_diameter, n * per);
                        }
                    }
                    _ => {}
                }
            }
            ElementKind::Slab { outline, thickness } => {
                let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
                for p in outline {
                    x0 = x0.min(p.x);
                    y0 = y0.min(p.y);
                    x1 = x1.max(p.x);
                    y1 = y1.max(p.y);
                }
                let area = polygon_area(outline);
                *concrete
                    .entry((e.material.grade.clone(), "slabs".into()))
                    .or_default() += area * thickness;
                if let Some(r) = concrete_domain::slab::get(e) {
                    let (lx, ly) = ((x1 - x0).max(0.0), (y1 - y0).max(0.0));
                    let layer = |l: concrete_domain::slab::BarLayer, along: f64, across: f64| {
                        ((across / l.spacing).floor() + 1.0) * along
                    };
                    add_bars(r.bottom_x.diameter, layer(r.bottom_x, lx, ly));
                    add_bars(r.bottom_y.diameter, layer(r.bottom_y, ly, lx));
                    if let Some(t) = r.top_x {
                        add_bars(t.diameter, layer(t, lx, ly));
                    }
                    if let Some(t) = r.top_y {
                        add_bars(t.diameter, layer(t, ly, lx));
                    }
                }
            }
            ElementKind::Footing { b, l, h, .. } => {
                *concrete
                    .entry((e.material.grade.clone(), "footings".into()))
                    .or_default() += b * l * h;
                if let Some(d) = concrete_domain::footing::design(e) {
                    if let Some(x) = d.bars_x {
                        add_bars(x.diameter, ((l / x.spacing).floor() + 1.0) * b);
                    }
                    if let Some(y) = d.bars_y {
                        add_bars(y.diameter, ((b / y.spacing).floor() + 1.0) * l);
                    }
                }
            }
            ElementKind::Connection { params, .. } => {
                use steel_domain::connection::{ConnectionSpec, ConnectionTemplate as T};
                let Ok(spec) = ConnectionSpec::from_params(params) else {
                    continue;
                };
                let (size, group) = match &spec.template {
                    T::ShearTab {
                        plate_thickness,
                        plate_height,
                        bolts: g,
                        lever,
                        edge,
                        ..
                    } => {
                        let d0 = g.bolt.diameter + 0.002;
                        let width = lever.unwrap_or(0.05)
                            + edge.unwrap_or(1.5 * d0)
                            + (g.cols - 1) as f64 * g.gauge;
                        ([*plate_thickness, width, *plate_height], g)
                    }
                    T::EndPlate {
                        plate_thickness,
                        bolts: g,
                        edge,
                        ..
                    } => {
                        let e1 = edge.unwrap_or(1.5 * (g.bolt.diameter + 0.002));
                        let h = (g.rows - 1) as f64 * g.pitch + 2.0 * e1;
                        let w = (g.cols - 1) as f64 * g.gauge + 2.0 * e1;
                        ([*plate_thickness, w, h], g)
                    }
                    T::BasePlate {
                        plate_thickness,
                        b,
                        l,
                        anchors,
                        ..
                    } => ([*plate_thickness, *b, *l], anchors),
                };
                plates.push(PlateLine {
                    connection: e.label(),
                    grade: e.material.grade.clone(),
                    size,
                    mass: size[0] * size[1] * size[2] * STEEL_DENSITY,
                });
                *bolts
                    .entry((
                        group.bolt.standard.clone(),
                        (group.bolt.diameter * 1e6).round() as u64,
                    ))
                    .or_default() += group.rows * group.cols;
            }
            _ => {}
        }
    }
    let steel: Vec<SteelLine> = steel.into_values().collect();
    let concrete: Vec<ConcreteLine> = concrete
        .into_iter()
        .map(|((class, kind), volume)| ConcreteLine {
            class,
            kind,
            volume,
        })
        .collect();
    let rebar: Vec<RebarLine> = rebar
        .into_iter()
        .map(|(d, length)| {
            let d = d as f64 / 1e6;
            RebarLine {
                diameter: d,
                length,
                mass: length * bar_kg_per_m(d),
            }
        })
        .collect();
    let bolts: Vec<BoltLine> = bolts
        .into_iter()
        .map(|((standard, d), count)| BoltLine {
            standard,
            diameter: d as f64 / 1e6,
            count,
        })
        .collect();
    let concrete_m3: f64 = concrete.iter().map(|c| c.volume).sum::<f64>() + 0.0;
    let rebar_kg: f64 = rebar.iter().map(|r| r.mass).sum::<f64>() + 0.0;
    let totals = Totals {
        steel_kg: steel.iter().map(|s| s.mass).sum::<f64>() + 0.0,
        plates_kg: plates.iter().map(|p| p.mass).sum::<f64>() + 0.0,
        concrete_m3,
        rebar_kg,
        rebar_kg_per_m3: if concrete_m3 > 0.0 {
            rebar_kg / concrete_m3
        } else {
            0.0
        },
    };
    MaterialList {
        steel,
        concrete,
        rebar,
        plates,
        bolts,
        totals,
    }
}

/// Area of a plan polygon (shoelace), any orientation.
fn polygon_area(pts: &[core_bim::Point3]) -> f64 {
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    (0..n)
        .map(|i| {
            let (a, b) = (&pts[i], &pts[(i + 1) % n]);
            a.x * b.y - b.x * a.y
        })
        .sum::<f64>()
        .abs()
        / 2.0
}

/// Plain-text material list for the terminal.
pub fn material_text(m: &MaterialList, f: &i18n::Formatter) -> String {
    let t = |k: &str| f.tr(k, &[]);
    let mut s = String::new();
    if !m.steel.is_empty() {
        s += &format!("{}\n", t("bom.steel"));
        for l in &m.steel {
            s += &format!(
                "  {:<10} {:<14} {:>3} × {:>8.2} m  {:>7.2} kg/m  {:>10.1} kg\n",
                l.grade, l.profile, l.count, l.length, l.kg_per_m, l.mass
            );
        }
    }
    if !m.concrete.is_empty() {
        s += &format!("{}\n", t("bom.concrete"));
        for l in &m.concrete {
            s += &format!(
                "  {:<10} {:<10} {:>10.3} m³\n",
                l.class,
                t(&format!("bom.kind.{}", l.kind)),
                l.volume
            );
        }
    }
    if !m.rebar.is_empty() {
        s += &format!("{}\n", t("bom.rebar"));
        for l in &m.rebar {
            s += &format!(
                "  ϕ{:<6.1} {:>10.1} m  {:>10.1} kg\n",
                l.diameter * 1000.0,
                l.length,
                l.mass
            );
        }
    }
    if !m.plates.is_empty() {
        s += &format!("{}\n", t("bom.plates"));
        for l in &m.plates {
            s += &format!(
                "  {:<8} {:<8} {:.0} × {:.0} × {:.0} mm  {:>8.1} kg\n",
                l.connection,
                l.grade,
                l.size[0] * 1000.0,
                l.size[1] * 1000.0,
                l.size[2] * 1000.0,
                l.mass
            );
        }
    }
    if !m.bolts.is_empty() {
        s += &format!("{}\n", t("bom.bolts"));
        for l in &m.bolts {
            s += &format!(
                "  {:<14} ϕ{:<5.0} {:>5}\n",
                l.standard,
                l.diameter * 1000.0,
                l.count
            );
        }
    }
    let tt = &m.totals;
    s += &format!(
        "{}: {:.1} kg · {}: {:.1} kg · {}: {:.3} m³ · {}: {:.1} kg ({:.1} kg/m³)\n{}\n",
        t("bom.total_steel"),
        tt.steel_kg,
        t("bom.total_plates"),
        tt.plates_kg,
        t("bom.total_concrete"),
        tt.concrete_m3,
        t("bom.total_rebar"),
        tt.rebar_kg,
        tt.rebar_kg_per_m3,
        t("bom.note")
    );
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, Session};
    use core_bim::{Author, Origin};

    #[test]
    fn example_quantities() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        let ctx = crate::ExecContext {
            author: Author::Human { user: "t".into() },
            origin: Origin::Cli,
            intent: "bom".into(),
        };
        s.execute(&cmds, &ctx).unwrap();
        let m = material_list(s.model());
        // slab 5 × 4 × 0.12 = 2.4 m³; beams 0.2 × 0.5 × (5 + 4 + 5 + 4) = 1.8 m³; columns 4 × 0.25 × 0.4 × 3 = 1.2 m³
        let vol = |k: &str| {
            m.concrete
                .iter()
                .filter(|c| c.kind == k)
                .map(|c| c.volume)
                .sum::<f64>()
        };
        assert!((vol("slabs") - 2.4).abs() < 1e-9);
        assert!((vol("beams") - 1.8).abs() < 1e-9);
        assert!((vol("columns") - 1.2).abs() < 1e-9);
        // slab bottom X: ϕ8 @ 150 across 4 m → 27 bars of 5 m
        assert!(
            m.rebar
                .iter()
                .any(|r| (r.diameter - 0.008).abs() < 1e-9 && r.length > 27.0 * 5.0)
        );
        assert!(m.totals.rebar_kg > 0.0 && m.totals.rebar_kg_per_m3 > 0.0);
    }
}
