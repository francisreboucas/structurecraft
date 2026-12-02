# Desktop app

```bash
structurecraft demo.stcad
```

The app opens a project in a 3D viewport with the model tree, the properties panel and panels for
checks, analysis, issues and history. For new projects, the welcome screen asks which
[regional workspace](workspaces.md) to use.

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

## Proposals

The **Proposals** tab lists changes suggested by AI agents and shows each one as a ghost preview in
the viewport before you apply it. See [AI agents via MCP](mcp.md).

## Fixed camera for screenshots

`STCAD_VIEW=x,y,z,distance,yaw,pitch` fixes the camera when the view is fitted, for reproducible
screenshots.
