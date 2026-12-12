# RFC 0015: Workflow stages

- Status: accepted
- Date: 2026-12-12
- Touches: `ui-shell::{ribbon, app::workspace, app::panels::{tree, properties, components,
  results}, viewport, view2d, commands}`, `app_api::{components (Discipline), stages (new),
  detailing items (new), session (validation)}`, `steel_domain::connection` (a behaviour per
  template), the plugin protocol (contributions to stages), the MCP server
  (`list_detailing_items`), `i18n`

## Summary

StructureCraft is a structural system: steel and concrete today, timber, masonry, precast or a
plugin's own domain tomorrow. Today one window shows everything at once. The **Model** tab
mixes the building, levels, loads and editing; members are placed from one tab per material
(**Steel**, **Concrete**); connections and assemblies share the *Applications and components*
panel; releases and supports are fields lost in the properties panel; loads are always drawn;
results, checks and reinforcement design share a tab. The engineer has to know where each kind
of data lives and filter out what does not matter for the task at hand.

This RFC organises the desktop app around **stages of the structural design process**, the
same for every domain:

| # | Stage (en / pt-BR) | Question it answers | Common objects |
|---|---|---|---|
| 1 | Structure / Estrutura | What is built, where? | building, grids, levels, elements of every domain, assemblies |
| 2 | Loads / Cargas | What acts on it? | load cases, loads, combinations |
| 3 | Analytical model / Modelo analítico | How does it behave? | nodes, analytical lines and panels, releases, supports, end behaviour |
| 4 | Analysis and design / Análise e dimensionamento | Does every element pass? | solver, results, diagrams, design checks |
| 5 | Detailing / Detalhamento | Is every detail designed and passing? | what each domain details: steel connections, concrete reinforcement… |
| 6 | Documents / Documentos | What goes out? | calculation record, bill of materials, bar schedules, IFC, drawings |

The stages are the **frame**; the **domains fill it**. Each domain (the `Discipline` of
RFC 0005: steel, concrete, general, and any a plugin adds) contributes to each stage its
ribbon groups, catalog items, navigator sections, display layers and status lines. A stage
shows only the contributions of the domains present in the project, grouped and ordered the
same way everywhere in the app. Steel is the first domain to contribute fully; concrete maps
what it already has (elements, foundations, reinforcement design, bar schedules) onto the same
stages and grows with its own RFC.

A **stage bar** across the top of the window shows the six stages in order, each with a status
derived from the model (counts, failures, stale results), summed over the domains. Choosing a
stage swaps the ribbon's task tabs, the panel layout, what the viewport draws and what a click
can select. It never changes the model and never locks anything: every command stays reachable
from the command palette (Ctrl+K), and a **Free** mode keeps today's everything-at-once window.

Two model-level ideas come with it, both domain-neutral and without core changes:

1. **End behaviour is one fact.** Whatever joins elements (a steel connection today, a precast
   corbel or a timber connector later) declares the behaviour it gives the member end (pinned,
   rigid). The analytical model's releases and base conditions are checked against it, and a
   mismatch is an issue with a one-click fix, instead of two settings that drift.
2. **Detailing items are a derived list.** Each domain derives from the model the things it
   must detail and reports their status: steel derives **joints** (wherever steel members meet),
   concrete derives the **elements to reinforce**. The Detailing stage lists them by domain,
   groups identical ones ("W310 beam to W250 column web, pinned — 24 joints"; "V 20×50, 3
   spans — 6 beams") and acts on a whole group in one batch.

## Motivation

1. **Mixed concerns slow every task.** Placing a column shows load arrows, connection plates
   and bars; editing a load requires clicking past members; the components panel offers base
   plates while one is laying out grids. The views are crowded because nothing knows what the
   user is doing.
2. **The frame is organised by material, the work is not.** Steel and Concrete tabs each
   repeat beam and column; analysis, checks and documents are common to both but have no
   common home for what each material adds. A third domain would need a third tab and a third
   copy of everything. The process (model, load, analyse, design, detail, issue) is the same
   for every material; only the content of each step differs.
3. **Analysis intent is invisible.** Releases (`Releases { start, end }` on a member) and base
   conditions (`analysis.support`) decide the forces, yet they are not drawn and have no place
   of their own. A steel beam modelled continuous and then given a shear tab passes every check
   with moments its connection cannot carry: nothing connects
   `steel_domain::connection::ConnectionTemplate` with `core_bim::Releases`. The same gap will
   open for precast concrete and timber.
4. **Details are placed one at a time.** A typical floor has dozens of identical steel joints or
   identical concrete beams. There is no list of what is still undetailed, failing or stale.
5. **There is no sense of progress.** The user cannot tell at a glance whether loads are
   complete, whether results belong to the current revision, or how many details fail.
6. **The market converges on staged work over one model**, and the products that split the
   model into separate ones are the ones users complain about (below).

## Principles

- **One frame, many domains.** The stages, the stage bar, the ribbon's tab per stage, the
  navigator, the detailing list and the issues are generic. No stage, tab or panel of the frame
  is named after a material. A domain appears inside them as a group with its usual name
  (Steel, Concrete), in the order of `Discipline::ALL`, exactly as the components panel already
  shows disciplines.
- **Only the domains in use.** A domain shows in a stage when the project has elements of it or
  its environment (RFC 0014) enables it; a pure concrete building shows no steel groups. Placing
  the first element of another domain is always possible from the Structure stage's element
  picker and the palette.
- **Domains contribute, the frame decides where.** A domain declares contributions per stage
  (§3); built-in domains in Rust, plugins through their manifest (RFC 0009). Nothing in a stage
  is hard-wired to steel or concrete.
- **Consistent with the rest of the system.** Every action is an existing `Command` or a batch of
  them; proposals, history, issues, the checks table and the calculation record work as today;
  the same lists (detailing items, stage status) are exposed to the CLI and MCP.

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
lesson from Revit); a **list of what is left to detail** as the hub of detailing (Checkbot's joint list) but derived
live from the model, so there is nothing to sync; **groups of similar items** and automatic
re-check (SDS2), but as proposals the user applies; status in every stage, honest about
staleness. What none of them has, and we keep: every change is a journaled `Command`, so the
same stages work for humans, the CLI and agents.

## 1. Stages are view state

```rust
// ui-shell::app::workspace
pub enum Stage { Structure, Loads, Analytical, Analysis, Detailing, Documents, Free }
```

A stage is a preset of view state, stored with the window layout, not in the project:

| Aspect | What the stage sets |
|---|---|
| Ribbon | one task tab for the stage, holding the common groups and then each domain's groups; **View** and **Collaborate** stay in every stage; the contextual Selection tab is unchanged |
| Panels | a layout (`Layout` gains one per stage; today's `Modeling`, `Analysis` and `Review` become Structure, Analysis and Free) |
| Viewport | a display preset: what is drawn, faded or hidden (§3) |
| Selection | which kinds a click or box selects (§3) |
| Navigator | which tree it shows: elements, load cases, analytical items, detailing items, deliverables |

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
short status derived from the model and the results, never stored. A stage's status is the sum
of its common facts and of each domain's status lines.

| Stage | Common status | Domain lines (examples) | Warns when |
|---|---|---|---|
| Structure | elements, levels | — | validation errors on elements |
| Loads | cases, combinations | — | an empty case, a load on a missing element |
| Analytical model | nodes, supports | — | mechanism, free node, unconnected ends, behaviour mismatch (§4) |
| Analysis and design | max ratio, failing elements | steel members, concrete elements | results stale (`model_revision`), an element fails |
| Detailing | detailed / total, failing | steel: joints with a passing connection; concrete: elements with passing reinforcement | an item undetailed, failing or stale |
| Documents | — | — | the calculation record would contain stale or failing checks |

Clicking a warning goes to its stage with the offending items selected. Staleness flows
downstream only: editing a load marks Analysis and Detailing stale, not Structure.

## 3. Contributions per stage

```rust
// app_api::stages
pub struct Contribution {
    pub discipline: Discipline,          // the group it shows under
    pub stage: StageId,
    pub ribbon: Vec<RibbonGroup>,        // command ids, as the palette registry knows them
    pub catalog: Vec<&'static Item>,     // components panel items shown in this stage
    pub navigator: Vec<NavigatorSection>,
    pub layers: Vec<DisplayLayer>,       // what the viewport may draw for this stage
    pub status: fn(&Model, &Results) -> Vec<StatusLine>,
}
```

The frame owns the common column; the domains own the others. Today's contributions:

| Stage | Common (frame) | Steel | Concrete (what exists) | General |
|---|---|---|---|---|
| Structure | building, grids, levels, types, element picker; viewport: physical solids, details as one marker per item, loads hidden | beam, column, brace, plate; assemblies: bracing, tension rods | beam, column, wall, slab, foundations (footing, strip footing, pile cap, pile); assemblies: stairs, water tanks | cladding, stairs, guardrails |
| Loads | cases, member/panel/nodal/temperature/displacement loads, combinations (environment's engine), **active case** selector; viewport: faded solids, the active case's loads | — | — | — |
| Analytical model | supports, releases, end behaviour, offsets, validate; viewport: analytical lines, nodes, release and support symbols over faded solids | behaviour of connections (§4) | — (monolithic joints are rigid) | — |
| Analysis and design | solver, run, diagrams, deformed shape, color by ratio, checks table, codes of the environment | member design, optimise section | element design | — |
| Detailing | the detailing list (§5), apply to group, check all; viewport: items colored by status, the selected one in detail | connections, splices, bases and anchorage (catalog) | reinforcement design and display (`show_rebar`), bar schedule | — |
| Documents | calculation record, bill of materials, IFC; issues before issuing | connection parts in the bill | bar schedules | panels in the bill |

The components panel (RFC 0005) is not split by material but by stage: items that **join**
elements (its connection, splice and base groups) show in Detailing; **assemblies** show in
Structure. Both keep the discipline headings they have today, so a steel and a concrete item
never mix.

## 4. End behaviour

Whatever joins elements declares what it does to the member end it supports:

```rust
// app_api (domain-neutral)
pub enum EndBehaviour { Pinned, Rigid }
```

Steel implements it now, per connection template:

| Template | Behaviour |
|---|---|
| `shear_tab`, `clip_angle`, `seat_angle`, `gusset_plate`, `rod_end` | Pinned |
| `end_plate` | Pinned when flush and thin (its own params decide); Rigid when extended |
| `bolted_splice`, `welded_splice` | Rigid (continuity) |
| `base_plate`, `anchor_plate` | Pinned or Rigid from the anchor layout (`params`) |

Cast-in-place concrete joints are monolithic: Rigid, with nothing to declare. Precast concrete
and timber connectors will implement the same enum when they exist.

Validation compares it with the analytical model, for any domain that declares it:

- a member end with `EndRelease::RIGID` about the major axis and a Pinned detail, or the
  opposite, is an issue **"release and detail disagree"**;
- a base detail whose behaviour differs from the column's `analysis.support` likewise;
- the fix is one batch, offered in the issue and in the item's properties: "Release the end"
  (`set_releases`) or "Choose a moment detail" (filters the catalog). It is never applied
  silently.

In the Analytical stage the user reviews the **intended** behaviour (pinned or rigid, as
releases already are); in the Detailing stage the catalog is filtered by it, so a pinned steel
end offers shear connections first. Semi-rigid joints are out of scope; the enum leaves room.

## 5. Detailing items

```rust
// app_api::detailing_items (derived, like analysis_engine::derive)
pub struct DetailingItem {
    pub discipline: Discipline,
    pub key: ItemKey,                 // stable within a revision: ids and node
    pub kind: &'static str,           // "beam_to_column_web", "base", "beam", "column"…
    pub elements: Vec<Id>,
    pub details: Vec<Id>,             // connections, or the element itself for reinforcement
    pub signature: String,            // what makes two items identical (for grouping)
    pub status: ItemStatus,           // undetailed, detailed, passes, fails, stale
}
pub trait DetailingProvider {
    fn items(&self, model: &Model, results: Option<&Results>) -> Vec<DetailingItem>;
}
```

- **Derived, not stored.** Items are recomputed on every revision, like the analytical model.
  Nothing in the file format changes.
- **Steel provider: joints.** Every place where steel members meet (or a steel column meets
  its foundation) is a joint: its node, the supporting element and side, the supported ends.
  Its signature is kind, supporting section and side, supported sections and intended
  behaviour.
- **Concrete provider: elements to reinforce.** Beams, columns, slabs, walls and foundations
  with their reinforcement status from the existing design. Its signature is kind, section and
  spans. Grouping and "apply to group" (same reinforcement layout) come with the concrete RFC;
  the list and status come now.
- **Plugins** add providers through their manifest, like components (RFC 0009).
- **The list** shows domains as headings, groups inside ("W310×32.7 → W250×73 web, pinned —
  24"), items inside a group, each with its status.
- **Apply to group (steel):** choosing a catalog item with a group selected plans one
  `create_connection` per end in a single batch, each checked with its own end forces; the
  group's row shows the worst ratio. Edits replace in one transaction, as today.
- **Releases follow in the same batch.** When the detail is Pinned and some ends of the group
  are still modelled rigid (or the opposite), the same batch carries the `set_releases` that
  makes them agree, listed in the preview so the user sees it before applying. Results then go
  stale, as after any edit.
- MCP gains `list_detailing_items` (with discipline, status and groups) and the CLI
  `stcad detailing`, so an agent can propose "apply clip angles to every pinned
  beam-to-column-web joint", reviewed as one proposal.

## 6. Phases

| Phase | Content | Model or format change |
|---|---|---|
| 1 | `Stage`, stage bar with static labels, contributions registry with the built-in domains (steel, concrete, general) mapped as in §3, one ribbon task tab per stage, a layout and display preset per stage, Free mode, keys, i18n; the Steel and Concrete tabs leave the frame (their groups move into the stages) | none |
| 2 | Analytical stage: analytical overlay in 3D and 2D (nodes, lines, release and support symbols, offsets), selection of member ends and supports, analytical validation issues | none |
| 3 | `EndBehaviour`, steel's behaviour per template, the release/detail mismatch issue and its fixes, catalog filtered by behaviour | none |
| 4 | `DetailingProvider`, steel joints and concrete elements, the detailing list panel with groups and status, apply to group for steel with releases in the same batch, `list_detailing_items` in MCP and `stcad detailing` | none |
| 5 | Loads stage: active case selector, per-case display | none |
| 6 | Stage status in the bar (common facts and domain lines), "open at first unfinished stage", Documents stage; plugin contributions in the manifest | plugin manifest gains an optional `stages` section |

Each phase is a PR of its own, merged in order.

## Out of scope

- The concrete domain's own detailing workflow (grouping, apply reinforcement to a group,
  detailing drawings): a concrete RFC on top of this frame.
- Semi-rigid joints and connection stiffness fed back to the analysis.
- Automatic detail design without a proposal (the SDS2 model): automation proposes, the user
  applies.
- Drawings (the Documents stage gathers what exists today).

## Alternatives considered

- **Stages per material** (a steel workflow, a concrete workflow). Repeats the frame for each
  domain and splits mixed buildings (concrete core, steel roof) across two workflows. Rejected:
  one process, domains inside it.
- **Separate documents per stage** (an analysis model file, a connection project). That is the
  Revit and Checkbot model and its sync problems. Rejected: one model, many views.
- **Only better ribbon tabs**, without stage presets. Cheaper, but the viewport and the
  selection stay crowded, which is the main complaint.
- **A wizard that locks the order.** Fine for a first project, hostile to real ones where loads
  change after details are designed. Stages guide; they do not gate.
- **Detailing items stored as elements.** Stable ids and names, but they would have to follow
  every edit. Derived items cannot drift; a stored mark can be added later as an extension on
  the detail elements if users ask for it.

## Decisions

1. **Names in pt-BR:** Estrutura, Cargas, Modelo analítico, Análise e dimensionamento,
   Detalhamento, Documentos. Stage names are domain-neutral; "Ligações" and "Armação" are the
   steel and concrete groups inside Detalhamento.
2. **Order:** Loads come before the Analytical model, as in Tekla Structural Designer: the
   frame and its loads are laid out first, then its behaviour is reviewed.
3. **Apply to group sets releases:** applying a detail to a group also sets the releases of the
   ends that disagree with it, in the same batch (§5).
4. **Steel is one domain.** The frame is generic; steel contributes fully first, concrete maps
   what it has, future domains and plugins plug into the same contributions.
