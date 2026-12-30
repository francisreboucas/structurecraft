# RFC 0023: Numerics from FieldCraft: linear buckling, shell elements and section properties

- Status: phase 1 implemented; phases 2 and 3 proposed
- Date: 2026-12-29
- Authors: Francis Rebouças
- Touches: `analysis_engine::{buckling, frame3d, dynamics}`, `app_api::{session, report}`, the CLI
  (`stcad buckling`), the MCP server (`run_buckling`); in phase 2 `analysis_engine::grillage` and
  the slab results the concrete codes read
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

## Phase 2: slabs as shells (proposed)

A cell of a slab's grid becomes a MITC4 element, and one cut by an oblique edge MITC3 triangles,
on the joints the grillage already has: loads, supports and beams stay as they are. It is an
option of the analysis, off by default, until it has been compared with the grillage on real
projects, because it changes the design moments:

- the moments per metre come from the elements, with the twisting moment, which the design has to
  add to both directions (Wood–Armer); the grillage leaves it in the strips' torsion;
- Poisson's effect appears, which the grillage does not have.

To be decided before it is written: the averaging over supports (`AVERAGING_WIDTH`), and whether
beams keep their axis at the slab's mid-plane.

## Phase 3: properties of any section (proposed)

A port of `solver/section.rs` over a small planar triangulation, used where a parametric section
has no closed form, and as a test of the closed forms in use.
