use analysis_engine::{BaseSupport, PropertyResolver};
use core_bim::{
    Element, ElementKind, MaterialFamily, MemberProperties, Model, SectionRef, Tolerance,
};

/// Bridge between the analysis engine and the domains (catalogs/materials).
pub struct DomainResolver;

impl PropertyResolver for DomainResolver {
    /// The column's own `analysis.support`, or Winkler springs from the footing under it when
    /// its design data give `subgrade_modulus` (rigid footing B × L: Kz = ks·B·L,
    /// Krx = ks·B·L³/12, Kry = ks·L·B³/12; horizontal and torsion rigid).
    fn base_support(&self, column: &Element, model: &Model) -> Option<BaseSupport> {
        if let Some(v) = column.ext.get(analysis_engine::SUPPORT_EXT) {
            return analysis_engine::parse_support(v).ok();
        }
        let base = column.axis()?.lower();
        let tol = Tolerance::default();
        model.elements.values().find_map(|f| {
            let ElementKind::Footing { position, b, l, .. } = &f.kind else {
                return None;
            };
            if !position.approx_eq(&base, &tol) {
                return None;
            }
            let ks = concrete_domain::footing::design(f)?.subgrade_modulus?;
            Some(BaseSupport::Springs([
                None,
                None,
                Some(ks * b * l),
                Some(ks * b * l.powi(3) / 12.0),
                Some(ks * l * b.powi(3) / 12.0),
                None,
            ]))
        })
    }

    fn resolve(&self, e: &Element) -> Result<MemberProperties, String> {
        // slabs: a strip 1 m wide (the grillage scales it to each strip's width)
        if let core_bim::ElementKind::Slab { thickness, .. } = &e.kind {
            let g = concrete_domain::material::grade(&e.material.grade)
                .filter(|_| e.material.family == MaterialFamily::Concrete)
                .ok_or_else(|| {
                    format!("slabs need a concrete class, not '{}'", e.material.grade)
                })?;
            return Ok(MemberProperties {
                section: concrete_domain::rect_props(1.0, *thickness),
                e_modulus: g.ecs(),
                unit_weight: concrete_domain::UNIT_WEIGHT,
                thermal_expansion: concrete_domain::THERMAL_EXPANSION,
            });
        }
        let section = e.section().ok_or("element has no section")?;
        match (e.material.family, section) {
            (MaterialFamily::Steel, SectionRef::Catalog { designation }) => {
                let g = steel_domain::material::grade(&e.material.grade)
                    .ok_or_else(|| format!("unknown steel grade '{}'", e.material.grade))?;
                let s = steel_domain::catalog::lookup(designation)
                    .ok_or_else(|| format!("unknown profile '{designation}'"))?;
                Ok(MemberProperties {
                    section: s,
                    e_modulus: g.e,
                    unit_weight: steel_domain::UNIT_WEIGHT,
                    thermal_expansion: steel_domain::THERMAL_EXPANSION,
                })
            }
            (MaterialFamily::Steel, SectionRef::Parametric(p)) => {
                let g = steel_domain::material::grade(&e.material.grade)
                    .ok_or_else(|| format!("unknown steel grade '{}'", e.material.grade))?;
                p.validate()?;
                Ok(MemberProperties {
                    section: steel_domain::shape::parametric(p),
                    e_modulus: g.e,
                    unit_weight: steel_domain::UNIT_WEIGHT,
                    thermal_expansion: steel_domain::THERMAL_EXPANSION,
                })
            }
            (MaterialFamily::Concrete, SectionRef::Rectangular { b, h }) => {
                let g = concrete_domain::material::grade(&e.material.grade)
                    .ok_or_else(|| format!("unknown concrete class '{}'", e.material.grade))?;
                Ok(MemberProperties {
                    section: concrete_domain::rect_props(*b, *h),
                    e_modulus: g.ecs(),
                    unit_weight: concrete_domain::UNIT_WEIGHT,
                    thermal_expansion: concrete_domain::THERMAL_EXPANSION,
                })
            }
            (fam, s) => Err(format!("section {s} not supported for {fam:?}")),
        }
    }
}
