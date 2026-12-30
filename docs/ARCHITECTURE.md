# StructureCraft — Architecture

> Open-source software for BIM modeling, structural analysis and design (steel and concrete) in Rust,
> with a desktop UI, a CLI and an MCP server all operating on the same core.

## 1. Workspace and command flow

```
   adapters        ui-shell · cli · mcp-server · render3d      thin: no business rules
                                   │
   application                  app-api  · python           Session, Command, policy,
                                   │                         components, plugins, report
   deliverables              deliverables                   bars, BOM, schedules, drawings,
                                   │                         IFC/DXF, 3D parts and solids
   environment               environment                    regional workspace, property
                                   │                         resolver (RFC 0014)
   design codes   design-codes ← steel-domain ← cold-formed
                                   │   ↖ concrete-domain
                                   │
   engines      analysis-engine · solids · nonlinear-truss
                                   │
   foundation      core-bim · i18n · environment-files      entities, reversible Op,
                                                            journal, file, geometry;
                                                            environment folders
```

Each layer depends only on the layers below it. `app-api` re-exports the modules of
`deliverables` and `environment` under their old paths (`app_api::bom`, `app_api::workspace`…),
so adapters keep a single entry point. The tests of `deliverables` build their models through a
`Session`, so that crate has `app-api` as a dev-dependency only.

| Layer | Crate | Responsibility | Contract stability |
|---|---|---|---|
| foundation | `core-bim` | `Element`, `Model`, `Op` (reversible diff), `Document` (journal + undo/redo), validation, `.stcad` file; `geom`: Point3/Line3 and tolerances | **high** (RFC to change) |
| foundation | `environment-files` | the environment folders (RFC 0014): `environment.toml` and its library files, their admission, and the built-in ones embedded from `environments/` | medium |
| foundation | `i18n` | `.ftl` (Fluent subset), `Quantity`, `UnitSystem`, `Formatter` | medium |
| engines | `analysis-engine` | physical→analytical derivation, `trait Solver`, results tagged with `model_revision`; the 3D frame solver (sparse supernodal LDLᵀ or block-Jacobi CG, P-Delta), modal and response spectrum analysis (`dynamics`), linear buckling (`buckling`), slabs as a grillage (`grillage`) or as shell elements (`shell`), properties of a section of any outline (`section`) | high (trait), low (solvers) |
| engines | `nonlinear-truss` | geometrically and materially nonlinear 3D trusses by path following (a port of TrussPy); standalone JSON models, no dependency on the BIM model | medium |
| engines | `solids` | `Solid` of planar faces, CSG, triangulation, connection parts (from ConstructCraft's `cc_geom`) | medium |
| design codes | `design-codes` | `trait DesignCode`, `CodeRegistry`, NBR 8681 combinations | **high** |
| design codes | `steel-domain` | sections, steel grades, parametric connections, NBR 8800 | low (evolves fast) |
| design codes | `cold-formed` | cold-formed steel members (RFC 0020): checks to NBR 14762:2010, series and section properties of NBR 6355:2012. Today it holds the geometric properties of U and Ue sections (`nbr6355`) and their elastic local and distortional buckling (`buckling`), through `cufsm-rs`, a port of CUFSM; the only crate that names its types | low |
| design codes | `concrete-domain` | concrete classes, typed reinforcement, NBR 6118 | low |
| environment | `environment` | the regional workspace built from an environment (codes, combination rules, units, materials, catalogs, marks) and `DomainResolver`, the model's section and material properties for the analysis | medium |
| deliverables | `deliverables` | reinforcing bars and their checks, bills of materials, schedules, shop and general drawings, IFC and DXF export, 3D parts and solids; reads the model, changes nothing | low |
| application | `app-api` | `Session`, `Command`, `Policy`, proposals, events, components, plugins, building, reports, IFC import | **high** (it is the public API) |
| application | `python` | the embedded interpreter (RustPython) behind `app_api::scripting` | low |
| adapters | `cli` | `stcad` binary | high (user scripts) |
| adapters | `mcp-server` | JSON-RPC/stdio; tools, resources, prompts | high (agents) |
| adapters | `ui-shell` | `structurecraft` desktop app (egui/eframe 0.36): 3D viewport, model tree, properties, command palette, checks/analysis/issues/history panels, agent proposal review with ghost preview | low |
| adapters | `render3d` | offscreen wgpu renderer of solids: tessellation, scene meshes, selection, sun and shadows (from ConstructCraft's `cc_render`) | low |

**Pipeline of a mutation** (`app-api::Session`):

1. A `Command` (serde, `op` tag) arrives from any adapter.
2. **Plan**: applied to a copy of the model → `Vec<Op>` with `before/after`. Later commands in a batch see the earlier ones (reference by mark, e.g. "B101").
3. **Validate**: issues before × after → `new_errors`.
4. **Policy**: a human executes directly; an agent only via `preview` → `Proposal{token}` → `commit_proposal` (if the mode allows it).
5. **Commit**: `Document::commit` checks `base_revision` (optimistic concurrency) and each `Op` checks `before` (compare-and-swap). All or nothing.
6. Append-only **journal** with `author`, `proposed_by`, `origin`, `intent`; undo is a compensating transaction.
7. **Event** (`Committed`, `ProposalCreated`, `AnalysisCompleted`, `ReloadedFromDisk`) for the UI/MCP.

## 2. Data model

- **Physical** (`core-bim::Element`): stable `id: Id(UUID)`, `name` (mark), `level`, `material: MaterialRef{family, grade}`,
  `kind: ElementKind` (Member{Beam|Column|Brace, axis, section} | Slab | Footing | Plate | Connection{template, members, params}),
  `ext: BTreeMap<String, Value>` for namespaced domain data (`concrete.reinforcement`).
- **Components** (RFC 0005): an assembly (`create_component`: X bracing, tension rods, stair, guardrail, cladding) is a set of ordinary elements tagged with the extension `component.part` (`{id, component, name, spec, loads}`); editing is delete + create under the same name. Secondary members carry `analysis.non_structural` and stay out of the frame. `app_api::components` holds the panel's catalog (disciplines — steel, concrete, building extras — then groups, numbers reserved per discipline) and the connection presets; `app_api::parts3d` the pieces of every connection in model coordinates.
- **Loads** (RFC 0008): `LoadCase{id, nature, category}`; member loads `MemberLoad{element, case, kind, q, a, b, direction…}`, nodal loads, imposed displacements of column bases and panel loads `PanelLoad{element, case, kind, points…}` on slabs and walls; self-weight added automatically to case `G`. `analysis_engine::collect_loads` turns them into the solvers' terms: panel loads on slabs become nodal forces at the grillage's grid nodes (the grid snaps to point loads and line ends), those on walls member actions on the wall's column at its centre line with the moment of their offset, so solvers never see panels.
- **Analytical** (derived, never edited by hand): `Node`, `Bar{element, n1, n2, props}`; `MemberResult` per combination.
- **Traceability**: `Transaction{meta: TxMeta, ops}`;
  `TxMeta{id, author: Human{user}|Agent{model, session}, proposed_by, origin: Gui|Cli|Mcp|Script, intent, timestamp_ms, base_revision, kind}`.

Key decision: **closed enum in the core + open `ext`**. Physical categories change rarely and need uniform treatment
(geometry, IFC, analysis); domain details change often and should not force core releases. The cost: `ext` is
weakly typed in the core — the domains validate its schema during planning (see `SetExtension`).

IFC mapping (Phase 2): Member→`IfcBeam/IfcColumn/IfcMember`, Slab→`IfcSlab`, Footing→`IfcFooting`, Plate→`IfcPlate`,
Connection→`IfcElementAssembly` + `IfcMechanicalFastener`; reinforcement→`IfcReinforcingBar`; analytical model→`IfcStructuralAnalysisModel`.
`Id` ↔ `GlobalId` (compressed UUID) for round-trip.

## 3. UI, CLI and MCP

### Desktop app `structurecraft`
`ui-shell` is a thin adapter over `app-api::Session`, like the CLI and MCP. It provides a 3D viewport (the model's
solids drawn by `render3d`, with the grid, marks, grips and diagrams painted over), a model tree, a properties panel, a command palette, bottom panels for
checks, analysis, issues and history, and a **Proposals** tab where pending agent proposals are reviewed: the selected
proposal is shown as a ghost overlay in the viewport before it is applied or rejected.

```
cargo run -p ui-shell --release            structurecraft demo.stcad
```

### CLI `stcad`
```
stcad new <f> --name N [--locale en-US] [--workspace brazil | --template office.stcad]   stcad info|ls|validate|analyze <f>
stcad member move <f> B101 --from 0,0,3 --to 6,0,3   stcad grid add <f> --x "0 3*6" --y "0 2*5"   stcad grid ls|rm <f> [name]
stcad level add <f> --name --elevation       stcad member add <f> --kind beam --from x,y,z --to x,y,z --material A572-50 --section W250x25.3 [--dry-run]
stcad level set <f> L1 [--name N] [--elevation 3.5] [--height 3.2]   stcad level rm <f> L1   (members on a level move with it)
stcad member set-section <f> B101 W310x32.7  stcad load add <f> --element B101 --case Q --q 5   (kN/m)
stcad apply <f> cmds.json [--dry-run]        stcad check <f> [--code nbr8800] [--fail-on-error]   (exit 3 → CI)
stcad log <f>   stcad undo|redo <f>         stcad proposal list|show|apply|reject <f> [token]
stcad catalog   stcad i18n check            stcad mcp <f> --mode read-only|propose|autonomous
Global: --lang en-US|pt-BR  --units si|mks|imperial  --json
```
`stcad new` appends `.stcad` when the path has no extension. Example batch: `examples/mixed-frame.json`.

Planned: `export ifc|dxf`, `import ifc`, `bench run`, `script run pipeline.toml`, `diff <rev1> <rev2>`.

### MCP
| Type | Name | Notes |
|---|---|---|
| Tool (RO) | `get_model_summary`, `list_elements`, `list_loads`, `list_annotations`, `list_sheets`, `list_catalog`, `validate_model`, `list_proposals`, `run_analysis`, `run_design_checks` | `readOnlyHint` |
| Tool | `propose_changes {intent, commands[]}` | dry-run + diff + `new_errors` + token; never mutates |
| Tool | `commit_proposal {token}` | only in `autonomous`, only the agent's own proposal, no new errors |
| Resource | `structurecraft://model/summary`, `model/elements`, `model/loads`, `proposals`, `audit/journal`, `catalog`, `results/analysis`, `results/checks/{code}` | JSON |
| Prompt | `review_structure`, `size_members`, `audit_agent_changes` | guided flows that tell the agent to *propose*, never to claim a commit |

Planned: `export_ifc`, `explain_check` (step-by-step calculation report), `compare_revisions`, `resources/updated`
notifications when the model changes, local Streamable HTTP transport so the UI can host the server.

## 4. Real trade-offs

**Live UI × MCP server.** Two topologies:
- *(a) Shared file* (implemented): the app, the CLI and the MCP server are separate processes; optimistic concurrency via
  `mtime` + `revision`; each process calls `refresh()` before acting; proposals live in `<project>.stcad.proposals.json`.
  Simple and robust, but no instant notification and file-level granularity. The desktop app already reads pending
  proposals from that file and shows them as a ghost preview for review.
- *(b) Single writer* (Phase 2): the UI hosts the `Session` and exposes MCP over a local socket/HTTP. A single owner of
  the state, real-time events (the user *sees* the agent's proposal appear as it is made), but it requires the UI to be open.
  Recommendation: keep (a) for headless/CI and adopt (b) as an option in the app — `app-api` is the same in both.

**Safety of AI mutations.** The mode is decided by whoever starts the server, never by the agent. Defense in layers:
mandatory dry-run → validation → token bound to the revision (a stale proposal is refused) → human approval by default →
journal with `proposed_by`. Limits: `clientInfo` is self-declared (attribution, not authentication); consistency validation
does not detect *bad engineering* (an undersized section is geometrically valid) — that is why the `size_members` prompt
asks for re-checking and the default mode is `propose`. Next steps: scope by level/category, op quota per session,
signed proposals.

**Contract stability for contributors.** Stable and versioned: `Command` JSON, `DesignCode`, the `.stcad` format
(`format_version` + migrations), the MCP schema. Free to change: solvers, catalogs, UI. Rules: add trait methods with
a default implementation; new fields with `#[serde(default)]`; breaking changes only in a major release + RFC.

**Planning by cloning the model.** O(n) per batch — trivial up to tens of thousands of elements; beyond that, replace
`BTreeMap` with persistent structures (`im`/`rpds`) without changing the API.

**`.stcad` file (versioned RON).** Same pattern as ConstructCraft's `.ccad`: a RON document
`(format_version, generator, project: (model, journal, undo_stack, redo_stack))`, written to a temporary file +
rename, with LF line endings on every OS, size checked before reading (`MAX_FILE_BYTES`) and refusal of versions newer
than the build. RON is human-readable and gives clean git diffs (enums and structs look as they do in the code); the
cost is that it is harder than JSON for other languages to read — which is why the CLI (`--json`) and MCP keep speaking
JSON. For large models or long journals, Phase 2: journal in a separate append-only file plus snapshots.

**Own MCP implementation × SDK.** A minimal implementation (~400 lines) avoids coupling to an evolving SDK; switching
to `rmcp` means changing only the adapter.

**Geometry and 3D rendering come from ConstructCraft.** The solids and the renderer are ConstructCraft's
(same author), copied and adapted rather than rewritten: `solids` (from `cc_geom`) holds `Solid`s of planar
polygon faces with outward normals, BSP-tree CSG and polygon triangulation; `render3d` (from `cc_render`)
tessellates them once per geometry, builds a scene mesh per visual style, draws offscreen with wgpu (4x MSAA,
depth, sun and shadows) and overlays the selection without rebuilding the scene. Only feature edges (between
faces in different planes) are drawn, and the facets of curved surfaces (round and hollow sections, root
fillets, bolts) outline only where they turn away from the eye, so a model stays legible from afar.
`app_api::model_solids` makes this model's solids: each member its section's rings
(`app_api::section_outline`) swept along the axis and cut back to the supports where a connection says so,
plates, slabs, footings, and each connection as a solid per kind of piece. `ui-shell::view3d` drives the
renderer for the viewport (picking by ray against the solids) and the components panel's thumbnails.

## 5. Extensibility, UX and i18n

- **Pluggable design codes**: `impl DesignCode` + `registry.register(...)`. Every check cites the code clause (`clause`),
  uses an i18n key (`check.*`) and declares its assumptions (`note.*`), which appear in the report. No hidden assumptions.
- **Benchmarks**: each design code ships cases with reference values (worked examples, textbooks, standards). Phase 1:
  `benchmarks/<code>/*.toml` + `stcad bench run` in CI, with tolerance and cited source.
- **Catalogs**: versioned library files of the environments (`environments/<country>/*.toml`, RFC 0014) with source and status (format 2: dimensions, welded and hollow tables, plate thickness series); parametric sections (RFC 0003) need no table.
- **Familiar by design**: command palette with regional synonyms ("beam", "column", "viga", "pilar"); TQS/CYPE vocabulary
  (level, layout, process) and Tekla vocabulary (profile, component, connection); unit presets `si`, `mks` (tf, kgf/cm²),
  `imperial`; configurable shortcuts; every result is clickable and leads to the element; no modal blocks the viewport.
- **Accessibility**: AA contrast, full keyboard navigation, status colors paired with icon/text (color blindness), UI
  scaling, screen readers via AccessKit (integrated in egui).
- **i18n**: everything in the project (code, comments, docs, identifiers) is English; `en-US` is the reference locale and
  other languages are translations in `crates/i18n/locales/*.ftl` (Fluent subset, migratable to `fluent-bundle`); a
  parity test and `stcad i18n check` run in CI; the core is always SI and conversion happens only at display time.

## 6. Roadmap

What is done, phase by phase. What comes next, in order, is in [ROADMAP.md](../ROADMAP.md).

**Phase 1 — Reliable core + automation (technical MVP)**
- [x] Workspace, `core-bim` with Op/journal/undo, `app-api`, CLI, MCP stdio, i18n en-US/pt-BR
- [x] NBR 8800 / NBR 6118 (subset), NBR 8681 combinations, teaching solver
- [x] Versioned `.stcad` file (RON), proposals file shared by CLI, MCP and app
- [x] 3D space-frame solver (direct stiffness, sparse LDLᵀ), supports, releases, nodal and horizontal (wind) loads, joint displacements
- [x] CI (fmt, clippy, test on Linux/Windows/macOS, MSRV, i18n check, CLI smoke test)
- [x] Versioned benchmarks + `stcad bench` (`benchmarks/*.json`, run by tests and CI)
- [x] TOML catalogs (environment libraries; official tables in an environment of one's own, `stcad env new --libraries`), generated JSON schema for `Command` (`stcad schema`, MCP)
- [x] IFC4 export (physical) and DXF (plan/elevation), validated in CI with IfcOpenShell and ezdxf

**Phase 2 — UI and product workflows**
- [x] `ui-shell` desktop app (egui/eframe): 3D viewport, model tree, properties, palette, checks/analysis/issues/history panels
- [x] Agent proposal review in the app with ghost preview
- [x] Structural grid (`GridLine` entities, spacing syntax `0 3*6 4.5`, `stcad grid add`)
- [x] 2D views: plan per level and elevation per grid line, with bubbles, spacing and level marks
- [x] Member placement by clicking in 2D views, snapping to grid intersections and member ends
- [x] Direct editing in 2D views: grips at member ends (nodal by default, Alt for the member alone), drag to translate, editable coordinates; one `set_axis` transaction per gesture
- [x] N/V/M diagrams and legend in plan and elevation views
- [x] Calculation records for every check (steps with symbols, formulas, values), HTML report, `explain_check`
- [x] Regional workspaces (`brazil`, `usa`, `europe`, `india`) stored in the project: codes, combinations, units, catalogs, built from environments (RFC 0014)
- [x] Linear 3D frame solver (direct stiffness, sparse LDLᵀ in minimum-degree order, member splitting, mechanism detection), stations for diagrams
- [x] Section rotation (column orientation), member end releases, combined axial + bending checks (NBR 8800 5.5.1.2, NBR 6118 17.2.5.2 simplified)
- [x] AISC 360-22 (United States) and EN 1993-1-1 (Europe) for steel
- [x] ACI 318-19 (United States) and EN 1992-1-1 (Europe) for concrete; column bars per member
- [x] IS 800:2007 and IS 456:2000 for the Indian workspace (ISMB catalog)
- [x] Direct editing in the 3D viewport (grips on member ends, horizontal or vertical drag, one transaction)
- [x] Dedicated wgpu renderer (depth buffer, picking of slabs and footings): ConstructCraft's `render3d`
- [x] MCP `resources/subscribe` with `notifications/resources/updated` when the project changes (app, CLI, other agents)
- [x] Single-writer topology: the app hosts MCP on a loopback socket (token in `project.stcad.mcp.json`) and `stcad mcp` relays to it
- [x] Concrete columns: local second-order effects of braced columns (NBR 6118 15.8.3.3.2, ACI 318 6.6.4.5, EN 1992-1-1 5.8.8, IS 456 39.7), effective length factors per member
- [x] Concrete slabs by the grillage analogy or with shell elements (RFC 0023), at a level, designed per metre in X/Y with the four concrete codes
- [x] Polygonal slabs (grid clipped to the outline, lines snapped to columns and beams), flat slabs with punching at the columns in the four codes
- [x] Automatic reinforcement design (beams, columns, slabs, footings) with each code's checks as the oracle; minimum column steel checked
- [x] Steel: LTB/FLB/WLB (Annex G, Lb/Cb per member), combined compression and bending
- [x] Steel connections (shear tab/fin plate, end plate, base plate) with checks in the four steel codes
- [x] Applications and components (RFC 0005): a visual panel of steel details; clip and seat angles, gussets, rod ends, bolted and welded splices, stiffened bases with J anchors; X bracing, tension rods, stairs, guardrails and cladding (panel catalogs with manufacturers) built of tagged parts; connections drawn as their pieces
- [x] IFC import (storeys, beams, columns, members, slabs; units; round trip and a file from another tool in CI)
- [x] External design codes as plugins (JSON lines over stdio, manifest in `STCAD_PLUGINS`; example in `examples/plugins`)
- [x] Plugin packages (RFC 0009): `plugin.toml`, plugins folder, codes from packages, environments shipped by packages and sections added to environments (`[[extends]]`, RFC 0014), `stcad plugin`, File → Plugins, MCP `list_plugins`
- [x] Plugin components and generators (`create_component` with a plugin spec, the `generate` command, `stcad plugin run`, the panel's Plugins groups)
- [x] Plugin exporters (`stcad export` by extension or `--exporter`, File → Export entries)
- [x] Python scripting with an embedded interpreter (crate `python` on RustPython, `app_api::scripting` and the `structurecraft` module, `stcad script`, the Script panel, `script` plugin packages)
- [x] Long journals in an append-only sidecar (`project.stcad.journal`) with the `.stcad` as snapshot (format 6)

**Phase 3 — Production**
- [x] Material lists: steel by profile, concrete by class, reinforcement by diameter, connection plates and bolts (CLI, MCP, report)
- [x] Concrete detailing: bar schedule (marks, lengths, mass) and DXF detail drawings of beams, columns, slabs and footings
- [x] Steel shop drawings: members with the holes of their connections, connection plates (DXF)
- [x] Isolated footings: soil bearing (characteristic combinations, effective area), flexure and punching in the four concrete codes; IFC export/import
- [x] Concrete walls (equivalent columns), strip footings, pile caps and piles (RFC 0006): checks in the four codes, detailing, IFC
- [ ] Finite-element slabs/shells (walls with openings, cores), mats, composite structures
- [x] Traceable calculation report (SHA-256 model fingerprint, revision, workspace, solver, codes, per-element authorship; `stcad report --verify`)
- [x] Collaboration over the journal: `stcad merge` brings in another copy's transactions (by id, idempotent), with conflicts per entity
