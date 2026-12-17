# RFC 0016: Global second order of concrete buildings: reduced stiffness and γz

- Status: proposed
- Date: 2026-12-15
- Authors: Sergio Santos de Assis (SSA Engenharia), with Francis Rebouças
- Touches: `analysis_engine::{frame3d, lib}` (stiffness factors, γz, amplified horizontal
  actions), `app_api::{session, report, workspace}`, `environments/brazil/` (a new
  `stability.toml`), the CLI (`stcad analyze`, `stcad stability`), the MCP server, the desktop
  app's analysis dialog and results, `i18n`
- Roadmap: item 1

## Summary

The P-Delta solver (`frame-pdelta`) works with the gross stiffness EI of every member. For steel
that is close to what NBR 8800 asks; for reinforced concrete it is unsafe, because cracking and
the non-linearity of the material make a concrete frame far more flexible than its gross
sections. NBR 6118 deals with this in two steps that every Brazilian engineer uses:

1. **Reduced stiffness for the global second-order analysis** (15.7.3): slabs 0.3·Ec·Ic, beams
   0.4·Ec·Ic (0.5·Ec·Ic when the top and bottom bars are equal), columns 0.8·Ec·Ic, Ic being the
   gross inertia and Ec the representative modulus of 15.5.1 (the secant modulus Ecs, which may
   be raised by 10 % in the global stability analysis).
2. **The coefficient γz** (15.5.3), from a first-order analysis with those stiffnesses, for each
   combination:

   γz = 1 / (1 − ΔMtot,d / M1,tot,d)

   - M1,tot,d: overturning moment, the sum of the moments of all the horizontal forces of the
     combination (design values) about the base of the structure;
   - ΔMtot,d: the sum of the products of all the vertical forces of the combination (design
     values) by the horizontal displacements of their points of application, from the
     first-order analysis.

   With γz ≤ 1.10 the structure counts as having fixed nodes and the global second-order effects
   may be neglected. Up to γz = 1.30 the final (first + second order) effects may be obtained by
   multiplying the horizontal actions of the combination by 0.95·γz (15.7.2). Above 1.30 the
   approximate process is not valid and a second-order analysis (P-Delta) with the reduced
   stiffness is needed.

This RFC makes both part of the analysis: the stiffness factors as environment data, γz as a
standard result of every analysis of a building, and two ways of getting the design forces
(amplification by 0.95·γz or P-Delta with reduced stiffness).

## Motivation

- Today `frame-pdelta` on a concrete frame under-predicts the second-order effects. In the T04
  benchmark (4 columns 40×40 cm, 12 m, footings on springs, 2 000 kN at the top), P-Delta with
  gross stiffness amplified the top displacement by 1.095 and the γz worked out by hand from the
  linear analysis was 1.089: consistent with each other, but both on the gross EI. With the
  reduced stiffness of 15.7.3 both rise, and that is the number the standard asks for.
- γz is the first thing an engineer looks at in a concrete building and the first thing a
  checker asks for. Without it, StructureCraft cannot be used for the global stability of a
  building, nor of elevated water tanks, whose concentrated mass at the top makes them
  sensitive to second order (in SSA's practice γz is computed before any member is designed).
- The factors are data that change with the code, the edition and the office (some offices use
  0.7 for beams and columns of frames, as the 2003 edition allowed; other codes use other
  values), so they belong in the environment (RFC 0014), not in the solver.

## 1. Data: `stability.toml`

A new file of the environment, read by a `stability` module (RFC 0014: data in files,
calculation in modules).

```toml
kind = "stability"
standard = "ABNT NBR 6118:2023 (Emenda 1:2026)"
verified = false

# Representative modulus for the global analysis (15.5.1): the secant modulus of 8.2.8, which
# may be raised by 10 % when the structure is treated as a whole.
modulus = "ecs"
modulus_factor = 1.10

# Stiffness factors for the global second-order analysis (15.7.3), applied to Ec·Ic with Ic the
# gross inertia (with the effective flanges, when modelled). Only the second-order analysis and
# γz use them; the first-order design forces keep the stiffness of the model.
[factors.concrete]
slab = 0.3
beam = 0.4
beam_symmetric = 0.5     # As' = As
column = 0.8
wall = 0.8               # structural walls (pilares-parede) count as columns
brace = 0.8

# Steel and other materials: no reduction from this file (NBR 8800 has its own approach).
[factors.other]
all = 1.0

# Limits of γz (15.5.3 and 15.7.2).
[gamma_z]
fixed_nodes = 1.10       # up to here the global second-order effects may be neglected
amplification = 0.95     # the horizontal actions are multiplied by amplification·γz
amplification_max = 1.30 # above this the approximate process is not valid
min_storeys = 4          # γz and the factors of 15.7.3 hold for frames of at least 4 storeys

# Below min_storeys, when the compressive force in the vertical members is small
# (Nd < light_axial · Ac · fcd), the stiffness reduction has to be assessed case by case
# (15.7.3, last paragraph, as rewritten by Amendment 1:2026).
light_axial = 0.10
```

An office that works with other factors copies the environment and edits the file; nothing in
the code changes. Each factor is reported with the analysis, so that a checker sees which ones
were used.

## 2. Analysis

### 2.1 Stiffness for the global analysis

A new option of the frame solver, `stability: Option<StabilityData>`, changes only the bending
stiffness (EI about both axes) of each piece for:

- the first-order analysis that γz is computed from (section 2.2), and
- the P-Delta iterations (section 2.3),

with the factor of its material family and kind: strips of the slab grillage take `slab`;
beams take `beam`, or `beam_symmetric` when their designed reinforcement has As' = As (a beam
not yet designed takes `beam`); columns, walls and braces take theirs. Axial and torsional
stiffness are not changed. The modulus is that of the material times `modulus_factor` when
`modulus = "ecs"`.

The first-order analysis used for the design forces of the members is not changed: the reduced
stiffness is only for the global stability (15.7.3, last sentence: the values may not be used
for local second-order effects).

### 2.2 γz

For each ultimate combination with horizontal actions, from the first-order analysis with the
reduced stiffness:

- the **direction** of the combination is that of the resultant of its horizontal forces in
  plan; γz is computed in that direction, and the report also gives it in X and Y when the
  combination has components in both;
- **M1,tot,d** = Σ Fh,i · (zi − zbase), with Fh,i the component, along that direction, of every
  horizontal force (nodal forces and member loads lumped to their nodes, design values), zi its
  height, and zbase the level of the base of the structure (the top of the foundations, taken
  as the lowest supported node);
- **ΔMtot,d** = Σ Pi · ui, with Pi every vertical force of the combination (design values,
  self-weight included, member and panel loads lumped to their nodes) and ui the horizontal
  displacement of its point of application along the same direction;
- γz = 1 / (1 − ΔMtot,d / M1,tot,d); when ΔMtot,d ≥ M1,tot,d the structure is unstable and the
  result says so.

The result per combination is `{gamma_z, direction, m1, delta_m, class}`, with `class` one of
`fixed_nodes` (γz ≤ 1.10), `amplify` (1.10 < γz ≤ 1.30) and `second_order` (γz > 1.30).
Warnings:

- fewer than `min_storeys` storeys with columns (levels counted from the base): γz and the
  factors are outside their field of validity; if, in addition, any vertical member has
  Nd < `light_axial`·Ac·fcd, the warning says the reduction must be assessed case by case;
- a combination with no horizontal action has no γz (it is not listed).

### 2.3 Design forces with second order

A building setting (RFC 0013), `global_second_order`, with three values:

- `none` — first order only; γz is still computed and reported, and the analysis warns for every
  combination with γz > `fixed_nodes`.
- `gamma_z` (default for the Brazilian environment) — for each ultimate combination with
  γz > `fixed_nodes`, the horizontal actions of that combination are multiplied by
  `amplification`·γz and the combination is solved again (first order, model stiffness). If
  γz > `amplification_max` the analysis stops for that combination with an error that tells the
  user to choose `p_delta`.
- `p_delta` — each ultimate combination is solved by the P-Delta iteration of `frame3d` with the
  reduced stiffness of 2.1. Serviceability combinations stay first order.

The amplified or P-Delta forces replace the first-order ones in the ultimate combinations, so
that member design reads them without change. The report states, per combination, which method
gave its forces.

## 3. Commands and outputs

- `stcad analyze` gains `--second-order none|gamma-z|p-delta` (overriding the building setting)
  and prints a γz table after the combinations: combination, direction, M1,tot,d, ΔMtot,d, γz,
  class.
- `stcad stability FILE` runs only the γz analysis and prints the table with the factors used;
  `--json` gives it structured, for the MCP server (`get_stability`).
- The analysis report (`app_api::report`) gets a section "Global stability (NBR 6118 15.5.3)"
  with the table, the factors and the warnings.
- Desktop: the analysis dialog gets the setting; the results show γz per combination, coloured
  by class.
- The old solver name `frame-pdelta` keeps working and means `p_delta` with the factors of the
  environment (gross stiffness when the environment has no `stability.toml`, with a warning).

## 4. Benchmarks

To be added to `benchmarks/` with the PR:

1. **Cantilever column, hand calculation.** One column with a vertical and a horizontal load at
   the top: γz from the closed-form first-order displacement with 0.8·Ec·Ic, and P-Delta
   compared with the exact amplification already tested in `frame3d`.
2. **T04 tower** (the SSA benchmark already in the suite): γz with gross and reduced stiffness,
   both worked out by hand from the linear results, and the amplified forces by 0.95·γz
   compared with P-Delta.
3. **Multi-storey frame** (at least 4 storeys, beams and columns): γz compared with the value
   given by a commercial program on the same model with the same factors; tolerance 1 %.
4. **Elevated water tank** on columns with a concentrated mass at the top, a case where γz is
   close to the limits.

## 5. Out of scope

- The parameter α (15.5.2).
- Local second-order effects of columns (15.8), which the NBR 6118 column check already treats.
- Global imperfections (11.3.3.4.1): if they are added later as horizontal actions, γz and the
  amplification take them in like any other horizontal action.
- Steel buildings: NBR 8800's own method (reduced stiffness 0.8·EI and notional loads) is a
  separate module that can read the same file.
- Physical non-linearity by moment–curvature relations (a "rigorous" analysis).

## Phases

1. `stability.toml`, the reduced stiffness and γz in the analysis results and report (no change
   to the design forces); benchmarks 1 and 2.
2. `global_second_order` with `gamma_z` and `p_delta`, the CLI options and the desktop;
   benchmarks 3 and 4.

## Open questions

- Should `gamma_z` be the default for every concrete building, or should the default stay
  `none` with the warning, leaving the choice to the user?
- Ultimate combinations only, or also the frequent combination used for the displacement limits?
  The standard ties γz to the design values of the ultimate combinations; this RFC follows it.
