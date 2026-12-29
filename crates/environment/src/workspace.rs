//! Regional workspaces. Structural engineering is regulated locally: Brazil works with ABNT
//! standards, the United States with ASCE/AISC/ACI and US customary units, Europe with the
//! Eurocodes, India with the IS codes, and so on. A workspace bundles what changes from region
//! to region: design codes, load combination rules, units, materials, section catalogs and
//! naming conventions. The project file stores its workspace and the app loads it.
//!
//! Since RFC 0014 a workspace is not written in the code: it is built from an **environment**,
//! a folder of readable TOML files (`environments/<id>/`, served by `environment_files`).
//! Adding a region is adding a folder. What stays here is the link from the environment's
//! names to the code that computes: the combination engines and the hole tables.

use std::sync::OnceLock;

use core_bim::{Combination, CombinationSettings, LoadCase};
use design_codes::combinations;
use environment_files::Environment;
use i18n::UnitSystem;
use serde::Serialize;
use steel_domain::fasteners::BoltSystem;
use steel_domain::holes::HoleCode;

#[derive(Debug, Clone, Serialize)]
pub struct Workspace {
    /// The environment's id, as its manifest gives it.
    pub id: &'static str,
    /// The id project files and plugins knew before RFC 0014: the environment's first alias,
    /// else its id.
    pub legacy_id: &'static str,
    /// Name and one-line description, in the environment's default language; see
    /// [`Workspace::title_in`] for the translations.
    pub title: &'static str,
    pub description: &'static str,
    /// Default units of the region.
    pub units: UnitSystem,
    /// Locale suggested for new projects.
    pub locale: &'static str,
    /// Design code ids available in this workspace (registered in `Session`).
    pub codes: &'static [&'static str],
    /// Codes of the region not implemented yet (shown to the user).
    pub planned: &'static [&'static str],
    /// The values the environment gives the codes' parameters, by code id.
    pub parameters:
        &'static std::collections::BTreeMap<String, std::collections::BTreeMap<String, f64>>,
    /// Load combination standard, for display.
    pub combinations_name: &'static str,
    /// The engine that builds the combinations (`nbr8681`, `partial_factor`).
    pub combinations_engine: &'static str,
    /// The engine and the tables it reads (the environment's `combinations.toml`).
    #[serde(skip)]
    pub combinations: &'static combinations::Table,
    /// Steel grades and concrete classes of the environment's materials library, the first of
    /// each the default of new members. A project uses these and no others.
    pub steel_grades: &'static [&'static str],
    pub concrete_classes: &'static [&'static str],
    /// Reinforcing steel grades of the environment's rebar library.
    pub rebar_grades: &'static [&'static str],
    /// The designations offered: those of the profile libraries in `profile_prefixes`'s series.
    /// A project uses these (and parametric sections) and no others.
    #[serde(skip)]
    pub profile_designations: &'static [&'static str],
    /// Prefixes of the section catalog shown ("W", "IPE", "HE").
    pub profile_prefixes: &'static [&'static str],
    /// Mark prefixes for beams, columns and braces.
    pub marks: [&'static str; 3],
    /// Id of the series of commercial plate thicknesses (the environment's plate library).
    pub plate_series: &'static str,
    /// Id of the series of bolts and anchor rods (the environment's bolt library).
    pub bolt_series: &'static str,
    /// The table that gives the bolt holes (RFC 0010): the environment's `holes` library.
    pub holes: HoleCode,
    /// How weld symbols are drawn: `aws` or `iso`.
    pub weld_symbols: &'static str,
    /// The building window's choices; `None` hides a field.
    #[serde(skip)]
    pub building: &'static BuildingChoices,
    /// The bolt system new connections default to (RFC 0010 §1): inch in Brazil (civil
    /// construction) and the United States, metric in Europe and India. A project can change
    /// it (`set_detailing_settings`).
    pub bolt_system: BoltSystem,
    /// Id of the panel series (cladding) of the region.
    pub panel_series: &'static str,
    /// Reinforcing steel the region's concrete code assumes (the bars' grade in exports).
    pub rebar_grade: &'static str,
    /// The environment the workspace is built from.
    #[serde(skip)]
    pub environment: &'static Environment,
}

fn bolt_system(name: &str) -> Option<BoltSystem> {
    Some(match name {
        "inch" => BoltSystem::Inch,
        "metric" => BoltSystem::Metric,
        _ => return None,
    })
}

/// A workspace lives as long as the process, as the constants it replaces did.
fn leak(s: &str) -> &'static str {
    Box::leak(s.to_owned().into_boxed_str())
}

fn leak_all<'a>(v: impl IntoIterator<Item = &'a str>) -> &'static [&'static str] {
    v.into_iter().map(leak).collect::<Vec<_>>().leak()
}

/// What the libraries of an environment give, each read by its own crate's parser: an
/// unreadable library, or one that disagrees with another environment's on a name they both
/// give, is an error.
struct Contents {
    steel: Vec<&'static str>,
    concrete: Vec<&'static str>,
    rebar: Vec<&'static str>,
    designations: Vec<&'static str>,
}

fn contents(env: &'static Environment) -> Result<Contents, String> {
    let s = &env.spec;
    let mut c = Contents {
        steel: vec![],
        concrete: vec![],
        rebar: vec![],
        designations: vec![],
    };
    fn json<T: Serialize>(v: &T) -> serde_json::Value {
        serde_json::to_value(v).unwrap_or_default()
    }
    for (file, kind) in s.libraries.listed() {
        let text = env.file(file).ok_or_else(|| format!("{file}: missing"))?;
        let bad = |e: String| format!("{file}: {e}");
        // a name means one thing in every environment served
        let conflict = |name: &str| {
            format!(
                "ENV_CONFLICT: {file}: '{name}' is given by another environment with other \
                 values (rename it, or use theirs)"
            )
        };
        match kind {
            "materials" => {
                let st = steel_domain::material::parse(text).map_err(bad)?;
                let co = concrete_domain::material::parse(text).map_err(bad)?;
                for g in &st {
                    if steel_domain::material::any_grade(g.name).is_some_and(|x| x != *g) {
                        return Err(conflict(g.name));
                    }
                }
                for g in &co {
                    if concrete_domain::material::any_grade(g.name).is_some_and(|x| x != *g) {
                        return Err(conflict(g.name));
                    }
                }
                c.steel.extend(st.iter().map(|g| g.name));
                c.concrete.extend(co.iter().map(|g| g.name));
            }
            "rebar_series" => {
                let r = concrete_domain::rebar::parse(text).map_err(bad)?;
                let served = concrete_domain::rebar::series_by_id(&r.id);
                if served.is_some_and(|x| json(x) != json(&r)) {
                    return Err(conflict(&r.id));
                }
                c.rebar.extend(r.grades.iter().map(|g| leak(&g.name)));
            }
            "mesh_series" => {
                let m = concrete_domain::mesh::parse(text).map_err(bad)?;
                let served = concrete_domain::mesh::series()
                    .iter()
                    .find(|x| x.id == m.id);
                if served.is_some_and(|x| json(x) != json(&m)) {
                    return Err(conflict(&m.id));
                }
            }
            // read and interned by `from_environment`
            "holes" => {}
            "title_block" => {
                environment_files::title_block::TitleBlock::parse(text).map_err(bad)?;
            }
            _ => {
                let cat = steel_domain::catalog::parse(text).map_err(bad)?;
                for sh in &cat.shapes {
                    let served = steel_domain::catalog::entry(&sh.designation);
                    if served.is_some_and(|(_, x)| json(x) != json(sh)) {
                        return Err(conflict(&sh.designation));
                    }
                }
                if cat.kind != steel_domain::catalog::CatalogKind::Shapes {
                    let served = steel_domain::catalog::catalogs()
                        .iter()
                        .find(|x| x.kind == cat.kind && x.id == cat.id && x.plugin.is_none());
                    let mut mine = json(&cat);
                    let theirs = served.map(json);
                    if let Some(mut t) = theirs {
                        // the flags of where it was read from are not data
                        for v in [&mut mine, &mut t] {
                            if let Some(o) = v.as_object_mut() {
                                o.remove("user");
                                o.remove("plugin");
                            }
                        }
                        if t != mine {
                            return Err(conflict(&cat.id));
                        }
                    }
                }
                c.designations.extend(cat.shapes.iter().filter_map(|sh| {
                    let offered = s.libraries.profile_series.is_empty()
                        || s.libraries.profile_series.iter().any(|p| {
                            sh.designation.strip_prefix(p.as_str()).is_some_and(|rest| {
                                rest.trim_start().starts_with(|c: char| c.is_ascii_digit())
                            })
                        });
                    offered.then(|| leak(&sh.designation))
                }));
            }
        }
    }
    Ok(c)
}

impl Workspace {
    /// Builds the workspace of an admitted environment: every name it gives must be one this
    /// build knows (combination engine, hole table, bolt system, units, library ids), and every
    /// library must read and agree with the other environments' on the names they share.
    pub fn from_environment(env: &'static Environment) -> Result<Workspace, String> {
        let s = &env.spec;
        if !combinations::ENGINES.contains(&s.combinations.engine.as_str()) {
            return Err(format!(
                "unknown combination engine '{}' (this build has {})",
                s.combinations.engine,
                combinations::ENGINES.join(", ")
            ));
        }
        let c = contents(env)?;
        let file = s.combinations.file.as_deref().ok_or_else(|| {
            "[combinations] needs the file of its tables (`file = \"combinations.toml\"`)"
                .to_string()
        })?;
        let table = combinations::parse(env.file(file).unwrap_or_default())
            .map_err(|e| format!("{file}: {e}"))?;
        if table.engine_name() != s.combinations.engine {
            return Err(format!(
                "{file}: holds the tables of the engine '{}', where [combinations] names '{}'",
                table.engine_name(),
                s.combinations.engine
            ));
        }
        let table: &'static combinations::Table = Box::leak(Box::new(table));
        let units =
            UnitSystem::parse(&s.units).ok_or_else(|| format!("unknown units '{}'", s.units))?;
        let holes_file = s
            .libraries
            .holes
            .as_deref()
            .ok_or("[libraries] needs a holes table (`holes = \"holes.toml\"`)")?;
        let holes = steel_domain::holes::parse(env.file(holes_file).unwrap_or_default())
            .map_err(|e| format!("{holes_file}: {e}"))
            .and_then(HoleCode::intern)?;
        let weld_symbols = match s.detailing.weld_symbols.as_deref().unwrap_or("aws") {
            w @ ("aws" | "iso") => w,
            w => return Err(format!("unknown weld symbols '{w}' (aws or iso)")),
        };
        let bolt_system = match &s.detailing.bolt_system {
            Some(b) => bolt_system(b).ok_or_else(|| format!("unknown bolt system '{b}'"))?,
            None => BoltSystem::Metric,
        };
        let series = |file: &Option<String>| -> &'static str {
            file.as_deref()
                .and_then(|f| env.library_id(f))
                .map_or("", |id| leak(&id))
        };
        Ok(Workspace {
            id: leak(&s.id),
            legacy_id: leak(s.aliases.first().unwrap_or(&s.id)),
            title: leak(&s.title),
            description: leak(&s.description),
            units,
            locale: leak(&s.locale),
            codes: leak_all(s.codes.ids()),
            planned: leak_all(s.codes.planned.iter().map(String::as_str)),
            parameters: &s.codes.parameters,
            combinations_name: leak(&s.combinations.name),
            combinations_engine: leak(&s.combinations.engine),
            combinations: table,
            steel_grades: c.steel.leak(),
            concrete_classes: c.concrete.leak(),
            rebar_grades: c.rebar.leak(),
            profile_designations: c.designations.leak(),
            profile_prefixes: leak_all(s.libraries.profile_series.iter().map(String::as_str)),
            marks: [
                leak(&s.marks.beam),
                leak(&s.marks.column),
                leak(&s.marks.brace),
            ],
            plate_series: series(&s.libraries.plates),
            bolt_series: series(&s.libraries.bolts),
            holes,
            weld_symbols,
            building: Box::leak(Box::new(building_choices(&s.building)?)),
            bolt_system,
            panel_series: series(&s.libraries.panels),
            rebar_grade: leak(s.materials.rebar.as_deref().unwrap_or("")),
            environment: env,
        })
    }

    /// The load combinations of the cases under the project's settings (RFC 0007).
    pub fn combine(&self, cases: &[LoadCase], s: &CombinationSettings) -> Vec<Combination> {
        self.combinations.combine(cases, s)
    }

    /// i18n keys (`note.*`) of the simplifications behind those combinations.
    pub fn combination_notes(
        &self,
        cases: &[LoadCase],
        s: &CombinationSettings,
    ) -> Vec<&'static str> {
        self.combinations.notes(cases, s)
    }

    /// The name in `locale` ("pt-BR"), else the default.
    pub fn title_in(&self, locale: &str) -> &'static str {
        self.environment.title(locale)
    }

    /// The description in `locale`, else the default.
    pub fn description_in(&self, locale: &str) -> &'static str {
        self.environment.description(locale)
    }

    /// Whether `id` names this workspace: its id or one of its environment's aliases.
    pub fn answers(&self, id: &str) -> bool {
        self.environment.answers(id)
    }

    /// Whether the environment offers a section designation (case, spaces and "×" ignored):
    /// one of its libraries, those plugins add to it included (`[[extends]]`).
    pub fn offers_profile(&self, designation: &str) -> bool {
        let k = steel_domain::catalog::designation_key(designation);
        self.profile_designations
            .iter()
            .any(|d| steel_domain::catalog::designation_key(d) == k)
    }

    /// Whether the environment offers a steel grade ("A572 Gr 50" = "A572-50").
    pub fn offers_steel(&self, name: &str) -> bool {
        let found = steel_domain::material::any_grade(name).map(|g| g.name);
        found.is_some_and(|n| self.steel_grades.contains(&n))
    }

    /// Whether the environment offers a concrete class (case ignored).
    pub fn offers_concrete(&self, name: &str) -> bool {
        let found = concrete_domain::material::any_grade(name).map(|g| g.name);
        found.is_some_and(|n| self.concrete_classes.contains(&n))
    }

    /// Whether the environment offers a reinforcing steel grade ("ca 60" = "CA-60").
    pub fn offers_rebar(&self, name: &str) -> bool {
        let found = concrete_domain::rebar::grade(name).map(|g| g.name.as_str());
        found.is_some_and(|n| self.rebar_grades.contains(&n))
    }
}

/// Every workspace, in list order: one per built-in environment that this build can serve. An
/// environment naming something this build lacks is left out and reported on standard error.
pub fn all() -> &'static [Workspace] {
    static ALL: OnceLock<Vec<Workspace>> = OnceLock::new();
    ALL.get_or_init(|| {
        environment_files::all()
            .iter()
            .filter_map(|env| match Workspace::from_environment(env) {
                Ok(w) => Some(w),
                Err(e) => {
                    eprintln!("environment {}: {e}", env.id());
                    None
                }
            })
            .collect()
    })
}

/// The workspace `id` names (its id or an alias, case ignored).
pub fn find(id: &str) -> Option<&'static Workspace> {
    all().iter().find(|w| w.answers(id))
}

/// The workspace of a project. Projects are admitted only with a workspace this build has
/// (`Session::create_in` and `Session::open` refuse the others), so the fallback to the first
/// one only serves in-memory models made by code.
pub fn workspace(id: &str) -> &'static Workspace {
    find(id).unwrap_or(&all()[0])
}

/// The id of the environment new projects are made in when none is chosen: the first of the
/// list (the lowest `order` in the environments' manifests), never a region written in code.
pub fn default_id() -> &'static str {
    all()[0].id
}

/// The choices of the building window an environment gives (`[building]`), read into the
/// model's types; `None` hides the field.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BuildingChoices {
    pub occupancies: Option<Vec<core_bim::Occupancy>>,
    pub exposure_classes: Option<Vec<u8>>,
    pub corrosivity: Option<Vec<core_bim::Corrosivity>>,
    pub protection: Option<Vec<core_bim::CorrosionProtection>>,
    pub fire_resistance: Option<Vec<u32>>,
    pub wind_terrain: Option<Vec<u8>>,
    pub wind_classes: Option<Vec<core_bim::WindClass>>,
    pub seismic_zones: Option<Vec<u8>>,
}

fn building_choices(b: &environment_files::BuildingLists) -> Result<BuildingChoices, String> {
    fn ids<T: serde::de::DeserializeOwned>(
        key: &str,
        v: &Option<Vec<String>>,
    ) -> Result<Option<Vec<T>>, String> {
        v.as_ref()
            .map(|v| {
                v.iter()
                    .map(|s| {
                        serde_json::from_value(serde_json::Value::String(s.clone()))
                            .map_err(|_| format!("[building] {key}: unknown '{s}'"))
                    })
                    .collect()
            })
            .transpose()
    }
    let within = |key: &str, v: &Option<Vec<u8>>, lo: u8, hi: u8| match v {
        Some(v) if v.iter().any(|x| *x < lo || *x > hi) => {
            Err(format!("[building] {key}: values from {lo} to {hi}"))
        }
        _ => Ok(v.clone()),
    };
    Ok(BuildingChoices {
        occupancies: ids("occupancies", &b.occupancies)?,
        exposure_classes: within("exposure_classes", &b.exposure_classes, 1, 4)?,
        corrosivity: ids("corrosivity", &b.corrosivity)?,
        protection: ids("protection", &b.protection)?,
        fire_resistance: b.fire_resistance.clone(),
        wind_terrain: within("wind_terrain", &b.wind_terrain, 1, 5)?,
        wind_classes: ids("wind_classes", &b.wind_classes)?,
        seismic_zones: within("seismic_zones", &b.seismic_zones, 0, 4)?,
    })
}

/// The snapshot a project records of environment `env` (RFC 0014 §4).
pub fn snapshot(env: &Environment) -> core_bim::EnvironmentSnapshot {
    core_bim::EnvironmentSnapshot {
        id: env.spec.id.clone(),
        version: env.spec.version,
        based_on: env.spec.based_on.clone(),
        hash: env.hash(),
        files: env.files.clone(),
    }
}

/// The snapshot of the installed environment `id` names, if any.
pub fn installed_snapshot(id: &str) -> Option<core_bim::EnvironmentSnapshot> {
    find(id).map(|w| snapshot(w.environment))
}

/// How a project's snapshot stands against the installed environment of its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotStatus {
    /// The installed environment is the one the project carries.
    Current,
    /// An environment with its id is installed with other files: `stcad project env update`
    /// shows what changed and takes it.
    Differs,
    /// No environment with its id is installed here: the project keeps working with its own.
    NotInstalled,
}

pub fn snapshot_status(s: &core_bim::EnvironmentSnapshot) -> SnapshotStatus {
    match find(&s.id) {
        Some(w) if w.environment.hash() == s.hash => SnapshotStatus::Current,
        Some(_) => SnapshotStatus::Differs,
        None => SnapshotStatus::NotInstalled,
    }
}

/// The workspace of a project's snapshot: the installed one when the snapshot is it,
/// otherwise one built from the snapshot's files, whose libraries are then served too (a
/// name means one thing, so a snapshot giving a name with other values than an installed
/// environment is refused with `ENV_CONFLICT`).
pub fn from_snapshot(s: &core_bim::EnvironmentSnapshot) -> Result<&'static Workspace, String> {
    if let Some(w) = find(&s.id).filter(|w| w.environment.hash() == s.hash) {
        return Ok(w);
    }
    static BUILT: std::sync::Mutex<Vec<(String, &'static Workspace)>> =
        std::sync::Mutex::new(Vec::new());
    let mut built = BUILT.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, w)) = built.iter().find(|(h, _)| *h == s.hash) {
        return Ok(w);
    }
    let files = s
        .files
        .iter()
        .map(|(n, t)| (n.clone(), t.as_bytes().to_vec()))
        .collect();
    let env = Environment::admit(files, environment_files::Origin::Snapshot).map_err(|r| {
        r.iter()
            .map(|r| r.to_string())
            .collect::<Vec<_>>()
            .join("; ")
    })?;
    if env.hash() != s.hash {
        return Err(format!(
            "ENV_INVALID: the snapshot of '{}' does not match its hash (the file was edited)",
            s.id
        ));
    }
    let env = environment_files::adopt(env);
    let w: &'static Workspace = Box::leak(Box::new(Workspace::from_environment(env)?));
    built.push((s.hash.clone(), w));
    Ok(w)
}

/// The workspace a project works in: its snapshot's when it carries one, else the installed
/// one its workspace id names (files of format 14 and older until they are saved).
pub fn of(model: &core_bim::Model) -> &'static Workspace {
    model
        .environment
        .as_ref()
        .filter(|s| s.id == model.info.workspace)
        .and_then(|s| from_snapshot(s).ok())
        .unwrap_or_else(|| workspace(&model.info.workspace))
}

/// What differs between two workspaces, by name: what `stcad project env update` and
/// `stcad env diff` show.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Diff {
    /// Library and manifest files added, removed and changed.
    pub files_added: Vec<String>,
    pub files_removed: Vec<String>,
    pub files_changed: Vec<String>,
    /// Names offered by one and not the other (sections, steels, concretes, bars), and
    /// codes listed.
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub codes_added: Vec<String>,
    pub codes_removed: Vec<String>,
    /// Combination engine and parameters, when they differ.
    pub combinations: Option<(String, String)>,
    pub parameters_changed: bool,
}

impl Diff {
    pub fn is_empty(&self) -> bool {
        *self == Diff::default()
    }
}

/// The names `w` offers, each tagged by kind ("section W250x25.3", "steel A36").
fn offered(w: &Workspace) -> Vec<String> {
    let mut v: Vec<String> = vec![];
    v.extend(
        w.profile_designations
            .iter()
            .map(|d| format!("section {d}")),
    );
    v.extend(w.steel_grades.iter().map(|d| format!("steel {d}")));
    v.extend(w.concrete_classes.iter().map(|d| format!("concrete {d}")));
    v.extend(w.rebar_grades.iter().map(|d| format!("rebar {d}")));
    v
}

pub fn diff(a: &Workspace, b: &Workspace) -> Diff {
    let (fa, fb) = (&a.environment.files, &b.environment.files);
    let (oa, ob) = (offered(a), offered(b));
    let mut d = Diff {
        files_added: fb
            .keys()
            .filter(|k| !fa.contains_key(*k))
            .cloned()
            .collect(),
        files_removed: fa
            .keys()
            .filter(|k| !fb.contains_key(*k))
            .cloned()
            .collect(),
        files_changed: fa
            .iter()
            .filter(|(k, t)| fb.get(*k).is_some_and(|u| u != *t))
            .map(|(k, _)| k.clone())
            .collect(),
        added: ob.iter().filter(|n| !oa.contains(n)).cloned().collect(),
        removed: oa.iter().filter(|n| !ob.contains(n)).cloned().collect(),
        codes_added: b
            .codes
            .iter()
            .filter(|c| !a.codes.contains(c))
            .map(|c| c.to_string())
            .collect(),
        codes_removed: a
            .codes
            .iter()
            .filter(|c| !b.codes.contains(c))
            .map(|c| c.to_string())
            .collect(),
        combinations: None,
        parameters_changed: a.parameters != b.parameters,
    };
    if a.combinations != b.combinations {
        d.combinations = Some((
            a.combinations_name.to_string(),
            b.combinations_name.to_string(),
        ));
    }
    d
}

pub fn parametric_families() -> serde_json::Value {
    serde_json::json!([
        {"family": "welded_i", "prefix": "PS", "params": ["d", "bf", "tw", "tf"],
         "meaning": "doubly symmetric welded I: depth, flange width, web and flange thickness",
         "limits": "2·tf < d, tw < bf", "checked": true,
         "example": {"type": "parametric", "family": "welded_i", "d": 0.5, "bf": 0.25, "tw": 0.008, "tf": 0.016}},
        {"family": "rhs", "prefix": "RHS", "params": ["h", "b", "t"],
         "meaning": "rectangular hollow section (sharp corners): height, width, wall",
         "limits": "2·t < min(h, b)", "checked": false,
         "example": {"type": "parametric", "family": "rhs", "h": 0.2, "b": 0.1, "t": 0.008}},
        {"family": "chs", "prefix": "CHS", "params": ["d", "t"],
         "meaning": "circular hollow section: outside diameter, wall",
         "limits": "2·t < d", "checked": false,
         "example": {"type": "parametric", "family": "chs", "d": 0.1683, "t": 0.0064}},
        {"family": "flat_bar", "prefix": "FB", "params": ["b", "t"],
         "meaning": "flat bar: width (the depth at rotation 0) and thickness",
         "limits": "positive", "checked": false,
         "example": {"type": "parametric", "family": "flat_bar", "b": 0.1, "t": 0.0125}},
        {"family": "round_bar", "prefix": "RB", "params": ["d"],
         "meaning": "solid round bar: diameter",
         "limits": "positive", "checked": false,
         "example": {"type": "parametric", "family": "round_bar", "d": 0.025}}
    ])
}

/// What a workspace offers, for discovery (`stcad catalog`, MCP `list_catalog`): its sections,
/// materials, rebar and its plate, bolt and panel series. A project uses these and no others.
pub fn catalog_json(ws: &Workspace) -> serde_json::Value {
    serde_json::json!({
        "environment": ws.id,
        "steel_profiles": ws.profiles(),
        "parametric_families": parametric_families(),
        "steel_grades": ws.steel_grades,
        "concrete_classes": ws.concrete_classes,
        "rebar_grades": ws.rebar_grades,
        "plate_series": plate_series_info(ws.plate_series),
        "bolt_series": bolt_series_info(ws.bolt_series),
        "panel_series": ws.panels().map(|s| serde_json::json!({
            "id": s.id(), "name": s.name(), "source": s.source(), "status": s.status(),
            "panels": s.panels(),
        })),
    })
}

/// A plate catalog for discovery: each structural plate with its physical parameters.
pub fn plate_series_info(id: &str) -> Option<serde_json::Value> {
    let s = steel_domain::catalog::plate_series(id)?;
    let plates: Vec<_> = s
        .plates()
        .iter()
        .map(|p| {
            serde_json::json!({
                "designation": p.designation,
                "t_mm": p.t,
                "mass_kg_m2": p.mass_per_m2(),
                "tolerance_mm": p.tolerance,
                "widths_mm": p.widths,
                "lengths_mm": p.lengths,
                "grades": p.grades,
            })
        })
        .collect();
    Some(serde_json::json!({
        "id": s.id(),
        "name": s.name(),
        "source": s.source(),
        "status": s.status(),
        "plates": plates,
    }))
}

/// A bolt series for discovery: each bolt or anchor rod with its fub and diameters.
pub fn bolt_series_info(id: &str) -> Option<serde_json::Value> {
    let s = steel_domain::catalog::bolt_series(id)?;
    let grades: Vec<_> = s
        .grades()
        .iter()
        .map(|g| {
            serde_json::json!({
                "standard": g.standard,
                "use": if g.anchor { "anchor" } else { "bolt" },
                "fub_mpa": g.fub,
                "diameters_mm": g.diameters,
                "labels": g.diameters().iter().map(|d| g.label(*d)).collect::<Vec<_>>(),
            })
        })
        .collect();
    Some(serde_json::json!({
        "id": s.id(),
        "name": s.name(),
        "source": s.source(),
        "status": s.status(),
        "bolts": grades,
    }))
}

impl Workspace {
    /// The designations offered, in library order (see [`Workspace::offers_profile`]).
    pub fn profiles(&self) -> Vec<&'static str> {
        self.profile_designations.to_vec()
    }

    /// The workspace's series of commercial plate thicknesses.
    pub fn plates(&self) -> Option<steel_domain::catalog::PlateSeries> {
        steel_domain::catalog::plate_series(self.plate_series)
    }

    /// The workspace's bolts and anchor rods.
    pub fn bolts(&self) -> Option<steel_domain::catalog::BoltSeries> {
        steel_domain::catalog::bolt_series(self.bolt_series)
    }

    /// The workspace's cladding panels.
    pub fn panels(&self) -> Option<steel_domain::catalog::PanelSeries> {
        steel_domain::catalog::panel_series(self.panel_series)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_data_is_consistent() {
        assert!(!all().is_empty());
        for w in all() {
            // an environment with design codes gives strengths and the tables connections need;
            // one without (blank) gives what analysis needs
            let designs = !w.codes.is_empty();
            assert!(!w.steel_grades.is_empty() && !w.concrete_classes.is_empty());
            for g in w.steel_grades {
                let found = steel_domain::material::any_grade(g);
                assert!(
                    found.is_some_and(|x| x.has_strength() || !designs),
                    "{} {g}",
                    w.id
                );
            }
            for c in w.concrete_classes {
                let found = concrete_domain::material::any_grade(c);
                assert!(
                    found.is_some_and(|x| x.fck > 0.0 || !designs),
                    "{} {c}",
                    w.id
                );
            }
            if designs {
                assert!(!w.profiles().is_empty(), "{} has no profiles", w.id);
                assert!(w.plates().is_some(), "{} has no plate series", w.id);
                assert!(w.bolts().is_some(), "{} has no bolt series", w.id);
                assert!(!w.rebar_grades.is_empty(), "{} has no rebar", w.id);
            }
            let cases = core_bim::Model::new("t", "en-US")
                .load_cases
                .into_values()
                .collect::<Vec<_>>();
            assert!(w.combine(&cases, &CombinationSettings::default()).len() >= 2);
            for l in i18n::Locale::ALL {
                assert!(!w.title_in(l.tag()).is_empty());
            }
        }
    }

    /// The workspaces built from the environments are the constants they replace (RFC 0014,
    /// phase 1): every value of the four regions, as `WORKSPACES` held them in 0.2.0.
    #[test]
    fn the_environments_give_the_workspaces_of_0_2_0() {
        type Row = (
            &'static str,
            UnitSystem,
            &'static str,
            &'static [&'static str],
            &'static [&'static str],
            &'static str,
            &'static [&'static str],
            &'static [&'static str],
            &'static [&'static str],
            [&'static str; 3],
            &'static str,
            BoltSystem,
            HoleCode,
            &'static str,
            &'static str,
        );
        let expected: [Row; 4] = [
            (
                "br-abnt",
                UnitSystem::SiKn,
                "pt-BR",
                // cold-formed channels, added by RFC 0020
                &["nbr8800:2008", "nbr6118:2023", "nbr14762:2010"],
                &["NBR 7190", "NBR 6122"],
                "ABNT NBR 8681",
                &["A572-50", "A36", "AR350"],
                &["C20", "C25", "C30", "C35", "C40", "C45", "C50"],
                &[
                    "W", "HP", "CVS", "CS", "VS", "CE", "CVE", "VE", "I",
                    // cold-formed channels, added by RFC 0020
                    "U", "Ue",
                ],
                ["V", "P", "CV"],
                "br",
                BoltSystem::Inch,
                HoleCode::named("nbr8800"),
                "br",
                "CA-50",
            ),
            (
                "us",
                UnitSystem::Imperial,
                "en-US",
                &["aisc360:2022", "aci318:2019"],
                &["ACI 318 slender columns", "ASCE 7 wind and seismic"],
                "ASCE 7-22 (LRFD)",
                &["A992", "A572-50", "A36"],
                &["C21", "C28", "C35", "C42"],
                &["W"],
                ["B", "C", "BR"],
                "us",
                BoltSystem::Inch,
                HoleCode::named("aisc360"),
                "intl",
                "Grade 60",
            ),
            (
                "eu",
                UnitSystem::SiKn,
                "en-US",
                &["en1993-1-1:2005", "en1992-1-1:2004"],
                &["EN 1991 actions", "EN 1997 foundations"],
                "EN 1990 (6.10)",
                &["S355", "S275", "S235"],
                &[
                    "C20/25", "C25/30", "C30/37", "C35/45", "C40/50", "C45/55", "C50/60",
                ],
                &["IPE", "HEA", "HEB"],
                ["B", "C", "BR"],
                "eu",
                BoltSystem::Metric,
                HoleCode::named("en1090"),
                "intl",
                "B500",
            ),
            (
                "in",
                UnitSystem::SiKn,
                "en-US",
                &["is800:2007", "is456:2000"],
                &["IS 1893 seismic", "IS 875 (Part 3) wind"],
                "IS 875 (Part 5) / IS 456",
                &["E250", "E350"],
                &["M20", "M25", "M30", "M35", "M40"],
                &["ISMB", "W"],
                ["B", "C", "BR"],
                "in",
                BoltSystem::Metric,
                HoleCode::named("en1090"),
                "intl",
                "Fe 500",
            ),
        ];
        for (
            old,
            units,
            locale,
            codes,
            planned,
            comb,
            steel,
            concrete,
            prefixes,
            marks,
            series,
            bolts,
            holes,
            panels,
            rebar,
        ) in expected
        {
            let w = find(old).expect(old);
            assert_eq!(w.legacy_id, old);
            assert_eq!(w.units, units, "{old}");
            assert_eq!(w.locale, locale, "{old}");
            assert_eq!(w.codes, codes, "{old}");
            assert_eq!(w.planned, planned, "{old}");
            assert_eq!(w.combinations_name, comb, "{old}");
            assert_eq!(w.steel_grades, steel, "{old}");
            assert_eq!(w.concrete_classes, concrete, "{old}");
            assert_eq!(w.profile_prefixes, prefixes, "{old}");
            assert_eq!(w.marks, marks, "{old}");
            assert_eq!((w.plate_series, w.bolt_series), (series, series), "{old}");
            assert_eq!(w.bolt_system, bolts, "{old}");
            assert_eq!(w.holes, holes, "{old}");
            assert_eq!(w.panel_series, panels, "{old}");
            assert_eq!(w.rebar_grade, rebar, "{old}");
        }
    }

    #[test]
    fn workspaces_take_country_ids_and_answer_to_the_old_ones() {
        let ids: Vec<&str> = all()
            .iter()
            .filter(|w| w.environment.origin == environment_files::Origin::BuiltIn)
            .map(|w| w.id)
            .collect();
        assert_eq!(ids, ["brazil", "usa", "europe", "india", "blank"]);
        assert_eq!(find("br-abnt").map(|w| w.id), Some("brazil"));
        assert!(find("nope").is_none());
    }

    /// The blank environment follows no standard: no codes, unfactored combinations, generic
    /// materials enough for analysis and no strengths.
    #[test]
    fn the_blank_environment_is_neutral() {
        let w = find("blank").unwrap();
        assert!(w.codes.is_empty());
        assert_eq!(w.combinations_engine, "partial_factor");
        assert_eq!(
            (w.steel_grades, w.concrete_classes),
            (&["Steel"][..], &["Concrete"][..])
        );
        assert!(steel_domain::material::grade("Steel").is_none());
        assert_eq!(steel_domain::material::any_grade("Steel").unwrap().e, 200e9);
        assert!(w.profiles().is_empty());
        let cases = core_bim::Model::new("t", "en-US")
            .load_cases
            .into_values()
            .collect::<Vec<_>>();
        let combos = w.combine(&cases, &CombinationSettings::default());
        assert!(
            combos
                .iter()
                .all(|c| c.factors.iter().all(|(_, f)| *f == 1.0))
        );
        assert_eq!(
            w.combination_notes(&cases, &CombinationSettings::default()),
            ["note.unfactored"]
        );
    }

    /// A project offers its environment's items and no others.
    #[test]
    fn a_workspace_offers_only_its_environment() {
        let br = find("brazil").unwrap();
        let eu = find("europe").unwrap();
        assert!(br.offers_profile("Ue 200x75x25x2.65") && br.offers_profile("U 150x50x3"));
        assert!(!eu.offers_profile("Ue 200x75x25x2.65"));
        assert!(br.offers_profile("W310x38.7") && br.offers_profile("w 310 x 38,7"));
        assert!(!br.offers_profile("IPE200") && eu.offers_profile("IPE200"));
        assert!(br.offers_steel("A572 Gr 50") && !br.offers_steel("S355"));
        assert!(br.offers_concrete("c30") && !br.offers_concrete("C30/37"));
        assert!(eu.offers_concrete("C30/37") && !eu.offers_concrete("C30"));
        assert!(br.offers_rebar("CA-50") && br.offers_rebar("ca 60") && !br.offers_rebar("B500B"));
    }

    fn admitted(pairs: &[(&str, String)]) -> &'static Environment {
        let files = pairs
            .iter()
            .map(|(n, t)| ((*n).to_string(), t.as_bytes().to_vec()))
            .collect();
        Box::leak(Box::new(
            Environment::admit(files, environment_files::Origin::BuiltIn).unwrap(),
        ))
    }

    /// A name means one thing: an environment giving a grade, a designation or a series that
    /// another environment gives with other values is refused; an exact copy is admitted.
    #[test]
    fn an_environment_redefining_a_shared_name_is_refused() {
        let manifest = "format = 1\nid = \"acme\"\nversion = 1\ntitle = \"A\"\n\
            units = \"si-kn\"\nlocale = \"en-US\"\n[combinations]\nengine = \"partial_factor\"\n\
            file = \"c.toml\"\n[libraries]\nmaterials = \"m.toml\"\nholes = \"h.toml\"\n";
        let europe = environment_files::find_builtin("europe").unwrap();
        let ours = europe.file("materials.toml").unwrap().to_string();
        let shared = |m: String| {
            admitted(&[
                ("environment.toml", manifest.into()),
                ("m.toml", m),
                ("c.toml", europe.file("combinations.toml").unwrap().into()),
                ("h.toml", europe.file("holes.toml").unwrap().into()),
            ])
        };
        let env = shared(ours.clone());
        assert!(Workspace::from_environment(env).is_ok());
        let changed = ours.replacen("fy = 355.0", "fy = 360.0", 1);
        let env = shared(changed);
        let err = Workspace::from_environment(env).unwrap_err();
        assert!(
            err.starts_with("ENV_CONFLICT") && err.contains("S355"),
            "{err}"
        );
        let renamed = ours.replacen("name = \"S355\"", "name = \"S355-ACME\"", 1);
        let renamed = renamed.replacen("fy = 355.0", "fy = 360.0", 1);
        let env = shared(renamed);
        assert!(Workspace::from_environment(env).is_ok());
    }

    #[test]
    fn an_environment_naming_an_unknown_engine_is_not_served() {
        let text = "format = 1\nid = \"x\"\nversion = 1\ntitle = \"X\"\n\
            units = \"si-kn\"\nlocale = \"en-US\"\n[combinations]\nengine = \"magic\"\n";
        let files = [("environment.toml".to_string(), text.as_bytes().to_vec())].into();
        let env = Box::leak(Box::new(
            Environment::admit(files, environment_files::Origin::BuiltIn).unwrap(),
        ));
        assert!(
            Workspace::from_environment(env)
                .unwrap_err()
                .contains("magic")
        );
    }
}
