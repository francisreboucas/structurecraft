---
title: "Getting started"
---

## Download

Ready-made builds of the desktop app and the CLI for Windows, macOS and Linux are on the
[Download](/structurecraft/docs/download/) page: unpack one and skip to
[Your first model](#your-first-model), using the `stcad` and `structurecraft` of its folder.

## Requirements

To build from the source:


- [Rust](https://rustup.rs) **1.96** or later.
- Git.

## Install from source

```bash
git clone https://github.com/francisreboucas/structurecraft.git
cd structurecraft
cargo install --path crates/cli        # installs `stcad`
cargo install --path crates/ui-shell   # installs `structurecraft` (desktop app)
```

## Your first model

```bash
stcad new demo --name "Demo"           # creates demo.stcad in the brazil workspace
stcad apply demo.stcad examples/mixed-frame.json --intent "Example frame"
stcad check demo.stcad --code nbr8800
stcad --lang pt-BR --units mks check demo.stcad --code nbr6118
stcad log demo.stcad                   # who changed what, and why
```

`stcad new` takes `--workspace brazil | us | eu | in` (see [Regional workspaces](/structurecraft/docs/workspaces/)).
`--intent` is recorded in the journal with the change.

## Open it in the desktop app

```bash
structurecraft demo.stcad
# or, without installing:
cargo run -p ui-shell --release -- demo.stcad
```

Use `--lang pt-BR` in the CLI or the app (`structurecraft --lang pt-BR demo.stcad`) for the
interface and the reports in Portuguese.

## More examples

The `examples/` folder holds command files you can apply to a project:

| File | What it builds |
|---|---|
| `mixed-frame.json` | A steel and concrete frame |
| `components.json` | Bracing, tension rods, a stair, a guardrail and roof panels |
| `concrete-foundations.json` | A wall on a strip footing, columns on pile caps |
| `slab-floor.json` | A floor with concrete slabs |
| `flat-slab.json` | A flat slab |

```bash
stcad apply demo.stcad examples/components.json
stcad analyze demo.stcad
stcad report demo.stcad --out demo.html
```
