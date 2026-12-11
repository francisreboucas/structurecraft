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
    /// Standards of the region that are not implemented yet (shown to the user).
    #[serde(default)]
    pub planned: Vec<String>,
}

impl Codes {
    /// Every code id, steel first.
    pub fn ids(&self) -> Vec<&str> {
        [&self.steel, &self.concrete]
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
    /// The engine that builds the combinations: `nbr8681`, `asce7-lrfd`, `en1990`, `is875`.
    pub engine: String,
    /// Name of the rule, for display ("ABNT NBR 8681").
    #[serde(default)]
    pub name: String,
}

/// The materials offered, by name; the first of each list is the default of new members.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Materials {
    #[serde(default)]
    pub steel: Vec<String>,
    #[serde(default)]
    pub concrete: Vec<String>,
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
        ] {
            if let Some(f) = f {
                v.push((f.as_str(), kind));
            }
        }
        v.extend(self.detailing.iter().map(|f| (f.as_str(), "detailing")));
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
    /// Whose hole table applies: `nbr8800`, `aisc360`, `en1090`.
    #[serde(default)]
    pub holes: Option<String>,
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
            .libraries
            .listed()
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
        let listed = spec.libraries.listed();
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

/// Every library text of the built-in environments, in list order, each distinct text once
/// (a table copied into several environments is the same table).
pub fn builtin_library_texts() -> Vec<&'static str> {
    let mut out: Vec<&'static str> = vec![];
    for env in builtin() {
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

/// The built-in library texts of the given kinds.
pub fn builtin_library_texts_of(kinds: &[&str]) -> Vec<&'static str> {
    builtin_library_texts()
        .into_iter()
        .filter(|t| library_kind(t).is_some_and(|k| kinds.contains(&k.as_str())))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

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

    #[test]
    fn every_built_in_environment_is_admitted() {
        let (ok, bad) = admit_embedded();
        assert!(bad.is_empty(), "{bad:?}");
        let ids: Vec<&str> = ok.iter().map(|e| e.id()).collect();
        assert_eq!(ids, ["brazil", "usa", "europe", "india"]);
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
        let texts = builtin_library_texts();
        let w = builtin()[0].file("w-shapes.toml").unwrap();
        assert_eq!(texts.iter().filter(|t| **t == w).count(), 1);
    }
}
