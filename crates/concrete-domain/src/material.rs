#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConcreteGrade {
    /// Characteristic compressive strength (Pa).
    pub fck: f64,
}

pub const GAMMA_C: f64 = 1.4;
pub const GAMMA_S: f64 = 1.15;
/// CA-50, the bars an element takes when it names no grade (NBR 6118 projects).
pub const FYK: f64 = 500e6;

impl ConcreteGrade {
    pub fn fck_mpa(&self) -> f64 {
        self.fck / 1e6
    }
    pub fn fcd(&self) -> f64 {
        self.fck / GAMMA_C
    }
    /// Secant modulus Ecs (NBR 6118 8.2.8), granite aggregate (αE = 1.0).
    pub fn ecs(&self) -> f64 {
        let eci = 5600.0 * self.fck_mpa().sqrt() * 1e6;
        let alpha_i = (0.8 + 0.2 * self.fck_mpa() / 80.0).min(1.0);
        alpha_i * eci
    }
}

pub fn fyd() -> f64 {
    FYK / GAMMA_S
}

/// The grade named by a field `key` of any of the element's concrete extensions
/// (`concrete.reinforcement`, `concrete.slab_reinforcement`…).
fn named_grade(e: &core_bim::Element, key: &str) -> Option<&'static crate::rebar::RebarGrade> {
    e.ext
        .iter()
        .filter(|(k, _)| k.starts_with("concrete."))
        .find_map(|(_, v)| v.get(key).and_then(|g| g.as_str()))
        .and_then(crate::rebar::grade)
}

/// The grade of an element's main bars (RFC 0011 §1.1), when its reinforcement names one.
pub fn rebar_grade(e: &core_bim::Element) -> Option<&'static crate::rebar::RebarGrade> {
    named_grade(e, "grade")
}

/// The grade of an element's stirrups or ties: their own, else the main bars'.
pub fn transverse_grade(e: &core_bim::Element) -> Option<&'static crate::rebar::RebarGrade> {
    named_grade(e, "stirrup_grade")
        .or_else(|| named_grade(e, "tie_grade"))
        .or_else(|| rebar_grade(e))
}

/// fyk of an element's main bars (Pa): its grade's, else the code's `default`.
pub fn fyk_or(e: &core_bim::Element, default: f64) -> f64 {
    rebar_grade(e).map_or(default, |g| g.fyk_pa())
}

/// fyk of an element's stirrups or ties (Pa): their grade's, else the code's `default`.
pub fn fywk_or(e: &core_bim::Element, default: f64) -> f64 {
    transverse_grade(e).map_or(default, |g| g.fyk_pa())
}

/// fyd of an element's main bars under NBR 6118 (Pa).
pub fn fyd_of(e: &core_bim::Element) -> f64 {
    fyk_or(e, FYK) / GAMMA_S
}

/// The name of an element's main bars' grade, else `default`.
pub fn grade_name(e: &core_bim::Element, default: &'static str) -> String {
    rebar_grade(e).map_or_else(|| default.to_string(), |g| g.name.clone())
}

/// Classes available in the MVP (group I).
pub const CLASSES: &[&str] = &["C20", "C25", "C30", "C35", "C40", "C45", "C50"];

/// "C30" (ABNT), "C30/37" (EN 206, cylinder strength first) or "M30" (IS 456) → fck = 30 MPa.
/// Group I classes (20–50 MPa) in the MVP.
pub fn grade(name: &str) -> Option<ConcreteGrade> {
    let n = name.trim().to_ascii_uppercase();
    let rest = n.strip_prefix('C').or_else(|| n.strip_prefix('M'))?;
    let v: f64 = rest.split('/').next()?.trim().parse().ok()?;
    (20.0..=50.0)
        .contains(&v)
        .then_some(ConcreteGrade { fck: v * 1e6 })
}
