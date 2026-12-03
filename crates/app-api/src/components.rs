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

/// Extension on every part of a component: `{"id", "component", "name", "spec", "loads"}`.
pub const EXT_KEY: &str = "component.part";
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
    /// Details of the concrete structure (none yet).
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
    // general
    RoofWalls,
    Access,
    // the items of plugin packages (RFC 0009), last in their discipline
    SteelPlugins,
    ConcretePlugins,
    GeneralPlugins,
}

impl Category {
    pub const ALL: [Category; 9] = [
        Category::Splices,
        Category::Connections,
        Category::Bases,
        Category::Bracing,
        Category::SteelPlugins,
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
            Category::ConcretePlugins => Discipline::Concrete,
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
        Detailing::of(crate::workspace::workspace(&m.info.workspace), &m.detailing)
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

/// The section sizes a preset is drawn up from: depth, flange width, web and flange thickness.
#[derive(Debug, Clone, Copy)]
pub struct Sizes {
    pub d: f64,
    pub bf: f64,
    pub tw: f64,
    pub tf: f64,
}

impl Sizes {
    pub fn of(p: &core_bim::SectionProperties) -> Self {
        let tw = p.web_thickness.unwrap_or(p.depth / 40.0);
        let tf = p
            .flange_thickness
            .unwrap_or_else(|| ((p.area - (p.depth * tw)) / (2.0 * p.width)).max(tw));
        Sizes {
            d: p.depth,
            bf: p.width,
            tw,
            tf,
        }
    }
}

impl Default for Sizes {
    fn default() -> Self {
        Sizes {
            d: 0.3,
            bf: 0.15,
            tw: 0.0065,
            tf: 0.01,
        }
    }
}

fn group(bolt: &BoltSpec, rows: u32, cols: u32, pitch: f64, gauge: f64) -> serde_json::Value {
    serde_json::json!({
        "bolt": {"standard": bolt.standard, "diameter": bolt.diameter},
        "rows": rows, "cols": cols, "pitch": pitch, "gauge": gauge,
    })
}

/// The connection spec (`create_connection`'s `spec`) of a connection item, sized from the
/// supported member's section and the workspace's catalogs: bolt diameter, pitch, plate
/// thicknesses of the series. Every value can be edited afterwards.
pub fn connection_preset(
    ws: &Workspace,
    det: &Detailing,
    item: &Item,
    s: Sizes,
    at: Option<MemberEnd>,
) -> serde_json::Value {
    let bolt = det.bolt(ws, false, if s.d > 0.35 { 0.022 } else { 0.019 });
    let default_bolt = |_: &Workspace, anchor: bool, d: f64| det.bolt(ws, anchor, d);
    let d0 = bolt.diameter + 0.002;
    // the detailing table's pitch and edge for the bolt (RFC 0010 §5.1), else 3·d and 1.5·d0
    let row = det.rows.and_then(|t| t.size(bolt.diameter));
    let mm = |v: f64| v * 1e-3;
    let pitch = row
        .map(|r| mm(r.pitch))
        .unwrap_or_else(|| round_up(3.0 * bolt.diameter, 0.005).max(0.06));
    let edge = row
        .map(|r| mm(r.edge))
        .unwrap_or_else(|| round_up(1.5 * d0, 0.005));
    let flat = (s.d - 2.0 * s.tf - 0.04).max(0.08);
    // bolt rows that fill the clear web (§5.2; the root radius taken as tf)
    let rows = match det.rows {
        Some(t) => t.rows(s.d, s.tf, s.tf, bolt.diameter).clamp(2, 10),
        None => (((flat * 0.85 - 2.0 * edge) / pitch).floor() as u32 + 1).clamp(2, 8),
    };
    let height = round_up((rows - 1) as f64 * pitch + 2.0 * edge, 0.01);
    let plate = row.map(|r| mm(r.plate)).unwrap_or(0.008);
    let end_gauge = row
        .map(|r| mm(r.gauge))
        .unwrap_or_else(|| round_up(s.bf * 0.6, 0.01).max(0.08));
    let (clip_leg, clip_t) = row
        .map(|r| (mm(r.angle_leg), mm(r.angle_t)))
        .unwrap_or((if s.d > 0.35 { 0.1016 } else { 0.0762 }, 0.0063));
    let t = |v: f64| plate_at_least(ws, v);
    let weld =
        |length: f64| serde_json::json!({"type": "fillet", "throat": 0.005, "length": length});
    let mut v = match item.id {
        "shear_tab" => serde_json::json!({"template": "shear_tab",
            "plate_thickness": t(s.tw.max(plate)), "plate_height": height,
            "bolts": group(&bolt, rows, 1, pitch, 0.0), "weld": weld(height)}),
        "end_plate" => serde_json::json!({"template": "end_plate",
            "plate_thickness": t(plate.max(0.0125)),
            "bolts": group(&bolt, rows, 2, pitch, end_gauge.min((s.bf - 2.0 * edge).max(0.08))),
            "weld": weld(height)}),
        "clip_angle" => serde_json::json!({"template": "clip_angle",
            "angle_leg": clip_leg,
            "angle_thickness": t(clip_t), "angle_length": height,
            "bolts": group(&bolt, rows, 1, pitch, 0.0)}),
        "seat_angle" => serde_json::json!({"template": "seat_angle",
            "angle_leg": 0.1016, "angle_thickness": t(0.0125),
            "angle_length": round_up(s.bf, 0.01).max(0.12),
            "bolts": group(&bolt, 1, 2, pitch, round_up(s.bf * 0.6, 0.01).max(0.07))}),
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
            "bolts": group(&bolt, 3, 1, pitch, 0.0), "weld": weld(0.2)}),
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

impl ComponentSpec {
    pub fn kind(&self) -> &'static str {
        match self {
            ComponentSpec::XBracing { .. } => "x_bracing",
            ComponentSpec::TensionRods { .. } => "tension_rods",
            ComponentSpec::Stair { .. } => "stair",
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
            ComponentSpec::Stair { .. } => "ESC",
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

/// The component an element is a part of: (id, extension value).
pub fn part_of(e: &core_bim::Element) -> Option<(&str, &serde_json::Value)> {
    let v = e.ext.get(EXT_KEY)?;
    Some((v.get("id")?.as_str()?, v))
}

/// Whether the element is a cladding panel (a plate of a cladding component): listed by area
/// and mass of its panel, not as a steel plate.
pub fn cladding_panel(e: &core_bim::Element) -> Option<&'static steel_domain::catalog::Panel> {
    if !matches!(e.kind, ElementKind::Plate { .. }) {
        return None;
    }
    let (_, v) = part_of(e)?;
    let spec = v.get("spec")?;
    (spec.get("component")?.as_str()? == "cladding")
        .then(|| spec.get("panel")?.as_str())
        .flatten()
        .and_then(steel_domain::catalog::panel)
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
