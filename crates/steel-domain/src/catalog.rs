//! Section catalogs and plate thickness series, read from `catalogs/*.toml` (embedded at build
//! time) plus any `*.toml` in the folder named by the `STCAD_CATALOGS` environment variable, so
//! official manufacturer tables can be added without rebuilding. Each file states its source
//! and status; the built-in tables are **illustrative** and must be replaced by official data
//! before real use.
//!
//! Format 1 rows give d, bf, tw and the properties. Format 2 (RFC 0003) adds the optional
//! columns `tf`, `r`, `t`, `j` and `iw`, the file-level `fabrication` and `shape_class`, and
//! rows given by their dimensions alone (the properties are then computed, and checked against
//! the dimensions when both are given). A format 2 file with `kind = "plate_series"` lists the
//! commercial plate thicknesses of a region instead of shapes.

use std::sync::OnceLock;

use core_bim::{Fabrication, SectionProperties, ShapeClass};
use serde::{Deserialize, Serialize};

use crate::shape;

/// What a catalog file holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogKind {
    #[default]
    Shapes,
    PlateSeries,
}

/// A catalog file.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CatalogFile {
    pub format: u32,
    #[serde(default)]
    pub kind: CatalogKind,
    pub name: String,
    pub source: String,
    /// "illustrative" or "official".
    pub status: String,
    #[serde(default)]
    pub family: String,
    /// How the shapes are made (format 2); rolled by default.
    #[serde(default)]
    pub fabrication: Fabrication,
    /// Geometric family of the shapes (format 2): i (default), rhs or chs.
    #[serde(default)]
    pub shape_class: ShapeClass,
    /// Slope of tapered flanges in percent (format 2; 0 for parallel flanges): American
    /// standard I shapes have 16.67 %. Their properties come from the table only (the
    /// parallel-flange model of the dimensions does not apply) and Iw = Iy·(d − tf)²/4 with the
    /// table's Iy.
    #[serde(default)]
    pub flange_slope: f64,
    #[serde(default, rename = "shape")]
    pub shapes: Vec<Shape>,
    /// Plate series: identifier the workspaces refer to ("br", "us").
    #[serde(default)]
    pub id: String,
    /// Plate series: thicknesses in mm, ascending.
    #[serde(default)]
    pub thicknesses: Vec<f64>,
    /// Plate series: optional display names, one per thickness (`1/2"`).
    #[serde(default)]
    pub labels: Vec<String>,
}

/// A shape row in the usual table units (mm, cm², cm⁴, cm³, cm⁶).
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Shape {
    pub designation: String,
    pub d: f64,
    #[serde(default)]
    pub bf: Option<f64>,
    #[serde(default)]
    pub tw: Option<f64>,
    #[serde(default)]
    pub tf: Option<f64>,
    /// Root radius (rolled I).
    #[serde(default)]
    pub r: Option<f64>,
    /// Wall thickness (hollow sections).
    #[serde(default)]
    pub t: Option<f64>,
    #[serde(default)]
    pub area: Option<f64>,
    #[serde(default)]
    pub ix: Option<f64>,
    #[serde(default)]
    pub iy: Option<f64>,
    #[serde(default)]
    pub wx: Option<f64>,
    #[serde(default)]
    pub zx: Option<f64>,
    #[serde(default)]
    pub j: Option<f64>,
    #[serde(default)]
    pub iw: Option<f64>,
    /// Resolved properties (SI), filled in by [`parse`].
    #[serde(skip)]
    props: SectionProperties,
}

impl Shape {
    pub fn properties(&self) -> SectionProperties {
        self.props
    }

    /// Resolves the row: properties from the table, from the dimensions, or both (checked).
    fn resolve(&mut self, file: &CatalogFile) -> Result<(), String> {
        let name = &self.designation;
        let all = [
            Some(self.d),
            self.bf,
            self.tw,
            self.tf,
            self.r,
            self.t,
            self.area,
            self.ix,
            self.iy,
            self.wx,
            self.zx,
            self.j,
            self.iw,
        ];
        if all.iter().flatten().any(|v| !v.is_finite() || *v <= 0.0) {
            return Err(format!("{name}: every value must be positive"));
        }
        let mm = |v: f64| v * 1e-3;
        // properties from the dimensions, when the row gives enough of them
        let computed = match file.shape_class {
            ShapeClass::I => match (self.bf, self.tw, self.tf) {
                (Some(bf), Some(tw), Some(tf)) => Some(shape::i_from_dims(
                    mm(self.d),
                    mm(bf),
                    mm(tw),
                    mm(tf),
                    mm(self.r.unwrap_or(0.0)),
                    file.fabrication,
                )),
                _ => None,
            },
            ShapeClass::Rhs => match (self.bf, self.t) {
                (Some(b), Some(t)) => Some(shape::rhs(mm(self.d), mm(b), mm(t))),
                _ => None,
            },
            ShapeClass::Chs => self.t.map(|t| shape::chs(mm(self.d), mm(t))),
            ShapeClass::Solid => return Err(format!("{name}: solid shapes are not catalogued")),
        };
        let table = [self.area, self.ix, self.iy, self.wx, self.zx];
        let mut p = match (computed, table) {
            (Some(c), [None, None, None, None, None]) => {
                if file.format < 2 {
                    return Err(format!("{name}: format 1 rows must give their properties"));
                }
                c
            }
            (c, [Some(area), Some(ix), Some(iy), Some(wx), Some(zx)]) => {
                let p = SectionProperties {
                    area: area * 1e-4,
                    i_major: ix * 1e-8,
                    i_minor: iy * 1e-8,
                    w_el_major: wx * 1e-6,
                    z_pl_major: zx * 1e-6,
                    depth: mm(self.d),
                    width: mm(self.bf.ok_or_else(|| format!("{name}: bf is missing"))?),
                    web_thickness: match file.shape_class {
                        ShapeClass::I => Some(mm(self
                            .tw
                            .ok_or_else(|| format!("{name}: tw is missing"))?)),
                        _ => None,
                    },
                    flange_thickness: self.tf.map(mm),
                    torsion_constant: c.and_then(|c| c.torsion_constant),
                    warping_constant: c.and_then(|c| c.warping_constant),
                    fabrication: file.fabrication,
                    shape: file.shape_class,
                };
                if let Some(c) = c.filter(|_| file.flange_slope == 0.0) {
                    let pairs = [
                        ("area", p.area, c.area),
                        ("ix", p.i_major, c.i_major),
                        ("iy", p.i_minor, c.i_minor),
                        ("wx", p.w_el_major, c.w_el_major),
                        ("zx", p.z_pl_major, c.z_pl_major),
                    ];
                    for (col, given, dims) in pairs {
                        if ((given - dims) / dims).abs() > 0.02 {
                            return Err(format!(
                                "{name}: {col} differs from the dimensions by more than 2 %"
                            ));
                        }
                    }
                }
                p
            }
            _ => {
                return Err(format!(
                    "{name}: give either area, ix, iy, wx and zx, or every dimension"
                ));
            }
        };
        if file.flange_slope > 0.0 {
            if !matches!(table, [Some(_), Some(_), Some(_), Some(_), Some(_)]) {
                return Err(format!(
                    "{name}: tapered flanges need the table's properties"
                ));
            }
            let tf = p.flange_thickness.unwrap_or(0.0);
            p.warping_constant = Some(p.i_minor * (p.depth - tf).powi(2) / 4.0);
        }
        if let Some(j) = self.j {
            p.torsion_constant = Some(j * 1e-8);
        }
        if let Some(iw) = self.iw {
            p.warping_constant = Some(iw * 1e-12);
        }
        self.props = p;
        Ok(())
    }
}

/// A plate thickness series (RFC 0003).
#[derive(Debug, Clone, Copy)]
pub struct PlateSeries {
    file: &'static CatalogFile,
}

/// Two plate thicknesses closer than this (m) are the same thickness.
pub const PLATE_TOLERANCE: f64 = 0.05e-3;

impl PlateSeries {
    pub fn id(&self) -> &'static str {
        &self.file.id
    }
    pub fn name(&self) -> &'static str {
        &self.file.name
    }
    pub fn source(&self) -> &'static str {
        &self.file.source
    }
    pub fn status(&self) -> &'static str {
        &self.file.status
    }
    /// Thicknesses in m, ascending.
    pub fn thicknesses(&self) -> Vec<f64> {
        self.file.thicknesses.iter().map(|t| t * 1e-3).collect()
    }
    /// Whether `t` (m) is one of the series' thicknesses.
    pub fn contains(&self, t: f64) -> bool {
        self.thicknesses()
            .iter()
            .any(|s| (s - t).abs() <= PLATE_TOLERANCE)
    }
    /// The smallest thickness of the series at least `t` (m).
    pub fn at_least(&self, t: f64) -> Option<f64> {
        self.thicknesses()
            .into_iter()
            .find(|s| *s >= t - PLATE_TOLERANCE)
    }
    /// Display name of a thickness (m): the series' label when it has one ("1/2\""), else mm.
    pub fn label(&self, t: f64) -> String {
        self.thicknesses()
            .iter()
            .position(|s| (s - t).abs() <= PLATE_TOLERANCE)
            .and_then(|i| self.file.labels.get(i).cloned())
            .unwrap_or_else(|| mm_text(t))
    }
}

/// A thickness (m) in mm without trailing zeros: "12.5", "16".
pub fn mm_text(t: f64) -> String {
    let s = format!("{:.2}", t * 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

const BUILT_IN: &[&str] = &[
    include_str!("../../../catalogs/w-shapes.toml"),
    include_str!("../../../catalogs/eu-ipe.toml"),
    include_str!("../../../catalogs/eu-he.toml"),
    include_str!("../../../catalogs/cvs-shapes.toml"),
    include_str!("../../../catalogs/cs-shapes.toml"),
    include_str!("../../../catalogs/ce-shapes.toml"),
    include_str!("../../../catalogs/i-shapes.toml"),
    include_str!("../../../catalogs/in-shapes.toml"),
    include_str!("../../../catalogs/vs-shapes.toml"),
    include_str!("../../../catalogs/plates-br.toml"),
    include_str!("../../../catalogs/plates-us.toml"),
    include_str!("../../../catalogs/plates-eu.toml"),
    include_str!("../../../catalogs/plates-in.toml"),
];

/// Parses a catalog file, checking every value and resolving every row.
pub fn parse(text: &str) -> Result<CatalogFile, String> {
    let mut c: CatalogFile = toml::from_str(text).map_err(|e| e.to_string())?;
    if !(1..=2).contains(&c.format) {
        return Err(format!("unsupported catalog format {}", c.format));
    }
    match c.kind {
        CatalogKind::Shapes => {
            if c.format < 2
                && (c.fabrication != Fabrication::Rolled
                    || c.shape_class != ShapeClass::I
                    || c.flange_slope != 0.0)
            {
                return Err("fabrication and shape_class need format 2".into());
            }
            let file = c.clone();
            for s in &mut c.shapes {
                s.resolve(&file)?;
            }
        }
        CatalogKind::PlateSeries => {
            if c.format < 2 || c.id.is_empty() || c.thicknesses.is_empty() {
                return Err("a plate series needs format 2, an id and thicknesses".into());
            }
            if c.thicknesses.iter().any(|t| !t.is_finite() || *t <= 0.0)
                || c.thicknesses.windows(2).any(|w| w[1] <= w[0])
            {
                return Err(format!(
                    "{}: thicknesses must be positive and ascending",
                    c.id
                ));
            }
            if !c.labels.is_empty() && c.labels.len() != c.thicknesses.len() {
                return Err(format!("{}: one label per thickness", c.id));
            }
        }
    }
    Ok(c)
}

/// Every loaded catalog: the built-in ones, then those in `STCAD_CATALOGS` (a later shape with
/// the same designation, or a later series with the same id, replaces an earlier one).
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

/// The catalog file and row of a designation (the last loaded wins), e.g. for its root radius
/// or the flange slope of its table.
pub fn entry(designation: &str) -> Option<(&'static CatalogFile, &'static Shape)> {
    find(designation)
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

/// Designations made of one of `prefixes` followed by the size ("W", "IPE", "HEA", "I"), for
/// regional lists: "I" takes I127x14.8 but not IPE200 or ISMB300.
pub fn designations_with(prefixes: &[&str]) -> Vec<&'static str> {
    designations()
        .into_iter()
        .filter(|d| {
            prefixes.iter().any(|p| {
                d.strip_prefix(p)
                    .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
            })
        })
        .collect()
}

/// The plate series with this id (the last loaded wins).
pub fn plate_series(id: &str) -> Option<PlateSeries> {
    catalogs()
        .iter()
        .rev()
        .find(|c| c.kind == CatalogKind::PlateSeries && c.id == id)
        .map(|file| PlateSeries { file })
}

/// Ids of every loaded plate series, in load order.
pub fn plate_series_ids() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for c in catalogs() {
        if c.kind == CatalogKind::PlateSeries && !v.contains(&c.id.as_str()) {
            v.push(c.id.as_str());
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use core_bim::Fabrication;

    #[test]
    fn lookup_is_forgiving() {
        assert!(super::lookup("w250x25,3").is_some());
        assert!(super::lookup("W 310 × 32.7").is_some());
        assert!(super::lookup("W999x1").is_none());
    }

    #[test]
    fn catalogs_declare_their_source() {
        for c in super::catalogs() {
            assert!(!c.source.is_empty());
            assert!(!c.shapes.is_empty() || !c.thicknesses.is_empty());
            assert!(c.status == "illustrative" || c.status == "official");
        }
        let (src, status) = super::provenance("IPE300").unwrap();
        assert!(src.contains("Euronorm 19-57"));
        assert_eq!(status, "official");
        assert_eq!(super::provenance("ISMB300").unwrap().1, "illustrative");
    }

    #[test]
    fn invalid_rows_are_refused() {
        let bad = "format = 1\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\n[[shape]]\ndesignation = \"W1\"\nd = 0\nbf = 1\ntw = 1\narea = 1\nix = 1\niy = 1\nwx = 1\nzx = 1\n";
        assert!(super::parse(bad).is_err());
        // format 1 rows must give their properties
        let dims_only = "format = 1\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\n[[shape]]\ndesignation = \"I1\"\nd = 300\nbf = 150\ntw = 7.1\ntf = 10.7\n";
        assert!(super::parse(dims_only).is_err());
        assert!(super::parse(&dims_only.replace("format = 1", "format = 2")).is_ok());
    }

    /// The W shapes are Gerdau's official table: exact flange thickness, J and Cw.
    #[test]
    fn w_shapes_are_the_official_gerdau_table() {
        let (src, status) = super::provenance("W250x25.3").unwrap();
        assert!(src.contains("Gerdau") && status == "official");
        let p = super::lookup("W250x25.3").unwrap();
        assert!((p.flange_thickness.unwrap() - 0.0084).abs() < 1e-12);
        assert!((p.torsion_constant.unwrap() - 7.06e-8).abs() < 1e-14);
        assert!((p.warping_constant.unwrap() - 22955e-12).abs() < 1e-18);
        assert!(super::lookup("HP 310 x 110").is_some());
        assert!(super::designations_with(&["W", "HP"]).len() >= 100);
    }

    /// Tapered flanges (American standard I): the table's properties are kept although the
    /// parallel-flange model of the dimensions gives an Iy 13 % higher, and Iw comes from the
    /// table's Iy: I127x14.8, Iy = 50.2 cm⁴, d − tf = 127 − 8.28 mm → Iw = 1767 cm⁶.
    #[test]
    fn tapered_flanges_keep_the_table() {
        let p = super::lookup("I127x14.8").unwrap();
        assert!((p.i_minor - 50.2e-8).abs() < 1e-14);
        let iw = 50.2e-8 * (0.127 - 0.00828f64).powi(2) / 4.0;
        assert!((p.warping_constant.unwrap() - iw).abs() < 1e-15);
        let row = "format = 2
name = \"x\"
source = \"y\"
status = \"official\"
flange_slope = 16.67
[[shape]]
designation = \"I1\"
d = 127
bf = 76.3
tw = 5.33
tf = 8.28
";
        assert!(
            super::parse(row).is_err(),
            "tapered rows need their properties"
        );
        let names = super::designations_with(&["I"]);
        assert!(names.contains(&"I127x14.8"));
        assert!(
            !names
                .iter()
                .any(|d| d.starts_with("IPE") || d.starts_with("ISMB"))
        );
    }

    /// A format 2 row whose properties disagree with its dimensions is refused.
    #[test]
    fn format_2_checks_properties_against_dimensions() {
        let row = |ix: f64| {
            format!(
                "format = 2\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\n[[shape]]\n\
                 designation = \"IPE300\"\nd = 300\nbf = 150\ntw = 7.1\ntf = 10.7\nr = 15\n\
                 area = 53.81\nix = {ix}\niy = 603.8\nwx = 557.1\nzx = 628.4\nj = 20.12\n"
            )
        };
        let ok = super::parse(&row(8356.0)).unwrap();
        let p = ok.shapes[0].properties();
        assert!((p.flange_thickness.unwrap() - 0.0107).abs() < 1e-12);
        assert!((p.torsion_constant.unwrap() - 20.12e-8).abs() < 1e-14);
        assert!(super::parse(&row(9000.0)).is_err());
    }

    /// The VS rows are welded and their nominal mass (the number after the x, kg/m) matches
    /// the area at 7850 kg/m³ within 2 %.
    #[test]
    fn welded_series_is_consistent() {
        for d in super::designations_with(&["VS"]) {
            let p = super::lookup(d).unwrap();
            assert_eq!(p.fabrication, Fabrication::Welded);
            let nominal: f64 = d.split('x').nth(1).unwrap().parse().unwrap();
            let mass = p.area * 7850.0;
            assert!(((mass - nominal) / nominal).abs() < 0.02, "{d}: {mass}");
        }
    }

    #[test]
    fn plate_series_suggest_the_next_thickness() {
        for id in ["br", "us", "eu", "in"] {
            assert!(super::plate_series(id).is_some(), "{id}");
        }
        let br = super::plate_series("br").unwrap();
        assert_eq!(br.at_least(0.0113), Some(0.0125));
        assert!(br.contains(0.0125) && !br.contains(0.0113));
        assert_eq!(br.label(0.0125), "12.5");
        let us = super::plate_series("us").unwrap();
        assert_eq!(us.label(0.0127), "1/2\"");
        let bad = "format = 2\nkind = \"plate_series\"\nid = \"x\"\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\nthicknesses = [8.0, 6.3]\n";
        assert!(super::parse(bad).is_err());
    }
}
