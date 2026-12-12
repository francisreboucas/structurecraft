# RFC 0015: Workflow stages, starting with steel

- Status: accepted
- Date: 2026-12-12
- Touches: `ui-shell::{ribbon, app::workspace, app::panels::{tree, properties, components,
  results}, viewport, view2d, commands}`, `steel_domain::connection` (a behaviour per template),
  `app_api::{session (validation), joints (new)}`, the MCP server (`list_joints`), `i18n`

## Summary

Today one window shows everything at once. The **Model** tab mixes the building, levels, loads
and editing; the **Steel** tab places members; connections live in the *Applications and
components* panel next to the members they join; releases and supports are fields lost in the
properties panel; loads are always drawn; results and checks share a tab. The engineer has to
know where each kind of data lives and filter out what does not matter for the task at hand.

This RFC organises the desktop app around **stages** of the steel design process:

| # | Stage (en / pt-BR) | Question it answers | Main objects |
|---|---|---|---|
| 1 | Structure / Estrutura | What is built, where? | grids, levels, members, sections, plates, components |
| 2 | Loads / Cargas | What acts on it? | load cases, loads, combinations |
| 3 | Analytical model / Modelo analítico | How does it behave? | nodes, analytical lines, releases, supports, joint behaviour |
| 4 | Analysis and members / Análise e barras | Does every member pass? | solver, results, diagrams, member checks |
| 5 | Connections / Ligações | Does every joint pass? | joints, bolted and welded connections, base plates |
| 6 | Documents / Documentos | What goes out? | calculation record, bill of materials, IFC, drawings |

A **stage bar** across the top of the window shows the six stages in order, each with a status
derived from the model (counts, failures, stale results). Choosing a stage swaps the ribbon's
task tabs, the panel layout, what the viewport draws and what a click can select. It never
changes the model and never locks anything: every command stays reachable from the command
palette (Ctrl+K), and a **Free** mode keeps today's everything-at-once window for experts.

Two model-level ideas come with it, both without core changes:

1. **Joint behaviour is one fact.** Each connection template declares the behaviour it gives
   the member end (pinned, rigid). The analytical model's releases and base conditions and the
   connections placed later are checked against each other, and a mismatch is an issue with a
   one-click fix, instead of two independent settings that drift.
2. **Joints are a derived list.** Every place where members meet is a joint, derived from the
   topology like the analytical model is. The Connections stage lists them, groups identical
   ones ("W310 beam to W250 column web, pinned — 24 joints") and applies a connection to a
   whole group in one batch.

## Motivation

1. **Mixed concerns slow every task.** Placing a column shows load arrows, connection plates
   and bolts; editing a load requires clicking past members; the components panel offers base
   plates while one is laying out grids. The views are crowded because nothing knows what the
   user is doing.
2. **Analysis intent is invisible.** Releases (`Releases { start, end }` on a member) and base
   conditions (`analysis.support`) decide the forces, yet they are not drawn and have no place
   of their own. A beam modelled continuous and then given a shear tab passes every check with
   moments its connection cannot carry: today nothing connects
   `steel_domain::connection::ConnectionTemplate` with `core_bim::Releases`.
3. **Connections are placed one end at a time.** A typical steel floor has dozens of identical
   joints. `create_connection` takes one member end; the panel works on the current selection.
   There is no list of the joints still lacking a connection, nor of those whose check is stale.
4. **There is no sense of progress.** The user cannot tell at a glance whether loads are
   complete, whether results belong to the current revision, or how many joints fail.
5. **The market converges on staged work over one model**, and the products that split the
   model into separate ones are the ones users complain about (below).

## Market review (workflow only)

`docs/ui-study.md` reviews thirteen products for general UI/UX. This section looks only at how
each separates the steps of a steel project. Tags as in that study: **[D]** documented, **[U]**
user report, **[A]** author's assessment.

| Product | How it stages the work | Take | Avoid |
|---|---|---|---|
| Tekla Structural Designer | Ribbon tabs in process order (Model, Load, Analyse, Design, Report) and three **view regimes**: structural view (geometry and loading), solver view (analysis model), results view. Analysis and member design run as one automated process. [D] [1] | View regimes over one model; process-ordered tabs; "design all" runs what it needs. | — |
| Fusion (mechanical CAD) | **Workspaces** (Design, Simulation, Manufacture) over the same document; the toolbar changes per workspace; Ctrl+[ / ] cycles them. The simulation's simplifications do not touch the production geometry. [D] [2] | A switcher that changes tools, not data; keyboard cycling. | — |
| IDEA StatiCa Checkbot | A separate list of joints imported from an analysis or CAD program, with forces; sync is one-way, and new members or loads cannot be synced (re-import). [D] [3] | A **joint list** with status as the hub of connection design. | Two models and one-way sync: we have one model, so joints are derived, never imported. |
| SDS2 | Connections designed automatically as members are modelled or imported, re-designed when the model changes, driven by fabricator preferences that lock chosen variables; similar connections consolidated into one review package (2026). [D, vendor] [4] | Grouping similar joints; preferences as defaults; automatic re-check on change. | Fully silent automation: our changes stay journaled and proposable. |
| Revit 2023+ | Analytical model independent of the physical one, produced by an automation step; Autodesk acknowledges wrong output needing manual fixes. [D][U] (`ui-study.md` §1.2) | — | A second, hand-edited analytical model. Ours stays derived. |
| Dlubal RFEM 6 | Navigator split into Data, Display and Results; add-ons (steel design, steel joints) live as tabs of the same model. [A] | Display presets per task. | — |
| SCIA, Robot | Process toolbar / layouts in task order (structure, loads, analysis, design). [A] (`ui-study.md` §1.9–1.10) | Guidance without lock-in. | Icon walls with no labels. |
| Eberick, TQS | A guided sequence (columns → beams → frame → foundations). [U] | Order of the steps. | Failing late ("draw now, fail at processing"). |

Sources: [1] <https://support.tekla.com/doc/tekla-structural-designer/2023/com_commands_reference>,
<https://support.tekla.com/doc/tekla-structural-designer/2025/bas_introduction_to_the_tekla_structural_designer_user_interface>;
[2] <https://help.autodesk.com/cloudhelp/ENU/Fusion-GetStarted/files/GS-WORKSPACES.htm>;
[3] <https://www.ideastatica.com/support-center/checkbot-bulk-bim-workflows>;
[4] <https://www.allplan.com/blog/how-sds2s-automated-connection-design-streamlines-steel-detailing-workflows/>.

**The best of each, for us:** process-ordered stages over **one** model (Tekla Structural
Designer, Fusion); the analytical model as a derived **view**, never a second model (the
lesson from Revit); a **joint list** as the hub of connection design (Checkbot) but derived
live from the model, so there is nothing to sync; **groups of similar joints** and automatic
re-check (SDS2), but as proposals the user applies; status in every stage, honest about
staleness. What none of them has, and we keep: every change is a journaled `Command`, so the
same stages work for humans, the CLI and agents.

## 1. Stages are view state

```rust
// ui-shell::app::workspace
pub enum Stage { Structure, Loads, Analytical, Analysis, Connections, Documents, Free }
```

A stage is a preset of view state, stored with the window layout, not in the project:

| Aspect | What the stage sets |
|---|---|
| Ribbon | the task tabs (below); **View** and **Collaborate** stay in every stage |
| Panels | a layout (`Layout` gains one per stage; today's `Modeling`, `Analysis` and `Review` become Structure, Analysis and Free) |
| Viewport | a display preset: what is drawn, faded or hidden (§3) |
| Selection | which kinds a click or box selects (§3) |
| Navigator | which tree it shows: elements, analytical items, load cases, joints, deliverables |

Rules:

- **Nothing is locked.** A stage chooses defaults. Commands of other stages stay in the palette
  and in the contextual tab; running one does not switch the stage.
- **Users can tune a stage** (panels, display toggles); "Reset stage" restores its preset. The
  tuning is saved per stage, like the dock layout today (`dock.v2`).
- **Free** is today's window: every tab, every element drawn and selectable.
- **Keys:** Ctrl+[ and Ctrl+] cycle the stages; Alt+1…6 jump to one. The palette lists them.
- **Opening a project** goes to the first stage that is not done (§2), or Structure for a new one.
- **Proposals** (agents, scripts) show as ghosts in every stage; reviewing one does not change it.

## 2. Stage bar and status

A strip under the title bar, above the ribbon: the six stages as connected steps, each with a
short status derived from the model and the results, never stored.

| Stage | Status shown | Done when | Warns when |
|---|---|---|---|
| Structure | members, levels | there is at least one member | validation errors on elements |
| Loads | cases, combinations | a case has loads and combinations exist | an empty case, a load on a missing element |
| Analytical model | nodes, supports | no analytical issue | mechanism, free node, member ends not connected, release/connection mismatch |
| Analysis and members | max ratio, failing members | results of this revision, all members pass | results are stale (`model_revision`), a member fails |
| Connections | joints with connection / total, failing | every structural joint has a passing connection | a joint lacks one, a check fails or is stale |
| Documents | — | — | the calculation record would contain stale or failing checks |

Clicking a warning goes to its stage with the offending items selected. Staleness flows
downstream only: editing a load marks Analysis and Connections stale, not Structure.

## 3. What each stage shows and offers (steel)

| Stage | Ribbon task tabs | Viewport | Selectable | Panels |
|---|---|---|---|---|
| Structure | **Structure** (building, grids, levels, members by material, types), **Components** (stairs, guardrails, cladding, bracing, tension rods) | physical solids; connections as one small marker per joint; loads hidden | members, plates, components, grids, levels | navigator (elements), properties |
| Loads | **Loads** (cases, member, panel, nodal, temperature, displacement loads; combinations) | faded solids; only the loads of the **active case** (selector in the ribbon and the status bar), or of all cases | loads; members and panels as targets | load cases, properties |
| Analytical model | **Analytical** (supports, releases, joint behaviour, offsets, validate) | analytical lines and nodes over faded solids; release symbols (open circle = pinned), support symbols, rigid offsets | nodes, member ends, supports | analytical navigator, properties, issues |
| Analysis and members | **Analyze** (solver, run, diagrams, deformed shape, color by ratio), **Design** (codes, checks, optimise section) | solids colored by ratio or diagrams; deformed shape | members | checks, analysis results, properties |
| Connections | **Connections** (connection catalog, apply to group, check, behaviour) | solids with the joint markers colored by status; the selected joint drawn in detail (plates, bolts, welds), the rest simplified | joints, connections | **joint list** (§5), catalog, properties with the check record |
| Documents | **Documents** (calculation record, bill of materials, IFC, drawings) | as Structure | anything | report preview |

The components panel splits by its own discipline groups: details that join members (splices,
connections, bases and anchorage) belong to Connections; assemblies (bracing, stairs,
guardrails, cladding) to Structure. Concrete keeps today's tabs inside Structure and Analysis
until its own stages (reinforcement in place of connections) get an RFC.

## 4. Joint behaviour

Each connection template declares what it does to the member end it supports:

```rust
// steel_domain::connection
pub enum EndBehaviour { Pinned, Rigid }

impl ConnectionTemplate {
    pub fn behaviour(&self) -> EndBehaviour;
}
```

| Template | Behaviour |
|---|---|
| `shear_tab`, `clip_angle`, `seat_angle`, `gusset_plate`, `rod_end` | Pinned |
| `end_plate` | Pinned when flush and thin (its own params decide); Rigid when extended |
| `bolted_splice`, `welded_splice` | Rigid (continuity) |
| `base_plate`, `anchor_plate` | Pinned or Rigid from the anchor layout (`params`) |

Validation compares it with the analytical model:

- a member end with `EndRelease::RIGID` about the major axis and a Pinned connection, or the
  opposite, is an issue **"release and connection disagree"**;
- a base plate whose behaviour differs from the column's `analysis.support` likewise;
- the fix is one batch, offered in the issue and in the joint's properties: "Release the end"
  (`set_releases`) or "Choose a moment connection" (filters the catalog). It is never applied
  silently.

In the Analytical stage the user reviews the **intended** behaviour (pinned or rigid, as
releases already are); in the Connections stage the catalog is filtered by it, so a pinned end
offers shear connections first. Semi-rigid joints (stiffness from the component method) are out
of scope; the enum leaves room for them.

## 5. Joints

```rust
// app_api::joints (derived, like analysis_engine::derive)
pub struct Joint {
    pub node: [f64; 3],
    /// The supporting element (column, girder, foundation) if any, and the supported ends.
    pub support: Option<Id>,
    pub ends: Vec<(Id, MemberEnd)>,
    pub kind: JointKind,        // beam_to_column_flange, beam_to_column_web, beam_to_beam, base, splice, brace
    pub connections: Vec<Id>,
}
pub fn joints(model: &Model) -> Vec<Joint>;
```

- **Derived, not stored.** A joint has no id of its own; it is recomputed from the model on
  every revision, like the analytical model. Its key for selection is its node and the ids of
  its ends. Nothing in the file format changes.
- **Grouped by signature:** kind, supporting section and side, supported sections, intended
  behaviour and the governing forces' order of magnitude. The joint list shows groups first
  ("W310×32.7 → W250×73 web, pinned — 24"), joints inside.
- **Status per joint:** no connection, connection placed, passes, fails, stale (results older
  than the connection or the model).
- **Apply to group:** choosing a catalog item with a group selected plans one
  `create_connection` per end in a single batch, each checked with its own end forces; the
  group's row shows the worst ratio. Edits replace in one transaction, as today.
- **Releases follow in the same batch.** When the item is Pinned and some ends of the group are
  still modelled rigid (or the opposite), the same batch carries the `set_releases` that makes
  them agree, listed in the preview so the user sees it before applying. Results then go stale,
  as after any edit.
- **Envelope per group** (later): design the group for the worst forces of its joints, the way
  fabricators standardise connections.
- MCP gains `list_joints` (with status and groups) so an agent can propose "apply clip angles to
  every pinned beam-to-column-web joint", reviewed as one proposal.

## 6. Phases

| Phase | Content | Model or format change |
|---|---|---|
| 1 | `Stage`, stage bar with static labels, ribbon task tabs per stage (moving today's groups: loads out of Model, components split), a layout and display preset per stage, Free mode, keys, i18n | none |
| 2 | Analytical stage: analytical overlay in 3D and 2D (nodes, lines, release and support symbols, offsets), selection of member ends and supports, analytical validation issues | none |
| 3 | Joint behaviour per template, release/connection mismatch issue and its fixes, catalog filtered by behaviour | none (behaviour derived from `params`) |
| 4 | `app_api::joints`, joint list panel with groups and status, apply to group, `list_joints` in MCP and `stcad joints` in the CLI | none |
| 5 | Loads stage polish: active case selector, per-case display | none |
| 6 | Stage status in the bar (counts, failures, staleness), "open at first unfinished stage", Documents stage | none |

Each phase is a PR of its own, merged in order; phases 1 and 2 are the ones that change the
feel of the app, the later ones add the joint workflow.

## Out of scope

- Concrete stages (reinforcement design and detailing as the counterpart of Connections).
- Semi-rigid joints and connection stiffness fed back to the analysis.
- Automatic connection design without a proposal (the SDS2 model): automation proposes, the
  user applies.
- Drawings (the Documents stage gathers what exists today).

## Alternatives considered

- **Separate documents per stage** (an analysis model file, a connection project). That is the
  Revit and Checkbot model and its sync problems. Rejected: one model, many views.
- **Only better ribbon tabs**, without stage presets. Cheaper, but the viewport and the selection
  stay crowded, which is the main complaint.
- **A wizard that locks the order.** Fine for a first project, hostile to real ones where loads
  change after connections are designed. Stages guide; they do not gate.
- **Joints stored as elements.** Would give them stable ids and names, but they would have to be
  kept in step with members on every edit. Derived joints cannot drift; a stored mark can be
  added later as an extension on the connection elements if users ask for it.

## Decisions

1. **Names in pt-BR:** Estrutura, Cargas, Modelo analítico, Análise e barras, Ligações, Documentos.
2. **Order:** Loads come before the Analytical model, as in Tekla Structural Designer: the
   frame and its loads are laid out first, then its behaviour is reviewed.
3. **Apply to group sets releases:** applying a connection to a group also sets the releases of
   the ends that disagree with it, in the same batch (§5).
