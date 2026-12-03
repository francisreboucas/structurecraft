# RFC 0011: Reinforcement geometry: bends, hooks, anchorage, laps and welded mesh

- Status: implemented (phases 1–6, 2026-12-03)
- Date: 2026-12-03
- Touches: `concrete_domain::{material, reinforcement, slab, wall, footing, pile_cap,
  strip_footing}` and new modules `bars`, `bending`, `anchorage`, `mesh`; the catalog format
  (new kinds `rebar_series`, `mesh_series`, and concrete tables in the `detailing` kind);
  `app_api::{drawings (bar schedule), bom, export (IFC, a new BVBS writer), report,
  model_solids, Command, Workspace, session}`; `core_bim` project settings (the `.stcad`
  format, version 13); the CLI (`stcad bars`, `stcad export *.abs`); MCP (`list_catalog`, the
  model summary); the desktop app (reinforcement properties, the 3D view, the level-of-detail
  switch)

## Summary

The reinforcement of a concrete element today is a list of bar sets: count and diameter of the
bottom and top bars, diameter and spacing of the stirrups, a cover. The bar schedule turns that
into straight bars as long as the element, and closed stirrups with two hooks of 10 ϕ. There is
no anchorage into the supports, no lap where a bar is longer than the 12 m it is sold in, no
splice of a column's bars at each floor, no bend radius, no shape. The steel quantities are
short, the schedule cannot go to the bending shop, and the 3D view does not draw the bars.

RFC 0010 did this for steel connections: the checks already knew the numbers, and the model
was made to follow them. This RFC does the same for reinforcement. A bar becomes a **shape**
(straight, L, U, closed stirrup, tie, cranked bar…) with its **bends** around the code's
mandrel, **hooks** of the code's kinds and extensions, a **cut length** computed from that
geometry, **anchorage** into the supports and **laps** where bars meet, all from tables per
code; slabs and walls can take **welded mesh** instead of loose bars.

| Topic | Today | Proposed |
|---|---|---|
| Steel grade | CA-50 hard-coded (`FYK = 500 MPa`) | a **rebar series** per region (NBR 7480: CA-50 and CA-60, the grades used in Brazil; ASTM A615/A706; B500 A/B/C; IS 1786 Fe 415/500/550) with diameters, mass, surface (plain, indented, ribbed), fyk, stock lengths |
| Bends | none (stirrup corners drawn at a 2.5 ϕ radius) | **mandrel diameters** by code, grade, diameter and use (main bar, stirrup or tie, bent-up bar or frame corner) |
| Hooks | two 10 ϕ hooks on every stirrup and tie | **hook kinds** 90°, 135°, 180° with the code's straight extension, on main bars where anchorage needs them and on stirrups and ties as the code says |
| Shape | "straight", "stirrup", "tie" | a **shape code** (ISO 3766 / BS 8666 numbering) with dimensions A, B, C…, the centreline geometry and the cut length it gives |
| Anchorage | none: bars stop at the element's ends | **anchorage length** (basic and required) from bond conditions, and bars extended into the supports, hooked where the support is too shallow |
| Laps | none | **laps** where bars exceed the stock length and where a column's bars meet at each floor (starter bars), staggered, with the code's lap length |
| Mesh | none | **welded mesh** series (NBR 7481 Q, L, T; BS 4483 A, B, C; ASTM A1064) for slabs and walls, laid in sheets with laps |
| Outputs | net lengths; a table of marks | a **bending schedule** with shape sketches and dimensions; quantities with laps and anchorages; **BVBS** for bending machines; IFC bars with their bends and shape codes; meshes |
| 3D | bars not drawn | bars drawn with their bends at the detailed level of detail |
| Checks | spacing and minimum steel by area | clear spacing, anchorage available at supports, lap lengths, mandrel, corner protection of ties, bars that fit in the section |

Like RFC 0010, nothing changes how an element is stored: the reinforcement extensions gain
optional fields, each defaulting to what the code prescribes, and the project's detailing
settings gain a `concrete` block (format 13). Old files open with the same design check
results; their quantities grow by the anchorages and laps they always needed.

## Motivation

- **Quantities are short.** A beam's bottom bars stop at the column's axis today; built, they
  run into the column by an anchorage length or end in a hook. A 30 m slab strip is three bars
  with two laps of 50 ϕ each, not one 30 m bar. Column bars lap above every floor. On a typical
  building these add 10 % to 20 % to the steel mass; a budget made from today's schedule is
  wrong by that much.
- **The schedule must go to the bending shop.** Brazilian and international practice is a
  bending schedule (*tabela de dobramento*): per mark, the shape with its dimensions, diameter,
  count, cut length and mass. Bending machines read BVBS files. Today's "N1 straight 3 ϕ16 L =
  6.00" is neither.
- **Detailing is where concrete design fails on site.** A bar too short to anchor, a lap in the
  wrong place, a hook that does not fit in the column, ties too far apart to brace the corner
  bars: the strength checks pass and the structure does not work. The codes give the rules in
  numbers; the model can apply them.
- **The 3D view and IFC should show the reinforcement.** Coordinators look for clashes between
  bars, anchor rods and embedded plates, and between the top bars of crossing beams. An IFC with
  bent bars, shape codes and meshes is what the other tools read.
- **The same numbers in three places.** As with holes in RFC 0010, the checks compute `lb`
  where they need it, the drawing ignores it and the schedule ignores the drawing. One function
  per rule, called by all three.

## Goals and non-goals

Goals:

- One table per code for mandrels, hooks, anchorage, laps and spacing, in catalog files the
  user can override.
- Bars of beams, columns, slabs, walls, footings, strip footings and pile caps generated with
  their real shapes, anchorages and laps from the elements' current reinforcement data.
- A bar model rich enough for the bending schedule, BVBS and IFC: shape code, dimensions,
  centreline with arcs, cut length.
- Welded mesh as an alternative to loose bars in slabs and walls.
- Detailing checks with clauses, in the four codes (NBR 6118, ACI 318, EN 1992-1-1, IS 456).

Non-goals (for now):

- **Curtailment by the moment envelope** (cutting bottom and top bars where they are no longer
  needed, the shift `al`). Bars run the full span here, which is safe and simpler; the envelope
  shift is a follow-up once the analysis exposes the envelope along the member.
- **Bar-by-bar editing.** Bars stay derived from the element's reinforcement parameters, as
  connections' parts are derived from their parameters (RFC 0010, Alternatives).
- **Precast details**: lifting anchors, inserts, corbels, dowel pins, hollow-core slabs.
- **Mechanical couplers and welded splices** (named as a lap kind, not modelled yet).
- **Prestressing** tendons and anchorages.
- **Bar-level clash resolution** (moving bars that collide at beam-column joints); clashes are
  reported, not fixed.

## 1. Rebar series and the concrete detailing settings

### 1.1 Rebar series

A new catalog kind, one file per region, with the grades and their bars:

```toml
kind = "rebar_series"
id = "nbr7480"
name = "ABNT NBR 7480"
region = "br"

[[grade]]
name = "CA-50"
fyk = 500.0          # MPa
surface = "ribbed"   # plain | indented | ribbed  (η1 of the bond strength)
ductility = "A"      # for EC2 / IS 456 redistribution limits; informative elsewhere
stock_lengths = [12.0]   # m: bars are sold straight in these lengths
diameters = [6.3, 8.0, 10.0, 12.5, 16.0, 20.0, 22.0, 25.0, 32.0, 40.0]   # mm

[[grade]]
name = "CA-60"
fyk = 600.0
surface = "indented"
stock_lengths = [12.0]
diameters = [4.2, 5.0, 6.0, 7.0, 8.0, 9.5]
```

CA-50 (ribbed bars) and CA-60 (indented wires, the stirrups, ties and meshes) are what is used
in Brazil; CA-25 (plain bars), still in NBR 7480, is not bundled. An office that needs it adds
the grade to its own series file, and the tables below keep its column so the rules apply.

The bundled files:

| File | Grades | Diameters |
|---|---|---|
| `rebar-br.toml` | CA-50, CA-60 (NBR 7480) | as above |
| `rebar-us.toml` | ASTM A615 Grade 60 and 80, A706 Grade 60 | #3 to #11, #14, #18 (bar numbers kept as names; diameters in mm) |
| `rebar-eu.toml` | B500A, B500B, B500C (EN 10080) | 6 to 40 |
| `rebar-in.toml` | Fe 415, Fe 500, Fe 500D, Fe 550 (IS 1786) | 6 to 40 |

Mass per metre is `π·d²/4 · 7850 kg/m³` unless a row gives it (the nominal masses of the
standards, which round differently). `concrete_domain::material::FYK` and `fyd()` read the
element's grade from now on; an element without one takes the workspace's `rebar_grade`
(CA-50, Grade 60, B500, Fe 500 today), so results do not change.

Each reinforcement extension gains an optional `grade` (`"CA-60"`), on the element or per bar
set where it differs (CA-60 stirrups with CA-50 main bars are common in Brazil).

### 1.2 Concrete detailing settings

`core_bim::DetailingSettings` (RFC 0010 §1) gains a `concrete` block, every field optional:

```json
"detailing": {
  "bolt_system": "inch",
  "concrete": {
    "stock_length": 12.0,
    "aggregate": 0.019,
    "lap_stagger": "half",
    "column_splice": "lap_above_floor",
    "stirrup_hooks": "135",
    "marks": "per_project",
    "slab_top_bars": {"rule": "span_fraction", "fraction": 0.25},
    "mesh_for_slabs": false
  }
}
```

| Field | Meaning | Default |
|---|---|---|
| `stock_length` | longest bar before a lap (m) | the series' first stock length (12 m) |
| `aggregate` | maximum aggregate size `dmax` (m), for clear spacing | 19 mm (brita 1) |
| `lap_stagger` | share of bars lapped in one section: `all`, `half`, `third`, `quarter` | `half` |
| `column_splice` | `lap_above_floor` (starter bars), `continuous` (no splice below the stock length), `coupler` (named only) | `lap_above_floor` |
| `stirrup_hooks` | `135` or `90` hooks on closed stirrups (90° only where the code allows it) | `135` |
| `marks` | numbering of bars: `per_project` (identical bars, same grade, diameter, shape and dimensions, share one mark across the project, numbered N1, N2… in the order the bending shop works: by diameter, then shape, then length) or `per_element` (N1, N2… restart in each element, today's) | `per_project`, what the bending shop prefers |
| `slab_top_bars` | how far the top bars of slabs over a support reach (§6.3): `{"rule": "span_fraction", "fraction": f}` (`f` times the larger adjacent short span, past the support's axis on each side), `{"rule": "envelope"}` (where the slab's design moment changes sign, plus the anchorage), or `{"rule": "fixed", "length": l}` (m) | `span_fraction` with 0.25 |
| `mesh_for_slabs` | new slab reinforcement defaults to welded mesh | `false` |

`set_detailing_settings` (RFC 0010) takes them with the same nullable semantics.

## 2. Bends and hooks

### 2.1 Mandrel diameters

The inside diameter of a bend (`D`, the pin it is bent round) by code, grade, diameter and use.
The tables live in a `detailing` catalog file per code (`catalogs/rebar-detailing-nbr.toml`…),
so offices can override them.

**NBR 6118:2023** (9.4.2.3, Table 9.1; 9.4.6.1, Table 9.2; 18.2.2):

| Use | CA-25 | CA-50 | CA-60 |
|---|---|---|---|
| Hooks of main bars, ϕ < 20 | 4 ϕ | 5 ϕ | 6 ϕ |
| Hooks of main bars, ϕ ≥ 20 | 5 ϕ | 8 ϕ | – |
| Stirrups and ties, ϕt ≤ 10 | 3 ϕt | 3 ϕt | 3 ϕt |
| Stirrups and ties, 10 < ϕt < 20 | 4 ϕt | 5 ϕt | – |
| Stirrups and ties, ϕt ≥ 20 | 5 ϕt | 8 ϕt | – |
| Bent-up bars and frame corners | 10 ϕ | 15 ϕ | 18 ϕ |

**ACI 318-19** (25.3.1, 25.3.2): main bars #3–#8 6 db, #9–#11 8 db, #14 and #18 10 db;
stirrups and ties #3–#5 4 db, #6–#8 6 db.

**EN 1992-1-1** (8.3, Table 8.1N): bends and hooks ϕ ≤ 16: 4 ϕ, ϕ > 16: 7 ϕ; bent bars by the
concrete bearing stress under the bend (8.3(3), Expression 8.1), taken as a table of the common
cases with a check of the expression.

**IS 456:2000** (26.2.2.1) with IS 2502: internal radius 2 ϕ for mild steel, 4 ϕ for deformed
bars (mandrel 4 ϕ and 8 ϕ); stirrups the same.

```rust
pub enum BendUse { Hook, Stirrup, BentBar }
pub fn mandrel(code: BarCode, grade: &RebarGrade, d: f64, use_: BendUse) -> f64;
```

### 2.2 Hooks

A hook is a bend of 90°, 135° or 180° (NBR also calls 135° "45°", the angle of its tail) plus a
straight extension:

| Code | Main bars 180° | 135° | 90° | Stirrups 135°/180° | Stirrups 90° |
|---|---|---|---|---|---|
| NBR 6118 9.4.2.3, 9.4.6.1 | ≥ 2 ϕ | ≥ 4 ϕ | ≥ 8 ϕ | ≥ 5 ϕt, ≥ 50 mm | ≥ 10 ϕt, ≥ 70 mm (not on plain bars) |
| ACI 318 25.3 | ≥ 4 db, ≥ 65 mm | – | ≥ 12 db | 135°: ≥ 6 db, ≥ 75 mm | #3–#5: ≥ 6 db; #6–#8: ≥ 12 db |
| EN 1992-1-1 8.5, Fig. 8.1/8.5 | ≥ 5 ϕ | ≥ 5 ϕ | ≥ 5 ϕ (bend) | 135°: ≥ 10 ϕ, ≥ 70 mm | ≥ 10 ϕ, ≥ 70 mm |
| IS 456 26.2.2.1, IS 2502 | ≥ 4 ϕ | – | ≥ 4 ϕ | 135°: ≥ 6 ϕ, ≥ 65 mm | as the 135° hook |

NBR 6118 requires plain bars (CA-25) in tension to end in 180° hooks; the generator does that
for any grade whose surface is `plain` (none of the bundled Brazilian ones).

```rust
pub enum HookKind { Deg90, Deg135, Deg180 }
pub struct Hook { pub kind: HookKind, pub mandrel: f64, pub extension: f64 }
pub fn hook(code, grade, d, kind, use_) -> Hook;
/// Length of the bar a hook takes beyond the point where it starts (centreline), and how far
/// it stands out of the straight bar's line (for fitting checks).
impl Hook { pub fn length(&self, d: f64) -> f64; pub fn reach(&self, d: f64) -> f64; }
```

## 3. Bar shapes

### 3.1 Shape codes

A bar is a **shape** with dimensions, numbered as ISO 3766 (and BS 8666, which shares its
codes), the numbering bending shops and BVBS understand. The ones the generators use:

| Code | Shape | Dimensions | Used for |
|---|---|---|---|
| 00 | straight | A | longitudinal bars, slab bars, wall bars |
| 11 | one 90° bend (L) | A, B | bottom bars hooked into an end support, starter bars, slab top bars at an edge |
| 21 | U (two 90° bends) | A, B, C | slab top bars bent down at both ends, wall end U-bars, footing bars hooked up |
| 41 | cranked (Z, offset) | A, B, C, D, E | column bars joggled for the lap above a floor (1:6 slope) |
| 51 | closed stirrup with 135° hooks | A, B, C, D | beam stirrups, column ties |
| 63 | closed stirrup with 90° hooks lapped | A, B, C, D | where the code allows 90° hooks |
| 67 | bent-up bar | A, B, C, D, E | (named; the generators do not make them yet) |
| 77 | spiral | A, B, C (pitch) | round columns, piles |
| 99 | any other, by its centreline | – | user shapes (later) |

The 180° and 135° hooks of a main bar add to the codes above as end hooks (`hook_start`,
`hook_end` in the shape, as the standards' "hooked" variants).

### 3.2 Geometry and cut length

A bar is held as its **centreline**: points joined by straight legs and arcs of radius
`mandrel/2 + ϕ/2`, in the host element's frame. Dimensions A, B… are the shape's outside
dimensions as the standards measure them (out to out of the bar); the **cut length** is the
centreline's length (straight legs plus arcs), rounded up to the schedule's step (10 mm by
default; the BS 8666 deduction formulas give the same number to within rounding and are used
as a test).

```rust
pub struct Bar {
    pub shape: ShapeCode,
    pub dims: Vec<f64>,           // A, B, C… (m)
    pub diameter: f64,
    pub grade: String,
    pub centreline: Vec<Segment>, // Line(P, P) | Arc(P, P, P): start, mid, end
    pub hooks: (Option<Hook>, Option<Hook>),
}
impl Bar {
    pub fn cut_length(&self) -> f64;
    pub fn mass(&self) -> f64;
}
```

`drawings::BarMark` gains `shape_code`, `dims`, `cut_length` (the `length` field stays, as the
cut length) and the `bars: Vec<Bar>` that make it up (one per position for a 3D or IFC export).

## 4. Anchorage

### 4.1 Bond strength and basic anchorage length

**NBR 6118** (9.3.2, 9.4.2.4): `fbd = η1·η2·η3·fctd`, with η1 = 1.0 (plain), 1.4 (indented),
2.25 (ribbed); η2 = 1.0 in good bond, 0.7 in poor bond; η3 = 1.0 for ϕ < 32 mm, (132 − ϕ)/100
above. `lb = (ϕ/4)·(fyd/fbd) ≥ 25 ϕ`.

**Required anchorage** `lb,nec = α·lb·As,calc/As,ef ≥ lb,min`, α = 1.0 straight, 0.7 with a
hook (cover across the hook's plane ≥ 3 ϕ), 0.7 with welded transverse bars, 0.5 with both;
`lb,min = max(0.3·lb, 10 ϕ, 100 mm)`.

**ACI 318** 25.4.2 (`ld`, the simplified Table 25.4.2.3 and the general Eq. 25.4.2.4a with ψt,
ψe, ψs, ψg, λ, cb and Ktr), 25.4.3 (`ldh` of standard hooks), 25.4.9 (compression).

**EN 1992-1-1** 8.4: `fbd = 2.25·η1·η2·fctd`, `lb,rqd = (ϕ/4)(σsd/fbd)`, `lbd = α1…α5·lb,rqd ≥
lb,min`, with α1 for hooks, α2 for cover, α3–α5 for transverse reinforcement and pressure.

**IS 456** 26.2.1: `Ld = ϕ·σs/(4·τbd)`, τbd from Table 26.2.1.1, +60 % for deformed bars, +25 % in
compression.

`As,calc/As,ef` is taken from the element's design result when the reinforcement was designed
by the program, and as 1.0 otherwise (the full stress in the bar), which is safe.

### 4.2 Bond zones

Good or poor bond depends on where the bar sits in the pour (NBR 6118 9.3.1, EN 1992 8.4.2(2),
ACI's ψt for "top bars"). From the bar's height in its element:

- bars inclined at 45° or more to the horizontal: good;
- horizontal bars in elements with `h < 600 mm`: good if within 300 mm of the bottom, poor
  otherwise (NBR 6118 9.3.1; EN 1992 Fig. 8.2 uses `h ≤ 250 mm` for "all good" and 300 mm
  otherwise, so each code's rule is a row of the table);
- horizontal bars in elements with `h ≥ 600 mm`: good if at least 300 mm below the top;
- ACI 318 has no zones: its ψt = 1.3 applies to horizontal bars with more than 300 mm of fresh
  concrete below them, which is the same test.

So a beam's top bars are usually in poor bond (lb ÷ 0.7), its bottom bars in good bond; slab
top bars in slabs under 25 cm in good bond under NBR.

```rust
pub enum Bond { Good, Poor }
pub fn bond(code, element_height: f64, bar_height: f64, inclination: f64) -> Bond;
pub fn anchorage(code, grade, concrete, d, bond, ending: Ending, ratio: f64) -> Anchorage;
pub struct Anchorage { pub lb: f64, pub required: f64, pub minimum: f64, pub clause: &'static str }
```

### 4.3 Anchorage at supports

Where a bar meets a support (a beam's end at a column or a girder, a slab at a beam or a wall, a
column at its footing), the generator gives it what the code requires and the support allows:

1. **Straight**, when `lb,nec` fits: the support's depth along the bar, less the cover
   (`available = support width − cover`), is at least `lb,nec(straight)`.
2. **Hooked** (90° down for bottom bars, down for top bars), when the straight length does not
   fit but the hooked one does (`α = 0.7`); the hook's tail stays inside the support's far
   cover. NBR 6118 18.3.2.4 also asks for at least `r + 5.5 ϕ` and 60 mm past the support's
   face for bottom bars at end supports, where `r` is the hook's inner radius; checked.
3. **Not anchored**: neither fits (a 20 cm column with ϕ20 bars). The bar is hooked as far as
   it can go and a check fails (§10) with the length missing; the generator never makes a bar
   longer than the support allows.

At interior supports of continuous beams and slabs, bottom bars run on through the support
(to the next span) or stop past its face by `10 ϕ` (NBR 18.3.2.4.1 for the positive-moment
bars carried to the support), as `bottom_continuous` says (default on).

The force to anchor at an end support (NBR: `RSd = (al/d)·VSd + NSd`) is checked against the
anchored bars (§10), not used to shorten them.

## 5. Laps and splices

### 5.1 Lap length

**NBR 6118** 9.5.2: in tension `l0t = α0t·lb,nec ≥ l0t,min = max(0.3·α0t·lb, 15 ϕ, 200 mm)`,
α0t by the share of bars lapped in one section (≤ 20 %: 1.2; 25 %: 1.4; 33 %: 1.6; 50 %: 1.8;
> 50 %: 2.0); in compression `l0c = lb,nec ≥ max(0.6·lb, 15 ϕ, 200 mm)`. Laps of bars over
32 mm are not allowed (welded or mechanical splices instead): a check fails. Laps of two bars
of different diameters take the smaller diameter's length.

**ACI 318** 25.5: tension Class A (1.0 ld) where As,provided ≥ 2·As,required and ≤ 50 % lapped,
Class B (1.3 ld) otherwise; compression 25.5.5. **EN 1992** 8.7.3: `l0 = α1…α6·lb,rqd`, α6 =
(ρ1/25)^0.5 between 1.0 and 1.5. **IS 456** 26.2.5.1: tension `Ld` or 30 ϕ, compression `Ld` or
24 ϕ, whichever is greater.

### 5.2 Where bars are lapped

- **Long bars.** A bar longer than `stock_length` is split into pieces of at most that length,
  each joint a lap. Joints are placed where the code prefers (bottom bars near the supports,
  top bars near midspan, as far as the stock length lets), and staggered as `lap_stagger` says:
  with `half`, alternate bars have their joints offset so that no two laps count as being in
  the same section (NBR 6118 9.5.2.1: laps whose ends are closer than 20 % of the larger lap
  length are in the same section; EN 1992 8.7.2(3): 0.3·l0 clear between laps; ACI 25.5.2's
  Class A and B by the share lapped within the lap length), so α0t uses 50 %.
- **Columns at floors.** With `column_splice = lap_above_floor` (the Brazilian practice) a
  column's bars stop `l0c` (or `l0t` where the column is in tension) above the top of the floor
  slab and lap with the next column's bars, which are joggled (shape 41, a 1:6 offset of one bar
  diameter) to sit inside them, or, at a section change, stand as separate **starter bars**
  (*arranques*, shape 11 or 00) anchored into the lower column. The top storey's bars end in
  90° hooks into the roof beams or slab. The ground storey's bars come from the footing (§6.5).
- **Slabs and walls** lap their bars at the stock length; mesh laps are in §7.

Couplers (`column_splice = coupler`, or a bar set's `splice = "coupler"`) are named so a model
can say what was decided; they are drawn and scheduled as a straight joint with a count of
couplers by diameter in the bill of materials, without a lap. The coupler's own geometry and
catalog are left to a later RFC.

## 6. Bars of each element

What the generators make from the reinforcement data the elements already have (RFC 0006 and
the beam and column extensions). New optional fields are listed with each.

### 6.1 Beams (`concrete.reinforcement`)

- **Bottom bars**: across the span between the supports' faces, plus the anchorage at each end
  (§4.3), lapped at the stock length; continuous through interior supports into the next span
  when the beams are collinear and share the reinforcement (a run of beams is detected from
  members meeting end to end on the same axis, as `transverse_zone` already finds the
  columns).
- **Top bars** (or the two hangers when there are none, as today): the full length with 90°
  hooks down into the end supports (shape 21 or 11); a beam's top bars are usually in poor
  bond.
- **Stirrups**: shape 51 (closed, 135° hooks; 63 with `stirrup_hooks = "90"`) round the
  longitudinal bars: outside dimensions `b − 2c` by `h − 2c`, the first one 50 mm from the
  support's face (`first_stirrup`, default 0.05 m), at the spacing over the clear span (today's
  `transverse_zone`); the hooks alternate corners from one stirrup to the next.
- New fields: `bottom_continuous` (default true), `first_stirrup`, `hooks` (`"auto"`, or force
  `"straight"` / `"hooked"` ends), `grade`, `skin` (side bars of deep beams, NBR 17.3.5.2.3,
  `{diameter, spacing}`; generated as straight bars on both faces).

### 6.2 Columns (`concrete.column_reinforcement`)

- **Longitudinal bars**: spread on the faces as today; lapped above each floor (§5.2) with
  joggles, hooked at the top storey, anchored into the footing at the bottom.
- **Ties**: shape 51 round the corner bars; **supplementary ties** (*grampos*, shape 21 with
  135° hooks, or a second closed tie) wherever a bar is more than `20 ϕt` from a corner the
  tie protects (NBR 6118 18.2.4; ACI 25.7.2.3: every other bar, none more than 150 mm clear from
  a supported one; EN 1992 9.5.3(6): 150 mm). Ties through the joint as `ties_through_joint`
  already says, closer near the ends where the code asks (ACI 18.7.5 confinement is out of
  scope for now).
- Round columns: hoops (shape 51 as a circle) or a spiral (77) when `spiral: {pitch}` is given.

### 6.3 Slabs (`concrete.slab_reinforcement`)

- **Bottom bars** in X and Y over the outline, clipped to it (bars in an L-shaped slab are as
  long as the slab where they lie, not as its bounding box, which is today's count), into the
  supporting beams or walls by `max(10 ϕ, 60 mm)` past the face where the support exists, and
  hooked (shape 11) at free edges when the code requires (none of the four does for slabs; an
  option).
- **Top bars** (*negativos*): today one layer over the whole slab; it becomes, unless the user
  gives full layers, bars over each supporting beam or wall, bent down at their ends (shape 21,
  legs of `h − 2c`) as *dobras de ponta*, at edges shape 11 into the edge beam. How far they
  reach past the support's axis on each side is the user's choice, in the project's
  `slab_top_bars` setting (§1.2) and overridable per slab (`top_bars` in
  `concrete.slab_reinforcement`, same form):
  - `span_fraction` (the default, `f = 0.25`): `f` times the larger of the two adjacent short
    spans, the usual Brazilian rule of thumb and the order of magnitude of ACI 8.7.4;
  - `envelope`: from the slab's design (RFC 0006 designs slabs by strips), to where the strip's
    hogging moment ends, plus `lb,nec` (and at least the code's minimum extension), so a short
    span next to a long one gets shorter bars;
  - `fixed`: a length the user gives.
  The schedule notes the rule each slab used.
- **Edge U-bars** at free edges (NBR 13.2.4.1 for slabs with free edges: *armadura de bordo*,
  shape 21) when `free_edge_bars` is on.
- Laps at the stock length. With `mesh` (§7) the bottom layer, the top layer or both are
  meshes instead.

### 6.4 Walls (`concrete.wall_reinforcement`)

Vertical bars lapped above each floor like columns' (straight, no joggle needed in a mesh of
bars), horizontal bars lapped at the stock length, **U-bars** (shape 21) closing the faces at
free ends and at openings when the wall has them, and the edge bars of RFC 0006's boundary
elements when given. Mesh walls per §7.

### 6.5 Footings, strip footings and pile caps

- **Bottom bars** in both directions with 90° hooks up at the ends (shape 21, legs up to
  `h − 2c − ϕ`) — the usual detail, needed where the straight bar cannot develop its force past
  the column's face (checked as an anchorage, NBR 22.6.4.1.1 for footings).
- **Starter bars** for the column (*arranques*): the column's bar count and diameter, shape 11,
  the foot resting on the footing's bottom bars (a 90° bend with a leg of `max(lb,nec, 20 ϕ)`
  or as the code's hooked anchorage), up through the footing to `l0` above its top; a couple of
  ties hold them in the footing.
- **Pile caps**: the bars over the piles as ties of the strut-and-tie model of RFC 0006 with
  their hooks over the piles, plus the cap's skin and top bars when given.

## 7. Welded mesh

### 7.1 Mesh series

```toml
kind = "mesh_series"
id = "nbr7481"
name = "ABNT NBR 7481"
region = "br"
grade = "CA-60"
sheet = { length = 6.0, width = 2.45 }   # m; rolls are not modelled

[[mesh]]
name = "Q 138"
long = { diameter = 4.2, spacing = 0.10 }
cross = { diameter = 4.2, spacing = 0.10 }
overhang = { long = 0.05, cross = 0.05 }   # free ends past the last cross wire
mass = 2.20   # kg/m², nominal
```

Bundled: NBR 7481 (Q 61 to Q 785, L 113 to L 785, T 196 to T 503), BS 4483 (A, B, C, D series),
ASTM A1064 / WRI styles (6×6-W2.9×W2.9 and the like), IS 1566. Values nominal, to be checked like RFC
0010's (Open questions).

### 7.2 Mesh in elements

A slab or wall reinforcement layer may be `{"mesh": "Q 138"}` instead of `{diameter,
spacing}`; the design checks read the mesh's area per metre in each direction and its grade's
fyk (CA-60). The generator lays sheets over the outline (in rows, the long wires along the
layer's direction), cut at edges and openings, lapped:

- **NBR 6118** 9.5.2.4 (welded mesh in tension): in the main direction the overlap is at
  least `l0t` and holds two cross wires of each sheet; in the distribution direction it holds
  at least one cross-wire spacing plus 50 mm (the code's rows kept as a table, with the wire
  diameter limits it states for each case);
- **EN 1992** 8.7.5 (layered laps, `l0` with α6 and the share of mesh lapped); **ACI** 25.5.3
  (deformed wire: the larger of 1.3·ld and 200 mm, with the cross wires' spacing plus 50 mm
  inside the overlap) and 25.5.4 (plain wire); **IS 456** 26.2.5.1(f).

Quantities: sheets by series (whole and cut), area, mass with laps; the bill of materials lists
meshes in their own table.

## 8. Display

- **Detailed** level of detail (RFC 0010's switch): bars drawn as swept circles along their
  centrelines with the bends, coloured by role (main, stirrup or tie, top, starter, mesh); the
  concrete drawn translucent when bars are shown (a toggle on the View tab, *Show
  reinforcement*). Meshes as their wires.
- **Schematic**: bars as lines along their centrelines (no tubes), meshes as hatched planes;
  the default for models with more than 50 000 bars.
- Performance budget: a 10-storey, 400-element building (≈ 60 000 bars) builds its bar
  geometry in under 2 s and draws at 60 fps on the reference GPU with instancing of identical
  bars (one mesh per mark, a transform per position); the generator is pure and cached per
  element revision, as connection parts are.
- Picking a bar selects its element and shows its mark in the status bar; the properties
  panel shows the marks the element uses as a list (mark, shape sketch, ϕ, count in this
  element, cut length).

## 9. Schedules, drawings and exports

- **Bending schedule** (*tabela de dobramento*): per mark, the shape sketch with its dimension
  letters, the dimensions, diameter, grade, count, cut length, total length and mass;
  marks per project by default, as the bending shop works (§1.2): one mark for every identical
  bar in the model, with the elements it goes in listed on its row and each element's drawing
  calling the marks it uses; per-element marks on request. Text (`stcad bars`), HTML in the report, DXF (a
  sheet of sketches drawn from the centrelines with the dimensions written on their legs), CSV.
- **Summary by grade and diameter** (*resumo do aço*): length, mass, and the mass plus a
  waste allowance (`waste`, default 0 %, so quantities are the model's) and the number of stock
  bars to buy (cutting stock, first-fit decreasing on the cut lengths per diameter, reported as
  the bars and their off-cuts).
- **Element drawings** (DXF, `drawings::detail_dxf`): beams in elevation with the bars as
  drawn (hooks, laps marked with their length, the anchorage into the supports), sections with
  the stirrup and its hooks; columns with the lap above the floor and the tie layout; slabs with
  the top bars over the supports as the usual plan (one bar per group with its extent and
  spacing line); footings with the starter bars.
- **BVBS** (Bundesvereinigung der Bausoftwarehäuser, *Richtlinie für den Datenaustausch von
  Bewehrungsdaten* 2.0): `stcad export model.abs` writes one `BF2D` (or `BF3D` for 3D shapes,
  `BFWE` for mesh) record per mark: header (`@H`: project, plan, mark, length, count, mass,
  diameter, grade), geometry (`@G`: leg lengths and bend angles in mm and degrees), mandrel
  (`@w`) and the checksum (`@C`), the format bending machines and their software read.
- **IFC**: each mark an `IfcReinforcingBarType` with `BendingShapeCode` (the ISO 3766 code),
  `BendingParameters` (A, B… in mm, the bend angles), `NominalDiameter`, `BarSurface`
  (TEXTURED or PLAIN); each bar an `IfcReinforcingBar` with an `IfcSweptDiskSolid` along an
  `IfcIndexedPolyCurve` with its arcs (today's `member_bar_runs` already writes the stirrups'
  corners as arcs), aggregated to its host element; meshes as `IfcReinforcingMesh` with the
  wire sizes and spacings; couplers as `IfcMechanicalFastener` (`COUPLER`) when used.
- **Bill of materials**: `bom::BarLine` by grade and diameter with the laps and anchorages in
  the lengths; meshes by series; couplers by diameter.

## 10. Checks

Each a `CheckResult` on the element, with its clause, demand, capacity and steps, in the four
codes; run with the element's other checks.

| Check | Demand / capacity | NBR 6118 | ACI 318 | EN 1992-1-1 | IS 456 |
|---|---|---|---|---|---|
| `check.bar_clear_spacing` | max(20 mm, ϕ, 1.2·dmax) horizontal, max(20 mm, ϕ, 0.5·dmax) vertical / clear spacing as placed | 18.3.2.2 | 25.2.1 | 8.2 | 26.3.2 |
| `check.bars_fit` | bars and stirrup across the width / `b − 2c` (one layer; a second layer is suggested) | 18.3.2.2 | 25.2 | 8.2 | 26.3.2 |
| `check.bar_max_spacing` | spacing / code maximum (slabs: 2h, 20 cm; walls; columns' longitudinal bars ≤ 40 cm) | 20.1, 18.4.2.2 | 7.7.2.3, 24.3.2 | 9.3.1.1 | 26.3.3 |
| `check.tie_spacing` | tie spacing / min(200 mm, b, 12 ϕ (CA-50), 24 ϕ (CA-25)) | 18.4.3 | 25.7.2.1 | 9.5.3 | 26.5.3.2 |
| `check.tie_corner` | distance of the farthest unsupported bar / 20 ϕt (NBR) or 150 mm | 18.2.4 | 25.7.2.3 | 9.5.3(6) | 26.5.3.2 |
| `check.anchorage` | required anchorage / available length at each end support, straight or hooked | 9.4.2.5, 18.3.2.4 | 25.4 | 8.4 | 26.2.1 |
| `check.anchorage_force` | force to anchor at an end support (`al·V/d + N`) / anchored bars' resistance | 18.3.2.4 | (9.7.3.8) | 9.2.1.4 | 26.2.3.3 |
| `check.lap_length` | lap length required / as placed (when the user fixes laps) | 9.5.2 | 25.5 | 8.7 | 26.2.5 |
| `check.lap_diameter` | diameter / largest lappable (32 mm NBR, #11 ACI, 40 mm EN with conditions, 36 mm IS) | 9.5.2 | 25.5.1.1 | 8.7.2 | 26.2.5.1 |
| `check.mandrel` | mandrel as given / code minimum (user overrides only) | 9.4.2.3 | 25.3 | 8.3 | 26.2.2.1 |
| `check.min_bar_diameter` | ϕ / minimum (columns ≥ 10 mm, ties ≥ max(5 mm, ϕ/4)) | 18.4.2.1, 18.4.3 | 25.7.2.2 | 9.5.2, 9.5.3 | 26.5.3.1 |

The existing area checks (minimum and maximum steel) stay; they read the mesh's area when a
layer is a mesh.

## 11. Commands, CLI and MCP

- `set_detailing_settings` takes the `concrete` block (§1.2).
- The reinforcement extensions, set with `set_extension` as today, take the new optional
  fields, validated against the series when the command runs; `"mesh": "Q 138"` for slab and
  wall layers.
- `stcad bars <file> [--element N] [--format text|csv|html|dxf] [--summary]` prints the bending
  schedule; `stcad export <file> model.abs` writes BVBS.
- `stcad catalog list --kind rebar_series|mesh_series`, `--check` validates them.
- MCP: `list_catalog` lists rebar and mesh series; the model summary gives the steel mass by
  diameter and the anchorage and lap failures; a `bar_schedule` tool returns the schedule as
  JSON (marks, shapes, dimensions, lengths), so an agent can answer "how much steel?" and
  "which bars cannot anchor?".

## 12. Phases

1. **Rebar series and grades** (implemented). `rebar_series` catalogs (four regions:
   `rebar-br.toml` NBR 7480 CA-50/CA-60, `rebar-us.toml` ASTM A615/A706/A1064,
   `rebar-eu.toml` EN 10080 B500A/B/C, `rebar-in.toml` IS 1786), `concrete_domain::rebar::
   {RebarSeries, RebarGrade, Surface}` with fyk, surface, ductility, stock lengths, diameters
   and their labels and masses; an optional `grade` on every reinforcement extension, and
   `stirrup_grade` / `tie_grade` on beams and columns, checked against the series by
   `set_extension` and kept by auto design; the four codes and the footing, strip footing and
   pile cap checks take fy (and fyw for shear) from the element's grade
   (`material::{fyk_or, fywk_or, fyd_of}`), the code's default bar otherwise; the `concrete`
   detailing settings (`core_bim::ConcreteDetailing`, format 13), merged key by key by
   `set_detailing_settings` (`null` returns one to its default) and by `stcad detailing
   --concrete '<json>'`, shown in the model summary. Checks are unchanged for elements without
   a grade. Differences from the plan above: the mesh catalogs (`mesh_series`, NBR 7481,
   BS 4483, ASTM A1064 styles) and their reader `concrete_domain::mesh` came with this phase,
   for `stcad catalog check`; there is no Indian mesh series; rebar and mesh series load from
   the built-ins and `STCAD_CATALOGS`, not yet from plugin packages; the workspace does not
   yet name its rebar series (the grade is found in any series).
2. **Bends, hooks and shapes** (implemented). `concrete_domain::bending::{mandrel, hook,
   BendUse, HookKind, Hook}` (the tables of §2 per code, the NBR column chosen by the grade's
   fyk) and `concrete_domain::bars::{Bar, ShapeCode, Segment, End}`: a bar is its centreline's
   sharp-cornered polyline and its mandrel, filleted into legs and arcs; cut length is the
   centreline's length rounded up to 10 mm (an L bar agrees with BS 8666's `A + B − 0.5 r − d`
   within the step, tested), mass from the grade's nominal mass. `app_api::bars::element_bars`
   generates every element's bars in its frame (members: the IFC placement's), grouped by
   identical bars with their offsets; the bar schedule (`BarMark` gains `shape_code`, `dims`,
   `grade`; `length` is the cut length) and the IFC export read them: each mark an
   `IfcReinforcingBarType` with `BendingShapeCode` and `BendingParameters` (A, B… as lengths),
   each bar an `IfcReinforcingBar` with a swept disk along an indexed polycurve with its arcs,
   its grade and surface. Stirrups and ties are shape 51 (135° hooks) or 63 (`stirrup_hooks =
   "90"`), round a centreline `cover + ϕt/2` in from the faces; a ϕ5 stirrup of a 20 × 50 beam
   with 3 cm cover is 1.23 m instead of 1.31 m. Differences: the mandrel and hook tables are in
   code, not yet in `detailing` catalog files (no user override); bending parameters carry the
   dimensions, not the bend angles; slab, wall and foundation bars are not in the IFC yet
   (phase 6).
3. **Anchorage and laps** (implemented). `concrete_domain::anchorage::{bond, fbd, anchorage,
   lap, max_lap_diameter, Bond, Ending, Anchorage, Lap}` in the four codes (NBR 6118: ϕ16
   CA-50 in C25 gives lb = 37.7 ϕ, tested against the textbook 38 ϕ; ACI 318 Table 25.4.2.3
   with ψt and ψg, hooked `ldh`; EN 1992 `lb,rqd` and α6; IS 456 τbd), with `As,calc/As,ef =
   1`. The generators: beam bottom bars anchored straight into end supports when `lb,nec`
   fits, else hooked up to the support's far cover (an `anchorage` issue when even that is
   short), on past interior supports by 10 ϕ; top bars hooked down into end supports and
   lapped half a lap past the axis over interior ones; columns run a compression lap above the
   floor into the column above, whose bars are joggled in by one diameter at 1:6 (shape 41),
   with 90° hooks into the roof at the top storey and supplementary ties (135° hooks) at bars
   farther than 20 ϕt (NBR) or 150 mm from a corner; walls lap their vertical bars above the
   floor and close their ends with U-bars a lap long; slab top layers become bars over the
   beams under the edges and over edges shared with another slab (one set, bent down at both
   ends, shape 21; shape 11 at end supports), reaching as `slab_top_bars` says or the slab's
   own `top_bars`; footings, pile caps and strip footings hook their bars up (shape 21) and
   footings and caps carry the starter bars of the column on them (shape 11, a 20 ϕ foot on the
   bottom bars, a lap above the top, two ties), with an issue when the footing is too shallow
   to anchor them in compression; every run longer than the stock length is cut into lapped
   pieces with the joints of alternate bars 1.3 laps apart (`lap_stagger`). Differences: the
   `envelope` rule of slab top bars uses 0.25 of the span until the analysis exposes the
   envelope along the slab; slab bottom bars stop at the outline's cover (no extension past a
   support's face); supports are found from member axes (a beam end on a column's or girder's
   axis, a slab edge on a beam's axis), not walls under slabs; the new beam fields
   (`bottom_continuous`, `first_stirrup`, `hooks`, `skin`), section changes between storeys
   (starter bars in the lower column), round columns and spirals are not done.
4. **3D display** (implemented). *Show → Reinforcement* (`ui.cmd.toggle_rebar`, also on the
   View ribbon) draws every bar of `element_bars` in the 3D view as a tube along its centreline,
   bends split into arcs of at most 22.5° (`model_solids::{bar_polyline, rebar_solids,
   build_with_rebar}`), coloured by role (main, top, transverse, starter), with the concrete
   turned see-through (70 %); octagonal tubes in the detailed level of detail, square ones in
   the schematic level or above 50 000 bars (`SCHEMATIC_BARS`). A 10-storey building of 6 × 6
   columns, about 50 000 bars, generates and builds its bars in about 1 s (release, tested).
   Differences: no GPU instancing (the tubes are ordinary solids, built only while the toggle
   is on, and cached with the rest of the geometry); picking a bar picks its element, not the
   bar; the properties panel does not list the element's marks yet.
5. **Welded mesh** (implemented). A slab or wall layer may be `{"mesh": "Q 138"}`
   (`concrete_domain::slab::{BarLayer, MeshName}`): the X layer of a slab and the vertical layer
   of a wall read the mesh's long wires, the Y and horizontal layers its cross wires; both
   directions of a face name the same mesh (`set_extension` refuses a face mixing a mesh with
   bars, an unknown mesh, or a mesh in other elements). The slab checks read the wires' area and
   the series' grade (CA-60: fyk 600 MPa, the step and a note in the record); the wall ratios the
   wires' areas. `app_api::bars` lays the sheets (`MeshSheet`, with their wires, size, cut flag,
   area and mass) in rows over the outline less the cover, the last sheet of each row and the
   last row cut, lapped end to end and side by side (NBR 6118 9.5.2.4: `l0t` of every wire
   lapped, at least two cross-wire spacings, and one long-wire spacing plus 50 mm across;
   ACI 318 25.5.3/25.5.4; EN 1992 8.7.5 with Table 8.4 across; IS 456 26.2.5.1); walls get a
   sheet on each face, long wires up the wall, lapped above the floor with the wall above. Auto
   design picks the lightest meshes of the series that pass (a slab's own series, or the
   region's when `mesh_for_slabs` is on). The 3D view draws the wires; the bill of materials
   lists meshes by name (sheets, cut sheets, area, mass) and counts them in the reinforcement
   total; the IFC writes an `IfcReinforcingMesh` per sheet (its wires as swept disks, mesh
   length and width, wire diameters, areas and spacings) aggregated to the slab or wall, and the
   IFC now carries the bars of slabs, footings, pile caps and strip footings too (the phase 6
   item). Differences: sheets are not staggered (every wire is lapped at a joint, hence `l0t`
   for 100 %); top meshes cover the whole slab instead of the supports only; mesh walls have no
   end U-bars; openings are not cut out (slabs and walls have none yet); the mesh catalogs have
   no `overhang` field (the first wire lies half a spacing in from the sheet's edge).
6. **Outputs and checks** (implemented). `app_api::schedule`: the bending schedule
   (`ScheduleMark`), one mark per identical bar of the project (grade, diameter, shape code,
   dimensions to the millimetre and cut length), numbered N1… by diameter, then shape, then
   length, with the elements it goes in; per element with the `marks` setting or on request.
   The per-element schedule (`drawings::bar_schedule`), the element drawings and the IFC tags
   use the same marks. The steel summary by grade and diameter (length, mass, mass with a waste
   allowance, the stock bars the cut lengths take and their off-cuts). Outputs: text, CSV, HTML
   with an SVG sketch of each shape (also in the design report, replacing the per-element
   table), a DXF sheet of sketches with each leg's length, and BVBS 2.0 (`BF2D` records:
   `@H` project, plan, mark, cut length, count, mass, diameter, grade, mandrel; `G` legs and
   signed bend angles; `C` checksum), with `stcad bars <file> [--element] [--format
   text|csv|html|dxf] [--summary] [--waste %] [--per-element] [--out]` and `stcad export
   <file> model.abs`; MCP `bar_schedule`, and the model summary's `steel_by_diameter` and
   `reinforcement_issues`. The IFC carries the bars of slabs, walls, footings, pile caps and
   strip footings (phase 5). `app_api::bar_checks`, run with every concrete element's checks:
   `check.bars_fit` and `check.bar_clear_spacing` (beam layers, column faces),
   `check.bar_max_spacing` (slab layers in the four codes; walls in ACI, EN and IS; columns in
   NBR and IS), `check.tie_spacing`, `check.tie_corner` and `check.min_bar_diameter` (column
   bars and ties), `check.anchorage` and `check.lap_diameter` from the generator's issues. The
   anchorage at an end support asks `lb,nec·As,calc/As,ef` with `As,calc` from the support's
   force (beams: `al·V/d` with `al = d`; starter bars: the compression the column's concrete
   does not take, `N − 0.85·fcd·Ac`), never less than the code's minimum (NBR 18.3.2.4.1:
   r + 5.5 ϕ and 60 mm); without analysis results the full `lb,nec`. Auto design keeps to the
   code's clear spacing and judges candidates by check and case (an anchorage result appears
   for some candidates only). Differences: `check.anchorage_force` is folded into
   `check.anchorage` as above; `check.lap_length` and `check.mandrel` are not added (laps and
   mandrels are the code's, never set by the user); NBR walls get no maximum spacing check; the
   BVBS legs are measured between the sharp corners of the centreline and every shape is a
   `BF2D` record (no `BF3D`, no `BFWE` for meshes); the checksum follows our reading of the
   BVBS guideline (96 less the character sum up to `@C`, modulo 32) and is still to be checked
   against a bending machine's reader; the stock bars are packed best-fit decreasing, not
   first-fit; element drawings do not yet mark laps and anchorage lengths.

Each phase keeps old files opening with the same design check results, and adds tests:

- unit: mandrels and hooks per code at the table's boundaries (ϕ 16 and 20 for CA-50, #8 and #9
  for ACI); `lb` and `lb,nec` against worked examples of each code's commentary or a textbook
  (NBR: ϕ16 CA-50 in C25, good bond, straight, computed in the test step by step from the
  clause and compared with a published worked example); lap lengths for 20 %, 50 % and 100 % lapped; bond zones at the 300 mm and 600 mm
  boundaries;
- geometry: the cut length of each shape equals the BS 8666 formula within the rounding step;
  a closed stirrup's centreline is closed and its hooks cross; a hooked bar fits in its support
  (the tail inside the far cover);
- regression: the benchmark models keep their design check results; their steel masses change
  by the anchorages and laps only (each difference explained by a test of its element);
- performance: the 60 000-bar budget of §8 on the reference model.

## Alternatives considered

- **Keep straight bars and add a percentage for laps and anchorages.** What many estimates do,
  and what today's schedule implies. It cannot feed a bending shop, cannot find a bar that does
  not anchor, and the percentage is wrong for exactly the structures (short spans, big bars)
  where it matters.
- **Store bars as elements.** Each bar editable, as some detailing tools do. Every change of
  the element (a section, a span, a cover) would leave bars behind, and agents would have to
  keep them consistent; derived bars from the element's parameters keep one source of truth, as
  connections' parts do (RFC 0010). Overriding single bars can come later as stored exceptions
  to the generator.
- **One national shape code system per region.** Brazil has none standardized (offices use
  their own sketches); ACI's (ACI 315/SP-66 type numbers) and BS 8666's differ. ISO 3766 /
  BS 8666 codes are the ones BVBS and IFC carry, so they are the model's; the schedule can
  label them in a region's style later.
- **Detailing from the analysis envelope now** (curtailment, `al` shift). More steel-efficient,
  but it needs the envelope along the member and many more rules; full-length bars are safe and
  are what the checks assume today.

## Decisions

- **Grades in Brazil.** CA-50 and CA-60 are bundled; CA-25 is left to offices that need it
  (§1.1).
- **Slab top bars.** Their reach is a user setting, per project and per slab: a fraction of the
  span (0.25 by default), the slab's moment envelope, or a fixed length (§1.2, §6.3).
- **Bar marks.** Per project by default, as the bending shop prefers; per element on request
  (§1.2, §9).

## Open questions

1. The values of §2, §4, §5 and §7 are nominal and must be checked against the standards (NBR
   6118:2023, NBR 7480, NBR 7481, ACI 318-19, EN 1992-1-1:2004 and its successor, IS 456:2000,
   IS 2502, BS 8666:2020, ISO 3766) before their files are marked "official".
2. The joggle of column bars at a lap above a floor: always (bars in line with the ones below),
   or side by side without a joggle when the column keeps its section (common in Brazil for
   small diameters)?
3. Should the generator ever split a bar at a lap position the user fixes (`laps: [x…]` on a
   bar set), or is the stagger setting enough for a first version?
