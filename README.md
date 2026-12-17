# StructureCraft

[![CI](https://github.com/francisreboucas/structurecraft/actions/workflows/ci.yml/badge.svg)](https://github.com/francisreboucas/structurecraft/actions/workflows/ci.yml)

[Leia em português](README.pt-BR.md) · Site and docs: <https://francisreboucas.github.io/structurecraft/>

**Open-source** BIM modeling, structural analysis and design (steel and concrete) in Rust.
A desktop app (`structurecraft`), a CLI (`stcad`) and an **MCP** server for AI agents, all on the same core.

> ⚠️ Early stage (v0.1). Design-code checks are subsets with declared assumptions, and the VS
> series, the ISMB table and the plate thickness series are still illustrative. **Do not use it for real projects.**

[![A four-storey reinforced concrete building in StructureCraft](site/public/screenshots/concrete-building-3d.png)](site/public/screenshots/concrete-building-3d.png)

*A four-storey reinforced concrete building with U-shaped concrete stairs and a water tank: 313 reinforced elements, 3580 NBR 6118 checks passing.*

## Screenshots

<table>
  <tr>
    <td width="50%"><a href="site/public/screenshots/concrete-building-utilization.png"><img src="site/public/screenshots/concrete-building-utilization.png" alt="Colour by utilization ratio"></a><br><sub>Colour by utilization ratio</sub></td>
    <td width="50%"><a href="site/public/screenshots/concrete-building-plan.png"><img src="site/public/screenshots/concrete-building-plan.png" alt="Plan view with dimensions that follow the model"></a><br><sub>Plan view with dimensions that follow the model</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/drawing-sheet.png"><img src="site/public/screenshots/drawing-sheet.png" alt="Drawing sheets: beam reinforcement details on an A1"></a><br><sub>Drawing sheets: beam reinforcement details on an A1</sub></td>
    <td width="50%"><a href="site/public/screenshots/moment-diagram.png"><img src="site/public/screenshots/moment-diagram.png" alt="Ultimate bending moments on a frame"></a><br><sub>Ultimate bending moments on a frame</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/checks-table.png"><img src="site/public/screenshots/checks-table.png" alt="Checks of every element, worst first"></a><br><sub>Checks of every element, worst first</sub></td>
    <td width="50%"><a href="site/public/screenshots/concrete-building-stairs.png"><img src="site/public/screenshots/concrete-building-stairs.png" alt="Concrete stairs, analysed with the frame"></a><br><sub>Concrete stairs, analysed with the frame</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/steel-building-3d.png"><img src="site/public/screenshots/steel-building-3d.png" alt="Steel building: loads, connections, base plates"></a><br><sub>Steel building: loads, connections, base plates</sub></td>
    <td width="50%"><a href="site/public/screenshots/steel-building-bracing-stair.png"><img src="site/public/screenshots/steel-building-bracing-stair.png" alt="X bracing, steel stair and guardrails"></a><br><sub>X bracing, steel stair and guardrails</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/calculation-record.png"><img src="site/public/screenshots/calculation-record.png" alt="Calculation record of every check"></a><br><sub>Calculation record of every check</sub></td>
    <td width="50%"><a href="site/public/screenshots/components-and-combinations.png"><img src="site/public/screenshots/components-and-combinations.png" alt="NBR 8681 combinations and the components panel"></a><br><sub>NBR 8681 combinations and the components panel</sub></td>
  </tr>
  <tr>
    <td width="50%"><a href="site/public/screenshots/levels-dialog.png"><img src="site/public/screenshots/levels-dialog.png" alt="Levels and storey heights"></a><br><sub>Levels and storey heights</sub></td>
    <td width="50%"><a href="site/public/screenshots/grid-dialog.png"><img src="site/public/screenshots/grid-dialog.png" alt="Grid typed as spacings"></a><br><sub>Grid typed as spacings</sub></td>
  </tr>
</table>

More on the [site](https://francisreboucas.github.io/structurecraft/#screenshots).

## Quick start

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo install --path crates/cli        # installs `stcad`
cargo install --path crates/ui-shell   # installs `structurecraft` (desktop app)

stcad new demo --name "Demo"           # creates demo.stcad
stcad apply demo.stcad examples/mixed-frame.json --intent "Example frame"
stcad check demo.stcad --code nbr8800
stcad --lang pt-BR --units mks check demo.stcad --code nbr6118
stcad log demo.stcad
```

Open the model in the desktop app (3D viewport, model tree, properties, checks/analysis/issues/history panels):

```bash
structurecraft demo.stcad
# or, without installing:
cargo run -p ui-shell --release -- demo.stcad
```

The **Applications and components** panel (beside Properties) is a visual catalog of steel details: beam splices (bolted, welded), beam-to-column connections, base plates with J anchors and welded stiffeners, bracing, tension rods, roof and wall panels (Isoeste, Kingspan…), stairs and guardrails. Select the members, click an item, adjust it and Apply; the same details are commands for the CLI and agents:

```bash
stcad apply demo.stcad examples/components.json   # bracing, rods, stair, guardrail, panels
```

The **Concrete** tab places beams, columns and **structural walls** (two clicks in plan) and makes **footings**, **strip footings** and **pile caps** under the selected columns or walls. All are checked in the four concrete codes (soil, flexure, shear, strut and tie, pile loads) and go into the bar schedule, the bill of materials and IFC:

```bash
stcad apply demo.stcad examples/concrete-foundations.json   # a wall on a strip footing, columns on pile caps
stcad wall add demo.stcad --from 0,5 --to 5,5 --base 0 --top 3 --t 0.2 --material C30
stcad pile-cap add demo.stcad --column P1 --b 1.6 --l 0.6 --h 0.7 --material C30 \
  --pile -0.5,0 --pile 0.5,0 --diameter 0.4 --length 12 --capacity 600
```

## Project files

A project is `name.stcad`, a versioned RON document with the model and its journal (who changed
what, and why). Next to it may live `name.stcad.proposals.json` (pending agent proposals) and, for
projects with long histories, `name.stcad.journal` (the journal, append-only, one transaction per
line). Copy them together; `stcad merge` combines two copies of a project.

## Regional workspaces

Structural engineering is regulated locally, so every project lives in a **workspace** that
bundles the region's design codes, load combinations, units, materials, section catalog and
mark conventions. The project file stores it and the app loads it when the file opens; the
new-project dialog asks which one to use (or an office template brings it).

| Workspace | Combinations | Design codes | Units / catalog |
|---|---|---|---|
| `brazil` Brazil | NBR 8681 | NBR 8800, NBR 6118 | SI (MKS available), W shapes, marks V/P |
| `usa` United States | ASCE 7 (LRFD) | AISC 360-22 (steel), ACI 318-19 (concrete) | US customary, W shapes, A992 |
| `europe` Europe | EN 1990 (6.10) | EN 1993-1-1 (steel), EN 1992-1-1 (concrete) | SI, IPE/HEA, S235–S355, C30/37 |
| `india` India | IS 875 / IS 456 | IS 800:2007 (steel), IS 456:2000 (concrete) | SI, ISMB/W shapes, E250/E350, M20–M40 |

`stcad workspaces` lists them; `stcad new obra --name "X" --workspace europe` creates a project in one.
Checks against another region's code are refused instead of silently mixing standards.
Each workspace is built from an **environment**, a folder of readable TOML files in
`environments/` ([RFC 0014](https://github.com/francisreboucas/structurecraft/blob/main/docs/rfcs/0014-environments.md)); `stcad env list|show|validate` reads them. The ids of
0.2.0 (`br-abnt`, `us`, `eu`, `in`) still name them, so older projects open unchanged.
A project uses the sections, materials and bars of its environment and no others. An office
with its own tables makes an environment of its own, based on a shipped one or on `blank` (no
standard: generic materials, unfactored combinations, nothing checked), and moves its projects
to it:

```bash
stcad env new acme-brazil --from brazil --libraries ./our-tables
stcad project env update obra.stcad --to acme-brazil
```
Contributions of the planned codes are welcome (see CONTRIBUTING).

## AI agent via MCP (Claude Code, for example)
```bash
claude mcp add structurecraft -- stcad mcp /path/demo.stcad --mode propose
```
The agent reads the model, runs analyses and **proposes** changes; it never edits the model directly in `propose`
mode. Proposals are saved next to the project (`demo.stcad.proposals.json`). Review them in the app's **Proposals**
tab, which shows each one as a ghost preview in the viewport, or from the CLI:
```bash
stcad proposal list demo.stcad
stcad proposal apply demo.stcad <token>
```

## Plugins and Python scripts
Packages add design codes, catalogs, components, generators and export formats
([RFC 0009](docs/rfcs/0009-plugins.md)); manage them in File → Plugins or with `stcad plugin`:
```bash
stcad plugin install examples/plugins/demo-truss
stcad plugin run demo.stcad demo-truss:portal --param span=15 --param bays=4
stcad export demo.stcad members.csv          # a plugin's format, by its extension
```
Python scripts run on a project with the embedded interpreter (no Python install needed), from the
app's **Script** panel or the CLI:
```bash
stcad script run demo.stcad examples/scripts/utilization.py -- 0.8
stcad script eval demo.stcad "len(sc.elements('beam'))"
```

## Structure
See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) and [CONTRIBUTING.md](CONTRIBUTING.md); what comes next is in [ROADMAP.md](ROADMAP.md).

## License
Copyright (C) 2026 Francis Rebouças.

StructureCraft is free software: you can redistribute it and/or modify it under the terms of the
**GNU General Public License** as published by the Free Software Foundation, either version 3 of the License, or
(at your option) any later version (`GPL-3.0-or-later`). It is distributed **without any warranty**. See [LICENSE](LICENSE).

Repository: <https://github.com/francisreboucas/structurecraft>
