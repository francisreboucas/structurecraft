# RFC 0014: Environments: the standards' data as readable files

- Status: proposed
- Date: 2026-12-11
- Touches: `app_api::{workspace, session, report, components, bom, drawings, ifc_import,
  plugins}`, `core_bim::{model, document, building}` (format 15), `design_codes` (the
  `DesignCode` contract, `CheckContext`, `combinations`, `nbr8681::tables`),
  `steel_domain::{material, catalog, holes, fasteners, connection, connection_checks, welds}`,
  `concrete_domain::{material, rebar, mesh, crack, slab, aci318, ec2, is456, nbr6118}`, the CLI
  (`stcad env`, `stcad new`; `STCAD_CATALOGS` removed), the MCP server, the desktop app's start screen and building
  window, `i18n`, a new top-level `environments/` folder that replaces `catalogs/`
- Implemented in: #56, #57, #58, #59, #60, #61, #62, #63 (phases 1 to 7); phase 8 is open

## Summary

Today a regional workspace is a Rust constant. `app_api::workspace::WORKSPACES` lists four
regions (`br-abnt`, `us`, `eu`, `in`). The steel grades, the concrete classes, the combination
factors, the hole tables, the partial factors and the catalogs that go with them are compiled
into the binary. A region, a standard edition, a national annex or an office's own choices that
we did not foresee cannot be used without changing the code and making a new release.

This RFC splits what a standard gives into two parts:

- **Data** goes into an **environment**, a folder of readable TOML files. Data is every value,
  list or table that a standard, a national annex, a producer's catalogue or an office's
  practice states, and that a check reads without deriving it.
- **Calculation** stays in the system, in versioned **modules** registered in code. A
  calculation is every procedure that turns data and analysis results into a verdict: the
  formulas, their branches, their limits of validity and the order in which a clause applies.
  The `DesignCode` implementations, the combination engines and, later, the generators of wind
  and seismic actions are modules.

An environment names the modules it uses and gives them their data. A project carries a copy
of its environment, so it opens anywhere with the same results. A new environment is made
**blank** or **based on another**: the other one is copied under a new id and then edited as
text. There is no silent fallback any more: an unknown environment is refused, and an
environment that names a module this build does not have says which one is missing.

Both sides grow independently. A new edition of a standard, a new check or a new region is a
module added to the system (built in, or a plugin per RFC 0009). Environments that want it
reference it by its versioned id. Existing projects keep the module and data they were made
with until the user updates them explicitly.

The idea comes from BeamCraft's environments (`environments/<id>/environment.usda` plus its
libraries, the built-in `blank`, the copy kept in the project folder, refusal of unknown
environments). This RFC adapts it to StructureCraft: TOML instead of USD, since the catalogs
are already TOML, and a calculation side that BeamCraft does not have.

## Motivation

1. **Standards vary more than four regions.** One country can have several editions in force
   (NBR 8800:2008 and its revision, ACI 318-19 and -25). Eurocodes have national annexes
   (γM0, γM1, ψ factors) that change values without changing formulas. Offices restrict grades,
   sections and plate thicknesses to what their suppliers sell. None of this can be written in
   a `const` for every user.
2. **Hard-coding hides assumptions.** `material::grade("S355")` returns `fy = 355 MPa` from a
   table in `steel_domain/src/material.rs`. Nothing in the project or the report says where the
   number came from or that it may differ from the user's supplier. Data in a file can be read,
   reviewed, versioned and cited.
3. **Silent fallback is wrong.** `workspace::workspace(id)` returns `WORKSPACES[0]` (ABNT) for
   an unknown id. `core_bim::model::DEFAULT_WORKSPACE` is `br-abnt` for files that name none.
   An American project with a typo in its workspace would be checked against NBR 8800 without
   warning.
4. **The building settings of RFC 0013 are Brazilian by construction.** CAA I–IV of NBR 6118,
   the TRRF of NBR 14432, V0/S1/S3 of NBR 6123 and the seismic zones of NBR 15421 are typed
   fields of `core_bim::building`. The building window of a US or EU project offers Brazilian
   inputs.
5. **There is no blank start and no "based on".** Office templates (`template_settings`) copy a
   project's settings, but nobody can start from a neutral base or derive a regional base of
   their own.

## Principle: data or calculation

Each value of the inventory below answers one question: **does a check derive it, or only read
it?**

| It is… | Goes to | Examples |
|---|---|---|
| A value, list or table that a standard, national annex, catalogue or practice states | environment (data) | fy and fu of a grade, fy by thickness, fck of a class, section dimensions, hole sizes, γ and ψ of combinations, CAA crack limits, default L/350 |
| A procedure: a formula, a branch, an iteration, a limit of validity | system (module) | the LTB resistance of NBR 8800, the NBR 8681 selection of γ by category, the parabola-rectangle diagram of NBR 6118, the punching perimeter |
| A constant inside a formula that the standard fixes and lets nobody change | system (module), as part of the formula | εcu = 0.0035, the 5600·√fck of Ecs, the φ factors of AISC 360, α_E of the crack formula |
| A factor the standard leaves to a national annex, the designer or an option | module **parameter**: the module declares it with default, unit, clause and range; the environment may set it within the range | γM0 and γM1 of EN 1993-1-1, γc and γs of EN 1992-1-1, ψ of EN 1990 |
| A shop or office practice, not a standard | environment (data, detailing) | pitches and gauges, cope sizes, splice gap, embedment of anchor rods in diameters, default covers |
| A numerical tolerance or internal geometric tuning | system (not a standard; unchanged) | `BOLT_TOLERANCE`, `MAX_DIM`, the smoothing constants of `model_solids` |

Boundary cases are decided as follows:

- **Physical properties of a material** (E, G, density, thermal expansion, unit weight) are
  data of the material in the environment, even when one standard prints them. Steel's E is
  200 GPa in `material.rs` and 210 GPa in `ec3`, `crack` and `nbr6118` today. Each grade will
  state its own value, and the check will read it.
- **The domain of validity of a module** belongs to the module. `concrete_domain::material::grade`
  today parses `C`/`M` names and accepts only 20–50 MPa (group I). After this RFC the
  environment lists its classes with their fck explicitly. NBR 6118's module declares that it
  covers fck ≤ 50 MPa and answers `check.not_covered` above that, instead of a parser refusing
  the class.
- **A module never reads a region.** `report.rs` branches on `ws.id == "br-abnt"` today. After
  this RFC it branches on the combination engine (`nbr8681`), which is what it really depends
  on.

## Inventory: what we have and where it goes

The inventory is taken from `main` at release 0.2.0 (format 14). Every row is moved or
explicitly kept. Paths are under `crates/`.

### Region definition (`app-api/src/workspace.rs`)

| Today | After |
|---|---|
| `WORKSPACES` const, the `Workspace` struct with `&'static` fields | `environment.toml` of each shipped environment. `Workspace` becomes `Environment`, built at runtime from the files |
| `id`, `name_key`, `description_key` (+ `ui.ws.<id>.*` in every locale) | `id`, `title`, `description` in the file, with optional translations (`[title.pt-BR]`). The `ui.ws.*` keys are removed |
| `units`, `locale` | `units`, `locale` |
| `codes`, `planned` | `[codes]`: module ids per family, plus `planned` (text the app shows) |
| `combinations_name`, `combine`, `combination_notes` (fn pointers `nbr`, `asce7`, `en1990`, `is875`) | `[combinations] engine = "nbr8681" \| "partial_factor"` and its tables in `combinations.toml` |
| `steel_grades`, `concrete_classes`, `rebar_grade` | `materials.toml` (full properties, not only names). The first entry of each list is the default |
| `profile_prefixes` (filters a global catalog) | `[libraries] profiles = [...]`: the environment lists its own files, so no prefix filter |
| `marks` | `[marks] beam, column, brace` |
| `plate_series`, `bolt_series`, `panel_series` | `[libraries] plates, bolts, panels` |
| `bolt_system` (`BoltSystem` enum) | `[detailing] bolt_system = "inch" \| "metric"` (the enum stays, read from data) |
| `holes` (`HoleCode` enum) | `holes.toml` (see "Holes" below). The enum is removed |
| `parametric_families()` | stays in code: the families are geometry (RFC 0003). An environment may restrict which families it offers |
| `workspace()` falls back to `WORKSPACES[0]`; `DEFAULT_WORKSPACE = "br-abnt"` | removed. Unknown id: refusal `ENV_UNKNOWN`. Files without one: see Compatibility |

### Catalogs (`catalogs/*.toml`, embedded by `include_str!`)

The catalog stops being a concept of its own. There is no `catalogs/` folder, no global
catalog and no `STCAD_CATALOGS`: what the catalog held becomes the **libraries** of each
environment, in the same file formats.

| Today | After |
|---|---|
| `steel-domain/src/catalog.rs` `BUILT_IN`: `w-shapes`, `eu-ipe`, `eu-he`, `cvs`, `cs`, `ce`, `i`, `in`, `vs` shapes; `plates-*`; `bolts-*`; `panels-*`; `detailing-inch/metric` | each file moves to the environment(s) that use it (`environments/brazil/w-shapes.toml`…). The formats (`format = 2`, `kind = …`) do not change |
| `concrete-domain/src/rebar.rs` `BUILT_IN`: `rebar-br/us/eu/in` | `environments/<id>/rebar.toml` |
| `concrete-domain/src/mesh.rs` `BUILT_IN`: `mesh-br/eu/us` | `environments/<id>/mesh.toml` |
| One global catalog built once per process from built-ins, `STCAD_CATALOGS` and plugins (RFC 0009) | the **libraries of the environment**: its own files, then those that plugins add to it (`[[extends]]`, §3). The profile picker, `list_catalog` and `material_list` list them from the project's snapshot |
| `STCAD_CATALOGS` (a folder of extra tables, read by `catalog.rs`, `rebar.rs` and `mesh.rs`) | **removed** in phase 2, with no transition layer. An office that uses it makes an environment `--from` its region and puts those files in it (see Compatibility) |
| A file used by several regions (`w-shapes` in BR, US and IN) | copied into each environment. Environments are self-contained by design: a file shared live between regions would change one region when another is edited |

### Materials

| Today | After |
|---|---|
| `steel-domain/src/material.rs` `GRADES` (A36, A572-50, A992, S235/275/355, E250/350, AR350: fy, fu, E, `fy_thick`) and `E_STEEL` | `materials.toml` `[[steel]]`: `name`, `standard`, `fy`, `fu`, `e`, `g`, `density`, `thermal_expansion`, `fy_by_thickness = [[t, fy], …]`, `source`. `fy_at()` stays in code as the lookup |
| `concrete-domain/src/material.rs` `CLASSES` and `grade()` parsing `C30`, `C30/37`, `M30` | `[[concrete]]`: `name`, `fck`, optional `fctm`, `ecs`, `density`, `thermal_expansion`. Every class is listed with its fck; names are not parsed |
| `concrete-domain` `FYK` (CA-50 default), `aci318::FY` 420 MPa, `is456::FY` 500 MPa, `ec2::FYK` 500 MPa | the default rebar grade of the environment (`rebar.toml`, first grade). A module that needs a default asks the environment |
| `steel-domain::UNIT_WEIGHT`, `THERMAL_EXPANSION`; `concrete-domain::UNIT_WEIGHT`, `THERMAL_EXPANSION` | properties of the material entries |
| `STEEL_DENSITY` repeated in `app-api/src/bom.rs`, `drawings.rs`, `concrete-domain/src/rebar.rs` and `steel-domain/src/welds.rs` (`WELD_DENSITY`) | read from the material (or the rebar or electrode entry). The four copies are removed |
| `components.rs` `GAMMA_CONCRETE` 25 kN/m³, `GAMMA_WATER` 10 kN/m³ | concrete density from the material; water is `[constants] water_unit_weight` of the environment |
| Weld electrode (`building.materials.electrode`, e.g. "E70XX") | `[[electrode]]` in `materials.toml` (name, fu or fexx, standard) |

### Combinations (`design-codes`)

| Today | After |
|---|---|
| `combinations.rs` `Rules` consts `ASCE7_LRFD`, `EN1990`, `IS875` (γG, γG,fav, γQ, γW, ψ0, ψ0,w, ψ2, ψ2,w, dead-only) | `combinations.toml` with `engine = "partial_factor"` and these factors as data. The generic engine stays in code |
| `nbr8681/tables.rs` Tables 1–6 (γg by row and kind, grouped, indirect, prestress; γq; ψ0/ψ1/ψ2) and the uncategorized factors of NBR 6118 Table 11.1 | `combinations.toml` with `engine = "nbr8681"` and the tables as data. The choice of factor by nature, category, override and setting stays in the `nbr8681` module |
| `DesignCode::combinations()` defaults to `nbr8681::normal_combinations` | the default goes away. Combinations come from the environment's engine, and a code that needs its own rules declares it explicitly |
| `CombinationSettings` (project) | unchanged: project values, read by the engine |

### Holes and fasteners (`steel-domain`)

| Today | After |
|---|---|
| `holes.rs` `HoleCode::{Nbr8800, Aisc360, En1090}` and the size tables (NBR 8800 Table 12, AISC J3.3/J3.3M, EN 1090-2 Table 11) | `holes.toml`: rows by diameter range and hole type (standard, oversized, short slot, long slot), per bolt system. `holes::size()` becomes a table lookup that every region shares |
| `fasteners.rs` `INCH_HEAVY_HEX`, `METRIC_HEX`, `METRIC_HEAVY_HEX` (head, nut, washer dimensions) and `Lengths::{INCH, METRIC}` | the bolt library of the environment (`bolts.toml` gains `[[assembly]]` rows). `assembly()` stays in code |
| Bolt grades with fub (already in `bolts-*.toml`) | unchanged, moved with the file |

### Detailing and defaults

| Today | After |
|---|---|
| `connection.rs` `HOLE_CLEARANCE`, `SPLICE_GAP`, `EMBEDMENT_DIAMETERS`; `connection_checks.rs` `BEAM_END_CLEARANCE`, `DEFAULT_LEVER`; `parts3d.rs` `END_CLEARANCE`, `DEFAULT_PLY`; `welds.rs` `GROOVE_CAP` | `[rules]` of the environment's detailing file (which already exists for pitches and copes) |
| `connection_checks.rs` `DEFAULT_FC` 25 MPa (base plate grout) | default concrete class of foundations from the building, else the environment's first class |
| `slab.rs` `DEFAULT_COVER`, `DEFAULT_BAR`; `nbr6118.rs` `COLUMN_D_PRIME` | covers by exposure class and element in the environment (see "Durability") and `[defaults]` for the bar |
| `ifc_import.rs` `DEFAULT_SOIL_PRESSURE`, `DEFAULT_PILE_CAPACITY` | `[defaults]` of the environment |
| `building.criteria` fallbacks in code: NBR 8800 Annex C L/350 | `[criteria]` defaults of the environment (`floor_deflection = 350`, `roof_deflection = 250`, `drift = 400`…). The module keeps the clause text |

### Durability, fire and actions (RFC 0013 building settings)

| Today | After |
|---|---|
| `Durability.exposure_class: u8` 1–4 (NBR 6118 Table 6.1) and the crack limits of Table 13.4 in `crack.rs` (0.4 / 0.3 / 0.2 mm) | `durability.toml`: `[[exposure]] id, title, crack_limit, covers = {slab, beam, column, footing}`. The building stores the class **id**. The crack module reads the limit from the class |
| `Corrosivity` (ISO 12944-2), `CorrosionProtection` enums | lists in `durability.toml` |
| `fire_resistance` (TRRF of NBR 14432) | `[[fire]]` list of required resistances by occupancy and height, as data. The field stays a number of minutes |
| `Occupancy` enum (9 values) | `[[occupancy]] id, title, live_load` (NBR 6120 Table 10 in `brazil`). This also makes the "occupancy proposes the live load" step of RFC 0013 §7 data-driven |
| `Wind { speed, terrain, class, s1, s3 }` (NBR 6123), `seismic_zone` (NBR 15421) | **inputs of action modules**. The environment says `[actions] wind = "nbr6123:2023"`, and the module declares the inputs it needs (V0, category, class, S1, S3). The building window draws that page from the module's schema. Until wind and seismic generators exist, the schemas are shipped as data and nothing computes from them, exactly as today |

### Design codes (stay in the system)

| Module | Kind | Parameters it will declare |
|---|---|---|
| `steel_domain::nbr8800` `nbr8800:2008` | check | γa1 (1.10), γa2 |
| `steel_domain::aisc360` `aisc360:2022` | check | none adjustable (φb, φc, φv fixed by the specification) |
| `steel_domain::ec3` `en1993-1-1:2005` | check | γM0, γM1, γM2 (NDP) |
| `steel_domain::is800` `is800:2007` | check | γm0, γm1 |
| `steel_domain::connection_checks` (through each steel code) | check | the γ of bolts and welds of its code |
| `concrete_domain::nbr6118` `nbr6118:2023` (bending, shear, crack, slender, anchorage, slab, wall, footing, strip footing, pile cap, punching) | check | γc, γs (by combination kind) |
| `concrete_domain::aci318` `aci318:2019` | check | none adjustable (φ fixed) |
| `concrete_domain::ec2` `en1992-1-1:2004` | check | γc, γs, αcc (NDP) |
| `concrete_domain::is456` `is456:2000` | check | γm of concrete and steel |
| `design_codes::nbr8681` | combination engine | none: its tables are data |
| `design_codes::combinations` | combination engine `partial_factor` | none: its factors are data |

Constants that stay inside these modules as part of the formula: `EPS_CU` (aci318, nbr6118),
`ALPHA_E`, `ETA1` (crack), `XU_MAX` (is456), the Ecs coefficients, `G_STEEL` when the code
prints it as a constant of its formulas. If a reviewer finds that one of them is adjustable in
some annex, it becomes a parameter. That is a non-breaking change.

## Ids

Environments are named after the country or region they serve (`brazil`, `usa`, `europe`,
`india`; later `canada`, `australia`, `middle-east`…), never after a language or locale code:
`en-US` or `pt-BR` say how the app speaks, not which standards apply, and a Portuguese-speaking
engineer may well work under the Eurocodes. An office's own environment adds its name
(`acme-brazil`). The 0.2.0 ids (`br-abnt`, `us`, `eu`, `in`) stay as **aliases** of the new ones
(`aliases = [...]` in `environment.toml`), so project files, office templates, plugin manifests
and scripts written before keep working. Plugins receive both ids (`workspace`, the old one, and
`environment`) until phase 7.

## Where the code lives

The crate layout of #56 gives each part of this RFC its place:

| Crate | Layer | Holds |
|---|---|---|
| `environment-files` | foundation (leaf) | the folders: `environment.toml` and its libraries, their admission, the shipped environments embedded from `environments/`. It knows no standard and no model |
| `steel-domain`, `concrete-domain` | design codes | the library formats (sections, plates, bolts, panels, rebar, mesh, detailing) and the check modules |
| `design-codes` | design codes | the contracts: `DesignCode` (+ `parameters()`, `coverage()`), `CombinationEngine`, `ParamSpec` |
| `environment` | environment | the resolved environment (`Workspace` today): an admitted environment linked to the modules of this build |
| `deliverables`, `app-api` | above | read the resolved environment; `app-api` keeps the project's snapshot (phase 5) |

## 1. The environment on disk

```
environments/
  blank/
    environment.toml
    materials.toml
    combinations.toml
    profiles.toml
  brazil/
    environment.toml
    materials.toml        # NBR 7007 / ASTM grades, NBR 6118 classes, electrodes
    combinations.toml     # NBR 8681:2025 tables 1–6, NBR 6118 table 11.1
    holes.toml            # NBR 8800:2008 table 12
    durability.toml       # NBR 6118 tables 6.1, 7.2, 13.4; ISO 12944; NBR 14432
    occupancy.toml        # NBR 6120 table 10
    w-shapes.toml  cvs-shapes.toml  cs-shapes.toml  vs-shapes.toml  ce-shapes.toml  i-shapes.toml
    plates.toml  bolts.toml  panels.toml  rebar.toml  mesh.toml  detailing.toml
  us/ …  eu/ …  in/ …
```

`environment.toml`:

```toml
format = 1
id = "brazil"
aliases = ["br-abnt"]           # the 0.2.0 id still names it
version = 3                      # bumped by whoever edits it
title = "Brasil (ABNT)"
description = "NBR 8800, NBR 6118, NBR 8681; perfis W, CVS, VS; chapas e parafusos usuais"
based_on = "blank@1"             # provenance only (see §3); absent for a blank start
units = "si-kn"
locale = "pt-BR"
source = "Shipped with StructureCraft; values transcribed for illustration"
status = "illustrative"          # illustrative | reviewed | official (as catalogs today)

[title]
en-US = "Brazil (ABNT)"

[codes]
steel = "nbr8800:2008"
concrete = "nbr6118:2023"
planned = ["NBR 14762", "NBR 7190", "NBR 6122"]

[codes.parameters."nbr8800:2008"]
gamma_a1 = 1.10                  # within the module's declared range, or refused

[combinations]
engine = "nbr8681"
file = "combinations.toml"

[actions]                        # action modules; their inputs shape the building window
wind = "nbr6123:2023"
seismic = "nbr15421:2023"

[libraries]
materials = "materials.toml"
profiles = ["w-shapes.toml", "cvs-shapes.toml", "cs-shapes.toml", "vs-shapes.toml",
            "ce-shapes.toml", "i-shapes.toml"]
plates = "plates.toml"
bolts = "bolts.toml"
panels = "panels.toml"
rebar = "rebar.toml"
mesh = "mesh.toml"
holes = "holes.toml"
durability = "durability.toml"
occupancy = "occupancy.toml"
detailing = "detailing.toml"

[marks]
beam = "V"
column = "P"
brace = "CV"

[detailing]
bolt_system = "inch"

[criteria]                       # defaults of the building's design criteria
floor_deflection = 350
roof_deflection = 250

[defaults]
soil_pressure = 150e3
pile_capacity = 500e3

[constants]
water_unit_weight = 10e3
```

Rules:

- **Readable text only.** Every file is UTF-8 TOML, at most 4 MiB, with at most 64 libraries.
  Binary files are refused. Comments are encouraged: they are where the clause and the source
  of a value are written.
- **Contained references.** Every path is relative and must stay inside the environment's
  folder (no `..`, no absolute path, no link that leaves it). A file listed twice is refused.
- **SI units in the files**, as in the catalogs today (MPa where the catalogs already use MPa;
  the field names say so). `units` is only the display default.
- **Every library keeps its own header** (`kind`, `id`, `name`, `source`, `status`), as the
  catalogs do today, so the picker can say "illustrative" or "official" for each entry.
- **Unknown keys are refused**, not ignored, so a typo does not silently drop a value.
- **Format version.** `format = 1`. A newer format is refused with the version this build
  reads.

## 2. Modules on the calculation side

The system keeps a registry of modules, each with a **stable versioned id** `family:edition`
(the `DesignCode::id` convention that already exists).

| Kind | Contract | Registered by |
|---|---|---|
| check | `DesignCode` (exists) | `builtin_codes()`, plugins (RFC 0009) |
| combination engine | new trait `CombinationEngine { id; fn combine(&self, cases, settings, tables) -> Vec<Combination>; fn notes(..) }` | built in (`nbr8681`, `partial_factor`), plugins |
| action generator | reserved: `wind`, `seismic`, `live_load` (RFC 0013 §7). Only its input schema is used until it is implemented | built in, plugins |

Two additions to `DesignCode`, both with default implementations so that third-party codes
keep compiling (the rule written in `design-codes/src/lib.rs`):

```rust
/// Parameters the code lets an environment set: id, default, unit, clause, allowed range.
fn parameters(&self) -> &'static [ParamSpec] { &[] }
/// Materials and section families the code covers (fck ≤ 50 MPa, I and H shapes…), so that
/// the rest is reported as `check.not_covered` instead of being refused upstream.
fn coverage(&self) -> Coverage { Coverage::default() }
```

`CheckContext` (which already gained `building` in RFC 0013) gains
`env: &ResolvedEnvironment`: materials, libraries, holes, durability, and the parameter values
of this code with their origin (default, or which environment set them). Modules stop calling
the global `material::grade`, `catalog::…` and `rebar::grade` (about 50 call sites today). They
ask the environment.

**Every value a check uses is recorded.** Parameters and material data enter the calculation
record (`CheckStep`) as inputs, as fy does today. When a parameter differs from the module's
default, the result carries the note `note.env_parameter`, so a report printed under a modified
environment says so.

## 3. Lookup, layers and creation

Environments are found in this order. **Ids are unique across all layers.** A second
environment with an id that already exists is listed as a conflict and not offered, so that
`brazil` always means one thing. An office that wants its own version of a shipped
environment makes one **based on** it, under a new id.

1. **Built in**: the folders of `environments/`, embedded in the binary at build time (as the
   catalogs are today), so a lone executable works. Read-only.
2. **Plugins**: a package may ship `environments/<id>/` (RFC 0009 gains the entry). A plugin
   may also add libraries to an existing environment (`[[extends]] environment = "brazil",
   profiles = [...]`), as its catalogs are added today.
3. **User / office**: `<config>/StructureCraft/environments/<id>/`, with `<config>` as in
   RFC 0009 (`STCAD_HOME` overrides it), and the folders listed in `STCAD_ENVIRONMENTS` (a
   shared network folder of an office).

**Creating an environment:**

- **Blank**: `stcad env new my-env --blank` (or "Blank" on the start screen) copies `blank`.
  `blank` is neutral and invented, follows no standard and names no check module. It provides
  SI units, the parametric families of RFC 0003 plus a handful of generic sections with
  rounded invented dimensions, one generic steel and one generic concrete with E and density
  but no strength, and a `partial_factor` combination table with every γ and ψ at 1.0. A
  project in it can be modelled and analysed. Its checks report "no design code in this
  environment", and its combinations carry the note "unfactored".
- **Based on another**: `stcad env new acme-brazil --from brazil` copies the whole folder into
  the user layer, sets `id = "acme-brazil"`, `version = 1` and `based_on = "brazil@3"`. From
  then on it is independent. **There is no live inheritance:** changing `brazil` in a later
  release does not change `acme-brazil`, and `stcad env diff acme-brazil brazil` shows what
  differs.
  This keeps an environment's results reproducible. Live overlays (an environment that only
  lists its differences from a parent) are left for later; see Alternatives.

An environment is edited with any text editor. `stcad env validate <id|path>` runs the same
admission the app runs at start, and lists every refusal with file, line and code.

## 4. The project carries its environment

- `ProjectInfo.workspace: String` becomes `ProjectInfo.environment: EnvironmentRef { id,
  version, based_on, hash }`. The hash is a SHA-256 of the files, in name order.
- The `.stcad` file stores a **snapshot** of the environment's files, exactly as admitted.
  The shipped environments total about 90 KB of text, which a project can afford.
- An open project **always uses its snapshot**, not the installed copy. Moving it to another
  machine, or to one where `acme-brazil` does not exist, changes nothing.
- When the installed environment with the same id has a different hash, the app says so, and
  **Update environment** (`stcad project env update FILE [--to ID]`) shows the diff of data and
  of module ids. If the user accepts, it replaces the snapshot in one journal entry (undoable)
  and re-runs the analysis and the checks. **Change environment** (`--to other-id`) does the
  same with another environment and lists the materials, sections and classes the model uses
  that the new one lacks. If anything is missing it refuses, unless the user maps each missing
  item to a replacement.
- The office template (`template_settings`, RFC 0013 §7) carries the environment reference
  and its snapshot together with member types, load cases and building.

## 5. Extensibility: new editions, new checks, new regions

- **A new edition of a standard** (NBR 8800 revised, ACI 318-25) is a **new module** with a new
  id. It may share most of its code with the old one, but both stay registered. Shipped
  environments move to the new id in a release note; projects keep the old id in their snapshot
  until they are updated. A module is never changed so that it gives different results under
  the same id: a correction that changes results is a new patch id (`nbr8800:2008.1`), and an
  alias (`nbr8800`) points to the latest.
- **A new check** added to an existing module (say, web crippling in NBR 8800) appears in
  every environment that uses that module. This is the normal growth of the system. It must
  come with its benchmark (`benchmarks/`) and its clause, as `CONTRIBUTING` already demands.
- **A new parameter** is added to `parameters()` with a default equal to the value the code
  used before, so existing environments and projects give identical results.
- **A new kind of data** (say, cold-formed sections for NBR 14762) is a new library `kind`
  read by the new module. Environments that do not list it are unaffected.
- **A new region** is a new environment folder. If its standards are already implemented, it
  is pure data with no release needed. If they are not, it lists them in `planned` and the
  app says so, as today.
- **A module from a plugin**: an environment may name a check, engine or generator id that a
  plugin provides. If the plugin is absent or disabled, the environment still loads, and the
  missing module is reported (`ENV_MODULE_MISSING: en1993-1-1:2005-nl needs plugin "acme-nl"`)
  instead of being replaced by another. The plugin manifest's `workspaces` field (RFC 0009)
  is no longer needed: whether a code applies is decided by the environment that names it.

## 6. Refusals

| Code | When |
|---|---|
| `ENV_UNKNOWN` | an id that no layer has (creating a project, `--to`) |
| `ENV_CONFLICT` | two layers declare the same id |
| `ENV_INVALID` | a file does not parse, has unknown keys, is binary or over the limit |
| `ENV_PATH` | a reference leaves the folder, or a file is listed twice |
| `ENV_FORMAT` | `format` newer than this build reads |
| `ENV_MODULE_MISSING` | a module id this build and its plugins do not provide (a warning when loading, a refusal when checking) |
| `ENV_PARAMETER` | a parameter the module does not declare, or a value out of its range |
| `ENV_MISSING_ITEM` | changing environment would leave a material, section or class without a definition |

## 7. CLI, MCP and the app

- `stcad env list | show ID | new ID (--blank | --from ID) [--dir PATH] | validate ID|PATH |
  diff A B`, and `stcad project env update FILE [--to ID]`.
- `stcad new --environment ID`. `--workspace` stays an alias through 0.x, and `stcad
  workspaces` stays an alias of `stcad env list`. The default of `stcad new` (`brazil` since phase 1) goes
  away: without `--environment` or `--template` the command asks for one. This is a CLI
  change, flagged in the changelog.
- MCP: `list_environments`. `get_model_summary` reports the environment (id, version, origin,
  modified parameters). `list_catalog` and `material_list` read the project's snapshot.
- Start screen: the list of environments with their origin (built in, plugin, office) and
  status, plus **Blank** and **Based on…** actions. The building window draws its durability,
  fire, occupancy and actions pages from the environment's lists and the action modules'
  schemas, instead of fixed Brazilian fields.
- An in-app editor for environments is out of scope. Editing is text, and validation is
  `stcad env validate` plus the error list on the start screen.

## 8. Compatibility

- `FORMAT_VERSION` goes to 15. A file of format ≤ 14 has a `workspace` id (or none, meaning
  `br-abnt`, as `default_workspace` says today). When opened, it gets the shipped environment
  that id names (`br-abnt` is an alias of `brazil`, see "Ids") at the version that reproduces
  0.2.0 exactly. That version is frozen as
  `<id>@1`, and the snapshot is written at the next save. Older builds cannot read format 15.
- The building settings' typed Brazilian fields (`exposure_class: u8`, `Wind`,
  `seismic_zone`, `Occupancy`) migrate to their data-driven form: class ids such as `"II"` and
  `actions.<module>` values. The migration is lossless.
- `STCAD_CATALOGS` is removed. A model names a catalog section only by its designation
  (`SectionRef::Catalog`), so a project that uses a section from that folder depends on it.
  The way out is explicit: `stcad env new <id> --from <region> --libraries <folder>` copies
  the region and adds every library of the folder (refusing a designation or series id that
  would replace one silently, unless `--replace` is given), and the project is moved to it
  with `stcad project env update FILE --to <id>`. From phase 2 on, a project that names a
  designation its environment lacks is refused with `ENV_MISSING_ITEM`, which lists the
  designations and names those two commands; it is never opened with members missing their
  section. A user who still sets the variable gets a one-time message saying it is no longer
  read. The changelog says so.
- **Acceptance of every phase:** every file in `benchmarks/` gives the same numbers before and
  after, with its region's shipped environment. The tests that loop over `["br-abnt", "us",
  "eu", "in"]` (`session.rs`) loop over the shipped environments instead.

## 9. Phases

Each phase is one PR, or a short stack of them, and keeps the benchmarks identical.

1. **Format, loader, validator** (done, #57). `environments/` with the four regions under
   country ids, holding exactly the data of `WORKSPACES` and their catalogs. `Environment` is built at runtime.
   `WORKSPACES` and the `ui.ws.*` keys are deleted. Adds `stcad env list|show|validate`.
   Unknown ids are refused.
2. **Materials and libraries per environment** (done, #58). `materials.toml` in every
   environment and the material constants removed; the `blank` environment; the user layer
   (`<config>/StructureCraft/environments`, `STCAD_ENVIRONMENTS`) replacing `catalogs/` and
   `STCAD_CATALOGS`; `stcad env new --from|--blank --libraries`, `stcad env dir` and
   `stcad project env update --to` (until phase 5 it only changes the project's environment
   id). **Strict isolation:** an environment is complete, and a project uses what it offers and
   nothing else (`ENV_MISSING_ITEM` on commands, proposals, templates and opening; pickers and
   catalogs list only the environment's items). Instead of `CheckContext.env` and replacing the
   ≈150 global lookups, **a name means one thing** across the environments served: a library
   that gives a designation, grade or series id another environment gives with other values is
   refused (`ENV_CONFLICT`), and the shipped copies of a shared table must be identical. Names
   then resolve without the environment, and availability is checked at the session boundary.
   `blank` ships parametric sections only (no invented table). Plugin sections stay offered in
   every environment until phase 7.
3. **Combinations and holes as data** (done, #59). `combinations.toml` (kind `combinations`)
   for the `nbr8681` engine (its tables as data, `[nbr8681]`) and the `partial_factor` engine
   (`Rules`, with optional `notes`); `holes.toml` (kind `holes`, behind the `HoleCode` handle);
   fastener assemblies in `bolts.toml`; the detailing rules (`splice_gap`, `embedment_diameters`,
   `lever`, `hole_clearance`) in the detailing libraries; `[detailing] weld_symbols`.
   `DesignCode::combinations` is gone: the workspace holds the table and its engine.
4. **Module parameters and coverage** (done, #60). `DesignCode::parameters()` and
   `coverage()`, `[codes.parameters."<code>"]` in the manifests, `CheckContext.params`; γa1,
   γM0, γM1 of the steel codes and the connection checks' γ from them, `max_fck` of NBR 6118
   (`note.fck_not_covered`), modified values recorded in the steps (`note.env_parameter`),
   `ENV_PARAMETER` refusals in `stcad env validate` and on checking.
5. **Project snapshot** (done, #61). Format 15: `Model.environment` holds the snapshot (id,
   version, `based_on`, SHA-256 hash, files); format-14 files take one in memory on opening; an
   open project is served from its snapshot (`workspace::of(model)`, registries rebuilt per
   adopted generation); templates carry theirs; `stcad project env update FILE [--to ID]
   [--dry-run]` shows the diff and applies it as one undoable change.
6. **Creation and the building window** (done, #62). `stcad env diff A B`; the start screen
   lists the environments with their origin, the refused folders, and *Blank* / *Based on…*;
   `[building]` in the manifests lists the building window's choices (occupancies,
   aggressiveness classes, corrosivity, protection, fire resistance, wind terrain and classes,
   seismic zones): a list left out hides its field, and `set_building` refuses values outside
   the lists. The typed fields stay in the model (no migration).
7. **Plugins** (done, #63). `environments = [...]` in `plugin.toml` ships environment folders
   (the plugin layer, `Origin::Plugin`); `[[extends]] environment, libraries` adds sections or
   detailing rules to an environment (single tables are refused: such a plugin ships an
   environment). A package's `catalogs` are no longer offered everywhere, and `workspaces` is
   read and ignored: a plugin code is used where an environment names it, and when it is
   missing `ENV_MODULE_MISSING` is a warning in `stcad env validate` and a refusal on checking.
   New projects default to the first environment of the list.
8. **More regions and tables from BeamCraft.** BeamCraft's environments (MPL-2.0) carry I, H
   and hollow sections and structural bolts for regions we lack (Canada, Australia, China,
   Russia, South Africa, South America, the Middle East, the Philippines) and longer tables for
   ours (NBR 15980 W/HP, EN 10365, IS 808). A converter (`tools/env_from_beamcraft.py`)
   writes them as our libraries, keeping each file's MPL notice and source and passing every
   row through our area check. Their materials give grade names and editions only (no fy, fu),
   so the strengths are entered from the standards; sloping-flange, channel, angle and
   lipped-C sections wait for section families of their own (code, not data).

After phase 7, a check confirms that no region id (`"brazil"`, `"br-abnt"`, …) appears in
`crates/` outside tests: `scripts/check_region_ids.py`, run by CI. It leaves out the old ids
`"us"`, `"eu"` and `"in"`, which are also plate and bolt series ids and a unit. A reviewed allowlist confirms that no standard constant remains
outside the modules of the table above.

## Out of scope

- An in-app editor of environments.
- Downloading environments from a registry or URL (as RFC 0009 for plugins).
- Writing check formulas as data or scripts inside an environment. A new calculation is a
  module, built in or a plugin (Python plugins per RFC 0009 included).
- Reviewing the shipped values against the standards' texts. They keep their `status =
  "illustrative"` until someone reviews them; this RFC only moves them.

## Alternatives considered

- **Keep the Rust constants and add regions in code.** This is what we have. It cannot serve
  annexes, editions and offices that we do not ship, and it hides where values come from.
- **USD, as BeamCraft.** BeamCraft's model is USD, so its environments are too. Ours is not,
  and our catalogs are already TOML with a stable format. USD would add a parser and a second
  data language for nothing.
- **One file per environment.** Profile tables are long. Separate files diff better, can be
  copied between environments, and keep the catalog formats we already have.
- **Live inheritance (`extends = "brazil"`).** Smaller environments, but a release that
  changes the parent silently changes every child, and every project that is updated from it.
  Copy-on-create with `based_on` and `env diff` gives the same convenience without that. An
  explicit overlay may come later, if offices ask for it, with the resolved result still
  snapshotted in the project.
- **Let an environment override any constant of a module.** It would let a file change a
  formula's fixed coefficients. Only declared parameters within declared ranges can be set,
  so a check stays the standard's check.
- **Keep the name "workspace".** The UI and CLI keep "workspace" as a familiar word during
  0.x. In code and on disk, the concept is renamed "environment", because it is a set of data
  files, not a place where the user works. The remaining question is the Portuguese UI label
  ("Ambiente" or "Workspace"); see below.

## Open questions

1. The UI label in pt-BR: **Ambiente** (proposed) or keep **Workspace**?
2. Should built-in environments also be installed as files next to the executable, so that
   users can read them without running `stcad env new --from`? `stcad env show ID --files`
   could export them instead.
3. Are the AISC 360 and ACI 318 φ factors truly fixed for all users? The proposal says yes
   (no parameters), following the specifications.
