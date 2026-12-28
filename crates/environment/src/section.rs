//! Section properties, asked for in one place: each family goes to the crate that computes it
//! (RFC 0020, 1.2). The catalogs hold the cold-formed shapes by their dimensions alone, since
//! `steel-domain` knows nothing of `cold-formed`; their properties are computed here too.

use cold_formed::{Section, nbr6355};
use core_bim::{
    ChannelGeometry, Fabrication, ParametricSection, SectionProperties, SectionRef, ShapeClass,
};
use steel_domain::catalog;

/// The properties of any section of the model; `None` when it is not in the catalogs or its
/// dimensions are impossible.
pub fn properties(section: &SectionRef) -> Option<SectionProperties> {
    match section {
        SectionRef::Catalog { designation } => of_catalog(designation),
        SectionRef::Parametric(p) => of_parametric(p).ok(),
        SectionRef::Rectangular { b, h } => Some(concrete_domain::rect_props(*b, *h)),
    }
}

/// The properties of a catalog shape.
pub fn of_catalog(designation: &str) -> Option<SectionProperties> {
    of_shape(catalog::entry(designation)?.1)
}

/// The properties of a catalog row: the ones it holds, or those of its dimensions when it is
/// cold-formed.
pub fn of_shape(row: &catalog::Shape) -> Option<SectionProperties> {
    row.properties()
        .or_else(|| of_parametric(&row.cold_formed()?).ok())
}

/// The properties of a section given by its dimensions; an error says why it is impossible.
pub fn of_parametric(p: &ParametricSection) -> Result<SectionProperties, String> {
    p.validate()?;
    let (section, shape) = match *p {
        ParametricSection::Channel { h, b, t, r } => {
            (Section::Channel { h, b, t, r }, ShapeClass::Channel)
        }
        ParametricSection::LippedChannel { h, b, d, t, r } => (
            Section::LippedChannel { h, b, d, t, r },
            ShapeClass::LippedChannel,
        ),
        _ => {
            return steel_domain::shape::parametric(p)
                .ok_or_else(|| format!("{p}: section family without properties"));
        }
    };
    let q = nbr6355::properties(section).map_err(|e| format!("{p}: {e}"))?;
    Ok(cold_formed_properties(section, shape, &q))
}

fn cold_formed_properties(
    section: Section,
    shape: ShapeClass,
    q: &nbr6355::Properties,
) -> SectionProperties {
    let (h, b, lip, t, r) = match section {
        Section::Channel { h, b, t, r } => (h, b, 0.0, t, r),
        Section::LippedChannel { h, b, d, t, r } => (h, b, d, t, r),
    };
    SectionProperties {
        area: q.area,
        i_major: q.ix,
        i_minor: q.iy,
        w_el_major: q.wx,
        z_pl_major: q.zx,
        depth: h,
        width: b,
        web_thickness: Some(t),
        flange_thickness: Some(t),
        torsion_constant: Some(q.j),
        warping_constant: Some(q.cw),
        fabrication: Fabrication::ColdFormed,
        shape,
        channel: Some(ChannelGeometry {
            lip,
            corner_radius: r,
            centroid: q.centroid,
            shear_centre: q.x0,
            w_el_minor_web: q.wy_web,
            w_el_minor_free: q.wy_free,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every shape of every catalog has its properties, and the 211 cold-formed ones are those of
    /// the same section given by its dimensions.
    #[test]
    fn every_catalog_shape_has_its_properties() {
        let mut cold_formed = 0;
        for (file, row) in catalog::shapes() {
            if file.kind != catalog::CatalogKind::Shapes {
                continue;
            }
            let name = &row.designation;
            let p = of_shape(row).unwrap_or_else(|| panic!("{name}"));
            assert!(p.area > 0.0 && p.i_major > 0.0, "{name}");
            assert_eq!(p.fabrication, file.fabrication, "{name}");
            if p.channel.is_some() {
                cold_formed += 1;
                let same = ParametricSection::parse(name).unwrap();
                assert_eq!(of_parametric(&same), Ok(p), "{name}");
            }
        }
        assert_eq!(cold_formed, 211);
    }

    /// Ue 200×75×25×2.65 against Table A.3 of NBR 6355:2012, each value in its own field: A, Ix,
    /// Wx, xg, Iy and Wy, and x0 and Cw, which the table gives with sharp corners.
    #[test]
    fn a_channel_fills_every_field() {
        let p = properties(&SectionRef::Catalog {
            designation: "Ue 200x75x25x2.65".into(),
        })
        .unwrap();
        let c = p.channel.unwrap();
        for (what, got, table, tolerance) in [
            ("A", p.area * 1e4, 10.14, 0.004),
            ("Ix", p.i_major * 1e8, 621.67, 0.004),
            ("Wx", p.w_el_major * 1e6, 62.17, 0.004),
            ("xg", c.centroid * 1e2, 2.33, 0.004),
            ("Iy", p.i_minor * 1e8, 78.69, 0.004),
            ("Wy", c.w_el_minor_free * 1e6, 15.23, 0.004),
            ("x0", c.shear_centre * 1e2, 5.67, 0.02),
            ("Cw", p.warping_constant.unwrap() * 1e12, 6862.49, 0.05),
        ] {
            assert!((got / table - 1.0).abs() < tolerance, "{what}: {got}");
        }
        assert!(c.w_el_minor_web > c.w_el_minor_free && p.z_pl_major > p.w_el_major);
        assert_eq!((c.lip, c.corner_radius), (0.025, 0.00265));
        assert_eq!(p.shape, ShapeClass::LippedChannel);
    }

    /// The model and `cold-formed` refuse the same sections.
    #[test]
    fn both_sides_refuse_the_same_sections() {
        for text in [
            "Ue 200x75x5x3",
            "Ue 50x40x25x1.5",
            "U 100x10x5",
            "Ue 200x75x25x3 r40",
            "Ue 200x75x25x2.65",
            "U 150x50x3 r5",
        ] {
            let p = ParametricSection::parse(text).unwrap();
            let section = match p {
                ParametricSection::Channel { h, b, t, r } => Section::Channel { h, b, t, r },
                ParametricSection::LippedChannel { h, b, d, t, r } => {
                    Section::LippedChannel { h, b, d, t, r }
                }
                _ => unreachable!(),
            };
            assert_eq!(
                p.validate().is_ok(),
                nbr6355::properties(section).is_ok(),
                "{text}"
            );
        }
    }
}
