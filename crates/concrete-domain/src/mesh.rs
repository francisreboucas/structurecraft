//! Welded wire mesh (RFC 0011 §7): the mesh series of each region, from catalog files of
//! `kind = "mesh_series"` (built in, and in `STCAD_CATALOGS`, where a series with the same id
//! replaces the built-in one).

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

/// The wires one way of a mesh (mm).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Wires {
    pub diameter: f64,
    pub spacing: f64,
}

impl Wires {
    /// Steel area per metre across the wires (m²/m).
    pub fn area_per_m(&self) -> f64 {
        let d = self.diameter * 1e-3;
        std::f64::consts::PI * d * d / 4.0 / (self.spacing * 1e-3)
    }
}

/// A sheet's size (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sheet {
    pub length: f64,
    pub width: f64,
}

/// One mesh of a series: its longitudinal wires (along the sheet's length) and cross wires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Mesh {
    /// "Q 138", "A393", "6x6-W2.9xW2.9".
    pub name: String,
    pub long: Wires,
    pub cross: Wires,
    /// Its own sheet size where it differs from the series'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet: Option<Sheet>,
}

impl Mesh {
    /// Mass per square metre (kg/m²).
    pub fn mass_per_m2(&self) -> f64 {
        (self.long.area_per_m() + self.cross.area_per_m()) * crate::rebar::STEEL_DENSITY
    }
}

/// A mesh series.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshSeries {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub region: String,
    pub source: String,
    pub status: String,
    /// The rebar grade of the wires ("CA-60").
    pub grade: String,
    pub sheet: Sheet,
    #[serde(rename = "mesh")]
    pub meshes: Vec<Mesh>,
    #[serde(skip)]
    pub user: bool,
}

impl MeshSeries {
    pub fn mesh(&self, name: &str) -> Option<&Mesh> {
        let n = normalize(name);
        self.meshes.iter().find(|m| normalize(&m.name) == n)
    }
    /// The sheet of a mesh.
    pub fn sheet_of(&self, m: &Mesh) -> Sheet {
        m.sheet.unwrap_or(self.sheet)
    }
}

fn normalize(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_uppercase)
        .collect()
}

#[derive(Debug, Deserialize)]
struct Header {
    format: u32,
    #[serde(default)]
    kind: String,
}

/// Reads a mesh series file and checks it.
pub fn parse(text: &str) -> Result<MeshSeries, String> {
    let h: Header = toml::from_str(text).map_err(|e| e.to_string())?;
    if h.format != 2 || h.kind != "mesh_series" {
        return Err("a mesh series needs format 2 and kind = \"mesh_series\"".into());
    }
    let s: MeshSeries = toml::from_str(text).map_err(|e| e.to_string())?;
    let pos = |v: f64| v.is_finite() && v > 0.0;
    if s.id.trim().is_empty() || s.meshes.is_empty() || s.grade.trim().is_empty() {
        return Err("a mesh series needs an id, a grade and meshes".into());
    }
    if !pos(s.sheet.length) || !pos(s.sheet.width) {
        return Err(format!(
            "{}: the sheet needs a length and a width (m)",
            s.id
        ));
    }
    let mut names: Vec<String> = s.meshes.iter().map(|m| normalize(&m.name)).collect();
    names.sort();
    if names.windows(2).any(|w| w[0] == w[1]) {
        return Err(format!("{}: mesh names must be unique", s.id));
    }
    for m in &s.meshes {
        for w in [m.long, m.cross] {
            if !pos(w.diameter) || w.diameter > 20.0 || !pos(w.spacing) || w.spacing > 1000.0 {
                return Err(format!(
                    "{} {}: wires need a diameter and a spacing in mm",
                    s.id, m.name
                ));
            }
        }
    }
    Ok(s)
}

const BUILT_IN: &[&str] = &[
    include_str!("../../../catalogs/mesh-br.toml"),
    include_str!("../../../catalogs/mesh-eu.toml"),
    include_str!("../../../catalogs/mesh-us.toml"),
];

static ALL: OnceLock<Vec<MeshSeries>> = OnceLock::new();

/// Every mesh series, the user's after the built-in ones.
pub fn series() -> &'static [MeshSeries] {
    ALL.get_or_init(|| {
        let mut out: Vec<MeshSeries> = BUILT_IN
            .iter()
            .map(|t| parse(t).expect("built-in mesh series are valid"))
            .collect();
        for (path, text) in crate::rebar::user_files("mesh_series") {
            match parse(&text) {
                Ok(mut s) => {
                    s.user = true;
                    out.retain(|o| o.id != s.id);
                    out.push(s);
                }
                Err(e) => eprintln!("catalog {}: {e}", path.display()),
            }
        }
        out
    })
}

/// A mesh by name in any series, the latest loaded first, with its series.
pub fn find(name: &str) -> Option<(&'static MeshSeries, &'static Mesh)> {
    series()
        .iter()
        .rev()
        .find_map(|s| s.mesh(name).map(|m| (s, m)))
}

/// The series of a region.
pub fn series_of_region(region: &str) -> Option<&'static MeshSeries> {
    series().iter().rev().find(|s| s.region == region)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_in_meshes_load() {
        let (s, q) = find("q138").unwrap();
        assert_eq!(s.id, "nbr7481");
        assert_eq!(q.long.diameter, 4.2);
        // 1.385 cm²/m each way
        assert!((q.long.area_per_m() - 1.385e-4).abs() < 1e-6);
        assert!((q.mass_per_m2() - 2.17).abs() < 0.02, "{}", q.mass_per_m2());
        assert!(crate::rebar::grade(&s.grade).is_some());
        for s in series() {
            assert!(crate::rebar::grade(&s.grade).is_some(), "{}", s.grade);
        }
        assert!(find("A393").is_some());
        assert!(series_of_region("br").is_some());
    }
}
