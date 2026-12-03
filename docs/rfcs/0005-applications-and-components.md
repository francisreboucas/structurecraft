# RFC 0005: Applications and components

- Status: accepted (implemented)
- Date: 2026-11-30
- Touches: `steel_domain::{connection, connection_checks, catalog}`, `app_api::{Command,
  components, parts3d, bom, session}`, `analysis_engine::derive`, the catalog file format
  (`kind = "panel_series"`), MCP `list_catalog`, the desktop app (a new panel)

## Summary

A catalog of ready-made steel details, shown by the desktop app as a visual panel in the manner
of Tekla's *Applications & components*: beam splices, beam-to-column connections, base plates
and anchorage, bracing, tension rods, cladding, stairs and guardrails. An item either is a
**connection** (a preset of a connection template) or builds a **component**: an assembly of
ordinary parts made by one command.

No core type changes. The file format is unchanged: new templates are new `params` of
`ElementKind::Connection`, and components are ordinary elements tagged by an extension.

## Organization

The panel has two levels: the **discipline**, then its **groups**.

| Discipline | Groups | Numbers |
|---|---|---|
| Steel structure | splices, connections, bases and anchorage, bracing | 1000–1999 |
| Concrete structure | (none yet) | 2000–2999 |
| Building extras | roof and walls (cladding), stairs and guardrails | 3000–3999 |

A group belongs to one discipline and an item to one discipline. Which members a connection
joins (beam to beam, beam to column) is a property of the item (`joints`, shown on its card and
searchable), not a group: a shear tab is one detail wherever it frames. Building extras are what a
building needs whatever its structure: they are not part of the frame being designed, and
new ones that belong to no construction system (finishes, equipment supports) go there.
The numbers are reserved by discipline so that adding an item never renumbers its neighbours.

The panel holds details and assemblies, never the elements of a system: a beam, a column, a
slab, a footing, a strip footing, a structural wall or a pile is an element, placed from the
ribbon like the steel members. Concrete components come after the concrete elements they
build on.
A discipline with no items is not shown. `list_catalog` gives each item its `discipline`.

## Connections

New templates, each checked in the four steel codes through the shared `Family` expressions:

| Template | Checks |
|---|---|
| `clip_angle` (double web angles) | web bolts in double shear with the bolt line's eccentricity, bearing on the angles and the web, support bolts, angle shear yield and rupture |
| `seat_angle` (seated beam) | support bolts, bending of the outstanding leg as a cantilever, shear |
| `gusset_plate` (brace end) | bolts, bearing, Whitmore section yield, weld (buckling not checked, said so) |
| `rod_end` (tension rod support) | rod tension at its threads, pin in double shear, lug bearing, weld; a turnbuckle is noted |
| `bolted_splice` | flange force M/(d − tf) + axial share: flange bolts (single or double shear with inner plates), bearing on the flange, cover plate yield and net rupture, web bolts with the eccentricity from the joint, web plates in shear |
| `welded_splice` | complete joint penetration welds as strong as the base metal (flanges in tension, web in shear); the web joint may be staggered |

Base plates gain `anchor_shape` (straight, J, L, headed), `embedment` and welded
`stiffeners` (thickness, height, width, layout and fillet weld: real plates, counted and
checked for their share of the bearing pressure). Under uplift the anchors are checked in
tension, pullout (ACI 318-19 17.6.3, for every region, said so in a note) and combined
tension and shear; a straight rod under uplift is reported as not anchored instead of passing.

A connection may have several bolt groups (`bolt_lines`) or none (a welded splice); the bill
of materials and the bolt catalog warnings go through all of them.

**One connection per member end.** `create_connection` refuses a second connection at the end
of a member that has one. Two base plates under one column, or a fin plate and a seat at the
same beam end, were mistakes; editing replaces the connection in one transaction.

## Components

```json
{"op": "create_component", "name": "ESC1",
 "spec": {"component": "stair", "start": [1, -2.5, 0], "end": [5, -2.5, 3]}}
{"op": "delete_component", "component": "ESC1"}
```

`x_bracing`, `tension_rods`, `stair`, `guardrail` and `cladding`. Planning expands the spec into
commands (`create_member`, `create_plate`, `create_connection`, `add_member_load`) planned in
sequence on a copy of the model, then tags every part with the extension `component.part`:
`{id, component, name, spec, loads}`. So:

- **Parts are ordinary elements.** They are analysed, checked, listed, drawn and exported like
  any other; nothing downstream needs to know about components.
- **The spec lives on the parts.** Editing is `delete_component` + `create_component` under the
  same name in one batch, the way Tekla regenerates a component's parts. Any part leads to the
  whole.
- **Deleting removes everything it added**: parts, connections on them, and the loads it
  recorded (cladding weight on its supports).
- **Secondary steel stays out of the frame.** Stair and guardrail members carry
  `analysis.non_structural = true`, which `analysis_engine::derive` skips: a stringer resting on
  a flange would otherwise be a mechanism. Their weight is not carried into the structure yet.
- **Cladding** is a plate on top of its supports, recognised by its tag: the bill of materials
  lists it by panel, area and mass (not as a steel plate), validation does not ask for a
  catalog thickness, and its weight goes on each support by tributary width as a G load.

## Catalogs

Panel series (`kind = "panel_series"`) list cladding panels with their **manufacturer** as a
field: designation, product line, roof or wall, core (none, EPS, PIR, PUR, rock wool),
thickness, mass, cover width and U value. `panels-br.toml` (Isoeste, Kingspan, generic
trapezoidal) and `panels-intl.toml` (Kingspan KS1000 lines, generic) are **illustrative**: the
values are typical, not the manufacturers' current sheets, and `STCAD_CATALOGS` can replace
them with official ones.

## Geometry

`app_api::parts3d` gives every connection's pieces in model coordinates as hexahedra: plates,
angles, bolts with heads and nuts, welds, anchor rods with plate washers and hooks,
stiffeners, splice plates and the Z seam of a welded splice. The 3D view draws and picks them,
and the panel's thumbnails are small models built with the item's own commands and drawn by
the same renderer, so a thumbnail never shows what the item does not build. IFC export can map
the pieces to `IfcPlate` and `IfcMechanicalFastener` later.

## Alternatives considered

- **A component element kind in the core.** It would make the assembly a first-class entity,
  but every consumer (analysis, IFC, BOM, drawings) would have to learn to expand it. Tagged
  parts give the same editing story with no core change; an `IfcElementAssembly` grouping can be
  derived from the tag at export.
- **Component parameters stored once, on a hidden owner.** One copy instead of one per part,
  but an owner with no geometry is easy to orphan and invisible in the views. The spec is small.
- **Thumbnails as images.** Renders would be prettier, but they weigh on the repository, do not
  follow the theme and drift from what the item builds.
