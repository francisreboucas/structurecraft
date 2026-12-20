//! Applications and components (Tekla's "Applications & components"): the catalog of ready-made
//! steel details that the desktop app shows as a visual panel and that agents can list.
//!
//! An item is either a **connection** (one `create_connection` with a preset of a template,
//! sized from the members it joins) or a **component**: an assembly that one
//! `create_component` command builds out of ordinary parts — members, plates, connections and
//! loads — such as X bracing, tension rods, a stair, a guardrail or roof and wall cladding.
//! The parts are plain elements (analysed, listed and exported like any other), tagged with the
//! extension [`EXT_KEY`] so that the component can be selected, edited (deleted and rebuilt
//! with new parameters, in one transaction) and deleted as a whole.
//!
//! Secondary parts (stairs and guardrails) carry [`NON_STRUCTURAL`]: the frame analysis leaves
//! them out, so that a stringer resting on a beam flange does not become a mechanism. Their
//! weight is not carried into the structure; the component's note says so.

use core_bim::{
    ElementKind, LoadDirection, LoadNature, MemberKind, Model, ParametricSection, SectionRef,
};
use serde::{Deserialize, Serialize};
use steel_domain::connection::{BoltSpec, MemberEnd};
use steel_domain::detailing::DetailingTable;
use steel_domain::fasteners::BoltSystem;

use crate::Command;
use crate::workspace::Workspace;

pub use deliverables::component_parts::{EXT_KEY, Sizes, cladding_panel, part_of};
/// Extension (`true`) on members that the frame analysis leaves out.
pub const NON_STRUCTURAL: &str = analysis_engine::NON_STRUCTURAL_EXT;

// ------------------------------------------------------------------ catalog

/// The top level of the panel: the construction system an item belongs to, or none of them.
///
/// Every item lives in one discipline (its groups all belong to it), and the catalog numbers
/// are reserved by discipline so that new items keep their neighbours' numbers:
/// steel 1000–1999, concrete 2000–2999, general 3000–3999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Discipline {
    /// Details of the steel structure: connections, bases, bracing.
    Steel,
    /// Assemblies of the concrete structure: stairs, water tanks (RFC 0012).
    Concrete,
    /// What the building needs whatever its structure: envelope, access, finishes.
    General,
}

impl Discipline {
    pub const ALL: [Discipline; 3] = [Discipline::Steel, Discipline::Concrete, Discipline::General];
    /// i18n key of the title.
    pub fn label(self) -> &'static str {
        match self {
            Discipline::Steel => "comp.disc.steel",
            Discipline::Concrete => "comp.disc.concrete",
            Discipline::General => "comp.disc.general",
        }
    }
    /// Its groups, in panel order.
    pub fn categories(self) -> impl Iterator<Item = Category> {
        Category::ALL
            .into_iter()
            .filter(move |c| c.discipline() == self)
    }
    /// The catalog numbers reserved for it.
    pub fn numbers(self) -> std::ops::RangeInclusive<u32> {
        match self {
            Discipline::Steel => 1000..=1999,
            Discipline::Concrete => 2000..=2999,
            Discipline::General => 3000..=3999,
        }
    }
}

/// The groups of the panel, in order, each inside one [`Discipline`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    // steel
    Splices,
    Connections,
    Bases,
    Bracing,
    // concrete
    ConcreteStairs,
    Reservoirs,
    // general
    RoofWalls,
    Access,
    // the items of plugin packages (RFC 0009), last in their discipline
    SteelPlugins,
    ConcretePlugins,
    GeneralPlugins,
}

impl Category {
    pub const ALL: [Category; 11] = [
        Category::Splices,
        Category::Connections,
        Category::Bases,
        Category::Bracing,
        Category::SteelPlugins,
        Category::ConcreteStairs,
        Category::Reservoirs,
        Category::ConcretePlugins,
        Category::RoofWalls,
        Category::Access,
        Category::GeneralPlugins,
    ];
    /// i18n key of the group title.
    pub fn label(self) -> &'static str {
        match self {
            Category::Splices => "comp.cat.splices",
            Category::Connections => "comp.cat.connections",
            Category::Bases => "comp.cat.bases",
            Category::Bracing => "comp.cat.bracing",
            Category::ConcreteStairs => "comp.cat.concrete_stairs",
            Category::Reservoirs => "comp.cat.reservoirs",
            Category::RoofWalls => "comp.cat.roof_walls",
            Category::Access => "comp.cat.access",
            Category::SteelPlugins | Category::ConcretePlugins | Category::GeneralPlugins => {
                "comp.cat.plugins"
            }
        }
    }
    pub fn discipline(self) -> Discipline {
        match self {
            Category::Splices | Category::Connections | Category::Bases | Category::Bracing => {
                Discipline::Steel
            }
            Category::RoofWalls | Category::Access | Category::GeneralPlugins => {
                Discipline::General
            }
            Category::SteelPlugins => Discipline::Steel,
            Category::ConcreteStairs | Category::Reservoirs | Category::ConcretePlugins => {
                Discipline::Concrete
            }
        }
    }
}

/// The joint a connection makes: which members meet there. A property of the item, not a
/// group of the panel: a shear tab is the same detail whether it frames a beam into a girder
/// or into a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Joint {
    /// A beam framing into another beam (a secondary beam into a girder).
    BeamBeam,
    /// A beam framing into a column.
    BeamColumn,
}

impl Joint {
    /// i18n key of the name.
    pub fn label(self) -> &'static str {
        match self {
            Joint::BeamBeam => "comp.joint.beam_beam",
            Joint::BeamColumn => "comp.joint.beam_column",
        }
    }
}

/// What the user picks to place an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pick {
    /// A beam end, then the member it bears on (optional).
    BeamEnd,
    /// The end of a beam and the beam it continues into (splices).
    TwoBeams,
    /// A brace end, then its support (optional).
    BraceEnd,
    /// A column (base plates).
    Column,
    /// Two columns of a bay (bracing, tension rods).
    TwoColumns,
    /// Two points (stairs, guardrails).
    TwoPoints,
    /// Two or more parallel members (cladding over purlins or girts).
    Supports,
    /// Nothing: the parameters say where it goes (plugin components).
    Nothing,
}

impl Pick {
    /// The pick a plugin manifest names (`two_points`, `none`…).
    pub fn from_manifest(s: &str) -> Pick {
        match s {
            "beam_end" => Pick::BeamEnd,
            "two_beams" => Pick::TwoBeams,
            "brace_end" => Pick::BraceEnd,
            "column" => Pick::Column,
            "two_columns" => Pick::TwoColumns,
            "two_points" => Pick::TwoPoints,
            "supports" => Pick::Supports,
            _ => Pick::Nothing,
        }
    }
}

/// What a plugin item carries beyond an [`Item`]: its package, names and parameters.
#[derive(Debug, Clone)]
pub struct PluginItem {
    pub package: String,
    pub package_name: crate::plugins::LocalText,
    /// The component; for a generator, its name, description and parameters (pick `none`).
    pub decl: crate::plugins::manifest::ComponentDecl,
    /// A generator (`generate` command) rather than a component.
    pub generator: bool,
}

impl PluginItem {
    /// The command an Apply runs for a generator item, with the selection.
    pub fn generate(
        &self,
        params: serde_json::Map<String, serde_json::Value>,
        selection: Vec<String>,
    ) -> Command {
        Command::Generate {
            plugin: self.package.clone(),
            generator: self.decl.id.clone(),
            params,
            selection,
        }
    }
}

/// One entry of the panel.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Item {
    /// Stable id: "base_plate_j".
    pub id: &'static str,
    /// Number shown beside the name, as catalogs of detailing tools do.
    pub number: u32,
    pub categories: &'static [Category],
    /// The joints a connection can make (none for splices, bases and components).
    pub joints: &'static [Joint],
    /// The connection template ("clip_angle") or the component ("stair") it creates.
    pub creates: &'static str,
    pub connection: bool,
    pub pick: Pick,
    /// Search words beyond the name (regional jargon, both languages).
    pub aliases: &'static [&'static str],
    /// The component of a plugin package (RFC 0009); built-in items have none.
    #[serde(skip)]
    pub plugin: Option<&'static PluginItem>,
}

impl Item {
    /// i18n key of the name; the description is `<key>.desc`. Plugin items have their own
    /// texts: [`Item::plugin_text`].
    pub fn label(&self) -> String {
        format!("comp.item.{}", self.id)
    }

    /// A plugin item's name and description in `locale`.
    pub fn plugin_text(&self, locale: &str) -> Option<(String, String)> {
        let p = self.plugin?;
        let desc = p
            .decl
            .description
            .as_ref()
            .map(|d| d.get(locale).to_string())
            .unwrap_or_default();
        Some((
            p.decl.name.get(locale).to_string(),
            format!("{desc}\n({})", p.package_name.get(locale))
                .trim()
                .to_string(),
        ))
    }
    /// The discipline of its groups.
    pub fn discipline(&self) -> Discipline {
        self.categories[0].discipline()
    }
    /// The same item, making these joints.
    const fn at(mut self, joints: &'static [Joint]) -> Self {
        self.joints = joints;
        self
    }
}

use Category as C;
use Joint as J;

const fn conn(
    id: &'static str,
    number: u32,
    categories: &'static [Category],
    creates: &'static str,
    pick: Pick,
    aliases: &'static [&'static str],
) -> Item {
    Item {
        id,
        number,
        categories,
        joints: &[],
        creates,
        connection: true,
        pick,
        aliases,
        plugin: None,
    }
}

const fn comp(
    id: &'static str,
    number: u32,
    categories: &'static [Category],
    pick: Pick,
    aliases: &'static [&'static str],
) -> Item {
    Item {
        id,
        number,
        categories,
        joints: &[],
        creates: id,
        connection: false,
        pick,
        aliases,
        plugin: None,
    }
}

/// Every item of the panel.
pub const ITEMS: &[Item] = &[
    conn(
        "bolted_splice",
        1001,
        &[C::Splices],
        "bolted_splice",
        Pick::TwoBeams,
        &["emenda", "tala", "splice", "parafusada", "bolted"],
    ),
    conn(
        "welded_splice",
        1002,
        &[C::Splices],
        "welded_splice",
        Pick::TwoBeams,
        &["emenda", "solda", "penetração", "splice", "welded", "cjp"],
    ),
    conn(
        "shear_tab",
        1003,
        &[C::Connections],
        "shear_tab",
        Pick::BeamEnd,
        &[
            "aleta",
            "chapa de cisalhamento",
            "fin plate",
            "shear tab",
            "flexível",
        ],
    )
    .at(&[J::BeamBeam, J::BeamColumn]),
    conn(
        "clip_angle",
        1004,
        &[C::Connections],
        "clip_angle",
        Pick::BeamEnd,
        &[
            "cantoneira",
            "dupla cantoneira",
            "clip angle",
            "web angle",
            "double angle",
        ],
    )
    .at(&[J::BeamBeam, J::BeamColumn]),
    conn(
        "end_plate",
        1005,
        &[C::Connections],
        "end_plate",
        Pick::BeamEnd,
        &[
            "chapa de topo",
            "chapa de extremidade",
            "end plate",
            "header plate",
        ],
    )
    .at(&[J::BeamColumn]),
    conn(
        "seat_angle",
        1006,
        &[C::Connections],
        "seat_angle",
        Pick::BeamEnd,
        &["apoio", "consolo", "cantoneira de apoio", "seat", "seated"],
    )
    .at(&[J::BeamColumn]),
    conn(
        "base_plate",
        1010,
        &[C::Bases],
        "base_plate",
        Pick::Column,
        &[
            "placa de base",
            "chapa de base",
            "chumbador",
            "base plate",
            "anchor rod",
        ],
    ),
    conn(
        "base_plate_j",
        1011,
        &[C::Bases],
        "base_plate",
        Pick::Column,
        &["chumbador em j", "gancho", "j bolt", "hook", "ancoragem"],
    ),
    conn(
        "base_plate_stiffened",
        1012,
        &[C::Bases],
        "base_plate",
        Pick::Column,
        &[
            "enrijecedor",
            "enrijecida",
            "nervura",
            "stiffener",
            "stiffened",
        ],
    ),
    conn(
        "base_plate_stiffened_j",
        1013,
        &[C::Bases],
        "base_plate",
        Pick::Column,
        &["enrijecida", "chumbador em j", "stiffened", "hook"],
    ),
    conn(
        "anchor_plate",
        1014,
        &[C::Bases],
        "anchor_plate",
        Pick::BeamEnd,
        &[
            "chapa embutida",
            "inserto",
            "chapa de ancoragem",
            "embed plate",
            "anchor plate",
        ],
    ),
    comp(
        "x_bracing",
        1020,
        &[C::Bracing],
        Pick::TwoColumns,
        &[
            "contraventamento",
            "x",
            "diagonal",
            "bracing",
            "cross brace",
        ],
    ),
    conn(
        "gusset_plate",
        1021,
        &[C::Bracing],
        "gusset_plate",
        Pick::BraceEnd,
        &["gusset", "chapa de ligação", "nó", "gusset plate"],
    ),
    comp(
        "tension_rods",
        1022,
        &[C::Bracing],
        Pick::TwoColumns,
        &[
            "tirante",
            "tensor",
            "barra redonda",
            "esticador",
            "rod",
            "turnbuckle",
        ],
    ),
    conn(
        "rod_end",
        1023,
        &[C::Bracing],
        "rod_end",
        Pick::BraceEnd,
        &["apoio do tensor", "garfo", "olhal", "clevis", "rod end"],
    ),
    comp(
        "concrete_stair",
        2001,
        &[C::ConcreteStairs],
        Pick::TwoPoints,
        &[
            "escada",
            "escada de concreto",
            "lance",
            "patamar",
            "degrau",
            "stair",
            "flight",
            "landing",
        ],
    ),
    comp(
        "water_tank",
        2010,
        &[C::Reservoirs],
        Pick::TwoPoints,
        &[
            "reservatório",
            "caixa d'água",
            "caixa dagua",
            "cisterna",
            "water tank",
            "reservoir",
            "cistern",
        ],
    ),
    comp(
        "roof_cladding",
        3001,
        &[C::RoofWalls],
        Pick::Supports,
        &[
            "telha",
            "sanduíche",
            "isoeste",
            "kingspan",
            "cobertura",
            "roof",
            "panel",
        ],
    ),
    comp(
        "wall_cladding",
        3002,
        &[C::RoofWalls],
        Pick::Supports,
        &[
            "fechamento",
            "fachada",
            "painel",
            "isoeste",
            "kingspan",
            "wall",
            "cladding",
        ],
    ),
    comp(
        "stair",
        3010,
        &[C::Access],
        Pick::TwoPoints,
        &["escada", "degrau", "banzo", "stair", "stringer", "tread"],
    ),
    comp(
        "guardrail",
        3011,
        &[C::Access],
        Pick::TwoPoints,
        &[
            "guarda-corpo",
            "corrimão",
            "parapeito",
            "guardrail",
            "handrail",
        ],
    ),
];

/// Every item: the built-in ones, then the components of the active plugin packages (numbered
/// from 9000 in load order; ids `plugin:<package>:<component>`).
pub fn items() -> &'static [&'static Item] {
    static ALL: std::sync::OnceLock<Vec<&'static Item>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut out: Vec<&'static Item> = ITEMS.iter().collect();
        let mut number = 9000;
        for p in crate::plugins::registry().active() {
            let Some(m) = &p.manifest else { continue };
            for c in &m.components {
                let plugin: &'static PluginItem = Box::leak(Box::new(PluginItem {
                    package: m.id.clone(),
                    package_name: m.name.clone(),
                    decl: c.clone(),
                    generator: false,
                }));
                let category: &'static [Category] = match c.discipline.as_str() {
                    "steel" => &[Category::SteelPlugins],
                    "concrete" => &[Category::ConcretePlugins],
                    _ => &[Category::GeneralPlugins],
                };
                let id: &'static str =
                    Box::leak(format!("plugin:{}:{}", m.id, c.id).into_boxed_str());
                out.push(Box::leak(Box::new(Item {
                    id,
                    number,
                    categories: category,
                    creates: "plugin",
                    connection: false,
                    pick: Pick::from_manifest(&c.pick),
                    aliases: &[],
                    joints: &[],
                    plugin: Some(plugin),
                })));
                number += 1;
            }
            // generators sit beside the components, in the general discipline
            for g in &m.generators {
                let plugin: &'static PluginItem = Box::leak(Box::new(PluginItem {
                    package: m.id.clone(),
                    package_name: m.name.clone(),
                    decl: crate::plugins::manifest::ComponentDecl {
                        id: g.id.clone(),
                        pick: "none".into(),
                        discipline: "general".into(),
                        prefix: String::new(),
                        name: g.name.clone(),
                        description: g.description.clone(),
                        params: g.params.clone(),
                    },
                    generator: true,
                }));
                let id: &'static str =
                    Box::leak(format!("generator:{}:{}", m.id, g.id).into_boxed_str());
                out.push(Box::leak(Box::new(Item {
                    id,
                    number,
                    categories: &[Category::GeneralPlugins],
                    creates: "generate",
                    connection: false,
                    pick: Pick::Nothing,
                    aliases: &[],
                    joints: &[],
                    plugin: Some(plugin),
                })));
                number += 1;
            }
        }
        out
    })
}

pub fn item(id: &str) -> Option<&'static Item> {
    items().iter().copied().find(|i| i.id == id)
}

/// The item of a plugin component.
pub fn plugin_item(package: &str, component: &str) -> Option<&'static Item> {
    item(&format!("plugin:{package}:{component}"))
}

/// The catalog as JSON (MCP `list_catalog`, `stcad catalog`): every item with its discipline.
pub fn catalog_json() -> serde_json::Value {
    items()
        .iter()
        .map(|it| {
            let mut v = serde_json::to_value(it).unwrap_or_default();
            v["discipline"] = serde_json::to_value(it.discipline()).unwrap_or_default();
            if let Some((name, description)) = it.plugin_text("en-US") {
                let p = it.plugin.expect("a plugin item");
                v["name"] = name.into();
                v["description"] = description.into();
                v["plugin"] = p.package.clone().into();
                v["params"] = serde_json::to_value(&p.decl.params).unwrap_or_default();
                v["spec"] = if p.generator {
                    serde_json::json!({"op": "generate", "plugin": p.package,
                        "generator": p.decl.id, "params": {}})
                } else {
                    serde_json::json!({
                        "component": "plugin", "plugin": p.package, "id": p.decl.id,
                        "members": [], "points": [], "params": {},
                    })
                };
            }
            v
        })
        .collect()
}

// ------------------------------------------------------------------ sizes

fn round_up(v: f64, step: f64) -> f64 {
    (v / step).ceil() * step
}

/// The plate of the workspace's series closest above `t` (m).
pub fn plate_at_least(ws: &Workspace, t: f64) -> f64 {
    ws.plates().and_then(|s| s.at_least(t)).unwrap_or(t)
}

/// A bolt (or anchor rod) of the workspace's catalog close to `d` (m), of the workspace's
/// default bolt system.
pub fn default_bolt(ws: &Workspace, anchor: bool, d: f64) -> BoltSpec {
    Detailing::of(ws, &core_bim::DetailingSettings::default()).bolt(ws, anchor, d)
}

/// The detailing a project works with (RFC 0010 §1, §5): its settings over the workspace's
/// defaults, and the detailing table of its bolt system.
#[derive(Debug, Clone, Serialize)]
pub struct Detailing {
    pub bolt_system: BoltSystem,
    /// The default bolt and anchor rod standards, when the project sets them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bolt: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    pub level_of_detail: core_bim::LevelOfDetail,
    /// Concrete detailing (RFC 0011), when the project changes it.
    #[serde(skip_serializing_if = "core_bim::ConcreteDetailing::is_default")]
    pub concrete: core_bim::ConcreteDetailing,
    /// Id of the detailing table in use ("inch", "metric").
    pub table: Option<&'static str>,
    #[serde(skip)]
    pub rows: Option<DetailingTable>,
}

impl Detailing {
    pub fn of(ws: &Workspace, s: &core_bim::DetailingSettings) -> Detailing {
        let bolt_system = match s.bolt_system {
            Some(core_bim::BoltSystem::Inch) => BoltSystem::Inch,
            Some(core_bim::BoltSystem::Metric) => BoltSystem::Metric,
            None => ws.bolt_system,
        };
        let rows = steel_domain::detailing::table(bolt_system);
        Detailing {
            bolt_system,
            bolt: s.bolt.clone(),
            anchor: s.anchor.clone(),
            level_of_detail: s.level_of_detail,
            concrete: s.concrete.clone(),
            table: rows.map(|t| t.id()),
            rows,
        }
    }

    /// The detailing of a model.
    pub fn of_model(m: &core_bim::Model) -> Detailing {
        Detailing::of(crate::workspace::of(m), &m.detailing)
    }

    /// The default bolt (or anchor rod) close to `d` (m): the project's standard when it sets
    /// one, else the series' first high-strength bolt (first anchor rod) of the bolt system.
    pub fn bolt(&self, ws: &Workspace, anchor: bool, d: f64) -> BoltSpec {
        let chosen = if anchor { &self.anchor } else { &self.bolt };
        let grade = ws.bolts().and_then(|s| {
            if let Some(g) = chosen.as_deref().and_then(|c| s.grade(c)) {
                return Some(g);
            }
            let of_system = |g: &&steel_domain::catalog::BoltGrade| g.system() == self.bolt_system;
            if anchor {
                s.anchors().find(of_system).or_else(|| s.anchors().next())
            } else {
                // the high-strength bolt: A325, 8.8
                s.bolts()
                    .filter(of_system)
                    .find(|g| g.fub >= 800.0)
                    .or_else(|| s.bolts().find(of_system))
                    .or_else(|| s.bolts().find(|g| g.fub >= 800.0))
                    .or_else(|| s.bolts().next())
            }
        });
        match grade {
            Some(g) => BoltSpec::new(g.standard.clone(), g.nearest(d).unwrap_or(d)),
            None => BoltSpec::new(
                chosen
                    .clone()
                    .unwrap_or_else(|| if anchor { "F1554 Gr36" } else { "ASTM A325" }.into()),
                d,
            ),
        }
    }
}

fn group(bolt: &BoltSpec, rows: u32, cols: u32, pitch: f64, gauge: f64) -> serde_json::Value {
    serde_json::json!({
        "bolt": {"standard": bolt.standard, "diameter": bolt.diameter},
        "rows": rows, "cols": cols, "pitch": pitch, "gauge": gauge,
    })
}

/// The values a user (or a rule) fixed in a beam-end shear connection, which the others are
/// computed around (RFC 0019 §1.3). `None` lets the value follow the supported beam.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Fixed {
    /// The bolt standard ("ASTM A325"): the diameter is the nearest of its catalog grade.
    pub standard: Option<String>,
    /// Bolt diameter (m).
    pub diameter: Option<f64>,
    pub rows: Option<u32>,
    /// Bolt pitch (m).
    pub pitch: Option<f64>,
}

/// The sizes of a beam-end shear connection (shear tab, end plate, clip angles) for a supported
/// beam of section `s`, around the values `fixed`: the bolt and its pitch and edge from the
/// detailing table (RFC 0010 §5.1), the rows that fill the clear web (§5.2), the height they
/// take and the plate and angle sizes of the series. The panel's presets and the automatic
/// values of RFC 0019 both come from here, so they agree.
#[derive(Debug, Clone, PartialEq)]
pub struct Layout {
    pub bolt: BoltSpec,
    pub pitch: f64,
    pub edge: f64,
    pub rows: u32,
    /// Height of the bolt group with its edges, rounded up to 10 mm: the shear tab's plate
    /// height, the clip angles' length, the welds' length.
    pub height: f64,
    /// Plate thickness of a shear tab (at least the web) and of an end plate.
    pub tab_thickness: f64,
    pub end_plate_thickness: f64,
    /// Gauge of an end plate's two bolt columns, within the beam's flange.
    pub end_gauge: f64,
    pub angle_leg: f64,
    pub angle_thickness: f64,
}

pub fn layout(ws: &Workspace, det: &Detailing, s: Sizes, fixed: &Fixed) -> Layout {
    let target = if s.d > 0.35 { 0.022 } else { 0.019 };
    // the connection's own bolt standard, the nearest diameter of its grade
    let mut bolt = match &fixed.standard {
        Some(standard) => Detailing {
            bolt: Some(standard.clone()),
            ..det.clone()
        }
        .bolt(ws, false, target),
        None => det.bolt(ws, false, target),
    };
    if let Some(d) = fixed.diameter {
        bolt.diameter = d;
    }
    let d0 = bolt.diameter + 0.002;
    // the detailing table's pitch and edge for the bolt (RFC 0010 §5.1), else 3·d and 1.5·d0
    let row = det.rows.and_then(|t| t.size(bolt.diameter));
    let mm = |v: f64| v * 1e-3;
    let pitch = fixed.pitch.unwrap_or_else(|| {
        row.map(|r| mm(r.pitch))
            .unwrap_or_else(|| round_up(3.0 * bolt.diameter, 0.005).max(0.06))
    });
    let edge = row
        .map(|r| mm(r.edge))
        .unwrap_or_else(|| round_up(1.5 * d0, 0.005));
    let flat = (s.d - 2.0 * s.tf - 0.04).max(0.08);
    // bolt rows that fill the clear web (§5.2; the root radius taken as tf)
    let rows = fixed.rows.unwrap_or_else(|| match det.rows {
        Some(t) => t.rows(s.d, s.tf, s.tf, bolt.diameter).clamp(2, 10),
        None => (((flat * 0.85 - 2.0 * edge) / pitch).floor() as u32 + 1).clamp(2, 8),
    });
    let height = round_up(rows.saturating_sub(1) as f64 * pitch + 2.0 * edge, 0.01);
    let plate = row.map(|r| mm(r.plate)).unwrap_or(0.008);
    let end_gauge = row
        .map(|r| mm(r.gauge))
        .unwrap_or_else(|| round_up(s.bf * 0.6, 0.01).max(0.08));
    let (clip_leg, clip_t) = row
        .map(|r| (mm(r.angle_leg), mm(r.angle_t)))
        .unwrap_or((if s.d > 0.35 { 0.1016 } else { 0.0762 }, 0.0063));
    let t = |v: f64| plate_at_least(ws, v);
    Layout {
        tab_thickness: t(s.tw.max(plate)),
        end_plate_thickness: t(plate.max(0.0125)),
        end_gauge: end_gauge.min((s.bf - 2.0 * edge).max(0.08)),
        angle_leg: clip_leg,
        angle_thickness: t(clip_t),
        bolt,
        pitch,
        edge,
        rows,
        height,
    }
}

/// The connection spec (`create_connection`'s `spec`) of a connection item, sized from the
/// supported member's section and the workspace's catalogs: bolt diameter, pitch, plate
/// thicknesses of the series. Every value can be edited afterwards. The sizes of shear tabs,
/// end plates and clip angles are automatic (RFC 0019): they follow the beam until edited.
pub fn connection_preset(
    ws: &Workspace,
    det: &Detailing,
    item: &Item,
    s: Sizes,
    at: Option<MemberEnd>,
) -> serde_json::Value {
    let default_bolt = |_: &Workspace, anchor: bool, d: f64| det.bolt(ws, anchor, d);
    let lay = layout(ws, det, s, &Fixed::default());
    let Layout {
        ref bolt,
        pitch,
        edge,
        rows,
        height,
        ..
    } = lay;
    let flat = (s.d - 2.0 * s.tf - 0.04).max(0.08);
    let t = |v: f64| plate_at_least(ws, v);
    let weld =
        |length: f64| serde_json::json!({"type": "fillet", "throat": 0.005, "length": length});
    let auto = |id: &str| steel_domain::connection::ConnectionTemplate::auto_paths_for(id).to_vec();
    let mut v = match item.id {
        "shear_tab" => serde_json::json!({"template": "shear_tab",
            "plate_thickness": lay.tab_thickness, "plate_height": height, "edge": edge,
            "bolts": group(bolt, rows, 1, pitch, 0.0), "weld": weld(height),
            "auto": auto("shear_tab")}),
        "end_plate" => serde_json::json!({"template": "end_plate",
            "plate_thickness": lay.end_plate_thickness, "edge": edge,
            "bolts": group(bolt, rows, 2, pitch, lay.end_gauge),
            "weld": weld(height), "auto": auto("end_plate")}),
        "clip_angle" => serde_json::json!({"template": "clip_angle",
            "angle_leg": lay.angle_leg,
            "angle_thickness": lay.angle_thickness, "angle_length": height,
            "bolts": group(bolt, rows, 1, pitch, 0.0), "auto": auto("clip_angle")}),
        "seat_angle" => serde_json::json!({"template": "seat_angle",
            "angle_leg": 0.1016, "angle_thickness": t(0.0125),
            "angle_length": round_up(s.bf, 0.01).max(0.12),
            "bolts": group(bolt, 1, 2, pitch, round_up(s.bf * 0.6, 0.01).max(0.07))}),
        "bolted_splice" => {
            let fb = default_bolt(ws, false, 0.019);
            let cols = if s.bf >= 0.15 { 2 } else { 1 };
            let rows = if s.d > 0.4 { 3 } else { 2 };
            let fl = round_up(2.0 * ((rows - 1) as f64 * pitch + 2.0 * edge) + 0.01, 0.01);
            let wrows = ((rows as f64 * 0.8) as u32).max(2).min(rows + 1);
            serde_json::json!({"template": "bolted_splice",
                "flange_plate_thickness": t(s.tf.max(0.008)), "flange_plate_length": fl,
                "inner_plates": s.bf >= 0.15,
                "flange_bolts": group(&fb, rows, cols, pitch, round_up(s.bf * 0.55, 0.01)),
                "web_plate_thickness": t((s.tw * 0.75).max(0.0063)),
                "web_plate_height": height.min(flat),
                "web_plate_length": round_up(2.0 * (2.0 * edge) + 0.01 + pitch, 0.01),
                "web_bolts": group(&fb, wrows.min(rows), 1, pitch, pitch)})
        }
        "welded_splice" => serde_json::json!({"template": "welded_splice",
            "stagger": round_up(s.bf * 0.5, 0.01)}),
        "gusset_plate" => serde_json::json!({"template": "gusset_plate",
            "plate_thickness": t(0.0095), "b": 0.2, "l": round_up(2.0 * pitch + 3.0 * edge, 0.01),
            "bolts": group(bolt, 3, 1, pitch, 0.0), "weld": weld(0.2)}),
        "rod_end" => serde_json::json!({"template": "rod_end", "plate_thickness": t(0.0095),
            "b": 0.08, "l": 0.12, "turnbuckle": true,
            "bolts": group(&default_bolt(ws, false, 0.019), 1, 1, 0.0, 0.0), "weld": weld(0.12)}),
        "anchor_plate" => {
            let a = default_bolt(ws, true, 0.019);
            serde_json::json!({"template": "anchor_plate", "plate_thickness": t(0.019),
                "b": round_up(s.bf + 0.1, 0.01), "l": round_up(s.d + 0.1, 0.01),
                "anchors": group(&a, 2, 2, round_up(s.d, 0.01), round_up(s.bf, 0.01))})
        }
        // base plates: the column's footprint plus 50 mm a side, four anchors between the
        // flanges' tips; variants add J hooks and welded stiffeners (as in the figure of a
        // stiffened base with J anchors and plate washers)
        _ => {
            let a = default_bolt(ws, true, if s.d > 0.35 { 0.025 } else { 0.019 });
            let b = round_up(s.bf + 0.1, 0.01);
            let l = round_up(s.d + 0.15, 0.01);
            let mut bp = serde_json::json!({"template": "base_plate",
                "plate_thickness": t(if s.d > 0.35 { 0.025 } else { 0.019 }), "b": b, "l": l,
                "anchors": group(&a, 2, 2, round_up(s.d - 2.0 * s.tf - 0.04, 0.01).max(0.08),
                    round_up(s.bf * 0.6, 0.01))});
            if item.id.ends_with("_j") {
                bp["anchor_shape"] = "j_hook".into();
                bp["embedment"] = round_up(15.0 * a.diameter, 0.05).into();
            }
            if item.id.starts_with("base_plate_stiffened") {
                let width = ((l - s.d) / 2.0).max(0.04);
                let height = round_up((2.0 * width).max(0.1), 0.01);
                bp["stiffeners"] = serde_json::json!({
                    "thickness": t(0.0095), "height": height, "width": width, "layout": "web",
                    "weld": weld(height)});
            }
            bp
        }
    };
    if let Some(at) = at {
        v["at"] = serde_json::to_value(at).unwrap_or_default();
    }
    v
}

// ------------------------------------------------------------------ components

fn yes() -> bool {
    true
}

/// A component: what `create_component` builds. Lengths in m; sections and materials default
/// to the workspace's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "component", rename_all = "snake_case")]
pub enum ComponentSpec {
    /// Two crossing braces between two columns, from the foot of each to the top of the other,
    /// with a bolted gusset plate at each end. `bottom` and `top` move the ends up from the
    /// columns' feet and down from their tops.
    XBracing {
        columns: [String; 2],
        #[serde(default)]
        section: Option<SectionRef>,
        #[serde(default)]
        material: Option<String>,
        #[serde(default = "yes")]
        gussets: bool,
        #[serde(default)]
        bottom: f64,
        #[serde(default)]
        top: f64,
    },
    /// Two crossing round-bar tension rods between two columns, pinned through clevises to lug
    /// plates, tensioned by turnbuckles.
    TensionRods {
        columns: [String; 2],
        /// Rod diameter (m); 16 mm when omitted.
        #[serde(default)]
        diameter: Option<f64>,
        #[serde(default)]
        material: Option<String>,
        #[serde(default = "yes")]
        turnbuckle: bool,
        #[serde(default)]
        bottom: f64,
        #[serde(default)]
        top: f64,
    },
    /// A straight steel stair from `start` (foot, middle of the first riser line) to `end`
    /// (top landing): two flat-bar stringers and checkered-plate treads, as many risers as it
    /// takes to stay at or below `max_riser`.
    Stair {
        start: [f64; 3],
        end: [f64; 3],
        /// Clear width (m); 1.0 when omitted.
        #[serde(default)]
        width: Option<f64>,
        #[serde(default)]
        stringer: Option<SectionRef>,
        /// Tread plate thickness (m); the series' plate closest to 4.75 mm when omitted.
        #[serde(default)]
        tread_thickness: Option<f64>,
        /// Largest riser (m); 0.18 when omitted.
        #[serde(default)]
        max_riser: Option<f64>,
        #[serde(default)]
        material: Option<String>,
    },
    /// A guardrail along `start`→`end` (walking level): posts at most `spacing` apart, a top
    /// rail at `height`, a mid rail and an optional toe board.
    Guardrail {
        start: [f64; 3],
        end: [f64; 3],
        /// Height of the top rail (m); 1.10 when omitted (NBR 9077, OSHA 1910.29 ≥ 1.07).
        #[serde(default)]
        height: Option<f64>,
        /// Largest post spacing (m); 1.5 when omitted.
        #[serde(default)]
        spacing: Option<f64>,
        #[serde(default)]
        post: Option<SectionRef>,
        #[serde(default)]
        rail: Option<SectionRef>,
        #[serde(default = "yes")]
        mid_rail: bool,
        #[serde(default)]
        toe_board: bool,
        #[serde(default)]
        material: Option<String>,
    },
    /// A cast-in-place concrete stair (RFC 0012) from `start` (foot of the first flight, middle
    /// of its first riser line, at the lower floor) towards `end` (plan: the last riser line
    /// of a straight stair, the far edge of the landing of a U-shaped one; elevation: the upper
    /// floor). Flights and landings are concrete strips of the stair's width and the waist's
    /// thickness, analysed with the frame; their foot and top must bear on a beam, a wall or a
    /// slab. A U-shaped stair's landing bears on `landing_beam` (two columns between which a
    /// landing beam is built at half height) or on an existing member.
    ConcreteStair {
        start: [f64; 3],
        end: [f64; 3],
        #[serde(default)]
        layout: StairLayout,
        /// Where the second flight of a U-shaped stair runs, looking up the first.
        #[serde(default)]
        side: Side,
        /// Clear width of a flight (m); 1.20 when omitted.
        #[serde(default)]
        width: Option<f64>,
        /// Slab thickness across the slope (m); the horizontal span / 30 (≥ 0.10) when omitted.
        #[serde(default)]
        waist: Option<f64>,
        /// Well between the flights of a U-shaped stair (m); 0.10 when omitted.
        #[serde(default)]
        gap: Option<f64>,
        /// Depth of the landing along the run (m); the width when omitted.
        #[serde(default)]
        landing: Option<f64>,
        /// Largest riser (m); 0.18 when omitted.
        #[serde(default)]
        max_riser: Option<f64>,
        /// Two columns: a landing beam is built between them at the landing's elevation.
        #[serde(default)]
        landing_beam: Option<[String; 2]>,
        /// Section of the landing beam; 0.15 × 0.40 m when omitted.
        #[serde(default)]
        landing_beam_section: Option<SectionRef>,
        /// Finishes on the steps and the landing (Pa, case G); 1000 when omitted.
        #[serde(default)]
        finishes: Option<f64>,
        /// Live load (Pa, case Q); 3000 when omitted (NBR 6120 stairs with public access).
        #[serde(default)]
        live_load: Option<f64>,
        /// Concrete class; C30 (or the workspace's first) when omitted.
        #[serde(default)]
        material: Option<String>,
    },
    /// An elevated concrete water tank (RFC 0012): bottom slab, four walls and a lid on the
    /// rectangle whose opposite wall-axis corners are `start` and `end`, from `start`'s
    /// elevation up `height` (or to `end`'s elevation), and the water as hydrostatic loads in
    /// case `case` (category silo_reservoir).
    WaterTank {
        start: [f64; 3],
        end: [f64; 3],
        /// Height from the bottom slab to the lid (m); `end`'s elevation minus `start`'s when
        /// omitted.
        #[serde(default)]
        height: Option<f64>,
        /// Wall thickness (m); 0.20 when omitted (NBR 6118 13.2.3: 19 cm for walls).
        #[serde(default)]
        wall: Option<f64>,
        /// Bottom slab thickness (m); 0.15 when omitted.
        #[serde(default)]
        base: Option<f64>,
        /// Lid thickness (m); 0.10 when omitted.
        #[serde(default)]
        lid: Option<f64>,
        /// Build the bottom slab; `false` puts the water on the existing slab there.
        #[serde(default = "yes")]
        base_slab: bool,
        /// Build the lid.
        #[serde(default = "yes")]
        lid_slab: bool,
        /// Distance from the water's surface to the lid (m); 0.30 when omitted.
        #[serde(default)]
        freeboard: Option<f64>,
        /// Load case of the water; "A" when omitted, created if missing.
        #[serde(default)]
        case: Option<String>,
        /// Waterproofing and screed on the bottom and the lid (Pa, case G); 1000 when omitted.
        #[serde(default)]
        finishes: Option<f64>,
        /// Live load on the lid (Pa, case Q); 1000 when omitted.
        #[serde(default)]
        lid_live_load: Option<f64>,
        /// Concrete class; C30 (or the workspace's first) when omitted.
        #[serde(default)]
        material: Option<String>,
    },
    /// A component of a plugin package (RFC 0009), built by its process from the picks and
    /// the parameters its manifest declares (defaults fill the missing ones).
    Plugin {
        /// The package id.
        plugin: String,
        /// The component id in the package.
        id: String,
        #[serde(default)]
        members: Vec<String>,
        #[serde(default)]
        points: Vec<[f64; 3]>,
        #[serde(default)]
        params: serde_json::Map<String, serde_json::Value>,
    },
    /// Cladding panels (roof or wall) over two or more parallel supports (purlins, girts,
    /// beams): one panel field spanning from the first to the last support, sitting on them,
    /// and the panel's weight as a G load on each support by its tributary width. `panel` is a
    /// designation of the workspace's panel series.
    Cladding {
        supports: Vec<String>,
        panel: String,
        /// How far the panels run past the outer supports (m); 0 when omitted.
        #[serde(default)]
        overhang: f64,
    },
}

/// How a concrete stair runs between its floors.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum StairLayout {
    /// One flight from floor to floor.
    #[default]
    Straight,
    /// Two flights side by side, turning on a landing at half height.
    UTurn,
}

/// A side, looking along a direction.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    #[default]
    Left,
    Right,
}

impl ComponentSpec {
    pub fn kind(&self) -> &'static str {
        match self {
            ComponentSpec::XBracing { .. } => "x_bracing",
            ComponentSpec::TensionRods { .. } => "tension_rods",
            ComponentSpec::Stair { .. } => "stair",
            ComponentSpec::ConcreteStair { .. } => "concrete_stair",
            ComponentSpec::WaterTank { .. } => "water_tank",
            ComponentSpec::Guardrail { .. } => "guardrail",
            ComponentSpec::Cladding { .. } => "cladding",
            ComponentSpec::Plugin { .. } => "plugin",
        }
    }

    /// The mark prefix of a component of this kind.
    pub fn prefix(&self) -> String {
        if let ComponentSpec::Plugin { plugin, id, .. } = self {
            return crate::plugins::registry()
                .active_package(plugin)
                .and_then(|(_, m)| m.component(id))
                .map(crate::plugins::Manifest::prefix_of)
                .unwrap_or_else(|| "PG".into());
        }
        match self {
            ComponentSpec::XBracing { .. } => "CV",
            ComponentSpec::TensionRods { .. } => "TR",
            ComponentSpec::Stair { .. } | ComponentSpec::ConcreteStair { .. } => "ESC",
            ComponentSpec::WaterTank { .. } => "RES",
            ComponentSpec::Guardrail { .. } => "GC",
            ComponentSpec::Cladding { .. } => "PN",
            ComponentSpec::Plugin { .. } => unreachable!("handled above"),
        }
        .to_string()
    }

    /// A component of the panel's item: its spec with the picks filled in and the rest left to
    /// the defaults.
    pub fn for_item(
        item: &str,
        members: &[String],
        points: &[[f64; 3]],
        ws: &Workspace,
    ) -> Option<Self> {
        if let Some(p) = self::item(item).and_then(|i| i.plugin) {
            return Some(ComponentSpec::Plugin {
                plugin: p.package.clone(),
                id: p.decl.id.clone(),
                members: members.to_vec(),
                points: points.to_vec(),
                params: p
                    .decl
                    .params
                    .iter()
                    .filter_map(|x| x.default.clone().map(|d| (x.key.clone(), d)))
                    .collect(),
            });
        }
        let two = |v: &[String]| (v.len() >= 2).then(|| [v[0].clone(), v[1].clone()]);
        let pts = (points.len() >= 2).then(|| (points[0], points[1]));
        Some(match item {
            "x_bracing" => ComponentSpec::XBracing {
                columns: two(members)?,
                section: None,
                material: None,
                gussets: true,
                bottom: 0.0,
                top: 0.0,
            },
            "tension_rods" => ComponentSpec::TensionRods {
                columns: two(members)?,
                diameter: None,
                material: None,
                turnbuckle: true,
                bottom: 0.0,
                top: 0.0,
            },
            "stair" => {
                let (start, end) = pts?;
                ComponentSpec::Stair {
                    start,
                    end,
                    width: None,
                    stringer: None,
                    tread_thickness: None,
                    max_riser: None,
                    material: None,
                }
            }
            "concrete_stair" => {
                let (start, end) = pts?;
                ComponentSpec::ConcreteStair {
                    start,
                    end,
                    layout: StairLayout::Straight,
                    side: Side::Left,
                    width: Some(1.2),
                    waist: None,
                    gap: Some(0.10),
                    landing: None,
                    max_riser: Some(0.18),
                    landing_beam: None,
                    landing_beam_section: None,
                    finishes: Some(1000.0),
                    live_load: Some(3000.0),
                    material: None,
                }
            }
            "water_tank" => {
                let (start, end) = pts?;
                // two points picked on one plane give the plan; the height is then the default
                let height = ((end[2] - start[2]).abs() < 0.5).then_some(2.0);
                ComponentSpec::WaterTank {
                    start,
                    end,
                    height,
                    wall: Some(0.20),
                    base: Some(0.15),
                    lid: Some(0.10),
                    base_slab: true,
                    lid_slab: true,
                    freeboard: Some(0.30),
                    case: None,
                    finishes: Some(1000.0),
                    lid_live_load: Some(1000.0),
                    material: None,
                }
            }
            "guardrail" => {
                let (start, end) = pts?;
                ComponentSpec::Guardrail {
                    start,
                    end,
                    height: None,
                    spacing: None,
                    post: None,
                    rail: None,
                    mid_rail: true,
                    toe_board: false,
                    material: None,
                }
            }
            "roof_cladding" | "wall_cladding" => {
                let usage = if item == "roof_cladding" {
                    steel_domain::catalog::PanelUse::Roof
                } else {
                    steel_domain::catalog::PanelUse::Wall
                };
                let panel = ws
                    .panels()?
                    .panels()
                    .iter()
                    .find(|p| p.usage == usage && p.core != steel_domain::catalog::PanelCore::None)?
                    .designation
                    .clone();
                (members.len() >= 2).then_some(())?;
                ComponentSpec::Cladding {
                    supports: members.to_vec(),
                    panel,
                    overhang: 0.0,
                }
            }
            _ => return None,
        })
    }
}

/// What a component expands to: the commands that build its parts, the names of the parts
/// to tag, and whether they stay out of the analysis.
pub struct Expansion {
    pub commands: Vec<Command>,
    pub parts: Vec<String>,
    pub non_structural: Vec<String>,
}

type P = [f64; 3];
/// A cladding support: mark, axis start and end, section depth.
type Support = (String, P, P, f64);
fn add(a: P, b: P) -> P {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: P, k: f64) -> P {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P) -> P {
    let l = len(a);
    if l < 1e-12 { a } else { mul(a, 1.0 / l) }
}
fn pt(p: core_bim::Point3) -> P {
    [p.x, p.y, p.z]
}

fn chs(d: f64, t: f64) -> SectionRef {
    SectionRef::Parametric(ParametricSection::Chs { d, t })
}

/// The steel grade parts are made of: the one given, or the workspace's first.
fn grade(ws: &Workspace, given: &Option<String>) -> String {
    given.clone().unwrap_or_else(|| {
        ws.steel_grades
            .first()
            .copied()
            .unwrap_or("A36")
            .to_string()
    })
}

fn member(
    kind: MemberKind,
    name: &str,
    a: P,
    b: P,
    section: SectionRef,
    material: &str,
) -> Command {
    Command::CreateMember {
        kind,
        start: a,
        end: b,
        material: material.to_string(),
        section,
        name: Some(name.to_string()),
        level: None,
        rotation: 0.0,
        releases: Some(core_bim::Releases::PINNED),
        member_type: None,
    }
}

/// The commands that build a component named `name` in model `m`.
pub fn expand(
    m: &Model,
    ws: &Workspace,
    spec: &ComponentSpec,
    name: &str,
) -> Result<Expansion, String> {
    if let ComponentSpec::Plugin {
        plugin,
        id,
        members,
        points,
        params,
    } = spec
    {
        return crate::plugins::requests::expand_component(
            m, ws, plugin, id, members, points, params, name,
        );
    }
    let el = |r: &str| -> Result<&core_bim::Element, String> {
        let id = m.resolve(r).map_err(|e| e.to_string())?;
        Ok(&m.elements[&id])
    };
    let mut cmds = vec![];
    let mut parts = vec![];
    let mut non_structural = vec![];
    match spec {
        ComponentSpec::XBracing {
            columns,
            material,
            bottom,
            top,
            ..
        }
        | ComponentSpec::TensionRods {
            columns,
            material,
            bottom,
            top,
            ..
        } => {
            let rods = matches!(spec, ComponentSpec::TensionRods { .. });
            let (section, gussets) = match spec {
                ComponentSpec::XBracing {
                    section, gussets, ..
                } => (section.clone(), *gussets),
                _ => (None, true),
            };
            let mut ends = vec![];
            for c in columns {
                let e = el(c)?;
                if e.member_kind() != Some(MemberKind::Column) {
                    return Err(format!("{} is not a column", e.label()));
                }
                let a = e.axis().ok_or("column without axis")?;
                let (lo, hi) = (pt(a.lower()), pt(a.upper()));
                if hi[2] - lo[2] <= bottom + top + 0.3 {
                    return Err("the columns are too short for the bracing".into());
                }
                ends.push((
                    e.label(),
                    add(lo, [0.0, 0.0, *bottom]),
                    sub(hi, [0.0, 0.0, *top]),
                ));
            }
            if len(sub(ends[0].1, ends[1].1)) < 0.5 {
                return Err("the two columns must stand apart".into());
            }
            let mat = grade(ws, material);
            let (sec, rod_d) = match spec {
                ComponentSpec::TensionRods { diameter, .. } => {
                    let d = diameter.unwrap_or(0.016);
                    (SectionRef::Parametric(ParametricSection::RoundBar { d }), d)
                }
                _ => (section.clone().unwrap_or_else(|| chs(0.0889, 0.004)), 0.0),
            };
            let item_id = if rods { "rod_end" } else { "gusset_plate" };
            let it = item(item_id).expect("catalog item");
            for (k, (from, to)) in [(0usize, 1usize), (1, 0)].into_iter().enumerate() {
                let n = format!("{name}-{}", k + 1);
                cmds.push(member(
                    MemberKind::Brace,
                    &n,
                    ends[from].1,
                    ends[to].2,
                    sec.clone(),
                    &mat,
                ));
                parts.push(n.clone());
                if rods || gussets {
                    for (at, support) in [
                        (MemberEnd::Start, &ends[from].0),
                        (MemberEnd::End, &ends[to].0),
                    ] {
                        let mut s = connection_preset(
                            ws,
                            &Detailing::of(ws, &m.detailing),
                            it,
                            Sizes::default(),
                            Some(at),
                        );
                        if rods {
                            // a turnbuckle on each rod, drawn at its lower end
                            s["turnbuckle"] = (matches!(
                                spec,
                                ComponentSpec::TensionRods {
                                    turnbuckle: true,
                                    ..
                                }
                            ) && at == MemberEnd::Start)
                                .into();
                            let _ = rod_d;
                        }
                        let cn = format!("{n}{}", if at == MemberEnd::Start { "A" } else { "B" });
                        cmds.push(Command::CreateConnection {
                            members: vec![n.clone(), support.clone()],
                            material: mat.clone(),
                            spec: s,
                            name: Some(cn.clone()),
                        });
                        parts.push(cn);
                    }
                }
            }
        }
        ComponentSpec::Stair {
            start,
            end,
            width,
            stringer,
            tread_thickness,
            max_riser,
            material,
        } => {
            let w = width.unwrap_or(1.0);
            let h_total = end[2] - start[2];
            let run = [end[0] - start[0], end[1] - start[1], 0.0];
            let r = len(run);
            if h_total < 0.3 || r < 0.3 || w < 0.4 {
                return Err(
                    "a stair needs at least 0.3 m of rise and run and 0.4 m of width".into(),
                );
            }
            let max_riser = max_riser.unwrap_or(0.18);
            let n = (h_total / max_riser).ceil().max(2.0) as usize;
            let riser = h_total / n as f64;
            let going = r / n as f64;
            if going < 0.22 {
                return Err(format!(
                    "the stair is too steep: {n} risers of {:.0} mm leave goings of {:.0} mm \
                     (at least 220 mm); lengthen the run",
                    riser * 1000.0,
                    going * 1000.0
                ));
            }
            let u = unit(run);
            let side = unit(cross([0.0, 0.0, 1.0], u));
            let mat = grade(ws, material);
            let sec =
                stringer
                    .clone()
                    .unwrap_or(SectionRef::Parametric(ParametricSection::FlatBar {
                        b: 0.2,
                        t: 0.0095,
                    }));
            for (k, sgn) in [(1, -1.0), (2, 1.0)] {
                let n = format!("{name}-B{k}");
                let off = mul(side, sgn * w / 2.0);
                let mut c = member(
                    MemberKind::Beam,
                    &n,
                    add(*start, off),
                    add(*end, off),
                    sec.clone(),
                    &mat,
                );
                if let Command::CreateMember { releases, .. } = &mut c {
                    *releases = Some(core_bim::Releases::PINNED);
                }
                cmds.push(c);
                parts.push(n.clone());
                non_structural.push(n);
            }
            let t = tread_thickness.unwrap_or_else(|| plate_at_least(ws, 0.00475));
            let half = w / 2.0 - 0.01;
            for k in 1..n {
                let z = start[2] + k as f64 * riser;
                let a = (k - 1) as f64 * going;
                let b = k as f64 * going + 0.02; // 20 mm nosing over the next tread
                let at = |along: f64, across: f64| {
                    let p = add(add(*start, mul(u, along)), mul(side, across));
                    [p[0], p[1], z - t]
                };
                let n = format!("{name}-D{k}");
                cmds.push(Command::CreatePlate {
                    outline: vec![at(a, -half), at(b, -half), at(b, half), at(a, half)],
                    thickness: t,
                    material: mat.clone(),
                    name: Some(n.clone()),
                    level: None,
                });
                parts.push(n);
            }
        }
        ComponentSpec::ConcreteStair { .. } => {
            concrete_stair(m, ws, spec, name, &mut cmds, &mut parts)?;
        }
        ComponentSpec::WaterTank { .. } => {
            water_tank(m, ws, spec, name, &mut cmds, &mut parts)?;
        }
        ComponentSpec::Guardrail {
            start,
            end,
            height,
            spacing,
            post,
            rail,
            mid_rail,
            toe_board,
            material,
        } => {
            let h = height.unwrap_or(1.10);
            let span = sub(*end, *start);
            let l = len(span);
            if l < 0.3 || !(0.5..=2.0).contains(&h) {
                return Err("a guardrail needs 0.3 m of length and a height of 0.5 to 2 m".into());
            }
            let s = spacing.unwrap_or(1.5).max(0.3);
            let posts = (l / s).ceil() as usize + 1;
            let mat = grade(ws, material);
            let post_sec = post.clone().unwrap_or_else(|| chs(0.0483, 0.0032));
            let rail_sec = rail.clone().unwrap_or_else(|| chs(0.0422, 0.0026));
            let up = [0.0, 0.0, 1.0];
            for i in 0..posts {
                let p = add(*start, mul(span, i as f64 / (posts - 1) as f64));
                let n = format!("{name}-M{}", i + 1);
                cmds.push(member(
                    MemberKind::Column,
                    &n,
                    p,
                    add(p, mul(up, h)),
                    post_sec.clone(),
                    &mat,
                ));
                parts.push(n.clone());
                non_structural.push(n);
            }
            let mut rails = vec![("C", h)];
            if *mid_rail {
                rails.push(("I", h / 2.0));
            }
            for (tag, z) in rails {
                let n = format!("{name}-{tag}");
                cmds.push(member(
                    MemberKind::Beam,
                    &n,
                    add(*start, mul(up, z)),
                    add(*end, mul(up, z)),
                    rail_sec.clone(),
                    &mat,
                ));
                parts.push(n.clone());
                non_structural.push(n);
            }
            if *toe_board {
                let n = format!("{name}-R");
                let t = plate_at_least(ws, 0.00475);
                cmds.push(Command::CreatePlate {
                    outline: vec![
                        *start,
                        *end,
                        add(*end, mul(up, 0.1)),
                        add(*start, mul(up, 0.1)),
                    ],
                    thickness: t,
                    material: mat,
                    name: Some(n.clone()),
                    level: None,
                });
                parts.push(n);
            }
        }
        ComponentSpec::Cladding {
            supports,
            panel,
            overhang,
        } => {
            let p = ws
                .panels()
                .and_then(|s| s.find(panel))
                .or_else(|| steel_domain::catalog::panel(panel))
                .ok_or_else(|| format!("'{panel}' is not a panel of the catalog"))?;
            if supports.len() < 2 {
                return Err("cladding needs at least two supports".into());
            }
            let mut sup = vec![];
            for r in supports {
                let e = el(r)?;
                let a = e
                    .axis()
                    .ok_or_else(|| format!("{} is not a member", e.label()))?;
                let depth =
                    analysis_engine::PropertyResolver::resolve(&crate::resolver::DomainResolver, e)
                        .map(|p| p.section.depth)
                        .unwrap_or(0.0);
                sup.push((e.label(), pt(a.start), pt(a.end), depth));
            }
            let d = unit(sub(sup[0].2, sup[0].1));
            for s in &sup[1..] {
                if len(cross(d, unit(sub(s.2, s.1)))) > 0.05 {
                    return Err(format!("{} is not parallel to {}", s.0, sup[0].0));
                }
            }
            // order across the supports, measured from the first
            let mid = |s: &Support| mul(add(s.1, s.2), 0.5);
            let m0 = mid(&sup[0]);
            let far = sup
                .iter()
                .max_by(|a, b| len(sub(mid(a), m0)).total_cmp(&len(sub(mid(b), m0))))
                .map(mid)
                .unwrap_or(m0);
            let across = sub(far, m0);
            let across = sub(across, mul(d, dot(across, d)));
            if len(across) < 0.2 {
                return Err("the supports must stand apart".into());
            }
            let c = unit(across);
            let mut pos: Vec<(f64, &Support)> =
                sup.iter().map(|s| (dot(sub(mid(s), m0), c), s)).collect();
            pos.sort_by(|a, b| a.0.total_cmp(&b.0));
            // the panel's plane: on top of the supports (normal pointing up, or out for walls)
            let mut normal = unit(cross(d, c));
            if normal[2] < -1e-6 || (normal[2].abs() < 1e-6 && dot(normal, [1.0, 1.0, 0.0]) < 0.0) {
                normal = mul(normal, -1.0);
            }
            let (s0, s1) = (dot(sub(sup[0].1, m0), d), dot(sub(sup[0].2, m0), d));
            let (lo, hi) = (s0.min(s1), s0.max(s1));
            let (c0, c1) = (pos[0].0 - overhang, pos[pos.len() - 1].0 + overhang);
            let lift = pos.iter().map(|x| x.1.3).fold(0.0, f64::max) / 2.0;
            let corner =
                |a: f64, b: f64| add(add(add(m0, mul(d, a)), mul(c, b)), mul(normal, lift));
            let n = format!("{name}-P");
            cmds.push(Command::CreatePlate {
                outline: vec![
                    corner(lo, c0),
                    corner(hi, c0),
                    corner(hi, c1),
                    corner(lo, c1),
                ],
                thickness: p.thickness(),
                material: grade(ws, &None),
                name: Some(n.clone()),
                level: None,
            });
            parts.push(n);
            if !m.load_cases.contains_key("G") {
                cmds.push(Command::create_load_case(
                    "G",
                    LoadNature::Permanent,
                    String::new(),
                ));
            }
            for (i, (t, s)) in pos.iter().enumerate() {
                let before = if i == 0 {
                    *t - c0
                } else {
                    (t - pos[i - 1].0) / 2.0
                };
                let after = if i + 1 == pos.len() {
                    c1 - t
                } else {
                    (pos[i + 1].0 - t) / 2.0
                };
                let q = p.weight() * (before + after);
                if q > 0.0 {
                    cmds.push(Command::uniform_load(&s.0, "G", q, LoadDirection::Gravity));
                }
            }
        }
        ComponentSpec::Plugin { .. } => unreachable!("expanded by its plugin above"),
    }
    Ok(Expansion {
        commands: cmds,
        parts,
        non_structural,
    })
}

// ------------------------------------------------------------------ concrete (RFC 0012)

/// Unit weight of reinforced concrete (N/m³), for the steps cast on a flight.
const GAMMA_CONCRETE: f64 = 25e3;
/// Unit weight of water (N/m³).
const GAMMA_WATER: f64 = 10e3;
/// How far a support point may lie from a member's axis (m).
const BEARING_TOL: f64 = 0.02;

/// The concrete class parts are made of: the one given, C30, or the workspace's first.
fn concrete_class(ws: &Workspace, given: &Option<String>) -> String {
    given.clone().unwrap_or_else(|| {
        ws.concrete_classes
            .iter()
            .find(|c| **c == "C30")
            .or(ws.concrete_classes.first())
            .copied()
            .unwrap_or("C30")
            .to_string()
    })
}

fn rect(b: f64, h: f64) -> SectionRef {
    SectionRef::Rectangular { b, h }
}

/// Distance from `p` to the segment `a`–`b`.
fn to_segment(p: P, a: P, b: P) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    let t = if l2 < 1e-12 {
        0.0
    } else {
        (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0)
    };
    len(sub(p, add(a, mul(ab, t))))
}

/// Whether the plan point (x, y) is inside the polygon (ray casting).
fn inside(x: f64, y: f64, poly: &[core_bim::Point3]) -> bool {
    let mut c = false;
    let n = poly.len();
    for i in 0..n {
        let (a, b) = (poly[i], poly[(i + n - 1) % n]);
        if (a.y > y) != (b.y > y) && x < (b.x - a.x) * (y - a.y) / (b.y - a.y) + a.x {
            c = !c;
        }
    }
    c
}

/// Whether something in the model carries a point: the axis of a structural member passes
/// through it, or a slab at its elevation covers it.
fn bears(m: &Model, p: P) -> bool {
    m.elements.values().any(|e| {
        if e.ext.get(NON_STRUCTURAL).and_then(|v| v.as_bool()) == Some(true) {
            return false;
        }
        if let Some(a) = e.axis() {
            return to_segment(p, pt(a.start), pt(a.end)) <= BEARING_TOL;
        }
        match &e.kind {
            ElementKind::Slab { outline, .. } => outline
                .first()
                .is_some_and(|o| (o.z - p[2]).abs() <= BEARING_TOL && inside(p[0], p[1], outline)),
            _ => false,
        }
    })
}

/// The name of the level at elevation `z`, if there is one.
fn level_at(m: &Model, z: f64) -> Option<String> {
    m.levels
        .values()
        .find(|l| (l.elevation - z).abs() < 1e-3)
        .map(|l| l.name.clone())
}

/// `create_load_case` for G or Q when the model lacks it.
fn ensure_case(m: &Model, cmds: &mut Vec<Command>, id: &str) {
    if !m.load_cases.contains_key(id)
        && !cmds
            .iter()
            .any(|c| matches!(c, Command::CreateLoadCase { id: x, .. } if x == id))
    {
        let nature = if id == "G" {
            LoadNature::Permanent
        } else {
            LoadNature::Variable
        };
        cmds.push(Command::create_load_case(id, nature, String::new()));
    }
}

fn fmt_point(p: P) -> String {
    format!("({:.2}, {:.2}, {:.2})", p[0], p[1], p[2])
}

fn concrete_stair(
    m: &Model,
    ws: &Workspace,
    spec: &ComponentSpec,
    name: &str,
    cmds: &mut Vec<Command>,
    parts: &mut Vec<String>,
) -> Result<(), String> {
    let ComponentSpec::ConcreteStair {
        start,
        end,
        layout,
        side,
        width,
        waist,
        gap,
        landing,
        max_riser,
        landing_beam,
        landing_beam_section,
        finishes,
        live_load,
        material,
    } = spec
    else {
        unreachable!("called for concrete stairs")
    };
    let w = width.unwrap_or(1.2);
    let h_total = end[2] - start[2];
    let plan = [end[0] - start[0], end[1] - start[1], 0.0];
    if h_total < 0.5 || len(plan) < 0.5 || w < 0.6 {
        return Err(
            "a concrete stair needs at least 0.5 m of rise and run and 0.6 m of width".into(),
        );
    }
    let u = unit(plan);
    let left = cross([0.0, 0.0, 1.0], u);
    let max_r = max_riser.unwrap_or(0.18);
    if !(0.10..=0.25).contains(&max_r) {
        return Err("the largest riser must be between 0.10 and 0.25 m".into());
    }
    let u_turn = *layout == StairLayout::UTurn;
    let mat = concrete_class(ws, material);
    let el = |r: &str| -> Result<&core_bim::Element, String> {
        let id = m.resolve(r).map_err(|e| e.to_string())?;
        Ok(&m.elements[&id])
    };

    // risers: an even number in a U-shaped stair, so that the landing is at half height
    let mut n = (h_total / max_r - 1e-9).ceil().max(2.0) as usize;
    if u_turn && n % 2 == 1 {
        n += 1;
    }
    let r = h_total / n as f64;
    let z_land = start[2] + h_total / 2.0;
    let well = gap.unwrap_or(0.10).max(0.0);
    let across = mul(
        left,
        if *side == Side::Left {
            w + well
        } else {
            -(w + well)
        },
    );

    // the run: to the landing beam's line when there is one, else to `end`
    let mut beam_line: Option<(P, P)> = None;
    let run = if u_turn {
        match landing_beam {
            Some([a, b]) => {
                let mut ends = vec![];
                for c in [a, b] {
                    let e = el(c)?;
                    if e.member_kind() != Some(MemberKind::Column) {
                        return Err(format!("{} is not a column", e.label()));
                    }
                    let ax = e.axis().ok_or("column without axis")?;
                    let (lo, hi) = (pt(ax.lower()), pt(ax.upper()));
                    if !(lo[2] + 0.1..=hi[2] - 0.1).contains(&z_land) {
                        return Err(format!(
                            "{} does not reach the landing at {z_land:.2} m",
                            e.label()
                        ));
                    }
                    ends.push([lo[0], lo[1], z_land]);
                }
                let d = sub(ends[1], ends[0]);
                if len(d) < 0.5 {
                    return Err("the two landing beam columns must stand apart".into());
                }
                if dot(unit(d), u).abs() > 0.02 {
                    return Err(
                        "the landing beam must run across the stair (square to the flights)".into(),
                    );
                }
                let t = dot(sub(ends[0], *start), u);
                beam_line = Some((ends[0], ends[1]));
                t
            }
            None => len(plan),
        }
    } else {
        len(plan)
    };
    let depth = landing.unwrap_or(w);
    let (flight_run, treads) = if u_turn {
        (run - depth, n / 2 - 1)
    } else {
        (run, n - 1)
    };
    if flight_run <= 0.0 || treads == 0 {
        return Err(format!(
            "no room for the flights: a run of {run:.2} m less the {depth:.2} m landing"
        ));
    }
    let g = flight_run / treads as f64;
    let blondel = 2.0 * r + g;
    if r > 0.19 || g < 0.25 || !(0.60..=0.66).contains(&blondel) {
        let fit = treads as f64 * (0.63 - 2.0 * r).max(0.25) + if u_turn { depth } else { 0.0 };
        return Err(format!(
            "{n} risers of {:.0} mm leave goings of {:.0} mm (2r + g = {:.0} mm); \
             NBR 9077 asks 2r + g between 630 and 640 mm: make the run about {fit:.2} m",
            r * 1000.0,
            g * 1000.0,
            blondel * 1000.0,
        ));
    }
    let h = waist.unwrap_or_else(|| round_up(run / 30.0, 0.01).max(0.10));
    if !(0.08..=0.40).contains(&h) {
        return Err("the waist must be between 0.08 and 0.40 m".into());
    }

    // points: A along the first flight, B along the second
    let at = |p: P, along: f64, z: f64| -> P {
        let q = add(p, mul(u, along));
        [q[0], q[1], z]
    };
    let a0 = *start;
    let b_foot = add(*start, across);
    let section = rect(w, h);
    let strip = |n: &str, a: P, b: P, rel: core_bim::Releases| Command::CreateMember {
        kind: MemberKind::Beam,
        start: a,
        end: b,
        material: mat.clone(),
        section: section.clone(),
        name: Some(n.to_string()),
        level: None,
        rotation: 0.0,
        releases: Some(rel),
        member_type: None,
    };
    let pin_start = core_bim::Releases {
        start: core_bim::EndRelease::PINNED,
        end: core_bim::EndRelease::RIGID,
    };
    let pin_end = core_bim::Releases {
        start: core_bim::EndRelease::RIGID,
        end: core_bim::EndRelease::PINNED,
    };
    // (part, is a flight)
    let mut strips: Vec<(String, bool)> = vec![];
    let mut supports: Vec<P> = vec![a0];
    if u_turn {
        if let Some((c0, c1)) = beam_line {
            let n_vp = format!("{name}-VP");
            cmds.push(Command::CreateMember {
                kind: MemberKind::Beam,
                start: c0,
                end: c1,
                material: mat.clone(),
                section: landing_beam_section.clone().unwrap_or(rect(0.15, 0.40)),
                name: Some(n_vp.clone()),
                level: None,
                rotation: 0.0,
                releases: None,
                member_type: None,
            });
            parts.push(n_vp);
        }
        let a1 = at(a0, flight_run, z_land);
        let a2 = at(a0, run, z_land);
        let b1 = at(b_foot, flight_run, z_land);
        let b2 = at(b_foot, run, z_land);
        let b0 = [b_foot[0], b_foot[1], end[2]];
        for (n, a, b, rel, flight) in [
            ("L1", a0, a1, pin_start, true),
            ("P1", a1, a2, pin_end, false),
            ("L2", b1, b0, pin_end, true),
            ("P2", b1, b2, pin_end, false),
        ] {
            let n = format!("{name}-{n}");
            cmds.push(strip(&n, a, b, rel));
            strips.push((n, flight));
        }
        supports.push(b0);
        match beam_line {
            Some((c0, c1)) => {
                for p in [a2, b2] {
                    if to_segment(p, c0, c1) > BEARING_TOL {
                        return Err(format!(
                            "the landing's edge at {} is off the landing beam: widen the bay \
                             or move the stair",
                            fmt_point(p)
                        ));
                    }
                }
            }
            None => supports.extend([a2, b2]),
        }
    } else {
        let top = at(a0, run, end[2]);
        let n = format!("{name}-L1");
        cmds.push(strip(&n, a0, top, core_bim::Releases::PINNED));
        strips.push((n, true));
        supports.push(top);
    }
    for p in supports {
        if !bears(m, p) {
            return Err(format!(
                "nothing carries the stair at {}: it needs a beam, a wall or a slab there",
                fmt_point(p)
            ));
        }
    }

    // loads per horizontal metre: steps and finishes (G), live load (Q)
    let fin = finishes.unwrap_or(1000.0);
    let live = live_load.unwrap_or(3000.0);
    ensure_case(m, cmds, "G");
    ensure_case(m, cmds, "Q");
    for (n, flight) in &strips {
        let g_load = (if *flight {
            GAMMA_CONCRETE * r / 2.0
        } else {
            0.0
        } + fin)
            * w;
        for (case, q) in [("G", g_load), ("Q", live * w)] {
            if q > 0.0 {
                let mut c = Command::uniform_load(n, case, q, LoadDirection::Gravity);
                if let Command::AddMemberLoad { projected, .. } = &mut c {
                    *projected = *flight;
                }
                cmds.push(c);
            }
        }
        // a strip of a one-way slab: slab bars and slab checks, not a beam's (RFC 0012)
        cmds.push(Command::SetExtension {
            element: n.clone(),
            key: concrete_domain::slab::STRIP_EXT.into(),
            value: true.into(),
        });
        parts.push(n.clone());
    }
    Ok(())
}

fn water_tank(
    m: &Model,
    ws: &Workspace,
    spec: &ComponentSpec,
    name: &str,
    cmds: &mut Vec<Command>,
    parts: &mut Vec<String>,
) -> Result<(), String> {
    use core_bim::{LoadCategory, PanelLoadDirection, PanelLoadKind};
    let ComponentSpec::WaterTank {
        start,
        end,
        height,
        wall,
        base,
        lid,
        base_slab,
        lid_slab,
        freeboard,
        case,
        finishes,
        lid_live_load,
        material,
    } = spec
    else {
        unreachable!("called for water tanks")
    };
    let (x0, x1) = (start[0].min(end[0]), start[0].max(end[0]));
    let (y0, y1) = (start[1].min(end[1]), start[1].max(end[1]));
    let zb = start[2];
    let hgt = height.unwrap_or(end[2] - start[2]);
    if x1 - x0 < 0.5 || y1 - y0 < 0.5 || hgt < 0.5 {
        return Err("a water tank needs at least 0.5 m of length, width and height".into());
    }
    let zt = zb + hgt;
    let fb = freeboard.unwrap_or(0.30);
    let hw = hgt - fb;
    if !(fb >= 0.0 && hw > 0.05) {
        return Err("the freeboard leaves no water in the tank".into());
    }
    let zs = zb + hw;
    let (tw, tb, tl) = (
        wall.unwrap_or(0.20),
        base.unwrap_or(0.15),
        lid.unwrap_or(0.10),
    );
    let mat = concrete_class(ws, material);
    let outline = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
    let case = case.clone().unwrap_or_else(|| "A".into());
    let level = |z: f64, tag: &str, cmds: &mut Vec<Command>| -> String {
        level_at(m, z).unwrap_or_else(|| {
            let n = format!("{name} {tag}");
            cmds.push(Command::CreateLevel {
                name: n.clone(),
                elevation: z,
            });
            n
        })
    };
    let panel = |element: &str, case: &str, kind: PanelLoadKind, q: f64| Command::AddPanelLoad {
        element: element.to_string(),
        case: case.to_string(),
        kind,
        direction: PanelLoadDirection::Normal,
        q: Some(q),
        q2: None,
        points: vec![],
        gamma: None,
        z0: None,
        dt: None,
        dt_t: None,
        projected: false,
    };
    let hydro = |element: &str, points: Vec<[f64; 2]>| Command::AddPanelLoad {
        element: element.to_string(),
        case: case.clone(),
        kind: PanelLoadKind::Hydrostatic,
        direction: PanelLoadDirection::Normal,
        q: Some(0.0),
        q2: None,
        points,
        gamma: Some(GAMMA_WATER),
        z0: Some(zs),
        dt: None,
        dt_t: None,
        projected: false,
    };
    // where the water stands: the tank's own bottom, or the slab already there
    let floor = if *base_slab {
        let lv = level(zb, "bottom", cmds);
        let n = format!("{name}-F");
        cmds.push(Command::CreateSlab {
            level: lv,
            outline: outline.clone(),
            thickness: tb,
            material: mat.clone(),
            name: Some(n.clone()),
        });
        parts.push(n.clone());
        n
    } else {
        let (cx, cy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0);
        m.elements
            .values()
            .find(|e| match &e.kind {
                ElementKind::Slab { outline, .. } => outline
                    .first()
                    .is_some_and(|o| (o.z - zb).abs() < 1e-3 && inside(cx, cy, outline)),
                _ => false,
            })
            .map(|e| e.id.to_string())
            .ok_or_else(|| format!("no slab at {zb:.2} m under the tank: build its bottom slab"))?
    };
    // walls walked clockwise in plan: each wall's local z (its left) points out of the tank
    let corners = [[x0, y0], [x0, y1], [x1, y1], [x1, y0]];
    for i in 0..4 {
        let n = format!("{name}-PA{}", i + 1);
        cmds.push(Command::CreateWall {
            start: corners[i],
            end: corners[(i + 1) % 4],
            base: zb,
            top: zt,
            thickness: tw,
            material: mat.clone(),
            name: Some(n.clone()),
            level: None,
        });
        parts.push(n);
    }
    if *lid_slab {
        let lv = level(zt, "top", cmds);
        let n = format!("{name}-T");
        cmds.push(Command::CreateSlab {
            level: lv,
            outline: outline.clone(),
            thickness: tl,
            material: mat.clone(),
            name: Some(n.clone()),
        });
        parts.push(n);
    }
    // the water: a variable action of the contents of a reservoir (γ truncated, ψ = 1.0)
    if !m.load_cases.contains_key(&case) {
        let mut c =
            Command::create_load_case(case.clone(), LoadNature::Variable, "Water in the reservoir");
        if let Command::CreateLoadCase { category, .. } = &mut c {
            *category = Some(LoadCategory::SiloReservoir);
        }
        cmds.push(c);
    }
    for i in 0..4 {
        cmds.push(hydro(&format!("{name}-PA{}", i + 1), vec![]));
    }
    // on the floor: the pressure at the bottom, over the tank's footprint
    let footprint = if *base_slab { vec![] } else { outline.clone() };
    cmds.push(hydro(&floor, footprint.clone()));
    ensure_case(m, cmds, "G");
    ensure_case(m, cmds, "Q");
    let fin = finishes.unwrap_or(1000.0);
    if fin > 0.0 {
        let mut c = panel(&floor, "G", PanelLoadKind::Pressure, fin);
        if let Command::AddPanelLoad { points, .. } = &mut c {
            *points = footprint;
        }
        cmds.push(c);
        if *lid_slab {
            cmds.push(panel(
                &format!("{name}-T"),
                "G",
                PanelLoadKind::Pressure,
                fin,
            ));
        }
    }
    let live = lid_live_load.unwrap_or(1000.0);
    if *lid_slab && live > 0.0 {
        cmds.push(panel(
            &format!("{name}-T"),
            "Q",
            PanelLoadKind::Pressure,
            live,
        ));
    }
    Ok(())
}

/// The parts of a component (by its id or name), in the model's order.
pub fn parts(m: &Model, component: &str) -> Vec<core_bim::Id> {
    m.elements
        .values()
        .filter(|e| {
            part_of(e).is_some_and(|(id, v)| {
                id == component || v.get("name").and_then(|n| n.as_str()) == Some(component)
            })
        })
        .map(|e| e.id)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_item_sits_in_one_discipline_and_its_number_range() {
        let mut numbers = std::collections::HashSet::new();
        for it in ITEMS {
            assert!(!it.categories.is_empty(), "{} has no group", it.id);
            let d = it.discipline();
            assert!(
                it.categories.iter().all(|c| c.discipline() == d),
                "{} spans disciplines",
                it.id
            );
            assert!(
                d.numbers().contains(&it.number),
                "{} is out of range",
                it.id
            );
            assert!(numbers.insert(it.number), "{} reuses its number", it.id);
        }
        // every group belongs to exactly one discipline, listed in panel order
        let listed: Vec<Category> = Discipline::ALL
            .iter()
            .flat_map(|d| d.categories())
            .collect();
        assert_eq!(listed, Category::ALL);
    }

    /// Beam to beam and beam to column are kinds of connection, said of the item, not groups.
    #[test]
    fn only_connections_say_which_members_they_join() {
        for it in ITEMS {
            if !it.joints.is_empty() {
                assert!(it.connection, "{} is not a connection", it.id);
                assert_eq!(it.categories, &[Category::Connections], "{}", it.id);
            }
            if it.categories.contains(&Category::Connections) {
                assert!(!it.joints.is_empty(), "{} joins nothing", it.id);
            }
        }
        let tab = item("shear_tab").unwrap();
        assert_eq!(tab.joints, &[Joint::BeamBeam, Joint::BeamColumn]);
    }

    #[test]
    fn the_json_catalog_names_the_discipline() {
        let v = catalog_json();
        let stair = v
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == "stair")
            .unwrap();
        assert_eq!(stair["discipline"], "general");
    }
}
