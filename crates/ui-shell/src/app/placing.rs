//! Placement tools (Tekla style): clicking Beam, Column or Brace in the Steel or Concrete group
//! starts the tool and the side panel shows its settings — section, material, rotation, the
//! levels it is tied to, end releases — instead of a dialog in front of the model. Each tool
//! (kind × material) keeps its own settings and named presets ("standard" and the ones the
//! user saves), remembered between sessions.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::*;

/// The preset every tool starts with.
pub(crate) const STANDARD: &str = "standard";

/// Settings of one placement tool.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct PlaceSettings {
    /// Mark prefix ("P", "V"); empty: the workspace's.
    pub mark_prefix: String,
    /// Steel grade or concrete class.
    pub grade: String,
    /// Steel section designation (catalog or parametric).
    pub profile: String,
    /// Concrete section (cm).
    pub b_cm: f64,
    pub h_cm: f64,
    /// Rotation of the section about the member axis (degrees).
    pub rotation: f64,
    /// Both ends pinned.
    pub pinned: bool,
    /// Levels the member is tied to, by name (`None`: from the view it is placed in), and the
    /// offsets from them (m). Columns use both; beams and braces use the top one as their level.
    pub base_level: Option<String>,
    pub base_offset: f64,
    pub top_level: Option<String>,
    pub top_offset: f64,
    /// Braces: one between two clicks, or an X, K, V or A in a panel of four clicked corners.
    pub brace_pattern: crate::bracing::BracePattern,
}

impl Default for PlaceSettings {
    fn default() -> Self {
        Self {
            mark_prefix: String::new(),
            grade: String::new(),
            profile: String::new(),
            b_cm: 20.0,
            h_cm: 50.0,
            rotation: 0.0,
            pinned: false,
            base_level: None,
            base_offset: 0.0,
            top_level: None,
            top_offset: 0.0,
            brace_pattern: crate::bracing::BracePattern::Single,
        }
    }
}

impl PlaceSettings {
    /// The "standard" settings of a tool in a workspace.
    pub(crate) fn standard(kind: MemberKind, family: MaterialFamily, ws: &Workspace) -> Self {
        let profiles = ws.profiles();
        let pick = |wanted: &[&str]| {
            wanted
                .iter()
                .find(|w| profiles.contains(w))
                .map(|w| w.to_string())
                .or_else(|| profiles.iter().rev().nth(1).map(|p| p.to_string()))
                .unwrap_or_default()
        };
        let (grade, profile, (b, h)) = match family {
            MaterialFamily::Steel => (
                ws.steel_grades
                    .first()
                    .copied()
                    .unwrap_or("A36")
                    .to_string(),
                match kind {
                    MemberKind::Column => pick(&["HP310x79", "W310x97", "HEB300", "W250x73"]),
                    MemberKind::Beam => pick(&["W310x38.7", "IPE300", "W250x25.3"]),
                    MemberKind::Brace | MemberKind::Wall => pick(&["W150x13", "W200x15", "IPE160"]),
                },
                (20.0, 50.0),
            ),
            MaterialFamily::Concrete => (
                ws.concrete_classes
                    .get(2)
                    .or(ws.concrete_classes.first())
                    .copied()
                    .unwrap_or("C30")
                    .to_string(),
                String::new(),
                match kind {
                    MemberKind::Column => (25.0, 40.0),
                    // a wall's thickness; its length comes from the clicks
                    MemberKind::Wall => (20.0, 0.0),
                    _ => (20.0, 50.0),
                },
            ),
        };
        Self {
            grade,
            profile,
            b_cm: b,
            h_cm: h,
            pinned: kind == MemberKind::Brace,
            ..Self::default()
        }
    }

    /// Keeps the settings valid: an unknown grade or section goes back to the standard one.
    fn fit(&mut self, kind: MemberKind, family: MaterialFamily, ws: &Workspace) {
        let std = Self::standard(kind, family, ws);
        // any grade the system knows (the material picker can show them all)
        let known = match family {
            MaterialFamily::Steel => app_api::steel_domain::material::grade(&self.grade).is_some(),
            MaterialFamily::Concrete => {
                app_api::concrete_domain::material::grade(&self.grade).is_some()
            }
        };
        if !known {
            self.grade = std.grade;
        }
        if family == MaterialFamily::Steel
            && app_api::steel_domain::catalog::lookup(&self.profile).is_none()
            && app_api::core_bim::ParametricSection::parse(&self.profile).is_none()
        {
            self.profile = std.profile;
        }
    }

    /// The section this tool places.
    pub(crate) fn section(&self, family: MaterialFamily) -> SectionRef {
        match family {
            MaterialFamily::Steel => dialog::steel_section(&self.profile),
            MaterialFamily::Concrete => SectionRef::Rectangular {
                b: self.b_cm / 100.0,
                h: self.h_cm / 100.0,
            },
        }
    }
}

/// Key of a tool: "steel.column".
pub(crate) fn tool_key(kind: MemberKind, family: MaterialFamily) -> String {
    let f = match family {
        MaterialFamily::Steel => "steel",
        MaterialFamily::Concrete => "concrete",
    };
    let k = match kind {
        MemberKind::Beam => "beam",
        MemberKind::Column => "column",
        MemberKind::Brace => "brace",
        MemberKind::Wall => "wall",
    };
    format!("{f}.{k}")
}

/// The settings of every tool, their presets and which preset each one is on.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Placing {
    /// Material of the active tool (the tab it was started from).
    pub family: Option<MaterialFamily>,
    /// Working settings per tool.
    pub current: BTreeMap<String, PlaceSettings>,
    /// Saved presets per tool, by name.
    pub presets: BTreeMap<String, BTreeMap<String, PlaceSettings>>,
    /// Preset each tool was last loaded from or saved to.
    pub active: BTreeMap<String, String>,
    /// Name being typed for "Save as".
    #[serde(skip)]
    pub save_as: Option<String>,
}

/// Where the placement settings are remembered between sessions.
pub(crate) const STORAGE_KEY: &str = "placing.v1";

impl Placing {
    pub(crate) fn load(json: Option<String>) -> Self {
        json.and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub(crate) fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// The working settings of a tool (its standard ones the first time).
    pub(crate) fn settings(
        &mut self,
        kind: MemberKind,
        family: MaterialFamily,
        ws: &Workspace,
    ) -> &mut PlaceSettings {
        let key = tool_key(kind, family);
        let s = self
            .current
            .entry(key)
            .or_insert_with(|| PlaceSettings::standard(kind, family, ws));
        s.fit(kind, family, ws);
        s
    }

    /// Takes the building's material classes (RFC 0013) into the working settings of every
    /// tool: the concrete class of each kind, the steel grade of shapes and, for steel beams,
    /// the default joint. What the building leaves unset stays as it is.
    pub(crate) fn apply_building(
        &mut self,
        b: &app_api::core_bim::BuildingSettings,
        ws: &Workspace,
    ) {
        use app_api::core_bim::DefaultJoint;
        for kind in [MemberKind::Beam, MemberKind::Column, MemberKind::Wall] {
            if let Some(c) = b.materials.concrete_for(kind) {
                self.settings(kind, MaterialFamily::Concrete, ws).grade = c.to_string();
            }
        }
        for kind in [MemberKind::Beam, MemberKind::Column, MemberKind::Brace] {
            if let Some(g) = &b.materials.steel_shapes {
                self.settings(kind, MaterialFamily::Steel, ws).grade = g.clone();
            }
        }
        if let Some(j) = b.criteria.steel_joints {
            self.settings(MemberKind::Beam, MaterialFamily::Steel, ws)
                .pinned = j == DefaultJoint::Pinned;
        }
    }

    /// Names of a tool's presets, "standard" first.
    pub(crate) fn preset_names(&self, kind: MemberKind, family: MaterialFamily) -> Vec<String> {
        let mut v = vec![STANDARD.to_string()];
        if let Some(p) = self.presets.get(&tool_key(kind, family)) {
            v.extend(p.keys().filter(|k| *k != STANDARD).cloned());
        }
        v
    }

    pub(crate) fn active_preset(&self, kind: MemberKind, family: MaterialFamily) -> String {
        self.active
            .get(&tool_key(kind, family))
            .cloned()
            .unwrap_or_else(|| STANDARD.to_string())
    }

    /// Loads a preset into the working settings ("standard" without a saved one: the
    /// built-in settings).
    pub(crate) fn load_preset(
        &mut self,
        kind: MemberKind,
        family: MaterialFamily,
        name: &str,
        ws: &Workspace,
    ) {
        let key = tool_key(kind, family);
        let mut s = self
            .presets
            .get(&key)
            .and_then(|p| p.get(name))
            .cloned()
            .unwrap_or_else(|| PlaceSettings::standard(kind, family, ws));
        s.fit(kind, family, ws);
        self.current.insert(key.clone(), s);
        self.active.insert(key, name.to_string());
    }

    /// Saves the working settings under `name` (an existing preset is replaced).
    pub(crate) fn save_preset(&mut self, kind: MemberKind, family: MaterialFamily, name: &str) {
        let key = tool_key(kind, family);
        let Some(s) = self.current.get(&key).cloned() else {
            return;
        };
        self.presets
            .entry(key.clone())
            .or_default()
            .insert(name.to_string(), s);
        self.active.insert(key, name.to_string());
    }

    /// Deletes a saved preset; the tool goes back to "standard".
    pub(crate) fn delete_preset(&mut self, kind: MemberKind, family: MaterialFamily, name: &str) {
        let key = tool_key(kind, family);
        if let Some(p) = self.presets.get_mut(&key) {
            p.remove(name);
        }
        self.active.insert(key, STANDARD.to_string());
    }

    /// Whether the working settings differ from the preset they came from.
    pub(crate) fn modified(
        &self,
        kind: MemberKind,
        family: MaterialFamily,
        ws: &Workspace,
    ) -> bool {
        let key = tool_key(kind, family);
        let name = self.active_preset(kind, family);
        let saved = self
            .presets
            .get(&key)
            .and_then(|p| p.get(&name))
            .cloned()
            .unwrap_or_else(|| PlaceSettings::standard(kind, family, ws));
        self.current.get(&key).is_some_and(|c| *c != saved)
    }
}

/// Base and top heights of a column clicked on level `i` (levels sorted by elevation): from the
/// level below up to that one (from the lowest to the next when it is the lowest), unless the
/// settings tie it to named levels; plus the offsets. `Err` is the i18n key of the reason.
fn column_span(
    levels: &[app_api::core_bim::Level],
    i: usize,
    s: &PlaceSettings,
) -> Result<(f64, f64), &'static str> {
    let named = |n: &Option<String>| {
        n.as_ref()
            .and_then(|n| levels.iter().find(|l| &l.name == n))
    };
    let (auto_base, auto_top) = if i > 0 {
        (levels.get(i - 1), levels.get(i))
    } else {
        (levels.first(), levels.get(1))
    };
    let (Some(base), Some(top)) = (
        named(&s.base_level).or(auto_base),
        named(&s.top_level).or(auto_top),
    ) else {
        return Err("ui.err.column_two_levels");
    };
    let (zb, zt) = (base.elevation + s.base_offset, top.elevation + s.top_offset);
    if zt <= zb + 1e-3 {
        return Err("ui.err.column_levels");
    }
    Ok((zb, zt))
}

impl StructureApp {
    /// Member buttons of the Steel and Concrete groups: start the placement tool and show its
    /// settings in the side panel. The command carries the material.
    pub(crate) fn member_action(&mut self, kind: MemberKind, family: MaterialFamily) {
        if self.session.is_none() {
            return;
        }
        let ws = self.ws();
        self.roof_tool = None;
        self.placing.family = Some(family);
        self.placing.settings(kind, family, ws);
        self.tool = Tool::Place(kind);
        self.pending = None;
        self.request_panel(PanelOp::Show(Panel::Properties));
    }

    /// The steel brace tool, ready to place braces in `pattern`.
    pub(crate) fn brace_action(&mut self, pattern: crate::bracing::BracePattern) {
        if self.session.is_none() {
            return;
        }
        let ws = self.ws();
        self.placing
            .settings(MemberKind::Brace, MaterialFamily::Steel, ws)
            .brace_pattern = pattern;
        self.brace_pts.clear();
        self.member_action(MemberKind::Brace, MaterialFamily::Steel);
    }

    /// The material of the active placement tool.
    pub(crate) fn place_family(&self) -> MaterialFamily {
        self.placing.family.unwrap_or(MaterialFamily::Steel)
    }

    /// A placement click at a snapped world point.
    pub(crate) fn place_point(&mut self, p: [f64; 3]) {
        if self.roof_tool.is_some() {
            return self.roof_point(p);
        }
        if self.comp_tool.is_some() {
            return self.component_point(p);
        }
        let ws = self.ws();
        let Tool::Place(kind) = self.tool else { return };
        let family = self.place_family();
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let s = self.placing.settings(kind, family, ws).clone();
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let named = |n: &Option<String>| {
            n.as_ref()
                .and_then(|n| levels.iter().find(|l| &l.name == n))
                .cloned()
        };
        let (start, end) = match (kind, self.view_kind) {
            (MemberKind::Column, ViewKind::Plan(_) | ViewKind::ThreeD) => {
                // a column clicked on a level (its plan, or a guide on it in 3D) rises from the
                // level below up to that level, unless its settings tie it to other levels
                let i = match self.view_kind {
                    ViewKind::Plan(lid) => levels.iter().position(|l| l.id == lid),
                    _ => levels
                        .iter()
                        .position(|l| (l.elevation - p[2]).abs() < 0.02),
                };
                match column_span(&levels, i.unwrap_or(0), &s) {
                    Ok((zb, zt)) => ([p[0], p[1], zb], [p[0], p[1], zt]),
                    Err(key) => return self.error(tr(self.locale, key)),
                }
            }
            (MemberKind::Brace, ViewKind::Plan(_)) => {
                return self.error(tr(self.locale, "ui.err.brace_in_elevation"));
            }
            (MemberKind::Brace, _) if s.brace_pattern != crate::bracing::BracePattern::Single => {
                return self.brace_panel_point(p, &m, &levels, &s, family);
            }
            (MemberKind::Wall, _) => {
                // a wall's base line takes two clicks on a level; it rises like a column
                let q = [p[0], p[1], p[2]];
                let Some(a) = self.pending.take() else {
                    self.pending = Some(q);
                    return;
                };
                let i = match self.view_kind {
                    ViewKind::Plan(lid) => levels.iter().position(|l| l.id == lid),
                    _ => levels
                        .iter()
                        .position(|l| (l.elevation - p[2]).abs() < 0.02),
                };
                let (zb, zt) = match column_span(&levels, i.unwrap_or(0), &s) {
                    Ok(span) => span,
                    Err(key) => return self.error(tr(self.locale, key)),
                };
                let level = levels
                    .iter()
                    .rev()
                    .find(|l| l.elevation <= zb + 0.02)
                    .map(|l| l.name.clone());
                let mut marks = ws.marks;
                let prefix = s.mark_prefix.trim();
                if !prefix.is_empty() {
                    marks[1] = prefix;
                }
                let name = if prefix.is_empty() {
                    next_mark(&m, kind, marks)
                } else {
                    next_mark(&m, MemberKind::Column, marks)
                };
                let intent = tra(self.locale, "ui.intent.member", &[("element", &name)]);
                let cmd = Command::CreateWall {
                    start: [a[0], a[1]],
                    end: [q[0], q[1]],
                    base: zb,
                    top: zt,
                    thickness: s.b_cm / 100.0,
                    material: s.grade.clone(),
                    name: Some(name),
                    level,
                };
                if self.run(&intent, vec![cmd]) {
                    // walls chain like beams: the end starts the next one (Esc stops)
                    self.pending = Some(q);
                }
                return;
            }
            _ => {
                // beams sit on their level (or the clicked height) plus the offset
                let z = |q: [f64; 3]| match named(&s.top_level) {
                    Some(l) if kind == MemberKind::Beam => l.elevation + s.top_offset,
                    _ if kind == MemberKind::Beam => q[2] + s.top_offset,
                    _ => q[2],
                };
                let q = [p[0], p[1], z(p)];
                match self.pending.take() {
                    None => {
                        self.pending = Some(q);
                        return;
                    }
                    Some(a) => (a, q),
                }
            }
        };
        let len = ((end[0] - start[0]).powi(2)
            + (end[1] - start[1]).powi(2)
            + (end[2] - start[2]).powi(2))
        .sqrt();
        if len < 1e-3 {
            self.pending = Some(end);
            return;
        }
        let base_z = start[2].min(end[2]);
        let level = levels
            .iter()
            .rev()
            .find(|l| l.elevation <= base_z + 0.02)
            .map(|l| l.name.clone());
        let mut marks = ws.marks;
        let prefix = s.mark_prefix.trim();
        if !prefix.is_empty() {
            let i = match kind {
                MemberKind::Beam => 0,
                MemberKind::Column | MemberKind::Wall => 1,
                MemberKind::Brace => 2,
            };
            marks[i] = prefix;
        }
        let name = next_mark(&m, kind, marks);
        let intent = tra(self.locale, "ui.intent.member", &[("element", &name)]);
        let cmd = Command::CreateMember {
            member_type: None,
            kind,
            start,
            end,
            material: s.grade.clone(),
            section: s.section(family),
            name: Some(name),
            level,
            rotation: s.rotation,
            releases: s.pinned.then_some(app_api::core_bim::Releases::PINNED),
        };
        if self.run(&intent, vec![cmd]) && kind == MemberKind::Beam {
            // beams chain: the end point starts the next one (Esc stops)
            self.pending = Some(end);
        }
    }

    /// A corner of the panel a brace pattern fills. `pending` holds a point while the corners
    /// are being picked, so whatever cancels a pending point (Esc, another tool) drops them too.
    fn brace_panel_point(
        &mut self,
        p: [f64; 3],
        m: &Model,
        levels: &[app_api::core_bim::Level],
        s: &PlaceSettings,
        family: MaterialFamily,
    ) {
        if self.pending.is_none() {
            self.brace_pts.clear();
        }
        if self
            .brace_pts
            .iter()
            .any(|q| (0..3).map(|i| (q[i] - p[i]).powi(2)).sum::<f64>() < 1e-6)
        {
            return;
        }
        self.brace_pts.push(p);
        self.pending = Some(p);
        if self.brace_pts.len() < 4 {
            return;
        }
        let pts = [
            self.brace_pts[0],
            self.brace_pts[1],
            self.brace_pts[2],
            self.brace_pts[3],
        ];
        let braces = match crate::bracing::braces(s.brace_pattern, &pts) {
            Ok(b) => b,
            Err(key) => {
                // the last corner does not close a panel: pick it again
                self.brace_pts.pop();
                self.pending = self.brace_pts.last().copied();
                return self.error(tr(self.locale, key));
            }
        };
        let ws = self.ws();
        let mut marks = ws.marks;
        let prefix = s.mark_prefix.trim();
        if !prefix.is_empty() {
            marks[2] = prefix;
        }
        let names = next_marks(m, MemberKind::Brace, marks, braces.len());
        let base_z = pts.iter().map(|q| q[2]).fold(f64::INFINITY, f64::min);
        let level = levels
            .iter()
            .rev()
            .find(|l| l.elevation <= base_z + 0.02)
            .map(|l| l.name.clone());
        let cmds: Vec<Command> = braces
            .iter()
            .zip(&names)
            .map(|((start, end), name)| Command::CreateMember {
                member_type: None,
                kind: MemberKind::Brace,
                start: *start,
                end: *end,
                material: s.grade.clone(),
                section: s.section(family),
                name: Some(name.clone()),
                level: level.clone(),
                rotation: s.rotation,
                releases: s.pinned.then_some(app_api::core_bim::Releases::PINNED),
            })
            .collect();
        let intent = tra(
            self.locale,
            "ui.intent.brace_panel",
            &[("elements", &names.join(", "))],
        );
        self.run(&intent, cmds);
        self.brace_pts.clear();
        self.pending = None;
    }

    /// The brace pattern of the active tool and the corners picked so far, for the previews
    /// (`None` unless a brace tool with a pattern is active).
    pub(crate) fn brace_preview(
        &mut self,
    ) -> Option<(crate::bracing::BracePattern, Vec<[f64; 3]>)> {
        let Tool::Place(MemberKind::Brace) = self.tool else {
            return None;
        };
        let ws = self.ws();
        let family = self.place_family();
        let pattern = self
            .placing
            .settings(MemberKind::Brace, family, ws)
            .brace_pattern;
        if pattern == crate::bracing::BracePattern::Single {
            return None;
        }
        let pts = if self.pending.is_some() {
            self.brace_pts.clone()
        } else {
            vec![]
        };
        Some((pattern, pts))
    }

    /// Where a column clicked on each level goes, for the 3D preview: (level elevation, base z,
    /// top z) for the levels where it can go.
    pub(crate) fn column_spans(&mut self) -> Vec<(f64, f64, f64)> {
        let ws = self.ws();
        let family = self.place_family();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return vec![];
        };
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let s = self
            .placing
            .settings(MemberKind::Column, family, ws)
            .clone();
        (0..levels.len())
            .filter_map(|i| {
                column_span(&levels, i, &s)
                    .ok()
                    .map(|(zb, zt)| (levels[i].elevation, zb, zt))
            })
            .collect()
    }

    /// The next mark the active tool would give.
    pub(crate) fn next_place_mark(&self, kind: MemberKind, prefix: &str) -> String {
        let ws = self.ws();
        let Some(s) = &self.session else {
            return String::new();
        };
        let mut marks = ws.marks;
        if !prefix.trim().is_empty() {
            let i = match kind {
                MemberKind::Beam => 0,
                MemberKind::Column | MemberKind::Wall => 1,
                MemberKind::Brace => 2,
            };
            marks[i] = prefix.trim();
            // a typed prefix is used as is, also for walls
            return next_mark(s.model(), MemberKind::Column, marks);
        }
        next_mark(s.model(), kind, marks)
    }
}

impl StructureApp {
    /// Places members on the grid in one undoable step: a column of the active tool at each
    /// plan point, or a beam on each segment between grid crossings. Points and segments that
    /// already hold such a member are skipped.
    pub(crate) fn place_on_grid(
        &mut self,
        points: Vec<[f64; 2]>,
        segments: Vec<([f64; 2], [f64; 2])>,
    ) {
        let l = self.locale;
        let ws = self.ws();
        let Tool::Place(kind) = self.tool else { return };
        let ViewKind::Plan(level_id) = self.view_kind else {
            return;
        };
        let family = self.place_family();
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let s = self.placing.settings(kind, family, ws).clone();
        let mut levels: Vec<_> = m.levels.values().cloned().collect();
        levels.sort_by(|a, b| a.elevation.total_cmp(&b.elevation));
        let Some(i) = levels.iter().position(|lv| lv.id == level_id) else {
            return;
        };
        // the ends of each new member (world, m)
        let mut axes: Vec<([f64; 3], [f64; 3])> = Vec::new();
        match kind {
            MemberKind::Column => {
                let (zb, zt) = match column_span(&levels, i, &s) {
                    Ok(span) => span,
                    Err(key) => return self.error(tr(l, key)),
                };
                for p in points {
                    axes.push(([p[0], p[1], zb], [p[0], p[1], zt]));
                }
            }
            MemberKind::Beam => {
                let z = s
                    .top_level
                    .as_ref()
                    .and_then(|n| levels.iter().find(|lv| &lv.name == n))
                    .map_or(levels[i].elevation, |lv| lv.elevation)
                    + s.top_offset;
                for (a, b) in segments {
                    axes.push(([a[0], a[1], z], [b[0], b[1], z]));
                }
            }
            _ => return self.error(tr(l, "ui.grid.place_kinds")),
        }
        // members already there (same ends, either way round) are not doubled
        let same = |p: [f64; 3], q: &app_api::core_bim::Point3| {
            (p[0] - q.x).abs() < 1e-3 && (p[1] - q.y).abs() < 1e-3 && (p[2] - q.z).abs() < 1e-3
        };
        axes.retain(|(a, b)| {
            !m.elements.values().any(|e| {
                e.member_kind() == Some(kind)
                    && e.axis().is_some_and(|ax| {
                        (same(*a, &ax.start) && same(*b, &ax.end))
                            || (same(*a, &ax.end) && same(*b, &ax.start))
                    })
            })
        });
        if axes.is_empty() {
            return self.info(tr(l, "ui.grid.place_none"));
        }
        let mut marks = ws.marks;
        let prefix = s.mark_prefix.trim();
        if !prefix.is_empty() {
            marks[if kind == MemberKind::Beam { 0 } else { 1 }] = prefix;
        }
        let names = next_marks(&m, kind, marks, axes.len());
        let cmds: Vec<Command> = axes
            .iter()
            .zip(&names)
            .map(|((start, end), name)| {
                let base_z = start[2].min(end[2]);
                let level = levels
                    .iter()
                    .rev()
                    .find(|lv| lv.elevation <= base_z + 0.02)
                    .map(|lv| lv.name.clone());
                Command::CreateMember {
                    member_type: None,
                    kind,
                    start: *start,
                    end: *end,
                    material: s.grade.clone(),
                    section: s.section(family),
                    name: Some(name.clone()),
                    level,
                    rotation: s.rotation,
                    releases: s.pinned.then_some(app_api::core_bim::Releases::PINNED),
                }
            })
            .collect();
        let n = cmds.len().to_string();
        let intent = tra(l, "ui.intent.grid_members", &[("n", &n)]);
        if self.run(&intent, cmds) {
            self.pending = None;
            self.info(tra(l, "ui.grid.placed", &[("n", &n)]));
        }
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn the_building_gives_the_tools_their_materials() {
        let br = app_api::workspace::workspace("br-abnt");
        let mut p = Placing::default();
        let mut b = app_api::core_bim::BuildingSettings::default();
        b.materials.concrete_columns = Some("C40".into());
        b.materials.steel_shapes = Some("A36".into());
        b.criteria.steel_joints = Some(app_api::core_bim::DefaultJoint::Pinned);
        p.apply_building(&b, br);
        let (c, f) = (MemberKind::Column, MaterialFamily::Concrete);
        assert_eq!(p.settings(c, f, br).grade, "C40");
        // beams keep the workspace's class: the building gives none
        let std = PlaceSettings::standard(MemberKind::Beam, f, br).grade;
        assert_eq!(p.settings(MemberKind::Beam, f, br).grade, std);
        let s = p
            .settings(MemberKind::Beam, MaterialFamily::Steel, br)
            .clone();
        assert_eq!(s.grade, "A36");
        assert!(s.pinned);
    }

    use super::*;

    /// A tool starts on its standard settings; a saved preset loads back, a modified one is
    /// flagged, a deleted one returns to standard; settings that do not fit the workspace
    /// fall back to its standard ones; everything survives a JSON round trip.
    #[test]
    fn presets_save_load_and_fit_the_workspace() {
        let br = app_api::workspace::workspace("br-abnt");
        let (k, f) = (MemberKind::Column, MaterialFamily::Steel);
        let mut p = Placing::default();
        assert_eq!(*p.settings(k, f, br), PlaceSettings::standard(k, f, br));
        assert!(!p.modified(k, f, br));
        p.settings(k, f, br).rotation = 90.0;
        assert!(p.modified(k, f, br));
        p.save_preset(k, f, "girt");
        assert_eq!(p.active_preset(k, f), "girt");
        assert!(!p.modified(k, f, br));
        assert_eq!(
            p.preset_names(k, f),
            vec![STANDARD.to_string(), "girt".into()]
        );
        p.load_preset(k, f, STANDARD, br);
        assert_eq!(p.settings(k, f, br).rotation, 0.0);
        p.load_preset(k, f, "girt", br);
        assert_eq!(p.settings(k, f, br).rotation, 90.0);
        let back = Placing::load(Some(p.to_json()));
        assert_eq!(back.presets, p.presets);
        p.delete_preset(k, f, "girt");
        assert_eq!(p.preset_names(k, f), vec![STANDARD.to_string()]);
        // a grade from another region is kept; an unknown one goes back to the standard
        p.settings(k, f, br).grade = "S355".into();
        assert_eq!(p.settings(k, f, br).grade, "S355");
        p.settings(k, f, br).grade = "XYZ".into();
        assert_eq!(p.settings(k, f, br).grade, br.steel_grades[0]);
        // tools keep separate settings
        assert_ne!(
            tool_key(MemberKind::Beam, f),
            tool_key(MemberKind::Beam, MaterialFamily::Concrete)
        );
    }
}
