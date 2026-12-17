//! Annotations of plans and elevations (RFC 0016) as commands give them, how they are planned,
//! and their listing for agents.

use core_bim::annotation::{
    DEFAULT_TEXT_HEIGHT, MAX_SCALE, MAX_TEXT, MIN_DIMENSION, TEXT_HEIGHTS, measure, resolve_anchor,
    tag_point, target_points,
};
use core_bim::{
    Anchor, AnchorTarget, Annotation, AnnotationKind, AnnotationState, DimensionDirection, End,
    Entity, Id, Model, Op, TagField, ViewPlane, ViewRef, ViewSettings,
};
use i18n::{Formatter, Quantity};
use serde::{Deserialize, Serialize};

use crate::Command;

/// A 2D view: `{"plan": level}` or `{"elevation": grid}`, by name or id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ViewInput {
    /// The plan of a level.
    Plan(String),
    /// The elevation along an orthogonal grid line.
    Elevation(String),
}

/// A point of an annotation and what it holds on to. `at` is in the view's coordinates (m):
/// `[x, y]` in plans, `[y, z]` in the elevation of an X line, `[x, z]` in that of a Y line. It
/// may be left out when the target alone gives the point.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "on", rename_all = "snake_case")]
pub enum AnchorInput {
    /// The start or the end of a member's axis.
    MemberEnd {
        element: String,
        end: End,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 2]>,
    },
    /// The point of a grid line nearest to `at`.
    Grid { grid: String, at: [f64; 2] },
    /// The crossing of two grid lines; the nearest to `at` when they cross twice (plans).
    GridCrossing {
        a: String,
        b: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 2]>,
    },
    /// Where a grid line meets a level (elevations).
    GridLevel {
        grid: String,
        level: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<[f64; 2]>,
    },
    /// `at` moved to the level's height (elevations).
    Level { level: String, at: [f64; 2] },
    /// A free point.
    Point { at: [f64; 2] },
}

impl From<ViewRef> for ViewInput {
    fn from(v: ViewRef) -> Self {
        match v {
            ViewRef::Plan(id) => ViewInput::Plan(id.to_string()),
            ViewRef::Elevation(id) => ViewInput::Elevation(id.to_string()),
        }
    }
}

impl From<Anchor> for AnchorInput {
    fn from(a: Anchor) -> Self {
        let at = Some(a.at);
        match a.target {
            None => AnchorInput::Point { at: a.at },
            Some(AnchorTarget::MemberEnd { element, end }) => AnchorInput::MemberEnd {
                element: element.to_string(),
                end,
                at,
            },
            Some(AnchorTarget::Grid { grid }) => AnchorInput::Grid {
                grid: grid.to_string(),
                at: a.at,
            },
            Some(AnchorTarget::GridCrossing { a, b }) => AnchorInput::GridCrossing {
                a: a.to_string(),
                b: b.to_string(),
                at,
            },
            Some(AnchorTarget::GridLevel { grid, level }) => AnchorInput::GridLevel {
                grid: grid.to_string(),
                level: level.to_string(),
                at,
            },
            Some(AnchorTarget::Level { level }) => AnchorInput::Level {
                level: level.to_string(),
                at: a.at,
            },
        }
    }
}

/// The `offset` of `set_annotation`: a distance for a dimension, a vector for a tag.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum OffsetInput {
    Across(f64),
    From([f64; 2]),
}

/// The `leader` of `set_annotation`: shown or not for a tag; for a text, the point it goes to,
/// or `false` to remove it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(untagged)]
pub enum LeaderInput {
    Shown(bool),
    To(AnchorInput),
}

fn finite(name: &str, v: &[f64]) -> Result<(), String> {
    if v.iter().all(|x| x.is_finite()) {
        Ok(())
    } else {
        Err(format!("{name} must be finite"))
    }
}

/// The view named, which must exist and, for an elevation, be that of an orthogonal line.
pub fn resolve_view(m: &Model, view: &ViewInput) -> Result<ViewRef, String> {
    match view {
        ViewInput::Plan(level) => m
            .resolve_level(level)
            .map(ViewRef::Plan)
            .map_err(|_| format!("no level matches '{level}'")),
        ViewInput::Elevation(grid) => {
            let id = resolve_grid(m, grid)?;
            if m.grids[&id].shape.is_some() {
                return Err(format!(
                    "grid line '{}' is a free line: only orthogonal axes have an elevation",
                    m.grids[&id].name
                ));
            }
            Ok(ViewRef::Elevation(id))
        }
    }
}

fn resolve_grid(m: &Model, grid: &str) -> Result<Id, String> {
    m.resolve_grid(grid)
        .map_err(|_| format!("no grid line matches '{grid}'"))
}

fn resolve_level(m: &Model, level: &str) -> Result<Id, String> {
    m.resolve_level(level)
        .map_err(|_| format!("no level matches '{level}'"))
}

fn anchor(m: &Model, view: ViewRef, input: &AnchorInput) -> Result<Anchor, String> {
    let plane = ViewPlane::of(m, view).ok_or("the annotation's view no longer exists")?;
    let only_elevation = |what: &str| {
        if plane.is_plan() {
            Err(format!(
                "a point on a {what} needs an elevation, not a plan"
            ))
        } else {
            Ok(())
        }
    };
    let (target, at) = match input {
        AnchorInput::Point { at } => {
            finite("at", at)?;
            return Ok(Anchor::free(*at));
        }
        AnchorInput::MemberEnd { element, end, at } => {
            let id = m.resolve(element).map_err(|e| e.to_string())?;
            let e = &m.elements[&id];
            let Some(axis) = e.axis() else {
                return Err(format!("'{}' is not a member: it has no ends", e.label()));
            };
            let p = match end {
                End::Start => &axis.start,
                End::End => &axis.end,
            };
            if !plane.is_plan() && !plane.contains(p) {
                return Err(format!(
                    "that end of '{}' is not in the plane of the elevation",
                    e.label()
                ));
            }
            (
                AnchorTarget::MemberEnd {
                    element: id,
                    end: *end,
                },
                *at,
            )
        }
        AnchorInput::Grid { grid, at } => (
            AnchorTarget::Grid {
                grid: resolve_grid(m, grid)?,
            },
            Some(*at),
        ),
        AnchorInput::GridCrossing { a, b, at } => {
            let (a, b) = (resolve_grid(m, a)?, resolve_grid(m, b)?);
            if !plane.is_plan() {
                return Err(
                    "a grid crossing needs a plan; in an elevation use a grid_level point".into(),
                );
            }
            (AnchorTarget::GridCrossing { a, b }, *at)
        }
        AnchorInput::GridLevel { grid, level, at } => {
            only_elevation("grid line and a level")?;
            let (grid, level) = (resolve_grid(m, grid)?, resolve_level(m, level)?);
            (AnchorTarget::GridLevel { grid, level }, *at)
        }
        AnchorInput::Level { level, at } => {
            only_elevation("level")?;
            let level = resolve_level(m, level)?;
            (AnchorTarget::Level { level }, Some(*at))
        }
    };
    if let Some(at) = at {
        finite("at", &at)?;
    }
    let points = target_points(m, view, &target, at.unwrap_or_default());
    let at = match (at, points.as_slice()) {
        (_, []) => {
            return Err(match input {
                AnchorInput::GridCrossing { a, b, .. } => {
                    format!("grid lines '{a}' and '{b}' do not cross")
                }
                AnchorInput::Grid { grid, .. } | AnchorInput::GridLevel { grid, .. } => {
                    format!("grid line '{grid}' does not cross this elevation")
                }
                _ => "the point is not in this view".into(),
            });
        }
        (None, [p]) => *p,
        (None, _) => {
            return Err("the lines cross more than once: give `at` near the crossing meant".into());
        }
        (Some(at), _) => at,
    };
    // the point itself is kept, so that it stays there if the target goes
    let mut a = Anchor {
        target: Some(target),
        at,
    };
    a.at = resolve_anchor(m, view, &a).0;
    Ok(a)
}

fn check_height(mm: f64) -> Result<f64, String> {
    if TEXT_HEIGHTS.contains(&mm) {
        Ok(mm)
    } else {
        Err(format!(
            "text_height must be between {} and {} mm on paper",
            TEXT_HEIGHTS.start(),
            TEXT_HEIGHTS.end()
        ))
    }
}

fn check_text(text: &str) -> Result<String, String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text = text.trim_end();
    if text.trim().is_empty() {
        return Err("the text must not be empty".into());
    }
    let n = text.chars().count();
    if n > MAX_TEXT {
        return Err(format!(
            "the text has {n} characters; the most is {MAX_TEXT}"
        ));
    }
    Ok(text.to_string())
}

fn check_fields(fields: &[TagField]) -> Result<Vec<TagField>, String> {
    if fields.is_empty() {
        return Err("a tag shows at least one field: name, section or material".into());
    }
    if fields
        .iter()
        .enumerate()
        .any(|(i, f)| fields[..i].contains(f))
    {
        return Err("a tag's fields must not repeat".into());
    }
    Ok(fields.to_vec())
}

fn check_dimension(m: &Model, a: &Annotation) -> Result<(), String> {
    let AnnotationKind::Dimension {
        a: pa,
        b: pb,
        direction,
        offset,
    } = &a.kind
    else {
        return Ok(());
    };
    finite("offset", &[*offset])?;
    let p = |x| resolve_anchor(m, a.view, x).0;
    if measure(p(pa), p(pb), *direction) < MIN_DIMENSION {
        return Err(match direction {
            DimensionDirection::Aligned => "the two points of the dimension coincide".into(),
            DimensionDirection::Horizontal => {
                "the two points are one above the other: a horizontal dimension measures nothing"
                    .into()
            }
            DimensionDirection::Vertical => {
                "the two points are at the same height: a vertical dimension measures nothing"
                    .into()
            }
        });
    }
    Ok(())
}

/// The operations of an annotation command.
pub(crate) fn plan(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
    let insert = |view: ViewRef, text_height: Option<f64>, kind: AnnotationKind| {
        let a = Annotation {
            id: Id::new(),
            view,
            text_height: check_height(text_height.unwrap_or(DEFAULT_TEXT_HEIGHT))?,
            kind,
        };
        check_dimension(m, &a)?;
        Ok(vec![Op::Insert {
            after: Entity::Annotation(a),
        }])
    };
    match cmd {
        Command::CreateDimension {
            view,
            a,
            b,
            direction,
            offset,
            text_height,
        } => {
            let view = resolve_view(m, view)?;
            insert(
                view,
                *text_height,
                AnnotationKind::Dimension {
                    a: anchor(m, view, a)?,
                    b: anchor(m, view, b)?,
                    direction: *direction,
                    offset: *offset,
                },
            )
        }
        Command::CreateText {
            view,
            at,
            text,
            leader,
            text_height,
        } => {
            let view = resolve_view(m, view)?;
            finite("at", at)?;
            insert(
                view,
                *text_height,
                AnnotationKind::Text {
                    at: *at,
                    text: check_text(text)?,
                    leader: leader.as_ref().map(|l| anchor(m, view, l)).transpose()?,
                },
            )
        }
        Command::CreateTag {
            view,
            element,
            offset,
            fields,
            leader,
            text_height,
        } => {
            let view = resolve_view(m, view)?;
            let id = m.resolve(element).map_err(|e| e.to_string())?;
            let e = &m.elements[&id];
            if tag_point(m, view, e).is_none() {
                return Err(format!(
                    "'{}' does not show in {}: it cannot have a tag there",
                    e.label(),
                    view_name(m, view)
                ));
            }
            let height = check_height(text_height.unwrap_or(DEFAULT_TEXT_HEIGHT))?;
            // just above the reference point, or clear of it when a leader goes there
            let offset = offset.unwrap_or_else(|| {
                let lines = if *leader { 5.0 } else { 2.5 };
                [0.0, lines * m.paper(view, height)]
            });
            finite("offset", &offset)?;
            let fields = match fields {
                Some(f) => check_fields(f)?,
                None => vec![TagField::Name, TagField::Section],
            };
            insert(
                view,
                Some(height),
                AnnotationKind::Tag {
                    element: id,
                    offset,
                    fields,
                    leader: *leader,
                },
            )
        }
        Command::SetAnnotation { .. } => set(m, cmd),
        Command::DeleteAnnotation { annotation } => {
            let id = m
                .resolve_annotation(annotation)
                .map_err(|e| e.to_string())?;
            Ok(vec![Op::Delete {
                before: Entity::Annotation(m.annotations[&id].clone()),
            }])
        }
        Command::SetViewScale { view, scale } => {
            let view = resolve_view(m, view)?;
            if !(1..=MAX_SCALE).contains(scale) {
                return Err(format!("the scale is 1:n with n from 1 to {MAX_SCALE}"));
            }
            let after = Entity::ViewSettings(ViewSettings {
                view,
                scale: *scale,
            });
            match m.view_settings.get(&view.id()) {
                Some(s) if s.scale == *scale => Err("nothing to change".into()),
                Some(s) => Ok(vec![Op::Update {
                    before: Entity::ViewSettings(s.clone()),
                    after,
                }]),
                None => Ok(vec![Op::Insert { after }]),
            }
        }
        _ => unreachable!("not an annotation command"),
    }
}

fn set(m: &Model, cmd: &Command) -> Result<Vec<Op>, String> {
    let Command::SetAnnotation {
        annotation,
        text_height,
        a,
        b,
        direction,
        offset,
        at,
        text,
        fields,
        leader,
    } = cmd
    else {
        unreachable!("not set_annotation");
    };
    let id = m
        .resolve_annotation(annotation)
        .map_err(|e| e.to_string())?;
    let before = &m.annotations[&id];
    let mut after = before.clone();
    // a field of another kind is refused, never ignored
    let kind = kind_name(&before.kind);
    let foreign = |given: &[(&str, bool)]| match given.iter().find(|g| g.1) {
        Some((name, _)) => Err(format!("a {kind} has no `{name}`")),
        None => Ok(()),
    };
    let is_tag_offset = matches!(offset, Some(OffsetInput::From(_)));
    match &mut after.kind {
        AnnotationKind::Dimension {
            a: pa,
            b: pb,
            direction: d,
            offset: o,
        } => {
            foreign(&[
                ("at", at.is_some()),
                ("text", text.is_some()),
                ("fields", fields.is_some()),
                ("leader", leader.is_some()),
            ])?;
            if is_tag_offset {
                return Err("a dimension's `offset` is one distance (m)".into());
            }
            if let Some(x) = a {
                *pa = anchor(m, before.view, x)?;
            }
            if let Some(x) = b {
                *pb = anchor(m, before.view, x)?;
            }
            if let Some(x) = direction {
                *d = *x;
            }
            if let Some(OffsetInput::Across(x)) = offset {
                *o = *x;
            }
        }
        AnnotationKind::Text {
            at: p,
            text: t,
            leader: l,
        } => {
            foreign(&[
                ("a", a.is_some()),
                ("b", b.is_some()),
                ("direction", direction.is_some()),
                ("offset", offset.is_some()),
                ("fields", fields.is_some()),
            ])?;
            if let Some(x) = at {
                finite("at", x)?;
                *p = *x;
            }
            if let Some(x) = text {
                *t = check_text(x)?;
            }
            match leader {
                None => {}
                Some(LeaderInput::To(x)) => *l = Some(anchor(m, before.view, x)?),
                Some(LeaderInput::Shown(false)) => *l = None,
                Some(LeaderInput::Shown(true)) if l.is_some() => {}
                Some(LeaderInput::Shown(true)) => {
                    return Err("a text's `leader` is the point it goes to".into());
                }
            }
        }
        AnnotationKind::Tag {
            offset: o,
            fields: f,
            leader: l,
            ..
        } => {
            foreign(&[
                ("a", a.is_some()),
                ("b", b.is_some()),
                ("direction", direction.is_some()),
                ("at", at.is_some()),
                ("text", text.is_some()),
            ])?;
            match offset {
                None => {}
                Some(OffsetInput::From(x)) => {
                    finite("offset", x)?;
                    *o = *x;
                }
                Some(OffsetInput::Across(_)) => {
                    return Err("a tag's `offset` is a pair of distances (m)".into());
                }
            }
            if let Some(x) = fields {
                *f = check_fields(x)?;
            }
            match leader {
                None => {}
                Some(LeaderInput::Shown(x)) => *l = *x,
                Some(LeaderInput::To(_)) => {
                    return Err("a tag's `leader` is true or false: it goes to the element".into());
                }
            }
        }
    }
    if let Some(h) = text_height {
        after.text_height = check_height(*h)?;
    }
    check_dimension(m, &after)?;
    if after == *before {
        return Err("nothing to change".into());
    }
    Ok(vec![Op::Update {
        before: Entity::Annotation(before.clone()),
        after: Entity::Annotation(after),
    }])
}

fn kind_name(k: &AnnotationKind) -> &'static str {
    match k {
        AnnotationKind::Dimension { .. } => "dimension",
        AnnotationKind::Text { .. } => "text",
        AnnotationKind::Tag { .. } => "tag",
    }
}

/// "plan L1", "elevation A".
pub(crate) fn view_name(m: &Model, view: ViewRef) -> String {
    match view {
        ViewRef::Plan(l) => format!("plan {}", m.levels.get(&l).map_or("?", |l| &l.name)),
        ViewRef::Elevation(g) => {
            format!("elevation {}", m.grids.get(&g).map_or("?", |g| &g.name))
        }
    }
}

/// One line about an annotation, for diffs.
pub(crate) fn describe(m: &Model, a: &Annotation) -> String {
    let what = match &a.kind {
        AnnotationKind::Dimension { .. } => {
            format!("dimension {:.3} m", a.measured(m).unwrap_or_default())
        }
        AnnotationKind::Text { text, .. } => {
            let first = text.lines().next().unwrap_or_default();
            let short: String = first.chars().take(40).collect();
            let more = if short.len() < text.len() { "…" } else { "" };
            format!("text \"{short}{more}\"")
        }
        AnnotationKind::Tag { element, .. } => format!(
            "tag of {}",
            m.elements.get(element).map_or("?".into(), |e| e.label())
        ),
    };
    format!("{what} in {}", view_name(m, a.view))
}

/// An annotation as agents read it (MCP `list_annotations`).
#[derive(Debug, Clone, Serialize)]
pub struct AnnotationView {
    pub id: String,
    /// `{"plan": level name}` or `{"elevation": grid name}`, as commands take it.
    pub view: ViewInput,
    /// "dimension", "text" or "tag".
    pub kind: &'static str,
    /// The measured value of a dimension (m).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    /// What it writes: the value in the reader's units, the text, the tag's lines.
    pub text: String,
    /// The element of a tag.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    pub state: AnnotationState,
    /// Text height on paper (mm), and the view's scale (50 is 1:50).
    pub text_height: f64,
    pub scale: u32,
}

/// The value of a dimension as it is written.
pub fn dimension_text(fmt: &Formatter, metres: f64) -> String {
    fmt.quantity(Quantity::Length, metres)
}

/// What an annotation writes now: a dimension's value in the reader's units, a text, the
/// lines of a tag.
pub fn annotation_text(m: &Model, a: &Annotation, fmt: &Formatter) -> String {
    match &a.kind {
        AnnotationKind::Dimension { .. } => dimension_text(fmt, a.measured(m).unwrap_or_default()),
        AnnotationKind::Text { text, .. } => text.clone(),
        AnnotationKind::Tag {
            element, fields, ..
        } => match m.elements.get(element) {
            Some(e) => {
                let lines: Vec<String> = fields.iter().filter_map(|f| f.text(e)).collect();
                lines.join("\n")
            }
            None => "?".into(),
        },
    }
}

/// The annotations of a view (or of all), with what they say now and their state.
pub fn annotation_views(m: &Model, view: Option<ViewRef>, fmt: &Formatter) -> Vec<AnnotationView> {
    m.annotations
        .values()
        .filter(|a| view.is_none_or(|v| v == a.view))
        .map(|a| {
            let element = match &a.kind {
                AnnotationKind::Tag { element, .. } => Some(
                    m.elements
                        .get(element)
                        .map_or(element.to_string(), |e| e.label()),
                ),
                _ => None,
            };
            let level = |l: &Id| m.levels.get(l).map(|l| l.name.clone());
            let grid = |g: &Id| m.grids.get(g).map(|g| g.name.clone());
            AnnotationView {
                id: a.id.to_string(),
                view: match &a.view {
                    ViewRef::Plan(l) => ViewInput::Plan(level(l).unwrap_or(l.to_string())),
                    ViewRef::Elevation(g) => ViewInput::Elevation(grid(g).unwrap_or(g.to_string())),
                },
                kind: kind_name(&a.kind),
                value: a.measured(m),
                text: annotation_text(m, a, fmt),
                element,
                state: a.state(m),
                text_height: a.text_height,
                scale: m.view_scale(a.view),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AgentMode, ApiError, ExecContext, Session};
    use core_bim::{Author, Origin};
    use serde_json::{Value, json};

    fn human() -> ExecContext {
        ExecContext::local_human(Origin::Cli, "t")
    }

    /// The mixed frame on grid lines 1, 2 × A, B, without its connections.
    fn session() -> Session {
        let mut s = Session::new("t", "en-US");
        let mut cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        cmds.retain(|c| !matches!(c, Command::CreateConnection { .. }));
        cmds.extend(crate::grid_commands("0 6", "0 8").unwrap());
        s.execute(&cmds, &human()).unwrap();
        s
    }

    fn cmds(v: Value) -> Vec<Command> {
        serde_json::from_value(v).unwrap()
    }

    fn run(s: &mut Session, v: Value) -> Result<(), String> {
        s.execute(&cmds(v), &human())
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    fn dimension() -> Value {
        json!({"op": "create_dimension", "view": {"plan": "Level 1"},
            "a": {"on": "grid", "grid": "1", "at": [0.2, -1.0]},
            "b": {"on": "member_end", "element": "SB1", "end": "end"},
            "direction": "horizontal", "offset": -1.0})
    }

    fn tag(element: &str) -> Value {
        json!({"op": "create_tag", "view": {"plan": "Level 1"}, "element": element})
    }

    fn only(s: &Session) -> &Annotation {
        assert_eq!(s.model().annotations.len(), 1);
        s.model().annotations.values().next().unwrap()
    }

    #[test]
    fn annotations_are_created_edited_listed_and_deleted() {
        let mut s = session();
        let plan = "Level 1";
        let all = json!([
            dimension(),
            {"op": "create_text", "view": {"elevation": "A"}, "at": [1, 1],
                "text": "Viga de transição\r\nver detalhe",
                "leader": {"on": "grid_level", "grid": "2", "level": plan}},
            tag("SB1"),
            {"op": "set_view_scale", "view": {"plan": plan}, "scale": 100},
        ]);
        run(&mut s, all).unwrap();
        let fmt = Formatter::new(i18n::Locale::PtBr, i18n::UnitSystem::SiKn);
        let list = annotation_views(s.model(), None, &fmt);
        let of = |k: &str| list.iter().find(|a| a.kind == k).unwrap();
        assert_eq!(of("dimension").text, "6,000 m");
        assert_eq!(of("dimension").value, Some(6.0));
        assert_eq!(of("dimension").scale, 100);
        assert_eq!(of("text").text, "Viga de transição\nver detalhe");
        assert_eq!(of("text").state, AnnotationState::Attached);
        assert_eq!(of("tag").element.as_deref(), Some("SB1"));
        let elevation = resolve_view(s.model(), &ViewInput::Elevation("A".into())).unwrap();
        assert_eq!(annotation_views(s.model(), Some(elevation), &fmt).len(), 1);

        let (dim, text, tag) = (
            of("dimension").id.clone(),
            of("text").id.clone(),
            of("tag").id.clone(),
        );
        run(
            &mut s,
            json!([
                {"op": "set_annotation", "annotation": dim, "offset": -2, "text_height": 3.5},
                {"op": "set_annotation", "annotation": text[..8], "leader": false, "at": [2, 2]},
                {"op": "set_annotation", "annotation": tag, "offset": [1, 1], "leader": true,
                    "fields": ["material"]},
            ]),
        )
        .unwrap();
        let m = s.model();
        let get = |id: &str| &m.annotations[&id.parse::<Id>().unwrap()];
        assert_eq!(get(&dim).text_height, 3.5);
        assert!(matches!(
            get(&dim).kind,
            AnnotationKind::Dimension { offset, .. } if offset == -2.0
        ));
        assert!(matches!(
            get(&text).kind,
            AnnotationKind::Text {
                at: [2.0, 2.0],
                leader: None,
                ..
            }
        ));
        assert!(matches!(
            &get(&tag).kind,
            AnnotationKind::Tag { leader: true, fields, .. } if fields == &[TagField::Material]
        ));
        for id in [dim, text, tag] {
            run(
                &mut s,
                json!([{"op": "delete_annotation", "annotation": id}]),
            )
            .unwrap();
        }
        assert!(s.model().annotations.is_empty());
    }

    #[test]
    fn what_is_wrong_is_refused_and_named() {
        let mut s = session();
        let plan = "Level 1";
        run(
            &mut s,
            json!([
                dimension(), tag("SB1"),
                {"op": "create_grid_curve", "name": "F",
                    "shape": {"kind": "line", "start": [0, 0], "end": [5, 5]}},
            ]),
        )
        .unwrap();
        let of = |s: &Session, dim: bool| {
            let mut v = s.model().annotations.values();
            v.find(|a| matches!(a.kind, AnnotationKind::Dimension { .. }) == dim)
                .unwrap()
                .id
                .to_string()
        };
        let (dim, tag_id) = (of(&s, true), of(&s, false));
        let p = |x: f64, y: f64| json!({"on": "point", "at": [x, y]});
        let d = |view: Value, a: Value, b: Value, direction: &str| {
            json!({"op": "create_dimension", "view": view, "a": a, "b": b,
                "direction": direction, "offset": 1.0})
        };
        let (pl, el) = (json!({"plan": plan}), json!({"elevation": "A"}));
        let text = |t: String| json!({"op": "create_text", "view": pl, "at": [0, 0], "text": t});
        let before = s.model().clone();
        for (cmd, why) in [
            (
                d(json!({"plan": "nope"}), p(0., 0.), p(1., 0.), "aligned"),
                "no level",
            ),
            (
                d(json!({"elevation": "Z"}), p(0., 0.), p(1., 0.), "aligned"),
                "no grid line",
            ),
            (
                d(json!({"elevation": "F"}), p(0., 0.), p(1., 0.), "aligned"),
                "free line",
            ),
            (
                d(pl.clone(), p(0., 0.), p(0., 0.0005), "aligned"),
                "coincide",
            ),
            (
                d(pl.clone(), p(0., 0.), p(0., 5.), "horizontal"),
                "measures nothing",
            ),
            (
                d(el.clone(), p(0., 0.), p(5., 0.), "vertical"),
                "measures nothing",
            ),
            (
                d(
                    pl.clone(),
                    json!({"on": "grid_level", "grid": "1", "level": plan}),
                    p(5., 0.),
                    "aligned",
                ),
                "needs an elevation",
            ),
            (
                d(
                    pl.clone(),
                    json!({"on": "level", "level": plan, "at": [0, 0]}),
                    p(5., 0.),
                    "aligned",
                ),
                "needs an elevation",
            ),
            (
                d(
                    el.clone(),
                    json!({"on": "grid_crossing", "a": "1", "b": "B"}),
                    p(5., 0.),
                    "aligned",
                ),
                "needs a plan",
            ),
            (
                d(
                    pl.clone(),
                    json!({"on": "grid_crossing", "a": "1", "b": "2"}),
                    p(5., 0.),
                    "aligned",
                ),
                "do not cross",
            ),
            (
                // the steel frame lies in A (y = 0), not in B (y = 8)
                d(
                    json!({"elevation": "B"}),
                    json!({"on": "member_end", "element": "SB1", "end": "start"}),
                    p(5., 0.),
                    "aligned",
                ),
                "not in the plane",
            ),
            (
                d(
                    pl.clone(),
                    json!({"on": "member_end", "element": "nope", "end": "start"}),
                    p(5., 0.),
                    "aligned",
                ),
                "no element",
            ),
            (text("  \n ".into()), "empty"),
            (text("x".repeat(2001)), "2001 characters"),
            (
                json!({"op": "create_text", "view": pl, "at": [0, 0], "text": "x",
                    "text_height": 0.5}),
                "text_height",
            ),
            (
                json!({"op": "create_tag", "view": {"elevation": "B"}, "element": "SB1"}),
                "does not show",
            ),
            (
                json!({"op": "create_tag", "view": pl, "element": "SB1", "fields": []}),
                "at least one",
            ),
            (
                json!({"op": "create_tag", "view": pl, "element": "SB1",
                    "fields": ["name", "name"]}),
                "repeat",
            ),
            (
                json!({"op": "set_view_scale", "view": pl, "scale": 0}),
                "1:n",
            ),
            (
                json!({"op": "set_view_scale", "view": pl, "scale": 10001}),
                "1:n",
            ),
            (
                json!({"op": "delete_annotation", "annotation": "abcd"}),
                "no annotation",
            ),
            (
                json!({"op": "set_annotation", "annotation": dim, "text": "x"}),
                "no `text`",
            ),
            (
                json!({"op": "set_annotation", "annotation": dim, "offset": [1, 1]}),
                "one distance",
            ),
            (
                json!({"op": "set_annotation", "annotation": tag_id, "offset": 1}),
                "pair",
            ),
            (
                json!({"op": "set_annotation", "annotation": tag_id, "at": [1, 1]}),
                "no `at`",
            ),
            (
                json!({"op": "set_annotation", "annotation": dim}),
                "nothing to change",
            ),
        ] {
            let e = run(&mut s, json!([cmd])).expect_err(&format!("{cmd}"));
            assert!(e.contains(why), "{cmd}: {e}");
        }
        // JSON cannot write them, the app can
        let nan = Command::CreateText {
            view: ViewInput::Plan(plan.into()),
            at: [f64::NAN, 0.0],
            text: "x".into(),
            leader: None,
            text_height: None,
        };
        let e = s.execute(&[nan], &human()).unwrap_err().to_string();
        assert!(e.contains("finite"), "{e}");
        assert_eq!(*s.model(), before);
    }

    /// Each row of RFC 0016 §3: one undo restores the model exactly, and redo repeats it.
    #[test]
    fn deletions_take_tags_and_views_and_loosen_the_rest() {
        let base = {
            let mut s = session();
            let plan = "Level 1";
            run(
                &mut s,
                json!([
                    dimension(), tag("SB1"),
                    {"op": "create_level", "name": "Roof", "elevation": 6},
                    {"op": "create_text", "view": {"plan": "Roof"}, "at": [0, 0], "text": "x"},
                    {"op": "set_view_scale", "view": {"plan": "Roof"}, "scale": 20},
                    {"op": "create_dimension", "view": {"elevation": "A"},
                        "a": {"on": "level", "level": plan, "at": [1, 0]},
                        "b": {"on": "level", "level": "Roof", "at": [1, 0]}, "offset": 0.5},
                    {"op": "set_view_scale", "view": {"elevation": "2"}, "scale": 25},
                    {"op": "create_text", "view": {"elevation": "2"}, "at": [0, 0], "text": "y"},
                ]),
            )
            .unwrap();
            serde_json::to_string(&s.document().to_ron().unwrap()).unwrap()
        };
        let open = || {
            let text: String = serde_json::from_str(&base).unwrap();
            let dir = std::env::temp_dir().join(format!("stcad-annot-{}", Id::new()));
            std::fs::create_dir_all(&dir).unwrap();
            let path = dir.join("p.stcad");
            std::fs::write(&path, text).unwrap();
            (Session::open(&path).unwrap(), dir)
        };
        let states = |s: &Session| {
            let mut v: Vec<(&str, AnnotationState)> = s
                .model()
                .annotations
                .values()
                .map(|a| (kind_name(&a.kind), a.state(s.model())))
                .collect();
            v.sort_by_key(|x| format!("{x:?}"));
            v
        };
        use AnnotationState::{Attached, Free, Loose};
        for (cmd, expected, settings) in [
            // its tag goes; the dimension to its end stays where it was
            (
                json!({"op": "delete_element", "element": "SB1"}),
                vec![
                    ("dimension", Attached),
                    ("dimension", Loose),
                    ("text", Free),
                    ("text", Free),
                ],
                2,
            ),
            (
                json!({"op": "delete_grid_line", "grid": "1"}),
                vec![
                    ("dimension", Attached),
                    ("dimension", Loose),
                    ("tag", Attached),
                    ("text", Free),
                    ("text", Free),
                ],
                2,
            ),
            // the elevation's note and scale go with it
            (
                json!({"op": "delete_grid_line", "grid": "2"}),
                vec![
                    ("dimension", Attached),
                    ("dimension", Attached),
                    ("tag", Attached),
                    ("text", Free),
                ],
                1,
            ),
            // the plan's note and scale go; the elevation's dimension to it is loose
            (
                json!({"op": "delete_level", "level": "Roof"}),
                vec![
                    ("dimension", Attached),
                    ("dimension", Loose),
                    ("tag", Attached),
                    ("text", Free),
                ],
                1,
            ),
        ] {
            let (mut s, dir) = open();
            let before = s.model().clone();
            let measured = |m: &Model| {
                let mut v: Vec<f64> = m
                    .annotations
                    .values()
                    .filter_map(|a| a.measured(m))
                    .collect();
                v.sort_by(f64::total_cmp);
                v
            };
            let values = measured(&before);
            run(&mut s, json!([cmd])).unwrap();
            assert_eq!(states(&s), expected, "{cmd}");
            assert_eq!(s.model().view_settings.len(), settings, "{cmd}");
            assert_eq!(measured(s.model()), values, "{cmd}: the points stay");
            let after = s.model().clone();
            let same = |a: &Model, b: &Model| {
                let mut b = b.clone();
                b.revision = a.revision;
                *a == b
            };
            s.undo(&human()).unwrap();
            assert!(same(s.model(), &before), "{cmd}: undo");
            s.redo(&human()).unwrap();
            assert!(same(s.model(), &after), "{cmd}: redo");
            std::fs::remove_dir_all(dir).ok();
        }
    }

    /// Deletions inside `delete_component` are covered by the same place.
    #[test]
    fn deleting_a_component_deletes_its_tags() {
        let mut s = session();
        run(
            &mut s,
            json!([{"op": "create_component", "name": "TR1",
                "spec": {"component": "x_bracing", "columns": ["SC1", "SC2"]}}]),
        )
        .unwrap();
        let part = crate::components::parts(s.model(), "TR1")
            .into_iter()
            .find(|id| s.model().elements[id].axis().is_some())
            .unwrap();
        let view = json!({"elevation": "A"});
        run(
            &mut s,
            json!([
                {"op": "create_tag", "view": view, "element": part.to_string()},
                {"op": "create_dimension", "view": view, "offset": 1,
                    "a": {"on": "member_end", "element": part.to_string(), "end": "start"},
                    "b": {"on": "member_end", "element": part.to_string(), "end": "end"}},
            ]),
        )
        .unwrap();
        run(
            &mut s,
            json!([{"op": "delete_component", "component": "TR1"}]),
        )
        .unwrap();
        assert_eq!(only(&s).state(s.model()), AnnotationState::Loose);
        s.undo(&human()).unwrap();
        assert_eq!(s.model().annotations.len(), 2);
    }

    #[test]
    fn agents_propose_annotations() {
        let mut s = session();
        let agent = ExecContext {
            author: Author::Agent {
                model: "m".into(),
                session: "s".into(),
            },
            origin: Origin::Mcp,
            intent: "annotate".into(),
        };
        s.policy.agent_mode = AgentMode::Autonomous;
        let p = s
            .preview(&cmds(json!([dimension(), tag("SB1")])), &agent)
            .unwrap();
        assert!(
            p.diff
                .iter()
                .any(|d| d.contains("dimension 6.000 m in plan")),
            "{:?}",
            p.diff
        );
        assert!(p.diff.iter().any(|d| d.contains("tag of SB1")));
        assert!(
            s.model().annotations.is_empty(),
            "a preview changes nothing"
        );
        s.commit_proposal(&p.token, &agent).unwrap();
        assert_eq!(s.model().annotations.len(), 2);
        // any newer revision makes a proposal stale, annotations included
        let p = s.preview(&cmds(json!([dimension()])), &agent).unwrap();
        run(&mut s, json!([tag("B1")])).unwrap();
        assert!(matches!(
            s.commit_proposal(&p.token, &agent),
            Err(ApiError::StaleProposal { .. })
        ));
    }

    /// RFC 0016 §8: what is written on the drawings does not discard the analysis.
    #[test]
    fn annotations_keep_the_analysis_valid() {
        let mut s = session();
        s.analyze();
        let first = s.current_analysis().unwrap();
        run(&mut s, json!([dimension()])).unwrap();
        let kept = s.current_analysis().expect("still valid");
        assert_eq!(kept.model_revision, s.model().revision);
        assert_eq!(kept.members.len(), first.members.len());
        s.undo(&human()).unwrap();
        assert!(s.analysis_is_current(), "undo");
        s.redo(&human()).unwrap();
        assert!(s.analysis_is_current(), "redo");

        // one running meanwhile is accepted
        s.set_self_weight(false);
        s.set_self_weight(true);
        assert!(!s.analysis_is_current());
        let job = s.analysis_job();
        run(&mut s, json!([tag("SB1")])).unwrap();
        assert!(s.accept_analysis(job.run()));
        assert!(s.analysis_is_current());

        // a transaction that changes a member as well is not
        let job = s.analysis_job();
        run(
            &mut s,
            json!([
                tag("B1"),
                {"op": "rename", "element": "SB1", "name": "SB9"},
            ]),
        )
        .unwrap();
        assert!(!s.analysis_is_current());
        assert!(!s.accept_analysis(job.run()));
        // nor are results that were not valid before the annotation
        run(
            &mut s,
            json!([{"op": "create_text", "view": {"elevation": "A"}, "at": [0, 0], "text": "x"}]),
        )
        .unwrap();
        assert!(!s.analysis_is_current());
    }

    /// A copy can bring in a tag whose element was deleted here: it is drawn and can be
    /// deleted.
    #[test]
    fn a_merged_tag_without_its_element_can_be_deleted() {
        let dir = std::env::temp_dir().join(format!("stcad-annot-{}", Id::new()));
        std::fs::create_dir_all(&dir).unwrap();
        let (ours, theirs) = (dir.join("ours.stcad"), dir.join("theirs.stcad"));
        let mut a = session();
        a.save_as(&ours, true).unwrap();
        std::fs::copy(&ours, &theirs).unwrap();
        let mut b = Session::open(&theirs).unwrap();
        run(&mut b, json!([tag("SB1")])).unwrap();
        run(&mut a, json!([{"op": "delete_element", "element": "SB1"}])).unwrap();
        a.merge(&theirs, false, &human()).unwrap();
        let t = only(&a).clone();
        assert_eq!(t.state(a.model()), AnnotationState::Loose);
        let drawn = core_bim::annotation::layout(a.model(), &t, 50, &|v| v.to_string()).unwrap();
        assert_eq!(drawn.texts[0].text, "?");
        run(
            &mut a,
            json!([{"op": "delete_annotation", "annotation": t.id.to_string()}]),
        )
        .unwrap();
        assert!(a.model().annotations.is_empty());
        std::fs::remove_dir_all(dir).ok();
    }
}
