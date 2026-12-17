# RFC 0016: Annotations: dimensions, texts and tags in plans and elevations

- Status: accepted (phases 1 to 3 implemented; the `\U+XXXX` escapes of section 6 are still to
  be checked in a CAD program)
- Date: 2026-12-15
- Touches: `core_bim::{annotation (new), model, document}` (format 20), `app_api::{command,
  session}`, `deliverables::export` (DXF), the CLI's DXF export, the MCP server
  (`list_annotations`), the desktop app's 2D views, ribbon, navigator and properties, `i18n`

## Summary

An **annotation** is something the user writes on a plan or an elevation. It belongs to that
view and is one of three kinds:

- a **dimension** between two points, whose value is always measured from the model;
- a **text**, with or without a leader to a point;
- a **tag**, which shows an element's name, section or material, read from the element.

Annotations hold on to the model: a dimension between two axes follows them when they move.
Their sizes are in millimetres on paper, and each view has a scale that turns them into model
lengths. They are drawn in the app's 2D views and in the DXF of the view, and never enter the
analysis or the checks.

```json
{"op": "create_dimension", "view": {"plan": "L1"},
 "a": {"on": "grid", "grid": "1", "at": [0, -1]},
 "b": {"on": "grid", "grid": "2", "at": [6, -1]},
 "direction": "horizontal", "offset": -1.0}
```

## Motivation

The 2D views show only labels that the program makes: marks, grid names, levels. An engineer
who wants to state a span, explain a detail or show a section on the plan exports the DXF and
writes it in a CAD program. That work is lost at the next export, and the dimensions typed
there do not follow the model.

## Scope

In this RFC: dimensions, texts and tags in plans and in the elevations of orthogonal axes.

Not in this RFC:

- **Review notes** (comments on elements with an author, replies and an open or resolved
  state). They are not part of the drawing and get their own RFC.
- Annotations in the 3D view, in IFC, on sheets and in the detail drawings of elements.
- Radial and angular dimensions, dimensions chained in one object, and dimensions that drive
  the model: a dimension only measures.
- A typed value in place of the measured one. A dimension must not disagree with the model.

## 1. Data model

The model gains two maps (format 20), both omitted when empty:

```rust
pub annotations: BTreeMap<Id, Annotation>,
/// By the id of the level or the grid line of the view. A view without an entry is at 1:50.
pub view_settings: BTreeMap<Id, ViewSettings>,

pub struct ViewSettings {
    pub view: ViewRef,
    /// The denominator of the scale: 50 is 1:50. From 1 to 10 000.
    pub scale: u32,
}

pub enum ViewRef {
    Plan(Id),      // a level
    Elevation(Id), // an orthogonal grid line
}

pub struct Annotation {
    pub id: Id,
    pub view: ViewRef,
    /// Text height on paper (mm): 2.5 by default, from 1 to 20.
    pub text_height: f64,
    pub kind: AnnotationKind,
}

pub enum AnnotationKind {
    Dimension {
        a: Anchor,
        b: Anchor,
        direction: DimensionDirection, // Aligned, Horizontal, Vertical
        /// Signed distance from `a` to the dimension line (m), across the measured direction.
        offset: f64,
    },
    Text {
        /// Lower left corner of the first line.
        at: [f64; 2],
        /// 1 to 2000 characters; line breaks allowed.
        text: String,
        leader: Option<Anchor>,
    },
    Tag {
        element: Id,
        /// Centre of the tag, relative to the element's reference point (m).
        offset: [f64; 2],
        /// At least one of Name, Section, Material, without repeats; one line each.
        fields: Vec<TagField>,
        leader: bool,
    },
}
```

`Entity` and `EntityKey` gain `Annotation` and `ViewSettings`, so both are versioned, undone,
merged and proposed like everything else.

**View coordinates.** Every `[f64; 2]` above is in metres in the view: `[x, y]` in plans,
`[y, z]` in the elevation of an X line and `[x, z]` in that of a Y line. These are the
coordinates the 2D views and the DXF already use. An elevation's annotations therefore go with
its axis when the axis moves.

**A tag's reference point** is the middle of a member that lies in the view, the axis of a
column cut by or rising from the plan, and the middle of the outline's bounding box for slabs,
roofs and plates, or the position of footings, caps and piles.

## 2. Anchors

```rust
pub struct Anchor {
    /// What the point holds on to; `None` for a free point.
    pub target: Option<AnchorTarget>,
    /// The point when it was last set (view coordinates).
    pub at: [f64; 2],
}

pub enum AnchorTarget {
    MemberEnd { element: Id, end: End },     // start or end of the axis
    Grid { grid: Id },                       // the point of the line nearest to `at`
    GridCrossing { a: Id, b: Id },           // the crossing nearest to `at` (arcs have two)
    GridLevel { grid: Id, level: Id },       // elevations
    Level { level: Id },                     // elevations: `at` moved to the level's height
}
```

One function, `resolve_anchor(model, view, anchor)`, gives an anchor's point:

- **free**: no target; the point is `at`;
- **attached**: the target exists and gives a point, projected onto the view;
- **loose**: there is a target, but it no longer exists or gives no point (two axes that no
  longer cross); the point is `at`.

The state is derived and never stored. The app draws anything with a loose anchor in the
warning colour and says why in its properties; *Reattach* picks a new point. The DXF draws it
like the others, and the export reports how many loose annotations it contains.

## 3. What happens when the model changes

**Moves need no operation.** Positions and values are worked out at each drawing, so moving an
axis, a level or a member changes neither the annotations nor the journal.

**Deletions** are handled in one place, after `plan_one` has given a command's operations, so
that every command that deletes is covered (`delete_element`, `delete_component`,
`delete_grid_line`, `delete_level`…). For each deleted entity, in the same transaction and
before the deletion:

| Deleted | Annotations |
|---|---|
| An element | Its tags are deleted. Anchors on it take its last point as `at` and become loose. |
| A grid line | The annotations and the settings of its elevation are deleted. Other anchors on it become loose. |
| A level | The annotations and the settings of its plan are deleted. Other anchors on it become loose. |

An anchor's `target` is kept when it becomes loose. One undo brings back the entity, the
deleted annotations and the attachment. Annotations never prevent a deletion.

**Merges** work entity by entity, so a copy can bring in a tag whose element was deleted here.
Nothing may therefore assume that a reference exists: a tag without its element is drawn as
loose, at its offset from the view's origin, with `?` as its text, and can be deleted.

**Elements outside the view.** A tag is refused at creation when the element does not show in
the view. If the element later leaves the view, its tag is not drawn; the navigator lists it as
hidden.

## 4. Sizes and drawing

A paper size `s` (mm) at scale 1:`n` is `s · n / 1000` metres in the model: text of 2.5 mm at
1:50 is 0.125 m high. Changing a view's scale resizes all its annotations. It does not move
their points or dimension lines, which are model lengths.

`core_bim::annotation::layout(model, annotation)` returns plain primitives (lines and texts
with position, height and alignment, in view coordinates). Both the 2D view and the DXF draw
them, so that the two cannot differ. Its proportions are multiples of the text height, so one
number controls an annotation's size:

- **Dimension**: extension lines, the dimension line, an oblique tick at each end and the value
  centred above the line, written so that it reads from below or from the right.
- **Text**: lines 1.5 heights apart; a leader goes from the text's first line to its point and
  ends in an arrow.
- **Tag**: its lines centred; a leader goes to the element's reference point.

The value of a dimension is formatted as `Quantity::Length` in the project's units and locale,
which is how the app writes spans elsewhere.

An element with a tag in a view loses its automatic label in that view, on screen and in the
DXF, so that its name is not written twice.

On screen, texts under 5 px high are not drawn; the lines are.

## 5. Commands

- `create_dimension {view, a, b, direction?, offset, text_height?}`; `direction` defaults to
  `aligned`.
- `create_text {view, at, text, leader?, text_height?}`.
- `create_tag {view, element, offset?, fields?, leader?, text_height?}`; `fields` defaults to
  `["name", "section"]`.
- `set_annotation {annotation, …}`: the fields of its kind; absent ones are kept. A field of
  another kind is refused.
- `delete_annotation {annotation}`.
- `set_view_scale {view, scale}`.

`view` is `{"plan": level}` or `{"elevation": grid}`. Levels, grid lines and elements are given
by name or id, as in other commands; annotations have no name and are given by id. An anchor is
`{"on": "member_end" | "grid" | "grid_crossing" | "grid_level" | "level" | "point", …, "at"}`;
`at` may be left out when the target alone gives the point (a member end, a grid × level point,
or a crossing of two straight lines).

Refused, with a message that names the problem: an unknown reference, an elevation of a free
grid line, a `grid_level` or `level` anchor in a plan, a member end that is not in an
elevation's plane, two points that measure less than 1 mm in the dimension's direction, an
empty or too long text, non-finite numbers, and sizes or scales out of range.

Agents propose annotations through `propose_changes` like any change. The MCP server gains a
read-only `list_annotations {view?}`, which gives each annotation with its measured value or
text and its state (attached, free or loose). Scripts and plugins send the same commands.

## 6. DXF

`export::dxf` takes the view's `ViewRef` in place of an elevation, and the caller's locale and
units. Annotations go on three new layers: `DIMENSIONS`, `NOTES` and `TAGS`. Files of views
without annotations keep today's content.

Dimensions are lines and texts, not `DIMENSION` entities: in R12 those need blocks and styles
that CAD programs redraw each in its own way. They cannot be edited as dimensions in the CAD.

**Accents.** The DXF writer replaces every character outside ASCII with `?`, which would spoil
Portuguese notes ("Viga de transi??o"). It will write them as `\U+XXXX`. This also corrects the
existing labels. The escape is newer than R12, so it is to be checked in a CAD program, as well
as with our own DXF reader, before it is accepted; if it is not read, the alternative is
`$DWGCODEPAGE ANSI_1252` with the file written in that encoding.

## 7. Desktop

- **Ribbon:** an *Annotate* group in the Model tab, with *Dimension*, *Text* and *Tag*, enabled
  in 2D views only; in 3D their tooltip says why.
- **Dimension:** click two points and then the line's position. It is aligned; Shift makes it
  horizontal or vertical, whichever is nearer to the pointer. The points use the view's snap,
  which must now also say *what* it snapped to and gains grid lines and level lines as targets
  of this tool. Esc cancels.
- **Text:** click the position and type. Dragging from the click makes a leader to the point
  where the drag began.
- **Tag:** click an element; with elements selected, the tool tags all of those in the view in
  one transaction.
- **Editing:** annotations are selected, dragged and deleted like other objects. Dragging moves
  a dimension's line, a text or a tag; the grips of a selected annotation move its points.
  A drag is one transaction, made on release.
- **Properties:** the fields of the kind, the measured value (read only), what each point is
  attached to, and *Reattach* for loose ones.
- **Scale:** a selector in the 2D view, with 1:20, 1:25, 1:50, 1:75, 1:100 and 1:200, or a
  typed one. It is saved with the project and can be undone. It does not change the zoom.
- **Navigator:** annotations are listed under their view, with loose and hidden ones marked.

Dialogs and properties follow the ConstructCraft look already in use. Every text goes in all
the locales.

## 8. Compatibility

- Files of format 19 and older open with no annotations and every view at 1:50. The maps are
  omitted when empty, but a saved file is of format 20, which older builds refuse, as with
  every format before it.
- `export::dxf` and `DxfView` change their signature; their callers are the app and the CLI.
- The commands and the MCP tool are additions.
- The analysis, the checks, the reports and the IFC do not read annotations. Every transaction
  raises the model's revision, however, and the session takes results as valid only when their
  `model_revision` is the model's, so writing a note would discard the analysis. A transaction
  (also an undo or a redo) whose operations touch only annotations and view settings therefore
  carries results that were valid before it over to the new revision. An analysis that is
  running meanwhile is accepted under the same rule. Proposals keep today's rule: any newer
  revision makes them stale.

## 9. Tests

- **Format:** a format 19 fixture opens; annotations of every kind survive save and load; a
  model without any writes neither map.
- **Anchors:** each target resolves in the views that allow it; a dimension follows a moved
  axis and member; crossings of an arc keep the nearer one; targets that stop crossing are
  loose.
- **Deletions:** each row of the table in section 3, also through `delete_component`; one undo
  restores the model exactly, and redo repeats it.
- **Merge:** a tag whose element was deleted in the other copy is drawn and can be deleted.
- **Commands:** every refusal of section 5; an agent's proposal, its preview and commit.
- **Layout:** sizes at 1:50 and 1:100; reading direction of values; metric and imperial units.
- **DXF:** layers, geometry and accents, read back with the DXF reader of `underlay_import`.
- **Results:** adding an annotation, and undoing it, keeps the analysis valid, also when it
  was running at that moment; a transaction that changes a member as well does not.
- **Desktop:** a check by hand of each tool in a plan and an elevation.

## 10. Phases

1. Data model, anchors, deletions, commands, validity of results and `list_annotations`.
2. Layout and DXF, with the correction of accents.
3. Drawing, selection and scale in the 2D views, then the three tools, properties and navigator.

Each phase builds, passes the tests and can be merged alone.

## Alternatives

- **Coordinates only.** Much simpler, but a dimension would go on showing an old span after the
  model changed, with nothing to say so.
- **References only.** Always consistent, but no note or dimension could go where there is no
  object.
- **Sizes in model units.** They need no view scale, but a change of scale would mean editing
  every annotation.
- **Deleting dimensions with their element.** Simpler, but work would disappear without notice.
  A loose dimension shows what must be reviewed.
