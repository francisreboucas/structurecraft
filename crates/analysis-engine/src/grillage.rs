//! Slabs by the grillage analogy (the TQS/CYPECAD approach for floors): a rectangular, horizontal
//! slab becomes a grid of nodes at about [`TARGET_SPACING`] with strips running edge to edge in
//! X and Y. Each strip is a bar of width equal to its share of the slab (half at the edges) and
//! the slab thickness; the frame solver splits strips and the supporting beams at the grid
//! nodes, so they work together. Self-weight and area loads (`slab.loads` = {case: Pa}) are
//! applied at the nodes by tributary area. After solving, the strip results are folded into two
//! rows per combination (X and Y) with moments and shears per metre of width.

use core_bim::{
    Element, ElementKind, Id, MemberKind, MemberProperties, Point3, SectionProperties, Tolerance,
};
use serde::{Deserialize, Serialize};

use crate::{AnalysisResults, AnalyticalModel, Bar, MemberResult, node_at};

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
}

/// The grid of one slab: its nodes with their tributary areas, for loading.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SlabGrid {
    pub element: Id,
    pub thickness: f64,
    pub unit_weight: f64,
    pub nodes: Vec<(Point3, f64)>,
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

/// Adds the grillage of a slab to the analytical model. `props` are those of a 1 m strip.
pub fn add_slab(
    am: &mut AnalyticalModel,
    e: &Element,
    props: &MemberProperties,
    tol: &Tolerance,
) -> Result<(), String> {
    let ElementKind::Slab { outline, thickness } = &e.kind else {
        return Err("not a slab".into());
    };
    let (x0, y0, x1, y1, z) = rectangle(outline, tol)
        .ok_or("only rectangular, horizontal, axis-aligned slabs are analyzed")?;
    let (lx, ly) = (x1 - x0, y1 - y0);
    let (nx, ny) = (divisions(lx), divisions(ly));
    let (sx, sy) = (lx / nx as f64, ly / ny as f64);
    let xs: Vec<f64> = (0..=nx).map(|i| x0 + i as f64 * sx).collect();
    let ys: Vec<f64> = (0..=ny).map(|j| y0 + j as f64 * sy).collect();
    let mut grid = SlabGrid {
        element: e.id,
        thickness: *thickness,
        unit_weight: props.unit_weight,
        nodes: vec![],
    };
    // every grid point is a node, so strips and beams are split there
    for (j, y) in ys.iter().enumerate() {
        for (i, x) in xs.iter().enumerate() {
            let p = Point3::new(*x, *y, z);
            node_at(&mut am.nodes, p, tol);
            let wx = if i == 0 || i == nx { sx / 2.0 } else { sx };
            let wy = if j == 0 || j == ny { sy / 2.0 } else { sy };
            grid.nodes.push((p, wx * wy));
        }
    }
    let strip = |width: f64| MemberProperties {
        section: scale(&props.section, width),
        e_modulus: props.e_modulus,
        unit_weight: props.unit_weight,
    };
    for (j, y) in ys.iter().enumerate() {
        let width = if j == 0 || j == ny { sy / 2.0 } else { sy };
        let n1 = node_at(&mut am.nodes, Point3::new(x0, *y, z), tol);
        let n2 = node_at(&mut am.nodes, Point3::new(x1, *y, z), tol);
        am.bars.push(strip_bar(
            e,
            n1,
            n2,
            lx,
            strip(width),
            StripInfo {
                dir: StripDir::X,
                width,
                span: lx,
            },
            j,
        ));
    }
    for (i, x) in xs.iter().enumerate() {
        let width = if i == 0 || i == nx { sx / 2.0 } else { sx };
        let n1 = node_at(&mut am.nodes, Point3::new(*x, y0, z), tol);
        let n2 = node_at(&mut am.nodes, Point3::new(*x, y1, z), tol);
        am.bars.push(strip_bar(
            e,
            n1,
            n2,
            ly,
            strip(width),
            StripInfo {
                dir: StripDir::Y,
                width,
                span: ly,
            },
            i,
        ));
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
    }
}

/// Folds the strip rows of every slab into one row per combination and direction, with
/// moments and shears per metre of width and the largest deflection relative to the strip chord.
pub fn aggregate(results: &mut AnalysisResults) {
    let (strips, mut rest): (Vec<MemberResult>, Vec<MemberResult>) =
        std::mem::take(&mut results.members)
            .into_iter()
            .partition(|r| r.strip.is_some());
    let mut folded: Vec<MemberResult> = vec![];
    for r in strips {
        let info = r.strip.expect("partitioned");
        let w = info.width.max(1e-9);
        let row = folded.iter_mut().find(|f| {
            f.element == r.element
                && f.combination == r.combination
                && f.strip.map(|s| s.dir) == Some(info.dir)
        });
        let (mp, mn, v) = (r.m_pos / w, r.m_neg / w, r.v_max / w);
        match row {
            Some(f) => {
                f.m_pos = f.m_pos.max(mp);
                f.m_neg = f.m_neg.min(mn);
                f.v_max = f.v_max.max(v);
                f.deflection = f.deflection.max(r.deflection);
                f.m_max = if f.m_pos >= -f.m_neg {
                    f.m_pos
                } else {
                    f.m_neg
                };
            }
            None => folded.push(MemberResult {
                element: r.element,
                combination: r.combination.clone(),
                limit_state: r.limit_state,
                n: 0.0,
                v_max: v,
                m_max: if mp >= -mn { mp } else { mn },
                deflection: r.deflection,
                length: info.span,
                m_pos: mp,
                m_neg: mn,
                m_minor: 0.0,
                stations: vec![],
                strip: Some(StripInfo { width: 1.0, ..info }),
            }),
        }
    }
    rest.extend(folded);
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
            },
            e_modulus: 30e9,
            unit_weight: 25e3,
        };
        let mut am = AnalyticalModel::default();
        add_slab(&mut am, &slab, &props, &Tolerance::default()).unwrap();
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
        let r = FrameSolver { pinned_bases: true }.solve(&am, &loads, &[combo]);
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
}
