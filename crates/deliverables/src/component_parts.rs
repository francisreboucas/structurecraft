//! What the deliverables need to know about components (RFC 0005): the extension that tags
//! an element as a component's part, the cladding panel a plate stands for, and the section
//! sizes a preset is drawn up from. The components themselves live in `app_api::components`.

use core_bim::ElementKind;

/// Extension on every part of a component: `{"id", "component", "name", "spec", "loads"}`.
pub const EXT_KEY: &str = "component.part";

/// The component an element is a part of: (id, extension value).
pub fn part_of(e: &core_bim::Element) -> Option<(&str, &serde_json::Value)> {
    let v = e.ext.get(EXT_KEY)?;
    Some((v.get("id")?.as_str()?, v))
}

/// Whether the element is a cladding panel (a plate of a cladding component): listed by area
/// and mass of its panel, not as a steel plate.
pub fn cladding_panel(e: &core_bim::Element) -> Option<&'static steel_domain::catalog::Panel> {
    if !matches!(e.kind, ElementKind::Plate { .. }) {
        return None;
    }
    let (_, v) = part_of(e)?;
    let spec = v.get("spec")?;
    (spec.get("component")?.as_str()? == "cladding")
        .then(|| spec.get("panel")?.as_str())
        .flatten()
        .and_then(steel_domain::catalog::panel)
}

/// The section sizes a preset is drawn up from: depth, flange width, web and flange thickness.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub d: f64,
    pub bf: f64,
    pub tw: f64,
    pub tf: f64,
}

impl Sizes {
    pub fn of(p: &core_bim::SectionProperties) -> Self {
        let tw = p.web_thickness.unwrap_or(p.depth / 40.0);
        let tf = p
            .flange_thickness
            .unwrap_or_else(|| ((p.area - (p.depth * tw)) / (2.0 * p.width)).max(tw));
        Sizes {
            d: p.depth,
            bf: p.width,
            tw,
            tf,
        }
    }
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            d: 0.3,
            bf: 0.15,
            tw: 0.0065,
            tf: 0.01,
        }
    }
}
