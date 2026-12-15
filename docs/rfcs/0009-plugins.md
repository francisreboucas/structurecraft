# RFC 0009: Plugins

- Status: proposed
- Date: 2026-12-02
- Touches: `app_api::{plugins, scripting, Command, components::ComponentSpec, session, export}`,
  `steel_domain::catalog` (plugin catalogs), a new crate `python` (an embedded RustPython
  interpreter), the plugin manifest (format 2) and its stdio protocol, the Python API
  (`import structurecraft`), the CLI (`stcad plugin`, `stcad script`, `stcad export
  --exporter`), the MCP tools (`list_plugins`), the desktop app (a Plugins page, plugin items in
  the components panel, plugin exporters, a Script panel)

## Summary

Today a plugin can only be an external **design code**: a TOML manifest in a folder of
`STCAD_PLUGINS` that names an executable speaking JSON lines on stdin/stdout. This RFC turns
plugins into **packages** that can add five kinds of things, all through the same process
protocol, and gives people a way to install and manage them:

| Contribution | What it adds | Where it shows |
|---|---|---|
| `code` | a design code (as today) | `check`, reports, `explain`, the checks panel |
| `catalog` | section, plate, bolt and panel tables (TOML files, no process) | every picker and lookup |
| `component` | a parametric assembly built from ordinary parts | the components panel, `create_component` |
| `generator` | a one-shot model generator (portal frames, trusses, loads) | `generate` command, CLI, MCP, the panel |
| `exporter` | an output format (another program's input, a spreadsheet, a memo) | `stcad export`, File → Export |

```text
my-trusses/
  plugin.toml        # the manifest
  main.py            # the process (any language)
  catalogs/          # optional TOML catalogs
```

```bash
stcad plugin install ./my-trusses     # copies it into the plugins folder, enabled
stcad plugin list
stcad plugin disable acme-trusses
stcad apply model.stcad - <<< '[{"op":"generate","plugin":"acme-trusses","generator":"warren","params":{"span":12}}]'
stcad export model.stcad model.s2k --exporter acme-trusses:sap2000
```

StructureCraft also embeds a **Python interpreter** (RustPython, written in Rust: nothing to
install). People write scripts against the model (`import structurecraft as sc`), run them
from the CLI or the app's Script panel, and a package can be written as a Python script served by
the same interpreter instead of a separate process:

```python
import structurecraft as sc
for i in range(5):
    sc.run("create_member", kind="column", start=[6 * i, 0, 0], end=[6 * i, 0, 4],
           section={"type": "catalog", "designation": "W200x46.1"}, material="A572-50")
print(len(sc.elements(kind="column")), "columns")
```

The `.stcad` format does not change: what a plugin builds is stored as ordinary operations in
the journal, so a project opens, analyses, checks and exports without the plugin that made it.
Only rebuilding a plugin's component (editing it) and running its generators, exporters and
codes need the plugin.

## Motivation

- Regional details (a manufacturer's purlin system, a local connection standard), firm-specific
  generators and exchange formats with other programs are endless and mostly not general
  enough for the core. Today each one is a pull request in Rust.
- The design-code protocol already proves the model: any language, a crashed plugin does not
  take the app down, and no `unsafe` (forbidden in the workspace).
- `STCAD_PLUGINS` and `STCAD_CATALOGS` are environment variables: hard to set for a desktop
  user, invisible in the app, and with no way to switch one plugin off.

## Packages

A plugin is a folder with a `plugin.toml` manifest (**format 2**):

```toml
format = 2
id = "acme-trusses"            # package id: lowercase letters, digits and '-'
version = "1.2.0"
name = "ACME trusses"
description = "Warren and Pratt trusses with gusset plates"
authors = ["ACME Engineering"]
license = "MIT"
homepage = "https://example.com/acme-trusses"
command = ["python", "main.py"] # needed by codes, components, generators and exporters
catalogs = ["catalogs"]         # files or folders of catalog TOML, relative to the manifest
environments = ["environments"] # environment folders the package ships (RFC 0014, phase 7)

# Since RFC 0014 (phase 7) a package's sections are offered only by the environments it extends.
[[extends]]
environment = "usa"
libraries = ["catalogs"]

# Since RFC 0014 (phase 7) a code is used where an environment names it under [codes]; the
# `workspaces` field this example had is read and ignored.
[[code]]
id = "demo-asd:2024"
aliases = ["demo-asd"]
family = "steel"

[[component]]
id = "warren"
pick = "two_points"            # as the built-in items: beam_end, two_beams, brace_end, column,
                               # two_columns, two_points, supports, or none
discipline = "steel"           # steel | concrete | general
prefix = "TRW"                 # mark prefix of its parts (TRW1, TRW2…)
name = { en-US = "Warren truss", pt-BR = "Treliça Warren" }
description = { en-US = "Chords, diagonals and gussets between two points" }
  [[component.param]]
  key = "depth"
  type = "length"              # length (m) | number | integer | bool | choice | text
  default = 1.2                #   | section | material | panel
  min = 0.3
  label = { en-US = "Depth", pt-BR = "Altura" }

[[generator]]
id = "portal"
name = { en-US = "Portal frame building" }
  [[generator.param]]
  key = "span"
  type = "length"
  default = 20.0

[[exporter]]
id = "sap2000"
name = { en-US = "SAP2000 text (.s2k)" }
extensions = ["s2k"]
needs = ["analysis"]           # analysis | checks: computed and sent with the model
```

Rules, checked when the manifest is read (a broken manifest is reported and skipped, never
fatal):

- `id` matches `[a-z0-9][a-z0-9-]*` and is unique among the loaded packages; the first folder
  wins and later duplicates are reported.
- Every contribution id matches `[a-z0-9_]+` and is unique in its kind inside the package. Its
  global name is `<package>:<id>` (`acme-trusses:warren`); design codes keep their own ids, as
  today, and may not clash with a built-in code.
- `command` (or `script`, see [Python scripting](#python-scripting)) is required as soon as the
  package has a code, component, generator or exporter.
  Relative paths resolve from the manifest's folder; `python` falls back to `python3` and the
  other way round, as today.
- Text shown to people is a map of locales; the app takes the user's locale, then `en-US`, then
  any. Plugins cannot add keys to the `.ftl` files. A design code's records may still use the
  app's own `check.*`, `step.*` and `note.*` keys.
- Parameter types map to widgets in the app and to JSON values in requests: `length` and
  `number` are numbers (lengths in m), `integer`, `bool`, `choice` (one of `choices = [...]`,
  each a string with an optional `labels` map), `text`, and `section`, `material` and `panel`
  strings that the app picks from the workspace's catalogs.

**Format 1** manifests (a lone `*.toml` naming one code) keep working as they do today, so
`examples/plugins/demo-asd` and existing setups are not broken.

## Where plugins live

Packages are looked up, in order:

1. `STCAD_PLUGINS` (an OS path list, as today): each folder may hold format-1 manifests,
   a `plugin.toml`, or package folders.
2. The **plugins folder**: `<config>/StructureCraft/plugins/<id>/`, where `<config>` is
   `%APPDATA%` on Windows, `~/Library/Application Support` on macOS and `$XDG_CONFIG_HOME`
   (or `~/.config`) elsewhere. `STCAD_HOME` replaces `<config>/StructureCraft` (tests, portable
   installs).

`<config>/StructureCraft/plugins.toml` keeps the user's choices:

```toml
disabled = ["acme-trusses"]
```

A disabled package is listed but not loaded: its process never starts and its catalogs, codes,
items and exporters are absent. Packages are read once per process: enabling, disabling,
installing or removing one takes effect at the next start of the app (the Plugins page says so),
because catalogs and the code registry are built once.

Installing copies a package folder into the plugins folder after checking its manifest; it
refuses an id that is already installed unless asked to replace it. Removing deletes the copy
(only packages in the plugins folder can be removed; those of `STCAD_PLUGINS` are disabled
instead). No network access: installing from a URL or a registry is out of scope.

**Trust.** A plugin runs with the user's permissions, like any program they run. Nothing is
loaded until it is installed (or its folder named in `STCAD_PLUGINS`), the Plugins page and
`stcad plugin install` say so plainly, and the app shows which plugin made each component,
check and export.

## Protocol (version 2)

The process starts on the first request to the package and stays alive; one process serves
every contribution of the package. StructureCraft writes one JSON object per line on stdin and
reads one per line on stdout; stderr goes to the app's log. Every request carries
`"protocol": 2` and a `method`; every reply is the method's result or `{"error": "…"}`. A plugin
that answers an unknown method with an error is fine: StructureCraft only sends the methods of
the contributions its manifest declares.

The model, where a request includes it, is the same JSON as `Model`'s serialization (the
`.stcad`'s `model`, in JSON), so a plugin sees exactly what the file holds. Units are SI (m, N,
Pa) everywhere, as in commands.

| Method | Request (beyond `protocol`, `method`) | Reply |
|---|---|---|
| `check_member` | `code`, `element`, `props`, `results` (unchanged) | `{"checks": [CheckResult…]}` |
| `expand_component` | `component`, `params`, `name`, `picks: {members, points}`, `workspace`, `model` | `{"commands": [Command…], "parts": [name…], "non_structural": [name…]}` |
| `generate` | `generator`, `params`, `selection`, `workspace`, `model` | `{"commands": [Command…]}` |
| `export` | `exporter`, `extension`, `workspace`, `model`, `analysis?`, `checks?` | `{"text": "…"}` or `{"base64": "…"}` |

`check_member` gains `code` so that one package can serve several codes; format-1 plugins
ignore it. Requests and replies are size-checked (64 MiB a line) and a reply has 60 s to arrive
(`STCAD_PLUGIN_TIMEOUT` in seconds); a process that times out, dies or answers garbage is
killed, the request fails with the plugin's name in the message, and the next request starts it
again.

## Components

`ComponentSpec` gains one variant:

```json
{"op": "create_component", "name": "TRW1",
 "spec": {"component": "plugin", "plugin": "acme-trusses", "id": "warren",
          "members": [], "points": [[0,0,6],[12,0,6]], "params": {"depth": 1.2}}}
```

Planning sends `expand_component` and treats the reply like the built-in expansion: the
commands are planned one by one on a scratch model, the named parts are tagged with the
component extension (whose `spec` is the plugin spec above), the parts in `non_structural` stay
out of the analysis, and the member loads it adds are remembered for deletion. Commands in the
reply may not create or delete components, run generators or reach elements outside the model
(they are planned like any command, so a bad reference is a planning error). `delete_component`
needs no plugin; editing (delete and create again) does.

`params` are validated against the manifest before the request (unknown keys, types, `min`,
`max`, `choices`) and missing ones take their defaults, so the plugin always receives every
declared parameter.

The components panel shows each package's components in a **Plugins** group of its
discipline, with the package's name as a subtitle, a generic form built from the parameters, and
the same pick-then-apply flow as the built-in items. Numbers are assigned in 9000–9999 in load
order (they are labels, not ids). A component from a plugin that is not loaded shows in the
properties panel with "plugin `acme-trusses` not installed" and can be deleted but not edited.

## Generators

A new command:

```json
{"op": "generate", "plugin": "acme-trusses", "generator": "portal",
 "params": {"span": 20}, "selection": ["P1", "P2"]}
```

Planning sends `generate` with the model and plans the returned commands in order, as one
transaction (the command's intent names the plugin and generator). Generated commands may not
contain another `generate`. Because it is a command, a generator works everywhere commands do:
`stcad apply`, MCP `propose_changes` (the proposal holds the planned operations, so committing it
does not call the plugin again), batches in the desktop app and undo.

`stcad plugin run <file> acme-trusses:portal --param span=20 [--select P1,P2] [--dry-run]` is
the CLI shorthand. The desktop app lists generators in the Plugins group of the components panel
with their form; their result can be undone as one step.

## Exporters

`stcad export <file> <out> [--exporter <package>:<id>]`: without `--exporter`, built-in formats
(`.ifc`, `.dxf`) are used by extension and then the first enabled exporter declaring the
extension; an extension nobody serves is an error that lists the formats available. When the
exporter `needs` analysis or checks, StructureCraft runs them first (checks with the workspace's
codes) and sends the results. The reply's text or bytes are written as they are.

File → Export lists the plugin exporters below the built-in ones, with the package's name.

## Catalogs

A package's `catalogs` files are loaded after the built-in tables and those of
`STCAD_CATALOGS`, in package order, with the same rules (a later designation or series id
replaces an earlier one). `CatalogFile` gains `plugin: Option<String>`, so the profile picker
marks them "from plugin ACME trusses" beside "illustrative", "official" and "user". A package
with only catalogs needs no `command`.

## Python scripting

### The interpreter

A new crate `python` wraps RustPython 0.6 (MIT): the compiler, the native standard library
modules (`math`, `json`, `re`, `datetime`, `random`, `itertools`, `collections`...) and the
pure-Python ones frozen into the binary, so it needs no Python installed and behaves the same on
every platform. No C extensions: `numpy` and the like are not available (a package that needs
them uses a `command` process instead). The interpreter adds about 35 MB to `stcad` and the app.
RustPython 0.6 only builds with its `rustpython-ruff_*` dependencies at 0.16.5, so the crate pins
them with `=` requirements (later 0.16 releases break its API).

The crate knows nothing about StructureCraft: it runs source with a **host**, a Rust object
that answers `_host.call(method, json)` from Python, captures `print` and returns the traceback
of an uncaught exception. `app_api::scripting` implements the host over a `Session`.

### The `structurecraft` module

Every value crosses as JSON (dicts, lists, numbers in SI units), so the Python API is the
command API seen from Python and grows with it:

| Function | Does |
|---|---|
| `model()` | the model as a dict (the `.stcad`'s `model`) |
| `elements(kind=None)` | the elements (`ElementView`: id, name, kind, section, material...) |
| `element(ref)` | one element by name or id |
| `run(op, **fields)` | one command, as one transaction (or part of the open `batch`) |
| `execute(commands, intent=None)` | a list of command dicts as one transaction |
| `batch(intent=None)` | a context manager: every `run` inside becomes one transaction at the end |
| `undo()`, `redo()` | as the app's |
| `analyze()` | runs the analysis; returns the results (per member and combination) |
| `check(code=None)` | runs a design code (every active one when omitted); returns the checks |
| `validate()` | the model's issues |
| `summary()` | the model summary (counts, workspace, revision) |
| `workspace()` | id, units, codes, grades, catalogs |
| `section(designation)` | section properties of a catalog designation |
| `plugins()` | the packages (as `list_plugins`) |
| `args` | the script's arguments (`stcad script run ... -- a b`) |

Transactions carry origin `script` (already in `Origin`), the user as author and the intent
`script <file>` unless given, so the journal shows what a script changed and undo reverts it.
A failing command raises `structurecraft.CommandError` with the planner's message; nothing of
that transaction is applied.

### Running scripts

- **CLI**: `stcad script run <file.stcad> <script.py> [--dry-run] [-- args...]` runs it and
  saves the project when it succeeds (`--dry-run` saves nothing); `stcad script eval
  <file.stcad> "<code>"` for one-liners. Exit status 1 and the traceback on an uncaught
  exception; transactions committed before the exception stay (and are saved), so a script
  that must be all-or-nothing uses `batch`.
- **Desktop**: a **Script** panel (dockable, like the others): an editor, Run (Ctrl+Enter),
  Open/Save `.py`, and the output and traceback below. It runs on the open project; each
  transaction appears in History and undoes like any other.
- **MCP**: not exposed. Agents already have commands; running arbitrary code is not something
  `propose` mode can preview.

Scripts run in the app's process and cannot be interrupted once started (RustPython has no safe
interruption from another thread); a long loop freezes the app until it ends. The panel says
so; scripts that run for minutes belong in the CLI.

### Packages written in Python

A manifest may name `script = "main.py"` instead of `command`. The package is then served by
the embedded interpreter, on a thread of its own: `main.py` is run once, and each request calls
the module-level function named like the method (`check_member(req)`, `expand_component(req)`,
`generate(req)`, `export(req)`) with the request as a dict; its return value is the reply, and
an exception is an `{"error": ...}` reply. Requests and replies are exactly those of the process
protocol, so moving a package between `script` and `command` changes only the manifest. A
script package does not get the `structurecraft` module (it sees the model only through its
requests, like a process). A request that times out abandons that thread and starts a new
interpreter.

## Management surfaces

- **CLI** `stcad plugin`:
  `list [--json]` (id, version, status — enabled, disabled, broken — and what it provides),
  `info <id>`, `install <folder> [--replace]`, `remove <id>`, `enable <id>`, `disable <id>`,
  `check <folder>` (reads the manifest and its catalogs, starts the process if any and sends it
  `{"method": "hello"}`: any JSON reply, an error included, shows that it runs), `run` (generators, above) and `dir` (prints
  the plugins folder).
- **MCP**: a read-only tool `list_plugins` (the same data as `stcad plugin list --json`, with
  each contribution's parameters), so an agent can build `create_component` and `generate`
  commands; `list_catalog` adds the plugin items. Installing and enabling are not exposed to
  agents.
- **Desktop**: File → **Plugins**, a page of the backstage: each package with its name,
  version, authors, licence, folder, what it provides and its status or error; enable/disable,
  remove, "Install from folder…", "Open plugins folder", and a notice when a change needs a
  restart.

## Compatibility

- No change to the `.stcad` format or `FORMAT_VERSION`; new `Command` and `ComponentSpec`
  variants are additions (the JSON schema grows; older builds refuse the new ops by name, as
  with any new op).
- `design_codes::DesignCode` is unchanged; `ExternalCode` moves behind the package loader.
- Format-1 manifests and `STCAD_CATALOGS` keep working.

### Plugin API version

A format-2 manifest says which plugin API it was written for: `api_version = 2`. The plugin API
is what a package may count on, the meaning of the manifest, the request protocol and the
`structurecraft` Python module together (`app_api::plugins::PLUGIN_API`). It goes up when a
released version changes one of them so that a package written for the previous one may no
longer work:

| API | StructureCraft | What changed |
|---|---|---|
| 1 | 0.1.0, 0.2.0 | (first) |
| 2 | 0.3.0 on | RFC 0014 phase 7: `catalogs` offered only where an `[[extends]]` adds them; `workspaces` read and ignored |

A build refuses a package that declares a newer API than it serves (update StructureCraft) or
an older one than `MIN_PLUGIN_API` (the message says what changed). The field is optional, so
manifests written before it load as before; `stcad plugin check` warns when it is missing, and
`stcad plugin info` and the `list_plugins` JSON show it. Format-1 manifests have none.

## Out of scope

- Loading native libraries (`.dll`, `.so`) or WebAssembly: both would need either `unsafe` or a
  large runtime; the process protocol and the embedded interpreter cover the cases above.
- CPython (through pyo3): C extensions and full compatibility, but Python's development files
  on every build machine and the user's Python at run time; RustPython needs neither.
- Interrupting a running script, a debugger, and editor features beyond plain text.
- A plugin registry, downloads and updates, signatures.
- Plugins that draw in the viewport, add panels or ribbon buttons, react to events, or change
  analysis and solvers.
- Translating plugin text through Fluent.

## Alternatives considered

- **Rust crates compiled in** (today's route for codes): best performance and checking, but a
  rebuild and a pull request for every regional detail; it stays the route for what belongs in
  the core.
- **Dynamic libraries**: no stable Rust ABI, `unsafe` everywhere, and a crash takes the app
  down.
- **A plugin per process per contribution**: simpler bookkeeping but many processes for one
  package; one process per package shares its state (a loaded table) across contributions.
- **Storing the plugin's request in the journal and replaying it**: the file would depend on the
  plugin forever. Storing the planned operations, as every command does, keeps projects
  self-contained.

## Verification

- Manifest parsing: every rule above, format 1 and 2, duplicates, bad ids and types (unit
  tests).
- The loader with `STCAD_HOME` in a temporary folder: install, list, disable, remove, `check`
  (unit tests and CLI smoke).
- `examples/plugins/demo-truss` (Python): a component (Warren truss between two points), a
  generator (portal frame bay) and an exporter (a CSV member list). Tests: the component's parts
  are tagged and deleted as one; rebuilding with a new depth changes its parts; the generator's
  members are one undoable transaction and a proposal commits without the plugin; the exporter's
  CSV has one row per member. Skipped without Python, like today's plugin test.
- A project made with the plugin opens, analyses and checks after the plugin is removed.
- A plugin that crashes, hangs (timeout lowered in the test) or replies garbage fails its
  request with a message naming it and the next request restarts it.
- Scripting: every function of the module on the example frame; `batch` makes one transaction
  and a failing command inside it applies nothing; an exception gives the traceback with the
  script's line; `print` is captured; `--dry-run` leaves the file unchanged. The demo-asd code as
  a `script =` package gives the same checks as the process one.
- The smoke script installs the example into a temporary `STCAD_HOME` and runs `plugin list`,
  `plugin run`, `export --exporter`.

## Phases

Each phase is one PR, stacked on the previous one, complete on every surface it touches, with
every new key in every locale.

1. **Packages and management.** Manifest format 2, the loader (plugins folder, `STCAD_HOME`,
   `plugins.toml`), codes and catalogs from packages, protocol version 2 with timeouts,
   `stcad plugin list|info|install|remove|enable|disable|check|dir`, MCP `list_plugins`, the
   desktop Plugins page, the demo-asd example as a format-2 package.
2. **Components and generators.** `ComponentSpec::Plugin`, `Command::Generate`,
   `expand_component` and `generate`, parameter validation, `stcad plugin run`, the components
   panel's Plugins groups and form, `list_catalog` items, the demo-truss example.
3. **Exporters.** `export`, `stcad export --exporter`, File → Export entries, the demo-truss CSV
   exporter.
4. **Python scripting.** The `python` crate, `app_api::scripting` and the `structurecraft`
   module, `stcad script run|eval`, the Script panel, `script =` packages, examples in
   `examples/scripts/` and a script version of demo-asd.
