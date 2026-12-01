# RFC 0008: General load model

- Status: accepted (discussed in #25)
- Date: 2026-11-30
- Touches: `core_bim::{MemberLoad, LoadDirection, Model, Entity, EntityKey, MemberProperties}`
  and the new `ImposedDisplacement` and `PanelLoad` (contract change), the `.stcad` format
  (version 11), `app_api::{Command, session, report}`, `analysis_engine::{LoadSet,
  collect_loads, frame3d, grillage, SimpleSpanSolver}`, the steel and concrete materials,
  `i18n::Quantity`, the CLI, the MCP tools and the desktop load dialog

## Summary

Loads are organised in three families — **nodal**, **member** and **panel** — offering the
same kinds where they make sense: concentrated forces and moments, uniform and linearly varying
loads, temperature and imposed displacements, in global or local axes. Today a load is a
uniform line load over a whole member (gravity, X or Y), a force and moment at a joint, or one
pressure per slab and case (`slab.loads`); all of that keeps its meaning and the new fields are
optional.

```json
{"op": "add_member_load", "element": "V1", "case": "Q", "kind": "point", "q": 20000, "a": 2.5}
{"op": "add_member_load", "element": "V1", "case": "G", "kind": "trapezoidal", "q": 0, "q2": 8000, "b": 3}
{"op": "add_member_load", "element": "V1", "case": "Q", "kind": "moment", "q": 15000, "a": 2, "direction": "local_z"}
{"op": "add_member_load", "element": "R1", "case": "Q", "q": 1200, "projected": true}
{"op": "add_member_load", "element": "V1", "case": "T", "kind": "temperature", "dt": 15, "dt_y": -10}
{"op": "add_imposed_displacement", "position": [6, 0, 0], "case": "R", "translation": [0, 0, -0.01]}
{"op": "add_panel_load", "element": "L1", "case": "Q", "kind": "point", "q": 10000, "points": [[2.5, 2]]}
{"op": "add_panel_load", "element": "PAR1", "case": "H", "kind": "hydrostatic", "gamma": 10000, "z0": 3}
```

It lands in three phases, each complete on every surface (commands, CLI, MCP, desktop, report,
translations, benchmarks): (1) member loads, (2) temperature and imposed displacements,
(3) panel loads.

## Motivation

Ordinary models need loads that cannot be given today, and the workarounds change the geometry
and lose the load's meaning:

- **Concentrated loads on beams** (an unmodelled secondary beam, a hanger, equipment) need a
  joint: the beam is split, or a nodal load is put at a joint made for it.
- **Partial, triangular and trapezoidal loads**: a wall on part of a beam; the reactions of
  two-way slabs on their beams by areas of influence, as TQS and CYPE users do; soil on columns.
- **Sloped members**: roof live load and snow per horizontal projection, wind normal to the roof.
- **Indirect actions**: NBR 6118 lists uniform and non-uniform temperature changes (11.4.2) and
  support displacements (11.3.3); long buildings, roofs, steel portals and foundations with
  differential settlements need them.
- **Panels**: equipment and partitions on slabs, water in reservoirs and soil against walls.

## Semantics

Every record belongs to one load case and is combined with its factors, as today. Values are
SI (N, N/m, Pa, N·m, m, rad, K) and signed: a negative value acts against the direction named.
Loads are edited by deleting and adding them; `delete_load` takes the id of a record of any
family, and deleting a member, slab or wall deletes its loads.

### Member loads

`MemberLoad` keeps `element`, `case`, `q` and `direction` and gains optional fields; without
them a record is today's uniform load over the whole member.

| `kind` | Fields | Load |
|---|---|---|
| `uniform` (default) | `q` (N/m) | over the whole member (today's) |
| `point` | `q` (N), `a` | force at distance `a` |
| `moment` | `q` (N·m), `a` | moment at `a`; `direction` is its axis |
| `trapezoidal` | `q` (N/m) at `a`, `q2` at `b` | linear from `a` (default 0) to `b` (default the length); `q2` defaults to `q`, so a partial uniform load is `{"kind": "trapezoidal", "q": 5000, "a": 1, "b": 4}` |
| `temperature` | `dt`, `dt_y`, `dt_z` (K) | see [Temperature](#temperature) |

`a` and `b` are metres along the member from its **i end**: the axis start for beams and braces,
the lower end for columns and walls — the origin of the result stations (`Station::x`) and of
the end releases in the analysis. They must lie on the member, with `a < b`. If the member is
later shortened, validation warns about loads outside it and the analysis drops the part
outside with a warning.

**Direction** — the direction of a force, or the axis of a moment (right-hand rule):

| `direction` | Forces | Moment axis |
|---|---|---|
| `gravity` (default) | global −Z, positive downward (today's) | refused |
| `x`, `y` | global +X, +Y (today's) | global X, Y |
| `z` | global +Z | global Z |
| `local_x` | along the member, i → j | torsion |
| `local_y` | the section's depth direction | weak-axis bending |
| `local_z` | z = x × y | strong-axis bending |

The local axes are `frame3d`'s: x from i to j; y the section's depth direction — the projection
of global Z for beams and braces, global Y for columns and walls — turned by `rotation`;
z = x × y. A wall's y runs along its base line from start to end, so its z is the wall's normal.

**Projected.** `projected: true` gives a global distributed load per unit length of the member's
projection on the plane normal to the load (for gravity, per horizontal length): the intensity
on the member is `q·|x × d|`, x its axis and d the load direction, so a rafter at θ gets
`q·cos θ`. Only for `uniform` and `trapezoidal` with a global direction; `a` and `b` are still
measured along the member.

**Analysis pieces.** The member stays one element; the frame solver splits it where others frame
into it (pieces with a start `x0` and a length `l`). A load maps onto the pieces as follows:

- a distributed load is clipped to each piece it covers, with the intensity interpolated at the
  clip points, so each piece gets its own trapezoid;
- a point force or moment within the model tolerance (0.1 mm) of an **interior** split node is
  applied to that node, once, in global components — the pieces are continuous there;
- elsewhere it goes to the piece that contains it, the member's ends included, where it acts on
  the member's side of an end release (through the piece's fixed-end forces);
- temperature applies to every piece.

### Temperature

| Field | Meaning | Free member | Fully restrained member |
|---|---|---|---|
| `dt` | uniform change, positive warming | strain α·dt | N = E·A·α·dt, compression when warming |
| `dt_y` | T(+y face) − T(−y face) | curvature α·dt_y/h, h the section depth | Mz = E·Iz·α·dt_y/h |
| `dt_z` | T(+z face) − T(−z face) | curvature α·dt_z/b, b the section width | My = E·Iy·α·dt_z/b |

The gradient is linear over the section's `depth` or `width`. The thermal expansion α comes from
the material, beside its unit weight: `steel_domain::THERMAL_EXPANSION = 1.2e-5 /K` (NBR 8800
4.5.2.9, EN 1993-1-1 3.2.6) and `concrete_domain::THERMAL_EXPANSION = 1.0e-5 /K` (NBR 6118
8.2.3, EN 1992-1-1 3.1.3). `MemberProperties` gains `thermal_expansion` (1/K,
`#[serde(default)]`), filled by the app's `DomainResolver`; with α = 0 a temperature load has no
effect and the analysis warns. The stiffness is the one used for the other loads (no reduction
for cracking or creep of restrained concrete).

Temperature cases are variable actions; under the NBR 8681 module (RFC 0007, #21) they take the
category `temperature`, which selects their γ and ψ. Until then they combine like any variable
case.

### Imposed displacements

A new record of the nodal family, `ImposedDisplacement { id, position, case, translation,
rotation }`: three global translations (m) and three rotations (rad). It moves a support, that
is a column base (the only supports of the analysis, RFC 0004); each non-zero component acts on
one degree of freedom:

| The base's degree of freedom | Effect |
|---|---|
| rigid (fixed, pinned translations, `null` springs) | the support moves by the value |
| spring (k > 0) | the ground end of the spring moves by δ; the spring force is k·(u − δ) |
| free (pinned rotations, a spring of 0) | ignored, with a warning |
| not a column base | ignored, with a warning (and a validation warning) |

Records at one base in one case add up. Support displacements are permanent indirect actions;
under RFC 0007 their case takes the category `indirect` (NBR 8681 Table 3).

`NodalLoad` is unchanged. A force or moment at a point of a member that is not a joint is a
member `point` or `moment` load, and the warning about a nodal load off the joints says so.

### Panel loads

A new record on a **slab** (analysed by the grillage) or a **wall** (RFC 0006): `PanelLoad {id,
element, case, kind, direction, q, q2, points, gamma, z0, dt, dt_t}`. `points` are **panel
coordinates**, absolute and in metres: `[x, y]` in plan for a slab (like its outline), `[s, z]`
for a wall, `s` along its base line from its start and `z` the elevation. They do not follow
level edits; validation warns about a load left outside its panel.

| `kind` | `points` | Values | Load |
|---|---|---|---|
| `point` | one | `q` (N) | concentrated force |
| `line` | two | `q` (N/m) at the first, `q2` (default `q`) at the second | along the segment |
| `pressure` | polygon, or none for the whole panel | `q` (Pa) | uniform |
| `hydrostatic` | polygon, or none | `q` = p0 (Pa), `gamma` (N/m³), `z0` (m) | p = p0 + γ·(z0 − z) below z0, 0 above: water, or soil with γ·K and p0 = K·surcharge |
| `temperature` | none | `dt`, `dt_t` (K) | uniform change; gradient through the thickness |

**Direction.** `normal` (default) is downward for a slab, pressing on its top face as
`slab.loads` does, and the wall's local z for a wall (to the left of its base line, looking from
start to end); `gravity`, `x`, `y`, `z` are the global directions. A slab takes only loads
normal to it, since the grillage does not model in-plane behaviour, and a `hydrostatic` load on
a slab is the uniform p0 + γ·(z0 − z_slab), so a tank's floor and walls share one water level.
`dt_t` is top minus bottom for a slab, the +z face minus the −z face for a wall.

**Slabs.** The grillage has a node at each grid point inside the slab, owning the rectangle
halfway to its neighbours; today a pressure is pressure × that tributary area at each node.

- Grid lines snap to point loads and to the ends of line loads, as they snap to columns, so most
  concentrated loads fall on a node. Otherwise the load is shared among the corners of its grid
  cell with bilinear weights, which keep the force and its moments; a corner outside the slab
  hands its share to the nearest node inside, as tributary areas already do.
- A line load is cut at the grid lines it crosses and each part applied at two Gauss points,
  exact in force and position for a linear intensity.
- A pressure loads each node with the part of its tributary cell inside the polygon
  (`clipped_area`); without a polygon this is exactly today's `slab.loads` lumping.
- Temperature: every strip gets `dt` and `dt_y = dt_t` over the thickness (a strip's y is
  vertical). Strips have no Poisson coupling, so thermal moments are those of independent strips.

**Walls.** A wall is analysed as a column at its centre line (`s = L/2`), so a panel load
becomes member loads on that column, moved to the centre line with the moment of its offset
`e = s − L/2`: a normal force F adds a torsion F·e, a vertical one an in-plane moment F·e.

- `point` → a member `point` load at `a = z − z_base`, plus the offset `moment`;
- `line` → a `trapezoidal` load over the segment's height (a horizontal segment becomes a point
  load at its resultant), plus the offset moment at the resultant;
- `pressure`, `hydrostatic` → the line load p(z)·w(z), w the polygon's width at z, as
  `trapezoidal` pieces between the polygon's vertex elevations and z0, each split in four (exact
  for a constant width, such as the whole wall), plus each piece's offset moment;
- `temperature` → member temperature with `dt` and `dt_z = dt_t` over the thickness.

The column spans vertically between the floors and the foundation; plate action across the wall
(between returns, as in a tank) waits for the shell element of the roadmap.

**`slab.loads` keeps working** as the whole-slab pressure per case, the same as a `pressure`
without a polygon; the slab's properties keep editing it. **`projected`** is reserved for sloped
panels, which do not exist yet.

### Validation

Planning rejects, with the expected shape in the message: fields that do not belong to the kind
(`a` on `uniform`, `q` on `temperature`); `point` or `moment` without `a`; positions off the
member or `a ≥ b`; `gravity` as a moment axis; `projected` with a local direction or a
concentrated kind; temperatures and imposed displacements that are all zero; non-finite values;
panel loads on other elements than slabs and walls, with the wrong number of points, outside the
panel, with a polygon without area, in-plane on a slab, or `hydrostatic` without `z0`.
`Model::validate` adds the warnings `issue.load_outside_member`, `issue.imposed_off_support` and
`issue.panel_load_outside`, and reports missing elements and unknown cases of the new records
as it does for today's.

## Format and compatibility

- `.stcad` **format 11** (format 10 is taken by RFC 0007 phase 1), one bump for the whole RFC: "general loads (RFC 0008): member load
  kinds, imposed displacements and panel loads, which older builds would drop or cannot read".
  Phase 1 lands every core type of the RFC (the member load fields and kinds, both new records,
  the `Model::imposed_displacements` and `Model::panel_loads` maps, the `Entity` and `EntityKey`
  variants), so that no build of format 11 drops records a later phase creates.
- New fields are `#[serde(default)]` and skipped when default, so today's loads are written as
  before. Files of format ≤ 9 open unchanged and give the same results: whole-length uniform
  loads keep their path through the solver.
- `Command`: `add_member_load` gains optional fields (`q` too, for temperature);
  `add_imposed_displacement` and `add_panel_load` are new; `delete_load` covers every family.
  Every valid command keeps its meaning.
- **CLI caveat**: `stcad load add --dir z` means gravity today, `z` in JSON now means +Z. The CLI
  keeps `z` as gravity for force loads for one minor release with a deprecation note, then
  follows JSON; meanwhile an upward load is `gravity` with a negative value, and `z` as a moment
  axis (no older meaning) works at once.
- Undo, journals, `stcad merge` and proposals treat the new records like any entity.

## Solver changes

**`LoadSet`** keeps `line` (whole-length uniform loads in global directions, not projected;
self-weight included) and `nodal`, and gains `member` (the other member loads), `thermal` and
`imposed`. `collect_loads` turns panel loads into those (nodal forces on slabs, member and
thermal entries on walls and strips), so solvers never see panels. Loads on members left out of the analysis (`analysis.non_structural`,
an unresolved section) are reported instead of dropped silently.

**Frame solver**, per piece and combination:

- *Fixed-end forces* are the work-equivalent nodal forces of the piece's loads with its shape
  functions (linear axially and in torsion, cubic Hermite in bending), equal to the clamped-end
  reactions of an Euler–Bernoulli element: point forces and moments evaluate the shape functions
  or their slopes; distributed pieces integrate them by three-point Gauss–Legendre, exact for a
  linear load. Whole-length uniform loads keep today's closed form; temperature adds E·A·α·dt and
  the gradient moments; releases condense them as today.
- *Imposed displacements*: each restrained degree of freedom gets the combined value of its
  cases; the right-hand side loses K_fr·u_r element by element and springs add k·δ; end forces,
  stations and joint results use the imposed values instead of zero.
- *Stations* add the loads on `[0, x]` to the internal forces and the clamped-span deflection of
  each load to the displacement. Besides the nine even ones, a piece gets a station on each side
  of a point force or moment and at each end of a distributed load, so peaks and jumps are exact
  in `m_pos`, `m_neg` and the diagrams.

**Simple-span solver** (didactic) supports on beams the vertical components of `uniform`,
`point` and `trapezoidal` loads (gravity, `z`, projected) and moments about the horizontal axis
across the beam: reactions by statics, forces at stations, deflection by integrating M/EI.
Columns carry vertical forces down, a point load adding to N below it. It warns, once per kind,
that it ignores other components, moments on columns, temperature, imposed displacements and
panel loads.

**Grillage.** `SlabGrid` keeps its grid lines and outline, to place loads in cells, and the grid
snaps to the slab's point loads and line ends of every case. Panel loads on a slab whose grid
could not be built are reported.

## Results and report

- `MemberResult` keeps its shape, with stations under the loads; base joint results show the
  imposed displacements; deflections stay relative to the chord, so a settled support's rigid
  movement is not counted as deflection.
- Warnings name every load ignored: nodal off the joints, imposed off a support or on a free
  degree of freedom, outside its member or panel, temperature without α, and what the
  simple-span solver does not take.
- The HTML report gets a **Loads** section: per case (nature, and category under RFC 0007), each
  record in words — "V1 · point 20.0 kN at 2.50 m · gravity", "P3 base · settlement 10.0 mm" —
  and the slabs' `slab.loads`. The model fingerprint already covers loads.
- The model summary (`stcad info`, MCP `get_model_summary`) counts each family.
- `i18n::Quantity` gains `Pressure`, `UnitWeight`, `TemperatureDifference` (K; °F in imperial)
  and `Rotation` (mrad).

## Out of scope

- Moving loads, dynamic loads, non-linear supports (uplift, gaps, friction).
- Load generation (NBR 6123 wind, occupancy live loads, pattern loading), prestress, and
  shrinkage or creep as actions of their own (a uniform `dt` is the usual stand-in).
- Plate behaviour of panels (two-way walls, slabs outside the grillage, sloped panels) and
  supports away from column bases.
- Distributed moments on members; positions relative to the member's length.
- Loads on plates and foundations; loads in IFC export.

## Alternatives considered

- **One entity per kind** (`PointLoad`, `TrapezoidalLoad`…): each would need its own commands,
  cascades, listings and journal variants; one `MemberLoad` with a `kind` keeps today's records
  and code paths.
- **A tagged enum per kind** in JSON (`{"kind": {"point": {"a": 2}}}`): it breaks today's
  `add_member_load` and makes noisier RON diffs; flat optional fields are checked in planning and
  documented in the generated schema.
- **Splitting the member at point loads** (an extra analysis node): no fixed-end forces needed,
  but joints the user did not model show in the results and add degrees of freedom; fixed-end
  forces are exact, and stations at the loads give the peaks.
- **Growing `slab.loads`** instead of a panel record: an extension has no ids to list, delete or
  cascade loads one by one, and walls have none; it stays as the whole-slab shorthand.
- **Temperature or imposed displacements elsewhere**: temperature is a load on a member like the
  others, so it is a kind; a settlement belongs to a load case with its factors, so it is a load
  record and not part of `analysis.support`.

## Verification

Benchmarks with closed-form references: JSON models in `benchmarks/` where the model can express
them, unit tests where supports must be exact. The analysis has supports only at column bases,
so a JSON fixed-fixed beam is benchmark 02's portal with very stiff columns (1 % tolerance), and
a simply supported one a beam with released ends on two columns (exact in bending).

Phase 1, member loads:

1. Simply supported, point load P at a (b = L − a): M = P·a·b/L, end shears P·b/L and P·a/L,
   deflection under the load P·a²·b²/(3EIL); both solvers.
2. Simply supported, moment M0 at a: reactions ±M0/L, moment jumping from −M0·a/L to M0·b/L.
3. Simply supported, q over the left half: reactions 3qL/8 and qL/8, Mmax = 9qL²/128 at 3L/8.
4. Simply supported, triangle 0 → q: Mmax = qL²/(9√3) at L/√3 from the zero end.
5. Fixed-fixed end moments: point load, P·a·b²/L² and P·a²·b/L²; trapezoid q1 → q2 over the
   span, L²·(3q1 + 2q2)/60 and L²·(2q1 + 3q2)/60 (a triangle: qL²/30 and qL²/20); moment M0 at
   a, M0·b·(2a − b)/L² and M0·a·(2b − a)/L².
6. Sloped rafter with released ends, span Lh, length L: projected gravity w gives w·Lh²/8,
   gravity q per member length q·L·Lh/8, and q along `local_y` q·L²/8.
7. A beam split at midspan by a beam framing into it: a point load at the split node gives the
   results of a nodal load there; a partial load across the split those of its two parts.
8. Cantilever column, horizontal force P at a: base moment P·a; a `local_x` moment T: base
   torsion T.

Phase 2, temperature and imposed displacements:

9. Cantilever column, uniform ΔT: top displacement α·ΔT·h, no forces.
10. Fixed-fixed beam, uniform ΔT: N = E·A·α·ΔT, compression when warming.
11. Gradient ΔT across the depth h: fixed-fixed, constant M = E·I·α·ΔT/h and no deflection;
    cantilever, tip deflection α·ΔT·L²/(2h) and no forces; propped cantilever, 3·E·I·α·ΔT/(2h)
    at the fixed end.
12. Fixed-fixed beam, settlement δ of one support: M = 6EIδ/L², V = 12EIδ/L³; with the far end
    released, M = 3EIδ/L².
13. Fixed-fixed beam, rotation θ imposed at one end: 4EIθ/L there, 2EIθ/L at the other (unit
    test).
14. Cantilever column, base rotation θ about Y: top displacement θ·h, no forces.
15. Benchmark 02's portal with one base on a vertical spring kz (RFC 0004) and a ground
    settlement δ: the base moves δ·kz/(kz + 12EI/L³) and the end moments are 6EI/L² times that.

Phase 3, panel loads:

16. Square slab on four corner columns, point load P at its centre: N = P/4 in each column.
17. Lumped nodal forces of point, line and polygon loads anywhere on a slab add up to the load's
    resultant and its moments (unit tests).
18. A whole-slab `pressure` gives `slab.loads`' nodal forces node by node; a `hydrostatic` load
    on a slab equals the pressure p0 + γ·(z0 − z_slab) (unit tests).
19. Cantilever wall of height H and length B retaining water to its top: base shear γ·H²·B/2,
    base moment γ·H³·B/6; a surcharge p0 adds p0·H·B and p0·H²·B/2.
20. Wall, normal point load P at offset e from its centre: base torsion P·e; a vertical load at
    e: in-plane base moment P·e.
21. Temperature of a slab and a wall reaches every strip and the wall's column with the gradient
    over the thickness (unit tests).

## Phases

Each phase is one PR or a few, complete on every surface, with its benchmarks from
[Verification](#verification) and every new key in every locale (`stcad i18n check`).

**Phase 1 — member loads, and the format.**

- Core: every type and field of the RFC, the validation warnings, format 11.
- Commands: `add_member_load` with `point`, `moment`, `trapezoidal`, the new directions and
  `projected` (`temperature` refused until phase 2); `delete_load` over every family.
- Analysis: `LoadSet::member`, fixed-end forces and stations per piece, the split-node rule, the
  simple-span solver; `frame3d`'s local axes made public (`analysis_engine::member_axes`).
- CLI: `stcad load add <f> --element V1 --case Q --kind point --q 20 --a 2.5 [--b] [--q2]
  [--dir gravity|x|y|z|local-x|local-y|local-z] [--projected]` (kN, kN/m, kN·m) and
  `stcad load ls <f> [--element] [--case] [--json]`.
- MCP: the new kinds in `propose_changes`' examples; a read-only tool `list_loads {element?,
  case?}` and a resource `structurecraft://model/loads`, so agents can find loads to delete.
- Desktop: the load dialog's kinds with their fields, the new directions and projected; moments
  in nodal loads (the dialog sends none today); the properties panel lists loads by kind (it
  sums `q` per case today, which would add forces to line loads); the viewport resolves local
  directions with the member's axes.
- Report: the Loads section. Benchmarks 1–8.

**Phase 2 — temperature and imposed displacements.**

- Materials: `MemberProperties::thermal_expansion`, α of steel and concrete, the resolver.
- Commands: `temperature` in `add_member_load`; `add_imposed_displacement`.
- Analysis: thermal fixed-end forces, imposed displacements, springs with a moving ground end.
- CLI: `stcad load temp <f> --element V1 --case T --dt 15 [--dt-y] [--dt-z]` (K) and
  `stcad load settle <f> --at 6,0,0 --case R [--ux --uy --uz]` (mm) `[--rx --ry --rz]` (mrad).
- MCP: examples. Desktop: the temperature kind; imposed displacements picked at a column base.
- Report: both in the Loads section; the `TemperatureDifference` and `Rotation` units.
  Benchmarks 9–15.

**Phase 3 — panel loads.**

- Commands: `add_panel_load` on slabs and walls, every kind.
- Analysis: grid snapping and lumping on the grillage, the walls' column mapping, temperature.
- CLI: `stcad load panel <f> --element L1 --case Q --kind point --at 2.5,2 --q 10` (kN, kN/m,
  kPa; `--polygon "x,y x,y …"`, `--gamma` in kN/m³, `--z0` in m).
- MCP: examples. Desktop: slabs and walls as load targets, points picked on the panel or typed.
- Report: panel loads; the `Pressure` and `UnitWeight` units. Benchmarks 16–21.

The dialogs' layout and how each kind is drawn in the viewport and the 2D views are left to the
desktop work of each phase.
