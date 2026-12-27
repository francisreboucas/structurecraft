# RFC 0021: Load cases that never act together

- Status: proposed (implemented with this RFC)
- Date: 2026-12-27
- Authors: Francis Rebouças (draft prepared with Claude Code, for review), from the proposal of
  Sergio Santos de Assis in issue #74
- Touches: `core_bim::LoadCase`, `FORMAT_VERSION` 22, `design_codes::{nbr8681, combinations}`,
  `app_api::Command` (`create_load_case`, `update_load_case`, `generate_roof_wind`), the CLI, the
  MCP server, the desktop app, the report, `i18n`

## Summary

A variable or wind load case gains an optional `exclusive_group`, a short name. Cases with the same
group never appear in the same combination. A case without a group combines as before, so existing
projects keep their results.

## Motivation

Every variable case accompanies every other one (RFC 0007 left mutually exclusive cases for later).
With one case per wind direction, `1.40G+0.98Q+1.40W1+0.84W2` has the wind blowing along X and Y at
once: a column with 42.0 kN·m about one axis gets 25.2 kN·m about the other as well, and so do the
foundations. The only way out is one model per direction. The states of a tank and the positions of
a crane have the same problem.

## Design

```json
{"op": "create_load_case", "id": "W1", "nature": "wind", "exclusive_group": "wind"}
{"op": "update_load_case", "id": "W2", "exclusive_group": "wind"}
{"op": "update_load_case", "id": "W2", "clear": ["exclusive_group"]}
```

- The group is a name without spaces, on variable and wind cases only. Permanent cases always act,
  and accidental ones already come one at a time.
- Where a combination has "every other variable action", there is now one per choice of a case from
  each group. The leading action takes its own group. A live load with winds W1 and W2 in a group
  leads two combinations, one with each.
- Combinations that end up equal, because the case that differs has a factor of 0 (the wind in the
  quasi-permanent combination of NBR 8681), are written once.
- Both engines (NBR 8681 and partial factors) follow the rule, in every ultimate and service
  combination. The favourable twins have the leading action alone and do not change.
- When groups give several quasi-permanent combinations they are numbered (`ELS-QP1`, `ELS-QP2`).
  The other types were numbered already. Without groups, names and numbers do not change.
- `generate_roof_wind` puts its cases in the group `wind` when they have none: its cases are
  directions by definition.
- When two wind cases can act together, the combinations carry the note
  `note.wind_cases_together`, which suggests the group. It is a note, not a new default: a project
  may have two wind cases that do add up (external and internal pressure).

`FORMAT_VERSION` goes to 22, because an older build would drop the group and combine the cases.

## Limits

- The number of combinations is the product of the sizes of the groups.
- A case belongs to one group. "A only with B" is not covered.
- Leaving out a companion whose effect is favourable (NBR 8681 5.1.4.2) is still open.

## Verification

- The list of combinations with two winds, written by hand, for NBR 8681 and EN 1990; two groups and
  an accidental case together.
- The column of issue #74: 42.0 kN·m about one axis and none about the other.
