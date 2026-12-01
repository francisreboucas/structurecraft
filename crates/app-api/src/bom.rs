//! Material lists (quantity takeoff): steel members by grade and profile, concrete volume by class
//! and element type, reinforcement by diameter, plates (connection plates and plate elements,
//! also grouped by grade and thickness under the workspace's names, RFC 0003) and bolts. Net
//! quantities:
//! member lengths between nodes; bars from the bar schedule ([`crate::drawings`]: no laps or
//! anchorages, stirrups and ties with two hooks); no waste.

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
    /// The connection or plate element.
    pub connection: String,
    pub grade: String,
    /// Thickness × width × height (m); for a plate element, its extents in its plane.
    pub size: [f64; 3],
    /// The catalog plate it is cut from ("CH 12.5", `PL 1/2"`).
    pub name: String,
    /// Area (m²).
    pub area: f64,
    pub mass: f64,
}

/// Plates of one grade and thickness.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct PlateGroup {
    pub grade: String,
    /// m.
    pub thickness: f64,
    pub name: String,
    pub count: usize,
    /// m².
    pub area: f64,
    pub mass: f64,
}

/// Cladding panels of one product (from cladding components).
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct CladdingLine {
    pub panel: String,
    pub manufacturer: String,
    /// m².
    pub area: f64,
    /// kg.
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
    pub plate_groups: Vec<PlateGroup>,
    pub bolts: Vec<BoltLine>,
    /// Cladding panels by product.
    pub cladding: Vec<CladdingLine>,
    pub totals: Totals,
}

/// The name of a plate by its thickness in the model's workspace: "CH 12.5" in Brazil,
/// `PL 1/2"` in the US, "PL 12" elsewhere.
pub fn plate_name(model: &Model, t: f64) -> String {
    plate_name_in(crate::workspace::workspace(&model.info.workspace), t)
}

/// [`plate_name`] in a given workspace: the catalog plate's designation.
pub fn plate_name_in(ws: &crate::workspace::Workspace, t: f64) -> String {
    match ws.plates() {
        Some(s) => s.name_of(t),
        None => format!("PL {}", steel_domain::catalog::mm_text(t)),
    }
}

/// Mass per area (kg/m²) of a plate of thickness `t` (m): the catalog plate's, else steel's.
fn plate_kg_per_m2(model: &Model, t: f64) -> f64 {
    crate::workspace::workspace(&model.info.workspace)
        .plates()
        .and_then(|s| s.plate(t))
        .map_or(t * STEEL_DENSITY, |p| p.mass_per_m2())
}

/// Area of a plane polygon in space (half the length of Newell's normal) and its extents along
/// its first edge and across it.
fn plate_geometry(pts: &[core_bim::Point3]) -> (f64, f64, f64) {
    let n = pts.len();
    if n < 3 {
        return (0.0, 0.0, 0.0);
    }
    let mut nv = [0.0; 3];
    for i in 0..n {
        let (a, b) = (&pts[i], &pts[(i + 1) % n]);
        nv[0] += (a.y - b.y) * (a.z + b.z);
        nv[1] += (a.z - b.z) * (a.x + b.x);
        nv[2] += (a.x - b.x) * (a.y + b.y);
    }
    let len = (nv[0] * nv[0] + nv[1] * nv[1] + nv[2] * nv[2]).sqrt();
    let e = [
        pts[1].x - pts[0].x,
        pts[1].y - pts[0].y,
        pts[1].z - pts[0].z,
    ];
    let el = (e[0] * e[0] + e[1] * e[1] + e[2] * e[2]).sqrt();
    if len < 1e-12 || el < 1e-12 {
        return (0.0, 0.0, 0.0);
    }
    let u = [e[0] / el, e[1] / el, e[2] / el];
    let nn = [nv[0] / len, nv[1] / len, nv[2] / len];
    let v = [
        nn[1] * u[2] - nn[2] * u[1],
        nn[2] * u[0] - nn[0] * u[2],
        nn[0] * u[1] - nn[1] * u[0],
    ];
    let span = |d: [f64; 3]| {
        let proj: Vec<f64> = pts
            .iter()
            .map(|p| p.x * d[0] + p.y * d[1] + p.z * d[2])
            .collect();
        let max = proj.iter().cloned().fold(f64::MIN, f64::max);
        let min = proj.iter().cloned().fold(f64::MAX, f64::min);
        max - min
    };
    (len / 2.0, span(u), span(v))
}

fn bar_kg_per_m(d: f64) -> f64 {
    std::f64::consts::PI * d * d / 4.0 * STEEL_DENSITY
}

/// Builds the material list of a model. Sums start from +0.0 (an empty `f64` sum is −0.0).
pub fn material_list(model: &Model) -> MaterialList {
    let mut steel: BTreeMap<(String, String), SteelLine> = BTreeMap::new();
    let mut concrete: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut plates = vec![];
    let mut bolts: BTreeMap<(String, u64), u32> = BTreeMap::new();
    let mut cladding: Vec<CladdingLine> = vec![];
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
                    (MaterialFamily::Steel, sec @ SectionRef::Parametric(_))
                    | (MaterialFamily::Steel, sec @ SectionRef::Catalog { .. }) => {
                        let designation = &sec.to_string();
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
                            MemberKind::Wall => "walls",
                        };
                        *concrete
                            .entry((e.material.grade.clone(), kind_name.into()))
                            .or_default() += b * h * l;
                    }
                    _ => {}
                }
            }
            ElementKind::Slab { outline, thickness } => {
                let area = polygon_area(outline);
                *concrete
                    .entry((e.material.grade.clone(), "slabs".into()))
                    .or_default() += area * thickness;
            }
            ElementKind::Footing { b, l, h, .. } => {
                *concrete
                    .entry((e.material.grade.clone(), "footings".into()))
                    .or_default() += b * l * h;
            }
            ElementKind::StripFooting { axis, b, h } => {
                *concrete
                    .entry((e.material.grade.clone(), "strip_footings".into()))
                    .or_default() += axis.length() * b * h;
            }
            ElementKind::PileCap { b, l, h, .. } => {
                *concrete
                    .entry((e.material.grade.clone(), "pile_caps".into()))
                    .or_default() += b * l * h;
            }
            ElementKind::Pile {
                diameter, length, ..
            } => {
                *concrete
                    .entry((e.material.grade.clone(), "piles".into()))
                    .or_default() += std::f64::consts::PI * diameter * diameter / 4.0 * length;
            }
            ElementKind::Connection { params, .. } => {
                use steel_domain::connection::ConnectionSpec;
                let Ok(spec) = ConnectionSpec::from_params(params) else {
                    continue;
                };
                // the plate, and the stiffeners or the second angle when there are some
                for size in spec.template.pieces() {
                    let area = size[1] * size[2];
                    plates.push(PlateLine {
                        connection: e.label(),
                        grade: e.material.grade.clone(),
                        size,
                        name: plate_name(model, size[0]),
                        area,
                        mass: area * plate_kg_per_m2(model, size[0]),
                    });
                }
                for (group, count) in spec.template.bolt_lines() {
                    *bolts
                        .entry((
                            group.bolt.standard.clone(),
                            (group.bolt.diameter * 1e6).round() as u64,
                        ))
                        .or_default() += count;
                }
            }
            ElementKind::Plate { outline, thickness } => {
                if let Some(p) = crate::components::cladding_panel(e) {
                    let (area, _, _) = plate_geometry(outline);
                    let line = match cladding
                        .iter_mut()
                        .find(|l: &&mut CladdingLine| l.panel == p.designation)
                    {
                        Some(l) => l,
                        None => {
                            cladding.push(CladdingLine {
                                panel: p.designation.clone(),
                                manufacturer: p.manufacturer.clone(),
                                area: 0.0,
                                mass: 0.0,
                            });
                            cladding.last_mut().expect("just pushed")
                        }
                    };
                    line.area += area;
                    line.mass += area * p.mass;
                    let _ = thickness;
                    continue;
                }
                let (area, w, h) = plate_geometry(outline);
                plates.push(PlateLine {
                    connection: e.label(),
                    grade: e.material.grade.clone(),
                    size: [*thickness, w, h],
                    name: plate_name(model, *thickness),
                    area,
                    mass: area * plate_kg_per_m2(model, *thickness),
                });
            }
        }
    }
    let steel: Vec<SteelLine> = steel.into_values().collect();
    // plates by grade and thickness (to 0.01 mm)
    let mut groups: BTreeMap<(String, u64), PlateGroup> = BTreeMap::new();
    for p in &plates {
        let g = groups
            .entry((p.grade.clone(), (p.size[0] * 1e5).round() as u64))
            .or_insert(PlateGroup {
                grade: p.grade.clone(),
                thickness: p.size[0],
                name: plate_name(model, p.size[0]),
                count: 0,
                area: 0.0,
                mass: 0.0,
            });
        g.count += 1;
        g.area += p.area;
        g.mass += p.mass;
    }
    let plate_groups: Vec<PlateGroup> = groups.into_values().collect();
    let concrete: Vec<ConcreteLine> = concrete
        .into_iter()
        .map(|((class, kind), volume)| ConcreteLine {
            class,
            kind,
            volume,
        })
        .collect();
    // reinforcement from the bar schedule, so quantities agree with the drawings
    let mut rebar: BTreeMap<u64, f64> = BTreeMap::new(); // diameter in µm → length
    for m in crate::drawings::bar_schedule(model) {
        *rebar.entry((m.diameter * 1e6).round() as u64).or_default() += m.count as f64 * m.length;
    }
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
        plate_groups,
        bolts,
        cladding,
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
                "  {:<10} {:<18} {:>3} × {:>8.2} m  {:>7.2} kg/m  {:>10.1} kg\n",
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
                "  {:<8} {:<8} {:<10} {:.0} × {:.0} mm  {:>8.1} kg\n",
                l.connection,
                l.grade,
                l.name,
                l.size[1] * 1000.0,
                l.size[2] * 1000.0,
                l.mass
            );
        }
        s += &format!("{}\n", t("bom.plates_by_thickness"));
        for g in &m.plate_groups {
            s += &format!(
                "  {:<8} {:<10} {:>3} × {:>8.3} m²  {:>10.1} kg\n",
                g.grade, g.name, g.count, g.area, g.mass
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
