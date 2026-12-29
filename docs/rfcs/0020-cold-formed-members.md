# RFC 0020: Cold-formed steel members (NBR 14762 and NBR 6355)

- Status: proposed (phase 1 merged)
- Date: 2026-12-23; amended 2026-12-26 (the module defined by its two standards, the crate renamed
  from `thin-walled` to `cold-formed`, equations and section properties written out) and 2026-12-27
  (equations compared with the standard, the section modulus chosen, the formulas of Annex E) and
  2026-12-29 (the shell reference of 3.3, its tolerance and its range)
- Authors: Sergio Santos de Assis (SSA Engenharia), with Francis Rebouças
- Touches: the crate `cold-formed` (modules `nbr6355`, `buckling` and `nbr14762`);
  `core_bim::{ParametricSection, SectionProperties, ShapeClass}`; the `.stcad` format (a new
  version); `design_codes::Coverage`; `environment` (section properties); `app_api::session` (which
  code checks a member); `environments/brazil/` (`[codes]`, a new profile library); the CLI, the MCP
  server, the desktop app, `i18n` and the release package

## Summary

This RFC adds a module for **steel structures made of cold-formed sections**. Two standards define
it:

- **ABNT NBR 14762:2010**, *Dimensionamento de estruturas de aço constituídas por perfis formados a
  frio*: every check, partial factor and limit;
- **ABNT NBR 6355:2012**, *Perfis estruturais de aço formados a frio — Padronização*: the series, the
  designations, the corner radii and the geometric properties of the sections.

The first version checks single prismatic members of plain channels (U) and lipped channels (Ue):
tension, compression, bending about both axes, shear, their interaction, and deflection. The
resistances in compression and bending follow the direct strength method, which NBR 14762 gives in
its Annex C. That method starts from the elastic local and distortional buckling loads of the
section, computed by the finite strip method with
[`cufsm-rs`](https://github.com/mageaustralia/cufsm-rs), a Rust port of CUFSM. The finite strips are
a means, internal to the module; they are not its subject.

## Motivation

- NBR 14762 is listed as `planned` in the Brazilian environment, and RFC 0003 left cold-formed
  sections for later because they need their own treatment. Purlins, girts, light trusses,
  mezzanines and walkways in Brazil are mostly made of them.
- Thin sections buckle locally and distortionally before they yield. Checking them with
  NBR 8800 as if they were rolled shapes is not valid.
- The direct strength method works on the gross section, so no effective widths are needed. The
  elastic buckling loads depend on the section and the type of loading, not on the member. They
  can be computed once per section and reused in every member and combination.

## 1. The module

### 1.1 What it is, and what it is not

The scope is that of NBR 14762 and is set by **how the section is made** (`Fabrication::ColdFormed`)
and by its series, never by how slender its walls are. It is not a general thin-walled tool:

- a welded or rolled section with slender walls stays with NBR 8800, whatever its slenderness;
- a cold-formed section is checked by this module even when it is stocky and yields before it
  buckles;
- there is no general analysis of thin-walled bars (warping as a seventh degree of freedom,
  distortion along the member, arbitrary open sections);
- buckling loads are not offered as a result on their own, except to explain a check (section 7).

This is why the crate is called `cold-formed`. Phase 1 was merged as `thin-walled`, a name that
described the numerical method and suggested a wider scope.

### 1.2 Organisation

One crate, in the design codes layer, beside `steel-domain` and `concrete-domain`:

| Module of `cold_formed` | Standard | Responsibility |
|---|---|---|
| `nbr6355` | ABNT NBR 6355:2012 | series, designations, corner radius, geometric properties (section 5) |
| `buckling` | input of NBR 14762, Annex C | elastic local and distortional buckling (sections 2 and 3) |
| `nbr14762` | ABNT NBR 14762:2010 | `impl DesignCode`: resistances, limits, notes and calculation record (section 4) |

- `nbr14762` uses the other two; `nbr6355` and `buckling` do not know each other nor the checks.
- The crate depends on `design-codes`, `core-bim` and `steel-domain` (steel grades and the
  `steel.design` extension). `steel-domain` does not depend on it, and nothing of NBR 14762 goes into
  `nbr8800`.
- The section properties are asked for in one place, `environment`, which sends U and Ue to
  `cold_formed::nbr6355` and the other families to `steel_domain::shape::parametric`. The three
  callers of today (`environment::resolver`, `deliverables::section_outline` and the section preview
  of the desktop app) go through it. The catalogs are read by `steel-domain`, which does not know
  `cold-formed`: a cold-formed row holds only its dimensions, and `environment` asks `nbr6355` for its
  properties.
- The type `Section` (family and dimensions, with the rules that refuse an impossible section) is at
  the root of the crate, since `nbr6355` and `buckling` both start from it.

### 1.3 The dependency `cufsm-rs`

- Exact version in the workspace manifest: `cufsm-rs = "=0.4.2"`. It has no dependencies of its
  own and is MIT licensed, like CUFSM.
- Its types appear only inside `cold_formed::buckling`. No other module or crate names them.
- Our validation table (section 8) lives in our repository and runs in our CI. The version is
  changed only in a PR of its own that passes the table.
- If the crate stops being maintained, its license lets us keep a copy inside `cold-formed`
  without changing the other crates.

At version 0.4.2 its 58 tests pass on our side, and it needs no addition for U and Ue sections.

## 2. Elastic buckling: `cold_formed::buckling`

Input: the section dimensions, the elastic constants and the type of loading. Output, in SI:

```rust
pub enum Loading { Compression, MajorBending, MinorBendingWebCompressed, MinorBendingLipsCompressed }

pub struct ElasticBuckling {
    pub local: Mode,
    pub distortional: Mode,
}

pub enum Mode {
    /// The critical load (N) or moment (N·m), its half-wavelength (m) and where it came from.
    Computed { critical: f64, half_wavelength: f64, source: Source },
    /// The section does not have this mode under this loading.
    NotApplicable { reason: Reason },
    /// The mode exists or may exist, but no validated value is available.
    Undetermined { reason: Reason },
}

pub enum Source { Minimum, ConstrainedLength }
```

The adapter converts units and signs, builds the mesh (at least 8 strips in the web), and caches
the result by section, elastic constants, loading and mesh. Going from 8 to 32 strips changed the
minima by 0.1 % at most in our runs, and one signature curve took 0.04 to 0.13 s.

The adapter chooses the half-wavelengths itself: at least 100 per decade, evenly spaced in
logarithm, from the smallest to the largest that matter for the section (20 mm to 4 m in our runs).
The default of `signature_ss` is 100 for the whole curve, about 20 per decade, and it can step over
a shallow minimum: it misses the local one of Ue 250×85×25×6.30 in compression (1 769 kN at
236 mm). In our 480 cases, 20 per decade lost two minima, and 50 and 100 per decade lost none.

## 3. Identifying the buckling modes

### 3.1 Every minimum is classified

The position of a minimum in the curve says nothing about its mode. Each minimum of the
signature curve is classified with the constrained finite strip method (cFSM) into global (G),
distortional (D), local (L) and other (O) participation, and named after the largest of D and L.

The cFSM needs a section with sharp corners. The curve is therefore computed on the section with
its real corner radii, and the classification is made on the sharp-corner section at the same
half-wavelength.

Results for sections common in Brazil (E = 200 GPa, ν = 0.3, inner radius = t, 8 strips). Loads
in kN, moments in kN·m:

| Section | Loading | First minimum | Second minimum |
|---|---|---|---|
| Ue 150×60×20×2.00 | compression | 110.0, L 97 % | 190.6, D 84 % |
| Ue 150×60×20×2.00 | major axis | 24.6, L 95 % | 17.95, D 92 % |
| Ue 150×60×20×2.00 | minor axis, web compressed | 3.10, L 98 % | none |
| Ue 150×60×20×2.00 | minor axis, lips compressed | 12.6, L 95 % | 5.66, D 91 % |
| Ue 300×85×25×2.00 | compression | 47.6, L 98 % | none |
| Ue 300×85×25×2.00 | major axis | 22.5, L 98 % | 27.5, D 92 % |
| U 150×50×3.00 | compression | 227.1, L 98 % | none |
| U 150×50×3.00 | major axis | 19.0, L 99 % | none |

A missing second minimum has more than one meaning in this table. The constrained curve tells them
apart: when only the distortional mode is allowed, Ue 300×85×25×2.00 in compression still has a
minimum, while the plain channels and the web-compressed case have none.

### 3.2 The three states of the distortional mode

| State | When | Effect on the check |
|---|---|---|
| `Computed` | The full curve has a minimum classified as D, or the method of 3.3 gives a value and its validation covers the section | The distortional resistance is checked |
| `NotApplicable` | The pure distortional curve of the cFSM has no minimum either, and the case is one of those listed below | The mode is left out, as C.2 allows when the member does not have it, and a note says why |
| `Undetermined` | Anything else | The member is reported as `check.not_covered`, never as a pass |

The cases of `NotApplicable` in this version:

- **Plain channels.** 9.3 exempts them, except when a panel is attached to the tension flange, which
  is out of scope.
- **Lipped channels bent about the minor axis with the web compressed.** The lips are in tension.
  The standard has no explicit exemption, so this is an interpretation of C.2. In
  106 Ue sections run in the original CUFSM, neither the full curve nor the pure distortional one
  has a D minimum.

### 3.3 When the distortional minimum is missing

In some sections the distortional mode exists but its minimum is hidden by the local and global
branches. Ue 300×85×25×2.00 in compression is one of them. This was seen in every section with a 300 mm web
in the sweep, but other proportions may behave the same way, so the rule does not depend on the
dimensions. The proposed method is:

1. compute the pure distortional curve with the cFSM on the sharp-corner section, and take the
   half-wavelength of its minimum;
2. read the critical load on the full curve of the real section at that half-wavelength.

For that section it gives 106.4 kN at 1 016 mm, where the mode is 77 % distortional. It is not a
detail: with fy = 300 MPa and no global buckling, the characteristic resistance is 134.4 kN for
the local mode and 140.3 kN for the distortional one, only 4 % apart.

Where a minimum exists to compare with, the method can be tested. In the 40 Ue sections run by
Francis it was 0.2 % to 2.4 % above the minimum in compression (30 sections; the other 10 have no
minimum) and at most 0.6 % above it in bending about the major axis (40 sections). The sensitivity is low: taking
2.4 % off the critical load of the example lowers its distortional resistance by 1.2 %.

The rules are:

- a classified minimum always takes precedence over the method;
- the load of the pure cFSM curve is never used as the critical load (it was 7 % to 21 % above
  the minimum of the full curve);
- until the method is validated against an independent reference, **every section without a
  distortional minimum in the full curve** returns `Undetermined`, whatever its dimensions (unless
  it is a case of `NotApplicable`). The validation states the range it covers, and outside that
  range the result stays `Undetermined`.

The independent reference is a shell finite element model in CalculiX, with the same section and the
half-wavelength found in step 1. The scripts are in `tools/shell_reference`, with the results.

**Critical load.** The 14 lipped channels of NBR 6355 without a distortional minimum in compression
were run: every one with a 300 mm web and t up to 4.75 mm. The shell is below the method in all of
them, by 0.2 % at most. The accepted difference is **5 %**, in either direction.

**Range.** The validation covers uniform compression of lipped channels with bw = 300 mm, bf from 85
to 100 mm, D = 25 mm, t from 2.00 to 4.75 mm and inner radius t.

**What the shell does not prove.** It confirms the critical load at a given half-wavelength. The choice
of that half-wavelength comes from the cFSM. Whether the resistance that follows is safe is another
question, and the collapse loads below address it.

**Collapse load.** The same sections were taken to collapse, with imperfections and yielding at
fy = 300 MPa, without global buckling. The table compares the largest load with the characteristic
resistance of Annex C, the lower of the local and the distortional one, without γ. The loads are in
kN, and 50 % and 95 % are the levels of imperfection of Zeinoddini and Schafer (2012). Two senses of
the local imperfection were run, and the lower load is shown.

| Section | Local | Distortional | Collapse, 50 % | Collapse, 95 % | Collapse / resistance |
|---|---|---|---|---|---|
| Ue 300×85×25×2.00 | 134.5 | 140.3 | 172.8 | 171.4 | 1.27 to 1.28 |
| Ue 300×85×25×2.25 | 164.5 | 168.5 | 199.8 | 197.3 | 1.20 to 1.21 |
| Ue 300×85×25×2.65 | 217.2 | 217.1 | 250.0 | 252.9 | 1.15 to 1.16 |
| Ue 300×85×25×3.00 | 267.6 | 262.8 | 293.2 | 300.0 | 1.12 to 1.14 |
| Ue 300×85×25×3.35 | 321.6 | 311.1 | 331.7 | 350.2 | 1.07 to 1.13 |
| Ue 300×85×25×3.75 | 387.3 | 369.3 | 382.5 | 398.1 | 1.04 to 1.08 |
| Ue 300×85×25×4.25 | 474.7 | 445.7 | 446.9 | 447.1 | 1.00 |
| Ue 300×85×25×4.75 | 567.0 | 525.5 | 511.2 | 489.3 | 0.93 to 0.97 |
| Ue 300×100×25×2.65 | 229.0 | 233.9 | 263.0 | 264.8 | 1.15 to 1.16 |
| Ue 300×100×25×3.00 | 282.3 | 282.9 | 312.4 | 318.6 | 1.11 to 1.13 |
| Ue 300×100×25×3.35 | 339.6 | 334.6 | 359.8 | 368.3 | 1.08 to 1.10 |
| Ue 300×100×25×3.75 | 409.3 | 396.8 | 410.3 | 428.1 | 1.03 to 1.08 |
| Ue 300×100×25×4.25 | 502.3 | 478.3 | 480.9 | 486.1 | 1.01 to 1.02 |
| Ue 300×100×25×4.75 | 601.0 | 563.5 | 551.4 | 534.1 | 0.95 to 0.98 |

Up to t = 4.25 mm the section reaches the characteristic resistance or more. At t = 4.75 mm the
collapse load is up to 7 % below it, and still at least 12 % above the design resistance (γ = 1.20).
Ue 300×85×25×6.30 does have a distortional minimum, and collapses at 0.97 of its characteristic
resistance with the imperfections of 75 %. This points to the thick sheet in the model, and not to the
method of this section. The model has one yield stress and no residual stresses, and no published
tests of these sections were found.

### 3.4 When the local minimum is missing

In thick sections the curve may have no minimum classified as L. This happened in 24 of the 424
cases of lipped channels run in the original CUFSM (106 sections, 4 loadings): 17 in bending about
the major axis, 4 about the minor axis with the lips compressed and 3 in compression.

The local mode still has to be checked. In most of these cases it does not lower the resistance,
but in Ue 300×85×25×6.30 in compression, without global buckling, λℓ is 0.81 to 0.87 for fy from 300
to 350 MPa, above the limit of 0.776 of C.3.2. The mode must not disappear silently.

The method is that of 3.3, with the pure local curve of the cFSM: its minimum gives the
half-wavelength, and the critical load is read on the full curve of the real section. The result is
`Computed`, with `Source::ConstrainedLength`. In the 400 cases of lipped channels that do have a
local minimum, it was 0 % to 1.9 % above it. A classified minimum always takes precedence. If the
pure local curve has no minimum either, the result is `Undetermined`.

Unlike in 3.3, the value is used from the start: the comparison above covers all four loadings.
Ue 300×85×25×6.30 is added to the shell reference of 3.3 all the same.

### 3.5 Bending about the minor axis

The two directions are separate loadings, because they do not have the same modes. For
Ue 150×60×20×2.00 the critical moment is 3.10 kN·m (local) with the web compressed and
5.66 kN·m (distortional) with the lips compressed. The sign of the minor-axis moment in each
combination selects the loading.

## 4. The checks: `cold_formed::nbr14762`

`impl DesignCode`, id `nbr14762:2010`, alias `nbr14762`. The clauses were read in the 2010
edition, the one in force.

| Check | Clause | Partial factor |
|---|---|---|
| Limits of width to thickness | 9.1.2, Table 4 | – |
| Tension: yielding of the gross section | 9.6.2 a) | 1.10 |
| Tension: rupture of the net section | 9.6.2 b), c) | 1.35 and 1.65 |
| Compression: global, local, distortional | C.3, with Ne from 9.7.2 | 1.20 |
| Slenderness of compressed members | 9.7.4 | – |
| Bending: lateral-torsional, local, distortional | C.4, with Me from 9.8.2.2 and Annex E | 1.10 |
| Shear | 9.8.3 | 1.10 |
| Bending and shear | 9.8.4 | – |
| Axial force and bending | 9.9 | – |
| Deflection, with the effective inertia | C.5, limits of Annex A | – |

### 4.1 Resistances

The equations the module implements. fy and fu are those of the steel, E = 200 GPa and G = 77 GPa
(they come from the material); A and W are those of the gross section, x is the axis of symmetry of
the channel (the major axis) and y the minor one. W is the modulus for the extreme fibre that yields
first (4.2).

**Compression (C.3)**, γ = 1.20, Nc,Rd = min(Nc,Re; Nc,Rℓ; Nc,Rdist) / γ:

| Mode | Slenderness | Characteristic resistance |
|---|---|---|
| Global | λ0 = √(A·fy / Ne) | λ0 ≤ 1.5: Nc,Re = 0.658^(λ0²)·A·fy; above: Nc,Re = 0.877·A·fy / λ0² |
| Local | λℓ = √(Nc,Re / Nℓ) | λℓ ≤ 0.776: Nc,Rℓ = Nc,Re; above: (1 − 0.15/λℓ^0.8)·Nc,Re / λℓ^0.8 |
| Distortional | λdist = √(A·fy / Ndist) | λdist ≤ 0.561: Nc,Rdist = A·fy; above: (1 − 0.25/λdist^1.2)·A·fy / λdist^1.2 |

Ne (9.7.2), for a section with one axis of symmetry, is the least of:

- Ney = π²·E·Iy / (Ky·Ly)²
- Nexz = (Nex + Nez) / (2·[1 − (x0/r0)²]) · {1 − √(1 − 4·Nex·Nez·[1 − (x0/r0)²] / (Nex + Nez)²)}

with Nex = π²·E·Ix / (Kx·Lx)², Nez = [π²·E·Cw / (Kz·Lz)² + G·J] / r0², x0 the distance from the
centroid to the shear centre and r0² = rx² + ry² + x0².

**Bending (C.4)**, γ = 1.10, MRd = min(MRe; MRℓ; MRdist) / γ:

| Mode | Slenderness | Characteristic resistance |
|---|---|---|
| Lateral-torsional | λ0 = √(W·fy / Me) | λ0 ≤ 0.6: MRe = W·fy; up to 1.336: 1.11·(1 − 0.278·λ0²)·W·fy; above: W·fy / λ0² |
| Local | λℓ = √(MRe / Mℓ) | λℓ ≤ 0.776: MRℓ = MRe; above: (1 − 0.15/λℓ^0.8)·MRe / λℓ^0.8 |
| Distortional | λdist = √(W·fy / Mdist) | λdist ≤ 0.673: MRdist = W·fy; above: (1 − 0.22/λdist)·W·fy / λdist |

About the axis of symmetry, Me = Cb·r0·√(Ney·Nez), with Ky·Ly and Kz·Lz the unbraced lengths.

About the minor axis, Me comes from Annex E:

- Me = (Cs·Nex / Cm)·[j + Cs·√(j² + r0²·Nez/Nex)]
- Cs = +1 when the web is compressed and −1 when the lips, or the free edges of a plain channel, are.
  The shear centre of a channel is on the side of the web.
- Cm = 0.6 − 0.4·(M1/M2), M1 being the smaller and M2 the larger of the moments at the ends of the
  unbraced length. M1/M2 is positive in reverse curvature. Cm = 1 when a moment between the ends is
  larger than M2.
- j = (∫x³ dA + ∫x·y² dA) / (2·Iy) + x0, with x measured from the centroid towards the free edges and
  x0 positive.

`nbr6355` computes j with the other properties, from the same mid-line, so that the corners are arcs
in it too. With sharp corners it equals the closed forms that Annex E gives for U and Ue.

**Shear (9.8.3)**, γ = 1.10, h being the flat width of the web and kv = 5.0 without stiffeners:

| h/t | VRd |
|---|---|
| ≤ 1.08·√(E·kv/fy) | 0.6·fy·h·t / γ |
| ≤ 1.40·√(E·kv/fy) | 0.65·t²·√(kv·fy·E) / γ |
| above | 0.905·E·kv·t³ / (h·γ) |

**Interactions.** Bending and shear without stiffeners: (MSd/M0,Rd)² + (VSd/VRd)² ≤ 1. Axial force and
bending: NSd/NRd + Mx,Sd/Mx,Rd + My,Sd/My,Rd ≤ 1.

**How far these are confirmed.** On 2026-12-27 every expression above, with its limits and partial
factors, was compared with the text of the 2010 edition: 9.6.2, 9.7.2, 9.7.4, 9.8.2.2, 9.8.3, 9.8.4,
9.9, C.3, C.4 and Annex E. None had to change.

The elastic loads were also compared with the finite strip method, for a single half-wave in long
members, where only the global mode is left: Ue 150×60×20×2.00, Ue 200×75×25×2.65,
Ue 300×85×25×6.30 and U 150×50×3.00.

| Elastic load | Length | Largest difference |
|---|---|---|
| Ne | 5 m and 8 m | 0.6 % |
| Me about the major axis | 5 m and 8 m | 0.4 % |
| Me about the minor axis, lips or free edges compressed | 5 m and 8 m | 0.3 % |
| Me about the minor axis, web compressed | 8 m, in the U and the Ue 150 | 1.2 % |

With the web compressed the global moment is high, and in shorter or larger members another mode
comes first, so the comparison is not possible there.

### 4.2 Clauses that need a decision

- Annex C covers concentric compression and bending only. Tension, shear and the interactions
  come from the main text, as the table shows.
- The local mode interacts with the global one (Nc,Re and MRe enter C.3.2 and C.4.2). The
  distortional mode does not.
- **Bending and shear (9.8.4).** The main text uses the moment resistance of 9.8.2.1, the start of
  yielding of the effective section. Annex C replaces 9.8.2 but does not say which value takes its
  place. We use the local resistance of C.4.2 with MRe = W·fy: what the section resists at that
  point. Lateral-torsional buckling depends on the unbraced length, not on the section at that
  point, so it stays out of this interaction and is checked separately. This is our reading, and
  the calculation record says so.
- **Section modulus.** Annex C defines W for the extreme fibre that yields; 9.8.2.2 uses the
  compressed one. About the minor axis they differ when the web is compressed: in Ue 200×75×25×2.65 W
  is 33.8 cm³ for the web and 15.2 cm³ for the free edges. Annex C replaces 9.8.2, so we use its
  definition, in the three modes: the smaller of the two moduli. The same W enters λ0. The
  resistances grow with W, or stay equal where the elastic load governs, so this is never on the
  unsafe side of the other choice (apart from steps of 0.1 % where the expressions of C.4.1 meet).
- **Tension** needs data that the model does not have: holes and the coefficient Ct of the
  connection. Without them, only yielding of the gross section is checked and rupture is reported
  as not covered.
- **Concentrated force on the web** (Annex D) is not in the first version. A member with a
  concentrated load or a support reaction on an unstiffened web gets a `check.not_covered` result
  for it.
- **Exemptions of Tables 11 and 14.** The standard lets the distortional check be skipped in
  9.7.3 and 9.8.2.3 when D/bw is large enough. The mode is computed anyway and the exemption is
  not used, since those clauses belong to the methods that Annex C replaces.

Every step is recorded in the calculation record, with the state and the source of each
elastic buckling load.

### 4.3 Limitations stated in the notes

- The frame analysis takes the loads as applied through the shear centre. The torsion that comes
  from their eccentricity in a channel is not computed.
- The expressions for Me in 9.8.2.2 hold for loads at the shear centre, or in a stabilising
  position. A load in a destabilising position, such as gravity load on the top flange of a beam
  free to twist, is not covered, and the note says so.
- Members with holes, built-up members (9.7.5) and the increase of fy by cold work (Annex B) are
  not covered.

## 5. Sections and data: `cold_formed::nbr6355`

### 5.1 Series

| Series of NBR 6355:2012 | Designation | In this RFC |
|---|---|---|
| Plain channel | `U h×b×t` | yes |
| Lipped channel | `Ue h×b×d×t` | yes |
| Lipped Z, lips at 90° or 45° | `Ze 90`, `Ze 45` | next version (section 9) |
| Angle | `L` | later; reported as not covered |
| Hat | `Cr` | later; reported as not covered |

Dimensions in the designation are out to out, in millimetres: `U 150x50x3` and
`Ue 200x75x25x2.65`. A section that is not in the tables is still accepted, since the shops bend any
size: it has the same properties and checks, and is shown as non-standard.

### 5.2 Model

Two families are added to `ParametricSection`, with the inner corner radius:

```rust
Channel       { h: f64, b: f64, t: f64, r: f64 },
LippedChannel { h: f64, b: f64, d: f64, t: f64, r: f64 },
```

- **Corner radius.** r = t for t ≤ 6.3 mm and 1.5·t above, as in NBR 6355. It is not in the
  designation. A project may give another r: the section is then non-standard, and the radius is
  written at the end, `Ue 200x75x25x2.65 r4`, so that two different sections never share a name.
- **Precision of the thickness.** `ParametricSection` rounds every dimension, and writes it, to
  0.1 mm. That loses the sheet thicknesses of the standard, such as 2.25, 2.65 and 4.75 mm: 2.65 would
  become 2.7, which raises J by 5.7 % in Ue 200×75×25. The two new families round and write to
  0.01 mm. The others stay as they are, so no saved designation changes.
- **Validation.** Web, flanges and lips must have a flat part, and the lips must not meet: the rules
  `cold_formed::Section` already applies. Limits of width to thickness are a check
  (9.1.2), not a reason to refuse the section.
- `ShapeClass` gains `Channel` and `LippedChannel`, and `Fabrication::ColdFormed`, which already
  exists, is set for them.
- `SectionProperties` gains one optional field, `channel`, with the lip, the corner radius, the
  centroid, the position of the shear centre and the elastic modulus about the minor axis for each
  extreme fibre. J and Cw use the existing fields.
- The member's axis stays at the centre of the section's box, as in every family: the drawings do
  not shift a channel to its centroid.
- The `.stcad` format goes up one version, since older builds cannot read the new families. Existing
  projects open unchanged.

### 5.3 Geometric properties

They are computed from the dimensions and never read from a table; the tables of NBR 6355 are the
test (section 8). The section is its mid-line, with thickness t and corners as arcs of radius r + t/2:

| Property | Definition |
|---|---|
| A | t·Σℓ, over the segments and arcs of the mid-line |
| Centroid, Ix, Iy | integrals along the mid-line |
| Wx; Wy for each side | inertia over the distance to the outer face, not to the mid-line |
| J | t³·Σℓ / 3 |
| Shear centre x0 | the pole for which ∫ω·y·t ds = 0, ω being the sectorial coordinate |
| Cw | ∫ω²·t ds, with that pole and ω normalised to zero mean |
| r0 | √(rx² + ry² + x0²) |
| j | (∫x³ dA + ∫x·y² dA) / (2·Iy) + x0, for Me about the minor axis (4.1) |

The same code computes both families, and Z sections later, since nothing in it depends on the shape.
Cw is that of the rounded section, which is lower than the value of the tables (section 8). Units are
SI, as everywhere in the model; the tables show cm, cm², cm⁴ and cm⁶.

### 5.4 Environment

`environments/brazil/` gains two profile libraries, `u-shapes.toml` and `ue-shapes.toml`, with
`fabrication = "cold_formed"`, the designations of NBR 6355:2012 and their nominal dimensions: the
126 plain channels of Table A.2 and the 85 lipped ones of Table A.3. The mass comes from the area, as
in the other families. `U` and `Ue` enter `profile_series`. The steels are entered with their own fy
and fu.

### 5.5 Unbraced lengths

The extension `steel.design` has `lb` and `cb`, and the effective lengths `kx_lx`, `ky_ly` and
`kz_lz` (m). The defaults are the member length and K = 1.0. For Kz, 9.7.2.1 requires 1.0 unless
warping is prevented. The three lengths are accepted only in channels: the checks of the other
sections take K = 1.0 and would not read them.

## 6. Which code checks each member

Today the environment names one steel code, and it checks every steel member. The proposal is
one more key in the environment:

```toml
[codes]
steel = "nbr8800:2008"
cold_formed = "nbr14762:2010"
```

The rule for each steel member:

1. `Fabrication::ColdFormed` with a shape that the cold-formed code covers (`Channel` and
   `LippedChannel` in this version): the `cold_formed` code.
2. Everything else: the `steel` code, as today. Circular hollow sections always stay here, since
   9.1.1 of NBR 14762 sends them to NBR 8800. Rectangular hollow sections also stay here in this
   version.
3. A cold-formed channel in an environment without a `cold_formed` code:
   `check.not_covered`. It never falls back to the `steel` code.

`Coverage` gains the shapes that a code covers, so that the choice is data and not a list in the
session. `stcad check` without `--code` runs both codes, each on its members. With `--code`, only
the members of that code are checked and the others are listed as not covered by it.

## 7. Commands and outputs

- `stcad check` and the MCP tool `run_design_checks` need no new argument.
- `stcad section buckling "Ue 200x75x20x2.65" --loading compression` prints the minima, their
  classification and the state of each mode. `--json` gives the whole curve.
- MCP: `get_section_buckling`, read-only, with the same content.
- Desktop: the properties of the section show the signature curve, with the minima named, and
  the shape of each mode.
- The release package includes `THIRD-PARTY-LICENSES.md` with the MIT notices of CUFSM
  (© 2023 Benjamin W. Schafer) and of `cufsm-rs`. The packaging step in `release.yml` copies it.

## 8. Validation

Every expected value comes from a source other than the code under test, and the source is
written in the test.

| What | Reference | Tolerance |
|---|---|---|
| Signature curve | The original CUFSM, run in Octave | 0.01 % |
| Section properties, except Cw | NBR 6355 tables and hand calculation | 1 % |
| Warping constant Cw | NBR 6355 tables | see below |
| Local buckling in compression | Coefficients kℓ of NBR 14762, Table 10 | see below |
| Distortional buckling with a minimum | The original CUFSM | 1 % |
| Distortional buckling without a minimum | Shell finite elements, CalculiX (3.3) | 5 % |
| Resistances | Published worked examples and hand calculation | 1 % |
| Member in a frame | Independent spreadsheet, from the analysis forces | 1 % |

- **Table 10 as an independent check.** For the 7 U and Ue sections we ran, the finite strip
  value was 1.2 % to 5.9 % above the one from kℓ. The coefficients come from the nominal
  dimensions, and our sections have rounded corners. The test accepts −1 % to +7 % and catches
  gross errors, not small ones.
- **Two sets of values, kept apart.** The results sent by Francis come from `cufsm-rs` itself. They
  are *regression* values: they show that a new version changed something, not that a value is
  right. The *reference* values come from the original CUFSM, run on the same sections.
- **Sections of the table.** It starts with the 40 Ue sections of Francis's sweep, plus plain
  channels. We compared them with NBR 6355:2012: 19 of the 40 are in its Table A.3. The other 21
  (all those of 1.2 mm and 1.5 mm with webs above 100 mm, and those with a 127 mm web, among
  others) are kept for the range of slenderness they cover and marked as non-standard. They
  include Ue 200×75×20×2.65; the standard one is Ue 200×75×25×2.65. The missing
  standard sections are added.
- **Corner radius.** NBR 6355 takes the inner radius equal to t up to 6.3 mm, and 1.5·t above. The
  library follows it.
- **Cw.** The values of the NBR 6355 tables are those of the section with sharp corners: `cufsm-rs`
  gives them to within 0.1 % on that model, in the 9 sections compared. With the real corners Cw is
  lower: by 1.3 % to 21 % over the 211 sections of Tables A.2 and A.3, 4.7 % in the median, and most
  in thick, small ones (U 100×75×8). The checks use the lower value, and the test compares each
  model with its own reference. The distance x0 changes by −1.1 % to +4.4 %.
- **Properties against the tables.** `nbr6355` was compared with the 211 sections of Tables A.2 and
  A.3. With sharp corners, Cw and the position of the shear centre agree in all of them within the
  rounding of the printed values. With the real corners, the area, the centroid, the inertias, the
  elastic moduli and J agree within 0.3 % besides that rounding, and r0, which includes x0, within
  about 1 %. Most of the difference in Ix comes from the expressions of the standard, which write
  0.042 for 1/24. The repository holds a sample of 8 sections.
- **Fixed cases:** Ue 300×85×25×2.00 in compression must never lose the distortional mode
  silently. Ue 300×85×25×6.30 in compression must never lose the local one, and the local minimum
  of Ue 250×85×25×6.30 in compression must be found. A plain channel must return `NotApplicable`.
- **DobraDim** serves as a second opinion, outside the repository. None of its code or results
  is included.

## 9. Out of scope

- **Z sections**, for the next version. Their principal axes are inclined to the web, and the
  analysis works with the major and minor axes of the section without that angle. Restrained and
  free bending also have to be told apart: in the 4 Z sections run by Francis, the local critical
  moment was 37 % to 50 % lower in free bending.
- Purlins with sheeting (Annex F), hat, rack and sigma sections, built-up members.
- Connections (section 10) and concentrated forces on the web (Annex D).
- The effective width and effective section methods. NBR 14762 allows them; the module uses only
  Annex C.
- Sections that are not cold-formed, however slender their walls (section 1.1).

## Phases

Each phase is one or more small PRs, and starts when the previous one is accepted. Phases 1 and
2 may run in parallel.

1. **Elastic buckling** (merged in #70, as `thin-walled`). U and Ue, the classification, the three
   states, the validation against CUFSM, and the license notices in the package. The crate is renamed
   to `cold-formed` with this amendment.
2. **Sections (NBR 6355).** The module `nbr6355`: the two families, the libraries, properties,
   drawing, quantities and the file format. `buckling` becomes a module of the crate.
3. **Tension and compression**, with the choice of code per member (section 6).
4. **Bending, shear, interactions and deflection.**
5. **Integration.** Desktop, CLI, MCP and report, with a portal frame whose bracing is given by
   the user as unbraced lengths. The module stays marked as experimental until this phase ends.

The shell reference for 3.3 is done. Once it is accepted, the sections in its range become `Computed`,
with `Source::ConstrainedLength`, in a PR of its own. Until then they stay `Undetermined`.

## Maintenance

Sergio maintains the crate `cold-formed` and its validation cases. Francis maintains the integration
with the program.

## Open questions

- **Web-compressed bending about the minor axis:** is the interpretation of C.2 in 3.2 accepted?
- **Rectangular hollow sections**, when cold-formed: stay with NBR 8800 or move to NBR 14762 in a
  later version?
