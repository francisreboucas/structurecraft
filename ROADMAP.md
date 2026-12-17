# Roadmap

What comes next, in order. The list is short on purpose: finish the design of a concrete
building to the Brazilian standards before opening new fronts. What is already done is in
[CHANGELOG.md](CHANGELOG.md) and the checklist of [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md#6-roadmap).

Proposals that change a stable contract (see [CONTRIBUTING.md](CONTRIBUTING.md)) start as an
RFC in `docs/rfcs/`. To work on an item, open an issue or say so in its RFC first.

## 1. Global second-order analysis of concrete buildings (NBR 6118)

P-Delta (`frame-pdelta`) uses the gross stiffness today, which is unsafe for concrete.
Proposed in [RFC 0018](docs/rfcs/0018-global-second-order-concrete.md).

- Stiffness factors per element type for the second-order analysis only (NBR 6118 15.7.3:
  slabs 0.3 EI, beams 0.4 EI or 0.5 EI with As' = As, columns 0.8 EI), held as environment data
  so that each code and office sets its own.
- γz (15.5.3) as the default result of the analysis, per combination and direction. Up to 1.10
  the global second-order effects may be neglected, up to 1.30 the horizontal actions are
  multiplied by 0.95·γz, and above that P-Delta with the reduced stiffness is needed.
- Benchmarks: γz computed by hand and P-Delta compared with a reference program.

## 2. Wind to NBR 6123, complete

- Wind on the walls and the building as a whole (drag forces), as well as the roofs.
- Dynamic wind from the modal analysis, which elevated water tanks need. The mass source is
  stored in the project, so that a case outside the combinations (the water in a tank) can be
  mass.

## 3. Slabs and shells by finite elements

Walls with openings, cores, mats and reservoirs (bending from the water pressure, hoop tension in
circular tanks, the wall–bottom joint). Until then, the water tank component gives loads and
preliminary sizes, not a wall design. Checked against reference models of circular tanks.

## 4. Annotations and drawing sheets

What an office delivers, without finishing it in a CAD program. Sheets come second, since they
need the scale that annotations give to each view.

- **Annotations** ([RFC 0016](docs/rfcs/0016-annotations.md)). Done: dimensions, texts and tags in
  plans and elevations that follow the model, on screen and in the DXF. Review notes on elements
  come later, in an RFC of their own.
- **Sheets** ([RFC 0017](docs/rfcs/0017-sheets.md)). Done: ISO 216 series A and ARCH formats,
  title blocks with variables, revisions, and output to PDF and DXF. In Brazil they follow
  NBR 16752:2020; the title block is still to be checked against ISO 7200.

## Before others use it

These come before inviting users from outside the project:

- **Frozen file format.** Each released version freezes its `.stcad` format, and the tests open
  a file of every released format (with real projects such as the T01–T05 frames as fixtures).
- **Plugin API version.** Done: manifests declare `api_version` (RFC 0009), and a build refuses
  a package written for an API it does not serve.
- **Current editions of the standards.** Review NBR 8800:2024 against the `nbr8800:2008` code
  and rename it, keeping the old id as an alias for existing projects and environments.

## Not now

New element types, analysis kinds or regions not listed above. They are welcome as plugins or
environments ([RFC 0009](docs/rfcs/0009-plugins.md), [RFC 0014](docs/rfcs/0014-environments.md)),
which need no change to the core.
