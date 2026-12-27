# RFC 0007: A complete NBR 8681 module

- Status: accepted (discussed in #21)
- Date: 2026-11-30; amended 2026-12-01 for ABNT NBR 8681:2025 (review in #31)
- Touches: `core_bim::{LoadCase, Model, Entity, EntityKey}` (new fields with serde defaults),
  the `.stcad` format (version 10), `design_codes::nbr8681`, `app_api::{Command, session,
  workspace, report}` (`create_load_case`, new `update_load_case` and
  `set_combination_settings`), the CLI (`load case`, new `combinations` subcommand), MCP
  (`propose_changes` ops, `get_model_summary`) and the load-case part of the desktop app's
  load dialog (`ui_shell::app::windows::forms`). No change to `core_bim::LimitState`,
  `Combination`, the solvers or the design checks.

## Summary

`design_codes::nbr8681` is the MVP subset of ABNT NBR 8681: one γg = γq = 1.4 for everything
and one value of each ψ for every non-wind variable action. This RFC makes it the whole
standard for buildings and bridges, in its **2025 edition**: each load case gets an optional **category** that selects
its row of the NBR 8681 tables, the project chooses between actions **considered separately**
and **grouped**, permanent actions are taken **favourable** where that governs, and every
combination type is generated (normal, special or construction, exceptional; quasi-permanent,
frequent and rare). Defaults keep today's results.

```json
{"op": "create_load_case", "id": "G1", "nature": "permanent", "category": "self_weight_cast"}
{"op": "create_load_case", "id": "Q", "nature": "variable", "category": "residential"}
{"op": "update_load_case", "id": "Q2", "category": "storage", "psi2": 0.8}
{"op": "set_combination_settings", "nbr8681": {"approach": "grouped"}}
```

## Edition

ABNT NBR 8681:2025 (published 2025-09-29) cancels and replaces the 2003 edition, which its
preface keeps only for projects filed for approval up to 180 days after publication. The
module follows the 2025 edition only; the 2003 tables are not kept. The changes from 2003 that
matter here (review of this RFC in #31):

- Table 1 regroups its rows: equipment joins steel structures (1.25); timber and
  industrialized elements join precast structures (1.30); `general` keeps masonry, finishes and
  screeds (1.50).
- Tables 2 and 5 have a single row (1.35 for the permanent actions, 1.5 for the variable ones):
  the large bridge, type 1 and type 2 rows are gone.
- Table 3 adds prestressing (1.20 unfavourable, 0.90 favourable in every combination type).
- Table 6: roofs join the storage row; railway bridges have one row (1.0 / 1.0 / 0.6); the
  earthquake note (ψ2 = 0) is removed, the fire note (0.7·ψ2) stays; a new note d gives silos
  and reservoirs ψ0 = ψ1 = ψ2 = 1.0.
- The exceptional combinations (5.1.3.3) use ψ0,ef like the special ones: ψ0, or ψ2 when the
  action lasts a very short time.
- 5.3.3 and 5.3.4 add the adjustment factor γn and the importance factor I (out of scope).

The 1.4 of the MVP is no longer an NBR 8681 value (it was the grouped type 2 row). It stays
the factor of uncategorized cases because NBR 6118 Table 11.1 prescribes it for concrete
structures, which NBR 8681 5.1.4 allows.

## Motivation

The MVP factors mix rows of Table 6: ψ0 = 0.7 is the row of offices and shops, while ψ1 = 0.4
and ψ2 = 0.3 are the row of residential buildings. So a residential building gets a ψ0 that is
too high, and an office or a garage gets ψ1/ψ2 that are too low (crack widths and
quasi-permanent deflections on the unsafe side). A steel structure pays the 1.4 of a
cast-in-place one instead of 1.25. Accidental load cases are accepted but never combined.
This RFC follows the ψ1 remark in the review of #19 and the Brazilian part of #18.

## Relationship with PR #30

PR #30 (issues #17 and #18) already gives the NBR 8681 module one favourable case: every
ultimate combination led by wind gets a twin `1.0G + 1.4W` (Table 1) with no other variable
action, numbered after the regular ultimate combinations. This RFC generalises that twin:

- the favourable factor comes from the category of each permanent case (Table 1: 1.0 for every
  row; Table 3: 0 for indirect actions, 0.9 for prestressing) instead of one 1.0 for all;
- twins are also generated when another reversing variable action leads (a case marked
  `reverses_permanent`: earth or liquid pressure), or for every leading action on request
  (`favourable_twins: "all"`);
- as in #30, the twin carries the leading action alone, with no companion variable action.

The names and numbering of #30 are kept, so its benchmark
(`28-nbr8681-favourable-permanent-uplift.json`) stays unchanged.

## Semantics

### 1. Category of each load case

A load case keeps its `nature` and gets an optional `category` that selects the row of the
NBR 8681 tables. Backward compatible (`#[serde(default)]`): without a category, today's
behaviour, with a note in the combinations.

| nature | category | table row |
|---|---|---|
| permanent | `self_weight_steel`, `equipment` (row of steel structures and equipment); `self_weight_precast`, `self_weight_timber`, `industrialized` (precast walls and façades, drywall) (row of precast, timber and industrialized elements); `self_weight_cast` (cast in place); `industrialized_in_situ` (industrialized elements with in-situ additions); `general` (masonry, finishes, screeds) | Table 1 |
| permanent | `indirect` (support settlements, shrinkage), `prestress` | Table 3 |
| variable | `residential` (restricted access), `commercial` (offices, shops, public access), `storage` (libraries, archives, warehouses, workshops, garages, roofs), `temperature`, `truncated` (limited by a physical device: water in a rooftop tank or a swimming pool held by its overflow, ponding on a roof or terrace held by the parapet scuppers), `silo_reservoir` (contents of silos and reservoirs: γ of truncated actions, ψ of Table 6 note d), `construction`; moving loads: `footbridge`, `road_bridge`, `rail_bridge`, `crane_runway` | Tables 4 and 6 |
| wind | — | Tables 4 and 6 |
| accidental | — | exceptional combinations |

A category that does not belong to the case's nature (a `residential` permanent case) is
rejected when the command is validated.

### 2. Project settings

- **Approach for γ**: actions *considered separately* (γ per category, Tables 1 and 4; the
  default) or *grouped* (one γ for the permanent actions, Table 2, and one for the variable
  ones, Table 5). The 2025 edition has a single grouped row, so there is no structure type.
- With the default (separated), wind takes 1.4 (Table 4) and uncategorized cases take 1.4, so
  existing models keep their ULS results; the grouped approach gives wind 1.5.
- As the note of Table 5 allows, with grouped actions the indirect actions and prestressing
  keep Table 3 and temperature keeps Table 4.
- **ψ0,ef of the companion actions**: in special combinations ψ0 (default) or ψ2 when the
  leading action lasts a very short time (`special_companions`, 5.1.3.2); in exceptional
  combinations ψ2 (default: explosions and impacts last a very short time), ψ0, or 0.7·ψ2
  when fire leads (`exceptional_companions`, 5.1.3.3 and the note of Table 6).

### 3. Factors

γ of permanent actions (unfavourable / favourable):

| combination | steel s.w. and equipment | precast and timber s.w., industrialized | cast in place s.w. | industrialized + in situ | masonry, finishes, screeds (`general`) | grouped |
|---|---|---|---|---|---|---|
| normal | 1.25 / 1.0 | 1.30 / 1.0 | 1.35 / 1.0 | 1.40 / 1.0 | 1.50 / 1.0 | 1.35 / 1.0 |
| special or construction | 1.15 / 1.0 | 1.20 / 1.0 | 1.25 / 1.0 | 1.30 / 1.0 | 1.40 / 1.0 | 1.25 / 1.0 |
| exceptional | 1.10 / 1.0 | 1.15 / 1.0 | 1.15 / 1.0 | 1.20 / 1.0 | 1.30 / 1.0 | 1.15 / 1.0 |

Table 3: indirect actions γε = 1.2 unfavourable, 0 favourable; 0 in exceptional combinations.
Prestressing γp = 1.20 unfavourable, 0.90 favourable in every combination type.

γ of variable actions:

| combination | truncated, silos and reservoirs | temperature | wind | variable in general | grouped |
|---|---|---|---|---|---|
| normal | 1.2 | 1.2 | 1.4 | 1.5 | 1.5 |
| special or construction | 1.1 | 1.0 | 1.2 | 1.3 | 1.3 |
| exceptional | 1.0 | 1.0 | 1.0 | 1.0 | 1.0 |

ψ0, ψ1, ψ2 per category (Table 6):

| category | ψ0 | ψ1 | ψ2 |
|---|---|---|---|
| residential | 0.5 | 0.4 | 0.3 |
| commercial | 0.7 | 0.6 | 0.4 |
| storage (and roofs) | 0.8 | 0.7 | 0.6 |
| wind | 0.6 | 0.3 | 0 |
| temperature | 0.6 | 0.5 | 0.3 |
| silo_reservoir (note d) | 1.0 | 1.0 | 1.0 |
| footbridge | 0.6 | 0.4 | 0.3 |
| road_bridge | 0.7 | 0.5 | 0.3 |
| rail_bridge | 1.0 | 1.0 | 0.6 |
| crane_runway | 1.0 | 0.8 | 0.5 |

Truncated and construction actions have no row: they take 0.7 / 0.4 / 0.3 with a note, and the
note points water in silos and reservoirs to `silo_reservoir`.

A per-case override (`gamma`, `gamma_fav`, `psi0`, `psi1`, `psi2`) covers what the tables do
not, or where another code prescribes its own factor. It replaces the table value in every
combination type where that factor is used, and it is recorded in the combination name and in
the report.

Uncategorized cases keep today's factors in both approaches, those of NBR 6118 Table 11.1 (γ
1.4 unfavourable, 1.0 favourable for permanent actions; 1.3 / 1.2 permanent and 1.2 / 1.0
variable in special and exceptional combinations; ψ0/ψ1/ψ2 = 0.7/0.4/0.3, wind 0.6/0.3/0), so a
model without categories gives today's combinations.

### 4. Data model

**`core_bim::LoadCase`** gains, all `#[serde(default, skip_serializing_if = ...)]`:

```rust
pub struct LoadCase {
    pub id: String,
    pub nature: LoadNature,
    pub description: String,
    /// Row of the NBR 8681 tables (RFC 0007). None: the MVP factors.
    pub category: Option<LoadCategory>,
    /// Per-case overrides of the table values.
    pub gamma: Option<f64>,      // unfavourable γ, every combination type
    pub gamma_fav: Option<f64>,  // favourable γ (permanent actions)
    pub psi0: Option<f64>,
    pub psi1: Option<f64>,
    pub psi2: Option<f64>,
    /// A variable action that can reverse the effect of the permanent ones (earth or
    /// liquid pressure): it gets favourable twins like wind.
    pub reverses_permanent: bool,
}
```

`LoadCategory` is a snake_case enum in `core_bim::loads` with the categories of §1
(`schemars::JsonSchema` for MCP). The categories are NBR 8681 terms but live in `core_bim`
because the case is a model entity; the other regions' rule sets ignore them. Validation:
`gamma`, `gamma_fav` ≥ 0, ψ in [0, 1], `reverses_permanent` only on variable cases.

**Project settings.** There is no per-project settings record today: `ProjectInfo` holds the
name, locale and workspace id, and `Workspace::combine` is a static
`fn(&[LoadCase]) -> Vec<Combination>`. This RFC adds one to the model:

```rust
pub struct Model {
    // ...
    /// Load combination settings (RFC 0007). Older files have the defaults.
    #[serde(default)]
    pub combination_settings: CombinationSettings,
}

pub struct CombinationSettings {
    #[serde(default)]
    pub nbr8681: Nbr8681Settings,
}

pub struct Nbr8681Settings {
    pub approach: Approach,                           // separated (default) | grouped
    pub favourable_twins: TwinRule,                   // auto (default) | all
    pub special: bool,                                // ELU-ESP without a `construction` case
    pub special_companions: SpecialCompanions,        // psi0 (default) | psi2
    pub exceptional_companions: ExceptionalCompanions, // psi2 (default) | psi0 | fire
}
```

It is a model entity so that changing it is a journaled, undoable transaction: `Entity` and
`EntityKey` get a singleton `CombinationSettings` variant. `Workspace::combine` becomes
`fn(&[LoadCase], &CombinationSettings) -> Vec<Combination>`; the ASCE 7, EN 1990 and IS 875
rule sets ignore the settings. `FORMAT_VERSION` goes to **10** ("load case categories and
overrides, combination settings (RFC 0007), which older builds would drop").

**Commands** (`app_api::Command`):

- `create_load_case` gains the optional fields `category`, `gamma`, `gamma_fav`, `psi0`,
  `psi1`, `psi2`, `reverses_permanent` (`#[serde(default)]`; old scripts unchanged).
- `update_load_case {id, ...}` sets or clears the same fields on an existing case (today a
  case cannot be changed after it is created; existing models and the `cladding` component
  need it). `nature` is not changeable.
- `set_combination_settings {nbr8681: {...}}`: fields left out keep their value.

**CLI**: `load case` gains `--category`, `--gamma`, `--gamma-fav`, `--psi0/1/2`,
`--reverses-permanent`; a `combinations` subcommand shows and sets the settings and lists the
generated combinations. **MCP**: the new ops go through `propose_changes` like every command
(the tool description gets a `create_load_case` example with a category);
`get_model_summary` reports each case's category and the settings.

**`LimitState`**: no new variant. The special/construction and exceptional ultimate
combinations are `LimitState::Uls`, told apart by their name prefixes `ELU-ESP` and
`ELU-EXC`. Every design check already envelopes all `Uls` combinations, so the checks need no
change; the report groups combinations by prefix. A separate variant would have to be added
everywhere the analysis and the checks select `LimitState::Uls`, for no difference in the
check.

## Combinations generated

| Limit state | Combination | Expression |
|---|---|---|
| ULS normal | ELU | γg·G + γq·Q1 + Σ γq·ψ0j·Qj, every variable action leading in turn, with the permanent actions unfavourable and favourable |
| ULS special / construction | ELU-ESP | same, with the factors of the special combinations and ψ0,ef = ψ0 or ψ2 (`special_companions`) |
| ULS exceptional | ELU-EXC | γg·G + Fexc + Σ γq·ψ0j,ef·Qj (accidental cases; ψ0,ef = ψ2, ψ0 or 0.7·ψ2, `exceptional_companions`) |
| SLS quasi-permanent | ELS-QP | G + Σ ψ2j·Qj |
| SLS frequent | ELS-FREQ | G + ψ1·Q1 + Σ ψ2j·Qj (#19) |
| SLS rare | ELS-RARA | G + Q1 + Σ ψ1j·Qj |

- To keep the list readable, twins with favourable permanent actions are generated only when
  a variable action can reverse the effect of the permanent ones (wind, or a case marked
  `reverses_permanent`: earth or liquid pressure), or on request (`favourable_twins: "all"`).
- ELU-ESP combinations exist when the model has a `construction` case (each leading in turn)
  or `special` is set; ELU-EXC combinations exist for each accidental case.
- Mapping to `LimitState`: ELU, ELU-ESP, ELU-EXC → `Uls`; ELS-QP → `Sls`; ELS-FREQ →
  `Frequent`; ELS-RARA → `Characteristic` (as today).
- Names keep today's scheme (`ELU1: 1.40G+1.40Q+...`); ELU-ESP and ELU-EXC are numbered
  after the ELU combinations and their twins, so existing names keep their numbers. A factor
  from an override is marked in the name (`1.60Q*`), and the report lists the overrides and
  the cases without a category.

## Examples

### A residential concrete building

Cases: G1 cast-in-place structure (`self_weight_cast`), G2 masonry walls and screeds
(`general`), Q floor loads (`residential`), W wind.

Separated approach (Tables 1, 4, 6):

- ELU1, Q leading: 1.35·G1 + 1.50·G2 + 1.5·Q + 1.4·0.6·W
- ELU2, W leading: 1.35·G1 + 1.50·G2 + 1.4·W + 1.5·0.5·Q
- ELU2 with favourable permanent actions (uplift, overturning, tension in columns):
  1.0·G1 + 1.0·G2 + 1.4·W
- ELS-QP: G1 + G2 + 0.3·Q; ELS-FREQ1: G1 + G2 + 0.4·Q; ELS-FREQ2: G1 + G2 + 0.3·W + 0.3·Q

Grouped approach (Tables 2, 5): 1.35·(G1 + G2) + 1.5·Q + 1.5·0.6·W and
1.35·(G1 + G2) + 1.5·W + 1.5·0.5·Q, plus 1.0·(G1 + G2) + 1.5·W.

The same building used as offices (`commercial`) changes only ψ: 1.5·0.7·Q in ELU2, 0.4·Q in
ELS-QP, 0.6·Q in ELS-FREQ1; a parking floor (`storage`) uses 0.8 / 0.7 / 0.6. Today every case
gets ψ0 = 0.7, ψ1 = 0.4 and ψ2 = 0.3 whatever the occupancy.

### Cladding panels (RFC 0005)

The `cladding` component adds the panels' weight as member loads on its supports, by
tributary width, today into case `G`. With categories it writes them to a permanent case of
their own with category `industrialized` (Table 1: 1.30 unfavourable / 1.0 favourable in
normal combinations), so they do not inherit the self-weight's factors; the component records
which case it wrote to, as it does today. In a steel building with the separated approach:
ELU1 = 1.25·G + 1.30·GC + 1.5·Q + 1.4·0.6·W, and the wind twin 1.0·G + 1.0·GC + 1.4·W.

### A water reservoir

The water in a reservoir is a variable case of category `silo_reservoir`: γ 1.2 (truncated
actions, Table 4; NBR 6118 11.4.1.3 also gives 1.2 for water) and ψ0 = ψ1 = ψ2 = 1.0 (Table 6
note d). The quasi-permanent combination takes the full water load, which governs crack widths
in water-retaining structures; with the ψ2 = 0.3 of an uncategorized or `truncated` case it
would take 30 % of it.

### Stairs and guardrails

Stair and guardrail members are `analysis.non_structural` and stay out of the frame, so for
now their weight reaches nothing. When it is carried to the structure, it is a permanent action
of category `self_weight_steel` (1.25 / 1.0 in normal combinations).

## Compatibility

- Files: version 10. Older files load with every case uncategorized, no overrides and the
  default settings (separated approach, automatic twins, no special combinations, ψ0,ef = ψ0
  in special and ψ2 in exceptional combinations).
- Results: a model without categories keeps its ULS, quasi-permanent, frequent and rare
  combinations and the wind twins of #30, names included. The one change for such a model:
  accidental cases, accepted but ignored until now, produce ELU-EXC combinations, which the
  checks envelope.
- Commands: every new field is optional; scripts and MCP batches written today still apply.
- Other workspaces: unchanged (#17 and the non-Brazilian part of #18 stay as they are).

## Out of scope

- The frequent fatigue combination with ψ1,fad of Table 7 (bridges and crane runways, with
  the number of cycles N); the categories keep room for it.
- Seismic actions (NBR 15421); the 2025 edition of NBR 8681 has no earthquake ψ2 note.
- The adjustment factor γn and the importance factor I of 5.3.3 and 5.3.4 (Sd = γn·I·S(γf·Fk)),
  whose values come from the specific standards: a later project-level factor.
- Mutually exclusive variable cases (two wind directions, tank cells full or empty) and
  leaving out a favourable companion (5.1.4.2): today every variable case accompanies every
  other one. A follow-up; exclusive cases came with
  [RFC 0021](0021-exclusive-load-cases.md).
- The 2003 edition.
- Categories for the other regions' rule sets (ASCE 7 L vs Lr, EN 1990 categories A–H).

## Verification

Benchmarks built from the tables with hand-written expected combinations (numbered after
#30's 27 and 28):

- a residential and an office model with the same loads (different ψ in ELU, ELS-QP and
  ELS-FREQ);
- a model with wind uplift (favourable γg = 1.0, #18) and one with a `reverses_permanent`
  earth-pressure case;
- a model with an accidental case (ELU-EXC, ψ0,ef = ψ2) and one led by fire (0.7·ψ2);
- the separated approach (steel self-weight 1.25, temperature and truncated actions 1.2, wind
  1.4) and the grouped one (1.35 / 1.5, temperature 1.2);
- a water reservoir (`silo_reservoir`, ψ = 1.0);
- a model without categories whose combinations equal today's, names included.

Unit tests: serde round-trip of a version 9 file (defaults) and of every new field; the
validation of categories against natures and of override ranges; undo of
`set_combination_settings` and `update_load_case`.

## Implementation phases

1. **Data**: `LoadCategory`, the `LoadCase` fields and overrides, `CombinationSettings` on the
   model, `FORMAT_VERSION` 10, `create_load_case` fields, `update_load_case`,
   `set_combination_settings`, their validation, the CLI and MCP. The generator still ignores
   them (results unchanged).
2. **Generator and benchmarks**: `design_codes::nbr8681` rewritten on the tables (both
   approaches, favourable twins, ELU-ESP, ELU-EXC, overrides), `Workspace::combine` taking the
   settings, the benchmarks above.
3. **Report and UI**: combinations grouped by prefix, overrides and uncategorized cases listed
   in the report; category and overrides in the load-case part of the load dialog, and a
   combination settings window in the desktop app.
