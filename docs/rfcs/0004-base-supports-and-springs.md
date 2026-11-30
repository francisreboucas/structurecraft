# RFC 0004: Base support conditions and elastic supports

- Status: accepted (discussed in #20)
- Date: 2026-11-30
- Touches: the analytical model (`analysis_engine::Node`), `analysis_engine::PropertyResolver`,
  the frame solver, member and footing extensions (`analysis.support`, `concrete.footing`) and
  their validation in `app_api::session`. No change to `app_api::Command`, the `.stcad` format
  or the MCP tools.

## Summary

Every column base is today a rigid support: fixed, or pinned for the whole model
(`FrameSolver { pinned_bases }`). This RFC lets each base have its own condition — **fixed**,
**pinned** or **springs** — and derives springs from the footing under a column when its soil is
described by a modulus of subgrade reaction (Winkler). Defaults keep today's results.

```json
{"op": "set_extension", "element": "P1", "key": "analysis.support",
 "value": {"condition": "springs", "k": [null, null, 1.2e8, 4.0e7, 2.5e7, null]}}

{"op": "set_extension", "element": "S1", "key": "concrete.footing",
 "value": {"soil_pressure": 200000, "subgrade_modulus": 3.0e7}}
```

## Motivation

The base condition changes column moments, drifts and the global stability of a structure more
than any other single assumption. Engineers routinely bracket it: rigid base, pinned base and
the soil's real stiffness (kv from plate-load tests or SPT correlations), sometimes with a lower
and an upper kv. Elevated water tanks, light portals and tall slender frames are where this
matters most: a soft foundation increases the sway and the second-order effects (γz, P-Δ,
the next items of the roadmap), and they need it as input.

## Semantics

### Per-column condition (`analysis.support`, on the column)

| `condition` | Meaning |
|---|---|
| `fixed` (default) | the six degrees of freedom of the base are restrained (today's behaviour) |
| `pinned` | translations restrained, rotations free |
| `springs` | each degree of freedom gets the stiffness in `k`: `[kx, ky, kz]` in N/m and `[krx, kry, krz]` in N·m/rad, global axes; `null` = rigid, `0` = free |

The model-wide `pinned_bases` switch stays and applies to bases without `analysis.support`.

### Springs from a footing (`concrete.footing.subgrade_modulus`)

When a column has no `analysis.support` and stands on a footing whose design data give
`subgrade_modulus` ks (N/m³), its base gets Winkler springs over the footing's plan area
B × L (rigid footing):

- vertical: Kz = ks · B · L
- rotations: Krx = ks · B · L³ / 12 and Kry = ks · L · B³ / 12 (L along Y, B along X)
- horizontal translations and torsion: rigid (friction and passive pressure are not modelled)

Order of precedence: `analysis.support` on the column, then the footing's ks, then the model
switch, then fixed.

### Where the stiffness is resolved

`analysis-engine` stays free of the domains: it never reads `concrete.footing`. The
`PropertyResolver` gains a method that returns the base condition of a column,

```rust
fn base_support(&self, column: &Element, model: &Model) -> Option<BaseSupport> { None }
```

(default implementation: `None`, the solver's model-wide setting, i.e. today's behaviour), and
`derive` stores the result in the base node. `app-api`'s resolver implements it: it reads
`analysis.support` and, failing that, looks in `model` for the footing under the column and
turns its `subgrade_modulus` into springs.

### Validation

`set_extension` rejects, with the expected shape in the message, as it already does for
`concrete.footing`:

- `analysis.support`: an unknown `condition`, a `k` that is not six values, negative stiffnesses,
  or `k` with a condition other than `springs`;
- `concrete.footing`: `subgrade_modulus` present and not > 0 (the existing check and its message
  are extended).

### Solver

A spring degree of freedom is left free in the equation numbering and its stiffness is added to
the diagonal of the global matrix. A degree of freedom with `0` is free; the mechanism check
already reports it if nothing else restrains it. Reactions of a spring are −k·u.

### Results

- Joint results of base nodes give the settlement and rotations of the support (already stored
  per combination in `AnalysisResults::nodes`).
- Reactions keep their sign convention; the footing checks use them unchanged.
- The analysis summary lists the base condition of each column (`fixed`, `pinned`, `springs`).
- `SimpleSpanSolver` ignores supports; it warns when a column has `analysis.support` (or a
  footing with `subgrade_modulus`).
- Footing checks: when the eccentricity of the base forces exceeds B/6 or L/6 the footing
  lifts off and linear springs overestimate its rotational stiffness; the check adds a warning
  in that case.

## Limitations

- Column buckling lengths stay K = 1 (le = l). With flexible bases that is unconservative for
  sway columns; the second-order item of the roadmap (γz, P-Δ) is where it gets addressed.
- The footing is rigid and the soil linear and bilateral (see the B/6 warning above).

## Out of scope

- Springs distributed under slabs and walls (Winkler foundation of a raft or of a tank floor):
  they belong to the plate/shell element.
- Tension-only (uplift) springs and other non-linear supports.
- Pile groups and pile caps (their stiffness can be entered by hand as `springs` meanwhile).
- Supports at nodes that are not column bases (beams on bearings): a later extension can reuse
  the same `k` vector on a point support entity.

## Alternatives considered

- **A `Support` element kind** placed at a node. More general (any node, not only column bases)
  but it changes `core_bim::ElementKind`, the file format and the commands; the extension keeps
  the change local and can be migrated later.
- **Springs only from the footing.** Simpler, but many models have no footings yet, or the
  foundation is on piles; the explicit `k` covers those.

## Verification

Benchmarks with closed-form references:

1. Cantilever column of height h on a rotational spring kθ under a top force H:
   δ = H·h³/(3EI) + H·h²/kθ; base rotation H·h/kθ.
2. The same column on a vertical spring under N: settlement N/Kz.
3. Footing B × L with ks: Kz and Krx, Kry from the expressions above, checked through the
   settlement and rotation of a column with axial force and moment.
4. Limits, on a portal frame (a cantilever on kθ = 0 is a mechanism): kθ = 0 reproduces the
   pinned-base portal exactly, and a large finite kθ (e.g. 10⁴ times the column's 4EI/h)
   reproduces the fixed-base portal within a stated tolerance.

## Compatibility

No change to the file format: both settings are extensions, read with `#[serde(default)]`. Models
without them give exactly the same results as today.
