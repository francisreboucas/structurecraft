# en-US — reference locale. Every key here must exist in all other locales (see test `parity`).
# Syntax: simple Fluent subset — key = text with { $arg }.

## Consistency issues
issue.none = No consistency issues.
issue.zero_length = Element { $element } has zero length.
issue.missing_level = Element { $element } references a level that does not exist.
issue.bad_area = Element { $element } has an invalid outline or thickness.
issue.dangling_ref = { $element } references missing entity { $target }.
issue.duplicate_name = The mark { $name } is used by more than one element.
issue.unknown_case = Load case { $case } does not exist.

## Design checks
check.bending = Bending
check.shear = Shear
check.deflection = Deflection
check.compression = Compression (flexural buckling)
check.bending_ductility = Bending (ductility x/d ≤ 0.45)
check.reinforcement = Required vs provided As
check.shear_strut = Shear (compression strut VRd2)
check.axial = Centered compression

## Assumptions (shown to the user — never hide simplifications)
note.braced_compact = Compact section, laterally braced (LTB not checked).
note.web_compact = Compact web (Cv = 1).
note.q_equal_one = No local buckling (Q = 1.0).
note.k_equal_one = Effective length factor K = 1.0.
note.single_reinforcement = Singly reinforced section.
note.as_required_reported = Reinforcement not defined: required As is reported.
note.elastic_uncracked = Elastic, uncracked deflection (no creep) — preliminary.
note.no_slenderness = Minimum eccentricity and second-order effects not considered.
note.as_min_assumed = Minimum longitudinal reinforcement (0.4% Ac) assumed.

## Status
status.pass = OK
status.fail = FAIL
status.na = N/A

## Reports
report.element = Element
report.check = Check
report.demand = Demand
report.capacity = Capacity
report.utilization = Ratio
report.status = Status
report.clause = Clause
report.solver = Solver
report.assumptions = Assumptions:
report.summary = { $total } checks, { $fail } failing.

## Commands (command palette)
cmd.create_level = Create level
cmd.create_member = Create member (beam/column/brace)
cmd.set_section = Change section
cmd.rename = Rename / set mark
cmd.delete_element = Delete element
cmd.add_member_load = Add distributed load
cmd.set_extension = Set domain data (rebar, …)
cmd.analyze = Run analysis
cmd.check = Run design checks
cmd.validate = Validate model
cmd.undo = Undo
cmd.redo = Redo
