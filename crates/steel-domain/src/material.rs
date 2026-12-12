//! Structural steel grades. They are data of the environments (RFC 0014): each environment's
//! `materials` library lists its grades with their strengths, modulus, density, unit weight and
//! the lower yield strengths of thicker products. This module reads the libraries of every
//! environment served; which grades a project may use is its environment's business.

use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteelGrade {
    pub name: &'static str,
    /// The product standard ("ASTM A572/A572M Grade 50").
    pub standard: &'static str,
    /// Yield strength (Pa) of the thinnest products; 0 for a generic steel given for analysis
    /// only (see [`SteelGrade::has_strength`]).
    pub fy: f64,
    /// Ultimate tensile strength (Pa).
    pub fu: f64,
    pub e: f64,
    /// Lower yield strengths of thicker products, as the product standard gives them:
    /// (thickness above which it applies (m), fy (Pa)), thinnest first.
    pub fy_thick: &'static [(f64, f64)],
    /// Density (kg/m³), for masses.
    pub density: f64,
    /// Unit weight (N/m³), for self-weight.
    pub unit_weight: f64,
    /// Coefficient of thermal expansion (1/K).
    pub thermal_expansion: f64,
}

impl SteelGrade {
    /// Yield strength (Pa) of a product of thickness `t` (m): plates and flanges thicker than
    /// the standard's limits have a lower fy (EN 10025-2, IS 2062, ASTM A36 above 200 mm).
    pub fn fy_at(&self, t: f64) -> f64 {
        self.fy_thick
            .iter()
            .take_while(|(above, _)| t > *above + 1e-9)
            .last()
            .map_or(self.fy, |(_, fy)| *fy)
    }

    /// The grade as a product of thickness `t` (m): `fy` is the one at that thickness.
    pub fn at_thickness(&self, t: f64) -> SteelGrade {
        SteelGrade {
            fy: self.fy_at(t),
            ..*self
        }
    }

    /// Whether the grade gives strengths: a generic steel (the `blank` environment's) gives only
    /// what analysis needs, and no check can use it.
    pub fn has_strength(&self) -> bool {
        self.fy > 0.0 && self.fu > 0.0
    }
}

/// Density of structural steel (kg/m³) where no grade is known: a plate thickness alone, a
/// weld, a bar. Grades carry their own.
pub const DENSITY: f64 = 7850.0;

/// A `materials` library as this crate reads it: its steel grades (the concrete classes are
/// `concrete_domain`'s).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaterialsFile {
    pub format: u32,
    pub kind: String,
    pub id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub steel: Vec<SteelRow>,
    #[serde(default)]
    pub concrete: Vec<toml::Value>,
}

/// A steel grade as written: MPa, kg/m³, kN/m³, thicknesses in mm.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SteelRow {
    pub name: String,
    #[serde(default)]
    pub standard: String,
    #[serde(default)]
    pub fy: Option<f64>,
    #[serde(default)]
    pub fu: Option<f64>,
    pub e: f64,
    pub density: f64,
    pub unit_weight: f64,
    pub thermal_expansion: f64,
    #[serde(default)]
    pub fy_by_thickness: Vec<(f64, f64)>,
}

fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

/// Parses a `materials` library into its steel grades, checking every value.
pub fn parse(text: &str) -> Result<Vec<SteelGrade>, String> {
    let f: MaterialsFile = toml::from_str(text).map_err(|e| e.to_string())?;
    if f.format != 2 || f.kind != "materials" {
        return Err(format!(
            "'{}' is not a materials library of format 2 (kind '{}', format {})",
            f.id, f.kind, f.format
        ));
    }
    let mut out: Vec<SteelGrade> = vec![];
    for r in f.steel {
        let bad = |what: &str| Err(format!("steel '{}': {what}", r.name));
        if r.name.trim().is_empty() {
            return bad("no name");
        }
        if out.iter().any(|g| normalize(g.name) == normalize(&r.name)) {
            return bad("listed twice");
        }
        if r.fy.is_some() != r.fu.is_some() {
            return bad("gives fy without fu or fu without fy");
        }
        let (fy, fu) = (r.fy.unwrap_or(0.0), r.fu.unwrap_or(0.0));
        if r.fy.is_some() && !(fy > 0.0 && fu >= fy) {
            return bad("needs 0 < fy ≤ fu");
        }
        if !(r.e > 0.0 && r.density > 0.0 && r.unit_weight > 0.0 && r.thermal_expansion > 0.0) {
            return bad("needs positive e, density, unit_weight and thermal_expansion");
        }
        let mut last = 0.0;
        for (t, f) in &r.fy_by_thickness {
            if *t <= last || *f <= 0.0 || *f > fy {
                return bad("fy_by_thickness must rise in thickness with fy below the grade's");
            }
            last = *t;
        }
        out.push(SteelGrade {
            name: leak(r.name.trim()),
            standard: leak(&r.standard),
            fy: fy * 1e6,
            fu: fu * 1e6,
            e: r.e * 1e6,
            fy_thick: r
                .fy_by_thickness
                .iter()
                .map(|(t, f)| (t / 1000.0, f * 1e6))
                .collect::<Vec<_>>()
                .leak(),
            density: r.density,
            unit_weight: r.unit_weight * 1000.0,
            thermal_expansion: r.thermal_expansion,
        });
    }
    Ok(out)
}

/// The grades of every environment's materials library, each name once (copies of a grade in
/// several environments are the same grade; [`conflicts`] lists the libraries that disagree).
struct Registry {
    grades: Vec<SteelGrade>,
    conflicts: Vec<u64>,
}

fn registry() -> &'static Registry {
    static R: environment_files::Served<Registry> = environment_files::Served::new();
    R.get(|| {
        let mut grades: Vec<SteelGrade> = vec![];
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

/// Fingerprints ([`environment_files::fingerprint`]) of the materials libraries that cannot be
/// served: unreadable, or giving a grade another environment already gives with other values.
/// An environment listing one is refused (`ENV_CONFLICT`).
pub fn conflicts() -> &'static [u64] {
    &registry().conflicts
}

fn normalize(name: &str) -> String {
    name.to_ascii_uppercase()
        .replace([' ', '_'], "")
        .replace("GR", "-")
        .replace("--", "-")
}

/// Names of every steel grade served (for discovery; a project offers its environment's).
pub fn grade_names() -> Vec<&'static str> {
    registry().grades.iter().map(|g| g.name).collect()
}

/// A steel grade with its strengths, by name ("A572 Gr 50" = "A572-50", case ignored).
pub fn grade(name: &str) -> Option<SteelGrade> {
    any_grade(name).filter(SteelGrade::has_strength)
}

/// A steel grade by name, also a generic one with no strengths (enough for analysis).
pub fn any_grade(name: &str) -> Option<SteelGrade> {
    let n = normalize(name);
    registry()
        .grades
        .iter()
        .copied()
        .find(|g| normalize(g.name) == n)
}

#[cfg(test)]
mod tests {
    /// EN 10025-2 and IS 2062 lower fy with thickness; the limits belong to the thinner band.
    #[test]
    fn yield_strength_falls_with_thickness() {
        let s355 = super::grade("S355").unwrap();
        assert_eq!(s355.fy_at(0.016), 355e6);
        assert_eq!(s355.fy_at(0.020), 345e6);
        assert_eq!(s355.fy_at(0.050), 335e6);
        assert_eq!(s355.at_thickness(0.12).fy, 295e6);
        let e250 = super::grade("E250").unwrap();
        assert_eq!(e250.fy_at(0.025), 240e6);
        assert_eq!(super::grade("A36").unwrap().fy_at(0.075), 250e6);
    }

    /// The grades of 0.2.0, now read from the environments, with the same values.
    #[test]
    fn the_environments_give_the_grades_of_0_2_0() {
        let g = |n| super::grade(n).unwrap();
        for (n, fy, fu, e) in [
            ("A36", 250e6, 400e6, 200e9),
            ("A572-50", 345e6, 450e6, 200e9),
            ("A992", 345e6, 450e6, 200e9),
            ("S235", 235e6, 360e6, 210e9),
            ("S275", 275e6, 430e6, 210e9),
            ("S355", 355e6, 490e6, 210e9),
            ("E250", 250e6, 410e6, 200e9),
            ("E350", 350e6, 490e6, 200e9),
            ("AR350", 350e6, 450e6, 200e9),
        ] {
            let x = g(n);
            assert_eq!((x.fy, x.fu, x.e), (fy, fu, e), "{n}");
            assert!((x.unit_weight - 77_000.0).abs() < 1e-6, "{n}");
            assert!((x.thermal_expansion - 1.2e-5).abs() < 1e-12, "{n}");
        }
        assert_eq!(g("A572 Gr 50").name, "A572-50");
        assert!(super::conflicts().is_empty());
    }

    #[test]
    fn a_materials_library_is_checked() {
        let head = "format = 2\nkind = \"materials\"\nid = \"t\"\n";
        let row = "[[steel]]\nname = \"X\"\ne = 200000.0\ndensity = 7850.0\n\
                   unit_weight = 77.0\nthermal_expansion = 1.2e-5\n";
        assert!(super::parse(&format!("{head}{row}")).unwrap()[0].fy == 0.0);
        assert!(super::parse(&format!("{head}{row}fy = 300.0\n")).is_err());
        assert!(super::parse(&format!("{head}{row}fy = 300.0\nfu = 200.0\n")).is_err());
        assert!(super::parse(&format!("{head}{row}{row}")).is_err());
        assert!(super::parse(&format!("{head}{row}colour = 1\n")).is_err());
    }
}
