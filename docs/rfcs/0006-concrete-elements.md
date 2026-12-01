# RFC 0006: Concrete foundation and wall elements

- Status: accepted (implemented)
- Date: 2026-11-30
- Touches: `core_bim::{MemberKind, ElementKind}` (contract change), the `.stcad` format
  (version 9), `app_api::{Command, session, model_solids, bom, drawings, export}`,
  `analysis_engine::derive`, `design_codes::DesignCode`, `concrete_domain::{wall,
  strip_footing, pile_cap}`, the CLI, MCP and the desktop app's Concrete tab

## Summary

The concrete discipline has the elements of a system before it has components: beams,
columns, slabs and isolated footings exist; **structural walls**, **strip footings**,
**piles** and **pile caps** are added here. They are placed like beams and columns (ribbon,
CLI, MCP), drawn in 3D and plan, listed in the bill of materials, exported to IFC and checked
in the four concrete codes (NBR 6118, ACI 318, EN 1992, IS 456).

```json
{"op": "create_wall", "start": [0, 0], "end": [4, 0], "thickness": 0.20,
 "base": 0.0, "top": 3.0, "material": "C30", "name": "PAR1"}
{"op": "create_strip_footing", "start": [-0.5, 0], "end": [4.5, 0], "z": 0.0,
 "b": 0.80, "h": 0.40, "material": "C30", "soil_pressure": 200000, "name": "SC1"}
{"op": "create_pile_cap", "column": "P1", "b": 1.60, "l": 0.60, "h": 0.70,
 "pile_diameter": 0.40, "pile_length": 12, "piles": [[-0.5, 0], [0.5, 0]],
 "pile_capacity": 600000, "material": "C30", "name": "B1"}
```

## Elements

| Element | Core | Placed by | Analysis |
|---|---|---|---|
| Structural wall | `MemberKind::Wall`: a vertical member whose section is `Rectangular {b: thickness, h: length}`, turned to the wall's direction | its base line (two points in plan), base and top | an equivalent column at its centre line (NBR 6118 15.9 *pilar-parede*) |
| Strip footing | `ElementKind::StripFooting {axis, b, h}`: `axis` is the top centre line, `b` the width, `h` the height | two points and the level of its top | none (foundation): reacts the walls and columns standing on its axis |
| Pile cap | `ElementKind::PileCap {position, b, l, h}`: top centre under a column, B along X, L along Y | a column (like an isolated footing) | none: reacts the column on it |
| Pile | `ElementKind::Pile {position, diameter, length}`: head centre, vertical, downwards | made by `create_pile_cap` (`piles` in cap coordinates), or `create_pile` on its own | none: loaded by its cap |

**Why a wall is a member.** A wall in a building frame is analysed as a wide column; making it a
`MemberKind` gives it the frame analysis, the results, the column checks (compression with
biaxial bending, slenderness, minimum steel) and the reinforcement design for free. What is
wall-specific lives in `concrete_domain::wall`. The frame sees one bar at the wall's centre:
a beam end that meets the wall elsewhere on its top edge is **not** connected, and the
analysis warns about it (rigid arms are future work).

**Why foundations are elements.** Strip footings, pile caps and piles have their own geometry,
IFC classes (`IfcFooting` STRIP_FOOTING and PILE_CAP, `IfcPile`), drawings and quantities.
They do not enter the frame: the bases of the members on them stay fixed (or as set by
RFC 0004) and their reactions load the foundation.

## Design data

Extensions, validated when set:

| Key | On | Value |
|---|---|---|
| `concrete.strip_footing` | strip footing | `{soil_pressure: Pa, bars: {diameter, spacing}?, cover?}` (transverse bars) |
| `concrete.pile_cap` | pile cap | `{bars_x?, bars_y?, cover?}` (ties over the piles) |
| `concrete.pile` | pile | `{capacity: N}`: allowable service load from the geotechnical design |
| `concrete.wall_reinforcement` | wall | `{vertical: {diameter, spacing}, horizontal: {diameter, spacing}, cover}` per face |

## Checks

- **Wall** (all codes): the column checks of the equivalent section, plus minimum thickness
  (NBR 6118 13.2.3: 19 cm, ACI 318 11.3.1.1: max(1/25 of the height, 100 mm), EN 1992 has
  none — national annexes do —, IS 456 32.5: 100 mm), slenderness limit where the code gives
  one (ACI 318 11.5.3 simplified method, IS 456 32.2.3: He/t ≤ 30) and minimum distributed
  steel (NBR 6118 18.5 / 17.3.5.3.1, ACI 318 11.6.1, EN 1992 9.6.2–9.6.3, IS 456 32.5) when
  `concrete.wall_reinforcement` is given. The column checks of the equivalent section use
  `concrete.column_reinforcement` when given and the code minimum otherwise; the distributed
  bars are not credited there.
- **Strip footing**: the loads of the walls and columns standing on its axis (service and
  ultimate) spread over its length (rigid strip, said so in a note): soil pressure under
  service loads with its self weight; transverse flexure per metre at the wall face (or the
  column's) as a cantilever; one-way shear at d from the face. Longitudinal bending between
  columns is not checked (said so).
- **Pile cap** (rigid cap): each pile's load `N/n + Mx·yi/Σy² + My·xi/Σx²` plus the cap's
  weight. On the **piles**: service load ≤ `capacity` (geotechnical) and the ultimate load ≤
  the plain concrete section's strength (reinforcement ignored, said so). On the **cap**:
  strut and tie from the column to each pile (lever arm d, the column load taken at a quarter
  of its width from the centre, as Blévot): the strut angle (NBR 6118 22.7 and Blévot:
  45°–55°; ACI 318 23.2.7: ≥ 25°; EN 1992 and IS 456: ≥ 26.6°, cot θ ≤ 2), the ties in X and Y
  against `bars_x`/`bars_y` and the bearing stress under the column (CCC node: NBR 6118 22.3.2
  0.85·αv2·fcd, ACI 318 23.9 0.75·0.85·f'c, EN 1992 6.5.4 ν'·fcd, IS 456 34.4 0.45·fck).

## Desktop app

The Concrete tab has **Wall** beside Beam and Column: two clicks on a level give the base line,
and the wall rises like a column (from the level below to the clicked one, or the levels the
tool is tied to); its side panel sets the thickness, material and levels. A **Foundations**
group has **Footing**, **Strip footing** and **Pile cap**: they act on the selection (columns,
or walls for a strip footing — or two or more columns in a row), the side panel sets the sizes
(a cap's plan follows its 1–4 piles at three diameters apart) and Apply makes one foundation
under each. The plan view draws foundations at their top level and the piles under a cap as
dashed circles; the tree and properties show the new kinds.

## Format

`.stcad` format 9: older builds cannot read the new kinds. Nothing else changes; files of
format ≤ 8 open unchanged.

## Alternatives considered

- **Wall as its own element kind with shell analysis.** It is the right model for cores and
  shear walls with openings, but needs a shell element in the solver; the equivalent column
  is what most building design in the four codes still does for plain walls and can be
  replaced later without changing the file (the wall's geometry is fully in the member).
- **Pile cap as an isolated footing with piles in its extension.** Less core change, but the
  footing's checks (soil, flexure, punching) do not apply to a cap, IFC distinguishes them and
  piles need to be elements to be drawn, listed and selected.
- **Piles in the frame** (bars with springs along them). A lateral pile analysis needs soil
  springs per layer; the vertical reaction is what the four codes' pile cap design uses.
