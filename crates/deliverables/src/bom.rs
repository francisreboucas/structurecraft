//! Material lists (quantity takeoff): steel members by grade and profile, concrete volume by class
//! and element type, reinforcement by diameter, plates (connection plates and plate elements,
//! also grouped by grade and thickness under the workspace's names, RFC 0003) and bolts. Net
//! quantities:
//! member lengths between nodes; bars from the bar schedule ([`crate::drawings`]: no laps or
//! anchorages, stirrups and ties with two hooks); no waste.

use std::collections::BTreeMap;

use core_bim::{ElementKind, MaterialFamily, MemberKind, Model, SectionRef};
use serde::Serialize;

use analysis_engine::PropertyResolver;
use environment::resolver::DomainResolver;

/// Density of steel (kg/m³), for members, plates and bars.
use steel_domain::material::DENSITY as STEEL_DENSITY;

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

/// Welded mesh of one mesh (RFC 0011 §7): its sheets as laid.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MeshLine {
    /// "Q 138".
    pub mesh: String,
    /// Its series' id ("nbr7481").
    pub series: String,
    pub grade: String,
    /// Sheets laid, and how many of them are cut.
    pub sheets: u32,
    pub cut: u32,
    /// Area covered (m², laps included).
    pub area: f64,
    pub mass: f64,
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
    /// Length under the head (m), from the plies each bolt clamps (RFC 0010 §3.2); none for
    /// anchor rods, whose length is their embedment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<f64>,
    pub count: u32,
    pub nuts: u32,
    pub washers: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub bevelled_washers: u32,
    #[serde(skip_serializing_if = "is_zero")]
    pub lock_nuts: u32,
}

/// One bolt line as a detailer reads it: `ASTM A325 3/4" × 2" — 48 · 48 nuts · 48 washers`.
pub fn bolt_text(l: &BoltLine, t: &dyn Fn(&str) -> String) -> String {
    let d = steel_domain::catalog::bolt_grade(&l.standard)
        .map(|g| g.label(l.diameter))
        .unwrap_or_else(|| format!("Ø{:.0}", l.diameter * 1000.0));
    let len = l
        .length
        .map(|x| {
            format!(
                " × {}",
                steel_domain::fasteners::length_label(l.diameter, x)
            )
        })
        .unwrap_or_default();
    let mut s = format!("{} {d}{len} — {}", l.standard, l.count);
    if l.nuts > 0 {
        s += &format!(" · {} {}", l.nuts, t("bom.nuts").to_lowercase());
    }
    if l.washers + l.bevelled_washers > 0 {
        s += &format!(
            " · {} {}",
            l.washers + l.bevelled_washers,
            t("bom.washers").to_lowercase()
        );
    }
    s
}

/// Welds of one type and size, made in the shop or on site: their total length and the weld
/// metal they take (ρ = 7850 kg/m³ over the weld's section), to estimate electrodes and labour.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct WeldLine {
    /// "fillet" or "groove".
    pub kind: &'static str,
    /// The fillet's leg or the groove's depth (m).
    pub size: f64,
    pub site: bool,
    /// Total welded length (m).
    pub length: f64,
    /// Deposited weld metal (kg).
    pub mass: f64,
}

/// One weld line as a detailer reads it: `fillet 7 mm, shop — 12.40 m, 2.4 kg`.
pub fn weld_text(l: &WeldLine, t: &dyn Fn(&str) -> String) -> String {
    format!(
        "{} {:.0} mm, {} — {:.2} m, {:.1} kg",
        t(&format!("bom.weld_{}", l.kind)),
        l.size * 1000.0,
        t(if l.site { "bom.site" } else { "bom.shop" }),
        l.length,
        l.mass
    )
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// Bolts of one (standard, diameter µm, length µm) line: count, nuts, washers, bevelled
/// washers, lock nuts.
type BoltKey = (String, u64, Option<u64>);

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct Totals {
    pub steel_kg: f64,
    pub plates_kg: f64,
    pub concrete_m3: f64,
    /// Bars and welded mesh.
    pub rebar_kg: f64,
    /// Reinforcement rate of the elements that have bars (kg/m³ of all concrete).
    pub rebar_kg_per_m3: f64,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct MaterialList {
    pub steel: Vec<SteelLine>,
    pub concrete: Vec<ConcreteLine>,
    pub rebar: Vec<RebarLine>,
    /// Welded mesh by mesh (RFC 0011 §7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meshes: Vec<MeshLine>,
    pub plates: Vec<PlateLine>,
    pub plate_groups: Vec<PlateGroup>,
    pub bolts: Vec<BoltLine>,
    /// Welds by type, size and shop or site (RFC 0010 §9).
    pub welds: Vec<WeldLine>,
    /// Cladding panels by product.
    pub cladding: Vec<CladdingLine>,
    pub totals: Totals,
}

/// "Q 138 (nbr7481, CA-60): 6 sheets, 2 cut · 52.30 m² · 113.5 kg".
pub fn mesh_text(l: &MeshLine, t: &dyn Fn(&str) -> String) -> String {
    format!(
        "{} ({}, {}): {} {}, {} {} · {:.2} m² · {:.1} kg",
        l.mesh,
        l.series,
        l.grade,
        l.sheets,
        t("bom.mesh_sheets"),
        l.cut,
        t("bom.mesh_cut"),
        l.area,
        l.mass
    )
}

/// The name of a plate by its thickness in the model's workspace: "CH 12.5" in Brazil,
/// `PL 1/2"` in the US, "PL 12" elsewhere.
pub fn plate_name(model: &Model, t: f64) -> String {
    plate_name_in(environment::workspace::of(model), t)
}

/// [`plate_name`] in a given workspace: the catalog plate's designation.
pub fn plate_name_in(ws: &environment::workspace::Workspace, t: f64) -> String {
    match ws.plates() {
        Some(s) => s.name_of(t),
        None => format!("PL {}", steel_domain::catalog::mm_text(t)),
    }
}

/// Mass per area (kg/m²) of a plate of thickness `t` (m): the catalog plate's, else steel's.
fn plate_kg_per_m2(model: &Model, t: f64) -> f64 {
    environment::workspace::of(model)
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
    let mut bolts: BTreeMap<BoltKey, [u32; 5]> = BTreeMap::new();
    // (groove, size µm, site) → (length, mass)
    let mut welds: BTreeMap<(bool, u64, bool), (f64, f64)> = BTreeMap::new();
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
            // a roof is a load panel: the roofing is not listed (RFC 0015)
            ElementKind::Roof { .. } => {}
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
                // bolts as drawn, each with the length its grip calls for; anchor rods (and
                // bolts of a connection that cannot be drawn) by the template's count
                let um = |x: f64| (x * 1e6).round() as u64;
                let drawn = crate::parts3d::connection_parts(model, e);
                for w in &drawn.welds {
                    let l = welds.entry((w.groove, um(w.size), w.site)).or_default();
                    l.0 += w.length;
                    l.1 += w.area * w.length * steel_domain::welds::WELD_DENSITY;
                }
                let placed = if spec.template.anchored() {
                    vec![]
                } else {
                    drawn.bolts
                };
                if placed.is_empty() {
                    for (group, count) in spec.template.bolt_lines() {
                        let b = &group.bolt;
                        let l: &mut [u32; 5] = bolts
                            .entry((b.standard.clone(), um(b.diameter), None))
                            .or_default();
                        let nuts = 1 + b.lock_nut as u32;
                        l[0] += count;
                        l[1] += count * nuts;
                        l[2] += count * b.washers.map(|w| w.count()).unwrap_or(0);
                        l[3] += count * b.bevelled.map(|w| w.count()).unwrap_or(0);
                        l[4] += count * b.lock_nut as u32;
                    }
                }
                for p in placed {
                    let a = &p.assembly;
                    let l: &mut [u32; 5] = bolts
                        .entry((
                            p.spec.standard.clone(),
                            um(p.spec.diameter),
                            Some(um(a.length)),
                        ))
                        .or_default();
                    l[0] += 1;
                    l[1] += a.nuts;
                    l[2] += a.washers.count();
                    l[3] += a.bevelled.count();
                    l[4] += a.nuts.saturating_sub(1);
                }
            }
            ElementKind::Plate { outline, thickness } => {
                if let Some(p) = crate::component_parts::cladding_panel(e) {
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
    let mut meshes: Vec<MeshLine> = vec![];
    for e in model
        .elements
        .values()
        .filter(|e| e.material.family == core_bim::MaterialFamily::Concrete)
    {
        for s in crate::bars::element_bars(model, e).sheets {
            let i = match meshes
                .iter()
                .position(|l| l.mesh == s.mesh && l.series == s.series)
            {
                Some(i) => i,
                None => {
                    meshes.push(MeshLine {
                        mesh: s.mesh.clone(),
                        series: s.series.clone(),
                        grade: s.grade.clone(),
                        sheets: 0,
                        cut: 0,
                        area: 0.0,
                        mass: 0.0,
                    });
                    meshes.len() - 1
                }
            };
            let l = &mut meshes[i];
            l.sheets += 1;
            l.cut += u32::from(s.cut);
            l.area += s.area;
            l.mass += s.mass;
        }
    }
    meshes.sort_by(|a, b| a.mesh.cmp(&b.mesh));
    let bolts: Vec<BoltLine> = bolts
        .into_iter()
        .map(|((standard, d, length), n)| BoltLine {
            standard,
            diameter: d as f64 / 1e6,
            length: length.map(|l| l as f64 / 1e6),
            count: n[0],
            nuts: n[1],
            washers: n[2],
            bevelled_washers: n[3],
            lock_nuts: n[4],
        })
        .collect();
    let welds: Vec<WeldLine> = welds
        .into_iter()
        .map(|((groove, size, site), (length, mass))| WeldLine {
            kind: if groove { "groove" } else { "fillet" },
            size: size as f64 / 1e6,
            site,
            length,
            mass,
        })
        .collect();
    let concrete_m3: f64 = concrete.iter().map(|c| c.volume).sum::<f64>() + 0.0;
    let rebar_kg: f64 = rebar.iter().map(|r| r.mass).sum::<f64>()
        + meshes.iter().map(|m| m.mass).sum::<f64>()
        + 0.0;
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
        meshes,
        plates,
        plate_groups,
        bolts,
        welds,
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
    if !m.meshes.is_empty() {
        s += &format!("{}\n", t("bom.mesh"));
        for l in &m.meshes {
            s += &format!("  {}\n", mesh_text(l, &t));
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
            s += &format!("  {}\n", bolt_text(l, &t));
        }
    }
    if !m.welds.is_empty() {
        s += &format!("{}\n", t("bom.welds"));
        for l in &m.welds {
            s += &format!("  {}\n", weld_text(l, &t));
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
    use app_api::{Command, Session};
    use core_bim::{Author, Origin};

    #[test]
    fn example_quantities() {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/slab-floor.json")).unwrap();
        let ctx = app_api::ExecContext {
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

    /// RFC 0010 §9: bolts are listed by length, with their nuts and washers; anchor rods by
    /// count, without a length.
    #[test]
    fn bolts_by_length_with_nuts_and_washers() {
        let mut s = Session::new("t", "en-US");
        for text in [
            include_str!("../../../examples/mixed-frame.json"),
            include_str!("../../../examples/components.json"),
        ] {
            let cmds: Vec<Command> = serde_json::from_str(text).unwrap();
            s.execute(&cmds, &app_api::ExecContext::local_human(Origin::Cli, "t"))
                .unwrap();
        }
        let m = material_list(s.model());
        let bolts: Vec<&BoltLine> = m.bolts.iter().filter(|l| l.length.is_some()).collect();
        assert!(!bolts.is_empty(), "{:?}", m.bolts);
        for l in &bolts {
            assert!(l.nuts >= l.count, "{l:?}");
            let len = l.length.unwrap();
            assert!(len > 0.03 && len < 0.2, "{l:?}");
            // A325 bolts come with a hardened washer under the nut
            if l.standard == "ASTM A325" {
                assert_eq!(l.washers, l.count, "{l:?}");
            }
        }
        let n: u32 = m.bolts.iter().map(|l| l.count).sum();
        let expected: u32 = s
            .model()
            .elements
            .values()
            .filter_map(|e| match &e.kind {
                core_bim::ElementKind::Connection { params, .. } => {
                    steel_domain::connection::ConnectionSpec::from_params(params).ok()
                }
                _ => None,
            })
            .map(|c| c.template.bolt_count())
            .sum();
        assert_eq!(n, expected);
        let text = bolt_text(bolts[0], &|k| k.to_string());
        assert!(text.contains(" × "), "{text}");
        // the welds of the shear tabs and base plates, with their metal
        assert!(!m.welds.is_empty());
        for w in &m.welds {
            assert!(w.length > 0.0 && w.mass > 0.0, "{w:?}");
            // a fillet of leg a over L holds a²/2·L·ρ
            if w.kind == "fillet" {
                let per_m = w.size * w.size / 2.0 * STEEL_DENSITY;
                assert!((w.mass / w.length / per_m - 1.0).abs() < 1e-3, "{w:?}");
            }
        }
    }
}
