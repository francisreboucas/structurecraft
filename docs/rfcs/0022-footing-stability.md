# RFC 0022: Stability of footings: uplift, overturning and sliding

- Status: proposed (implemented with this RFC)
- Date: 2026-12-27
- Authors: Francis Rebouças (draft prepared with Claude Code, for review), from issue #72
- Touches: `core_bim::DesignCriteria`, `FORMAT_VERSION` 24, `concrete_domain::{footing,
  strip_footing}`, `app_api::Command` (`create_footing`, `create_strip_footing`), the CLI, the
  desktop app, the report, `i18n`

## Summary

Footings and strip footings are checked for sliding, against the friction of the soil given as
design data. The checks of uplift, overturning and sliding take safety factors from the
building's design criteria, 1.5 when none is given.

## Motivation

Issue #72 showed a footing pulled out of the ground that passed. The first step added the uplift
and overturning checks, at the limit of equilibrium: under the characteristic combinations, a
footing on the verge of overturning passed. Nothing looked at sliding.

## Design

```json
{"op": "create_footing", "column": "P1", "b": 1.6, "l": 1.6, "h": 0.5, "material": "C25",
 "soil_pressure": 200000, "friction": 0.5}
{"op": "set_building", "settings": {"criteria":
  {"uplift_safety": 1.5, "overturning_safety": 1.5, "sliding_safety": 1.5}}}
```

With N the axial force at the base (compression positive), G the weight of the footing, H the
horizontal force, e the eccentricity at the underside and μ the friction coefficient:

| Check | Characteristic combinations | Ultimate combinations |
|---|---|---|
| Uplift, when N < 0 | −N ≤ G/FS | −N ≤ γg·G |
| Overturning | e ≤ B/(2·FS) and L/(2·FS) | e ≤ B/2 and L/2 |
| Sliding | H ≤ μ·(N + G)/FS | H ≤ μ·(N + γg·G) |

- γg is the factor of the favourable weight, 1.0 or 0.9 depending on the code. The ultimate
  combinations carry their safety in the actions, so FS does not apply to them. The worst of all
  the combinations, the favourable twins included, is the one reported.
- (B/2)/e is the ratio between the stabilizing moment and the overturning one about the edge.
- `friction` is tan δ, characteristic, above 0 and at most 1. It is design data of each footing,
  in `concrete.footing` and `concrete.strip_footing`. There is no default: with a horizontal force
  and no coefficient, the footing gets a "not checked" result that asks for it.
- The base shears of the members on a strip footing add up as vectors.
- A combination that lifts the footing has no friction to check; the uplift check fails there.
- The safety factors are between 1 and 5.

**The default of 1.5** is a customary value for a global safety factor, not one read from a clause
of the codes supported here. The engineer in charge should confirm it for the project.

`FORMAT_VERSION` goes to 24: an older build refuses a building setting it does not know.

## Results that change

- Uplift and overturning under the characteristic combinations now have a factor of 1.5. A footing
  that passed with less may fail. Setting the factor to 1 gives the previous limit.
- Overturning is reported whenever there is an eccentricity, not only when it fails.
- Footings with a horizontal force and no `friction` gain a "not checked" result.

## Limits

- Soil on top of the footing, passive pressure, cohesion and ground water are not counted. The
  first three are on the safe side; buoyancy is not.
- Under the ultimate combinations the friction coefficient has no partial factor of its own.
- The overturning of strip footings is not checked, and a note says so.
- Pile caps are left out: their piles take the horizontal force.
- The default factors are in the code. They could move to the environments (RFC 0014).

## Verification

By hand, in the tests of `app-api`: the column of issue #72 with uplift, eccentricity and sliding;
the change of governing combination with the safety factor; a strip footing under two columns, one of
them turned by 30°, whose shears cancel or add up.
