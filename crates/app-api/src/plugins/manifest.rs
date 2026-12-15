//! The plugin manifest (RFC 0009): `plugin.toml`, format 2, and the format-1 manifests that
//! declare one design code.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The plugin API this build implements: what a package may count on, the manifest's meaning,
/// the request protocol and the `structurecraft` Python module together. It goes up when a
/// released version changes one of them so that a package written for the previous one may no
/// longer work. 1: StructureCraft 0.1.0 and 0.2.0. 2: since 0.3.0 (RFC 0014, phase 7: catalogs
/// offered only where an `[[extends]]` adds them, `workspaces` retired).
pub const PLUGIN_API: u32 = 2;

/// The oldest plugin API this build still serves. A package declaring an older one is refused,
/// with what changed since.
pub const MIN_PLUGIN_API: u32 = 2;

/// Text shown to people: one string, or one per locale (`{ en-US = "…", pt-BR = "…" }`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum LocalText {
    Plain(String),
    Locales(BTreeMap<String, String>),
}

impl Default for LocalText {
    fn default() -> Self {
        LocalText::Plain(String::new())
    }
}

impl LocalText {
    /// The text in `locale`, else in en-US, else in any locale.
    pub fn get(&self, locale: &str) -> &str {
        match self {
            LocalText::Plain(s) => s,
            LocalText::Locales(m) => m
                .get(locale)
                .or_else(|| m.get("en-US"))
                .or_else(|| m.values().next())
                .map(String::as_str)
                .unwrap_or(""),
        }
    }

    fn is_blank(&self) -> bool {
        self.get("en-US").trim().is_empty()
    }
}

/// What kind of value a parameter takes, and so which widget the app shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParamKind {
    /// A length in m.
    Length,
    Number,
    Integer,
    Bool,
    /// One of `choices`.
    Choice,
    Text,
    /// A section designation of the workspace's catalogs (or a parametric section's name).
    Section,
    /// A material grade.
    Material,
    /// A panel designation of the workspace's panel series.
    Panel,
}

/// A parameter of a component or generator.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Param {
    pub key: String,
    #[serde(rename = "type")]
    pub kind: ParamKind,
    #[serde(default)]
    pub default: Option<Value>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default)]
    pub choices: Vec<String>,
    /// Names of the choices shown to people, by choice.
    #[serde(default)]
    pub choice_labels: BTreeMap<String, LocalText>,
    #[serde(default)]
    pub label: Option<LocalText>,
    #[serde(default)]
    pub help: Option<LocalText>,
    /// May be left out (no default, and the plugin receives `null`).
    #[serde(default)]
    pub optional: bool,
}

impl Param {
    /// The label in `locale`, or the key.
    pub fn label(&self, locale: &str) -> String {
        self.label
            .as_ref()
            .map(|l| l.get(locale).to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| self.key.clone())
    }

    /// A value checked against the parameter's type and bounds, in its canonical JSON form
    /// (numbers given as strings are refused; integers stay integers).
    pub fn check(&self, v: &Value) -> Result<Value, String> {
        let who = &self.key;
        let num = |v: &Value| -> Result<f64, String> {
            v.as_f64()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("{who}: expected a number, got {v}"))
        };
        let bounded = |x: f64| -> Result<(), String> {
            if let Some(lo) = self.min
                && x < lo
            {
                return Err(format!("{who}: {x} is below the minimum {lo}"));
            }
            if let Some(hi) = self.max
                && x > hi
            {
                return Err(format!("{who}: {x} is above the maximum {hi}"));
            }
            Ok(())
        };
        match self.kind {
            ParamKind::Length | ParamKind::Number => {
                let x = num(v)?;
                bounded(x)?;
                Ok(Value::from(x))
            }
            ParamKind::Integer => {
                let x = v
                    .as_i64()
                    .or_else(|| v.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64))
                    .ok_or_else(|| format!("{who}: expected an integer, got {v}"))?;
                bounded(x as f64)?;
                Ok(Value::from(x))
            }
            ParamKind::Bool => v
                .as_bool()
                .map(Value::from)
                .ok_or_else(|| format!("{who}: expected true or false, got {v}")),
            ParamKind::Choice => {
                let s = v
                    .as_str()
                    .ok_or_else(|| format!("{who}: expected one of {:?}", self.choices))?;
                if self.choices.iter().any(|c| c == s) {
                    Ok(Value::from(s))
                } else {
                    Err(format!("{who}: '{s}' is not one of {:?}", self.choices))
                }
            }
            ParamKind::Text | ParamKind::Section | ParamKind::Material | ParamKind::Panel => v
                .as_str()
                .map(Value::from)
                .ok_or_else(|| format!("{who}: expected text, got {v}")),
        }
    }

    /// Parses a value typed on the command line (`--param span=12`).
    pub fn parse_text(&self, s: &str) -> Result<Value, String> {
        let v = match self.kind {
            ParamKind::Length | ParamKind::Number | ParamKind::Integer => {
                let x: f64 = s
                    .trim()
                    .parse()
                    .map_err(|_| format!("{}: '{s}' is not a number", self.key))?;
                Value::from(x)
            }
            ParamKind::Bool => match s.trim() {
                "true" | "yes" | "1" => Value::from(true),
                "false" | "no" | "0" => Value::from(false),
                _ => return Err(format!("{}: '{s}' is not true or false", self.key)),
            },
            _ => Value::from(s),
        };
        self.check(&v)
    }
}

/// Fills in the defaults of `params` and checks every value: unknown keys, a missing value
/// without a default and a value of the wrong type are errors.
pub fn fill_params(
    decl: &[Param],
    given: &Map<String, Value>,
) -> Result<Map<String, Value>, String> {
    if let Some(k) = given.keys().find(|k| !decl.iter().any(|p| &p.key == *k)) {
        let known: Vec<&str> = decl.iter().map(|p| p.key.as_str()).collect();
        return Err(format!(
            "unknown parameter '{k}' (known: {})",
            known.join(", ")
        ));
    }
    let mut out = Map::new();
    for p in decl {
        let v = match given.get(&p.key).filter(|v| !v.is_null()) {
            Some(v) => p.check(v)?,
            None => match &p.default {
                Some(d) => p.check(d)?,
                None if p.optional => Value::Null,
                None => return Err(format!("parameter '{}' is required", p.key)),
            },
        };
        out.insert(p.key.clone(), v);
    }
    Ok(out)
}

/// A design code of a package (as today's format-1 manifest).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodeDecl {
    pub id: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    /// steel | concrete
    pub family: String,
    /// Retired (RFC 0014, phase 7): read so older manifests still load, and ignored. A code is
    /// used where an environment names it under `[codes]`.
    #[serde(default, skip_serializing)]
    pub workspaces: Vec<String>,
}

/// Libraries a package adds to an environment (`[[extends]]`, RFC 0014 §3): sections and
/// detailing rules, files of the package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExtendsDecl {
    /// The environment's id.
    pub environment: String,
    /// Files or folders (their `*.toml`) of the package.
    pub libraries: Vec<String>,
}

/// A parametric assembly of a package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComponentDecl {
    pub id: String,
    /// What the user picks: as the built-in items (`two_points`, `column`…) or `none`.
    #[serde(default = "pick_none")]
    pub pick: String,
    /// steel | concrete | general
    #[serde(default = "discipline_general")]
    pub discipline: String,
    /// Mark prefix of its components; the id's first letters when omitted.
    #[serde(default)]
    pub prefix: String,
    pub name: LocalText,
    #[serde(default)]
    pub description: Option<LocalText>,
    #[serde(default, rename = "param")]
    pub params: Vec<Param>,
}

/// A one-shot model generator of a package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratorDecl {
    pub id: String,
    pub name: LocalText,
    #[serde(default)]
    pub description: Option<LocalText>,
    #[serde(default, rename = "param")]
    pub params: Vec<Param>,
}

/// An output format of a package.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExporterDecl {
    pub id: String,
    pub name: LocalText,
    #[serde(default)]
    pub description: Option<LocalText>,
    /// File extensions it writes, without the dot.
    pub extensions: Vec<String>,
    /// What StructureCraft computes and sends with the model: `analysis`, `checks`.
    #[serde(default)]
    pub needs: Vec<String>,
}

fn pick_none() -> String {
    "none".into()
}
fn discipline_general() -> String {
    "general".into()
}

/// The picks a component may ask for (the built-in items' and `none`).
pub const PICKS: [&str; 8] = [
    "none",
    "beam_end",
    "two_beams",
    "brace_end",
    "column",
    "two_columns",
    "two_points",
    "supports",
];

/// A package manifest (format 2), or a format-1 manifest read into one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    /// The plugin API the package was written for ([`PLUGIN_API`]). Optional, so manifests
    /// written before it existed still load; `stcad plugin check` warns when it is missing.
    #[serde(default)]
    pub api_version: Option<u32>,
    pub id: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub name: LocalText,
    #[serde(default)]
    pub description: Option<LocalText>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default)]
    pub license: Option<String>,
    #[serde(default)]
    pub homepage: Option<String>,
    /// The process serving codes, components, generators and exporters.
    #[serde(default)]
    pub command: Vec<String>,
    /// Or a Python file (relative to the manifest) served by the embedded interpreter: each
    /// request calls its function named like the method.
    #[serde(default)]
    pub script: Option<String>,
    /// Catalog files or folders, relative to the manifest, that `stcad plugin check` reads. Since
    /// RFC 0014 (phase 7) an environment offers them only when an `[[extends]]` adds them to it.
    #[serde(default)]
    pub catalogs: Vec<String>,
    /// Environment folders the package ships: each an environment, or a folder of them.
    #[serde(default)]
    pub environments: Vec<String>,
    #[serde(default)]
    pub extends: Vec<ExtendsDecl>,
    #[serde(default, rename = "code")]
    pub codes: Vec<CodeDecl>,
    #[serde(default, rename = "component")]
    pub components: Vec<ComponentDecl>,
    #[serde(default, rename = "generator")]
    pub generators: Vec<GeneratorDecl>,
    #[serde(default, rename = "exporter")]
    pub exporters: Vec<ExporterDecl>,
}

/// Format 1: one design code per file (before RFC 0009).
#[derive(Deserialize)]
struct ManifestV1 {
    format: u32,
    id: String,
    #[serde(default)]
    aliases: Vec<String>,
    family: String,
    #[serde(default)]
    workspaces: Vec<String>,
    command: Vec<String>,
}

fn package_id_ok(s: &str) -> bool {
    let mut c = s.chars();
    c.next()
        .is_some_and(|f| f.is_ascii_lowercase() || f.is_ascii_digit())
        && c.all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '-')
}

fn item_id_ok(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
}

impl Manifest {
    /// Reads a manifest. `stem` names a format-1 package (its file name), whose id is not in
    /// the file.
    pub fn parse(text: &str, stem: &str) -> Result<Manifest, String> {
        let raw: toml::Table = toml::from_str(text).map_err(|e| e.to_string())?;
        let format = raw
            .get("format")
            .and_then(|f| f.as_integer())
            .ok_or("the manifest needs `format`")?;
        let m = match format {
            1 => {
                let v1: ManifestV1 = toml::from_str(text).map_err(|e| e.to_string())?;
                let id: String = stem
                    .to_ascii_lowercase()
                    .chars()
                    .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                    .collect();
                Manifest {
                    format: v1.format,
                    api_version: None,
                    name: LocalText::Plain(stem.to_string()),
                    id,
                    version: String::new(),
                    description: None,
                    authors: vec![],
                    license: None,
                    homepage: None,
                    command: v1.command,
                    script: None,
                    catalogs: vec![],
                    environments: vec![],
                    extends: vec![],
                    codes: vec![CodeDecl {
                        id: v1.id,
                        aliases: v1.aliases,
                        family: v1.family,
                        workspaces: v1.workspaces,
                    }],
                    components: vec![],
                    generators: vec![],
                    exporters: vec![],
                }
            }
            2 => toml::from_str(text).map_err(|e| e.to_string())?,
            f => return Err(format!("unsupported plugin format {f}")),
        };
        m.validate()?;
        Ok(m)
    }

    /// What `stcad plugin check` points out without refusing the package: a format-2 manifest
    /// that does not say which plugin API it was written for.
    pub fn warnings(&self) -> Vec<String> {
        let mut w = vec![];
        if self.format >= 2 && self.api_version.is_none() {
            w.push(format!(
                "no api_version: add `api_version = {PLUGIN_API}` once the package works with \
                 this StructureCraft, so a later build that changes the plugin API can say so \
                 instead of misbehaving"
            ));
        }
        w
    }

    /// Checks every rule of RFC 0009 that the manifest alone can tell.
    pub fn validate(&self) -> Result<(), String> {
        if !package_id_ok(&self.id) {
            return Err(format!(
                "id '{}': use lowercase letters, digits and '-'",
                self.id
            ));
        }
        let id = &self.id;
        match self.api_version {
            Some(v) if v > PLUGIN_API => {
                return Err(format!(
                    "{id}: written for plugin API {v}, and this StructureCraft serves API \
                     {PLUGIN_API}: update StructureCraft"
                ));
            }
            Some(0) => return Err(format!("{id}: api_version starts at 1")),
            Some(v) if v < MIN_PLUGIN_API => {
                return Err(format!(
                    "{id}: written for plugin API {v}, which this StructureCraft no longer \
                     serves (since 0.3.0 `catalogs` are offered only where an `[[extends]]` \
                     adds them, and `workspaces` is ignored): review the package, then set \
                     api_version = {PLUGIN_API}"
                ));
            }
            _ => {}
        }
        let needs_process = !self.codes.is_empty()
            || !self.components.is_empty()
            || !self.generators.is_empty()
            || !self.exporters.is_empty();
        if needs_process && self.command.is_empty() && self.script.is_none() {
            return Err(format!(
                "{id}: a `command` or a `script` is needed to serve its contributions"
            ));
        }
        if !self.command.is_empty() && self.script.is_some() {
            return Err(format!("{id}: give a `command` or a `script`, not both"));
        }
        if let Some(s) = &self.script
            && (s.trim().is_empty() || std::path::Path::new(s).is_absolute())
        {
            return Err(format!(
                "{id}: `script` is a Python file in the package (\"main.py\")"
            ));
        }
        if !needs_process
            && self.catalogs.is_empty()
            && self.environments.is_empty()
            && self.extends.is_empty()
        {
            return Err(format!("{id}: the package provides nothing"));
        }
        let unique = |kind: &str, ids: Vec<&str>| -> Result<(), String> {
            for (i, x) in ids.iter().enumerate() {
                if !item_id_ok(x) {
                    return Err(format!(
                        "{id}: {kind} id '{x}': use lowercase letters, digits and '_'"
                    ));
                }
                if ids[..i].contains(x) {
                    return Err(format!("{id}: two {kind}s are named '{x}'"));
                }
            }
            Ok(())
        };
        for c in &self.codes {
            if c.id.trim().is_empty() {
                return Err(format!("{id}: a code needs an id"));
            }
            if !matches!(c.family.as_str(), "steel" | "concrete") {
                return Err(format!(
                    "{id}: code {}: family must be steel or concrete, not '{}'",
                    c.id, c.family
                ));
            }
        }
        unique(
            "component",
            self.components.iter().map(|c| c.id.as_str()).collect(),
        )?;
        unique(
            "generator",
            self.generators.iter().map(|c| c.id.as_str()).collect(),
        )?;
        unique(
            "exporter",
            self.exporters.iter().map(|c| c.id.as_str()).collect(),
        )?;
        for c in &self.components {
            let who = format!("{id}:{}", c.id);
            if !PICKS.contains(&c.pick.as_str()) {
                return Err(format!("{who}: pick must be one of {}", PICKS.join(", ")));
            }
            if !matches!(c.discipline.as_str(), "steel" | "concrete" | "general") {
                return Err(format!(
                    "{who}: discipline must be steel, concrete or general"
                ));
            }
            if !c.prefix.chars().all(|ch| ch.is_ascii_alphanumeric()) {
                return Err(format!("{who}: the prefix takes letters and digits only"));
            }
            if c.name.is_blank() {
                return Err(format!("{who}: needs a name"));
            }
            check_params(&who, &c.params)?;
        }
        for g in &self.generators {
            let who = format!("{id}:{}", g.id);
            if g.name.is_blank() {
                return Err(format!("{who}: needs a name"));
            }
            check_params(&who, &g.params)?;
        }
        for e in &self.exporters {
            let who = format!("{id}:{}", e.id);
            if e.name.is_blank() {
                return Err(format!("{who}: needs a name"));
            }
            if e.extensions.is_empty()
                || e.extensions
                    .iter()
                    .any(|x| x.is_empty() || x.starts_with('.') || x.contains(['/', '\\']))
            {
                return Err(format!(
                    "{who}: list its file extensions without the dot (\"csv\")"
                ));
            }
            if let Some(n) = e
                .needs
                .iter()
                .find(|n| !matches!(n.as_str(), "analysis" | "checks"))
            {
                return Err(format!("{who}: needs '{n}': use analysis or checks"));
            }
        }
        let paths = self
            .catalogs
            .iter()
            .map(|c| ("catalog", c))
            .chain(self.environments.iter().map(|c| ("environment", c)))
            .chain(
                self.extends
                    .iter()
                    .flat_map(|x| x.libraries.iter().map(|c| ("library", c))),
            );
        for (what, c) in paths {
            let p = std::path::Path::new(c);
            if p.is_absolute() || p.components().any(|c| c == std::path::Component::ParentDir) {
                return Err(format!(
                    "{id}: {what} '{c}' must be a path inside the package"
                ));
            }
        }
        for x in &self.extends {
            if x.environment.trim().is_empty() || x.libraries.is_empty() {
                return Err(format!(
                    "{id}: an [[extends]] names an environment and its libraries"
                ));
            }
        }
        Ok(())
    }

    /// The component's mark prefix: its own, or the first letters of its id.
    pub fn prefix_of(c: &ComponentDecl) -> String {
        if !c.prefix.is_empty() {
            return c.prefix.to_ascii_uppercase();
        }
        let p: String =
            c.id.chars()
                .filter(|ch| ch.is_ascii_alphabetic())
                .take(3)
                .collect::<String>()
                .to_ascii_uppercase();
        if p.is_empty() { "PG".into() } else { p }
    }

    pub fn component(&self, id: &str) -> Option<&ComponentDecl> {
        self.components.iter().find(|c| c.id == id)
    }
    pub fn generator(&self, id: &str) -> Option<&GeneratorDecl> {
        self.generators.iter().find(|c| c.id == id)
    }
    pub fn exporter(&self, id: &str) -> Option<&ExporterDecl> {
        self.exporters.iter().find(|c| c.id == id)
    }

    /// A short list of what the package provides: "2 codes, 1 component, catalogs".
    pub fn provides(&self) -> Vec<(&'static str, usize)> {
        [
            ("code", self.codes.len()),
            ("catalog", self.catalogs.len()),
            ("environment", self.environments.len()),
            ("extension", self.extends.len()),
            ("component", self.components.len()),
            ("generator", self.generators.len()),
            ("exporter", self.exporters.len()),
        ]
        .into_iter()
        .filter(|(_, n)| *n > 0)
        .collect()
    }
}

fn check_params(who: &str, params: &[Param]) -> Result<(), String> {
    for (i, p) in params.iter().enumerate() {
        if !item_id_ok(&p.key) {
            return Err(format!(
                "{who}: parameter '{}': use lowercase letters, digits and '_'",
                p.key
            ));
        }
        if params[..i].iter().any(|q| q.key == p.key) {
            return Err(format!("{who}: two parameters are named '{}'", p.key));
        }
        if p.kind == ParamKind::Choice && p.choices.is_empty() {
            return Err(format!("{who}: parameter '{}' needs its choices", p.key));
        }
        if let (Some(lo), Some(hi)) = (p.min, p.max)
            && lo > hi
        {
            return Err(format!("{who}: parameter '{}': min is above max", p.key));
        }
        if let Some(d) = &p.default {
            p.check(d)
                .map_err(|e| format!("{who}: the default of {e}"))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL: &str = r#"
format = 2
api_version = 2
id = "acme-trusses"
version = "1.2.0"
name = "ACME trusses"
command = ["python", "main.py"]
catalogs = ["catalogs"]

[[code]]
id = "demo:2024"
family = "steel"
workspaces = ["*"]

[[component]]
id = "warren"
pick = "two_points"
discipline = "steel"
prefix = "TRW"
name = { en-US = "Warren truss", pt-BR = "Treliça Warren" }
  [[component.param]]
  key = "depth"
  type = "length"
  default = 1.2
  min = 0.3
  [[component.param]]
  key = "web"
  type = "choice"
  choices = ["warren", "pratt"]
  default = "warren"

[[generator]]
id = "portal"
name = "Portal"

[[exporter]]
id = "csv"
name = "CSV"
extensions = ["csv"]
needs = ["analysis"]
"#;

    #[test]
    fn a_full_manifest_reads() {
        let m = Manifest::parse(FULL, "x").unwrap();
        assert_eq!(m.id, "acme-trusses");
        assert_eq!(m.components[0].name.get("pt-BR"), "Treliça Warren");
        assert_eq!(m.components[0].name.get("es-ES"), "Warren truss");
        assert_eq!(m.generators[0].name.get("pt-BR"), "Portal");
        assert_eq!(m.provides().len(), 5);
        assert_eq!(Manifest::prefix_of(&m.components[0]), "TRW");
    }

    #[test]
    fn format_1_reads_as_a_package_with_one_code() {
        let m = Manifest::parse(
            "format = 1\nid = \"demo-asd:2024\"\nfamily = \"steel\"\ncommand = [\"python\", \"asd.py\"]",
            "demo-asd",
        )
        .unwrap();
        assert_eq!(m.id, "demo-asd");
        assert_eq!(m.codes[0].id, "demo-asd:2024");
    }

    #[test]
    fn broken_manifests_say_why() {
        let bad = |from: &str, to: &str, why: &str| {
            let e = Manifest::parse(&FULL.replacen(from, to, 1), "x").unwrap_err();
            assert!(e.contains(why), "{e}");
        };
        bad(
            "id = \"acme-trusses\"",
            "id = \"Acme Trusses\"",
            "lowercase",
        );
        bad("format = 2", "format = 3", "unsupported");
        bad("command = [\"python\", \"main.py\"]", "", "command");
        bad(
            "family = \"steel\"",
            "family = \"wood\"",
            "steel or concrete",
        );
        bad(
            "pick = \"two_points\"",
            "pick = \"three_points\"",
            "pick must be",
        );
        bad("default = 1.2", "default = 0.1", "below the minimum");
        bad(
            "choices = [\"warren\", \"pratt\"]",
            "choices = []",
            "needs its choices",
        );
        bad(
            "extensions = [\"csv\"]",
            "extensions = [\".csv\"]",
            "without the dot",
        );
        bad(
            "needs = [\"analysis\"]",
            "needs = [\"coffee\"]",
            "use analysis or checks",
        );
        bad(
            "catalogs = [\"catalogs\"]",
            "catalogs = [\"../etc\"]",
            "inside the package",
        );
        bad("id = \"portal\"", "id = \"Portal\"", "generator id");
        bad(
            "api_version = 2",
            "api_version = 3",
            "update StructureCraft",
        );
        bad("api_version = 2", "api_version = 1", "no longer");
        bad("api_version = 2", "api_version = 0", "starts at 1");
    }

    #[test]
    fn the_api_version_is_optional_but_pointed_out() {
        let m = Manifest::parse(FULL, "x").unwrap();
        assert_eq!(m.api_version, Some(PLUGIN_API));
        assert!(m.warnings().is_empty());
        let m = Manifest::parse(&FULL.replacen("api_version = 2\n", "", 1), "x").unwrap();
        assert_eq!(m.api_version, None);
        assert!(m.warnings()[0].contains("api_version"));
        let v1 = Manifest::parse(
            "format = 1\nid = \"demo-asd:2024\"\nfamily = \"steel\"\ncommand = [\"python\", \"asd.py\"]",
            "demo-asd",
        )
        .unwrap();
        assert!(v1.warnings().is_empty());
    }

    #[test]
    fn params_are_filled_and_checked() {
        let m = Manifest::parse(FULL, "x").unwrap();
        let decl = &m.components[0].params;
        let given = serde_json::json!({"depth": 2}).as_object().unwrap().clone();
        let p = fill_params(decl, &given).unwrap();
        assert_eq!(p["depth"], 2.0);
        assert_eq!(p["web"], "warren");
        let e = fill_params(decl, serde_json::json!({"span": 1}).as_object().unwrap()).unwrap_err();
        assert!(e.contains("unknown parameter 'span'"), "{e}");
        let e = fill_params(
            decl,
            serde_json::json!({"web": "howe"}).as_object().unwrap(),
        )
        .unwrap_err();
        assert!(e.contains("not one of"), "{e}");
        assert_eq!(decl[0].parse_text("1.5").unwrap(), 1.5);
        assert!(decl[0].parse_text("deep").is_err());
    }
}
