# RFC 0017: Sheets: drawing sheets, title blocks and variables

- Status: accepted (phases 1 to 4 implemented, and checked against NBR 16752:2020; the fields of
  ISO 7200 are still to be read in the standard, and a printed sheet measured with a ruler)
- Date: 2026-12-15
- Depends on: RFC 0016 (scale of a view, annotations), RFC 0013 (identification of the project)
- Touches: `core_bim::{sheet (new), model, document}` (format 21), `app_api::{command, session}`,
  `deliverables::{drawing (new), sheets (new), pdf (new), export, drawings, schedule}`,
  `environment_files` (`[sheets]` of `environment.toml`), the CLI (`stcad sheet`), the MCP
  server (`list_sheets`), the desktop app's navigator, ribbon and a sheet view, `i18n`; a new
  dependency that writes PDF

## Summary

A **sheet** is a page of the project's drawings: a paper format, a frame, a title block and the
drawings placed on it at a scale. Sheets are part of the project and read the model, so a sheet
printed after a change shows the change.

- **Formats**: ISO 216 series A (A0 to A4), ARCH (A to E and E1) and custom sizes.
- **Title blocks**: text files (TOML) that an office can write. The project carries those it
  uses.
- **Variables**: `{project.client}`, `{sheet.number}` and others, filled in from the project and
  the sheet, plus the office's own.
- **Content**: plans and elevations with their annotations, detail drawings of elements, the
  bending schedule, the material list, notes and images.
- **Output**: PDF (one file for the set or one per sheet) and DXF (one per sheet).

```json
[{"op": "create_sheet", "number": "EST-001", "title": "Formas do pavimento tipo",
  "format": "A1", "title_block": "iso-180"},
 {"op": "place_on_sheet", "sheet": "EST-001",
  "content": {"view": {"plan": "L1"}}, "at": [30, 150]}]
```

## Motivation

StructureCraft already draws plans, elevations, reinforcement, shop drawings and the bending
schedule, each as a loose DXF in metres. What an office delivers is a set of numbered sheets
with its title block, revisions and scales, as PDF. Today that is put together by hand in a CAD
program and again after each change of the model. The identification of the project (client,
address, engineer, licence, ART) is already in the project for "the title block of reports and
drawings", but no drawing uses it.

## Scope

Not in this RFC: folding marks, digital signatures, transmittals and a record of issued files,
3D views on sheets, annotations written on the sheet over a drawing (notes are placed as
content), title blocks imported from DWG, and sending to a printer (the PDF is printed).

## 1. Paper formats

The sizes are facts that do not depend on the region. They are in one data file of
`deliverables`, `sheet-formats.toml`, and every project can use all of them.

| ISO 216 | mm | ARCH | in | mm |
|---|---|---|---|---|
| A0 | 841 × 1189 | ARCH E | 36 × 48 | 914.4 × 1219.2 |
| A1 | 594 × 841 | ARCH E1 | 30 × 42 | 762.0 × 1066.8 |
| A2 | 420 × 594 | ARCH D | 24 × 36 | 609.6 × 914.4 |
| A3 | 297 × 420 | ARCH C | 18 × 24 | 457.2 × 609.6 |
| A4 | 210 × 297 | ARCH B | 12 × 18 | 304.8 × 457.2 |
| | | ARCH A | 9 × 12 | 228.6 × 304.8 |

Ids are `A0`…`A4` and `ARCH-A`…`ARCH-E1`, so that A4 and ARCH A cannot be confused. ARCH E2
(26 × 38 in) and E3 (27 × 39 in) are left out: suppliers list them, but not consistently.
They, and elongated sheets, are **custom** sizes, each side from 100 to 5000 mm.

A sheet is landscape or portrait. The default is landscape, and portrait for A4.

### Frame and margins

| | Binding edge (left) | Other edges |
|---|---|---|
| Series A | 20 mm | 10 mm |
| ARCH C, D, E1, E | 38.1 mm (1½ in) | 12.7 mm (½ in) |
| ARCH A, B | 12.7 mm (½ in) | 12.7 mm (½ in) |

The margins of series A are those of ISO 5457. Those of ARCH are an office convention, not a
standard. In Brazil the standard is ABNT NBR 16752:2020, which replaced NBR 10068 and NBR
10582; its margins (Table 4) are the same. An environment states its own:

```toml
[sheets]
format = "A1"              # the default of new sheets
title_block = "iso-180"
series = ["iso-a", "arch"] # the order of the picker; none is hidden
layout = "nbr-16752"       # the frame, grid and marks; "iso-5457" when absent
verified = true            # the margins were checked against the region's standard
[sheets.margins.iso-a]     # mm; absent: the table above
left = 20
other = 10
```

An environment without `[sheets]`, as in the snapshots of existing projects, uses the values of
this section with A1 and `iso-180`. The US environment defaults to ARCH D and `arch-strip`.

The frame is a 0.7 mm line. Centring marks and the reference grid (fields of 50 mm counted from
the centring marks, letters without I and O, numbers, and the format in the lower right field)
are drawn for series A from A3 up and can be turned on or off per sheet. `layout = "nbr-16752"`
follows NBR 16752:2020 where it asks for something else:

- the frame is a 1.0 mm line on A0 and A1 (Table 4);
- the grid is on A4 too, along its top and right sides only (4.4);
- centring marks start at the grid's outer line and end 5 mm within the frame. The text of 4.3
  says they go 10 mm beyond the frame, but its Figure 8 gives 10 mm for the whole mark, and
  Figure 22 draws it so;
- trimming marks in the four corners (4.5);
- folding marks down to A4 on landscape A0 to A3 (4.6, Figure 21). Other sizes have none.

Not followed: Table 6 admits only the scales 1:2, 1:5, 1:10 and their multiples by ten, while the
program also offers 1:25 and 1:75, which are usual in Brazilian structural drawings.

## 2. Data model

Format 21; the maps are omitted when empty.

```rust
pub sheets: BTreeMap<Id, Sheet>,
/// The title blocks the project uses: id → TOML text, exactly as admitted.
pub title_blocks: BTreeMap<String, TitleBlockFile>,
/// Logos and other images (PNG, at most 1 MiB each), by name.
pub images: BTreeMap<String, ImageFile>,
/// The project's own variables: name → label and default value.
pub variables: BTreeMap<String, Variable>,

pub struct Sheet {
    pub id: Id,
    /// Unique in the project: "EST-001".
    pub number: String,
    pub title: String,
    /// Place in the set; ties are broken by `number`.
    pub order: u32,
    pub paper: Paper,
    pub title_block: String,
    pub drawn_by: String,
    pub checked_by: String,
    pub approved_by: String,
    /// ISO 8601 date, typed or set by an issue; never the clock's.
    pub date: Option<String>,
    /// Oldest first; the last is the sheet's current revision.
    pub revisions: Vec<SheetRevision>,   // code, date, description, by
    /// Values of the project's own variables on this sheet.
    pub values: BTreeMap<String, String>,
    pub items: Vec<SheetItem>,
}

pub struct Paper {
    /// "A1", "ARCH-D" or "custom".
    pub format: String,
    /// As placed (mm): the sheet keeps its size if a table changes.
    pub width: f64,
    pub height: f64,
    pub margins: Margins,
    pub reference_grid: bool,
}

pub struct SheetItem {
    pub id: Id,
    /// Lower left corner (mm from the sheet's lower left corner).
    pub at: [f64; 2],
    pub content: SheetContent,
    /// Written under the drawing with its scale; `None`: a name made from the content.
    pub caption: Option<String>,
}

pub enum SheetContent {
    /// A plan or an elevation. `scale: None` is the view's own (RFC 0016). `crop` is a
    /// rectangle in view coordinates (m); `None` shows everything.
    View { view: ViewRef, scale: Option<u32>, crop: Option<[[f64; 2]; 2]> },
    /// The detail drawing of an element (reinforcement or shop drawing).
    Detail { element: Id, scale: u32 },
    /// Rows `first..last` of a table, so that a long one continues on other sheets.
    Table { table: SheetTable, rows: Option<[u32; 2]> }, // BendingSchedule, MaterialList,
                                                         // SheetIndex
    Note { text: String, width: f64, text_height: f64 },
    Image { name: String, width: f64 },
}
```

The items are inside their sheet, so a sheet is the unit of change and of conflict in a merge.

**Scale of a view.** Annotations are sized on paper, so a view placed at 1:100 whose own scale
is 1:50 must lay them out at 1:100. `annotation::layout` of RFC 0016 therefore takes the scale
as an argument instead of reading the view's.

## 3. Title blocks

A title block is a TOML file of cells in millimetres:

```toml
kind = "title_block"
format = 1
id = "iso-180"
title = "Corner title block, 180 mm"
anchor = "bottom_right"     # in the frame's corner; "right": a strip along the right edge
width = 180
height = 60

[[cell]]
at = [0, 40]                # lower left corner, from the block's
size = [120, 20]
label = { en-US = "Project", pt-BR = "Obra" }
text = "{project.name}"
height = 5                  # text height; the label is 1.8
align = "left"
bold = true

[[cell]]
at = [120, 40]
size = [60, 20]
image = "logo"              # an image of the project; without one, {project.company}

[[table]]
kind = "revisions"          # the latest revisions, newest at the bottom
at = [0, 60]
size = [180, 30]
row = 5
columns = { code = 15, reference = 15, date = 25, description = 95, by = 30 }
```

- In a strip (`anchor = "right"`) the height is the frame's, and a cell says whether it is
  measured `from = "top"` or `"bottom"`, so one file serves every format.
- A value too long for its cell is first narrowed to 70 % and then wrapped if the cell's height
  allows; after that it is cut with "…" and the sheet warns. Text never runs over a neighbour.
- A title block wider than the frame is refused for that sheet, with the sizes in the message.

**Built in**: `iso-180`, a corner block that fits the width of an A4 (210 − 20 − 10 = 180 mm),
and `arch-strip`, the strip usual on ARCH sheets. `iso-180` has the fields and the place that NBR
16752 (5.3) requires, and its revision table the columns of 5.4.7; `arch-strip` does not follow
that standard. Neither was checked against ISO 7200.

**An office's own** are files: in an environment (a `title_blocks` library, RFC 0014), or read
with `import_title_block`. When a sheet first uses one, its text is copied to
`Model::title_blocks`, and the project uses its copy from then on. An installed file that
differs is offered as an explicit, undoable update, as environments are.

Files are hostile input: at most 256 KiB and 200 cells, no unknown keys, no paths, finite sizes
within the block, only known variables. Images are decoded before they are accepted, with at
most 4000 px a side.

## 4. Variables

`{name}` in a title block, a caption or a note is replaced by its value; `{{` and `}}` write
braces. Values are not searched again for variables, so there is no recursion.

| Variable | From |
|---|---|
| `project.name` | `ProjectInfo` |
| `project.number`, `.client`, `.address`, `.city`, `.region`, `.country`, `.engineer`, `.profession`, `.license`, `.registration`, `.company`, `.revision`, `.notes` | `Identification` (RFC 0013) |
| `sheet.number`, `.title`, `.date`, `.designed_by`, `.drawn_by`, `.checked_by`, `.approved_by` | The sheet |
| `sheet.document_type` | The sheet, or else "Structural drawing" |
| `sheet.revision`, `.revision_date` | Its last revision; empty without one |
| `sheet.index`, `.count` | Its place in the set and the number of sheets |
| `sheet.scale` | The scale of its drawings, or "as indicated" when they differ |
| `sheet.format` | "A1", "ARCH D", "420 × 1200 mm" |
| `codes.steel`, `codes.concrete` | The environment's design codes |
| `print.date` | The day of the export |
| `user.<name>` | The project's own variables: the sheet's value, or else the default |

- The built-in ones have one source each and cannot be overridden on a sheet, so two sheets
  cannot show different clients.
- An unknown name refuses the title block or the text that uses it. A known one without a value
  leaves its cell blank, and the export lists the blanks.
- Dates are written in the project's locale.
- `print.date` is the only value that depends on when the export is made. The built-in title
  blocks do not use it, so that equal projects give equal files.

## 5. Drawing and output

### One drawing, several writers

Today each drawing writes DXF directly, in metres. They move to a common form,
`deliverables::drawing::Drawing`: lines, polylines, circles, arcs, fills, texts and images on
named layers. The functions that exist (`export::dxf`, `detail_dxf`, `schedule_dxf`) become the
drawing followed by the DXF writer, and **their files must not change**. A sheet is then a
`Drawing` in millimetres of paper that contains the others, moved, scaled and clipped, and the
PDF, the DXF and the screen all draw that.

Detail drawings have text heights in metres, for no scale in particular. On a sheet they are set
on paper (2.5 mm), which needs their labels to be placed by the scale.

### Line widths

Each layer has a width on paper: 0.50 mm for cut concrete and steel, 0.35 for reinforcement and
members seen, 0.18 for axes, dimensions and hatches, 0.70 for the frame. They are in one table,
used by the PDF and the screen. The PDF is black by default, with colours as an option.

### PDF

Written in the application, with no browser or other program. The proposed library is
[`krilla`](https://crates.io/crates/krilla) (MIT or Apache-2.0, compatible with the GPL; its
minimum Rust, 1.92, is below ours), which embeds font subsets. Phase 2 starts with a trial of
it: size added to the executable, accents, clipping and exact page size. The alternative is
`pdf-writer`, with more work of our own.

Texts use IBM Plex Sans, already distributed with the application under the OFL, so the file
looks the same everywhere and its text can be searched. Each page has its sheet's size, also in
a set that mixes formats, and is listed in the document's outline. The file says to print at
actual size.

### DXF

One file per sheet, R12, in millimetres of paper at 1:1: a 5 m span at 1:50 measures 100. The
exports of single views stay in metres for those who go on drawing. A DXF has no image: the
cell of a logo shows the company's name. Accents follow RFC 0016, section 6.

## 6. Commands

- `create_sheet {number, title, format?, size?, orientation?, title_block?, …}`,
  `set_sheet {sheet, …}`, `duplicate_sheet {sheet, number}`, `delete_sheet {sheet}`.
- `place_on_sheet {sheet, content, at, caption?}`, `set_sheet_item {sheet, item, …}`,
  `remove_from_sheet {sheet, item}`.
- `add_sheet_revision {sheets, code, date, description, by}`: the same revision on several
  sheets. A code that a sheet already has is refused.
- `renumber_sheets {pattern, start?}`: `"EST-{seq:3}"` gives EST-001, EST-002… in the order of
  the set.
- `import_title_block {text}`, `import_image {name, data}`, `delete_image {name}`.
- `set_variable {name, label?, value}`, `delete_variable {name}`: refused while a title block or
  a text uses it.
- `generate_sheets {plans?, elevations?, details?, tables?, format?, title_block?, scales?,
  detail_scales?, pattern?}`.

**`generate_sheets`** makes a first set in one transaction: a sheet per plan and elevation, and
the details of the elements asked for, laid in rows. Each drawing takes the largest scale of
`scales` (1:20, 1:25, 1:50, 1:75, 1:100 and 1:200 for views) that fits the space left by the
title block; if none fits it is refused, naming the drawing and the format it needs. A view or
detail that is already on a sheet is skipped, so running it again adds only what is missing and
moves nothing.

A change of format keeps the items where they are and warns about those now outside the frame.

Agents propose these like any change. The MCP server gains a read-only `list_sheets`.

## 7. What happens when the model changes

- Drawings are made at each display and export, so they are never out of date.
- Deleting a level, a grid line or an element also removes the items that show it, in the same
  transaction and at the point RFC 0016 introduces for this. The sheet stays, and one undo
  restores everything.
- A merge may leave an item without its view or element: it is drawn as an empty box that says
  so, and the export warns.
- Sheets do not enter the analysis. Transactions that touch only sheets, title blocks, images
  and variables keep its results valid, by the rule of RFC 0016, section 8.

**Warnings of the export**, which do not prevent it: items outside the frame, over the title
block or over one another; blank variables; cut texts; rows of a placed table that are on no
sheet; loose annotations; elements without the reinforcement their detail should show. They are
also listed in the app before exporting.

## 8. Desktop

- **Navigator:** a *Sheets* branch, in the order of the set. A double click opens the sheet, a
  drag changes its place.
- **Sheet view:** a third kind of 2D view, showing the paper as it will be printed. Views and
  elements are dragged onto it from the navigator. Items snap to each other's edges and to the
  frame; a double click on a drawing opens its view.
- **Ribbon:** a contextual *Sheet* tab with *Place view*, *Detail*, *Table*, *Note*, *Image*,
  *Revision* and *Export*.
- **Properties:** of the sheet (number, title, format, title block, people, revisions, own
  variables) and of the selected item (scale, crop, caption).
- **New sheets:** a dialog with the format (series A and ARCH, with sizes in mm or inches by the
  project's units), orientation, title block with a preview, and *Generate from the model*.
- **Title block and variables:** a window that lists those of the project, imports files and
  edits values. Title blocks are edited as text, not drawn in the app.
- **Export:** sheets to include, PDF in one file or one per sheet, or DXF, with the warnings.

On the command line: `stcad sheet list FILE` and
`stcad sheet export FILE OUT [--sheets EST-001,EST-002] [--color]`, where `OUT` is a `.pdf` or a
folder with `--format pdf|dxf`.

## 9. Compatibility

- Files of format 20 and older open without sheets. Older builds refuse format 21.
- `[sheets]` and the `title_blocks` library are new keys of `environment.toml`. Older builds
  refuse environments that use them, since unknown keys are refused.
- The existing exports and their commands are kept, with the same content.
- If this RFC is implemented before RFC 0016, it takes format 20 and needs from it the scale of
  views and `ViewRef`.

## 10. Tests

- **Formats:** every size and both orientations; ARCH to 0.1 mm; frame and grid for each.
- **Title blocks:** the built-in ones on every format they fit; hostile files (size, unknown
  keys, unknown variables, cells outside the block); long values in every cell.
- **Variables:** each one, blanks, escapes, own variables and their value per sheet; braces in a
  client's name are not expanded.
- **Commands:** every refusal; undo of `generate_sheets` and of a deleted level; repeating
  `generate_sheets` changes nothing.
- **Writers:** the existing DXF files are identical to before the change to `Drawing`.
- **PDF:** read back by a library other than the one that wrote it: page count and sizes, text
  with accents, and a known span measured on the page at its scale.
- **Format:** a format 20 file opens; a project with sheets survives save, load and merge.
- **By hand:** an A1 and an ARCH D sheet printed at actual size and measured with a ruler.

## 11. Phases

1. `Drawing` and the change of the existing drawings to it; formats, margins checked against the
   standards, data model, commands, variables and title blocks.
2. Composition of the sheet, PDF, DXF and `stcad sheet`. Sheets can be made by script from here.
3. The sheet view, its dialogs and properties.
4. `generate_sheets`, tables that continue and the sheet index.

## Alternatives

- **HTML printed by the browser**, as the report is. No new dependency, but browsers scale and
  add margins, and an exact scale cannot be promised.
- **Title blocks in DXF or DWG.** Offices have them, but where each value goes would have to be
  guessed or marked, and their fonts and blocks vary. Importing one may come later, as a way to
  make the TOML file.
- **Title blocks inside the environment only.** Simpler, but an office that works in two regions
  would need copies, and existing projects would have none until updated.
- **Paper space and viewports in DXF**, which would keep the model in metres. Worth having, but
  support for them in R12 is limited; it belongs with a later change of DXF version.
- **Issuing as a frozen copy** of each drawing. It would prove what was sent; for now the issued
  PDF does that.

## Open questions

1. ~~Margins and title block fields of NBR 16752:2020~~: read; see sections 1 and 3.
2. Whether the Brazilian default should be A1 or A0.
3. Whether logos also need SVG. PNG is enough at 300 dpi, and SVG brings its own fonts and
   external references to refuse.

## References

- ISO 216 (series A), ISO 5457 (sheet layout),
  [ISO 7200:2004](https://www.iso.org/standard/35446.html) (title block fields).
- [ABNT NBR 16752:2020](https://www.target.com.br/produtos/normas-tecnicas/45083/nbr16752-desenho-tecnico-requisitos-para-apresentacao-em-folhas-de-desenho)
  (presentation of drawing sheets).
- [ARCH sizes](https://www.engineeringtoolbox.com/drafting-paper-sizes-d_214.html).
