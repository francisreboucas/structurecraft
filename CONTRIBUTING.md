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
the `.stcad` format (`FORMAT_VERSION` in `crates/core-bim/src/document.rs`), the plugin API (`PLUGIN_API` in
`crates/app-api/src/plugins/manifest.rs`) and the MCP tools/resources. New fields use
`#[serde(default)]`; new trait methods come with a default implementation. See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).

## Before opening a PR
Add a line to `CHANGELOG.md` under *Unreleased* for user-visible changes.
CI (GitHub Actions) runs the same checks on Linux, Windows and macOS, a build with the minimum
Rust version (1.96), the translation check and `scripts/smoke.sh` (the CLI end to end on the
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
2. Register it in `Session` (`default_codes`) and list its id under `[codes]` in the
   `environment.toml` of the environments that use it (move it out of `planned`).
3. A new region is a new environment ([RFC 0014](docs/rfcs/0014-environments.md)): a folder
   `environments/<country>/` with its `environment.toml` (title and translations, units, codes,
   combination engine, materials, marks, weld symbols) and its library files (sections, plates,
   bolts with their `[[assembly]]` sizes, panels, rebar, mesh, detailing with its `[rules]`,
   `materials.toml` with its steel grades and concrete classes, `combinations.toml` with the
   engine's factors and `holes.toml` with the hole sizes). A combination engine or a check is
   code; its numbers are the environment's. An environment is complete: a project uses what its environment offers and nothing
   else, so list every section, grade and bar the region's practice uses. A table shared with
   another region is copied into each folder and the copies must stay identical (a test checks
   it); a name (designation, grade, series id) means one thing in every environment. No code
   changes unless it needs a combination engine or a code this build lacks.
   `stcad env validate environments/<country>` checks it, and the tests of `environment-files`
   and `environment` admit every shipped environment.

## Adding a manufacturer's section table
Section tables are libraries of the environments: `environments/<country>/*.toml` (format 2: see
`crates/steel-domain/src/catalog.rs`), listed in the environment's `[libraries]`. Most
tables are published only as PDF; convert them with `tools/catalog_from_pdf.py` rather than by
hand:

1. `pip install -r tools/requirements-pdf.txt`, then `python tools/catalog_from_pdf.py SPEC PDF --dump`
   to see how the text comes out (column by column, or one line per row).
2. Write a spec in `tools/catalog_specs/` (the Gerdau one is the example): page, mode, the
   designation pattern, the table's columns in order, derived values (e.g. `r = (h - dp) / 2`),
   which columns go to the catalog, and the check tolerances.
3. `python tools/catalog_from_pdf.py SPEC PDF environments/<country>/<name>.toml --stcad <stcad>`. Nothing is
   written until every row passes the cross-checks (nominal mass, area, h = d − 2tf,
   slenderness, W, r); the result is then loaded with `stcad catalog --check`, which checks the
   properties against the dimensions.
4. A row that fails is either a misread value (fix the spec) or an error in the manufacturer's
   table: check it against the PDF and, only then, list it under `[checks.skip]` with a comment.
   Scanned PDFs need OCR first; review every failing row by hand.

An office that only needs a table for its own work does not change the shipped environments:
`stcad env new acme-brazil --from brazil --libraries <folder>` makes an environment of its own
with the tables of the folder, and `stcad project env update <file> --to acme-brazil` moves a
project to it.
5. Mark the file `status = "official"` only for the manufacturer's own table, cite it in
   `source` with its revision, and do not commit the PDF: only the numbers go in.
