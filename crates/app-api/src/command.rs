//! Domain commands: the **public mutation contract**.
//!
//! The same JSON serves the CLI (`stcad apply project.stcad cmds.json`), MCP
//! (`propose_changes`) and the UI (the palette produces `Command`s). Units: SI (m, N/m).
//! Element references accept a UUID, a UUID prefix or a mark ("B101") — including
//! elements created earlier **in the same batch**.

use core_bim::{
    Approach, DimensionDirection, ExceptionalCompanions, GridDirection, LoadCategory,
    LoadDirection, LoadNature, MemberKind, MemberLoadKind, PanelLoadDirection, PanelLoadKind,
    Releases, SectionRef, SpecialCompanions, TagField, TwinRule, UnderlayLayer,
};
use serde::{Deserialize, Serialize};

use crate::annotations::{AnchorInput, LeaderInput, OffsetInput, ViewInput};
use crate::sheets::{ContentInput, SheetFields, SheetItemField};

/// The look of a grid line as a command gives it: levels by name or id.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
pub struct GridLookInput {
    /// The grid the line belongs to ("Main grid").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// Colour, sRGB 0-255 (none: the theme's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default)]
    pub pattern: core_bim::LinePattern,
    /// Lowest and highest level the line shows on (none: no limit).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_level: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top_level: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Command {
    CreateLevel {
        name: String,
        elevation: f64,
    },
    /// Edits a level (reference: name or UUID). `name` renames it; `elevation` moves it, and
    /// must stay between the levels below and above; `height` sets the distance up to the next
    /// level, moving every level above by the difference. What lies on a level that moves goes
    /// with it: member ends, slab and plate outlines, footings and nodal loads at its elevation
    /// (so beams on it move, and columns ending on it stretch).
    SetLevel {
        level: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        elevation: Option<f64>,
        #[serde(default)]
        height: Option<f64>,
    },
    /// Deletes a level; refused while elements reference it.
    DeleteLevel {
        level: String,
    },
    CreateMember {
        kind: MemberKind,
        start: [f64; 3],
        end: [f64; 3],
        /// "A572-50", "A36", "C30"…  The family (steel/concrete) is inferred.
        material: String,
        section: SectionRef,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
        /// Section rotation about the member axis (degrees).
        #[serde(default)]
        rotation: f64,
        /// End moment releases; rigid when omitted (braces are pinned when omitted).
        #[serde(default)]
        releases: Option<Releases>,
        /// Member type (name or id). Given, the member takes the type's material and section
        /// (`material` and `section` are then ignored); omitted, the member gets the type of
        /// its kind with that material and section, created when there is none.
        #[serde(default)]
        member_type: Option<String>,
    },
    /// A member type: what members of one kind share (material and section).
    CreateMemberType {
        name: String,
        kind: MemberKind,
        material: String,
        section: SectionRef,
    },
    /// Edits a member type; a new material or section goes to every member of the type.
    SetMemberType {
        member_type: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        material: Option<String>,
        #[serde(default)]
        section: Option<SectionRef>,
    },
    /// Copies a type under a new name; the listed members (of the same kind) switch to the copy.
    DuplicateMemberType {
        member_type: String,
        name: String,
        #[serde(default)]
        elements: Vec<String>,
    },
    /// Gives a member another type of its kind (it takes the type's material and section).
    SetElementType {
        element: String,
        member_type: String,
    },
    /// Deletes a member type; refused while members use it.
    DeleteMemberType {
        member_type: String,
    },
    /// Gives every member without a type one: the type of its kind with its material and
    /// section, created when there is none (files from before types existed).
    AssignMemberTypes {},
    /// Rotates a member's section about its axis (degrees).
    SetRotation {
        element: String,
        degrees: f64,
    },
    /// Sets a member's end moment releases.
    SetReleases {
        element: String,
        releases: Releases,
    },
    SetSection {
        element: String,
        section: SectionRef,
    },
    Rename {
        element: String,
        name: String,
    },
    /// Moves a member's end points (m). Direct editing in the app (grips, dragging,
    /// coordinates) produces this command.
    SetAxis {
        element: String,
        start: [f64; 3],
        end: [f64; 3],
    },
    DeleteElement {
        element: String,
    },
    /// A load on a member (RFC 0008). `kind`: `uniform` (default; `q` N/m over the whole
    /// member), `point` (`q` N at `a`), `moment` (`q` N·m at `a`, about `direction`) or
    /// `trapezoidal` (`q` N/m at `a`, default 0, to `q2`, default `q`, at `b`, default the
    /// length). `a` and `b` are metres from the member's i end (the start of beams and braces,
    /// the lower end of columns and walls). `direction`: `gravity` (default; positive
    /// downward), `x`, `y`, `z` (global, positive along the axis) or `local_x`, `local_y`,
    /// `local_z` (the member's axes: x from the i end, y the section's depth direction, z = x × y);
    /// a moment's axis cannot be `gravity`. `projected`: a global distributed load given per unit
    /// length of the member's projection (per horizontal length for gravity), e.g. snow on a
    /// rafter. `temperature` takes no `q`, positions or direction but `dt` (uniform change, K,
    /// positive warming), `dt_y` (T(+y face) − T(−y face) across the section's depth, K) and
    /// `dt_z` (T(+z face) − T(−z face) across its width, K); the member's material gives α.
    /// Examples: `{"op": "add_member_load", "element": "V1", "case": "Q", "kind": "point",
    /// "q": 20000, "a": 2.5}`, `{"op": "add_member_load", "element": "V1", "case": "G", "kind":
    /// "trapezoidal", "q": 5000, "a": 1, "b": 4}`, `{"op": "add_member_load", "element": "V1",
    /// "case": "T", "kind": "temperature", "dt": 15, "dt_y": -10}`.
    AddMemberLoad {
        element: String,
        case: String,
        /// N/m, N or N·m by kind.
        #[serde(default)]
        q: Option<f64>,
        #[serde(default)]
        direction: LoadDirection,
        #[serde(default)]
        kind: MemberLoadKind,
        #[serde(default)]
        a: Option<f64>,
        #[serde(default)]
        b: Option<f64>,
        #[serde(default)]
        q2: Option<f64>,
        #[serde(default)]
        projected: bool,
        /// Temperature: uniform change (K), positive warming.
        #[serde(default)]
        dt: Option<f64>,
        /// Temperature: T(+y face) − T(−y face) across the depth (K).
        #[serde(default)]
        dt_y: Option<f64>,
        /// Temperature: T(+z face) − T(−z face) across the width (K).
        #[serde(default)]
        dt_z: Option<f64>,
    },
    /// Moves a support in a load case (RFC 0008): the column base at `position` (m) moves by
    /// `translation` (m) and turns by `rotation` (rad), global axes. On a rigid degree of
    /// freedom of the base the support moves by the value; on a spring (RFC 0004) the spring's
    /// ground end moves; on a free one it is ignored with a warning. Records at one base in one
    /// case add up. Settlements are permanent indirect actions (NBR 8681 category `indirect`).
    /// Example: `{"op": "add_imposed_displacement", "position": [6, 0, 0], "case": "R",
    /// "translation": [0, 0, -0.01]}`.
    AddImposedDisplacement {
        position: [f64; 3],
        case: String,
        #[serde(default)]
        translation: [f64; 3],
        #[serde(default)]
        rotation: [f64; 3],
    },
    /// A load on a slab or a wall (RFC 0008). `points` are panel coordinates in m: `[x, y]` in
    /// plan for a slab (like its outline), `[s, z]` for a wall (`s` along its base line from
    /// its start, `z` the elevation). `kind`: `point` (`q` N at one point), `line` (`q` N/m at
    /// the first of two points to `q2`, default `q`, at the second), `pressure` (default; `q`
    /// Pa over the polygon `points`, or the whole panel without points), `hydrostatic`
    /// (p = `q` + `gamma`·(`z0` − z) at and below `z0`, 0 above; `q` Pa, default 0, `gamma`
    /// N/m³, `z0` m required; over a polygon or the whole panel: water, or soil with γ·K and
    /// p0 = K·surcharge) or `temperature` (`dt` uniform change and `dt_t` gradient through the
    /// thickness, K: top minus bottom for a slab, the +z face minus the −z face for a wall).
    /// A roof (RFC 0015) takes `point`, `line` and `pressure` in plan `[x, y]`; `normal` presses
    /// on its top face, perpendicular to it (a wind suction is negative), and `projected` gives
    /// a global load per plan area.
    /// `direction`: `normal` (default; downward on a slab, the wall's local z, to the left of
    /// its base line looking from start to end) or the global `gravity`, `x`, `y`, `z`; a slab
    /// takes only `normal`, `gravity` and `z`. A hydrostatic load on a slab is the uniform
    /// pressure at its elevation. Examples: `{"op": "add_panel_load", "element": "L1", "case":
    /// "Q", "kind": "point", "q": 10000, "points": [[2.5, 2]]}`, `{"op": "add_panel_load",
    /// "element": "L1", "case": "Q", "q": 3000, "points": [[0, 0], [2, 0], [2, 1.5], [0, 1.5]]}`,
    /// `{"op": "add_panel_load", "element": "PAR1", "case": "H", "kind": "hydrostatic",
    /// "gamma": 10000, "z0": 3}`.
    AddPanelLoad {
        element: String,
        case: String,
        #[serde(default)]
        kind: PanelLoadKind,
        #[serde(default)]
        direction: PanelLoadDirection,
        /// N (point), N/m (line), Pa (pressure, p0 of hydrostatic).
        #[serde(default)]
        q: Option<f64>,
        /// Line: the value at the second point (default `q`).
        #[serde(default)]
        q2: Option<f64>,
        #[serde(default)]
        points: Vec<[f64; 2]>,
        /// Hydrostatic: unit weight (N/m³).
        #[serde(default)]
        gamma: Option<f64>,
        /// Hydrostatic: the level of the free surface (m).
        #[serde(default)]
        z0: Option<f64>,
        /// Temperature: uniform change (K), positive warming.
        #[serde(default)]
        dt: Option<f64>,
        /// Temperature: gradient through the thickness (K).
        #[serde(default)]
        dt_t: Option<f64>,
        /// On a roof: a load in a global direction given per plan area or plan length (the roof
        /// live load), turned into the roof's sloped area (RFC 0015).
        #[serde(default)]
        projected: bool,
    },
    /// Concentrated load at a joint (member end): global force (N) and moment (N·m).
    AddNodalLoad {
        position: [f64; 3],
        case: String,
        force: [f64; 3],
        #[serde(default)]
        moment: [f64; 3],
    },
    /// Creates a load case ("W1" wind, "Q2" another live load…). `category` is its row of the
    /// NBR 8681:2025 tables (RFC 0007), which must fit the nature: permanent
    /// `self_weight_steel`, `equipment`, `self_weight_precast`, `self_weight_timber`,
    /// `self_weight_cast`, `industrialized`, `industrialized_in_situ`, `general`, `indirect`,
    /// `prestress`; variable `residential`, `commercial`, `storage`, `temperature`,
    /// `truncated`, `silo_reservoir`, `construction`, `footbridge`, `road_bridge`,
    /// `rail_bridge`, `crane_runway`; none for wind and accidental cases. The overrides replace
    /// the table values in every combination type: `gamma` (unfavourable γ, ≥ 0), `gamma_fav`
    /// (favourable γ, ≥ 0), `psi0`, `psi1`, `psi2` (0 to 1). `reverses_permanent` marks a
    /// variable action that can reverse the permanent ones (earth or liquid pressure).
    /// Variable and wind cases with the same `exclusive_group` ("wind", "tank") never act
    /// together in a combination (RFC 0021): the directions of the wind, a tank full or empty.
    CreateLoadCase {
        id: String,
        nature: LoadNature,
        #[serde(default)]
        description: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<LoadCategory>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gamma: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gamma_fav: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi0: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi1: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi2: Option<f64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        reverses_permanent: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclusive_group: Option<String>,
    },
    /// Edits a load case (its nature cannot change): the fields given are set, the fields
    /// listed in `clear` go back to none (the table values), e.g.
    /// `{"op": "update_load_case", "id": "Q2", "category": "storage", "psi2": 0.8}` or
    /// `{"op": "update_load_case", "id": "Q2", "clear": ["psi2"]}`.
    UpdateLoadCase {
        id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        category: Option<LoadCategory>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gamma: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        gamma_fav: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi0: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi1: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        psi2: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reverses_permanent: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exclusive_group: Option<String>,
        /// Fields to clear.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        clear: Vec<LoadCaseField>,
    },
    /// Changes the project's load combination settings (RFC 0007); the fields left out keep
    /// their value, e.g. `{"op": "set_combination_settings", "nbr8681": {"approach":
    /// "separated"}}`.
    SetCombinationSettings {
        #[serde(default)]
        nbr8681: Nbr8681Patch,
    },
    /// Changes the project's detailing settings (RFC 0010 §1): the bolt system new
    /// connections default to (`inch` or `metric`), the default bolt and anchor rod standards
    /// (from the workspace's bolt series), and the level of detail of the 3D view
    /// (`schematic` or `detailed`). Fields left out keep their value; `null` returns a field
    /// to the workspace's default, e.g. `{"op": "set_detailing_settings", "bolt_system":
    /// "metric", "bolt": "ASTM A325M"}`. Existing connections keep their bolts.
    SetDetailingSettings(DetailingPatch),
    /// Sets up the building (RFC 0013) or changes it: `name` renames the project, `settings`
    /// is a JSON merge patch (RFC 7396) over the building settings, whose keys are
    /// `identification`, `system`, `materials`, `durability`, `actions`, `criteria` and
    /// `fabrication` (`stcad schema` lists their fields): the keys given replace those of the
    /// model and a `null` clears one. The first `set_building` sets the building up, even
    /// with nothing else given, e.g. `{"op": "set_building", "name": "Tower A", "settings":
    /// {"system": {"material": "steel"}, "criteria": {"floor_deflection": 350}}}`.
    SetBuilding {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        settings: Option<serde_json::Map<String, serde_json::Value>>,
    },
    /// Deletes a load of any family — member, nodal, imposed displacement or panel — by its id
    /// (UUID or a prefix of at least 4 characters; `stcad load ls` and MCP `list_loads` list
    /// them).
    DeleteLoad {
        load: String,
    },
    /// One axis of the structural grid. Use [`grid_commands`] to build a whole grid from
    /// spacing text such as `0 3*6 4.5`.
    CreateGridLine {
        name: String,
        direction: GridDirection,
        /// Coordinate across the line (m).
        offset: f64,
        /// Its grid, colour, line type and levels (none: dash-dot, every level).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look: Option<GridLookInput>,
    },
    DeleteGridLine {
        grid: String,
    },
    /// A free grid line: a straight segment in any direction or an arc (m, degrees
    /// counter-clockwise). Its crossings with the other grid lines are reference points for
    /// columns and beam ends. Use [`sector_grid_commands`] for a whole radial grid.
    CreateGridCurve {
        name: String,
        shape: core_bim::GridShape,
        /// Its grid, colour, line type and levels (none: dash-dot, every level).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        look: Option<GridLookInput>,
    },
    /// A reference drawing under a level's plan (DXF/DWG underlay). Its geometry comes in
    /// the drawing's own frame, in metres; `offset` and `rotation` place it on the plan. The
    /// apps read the file with `underlay_import::read` and send its layers here.
    CreateUnderlay {
        level: String,
        name: String,
        /// The file it was read from (kept to reload a revision).
        source: String,
        /// "dxf" or "dwg".
        format: String,
        /// Metres per drawing unit used at import.
        unit_scale: f64,
        layers: Vec<UnderlayLayer>,
        #[serde(default)]
        offset: [f64; 2],
        /// Degrees, counter-clockwise.
        #[serde(default)]
        rotation: f64,
    },
    /// Edits a reference drawing; absent fields are kept. `layers_visible` shows or hides
    /// layers by name; `layers` (with `source`) replaces the geometry, to reload a revision.
    SetUnderlay {
        underlay: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
        #[serde(default)]
        offset: Option<[f64; 2]>,
        #[serde(default)]
        rotation: Option<f64>,
        #[serde(default)]
        opacity: Option<f64>,
        #[serde(default)]
        visible: Option<bool>,
        #[serde(default)]
        locked: Option<bool>,
        #[serde(default)]
        layers_visible: std::collections::BTreeMap<String, bool>,
        #[serde(default)]
        source: Option<String>,
        #[serde(default)]
        unit_scale: Option<f64>,
        #[serde(default)]
        layers: Option<Vec<UnderlayLayer>>,
    },
    /// Moves (one pair) or moves and turns (two pairs) a reference drawing so that the plan
    /// points `from` (where they are now, m) land on `to`.
    AlignUnderlay {
        underlay: String,
        from: Vec<[f64; 2]>,
        to: Vec<[f64; 2]>,
    },
    DeleteUnderlay {
        underlay: String,
    },
    /// A dimension between two points of a plan or an elevation (RFC 0016). Its value is always
    /// measured from the model, and points that hold on to grid lines, levels or members follow
    /// them: `{"op": "create_dimension", "view": {"plan": "L1"}, "a": {"on": "grid", "grid":
    /// "1", "at": [0, -1]}, "b": {"on": "grid", "grid": "2", "at": [6, -1]}, "direction":
    /// "horizontal", "offset": -1.0}`.
    CreateDimension {
        view: ViewInput,
        a: AnchorInput,
        b: AnchorInput,
        #[serde(default)]
        direction: DimensionDirection,
        /// Signed distance from `a` to the dimension line (m): up for a horizontal dimension, to
        /// the right for a vertical one, to the left of the way from `a` to `b` for an aligned
        /// one.
        offset: f64,
        /// On paper (mm), 1 to 20; 2.5 when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_height: Option<f64>,
    },
    /// A text on a plan or an elevation, with or without a leader to a point.
    CreateText {
        view: ViewInput,
        /// Lower left corner of the first line, in the view (m).
        at: [f64; 2],
        /// 1 to 2000 characters; line breaks allowed.
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leader: Option<AnchorInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_height: Option<f64>,
    },
    /// A tag: an element's name, section or material, read from the element, in a view that
    /// shows it.
    CreateTag {
        view: ViewInput,
        element: String,
        /// Centre of the tag from the element's reference point (m); just above it when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<[f64; 2]>,
        /// `["name", "section"]` when omitted.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<Vec<TagField>>,
        #[serde(default)]
        leader: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_height: Option<f64>,
    },
    /// Edits an annotation, given by its id (UUID or a prefix of at least 4 characters; MCP
    /// `list_annotations` lists them); absent fields are kept. A dimension has `a`, `b`,
    /// `direction` and `offset`; a text `at`, `text` and `leader` (a point, or `false`); a tag
    /// `offset` (a pair), `fields` and `leader` (true or false). All have `text_height`.
    SetAnnotation {
        annotation: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        a: Option<AnchorInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        b: Option<AnchorInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        direction: Option<DimensionDirection>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        offset: Option<OffsetInput>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        fields: Option<Vec<TagField>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        leader: Option<LeaderInput>,
    },
    DeleteAnnotation {
        annotation: String,
    },
    /// The scale of a plan or an elevation, 1:`scale` (1 to 10 000; 1:50 until it is set): it
    /// sizes the view's annotations.
    SetViewScale {
        view: ViewInput,
        scale: u32,
    },
    /// A drawing sheet (RFC 0017). Sizes and positions on sheets are mm of paper from its lower
    /// left corner. A title block that the project does not have yet is copied to it.
    CreateSheet {
        /// Unique in the project: "EST-001".
        number: String,
        #[serde(flatten)]
        fields: SheetFields,
    },
    /// Edits a sheet, given by its number or id; absent fields are kept. A change of format
    /// leaves the drawings where they are.
    SetSheet {
        sheet: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        number: Option<String>,
        /// Its place in the set, from 1.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        position: Option<u32>,
        #[serde(flatten)]
        fields: SheetFields,
    },
    /// A copy with what is placed on it, without its date and revisions, at the end of the set.
    DuplicateSheet {
        sheet: String,
        number: String,
    },
    DeleteSheet {
        sheet: String,
    },
    /// Places a drawing, a table, a note or an image: `{"view": {"plan": "L1"}, "scale": 50}`,
    /// `{"detail": "V101", "scale": 20}`, `{"table": "bending_schedule"}`,
    /// `{"note": "fck 30 MPa"}`, `{"image": "logo"}`. A change of the model shows on the sheet.
    PlaceOnSheet {
        sheet: String,
        content: ContentInput,
        /// Lower left corner, the caption under the drawing included (mm).
        at: [f64; 2],
        /// Under the drawing, above its scale; a name made from the content when absent, ""
        /// for none.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
    },
    /// Edits something placed on a sheet, given by its id or a prefix of at least 4 characters
    /// (MCP `list_sheets` lists them); absent fields are kept.
    SetSheetItem {
        sheet: String,
        item: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        caption: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scale: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        crop: Option<[[f64; 2]; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rows: Option<[u32; 2]>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text_height: Option<f64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        clear: Vec<SheetItemField>,
    },
    RemoveFromSheet {
        sheet: String,
        item: String,
    },
    /// The same revision on several sheets; refused where the code exists. The first revision
    /// of a sheet without a date gives it its own.
    AddSheetRevision {
        sheets: Vec<String>,
        code: String,
        /// ISO 8601: "2026-12-17".
        date: String,
        /// What changed: a field of the sheet's reference grid ("E8") or the part's name.
        #[serde(default, skip_serializing_if = "String::is_empty")]
        reference: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        by: String,
    },
    /// Numbers every sheet in the order of the set: "EST-{seq:3}" gives EST-001, EST-002…
    RenumberSheets {
        pattern: String,
        /// 1 when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        start: Option<u32>,
    },
    /// Brings a title block (TOML, RFC 0017 §3) to the project, or a new text of one it has.
    ImportTitleBlock {
        text: String,
    },
    /// Brings an image, or a new file of one the project has: a PNG in base64, at most 1 MiB
    /// and 4000 px a side. The built-in title blocks show the one named "logo".
    ImportImage {
        name: String,
        data: String,
    },
    /// Refused while the image is on a sheet.
    DeleteImage {
        name: String,
    },
    /// Creates or edits a variable of the project's own, written `{user.name}` in title
    /// blocks, captions and notes.
    SetVariable {
        name: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        /// On the sheets that give none of their own.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        value: Option<String>,
    },
    /// Refused while a title block or a text uses it.
    DeleteVariable {
        name: String,
    },
    /// A first set of sheets: one per plan and elevation, then the details and tables asked
    /// for, laid in rows. Each drawing takes the largest of `scales` that fits; what is already
    /// on a sheet is skipped, so that running it again adds only what is missing.
    GenerateSheets {
        /// Levels; every plan that shows something when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        plans: Option<Vec<String>>,
        /// Orthogonal grid lines; every elevation that shows something when absent.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        elevations: Option<Vec<String>>,
        /// Elements whose detail drawing to place.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        details: Vec<String>,
        /// Tables to place, continued on as many sheets as they take.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tables: Vec<core_bim::SheetTable>,
        /// Denominators for the views; 20, 25, 50, 75, 100 and 200 when empty.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        scales: Vec<u32>,
        /// Denominators for the details; 20, 25 and 50 when empty (5, 10 and 20 for
        /// connections).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        detail_scales: Vec<u32>,
        /// Numbers as in `renumber_sheets`, skipping those taken.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pattern: Option<String>,
        /// Paper, title block and people of the new sheets.
        #[serde(flatten)]
        fields: SheetFields,
    },
    /// Namespaced domain data (e.g. "concrete.reinforcement").
    SetExtension {
        element: String,
        key: String,
        value: serde_json::Value,
    },
    /// A steel connection on the end of a member (the first of `members`; the others are what it
    /// connects to). `spec` is the template with its parameters, e.g.
    /// `{"template": "shear_tab", "at": "end", "plate_thickness": 0.008, "plate_height": 0.23,
    /// "bolts": {"bolt": {"standard": "ASTM A325", "diameter": 0.02}, "rows": 3, "cols": 1,
    /// "pitch": 0.07, "gauge": 0}, "weld": {"type": "fillet", "throat": 0.005, "length": 0.23}}`.
    /// Templates: `shear_tab`, `end_plate`, `base_plate` (columns) and `anchor_plate` (a rigid
    /// plate embedded in concrete receiving a beam or brace end: `b`, `l`, `anchors`, `fc`).
    /// The plate may be named from the workspace's plate catalog instead of `plate_thickness`:
    /// `"plate": "CH 25"`; the piece keeps its own size (`b`, `l`, `plate_height`…).
    /// `material` is the plate steel.
    CreateConnection {
        members: Vec<String>,
        material: String,
        spec: serde_json::Value,
        #[serde(default)]
        name: Option<String>,
    },
    /// Changes a connection in place, keeping its id and mark (RFC 0019 §1.5). `params` is
    /// merged into the stored ones as a JSON Merge Patch (RFC 7396): objects field by field,
    /// `null` removes an optional value. A number fixes a value; `"auto"` makes a size follow
    /// the supported member again, e.g. `{"bolts": {"rows": 4}, "plate_thickness": "auto"}`.
    /// The template cannot change.
    SetConnection {
        connection: String,
        params: serde_json::Value,
    },
    /// An isolated footing (B along X, L along Y, height H; m) under a column, centred on its
    /// base. `soil_pressure` is the allowable soil pressure under service loads (Pa) and
    /// `friction` the coefficient of friction with the soil (sliding, RFC 0022); bars and cover
    /// go in the extension `concrete.footing`.
    CreateFooting {
        column: String,
        b: f64,
        l: f64,
        h: f64,
        material: String,
        soil_pressure: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        friction: Option<f64>,
        #[serde(default)]
        name: Option<String>,
    },
    /// A structural wall (RFC 0006) along the base line `start` → `end` (plan, m), from
    /// elevation `base` to `top`: a vertical member of kind `wall` whose section is
    /// `thickness` by the wall's length, at its centre and turned to its direction.
    /// Distributed bars go in the extension `concrete.wall_reinforcement`.
    CreateWall {
        start: [f64; 2],
        end: [f64; 2],
        base: f64,
        top: f64,
        thickness: f64,
        material: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    /// A strip footing (RFC 0006) along `start` → `end` (plan, m) with its top at `z`, width
    /// `b` and height `h`; it carries the walls and columns whose bases lie on that line.
    /// `soil_pressure` is the allowable soil pressure under service loads (Pa) and `friction`
    /// the coefficient of friction with the soil (sliding, RFC 0022); bars and cover go in the
    /// extension `concrete.strip_footing`.
    CreateStripFooting {
        start: [f64; 2],
        end: [f64; 2],
        z: f64,
        b: f64,
        h: f64,
        material: String,
        soil_pressure: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        friction: Option<f64>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    /// A pile cap (RFC 0006: B along X, L along Y, height H; m) under a column, centred on its
    /// base, with its piles: `piles` are their centres relative to the column ([x, y], m), of
    /// diameter `pile_diameter` and length `pile_length` below the cap's bottom, each with the
    /// allowable service load `pile_capacity` (N) of the geotechnical design. The piles are
    /// named after the cap ("B1-1", "B1-2"…) when the cap has a name. Ties go in
    /// `concrete.pile_cap`.
    CreatePileCap {
        column: String,
        b: f64,
        l: f64,
        h: f64,
        material: String,
        piles: Vec<[f64; 2]>,
        pile_diameter: f64,
        pile_length: f64,
        pile_capacity: f64,
        #[serde(default)]
        name: Option<String>,
    },
    /// A single pile (RFC 0006) with its head at `position` ([x, y, z], m), going down
    /// `length`; `capacity` is the allowable service load (N). It is checked with the pile cap
    /// above it.
    CreatePile {
        position: [f64; 3],
        diameter: f64,
        length: f64,
        material: String,
        capacity: f64,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    /// A concrete slab at a level: `outline` is the plan polygon [[x, y], …] (m); analysed by
    /// the grillage analogy when it is a rectangle aligned with the axes. Area loads go in the
    /// extension `slab.loads` ({"G": Pa, "Q": Pa}) and bars in `concrete.slab_reinforcement`.
    CreateSlab {
        level: String,
        outline: Vec<[f64; 2]>,
        thickness: f64,
        material: String,
        #[serde(default)]
        name: Option<String>,
    },
    /// A steel plate (RFC 0003): `outline` is a plane polygon [[x, y, z], …] (m) and
    /// `thickness` (m) any value; `validate` warns when it is not in the workspace's series of
    /// commercial thicknesses. Plates are not analysed.
    CreatePlate {
        outline: Vec<[f64; 3]>,
        thickness: f64,
        material: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    /// A roof (RFC 0015): a load panel, not analysed itself, whose panel loads go to the members
    /// that hold it (those whose ends lie within 0.30 m of its plane, under its outline).
    /// `outline` is a plane polygon [[x, y, z], …] (m), not vertical; `span` is `"two_way"`
    /// (default: each point to the nearest member) or `{"one_way": [dx, dy]}` (the roofing spans
    /// along that plan direction, to the member either side). `material` is the roofing's
    /// grade (default the building's steel). Example: `{"op": "create_roof", "outline": [[0, 0,
    /// 9], [12, 0, 9], [12, 6, 10.5], [0, 6, 10.5]], "span": {"one_way": [0, 1]}}`.
    CreateRoof {
        outline: Vec<[f64; 3]>,
        #[serde(default)]
        span: core_bim::RoofSpan,
        #[serde(default)]
        material: Option<String>,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        level: Option<String>,
    },
    /// Changes a roof's outline or span (RFC 0015).
    SetRoof {
        element: String,
        #[serde(default)]
        outline: Option<Vec<[f64; 3]>>,
        #[serde(default)]
        span: Option<core_bim::RoofSpan>,
    },
    /// Wind on the roofs (RFC 0015 phase 2, NBR 6123): from the building's wind data, the
    /// dynamic pressure at the top of the roofs; each roof face takes, per case, the external
    /// coefficient of its zone (EF/GH across the ridge, EG/FH along it, from the slope and h/b of
    /// the environment's `wind.toml`) minus the internal one of `cpi` that is worse for it
    /// (default `[0.2, -0.3]`), as a normal pressure. `cases` maps each wind case to the
    /// direction the wind blows towards, degrees counter-clockwise from +X in plan. It replaces
    /// every panel load the roofs (`roofs`, default all) had in those cases. Example: `{"op":
    /// "generate_roof_wind", "cases": {"W1": 0, "W2": 90}}`. The cases without an
    /// `exclusive_group` join the group `wind`: the wind blows in one direction at a time.
    GenerateRoofWind {
        cases: std::collections::BTreeMap<String, f64>,
        #[serde(default = "default_cpi")]
        cpi: Vec<f64>,
        #[serde(default)]
        roofs: Vec<String>,
    },
    /// Changes a plate's thickness (m).
    SetPlateThickness {
        element: String,
        thickness: f64,
    },
    /// An assembled component (Applications and components): X bracing, tension rods, a
    /// steel stair, a guardrail, cladding panels, a concrete stair or a water tank (RFC 0012),
    /// built of ordinary parts (members, plates, slabs, walls, connections, loads) tagged
    /// `component.part`, e.g. `{"op": "create_component", "spec": {"component": "stair",
    /// "start": [0, 0, 0], "end": [4, 0, 3]}}` or `{"op": "create_component", "spec":
    /// {"component": "concrete_stair", "layout": "u_turn", "start": [0, 0.65, 0], "end":
    /// [3.6, 0.65, 3], "landing_beam": ["P2", "P4"]}}`. `name` is the component's mark (its
    /// parts are `<name>-…`); the next free one of its kind (CV1, TR1, ESC1, GC1, PN1, RES1)
    /// when omitted.
    CreateComponent {
        spec: crate::components::ComponentSpec,
        #[serde(default)]
        name: Option<String>,
    },
    /// Deletes a component (by its mark or id) with all its parts, the connections on them
    /// and the loads it added. To edit one, delete it and create it again in one batch.
    DeleteComponent {
        component: String,
    },
    /// Runs a generator of a plugin package (RFC 0009): the plugin receives the model, the
    /// parameters (checked against its manifest, defaults filled) and the selection, and
    /// returns commands that are planned in order as part of this transaction, e.g.
    /// `{"op": "generate", "plugin": "demo-truss", "generator": "portal", "params": {"span": 20}}`.
    /// What it creates is stored as ordinary changes: the project does not need the plugin
    /// afterwards.
    Generate {
        plugin: String,
        generator: String,
        #[serde(default)]
        params: serde_json::Map<String, serde_json::Value>,
        /// Elements (marks or ids) the generator works on.
        #[serde(default)]
        selection: Vec<String>,
    },
}

impl Command {
    /// A uniform load over a whole member (N/m), today's `add_member_load`.
    pub fn uniform_load(element: &str, case: &str, q: f64, direction: LoadDirection) -> Command {
        Command::member_load(element, case, MemberLoadKind::Uniform, q, direction)
    }

    /// A member load of any kind with its value; positions and the other fields unset.
    pub fn member_load(
        element: &str,
        case: &str,
        kind: MemberLoadKind,
        q: f64,
        direction: LoadDirection,
    ) -> Command {
        Command::AddMemberLoad {
            element: element.to_string(),
            case: case.to_string(),
            q: Some(q),
            direction,
            kind,
            a: None,
            b: None,
            q2: None,
            projected: false,
            dt: None,
            dt_y: None,
            dt_z: None,
        }
    }

    /// `create_load_case` without a category or overrides.
    pub fn create_load_case(
        id: impl Into<String>,
        nature: LoadNature,
        description: impl Into<String>,
    ) -> Command {
        Command::CreateLoadCase {
            id: id.into(),
            nature,
            description: description.into(),
            category: None,
            gamma: None,
            gamma_fav: None,
            psi0: None,
            psi1: None,
            psi2: None,
            reverses_permanent: false,
            exclusive_group: None,
        }
    }

    pub fn op_name(&self) -> &'static str {
        match self {
            Command::CreateLevel { .. } => "create_level",
            Command::SetLevel { .. } => "set_level",
            Command::CreateMemberType { .. } => "create_member_type",
            Command::SetMemberType { .. } => "set_member_type",
            Command::DuplicateMemberType { .. } => "duplicate_member_type",
            Command::SetElementType { .. } => "set_element_type",
            Command::DeleteMemberType { .. } => "delete_member_type",
            Command::AssignMemberTypes { .. } => "assign_member_types",
            Command::DeleteLevel { .. } => "delete_level",
            Command::CreateMember { .. } => "create_member",
            Command::SetSection { .. } => "set_section",
            Command::Rename { .. } => "rename",
            Command::SetAxis { .. } => "set_axis",
            Command::SetRotation { .. } => "set_rotation",
            Command::SetReleases { .. } => "set_releases",
            Command::DeleteElement { .. } => "delete_element",
            Command::AddMemberLoad { .. } => "add_member_load",
            Command::AddNodalLoad { .. } => "add_nodal_load",
            Command::AddImposedDisplacement { .. } => "add_imposed_displacement",
            Command::AddPanelLoad { .. } => "add_panel_load",
            Command::CreateLoadCase { .. } => "create_load_case",
            Command::UpdateLoadCase { .. } => "update_load_case",
            Command::SetCombinationSettings { .. } => "set_combination_settings",
            Command::SetDetailingSettings(_) => "set_detailing_settings",
            Command::SetBuilding { .. } => "set_building",
            Command::DeleteLoad { .. } => "delete_load",
            Command::SetExtension { .. } => "set_extension",
            Command::CreateGridLine { .. } => "create_grid_line",
            Command::DeleteGridLine { .. } => "delete_grid_line",
            Command::CreateGridCurve { .. } => "create_grid_curve",
            Command::CreateUnderlay { .. } => "create_underlay",
            Command::SetUnderlay { .. } => "set_underlay",
            Command::AlignUnderlay { .. } => "align_underlay",
            Command::DeleteUnderlay { .. } => "delete_underlay",
            Command::CreateDimension { .. } => "create_dimension",
            Command::CreateText { .. } => "create_text",
            Command::CreateTag { .. } => "create_tag",
            Command::SetAnnotation { .. } => "set_annotation",
            Command::DeleteAnnotation { .. } => "delete_annotation",
            Command::SetViewScale { .. } => "set_view_scale",
            Command::CreateSheet { .. } => "create_sheet",
            Command::SetSheet { .. } => "set_sheet",
            Command::DuplicateSheet { .. } => "duplicate_sheet",
            Command::DeleteSheet { .. } => "delete_sheet",
            Command::PlaceOnSheet { .. } => "place_on_sheet",
            Command::SetSheetItem { .. } => "set_sheet_item",
            Command::RemoveFromSheet { .. } => "remove_from_sheet",
            Command::AddSheetRevision { .. } => "add_sheet_revision",
            Command::RenumberSheets { .. } => "renumber_sheets",
            Command::ImportTitleBlock { .. } => "import_title_block",
            Command::ImportImage { .. } => "import_image",
            Command::DeleteImage { .. } => "delete_image",
            Command::SetVariable { .. } => "set_variable",
            Command::DeleteVariable { .. } => "delete_variable",
            Command::GenerateSheets { .. } => "generate_sheets",
            Command::CreateConnection { .. } => "create_connection",
            Command::SetConnection { .. } => "set_connection",
            Command::CreateSlab { .. } => "create_slab",
            Command::CreateFooting { .. } => "create_footing",
            Command::CreateWall { .. } => "create_wall",
            Command::CreateStripFooting { .. } => "create_strip_footing",
            Command::CreatePileCap { .. } => "create_pile_cap",
            Command::CreatePile { .. } => "create_pile",
            Command::CreatePlate { .. } => "create_plate",
            Command::CreateRoof { .. } => "create_roof",
            Command::SetRoof { .. } => "set_roof",
            Command::GenerateRoofWind { .. } => "generate_roof_wind",
            Command::SetPlateThickness { .. } => "set_plate_thickness",
            Command::CreateComponent { .. } => "create_component",
            Command::DeleteComponent { .. } => "delete_component",
            Command::Generate { .. } => "generate",
        }
    }

    /// The command with its parametric sections rounded to 0.1 mm (RFC 0003), so that equal
    /// sections compare equal and members find their existing type.
    pub fn normalized(&self) -> Command {
        let norm = |s: &SectionRef| match s {
            SectionRef::Parametric(p) => SectionRef::Parametric(p.normalized()),
            other => other.clone(),
        };
        let mut c = self.clone();
        match &mut c {
            Command::CreateMember { section, .. }
            | Command::CreateMemberType { section, .. }
            | Command::SetSection { section, .. } => *section = norm(section),
            Command::SetMemberType {
                section: Some(section),
                ..
            } => *section = norm(section),
            _ => {}
        }
        c
    }
}

/// A load case field that `update_load_case` can clear.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum LoadCaseField {
    Category,
    Gamma,
    GammaFav,
    Psi0,
    Psi1,
    Psi2,
    ExclusiveGroup,
}

impl LoadCaseField {
    pub const ALL: [LoadCaseField; 7] = [
        LoadCaseField::Category,
        LoadCaseField::Gamma,
        LoadCaseField::GammaFav,
        LoadCaseField::Psi0,
        LoadCaseField::Psi1,
        LoadCaseField::Psi2,
        LoadCaseField::ExclusiveGroup,
    ];

    pub fn id(self) -> &'static str {
        match self {
            LoadCaseField::Category => "category",
            LoadCaseField::Gamma => "gamma",
            LoadCaseField::GammaFav => "gamma_fav",
            LoadCaseField::Psi0 => "psi0",
            LoadCaseField::Psi1 => "psi1",
            LoadCaseField::Psi2 => "psi2",
            LoadCaseField::ExclusiveGroup => "exclusive_group",
        }
    }
}

impl std::str::FromStr for LoadCaseField {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, String> {
        let key = s.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .into_iter()
            .find(|f| f.id() == key)
            .ok_or_else(|| {
                format!(
                    "unknown load case field '{s}' (one of: {})",
                    Self::ALL.map(LoadCaseField::id).join(", ")
                )
            })
    }
}

/// The detailing settings that `set_detailing_settings` changes: a field left out keeps its
/// value, a `null` returns it to the workspace's default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct DetailingPatch {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "nullable"
    )]
    pub bolt_system: Option<Option<core_bim::BoltSystem>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "nullable"
    )]
    pub bolt: Option<Option<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "nullable"
    )]
    pub anchor: Option<Option<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level_of_detail: Option<core_bim::LevelOfDetail>,
    /// Concrete detailing (RFC 0011): the keys given replace those of the model, a `null`
    /// returns one to its default. Keys: `stock_length` (m), `aggregate` (m), `lap_stagger`
    /// (`all`, `half`, `third`, `quarter`), `column_splice` (`lap_above_floor`, `continuous`,
    /// `coupler`), `stirrup_hooks` (`135`, `90`), `marks` (`per_project`, `per_element`),
    /// `slab_top_bars` (`{"rule": "span_fraction", "fraction": 0.25}`, `{"rule":
    /// "envelope"}` or `{"rule": "fixed", "length": 1.5}`), `mesh_for_slabs` (bool).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub concrete: Option<serde_json::Map<String, serde_json::Value>>,
}

/// A field given as `null` is `Some(None)`; a field left out stays `None`.
fn nullable<'de, T, D>(d: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Option::<T>::deserialize(d).map(Some)
}

impl DetailingPatch {
    pub fn is_empty(&self) -> bool {
        *self == DetailingPatch::default()
    }

    /// The concrete settings after the patch, checked.
    pub fn concrete(
        &self,
        current: &core_bim::ConcreteDetailing,
    ) -> Result<core_bim::ConcreteDetailing, String> {
        let Some(patch) = &self.concrete else {
            return Ok(current.clone());
        };
        let serde_json::Value::Object(mut obj) =
            serde_json::to_value(current).map_err(|e| e.to_string())?
        else {
            return Err("concrete settings are not an object".into());
        };
        for (k, v) in patch {
            if v.is_null() {
                obj.remove(k);
            } else {
                obj.insert(k.clone(), v.clone());
            }
        }
        let out: core_bim::ConcreteDetailing =
            serde_json::from_value(obj.into()).map_err(|e| format!("concrete settings: {e}"))?;
        out.validate()?;
        Ok(out)
    }

    /// `s` with the given fields changed (a concrete patch that does not check is left out:
    /// [`Self::concrete`] reports it).
    pub fn apply(&self, mut s: core_bim::DetailingSettings) -> core_bim::DetailingSettings {
        if let Ok(c) = self.concrete(&s.concrete) {
            s.concrete = c;
        }
        if let Some(v) = self.bolt_system {
            s.bolt_system = v;
        }
        if let Some(v) = &self.bolt {
            s.bolt = v.clone();
        }
        if let Some(v) = &self.anchor {
            s.anchor = v.clone();
        }
        if let Some(v) = self.level_of_detail {
            s.level_of_detail = v;
        }
        s
    }
}

/// The NBR 8681 settings that `set_combination_settings` changes; those left out keep their
/// value.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Nbr8681Patch {
    /// `separated` (γ per category, Tables 1 and 4; the default) or `grouped` (one γ for the
    /// permanent actions and one for the variable ones, Tables 2 and 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approach: Option<Approach>,
    /// Twins with favourable permanent actions: `auto` (when a reversing action leads; the
    /// default) or `all`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub favourable_twins: Option<TwinRule>,
    /// Special (ELU-ESP) combinations even without a `construction` case.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special: Option<bool>,
    /// ψ0,ef of the companion actions of special combinations: `psi0` (default) or `psi2`
    /// (the leading action lasts a very short time).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub special_companions: Option<SpecialCompanions>,
    /// ψ0,ef of the companion actions of exceptional combinations: `psi2` (a very short
    /// exceptional action: explosion, impact; the default), `psi0` or `fire` (0.7·ψ2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exceptional_companions: Option<ExceptionalCompanions>,
}

impl Nbr8681Patch {
    pub fn is_empty(&self) -> bool {
        *self == Nbr8681Patch::default()
    }

    /// `s` with the given fields changed.
    pub fn apply(&self, mut s: core_bim::Nbr8681Settings) -> core_bim::Nbr8681Settings {
        if let Some(v) = self.approach {
            s.approach = v;
        }
        if let Some(v) = self.favourable_twins {
            s.favourable_twins = v;
        }
        if let Some(v) = self.special {
            s.special = v;
        }
        if let Some(v) = self.special_companions {
            s.special_companions = v;
        }
        if let Some(v) = self.exceptional_companions {
            s.exceptional_companions = v;
        }
        s
    }
}

/// Command metadata for the command palette (UI), `--help` (CLI) and discovery (MCP).
#[derive(Debug, Clone, Copy, Serialize)]
pub struct CommandSpec {
    pub id: &'static str,
    /// i18n key of the title.
    pub title_key: &'static str,
    pub mutating: bool,
    /// Search synonyms (multilingual, regional jargon: "viga", "pilar", "beam", "column").
    pub aliases: &'static [&'static str],
}

pub const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: "create_level",
        title_key: "cmd.create_level",
        mutating: true,
        aliases: &["pavimento", "nível", "storey", "level", "floor"],
    },
    CommandSpec {
        id: "set_level",
        title_key: "cmd.set_level",
        mutating: true,
        aliases: &[
            "renomear pavimento",
            "cota",
            "pé-direito",
            "altura do pavimento",
            "rename level",
            "elevation",
            "storey height",
        ],
    },
    CommandSpec {
        id: "delete_level",
        title_key: "cmd.delete_level",
        mutating: true,
        aliases: &[
            "excluir pavimento",
            "apagar nível",
            "delete level",
            "remove storey",
        ],
    },
    CommandSpec {
        id: "create_member",
        title_key: "cmd.create_member",
        mutating: true,
        aliases: &[
            "viga", "pilar", "diagonal", "barra", "beam", "column", "brace", "member",
        ],
    },
    CommandSpec {
        id: "set_member_type",
        title_key: "cmd.set_member_type",
        mutating: true,
        aliases: &[
            "tipo",
            "tipo de barra",
            "família",
            "type",
            "member type",
            "family",
        ],
    },
    CommandSpec {
        id: "set_section",
        title_key: "cmd.set_section",
        mutating: true,
        aliases: &["perfil", "seção", "section", "profile"],
    },
    CommandSpec {
        id: "rename",
        title_key: "cmd.rename",
        mutating: true,
        aliases: &["marca", "nome", "mark", "name"],
    },
    CommandSpec {
        id: "delete_element",
        title_key: "cmd.delete_element",
        mutating: true,
        aliases: &["apagar", "excluir", "delete", "remove"],
    },
    CommandSpec {
        id: "add_member_load",
        title_key: "cmd.add_member_load",
        mutating: true,
        aliases: &[
            "carga",
            "carregamento",
            "carga pontual na barra",
            "carga trapezoidal",
            "carga triangular",
            "carga parcial",
            "momento na barra",
            "temperatura",
            "variação de temperatura",
            "load",
            "member point load",
            "trapezoidal load",
            "partial load",
            "member moment",
            "temperature",
        ],
    },
    CommandSpec {
        id: "create_footing",
        title_key: "cmd.create_footing",
        mutating: true,
        aliases: &["sapata", "fundação", "footing", "foundation", "pad"],
    },
    CommandSpec {
        id: "create_wall",
        title_key: "cmd.create_wall",
        mutating: true,
        aliases: &[
            "parede",
            "parede estrutural",
            "pilar-parede",
            "muro",
            "wall",
            "shear wall",
            "structural wall",
        ],
    },
    CommandSpec {
        id: "create_strip_footing",
        title_key: "cmd.create_strip_footing",
        mutating: true,
        aliases: &[
            "sapata corrida",
            "baldrame",
            "fundação corrida",
            "strip footing",
            "wall footing",
            "continuous footing",
        ],
    },
    CommandSpec {
        id: "create_pile_cap",
        title_key: "cmd.create_pile_cap",
        mutating: true,
        aliases: &[
            "bloco",
            "bloco de coroamento",
            "bloco sobre estacas",
            "pile cap",
            "estaqueamento",
        ],
    },
    CommandSpec {
        id: "create_pile",
        title_key: "cmd.create_pile",
        mutating: true,
        aliases: &["estaca", "estaca escavada", "hélice", "pile", "bored pile"],
    },
    CommandSpec {
        id: "create_slab",
        title_key: "cmd.create_slab",
        mutating: true,
        aliases: &["laje", "lajes", "piso", "slab", "floor slab", "deck"],
    },
    CommandSpec {
        id: "create_roof",
        title_key: "cmd.create_roof",
        mutating: true,
        aliases: &[
            "telhado",
            "cobertura",
            "painel de cobertura",
            "roof",
            "roof panel",
        ],
    },
    CommandSpec {
        id: "set_roof",
        title_key: "cmd.set_roof",
        mutating: true,
        aliases: &["editar telhado", "vão do telhado", "edit roof"],
    },
    CommandSpec {
        id: "generate_roof_wind",
        title_key: "cmd.generate_roof_wind",
        mutating: true,
        aliases: &["vento no telhado", "vento", "nbr 6123", "roof wind", "wind"],
    },
    CommandSpec {
        id: "create_plate",
        title_key: "cmd.create_plate",
        mutating: true,
        aliases: &["chapa", "placa", "plate", "steel plate"],
    },
    CommandSpec {
        id: "set_plate_thickness",
        title_key: "cmd.set_plate_thickness",
        mutating: true,
        aliases: &[
            "espessura",
            "espessura da chapa",
            "thickness",
            "plate thickness",
        ],
    },
    CommandSpec {
        id: "set_connection",
        title_key: "cmd.set_connection",
        mutating: true,
        aliases: &[
            "editar ligação",
            "parafusos",
            "automático",
            "edit connection",
            "bolts",
            "auto",
        ],
    },
    CommandSpec {
        id: "create_connection",
        title_key: "cmd.create_connection",
        mutating: true,
        aliases: &[
            "ligação",
            "conexão",
            "chapa",
            "placa de base",
            "connection",
            "fin plate",
            "shear tab",
            "end plate",
            "base plate",
        ],
    },
    CommandSpec {
        id: "create_component",
        title_key: "cmd.create_component",
        mutating: true,
        aliases: &[
            "componente",
            "aplicação",
            "escada",
            "guarda-corpo",
            "contraventamento",
            "tirante",
            "telha",
            "painel",
            "reservatório",
            "caixa d'água",
            "component",
            "stair",
            "guardrail",
            "bracing",
            "cladding",
            "water tank",
            "reservoir",
        ],
    },
    CommandSpec {
        id: "delete_component",
        title_key: "cmd.delete_component",
        mutating: true,
        aliases: &[
            "apagar componente",
            "excluir componente",
            "delete component",
        ],
    },
    CommandSpec {
        id: "generate",
        title_key: "cmd.generate",
        mutating: true,
        aliases: &["gerador", "gerar", "plugin", "generator", "generate"],
    },
    CommandSpec {
        id: "set_extension",
        title_key: "cmd.set_extension",
        mutating: true,
        aliases: &["armadura", "ferragem", "rebar", "reinforcement"],
    },
    CommandSpec {
        id: "set_axis",
        title_key: "cmd.set_axis",
        mutating: true,
        aliases: &[
            "mover",
            "esticar",
            "coordenadas",
            "geometria",
            "move",
            "stretch",
            "coordinates",
            "geometry",
        ],
    },
    CommandSpec {
        id: "add_nodal_load",
        title_key: "cmd.add_nodal_load",
        mutating: true,
        aliases: &[
            "carga nodal",
            "carga concentrada",
            "força",
            "nodal load",
            "point load",
            "force",
        ],
    },
    CommandSpec {
        id: "add_imposed_displacement",
        title_key: "cmd.add_imposed_displacement",
        mutating: true,
        aliases: &[
            "recalque",
            "deslocamento imposto",
            "deslocamento de apoio",
            "settlement",
            "support displacement",
            "imposed displacement",
        ],
    },
    CommandSpec {
        id: "add_panel_load",
        title_key: "cmd.add_panel_load",
        mutating: true,
        aliases: &[
            "carga na laje",
            "carga na parede",
            "pressão",
            "empuxo",
            "panel load",
            "slab load",
            "wall load",
            "pressure",
            "hydrostatic",
        ],
    },
    CommandSpec {
        id: "create_load_case",
        title_key: "cmd.create_load_case",
        mutating: true,
        aliases: &["caso de carga", "vento", "load case", "wind"],
    },
    CommandSpec {
        id: "update_load_case",
        title_key: "cmd.update_load_case",
        mutating: true,
        aliases: &[
            "editar caso de carga",
            "categoria da ação",
            "coeficiente de ponderação",
            "fator de combinação",
            "edit load case",
            "load category",
            "partial factor",
            "combination factor",
        ],
    },
    CommandSpec {
        id: "set_detailing_settings",
        title_key: "cmd.set_detailing_settings",
        mutating: true,
        aliases: &[
            "detalhamento",
            "sistema de parafusos",
            "parafusos em polegadas",
            "parafusos métricos",
            "nível de detalhe",
            "detailing",
            "bolt system",
            "inch bolts",
            "metric bolts",
            "level of detail",
        ],
    },
    CommandSpec {
        id: "set_building",
        title_key: "cmd.set_building",
        mutating: true,
        aliases: &[
            "edificação",
            "nova edificação",
            "editar edificação",
            "dados do projeto",
            "responsável técnico",
            "classe de agressividade",
            "dados da obra",
            "building",
            "new building",
            "edit building",
            "project data",
            "design criteria",
        ],
    },
    CommandSpec {
        id: "set_combination_settings",
        title_key: "cmd.set_combination_settings",
        mutating: true,
        aliases: &[
            "combinações",
            "ações agrupadas",
            "ações separadas",
            "nbr 8681",
            "combinations",
            "load combinations",
            "combination settings",
        ],
    },
    CommandSpec {
        id: "delete_load",
        title_key: "cmd.delete_load",
        mutating: true,
        aliases: &[
            "apagar carga",
            "remover carga",
            "delete load",
            "remove load",
        ],
    },
    CommandSpec {
        id: "set_rotation",
        title_key: "cmd.set_rotation",
        mutating: true,
        aliases: &[
            "girar",
            "rotação",
            "orientação",
            "rotate",
            "rotation",
            "orientation",
        ],
    },
    CommandSpec {
        id: "set_releases",
        title_key: "cmd.set_releases",
        mutating: true,
        aliases: &[
            "rótula",
            "articulação",
            "liberação",
            "release",
            "hinge",
            "pinned",
        ],
    },
    CommandSpec {
        id: "create_grid_line",
        title_key: "cmd.create_grid_line",
        mutating: true,
        aliases: &["eixo", "eixos", "grade", "malha", "grid", "axis", "axes"],
    },
    CommandSpec {
        id: "delete_grid_line",
        title_key: "cmd.delete_grid_line",
        mutating: true,
        aliases: &["apagar eixo", "remover eixo", "delete axis", "remove grid"],
    },
    CommandSpec {
        id: "create_grid_curve",
        title_key: "cmd.create_grid_curve",
        mutating: true,
        aliases: &[
            "eixo inclinado",
            "eixo em arco",
            "malha polar",
            "eixo paralelo",
            "eixo perpendicular",
            "skew grid",
            "arc grid",
            "radial grid",
            "sector grid",
        ],
    },
    CommandSpec {
        id: "create_underlay",
        title_key: "cmd.create_underlay",
        mutating: true,
        aliases: &[
            "importar dwg",
            "importar dxf",
            "desenho de referência",
            "arquitetura",
            "xref",
            "underlay",
            "import dwg",
            "import dxf",
        ],
    },
    CommandSpec {
        id: "set_underlay",
        title_key: "cmd.set_underlay",
        mutating: true,
        aliases: &[
            "mover desenho",
            "camadas do desenho",
            "move underlay",
            "underlay layers",
        ],
    },
    CommandSpec {
        id: "align_underlay",
        title_key: "cmd.align_underlay",
        mutating: true,
        aliases: &[
            "alinhar desenho",
            "alinhar dwg",
            "align underlay",
            "align drawing",
        ],
    },
    CommandSpec {
        id: "delete_underlay",
        title_key: "cmd.delete_underlay",
        mutating: true,
        aliases: &[
            "excluir desenho",
            "remover dwg",
            "delete underlay",
            "remove drawing",
        ],
    },
    CommandSpec {
        id: "create_dimension",
        title_key: "cmd.create_dimension",
        mutating: true,
        aliases: &["cota", "cotar", "dimension", "measure"],
    },
    CommandSpec {
        id: "create_text",
        title_key: "cmd.create_text",
        mutating: true,
        aliases: &["texto", "nota", "anotação", "text", "note", "leader"],
    },
    CommandSpec {
        id: "create_tag",
        title_key: "cmd.create_tag",
        mutating: true,
        aliases: &["identificador", "etiqueta", "tag", "label"],
    },
    CommandSpec {
        id: "set_annotation",
        title_key: "cmd.set_annotation",
        mutating: true,
        aliases: &["editar anotação", "edit annotation", "edit dimension"],
    },
    CommandSpec {
        id: "delete_annotation",
        title_key: "cmd.delete_annotation",
        mutating: true,
        aliases: &["excluir anotação", "excluir cota", "delete annotation"],
    },
    CommandSpec {
        id: "set_view_scale",
        title_key: "cmd.set_view_scale",
        mutating: true,
        aliases: &["escala da vista", "escala", "view scale", "drawing scale"],
    },
    CommandSpec {
        id: "create_sheet",
        title_key: "cmd.create_sheet",
        mutating: true,
        aliases: &["prancha", "folha", "nova prancha", "sheet", "drawing sheet"],
    },
    CommandSpec {
        id: "set_sheet",
        title_key: "cmd.set_sheet",
        mutating: true,
        aliases: &[
            "editar prancha",
            "formato da prancha",
            "edit sheet",
            "sheet format",
        ],
    },
    CommandSpec {
        id: "duplicate_sheet",
        title_key: "cmd.duplicate_sheet",
        mutating: true,
        aliases: &["duplicar prancha", "duplicate sheet", "copy sheet"],
    },
    CommandSpec {
        id: "delete_sheet",
        title_key: "cmd.delete_sheet",
        mutating: true,
        aliases: &["excluir prancha", "delete sheet"],
    },
    CommandSpec {
        id: "place_on_sheet",
        title_key: "cmd.place_on_sheet",
        mutating: true,
        aliases: &[
            "colocar vista",
            "inserir na prancha",
            "place view",
            "viewport",
        ],
    },
    CommandSpec {
        id: "set_sheet_item",
        title_key: "cmd.set_sheet_item",
        mutating: true,
        aliases: &["editar item da prancha", "edit sheet item"],
    },
    CommandSpec {
        id: "remove_from_sheet",
        title_key: "cmd.remove_from_sheet",
        mutating: true,
        aliases: &["retirar da prancha", "remove from sheet"],
    },
    CommandSpec {
        id: "add_sheet_revision",
        title_key: "cmd.add_sheet_revision",
        mutating: true,
        aliases: &["revisão", "emitir", "revision", "issue"],
    },
    CommandSpec {
        id: "renumber_sheets",
        title_key: "cmd.renumber_sheets",
        mutating: true,
        aliases: &["renumerar", "numeração", "renumber"],
    },
    CommandSpec {
        id: "import_title_block",
        title_key: "cmd.import_title_block",
        mutating: true,
        aliases: &["carimbo", "selo", "legenda", "title block"],
    },
    CommandSpec {
        id: "import_image",
        title_key: "cmd.import_image",
        mutating: true,
        aliases: &["logotipo", "logo", "imagem", "image"],
    },
    CommandSpec {
        id: "delete_image",
        title_key: "cmd.delete_image",
        mutating: true,
        aliases: &["excluir imagem", "delete image"],
    },
    CommandSpec {
        id: "set_variable",
        title_key: "cmd.set_variable",
        mutating: true,
        aliases: &[
            "variável",
            "variáveis do carimbo",
            "variable",
            "title block variables",
        ],
    },
    CommandSpec {
        id: "delete_variable",
        title_key: "cmd.delete_variable",
        mutating: true,
        aliases: &["excluir variável", "delete variable"],
    },
    CommandSpec {
        id: "generate_sheets",
        title_key: "cmd.generate_sheets",
        mutating: true,
        aliases: &["gerar pranchas", "pranchas automáticas", "generate sheets"],
    },
    CommandSpec {
        id: "analyze",
        title_key: "cmd.analyze",
        mutating: false,
        aliases: &["análise", "calcular", "processar", "analysis", "solve"],
    },
    CommandSpec {
        id: "check",
        title_key: "cmd.check",
        mutating: false,
        aliases: &["verificar", "dimensionar", "norma", "design", "code check"],
    },
    CommandSpec {
        id: "validate",
        title_key: "cmd.validate",
        mutating: false,
        aliases: &["consistência", "validar", "consistency"],
    },
    CommandSpec {
        id: "undo",
        title_key: "cmd.undo",
        mutating: true,
        aliases: &["desfazer"],
    },
    CommandSpec {
        id: "redo",
        title_key: "cmd.redo",
        mutating: true,
        aliases: &["refazer"],
    },
];

/// JSON Schema of one command (subschemas inlined), generated from the `Command` type so it
/// can never drift from what the API accepts. Used by `stcad schema` and the MCP server.
pub fn command_schema() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::draft07()
        .with(|s| s.inline_subschemas = true)
        .into_generator();
    let mut v =
        serde_json::to_value(generator.into_root_schema_for::<Command>()).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        o.remove("$schema");
    }
    v
}

/// Parses grid spacing text into absolute offsets (m): the first number is the start, the
/// next ones are spacings, `n*s` repeats a spacing. `"0 3*6 4.5"` → `[0, 6, 12, 18, 22.5]`.
/// Commas are accepted as decimal separators (`"0 4,5"`) and `;` as separators.
pub fn parse_spacing(text: &str) -> Result<Vec<f64>, String> {
    let num = |t: &str| -> Result<f64, String> {
        let v: f64 = t
            .replace(',', ".")
            .parse()
            .map_err(|_| format!("'{t}' is not a number"))?;
        if v.is_finite() {
            Ok(v)
        } else {
            Err(format!("'{t}' is not finite"))
        }
    };
    let mut tokens = text.split([' ', ';', '\t']).filter(|t| !t.is_empty());
    let Some(first) = tokens.next() else {
        return Ok(vec![]);
    };
    let mut at = num(first)?;
    let mut out = vec![at];
    for t in tokens {
        let (n, s) = match t.split_once('*') {
            Some((n, s)) => (
                n.trim()
                    .parse::<usize>()
                    .map_err(|_| format!("'{n}' is not a repeat count"))?,
                num(s.trim())?,
            ),
            None => (1, num(t)?),
        };
        if s <= 0.0 {
            return Err(format!("spacing must be positive, got '{t}'"));
        }
        if n == 0 || n > 500 || out.len() + n > 1000 {
            return Err(format!("too many grid lines in '{t}'"));
        }
        for _ in 0..n {
            at += s;
            out.push(at);
        }
    }
    Ok(out)
}

/// Default grid names: `X` lines are numbered (1, 2, 3…), `Y` lines lettered (A, B… Z, AA…).
pub fn grid_name(direction: GridDirection, index: usize) -> String {
    match direction {
        GridDirection::X => (index + 1).to_string(),
        GridDirection::Y => {
            let mut n = index;
            let mut s = String::new();
            loop {
                s.insert(0, (b'A' + (n % 26) as u8) as char);
                if n < 26 {
                    break;
                }
                n = n / 26 - 1;
            }
            s
        }
    }
}

/// Commands creating a radial grid: a line from `center` at each angle (degrees, counter-
/// clockwise from +X) out to the largest radius, and an arc at each radius spanning the first
/// to the last angle (a full circle when they are 360° apart). Lines are named S1, S2…, arcs
/// R1, R2… after `prefix`.
pub fn sector_grid_commands(
    prefix: &str,
    center: [f64; 2],
    radii: &[f64],
    angles: &[f64],
) -> Result<Vec<Command>, String> {
    if radii.is_empty() || angles.is_empty() {
        return Err("a sector grid needs at least one radius and one angle".into());
    }
    if radii.iter().any(|r| !(r.is_finite() && *r > 0.0)) {
        return Err("radii must be positive".into());
    }
    let outer = radii.iter().copied().fold(0.0, f64::max);
    let (a0, a1) = (angles[0], angles[angles.len() - 1]);
    let full = (a1 - a0 - 360.0).abs() < 1e-9;
    let mut out = vec![];
    // a full circle repeats its first line at 360°
    let n = if full { angles.len() - 1 } else { angles.len() };
    for (i, a) in angles.iter().take(n).enumerate() {
        let r = a.to_radians();
        out.push(Command::CreateGridCurve {
            name: format!("{prefix}S{}", i + 1),
            shape: core_bim::GridShape::Line {
                start: center,
                end: [center[0] + outer * r.cos(), center[1] + outer * r.sin()],
            },
            look: None,
        });
    }
    if angles.len() > 1 {
        for (i, radius) in radii.iter().enumerate() {
            out.push(Command::CreateGridCurve {
                name: format!("{prefix}R{}", i + 1),
                shape: core_bim::GridShape::Arc {
                    center,
                    radius: *radius,
                    start_angle: a0,
                    end_angle: a1,
                },
                look: None,
            });
        }
    }
    Ok(out)
}

/// Commands creating a grid from spacing text in both directions (empty text: none).
pub fn grid_commands(x: &str, y: &str) -> Result<Vec<Command>, String> {
    let mut out = vec![];
    for (dir, text) in [(GridDirection::X, x), (GridDirection::Y, y)] {
        for (i, offset) in parse_spacing(text)?.into_iter().enumerate() {
            out.push(Command::CreateGridLine {
                name: grid_name(dir, i),
                direction: dir,
                offset,
                look: None,
            });
        }
    }
    Ok(out)
}

/// The internal pressure coefficients a roof wind considers by default (NBR 6123:2023 §6.3.2.1: two
/// opposite faces equally permeable, the others not).
fn default_cpi() -> Vec<f64> {
    vec![0.2, -0.3]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spacing_syntax() {
        assert_eq!(
            parse_spacing("0 3*6 4.5").unwrap(),
            vec![0.0, 6.0, 12.0, 18.0, 22.5]
        );
        assert_eq!(parse_spacing("2,5; 4,5").unwrap(), vec![2.5, 7.0]);
        assert!(parse_spacing("0 -3").is_err());
        assert!(parse_spacing("0 x").is_err());
        assert!(parse_spacing("").unwrap().is_empty());
    }

    #[test]
    fn schema_covers_every_operation() {
        let text = command_schema().to_string();
        for spec in COMMANDS.iter().filter(|c| c.mutating) {
            if ["undo", "redo"].contains(&spec.id) {
                continue;
            }
            assert!(
                text.contains(&format!("\"{}\"", spec.id)),
                "schema lacks {}",
                spec.id
            );
        }
    }

    #[test]
    fn grid_names() {
        assert_eq!(grid_name(GridDirection::X, 0), "1");
        assert_eq!(grid_name(GridDirection::Y, 0), "A");
        assert_eq!(grid_name(GridDirection::Y, 25), "Z");
        assert_eq!(grid_name(GridDirection::Y, 26), "AA");
        assert_eq!(grid_commands("0 6", "0 5 5").unwrap().len(), 5);
    }
}
