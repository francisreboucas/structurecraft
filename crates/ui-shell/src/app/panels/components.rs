//! Applications and components (Tekla style): a visual catalog of steel connections and
//! assemblies — splices, beam-to-column connections, base plates, bracing, tension rods,
//! cladding, stairs and guardrails — each with a thumbnail drawn by the 3D view's own
//! renderer from a small model built with the same commands the item creates.
//!
//! Clicking an item makes it the active component tool: the properties panel shows what to
//! pick (members selected in the model, or two points clicked for stairs and guardrails), the
//! item's parameters, and Apply. A connection or component already in the model is edited the
//! same way (Edit in its properties): Apply replaces it in one transaction.

use std::collections::HashMap;

use app_api::components::{self, Category, ComponentSpec, Discipline, Item, Pick, Sizes};
use app_api::core_bim::{Element, Model};
use app_api::steel_domain::connection::{ConnectionSpec, MemberEnd};
use egui::Color32;

use super::properties::{category, hint_card, label, panel_header, value_width};
use super::*;

/// The panel's own state.
#[derive(Default)]
pub(crate) struct ComponentsState {
    query: String,
    /// Small cards, several per row, instead of one large card per row.
    compact: bool,
    /// Only the items that apply to the selected members.
    selected_only: bool,
    /// Open or close every group on the next frame.
    fold: Option<bool>,
    thumbs: HashMap<&'static str, Option<egui::TextureHandle>>,
}

/// What an Apply replaces.
#[derive(Clone)]
pub(crate) enum Editing {
    /// A connection element, changed in place by `set_connection` (RFC 0019 §1.5).
    Connection { id: Id },
    /// A component, by its mark.
    Component(String),
}

/// The active component tool.
#[derive(Clone)]
pub(crate) struct ComponentTool {
    pub item: &'static Item,
    /// The parameters: a connection spec or a component spec, as JSON.
    pub spec: serde_json::Value,
    /// The end of the supported member when the picks do not decide it.
    pub at: MemberEnd,
    pub points: Vec<[f64; 3]>,
    pub editing: Option<Editing>,
}

/// An item's name: its translation, or a plugin item's own text.
pub(crate) fn item_name(l: Locale, it: &Item) -> String {
    it.plugin_text(l.tag())
        .map(|(n, _)| n)
        .unwrap_or_else(|| tr(l, &it.label()))
}

/// An item's description: its translation, or a plugin item's own text with its package.
pub(crate) fn item_desc(l: Locale, it: &Item) -> String {
    it.plugin_text(l.tag())
        .map(|(_, d)| d)
        .unwrap_or_else(|| tr(l, &format!("{}.desc", it.label())))
}

// ------------------------------------------------------------------ thumbnails

fn cmd(v: serde_json::Value) -> Command {
    serde_json::from_value(v).expect("a valid thumbnail command")
}

fn member(kind: &str, name: &str, a: [f64; 3], b: [f64; 3], section: &str, rot: f64) -> Command {
    let section = match app_api::core_bim::ParametricSection::parse(section) {
        Some(p) => serde_json::to_value(app_api::core_bim::SectionRef::Parametric(p)).unwrap(),
        None => serde_json::json!({"type": "catalog", "designation": section}),
    };
    cmd(
        serde_json::json!({"op": "create_member", "kind": kind, "start": a, "end": b,
        "material": "A572-50", "section": section, "name": name, "rotation": rot}),
    )
}

/// The small model a thumbnail shows, its view (yaw, pitch in degrees) and whether it is a
/// connection detail.
fn thumb_model(item: &Item) -> Option<(Model, f64, f64, bool)> {
    let mut s = Session::new("thumb", "en-US");
    let h = app_api::ExecContext::local_human(Origin::Gui, "thumbnail");
    let ws = s.workspace();
    if let Some(p) = item.plugin.filter(|p| p.generator) {
        // a generator shows what it makes in an empty model with its defaults
        let params = p
            .decl
            .params
            .iter()
            .filter_map(|x| x.default.clone().map(|d| (x.key.clone(), d)))
            .collect();
        s.execute(&[p.generate(params, vec![])], &h).ok()?;
        return Some((s.model().clone(), -50.0, 25.0, false));
    }
    if item.plugin.is_some() {
        // only items placed between two points can be shown without a model to pick from
        if item.pick != Pick::TwoPoints {
            return None;
        }
        let spec = ComponentSpec::for_item(item.id, &[], &[[0.0; 3], [6.0, 0.0, 0.0]], ws)?;
        s.execute(&[Command::CreateComponent { spec, name: None }], &h)
            .ok()?;
        return Some((s.model().clone(), -62.0, 18.0, false));
    }
    let (members, view, conn_on): (Vec<Command>, (f64, f64), Vec<&str>) = match item.pick {
        Pick::BeamEnd if item.id == "anchor_plate" => (
            vec![member(
                "beam",
                "B",
                [0.0, 0.0, 0.0],
                [0.9, 0.0, 0.0],
                "W250x25.3",
                0.0,
            )],
            (-145.0, 22.0),
            vec!["B"],
        ),
        Pick::BeamEnd => (
            vec![
                member(
                    "column",
                    "C",
                    [0.0, 0.0, -0.3],
                    [0.0, 0.0, 1.2],
                    "W200x46.1",
                    90.0,
                ),
                member(
                    "beam",
                    "B",
                    [0.0, 0.0, 0.6],
                    [1.0, 0.0, 0.6],
                    "W250x25.3",
                    0.0,
                ),
            ],
            (-72.0, 20.0),
            vec!["B", "C"],
        ),
        Pick::TwoBeams => (
            vec![
                member(
                    "beam",
                    "B1",
                    [-0.9, 0.0, 0.0],
                    [0.0, 0.0, 0.0],
                    "W310x38.7",
                    0.0,
                ),
                member(
                    "beam",
                    "B2",
                    [0.0, 0.0, 0.0],
                    [0.9, 0.0, 0.0],
                    "W310x38.7",
                    0.0,
                ),
            ],
            (-62.0, 26.0),
            vec!["B1", "B2"],
        ),
        Pick::Column => (
            vec![member(
                "column",
                "C",
                [0.0, 0.0, 0.0],
                [0.0, 0.0, 0.55],
                "W250x73",
                0.0,
            )],
            (-35.0, 30.0),
            vec!["C"],
        ),
        Pick::BraceEnd => {
            let (sec, to) = if item.id == "rod_end" {
                ("RB 20", [1.1, 0.0, 1.2])
            } else {
                ("CHS 88.9x4", [1.1, 0.0, 1.0])
            };
            (
                vec![
                    member(
                        "column",
                        "C",
                        [0.0, 0.0, -0.2],
                        [0.0, 0.0, 1.3],
                        "W200x46.1",
                        90.0,
                    ),
                    member("brace", "D", [0.0, 0.0, 0.2], to, sec, 0.0),
                ],
                (-55.0, 20.0),
                vec!["D", "C"],
            )
        }
        Pick::TwoColumns => (
            vec![
                member(
                    "column",
                    "C1",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 3.0],
                    "W200x46.1",
                    90.0,
                ),
                member(
                    "column",
                    "C2",
                    [3.0, 0.0, 0.0],
                    [3.0, 0.0, 3.0],
                    "W200x46.1",
                    90.0,
                ),
                member(
                    "beam",
                    "V",
                    [0.0, 0.0, 3.0],
                    [3.0, 0.0, 3.0],
                    "W250x25.3",
                    0.0,
                ),
            ],
            (-70.0, 14.0),
            vec!["C1", "C2"],
        ),
        Pick::Supports if item.id == "wall_cladding" => (
            vec![
                member(
                    "column",
                    "C1",
                    [0.0, 0.0, 0.0],
                    [0.0, 0.0, 3.0],
                    "W200x46.1",
                    0.0,
                ),
                member(
                    "column",
                    "C2",
                    [4.0, 0.0, 0.0],
                    [4.0, 0.0, 3.0],
                    "W200x46.1",
                    0.0,
                ),
                member(
                    "beam",
                    "L1",
                    [0.0, 0.15, 0.3],
                    [4.0, 0.15, 0.3],
                    "W150x13",
                    90.0,
                ),
                member(
                    "beam",
                    "L2",
                    [0.0, 0.15, 1.5],
                    [4.0, 0.15, 1.5],
                    "W150x13",
                    90.0,
                ),
                member(
                    "beam",
                    "L3",
                    [0.0, 0.15, 2.7],
                    [4.0, 0.15, 2.7],
                    "W150x13",
                    90.0,
                ),
            ],
            (-60.0, 14.0),
            vec!["L1", "L2", "L3"],
        ),
        Pick::Supports => (
            vec![
                member(
                    "beam",
                    "R1",
                    [0.0, 0.0, 3.0],
                    [0.0, 4.0, 3.8],
                    "W250x25.3",
                    0.0,
                ),
                member(
                    "beam",
                    "R2",
                    [4.0, 0.0, 3.0],
                    [4.0, 4.0, 3.8],
                    "W250x25.3",
                    0.0,
                ),
                member(
                    "beam",
                    "T1",
                    [0.0, 0.3, 3.2],
                    [4.0, 0.3, 3.2],
                    "W150x13",
                    0.0,
                ),
                member(
                    "beam",
                    "T2",
                    [0.0, 2.0, 3.54],
                    [4.0, 2.0, 3.54],
                    "W150x13",
                    0.0,
                ),
                member(
                    "beam",
                    "T3",
                    [0.0, 3.7, 3.88],
                    [4.0, 3.7, 3.88],
                    "W150x13",
                    0.0,
                ),
            ],
            (-58.0, 30.0),
            vec!["T1", "T2", "T3"],
        ),
        Pick::TwoPoints if item.id == "stair" => (
            vec![member(
                "beam",
                "V",
                [3.6, -0.6, 2.4],
                [3.6, 0.6, 2.4],
                "W250x25.3",
                0.0,
            )],
            (-30.0, 22.0),
            vec![],
        ),
        Pick::TwoPoints if item.id == "concrete_stair" => (
            [("V0", 0.0), ("V1", 4.5)]
                .into_iter()
                .map(|(n, x)| {
                    let z = if x > 0.0 { 3.0 } else { 0.0 };
                    cmd(serde_json::json!({"op": "create_member", "kind": "beam",
                        "start": [x, -0.8, z], "end": [x, 0.8, z], "material": "C30",
                        "section": {"type": "rectangular", "b": 0.15, "h": 0.4}, "name": n}))
                })
                .collect(),
            (-35.0, 22.0),
            vec![],
        ),
        Pick::TwoPoints if item.id == "water_tank" => (vec![], (-40.0, 25.0), vec![]),
        Pick::Nothing => (vec![], (-45.0, 25.0), vec![]),
        Pick::TwoPoints => (
            vec![member(
                "beam",
                "V",
                [0.0, 0.0, 0.0],
                [3.0, 0.0, 0.0],
                "W250x25.3",
                0.0,
            )],
            (-62.0, 18.0),
            vec![],
        ),
    };
    s.execute(&members, &h).ok()?;
    let m = s.model().clone();
    let refs: Vec<String> = conn_on.iter().map(|n| n.to_string()).collect();
    let next = if item.connection {
        let e = m.elements.get(&m.resolve(conn_on.first()?).ok()?)?;
        let at = match item.pick {
            Pick::Column => None,
            Pick::TwoBeams => Some(MemberEnd::End),
            _ => Some(MemberEnd::Start),
        };
        let spec = components::connection_preset(
            ws,
            &components::Detailing::of(ws, &m.detailing),
            item,
            app_api::parts3d::sizes(e),
            at,
        );
        cmd(
            serde_json::json!({"op": "create_connection", "members": refs, "material": "A36",
            "spec": spec}),
        )
    } else {
        let pts: &[[f64; 3]] = match item.id {
            "stair" => &[[0.0, 0.0, 0.0], [3.6, 0.0, 2.4]],
            "concrete_stair" => &[[0.0, 0.0, 0.0], [4.5, 0.0, 3.0]],
            "water_tank" => &[[0.0, 0.0, 0.0], [3.0, 2.0, 2.0]],
            "guardrail" => &[[0.0, 0.0, 0.125], [3.0, 0.0, 0.125]],
            _ => &[],
        };
        let spec = ComponentSpec::for_item(item.id, &refs, pts, ws)?;
        Command::CreateComponent { spec, name: None }
    };
    s.execute(&[next], &h).ok()?;
    Some((s.model().clone(), view.0, view.1, item.connection))
}

/// Pixels of a thumbnail (5:3, about twice the large card for sharp edges).
const THUMB_PX: [usize; 2] = [400, 240];

/// The thumbnail of `item`, rendered once by render3d from the item's own small model.
fn thumb<'a>(
    ctx: &egui::Context,
    rs: Option<&eframe::egui_wgpu::RenderState>,
    state: &'a mut ComponentsState,
    item: &'static Item,
) -> Option<&'a egui::TextureHandle> {
    if !state.thumbs.contains_key(item.id) {
        let rs = rs?;
        let picture = thumb_model(item).and_then(|(m, yaw, pitch, detail)| {
            crate::view3d::picture(
                rs,
                &m,
                yaw.to_radians(),
                pitch.to_radians(),
                detail,
                THUMB_PX,
            )
        });
        let handle = picture.map(|p| {
            ctx.load_texture(
                format!("component-{}", item.id),
                p,
                egui::TextureOptions::LINEAR,
            )
        });
        state.thumbs.insert(item.id, handle);
    }
    state.thumbs.get(item.id)?.as_ref()
}

/// Paints the thumbnail of `item` in `rect`, on a faint card.
fn paint_thumb(
    ui: &Ui,
    state: &mut ComponentsState,
    rs: Option<&eframe::egui_wgpu::RenderState>,
    item: &'static Item,
    rect: egui::Rect,
) {
    let t = crate::theme::of(ui);
    let dark = ui.visuals().dark_mode;
    // a soft vertical gradient behind the model, like a 3D view's background
    let [top, bottom] = if dark {
        crate::theme::scene::THUMB_DARK
    } else {
        crate::theme::scene::THUMB_LIGHT
    };
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(egui::Shape::mesh(mesh));
    if let Some(th) = thumb(ui.ctx(), rs, state, item) {
        // the picture fitted in the card, keeping its proportions
        let inner = rect.shrink(4.0);
        let k = (inner.width() / THUMB_PX[0] as f32).min(inner.height() / THUMB_PX[1] as f32);
        let size = egui::vec2(THUMB_PX[0] as f32, THUMB_PX[1] as f32) * k;
        let at = egui::Rect::from_center_size(inner.center(), size);
        let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
        ui.painter().image(th.id(), at, uv, Color32::WHITE);
    }
    ui.painter().rect_stroke(
        rect,
        crate::theme::space::RADIUS,
        egui::Stroke::new(1.0, t.border),
        egui::StrokeKind::Inside,
    );
}

// ------------------------------------------------------------------ picks

/// The members an item applies to, from the selection, or what is missing.
#[derive(Debug)]
pub(crate) struct Picks {
    /// The connection or component targets: one entry per thing to create.
    pub targets: Vec<(Vec<String>, Option<MemberEnd>)>,
    /// What still has to be picked (i18n key), when not ready.
    pub missing: Option<&'static str>,
}

fn distance_to_segment(p: [f64; 3], a: [f64; 3], b: [f64; 3]) -> f64 {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ap = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let l2 = ab.iter().map(|v| v * v).sum::<f64>().max(1e-18);
    let t = (ap.iter().zip(ab).map(|(x, y)| x * y).sum::<f64>() / l2).clamp(0.0, 1.0);
    let q = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt()
}

fn ends(e: &Element) -> Option<([f64; 3], [f64; 3])> {
    let a = e.axis()?;
    Some((
        [a.start.x, a.start.y, a.start.z],
        [a.end.x, a.end.y, a.end.z],
    ))
}

/// The end of `a` that meets `b`, and how far it is from `b`'s axis.
fn meeting_end(a: &Element, b: &Element) -> Option<(MemberEnd, f64)> {
    let (s, e) = ends(a)?;
    let (bs, be) = ends(b)?;
    let ds = distance_to_segment(s, bs, be);
    let de = distance_to_segment(e, bs, be);
    Some(if ds <= de {
        (MemberEnd::Start, ds)
    } else {
        (MemberEnd::End, de)
    })
}

/// What the selection gives `item`.
pub(crate) fn picks(m: &Model, sel: &[Id], item: &Item, tool: Option<&ComponentTool>) -> Picks {
    let els: Vec<&Element> = sel.iter().filter_map(|id| m.elements.get(id)).collect();
    let of = |k: MemberKind| -> Vec<&Element> {
        els.iter()
            .copied()
            .filter(|e| e.member_kind() == Some(k))
            .collect()
    };
    let refs = |v: &[&Element]| -> Vec<String> { v.iter().map(|e| e.id.to_string()).collect() };
    let none = |key| Picks {
        targets: vec![],
        missing: Some(key),
    };
    let at = tool.map_or(MemberEnd::End, |t| t.at);
    match item.pick {
        Pick::Nothing => Picks {
            targets: vec![(vec![], None)],
            missing: None,
        },
        Pick::Column => {
            let cols = of(MemberKind::Column);
            if cols.is_empty() {
                return none("comp.pick.column");
            }
            Picks {
                targets: cols
                    .iter()
                    .map(|c| (vec![c.id.to_string()], None))
                    .collect(),
                missing: None,
            }
        }
        Pick::TwoColumns => {
            let cols = of(MemberKind::Column);
            if cols.len() != 2 {
                return none("comp.pick.two_columns");
            }
            Picks {
                targets: vec![(refs(&cols), None)],
                missing: None,
            }
        }
        Pick::Supports => {
            let members: Vec<&Element> = els
                .iter()
                .copied()
                .filter(|e| e.member_kind().is_some())
                .collect();
            if members.len() < 2 {
                return none("comp.pick.supports");
            }
            Picks {
                targets: vec![(refs(&members), None)],
                missing: None,
            }
        }
        Pick::TwoPoints => {
            let n = tool.map_or(0, |t| t.points.len());
            if n < 2 {
                return none(if n == 0 {
                    "comp.pick.first_point"
                } else {
                    "comp.pick.second_point"
                });
            }
            Picks {
                targets: vec![(vec![], None)],
                missing: None,
            }
        }
        Pick::TwoBeams => {
            let beams = of(MemberKind::Beam);
            if beams.len() != 2 {
                return none("comp.pick.two_beams");
            }
            // the beam whose end meets the other's start is the first
            let (a, b) = (beams[0], beams[1]);
            let (end, _) = meeting_end(a, b).unwrap_or((MemberEnd::End, 0.0));
            Picks {
                targets: vec![(refs(&[a, b]), Some(end))],
                missing: None,
            }
        }
        Pick::BeamEnd | Pick::BraceEnd => {
            let kind = if item.pick == Pick::BraceEnd {
                MemberKind::Brace
            } else {
                MemberKind::Beam
            };
            let supported = of(kind);
            let others: Vec<&Element> = els
                .iter()
                .copied()
                .filter(|e| e.member_kind().is_some())
                .collect();
            // the supported member: of the item's kind, and when two such are picked (a beam on
            // a girder), the one whose end lies on the other
            let mut best: Option<(&Element, Option<&Element>, f64)> = None;
            for s in &supported {
                for o in others.iter().filter(|o| o.id != s.id) {
                    if let Some((_, d)) = meeting_end(s, o)
                        && best.is_none_or(|b| d < b.2)
                    {
                        best = Some((s, Some(o), d));
                    }
                }
            }
            let (s, support) = match (best, supported.first()) {
                (Some((s, o, _)), _) => (s, o),
                (None, Some(s)) => (*s, None),
                (None, None) => {
                    return none(if kind == MemberKind::Brace {
                        "comp.pick.brace"
                    } else {
                        "comp.pick.beam"
                    });
                }
            };
            let end = support
                .and_then(|o| meeting_end(s, o))
                .map_or(at, |(e, _)| e);
            let mut members = vec![s.id.to_string()];
            members.extend(support.map(|o| o.id.to_string()));
            Picks {
                targets: vec![(members, Some(end))],
                missing: None,
            }
        }
    }
}

/// Whether an item applies to the selection (the "Show selected" filter).
fn applies(m: &Model, sel: &[Id], item: &Item) -> bool {
    if sel.is_empty() {
        return false;
    }
    if matches!(item.pick, Pick::TwoPoints | Pick::Nothing) {
        return false;
    }
    picks(m, sel, item, None).missing.is_none()
}

// ------------------------------------------------------------------ the panel

/// A small toggle button painted with a glyph drawn by hand (crisp at any scale).
/// Opens or closes a collapsing section whose title was clicked (not only its arrow).
fn toggle(ui: &Ui, id: egui::Id) {
    if let Some(mut st) = egui::collapsing_header::CollapsingState::load(ui.ctx(), id) {
        st.toggle(ui);
        st.store(ui.ctx());
    }
}

fn glyph_button(
    ui: &mut Ui,
    on: bool,
    tip: &str,
    draw: impl Fn(&egui::Painter, egui::Rect, Color32),
) -> bool {
    let size = egui::vec2(28.0, crate::theme::space::FIELD);
    let (r, resp) = ui.allocate_exact_size(size, egui::Sense::click());
    let t = crate::theme::of(ui);
    let v = ui.style().interact_selectable(&resp, on);
    ui.painter().rect_filled(
        r,
        crate::theme::space::RADIUS,
        if on {
            t.accent.gamma_multiply(0.35)
        } else {
            v.weak_bg_fill
        },
    );
    draw(ui.painter(), r.shrink(7.0), v.fg_stroke.color);
    resp.on_hover_text(tip).clicked()
}

impl StructureApp {
    /// The Applications and components panel.
    pub(crate) fn components_panel(&mut self, ui: &mut Ui) {
        // the device the thumbnails are rendered with (a cheap clone of shared handles)
        let rs = self.render_state.clone();
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let tok = crate::theme::of(ui);
        // ---- toolbar: card size, "show selected", fold all
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            let compact = self.comps.compact;
            if glyph_button(ui, compact, &t("comp.ui.compact"), |p, r, c| {
                let h = r.width() / 2.0 - 1.0;
                for (dx, dy) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
                    let q = egui::Rect::from_min_size(
                        r.min + egui::vec2(dx * (h + 2.0), dy * (h + 2.0)),
                        egui::vec2(h, h),
                    );
                    p.rect_filled(q, 1.0, c);
                }
            }) {
                self.comps.compact = !compact;
            }
            let label = t("comp.ui.show_selected");
            let on = self.comps.selected_only;
            if ui
                .add(
                    egui::Button::new(label)
                        .selected(on)
                        .min_size(egui::vec2(0.0, crate::theme::space::FIELD)),
                )
                .on_hover_text(t("comp.ui.show_selected_tip"))
                .clicked()
            {
                self.comps.selected_only = !on;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if glyph_button(ui, false, &t("comp.ui.collapse"), |p, r, c| {
                    let s = egui::Stroke::new(1.6, c);
                    let m = r.center();
                    for k in [-1.0, 1.0] {
                        let y = m.y + k * r.height() * 0.32;
                        let tip = m.y + k * r.height() * 0.05;
                        p.line_segment([egui::pos2(r.left(), y), egui::pos2(m.x, tip)], s);
                        p.line_segment([egui::pos2(r.right(), y), egui::pos2(m.x, tip)], s);
                    }
                }) {
                    self.comps.fold = Some(false);
                }
                if glyph_button(ui, false, &t("comp.ui.expand"), |p, r, c| {
                    let s = egui::Stroke::new(1.6, c);
                    for k in 0..3 {
                        let y = r.top() + r.height() * (0.15 + 0.35 * k as f32);
                        p.line_segment([egui::pos2(r.left(), y), egui::pos2(r.right(), y)], s);
                    }
                }) {
                    self.comps.fold = Some(true);
                }
            });
        });
        ui.add_space(4.0);
        ui.add(
            egui::TextEdit::singleline(&mut self.comps.query)
                .hint_text(t("comp.ui.search"))
                .desired_width(f32::INFINITY),
        );
        ui.add_space(6.0);

        let sel: Vec<Id> = self.multi.iter().copied().collect();
        let model = self.session.as_ref().map(|s| s.model().clone());
        let q = self.comps.query.trim().to_lowercase();
        let matches = |it: &Item| {
            if q.is_empty() {
                return true;
            }
            let name = item_name(l, it).to_lowercase();
            let desc = item_desc(l, it).to_lowercase();
            name.contains(&q)
                || desc.contains(&q)
                || it.number.to_string().contains(&q)
                || it.aliases.iter().any(|a| a.contains(&q))
                || it
                    .joints
                    .iter()
                    .any(|j| tr(l, j.label()).to_lowercase().contains(&q))
        };
        let active = self.comp_tool.as_ref().map(|c| c.item.id);
        let mut chosen: Option<(&'static Item, bool)> = None;
        let fold = self.comps.fold.take();
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // disciplines, then their groups; empty ones (concrete, for now) are not shown
                let mut shown_any = false;
                for disc in Discipline::ALL {
                    let groups: Vec<(Category, Vec<&'static Item>)> = disc
                        .categories()
                        .map(|cat| {
                            let items = components::items()
                                .iter()
                                .copied()
                                .filter(|i| i.categories.contains(&cat))
                                .filter(|i| matches(i))
                                .filter(|i| {
                                    !self.comps.selected_only
                                        || model.as_ref().is_some_and(|m| applies(m, &sel, i))
                                })
                                .collect::<Vec<_>>();
                            (cat, items)
                        })
                        .filter(|(_, items)| !items.is_empty())
                        .collect();
                    if groups.is_empty() {
                        continue;
                    }
                    shown_any = true;
                    let count = components::items()
                        .iter()
                        .filter(|i| groups.iter().any(|(_, g)| g.iter().any(|x| x.id == i.id)))
                        .count();
                    let id = ui.make_persistent_id(("comp-disc", disc.label()));
                    let mut st = egui::collapsing_header::CollapsingState::load_with_default_open(
                        ui.ctx(),
                        id,
                        true,
                    );
                    if let Some(open) = fold {
                        st.set_open(open);
                    }
                    if !q.is_empty() {
                        st.set_open(true);
                    }
                    let (_, head, _) = st
                        .show_header(ui, |ui| {
                            let a = ui.add(
                                egui::Label::new(
                                    RichText::new(tr(l, disc.label()).to_uppercase())
                                        .small()
                                        .strong()
                                        .color(tok.text_weak),
                                )
                                .sense(egui::Sense::click()),
                            );
                            let b = ui.add(
                                egui::Label::new(
                                    RichText::new(format!("{count}"))
                                        .small()
                                        .color(tok.text_weak),
                                )
                                .sense(egui::Sense::click()),
                            );
                            a.clicked() || b.clicked()
                        })
                        .body(|ui| {
                            for (cat, items) in groups {
                                let id = ui.make_persistent_id(("comp-cat", cat.label()));
                                let mut st =
                                egui::collapsing_header::CollapsingState::load_with_default_open(
                                    ui.ctx(),
                                    id,
                                    true,
                                );
                                if let Some(open) = fold {
                                    st.set_open(open);
                                }
                                if !q.is_empty() {
                                    st.set_open(true);
                                }
                                let (_, head, _) = st
                                    .show_header(ui, |ui| {
                                        let a = ui.add(
                                            egui::Label::new(
                                                RichText::new(tr(l, cat.label()))
                                                    .strong()
                                                    .color(tok.text),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        let b = ui.add(
                                            egui::Label::new(
                                                RichText::new(format!("{}", items.len()))
                                                    .small()
                                                    .color(tok.text_weak),
                                            )
                                            .sense(egui::Sense::click()),
                                        );
                                        a.clicked() || b.clicked()
                                    })
                                    .body(|ui| {
                                        let avail = ui.available_width();
                                        let (cols, thumb_h) = if self.comps.compact {
                                            (((avail + 6.0) / 96.0).floor().max(2.0) as usize, 64.0)
                                        } else {
                                            (
                                                ((avail + 8.0) / 190.0).floor().max(1.0) as usize,
                                                118.0,
                                            )
                                        };
                                        let gap = 6.0;
                                        let w = ((avail - gap * (cols as f32 - 1.0)) / cols as f32)
                                            .floor();
                                        for row in items.chunks(cols) {
                                            ui.horizontal_top(|ui| {
                                                ui.spacing_mut().item_spacing.x = gap;
                                                for it in row {
                                                    let name = item_name(l, it);
                                                    let text_h = if self.comps.compact {
                                                        30.0
                                                    } else {
                                                        36.0
                                                    };
                                                    let (rect, resp) = ui.allocate_exact_size(
                                                        egui::vec2(w, thumb_h + text_h),
                                                        egui::Sense::click(),
                                                    );
                                                    let on = active == Some(it.id);
                                                    if on || resp.hovered() {
                                                        ui.painter().rect_filled(
                                                            rect.expand(2.0),
                                                            crate::theme::space::RADIUS as f32
                                                                + 1.0,
                                                            if on {
                                                                tok.accent.gamma_multiply(0.30)
                                                            } else {
                                                                tok.bg_faint
                                                            },
                                                        );
                                                    }
                                                    let th = egui::Rect::from_min_size(
                                                        rect.min,
                                                        egui::vec2(w, thumb_h),
                                                    );
                                                    paint_thumb(
                                                        ui,
                                                        &mut self.comps,
                                                        rs.as_ref(),
                                                        it,
                                                        th,
                                                    );
                                                    let caption = format!("{name} ({})", it.number);
                                                    let galley = ui.painter().layout(
                                                        caption,
                                                        egui::FontId::proportional(
                                                            if self.comps.compact {
                                                                10.5
                                                            } else {
                                                                12.0
                                                            },
                                                        ),
                                                        tok.text,
                                                        w - 4.0,
                                                    );
                                                    let pos = egui::pos2(
                                                        rect.center().x - galley.size().x / 2.0,
                                                        th.bottom() + 3.0,
                                                    );
                                                    ui.painter()
                                                        .with_clip_rect(rect)
                                                        .galley(pos, galley, tok.text);
                                                    let resp = resp.on_hover_ui(|ui| {
                                                        ui.set_max_width(260.0);
                                                        ui.label(RichText::new(&name).strong());
                                                        ui.label(item_desc(l, it));
                                                        if !it.joints.is_empty() {
                                                            let joints = it
                                                                .joints
                                                                .iter()
                                                                .map(|j| tr(l, j.label()))
                                                                .collect::<Vec<_>>()
                                                                .join(", ");
                                                            ui.label(
                                                                RichText::new(tra(
                                                                    l,
                                                                    "comp.ui.joints",
                                                                    &[("joints", &joints)],
                                                                ))
                                                                .small()
                                                                .color(tok.text_weak),
                                                            );
                                                        }
                                                    });
                                                    if resp.double_clicked() {
                                                        chosen = Some((it, true));
                                                    } else if resp.clicked() {
                                                        chosen = Some((it, false));
                                                    }
                                                }
                                            });
                                            ui.add_space(gap);
                                        }
                                    });
                                if head.inner {
                                    toggle(ui, id);
                                }
                            }
                        });
                    if head.inner {
                        toggle(ui, id);
                    }
                }
                if !shown_any {
                    ui.add_space(12.0);
                    ui.label(
                        RichText::new(t(if self.comps.selected_only {
                            "comp.ui.none_for_selection"
                        } else {
                            "comp.ui.no_match"
                        }))
                        .color(tok.text_weak),
                    );
                }
            });
        if let Some((it, apply_now)) = chosen {
            self.start_component(it, None, None);
            if apply_now {
                self.apply_component();
            }
        }
    }

    /// Makes `item` the active component tool, with `spec` (when editing) or its preset.
    pub(crate) fn start_component(
        &mut self,
        item: &'static Item,
        spec: Option<serde_json::Value>,
        editing: Option<Editing>,
    ) {
        if self.session.is_none() {
            return;
        }
        let ws = self.ws();
        let spec = spec.unwrap_or_else(|| self.preset_for(item));
        let at = spec
            .get("at")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or(MemberEnd::End);
        self.roof_tool = None;
        self.comp_tool = Some(ComponentTool {
            item,
            spec,
            at,
            points: vec![],
            editing,
        });
        let _ = ws;
        // points are clicked with the placement tool's snapping
        self.tool = if item.pick == Pick::TwoPoints {
            Tool::Place(MemberKind::Beam)
        } else {
            Tool::Select
        };
        self.pending = None;
        self.request_panel(PanelOp::Show(Panel::Properties));
    }

    /// The parameters an item starts with: sized from the selected member when there is one.
    fn preset_for(&self, item: &'static Item) -> serde_json::Value {
        let ws = self.ws();
        let Some(m) = self.session.as_ref().map(|s| s.model()) else {
            return serde_json::Value::Null;
        };
        let sel: Vec<Id> = self.multi.iter().copied().collect();
        let p = picks(m, &sel, item, None);
        if item.connection {
            let sizes = p
                .targets
                .first()
                .and_then(|(ms, _)| ms.first())
                .and_then(|r| m.resolve(r).ok())
                .and_then(|id| m.elements.get(&id))
                .map(app_api::parts3d::sizes)
                .unwrap_or_default();
            components::connection_preset(
                ws,
                &components::Detailing::of(ws, &m.detailing),
                item,
                sizes,
                None,
            )
        } else {
            // a component's spec is built from its picks at Apply; keep its free parameters
            let members: Vec<String> = p.targets.first().map(|t| t.0.clone()).unwrap_or_default();
            let pts = [[0.0, 0.0, 0.0], [4.0, 0.0, 3.0]];
            let any = |n: usize| vec!["?".to_string(); n];
            let picks = match item.pick {
                Pick::TwoColumns => {
                    if members.len() == 2 {
                        members
                    } else {
                        any(2)
                    }
                }
                Pick::Supports => {
                    if members.len() >= 2 {
                        members
                    } else {
                        any(2)
                    }
                }
                _ => vec![],
            };
            ComponentSpec::for_item(item.id, &picks, &pts, ws)
                .and_then(|s| serde_json::to_value(s).ok())
                .unwrap_or(serde_json::Value::Null)
        }
    }

    /// A point clicked while a two-point component is active.
    pub(crate) fn component_point(&mut self, p: [f64; 3]) {
        let Some(tool) = self.comp_tool.as_mut() else {
            return;
        };
        if tool.points.len() >= 2 {
            tool.points.clear();
        }
        tool.points.push(p);
        self.pending = (tool.points.len() == 1).then_some(p);
        if tool.points.len() == 2 {
            self.apply_component();
        }
    }

    /// Creates (or replaces) what the active tool describes.
    pub(crate) fn apply_component(&mut self) {
        let Some(tool) = self.comp_tool.clone() else {
            return;
        };
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let l = self.locale;
        let ws = self.ws();
        let item = tool.item;
        let sel: Vec<Id> = self.multi.iter().copied().collect();
        let mut cmds = vec![];
        // editing a connection keeps its members; a component keeps its picks unless new
        // ones are selected
        match &tool.editing {
            Some(Editing::Connection { id }) => {
                let mut spec = tool.spec.clone();
                spec["at"] = serde_json::to_value(tool.at).unwrap_or_default();
                // only what the editor changed: the values typed over become fixed, the
                // automatic ones keep following the beam (RFC 0019)
                let Some(ElementKind::Connection { params, .. }) =
                    m.elements.get(id).map(|e| &e.kind)
                else {
                    return;
                };
                let before = serde_json::Value::Object(params.clone().into_iter().collect());
                cmds.push(Command::SetConnection {
                    connection: id.to_string(),
                    params: app_api::connection_auto::diff(&before, &spec),
                });
            }
            Some(Editing::Component(name)) => {
                let spec: ComponentSpec = match serde_json::from_value(tool.spec.clone()) {
                    Ok(s) => s,
                    Err(e) => return self.error(e.to_string()),
                };
                cmds.push(Command::DeleteComponent {
                    component: name.clone(),
                });
                cmds.push(Command::CreateComponent {
                    spec,
                    name: Some(name.clone()),
                });
            }
            None if item.plugin.is_some_and(|p| p.generator) => {
                let p = item.plugin.expect("checked");
                let params = tool.spec["params"].as_object().cloned().unwrap_or_default();
                let selection = sel.iter().map(|id| id.to_string()).collect();
                cmds.push(p.generate(params, selection));
            }
            None => {
                let p = picks(&m, &sel, item, Some(&tool));
                if let Some(key) = p.missing {
                    return self.error(tr(l, key));
                }
                for (members, at) in p.targets {
                    if item.connection {
                        let mut spec = tool.spec.clone();
                        if let Some(at) = at {
                            spec["at"] = serde_json::to_value(at).unwrap_or_default();
                        }
                        // connection plates are A36, or the region's mildest grade
                        let grade = if ws.steel_grades.contains(&"A36") {
                            "A36"
                        } else {
                            ws.steel_grades.last().copied().unwrap_or("A36")
                        };
                        cmds.push(Command::CreateConnection {
                            members,
                            material: grade.to_string(),
                            spec,
                            name: None,
                        });
                    } else {
                        // the picks fill the spec's members or points, the rest is the panel's
                        let mut spec = tool.spec.clone();
                        if item.plugin.is_some() {
                            spec["members"] = members.clone().into();
                            spec["points"] = serde_json::to_value(&tool.points).unwrap_or_default();
                        }
                        match item.pick {
                            _ if item.plugin.is_some() => {}
                            Pick::TwoColumns => spec["columns"] = members.clone().into(),
                            Pick::Supports => spec["supports"] = members.clone().into(),
                            Pick::TwoPoints => {
                                spec["start"] = tool.points[0].to_vec().into();
                                spec["end"] = tool.points[1].to_vec().into();
                            }
                            _ => {}
                        }
                        match serde_json::from_value::<ComponentSpec>(spec) {
                            Ok(spec) => cmds.push(Command::CreateComponent { spec, name: None }),
                            Err(e) => return self.error(e.to_string()),
                        }
                    }
                }
            }
        }
        let intent = item_name(l, item);
        if self.run(&intent, cmds) {
            let editing = tool.editing.is_some();
            if let Some(t) = self.comp_tool.as_mut() {
                t.points.clear();
            }
            self.pending = None;
            if editing {
                self.finish_component();
            }
        }
    }

    /// Leaves the component tool.
    pub(crate) fn finish_component(&mut self) {
        self.comp_tool = None;
        self.pending = None;
        if matches!(self.tool, Tool::Place(_)) {
            self.tool = Tool::Select;
        }
    }

    /// Edit buttons for a selected connection or component part (in its properties).
    pub(crate) fn edit_component_buttons(&mut self, ui: &mut Ui, e: &Element) {
        let l = self.locale;
        let m = match &self.session {
            Some(s) => s.model().clone(),
            None => return,
        };
        if let Some((_, v)) = components::part_of(e) {
            let name = v
                .get("name")
                .and_then(|n| n.as_str())
                .unwrap_or("")
                .to_string();
            let kind = v.get("component").and_then(|n| n.as_str()).unwrap_or("");
            let plugin_item = (kind == "plugin")
                .then(|| {
                    components::plugin_item(
                        v.pointer("/spec/plugin")?.as_str()?,
                        v.pointer("/spec/id")?.as_str()?,
                    )
                })
                .flatten();
            let item_id = match kind {
                "plugin" => plugin_item.map_or("", |i| i.id),
                "cladding" => {
                    let wall = v
                        .pointer("/spec/panel")
                        .and_then(|p| p.as_str())
                        .and_then(app_api::steel_domain::catalog::panel)
                        .is_some_and(|p| p.usage == app_api::steel_domain::catalog::PanelUse::Wall);
                    if wall {
                        "wall_cladding"
                    } else {
                        "roof_cladding"
                    }
                }
                k => k,
            };
            ui.add_space(4.0);
            hint_card(
                ui,
                &tra(
                    l,
                    "comp.ui.part_of",
                    &[
                        ("name", &name),
                        (
                            "kind",
                            &components::item(item_id)
                                .map(|i| item_name(l, i))
                                .unwrap_or_else(|| {
                                    // a plugin's component whose plugin is not loaded
                                    tra(
                                        l,
                                        "comp.ui.plugin_missing",
                                        &[(
                                            "plugin",
                                            v.pointer("/spec/plugin")
                                                .and_then(|p| p.as_str())
                                                .unwrap_or("?"),
                                        )],
                                    )
                                }),
                        ),
                    ],
                ),
            );
            ui.horizontal(|ui| {
                if ui.button(tr(l, "comp.ui.edit")).clicked()
                    && let Some(it) = components::item(item_id)
                {
                    let spec = v.get("spec").cloned();
                    self.start_component(it, spec, Some(Editing::Component(name.clone())));
                }
                if ui.button(tr(l, "comp.ui.select_parts")).clicked() {
                    let parts = components::parts(&m, &name);
                    self.multi = parts.iter().copied().collect();
                    self.selected = parts.first().copied();
                }
                if ui.button(tr(l, "comp.ui.delete")).clicked() {
                    let intent = tr(l, "cmd.delete_component");
                    self.run(
                        &intent,
                        vec![Command::DeleteComponent {
                            component: name.clone(),
                        }],
                    );
                    self.multi.clear();
                    self.selected = None;
                }
            });
            return;
        }
        let ElementKind::Connection { params, .. } = &e.kind else {
            return;
        };
        let Ok(spec) = ConnectionSpec::from_params(params) else {
            return;
        };
        let template = spec.template.template_id().trim_start_matches("steel.");
        let value = serde_json::to_value(&spec).unwrap_or_default();
        let item_id = match template {
            "base_plate" => {
                let j = value.get("anchor_shape").is_some();
                let st = value.get("stiffeners").is_some();
                match (st, j) {
                    (true, true) => "base_plate_stiffened_j",
                    (true, false) => "base_plate_stiffened",
                    (false, true) => "base_plate_j",
                    _ => "base_plate",
                }
            }
            t => t,
        };
        if let Some(it) = components::item(item_id) {
            ui.add_space(4.0);
            if ui
                .add_sized(
                    [ui.available_width(), 26.0],
                    egui::Button::new(tr(l, "comp.ui.edit_connection")),
                )
                .clicked()
            {
                self.start_component(it, Some(value), Some(Editing::Connection { id: e.id }));
            }
        }
    }

    /// The side panel while a component tool is active: picks, parameters, Apply.
    pub(crate) fn component_settings(&mut self, ui: &mut Ui) {
        let l = self.locale;
        let t = |k: &str| tr(l, k);
        let ws = self.ws();
        let Some(tool) = self.comp_tool.clone() else {
            return;
        };
        let item = tool.item;
        let Some(m) = self.session.as_ref().map(|s| s.model().clone()) else {
            return;
        };
        let title = item_name(l, item);
        let subtitle = match &tool.editing {
            Some(Editing::Component(n)) => tra(l, "comp.ui.editing", &[("name", n)]),
            Some(Editing::Connection { id, .. }) => tra(
                l,
                "comp.ui.editing",
                &[(
                    "name",
                    &m.elements.get(id).map(|e| e.label()).unwrap_or_default(),
                )],
            ),
            None => format!("{} {}", t("comp.ui.number"), item.number),
        };
        panel_header(ui, Icon::Connect, &title, &subtitle, &item_desc(l, item));
        // the thumbnail, large
        let w = ui.available_width();
        let (r, _) = ui.allocate_exact_size(
            egui::vec2(w, (w * 0.55).clamp(90.0, 170.0)),
            egui::Sense::hover(),
        );
        paint_thumb(ui, &mut self.comps, self.render_state.as_ref(), item, r);
        ui.add_space(6.0);

        let sel: Vec<Id> = self.multi.iter().copied().collect();
        let p = picks(&m, &sel, item, Some(&tool));
        let ready = tool.editing.is_some() || p.missing.is_none();
        let hint = match (&tool.editing, p.missing) {
            (Some(_), _) => t("comp.ui.hint_edit"),
            (None, Some(key)) => t(key),
            (None, None) => {
                let names: Vec<String> = p
                    .targets
                    .iter()
                    .flat_map(|(ms, _)| ms.iter())
                    .filter_map(|r| m.resolve(r).ok())
                    .filter_map(|id| m.elements.get(&id))
                    .map(|e| e.label())
                    .collect();
                if names.is_empty() {
                    t("comp.ui.ready")
                } else {
                    tra(l, "comp.ui.ready_on", &[("members", &names.join(", "))])
                }
            }
        };
        hint_card(ui, &format!("{} {hint}", if ready { "✔" } else { "○" }));

        let mut spec = tool.spec.clone();
        let mut at = tool.at;
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .max_height(ui.available_height() - 40.0)
            .show(ui, |ui| {
                if item.connection && !matches!(item.pick, Pick::Column) {
                    category(
                        ui,
                        "comp-place",
                        &t("comp.ui.position"),
                        true,
                        false,
                        |ui| {
                            label(ui, &t("comp.param.at"));
                            egui::ComboBox::from_id_salt("comp-at")
                                .width(value_width(ui))
                                .selected_text(t(match at {
                                    MemberEnd::Start => "comp.ui.at_start",
                                    MemberEnd::End => "comp.ui.at_end",
                                }))
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(
                                        &mut at,
                                        MemberEnd::Start,
                                        t("comp.ui.at_start"),
                                    );
                                    ui.selectable_value(
                                        &mut at,
                                        MemberEnd::End,
                                        t("comp.ui.at_end"),
                                    );
                                });
                            ui.end_row();
                        },
                    );
                }
                if item.plugin.is_some() {
                    plugin_params_editor(ui, l, ws, item, &mut spec);
                } else {
                    params_editor(ui, l, ws, item, &mut spec);
                }
            });
        if let Some(tl) = self.comp_tool.as_mut() {
            tl.spec = spec;
            tl.at = at;
        }
        ui.add_space(4.0);
        let mut apply = false;
        let mut done = false;
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 4.0) / 2.0;
            let label = t(if tool.editing.is_some() {
                "comp.ui.modify"
            } else {
                "comp.ui.apply"
            });
            if ui
                .add_enabled(
                    ready,
                    egui::Button::new(RichText::new(label).strong()).min_size(egui::vec2(w, 28.0)),
                )
                .clicked()
            {
                apply = true;
            }
            if ui
                .add_sized([w, 28.0], egui::Button::new(t("comp.ui.done")))
                .clicked()
            {
                done = true;
            }
        });
        if apply {
            self.apply_component();
        }
        if done || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.finish_component();
        }
    }
}

// ------------------------------------------------------------------ parameters

/// Keys that are lengths (shown in mm).
fn is_length(key: &str) -> bool {
    matches!(
        key,
        "plate_thickness"
            | "plate_height"
            | "b"
            | "l"
            | "embedment"
            | "thickness"
            | "height"
            | "width"
            | "throat"
            | "length"
            | "diameter"
            | "pitch"
            | "gauge"
            | "lever"
            | "edge"
            | "angle_leg"
            | "angle_thickness"
            | "angle_length"
            | "bearing"
            | "flange_plate_thickness"
            | "flange_plate_length"
            | "web_plate_thickness"
            | "web_plate_height"
            | "web_plate_length"
            | "gap"
            | "stagger"
            | "bottom"
            | "top"
            | "tread_thickness"
            | "max_riser"
            | "spacing"
            | "overhang"
            | "waist"
            | "landing"
            | "wall"
            | "base"
            | "lid"
            | "freeboard"
    )
}

/// Keys that are area loads (Pa, shown in kPa).
fn is_pressure(key: &str) -> bool {
    matches!(key, "finishes" | "live_load" | "lid_live_load")
}

/// Keys whose value is a plate thickness of the series.
fn is_plate(key: &str) -> bool {
    key.ends_with("thickness") && key != "tread_thickness"
}

/// Keys not shown (set by the picks or the template).
fn hidden(key: &str) -> bool {
    matches!(
        key,
        "template"
            | "component"
            | "at"
            | "auto"
            | "columns"
            | "supports"
            | "start"
            | "end"
            | "type"
    )
}

fn param_label(l: Locale, key: &str) -> String {
    let k = format!("comp.param.{key}");
    let s = tr(l, &k);
    if s == k { key.replace('_', " ") } else { s }
}

/// The editor of an item's parameters: one category for the top-level values and one per
/// nested group (bolts, weld, stiffeners).
fn params_editor(
    ui: &mut Ui,
    l: Locale,
    ws: &'static app_api::workspace::Workspace,
    item: &Item,
    spec: &mut serde_json::Value,
) {
    let Some(obj) = spec.as_object_mut() else {
        return;
    };
    // base plates can gain or lose their welded stiffeners and their hooks
    if item.creates == "base_plate" {
        category(
            ui,
            "comp-variant",
            &tr(l, "comp.ui.variant"),
            true,
            false,
            |ui| {
                label(ui, &param_label(l, "stiffeners"));
                let mut on = obj.contains_key("stiffeners");
                if ui.checkbox(&mut on, "").changed() {
                    if on {
                        let it = components::item("base_plate_stiffened").expect("item");
                        let s = components::connection_preset(
                            ws,
                            &components::Detailing::of(ws, &Default::default()),
                            it,
                            Sizes::default(),
                            None,
                        );
                        if let Some(v) = s.get("stiffeners") {
                            obj.insert("stiffeners".into(), v.clone());
                        }
                    } else {
                        obj.remove("stiffeners");
                    }
                }
                ui.end_row();
            },
        );
    }
    // the values that follow the beam (RFC 0019), tagged in their rows
    let mut tags = AutoTags {
        allowed: app_api::steel_domain::connection::ConnectionTemplate::auto_paths_for(
            item.creates,
        ),
        on: app_api::connection_auto::listed(&serde_json::Value::Object(obj.clone())),
    };
    let mut groups = vec![];
    category(
        ui,
        "comp-params",
        &tr(l, "comp.ui.parameters"),
        true,
        false,
        |ui| {
            for (k, v) in obj.iter_mut() {
                if hidden(k) {
                    continue;
                }
                if v.is_object() {
                    groups.push(k.clone());
                    continue;
                }
                tags.row(ui, l, ws, k, k, v);
            }
        },
    );
    for g in groups {
        let Some(v) = obj.get_mut(&g) else { continue };
        let title = param_label(l, &g);
        category(ui, &format!("comp-group-{g}"), &title, false, false, |ui| {
            if let Some(o) = v.as_object_mut() {
                let mut inner = vec![];
                for (k, v) in o.iter_mut() {
                    if v.is_object() {
                        inner.push(k.clone());
                        continue;
                    }
                    tags.row(ui, l, ws, k, &format!("{g}.{k}"), v);
                }
                for k in inner {
                    if let Some(o2) = o.get_mut(&k).and_then(|x| x.as_object_mut()) {
                        for (k2, v2) in o2.iter_mut() {
                            if !hidden(k2) {
                                tags.row(ui, l, ws, k2, &format!("{g}.{k}.{k2}"), v2);
                            }
                        }
                    }
                }
            }
        });
    }
    if !tags.allowed.is_empty() {
        if tags.on.is_empty() {
            obj.remove("auto");
        } else {
            let list = tags
                .allowed
                .iter()
                .filter(|p| tags.on.iter().any(|o| o == *p));
            obj.insert(
                "auto".into(),
                list.map(|p| serde_json::Value::from(*p)).collect(),
            );
        }
    }
}

/// The parameters a plugin item declares, edited in `spec.params` (lengths in mm).
fn plugin_params_editor(
    ui: &mut Ui,
    l: Locale,
    ws: &'static app_api::workspace::Workspace,
    item: &Item,
    spec: &mut serde_json::Value,
) {
    use app_api::plugins::ParamKind;
    use serde_json::Value as J;
    let Some(p) = item.plugin else { return };
    if !spec["params"].is_object() {
        spec["params"] = J::Object(Default::default());
    }
    let params = spec["params"].as_object_mut().expect("an object");
    let lt = l.tag();
    category(
        ui,
        "comp-plugin-params",
        &tr(l, "comp.ui.parameters"),
        true,
        false,
        |ui| {
            for d in &p.decl.params {
                let v = params
                    .entry(d.key.clone())
                    .or_insert_with(|| d.default.clone().unwrap_or(J::Null));
                label(ui, &d.label(lt));
                let w = value_width(ui);
                let h = crate::theme::space::FIELD;
                let range = d.min.unwrap_or(f64::NEG_INFINITY)..=d.max.unwrap_or(f64::INFINITY);
                match d.kind {
                    ParamKind::Length => {
                        let mut mm = v.as_f64().unwrap_or(0.0) * 1000.0;
                        let r = (*range.start() * 1000.0)..=(*range.end() * 1000.0);
                        if ui
                            .add_sized(
                                [w, h],
                                egui::DragValue::new(&mut mm)
                                    .range(r)
                                    .speed(5.0)
                                    .suffix(" mm"),
                            )
                            .changed()
                        {
                            *v = (mm / 1000.0).into();
                        }
                    }
                    ParamKind::Number => {
                        let mut x = v.as_f64().unwrap_or(0.0);
                        if ui
                            .add_sized([w, h], egui::DragValue::new(&mut x).range(range))
                            .changed()
                        {
                            *v = x.into();
                        }
                    }
                    ParamKind::Integer => {
                        let mut i = v.as_i64().unwrap_or(0);
                        let r = (range.start().max(i64::MIN as f64) as i64)
                            ..=(range.end().min(i64::MAX as f64) as i64);
                        if ui
                            .add_sized([w, h], egui::DragValue::new(&mut i).range(r))
                            .changed()
                        {
                            *v = i.into();
                        }
                    }
                    ParamKind::Bool => {
                        let mut b = v.as_bool().unwrap_or(false);
                        if ui.checkbox(&mut b, "").changed() {
                            *v = b.into();
                        }
                    }
                    ParamKind::Choice => {
                        let mut chosen = v.as_str().unwrap_or_default().to_string();
                        let name = |c: &str| {
                            d.choice_labels
                                .get(c)
                                .map(|t| t.get(lt).to_string())
                                .unwrap_or_else(|| c.to_string())
                        };
                        egui::ComboBox::from_id_salt(("comp-plugin-choice", &d.key))
                            .width(w)
                            .selected_text(name(&chosen))
                            .show_ui(ui, |ui| {
                                for c in &d.choices {
                                    ui.selectable_value(&mut chosen, c.clone(), name(c));
                                }
                            });
                        *v = chosen.into();
                    }
                    ParamKind::Material => {
                        let mut chosen = v.as_str().unwrap_or_default().to_string();
                        egui::ComboBox::from_id_salt(("comp-plugin-mat", &d.key))
                            .width(w)
                            .selected_text(chosen.clone())
                            .show_ui(ui, |ui| {
                                for g in ws.steel_grades {
                                    ui.selectable_value(&mut chosen, g.to_string(), *g);
                                }
                            });
                        *v = chosen.into();
                    }
                    ParamKind::Panel => {
                        let mut chosen = v.as_str().unwrap_or_default().to_string();
                        egui::ComboBox::from_id_salt(("comp-plugin-panel", &d.key))
                            .width(w)
                            .selected_text(chosen.clone())
                            .show_ui(ui, |ui| {
                                if let Some(series) = ws.panels() {
                                    for p in series.panels() {
                                        ui.selectable_value(
                                            &mut chosen,
                                            p.designation.clone(),
                                            &p.designation,
                                        );
                                    }
                                }
                            });
                        *v = chosen.into();
                    }
                    ParamKind::Text | ParamKind::Section => {
                        let mut text = v.as_str().unwrap_or_default().to_string();
                        if ui
                            .add_sized([w, h], egui::TextEdit::singleline(&mut text))
                            .changed()
                        {
                            *v = text.into();
                        }
                    }
                }
                ui.end_row();
            }
        },
    );
}

/// One parameter row.
/// The automatic values of the connection being edited (RFC 0019): the paths its template
/// lets follow the beam, and those that do.
struct AutoTags {
    allowed: &'static [&'static str],
    on: Vec<String>,
}

impl AutoTags {
    /// A parameter row; at a path that may be automatic, with its tag or its reset button.
    fn row(
        &mut self,
        ui: &mut Ui,
        l: Locale,
        ws: &'static app_api::workspace::Workspace,
        key: &str,
        path: &str,
        v: &mut serde_json::Value,
    ) {
        if !self.allowed.contains(&path) {
            return value_row(ui, l, ws, key, v, None);
        }
        let mut on = self.on.iter().any(|p| p == path);
        value_row(ui, l, ws, key, v, Some(&mut on));
        self.on.retain(|p| p != path);
        if on {
            self.on.push(path.to_string());
        }
    }
}

/// One parameter: its label and its field. With `auto`, the value may follow the beam: an
/// "auto" tag while it does (typing a value fixes it), a button that returns it otherwise.
fn value_row(
    ui: &mut Ui,
    l: Locale,
    ws: &'static app_api::workspace::Workspace,
    key: &str,
    v: &mut serde_json::Value,
    auto: Option<&mut bool>,
) {
    label(ui, &param_label(l, key));
    let tag = crate::theme::space::FIELD + 8.0;
    let w = value_width(ui) - if auto.is_some() { tag } else { 0.0 };
    ui.horizontal(|ui| {
        let before = v.clone();
        value_field(ui, l, ws, key, v, w);
        let Some(on) = auto else { return };
        if *v != before {
            *on = false;
        }
        if *on {
            ui.label(RichText::new(tr(l, "comp.ui.auto")).weak().small())
                .on_hover_text(tr(l, "comp.ui.auto_hint"));
        } else if ui
            .small_button("↺")
            .on_hover_text(tr(l, "comp.ui.auto_reset"))
            .clicked()
        {
            *on = true;
        }
    });
    ui.end_row();
}

fn value_field(
    ui: &mut Ui,
    l: Locale,
    ws: &'static app_api::workspace::Workspace,
    key: &str,
    v: &mut serde_json::Value,
    w: f32,
) {
    use serde_json::Value as J;
    let h = crate::theme::space::FIELD;
    match v {
        J::Bool(b) => {
            ui.checkbox(b, "");
        }
        J::Number(n) if is_pressure(key) => {
            let mut kpa = n.as_f64().unwrap_or(0.0) / 1000.0;
            if ui
                .add_sized(
                    [w, h],
                    egui::DragValue::new(&mut kpa)
                        .range(0.0..=100.0)
                        .speed(0.05)
                        .suffix(" kPa"),
                )
                .changed()
            {
                *v = (kpa * 1000.0).into();
            }
        }
        J::Number(n) => {
            let x = n.as_f64().unwrap_or(0.0);
            if matches!(key, "rows" | "cols") {
                let mut i = x as u32;
                if ui
                    .add_sized([w, h], egui::DragValue::new(&mut i).range(1..=20))
                    .changed()
                {
                    *v = i.into();
                }
            } else if is_plate(key) && ws.plates().is_some() {
                let s = ws.plates().expect("checked");
                let mut chosen = x;
                egui::ComboBox::from_id_salt(("comp-plate", key))
                    .width(w)
                    .selected_text(s.name_of(x))
                    .show_ui(ui, |ui| {
                        for p in s.plates() {
                            ui.selectable_value(&mut chosen, p.thickness(), &p.designation);
                        }
                    });
                if chosen != x {
                    *v = chosen.into();
                }
            } else if key == "fc" {
                let mut mpa = x / 1e6;
                if ui
                    .add_sized(
                        [w, h],
                        egui::DragValue::new(&mut mpa)
                            .range(10.0..=90.0)
                            .suffix(" MPa"),
                    )
                    .changed()
                {
                    *v = (mpa * 1e6).into();
                }
            } else if is_length(key) {
                let mut mm = x * 1000.0;
                if ui
                    .add_sized(
                        [w, h],
                        egui::DragValue::new(&mut mm)
                            .range(0.0..=20000.0)
                            .speed(1.0)
                            .suffix(" mm"),
                    )
                    .changed()
                {
                    *v = (mm / 1000.0).into();
                }
            } else {
                let mut y = x;
                if ui.add_sized([w, h], egui::DragValue::new(&mut y)).changed() {
                    *v = y.into();
                }
            }
        }
        J::String(s) if key == "standard" => {
            let mut chosen = s.clone();
            egui::ComboBox::from_id_salt(("comp-std", key))
                .width(w)
                .selected_text(chosen.clone())
                .show_ui(ui, |ui| {
                    if let Some(series) = ws.bolts() {
                        for g in series.grades() {
                            ui.selectable_value(&mut chosen, g.standard.clone(), &g.standard);
                        }
                    }
                });
            *s = chosen;
        }
        J::String(s) if matches!(key, "anchor_shape" | "layout" | "side") => {
            let options: &[&str] = match key {
                "anchor_shape" => &["straight", "j_hook", "l_hook", "headed"],
                "side" => &["left", "right"],
                // a concrete stair's layout, or the stiffeners' of a base plate
                _ if matches!(s.as_str(), "straight" | "u_turn") => &["straight", "u_turn"],
                _ => &["web", "flanges", "both"],
            };
            let mut chosen = s.clone();
            egui::ComboBox::from_id_salt(("comp-enum", key))
                .width(w)
                .selected_text(tr(l, &format!("comp.opt.{chosen}")))
                .show_ui(ui, |ui| {
                    for o in options {
                        ui.selectable_value(
                            &mut chosen,
                            o.to_string(),
                            tr(l, &format!("comp.opt.{o}")),
                        );
                    }
                });
            *s = chosen;
        }
        J::String(s) if key == "panel" => {
            let mut chosen = s.clone();
            egui::ComboBox::from_id_salt("comp-panel")
                .width(w)
                .selected_text(chosen.clone())
                .show_ui(ui, |ui| {
                    if let Some(series) = ws.panels() {
                        for p in series.panels() {
                            ui.selectable_value(
                                &mut chosen,
                                p.designation.clone(),
                                format!("{} · {}", p.designation, p.manufacturer),
                            )
                            .on_hover_text(format!("{} — {} kg/m², {} mm", p.product, p.mass, p.t));
                        }
                    }
                });
            *s = chosen;
        }
        J::String(s) => {
            ui.add_sized([w, h], egui::TextEdit::singleline(s));
        }
        J::Null
            if matches!(
                key,
                "section"
                    | "stringer"
                    | "post"
                    | "rail"
                    | "material"
                    | "diameter"
                    | "waist"
                    | "landing"
                    | "landing_beam"
                    | "landing_beam_section"
                    | "height"
                    | "case"
            ) =>
        {
            ui.label(RichText::new(tr(l, "comp.ui.default")).weak());
        }
        J::Object(_) | J::Array(_) | J::Null => {
            ui.label(RichText::new(section_text(v)).weak());
        }
    }
}

/// A section spec as its designation, for the parameter rows.
fn section_text(v: &serde_json::Value) -> String {
    serde_json::from_value::<app_api::core_bim::SectionRef>(v.clone())
        .map(|s| s.to_string())
        .unwrap_or_else(|_| "—".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every item builds its thumbnail from the commands it creates: the presets pass the
    /// commands' validation and leave something to draw, and connection details have pieces.
    #[test]
    fn every_item_has_a_thumbnail() {
        for it in components::ITEMS {
            let (m, yaw, pitch, detail) =
                thumb_model(it).unwrap_or_else(|| panic!("{} builds no model", it.id));
            if it.connection {
                let pieces: usize = m
                    .elements
                    .values()
                    .map(|e| app_api::parts3d::connection_pieces(&m, e).len())
                    .sum();
                assert!(pieces > 2, "{}: {pieces} pieces", it.id);
            } else {
                assert!(
                    !components::parts(&m, "CV1").is_empty()
                        || m.elements
                            .values()
                            .any(|e| components::part_of(e).is_some()),
                    "{}",
                    it.id
                );
            }
            // what the picture shows: solids, with the connection's own for a detail
            let _ = (yaw, pitch);
            let g = app_api::model_solids::build(&m);
            assert!(!g.solids.is_empty(), "{}", it.id);
            assert!(
                !detail
                    || g.solids
                        .iter()
                        .any(|s| s.category == solids::Category::Connection),
                "{}",
                it.id
            );
        }
    }

    /// A beam and the column it frames into give the beam end that meets the column; two
    /// columns make a bay; one column takes a base plate.
    #[test]
    fn picks_follow_the_selection() {
        let (m, ..) = thumb_model(components::item("shear_tab").unwrap()).unwrap();
        let b = m.resolve("B").unwrap();
        let c = m.resolve("C").unwrap();
        let p = picks(&m, &[c, b], components::item("shear_tab").unwrap(), None);
        assert!(p.missing.is_none());
        let (members, at) = &p.targets[0];
        assert_eq!(members[0], b.to_string());
        assert_eq!(*at, Some(MemberEnd::Start));
        let p = picks(&m, &[c], components::item("base_plate_j").unwrap(), None);
        assert_eq!(p.targets.len(), 1);
        let p = picks(&m, &[c], components::item("x_bracing").unwrap(), None);
        assert_eq!(p.missing, Some("comp.pick.two_columns"));
    }
}
