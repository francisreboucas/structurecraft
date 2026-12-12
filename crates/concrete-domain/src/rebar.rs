//! Reinforcing steel (RFC 0011 §1.1): the rebar series of each region, their grades with fyk,
//! surface, stock lengths and diameters, from the environments' libraries of
//! `kind = "rebar_series"` (RFC 0014). A series id means one thing: a library giving one that
//! another environment gives with other values is not served ([`conflicts`]).

use serde::{Deserialize, Serialize};

/// Steel density (kg/m³) for the mass of a bar, as the rebar standards take it (NBR 7480,
/// ASTM A615): a property of the product tables, which give their nominal masses from it.
pub const STEEL_DENSITY: f64 = 7850.0;

/// The surface of a bar, which sets its bond (η1 of NBR 6118 9.3.2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Surface {
    Plain,
    Indented,
    Ribbed,
}

/// A grade of reinforcing steel and the bars it is sold in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RebarGrade {
    /// "CA-50", "Grade 60", "B500".
    pub name: String,
    /// The standard it comes from when the series has several ("ASTM A706").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub standard: String,
    /// Characteristic yield strength (MPa).
    pub fyk: f64,
    pub surface: Surface,
    /// Ductility class (A, B, C of EN 1992; D of IS 1786), informative.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ductility: String,
    /// Lengths straight bars are sold in (m), the usual first.
    pub stock_lengths: Vec<f64>,
    /// Nominal diameters (mm), ascending.
    pub diameters: Vec<f64>,
    /// Names of the diameters where the region uses them ("#4"), one per diameter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<String>,
    /// Nominal masses (kg/m), one per diameter, when the standard rounds them; π·d²/4·7850
    /// otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub masses: Vec<f64>,
}

/// How close a diameter must be to a listed one to be it (m).
const DIAMETER_TOLERANCE: f64 = 0.15e-3;

impl RebarGrade {
    /// fyk in Pa.
    pub fn fyk_pa(&self) -> f64 {
        self.fyk * 1e6
    }

    /// The usual stock length (m).
    pub fn stock_length(&self) -> f64 {
        self.stock_lengths.first().copied().unwrap_or(12.0)
    }

    fn index(&self, d: f64) -> Option<usize> {
        self.diameters
            .iter()
            .position(|x| (x * 1e-3 - d).abs() <= DIAMETER_TOLERANCE)
    }

    /// Whether bars of diameter `d` (m) are sold in this grade.
    pub fn contains(&self, d: f64) -> bool {
        self.index(d).is_some()
    }

    /// The diameters (m).
    pub fn diameters_m(&self) -> Vec<f64> {
        self.diameters.iter().map(|d| d * 1e-3).collect()
    }

    /// The smallest diameter sold of at least `d` (m).
    pub fn at_least(&self, d: f64) -> Option<f64> {
        self.diameters_m()
            .into_iter()
            .find(|x| *x >= d - DIAMETER_TOLERANCE)
    }

    /// Mass per metre of a bar of diameter `d` (m), in kg/m.
    pub fn mass_per_m(&self, d: f64) -> f64 {
        self.index(d)
            .and_then(|i| self.masses.get(i).copied())
            .unwrap_or_else(|| mass_per_m(d))
    }

    /// How the region names a bar: "#4", or "ϕ12.5".
    pub fn label(&self, d: f64) -> String {
        match self.index(d).and_then(|i| self.labels.get(i)) {
            Some(l) => l.clone(),
            None => format!("ϕ{}", trim(d * 1000.0)),
        }
    }
}

/// Mass per metre of a round bar of diameter `d` (m), in kg/m.
pub fn mass_per_m(d: f64) -> f64 {
    std::f64::consts::PI * d * d / 4.0 * STEEL_DENSITY
}

fn trim(v: f64) -> String {
    let s = format!("{v:.1}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// A rebar series: the grades a region's standard gives.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RebarSeries {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub region: String,
    pub source: String,
    /// "illustrative" or "official".
    pub status: String,
    #[serde(rename = "grade")]
    pub grades: Vec<RebarGrade>,
    /// Loaded from the user's folder, not built in.
    #[serde(skip)]
    pub user: bool,
}

impl RebarSeries {
    pub fn grade(&self, name: &str) -> Option<&RebarGrade> {
        let n = normalize(name);
        self.grades.iter().find(|g| normalize(&g.name) == n)
    }
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '_')
        .flat_map(char::to_uppercase)
        .collect()
}

/// The parts of a catalog file this module reads.
#[derive(Debug, Deserialize)]
struct Header {
    format: u32,
    #[serde(default)]
    kind: String,
}

/// Whether a catalog file's text is a rebar series (or a mesh series), by its `kind`.
pub fn is_concrete_catalog(text: &str) -> bool {
    toml::from_str::<Header>(text)
        .is_ok_and(|h| h.kind == "rebar_series" || h.kind == "mesh_series")
}

/// Reads a rebar series file and checks it.
pub fn parse(text: &str) -> Result<RebarSeries, String> {
    let h: Header = toml::from_str(text).map_err(|e| e.to_string())?;
    if h.format != 2 || h.kind != "rebar_series" {
        return Err("a rebar series needs format 2 and kind = \"rebar_series\"".into());
    }
    let s: RebarSeries = toml::from_str(text).map_err(|e| e.to_string())?;
    validate(&s)?;
    Ok(s)
}

fn validate(s: &RebarSeries) -> Result<(), String> {
    if s.id.trim().is_empty() || s.grades.is_empty() {
        return Err("a rebar series needs an id and grades".into());
    }
    let mut names: Vec<String> = s.grades.iter().map(|g| normalize(&g.name)).collect();
    names.sort();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err(format!("{}: grade names must be unique", s.id));
    }
    for g in &s.grades {
        let who = format!("{} {}", s.id, g.name);
        let pos = |v: f64| v.is_finite() && v > 0.0;
        if g.name.trim().is_empty() || !pos(g.fyk) || g.fyk > 2000.0 {
            return Err(format!("{who}: needs a name and fyk in MPa"));
        }
        if g.diameters.is_empty()
            || g.diameters.iter().any(|d| !pos(*d) || *d > 100.0)
            || g.diameters.windows(2).any(|w| w[1] <= w[0])
        {
            return Err(format!(
                "{who}: diameters (mm) must be positive and ascending"
            ));
        }
        if g.stock_lengths.is_empty() || g.stock_lengths.iter().any(|l| !pos(*l) || *l > 30.0) {
            return Err(format!("{who}: needs stock lengths in m"));
        }
        if !g.labels.is_empty() && g.labels.len() != g.diameters.len() {
            return Err(format!("{who}: one label per diameter"));
        }
        if !g.masses.is_empty() {
            if g.masses.len() != g.diameters.len() {
                return Err(format!("{who}: one mass per diameter"));
            }
            for (d, m) in g.diameters.iter().zip(&g.masses) {
                let nominal = mass_per_m(d * 1e-3);
                if !pos(*m) || (m - nominal).abs() > 0.06 * nominal {
                    return Err(format!(
                        "{who}: mass {m} kg/m of ϕ{d} disagrees with {nominal:.3}"
                    ));
                }
            }
        }
    }
    Ok(())
}

/// The rebar libraries of the environments served (RFC 0014).
fn built_in() -> Vec<&'static str> {
    environment_files::library_texts_of(&["rebar_series"])
}

static ALL: environment_files::Served<(Vec<RebarSeries>, Vec<u64>)> =
    environment_files::Served::new();

/// Loads the series of `texts`, each id once; the texts that cannot be served are returned by
/// fingerprint.
pub(crate) fn load<T>(
    texts: Vec<&'static str>,
    parse: impl Fn(&str) -> Result<T, String>,
    id: impl Fn(&T) -> &str,
    same: impl Fn(&T, &T) -> bool,
    mark_user: impl Fn(&mut T),
) -> (Vec<T>, Vec<u64>) {
    let mut out: Vec<T> = vec![];
    let mut conflicts = vec![];
    for text in texts {
        match parse(text) {
            Ok(mut s) => match out.iter().find(|o| id(o) == id(&s)) {
                None => {
                    if !environment_files::is_builtin_text(text) {
                        mark_user(&mut s);
                    }
                    out.push(s)
                }
                Some(o) if same(o, &s) => {}
                Some(_) => conflicts.push(environment_files::fingerprint(text)),
            },
            Err(e) => {
                eprintln!("library: {e}");
                conflicts.push(environment_files::fingerprint(text));
            }
        }
    }
    (out, conflicts)
}

fn loaded() -> &'static (Vec<RebarSeries>, Vec<u64>) {
    ALL.get(|| {
        load(
            built_in(),
            parse,
            |s| s.id.as_str(),
            |a, b| serde_json::to_value(a).ok() == serde_json::to_value(b).ok(),
            |s| s.user = true,
        )
    })
}

/// Every rebar series of the environments served.
pub fn series() -> &'static [RebarSeries] {
    &loaded().0
}

/// Fingerprints of the rebar libraries that cannot be served (see `steel_domain::catalog::
/// conflicts`).
pub fn conflicts() -> &'static [u64] {
    &loaded().1
}

/// The series with this id.
pub fn series_by_id(id: &str) -> Option<&'static RebarSeries> {
    series().iter().find(|s| s.id == id)
}

/// The series of a region ("br", "us", "eu", "in").
pub fn series_of_region(region: &str) -> Option<&'static RebarSeries> {
    series().iter().rev().find(|s| s.region == region)
}

/// A grade by name in any series ("CA-50", "ca50", "Grade 60"), the latest loaded first.
pub fn grade(name: &str) -> Option<&'static RebarGrade> {
    series().iter().rev().find_map(|s| s.grade(name))
}

/// The grade names of every series, for messages.
pub fn grade_names() -> Vec<&'static str> {
    series()
        .iter()
        .flat_map(|s| s.grades.iter().map(|g| g.name.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_series_load() {
        let br = series_of_region("br").unwrap();
        assert_eq!(br.id, "nbr7480");
        let ca50 = grade("ca50").unwrap();
        assert_eq!(ca50.name, "CA-50");
        assert_eq!(ca50.fyk_pa(), 500e6);
        assert_eq!(ca50.surface, Surface::Ribbed);
        assert!(ca50.contains(0.0125) && !ca50.contains(0.012));
        assert_eq!(ca50.stock_length(), 12.0);
        assert_eq!(ca50.label(0.0125), "ϕ12.5");
        // CA-25 is not bundled
        assert!(grade("CA-25").is_none());
        assert_eq!(grade("CA-60").unwrap().surface, Surface::Indented);
        let g60 = grade("Grade 60").unwrap();
        assert_eq!(g60.label(0.0127), "#4");
        assert_eq!(g60.fyk_pa(), 420e6);
        for ws in ["CA-50", "Grade 60", "B500", "Fe 500"] {
            assert!(grade(ws).is_some(), "{ws}");
        }
        // ϕ10: 0.617 kg/m
        assert!((ca50.mass_per_m(0.010) - 0.6165).abs() < 1e-3);
        assert_eq!(ca50.at_least(0.011), Some(0.0125));
    }

    #[test]
    fn bad_series_are_refused() {
        let ok = include_str!("../../../environments/brazil/rebar.toml");
        assert!(parse(ok).is_ok());
        assert!(parse(&ok.replace("fyk = 500.0", "fyk = -1.0")).is_err());
        assert!(parse(&ok.replace("[6.3, 8.0", "[8.0, 6.3")).is_err());
        assert!(parse(&ok.replace("rebar_series", "bolt_series")).is_err());
        assert!(is_concrete_catalog(ok));
    }
}
