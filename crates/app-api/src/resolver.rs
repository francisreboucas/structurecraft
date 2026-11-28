use analysis_engine::PropertyResolver;
use core_bim::{Element, MaterialFamily, MemberProperties, SectionRef};

/// Bridge between the analysis engine and the domains (catalogs/materials).
pub struct DomainResolver;

impl PropertyResolver for DomainResolver {
    fn resolve(&self, e: &Element) -> Result<MemberProperties, String> {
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
                })
            }
            (MaterialFamily::Concrete, SectionRef::Rectangular { b, h }) => {
                let g = concrete_domain::material::grade(&e.material.grade)
                    .ok_or_else(|| format!("unknown concrete class '{}'", e.material.grade))?;
                Ok(MemberProperties {
                    section: concrete_domain::rect_props(*b, *h),
                    e_modulus: g.ecs(),
                    unit_weight: concrete_domain::UNIT_WEIGHT,
                })
            }
            (fam, s) => Err(format!("section {s} not supported for {fam:?}")),
        }
    }
}
