# RFC 0003: Parametric sections and plate thicknesses

- Status: accepted (implemented)
- Date: 2026-11-29
- Touches: the `.stcad` format (version 8), `core_bim::{SectionRef, SectionProperties}`,
  `steel_domain::{catalog, shape, connection, connection_checks}`, `app_api::{Command,
  Workspace}`, the catalog file format (version 2), IFC import/export, MCP `list_catalog`

## Summary

Steel sections can be **parametric**: they are given by their dimensions, not by a row in a
table, as Tekla's parametric profiles (`PL20*200`, `RHS200*100*8`) are. Plates get a
**thickness series**: a list of the thicknesses sold in the region. Connections and plates use
it to suggest and check thicknesses. Their thickness is still a plain number.

```rust
pub enum SectionRef {
    Catalog { designation: String },          // unchanged
    Rectangular { b: f64, h: f64 },           // unchanged (concrete)
    Parametric(ParametricSection),            // new, steel
}

#[serde(tag = "family", rename_all = "snake_case")]
pub enum ParametricSection {
    WeldedI   { d: f64, bf: f64, tw: f64, tf: f64 },   // doubly symmetric built-up I
    Rhs       { h: f64, b: f64, t: f64 },              // rectangular/square hollow
    Chs       { d: f64, t: f64 },                      // circular hollow
    FlatBar   { b: f64, t: f64 },                      // flat bar / plate strip
    RoundBar  { d: f64 },
}
```

Dimensions are in metres, like every other length in the JSON contract:

```json
{"type": "parametric", "family": "welded_i", "d": 0.50, "bf": 0.25, "tw": 0.008, "tf": 0.016}
```

## Motivation

- **Welded sections are common in Brazil.** Sections such as VS, CVS, CS, or any built-up I,
  are made from plate. They cannot be modelled today unless someone writes a catalog row by
  hand.
- **Hot-rolled I flanges are estimated.** The catalog has no flange thickness, so
  `IShape::from` derives `tf` from the area (`crates/steel-domain/src/shape.rs:34`). Torsion,
  warping, `Zy` and the flange slenderness all depend on that estimate. A parametric section
  knows its `tf`, and catalog format 2 lets tables give it too.
- **IFC import drops members.** A member whose `IfcIShapeProfileDef` is not in the catalogs is
  skipped (`ifc_import.rs:685`), and hollow profiles are skipped too. With parametric sections
  they come in with their real dimensions.
- **Plate thicknesses are free numbers.** Connection checks report the required thickness
  (`step.plate_thickness_req`) but do not say which thickness to buy. The bill of materials
  lists plates such as 11.3 mm that do not exist on the market.

## Parametric sections

### Model and naming

- Every parametric section has a **designation** derived from its dimensions, shown in tables,
  type names, reports and drawings:
  - `PS 500x250x8x16` for welded I (d × bf × tw × tf in mm; "PS" is NBR 5884's name for a
    built-up section);
  - `RHS 200x100x8`, `CHS 168.3x6.4`, `FB 100x12.5` and `RB 25`.
- The designation is **output only**. The file and the commands store the structured
  dimensions.
- The UI and the CLI also **parse** a typed designation, as Tekla does. A string that parses as
  a parametric designation is accepted wherever a section is typed. A catalog designation wins
  when both match, so `W250x25.3` keeps meaning the rolled shape.
- Dimensions are rounded to 0.1 mm when they are stored. Two members with "the same" welded
  section therefore compare equal, and RFC 0002's "the type of its kind with that section"
  finds the existing type instead of creating a near-duplicate.

### Validation

- Every dimension must be finite and positive.
- Each family has limits on its proportions: welded I `2tf < d` and `tw < bf`; RHS
  `2t < min(b, h)`; CHS `2t < d`.
- A violation is refused by the command (`error.bad_section`) and reported by `validate`
  (`issue.bad_section`).
- Absurd but valid slenderness, such as a 2 mm web on a 1 m deep girder, is left to the design
  checks.

### Properties

`steel_domain::shape` computes the properties exactly from the dimensions: area, I, W, Z on
both axes, J, Iw and the radii of gyration. Hollow sections use sharp corners, the hot-finished
convention, and say so in the check notes.

`SectionProperties` gains fields, all optional, so the rest of the engine does not change:

```rust
pub flange_thickness: Option<f64>,   // exact tf when known (catalog v2 or parametric)
pub torsion_constant: Option<f64>,   // J, used by frame3d instead of its estimate
pub fabrication: Fabrication,        // Rolled | Welded | ColdFormed (default Rolled)
pub shape: ShapeClass,               // I | Rhs | Chs | Solid
```

`IShape::from` uses `flange_thickness` when it is present and falls back to today's estimate.
`frame3d` uses `torsion_constant` the same way. `SectionProperties` is not stored in the file,
so these fields do not touch the format.

### Design checks

- **Welded I** goes through the existing I-shape checks in all four codes, with the clauses
  that differ for welded sections:
  - flange slenderness limits with `kc` (NBR 8800 Annex F; AISC 360 Table B4.1b, built-up
    flanges);
  - the width-to-thickness ratio `c` measured from the weld rather than the root radius
    (EC3 Table 5.2);
  - the buckling curve for welded I (EC3 Table 6.2; IS 800 Table 10).

  Each of these is implemented and tested against a worked example from the code or its
  commentary, like the existing checks.
- **RHS, CHS, FlatBar and RoundBar** are analysed (frame, self-weight, bill of materials, IFC)
  but are **not checked** in this RFC. Checks for them are a follow-up per code.
- **No silent passes.** Today `check_member` returns an empty list for any section that is not
  an I (`aisc360.rs:157` and the same in `ec3.rs`, `is800.rs`, `nbr8800.rs`). That empty list
  reads as "no failure". This RFC replaces it with an explicit `check.not_covered` result: grey
  on the model, listed in the report and counted in `run_design_checks`. This change stands on
  its own and should land first.

### Catalog format 2

Catalog files may declare `format = 2`. Format 1 files are still read unchanged.

```toml
format = 2
name = "Welded I sections, standard series (NBR 5884)"
source = "…"
status = "illustrative"
family = "VS"
fabrication = "welded"        # rolled (default) | welded | cold_formed
shape_class = "i"             # i (default) | rhs | chs

[[shape]]
designation = "VS 500x86"
d = 500.0
bf = 250.0
tw = 6.3
tf = 16.0
# area, ix, iy, wx, zx: optional when the dimensions define the section; computed if absent,
# checked against the dimensions (2 % tolerance) if given
```

Format 2 adds the optional columns `tf`, `r` (root radius), `j`, `iw` and `t` (hollow
sections). When a format 2 row gives every dimension, the table may omit its properties and
they are computed. This lets the standard welded series (VS, CVS, CS) and the hollow-section
tables ship as short files.

A catalog section keeps its name and its `Catalog` reference. It remains a catalog section
even when its properties are computed.

The rows of `catalogs/w-shapes.toml` should be replaced with the official Gerdau table
(`docs/Tabela de Bitolas_1.pdf`) at format 2 with `tf` and `r`. That is a data change, not part
of this RFC.

## Plate thickness series

### Data

The series are new catalog files with `kind = "plate_series"`:

```toml
format = 2
kind = "plate_series"
id = "br"
name = "Chapas grossas, espessuras comerciais"
source = "…"
status = "illustrative"
thicknesses = [4.75, 6.3, 8.0, 9.5, 12.5, 16.0, 19.0, 22.4, 25.0, 31.5, 37.5, 44.5, 50.0]  # mm
```

- The series ship as `br`, `us` (inch fractions written in mm), `eu` and `in`. Each workspace
  names its series (`Workspace::plate_series`). Choosing another series per project is left
  for later; connection checks use the series of their code's region.
- `STCAD_CATALOGS` can add series or replace them, as it does for shapes.

### Use

- **Plates keep a plain number.** Plate elements (`ElementKind::Plate`) and connection plates
  (`plate_thickness`) store the thickness in metres. The model never refers to the series, so a
  file opens the same with any catalogs installed, and a thickness outside the series is
  allowed.
- **`validate` warns** about a plate or connection plate whose thickness is not in the
  project's series (`issue.nonstandard_plate`, warning, 0.05 mm tolerance).
- **Connection checks suggest a thickness.** When the required thickness is above the given
  one, the result also gives the next thickness in the series
  (`step.plate_thickness_suggested`). An MCP agent in `propose` mode can apply that suggestion
  with `set_connection`.
- **The UI offers a list.** Thickness fields for plates and connection plates become a combo
  box listing the series that still accepts any value. It is the same widget as the section
  field.
- **Bill of materials and drawings** name plates by thickness (`CH 12.5`, `PL 1/2"` in the US
  workspace) and group the plates by thickness and grade, with mass.

### Plate elements

`ElementKind::Plate` exists, but no command creates it. This RFC adds the commands:

```json
{"op": "create_plate", "outline": [[0,0,3],[0.4,0,3],[0.4,0.3,3]], "thickness": 0.0125, "material": "A36", "name": "CH1"}
{"op": "set_plate_thickness", "element": "CH1", "thickness": 0.016}
```

- A plate is steel, with an outline in one plane (checked).
- A plate is exported as `IfcPlate` and counted in the bill of materials.
- A plate has no type: thickness is an instance parameter, as in Tekla and Advance Steel.
- Plates are not analysed. Shell elements are outside the frame solver.

## Other consumers

- **IFC export:**
  - welded I → `IfcIShapeProfileDef` with the real `FlangeThickness`;
  - RHS → `IfcRectangleHollowProfileDef`;
  - CHS → `IfcCircleHollowProfileDef`;
  - flat bar → `IfcRectangleProfileDef`;
  - round bar → `IfcCircleProfileDef`.
- **IFC import:** the same profiles map back. An I profile that is not in the catalogs becomes
  a parametric welded I. The import report notes whether the source said it was rolled; the
  import does not guess.
- **3D view and drawings:** build the outline from the dimensions. They no longer need
  `IShape::from` estimates for parametric sections.
- **MCP:** `list_catalog` gains `parametric_families` and `plate_series`. Each parametric family
  lists its parameters, units and limits. `plate_series` gives the project's thicknesses. The
  JSON schema for `Command` (`stcad schema`) is generated, so it grows by itself.
- **Member types (RFC 0002):** a type's section may be parametric. Duplicating a type and
  changing `tf` is the expected way to try heavier girders.

## Compatibility

- **Format 8.** A new `SectionRef` variant cannot be read by older builds, so they refuse the
  file. Older files open unchanged.
- **Additive JSON contract.** The new section variant and the new commands (`create_plate`,
  `set_plate_thickness`) are additions. Existing batches and journals replay unchanged.
- **Catalog format 1 still loads.** Its I shapes keep the estimated `tf` until their tables are
  converted.
- **Visible behaviour changes in two places:**
  - steel members that are not I shapes now show `check.not_covered` instead of nothing;
  - IFC files that used to skip members now import them.

  Both changes go in the changelog.

## Alternatives considered

- **Parse the designation string, as Tekla does, and store only the string**
  (`{"type": "catalog", "designation": "PS500x250x8x16"}`). The file would not change, but a
  typo in a string would become a valid but wrong section, the rounding would be implicit and
  agents would have to learn a naming grammar. Rejected: structured data is stored, and the
  grammar stays a UI and CLI convenience.
- **A general sketched section (polygon + holes, as ETABS Section Designer and RFEM SHAPE-THIN
  do).** This approach handles any shape, but design codes cannot classify an arbitrary
  polygon. Deferred to a later RFC, which would give such sections analysis only.
- **Plate thickness as a reference into the series.** Files would depend on the catalogs
  installed, and a thickness bought outside the series could not be modelled. Rejected: the
  series is a suggestion, not a constraint, the same way Advance Steel's default thickness list
  works.
- **Embedding the resolved properties of catalog sections in the file (as Revit and ETABS
  do).** This would make files independent of installed catalogs. It is worth doing, but it is
  a separate decision, with its own questions about tables updated after a project was
  designed. Left for its own RFC.

## Open questions

1. **Monosymmetric welded I** (different flanges, as in crane girders and composite beams).
   Including it adds `bf_top`, `tf_top`, `bf_bot` and `tf_bot`, and the LTB checks for
   monosymmetric sections in each code. Proposal: leave it out of this RFC.
2. **Yield strength by thickness.** fy drops for thick plates (EN 10025 above 16 mm; some ASTM
   grades above 50 or 100 mm). Welded sections and thick connection plates should take fy from
   the plate thickness. Proposal: steel grades gain an optional thickness table, used by welded
   I and by connection plates, in this RFC or right after it.
3. **Cold-formed sections** (lipped channel and others, NBR 14762). These need the
   effective-width method and are planned with NBR 14762 (`Workspace::planned`). They are out
   of scope here.
4. **Hollow-section corner radius.** Cold-formed RHS has a corner radius of about 2t, and its
   properties differ by a few percent. Proposal: sharp corners here; RHS from a catalog (format
   2, `r`) give the exact values.
