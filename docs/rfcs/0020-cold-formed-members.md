# RFC 0020: Cold-formed steel members (NBR 14762, direct strength method)

- Status: proposed
- Date: 2026-12-23
- Authors: Sergio Santos de Assis (SSA Engenharia), with Francis Rebouças
- Touches: a new crate `thin-walled`; `steel_domain` (new module `nbr14762`);
  `core_bim::{ParametricSection, SectionProperties, ShapeClass}`; the `.stcad` format (a new
  version); `design_codes::Coverage`; `app_api::session` (which code checks a member);
  `environments/brazil/` (`[codes]`, a new profile library); the CLI, the MCP server, the desktop
  app, `i18n` and the release package

## Summary

StructureCraft checks cold-formed channels (U) and lipped channels (Ue) to ABNT NBR 14762:2010
by the direct strength method (Annex C). The method needs the elastic local and distortional
buckling loads of the section. They come from the finite strip method, through the crate
[`cufsm-rs`](https://github.com/mageaustralia/cufsm-rs), a Rust port of CUFSM. It is used as a
dependency at an exact version, behind an adapter crate of our own.

The first version covers single prismatic members: tension, compression, bending about both
axes, shear, their interaction, and deflection. Z sections come in the next version.

## Motivation

- NBR 14762 is listed as `planned` in the Brazilian environment, and RFC 0003 left cold-formed
  sections for later because they need their own treatment. Purlins, girts, light trusses,
  mezzanines and walkways in Brazil are mostly made of them.
- Thin sections buckle locally and distortionally before they yield. Checking them with
  NBR 8800 as if they were rolled shapes is not valid.
- The direct strength method works on the gross section, so no effective widths are needed. The
  elastic buckling loads depend on the section and the type of loading, not on the member. They
  can be computed once per section and reused in every member and combination.

## 1. Dependency: `cufsm-rs`

- Exact version in the workspace manifest: `cufsm-rs = "=0.4.2"`. It has no dependencies of its
  own and is MIT licensed, like CUFSM.
- Its types appear only inside `thin-walled`. No other crate names them.
- Our validation table (section 8) lives in our repository and runs in our CI. The version is
  changed only in a PR of its own that passes the table.
- If the crate stops being maintained, its license lets us keep a copy inside `thin-walled`
  without changing the other crates.

At version 0.4.2 its 58 tests pass on our side, and it needs no addition for U and Ue sections.

## 2. The adapter: `thin-walled`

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

The independent reference will be a shell finite element model in open-source software, with the
same section and the half-wavelength found in step 1. The models and the scripts go into the
repository.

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

## 4. The code module: `steel_domain::nbr14762`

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

### Limitations stated in the notes

- The frame analysis takes the loads as applied through the shear centre. The torsion that comes
  from their eccentricity in a channel is not computed.
- The expressions for Me in 9.8.2.2 hold for loads at the shear centre, or in a stabilising
  position. A load in a destabilising position, such as gravity load on the top flange of a beam
  free to twist, is not covered, and the note says so.
- Members with holes, built-up members (9.7.5) and the increase of fy by cold work (Annex B) are
  not covered.

## 5. Sections and data

### Sections

Two families are added to `ParametricSection`, with the inner corner radius:

```rust
Channel       { h: f64, b: f64, t: f64, r: f64 },
LippedChannel { h: f64, b: f64, d: f64, t: f64, r: f64 },
```

Dimensions are out to out, in metres. The designations are `U 150x50x3` and
`Ue 200x75x20x2.65`, as in NBR 6355.

`ShapeClass` gains `Channel` and `LippedChannel`, and `Fabrication::ColdFormed`, which already
exists, is set for them. `SectionProperties` gains optional fields: the position of the shear
centre and the elastic modulus about the minor axis for each extreme fibre. J and Cw use the
existing fields.

The `.stcad` format goes up one version, since older builds cannot read the new families. Existing
projects open unchanged.

### Environment

`environments/brazil/` gains a profile library with the sections of NBR 6355:2012. The steels
are entered with their own fy and fu.

### Unbraced lengths

The extension `steel.design` has `lb` and `cb` today. It gains the effective lengths `kx_lx`,
`ky_ly` and `kz_lz`. The defaults are the member length and K = 1.0. For Kz, 9.7.2.1 requires 1.0
unless warping is prevented.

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
| Distortional buckling without a minimum | Shell finite elements, open-source software | to be set with the first results |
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
  2.4 % to 4.3 % lower. The checks use the lower value, and the test compares each model with its
  own reference. On the rounded section, area, inertias and J agree with the tables within 1 %,
  and the position of the shear centre within 1.6 %, which is the tolerance for it.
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
- The effective width and effective section methods.

## Phases

Each phase is one or more small PRs, and starts when the previous one is accepted. Phases 1 and
2 may run in parallel.

1. **Adapter.** `thin-walled` with U and Ue, the classification, the three states, the validation
   against CUFSM, and the license notices in the package.
2. **Sections.** The two families, the NBR 6355 library, properties, drawing, quantities and the
   file format.
3. **Tension and compression**, with the choice of code per member (section 6).
4. **Bending, shear, interactions and deflection.**
5. **Integration.** Desktop, CLI, MCP and report, with a portal frame whose bracing is given by
   the user as unbraced lengths. The module stays marked as experimental until this phase ends.

The shell reference for 3.3 can be done at any time from phase 1 on. Until it is accepted, the
sections without a distortional minimum stay `Undetermined`.

## Maintenance

Sergio maintains the code module, the validation cases and `thin-walled`, which depends closely on
the validation. Francis maintains the integration with the program.

## Open questions

- **Web-compressed bending about the minor axis:** is the interpretation of C.2 in 3.2 accepted?
- **Rectangular hollow sections**, when cold-formed: stay with NBR 8800 or move to NBR 14762 in a
  later version?
- **Tolerance of the shell reference:** which difference is acceptable for the method of 3.3?
