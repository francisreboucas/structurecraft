---
title: "Introduction"
---

**Open-source** BIM modeling, structural analysis and design (steel and concrete) in Rust.
A desktop app (`structurecraft`), a CLI (`stcad`) and an **MCP** server for AI agents, all on the same core.

> **Early stage (v0.1).** Design-code checks are subsets with declared assumptions, and the VS
> series, the ISMB table and the plate thickness series are still illustrative. **Do not use it for real projects.**

## One core, three ways in

Every change to a model is a command (JSON) that goes through the same steps, whoever sends it:
plan, validate, preview or propose, commit, and record in the project's journal with who made it and why.

| Surface | Binary | Use it for |
|---|---|---|
| Desktop app | `structurecraft` | Modeling in 3D, reviewing checks, analysis results, issues, history and agent proposals |
| Command line | `stcad` | Scripts, CI, batch checks, exports and reports |
| MCP server | `stcad mcp` | AI agents that read the model, run analyses and propose changes |

## Where to go next

- [Getting started](/structurecraft/docs/getting-started/): install from source and check your first frame.
- [Regional workspaces](/structurecraft/docs/workspaces/): which design codes, combinations and units each region uses.
- [AI agents via MCP](/structurecraft/docs/mcp/): connect an agent safely in `propose` mode.
- [Architecture](/structurecraft/docs/ref/architecture/) and [Contributing](/structurecraft/docs/ref/contributing/): how the code is organized and how to help.

## Authors and license

By Francis Rebouças and Sergio Santos de Assis.

StructureCraft is free software under the **GNU General Public License**, version 3 or later
(`GPL-3.0-or-later`), distributed **without any warranty**.
Source: <https://github.com/francisreboucas/structurecraft>
