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
| `--solver frame`, `frame-pinned`, `frame-pdelta`, `frame-pinned-pdelta` or `simple` | 3D frame with fixed bases (default) or pinned bases, the same with second-order effects (P-Delta), or the didactic simple-span solver |

## Commands

| Group | Commands |
|---|---|
| Projects | `new`, `info`, `building`, `workspaces`, `validate`, `log`, `undo`, `redo`, `merge` |
| Modeling | `apply` (JSON command file), `level`, `grid`, `member`, `load`, `footing`, `wall`, `strip-footing`, `pile-cap`, `slab`, `connection`, `ls`, `catalog`, `schema` |
| Analysis and design | `analyze`, `modal` (modes and response spectrum), `check`, `design`, `combinations`, `truss` (nonlinear truss, standalone JSON) |
| Outputs | `report` (HTML), `export` (IFC4, DXF), `import` (IFC), `drawing` (DXF details), `sheet` (drawing sheets, PDF or DXF), `schedule` (bars), `bom` (materials) |
| Agents | `mcp`, `proposal` |
| Project tooling | `bench` (reference benchmarks), `i18n` (translation checks) |

## Modal and response spectrum analysis

`stcad modal FILE` lists the lowest modes of the 3D frame (`--modes`, 12 by default): period,
frequency and the share of the mass each mode moves in X, Y and Z. The mass is the gravity load
of a mass source divided by g: by default the permanent cases and the self weight; choose it
with `--mass G=1 --mass Q=0.3`.

With `--spectrum FILE.json` it also runs a response spectrum analysis along `--direction`
(`x`, `y`, `z` or `dx,dy,dz`), combining the modes with CQC (`--damping 0.05`) or `--combination srss`:

```json
{ "type": "nbr15421", "ag": 1.47, "ca": 1.2, "cv": 1.7, "r": 3, "importance": 1 }
```

Other spectra: `eurocode8` (`ag`, `soil`, `tb`, `tc`, `td`, `q`, `importance`), `asce7`
(`sds`, `sd1` in g, `tl`, `r`, `importance`) and `table` (`points`: `[[T, Sa], ...]` in s and
m/s²). `--json` gives every mode and the combined base shears, joint displacements and member
end forces; `--shapes` adds the mode shapes.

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

## Drawing sheets

```bash
stcad sheet list demo.stcad                              # what is on each, and what is wrong
stcad sheet export demo.stcad sheets.pdf                 # every sheet in one file
stcad sheet export demo.stcad out/ --format dxf --sheets EST-001,EST-002
```

Print the PDF at actual size (100%) to keep the scale. Sheets are made in the desktop app, or with
`stcad apply` and commands such as `create_sheet`, `place_on_sheet` and `generate_sheets`.
