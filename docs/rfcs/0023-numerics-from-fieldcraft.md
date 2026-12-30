# RFC 0023: Numerics from FieldCraft: linear buckling, shell elements and section properties

- Status: phases 1, 2 and 3 implemented
- Date: 2026-12-29
- Authors: Francis Rebouças
- Touches: `analysis_engine::{buckling, frame3d, dynamics}`, `app_api::{session, report}`, the CLI
  (`stcad buckling`), the MCP server (`run_buckling`); in phase 2 `analysis_engine::{shell,
  grillage}`, `concrete_domain::slab`, the CLI (`--slabs`), `run_analysis` and the desktop app; in
  phase 3 `analysis_engine::section`, `app_api::section_props`, the CLI (`stcad section`) and the
  MCP server (`section_properties`)
- Roadmap: items 1 and 3

## Summary

[FieldCraft](https://github.com/tangency-labs/fieldcraft) is a finite element application in pure
Rust (solids, shells, heat, fluids), checked against closed forms and published benchmarks. This
RFC lists what of it serves a program that designs buildings, in the order it is worth bringing,
and what does not. It was studied at commit `e0652cf6`.

FieldCraft is MIT OR Apache-2.0, both compatible with this project's GPL-3.0-or-later. Code that
is copied or adapted keeps its copyright notice in `THIRD-PARTY-LICENSES.md` and names its file of
origin; a formulation written again for this engine cites it in the module's documentation. Its
interface crates (`solidcraft-ui-kit`, `solidcraft-theme`, `solidcraft-look`) have a licence of
their own (SolidCraft Brand and Interface Licence) and must not be used.

It is not taken as a dependency: its solver crate needs its model and mesh crates, and works on
meshes of solids rather than on members. The parts below are small and stand on the sparse
solvers this engine already has.

## What is worth bringing

| FieldCraft | What it gives here | Phase |
|---|---|---|
| `solver/buckle.rs` | Elastic critical load factor of the frame per combination: a direct measure of its sensitivity to second-order effects, next to P-Delta and the γz of RFC 0018 | 1 |
| `fem/shell.rs`: MITC4 and MITC3 | Slabs as plates instead of grillages, then walls with openings, cores and tanks (roadmap, item 3) | 2 |
| `solver/section.rs` | Torsion constant, shear centre and warping constant of any outline (Saint-Venant's warping function by finite elements), for the parametric sections that use thin-wall formulas | 3 |
| `tests/oracle` | Its published cases (Scordelis–Lo roof, MacNeal–Harder, NAFEMS) as the acceptance tests of phase 2 | 2 |

## What is not

- Explicit dynamics, contact, rubber, fluids, electromagnetics and heat transfer: outside the
  design of buildings.
- Hexahedral and tetrahedral meshing: the members are bars and the slabs are planar.
- Supernodal Cholesky, block Lanczos and the ordering: `sparse.rs` and `dynamics.rs` do the same
  work for the sizes met here. Worth another look when phase 2 makes the models grow.
- Decks for Abaqus, Nastran and LS-DYNA: no user has asked for them.

## Phase 1: linear buckling (implemented)

(K + λ K_G) φ = 0 for every ultimate combination, K_G being the geometric stiffness of the axial
forces of its first-order analysis. All the loads of the combination grow with λ.

- **On the engine's own frame.** FieldCraft refuses beams in buckling steps, so its formulation is
  used with the geometric stiffness of our P-Delta analysis, integrated with the axial force
  varying along the member.
- **Members are divided in four** for this analysis only. With one element per member, one
  pinned at both ends is 22 % too strong and a clamped one never buckles between its joints. The
  new joints are not merged with others, so diagonals that cross without a connection stay apart.
- **Sway or member.** Each mode tells the share of the joints in its largest translation, and the
  report gives the lowest factor and the lowest one of sway.

Limits, stated in every report: flexural buckling only (lateral-torsional, torsional and local
buckling stay with the design codes); elastic, with the gross stiffness, so for concrete the
factors are too high until the reduced stiffness of RFC 0018 is available; bracing that is not in
the 3D model (the unbraced length given to a code, a slab over a beam) does not hold the members.
No design check uses the factor.

Verified against Euler's cantilever about both axes (10⁻⁴), pinned (10⁻³) and clamped (10⁻²)
struts, a column under its own weight, (qL)cr = 7.837·EI/L² (10⁻³; Timoshenko & Gere), and the
load at which the P-Delta analysis of the same column stops being valid (1 %).

## Phase 2: slabs as shells (implemented)

Each cell of a slab's grid becomes a MITC4 element. A cell cut by an oblique edge, or with a joint
inside it or on its side (a column off the grid lines, the grid of the slab next door), is split
into MITC3 triangles. The joints are those of the grillage, so loads, supports and beams stay as
they are. The elements are assembled with the members, so the modal and buckling analyses take
them too.

It is an option of the analysis: `--slabs shell` in the CLI, `slabs` in `run_analysis`, a choice
in the *Solver* menu of the app, `"slabs"` in a benchmark. The grillage stays the default until
the two have been compared on real projects. Like the solver, the choice belongs to the session
and is not saved in the project.

Decisions:

- **Moments per metre** come from the forces of the elements on one side of a grid line, which
  balance the loads exactly, on both sides in turn. The stresses inside a MITC4 element are
  constant along the span and would miss the peak over a support.
- **Twisting moment.** The design moments are m* = m ± |mxy| in both directions (Wood–Armer). The
  rules' reductions, where the other direction needs no steel, are left out: the result is on the
  safe side.
- **Averaging** stays at 1 m bands (`AVERAGING_WIDTH`), taken along one grid line at a time.
- **Beams keep their axis at the slab's mid-plane**, as with the grillage: no T section, so the
  two models can be compared.
- **In its plane** the slab is a membrane, a diaphragm. The strips of the grillage gave only an
  approximation of it.

Limits: linear elastic, uncracked; P-Delta takes no geometric stiffness of the slab; the shear per
metre next to a column is a peak of the mesh (punching is checked with the column's force).

Verified against Timoshenko's square plates, simply supported (deflection 2 %, moment 4 %) and
clamped (3 % and 6 %), a one-way slab, the same square turned by 45° so that its sides cut the
cells (4 %), rigid-body and constant-curvature tests of both elements, and temperature. Against
the grillage, on the two example floors:

| | Floor on beams (4 × 5 m) | Flat slab (10 × 10 m) |
|---|---|---|
| Reactions | the same | the same |
| Moment at the bottom | +11 to +15 % | −11 % |
| Moment at the top | −2 to −5 % | +7 % |
| Deflection | −7 to −10 % | −4 % |

## Phase 3: properties of any section (implemented)

`analysis_engine::section::properties` takes the points of an outline and of its holes. Area,
second moments, principal axes and elastic and plastic moduli are exact for the polygon. The
torsion constant, the shear centre and the warping constant come from the Saint-Venant warping
function, with six-node triangles refined until the torsion constant settles; the change in the
last refinement is part of the result.

It is reached with `stcad section`, from points in mm (`--outline`, `--hole`) or from the name of
a section, and with the MCP tool `section_properties`. For a named section the values in use are
shown beside the computed ones.

Decisions:

- **The values in use stay the closed forms and the catalogs'.** The finite elements test them;
  they do not replace them.
- **Members cannot take a section given by its points yet.** That needs a new kind of section in
  the model, with its drawings, IFC and code checks.

Limits: one homogeneous material, elastic, gross section. Arcs of named sections are drawn with
short straight sides, so round sections come out up to 3 % smaller.

The closed forms in use against the finite elements (area, second moments and moduli agree
within 1 %):

| Section | Torsion constant | Warping constant |
|---|---|---|
| Welded I, PS 500×250×8×16 | within 3 % | within 2 % |
| Rectangular tube, RHS 200×100×8 | within 3 % | not in use |
| Flat bar, FB 100×12.5 | within 1 % | not in use |
| Channel, U 150×50×3 | within 2 % | within 3 % |
| Lipped channel, Ue 200×75×25×2.65 | within 2 % | within 3 % |
| Rolled I, IPE300 (catalog) | within 4 % | within 3 % |

