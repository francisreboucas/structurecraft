//! Environments (RFC 0014): what a standard gives as data, kept as a folder of readable TOML
//! files instead of constants in the code.
//!
//! An environment is a folder with an `environment.toml` that names its libraries (the section,
//! plate, bolt, panel, rebar, mesh and detailing tables, in the catalog formats of
//! `steel_domain::catalog` and `concrete_domain::{rebar, mesh}`), the design code modules it uses
//! and its regional choices (units, materials, marks, hole table). This crate reads a folder,
//! **admits** it (every reference contained in the folder, every referenced file present and of
//! the kind its slot expects, no unknown key, no binary or oversized file) and serves the
//! environments built into the executable from the repository's `environments/` folder.
//!
//! What a check computes stays in the code: an environment only names the modules by id.

pub mod title_block;

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::Deserialize;

mod embedded {
    include!(concat!(env!("OUT_DIR"), "/embedded.rs"));
}

/// The `format` of `environment.toml` this build reads.
pub const FORMAT: u32 = 1;
/// The file every environment folder has.
pub const MANIFEST: &str = "environment.toml";
/// Largest file admitted (bytes).
pub const MAX_FILE: u64 = 4 * 1024 * 1024;
/// Most libraries one environment may list.
pub const MAX_LIBRARIES: usize = 64;

/// Why an environment, or one of its files, is not admitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    /// `ENV_INVALID`, `ENV_PATH`, `ENV_FORMAT`, `ENV_UNKNOWN`, `ENV_CONFLICT`.
    pub code: &'static str,
    /// The file the refusal is about (empty for the folder itself).
    pub file: String,
    pub message: String,
}

impl Refusal {
    fn new(code: &'static str, file: &str, message: impl Into<String>) -> Self {
        Self {
            code,
            file: file.to_string(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.file.is_empty() {
            write!(f, "{}: {}", self.code, self.message)
        } else {
            write!(f, "{}: {}: {}", self.code, self.file, self.message)
        }
    }
}

/// Where an environment comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Origin {
    /// Built into the executable (read-only).
    BuiltIn,
    /// Read from a folder.
    Folder(PathBuf),
    /// Shipped by a plugin package (RFC 0009): its id and the folder.
    Plugin(String, PathBuf),
    /// Carried by a project (its snapshot, RFC 0014 §4), served while the project is open.
    Snapshot,
}

/// Title and description in another language.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Translation {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub description: String,
}

/// The design code modules the environment uses, by their versioned ids.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Codes {
    #[serde(default)]
    pub steel: Option<String>,
    #[serde(default)]
    pub concrete: Option<String>,
    /// The steel code of the cold-formed sections it covers; `steel` keeps the other members
    /// (RFC 0020, 6).
    #[serde(default)]
    pub cold_formed: Option<String>,
    /// Standards of the region that are not implemented yet (shown to the user).
    #[serde(default)]
    pub planned: Vec<String>,
    /// Values of the codes' parameters (`[codes.parameters."nbr8800:2008"]`), by code id: only
    /// those a code declares, within its range (RFC 0014 §2).
    #[serde(default)]
    pub parameters: std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
}

impl Codes {
    /// Every code id, steel first.
    pub fn ids(&self) -> Vec<&str> {
        [&self.steel, &self.concrete, &self.cold_formed]
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect()
    }
}

/// The load combination rule.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Combinations {
    /// The engine that builds the combinations (`nbr8681`, `partial_factor`); it must be the
    /// one the file names.
    pub engine: String,
    /// Name of the rule, for display ("ABNT NBR 8681").
    #[serde(default)]
    pub name: String,
    /// The engine's tables (`kind = "combinations"`).
    #[serde(default)]
    pub file: Option<String>,
}

/// Regional material choices that are not a library: the steel grades and concrete classes
/// themselves are the `materials` library.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Materials {
    /// Reinforcing steel of the region's concrete code.
    #[serde(default)]
    pub rebar: Option<String>,
}

/// The library files of the environment, by slot.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Libraries {
    #[serde(default)]
    pub profiles: Vec<String>,
    /// Series whose designations are offered ("W", "IPE"); empty offers every designation of
    /// the profile libraries.
    #[serde(default)]
    pub profile_series: Vec<String>,
    #[serde(default)]
    pub plates: Option<String>,
    #[serde(default)]
    pub bolts: Option<String>,
    #[serde(default)]
    pub panels: Option<String>,
    #[serde(default)]
    pub rebar: Option<String>,
    #[serde(default)]
    pub mesh: Option<String>,
    #[serde(default)]
    pub detailing: Vec<String>,
    /// Steel grades and concrete classes (`kind = "materials"`), the first of each list being
    /// the default of new members.
    #[serde(default)]
    pub materials: Option<String>,
    /// Bolt hole sizes (`kind = "holes"`).
    #[serde(default)]
    pub holes: Option<String>,
    /// Title blocks of drawing sheets (`kind = "title_block"`, RFC 0017).
    #[serde(default)]
    pub title_blocks: Vec<String>,
}

impl Libraries {
    /// Every listed file with the catalog kind its slot expects, in slot order.
    pub fn listed(&self) -> Vec<(&str, &'static str)> {
        let mut v: Vec<(&str, &'static str)> = vec![];
        v.extend(self.profiles.iter().map(|f| (f.as_str(), "shapes")));
        for (f, kind) in [
            (&self.plates, "plate_series"),
            (&self.bolts, "bolt_series"),
            (&self.panels, "panel_series"),
            (&self.rebar, "rebar_series"),
            (&self.mesh, "mesh_series"),
            (&self.materials, "materials"),
            (&self.holes, "holes"),
        ] {
            if let Some(f) = f {
                v.push((f.as_str(), kind));
            }
        }
        v.extend(self.detailing.iter().map(|f| (f.as_str(), "detailing")));
        v.extend(
            self.title_blocks
                .iter()
                .map(|f| (f.as_str(), "title_block")),
        );
        v
    }
}

/// Mark prefixes of beams, columns and braces.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marks {
    pub beam: String,
    pub column: String,
    pub brace: String,
}

impl Default for Marks {
    fn default() -> Self {
        Self {
            beam: "B".into(),
            column: "C".into(),
            brace: "BR".into(),
        }
    }
}

/// Detailing choices of the region.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Detailing {
    /// `inch` or `metric`: the bolts new connections default to.
    #[serde(default)]
    pub bolt_system: Option<String>,
    /// How weld symbols are drawn: `aws` (AWS A2.4) or `iso` (ISO 2553).
    #[serde(default)]
    pub weld_symbols: Option<String>,
}

/// `environment.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub format: u32,
    pub id: String,
    /// Older ids that still name this environment (project files written before RFC 0014).
    #[serde(default)]
    pub aliases: Vec<String>,
    pub version: u32,
    /// Position in lists (lower first).
    #[serde(default)]
    pub order: i32,
    pub title: String,
    #[serde(default)]
    pub description: String,
    /// The environment this one was made from (`id@version`), for provenance only.
    #[serde(default)]
    pub based_on: Option<String>,
    /// Display units: `si-kn`, `si-mks`, `imperial`…
    pub units: String,
    /// Locale suggested for new projects.
    pub locale: String,
    #[serde(default)]
    pub source: String,
    /// `illustrative`, `reviewed` or `official`.
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub translations: BTreeMap<String, Translation>,
    #[serde(default)]
    pub codes: Codes,
    pub combinations: Combinations,
    #[serde(default)]
    pub materials: Materials,
    #[serde(default)]
    pub libraries: Libraries,
    #[serde(default)]
    pub marks: Marks,
    #[serde(default)]
    pub detailing: Detailing,
    #[serde(default)]
    pub building: BuildingLists,
    #[serde(default)]
    pub sheets: Sheets,
}

/// What new drawing sheets start from (`[sheets]`, RFC 0017 §1). An environment without it
/// uses these defaults, and the margins of the formats' own table.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Sheets {
    /// The paper format of a new sheet ("A1", "ARCH-D").
    pub format: String,
    pub title_block: String,
    /// The order of the series in the picker; those not listed follow.
    pub series: Vec<String>,
    /// The standard whose frame, reference grid and marks sheets have.
    pub layout: SheetLayout,
    /// Whether the margins were checked against the region's standard.
    pub verified: bool,
    /// By series (mm).
    pub margins: BTreeMap<String, SheetMargins>,
}

impl Default for Sheets {
    fn default() -> Self {
        Sheets {
            format: "A1".into(),
            title_block: "iso-180".into(),
            series: vec![],
            layout: SheetLayout::default(),
            verified: false,
            margins: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
pub enum SheetLayout {
    #[default]
    #[serde(rename = "iso-5457")]
    Iso5457,
    /// ABNT NBR 16752:2020: a wider frame on A0 and A1, the grid on A4 too, and trimming and
    /// folding marks.
    #[serde(rename = "nbr-16752")]
    Nbr16752,
}

#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetMargins {
    /// The binding edge.
    pub left: f64,
    pub other: f64,
}

impl SheetMargins {
    pub fn valid(self) -> bool {
        [self.left, self.other]
            .iter()
            .all(|v| v.is_finite() && (0.0..=100.0).contains(v))
    }
}

/// The choices the building window offers (`[building]`, RFC 0014 §7): a list the
/// environment does not give hides its field (the aggressiveness classes of NBR 6118, the
/// terrain categories of NBR 6123…).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingLists {
    #[serde(default)]
    pub occupancies: Option<Vec<String>>,
    #[serde(default)]
    pub exposure_classes: Option<Vec<u8>>,
    #[serde(default)]
    pub corrosivity: Option<Vec<String>>,
    #[serde(default)]
    pub protection: Option<Vec<String>>,
    /// Required fire resistance, minutes.
    #[serde(default)]
    pub fire_resistance: Option<Vec<u32>>,
    /// Wind by terrain category and size class (NBR 6123): speed, S1 and S3 come with them.
    #[serde(default)]
    pub wind_terrain: Option<Vec<u8>>,
    #[serde(default)]
    pub wind_classes: Option<Vec<String>>,
    #[serde(default)]
    pub seismic_zones: Option<Vec<u8>>,
}

impl Environment {
    /// Where it comes from, as a refusal lists it: its folder, else its id.
    pub fn place(&self) -> String {
        match &self.origin {
            Origin::Folder(p) | Origin::Plugin(_, p) => p.display().to_string(),
            Origin::BuiltIn | Origin::Snapshot => self.spec.id.clone(),
        }
    }

    /// This environment with the libraries of a plugin's extension added (named
    /// `<package>-<file>`): sections and detailing rules only, since a plugin that changes a
    /// single table (plates, bolts, materials…) would change what the environment's name
    /// means; such a plugin ships an environment of its own.
    fn extended(&self, x: &Extension) -> Result<Environment, Vec<Refusal>> {
        let refuse = |file: &str, code, m: String| Err(vec![Refusal::new(code, file, m)]);
        let mut files = self.files.clone();
        let mut doc: toml_edit::DocumentMut = match files[MANIFEST].parse() {
            Ok(d) => d,
            Err(e) => return refuse(MANIFEST, "ENV_INVALID", e.to_string()),
        };
        if doc.get("libraries").is_none() {
            doc["libraries"] = toml_edit::table();
        }
        for (file, text) in &x.libraries {
            let base = Path::new(file)
                .file_name()
                .map(|f| f.to_string_lossy().to_string())
                .unwrap_or_default();
            let name = format!("{}-{base}", x.package);
            if !contained(&name) || name == MANIFEST {
                return refuse(file, "ENV_PATH", "not a plain file name".into());
            }
            if files.contains_key(&name) {
                return refuse(
                    &name,
                    "ENV_CONFLICT",
                    "the environment already has a file of that name".into(),
                );
            }
            let kind = library_kind(text).unwrap_or_default();
            let slot = match slot_of(&kind) {
                Some((slot, true)) => slot,
                Some(_) => {
                    return refuse(
                        file,
                        "ENV_INVALID",
                        format!(
                            "an extension adds sections or detailing rules; a '{kind}' table replaces the environment's: ship an environment instead"
                        ),
                    );
                }
                None => {
                    return refuse(
                        file,
                        "ENV_INVALID",
                        format!("not a library (kind '{kind}')"),
                    );
                }
            };
            let libs = &mut doc["libraries"];
            if libs.get(slot).is_none() {
                libs[slot] = toml_edit::value(toml_edit::Array::new());
            }
            if let Some(arr) = libs[slot].as_array_mut() {
                arr.push(name.as_str());
            }
            if kind == "shapes"
                && let Some(series) = libs
                    .get_mut("profile_series")
                    .and_then(|v| v.as_array_mut())
            {
                for s in shape_series(text) {
                    if !series.iter().any(|v| v.as_str() == Some(&s)) {
                        series.push(s);
                    }
                }
            }
            files.insert(name, text.clone());
        }
        files.insert(MANIFEST.into(), doc.to_string());
        let bytes = files
            .into_iter()
            .map(|(n, t)| (n, t.into_bytes()))
            .collect();
        Environment::admit(bytes, self.origin.clone())
    }

    /// SHA-256 of its files in name order (name and text of each), hex: what a project records
    /// to tell its snapshot from the installed copy (RFC 0014 §4).
    pub fn hash(&self) -> String {
        use sha2::Digest;
        let mut h = sha2::Sha256::new();
        for (name, text) in &self.files {
            h.update(name.as_bytes());
            h.update([0]);
            h.update(text.as_bytes());
            h.update([0]);
        }
        h.finalize().iter().map(|b| format!("{b:02x}")).collect()
    }
}

impl Spec {
    /// Every file the manifest refers to with the kind it must hold: the libraries, then the
    /// combination tables.
    pub fn files(&self) -> Vec<(&str, &'static str)> {
        let mut v = self.libraries.listed();
        if let Some(f) = &self.combinations.file {
            v.push((f.as_str(), "combinations"));
        }
        v
    }
}

/// An admitted environment: its manifest and the text of every file of its folder.
#[derive(Debug, Clone)]
pub struct Environment {
    pub spec: Spec,
    pub origin: Origin,
    /// File name → text, every file of the folder.
    pub files: BTreeMap<String, String>,
}

/// The header of a library file: what it holds and its series id.
#[derive(Deserialize)]
struct Header {
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    id: Option<String>,
}

fn valid_id(id: &str) -> bool {
    (1..=64).contains(&id.len())
        && id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !id.starts_with('-')
        && !id.ends_with('-')
}

/// A library reference must be a plain file name of the folder: no separator, no `..`, no
/// absolute path.
fn contained(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', ':'])
        && !name.starts_with('.')
}

impl Environment {
    pub fn id(&self) -> &str {
        &self.spec.id
    }

    /// Whether `id` names this environment: its id or one of its aliases (case ignored).
    pub fn answers(&self, id: &str) -> bool {
        let id = id.trim();
        self.spec.id.eq_ignore_ascii_case(id)
            || self.spec.aliases.iter().any(|a| a.eq_ignore_ascii_case(id))
    }

    /// Title in `locale` ("pt-BR"), else the default.
    pub fn title(&self, locale: &str) -> &str {
        self.spec
            .translations
            .get(locale)
            .map(|t| t.title.as_str())
            .filter(|t| !t.is_empty())
            .unwrap_or(&self.spec.title)
    }

    /// Description in `locale`, else the default.
    pub fn description(&self, locale: &str) -> &str {
        self.spec
            .translations
            .get(locale)
            .map(|t| t.description.as_str())
            .filter(|t| !t.is_empty())
            .unwrap_or(&self.spec.description)
    }

    /// The text of a file of the folder.
    pub fn file(&self, name: &str) -> Option<&str> {
        self.files.get(name).map(String::as_str)
    }

    /// The series id a library file declares (`id = "br"`).
    pub fn library_id(&self, name: &str) -> Option<String> {
        toml::from_str::<Header>(self.file(name)?).ok()?.id
    }

    /// The texts of every library, in slot order (profiles, plates, bolts, panels, rebar, mesh,
    /// detailing).
    pub fn library_texts(&self) -> Vec<&str> {
        self.spec
            .files()
            .into_iter()
            .filter_map(|(f, _)| self.file(f))
            .collect()
    }

    /// Admits an environment from the files of its folder (name → bytes).
    pub fn admit(
        files: BTreeMap<String, Vec<u8>>,
        origin: Origin,
    ) -> Result<Environment, Vec<Refusal>> {
        let mut refusals = vec![];
        let mut texts = BTreeMap::new();
        for (name, bytes) in files {
            if bytes.len() as u64 > MAX_FILE {
                refusals.push(Refusal::new(
                    "ENV_INVALID",
                    &name,
                    format!("larger than {MAX_FILE} bytes"),
                ));
                continue;
            }
            match String::from_utf8(bytes) {
                Ok(t) if !t.contains('\0') => {
                    texts.insert(name, t);
                }
                _ => refusals.push(Refusal::new(
                    "ENV_INVALID",
                    &name,
                    "not UTF-8 text: an environment holds readable files only",
                )),
            }
        }
        let Some(manifest) = texts.get(MANIFEST) else {
            refusals.push(Refusal::new("ENV_INVALID", MANIFEST, "missing"));
            return Err(refusals);
        };
        let spec: Spec = match toml::from_str(manifest) {
            Ok(s) => s,
            Err(e) => {
                refusals.push(Refusal::new("ENV_INVALID", MANIFEST, e.to_string()));
                return Err(refusals);
            }
        };
        if spec.format != FORMAT {
            refusals.push(Refusal::new(
                "ENV_FORMAT",
                MANIFEST,
                format!(
                    "format {} is not read by this build (it reads {FORMAT})",
                    spec.format
                ),
            ));
            return Err(refusals);
        }
        let mut ids: Vec<&str> = vec![];
        for id in std::iter::once(&spec.id).chain(&spec.aliases) {
            if !valid_id(id) {
                refusals.push(Refusal::new(
                    "ENV_INVALID",
                    MANIFEST,
                    format!("'{id}' is not an id: lowercase letters, digits and '-'"),
                ));
            } else if ids.contains(&id.as_str()) {
                refusals.push(Refusal::new(
                    "ENV_INVALID",
                    MANIFEST,
                    format!("'{id}' given twice"),
                ));
            }
            ids.push(id);
        }
        if spec.title.trim().is_empty() {
            refusals.push(Refusal::new("ENV_INVALID", MANIFEST, "the title is empty"));
        }
        if spec.combinations.engine.trim().is_empty() {
            refusals.push(Refusal::new(
                "ENV_INVALID",
                MANIFEST,
                "[combinations] needs an engine",
            ));
        }
        for (series, m) in &spec.sheets.margins {
            if !m.valid() {
                refusals.push(Refusal::new(
                    "ENV_INVALID",
                    MANIFEST,
                    format!("[sheets.margins.{series}]: from 0 to 100 mm"),
                ));
            }
        }
        let listed = spec.files();
        if listed.len() > MAX_LIBRARIES {
            refusals.push(Refusal::new(
                "ENV_INVALID",
                MANIFEST,
                format!("more than {MAX_LIBRARIES} libraries"),
            ));
        }
        let mut seen: Vec<&str> = vec![];
        for (name, kind) in &listed {
            if !contained(name) {
                refusals.push(Refusal::new(
                    "ENV_PATH",
                    name,
                    "a library is a file of the environment's own folder",
                ));
                continue;
            }
            if seen.contains(name) {
                refusals.push(Refusal::new("ENV_PATH", name, "listed twice"));
                continue;
            }
            seen.push(name);
            let Some(text) = texts.get(*name) else {
                refusals.push(Refusal::new("ENV_INVALID", name, "listed but missing"));
                continue;
            };
            match toml::from_str::<Header>(text) {
                Ok(h) => {
                    let found = h.kind.as_deref().unwrap_or("shapes");
                    if found != *kind {
                        refusals.push(Refusal::new(
                            "ENV_INVALID",
                            name,
                            format!("holds kind '{found}' where '{kind}' is expected"),
                        ));
                    }
                }
                Err(e) => refusals.push(Refusal::new("ENV_INVALID", name, e.to_string())),
            }
        }
        if refusals.is_empty() {
            Ok(Environment {
                spec,
                origin,
                files: texts,
            })
        } else {
            Err(refusals)
        }
    }
}

/// Reads and admits the environment of a folder. Every regular file of the folder is read;
/// a sub-folder is ignored.
pub fn read_folder(dir: &Path) -> Result<Environment, Vec<Refusal>> {
    let entries = std::fs::read_dir(dir).map_err(|e| {
        vec![Refusal::new(
            "ENV_INVALID",
            "",
            format!("{}: {e}", dir.display()),
        )]
    })?;
    let mut files = BTreeMap::new();
    let mut refusals = vec![];
    for e in entries.flatten() {
        let path = e.path();
        if !path.is_file() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        match e.metadata() {
            Ok(m) if m.len() > MAX_FILE => {
                refusals.push(Refusal::new(
                    "ENV_INVALID",
                    &name,
                    format!("larger than {MAX_FILE} bytes"),
                ));
            }
            _ => match std::fs::read(&path) {
                Ok(b) => {
                    files.insert(name, b);
                }
                Err(err) => refusals.push(Refusal::new("ENV_INVALID", &name, err.to_string())),
            },
        }
    }
    match Environment::admit(files, Origin::Folder(dir.to_path_buf())) {
        Ok(env) if refusals.is_empty() => Ok(env),
        Ok(_) => Err(refusals),
        Err(mut more) => {
            refusals.append(&mut more);
            Err(refusals)
        }
    }
}

/// Admits the embedded files; refusals are reported per environment folder.
fn admit_embedded() -> (Vec<Environment>, Vec<(String, Vec<Refusal>)>) {
    let mut by_dir: BTreeMap<&str, BTreeMap<String, Vec<u8>>> = BTreeMap::new();
    for (dir, name, text) in embedded::EMBEDDED {
        by_dir
            .entry(dir)
            .or_default()
            .insert((*name).to_string(), text.as_bytes().to_vec());
    }
    let mut ok = vec![];
    let mut bad = vec![];
    for (dir, files) in by_dir {
        match Environment::admit(files, Origin::BuiltIn) {
            Ok(env) if env.spec.id == dir => ok.push(env),
            Ok(env) => bad.push((
                dir.to_string(),
                vec![Refusal::new(
                    "ENV_INVALID",
                    MANIFEST,
                    format!("id '{}' differs from its folder '{dir}'", env.spec.id),
                )],
            )),
            Err(r) => bad.push((dir.to_string(), r)),
        }
    }
    ok.sort_by(|a, b| (a.spec.order, &a.spec.id).cmp(&(b.spec.order, &b.spec.id)));
    // ids and aliases are unique across the built-in environments
    let mut names: Vec<String> = vec![];
    for env in &ok {
        for n in std::iter::once(&env.spec.id).chain(&env.spec.aliases) {
            if names.contains(n) {
                bad.push((
                    env.spec.id.clone(),
                    vec![Refusal::new(
                        "ENV_CONFLICT",
                        MANIFEST,
                        format!("'{n}' names two environments"),
                    )],
                ));
            }
            names.push(n.clone());
        }
    }
    (ok, bad)
}

/// The environments built into the executable, in list order. The built-in folders are
/// checked by this crate's tests, so a refused one is a build defect: it is left out and
/// reported on standard error.
pub fn builtin() -> &'static [Environment] {
    static ALL: OnceLock<Vec<Environment>> = OnceLock::new();
    ALL.get_or_init(|| {
        let (ok, bad) = admit_embedded();
        for (dir, refusals) in bad {
            for r in refusals {
                eprintln!("built-in environment {dir}: {r}");
            }
        }
        ok
    })
}

/// The built-in environment that `id` names (its id or an alias).
pub fn find_builtin(id: &str) -> Option<&'static Environment> {
    builtin().iter().find(|e| e.answers(id))
}

/// StructureCraft's folder for user data: `STCAD_HOME`, else `StructureCraft` in the system's
/// configuration folder (RFC 0009). `None` when neither can be found.
pub fn home() -> Option<PathBuf> {
    if let Some(h) = std::env::var_os("STCAD_HOME").filter(|h| !h.is_empty()) {
        return Some(PathBuf::from(h));
    }
    let var = |k: &str| {
        std::env::var_os(k)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let config = if cfg!(windows) {
        var("APPDATA")
    } else if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config")))
    }?;
    Some(config.join("StructureCraft"))
}

/// The user's own environments folder: `<home>/environments`.
pub fn user_dir() -> Option<PathBuf> {
    home().map(|h| h.join("environments"))
}

/// The environment folders of the user layer: each sub-folder of [`user_dir`], then each
/// folder listed in `STCAD_ENVIRONMENTS` (an office's shared folder), which is either an
/// environment itself or a folder of environments.
pub fn user_folders() -> Vec<PathBuf> {
    let mut roots: Vec<PathBuf> = user_dir().into_iter().collect();
    if let Some(list) = std::env::var_os("STCAD_ENVIRONMENTS") {
        roots.extend(std::env::split_paths(&list).filter(|p| !p.as_os_str().is_empty()));
    }
    let mut out = vec![];
    for root in roots {
        if root.join(MANIFEST).is_file() {
            out.push(root);
            continue;
        }
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        let mut dirs: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.join(MANIFEST).is_file())
            .collect();
        dirs.sort();
        out.extend(dirs);
    }
    out
}

/// The environments of every layer and the folders refused, as [`all`] and [`refused`] give
/// them.
struct Layers {
    all: Vec<Environment>,
    refused: Vec<(String, Vec<Refusal>)>,
}

fn layers() -> &'static Layers {
    static LAYERS: OnceLock<Layers> = OnceLock::new();
    LAYERS.get_or_init(|| {
        let none = Plugins::default();
        let plugins = PLUGINS.get().unwrap_or(&none);
        let folders = user_folders().into_iter().map(|d| (None, d));
        let from_plugins = plugins
            .environments
            .iter()
            .map(|(pkg, d)| (Some(pkg.clone()), d.clone()));
        build_layers(
            builtin().to_vec(),
            from_plugins.chain(folders).collect(),
            &plugins.extensions,
        )
    })
}

/// What plugin packages bring (RFC 0014 §3): the environment folders they ship, then the
/// libraries they add to environments of any layer.
#[derive(Debug, Clone, Default)]
pub struct Plugins {
    /// The package id and an environment folder it ships.
    pub environments: Vec<(String, PathBuf)>,
    pub extensions: Vec<Extension>,
}

/// Libraries a plugin package adds to an environment (`[[extends]]` of its manifest): sections
/// and detailing rules, the slots that hold lists. The environment's version is unchanged, and
/// a project made in it carries the added files in its snapshot.
#[derive(Debug, Clone)]
pub struct Extension {
    pub package: String,
    /// The environment's id (or an older id of it).
    pub environment: String,
    /// File name → text.
    pub libraries: Vec<(String, String)>,
}

static PLUGINS: OnceLock<Plugins> = OnceLock::new();

/// Hands over what the plugin packages bring. It must come before the environments are first
/// read: it returns false (and they are left out) once they are, or when handed over before.
pub fn set_plugins(p: Plugins) -> bool {
    !LAYERS_READ.load(std::sync::atomic::Ordering::SeqCst) && PLUGINS.set(p).is_ok()
}

static LAYERS_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The layers from the built-in environments, the folders of the plugin and user layers (each
/// with its package, for the plugins'), in that order, and the plugins' extensions. Ids are
/// unique across all layers: a second environment with a taken name is not served.
fn build_layers(
    builtin: Vec<Environment>,
    folders: Vec<(Option<String>, PathBuf)>,
    extensions: &[Extension],
) -> Layers {
    let mut all = builtin;
    let mut refused = vec![];
    let mut group: Vec<Environment> = vec![];
    let flush = |group: &mut Vec<Environment>,
                 all: &mut Vec<Environment>,
                 refused: &mut Vec<(String, Vec<Refusal>)>| {
        group.sort_by(|a, b| (a.spec.order, &a.spec.id).cmp(&(b.spec.order, &b.spec.id)));
        for env in group.drain(..) {
            let taken = std::iter::once(&env.spec.id)
                .chain(&env.spec.aliases)
                .find(|n| all.iter().any(|e| e.answers(n)));
            match taken {
                Some(n) => refused.push((
                    env.place(),
                    vec![Refusal::new(
                        "ENV_CONFLICT",
                        MANIFEST,
                        format!(
                            "'{n}' already names an environment: make one based on it under a new id"
                        ),
                    )],
                )),
                None => all.push(env),
            }
        }
    };
    let mut plugin_layer = true;
    for (pkg, dir) in folders {
        if pkg.is_none() && plugin_layer {
            // the plugins' environments come before the user's
            flush(&mut group, &mut all, &mut refused);
            plugin_layer = false;
        }
        match read_folder(&dir) {
            Ok(mut env) => {
                if let Some(pkg) = pkg {
                    env.origin = Origin::Plugin(pkg, dir);
                }
                group.push(env)
            }
            Err(r) => refused.push((dir.display().to_string(), r)),
        }
    }
    flush(&mut group, &mut all, &mut refused);
    for x in extensions {
        let place = format!("plugin {}: [[extends]] {}", x.package, x.environment);
        let Some(i) = all.iter().position(|e| e.answers(&x.environment)) else {
            refused.push((
                place,
                vec![Refusal::new(
                    "ENV_UNKNOWN",
                    "",
                    format!("no environment '{}' to extend", x.environment),
                )],
            ));
            continue;
        };
        match all[i].extended(x) {
            Ok(env) => all[i] = env,
            Err(r) => refused.push((place, r)),
        }
    }
    Layers { all, refused }
}

/// Every environment served: the built-in ones, then the plugins', then the user layer's, in
/// list order. The first is the one new projects are made in unless another is chosen.
pub fn all() -> &'static [Environment] {
    LAYERS_READ.store(true, std::sync::atomic::Ordering::SeqCst);
    &layers().all
}

/// The id of the environment new projects are made in when none is named: the first of the
/// list (the lowest `order`).
pub fn default_id() -> &'static str {
    all()
        .first()
        .map(|e| e.spec.id.as_str())
        .unwrap_or_default()
}

/// The user-layer folders that were not admitted, with their refusals (listed by
/// `stcad env list` and the start screen instead of being offered).
pub fn refused() -> &'static [(String, Vec<Refusal>)] {
    LAYERS_READ.store(true, std::sync::atomic::Ordering::SeqCst);
    &layers().refused
}

/// The environment `id` names (its id or an alias), in any layer.
pub fn find(id: &str) -> Option<&'static Environment> {
    all().iter().find(|e| e.answers(id))
}

/// Every library text of the environments served, in list order, then those of the
/// environments adopted from projects, each distinct text once (copies of a table in several
/// environments are read once).
pub fn library_texts() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for env in all().iter().chain(adopted()) {
        for t in env.library_texts() {
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    out
}

/// The catalog kind a library text declares (`shapes` when it declares none, as the catalog
/// format says), or `None` when it is not TOML.
pub fn library_kind(text: &str) -> Option<String> {
    toml::from_str::<Header>(text)
        .ok()
        .map(|h| h.kind.unwrap_or_else(|| "shapes".into()))
}

/// The library texts of the given kinds, of every environment served.
pub fn library_texts_of(kinds: &[&str]) -> Vec<&'static str> {
    library_texts()
        .into_iter()
        .filter(|t| library_kind(t).is_some_and(|k| kinds.contains(&k.as_str())))
        .collect()
}

static ADOPTED: std::sync::Mutex<Vec<&'static Environment>> = std::sync::Mutex::new(Vec::new());
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Serves an environment a project carries (its snapshot) along with the installed ones, so
/// that the names its libraries give resolve: the registries built from [`library_texts`] are
/// rebuilt. The same snapshot is adopted once. The caller checks first that it agrees with the
/// environments served on every name they share (`Workspace::from_environment`).
pub fn adopt(env: Environment) -> &'static Environment {
    let mut list = ADOPTED.lock().unwrap_or_else(|e| e.into_inner());
    let hash = env.hash();
    if let Some(e) = list.iter().find(|e| e.hash() == hash) {
        return e;
    }
    let e: &'static Environment = Box::leak(Box::new(env));
    list.push(e);
    GENERATION.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    e
}

/// The environments adopted from projects, in the order they were.
pub fn adopted() -> Vec<&'static Environment> {
    ADOPTED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Changes each time an environment is adopted: registries built from the library texts
/// rebuild when it moves ([`Served`]).
pub fn generation() -> u64 {
    GENERATION.load(std::sync::atomic::Ordering::SeqCst)
}

/// A registry built from the library texts served, rebuilt when an environment is adopted.
/// Every version stays alive, so the references it handed out stay valid.
pub struct Served<T: 'static> {
    slot: std::sync::RwLock<Option<(u64, &'static T)>>,
}

impl<T: 'static> Default for Served<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: 'static> Served<T> {
    pub const fn new() -> Self {
        Served {
            slot: std::sync::RwLock::new(None),
        }
    }

    /// The registry of the current generation, built by `build` when there is none.
    pub fn get(&self, build: impl FnOnce() -> T) -> &'static T {
        let g = generation();
        if let Some((at, v)) = *self.slot.read().unwrap_or_else(|e| e.into_inner())
            && at == g
        {
            return v;
        }
        let mut slot = self.slot.write().unwrap_or_else(|e| e.into_inner());
        if let Some((at, v)) = *slot
            && at == g
        {
            return v;
        }
        let v: &'static T = Box::leak(Box::new(build()));
        *slot = Some((g, v));
        v
    }

    /// Whether it was ever built.
    pub fn is_built(&self) -> bool {
        self.slot
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }
}

/// Whether a library text is one of a built-in environment's (else it comes from the user
/// layer).
pub fn is_builtin_text(text: &str) -> bool {
    builtin().iter().any(|e| e.library_texts().contains(&text))
}

/// A stable fingerprint of a library text, to tell copies apart from variants.
pub fn fingerprint(text: &str) -> u64 {
    // FNV-1a: stable across builds and platforms, unlike the std hasher
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

/// The slot a library of `kind` goes to, and whether the slot holds a list.
fn slot_of(kind: &str) -> Option<(&'static str, bool)> {
    Some(match kind {
        "shapes" => ("profiles", true),
        "plate_series" => ("plates", false),
        "bolt_series" => ("bolts", false),
        "panel_series" => ("panels", false),
        "rebar_series" => ("rebar", false),
        "mesh_series" => ("mesh", false),
        "materials" => ("materials", false),
        "holes" => ("holes", false),
        "detailing" => ("detailing", true),
        "title_block" => ("title_blocks", true),
        _ => return None,
    })
}

/// The series ("W", "IPE") of the shapes a library gives: the leading letters of each
/// designation.
fn shape_series(text: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let Ok(v) = toml::from_str::<toml::Table>(text) else {
        return out;
    };
    let shapes = v
        .get("shape")
        .and_then(|s| s.as_array())
        .cloned()
        .unwrap_or_default();
    for sh in shapes {
        let Some(d) = sh.get("designation").and_then(|d| d.as_str()) else {
            continue;
        };
        let series: String = d
            .trim()
            .chars()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect();
        let series = series.to_ascii_uppercase();
        if !series.is_empty() && !out.contains(&series) {
            out.push(series);
        }
    }
    out
}

/// Makes a new environment `id` in `parent` (RFC 0014 §3), **based on** `from`: its whole folder
/// is copied, the manifest gets the new id, version 1 and `based_on = "<from>@<version>"` and
/// loses the aliases (they name `from`), and from then on the two are independent. Each file of
/// `libraries` is added to the slot its kind names: a list slot (sections, detailing) gains it,
/// a single slot (plates, bolts, panels, rebar, mesh, materials) takes it instead of the
/// copied one. The result is admitted as any folder is; when it is refused, nothing is left
/// behind. Returns the new folder.
pub fn create(
    parent: &Path,
    id: &str,
    from: &Environment,
    libraries: &[(String, String)],
) -> Result<PathBuf, Vec<Refusal>> {
    let refuse = |code, file: &str, m: String| Err(vec![Refusal::new(code, file, m)]);
    if !valid_id(id) {
        return refuse(
            "ENV_INVALID",
            "",
            format!("'{id}' is not an id: lowercase letters, digits and '-'"),
        );
    }
    if let Some(e) = find(id) {
        return refuse(
            "ENV_CONFLICT",
            "",
            format!("'{id}' already names the environment '{}'", e.id()),
        );
    }
    let dir = parent.join(id);
    if dir.exists() {
        return refuse(
            "ENV_CONFLICT",
            "",
            format!("{} already exists", dir.display()),
        );
    }
    let mut files = from.files.clone();
    let mut doc: toml_edit::DocumentMut = match files[MANIFEST].parse() {
        Ok(d) => d,
        Err(e) => return refuse("ENV_INVALID", MANIFEST, e.to_string()),
    };
    doc["id"] = toml_edit::value(id);
    doc.remove("aliases");
    doc["version"] = toml_edit::value(1);
    doc["based_on"] = toml_edit::value(format!("{}@{}", from.spec.id, from.spec.version));
    doc["title"] = toml_edit::value(format!("{} ({id})", from.spec.title));
    if doc.get("libraries").is_none() {
        doc["libraries"] = toml_edit::table();
    }
    for (name, text) in libraries {
        if !contained(name) || name == MANIFEST {
            return refuse("ENV_PATH", name, "a library is a plain file name".into());
        }
        let kind = library_kind(text).unwrap_or_default();
        if kind == "combinations" {
            // the combination tables replace the environment's, with their engine
            let head: toml::Table = toml::from_str(text).unwrap_or_default();
            let field = |k: &str| head.get(k).and_then(|v| v.as_str()).unwrap_or_default();
            let c = &mut doc["combinations"];
            let old = c.get("file").and_then(|v| v.as_str()).map(String::from);
            if old.as_deref() != Some(name) && files.get(name).is_some_and(|t| t != text) {
                return refuse(
                    "ENV_CONFLICT",
                    name,
                    format!("{} already has a different file of that name", from.spec.id),
                );
            }
            c["engine"] = toml_edit::value(field("engine"));
            c["name"] = toml_edit::value(field("name"));
            c["file"] = toml_edit::value(name.as_str());
            if let Some(old) = old.filter(|o| o != name) {
                files.remove(&old);
            }
            files.insert(name.clone(), text.clone());
            continue;
        }
        let Some((slot, list)) = slot_of(&kind) else {
            return refuse(
                "ENV_INVALID",
                name,
                format!("not a library (kind '{kind}')"),
            );
        };
        let libs = &mut doc["libraries"];
        // the file holding a single slot is replaced by the one given for it; any other file of
        // the same name and other text would be lost
        let replaces = !list && libs.get(slot).and_then(|v| v.as_str()) == Some(name.as_str());
        if !replaces && files.get(name).is_some_and(|t| t != text) {
            return refuse(
                "ENV_CONFLICT",
                name,
                format!("{} already has a different file of that name", from.spec.id),
            );
        }
        if list {
            if libs.get(slot).is_none() {
                libs[slot] = toml_edit::value(toml_edit::Array::new());
            }
            let arr = libs[slot].as_array_mut().expect("a list slot");
            if !arr.iter().any(|v| v.as_str() == Some(name)) {
                arr.push(name.as_str());
            }
            // the series of new sections are offered too, when the environment narrows them
            if kind == "shapes"
                && let Some(series) = libs
                    .get_mut("profile_series")
                    .and_then(|v| v.as_array_mut())
            {
                for s in shape_series(text) {
                    if !series.iter().any(|v| v.as_str() == Some(&s)) {
                        series.push(s);
                    }
                }
            }
        } else {
            libs[slot] = toml_edit::value(name.as_str());
        }
        files.insert(name.clone(), text.clone());
    }
    files.insert(MANIFEST.into(), doc.to_string());
    let bytes = files
        .iter()
        .map(|(n, t)| (n.clone(), t.as_bytes().to_vec()))
        .collect();
    Environment::admit(bytes, Origin::Folder(dir.clone()))?;
    let write = || -> std::io::Result<()> {
        std::fs::create_dir_all(&dir)?;
        for (n, t) in &files {
            std::fs::write(dir.join(n), t)?;
        }
        Ok(())
    };
    if let Err(e) = write() {
        let _ = std::fs::remove_dir_all(&dir);
        return refuse("ENV_INVALID", "", format!("{}: {e}", dir.display()));
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table shared by several environments is copied into each: the copies must stay
    /// identical, so that a correction made in one is made in all (a library that differs on
    /// purpose takes an id of its own).
    #[test]
    fn an_environment_is_made_from_another_with_more_libraries() {
        let parent = std::env::temp_dir().join(format!("stcad-envnew-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&parent);
        std::fs::create_dir_all(&parent).unwrap();
        let brazil = find_builtin("brazil").unwrap();
        let europe = find_builtin("europe").unwrap();
        let ipe = europe.file("ipe.toml").unwrap().to_string();
        let dir = create(&parent, "acme-brazil", brazil, &[("ipe.toml".into(), ipe)]).unwrap();
        let env = read_folder(&dir).unwrap();
        assert_eq!(env.id(), "acme-brazil");
        assert!(env.spec.aliases.is_empty() && env.spec.version == 1);
        assert_eq!(env.spec.based_on.as_deref(), Some("brazil@3"));
        assert!(
            env.spec
                .libraries
                .profiles
                .contains(&"ipe.toml".to_string())
        );
        assert!(
            env.spec
                .libraries
                .profile_series
                .contains(&"IPE".to_string())
        );
        // the comments of the manifest are kept
        assert!(
            env.file(MANIFEST)
                .unwrap()
                .contains("# Only the designations")
        );
        // a taken id, an existing folder or a file that is no library are refused
        assert!(create(&parent, "brazil", brazil, &[]).is_err());
        assert!(create(&parent, "acme-brazil", brazil, &[]).is_err());
        // a single slot's file is replaced by one of the same name
        let mats = brazil
            .file("materials.toml")
            .unwrap()
            .replace("# Structural", "# Office");
        let dir = create(
            &parent,
            "acme-two",
            brazil,
            &[("materials.toml".into(), mats)],
        )
        .unwrap();
        let text = std::fs::read_to_string(dir.join("materials.toml")).unwrap();
        assert!(text.starts_with("# Office"));
        // combination tables bring their engine: Brazilian data under EN 1990 combinations
        let eu = europe.file("combinations.toml").unwrap().to_string();
        let dir = create(&parent, "acme-en", brazil, &[("en1990.toml".into(), eu)]).unwrap();
        let m = std::fs::read_to_string(dir.join(MANIFEST)).unwrap();
        assert!(m.contains("engine = \"partial_factor\"") && m.contains("file = \"en1990.toml\""));
        assert!(!dir.join("combinations.toml").exists());
        let junk = [("x.toml".to_string(), "kind = \"novel\"\n".to_string())];
        assert!(create(&parent, "other", brazil, &junk).is_err());
        assert!(!parent.join("other").exists());
        std::fs::remove_dir_all(&parent).unwrap();
    }

    #[test]
    fn copies_of_a_library_are_identical() {
        let mut seen: BTreeMap<(String, String), (String, &str)> = BTreeMap::new();
        for env in builtin() {
            for (file, _) in env.spec.files() {
                let text = env.file(file).unwrap();
                let kind = library_kind(text).unwrap();
                let id = env.library_id(file).unwrap_or_else(|| file.to_string());
                let place = format!("{}/{file}", env.id());
                if let Some((first, t)) = seen.get(&(kind.clone(), id.clone())) {
                    assert_eq!(
                        *t, text,
                        "{place} and {first} share kind '{kind}' and id '{id}' but differ"
                    );
                } else {
                    seen.insert((kind, id), (place, text));
                }
            }
        }
    }

    #[test]
    fn every_builtin_environment_has_materials() {
        for env in builtin() {
            let m = env.spec.libraries.materials.as_deref();
            assert!(m.is_some(), "{} lists no materials library", env.id());
        }
    }

    fn files(pairs: &[(&str, &str)]) -> BTreeMap<String, Vec<u8>> {
        pairs
            .iter()
            .map(|(n, t)| ((*n).to_string(), t.as_bytes().to_vec()))
            .collect()
    }

    const MINIMAL: &str = "format = 1\nid = \"x\"\nversion = 1\ntitle = \"X\"\n\
        units = \"si-kn\"\nlocale = \"en-US\"\n[combinations]\nengine = \"en1990\"\n";

    fn codes(r: Result<Environment, Vec<Refusal>>) -> Vec<&'static str> {
        r.err().unwrap_or_default().iter().map(|r| r.code).collect()
    }

    /// Plugins ship environments (served after the built-in ones, before the user's, under
    /// unique ids) and add sections to an environment of any layer; an extension that names no
    /// environment, or that would replace a single table, is listed as refused.
    #[test]
    fn plugins_ship_and_extend_environments() {
        let dir = std::env::temp_dir().join(format!("stcad-env-plugins-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let write = |sub: &str, id: &str| {
            let d = dir.join(sub).join(id);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(
                d.join(MANIFEST),
                MINIMAL.replace("\"x\"", &format!("\"{id}\"")),
            )
            .unwrap();
            d
        };
        let from_plugin = write("pkg", "acme");
        let clash = write("pkg", "brazil");
        let user = write("user", "office");
        let shapes = "format = 2\nname = \"S\"\nsource = \"s\"\n[[shape]]\ndesignation = \"ZZ100\"\nd = 100.0\nbf = 50.0\ntw = 5.0\ntf = 8.0\n";
        let plates = "format = 2\nkind = \"plate_series\"\nid = \"zz\"\nname = \"P\"\nsource = \"s\"\nthicknesses = [6.0]\n";
        let ext = |env: &str, file: &str, text: &str| Extension {
            package: "zed".into(),
            environment: env.into(),
            libraries: vec![(file.into(), text.into())],
        };
        let l = build_layers(
            builtin().to_vec(),
            vec![
                (Some("acme-pkg".into()), from_plugin.clone()),
                (Some("acme-pkg".into()), clash),
                (None, user),
            ],
            &[
                ext("office", "catalogs/zz.toml", shapes),
                ext("brazil", "zz.toml", shapes),
                ext("nowhere", "zz.toml", shapes),
                ext("usa", "p.toml", plates),
            ],
        );
        let ids: Vec<&str> = l.all.iter().map(|e| e.id()).collect();
        assert_eq!(&ids[ids.len() - 2..], ["acme", "office"]);
        let acme = l.all.iter().find(|e| e.id() == "acme").unwrap();
        assert_eq!(acme.origin, Origin::Plugin("acme-pkg".into(), from_plugin));
        let office = l.all.iter().find(|e| e.id() == "office").unwrap();
        assert_eq!(office.spec.libraries.profiles, ["zed-zz.toml"]);
        assert!(office.files.contains_key("zed-zz.toml"));
        let brazil = l.all.iter().find(|e| e.id() == "brazil").unwrap();
        assert!(
            brazil
                .spec
                .libraries
                .profiles
                .iter()
                .any(|p| p == "zed-zz.toml")
        );
        assert_ne!(brazil.hash(), find_builtin("brazil").unwrap().hash());
        let codes: Vec<&str> = l.refused.iter().map(|(_, r)| r[0].code).collect();
        assert_eq!(
            codes,
            ["ENV_CONFLICT", "ENV_UNKNOWN", "ENV_INVALID"],
            "{:?}",
            l.refused
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_built_in_environment_is_admitted() {
        let (ok, bad) = admit_embedded();
        assert!(bad.is_empty(), "{bad:?}");
        let ids: Vec<&str> = ok.iter().map(|e| e.id()).collect();
        assert_eq!(ids, ["brazil", "usa", "europe", "india", "blank"]);
    }

    #[test]
    fn old_ids_still_name_their_environment() {
        for (old, new) in [
            ("br-abnt", "brazil"),
            ("us", "usa"),
            ("eu", "europe"),
            ("in", "india"),
            ("BRAZIL", "brazil"),
        ] {
            assert_eq!(find_builtin(old).map(Environment::id), Some(new));
        }
        assert!(find_builtin("atlantis").is_none());
    }

    #[test]
    fn a_minimal_environment_is_admitted() {
        let env = Environment::admit(files(&[(MANIFEST, MINIMAL)]), Origin::BuiltIn).unwrap();
        assert_eq!(env.title("pt-BR"), "X");
        assert_eq!(env.spec.marks.beam, "B");
    }

    #[test]
    fn translations_replace_title_and_description() {
        let text = format!("{MINIMAL}[translations.pt-BR]\ntitle = \"Xis\"\n",);
        let env = Environment::admit(files(&[(MANIFEST, &text)]), Origin::BuiltIn).unwrap();
        assert_eq!(env.title("pt-BR"), "Xis");
        assert_eq!(env.title("en-US"), "X");
    }

    #[test]
    fn unknown_keys_are_refused() {
        let text = format!("{MINIMAL}colour = \"red\"\n");
        assert_eq!(
            codes(Environment::admit(
                files(&[(MANIFEST, &text)]),
                Origin::BuiltIn
            )),
            ["ENV_INVALID"]
        );
    }

    #[test]
    fn a_newer_format_is_refused() {
        let text = MINIMAL.replace("format = 1", "format = 2");
        assert_eq!(
            codes(Environment::admit(
                files(&[(MANIFEST, &text)]),
                Origin::BuiltIn
            )),
            ["ENV_FORMAT"]
        );
    }

    #[test]
    fn references_stay_in_the_folder_and_are_listed_once() {
        for lib in ["../w.toml", "sub/w.toml", "C:w.toml", ".hidden.toml"] {
            let text = format!("{MINIMAL}[libraries]\nprofiles = [\"{lib}\"]\n");
            assert_eq!(
                codes(Environment::admit(
                    files(&[(MANIFEST, &text)]),
                    Origin::BuiltIn
                )),
                ["ENV_PATH"],
                "{lib}"
            );
        }
        let text = format!("{MINIMAL}[libraries]\nprofiles = [\"w.toml\", \"w.toml\"]\n");
        let r = Environment::admit(
            files(&[(MANIFEST, &text), ("w.toml", "format = 2\n")]),
            Origin::BuiltIn,
        );
        assert_eq!(codes(r), ["ENV_PATH"]);
    }

    #[test]
    fn a_library_must_exist_and_hold_its_slot_kind() {
        let text = format!("{MINIMAL}[libraries]\nplates = \"p.toml\"\n");
        assert_eq!(
            codes(Environment::admit(
                files(&[(MANIFEST, &text)]),
                Origin::BuiltIn
            )),
            ["ENV_INVALID"]
        );
        let r = Environment::admit(
            files(&[(MANIFEST, &text), ("p.toml", "kind = \"bolt_series\"\n")]),
            Origin::BuiltIn,
        );
        assert_eq!(codes(r), ["ENV_INVALID"]);
        let r = Environment::admit(
            files(&[
                (MANIFEST, &text),
                ("p.toml", "kind = \"plate_series\"\nid = \"p\"\n"),
            ]),
            Origin::BuiltIn,
        );
        assert_eq!(r.unwrap().library_id("p.toml").as_deref(), Some("p"));
    }

    #[test]
    fn binary_files_and_bad_ids_are_refused() {
        let mut f = files(&[(MANIFEST, MINIMAL)]);
        f.insert("logo.png".into(), vec![0x89, b'P', b'N', b'G', 0, 0xff]);
        assert_eq!(
            codes(Environment::admit(f, Origin::BuiltIn)),
            ["ENV_INVALID"]
        );
        let text = MINIMAL.replace("id = \"x\"", "id = \"Br ABNT\"");
        assert_eq!(
            codes(Environment::admit(
                files(&[(MANIFEST, &text)]),
                Origin::BuiltIn
            )),
            ["ENV_INVALID"]
        );
    }

    #[test]
    fn a_missing_manifest_is_refused() {
        assert_eq!(
            codes(Environment::admit(
                files(&[("w.toml", "")]),
                Origin::BuiltIn
            )),
            ["ENV_INVALID"]
        );
    }

    #[test]
    fn a_folder_is_read_and_admitted() {
        let dir = std::env::temp_dir().join(format!("stcad-env-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), MINIMAL).unwrap();
        let env = read_folder(&dir).unwrap();
        assert_eq!(env.origin, Origin::Folder(dir.clone()));
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(read_folder(&dir).is_err());
    }

    #[test]
    fn shared_tables_are_served_once() {
        let texts = library_texts();
        let w = builtin()[0].file("w-shapes.toml").unwrap();
        assert_eq!(texts.iter().filter(|t| **t == w).count(), 1);
    }
}
