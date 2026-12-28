//! Section catalogs and plate thickness series: the libraries of the environments served
//! (RFC 0014), the built-in ones embedded at build time and the user's read from their folders,
//! so official manufacturer tables are added as an environment, without rebuilding. Each file
//! states its source and status; the built-in tables are **illustrative** and must be replaced
//! by official data before real use.
//!
//! A designation (or a series id) means one thing: a library giving one that another
//! environment already gives with other values cannot be served ([`conflicts`]), and the
//! environment listing it is refused. Which designations a project may use is its
//! environment's business, not this module's.
//!
//! Format 1 rows give d, bf, tw and the properties. Format 2 (RFC 0003) adds the optional
//! columns `tf`, `r`, `t`, `lip`, `j` and `iw`, the file-level `fabrication` and `shape_class`, and
//! rows given by their dimensions alone (the properties are then computed, and checked against
//! the dimensions when both are given). A format 2 file with `kind = "plate_series"` lists the
//! commercial plate thicknesses of a region instead of shapes, and one with
//! `kind = "bolt_series"` its bolts and anchor rods: standard, fub and commercial diameters.

use core_bim::{
    Fabrication, ParametricSection, SectionProperties, ShapeClass, default_corner_radius,
};
use serde::{Deserialize, Serialize};

use crate::shape;

/// What a catalog file holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogKind {
    #[default]
    Shapes,
    PlateSeries,
    BoltSeries,
    /// Cladding panels: sandwich panels and profiled sheets for roofs and walls.
    PanelSeries,
    /// Detailing defaults of a bolt system (RFC 0010 §5): pitch, edge, gauges, clearances.
    Detailing,
    /// Reinforcing steel and welded mesh (RFC 0011): read by `concrete_domain::rebar`, passed
    /// over here.
    RebarSeries,
    MeshSeries,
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
    /// Geometric family of the shapes (format 2): i (default), rhs, chs, channel or
    /// lipped_channel. The last two are cold-formed (RFC 0020) and their rows give `d`, `bf`, `t`
    /// and `lip`; the inner corner radius `r` follows NBR 6355 when it is omitted.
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
    /// Plate series: thicknesses in mm, ascending (filled from the plates once parsed; older
    /// files give only this list).
    #[serde(default)]
    pub thicknesses: Vec<f64>,
    /// Plate series (older files): optional display names, one per thickness (`1/2"`).
    #[serde(default)]
    pub labels: Vec<String>,
    /// Plate series: how the region names a plate ("CH" in Brazil); "PL" when omitted.
    #[serde(default)]
    pub prefix: String,
    /// Plate series: supplied widths and lengths (mm) and grades of every plate that does not
    /// give its own.
    #[serde(default)]
    pub widths: Vec<f64>,
    #[serde(default)]
    pub lengths: Vec<f64>,
    #[serde(default)]
    pub grades: Vec<String>,
    /// Plate series: the structural plates, thinnest first.
    #[serde(default, rename = "plate")]
    pub plates: Vec<Plate>,
    /// Bolt series: the bolts and anchor rods of the region.
    #[serde(default, rename = "bolt")]
    pub bolts: Vec<BoltGrade>,
    /// Bolt series: the head, nut and washer sizes of a kind of assembly, for grades that do
    /// not give their own (`[[assembly]]`).
    #[serde(default, rename = "assembly", skip_serializing_if = "Vec::is_empty")]
    pub assemblies: Vec<crate::fasteners::AssemblyTable>,
    /// Panel series: the cladding panels sold in the region.
    #[serde(default, rename = "panel")]
    pub panels: Vec<Panel>,
    /// Detailing table: the defaults per bolt diameter.
    #[serde(default, rename = "size", skip_serializing_if = "Vec::is_empty")]
    pub detail_sizes: Vec<crate::detailing::DetailSize>,
    /// Detailing table: angle gauges.
    #[serde(default, rename = "angle", skip_serializing_if = "Vec::is_empty")]
    pub angles: Vec<crate::detailing::AngleGauge>,
    /// Detailing table: clearances and placement rules.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rules: Option<crate::detailing::DetailRules>,
    /// From an environment of the user layer, not a built-in one.
    #[serde(skip)]
    pub user: bool,
    /// Name of the plugin package it comes from (RFC 0009).
    #[serde(skip)]
    pub plugin: Option<String>,
}

/// A bolt or anchor rod of a bolt series: its standard (or property class), strength and
/// commercial diameters.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct BoltGrade {
    /// What the model stores in `bolt.standard`: "ASTM A325", "ISO 4014 8.8".
    pub standard: String,
    /// Shorter names found inside free-text standards ("A325", "8.8"), so files written before
    /// the catalog keep their strength.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// Ultimate tensile strength (MPa).
    pub fub: f64,
    /// An anchor rod (base plates) rather than a structural bolt.
    #[serde(default)]
    pub anchor: bool,
    /// Nominal diameters in mm, ascending.
    pub diameters: Vec<f64>,
    /// Optional display names, one per diameter ("M20", `3/4"`).
    #[serde(default)]
    pub labels: Vec<String>,
    /// The head its standard prescribes (hexagon when the file does not say).
    #[serde(default)]
    pub head: HeadShape,
    /// Inch or metric (RFC 0010); from the diameters when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system: Option<crate::fasteners::BoltSystem>,
    /// The washers it is bought with; one under the nut for heavy hex bolts when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub washers: Option<crate::fasteners::Washers>,
    /// Commercial lengths (mm); by the system when omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lengths: Option<crate::fasteners::Lengths>,
    /// Head, nut, washer and thread sizes per diameter (`[[bolt.size]]`, mm); the built-in
    /// tables of [`crate::fasteners`] when omitted.
    #[serde(default, rename = "size", skip_serializing_if = "Vec::is_empty")]
    pub sizes: Vec<crate::fasteners::SizeRow>,
}

/// The head of a bolt, as its standard prescribes. The nut is always hexagonal: a heavy hex nut
/// (ASTM A563 DH, EN 14399-3) with a heavy hex bolt, a regular one (ISO 4032) otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadShape {
    /// Regular hexagon head: ISO 4014/4016/4017, ASTM A307.
    #[default]
    Hex,
    /// Heavy hexagon head of preloadable structural bolts: ASTM A325/A490 (F3125), EN 14399.
    HeavyHex,
    /// Cylindrical socket head (cap screw): ISO 4762, ASTM A574.
    Socket,
}

/// The sizes of a fastener of nominal diameter `d` (m): head and nut across flats (or the
/// socket head's diameter), head height and nut height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FastenerSizes {
    pub head_width: f64,
    pub head_height: f64,
    pub nut_width: f64,
    pub nut_height: f64,
}

impl HeadShape {
    /// Nominal sizes from the standards' tables, as proportions of `d`: ISO 4014 / 4032
    /// (s ≈ 1.5d, k ≈ 0.65d, m ≈ 0.85d), ASTM A325 / A563 heavy hex (F = 1.5d + 1/8",
    /// H ≈ 5/8 d, nut ≈ d), ISO 4762 (dk = 1.5d, k = d).
    pub fn sizes(self, d: f64) -> FastenerSizes {
        match self {
            HeadShape::Hex => FastenerSizes {
                head_width: 1.5 * d,
                head_height: 0.65 * d,
                nut_width: 1.5 * d,
                nut_height: 0.85 * d,
            },
            HeadShape::HeavyHex => FastenerSizes {
                head_width: 1.5 * d + 0.003175,
                head_height: 0.625 * d,
                nut_width: 1.5 * d + 0.003175,
                nut_height: 0.98 * d,
            },
            HeadShape::Socket => FastenerSizes {
                head_width: 1.5 * d,
                head_height: d,
                nut_width: 1.5 * d,
                nut_height: 0.85 * d,
            },
        }
    }

    /// The head of a bolt standard from the catalog (hexagon when it is unknown).
    pub fn of(standard: &str) -> HeadShape {
        bolt_grade(standard).map(|g| g.head).unwrap_or_default()
    }
}

/// Two bolt diameters closer than this (m) are the same diameter: inch sizes are often written
/// in round mm (3/4" = 19.05 as 19).
pub const BOLT_TOLERANCE: f64 = 0.1e-3;

impl BoltGrade {
    /// Ultimate tensile strength (Pa).
    pub fn fub_pa(&self) -> f64 {
        self.fub * 1e6
    }
    /// Diameters in m, ascending.
    pub fn diameters(&self) -> Vec<f64> {
        self.diameters.iter().map(|d| d * 1e-3).collect()
    }
    /// Whether `d` (m) is one of the commercial diameters.
    pub fn contains(&self, d: f64) -> bool {
        self.diameters()
            .iter()
            .any(|s| (s - d).abs() <= BOLT_TOLERANCE)
    }
    /// The commercial diameter closest to `d` (m).
    pub fn nearest(&self, d: f64) -> Option<f64> {
        self.diameters()
            .into_iter()
            .min_by(|a, b| (a - d).abs().total_cmp(&(b - d).abs()))
    }
    /// Display name of a diameter (m): the label when there is one ("M20"), else "Ø20 mm".
    pub fn label(&self, d: f64) -> String {
        self.diameters()
            .iter()
            .position(|s| (s - d).abs() <= BOLT_TOLERANCE)
            .and_then(|i| self.labels.get(i).cloned())
            .unwrap_or_else(|| format!("Ø{} mm", mm_text(d)))
    }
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
    /// Root radius (rolled I) or inner corner radius (cold-formed channels).
    #[serde(default)]
    pub r: Option<f64>,
    /// Wall thickness (hollow and cold-formed sections).
    #[serde(default)]
    pub t: Option<f64>,
    /// Lip depth, out to out (lipped channels).
    #[serde(default)]
    pub lip: Option<f64>,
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
    props: Option<SectionProperties>,
    /// The section of a cold-formed row, filled in by [`parse`].
    #[serde(skip)]
    cold_formed: Option<ParametricSection>,
}

impl Shape {
    /// The properties of the row; `None` for a cold-formed one, which has only its dimensions
    /// here ([`Shape::cold_formed`]). `environment::section` serves both.
    pub fn properties(&self) -> Option<SectionProperties> {
        self.props
    }

    /// The section of a cold-formed row (RFC 0020).
    pub fn cold_formed(&self) -> Option<ParametricSection> {
        self.cold_formed
    }

    /// Reads a row of cold-formed channels: its dimensions, and nothing else, must describe a
    /// real section.
    fn read_cold_formed(&self, file: &CatalogFile) -> Result<ParametricSection, String> {
        let name = &self.designation;
        if file.fabrication != Fabrication::ColdFormed {
            return Err(format!(
                "{name}: channels need fabrication = \"cold_formed\""
            ));
        }
        let others = [
            self.tw, self.tf, self.area, self.ix, self.iy, self.wx, self.zx, self.j, self.iw,
        ];
        if others.iter().any(Option::is_some) || file.flange_slope != 0.0 {
            return Err(format!(
                "{name}: channels are given by d, bf, lip, t and r alone"
            ));
        }
        let mm = |v: f64| v * 1e-3;
        let (Some(b), Some(t)) = (self.bf, self.t) else {
            return Err(format!("{name}: bf or t is missing"));
        };
        let (h, b, t) = (mm(self.d), mm(b), mm(t));
        let r = self.r.map_or_else(|| default_corner_radius(t), mm);
        let section = match (file.shape_class, self.lip) {
            (ShapeClass::LippedChannel, Some(lip)) => ParametricSection::LippedChannel {
                h,
                b,
                d: mm(lip),
                t,
                r,
            },
            (ShapeClass::LippedChannel, None) => return Err(format!("{name}: lip is missing")),
            (_, None) => ParametricSection::Channel { h, b, t, r },
            (_, Some(_)) => return Err(format!("{name}: a plain channel has no lip")),
        }
        .normalized();
        section.validate().map_err(|e| format!("{name}: {e}"))?;
        Ok(section)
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
            self.lip,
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
        if matches!(
            file.shape_class,
            ShapeClass::Channel | ShapeClass::LippedChannel
        ) {
            self.cold_formed = Some(self.read_cold_formed(file)?);
            return Ok(());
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
            ShapeClass::Channel | ShapeClass::LippedChannel | ShapeClass::Solid => {
                return Err(format!("{name}: solid shapes are not catalogued"));
            }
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
                    channel: None,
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
        self.props = Some(p);
        Ok(())
    }
}

/// A structural plate of the region's catalog (chapa grossa), with its physical parameters.
/// Plates are not shapes: a base plate or an anchor plate is cut from one to its own size.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Plate {
    /// Commercial name: "CH 25", `PL 1/2"`.
    pub designation: String,
    /// Nominal thickness (mm).
    pub t: f64,
    /// Mass per area (kg/m²); 7.85·t when omitted, checked against it when given.
    #[serde(default)]
    pub mass: f64,
    /// Thickness tolerance below and above the nominal (mm): [−0.6, 1.3].
    #[serde(default)]
    pub tolerance: Option<[f64; 2]>,
    /// Supplied widths and lengths (mm); the series' when omitted.
    #[serde(default)]
    pub widths: Vec<f64>,
    #[serde(default)]
    pub lengths: Vec<f64>,
    /// Steel grades it is supplied in; the series' when omitted.
    #[serde(default)]
    pub grades: Vec<String>,
}

impl Plate {
    /// Nominal thickness (m).
    pub fn thickness(&self) -> f64 {
        self.t * 1e-3
    }
    /// Mass per area (kg/m²).
    pub fn mass_per_m2(&self) -> f64 {
        self.mass
    }
    /// Whether it is supplied in `grade` (spaces and case aside).
    pub fn supplied_in(&self, grade: &str) -> bool {
        let key = normalize(grade);
        self.grades.iter().any(|g| normalize(g) == key)
    }
    /// The largest sheet it comes in (mm), width × length.
    pub fn largest_sheet(&self) -> Option<(f64, f64)> {
        let w = self
            .widths
            .iter()
            .cloned()
            .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))?;
        let l = self
            .lengths
            .iter()
            .cloned()
            .fold(None, |m: Option<f64>, v| Some(m.map_or(v, |m| m.max(v))))?;
        Some((w, l))
    }
}

/// The structural plates of a region (RFC 0003).
#[derive(Debug, Clone, Copy)]
pub struct PlateSeries {
    file: &'static CatalogFile,
}

/// Two plate thicknesses closer than this (m) are the same thickness.
pub const PLATE_TOLERANCE: f64 = 0.05e-3;

impl PlateSeries {
    /// The plates, thinnest first.
    pub fn plates(&self) -> &'static [Plate] {
        &self.file.plates
    }
    /// The plate of thickness `t` (m).
    pub fn plate(&self, t: f64) -> Option<&'static Plate> {
        self.plates()
            .iter()
            .find(|p| (p.thickness() - t).abs() <= PLATE_TOLERANCE)
    }
    /// A plate by its designation ("CH 25", "ch25", `1/2"` without the prefix).
    pub fn find(&self, designation: &str) -> Option<&'static Plate> {
        let key = normalize(designation);
        let bare = |p: &Plate| {
            normalize(
                p.designation
                    .strip_prefix(self.prefix())
                    .unwrap_or(&p.designation),
            )
        };
        self.plates()
            .iter()
            .find(|p| normalize(&p.designation) == key || bare(p) == key)
    }
    /// The name of a thickness (m): its plate's designation, else the prefix and the mm.
    pub fn name_of(&self, t: f64) -> String {
        self.plate(t)
            .map(|p| p.designation.clone())
            .unwrap_or_else(|| format!("{} {}", self.prefix(), mm_text(t)))
    }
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
        self.plates().iter().map(Plate::thickness).collect()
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
    /// How the region names plates: "CH" (chapa) in Brazil, "PL" elsewhere.
    pub fn prefix(&self) -> &'static str {
        if self.file.prefix.is_empty() {
            "PL"
        } else {
            &self.file.prefix
        }
    }
}

/// The bolts and anchor rods of a region.
#[derive(Debug, Clone, Copy)]
pub struct BoltSeries {
    file: &'static CatalogFile,
}

impl BoltSeries {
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
    pub fn grades(&self) -> &'static [BoltGrade] {
        &self.file.bolts
    }
    /// Structural bolts (not anchor rods).
    pub fn bolts(&self) -> impl Iterator<Item = &'static BoltGrade> {
        self.grades().iter().filter(|g| !g.anchor)
    }
    /// Anchor rods.
    pub fn anchors(&self) -> impl Iterator<Item = &'static BoltGrade> {
        self.grades().iter().filter(|g| g.anchor)
    }
    /// The series' entry for a standard, by its exact name (spaces and case aside).
    pub fn grade(&self, standard: &str) -> Option<&'static BoltGrade> {
        let key = normalize(standard);
        self.grades().iter().find(|g| normalize(&g.standard) == key)
    }
}

/// A thickness (m) in mm without trailing zeros: "12.5", "16".
pub fn mm_text(t: f64) -> String {
    let s = format!("{:.2}", t * 1000.0);
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// The steel libraries of the environments served (RFC 0014): shapes, plates, bolts, panels
/// and detailing tables.
fn built_in() -> Vec<&'static str> {
    environment_files::library_texts_of(&[
        "shapes",
        "plate_series",
        "bolt_series",
        "panel_series",
        "detailing",
    ])
}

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
            if c.format < 2 || c.id.is_empty() {
                return Err("a plate series needs format 2 and an id".into());
            }
            let prefix = if c.prefix.is_empty() { "PL" } else { &c.prefix };
            match (c.plates.is_empty(), c.thicknesses.is_empty()) {
                (true, true) => {
                    return Err(format!("{}: a plate series needs plates", c.id));
                }
                (false, false) => {
                    return Err(format!(
                        "{}: give the plates or a thickness list, not both",
                        c.id
                    ));
                }
                // an older file: one plate per listed thickness, named by its label
                (true, false) => {
                    if !c.labels.is_empty() && c.labels.len() != c.thicknesses.len() {
                        return Err(format!("{}: one label per thickness", c.id));
                    }
                    c.plates = c
                        .thicknesses
                        .iter()
                        .enumerate()
                        .map(|(i, t)| Plate {
                            designation: format!(
                                "{prefix} {}",
                                c.labels
                                    .get(i)
                                    .cloned()
                                    .unwrap_or_else(|| mm_text(t * 1e-3))
                            ),
                            t: *t,
                            mass: 0.0,
                            tolerance: None,
                            widths: vec![],
                            lengths: vec![],
                            grades: vec![],
                        })
                        .collect();
                }
                (false, true) => {}
            }
            let (widths, lengths, grades) = (c.widths.clone(), c.lengths.clone(), c.grades.clone());
            for p in &mut c.plates {
                let who = format!("{} {}", c.id, p.designation);
                if p.designation.trim().is_empty() || !p.t.is_finite() || p.t <= 0.0 {
                    return Err(format!("{who}: needs a designation and a positive t (mm)"));
                }
                // steel at 7850 kg/m³: 7.85 kg/m² per mm
                let nominal = 7.85 * p.t;
                if p.mass == 0.0 {
                    p.mass = nominal;
                } else if !p.mass.is_finite() || (p.mass - nominal).abs() > 0.02 * nominal {
                    return Err(format!(
                        "{who}: mass {} kg/m² disagrees with t = {} mm ({nominal:.1})",
                        p.mass, p.t
                    ));
                }
                if p.tolerance.is_some_and(|[lo, hi]| lo > 0.0 || hi < 0.0) {
                    return Err(format!("{who}: tolerance is [below ≤ 0, above ≥ 0] (mm)"));
                }
                for (own, default) in [(&mut p.widths, &widths), (&mut p.lengths, &lengths)] {
                    if own.is_empty() {
                        own.clone_from(default);
                    }
                    if own.iter().any(|v| !v.is_finite() || *v <= 0.0) {
                        return Err(format!("{who}: sizes must be positive (mm)"));
                    }
                }
                if p.grades.is_empty() {
                    p.grades.clone_from(&grades);
                }
            }
            if c.plates.windows(2).any(|w| w[1].t <= w[0].t) {
                return Err(format!("{}: plates must be thinnest first", c.id));
            }
            c.thicknesses = c.plates.iter().map(|p| p.t).collect();
        }
        CatalogKind::PanelSeries => {
            if c.format < 2 || c.id.is_empty() || c.panels.is_empty() {
                return Err("a panel series needs format 2, an id and panels".into());
            }
            for p in &c.panels {
                let who = format!("{} {}", c.id, p.designation);
                let pos = |v: f64| v.is_finite() && v > 0.0;
                if p.designation.trim().is_empty() || p.manufacturer.trim().is_empty() {
                    return Err(format!("{who}: needs a designation and a manufacturer"));
                }
                if !(pos(p.t) && pos(p.mass) && pos(p.width)) || p.u.is_some_and(|u| !pos(u)) {
                    return Err(format!("{who}: t, mass, width (and u) must be positive"));
                }
            }
            let mut names: Vec<String> =
                c.panels.iter().map(|p| normalize(&p.designation)).collect();
            names.sort();
            if names.windows(2).any(|w| w[0] == w[1]) {
                return Err(format!("{}: panel designations must be unique", c.id));
            }
        }
        CatalogKind::Detailing => crate::detailing::validate(&c)?,
        CatalogKind::RebarSeries | CatalogKind::MeshSeries => {}
        CatalogKind::BoltSeries => {
            if c.format < 2 || c.id.is_empty() || c.bolts.is_empty() {
                return Err("a bolt series needs format 2, an id and bolts".into());
            }
            for b in &c.bolts {
                let who = format!("{} {}", c.id, b.standard);
                if b.standard.trim().is_empty() || !b.fub.is_finite() || b.fub <= 0.0 {
                    return Err(format!("{who}: needs a standard and a positive fub (MPa)"));
                }
                if b.diameters.is_empty()
                    || b.diameters.iter().any(|d| !d.is_finite() || *d <= 0.0)
                    || b.diameters.windows(2).any(|w| w[1] <= w[0])
                {
                    return Err(format!("{who}: diameters must be positive and ascending"));
                }
                if !b.labels.is_empty() && b.labels.len() != b.diameters.len() {
                    return Err(format!("{who}: one label per diameter"));
                }
            }
        }
    }
    Ok(c)
}

static ALL: environment_files::Served<(Vec<CatalogFile>, Vec<u64>)> =
    environment_files::Served::new();

/// Every loaded catalog: the libraries of the environments served (those that plugins add to
/// an environment included, RFC 0014 phase 7) and of the environments adopted from projects.
pub fn catalogs() -> &'static [CatalogFile] {
    &loaded().0
}

/// Fingerprints ([`environment_files::fingerprint`]) of the libraries that cannot be served:
/// unreadable, or giving a designation or series id that another environment's library already
/// gives with other values. An environment listing one is refused (`ENV_CONFLICT`).
pub fn conflicts() -> &'static [u64] {
    &loaded().1
}

/// Whether two files disagree on a shape or a series they both give.
fn disagree(a: &CatalogFile, b: &CatalogFile) -> bool {
    fn json<T: Serialize>(v: &T) -> serde_json::Value {
        serde_json::to_value(v).unwrap_or_default()
    }
    if a.kind != CatalogKind::Shapes || b.kind != CatalogKind::Shapes {
        return a.kind == b.kind && a.id == b.id && json(a) != json(b);
    }
    a.shapes.iter().any(|x| {
        b.shapes
            .iter()
            .any(|y| normalize(&x.designation) == normalize(&y.designation) && json(x) != json(y))
    })
}

fn loaded() -> &'static (Vec<CatalogFile>, Vec<u64>) {
    ALL.get(|| {
        let mut out: Vec<CatalogFile> = vec![];
        let mut conflicts = vec![];
        for text in built_in() {
            let c = match parse(text) {
                Ok(mut c) => {
                    c.user = !environment_files::is_builtin_text(text);
                    c
                }
                Err(e) => {
                    eprintln!("catalog '{}': {e}", environment_files::fingerprint(text));
                    conflicts.push(environment_files::fingerprint(text));
                    continue;
                }
            };
            if out.iter().any(|o| disagree(o, &c)) {
                conflicts.push(environment_files::fingerprint(text));
            } else {
                out.push(c);
            }
        }
        (out, conflicts)
    })
}

/// The comparison key of a designation: "W 310 × 38,7" and "w310x38.7" are one.
pub fn designation_key(s: &str) -> String {
    normalize(s)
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

/// The properties of a catalog shape. It is `None` also for a cold-formed one
/// ([`Shape::properties`]): use [`contains`] to know whether the catalogs have a designation.
pub fn lookup(designation: &str) -> Option<SectionProperties> {
    find(designation).and_then(|(_, s)| s.properties())
}

/// Whether some catalog has this designation.
pub fn contains(designation: &str) -> bool {
    find(designation).is_some()
}

/// The root radius of a rolled shape (m), when its table gives one.
pub fn root_radius(designation: &str) -> Option<f64> {
    find(designation).and_then(|(_, s)| s.r).map(|r| r * 1e-3)
}

/// Source and status of the table a shape comes from.
pub fn provenance(designation: &str) -> Option<(&'static str, &'static str)> {
    find(designation).map(|(c, _)| (c.source.as_str(), c.status.as_str()))
}

/// Every shape of the loaded catalogs with the file it comes from, in load order; a designation
/// given by several files appears once, from the last one (the one `lookup` uses).
pub fn shapes() -> Vec<(&'static CatalogFile, &'static Shape)> {
    let mut out: Vec<(&'static CatalogFile, &'static Shape)> = vec![];
    for c in catalogs() {
        for s in &c.shapes {
            let key = normalize(&s.designation);
            match out
                .iter()
                .position(|(_, o)| normalize(&o.designation) == key)
            {
                Some(i) => out[i] = (c, s),
                None => out.push((c, s)),
            }
        }
    }
    out
}

/// The series a designation belongs to: its leading letters ("W", "HP", "CVS", "IPE").
pub fn series_of(designation: &str) -> String {
    designation
        .trim()
        .chars()
        .take_while(|c| c.is_ascii_alphabetic())
        .collect::<String>()
        .to_ascii_uppercase()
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
/// regional lists: "I" takes I127x14.8 but not IPE200 or ISMB300, and "U" takes "U 150x50x3" but
/// not "Ue 200x75x25x2.65".
pub fn designations_with(prefixes: &[&str]) -> Vec<&'static str> {
    designations()
        .into_iter()
        .filter(|d| {
            prefixes.iter().any(|p| {
                d.strip_prefix(p)
                    .is_some_and(|rest| rest.trim_start().starts_with(|c: char| c.is_ascii_digit()))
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

/// Where a cladding panel goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelUse {
    Roof,
    Wall,
}

/// The insulating core of a sandwich panel (`none` for a single-skin profiled sheet).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PanelCore {
    None,
    Eps,
    Pir,
    Pur,
    RockWool,
}

/// A cladding panel of a panel series: a sandwich panel (two steel faces around an insulating
/// core) or a single-skin profiled sheet, for a roof or a wall. The manufacturer is a field of
/// the row, so a region's series lists the products of several of them.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Panel {
    /// Unique name in the series: "TS-EPS-30".
    pub designation: String,
    pub manufacturer: String,
    /// The manufacturer's product line.
    #[serde(default)]
    pub product: String,
    #[serde(rename = "use")]
    pub usage: PanelUse,
    pub core: PanelCore,
    /// Overall thickness (mm).
    pub t: f64,
    /// Mass per area (kg/m²).
    pub mass: f64,
    /// Cover width of one panel (mm).
    pub width: f64,
    /// Thermal transmittance (W/m²·K), when the table gives it.
    #[serde(default)]
    pub u: Option<f64>,
}

impl Panel {
    /// Overall thickness (m).
    pub fn thickness(&self) -> f64 {
        self.t * 1e-3
    }
    /// Weight per area (Pa), at g = 9.80665 m/s².
    pub fn weight(&self) -> f64 {
        self.mass * 9.80665
    }
}

/// The cladding panels of a region.
#[derive(Debug, Clone, Copy)]
pub struct PanelSeries {
    file: &'static CatalogFile,
}

impl PanelSeries {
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
    pub fn panels(&self) -> &'static [Panel] {
        &self.file.panels
    }
    /// A panel by its designation (spaces and case aside).
    pub fn find(&self, designation: &str) -> Option<&'static Panel> {
        let key = normalize(designation);
        self.panels()
            .iter()
            .find(|p| normalize(&p.designation) == key)
    }
}

/// The panel series with this id (the last loaded wins).
pub fn panel_series(id: &str) -> Option<PanelSeries> {
    catalogs()
        .iter()
        .rev()
        .find(|c| c.kind == CatalogKind::PanelSeries && c.id == id)
        .map(|file| PanelSeries { file })
}

/// A panel by its designation, from any series (the last loaded wins).
pub fn panel(designation: &str) -> Option<&'static Panel> {
    let key = normalize(designation);
    catalogs()
        .iter()
        .rev()
        .filter(|c| c.kind == CatalogKind::PanelSeries)
        .flat_map(|c| c.panels.iter())
        .find(|p| normalize(&p.designation) == key)
}

/// The bolt series with this id (the last loaded wins).
pub fn bolt_series(id: &str) -> Option<BoltSeries> {
    catalogs()
        .iter()
        .rev()
        .find(|c| c.kind == CatalogKind::BoltSeries && c.id == id)
        .map(|file| BoltSeries { file })
}

/// Ids of every loaded bolt series, in load order.
pub fn bolt_series_ids() -> Vec<&'static str> {
    let mut v: Vec<&'static str> = vec![];
    for c in catalogs() {
        if c.kind == CatalogKind::BoltSeries && !v.contains(&c.id.as_str()) {
            v.push(c.id.as_str());
        }
    }
    v
}

/// The catalog entry of a bolt standard, from any series: the exact name first ("ASTM A325"),
/// then the longest alias found inside it ("A325 bolts" → A325, "F1554 Gr55" → Gr55, not Gr36).
/// The last loaded series wins, so a plugin's can correct a strength.
pub fn bolt_grade(standard: &str) -> Option<&'static BoltGrade> {
    let key = normalize(standard);
    let all = || {
        catalogs()
            .iter()
            .rev()
            .filter(|c| c.kind == CatalogKind::BoltSeries)
            .flat_map(|c| c.bolts.iter())
    };
    all().find(|g| normalize(&g.standard) == key).or_else(|| {
        all()
            .filter_map(|g| {
                g.aliases
                    .iter()
                    .map(|a| normalize(a))
                    .filter(|a| !a.is_empty() && key.contains(a.as_str()))
                    .map(|a| a.len())
                    .max()
                    .map(|n| (n, g))
            })
            // longest alias wins; among equals, the first found (the last loaded)
            .fold(
                None,
                |best: Option<(usize, &BoltGrade)>, (n, g)| match best {
                    Some((m, _)) if m >= n => best,
                    _ => Some((n, g)),
                },
            )
            .map(|(_, g)| g)
    })
}

#[cfg(test)]
mod tests {
    use core_bim::Fabrication;

    #[test]
    fn each_standard_has_its_head() {
        use super::HeadShape::*;
        assert_eq!(super::HeadShape::of("ASTM A325"), HeavyHex);
        assert_eq!(super::HeadShape::of("F1554 Gr36"), HeavyHex);
        assert_eq!(super::HeadShape::of("ISO 4014 8.8"), Hex);
        assert_eq!(super::HeadShape::of("ISO 4762 8.8"), Socket);
        assert_eq!(super::HeadShape::of("unknown"), Hex);
        // ASTM A325 3/4": heavy hex 1 1/4" across flats, nut about as high as d
        let z = HeavyHex.sizes(0.01905);
        assert!((z.head_width - 0.03175).abs() < 1e-6);
        assert!(z.nut_height > 0.95 * 0.01905);
    }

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
            assert!(
                !c.shapes.is_empty()
                    || !c.thicknesses.is_empty()
                    || !c.bolts.is_empty()
                    || !c.panels.is_empty()
                    || !c.detail_sizes.is_empty()
            );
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

    /// RFC 0020: the commercial channels of NBR 6355 are given by their dimensions, and a row
    /// that is not a real cold-formed section is refused.
    #[test]
    fn cold_formed_channels_come_from_their_dimensions() {
        let count = |series: &str| super::designations_with(&[series]).len();
        assert_eq!((count("U"), count("Ue")), (126, 85));
        for d in ["Ue 200x75x25x2.65", "ue200x75x25x2,65", "U 150x50x3"] {
            let (file, row) = super::entry(d).unwrap();
            assert_eq!(file.fabrication, Fabrication::ColdFormed);
            assert_eq!(row.cold_formed(), core_bim::ParametricSection::parse(d));
            // its properties are not this crate's
            assert!(super::contains(d) && super::lookup(d).is_none(), "{d}");
        }
        assert_eq!(super::series_of("Ue 200x75x25x2.65"), "UE");
        let file = |rows: &str| {
            super::parse(&format!(
                "format = 2\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\nfabrication = \"cold_formed\"\nshape_class = \"lipped_channel\"\n[[shape]]\ndesignation = \"Ue 1\"\n{rows}"
            ))
        };
        assert!(file("d = 200\nbf = 75\nlip = 25\nt = 2.65\n").is_ok());
        assert!(file("d = 200\nbf = 75\nt = 2.65\n").is_err());
        assert!(file("d = 200\nbf = 75\nlip = 4\nt = 2.65\n").is_err());
        assert!(file("d = 200\nbf = 75\nlip = 25\nt = 2.65\narea = 10.14\n").is_err());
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
        let p = ok.shapes[0].properties().unwrap();
        assert!((p.flange_thickness.unwrap() - 0.0107).abs() < 1e-12);
        assert!((p.torsion_constant.unwrap() - 20.12e-8).abs() < 1e-14);
        assert!(super::parse(&row(9000.0)).is_err());
    }

    /// The profile tree lists every designation once, with the table it comes from, and
    /// groups it by its series.
    #[test]
    fn shapes_are_listed_once_with_their_series() {
        let all = super::shapes();
        let mut seen = std::collections::HashSet::new();
        for (_, s) in &all {
            assert!(
                seen.insert(super::normalize(&s.designation)),
                "{}",
                s.designation
            );
        }
        let (c, _) = all
            .iter()
            .find(|(_, s)| s.designation == "HP310x79")
            .unwrap();
        assert!(c.status == "official" && !c.user);
        assert_eq!(super::series_of("HP310x79"), "HP");
        assert_eq!(super::series_of("cvs 300x47"), "CVS");
        assert_eq!(super::series_of("IPE300"), "IPE");
    }

    /// Every plate of the catalogs has its physical parameters: mass from the thickness, the
    /// series' sizes and grades unless its own, and grades that exist; plates are found by
    /// designation or bare size.
    #[test]
    fn plates_carry_their_physical_parameters() {
        for id in ["br", "us", "eu", "in"] {
            let s = super::plate_series(id).unwrap();
            assert!(!s.plates().is_empty(), "{id}");
            for p in s.plates() {
                assert!(
                    (p.mass_per_m2() - 7.85 * p.t).abs() < 1e-9,
                    "{}",
                    p.designation
                );
                assert!(p.tolerance.is_some(), "{}", p.designation);
                assert!(p.largest_sheet().is_some(), "{}", p.designation);
                assert!(!p.grades.is_empty(), "{}", p.designation);
                for g in &p.grades {
                    assert!(crate::material::grade(g).is_some(), "{} {g}", p.designation);
                }
            }
        }
        let br = super::plate_series("br").unwrap();
        let ch25 = br.find("ch25").unwrap();
        assert_eq!(ch25.designation, "CH 25");
        assert_eq!(br.find("25").unwrap().designation, "CH 25");
        assert!(ch25.supplied_in("a572-50") && !ch25.supplied_in("S355"));
        assert_eq!(ch25.largest_sheet(), Some((3000.0, 12000.0)));
        let us = super::plate_series("us").unwrap();
        assert_eq!(us.find("1/2\"").unwrap().designation, "PL 1/2\"");
        assert_eq!(us.name_of(0.0127), "PL 1/2\"");
        assert_eq!(us.name_of(0.013), "PL 13");
        // a mass that disagrees with the thickness is refused
        let bad = "format = 2\nkind = \"plate_series\"\nid = \"x\"\nname = \"x\"\nsource = \"y\"\n\
                   status = \"official\"\n[[plate]]\ndesignation = \"CH 10\"\nt = 10\nmass = 90\n";
        assert!(super::parse(bad).is_err());
    }

    /// Each region has bolts and anchor rods; diameters snap to the commercial ones and keep
    /// their names; a malformed series is refused.
    #[test]
    fn bolt_series_list_the_regions_bolts() {
        for id in ["br", "us", "eu", "in"] {
            let s = super::bolt_series(id).unwrap_or_else(|| panic!("{id}"));
            assert!(s.bolts().next().is_some(), "{id} has no bolts");
            assert!(s.anchors().next().is_some(), "{id} has no anchor rods");
        }
        let br = super::bolt_series("br").unwrap();
        let a325 = br.grade("astm  a325").unwrap();
        // inch sizes as A325, metric sizes as A325M (RFC 0010 §1)
        assert!(a325.contains(0.01905) && !a325.contains(0.020));
        let a325m = br.grade("ASTM A325M").unwrap();
        assert!(a325m.contains(0.020));
        assert_eq!(a325m.label(0.020), "M20");
        assert_eq!(a325.label(0.01905), "3/4\"");
        assert_eq!(a325.label(0.018), "Ø18 mm");
        let us = super::bolt_series("us")
            .unwrap()
            .grade("ASTM A325")
            .unwrap();
        assert!(!us.contains(0.020));
        assert!((us.nearest(0.020).unwrap() - 0.01905).abs() < 1e-9);
        let bad = "format = 2\nkind = \"bolt_series\"\nid = \"x\"\nname = \"x\"\nsource = \"y\"\n\
                   status = \"official\"\n[[bolt]]\nstandard = \"A\"\nfub = 400\n\
                   diameters = [20.0, 16.0]\n";
        assert!(super::parse(bad).is_err());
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
        assert_eq!(br.name_of(0.0125), "CH 12.5");
        let us = super::plate_series("us").unwrap();
        assert_eq!(us.name_of(0.0127), "PL 1/2\"");
        let bad = "format = 2\nkind = \"plate_series\"\nid = \"x\"\nname = \"x\"\nsource = \"y\"\nstatus = \"official\"\nthicknesses = [8.0, 6.3]\n";
        assert!(super::parse(bad).is_err());
    }
}
