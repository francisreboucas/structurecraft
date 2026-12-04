# RFC 0012: Concrete components: stairs and water tanks

- Status: accepted (implemented)
- Date: 2026-12-03
- Touches: `app_api::{components, session, command}`, the desktop app's components panel
  (thumbnails, length fields), `i18n`

## Summary

RFC 0005 reserved the numbers 2000–2999 for the concrete structure and left that discipline
empty "until the concrete elements exist". They exist since RFC 0006, so the panel gains its
first two concrete components, the two assemblies every reinforced concrete building has
besides its frame:

| Item | Number | Group | Builds |
|---|---|---|---|
| `concrete_stair` | 2001 | stairs | a cast-in-place stair, straight or U-shaped with a half landing |
| `water_tank` | 2010 | reservoirs | an elevated water tank: bottom slab, four walls, lid and water |

Both are ordinary components (RFC 0005): one `create_component` expands into ordinary elements
and loads, tagged `component.part`; editing is delete and create under the same mark; deleting
removes the parts and the loads it added. Unlike the steel stair, their parts are **structural**:
they are analysed with the frame and carry their weight and live load into it.

## Concrete stair

```json
{"op": "create_component", "name": "ESC1",
 "spec": {"component": "concrete_stair", "layout": "u_turn",
          "start": [7.1, 6.05, 0], "end": [11.8, 6.05, 3], "landing_beam": ["P8", "P9"]}}
```

- `start` is the foot of the first flight: the middle of its first riser line, at the lower
  floor. `end` gives the run's direction in plan and the upper floor's elevation; for a
  straight stair its plan point is the last riser line, for a U-shaped stair the far edge of
  the landing.
- `layout`: `straight` (one flight) or `u_turn` (two flights side by side with a half landing;
  `side` says where the second flight runs, `left` or `right` of the first, looking up the run;
  `gap` is the well between them, 0.10 m).
- Risers: as many as keep them at or below `max_riser` (0.18 m), an even number in a U-shaped
  stair so that the landing is at half height. The goings fill the run. The stair is refused
  when the riser exceeds 0.19 m, the going is under 0.25 m or the Blondel rule
  0.60 ≤ 2r + g ≤ 0.66 m fails; the message gives the run that fits (NBR 9077 asks
  0.63–0.64 m, 16–18 cm risers and goings of at least 28 cm).
- `width` 1.20 m (NBR 9077's two units of passage), `landing` the landing's depth along the
  run (the width when omitted), `waist` the slab's thickness across its slope (the horizontal
  span over 30, at least 0.10 m).

### Parts

| Part | What | Section | Ends |
|---|---|---|---|
| `ESC1-L1`, `ESC1-L2` | the flights, inclined | `width` × `waist` | pinned on the floor's beam |
| `ESC1-P1`, `ESC1-P2` | each flight's half of the landing | `width` × `waist` | pinned on the landing support |
| `ESC1-VP` | the landing beam, between two columns | 0.15 × 0.40 m | rigid |

Each flight is one strip of slab: a member of the stair's width and the waist's thickness, on
the slab's analytical line from the floor to the landing. A flight and its half landing are
rigidly joined (the slab bends over the landing's edge) and pinned at their supports, the usual
assumption that leaves no torsion in the floor beams.

The supports must exist: the foot and the top must lie on the axis of a beam (or wall), or
inside a slab at their elevation; the landing's edge on `landing_beam`, the two columns between
which the component builds the landing beam at half height, or else on an existing member. A
stair that would hang free is refused with the point that has no support. The landing beam's
ends split the columns (RFC 0005's interior nodes), so its reactions reach them.

### Loads

In case `G` (created if missing): the steps' concrete, γ·r/2 per horizontal metre with
γ = 25 kN/m³, plus `finishes` (1.0 kPa), both per horizontal length (`projected`) on the
flights, `finishes` on the landings. In case `Q`: `live_load`, 3.0 kPa (NBR 6120:2019
Table 10, stairs with public access; 2.5 kPa without). The waist's own weight is the members'
self-weight.

### Checks

The flights and landings carry the extension `concrete.slab_strip`: they are **one-way slab
strips**, not beams. Every concrete code checks them with its slab rules (`slab::check`, the
same as slabs): flexure of the bottom and top bars along the strip per metre of width (the
member's moments divided by its width) and deflection; their bars are slab layers in
`concrete.slab_reinforcement` (X along the strip, Y the distribution bars), which the automatic
design fills like a slab's. Beam rules that do not apply to a slab (stirrups, anchorage at the
fold between a flight and its landing, which is continuous) are not run. Like slabs, they get
no shear check without stirrups yet (NBR 6118 19.4.1 is a follow-up), and their bars are not
in the bending schedule yet. The 10 cm well between the flights is not loaded.

## Water tank

```json
{"op": "create_component", "name": "RES1",
 "spec": {"component": "water_tank", "start": [7, 6, 9], "end": [12, 10, 11]}}
```

- `start` and `end` are opposite corners of the walls' axes; `start`'s elevation is the
  bottom slab's, the lid's is `start`'s plus `height`, or `end`'s when `height` is omitted.
- `wall` 0.20 m (NBR 6118 13.2.3 asks 19 cm of a wall; 14 cm with γn), `base` 0.15 m, `lid` 0.10 m; `base_slab: false` puts the water on the
  existing slab at the bottom's elevation instead of building one; `lid_slab: false` leaves the
  tank open.
- The slabs need a level at their elevation: an existing one, or one the component creates
  (`RES1 bottom`, `RES1 top`) and that stays when the component is deleted.

### Parts and loads

`RES1-F` (bottom slab), `RES1-PA1` to `RES1-PA4` (walls, walked clockwise in plan so that
their local z points out of the tank), `RES1-T` (lid).

The water is case `A` (or `case`), created if missing as a variable action of NBR 8681
category `silo_reservoir`: γ of truncated actions, ψ0 = ψ1 = ψ2 = 1.0. The free surface is
`freeboard` (0.30 m) below the lid: a hydrostatic load (γw = 10 kN/m³) on each wall and the
pressure γw·hw on the bottom. `finishes` (1.0 kPa: waterproofing and screed) in `G` on the
bottom and the lid, and `lid_live_load` (1.0 kPa, roofs without access) in `Q` on the lid.

The walls are RFC 0006 walls: each is analysed as a column at its centre, standing on the
bottom slab and on the beam under it at mid-span, and carrying the lid at its top. Their
weight and the water's reach the frame there, which is conservative for the beams under a
wall that in fact spans as a deep beam between the columns; the beams and columns that touch a
wall away from its centre get the validation warning that says they are not connected to it.
Deep-beam action of tank walls is a follow-up.

Loads the component puts on elements that are not its parts (the water on an existing bottom
slab) are recorded with it, panel loads like member loads, and leave with it.

## Alternatives considered

- **Inclined slab elements.** A flight is a sloping plate; `ElementKind::Slab` is horizontal
  (an outline at a level) and the grillage needs a rectangle in plan. Inclined slabs would touch
  the core type, the grillage, IFC and drawings; a strip member gives the flight's moments and
  reactions, which is what designing a stair needs.
- **The stair outside the analysis, its reactions as loads.** The steel stair does this. A
  concrete stair is cast with the frame and is commonly part of its model; its reactions come
  out right only when the supports deflect with the frame.
- **A required landing beam.** Many stairs land on a wall or a beam already in the model, so
  the beam is built only when two columns are given.
