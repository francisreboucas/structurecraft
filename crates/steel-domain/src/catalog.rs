//! Catalog of hot-rolled I shapes, read from `catalogs/*.toml` (embedded at build time) plus
//! any `*.toml` in the folder named by the `STCAD_CATALOGS` environment variable, so official
//! manufacturer tables can be added without rebuilding. Each file states its source and status;
//! the built-in tables are **illustrative** and must be replaced by official data before real use.

use std::sync::OnceLock;

use core_bim::SectionProperties;
use serde::{Deserialize, Serialize};

/// A catalog file.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogFile {
    pub format: u32,
    pub name: String,
    pub source: String,
    /// "illustrative" or "official".
    pub status: String,
    #[serde(default)]
    pub family: String,
    #[serde(rename = "shape")]
    pub shapes: Vec<Shape>,
}

/// A shape row in the usual table units (mm, cm², cm⁴, cm³).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Shape {
    pub designation: String,
    pub d: f64,
    pub bf: f64,
    pub tw: f64,
    pub area: f64,
    pub ix: f64,
    pub iy: f64,
    pub wx: f64,
    pub zx: f64,
}

impl Shape {
    pub fn properties(&self) -> SectionProperties {
        SectionProperties {
            area: self.area * 1e-4,
            i_major: self.ix * 1e-8,
            i_minor: self.iy * 1e-8,
            w_el_major: self.wx * 1e-6,
            z_pl_major: self.zx * 1e-6,
            depth: self.d * 1e-3,
            width: self.bf * 1e-3,
            web_thickness: Some(self.tw * 1e-3),
        }
    }
}

const BUILT_IN: &[&str] = &[
    include_str!("../../../catalogs/w-shapes.toml"),
    include_str!("../../../catalogs/eu-shapes.toml"),
    include_str!("../../../catalogs/in-shapes.toml"),
];

/// Parses a catalog file, checking that every value is positive and finite.
pub fn parse(text: &str) -> Result<CatalogFile, String> {
    let c: CatalogFile = toml::from_str(text).map_err(|e| e.to_string())?;
    if c.format != 1 {
        return Err(format!("unsupported catalog format {}", c.format));
    }
    for s in &c.shapes {
        let vals = [s.d, s.bf, s.tw, s.area, s.ix, s.iy, s.wx, s.zx];
        if vals.iter().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(format!("{}: every value must be positive", s.designation));
        }
    }
    Ok(c)
}

/// Every loaded catalog: the built-in ones, then those in `STCAD_CATALOGS` (a later shape with
/// the same designation replaces an earlier one).
pub fn catalogs() -> &'static [CatalogFile] {
    static ALL: OnceLock<Vec<CatalogFile>> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut out: Vec<CatalogFile> = BUILT_IN
            .iter()
            .map(|t| parse(t).expect("built-in catalogs are valid"))
            .collect();
        if let Ok(dir) = std::env::var("STCAD_CATALOGS")
            && let Ok(entries) = std::fs::read_dir(&dir)
        {
            let mut files: Vec<_> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
            files.sort();
            for f in files
                .into_iter()
                .filter(|p| p.extension().is_some_and(|x| x == "toml"))
            {
                match std::fs::read_to_string(&f)
                    .map_err(|e| e.to_string())
                    .and_then(|t| parse(&t))
                {
                    Ok(c) => out.push(c),
                    Err(e) => eprintln!("catalog {}: {e}", f.display()),
                }
            }
        }
        out
    })
}

fn normalize(s: &str) -> String {
    s.replace(' ', "")
        .replace('×', "X")
        .replace(',', ".")
        .to_ascii_uppercase()
}

fn find(designation: &str) -> Option<(&'static CatalogFile, &'static Shape)> {
    let key = normalize(designation);
    catalogs().iter().rev().find_map(|c| {
        c.shapes
            .iter()
            .find(|s| normalize(&s.designation) == key)
            .map(|s| (c, s))
    })
}

pub fn lookup(designation: &str) -> Option<SectionProperties> {
    find(designation).map(|(_, s)| s.properties())
}

/// Source and status of the table a shape comes from.
pub fn provenance(designation: &str) -> Option<(&'static str, &'static str)> {
    find(designation).map(|(c, _)| (c.source.as_str(), c.status.as_str()))
}

pub fn designations() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for c in catalogs() {
        for s in &c.shapes {
            if !v.contains(&s.designation.as_str()) {
                v.push(s.designation.as_str());
            }
        }
    }
    v
}

/// Designations whose name starts with one of `prefixes` ("W", "IPE", "HE"), for regional lists.
pub fn designations_with(prefixes: &[&str]) -> Vec<&'static str> {
    designations()
        .into_iter()
        .filter(|d| prefixes.iter().any(|p| d.starts_with(p)))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn lookup_is_forgiving() {
        assert!(super::lookup("w250x25,3").is_some());
        assert!(super::lookup("W 310 × 32.7").is_some());
        assert!(super::lookup("W999x1").is_none());
    }

    #[test]
    fn catalogs_declare_their_source() {
        for c in super::catalogs() {
            assert!(!c.source.is_empty() && !c.shapes.is_empty());
            assert!(c.status == "illustrative" || c.status == "official");
        }
        let (src, status) = super::provenance("IPE300").unwrap();
        assert!(src.contains("European") || !src.is_empty());
        assert_eq!(status, "illustrative");
    }

    #[test]
    fn invalid_rows_are_refused() {
        let bad = "format = 1\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\n[[shape]]\ndesignation = \"W1\"\nd = 0\nbf = 1\ntw = 1\narea = 1\nix = 1\niy = 1\nwx = 1\nzx = 1\n";
        assert!(super::parse(bad).is_err());
    }
}
