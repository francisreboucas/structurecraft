# RFC 0019: Connections that follow their members: automatic values, bolts by depth and connection rules

- Status: proposed (phases 1 and 2 implemented)
- Date: 2026-12-19
- Authors: Francis Rebouças (draft prepared with Claude Code, for review)
- Touches: `steel_domain::{connection, detailing}` (the list of automatic values, the
  bolt-by-depth table), `app_api::connection_auto` (new: their computation and refresh), a new
  environment library kind `connection_rules`,
  `environments/*/detailing-*.toml`, `environments/*/connection-rules.toml` (new),
  `app_api::{components, command, session}` (`set_connection`, `connect`), the CLI (`stcad connect`, `stcad connection show`), the MCP
  server, the desktop app's connection properties and components panel, `i18n`

## Summary

A connection is sized once, when it is created, from the section the beam has at that moment.
Change the beam afterwards (a W310 that the checks ask to become a W530, a level whose beams are
all re-sized by an agent following the `size_members` prompt) and the connection keeps three
bolt rows sized for the old beam, a plate that no longer reaches the flanges, and a weld for a
web that is not there. The user has to find every connection on the changed members, delete it
and create it again.

Detailing programs solve this with three mechanisms that work together, and this RFC brings
the three to StructureCraft:

| | Today | Proposed |
|---|---|---|
| **1. Automatic values** | every size is a number fixed at creation; only copes (`CopeSpec::Auto`) and a few optional fields (`edge`, `lever`, `gap`) follow the members | any size-dependent field of a connection may be `"auto"`: it is recomputed from the members **in every transaction that changes them**, so it follows section changes; a number fixes it; `"auto"` is the default of new connections |
| **2. Bolt diameter by depth** | a constant in code: 3/4" up to a 350 mm beam, 7/8" above (`components.rs:803`) | a table `[[bolt_by_depth]]` in the environment's detailing file, per bolt system |
| **3. Connection rules** | the user picks the connection item for each joint | an environment file `connection-rules.toml` that chooses the template **and** a named preset of values from the joint's situation (what supports what, section family, depth, skew, slope, two-sided); a `connect` command applies it to a selection, reporting which rule matched each joint |

The three are independent but designed to compose: the rules choose *what* connection a joint
gets and which values are fixed by the office's practice; the automatic values make
*everything else* follow the members for the rest of the project's life; the bolt table is
what the automatic values consult for the diameter.

Existing files open unchanged: every value they store is a number, and a number keeps meaning
"fixed".

## Motivation

- **Sections change all the time.** Design is iterative: preliminary sizes, the first checks,
  re-sizing, the client's changes. Each change of a beam's section silently invalidates its
  end connections. The checks then report failures (or, worse, pass on a plate that no longer
  fits the beam), and the 3D model and the shop drawings show bolts outside the web.
- **Agents change sections in bulk.** The MCP prompt `size_members` asks an agent to propose
  new sections for failing members. A proposal that changes forty beams should not leave
  forty stale connections for a human to redo by hand.
- **Editing is delete + create.** There is no command that changes a connection: the
  components panel deletes it and creates it again (`ui-shell/src/app/panels/components.rs`),
  which loses its id, and with it the history of that element in the journal.
- **The bolt diameter rule is code.** `connection_preset` picks 3/4" or 7/8" by comparing the
  beam depth with 350 mm. A fabricator that uses 5/8" on light beams, or metric bolts in an
  industrial plant, cannot change it without a new build, which goes against RFC 0014's
  principle that numbers are the environment's.
- **Choosing a connection per joint does not scale.** A shed has hundreds of beam ends.
  Offices have a standard practice (end plates on column flanges, clip angles on girder webs,
  bolted splices on long rafters) that today has to be applied joint by joint.

### Prior art

Commercial detailing software works this way. In Tekla Structures, for example, a connection
attribute left blank is calculated by the connection from the parts it joins; per-company
tables give default bolt diameters and counts by the depth of the secondary beam; and rule
trees ("AutoConnection" and "AutoDefaults") choose the connection for each joint and then a
named set of attributes by conditions such as profile type or depth. This RFC takes the
**concepts**, not any data or file format: the formats below follow RFC 0010 and RFC 0014,
and every number in the environments stays StructureCraft's own (illustrative, to be reviewed
by a practising detailer).

## Goals and non-goals

Goals:

- A connection stays consistent with its members when they change, without user action, for
  every value the user did not fix.
- Fixed values are respected exactly; when one no longer fits, the model says so (an issue),
  it does not change it.
- The office's practice (which connection where, which bolt for which depth) lives in the
  environment, as data, readable and editable.
- Old files and old commands keep their exact meaning and results.

Non-goals:

- Connection **design**: choosing bolts or thicknesses from the forces is the checks' job
  (and a later RFC: "size connections" like `detailing::design` does for reinforcement). The
  automatic values are *detailing* defaults; the checks verify them.
- New templates. The mechanism applies to the existing ones.
- Re-choosing the template when a member changes (an end plate that should become a clip
  angle). See the open questions.

## 1. Automatic values

### 1.1 The value

A connection's spec keeps every value as a number, as today, and lists beside them the paths
of the values that follow the members:

```json
{"template": "end_plate", "at": "end",
 "plate_thickness": 0.016,
 "bolts": {"bolt": {"standard": "ASTM A325", "diameter": 0.01905},
           "rows": 3, "cols": 2, "pitch": 0.075, "gauge": 0.09},
 "weld": {"type": "fillet", "throat": 0.005, "length": 0.22},
 "auto": ["plate_thickness", "bolts.bolt.diameter", "bolts.rows", "bolts.pitch",
          "bolts.gauge", "weld.length"]}
```

Here the office fixed two bolt columns and a 5 mm throat; everything listed in `auto` follows
the beam. The numbers of the automatic values are their **current** values: every reader (the
checks, the 3D parts, the bill of materials, the drawings, IFC) keeps reading a plain
`ConnectionTemplate` and needs no change. `ConnectionSpec` gains the field
`auto: Vec<String>` (omitted when empty), and `ConnectionTemplate::auto_paths()` lists the
paths each template allows.

In a command, `"auto"` may stand where a number goes, and a size of §1.2 left out means
`"auto"`: `{"template": "end_plate"}` is a complete spec. The planner turns either into an
entry of `auto` and computes the number (§1.3).

### 1.2 Which fields

Phase 1 covers the beam-end shear connections, where section changes matter most:

| Template | Paths that may be automatic | Computed from |
|---|---|---|
| `end_plate` | `plate_thickness`, `bolts.bolt.diameter`, `bolts.rows`, `bolts.pitch`, `bolts.gauge`, `edge`, `weld.length` | supported beam d, bf, tf; detailing table |
| `shear_tab` | `plate_thickness`, `plate_height`, `bolts.bolt.diameter`, `bolts.rows`, `bolts.pitch`, `edge`, `weld.length` | supported beam d, tw, tf; detailing table |
| `clip_angle` | `angle_leg`, `angle_thickness`, `angle_length`, `bolts.bolt.diameter`, `bolts.rows`, `bolts.pitch` | supported beam; angles of the table |

`edge` is optional in its templates: left out, it keeps its default (1.5 hole diameters), as
before; it is automatic (the detailing table's edge of the bolt) only when given `"auto"` or
listed, which the components panel does, so that the plate it draws and the plate the
layout sized agree. `lever` keeps following the bolt when omitted. Later phases extend the
list to `seat_angle`, `bolted_splice`, `gusset_plate` and the base and anchor plates (whose
sizes follow the column), and may give `end_plate` its own `plate_height` and `plate_width`.
Fields that describe a *choice* rather than a size (bolt standard, number of bolt columns, hole
type, weld type and throat, anchor shape, stiffener layout) are never automatic: they are the
template's defaults, the project's settings or the rules' presets.

### 1.3 Computation

`app_api::components::layout(ws, detailing, sizes, fixed) -> Layout` computes the sizes of a
beam-end shear connection from the supported beam's section, the project's detailing table and
plate series, and the values the connection fixes. The values follow in dependency order, each
from the fixed and already computed ones:

1. bolt **diameter**: from `[[bolt_by_depth]]` (§2, phase 3; until then 3/4" up to a 350 mm
   beam and 7/8" above), the nearest of the connection's bolt standard;
2. **pitch**, **edge**, end-plate **gauge**: the detailing table's row of that diameter
   (RFC 0010 §5.1), the gauge limited to `bf − 2·edge`;
3. **rows**: `DetailingTable::rows` (RFC 0010 §5.2), which fills the clear web;
4. **plate height** / angle length: `(rows − 1)·pitch + 2·edge`, rounded up to 10 mm;
5. **plate thickness**: the table's thickness of the diameter, at least the web on a shear
   tab, rounded up to the environment's plate series (`plate_at_least`);
6. **weld length**: the plate height.

A fixed value takes part in the next steps like a computed one: fix the diameter at 7/8" and
the pitch, edge, rows and height still follow the beam, with 7/8" rows. The components panel's
presets come from the same function, so a preset and an automatic connection agree; a new
connection from the panel lists every path of §1.2 as automatic.

**When.** The planner recomputes, after each command of a batch, the automatic values of the
connections on the members the command inserted or changed (and of the connections it changed
itself), and appends the updates to the command's operations
(`app_api::connection_auto::refresh`). Whatever command changed the beam (`set_section`,
`set_member_type`, `set_axis`, an import, a plugin) the connection follows it in the same
transaction, and one undo brings both back. A connection whose recomputed spec would not be
valid is left as it was.

**Why stored values.** Resolving on every read would make every reader (checks, 3D, bill of
materials, drawings, IFC, the UI and external tools reading the file) depend on the
environment's tables and on the members, and change `ConnectionTemplate`'s types. Storing the
current numbers keeps the readers and the file unchanged and puts the dependency in one place,
the planner, through which every change of the model passes already. Changes that are not
element operations (the project's bolt system, an environment's table) do not refresh the
connections by themselves; see the open questions.

### 1.4 When a fixed value no longer fits

Validation gains issues (warnings, they never block a commit) computed from the connection
and its members, only where the value in question is fixed (automatic values fit by
construction):

| Issue code | When |
|---|---|
| `issue.connection_bolts_outside_web` | fixed rows or pitch, and (rows − 1)·pitch + 2·edge exceed the web between the flanges, d − 2·tf − 2·r (r taken as tf) |
| `issue.connection_gauge_outside_flange` | a fixed gauge of an end plate's two columns above bf − 2·edge |
| `issue.connection_plate_thinner_than_web` | a fixed shear tab thinner than the supported web |
| `issue.connection_bolt_too_large_for_leg` | a fixed bolt or leg, the bolt above the largest the detailing table gives that leg (RFC 0010 §5.3) |

They play the role of a status colour on a connection symbol: the user sees which connections
the latest change broke, and the checks still give their verdict.

### 1.5 Editing: `set_connection`

A new command changes a connection in place, keeping its id and mark:

```json
{"op": "set_connection", "connection": "V101-B",
 "params": {"bolts": {"rows": 4}, "plate_thickness": "auto"}}
```

`params` is merged into the stored ones (objects field by field, as JSON Merge Patch, RFC
7396), so it can fix one value or return it to `"auto"` without restating the rest. A value
given a number leaves the `auto` list; a patch that brings its own `auto` list sets it as it
is (an editor sends its values and its list together). The template cannot change through it (that is delete + create, or `connect` again). The planner
validates the merged spec as `create_connection` does, and refuses moving the connection to
an end that already has one. The components panel uses it instead of delete + create,
sending only what its editor changed.

### 1.6 Display

- **Desktop app.** The components panel's editor shows every value; an automatic one has a
  muted "auto" tag. Typing a value fixes it; a small "↺" button returns it to automatic.
- **CLI.** `stcad connection show <f> V101-B` prints the values and marks the automatic
  ones; `--json` gives the spec with its `auto` list. `stcad connection set <f> V101-B
  --params '{…}'` runs `set_connection`.
- **MCP.** `list_elements` gives each connection its stored
  `params`, with the `auto` paths, so an agent can tell what it changes when it changes a
  section.

### 1.7 Compatibility

- Every connection in an existing file has no `auto` list: every value is fixed and nothing
  changes. Every check, drawing and export gives the same result.
- `create_connection` accepts `"auto"` where it accepted a number, and an omitted size field
  of §1.2 means `"auto"` (today an omission is an error, so no valid command changes
  meaning).
- The `.stcad` format does not change: `auto` is one more key of a connection's `params`,
  which older builds keep and ignore (to them every value is fixed).
- `ConnectionSpec` gains a field; `ConnectionTemplate` does not change.

## 2. Bolt diameter by beam depth

The detailing files (RFC 0010 §5) gain a table of the default bolt diameter by the supported
member's depth:

```toml
# detailing-inch.toml
[[bolt_by_depth]]
max_depth = 350.0     # mm, up to and including
d = 19.05             # 3/4"

[[bolt_by_depth]]
max_depth = 610.0
d = 22.225            # 7/8"

[[bolt_by_depth]]
d = 25.4              # 1", above the last max_depth
```

```toml
# detailing-metric.toml
[[bolt_by_depth]]
max_depth = 250.0
d = 16.0

[[bolt_by_depth]]
max_depth = 450.0
d = 20.0

[[bolt_by_depth]]
max_depth = 700.0
d = 22.0

[[bolt_by_depth]]
d = 24.0
```

(Illustrative values. The inch table reproduces today's rule up to a 610 mm beam (3/4" up to
350 mm, 7/8" above: a W310 gets 3/4", a W410 7/8"); above 610 mm it gives 1" where today's
rule keeps 7/8". To be reviewed by a practising detailer.)

- An optional `templates = ["end_plate", "shear_tab"]` limits a row to some templates; a row
  without it applies to all, and the first row that matches wins, so a file can give clip
  angles a smaller bolt than end plates at the same depth.
- `steel_domain::detailing::validate` refuses rows that are not ascending in `max_depth`, a
  missing open-ended last row, and a `d` without its own `[[size]]` row (the pitch and edge
  would not exist).
- `DetailingTable::bolt_for(depth, template) -> f64` reads it; the computation (§1.3, step 1) and
  the panel call it; the constant in `connection_preset` goes.
- The tables of an environment that shares them with another stay identical (the existing
  test of RFC 0014 covers the new rows).

## 3. Connection rules

### 3.1 The joint's situation

Before a rule can match, a joint is described by facts computed from the geometry, the same
way the components panel already finds where two members meet (`meeting_end`, which moves
from `ui-shell` to `app-api`):

| Fact | Values |
|---|---|
| `supported` | the member whose end is connected: its kind (`beam`, `brace`, `column`), section family (`i`, `channel`, `rhs`, `chs`, `angle`, `tee`, `plate`), depth `d`, width `bf` (mm) |
| `support` | what it frames into: `column_flange`, `column_web`, `beam_web`, `beam_end` (in line: a splice), `base` (a column on a footing, slab or pile cap), `concrete` (a wall or a concrete member) |
| `skew` | angle in plan between the supported member and the normal to the support face (degrees) |
| `slope` | the supported member's slope (degrees) |
| `two_sided` | another member frames into the same support at the same point from the opposite side |
| `type` | the member type's name (RFC 0002), e.g. `PURLIN`, `BRACE`, matched with `*` wildcards |
| `level` | the level's name |

### 3.2 The file

A new library kind of the environment, listed in `environment.toml`:

```toml
[libraries]
connection_rules = "connection-rules.toml"
```

```toml
format = 1
kind = "connection_rules"
id = "brazil-default"
name = "Usual connections, buildings and sheds"
source = "StructureCraft, illustrative"
status = "illustrative"

# Presets: named values of a template. Whatever a preset leaves out is "auto" (§1).
[[preset]]
name = "end-plate-2-cols"
template = "end_plate"
params = { bolts = { cols = 2 }, weld = { throat = 0.005 } }

[[preset]]
name = "end-plate-light"
template = "end_plate"
params = { bolts = { cols = 2, bolt = { diameter = 0.015875 } }, plate_thickness = 0.008 }

# Rules, first match wins. `when` lists the facts that must all hold; a range is [min, max].
[[rule]]
name = "Splice of in-line beams"
when = { support = "beam_end", supported = { kind = "beam" } }
template = "bolted_splice"

[[rule]]
name = "Tubular beams"
when = { supported = { family = ["rhs", "chs"] } }
template = "end_plate"
preset = "end-plate-2-cols"

[[rule]]
name = "Two beams into a girder"
when = { support = "beam_web", two_sided = true }
template = "clip_angle"

[[rule]]
name = "Strongly skewed"
when = { skew = [30.0, 85.0] }
template = "shear_tab"

[[rule]]
name = "Light beams on columns"
when = { support = ["column_flange", "column_web"], supported = { d = [0.0, 250.0] } }
template = "end_plate"
preset = "end-plate-light"

[[rule]]
name = "Beams on columns"
when = { support = ["column_flange", "column_web"] }
template = "end_plate"
preset = "end-plate-2-cols"

[[rule]]
name = "Beams on girders"
when = { support = "beam_web" }
template = "shear_tab"

[[rule]]
name = "Column bases"
when = { support = "base" }
template = "base_plate"

# No rule matched: the joint is reported and left without a connection.
```

- **First match wins**, top to bottom, so the order is the office's priority. A flat list was
  chosen over a tree (see the alternatives): each rule reads on its own, and a tree's branches
  are written as rules with more conditions placed earlier.
- A **preset** fixes values; everything it leaves out is `"auto"` and follows the members.
  So the preset says "two columns of bolts, 5 mm welds" and never "IPE300 needs 3 rows": the
  rows come from §1 and §2. Presets by section (one per IPE, HEA…) remain possible with
  `supported.d` ranges, but are discouraged in the file's comments, since they freeze values
  that the automatic ones would keep right.
- Validation of the file (`stcad env validate`): known facts and values, ranges with
  `min ≤ max`, templates that exist, presets that exist and whose template matches the rule's,
  preset params that deserialize for that template.
- A project can have its own rules file (RFC 0014's layers): the last loaded wins, like the
  detailing tables.

### 3.3 Applying the rules: `connect`

```json
{"op": "connect", "members": ["V101", "V102", "P1"], "rules": "brazil-default",
 "replace": false}
```

- Finds every joint among the members given (an end of one touching another), describes it
  (§3.1), runs the rules and plans one `create_connection` per joint that matched, with the
  rule's template and preset (`at` set to the member end).
- `members` empty means the whole model. `rules` omitted means the environment's.
  `replace: false` skips joints that already have a connection; `true` replaces them (delete +
  create, the only case where the template may change).
- The connection records the rule that chose it: `params.rule = "Beams on columns"`. It is
  information only (shown in the properties and in the journal's diff), never re-evaluated by
  itself.
- The dry-run result lists, for every joint, the facts, the rule that matched (or "none") and
  the connection it would create. That list is what the user reviews and what an agent
  reports: "37 joints: 24 end plates (Beams on columns), 9 shear tabs (Beams on girders), 4
  without a rule".
- It is an ordinary command: humans run it directly, agents propose it (`propose_changes`),
  and it is one transaction to undo.

CLI: `stcad connect <f> [--members V101,V102] [--rules ID] [--replace] [--dry-run]`.
Desktop app: an **Auto connect** button in the components panel for the selection, which shows
the dry-run list before applying. MCP: the command through `propose_changes`, and the rules
through `list_catalog`.

## 4. How the three compose: an example

1. The user models a frame of W310 beams on W250 columns and runs **Auto connect**. The rule
   "Beams on columns" gives each beam end an `end_plate` with preset `end-plate-2-cols`: two
   bolt columns and 5 mm welds fixed, everything else `"auto"`.
2. The planner gives each end plate a 3/4" bolt (`bolt_by_depth`: 310 ≤ 350), three rows
   (`DetailingTable::rows` for a W310), the table's pitch, edge and gauge, and a plate
   thickness of the series.
3. The checks fail on two beams; the user (or an agent's accepted proposal) changes them to
   W530.
4. In the same transaction as the section change, their end plates get 7/8" bolts and six rows, a taller
   plate and longer welds; the 3D model, the drawings, the bill of materials and the checks
   all see the new values. The two fixed values (two columns, 5 mm) did not move.
5. Had the user fixed `rows = 3` on one of them, it would keep three rows. They still fit the
   deeper web, so there is no issue; the checks decide whether they are enough. The reverse
   change (W530 → W310 with `rows = 6` fixed) would raise `issue.connection_bolts_outside_web`,
   because six rows no longer fit the shallower web.

## 5. Benchmarks and tests

- `steel-domain`: the `auto` list round-trips, is ignored by readers of the template alone,
  is empty in older files, and refuses paths a template does not allow.
- `app-api`: the computation of each phase-1 template against hand-computed layouts for W200,
  W310, W410, W530 and W610 (the rows of RFC 0010 §5.2's test), inch and metric; a fixed value
  with automatic ones around it; a model with automatic end plates whose beam goes deeper by
  `set_section` gets the new rows with no other command, fixed rows stay; undo restores both;
  with fixed rows that no longer fit, the issue (phase 2).
- Compatibility: the examples and fixtures without `auto` give identical checks, BOM and IFC
  (the smoke test).
- `set_connection`: merge, reset to `"auto"`, refusal of a template change, id kept.
- Rules: each fact computed on small models (flange, web, splice, base, skew 45°, slope 10°,
  two-sided); first-match order; presets merged under `"auto"`; the dry-run list; refusal of
  invalid files by `stcad env validate`.
- `bolt_by_depth`: the inch table gives the same diameters as today's rule for every beam of
  the shipped examples (`examples/mixed-frame.json`, `examples/components.json`), so the smoke
  test's outputs do not change.

## 6. Phases

1. The `auto` list and its computation for `end_plate`, `shear_tab` and `clip_angle`; the
   refresh in the planner; `create_connection` with `"auto"` and omitted sizes; the panel
   creates automatic connections, and a value typed over in its editor becomes fixed.
2. `set_connection`; the app's "auto" tags and reset buttons; `stcad connection show`; the
   MCP fields; the fit issues of §1.4.
3. `[[bolt_by_depth]]` in every environment's detailing files; the constant removed.
4. `connection-rules.toml` (the library kind, validation, Brazil's and the other
   environments' files), the facts of §3.1, `connect` in the CLI, MCP and app.
5. Automatic values for the other templates (seat angle, splices, gussets, base and anchor
   plates).

Phases 1–3 are useful without 4; 4 is useful without 5.

## Alternatives considered

- **Resolve on read** (`Auto<T>` fields, never storing the numbers). This was this RFC's first
  draft. Rejected (§1.3): every reader of a connection, in this repository and outside it,
  would need the members and the environment to read one, and `ConnectionTemplate` would
  change types. A hook on each geometry command, the other fear, is not needed: the refresh
  runs once per command in the planner, whatever the command. The journal records the
  connection's change in the same transaction as the member's, which is what happened.
- **A sentinel number for "automatic"** (such as the most negative integer, as some formats
  do). Rejected: unreadable in the file and in the JSON, and one arithmetic slip turns it into
  a huge real value. The list of paths cannot be mistaken for a size.
- **Omitted means automatic, no `"auto"` string.** Simpler to write, but it cannot express
  "return this field to automatic" in a merge patch. Both are accepted on input (§1.1) and
  stored as an entry of `auto`.
- **Rules as a tree** (nested groups of conditions). More compact for deep decision trees but
  harder to read and to diff; a flat first-match list with explicit conditions covers the
  cases above. A tree can be added later as nested `[[rule.rule]]` without breaking flat files.
- **Rules as plugin code** (RFC 0009). Rejected for the base case: RFC 0014's principle is that
  practice is data. A plugin can still generate connections with `generate`.
- **Presets per section** (one set of values per IPE, HEA, W size). Possible with §3's ranges,
  but discouraged: it freezes values that the automatic ones keep right, and a beam re-sized to
  a section between presets keeps the old preset's values.

## Open questions

1. Should a section change **re-run the rules** for the connections on that member (an end plate
   on a beam now too shallow for two rows might be better as a shear tab)? Proposed: no, but
   the issue of §1.4 suggests `connect --replace` for that member.
2. Should `params.rule` be kept when the user edits the connection with `set_connection`, or
   cleared, since the connection no longer is what the rule made?
3. Base plates follow the **column** and the **forces** (bearing on the concrete): are their
   automatic sizes (phase 5) detailing defaults like the others, or should they wait for a
   connection-design RFC?
4. Do the illustrative `bolt_by_depth` values match Brazilian practice for inch bolts, and
   which metric values do industrial plants use? To be reviewed by a practising detailer
   before the status becomes "verified".
5. Should a change of the project's bolt system or of the environment's detailing tables
   refresh the automatic values of every connection (a `refresh_connections` command, or part
   of `set_detailing_settings`)? Proposed: yes, in phase 3, with `bolt_by_depth`.
6. Should the components panel show the automatic values of the connection being placed live,
   as the user hovers over different beams?
