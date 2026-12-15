//! Plugins (RFC 0009): packages that add design codes, catalogs, components, generators and
//! exporters to StructureCraft without rebuilding it.
//!
//! A package is a folder with a `plugin.toml` manifest ([`manifest`]). Everything but catalogs
//! is served by one process per package, any executable that speaks JSON lines on
//! stdin/stdout ([`process`]); catalogs are plain TOML files. Packages are found in the folders
//! of the `STCAD_PLUGINS` environment variable (which may also hold the format-1 manifests of
//! one design code, as before) and in the **plugins folder**, `<config>/StructureCraft/plugins`
//! (`STCAD_HOME` replaces `<config>/StructureCraft`); `plugins.toml` beside it lists the
//! packages the user switched off. They are read once per process: [`registry`].
//!
//! Design codes: for each element StructureCraft writes one line
//! `{"protocol":2,"method":"check_member","code":…,"element":…,"props":…,"results":[…]}` (the
//! same data built-in codes receive) and reads one line `{"checks":[CheckResult…]}` or
//! `{"error":"…"}`. Checks come back with their calculation records and appear in tables,
//! reports and `explain` like the built-in ones; results that name another element are dropped.

pub mod manifest;
pub mod process;
pub mod requests;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use core_bim::MaterialFamily;
use design_codes::{CheckContext, CheckResult, DesignCode};
use serde::{Deserialize, Serialize};

pub use manifest::{LocalText, MIN_PLUGIN_API, Manifest, PLUGIN_API, Param, ParamKind};
pub use process::{PluginError, PluginProcess};

/// File name of a package manifest.
pub const MANIFEST: &str = "plugin.toml";

/// Where a package was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    /// The plugins folder: installed, can be removed.
    Installed,
    /// A folder of `STCAD_PLUGINS`.
    Env,
}

/// A package found on disk, loaded or not.
pub struct Package {
    /// The manifest's id, or the folder's name when the manifest cannot be read.
    pub id: String,
    pub manifest: Option<Manifest>,
    /// The folder its paths resolve from.
    pub dir: PathBuf,
    pub manifest_path: PathBuf,
    pub source: Source,
    /// Not switched off in `plugins.toml`.
    pub enabled: bool,
    /// Why it is not loaded: a broken manifest, a duplicate id, a code that clashes.
    pub error: Option<String>,
    process: Option<Arc<PluginProcess>>,
}

impl Package {
    /// Enabled and without errors: its contributions are available.
    pub fn active(&self) -> bool {
        self.enabled && self.error.is_none() && self.manifest.is_some()
    }

    /// Its process (packages with a command).
    pub fn process(&self) -> Option<&Arc<PluginProcess>> {
        self.process.as_ref()
    }

    /// The name in `locale`, or the id.
    pub fn name(&self, locale: &str) -> String {
        self.manifest
            .as_ref()
            .map(|m| m.name.get(locale).to_string())
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| self.id.clone())
    }

    /// The catalog files of its `catalogs` entries (folders give their `*.toml`, sorted).
    pub fn catalog_files(&self) -> Vec<PathBuf> {
        match &self.manifest {
            Some(m) => self.files_of(&m.catalogs),
            None => vec![],
        }
    }

    /// The environment folders it ships: each entry of `environments` that is an environment
    /// (it has an `environment.toml`), and the environments inside the others.
    pub fn environment_dirs(&self) -> Vec<PathBuf> {
        let Some(m) = &self.manifest else {
            return vec![];
        };
        let mut out = vec![];
        for e in &m.environments {
            let p = self.dir.join(e);
            if p.join("environment.toml").is_file() {
                out.push(p);
                continue;
            }
            let mut dirs: Vec<PathBuf> = std::fs::read_dir(&p)
                .into_iter()
                .flatten()
                .filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|d| d.join("environment.toml").is_file())
                .collect();
            dirs.sort();
            out.extend(dirs);
        }
        out
    }

    /// Its `[[extends]]`, with the text of each library (an unreadable file is reported on
    /// standard error and left out).
    pub fn extensions(&self) -> Vec<environment::files::Extension> {
        let Some(m) = &self.manifest else {
            return vec![];
        };
        m.extends
            .iter()
            .map(|x| environment::files::Extension {
                package: self.id.clone(),
                environment: x.environment.clone(),
                libraries: self
                    .files_of(&x.libraries)
                    .into_iter()
                    .filter_map(|f| match std::fs::read_to_string(&f) {
                        Ok(t) => Some((f.to_string_lossy().to_string(), t)),
                        Err(e) => {
                            eprintln!("plugin {}: {}: {e}", self.id, f.display());
                            None
                        }
                    })
                    .collect(),
            })
            .collect()
    }

    /// The files of package paths (folders give their `*.toml`, sorted).
    fn files_of(&self, paths: &[String]) -> Vec<PathBuf> {
        let mut out = vec![];
        for c in paths {
            let p = self.dir.join(c);
            if p.is_dir() {
                let mut files: Vec<PathBuf> = std::fs::read_dir(&p)
                    .into_iter()
                    .flatten()
                    .filter_map(|e| e.ok().map(|e| e.path()))
                    .filter(|f| f.extension().is_some_and(|x| x == "toml"))
                    .collect();
                files.sort();
                out.extend(files);
            } else {
                out.push(p);
            }
        }
        out
    }

    /// The package as JSON for `stcad plugin list --json` and MCP `list_plugins`, with the
    /// texts in `locale`.
    pub fn to_json(&self, locale: &str) -> serde_json::Value {
        let mut v = serde_json::json!({
            "id": self.id,
            "name": self.name(locale),
            "folder": self.dir.display().to_string(),
            "source": self.source,
            "enabled": self.enabled,
            "status": if self.error.is_some() { "broken" } else if self.enabled { "enabled" } else { "disabled" },
        });
        if let Some(e) = &self.error {
            v["error"] = e.clone().into();
        }
        let Some(m) = &self.manifest else { return v };
        let text = |t: &Option<LocalText>| t.as_ref().map(|t| t.get(locale).to_string());
        let params = |ps: &[Param]| -> serde_json::Value {
            ps.iter()
                .map(|p| {
                    let mut j = serde_json::to_value(p).unwrap_or_default();
                    j["label"] = p.label(locale).into();
                    if let Some(h) = &p.help {
                        j["help"] = h.get(locale).into();
                    }
                    j.as_object_mut().map(|o| o.remove("choice_labels"));
                    j
                })
                .collect()
        };
        v["version"] = m.version.clone().into();
        v["api_version"] = m.api_version.into();
        v["description"] = text(&m.description).into();
        v["authors"] = m.authors.clone().into();
        v["license"] = m.license.clone().into();
        v["homepage"] = m.homepage.clone().into();
        v["codes"] = m
            .codes
            .iter()
            .map(|c| serde_json::json!({"id": c.id, "family": c.family}))
            .collect();
        v["catalogs"] = self
            .catalog_files()
            .iter()
            .map(|f| f.display().to_string())
            .collect();
        v["environments"] = self
            .environment_dirs()
            .iter()
            .map(|f| f.display().to_string())
            .collect();
        v["extends"] = m
            .extends
            .iter()
            .map(|x| serde_json::json!({"environment": x.environment, "libraries": x.libraries}))
            .collect();
        v["components"] = m
            .components
            .iter()
            .map(|c| {
                serde_json::json!({
                    "id": format!("{}:{}", m.id, c.id), "name": c.name.get(locale),
                    "description": text(&c.description), "pick": c.pick,
                    "discipline": c.discipline, "prefix": Manifest::prefix_of(c),
                    "params": params(&c.params),
                })
            })
            .collect();
        v["generators"] = m
            .generators
            .iter()
            .map(|g| {
                serde_json::json!({
                    "id": format!("{}:{}", m.id, g.id), "name": g.name.get(locale),
                    "description": text(&g.description), "params": params(&g.params),
                })
            })
            .collect();
        v["exporters"] = m
            .exporters
            .iter()
            .map(|e| {
                serde_json::json!({
                    "id": format!("{}:{}", m.id, e.id), "name": e.name.get(locale),
                    "description": text(&e.description), "extensions": e.extensions,
                    "needs": e.needs,
                })
            })
            .collect();
        v
    }
}

/// The user's choices, `plugins.toml` beside the plugins folder.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default)]
    pub disabled: Vec<String>,
}

impl State {
    pub fn read(home: &Path) -> State {
        std::fs::read_to_string(home.join("plugins.toml"))
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn write(&self, home: &Path) -> Result<(), String> {
        std::fs::create_dir_all(home).map_err(|e| e.to_string())?;
        let text = format!(
            "# Plugins switched off (RFC 0009). Changes apply at the next start.\ndisabled = [{}]\n",
            self.disabled
                .iter()
                .map(|d| format!("{d:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        );
        std::fs::write(home.join("plugins.toml"), text).map_err(|e| e.to_string())
    }
}

/// StructureCraft's folder for user data: `STCAD_HOME`, else `StructureCraft` in the system's
/// configuration folder. `None` when neither can be found.
pub fn home() -> Option<PathBuf> {
    environment::files::home()
}

/// The plugins folder of a home.
pub fn plugins_dir(home: &Path) -> PathBuf {
    home.join("plugins")
}

/// Every package found, in load order.
#[derive(Default)]
pub struct Registry {
    pub packages: Vec<Package>,
    /// The home it was read from (installing and removing go there).
    pub home: Option<PathBuf>,
    codes: Vec<Arc<ExternalCode>>,
}

impl Registry {
    /// Reads the folders of `env_dirs` (as `STCAD_PLUGINS`), then the plugins folder of `home`.
    pub fn load(home: Option<&Path>, env_dirs: &[PathBuf]) -> Registry {
        let state = home.map(State::read).unwrap_or_default();
        let mut found: Vec<(PathBuf, Source)> = vec![];
        for dir in env_dirs {
            if dir.join(MANIFEST).is_file() {
                found.push((dir.join(MANIFEST), Source::Env));
                continue;
            }
            for p in sorted_entries(dir) {
                if p.is_dir() && p.join(MANIFEST).is_file() {
                    found.push((p.join(MANIFEST), Source::Env));
                } else if p.is_file() && p.extension().is_some_and(|x| x == "toml") {
                    found.push((p, Source::Env));
                }
            }
        }
        if let Some(h) = home {
            for p in sorted_entries(&plugins_dir(h)) {
                if p.is_dir() && p.join(MANIFEST).is_file() {
                    found.push((p.join(MANIFEST), Source::Installed));
                }
            }
        }
        let builtin: Vec<String> = crate::session::builtin_code_ids()
            .iter()
            .flat_map(|(id, aliases)| std::iter::once(*id).chain(aliases.iter().copied()))
            .map(str::to_string)
            .collect();
        let mut r = Registry {
            home: home.map(Path::to_path_buf),
            ..Default::default()
        };
        let mut code_names: Vec<String> = builtin.clone();
        for (path, source) in found {
            let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let stem = if path.file_name().is_some_and(|f| f == MANIFEST) {
                dir.file_name()
            } else {
                path.file_stem()
            }
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
            let parsed = std::fs::read_to_string(&path)
                .map_err(|e| e.to_string())
                .and_then(|t| Manifest::parse(&t, &stem));
            let mut pkg = Package {
                id: stem.clone(),
                manifest: None,
                dir: dir.clone(),
                manifest_path: path.clone(),
                source,
                enabled: true,
                error: None,
                process: None,
            };
            match parsed {
                Err(e) => pkg.error = Some(e),
                Ok(m) => {
                    pkg.id = m.id.clone();
                    pkg.enabled = !state.disabled.contains(&m.id);
                    if let Some(first) = r.packages.iter().find(|p| p.id == m.id) {
                        pkg.error = Some(format!(
                            "another package with id '{}' is already loaded from {}",
                            m.id,
                            first.dir.display()
                        ));
                    } else if pkg.enabled {
                        // codes must not shadow a built-in code or another plugin's
                        let names: Vec<String> = m
                            .codes
                            .iter()
                            .flat_map(|c| std::iter::once(&c.id).chain(&c.aliases))
                            .map(|s| s.to_ascii_lowercase())
                            .collect();
                        if let Some(n) = names.iter().find(|n| code_names.contains(n)) {
                            pkg.error = Some(format!(
                                "design code '{n}' is already provided by StructureCraft or another plugin"
                            ));
                        } else {
                            code_names.extend(names);
                        }
                    }
                    pkg.manifest = Some(m);
                }
            }
            if pkg.active() {
                let m = pkg.manifest.as_ref().expect("active");
                pkg.process = PluginProcess::of(m, &dir).map(Arc::new);
                for c in &m.codes {
                    let process = pkg.process.clone().expect("codes need a command");
                    r.codes.push(Arc::new(ExternalCode::new(c, process)));
                }
            }
            if let Some(e) = &pkg.error {
                eprintln!("plugin {}: {e}", path.display());
            }
            r.packages.push(pkg);
        }
        r
    }

    /// The packages whose contributions are available.
    pub fn active(&self) -> impl Iterator<Item = &Package> {
        self.packages.iter().filter(|p| p.active())
    }

    /// A package by id, loaded or not.
    pub fn package(&self, id: &str) -> Option<&Package> {
        self.packages.iter().find(|p| p.id == id)
    }

    /// An active package by id, with its manifest.
    pub fn active_package(&self, id: &str) -> Option<(&Package, &Manifest)> {
        self.package(id)
            .filter(|p| p.active())
            .and_then(|p| p.manifest.as_ref().map(|m| (p, m)))
    }

    /// The exporters of the active packages with a process, in package order.
    pub fn exporters(&self) -> Vec<(&Package, &manifest::ExporterDecl)> {
        self.active()
            .filter(|p| p.process().is_some())
            .filter_map(|p| p.manifest.as_ref().map(|m| (p, m)))
            .flat_map(|(p, m)| m.exporters.iter().map(move |e| (p, e)))
            .collect()
    }

    /// The first exporter writing files with extension `ext` (no dot, any case).
    pub fn exporter_for(&self, ext: &str) -> Option<(&Package, &manifest::ExporterDecl)> {
        self.exporters()
            .into_iter()
            .find(|(_, e)| e.extensions.iter().any(|x| x.eq_ignore_ascii_case(ext)))
    }

    /// The design codes of the active packages.
    pub fn codes(&self) -> &[Arc<ExternalCode>] {
        &self.codes
    }

    /// What the active packages bring to the environments: the folders they ship and their
    /// `[[extends]]` (RFC 0014, phase 7).
    pub fn environment_plugins(&self) -> environment::files::Plugins {
        let mut p = environment::files::Plugins::default();
        for pkg in self.active() {
            p.environments.extend(
                pkg.environment_dirs()
                    .into_iter()
                    .map(|d| (pkg.id.clone(), d)),
            );
            p.extensions.extend(pkg.extensions());
        }
        p
    }

    /// Every package as JSON (`stcad plugin list --json`, MCP `list_plugins`).
    pub fn to_json(&self, locale: &str) -> serde_json::Value {
        serde_json::json!({
            "plugins_folder": self.home.as_deref().map(|h| plugins_dir(h).display().to_string()),
            "packages": self.packages.iter().map(|p| p.to_json(locale)).collect::<Vec<_>>(),
        })
    }
}

fn sorted_entries(dir: &Path) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .collect();
    v.sort();
    v
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();

/// The packages of this process: read once, from `STCAD_PLUGINS` and the plugins folder. The
/// first call also hands what the packages bring to the environments (the environments they
/// ship and the libraries they add), so it must come before the environments are first read:
/// the CLI, the app and the MCP server call it at start, and every [`crate::Session`] does.
pub fn registry() -> &'static Registry {
    REGISTRY.get_or_init(|| {
        let env: Vec<PathBuf> = std::env::var_os("STCAD_PLUGINS")
            .map(|d| std::env::split_paths(&d).collect())
            .unwrap_or_default();
        adopt(Registry::load(home().as_deref(), &env))
    })
}

/// Makes `r` the registry of this process instead of the one [`registry`] would read (tests,
/// programs that embed StructureCraft). Refused once the registry is in use.
pub fn init_registry(r: Registry) -> Result<(), String> {
    let mut given = Some(r);
    REGISTRY.get_or_init(|| adopt(given.take().expect("once")));
    match given {
        None => Ok(()),
        Some(_) => Err("the plugin registry is already in use".into()),
    }
}

fn adopt(r: Registry) -> Registry {
    let p = r.environment_plugins();
    let brings = !p.environments.is_empty() || !p.extensions.is_empty();
    if !environment::files::set_plugins(p) && brings {
        eprintln!("plugins: the environments were read before the plugins; theirs are missing");
    }
    r
}

// ------------------------------------------------------------------ management

/// Installs the package in `src` (a folder with a `plugin.toml`) into the plugins folder of
/// `home`, enabled. An installed package with the same id is replaced only if `replace`.
pub fn install(home: &Path, src: &Path, replace: bool) -> Result<Manifest, String> {
    let manifest_path = src.join(MANIFEST);
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let m = Manifest::parse(&text, "")?;
    if m.format < 2 {
        return Err("only format-2 packages (plugin.toml) can be installed".into());
    }
    let dest = plugins_dir(home).join(&m.id);
    let src_abs = std::fs::canonicalize(src).map_err(|e| e.to_string())?;
    if dest.exists() {
        if std::fs::canonicalize(&dest).is_ok_and(|d| d == src_abs) {
            return Err(format!("{} is already the installed copy", src.display()));
        }
        if !replace {
            return Err(format!(
                "'{}' is already installed in {}: replace it to update it",
                m.id,
                dest.display()
            ));
        }
        std::fs::remove_dir_all(&dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    }
    copy_dir(&src_abs, &dest).map_err(|e| format!("copying to {}: {e}", dest.display()))?;
    set_enabled(home, &m.id, true)?;
    Ok(m)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let name = e.file_name();
        if [".git", "__pycache__", "target", "node_modules"]
            .iter()
            .any(|s| name == *s)
        {
            continue;
        }
        let ty = e.file_type()?;
        if ty.is_dir() {
            copy_dir(&e.path(), &to.join(&name))?;
        } else if ty.is_file() {
            std::fs::copy(e.path(), to.join(&name))?;
        }
    }
    Ok(())
}

/// Removes an installed package (only those in the plugins folder).
pub fn remove(home: &Path, id: &str) -> Result<(), String> {
    let dir = plugins_dir(home).join(id);
    if !dir.join(MANIFEST).is_file() || id.is_empty() || id.contains(['/', '\\', '.']) {
        return Err(format!(
            "'{id}' is not installed in {}",
            plugins_dir(home).display()
        ));
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut s = State::read(home);
    if s.disabled.iter().any(|d| d == id) {
        s.disabled.retain(|d| d != id);
        s.write(home)?;
    }
    Ok(())
}

/// Switches a package on or off (it may live in the plugins folder or in `STCAD_PLUGINS`).
pub fn set_enabled(home: &Path, id: &str, on: bool) -> Result<(), String> {
    let mut s = State::read(home);
    let had = s.disabled.iter().any(|d| d == id);
    if on && had {
        s.disabled.retain(|d| d != id);
    } else if !on && !had {
        s.disabled.push(id.to_string());
        s.disabled.sort();
    } else {
        return Ok(());
    }
    s.write(home)
}

/// What `stcad plugin check` found.
pub struct CheckReport {
    pub manifest: Manifest,
    /// Files of `catalogs` and whether each one reads.
    pub catalogs: Vec<(PathBuf, Result<(), String>)>,
    /// Whether the process started and answered `hello` (any JSON reply, even an error).
    pub process: Option<Result<(), String>>,
}

/// Checks a package folder without installing it: the manifest, its catalogs, and whether its
/// process starts and answers.
pub fn check(dir: &Path) -> Result<CheckReport, String> {
    let (manifest_path, stem) = if dir.is_file() {
        (
            dir.to_path_buf(),
            dir.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
    } else {
        (
            dir.join(MANIFEST),
            dir.file_name()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default(),
        )
    };
    let text = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("{}: {e}", manifest_path.display()))?;
    let manifest = Manifest::parse(&text, &stem)?;
    let root = manifest_path
        .parent()
        .unwrap_or(Path::new("."))
        .to_path_buf();
    let pkg = Package {
        id: manifest.id.clone(),
        manifest: Some(manifest.clone()),
        dir: root.clone(),
        manifest_path,
        source: Source::Env,
        enabled: true,
        error: None,
        process: None,
    };
    let catalogs = pkg
        .catalog_files()
        .into_iter()
        .map(|f| {
            let r = std::fs::read_to_string(&f)
                .map_err(|e| e.to_string())
                .and_then(|t| steel_domain::catalog::parse(&t).map(|_| ()));
            (f, r)
        })
        .collect();
    let process = PluginProcess::of(&manifest, &root).map(|p| {
        let p = p.with_timeout(std::time::Duration::from_secs(20));
        match p.request(serde_json::json!({"method": "hello"})) {
            Ok(_) | Err(PluginError::Reply(_)) => Ok(()),
            Err(PluginError::Process(e)) => Err(e),
        }
    });
    Ok(CheckReport {
        manifest,
        catalogs,
        process,
    })
}

// ------------------------------------------------------------------ design codes

/// A design code served by a package's process.
pub struct ExternalCode {
    id: &'static str,
    aliases: &'static [&'static str],
    family: MaterialFamily,
    process: Arc<PluginProcess>,
}

impl ExternalCode {
    fn new(c: &manifest::CodeDecl, process: Arc<PluginProcess>) -> Self {
        // codes live for the whole program (the registry is read once): leak the few strings
        // the trait wants as 'static
        let id: &'static str = Box::leak(c.id.to_ascii_lowercase().into_boxed_str());
        let aliases: Vec<&'static str> = c
            .aliases
            .iter()
            .map(|a| &*Box::leak(a.to_ascii_lowercase().into_boxed_str()))
            .collect();
        ExternalCode {
            id,
            aliases: Box::leak(aliases.into_boxed_slice()),
            family: if c.family == "concrete" {
                MaterialFamily::Concrete
            } else {
                MaterialFamily::Steel
            },
            process,
        }
    }
}

impl DesignCode for ExternalCode {
    fn id(&self) -> &'static str {
        self.id
    }
    fn aliases(&self) -> &'static [&'static str] {
        self.aliases
    }
    fn family(&self) -> MaterialFamily {
        self.family
    }
    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        let req = serde_json::json!({
            "method": "check_member",
            "code": self.id,
            "element": ctx.element,
            "props": ctx.props,
            "results": ctx.results,
        });
        match self.process.request(req) {
            Ok(v) => {
                let checks: Vec<CheckResult> = v
                    .get("checks")
                    .cloned()
                    .and_then(|c| serde_json::from_value(c).ok())
                    .unwrap_or_default();
                checks
                    .into_iter()
                    .filter(|c| c.element == ctx.element.id)
                    .collect()
            }
            Err(e) => {
                eprintln!("{e}");
                vec![]
            }
        }
    }
}

/// A shared plugin code in a session's code registry (which owns its codes).
pub(crate) struct SharedCode(pub Arc<ExternalCode>);

impl DesignCode for SharedCode {
    fn id(&self) -> &'static str {
        self.0.id()
    }
    fn aliases(&self) -> &'static [&'static str] {
        self.0.aliases()
    }
    fn family(&self) -> MaterialFamily {
        self.0.family()
    }
    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        self.0.check_member(ctx)
    }
}

#[cfg(test)]
mod tests;
