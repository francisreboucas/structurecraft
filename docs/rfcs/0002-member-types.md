# RFC 0002: Member types

- Status: accepted
- Date: 2026-11-29
- Touches: the `.stcad` format (version 7), `core_bim::{Model, Element, Entity}`,
  `app_api::Command`

## Summary

Members get **types**, as in BIM tools (Revit families and types, ConstructCraft's Type
Properties): a type holds what members of one kind share — material and section — under a name,
and is edited in one place.

```rust
pub struct MemberType { id, name, kind: MemberKind, material: MaterialRef, section: SectionRef }
// Model::member_types: BTreeMap<Id, MemberType>   Element::member_type: Option<Id>
```

New commands:

```json
{"op": "create_member_type", "name": "V-principal", "kind": "beam", "material": "A572-50", "section": {"type": "catalog", "designation": "W310x32.7"}}
{"op": "set_member_type", "member_type": "V-principal", "name": "V1", "material": "A36", "section": {…}}
{"op": "duplicate_member_type", "member_type": "V-principal", "name": "V-secundária", "elements": ["B3", "B4"]}
{"op": "set_element_type", "element": "B3", "member_type": "V-principal"}
{"op": "delete_member_type", "member_type": "V-secundária"}
{"op": "assign_member_types"}
```

and `create_member` gains an optional `member_type`.

## Motivation

Changing the profile of every main beam meant selecting them by hand and changing each section.
With types, the Type Properties dialog (modelled on ConstructCraft's) changes the type once and
every member of it follows, in one transaction and one undo. Types also give the model a
vocabulary ("V-principal", "P-canto") that schedules and reports can group by.

## Semantics

- **Type parameters** are the kind, the material and the section. Rotation and end releases stay
  per member (instance parameters), as in Tekla and Revit.
- **Members keep a copy** of their type's material and section, so analysis, design checks,
  drawings and exports read a member alone and do not change. Commands keep the copies in step;
  `validate` reports a member that differs from its type (`issue.type_mismatch`) and a member
  pointing at a missing type (`issue.dangling_ref`).
- **Every new member is typed.** `create_member` takes the named `member_type` (its material and
  section then win over the ones given), or else the type of its kind with that material and
  section, created when there is none. Default names read "Beam W250x25.3 A572-50" in the
  project's language, made unique.
- **`set_section` on a typed member** moves it to the type of its kind with the new section
  (created when there is none): the member changes, the type it left does not.
- **`set_member_type`** renames a type and/or changes its material or section; every member of
  the type gets the new material and section in the same transaction. Material and section must
  suit each other (steel ↔ catalog profile, concrete ↔ rectangle).
- **`duplicate_member_type`** copies a type under a new name; the listed members (of the same
  kind) switch to the copy. **`set_element_type`** gives one member another type of its kind.
- **`delete_member_type`** is refused while members use the type.
- **Names** are unique and non-empty.
- **`assign_member_types`** gives every untyped member the type of its kind, material and
  section, creating types as needed — the path for files written before types. The app runs it
  when Type Properties is opened on a project without types.

## Compatibility

- Format 7: older builds refuse the file (they would drop the types). Older files open
  unchanged: their members are untyped until `assign_member_types` (or an edit) types them.
- The JSON contract is additive: new commands, and an optional field on `create_member`.
  Batches replayed from older journals keep working; members they create are typed.
- The undo journal records type inserts and updates like any other entity.

## Alternatives considered

- **Derived types, UI only** (group members by kind, material and section). No format change,
  but no names, no empty types and no Rename; rejected for the editing model users expect from
  BIM tools.
- **Members referencing a type without a copy of its data.** Leaner files, but every consumer of
  a member (solver, codes, drawings, IFC) would have to look the type up; rejected for this
  version.
