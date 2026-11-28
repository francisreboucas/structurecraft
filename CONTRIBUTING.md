# Contributing

## Language
Everything in the project is in **English**: code, identifiers, comments, docs, tests and commit messages.
Other languages exist only as translations of user-facing text, in `crates/i18n/locales/*.ftl` (`en-US` is the
reference). A parity test (and `stcad i18n check`) fails if a locale is missing a key or has an extra one.

## Where to start
| Profile | Where | Example first PR |
|---|---|---|
| Steel engineer | `crates/steel-domain` | LTB (NBR 8800 Annex G), new connection template |
| Concrete engineer | `crates/concrete-domain` | VRd3/stirrups, deflection with Branson |
| Foreign design codes | new crate `codes-eurocode3` with `impl DesignCode` | EN 1993-1-1 bending |
| Translation | `crates/i18n/locales/*.ftl` | new language (es-ES) |
| CLI/MCP | `crates/cli`, `crates/mcp-server` | `export ifc`, `explain_check` tool |
| Desktop app | `crates/ui-shell` | plan view per level, keyboard shortcuts |
| Numerics | `crates/analysis-engine` | 3D frame solver |

## Rules for design codes (mandatory)
1. Every check reports the code clause in `clause` and uses an i18n key `check.*`.
2. Every simplification is declared in `notes` (key `note.*`), in all locales.
3. Every PR includes a benchmark (a `benchmarks/*.json` model or a unit test) with the reference value and its **source** (worked example, textbook, standard).
4. Do not copy copyrighted text from standards; cite the clause.

## Stable contracts (changes require an RFC in `docs/rfcs/`)
`core_bim::{Element, ElementKind, Op, TxMeta}`, `design_codes::DesignCode`, `app_api::Command` (JSON),
the `.stcad` format (`FORMAT_VERSION` in `crates/core-bim/src/document.rs`) and the MCP tools/resources. New fields use
`#[serde(default)]`; new trait methods come with a default implementation. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Before opening a PR
Add a line to `CHANGELOG.md` under *Unreleased* for user-visible changes.
CI (GitHub Actions) runs the same checks on Linux, Windows and macOS, a build with the minimum
Rust version (1.95), the translation check and `scripts/smoke.sh` (the CLI end to end on the
example in every workspace); run the script locally with `bash scripts/smoke.sh target/debug/stcad target/smoke`.

```bash
cargo fmt --all && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
cargo run -p cli -- i18n check
```

## License of contributions
The project is `GPL-3.0-or-later`. By opening a PR you state that you have the right to submit the code and agree
that it is distributed under that license (*inbound = outbound*). Sign off your commits with `git commit -s`
(Developer Certificate of Origin, <https://developercertificate.org>).

- New dependencies must be GPLv3-compatible (MIT, Apache-2.0, BSD, MPL-2.0, LGPL… yes;
  proprietary, "non-commercial" or GPL-2.0-only licenses no).
- Design-code or catalog crates that are linked into StructureCraft and distributed with it are under the GPL.
  External tools that only talk to it via the CLI, MCP or `.stcad` files are not affected.

## Adding a regional workspace or code
1. Implement the code as `impl DesignCode` (one crate or module per code) with calculation records
   (`CheckResult::with_steps`, ending with the resistance) and benchmark tests with sources.
2. Register it in `Session` (`default_codes`) and list its id in the workspace's `codes` in
   `crates/app-api/src/workspace.rs` (move it out of `planned`).
3. A new region adds a `Workspace` entry (combinations, units, grades, classes, profile prefixes,
   marks) and its `ui.ws.<id>.*` strings in every locale; the workspace test checks the data.

