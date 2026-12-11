//! Concrete classes are data of the environments (RFC 0014): each environment's `materials`
//! library lists its classes. The partial factors and the modulus formula are the codes'.

use std::sync::OnceLock;

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConcreteGrade {
    pub name: &'static str,
    /// Characteristic compressive strength (Pa); 0 for a generic concrete given for analysis
    /// only.
    pub fck: f64,
    /// Modulus of elasticity (Pa) when the library gives one; else [`ConcreteGrade::ecs`]
    /// computes it from fck.
    pub e: Option<f64>,
    /// Unit weight (N/m³), for self-weight.
    pub unit_weight: f64,
    /// Coefficient of thermal expansion (1/K).
    pub thermal_expansion: f64,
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
    /// Secant modulus Ecs (NBR 6118 8.2.8), granite aggregate (αE = 1.0), unless the library
    /// gives the class's modulus.
    pub fn ecs(&self) -> f64 {
        if let Some(e) = self.e {
            return e;
        }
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

/// A `materials` library as this crate reads it: its concrete classes (the steel grades are
/// `steel_domain`'s).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MaterialsFile {
    format: u32,
    kind: String,
    id: String,
    #[serde(default)]
    #[allow(dead_code)]
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    source: String,
    #[serde(default)]
    #[allow(dead_code)]
    status: String,
    #[serde(default)]
    #[allow(dead_code)]
    steel: Vec<toml::Value>,
    #[serde(default)]
    concrete: Vec<ConcreteRow>,
}

/// A concrete class as written: MPa, kN/m³.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ConcreteRow {
    name: String,
    #[serde(default)]
    #[allow(dead_code)]
    standard: String,
    #[serde(default)]
    fck: Option<f64>,
    #[serde(default)]
    e: Option<f64>,
    unit_weight: f64,
    thermal_expansion: f64,
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

fn normalize(name: &str) -> String {
    name.trim().to_ascii_uppercase().replace(' ', "")
}

/// Parses a `materials` library into its concrete classes, checking every value.
pub fn parse(text: &str) -> Result<Vec<ConcreteGrade>, String> {
    let f: MaterialsFile = toml::from_str(text).map_err(|e| e.to_string())?;
    if f.format != 2 || f.kind != "materials" {
        return Err(format!("'{}' is not a materials library of format 2", f.id));
    }
    let mut out: Vec<ConcreteGrade> = vec![];
    for r in f.concrete {
        let bad = |what: &str| Err(format!("concrete '{}': {what}", r.name));
        if r.name.trim().is_empty() {
            return bad("no name");
        }
        if out.iter().any(|g| normalize(g.name) == normalize(&r.name)) {
            return bad("listed twice");
        }
        if r.fck.is_none() && r.e.is_none() {
            return bad("needs fck or e");
        }
        if r.fck.is_some_and(|f| f <= 0.0) || r.e.is_some_and(|e| e <= 0.0) {
            return bad("fck and e must be positive");
        }
        if !(r.unit_weight > 0.0 && r.thermal_expansion > 0.0) {
            return bad("needs positive unit_weight and thermal_expansion");
        }
        out.push(ConcreteGrade {
            name: leak(r.name.trim()),
            fck: r.fck.unwrap_or(0.0) * 1e6,
            e: r.e.map(|e| e * 1e6),
            unit_weight: r.unit_weight * 1000.0,
            thermal_expansion: r.thermal_expansion,
        });
    }
    Ok(out)
}

struct Registry {
    grades: Vec<ConcreteGrade>,
    conflicts: Vec<u64>,
}

fn registry() -> &'static Registry {
    static R: OnceLock<Registry> = OnceLock::new();
    R.get_or_init(|| {
        let mut grades: Vec<ConcreteGrade> = vec![];
        let mut conflicts = vec![];
        for text in environment_files::library_texts_of(&["materials"]) {
            match parse(text) {
                Ok(gs) => {
                    for g in gs {
                        match grades
                            .iter()
                            .find(|x| normalize(x.name) == normalize(g.name))
                        {
                            None => grades.push(g),
                            Some(x) if *x == g => {}
                            Some(_) => conflicts.push(environment_files::fingerprint(text)),
                        }
                    }
                }
                Err(e) => {
                    eprintln!("materials library: {e}");
                    conflicts.push(environment_files::fingerprint(text));
                }
            }
        }
        Registry { grades, conflicts }
    })
}

/// Fingerprints of the materials libraries whose concrete classes cannot be served (see
/// `steel_domain::material::conflicts`).
pub fn conflicts() -> &'static [u64] {
    &registry().conflicts
}

/// Names of every concrete class served (a project offers its environment's).
pub fn class_names() -> Vec<&'static str> {
    registry().grades.iter().map(|g| g.name).collect()
}

/// A concrete class with its strength, by name ("C30", "C30/37", "M30"; case ignored).
pub fn grade(name: &str) -> Option<ConcreteGrade> {
    any_grade(name).filter(|g| g.fck > 0.0)
}

/// A concrete class by name, also a generic one with no strength (enough for analysis).
pub fn any_grade(name: &str) -> Option<ConcreteGrade> {
    let n = normalize(name);
    registry()
        .grades
        .iter()
        .copied()
        .find(|g| normalize(g.name) == n)
}

#[cfg(test)]
mod tests {
    /// The classes of 0.2.0, now read from the environments, with the same strengths.
    #[test]
    fn the_environments_give_the_classes_of_0_2_0() {
        for (n, fck) in [
            ("C20", 20e6),
            ("c30", 30e6),
            ("C50", 50e6),
            ("C30/37", 30e6),
            ("C21", 21e6),
            ("C42", 42e6),
            ("M20", 20e6),
            ("M40", 40e6),
        ] {
            let g = super::grade(n).unwrap();
            assert_eq!(g.fck, fck, "{n}");
            assert_eq!(g.unit_weight, 25_000.0, "{n}");
            assert_eq!(g.thermal_expansion, 1.0e-5, "{n}");
        }
        assert!(super::grade("C90").is_none());
        assert!(super::conflicts().is_empty());
    }
}
