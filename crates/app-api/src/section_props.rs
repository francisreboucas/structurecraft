//! Properties of a section from its outline (RFC 0023, phase 3), for sections drawn by their
//! points and, beside the ones the program uses, for those of the catalogs.

use analysis_engine::section::{OutlineProperties, properties};
use core_bim::{SectionProperties, SectionRef};
use serde::Serialize;

use crate::ApiError;

/// The computed properties and, for a named section, those the analysis and the checks use.
#[derive(Debug, Clone, Serialize)]
pub struct SectionReport {
    /// Computed from the outline (SI: m, m², m⁴, m⁶).
    pub outline: OutlineProperties,
    /// From the catalog or the closed forms.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub used: Option<SectionProperties>,
    /// Arcs are drawn with short sides, so the outline is slightly smaller than the section.
    pub faceted: bool,
}

/// An outline and its holes, in metres.
pub fn of_outline(outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>]) -> Result<SectionReport, ApiError> {
    Ok(SectionReport {
        outline: properties(outer, holes).map_err(ApiError::Other)?,
        used: None,
        faceted: false,
    })
}

/// A section of the catalogs or given by its dimensions.
pub fn of_section(section: &SectionRef) -> Result<SectionReport, ApiError> {
    let (Some(rings), Some((used, _))) = (
        crate::section_outline::rings(section),
        crate::section_outline::properties(section),
    ) else {
        let name = match section {
            SectionRef::Catalog { designation } => format!("'{designation}'"),
            other => format!("{other:?}"),
        };
        return Err(ApiError::Other(format!("unknown section {name}")));
    };
    Ok(SectionReport {
        outline: properties(&rings.outer, &rings.holes).map_err(ApiError::Other)?,
        used: Some(used),
        faceted: rings.curved,
    })
}

/// The report in centimetres.
pub fn text(r: &SectionReport) -> String {
    let p = &r.outline;
    let mut out = format!(
        "{:<26}{:>14}{}\n",
        "",
        "from outline",
        if r.used.is_some() {
            "          used"
        } else {
            ""
        }
    );
    let mut row = |name: &str, v: f64, used: Option<f64>| {
        out += &format!("{name:<26}{v:>14.4}");
        if let Some(u) = used {
            out += &format!("{u:>14.4}");
        }
        out += "\n";
    };
    let u = r.used.as_ref();
    row("A (cm²)", p.area * 1e4, u.map(|u| u.area * 1e4));
    row("Perimeter (cm)", p.perimeter * 1e2, None);
    row("Ix (cm⁴)", p.ix * 1e8, u.map(|u| u.i_major * 1e8));
    row("Iy (cm⁴)", p.iy * 1e8, u.map(|u| u.i_minor * 1e8));
    row("Ixy (cm⁴)", p.ixy * 1e8, None);
    row("I1 (cm⁴)", p.i1 * 1e8, None);
    row("I2 (cm⁴)", p.i2 * 1e8, None);
    row("Angle of axis 1 (°)", p.angle, None);
    row(
        "Wx, top (cm³)",
        p.wx[0] * 1e6,
        u.map(|u| u.w_el_major * 1e6),
    );
    row("Wx, bottom (cm³)", p.wx[1] * 1e6, None);
    row("Wy, right (cm³)", p.wy[0] * 1e6, None);
    row("Wy, left (cm³)", p.wy[1] * 1e6, None);
    row("Zx (cm³)", p.zx * 1e6, u.map(|u| u.z_pl_major * 1e6));
    row("Zy (cm³)", p.zy * 1e6, None);
    row(
        "J (cm⁴)",
        p.j * 1e8,
        u.and_then(|u| u.torsion_constant).map(|j| j * 1e8),
    );
    row(
        "Cw (cm⁶)",
        p.cw * 1e12,
        u.and_then(|u| u.warping_constant).map(|w| w * 1e12),
    );
    out += &format!(
        "Centroid ({:.3}, {:.3}) cm; shear centre ({:.3}, {:.3}) cm, in the outline's axes\n",
        p.centroid[0] * 1e2,
        p.centroid[1] * 1e2,
        (p.centroid[0] + p.shear_centre[0]) * 1e2,
        (p.centroid[1] + p.shear_centre[1]) * 1e2,
    );
    out += &format!(
        "Torsion and warping by finite elements: {} triangles, J settled to {:.2} %. One homogeneous material, elastic, gross section.\n",
        p.triangles,
        p.j_change * 100.0
    );
    if r.faceted {
        out += "Its arcs are drawn with short straight sides.\n";
    }
    out
}

#[cfg(test)]
mod tests {
    use core_bim::ParametricSection;

    use super::*;

    fn close(name: &str, a: f64, b: f64, rel: f64) {
        assert!((a - b).abs() <= rel * b.abs(), "{name}: {a} vs {b}");
    }

    fn parametric(s: &str) -> SectionRef {
        SectionRef::Parametric(ParametricSection::parse(s).unwrap())
    }

    /// The closed forms in use against the finite elements, for one section of each family:
    /// (section, tolerance of A, I, W and Z; of J; of Cw).
    #[test]
    fn closed_forms_in_use() {
        for (s, plane, j, cw) in [
            (parametric("PS 500x250x8x16"), 1e-6, 0.03, Some(0.02)),
            (parametric("RHS 200x100x8"), 1e-6, 0.03, None),
            (parametric("FB 100x12.5"), 1e-6, 0.01, None),
            (parametric("U 150x50x3"), 0.01, 0.02, Some(0.03)),
            (parametric("Ue 200x75x25x2.65"), 0.01, 0.02, Some(0.03)),
            (
                SectionRef::Catalog {
                    designation: "IPE300".into(),
                },
                0.01,
                0.04,
                Some(0.03),
            ),
        ] {
            let r = of_section(&s).unwrap();
            let (p, u) = (&r.outline, r.used.unwrap());
            close("A", p.area, u.area, plane);
            close("Ix", p.ix, u.i_major, plane);
            close("Iy", p.iy, u.i_minor, plane);
            close("Wx", p.wx[0], u.w_el_major, plane);
            close("Zx", p.zx, u.z_pl_major, plane.max(1e-6));
            close("J", p.j, u.torsion_constant.unwrap(), j);
            if let Some(tol) = cw {
                close("Cw", p.cw, u.warping_constant.unwrap(), tol);
            }
            if let Some(c) = u.channel {
                // the web is on the left
                close("shear centre", -p.shear_centre[0], c.shear_centre, 0.02);
            }
        }
    }
}
