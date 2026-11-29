# RFC 0001: Editing and deleting levels

- Status: accepted
- Date: 2026-11-29
- Touches: `app_api::Command` (JSON contract shared by the app, the CLI and MCP)

## Summary

Add two commands to the public mutation contract:

```json
{"op": "set_level", "level": "Level 1", "name": "Mezzanine", "elevation": 3.5, "height": 3.2}
{"op": "delete_level", "level": "Level 2"}
```

`set_level` renames a level, moves it, or sets its storey height (the distance up to the next
level). Every field but `level` is optional. `delete_level` removes a level that no element uses.

## Motivation

Until now a level could only be created (`create_level`). A wrong elevation or name meant
editing the file by hand or deleting the members on it. The app's level manager (modelled on
ConstructCraft's Levels dialog: a section of the building beside an editable table, with *Add
above*, *Add below* and *Delete*) needs these operations, and keeping them in the shared
contract gives the CLI (`stcad level set|rm`) and agents (`propose_changes`) the same power.

## Semantics

- **Reference.** `level` accepts a level name, a UUID or a UUID prefix (`Model::resolve_level`).
- **Order is preserved.** A new `elevation` must stay at least 0.01 m away from the levels below
  and above; otherwise the command is refused with the allowed range. Levels are never
  reordered by an edit.
- **What lies on a level moves with it.** Members store absolute coordinates, so moving a level
  also moves every point at its old elevation (within 10⁻⁶ m): member ends, slab and plate
  outline points, footing positions and nodal load positions. Beams on the level move; columns
  ending or starting on it stretch or shorten.
- **Storey height.** `height` is the distance from this level (after `elevation`, if both are
  given) up to the next level. The level above and everything at or above it moves by the
  difference, keeping the storey heights above unchanged. The top level has no height.
- **Names** stay unique and non-empty.
- **Delete** is refused while any element references the level (its error lists up to five of
  them). Deleting the level's elements first, or moving them, is left to the user.
- Everything a command changes is one transaction: one undo restores the levels, members and
  loads together. Results tagged with the old revision become stale as usual.

## Compatibility

Additive: both commands are new tagged variants; existing JSON and `.stcad` files are unchanged,
`FORMAT_VERSION` does not change, and the JSON Schema (`stcad schema`) gains the two variants.

## Alternatives considered

- **Levels as pure datums** (moving a level leaves members where they are). Simpler, but the
  model silently drifts out of alignment; rejected.
- **Level-relative member coordinates.** Would make moving levels trivial, but changes the file
  format and every consumer of member geometry; out of scope.
