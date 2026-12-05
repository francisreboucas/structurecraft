---
title: "Command line (stcad)"
---

`stcad` works on a project file (`name.stcad`). Run `stcad help <command>` for every option.

## Global options

| Option | Meaning |
|---|---|
| `--lang pt-BR` or `en-US` | Output language (default: the project's language; env `STCAD_LANG`) |
| `--units si`, `mks` or `imperial` | Display units (default `si`) |
| `--json` | Structured JSON output, for scripts |
| `--solver frame`, `frame-pinned` or `simple` | 3D frame with fixed bases (default), with pinned bases, or the didactic simple-span solver |

## Commands

| Group | Commands |
|---|---|
| Projects | `new`, `info`, `building`, `workspaces`, `validate`, `log`, `undo`, `redo`, `merge` |
| Modeling | `apply` (JSON command file), `level`, `grid`, `member`, `load`, `footing`, `wall`, `strip-footing`, `pile-cap`, `slab`, `connection`, `ls`, `catalog`, `schema` |
| Analysis and design | `analyze`, `check`, `design`, `combinations` |
| Outputs | `report` (HTML), `export` (IFC4, DXF), `import` (IFC), `drawing` (DXF details), `schedule` (bars), `bom` (materials) |
| Agents | `mcp`, `proposal` |
| Project tooling | `bench` (reference benchmarks), `i18n` (translation checks) |

## Commands as JSON

`stcad apply` reads a file of commands, the same contract that agents use through MCP
`propose_changes`. Values are in SI units. `stcad schema` prints its JSON Schema.

```bash
stcad schema > commands.schema.json
stcad apply demo.stcad examples/mixed-frame.json --intent "Example frame"
```

## Checks in CI

```bash
stcad check demo.stcad --code nbr8800 --fail-on-error   # exits with 3 if any check fails
stcad check demo.stcad --code nbr8800 --explain V1       # calculation record of one element
stcad report demo.stcad --out demo.html
stcad report demo.stcad --verify demo.html               # exits with 5 if the model changed since
```

## Exports

```bash
stcad export demo.stcad model.ifc
stcad export demo.stcad plan.dxf --plan "Level 1"
stcad export demo.stcad elevation.dxf --elevation A
stcad drawing demo.stcad B1 --out detail-B1.dxf          # reinforcement or shop drawing
```
