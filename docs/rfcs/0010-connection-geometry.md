# RFC 0010: Connection geometry: holes, bolt assemblies, welds and copes

- Status: implemented (phases 1–6, 2026-12-03)
- Date: 2026-12-03
- Touches: `steel_domain::{connection, connection_checks, catalog}`, the bolt series catalog
  format (`kind = "bolt_series"`, new tables), a new catalog kind `detailing`,
  `app_api::{parts3d, model_solids, components, bom, drawings, export (IFC), Command,
  Workspace, session}`, `solids::{parts, csg}`, `core_bim` project settings (the `.stcad`
  format, version 12), the CLI (`stcad detailing`), MCP (`list_catalog`, the model summary),
  the desktop app (connection properties, the components panel, a level-of-detail switch)

## Summary

A connection today is drawn schematically: plates are solid boxes with bolts passing through
steel that has no hole, a bolt is a shank, a head and a nut of approximate proportions with no
washer and an arbitrary length, a fillet weld is a square bar, and a beam framing into a girder
runs into the girder's flange because nothing cuts it. The checks are more precise than the
drawing (they know the hole diameter, the throat, the edge distances), and the drawing is
what the user, the client and the fabricator look at.

This RFC makes the geometry of a connection follow the way it is fabricated:

| Topic | Today | Proposed |
|---|---|---|
| Holes | none in 3D; `d + 2 mm` in shop drawings; `d + 1.5`/`1.6`/`2 mm` in checks | one hole size per code and **hole type** (standard, oversized, short slot, long slot), cut in plates, angles and member webs/flanges; the same number in checks, drawings and 3D |
| Bolt | shank, head and nut by proportions of `d`; length = plies + 0.3·d | a **bolt assembly** (bolt, nut, washers) from the catalog, sizes from tables, **length** chosen from the commercial lengths (grip + washers + nut + stick-out); thread condition N/X/SC |
| Weld | square bar `throat × throat` | **fillet** as a triangular prism (one or both sides, all-round, intermittent), **groove** welds with their preparation (bevel, V, K, root gap, backing bar), shop or site |
| Cuts | none | **copes** of beams framing into beams, **weld access holes** of welded splices, end cuts by the support |
| Defaults | bolt rows by a fixed rule per item | **detailing tables** per bolt system: rows by the supported beam's depth, pitch, edge distance, gauges of angle legs, plate thickness by diameter |
| Bolt system | the workspace's series, inch and metric mixed in `bolts-br.toml` | a project setting **inch** (civil construction, the Brazilian default) or **metric** (industrial plants), which picks the defaults; any bolt stays allowed |
| Outputs | bolts counted by standard and diameter | bolts with length, nuts and washers; weld length and metal by type and size; drawings with hole types, weld symbols and cope dimensions; IFC fasteners and voids |

No new element kind and no change to how a connection is stored: everything is new optional
fields in the connection's `params`, so existing files open and give the same check results.
The project settings gain a `detailing` block (format 12).

## Motivation

- **The drawing must match the fabricated piece.** A fabricator reads a model to know how many
  holes to punch, which bolt length to buy and how much weld to deposit. Today the model can
  answer none of those: bolts have no length (`bom::BoltLine` has `standard`, `diameter`,
  `count`), holes exist only in shop drawings with a fixed 2 mm clearance
  (`drawings.rs:572`, `:735`) while the checks use the code's clearance
  (`connection_checks.rs:45`), and welds have no length total.
- **Interferences are invisible.** A beam framing into a girder at the same top elevation
  crosses the girder's top flange; in the field it is coped. The model draws the clash and the
  user cannot tell a real clash (a seat angle hitting a stiffener) from a missing cope.
- **Bolts look wrong.** With the heavy-hex proportions of `HeadShape::sizes` the head and the
  nut are close to the standards, but there are no washers, the shank stands 0.3·d past the
  nut whatever its grip, and a 3/4" bolt through 2 × 10 mm and a 3/4" bolt through 2 × 25 mm
  look the same length. A fillet weld drawn as a square bar reads as a stiffener.
- **Two bolt systems coexist in Brazil.** Civil construction (buildings, sheds, mezzanines)
  buys ASTM A325 and A307 bolts in inches (5/8", 3/4", 7/8"); industrial plants and equipment
  supports use metric property-class bolts (ISO 8.8, M16–M24) and EN 14399 HV sets. The
  Brazilian bolt series lists both (`catalogs/bolts-br.toml`), but nothing says which one a
  project uses, so defaults can mix a 3/4" bolt with metric pitches.
- **Defaults ignore the beam.** The panel sizes a shear tab or a clip angle with a fixed rule
  (`components::Sizes`): a W530 gets about the bolts a W200 gets. The usual practice is to fill
  the clear web depth with bolts at the standard pitch.

## Goals and non-goals

Goals:

1. One source for each detailing number (hole size, edge distance, pitch, bolt length rule),
   used by the geometry, the checks, the drawings and the bill of materials.
2. Geometry good enough to show to a client and to check clashes by eye: holes, washers, real
   lengths, triangular fillets, bevels, copes.
3. Everything optional and defaulted, so that a connection made by the panel, the CLI or an
   agent with today's parameters keeps working and keeps its check results.
4. Data in catalog files, with source and status, as the other catalogs (RFC 0003).

Non-goals:

- Threads, chamfers of nuts and the rounded edges of rolled shapes are not drawn.
- No general solid modelling kernel. The in-house BSP CSG (`solids::csg`) and extrusions of
  2D outlines with holes cover prisms, cylinders and boxes, which is all a connection needs.
- No NC/DSTV output in this RFC (it becomes possible once holes and cuts exist; §12).
- New connection checks (coped beam web buckling, thread in shear plane) are listed in §10
  but are a separate change.

## 1. Bolt systems and the detailing settings

A project chooses its **bolt system**:

```json
"detailing": {
  "bolt_system": "inch",          // "inch" | "metric"
  "bolt": "ASTM A325",            // default structural bolt
  "anchor": "F1554 Gr36",         // default anchor rod
  "hole": "standard",             // default hole type
  "level_of_detail": "detailed"   // "schematic" | "detailed" (display only, §8)
}
```

- The workspace gives the default: Brazil `inch` with `ASTM A325` 3/4" (civil construction),
  the United States `inch`, Europe and India `metric` with `ISO 4014 8.8` (or `EN 14399 HV
  10.9` once it is in the series).
- The setting only chooses **defaults**: the bolt the panel proposes, its diameter, and the
  detailing table (§5). Any bolt of the series stays allowed in any connection, and a
  connection keeps the bolt it was made with when the setting changes.
- `set_detailing_settings` changes it as one undoable transaction, like
  `set_combination_settings` (RFC 0007). CLI: `stcad detailing [--bolt-system inch|metric]
  [--bolt …] [--anchor …] [--hole …]`. The MCP model summary reports it.
- The `.stcad` format goes to 12: files of version ≤ 11 open with the workspace's defaults.

In the bolt series, each grade says which system it belongs to (`system = "inch"` or
`"metric"`), derived from its labels when omitted (a label with `"` is inch, `M` metric), so
`bolts-br.toml` can keep A325 in both systems as two grades (`ASTM A325` inch sizes,
`ASTM A325M` metric sizes; the `M16`/`M20` diameters move to the latter).

## 2. Holes

### 2.1 Hole types

```rust
#[serde(rename_all = "snake_case")]
pub enum HoleType {
    #[default]
    Standard,
    Oversized,
    /// Slotted, the slot along `direction`; short or long by the code's definition.
    ShortSlot { direction: SlotDirection },
    LongSlot { direction: SlotDirection },
}
pub enum SlotDirection { Along, Across }   // the member's axis, or across it
```

A `BoltGroup` gains `hole: Option<HoleType>` (standard when omitted) and, rarely, `holes_in`
(which plies get the slot: the plate, the member, or both; the plate when omitted, which is
where slots go in practice).

### 2.2 Hole sizes

One function, `steel_domain::holes::size(code_family, d, hole) -> (width, length)`, replaces
`Family::hole` (`connection_checks.rs:45`), `HOLE_CLEARANCE` (`connection.rs:544`) and the
`+ 0.002` of `drawings.rs`. Nominal values (mm, d the bolt diameter), to be checked against
the code texts before the status of the table is "official":

| Code | Standard | Oversized | Short slot | Long slot |
|---|---|---|---|---|
| ABNT NBR 8800 | d + 1.5 | d + 5 (d ≤ 24), d + 6 (d = 27), d + 8 (d ≥ 30) | (d + 1.5) × (d + 6) | (d + 1.5) × 2.5·d |
| AISC 360 (J3.3), d ≤ 7/8" | d + 1/16" | d + 3/16" | (d + 1/16") × (d + 1/4") | (d + 1/16") × 2.5·d |
| AISC 360, d = 1" | d + 1/8" | d + 1/4" | (d + 1/8") × (d + 5/16") | (d + 1/8") × 2.5·d |
| AISC 360, d ≥ 1 1/8" | d + 1/8" | d + 5/16" | (d + 1/8") × (d + 3/8") | (d + 1/8") × 2.5·d |
| EN 1090-2 | d + 1 (M12, M14), d + 2 (M16–M24), d + 3 (≥ M27) | d + 3 (M12, M14), + 4 (M16–M22), + 6 (M24), + 8 (≥ M27) | by the same table | by the same table |

The table lives in a catalog file (`catalogs/holes.toml`, kind `detailing`, §5) so that a
fabricator's own clearances can be loaded with `STCAD_CATALOGS`, with the code's value as the
default. The checks keep using the **code's** value for net areas and bearing; the geometry
uses the same value, so they agree unless a user file overrides it (then the checks warn that
the drawn hole differs from the code's).

### 2.3 Geometry

- **Plates and angle legs** become extrusions of a 2D outline with holes:
  `solids::parts::Profile { outline: Vec<DVec2>, holes: Vec<Hole2d> }` extruded by the
  thickness. Round holes are 16-sided polygons (12 for d ≤ 16 mm), slots two half-circles and
  two lines. The caps are triangulated with the holes as inner loops by
  `solids::polygon::triangulate_with_holes` (earcut, already in the crate), and each hole adds
  its ring of side faces. No CSG: a plate with 40 holes stays a few thousand triangles.
- **Members** (the web of a beam at a shear tab, the flanges at a splice, a column flange at
  an end plate) are cut with `solids::csg::subtract` by a prism per hole, restricted to the
  member's end segment: the member solid is split at the connection's reach (the plate's
  extent plus 50 mm), only that piece goes through CSG, and the pieces are joined back. CSG
  already gives up past a budget and leaves the solid uncut; then the hole is drawn as a dark
  disc on each face it should cross, so the user still sees it.
- Holes are cut through every ply the bolt crosses (plate, member, filler), each in its own
  solid, at the same axis.

## 3. Bolt assemblies

### 3.1 What a bolt is

A bolt in a connection is an **assembly**: the bolt, one or two nuts, and washers under the
head and/or under the nut. The assembly is named by the bolt's standard and condition and
defined in the bolt series:

```toml
[[bolt]]
standard = "ASTM A325"
system = "inch"
head = "heavy_hex"
nut = "heavy_hex"                 # ASTM A563 DH
washers = ["nut"]                 # one hardened washer (F436) under the turned element
lengths = { step = 6.35, until = 152.4, then = 12.7, max = 228.6 }   # 1/4" up to 6", 1/2" above
diameters = [12.7, 15.875, 19.05, 22.225, 25.4]
labels = ["1/2\"", "5/8\"", "3/4\"", "7/8\"", "1\""]

[[bolt.size]]                     # one per diameter, mm
d = 19.05
head_width = 31.75                # across flats
head_height = 11.9
thread = 34.9                     # thread length
nut_width = 31.75
nut_height = 18.7
washer_od = 37.3
washer_t = 4.0
```

- `[[bolt.size]]` replaces the proportions of `HeadShape::sizes` when present; the
  proportions stay as the fallback, so user files without sizes keep working.
- `washers`: `"head"`, `"nut"`, both, or none. Defaults: one washer under the nut for A325/A490
  and HV sets (where the standards require a hardened washer under the turned element), none
  for A307 and ISO 4014 4.6, as usually bought.
- A `BoltSpec` gains optional overrides, for the cases that are not the default:

```rust
pub struct BoltSpec {
    pub standard: String,
    pub diameter: f64,
    /// Thread condition of bearing bolts: threads included (N, default) or excluded (X) from
    /// the shear planes, or slip critical (SC). Changes the checks, not the drawing.
    #[serde(default)] pub condition: BoltCondition,
    /// Washers, when not the assembly's default.
    #[serde(default)] pub washers: Option<Washers>,
    /// Bevelled washers under the head and/or nut (on sloped flanges of American standard
    /// and tapered channels).
    #[serde(default)] pub bevelled: Option<Washers>,
    /// A second nut (lock nut), as on anchor rods and some site bolts.
    #[serde(default)] pub lock_nut: bool,
    /// Length (m), when the user fixes it; computed otherwise (§3.2).
    #[serde(default)] pub length: Option<f64>,
}
```

### 3.2 Length

For each bolt the geometry knows its **grip** (the plies it crosses, filler plates included).
Its length is

```
L = grip + washers under head and nut + nut height (× 2 with a lock nut) + stick-out
```

rounded **up** to the series' commercial lengths (`lengths`), with a stick-out of at least
two thread pitches (≈ 3 mm for 3/4", 5 mm for M20) so that the bolt ends past the nut face.
Defaults: inch bolts by 1/4" up to 6" and by 1/2" above; metric bolts by 5 mm up to 80 mm and
by 10 mm above (illustrative, to be replaced by each series' real lengths).

- The length is stored nowhere unless the user fixes it: it follows the plies. Changing a
  plate thickness changes the bolts' lengths, in the drawing and in the bill.
- The geometry draws the shank to that length, so the stick-out is the real one.
- When `condition` is `X` (threads excluded), the check (§10) verifies that the thread
  (`size.thread`) ends before the first shear plane, and warns otherwise: the fix is a longer
  bolt with a washer or a filler, which the user decides.

### 3.3 Which side the head goes

Each bolt group says from which ply the bolt is inserted: `head: Option<BoltSide>` with
`First` (the connection's plate or angle) or `Second` (the member or support). Defaults per
template, following common practice: the head on the support side and the nut on the plate
side for shear tabs and clip angles (the nut is turned from the beam side, which is
accessible); the head outside for splice cover plates; nuts up for anchor rods.

### 3.4 Geometry

Head and nut as hexagonal prisms of `head_width`/`nut_width` across flats (as today), washers
as flat cylinders (`washer_od` × `washer_t`), the shank a cylinder of `d` from the head's
bearing face to `L`. Bolts are the most numerous solids of a model (a building has thousands),
so the renderer instances them: one mesh per (standard, d, L) drawn with a transform per bolt
(§8).

## 4. Welds

### 4.1 Model

```rust
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Weld {
    Fillet {
        throat: f64,              // as today (a)
        length: f64,              // as today, per line
        #[serde(default)] sides: Option<WeldSides>,   // one | both; the template's default
        #[serde(default)] around: bool,               // all-round
        #[serde(default)] intermittent: Option<Intermittent>, // { length, pitch, staggered }
        #[serde(default)] site: bool,                 // field weld
    },
    FullPenetration {
        length: f64,
        #[serde(default)] prep: Option<GroovePrep>,
        #[serde(default)] site: bool,
    },
    PartialPenetration {                              // new
        throat: f64,              // effective throat
        length: f64,
        prep: GroovePrep,
        #[serde(default)] site: bool,
    },
}

pub struct GroovePrep {
    pub shape: GrooveShape,      // single_bevel | single_v | double_bevel (K) | double_v (X) | square
    pub angle: f64,              // groove angle (rad); 45° bevel, 60° V by default
    pub root_gap: f64,           // m
    pub root_face: f64,          // m
    pub backing: bool,           // backing bar
}
```

- `sides` defaults to what each template's check assumes today (both sides for the welds of
  shear tabs, end plates, gussets and stiffeners: `connection_checks.rs:948`, `:1793`), so
  results do not change; one side becomes possible and halves the weld area.
- The leg is `throat·√2` for an equal-leg fillet; the drawing and the bill use the leg, the
  checks the throat, and both are shown in the properties ("a 5 / leg 7").
- Intermittent welds give `length` per segment and `pitch` between segment starts.

### 4.2 Geometry

- **Fillet**: a triangular prism along the weld line, its two legs on the two faces it
  joins, in the corner between them. `parts3d::Piece` gains `Shape::Wedge` (a hexahedron
  whose two corners of each end face coincide), which `model_solids` already handles as a
  degenerate box once the collapsed faces are dropped. Both sides draw two prisms; all-round
  welds follow the outline of the welded part; intermittent welds draw the segments.
- **Groove (CJP/PJP)**: the prepared part's end is cut to the groove shape (a bevel is a
  plane cut of the end, a V two), and the weld is drawn as the filled groove plus a slight
  reinforcement (1.5 mm cap). Backing bars are drawn as a flat bar under the root. The welded
  splice (`WeldedSplice`) and the CJP flange welds of moment end plates use this.
- Weld colour already differs (`colors::WELD`); site welds get a darker shade.

## 5. Detailing tables

A new catalog kind holds the numbers a detailer uses, per bolt system. Values below are the
proposed defaults (illustrative, to be reviewed by a practising detailer before "official").

```toml
format = 2
kind = "detailing"
id = "inch"            # also "metric"
name = "Detailing defaults, inch bolts"
source = "…"
status = "illustrative"
```

### 5.1 Pitch, edge and gauge by diameter

| Bolt | Pitch | Edge (min, rolled edge) | Edge (default) | End plate gauge | Plate t | Clip angle |
|---|---|---|---|---|---|---|
| 5/8" | 50 | 22 | 30 | 90 | 8 | L 76×76×6.35 |
| 3/4" | 75 | 26 | 35 | 90 (3½") | 9.5–10 | L 102×102×9.5 |
| 7/8" | 75 | 29 | 40 | 140 (5½") | 12.5 | L 102×102×12.7 |
| 1" | 75 | 32 | 45 | 140 | 16 | L 127×127×12.7 |
| M16 | 50 | 22 | 30 | 90 | 8 | L 75×75×8 |
| M20 | 70 | 27 | 35 | 100 | 10 | L 100×100×10 |
| M22 | 70 | 29 | 40 | 120 | 12.5 | L 100×100×10 |
| M24 | 80 | 31 | 45 | 140 | 16 | L 120×120×12 |

The minimum edge and pitch stay the code's (NBR 8800 Table 14 and 6.3.9, AISC J3.3–J3.5,
EN 1993-1-8 Table 3.3); the table gives the **default**, which the panel proposes and the
checks verify.

### 5.2 Bolt rows by the supported beam's depth

Instead of a fixed count, the rows of a shear tab, clip angle or header end plate fill the
clear web depth:

```
clear = d − 2·(tf + r) − 2·top_clearance (10 mm, or the cope depth when coped)
rows  = max(2, floor((clear − 2·edge) / pitch) + 1)
```

which for 3/4" bolts at 75 mm and a 35 mm edge gives about 2 rows for a W200 and a W250, 3
for a W310, 4 for a W410, 5 for a W460, 6 for a W530 and 7 for a W610 (the exact count
depends on the shape's tf and r). The first bolt is placed `first_hole`
below the top of the beam (75 mm by default, 3"), so that beams of different depths framing
into the same girder share the bolt line at the top. The checks can then reduce the count; the
default is the detailing one.

### 5.3 Angle gauges

The bolt line of an angle leg sits at the leg's usual gauge (distance from the heel), and a
leg only takes bolts up to a maximum diameter:

| Leg (mm) | 50 | 63/64 | 75/76 | 89 | 100/102 | 127 | 150/152 |
|---|---|---|---|---|---|---|---|
| Gauge | 28 | 35 | 45 | 50 | 64 | 76 | 89 |
| Largest bolt | 1/2" / M12 | 5/8" / M16 | 3/4" / M20 | 7/8" / M22 | 1" / M24 | 1" / M24 | 1" / M27 |

(The values follow the usual workable gauges of angle legs; illustrative.)

### 5.4 Copes and clearances

| Name | Default |
|---|---|
| Clearance beam end – support face | 12 mm (today's `END_CLEARANCE`) |
| Cope clearance (to the girder's flange edge and below its fillet) | 12 mm horizontal, 6 mm vertical |
| Cope rounding | up to the next 5 mm |
| Cope corner radius | 13 mm |
| Weld access hole | length max(1.5·tw, 38 mm), height max(tw, 19 mm), radius 10 mm |

## 6. Copes, cuts and weld access holes

### 6.1 Copes of beams framing into beams

When a beam frames into the web of another member (shear tab, clip angle, end plate on a
girder), the connection computes its **cope**:

- **Top cope** when the supported beam's top is above the underside of the supporting top
  flange plus its root radius: depth = (top of supported − underside of supporting top flange)
  + (r of the supporting shape) + 6 mm, length = half the supporting flange width − half its web
  + 12 mm, both rounded up to 5 mm, with a 13 mm corner radius.
- **Bottom cope** likewise against the supporting bottom flange.
- Stored as `cope: Option<Cope>` on the connection, `{"top": "auto", "bottom": "auto"}` by
  default; `"none"` turns it off; `{depth, length}` fixes it.
- Drawn by subtracting the cope's outline (a rectangle with a rounded corner, extruded across
  the flange width) from the member's end segment, with the same split-and-join as the holes.
- Flange cuts instead of a cope (the flange cut flush, the web left full depth) are a
  `cope.kind = "flange_cut"`, used when the supported beam is narrower than the space between
  the supporting flanges' tips.

### 6.2 Weld access holes

A welded splice (and any CJP flange weld to a member end) cuts weld access holes in the web at
each flange, with the size of §5.4. Drawn by subtraction; dimensioned in shop drawings.

### 6.3 End cuts

`parts3d::trims` stops a member at the support face plus the clearance. It keeps doing so;
skewed beams get a cut parallel to the support face instead of square to their axis (today
they end square and leave a triangular gap or overlap).

## 7. Templates: what each gains

| Template | Holes | Bolts | Welds | Cuts |
|---|---|---|---|---|
| ShearTab | plate and beam web | head on the support side, washer under the nut | plate to support, both sides | top/bottom cope when framing into a beam |
| ClipAngle | both legs, beam web, support | through the web in double shear; outstanding legs into the support | — | cope as above |
| EndPlate | plate and support flange (or web) | gauge from §5.1 | beam to plate, both sides (fillet) or CJP flanges (moment end plates, later) | cope when framing into a beam |
| SeatAngle | vertical leg and support; horizontal leg and beam flange (erection bolts, optional) | two through the seat into the beam flange, new optional group | — | — |
| BoltedSplice | cover plates, inner plates, web plates, both beam ends | head outside | — | gap as today |
| WeldedSplice | — | — | CJP with prep (single bevel 45° on the flanges, double bevel on the web) | weld access holes; Z cut when `stagger` |
| GussetPlate | gusset and brace | — | gusset to joint, both sides | brace end cut |
| BasePlate | plate (oversized holes by default, as anchor rods are cast with tolerance) | anchor rods with plate washers (as today) and a lock nut | column to plate, around the profile | — |
| AnchorPlate | plate | anchors | studs welded | — |
| RodEnd | lug | pin | lug to support | — |

## 8. Display

- **Level of detail**: `schematic` keeps today's drawing (fast, for big models and the
  analysis view); `detailed` draws holes, washers, real lengths, wedges and cuts. It is a
  display setting saved with the project, switchable from the View tab; thumbnails of the
  components panel are always detailed.
- **Instancing**: bolts, nuts and washers are drawn as instances of one mesh per size; holes
  in plates are part of the plate's mesh; member cuts are cached per member and recomputed
  when the member or one of its connections changes.
- **Budget**: a model with 5 000 bolts must rebuild its connection solids in under 1 s on the
  reference machine, and the first frame after opening must not wait for member cuts (they
  arrive as the background job finishes, members drawn uncut meanwhile).
- **Selection**: clicking a bolt selects its connection, as clicking any connection piece does
  today; the properties show the bolt assembly ("A325 3/4" × 2 1/4", 1 washer, 1 nut").

## 9. Bill of materials, drawings and exports

- **Bolts** (`bom::BoltLine`) gain `length`, `nuts`, `washers` (and `bevelled_washers`,
  `lock_nuts`), grouped by (standard, d, length): "A325 3/4" × 2 1/4" — 48 bolts, 48 heavy hex
  nuts, 48 washers".
- **Welds**: a new `WeldLine` (type, size, shop/site, total length, deposited mass with
  ρ = 7850 kg/m³ and the section: leg²/2 for fillets, the groove area plus the cap for groove
  welds), so that the
  user can estimate electrode and labour.
- **Drawings** (`drawings.rs`): holes at their real size and type (slots drawn), bolt marks
  with length, weld symbols (arrow, size, length-pitch, all-round circle, field flag) per AWS
  A2.4 / ISO 2553 as the region uses, cope and access-hole dimensions on the member elevation.
- **IFC**: bolts as `IfcMechanicalFastener` (`BOLT`, `NominalDiameter`, `NominalLength`,
  standard in a property set, nuts and washers counted in it), welds as `IfcFastener`
  (`WELD`) with a property set (type, size, length, site), holes as `IfcVoidingFeature`
  (`HOLE`, or `SLOT`) and copes as `IfcVoidingFeature` (`CUTOUT`) on the member.

## 10. Checks

The checks already use the code's hole size; with this RFC they read the same function. New
or extended checks, each behind its own clause reference, as a separate change:

- edge and end distances measured to slotted and oversized holes along the slot;
- bolts in oversized or long-slotted holes treated as the code says (slip critical required
  for long slots perpendicular to the load in some codes);
- threads excluded (`X`): the thread must not reach the shear planes (§3.2);
- coped beams: block shear on the reduced section and local web buckling at the cope;
- one-sided fillets: half the weld area, and a warning when one-sided welds take bending
  about their line.

## 11. Commands, CLI and MCP

- No new command for connections: `create_connection` and `update_connection` accept the new
  optional fields; `list_catalog` lists bolt sizes, lengths, the detailing tables and hole
  types.
- `set_detailing_settings` (§1). CLI: `stcad detailing`. MCP: the settings in the model summary
  and in `list_catalog`.
- `stcad bom` prints bolt lengths and weld totals; `stcad check` reports the new checks.

## 12. Phases

1. **Holes and hole sizes** (implemented). `steel_domain::holes::{size, HoleType, HoleCode}`,
   `Workspace::holes`, `BoltGroup::hole`; plates as extrusions with holes
   (`solids::parts::plate_with_holes`); members drilled straight through the plane faces the
   bolts cross (`solids::parts::drill`, no boolean), with the BSP CSG on the end stretches
   only when a hole cannot be drilled so (over a face's edge, a slanted face); drawings and
   checks use the same size. Differences from the plan above: the table is in code, not yet
   in a `detailing` catalog file (that comes with phase 3, and with it user overrides); when
   the CSG gives up the member is drawn uncut, without the dark disc; the layout rule that
   places bolts and sizes plates (`1.5·(d + 2 mm)` edges, `HOLE_CLEARANCE`) is unchanged until
   the detailing tables replace it. The checks changed where the old clearance was not the
   code's: metric bolts under AISC 360 (Table J3.3M), 1" and larger inch bolts, and the
   M12/M14 and ≥ M27 sizes of EN 1090-2.
2. **Bolt assemblies** (implemented). `steel_domain::fasteners::{assembly, Assembly,
   BoltCondition, BoltSide, Washers, Lengths}`; `BoltSpec` gains `condition`, `washers`,
   `bevelled`, `lock_nut`, `length`, `BoltGroup` gains `head`; bolts are drawn from the plies'
   faces (the support's flange or web from its section) with washers, nuts and the commercial
   length; the bill of materials groups bolts by length with nuts and washers; threads excluded
   change the shear resistance. Differences: the size tables are built into
   `steel_domain::fasteners` (`[[bolt.size]]` rows in a series file override them, none of the
   bundled files carries any); `washers` is one word (`"nut"`, `"head"`, `"both"`, `"none"`), not
   a list; without `lengths` a series takes the commercial lengths of each diameter's system, so
   one standard sold in both systems gets both; bolts are not instanced by the renderer yet (the
   4 224-bolt model builds its solids in about 0.55 s without it); the template defaults for the
   head side are those of today's drawing (the head on the plate side), changed only by `head`.
3. **Bolt system and detailing tables** (implemented). `core_bim::DetailingSettings` in the
   model (format 12), `set_detailing_settings`, `stcad detailing`, the model summary;
   `steel_domain::detailing` with the `detailing` catalog kind (`catalogs/detailing-inch.toml`,
   `detailing-metric.toml`): sizes per diameter, angle gauges, clearances; rows by depth;
   `app_api::components::Detailing` gives the panel's defaults; View › Detailed connections
   switches the level of detail. Differences: the settings have no default hole type (holes
   stay standard unless a bolt group says otherwise) and the hole table stays in code (not
   overridable from a file); the rows-by-depth rule takes the root radius as `tf` (the panel's
   sizes do not carry `r`); the detailed/schematic switch is a project setting, not a
   per-view one, and schematic keeps the bolts' washers and lengths (it only drops the holes
   and member cuts); angle gauges are in the table but the clip angle's bolt line still sat at
   55 % of the leg until phase 5.
4. **Welds** (implemented). `steel_domain::welds::{Weld, WeldSides, Intermittent, GroovePrep,
   GrooveShape}`; fillets drawn as wedges (`parts3d::fillets`), groove welds as the filled
   groove (`parts3d::groove`), site welds in `colors::SITE_WELD`; `bom::WeldLine`; weld symbols
   in shop drawings (`drawings::weld_symbol`, AWS A2.4 where the hole table is NBR 8800's or
   AISC's, ISO 2553 where it is EN 1090's); the checks read `Weld::effective_area`.
   Differences: the prepared parts' ends are not cut to the groove (the weld is drawn over
   them), there is no `Shape::Wedge` (a wedge is a hexahedron with one corner repeated at each
   end, which `model_solids` already drops); welds drawn without a template parameter (the
   column to a base or anchor plate) take a 5 mm (4 mm) throat; all-round welds close the two
   ends of the welded part, not its whole outline; complete penetration welds are not checked
   (they are as strong as the part, as before).
5. **Copes and cuts** (implemented). `steel_domain::cuts::{cope_sizes, access_hole, Copes,
   CopeSpec, CopeKind}`, the connection's `cope`; `parts3d::{Cut, CutKind}` in the
   connection's parts, cut out of the member solids by the BSP CSG with the holes
   (`model_solids::hole_spans`); the member's end at the supporting web when it is coped;
   cope outlines and sizes on the member's shop drawing; angle gauges from the detailing
   table. Differences: copes are made only for shear tabs, double angles and end plates into
   the web of a horizontal I-shaped support (a column's web or a sloping support gets none);
   the clearances and rounding come from the metric table whatever the bolt system; copes are
   square-cornered (no radius at the re-entrant corner) and access holes are boxes (no
   rounded end); the shear tab is not reshaped for a skewed beam (only the beam's end is cut
   parallel to the support); the coped section is not yet checked (phase 6).
6. **Exports and checks** (implemented). `export::ifc` writes each connection as an
   `IfcElementAssembly` of `IfcPlate`s, `IfcMechanicalFastener`s and `IfcFastener`s, and its
   holes and cuts as `IfcVoidingFeature`s voiding the members; `connection_checks` measures
   bearing to the hole's edge along a slot (`BoltHoles`, `Family::bearing_in`), applies the
   hole rules (`check.hole_type`), checks threads excluded (`check.bolt_threads_excluded`)
   and coped ends (`coped_beam`: `check.cope_flexure`, `check.cope_block_shear`, called by
   the session with the copes of `parts3d::copes`). Differences: connection plates are
   exported as faceted boxes without their holes (the holes void only the members); welds
   are their wedge and groove solids, with no IFC weld symbol; anchor rods are not exported
   yet; the hole rules and the slot-aware bearing apply to shear tabs, double angles and end
   plates (the other templates keep the standard hole); the thread check covers the web
   bolts of shear tabs and double angles (the support's ply of the others is not known to
   the checks); the coped beam checks follow the AISC Manual (Part 9) in every code, with the
   moment taken at the support face (`V·c`); the one-sided fillet warning is the note the
   weld check already carries. NC/DSTV output of plates and members becomes possible and
   gets its own RFC.

Each phase keeps old files opening with the same check results and adds tests:

- unit: hole sizes per code and type; bolt lengths for grips at, just below and just above a
  length step; rows by depth for the W series; cope sizes for a W310 into a W530 and into a
  W310 at the same top;
- geometry: volume of a plate with holes = gross − holes; a cut member's volume drops by the
  cope; a fillet wedge's volume = a²·l/2 (with a the leg);
- regression: every connection of the benchmark models keeps its check results;
- performance: the 5 000-bolt budget of §8, run in CI on the reference model.

## Alternatives considered

- **Keep the schematic drawing and add a "fabrication report".** Cheaper, but the 3D view is
  what users judge and what they show; and the numbers would still come from nowhere in the
  model.
- **A general B-rep kernel for all cutting.** Robust booleans and fillets, but a large
  dependency for prisms and cylinders, and the project prefers in-house geometry where the
  shapes are this simple. Extrusions with holes avoid booleans for plates entirely, and the
  BSP CSG already handles the member cuts within a budget.
- **Store holes and cuts as elements.** Explicit, but every edit of a connection would have to
  move them, and agents would have to keep them consistent. Derived geometry from the
  connection's parameters keeps one source of truth.
- **One bolt system per workspace.** Simpler, but wrong for Brazil, where the same engineer
  details a shed in inches and an industrial pipe rack in metric.

## Open questions

1. The values of §2.2, §3.1 (sizes), §5 and the commercial lengths are nominal and must be
   checked against the standards (ASME B18.2.6 and ASTM F3125/A563/F436 for inch, ISO 4014,
   4032 and 7089 and EN 14399 for metric, NBR 8800 for holes and distances) before their files
   are marked "official".
2. Should `inch` stay the Brazilian default, or should new projects ask (civil or industrial)
   when they are created, as the Home templates could do?
3. Which drawing convention for weld symbols in Brazil: AWS A2.4 (common in steel shops that
   follow American practice) or ISO 2553?
4. Should the level of detail switch by distance (detailed near the camera, schematic far),
   instead of a project setting?
