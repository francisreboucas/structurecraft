//! Wind on roofs (RFC 0015 phase 2): the building's wind data (NBR 6123: V0, S1, terrain
//! category, class, S3) give the dynamic pressure at the top of the roofs, and each roof face
//! takes, for each wind case, the external coefficient of its zone minus the internal one that
//! is worse for it, as a normal pressure.
//!
//! The tables are data (`environments/<env>/wind.toml`), so that an office can check them and
//! replace them; an environment without the file offers no wind generation.

use std::collections::BTreeMap;
use std::f64::consts::FRAC_1_SQRT_2;

use core_bim::{
    ElementKind, Id, Model, PanelLoad, PanelLoadDirection, PanelLoadKind, RoofPlane, WindClass,
};
use serde::Deserialize;

/// A roof face: its id, plan outline, plane and corner heights.
type Face = (Id, Vec<[f64; 2]>, RoofPlane, Vec<f64>);

/// The wind tables of an environment.
#[derive(Debug, Clone, Deserialize)]
pub struct WindTable {
    /// The standard the tables come from, for the report.
    pub standard: String,
    /// Whether someone has checked the file against the standard.
    #[serde(default)]
    pub verified: bool,
    s2: S2,
    roof: Vec<Band>,
}

#[derive(Debug, Clone, Deserialize)]
struct S2 {
    /// Gradient height z_g of each category (m): the formula holds up to it.
    zg: [f64; 5],
    fr: [f64; 3],
    b: [[f64; 3]; 5],
    p: [[f64; 3]; 5],
}

/// Roof coefficients for h/b up to `h_over_b`: rows of [slope°, EF, GH, EG, FH].
#[derive(Debug, Clone, Deserialize)]
struct Band {
    h_over_b: f64,
    rows: Vec<[f64; 5]>,
}

impl WindTable {
    pub fn parse(text: &str) -> Result<WindTable, String> {
        let t: WindTable = toml::from_str(text).map_err(|e| e.to_string())?;
        if t.roof.is_empty() {
            return Err("wind.toml: no [[roof]] table".into());
        }
        if t.roof.windows(2).any(|w| w[1].h_over_b <= w[0].h_over_b) {
            return Err("wind.toml: the [[roof]] bands must grow in h_over_b".into());
        }
        for b in &t.roof {
            if b.rows.is_empty() || b.rows.windows(2).any(|w| w[1][0] <= w[0][0]) {
                return Err(format!(
                    "wind.toml: the rows of band h/b ≤ {} must grow in slope",
                    b.h_over_b
                ));
            }
        }
        Ok(t)
    }

    /// The tables of the model's environment, if it has them. A project whose environment
    /// snapshot predates the wind tables reads those of the installed environment of the same
    /// id (`stcad project env update` brings them into the project).
    pub fn of(m: &Model) -> Option<WindTable> {
        let ws = crate::workspace::of(m);
        let text = ws.environment.file("wind.toml").or_else(|| {
            crate::workspace::find(ws.id).and_then(|w| w.environment.file("wind.toml"))
        })?;
        WindTable::parse(text).ok()
    }

    /// S2 = b · Fr · (z/10)^p at height `z` (m) above the ground (NBR 6123 §5.3.3): held at
    /// its value at z_g above z_g, and in category V constant up to 10 m.
    pub fn s2(&self, terrain: u8, class: WindClass, z: f64) -> f64 {
        let c = (terrain.clamp(1, 5) - 1) as usize;
        let k = match class {
            WindClass::A => 0,
            WindClass::B => 1,
            WindClass::C => 2,
        };
        let low = if c == 4 { 10.0 } else { 0.0 };
        let z = z.clamp(low, self.s2.zg[c].max(low));
        self.s2.b[c][k] * self.s2.fr[k] * (z / 10.0).powf(self.s2.p[c][k])
    }

    /// [EF, GH, EG, FH] for a roof sloped `slope` degrees on a building of ratio `h_over_b`.
    pub fn roof_coefficients(&self, slope: f64, h_over_b: f64) -> [f64; 4] {
        let band = self
            .roof
            .iter()
            .find(|b| h_over_b <= b.h_over_b)
            .unwrap_or_else(|| self.roof.last().expect("checked at parse"));
        let rows = &band.rows;
        let pick = |r: &[f64; 5]| [r[1], r[2], r[3], r[4]];
        if slope <= rows[0][0] {
            return pick(&rows[0]);
        }
        for w in rows.windows(2) {
            let (a, b) = (&w[0], &w[1]);
            if slope <= b[0] {
                let u = (slope - a[0]) / (b[0] - a[0]);
                return std::array::from_fn(|i| a[i + 1] + (b[i + 1] - a[i + 1]) * u);
            }
        }
        pick(rows.last().expect("checked at parse"))
    }
}

/// What one roof face takes in one case.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceWind {
    pub roof: Id,
    pub case: String,
    /// "EF", "GH", "EG", "FH" or "IJ" (NBR 6123:2023 Table 7).
    pub zone: &'static str,
    pub cpe: f64,
    pub cpi: f64,
    /// The net normal pressure (Pa), positive pressing on the roof.
    pub q: f64,
}

/// The outcome of [`roof_wind`]: the numbers for the report and the loads.
#[derive(Debug, Clone)]
pub struct RoofWind {
    pub standard: String,
    pub verified: bool,
    /// Height of the top of the roofs above the ground (m), S2 there, Vk (m/s), q (Pa).
    pub z: f64,
    pub s2: f64,
    pub vk: f64,
    pub q: f64,
    /// Eave height over the smaller plan side of the roofs.
    pub h_over_b: f64,
    pub faces: Vec<FaceWind>,
    pub loads: Vec<PanelLoad>,
}

/// The wind on `roofs` (every roof when empty) for each case (see [`FaceWind::zone`]): case → the direction the wind
/// blows towards, degrees counter-clockwise from +X in plan (0 blows along +X). `cpi` lists the
/// internal coefficients to consider (none: 0); each face takes the worse of them.
pub fn roof_wind(
    m: &Model,
    cases: &BTreeMap<String, f64>,
    cpi: &[f64],
    roofs: &[Id],
) -> Result<RoofWind, String> {
    let table = WindTable::of(m)
        .ok_or("this project's environment has no wind tables (wind.toml)".to_string())?;
    let wind = m
        .building
        .as_ref()
        .map(|b| b.actions.wind.clone())
        .unwrap_or_default();
    let (Some(v0), Some(terrain), Some(class)) = (wind.speed, wind.terrain, wind.class) else {
        return Err(
            "set the building's wind first: basic speed V0, terrain category and \
             class (Building › Actions)"
                .into(),
        );
    };
    if cases.is_empty() {
        return Err("give at least one wind case".into());
    }
    for case in cases.keys() {
        if !m.load_cases.contains_key(case) {
            return Err(format!("unknown load case '{case}'"));
        }
    }
    let faces: Vec<Face> = m
        .elements
        .values()
        .filter(|e| roofs.is_empty() || roofs.contains(&e.id))
        .filter_map(|e| match &e.kind {
            ElementKind::Roof { outline, .. } => Some((e, outline)),
            _ => None,
        })
        .map(|(e, outline)| {
            let plane = RoofPlane::of(outline)
                .ok_or_else(|| format!("{}: its outline is not a plane polygon", e.label()))?;
            Ok((
                e.id,
                outline.iter().map(|p| [p.x, p.y]).collect(),
                plane,
                outline.iter().map(|p| p.z).collect(),
            ))
        })
        .collect::<Result<_, String>>()?;
    if faces.is_empty() {
        return Err("the model has no roof".into());
    }
    // the ground: the lowest member end, else 0
    let ground = m
        .elements
        .values()
        .filter_map(|e| match &e.kind {
            ElementKind::Member { axis, .. } => Some(axis.start.z.min(axis.end.z)),
            _ => None,
        })
        .reduce(f64::min)
        .unwrap_or(0.0);
    let zs = faces.iter().flat_map(|f| f.3.iter().copied());
    let (low, top) = zs.fold((f64::MAX, f64::MIN), |(a, b), z| (a.min(z), b.max(z)));
    let pts = || faces.iter().flat_map(|f| f.1.iter());
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in pts() {
        for k in 0..2 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    let b = (hi[0] - lo[0]).min(hi[1] - lo[1]).max(0.1);
    let h = (low - ground).max(0.0);
    let h_over_b = h / b;
    let z = (top - ground).max(0.0);
    let s2 = table.s2(terrain, class, z);
    let vk = v0 * wind.s1.unwrap_or(1.0) * s2 * wind.s3.unwrap_or(1.0);
    let q = 0.613 * vk * vk;
    let cpis: Vec<f64> = if cpi.is_empty() {
        vec![0.0]
    } else {
        cpi.to_vec()
    };

    let mut out = RoofWind {
        standard: table.standard.clone(),
        verified: table.verified,
        z,
        s2,
        vk,
        q,
        h_over_b,
        faces: vec![],
        loads: vec![],
    };
    for (case, angle) in cases {
        let w = [angle.to_radians().cos(), angle.to_radians().sin()];
        let along = |p: &[f64; 2]| p[0] * w[0] + p[1] * w[1];
        let across = |p: &[f64; 2]| -p[0] * w[1] + p[1] * w[0];
        // NBR 6123:2023 Table 7 with the wind along the ridge: from the windward end, E and G over
        // max(b/3, a/4) but at most 2h, F and H to the middle, I and J beyond it (note 3)
        let (a0, a1) = pts().fold((f64::MAX, f64::MIN), |(a, b), p| {
            (a.min(along(p)), b.max(along(p)))
        });
        let (c0, c1) = pts().fold((f64::MAX, f64::MIN), |(a, b), p| {
            (a.min(across(p)), b.max(across(p)))
        });
        let (len, wide) = (a1 - a0, (c1 - c0).max(1e-9));
        let mid = (a0 + a1) / 2.0;
        let edge = a0 + (wide / 3.0).max(len / 4.0).min(2.0 * h).min(len / 2.0);
        let ij = |fh: f64| {
            let u = (len / wide - 1.0).clamp(0.0, 1.0);
            fh + (-0.2 - fh) * u
        };
        for (id, plan, plane, _) in &faces {
            let slope = plane.slope().to_degrees();
            let ce = table.roof_coefficients(slope, h_over_b);
            let d = [plane.normal[0], plane.normal[1]];
            let dl = d[0].hypot(d[1]);
            let dw = (d[0] * w[0] + d[1] * w[1]) / dl.max(1e-12);
            // (zone, coefficient, the part of the face: empty for the whole of it)
            let parts: Vec<(&'static str, f64, Vec<[f64; 2]>)> =
                if slope >= 2.0 && dw.abs() >= FRAC_1_SQRT_2 {
                    // across the ridge: the pitch facing the wind is EF, the other GH
                    if dw < 0.0 {
                        vec![("EF", ce[0], vec![])]
                    } else {
                        vec![("GH", ce[1], vec![])]
                    }
                } else {
                    // along the ridge (or flat): EG at the windward end, FH to the middle,
                    // IJ on the leeward half
                    let front = clip(plan, |p| edge - along(p));
                    let middle = clip(&clip(plan, |p| along(p) - edge), |p| mid - along(p));
                    let back = clip(plan, |p| along(p) - mid);
                    let whole = |part: &Vec<[f64; 2]>| (area(part) - area(plan)).abs() < 1e-9;
                    let mut v = vec![];
                    for (zone, c, part) in [
                        ("EG", ce[2], front),
                        ("FH", ce[3], middle),
                        ("IJ", ij(ce[3]), back),
                    ] {
                        if area(&part) > 1e-6 {
                            let part = if whole(&part) { vec![] } else { part };
                            v.push((zone, c, part));
                        }
                    }
                    v
                };
            for (zone, cpe, part) in parts {
                let ci = cpis
                    .iter()
                    .copied()
                    .max_by(|x, y| (cpe - x).abs().total_cmp(&(cpe - y).abs()))
                    .unwrap_or(0.0);
                let net = (cpe - ci) * q;
                out.faces.push(FaceWind {
                    roof: *id,
                    case: case.clone(),
                    zone,
                    cpe,
                    cpi: ci,
                    q: net,
                });
                if net.abs() < 1e-9 {
                    continue;
                }
                out.loads.push(PanelLoad {
                    direction: PanelLoadDirection::Normal,
                    points: part,
                    ..PanelLoad::new(*id, case, PanelLoadKind::Pressure, net)
                });
            }
        }
    }
    Ok(out)
}

/// The part of a plan polygon where `side(p) ≥ 0` (Sutherland–Hodgman on one half-plane).
fn clip(poly: &[[f64; 2]], side: impl Fn(&[f64; 2]) -> f64) -> Vec<[f64; 2]> {
    let mut out = vec![];
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sa, sb) = (side(&a), side(&b));
        if sa >= 0.0 {
            out.push(a);
        }
        if (sa >= 0.0) != (sb >= 0.0) {
            let u = sa / (sa - sb);
            out.push([a[0] + (b[0] - a[0]) * u, a[1] + (b[1] - a[1]) * u]);
        }
    }
    out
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

#[cfg(test)]
mod tests {
    use super::*;

    fn table() -> WindTable {
        WindTable::parse(include_str!("../../../environments/brazil/wind.toml")).unwrap()
    }

    /// S2 of category II, class B at 10 m is b·Fr = 0.98; the coefficients interpolate between
    /// rows and pick the band of h/b.
    #[test]
    fn the_tables_read_and_interpolate() {
        let t = table();
        assert!(
            t.verified,
            "the built-in tables were checked against NBR 6123:2023"
        );
        assert!((t.s2(2, WindClass::B, 10.0) - 0.98).abs() < 1e-12);
        // held at z_g above it, and constant up to 10 m in category V
        assert_eq!(t.s2(1, WindClass::A, 400.0), t.s2(1, WindClass::A, 250.0));
        assert_eq!(t.s2(5, WindClass::B, 4.0), t.s2(5, WindClass::B, 10.0));
        assert!(t.s2(4, WindClass::B, 4.0) < t.s2(4, WindClass::B, 10.0));
        let s = t.s2(4, WindClass::C, 20.0);
        assert!((s - 0.84 * 0.95 * 2f64.powf(0.135)).abs() < 1e-12);
        assert_eq!(t.roof_coefficients(10.0, 0.3), [-1.2, -0.4, -0.8, -0.6]);
        let c = t.roof_coefficients(12.5, 0.3);
        assert!((c[0] + 1.1).abs() < 1e-12, "{c:?}");
        assert_eq!(t.roof_coefficients(0.0, 1.0)[0], -0.8);
        assert_eq!(t.roof_coefficients(90.0, 50.0), [0.5, -0.5, -0.8, -0.7]);
    }

    #[test]
    fn clipping_halves_a_square() {
        let sq = [[0.0, 0.0], [4.0, 0.0], [4.0, 2.0], [0.0, 2.0]];
        let half = clip(&sq, |p| 1.0 - p[0]);
        assert!((area(&half) - 2.0).abs() < 1e-12, "{half:?}");
        assert!(clip(&sq, |p| -1.0 - p[0]).is_empty());
    }
}
