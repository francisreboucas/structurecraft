# RFC 0013: The building: New building and Edit building

- Status: accepted (implemented)
- Date: 2026-12-04
- Touches: `core_bim::{building, model, document}` (format 14), `app_api::{building, command,
  session, report}`, `design_codes::CheckContext`, `concrete_domain::crack`,
  `steel_domain::nbr8800`, the CLI (`stcad building`), the desktop app's Model tab, building
  window and placement tools, `i18n`

## Summary

A project gets one place where its building is described: who it is for and where it stands,
the structural system, the default material classes, durability and fire, the environmental
actions, the design criteria and, for steel, how the pieces are made. The Model tab opens with
a **Building** group whose button reads **New building** until the building has been set up,
then **Edit building**:

- *New building* is an assistant: numbered pages with Back and Next, ending in **Create
  building**, which sets the settings, the grid and the levels up in one transaction.
- *Edit building* shows the same pages as a sidebar, with OK and Cancel.

The Axes and Levels buttons stay where they are: after the assistant, the grid and the levels
are edited there.

Everything goes through one new command of the public contract:

```json
{"op": "set_building", "name": "Tower A",
 "settings": {"system": {"material": "steel", "stability_x": "braced"},
              "criteria": {"floor_deflection": 350}}}
```

## Motivation

`ProjectInfo` held a name, a language and a regional workspace. Everything else a structural
engineer settles before modelling (the client and the responsible engineer for the title block,
the concrete classes, the aggressiveness class, the wind data, the deflection limits) lived in
each member's extensions, in the engineer's head or nowhere. Software made for reinforced
concrete only (TQS's *Novo edifício*, for instance) gathers these data in one window; a program
that also designs steel needs more: the stability system of each direction (which, in NBR 8800,
decides how sensitive the structure is to second-order effects), the steel grades of shapes and
plates and the weld electrode, the atmosphere's corrosivity and the protection of the steel,
the fire resistance (which decides whether steel needs passive protection), floor vibration,
the default joint of beams, and fabrication limits (longest and heaviest piece, shop and site
joints, how many different sections).

## 1. Data model

`Model::building: Option<BuildingSettings>`: `None` until the building is set up. Every value
inside is optional (`None` or an empty string: not given) and whatever reads it falls back on
the workspace's default or the design code's own rule, so a building with nothing given behaves
as a model without one.

| Group | Fields |
|---|---|
| `identification` | `number`, `client`, `address`, `city`, `region`, `country`, `engineer`, `license`, `registration` (ART), `company`, `revision`, `notes` |
| `system` | `material` (`concrete`, `steel`, `composite`, `mixed`), `occupancy` (`residential`, `office`, `commercial`, `industrial`, `warehouse`, `parking`, `school`, `hospital`, `assembly`), `stability_x`, `stability_y` (`moment_frame`, `braced`, `walls`, `dual`) |
| `materials` | `concrete_columns`, `concrete_beams`, `concrete_slabs`, `concrete_walls`, `concrete_foundations`, `rebar`, `steel_shapes`, `steel_plates`, `electrode` |
| `durability` | `exposure_class` (1–4, CAA I–IV), `corrosivity` (ISO 12944 `C1`–`C5`, `CX`), `protection` (`none`, `paint`, `galvanized`, `duplex`), `fire_resistance` (TRRF, min) |
| `actions` | `wind` {`speed` V0 (m/s), `terrain` (1–5), `class` (`A`, `B`, `C`), `s1`, `s3`}, `seismic_zone` (0–4), `temperature` (ΔT, K) |
| `criteria` | `floor_deflection`, `roof_deflection` (divisors of the span), `drift` (divisor of the height), `floor_frequency` (Hz), `target_utilization`, `steel_joints` (`pinned`, `rigid`) |
| `fabrication` | `max_length` (m), `max_weight` (N), `shop_joints`, `site_joints` (`welded`, `bolted`), `max_sections` |

Unknown keys are refused (`deny_unknown_fields`), so a misspelt key in a command fails instead
of vanishing. `BuildingSettings::validate` checks the ranges; the application checks the
material names against the catalogs (concrete classes, steel grades, rebar grades). Bolts and
anchor rods stay in the detailing settings (RFC 0010).

**Versioned like everything else.** Two entities join the model:

- `Entity::Building`: inserted by the first `set_building` (undo deletes it, so *New building*
  shows again), updated afterwards;
- `Entity::ProjectInfo`: the project's name, language and workspace as a singleton that can be
  updated (renaming the building renames the project, and one undo brings both back) but never
  deleted.

## 2. The command

`set_building` takes an optional `name` and an optional `settings` merge patch (RFC 7396): the
keys given replace those of the model, objects merge key by key and `null` clears a value.

- The first `set_building` sets the building up, even with nothing else given; later ones with
  nothing to change are refused ("nothing to change").
- The settings after the patch are validated as a whole; one bad value refuses the command with
  its reason (`durability.exposure_class must be 1 to 4 (CAA I–IV)`).
- One command is one transaction, also inside a batch: the assistant sends `set_building`, the
  `create_grid_line`s and the `create_level`s together, and one undo removes them all.
- Analysis results and checks tagged with the old revision become stale as usual.

`app_api::building::set_building(model, name, after)` builds the command that turns the model's
building into `after` (the diff as a merge patch), which is what the window sends.

## 3. What reads the settings

| Setting | Effect |
|---|---|
| `identification` | the HTML report's **Building** section (also the other groups given); `stcad building` |
| `materials` | the placement tools of the Steel and Concrete tabs take the concrete class of each kind and the steel grade of shapes; the foundation tools take the foundations' class (members already placed keep theirs) |
| `criteria.steel_joints` | new steel beams are placed pinned or rigid |
| `durability.exposure_class` | NBR 6118 crack width limit (Table 13.4) of members that do not give their own class; the note "class II assumed" only shows when neither does |
| `criteria.floor_deflection` | NBR 8800 deflection check of steel beams (Annex C's L/350 when not given) |
| `criteria.uplift_safety`, `overturning_safety`, `sliding_safety` | stability of footings under the characteristic combinations (1.5 when not given), [RFC 0022](0022-footing-stability.md) |

`CheckContext` gains `building: Option<&BuildingSettings>` so that any design code (and plugin)
can read them. The rest is recorded for the next steps (§7) and printed in the report.

## 4. The window

A modal window with the sidebar of the Preferences window. Pages:

1. **Project**: name, number, client, revision; site; responsible engineer, licence, ART,
   design office, notes.
2. **Structural system**: material, occupancy, stability along X and Y; the workspace, its
   codes and its combination rule (read only: the region is chosen when the project is made).
3. **Materials**: concrete classes by element and rebar (concrete, composite, mixed), steel
   grades of shapes and plates and the weld electrode (steel, composite, mixed).
4. **Durability and fire**: CAA (concrete), corrosivity and protection (steel), TRRF.
5. **Actions**: wind (V0, terrain category, class, S1, S3), seismic zone, ΔT.
6. **Design criteria**: deflection limits (L/…, H/…), floor frequency, target ratio, default
   joint of steel beams.
7. **Fabrication** (only when there is steel): longest and heaviest piece, shop and site
   joints, most different sections.
8. **Grid and levels**: in the assistant, when the model has none, the grid from spacing text
   (`0 3*6 4.5`) and the levels from the ground floor's elevation, the first storey's height and
   a number of typical storeys of one height, ending in the roof ("Ground floor", "Floor 1"…,
   "Roof", translated). When the model has them, and in *Edit building*, the page says how many
   there are and where to edit them.

A new building starts from the workspace's suggestion: its concrete class for every kind, its
rebar grade, its first steel grade for shapes, A36 (or S275, E250) for plates, E70XX, L/350,
L/250, H/400, a target ratio of 1.0 and, in Brazil, CAA II and the country. Optional numbers
are text fields that may be left empty (not given); optional choices start with "—".

## 5. CLI and MCP

- `stcad building <file>` shows the settings by page; `--init` sets the building up with the
  workspace's suggestion (merged with `--set`), `--set '<merge patch>'` changes it, `--name`
  renames the project.
- Agents use `set_building` through `propose_changes`; `get_model_summary` carries the
  `building`; `stcad schema` lists every field.

## 6. Compatibility

`FORMAT_VERSION` goes to 14: older builds would drop the building and cannot read journals that
hold the new entities. Files without a building open and are written as before (the field is
skipped when `None`). The command is a new tagged variant.

## 7. Next steps

- Wind load cases from the wind data (NBR 6123 forces per storey) and the seismic zone.
- Roof deflection (members on the top level) and drift checks against the criteria; vibration
  check of floors.
- Stability per direction feeding the NBR 8800 analysis method (imperfections, B1/B2).
- Fabrication limits warning about pieces longer or heavier than allowed and counting the
  sections used; corrosivity and TRRF feeding minimum thicknesses and fire protection.
- Occupancy proposing the live load of NBR 6120; the identification in the drawings' title
  block.
- Office templates (`template_settings`) carrying a building, so that *New building* starts
  from the office's.

## Alternatives considered

- **Extending `ProjectInfo`.** It is not versioned: edits would bypass undo, the journal and
  proposals. Rejected in favour of entities.
- **A fixed settings struct with every value filled in.** Simpler to read, but "not given" is
  information (the report does not print it, the codes fall back on their own rules), and it
  would fix today's defaults into every file.
- **One command per page.** Cleaner names, but the window edits several pages at once and must
  stay one undo; a merge patch over one struct keeps a single command and lets agents send only
  what they change.
- **Making the grid and the levels part of the building.** They already have their commands and
  editors (RFC 0001); the assistant only creates them, so there is one editor of each.
