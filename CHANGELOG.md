# Changelog

All notable changes to this project are documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

Nothing has been released yet; everything below will make up 0.1.0.

### Added

- **Workspace and core model.** A Rust workspace of 11 crates (`core-bim`, `geom-kernel`, `analysis-engine`, `design-codes`, `steel-domain`, `concrete-domain`, `i18n`, `app-api`, `cli`, `mcp-server`, `ui-shell`). Elements have stable UUIDs and optional marks; every change is a reversible operation with before/after state, applied atomically, and recorded in an append-only journal with its author (`human:<user>` or `agent:<model>`), proposer, origin (GUI, CLI, MCP, script), intent and base revision. Undo and redo are journaled as compensating transactions.
- **Project files (`.stcad`).** A versioned RON document in the same pattern as ConstructCraft's `.ccad` (`format_version`, `generator`, `project`), written to a temporary file and renamed, with LF line endings on every system, a size limit checked before reading and newer versions refused. Format 2 adds grid lines; format 3 adds the project workspace. Older files open unchanged.
- **Command pipeline shared by the app, the CLI and MCP.** Commands (`create_level`, `create_member`, `set_section`, `set_axis`, `rename`, `delete_element`, `add_member_load`, `set_extension`, `create_grid_line`, `delete_grid_line`) are planned on a copy of the model, validated, then committed; element references accept marks, UUIDs and UUID prefixes, including elements created earlier in the same batch.
- **Horizontal and nodal loads.** Member loads have a direction (gravity, X or Y, e.g. wind on columns), concentrated loads act at joints with force and moment components, and load cases can be created (`create_load_case`, natures permanent/variable/wind/accidental, so wind gets its own ψ factors in the combinations). Commands `add_nodal_load`, `create_load_case` and `delete_load`; `stcad load add --dir`, `load node`, `load case`, `load rm`; the load window has member/nodal modes, the direction and a new-case field; the 3D view draws horizontal and joint loads. The frame solver applies both and reports joint displacements per combination (validated on a cantilever: H·h + w·h²/2 at the base, H·h³/3EI + w·h⁴/8EI at the top); the simple-span solver warns that it ignores them. Files are now format 5.
- **Section rotation and end releases.** Members have a `rotation` (degrees about their axis) and moment `releases` at each end (major and/or minor axis, pinned when both). The solver turns the local axes and condenses released DOFs (stiffness, fixed-end forces, recovered end rotations for diagrams and deflections); braces are pinned by default. Drawn in 3D and in plans and elevations (rotated sections, a ring at each hinge), editable in the properties panel (one or many members), the placement tool strip and form, and via `set_rotation` / `set_releases` (`stcad member rotate|release`, MCP). The example's steel columns are turned 90° so their strong axis bends in the frame's plane. Files are now format 4.
- **Combined axial force and bending.** NBR 8800 5.5.1.2 interaction for steel columns (Zy estimated from the shape) and NBR 6118 simplified oblique bending for concrete columns (17.2.5.2, α = 1) with the minimum first-order moment (11.3.3.4.3) and resisting moments from strain compatibility with the minimum reinforcement assumed; both with calculation records.
- **3D frame solver (default).** Linear direct-stiffness analysis with 6 DOF per node (axial, biaxial bending, torsion), fixed or pinned column bases, members split where another member frames into them, braces with pinned ends, skyline LDLᵀ storage with reverse Cuthill–McKee ordering, and mechanism detection (missing supports are reported instead of producing results). Results give internal forces (N, V, M, torsion) and displacements at stations along each member, sagging and hogging moments, and deflections relative to the chord including joint rotations; diagrams follow the real shape. Validated against fixed–fixed and simply supported limits, portal statics and a beam framing into a beam. Choose the solver with `--solver frame|frame-pinned|simple` (CLI), the `solver` argument of `run_analysis` (MCP) or the Analyze tab (app).
- **Analysis and design (Brazil).** The didactic simple-span solver (simply supported beams and column load take-down, self-weight in case G) is kept for comparison; NBR 8681 combinations. NBR 8800 checks: bending, shear, compression with flexural buckling and deflection. NBR 6118 checks: bending with the x/d ≤ 0.45 ductility limit, required against provided reinforcement, strut shear (VRd2) and deflection for beams, simplified axial compression for columns. NBR 6118 hogging moments are checked against the top bars (`check.reinforcement_top`). Every check cites its clause and lists its simplifying assumptions; columns carrying frame moments say that combined axial and bending is not checked yet.
- **Calculation records.** Every check returns its inputs, formulas (with the code's symbols) and intermediate values, ending with the resistance used in the ratio (`CheckResult.steps`; a test keeps record and verdict consistent). `stcad check --explain <element>`, the MCP tool `explain_check`, a calculation record window in the app (open from the checks table or the properties panel, copy as text) and a self-contained HTML design report (`stcad report --out`, *Report* button in the app).
- **Regional workspaces.** A project lives in a workspace stored in its file, which loads the region's design codes, load combinations, units, steel grades, concrete classes, section catalog and mark conventions: `br-abnt` (NBR 8800, NBR 6118, NBR 8681, marks V/P), `us` (ASCE 7 LRFD, US customary units, A992), `eu` (EN 1990, IPE/HEA, S235–S355, C30/37) and `in` (IS 875/IS 456, E250/E350, M20–M40). The design codes of `us`, `eu` and `in` are listed as planned; checks against another region's code are refused. `stcad workspaces`, `stcad new --workspace`, and workspace cards on the app's welcome screen.
- **Structural grid.** Grid lines with a name, direction and offset, created from spacing text such as `0 3*6 4.5` (repeats with `n*s`, decimal comma accepted) and named 1, 2, 3… and A, B, C…; `stcad grid add|ls|rm`.
- **Desktop app `structurecraft`** (egui/eframe 0.36, wgpu):
  - **3D viewport.** Members as extruded I and rectangular sections, orbit/pan/zoom, click selection, colors by material or utilization with a legend, load and mark overlays, level planes and grid axes with bubbles.
  - **Navigation gizmo.** In the 3D viewport's top-right corner: click ±X, ±Y or ±Z to look from that side, drag on it to orbit, and use its Home (isometric) and Zoom to fit buttons. View changes, from the gizmo or the ribbon, animate smoothly and take the short way round.
  - **2D views.** A plan per level and an elevation per grid line, with grid bubbles, spacing between axes, level marks and members at their true width. PageUp/PageDown step through levels or axes.
  - **Click placement.** Beam, column and brace tools place members by clicking in 2D views, snapping to grid intersections and member ends; beams chain until Esc, and a tool strip sets material and section.
  - **Direct editing.** Grips on the selected members: dragging one moves every member end at that node (Alt moves the member alone), and dragging a member translates the selection. One transaction per gesture. End coordinates are also editable in the properties panel.
  - **Diagrams.** N, V and M of the governing ULS combination, in the 3D viewport and in the 2D views.
  - **Panels and selection.**
    - Model tree by level and a Views section.
    - Properties with multi-selection editing, where a section change or delete applies to every selected element in one transaction.
    - Checks with code and ratio filters, analysis results, consistency issues, and authorship history.
  - **AI agents.** Agent proposals are reviewed in the app with a ghost preview, then applied or rejected.
  - **Ribbon.** In ConstructCraft's style: quick access toolbar, File menu, Model/Analyze/View/Collaborate tabs and a contextual Selection tab. The icon set is drawn on a 32 × 32 grid for use at 32, 24 and 16 px, with strokes sized per size.
  - **Other.** Ctrl+K command palette, pt-BR and en-US, SI/MKS/imperial units, recent files, drag and drop, live reload when the CLI or an agent changes the file, and the application icon in the window and the Windows executable.
- **CLI `stcad`.** `new`, `info`, `ls`, `level`, `grid`, `member add|move|set-section`, `load`, `apply` (JSON commands), `validate`, `analyze`, `check` (`--fail-on-error` exits with 3 for CI), `report`, `log`, `undo`, `redo`, `proposal list|show|apply|reject`, `catalog`, `workspaces`, `mcp`, `i18n check`; `--lang`, `--units`, `--json`.
- **MCP server.** JSON-RPC 2.0 over stdio with tools to read the model, validate, propose and commit changes, run analysis and checks and explain checks, plus resources and prompts. Agents work in `read-only`, `propose` (default; a human applies) or `autonomous` mode, chosen by whoever starts the server; the journal keeps who proposed and who applied each change.
- **Internationalization.** Fluent-style locale files for pt-BR and en-US with a parity test; quantities formatted per locale and unit system.
- **Section catalogs in TOML.** Shapes live in `catalogs/*.toml` (format, name, source and status — the built-in W, IPE and HEA tables are marked illustrative), embedded at build time and checked on load; official tables can be added without rebuilding by pointing `STCAD_CATALOGS` at a folder of TOML files.
- **Generated command schema.** The JSON Schema of every command is generated from the `Command` type (`schemars`): `stcad schema` prints it, the MCP tool `propose_changes` advertises it to agents (exact fields, types and enums per operation), and a test checks that it covers every operation.
- **Reference benchmarks.** `benchmarks/*.json` are versioned models with expected results, tolerances and their sources (simply supported and fixed-fixed limits, a wind-loaded cantilever, NBR 8800 bending and shear resistances, the NBR 6118 limiting moment); `stcad bench` runs them (exit code 4 on a failure), as do the test suite and CI. Benchmarks can turn self-weight off to compare with hand calculations.
- **Continuous integration.** GitHub Actions runs formatting, clippy and tests on Linux, Windows and macOS, a build with the minimum Rust version (1.95, required by egui 0.36), the translation check and an end-to-end CLI smoke test (`scripts/smoke.sh`) in every workspace.
- **Documentation.** `docs/ARCHITECTURE.md`, `docs/ui-study.md` (UI study of structural BIM software), `README.md` with a Portuguese copy in `README.pt-BR.md`, `CONTRIBUTING.md`.

### Changed

- The minimum Rust version is 1.95 (it was declared as 1.85, which the dependencies never supported). The example uses 25×40 concrete columns turned 90° and 2 ϕ12.5 top bars in B1, so every check passes with the frame solver.

- Analysis uses the 3D frame solver by default, so beams framing into columns get hogging moments at their ends and columns get bending; a model without column bases is a mechanism. At rotation 0 a column's strong axis faces global Y; turn it with the section rotation.

- The project is English internally (code, comments, documentation, commit messages, default locale en-US); Portuguese is a translation.
- The CLI binary is `stcad` (it was `scraft`) and the environment variable `STCAD_LANG`.

### Fixed

- The checks table's code filter compared against the versioned code id and matched nothing.
- Recent files on Windows no longer show the `\\?\` path prefix.

[Unreleased]: https://github.com/francisreboucas/structurecraft/commits/main
