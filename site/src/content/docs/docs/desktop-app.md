---
title: "Desktop app"
---

```bash
structurecraft demo.stcad
```

The app opens a project in a 3D viewport with the model tree, the properties panel and panels for
checks, analysis, issues and history. For new projects, the new-project dialog asks which
[regional workspace](/structurecraft/docs/workspaces/) to use.

## Home

Without a project open, the app shows **Home** (also over a project: File › Home or Ctrl+Shift+H;
Esc goes back). The **Start** row creates a blank project, starts one from an **office template**
(every `.stcad` in the folder set in Preferences › Files: the new project takes its region, member
types, load cases and combinations, not its geometry; `stcad new --template` does the same) or opens
one of the bundled **examples** as an unsaved project. The **recent projects** show a thumbnail,
the region and units, whether the checks pass (with the worst ratio) or how many elements fail,
pending agent proposals, and *changed outside the app* when the CLI or an agent wrote the file
since it was last open. Pin a project to keep it on top; type to search; arrows and Enter open;
Delete removes it from the list (not from disk); a missing file offers Locate…. Preferences › Files
can reopen the last project at start-up instead.

## The building

The **Model** tab starts with **New building**. The assistant asks, page by page, for the project
data (client, address, responsible engineer and ART), the structural system (concrete, steel,
composite or mixed; occupancy; stability along X and Y), the material classes new members are
placed with, durability and fire (CAA, corrosivity, protection, TRRF), wind, seismic zone and
temperature, the design criteria (deflection limits, drift, floor frequency, default joint of steel
beams) and, for steel, fabrication limits; its last page makes the grid and the levels (ground floor,
typical floors and roof). **Create building** does it all in one step (one undo). Afterwards the
button reads **Edit building** and shows the same pages; the grid and the levels are edited with
**Axes** and **Levels**. The report prints these data, concrete members without their own
aggressiveness class take the building's, and steel beams are checked against its floor deflection
limit. From the command line: `stcad building demo.stcad --init --set '{"system": {"material":
"steel"}}'`. See [RFC 0013](/structurecraft/docs/ref/rfcs/0013-building-settings/).

## Applications and components

The **Applications and components** panel (beside Properties, Ctrl+9) is a visual catalog of steel
details: beam splices (bolted, welded), beam-to-column connections, base plates with J anchors and
welded stiffeners, bracing, tension rods, roof and wall panels (Isoeste, Kingspan…), stairs and
guardrails.

1. Select the members.
2. Click an item: it becomes the component tool.
3. Adjust its parameters (mm, catalog plates and bolts) and click **Apply**.

Search by name, number or regional jargon ("emenda", "chumbador J", "telha"); **Show selected**
keeps the items that apply to the selection. The same details are commands for the CLI and agents:

```bash
stcad apply demo.stcad examples/components.json
```

## Concrete

The **Concrete** tab places beams, columns and **structural walls** (two clicks in plan) and makes
**footings**, **strip footings** and **pile caps** under the selected columns or walls. All are
checked in the four concrete codes (soil, flexure, shear, strut and tie, pile loads) and go into
the bar schedule, the bill of materials and IFC.

## Drawing sheets

**View → Sheets** makes a blank sheet, or generates a set from the plans, elevations and tables of
the project. With a sheet open, the **Sheet** tab places views, details, tables, notes and images;
plans, elevations and elements can also be dragged onto it from the navigator. Drag to move (Alt
turns snapping off), double click to open the drawing, Delete to take it off. **Title blocks** lists
those of the project, its images and its own variables. **Export** writes PDF or DXF and lists first
what is wrong with each sheet.

## Proposals

The **Proposals** tab lists changes suggested by AI agents and shows each one as a ghost preview in
the viewport before you apply it. See [AI agents via MCP](/structurecraft/docs/mcp/).

## Fixed camera for screenshots

`STCAD_VIEW=x,y,z,distance,yaw,pitch` fixes the camera when the view is fitted, for reproducible
screenshots.
