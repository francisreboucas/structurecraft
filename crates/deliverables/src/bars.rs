//! The bars of concrete elements (RFC 0011): every bar with its shape, bends and hooks, placed
//! in its element, generated from the element's reinforcement data and the project's detailing
//! settings: anchored into the supports (straight, hooked, or flagged when it cannot be),
//! lapped at the stock length and at floors, with starter bars in footings, supplementary ties
//! in columns and the top bars of slabs over their supports. The bar schedule, the IFC export,
//! the bending schedule, the checks and the 3D view all read them from here.

use concrete_domain::anchorage::{self, Bond, Ending};
use concrete_domain::bars::{Bar, End, P3, ShapeCode};
use concrete_domain::bending::{self, BarCode, BendUse, HookKind};
use concrete_domain::rebar::RebarGrade;
use core_bim::{
    ConcreteDetailing, Element, ElementKind, LapStagger, MemberKind, Model, SectionRef, TopBarRule,
};
use serde::Serialize;
use steel_domain::connection::MemberEnd;

fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mul(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn norm(a: P3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
fn unit(a: P3) -> P3 {
    let n = norm(a);
    if n < 1e-15 { a } else { mul(a, 1.0 / n) }
}
fn p3(p: &core_bim::Point3) -> P3 {
    [p.x, p.y, p.z]
}
/// Up to the next centimetre.
fn ceil_cm(v: f64) -> f64 {
    (v * 100.0 - 1e-6).ceil() / 100.0
}

/// An element's frame: a point at (x, y, z) in it is `o + x·x + y·y + z·z` in the model.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Frame {
    pub o: P3,
    pub x: P3,
    pub y: P3,
    pub z: P3,
}

impl Frame {
    pub const WORLD: Frame = Frame {
        o: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        z: [0.0, 0.0, 1.0],
    };
    pub fn to_world(&self, p: P3) -> P3 {
        add(
            add(add(self.o, mul(self.x, p[0])), mul(self.y, p[1])),
            mul(self.z, p[2]),
        )
    }
    /// A direction in the frame, in the model.
    pub fn dir_to_world(&self, v: P3) -> P3 {
        add(add(mul(self.x, v[0]), mul(self.y, v[1])), mul(self.z, v[2]))
    }
    /// A point of the model in the frame (its axes orthonormal).
    pub fn to_local(&self, p: P3) -> P3 {
        self.dir_to_local(sub(p, self.o))
    }
    /// A direction of the model in the frame.
    pub fn dir_to_local(&self, v: P3) -> P3 {
        let dot = |a: P3| a[0] * v[0] + a[1] * v[1] + a[2] * v[2];
        [dot(self.x), dot(self.y), dot(self.z)]
    }
}

/// Identical bars of one element: the first one, and where each is (the first bar moved by
/// each offset; the first offset is zero).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BarGroup {
    /// "bottom", "top", "hangers", "stirrups", "longitudinal", "ties", "cross ties",
    /// "vertical", "horizontal", "end U-bars", "bottom X", "top X", "X", "Y", "across",
    /// "starters", "starter ties".
    pub role: String,
    pub bar: Bar,
    pub offsets: Vec<P3>,
}

impl BarGroup {
    pub fn count(&self) -> u32 {
        self.offsets.len() as u32
    }
    /// Every bar of the group.
    pub fn bars(&self) -> impl Iterator<Item = Bar> + '_ {
        self.offsets.iter().map(|o| self.bar.translated(*o))
    }
}

/// Something the bars could not do as the code asks (RFC 0011 §10).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Issue {
    /// "anchorage" (a bar that cannot develop its anchorage in its support) or
    /// "lap_diameter" (a lap of a bar thicker than the code lets lap).
    pub kind: &'static str,
    pub role: String,
    /// "start", "end", "bottom" or "" (the whole bar).
    pub at: &'static str,
    pub diameter: f64,
    /// What the code asks (m).
    pub required: f64,
    /// What there is room for (m).
    pub available: f64,
    /// The least the code lets an anchorage be however small its force (m); `required` is
    /// for bars stressed to their design strength (`As,calc = As,ef`).
    pub minimum: f64,
    /// The element whose forces the anchored bars carry (the beam for its bars at an end
    /// support, the column for its starter bars), for the checks to reduce `required` by
    /// `As,calc/As,ef`.
    pub force_from: Option<core_bim::Id>,
    pub clause: &'static str,
}

/// A lap the bars use, for the schedule and the checks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LapUse {
    pub role: String,
    pub diameter: f64,
    pub length: f64,
    pub clause: &'static str,
}

/// The bars of one element, in its frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ElementBars {
    pub frame: Frame,
    /// Whether the frame is the element's own (members: x across the width, y up the depth,
    /// z along the axis from its start, the frame of its IFC placement), not the model's.
    pub local: bool,
    pub groups: Vec<BarGroup>,
    /// Welded mesh sheets (RFC 0011 §7).
    pub sheets: Vec<MeshSheet>,
    pub issues: Vec<Issue>,
    pub laps: Vec<LapUse>,
}

impl ElementBars {
    fn lap_used(&mut self, role: &str, d: f64, l: anchorage::Lap) {
        if !self
            .laps
            .iter()
            .any(|u| u.role == role && (u.diameter - d).abs() < 1e-9)
        {
            self.laps.push(LapUse {
                role: role.into(),
                diameter: d,
                length: l.length,
                clause: l.clause,
            });
        }
    }
}

/// What the generators need from the project.
pub struct Ctx<'a> {
    pub code: BarCode,
    pub settings: &'a ConcreteDetailing,
    /// The workspace's bars, for elements that do not name a grade.
    pub default_grade: &'static RebarGrade,
}

impl<'a> Ctx<'a> {
    pub fn of(model: &'a Model) -> Ctx<'a> {
        let ws = environment::workspace::workspace(&model.info.workspace);
        let code = ws
            .codes
            .iter()
            .find_map(|c| bending::code_of(c))
            .unwrap_or(BarCode::Nbr6118);
        let default_grade = concrete_domain::rebar::grade(ws.rebar_grade)
            .or_else(|| concrete_domain::rebar::grade("CA-50"))
            .expect("the built-in rebar series have CA-50");
        Ctx {
            code,
            settings: &model.detailing.concrete,
            default_grade,
        }
    }
    pub fn grade(&self, e: &Element) -> &'static RebarGrade {
        concrete_domain::material::rebar_grade(e).unwrap_or(self.default_grade)
    }
    pub fn transverse_grade(&self, e: &Element) -> &'static RebarGrade {
        concrete_domain::material::transverse_grade(e).unwrap_or(self.default_grade)
    }
    /// fck of an element's concrete (Pa); 25 MPa when its class is unknown.
    pub fn fck(&self, e: &Element) -> f64 {
        concrete_domain::material::grade(&e.material.grade).map_or(25e6, |c| c.fck)
    }
    /// The longest bar before a lap (m).
    pub fn stock(&self, g: &RebarGrade) -> f64 {
        self.settings
            .stock_length
            .unwrap_or_else(|| g.stock_length())
    }
    /// The hook of the closed stirrups and ties.
    fn stirrup_hook(&self, g: &RebarGrade, d: f64) -> bending::Hook {
        let kind = match self.settings.stirrup_hooks() {
            core_bim::StirrupHooks::Deg135 => HookKind::Deg135,
            core_bim::StirrupHooks::Deg90 => HookKind::Deg90,
        };
        bending::hook(self.code, g, d, kind, BendUse::Stirrup)
    }
    /// A 90° hook of a main bar.
    fn hook90(&self, g: &RebarGrade, d: f64) -> bending::Hook {
        bending::hook(self.code, g, d, HookKind::Deg90, BendUse::Hook)
    }
    fn mandrel(&self, g: &RebarGrade, d: f64) -> f64 {
        bending::mandrel(self.code, g, d, BendUse::Hook).0
    }
    /// A tension lap, with the project's share of bars lapped in one section.
    fn lap(&self, g: &RebarGrade, fck: f64, d: f64, bond: Bond) -> anchorage::Lap {
        anchorage::lap(
            self.code,
            g,
            fck,
            d,
            bond,
            self.settings.lap_stagger().share(),
            false,
        )
    }
    fn lap_compression(&self, g: &RebarGrade, fck: f64, d: f64) -> anchorage::Lap {
        anchorage::lap(self.code, g, fck, d, Bond::Good, 1.0, true)
    }
    /// How many families of bars have their laps offset from each other.
    fn families(&self) -> usize {
        match self.settings.lap_stagger() {
            LapStagger::All => 1,
            LapStagger::Half => 2,
            LapStagger::Third => 3,
            LapStagger::Quarter => 4,
        }
    }
}

/// Bars at no more than `spacing` over `length`, both ends included: a length the spacing does
/// not divide takes one more gap, so the spacing as built is never wider than designed (5.60 m
/// at 300 mm → 19 gaps, 20 bars; issue #4). The tolerance keeps a spacing that divides the
/// length exactly from gaining a bar to rounding (12ϕ12.5 is stored as 0.15000000000000002 m,
/// and 3.0 / that is 19.999…; issue #2).
pub(crate) fn count_at(length: f64, spacing: f64) -> u32 {
    (length / spacing - 1e-9).ceil().max(0.0) as u32 + 1
}

/// `n` positions evenly from `a` to `b` (one in the middle when `n` is 1).
fn spread(n: u32, a: f64, b: f64) -> Vec<f64> {
    match n {
        0 => vec![],
        1 => vec![(a + b) / 2.0],
        _ => (0..n)
            .map(|i| a + (b - a) * f64::from(i) / f64::from(n - 1))
            .collect(),
    }
}

/// The frame of a member's IFC placement: origin at its axis' start, x = −w, y = h (the
/// section's depth), z along the axis.
pub fn member_frame(e: &Element) -> Option<Frame> {
    let a = e.axis()?;
    let (s, t) = (p3(&a.start), p3(&a.end));
    let (u, h, w) = crate::export::section_axes(s, t, e.rotation());
    Some(Frame {
        o: s,
        x: mul(w, -1.0),
        y: h,
        z: u,
    })
}

/// The bars of an element (none for elements without reinforcement).
pub fn element_bars(model: &Model, e: &Element) -> ElementBars {
    let ctx = Ctx::of(model);
    let mut out = ElementBars {
        frame: Frame::WORLD,
        local: false,
        groups: vec![],
        sheets: vec![],
        issues: vec![],
        laps: vec![],
    };
    match &e.kind {
        ElementKind::Member {
            axis,
            section: SectionRef::Rectangular { b, h },
            kind,
            ..
        } => {
            let Some(frame) = member_frame(e) else {
                return out;
            };
            out.frame = frame;
            out.local = true;
            let l = axis.length();
            match kind {
                MemberKind::Beam => beam(model, &ctx, e, (*b, *h, l), &mut out),
                MemberKind::Column => column(model, &ctx, e, (*b, *h, l), &mut out),
                MemberKind::Wall => wall(model, &ctx, e, (*b, *h, l), &mut out),
                MemberKind::Brace => {}
            }
        }
        ElementKind::Slab { outline, thickness } => {
            slab(model, &ctx, e, outline, *thickness, &mut out);
        }
        ElementKind::Footing { position, b, l, h } | ElementKind::PileCap { position, b, l, h } => {
            footing(model, &ctx, e, position, (*b, *l, *h), &mut out);
        }
        ElementKind::StripFooting { axis, b, h } => {
            strip_footing(&ctx, e, axis, *b, *h, &mut out);
        }
        _ => {}
    }
    out.groups.retain(|g| !g.offsets.is_empty());
    out
}

impl ElementBars {
    /// Whether the element has any bar or mesh.
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.sheets.is_empty()
    }
}

/// Centreline length an end adds to a bar's body (m), roughly: what the lapping uses to keep
/// pieces within the stock length.
fn end_extra(e: End, d: f64) -> f64 {
    match e {
        End::Straight => 0.0,
        End::Leg { len, .. } => len,
        End::Hook { hook, .. } => hook.length(d),
    }
}

/// One bar run: its straight body from `a` to `b` and how its ends finish.
#[derive(Clone, Copy)]
struct Run {
    a: P3,
    b: P3,
    start: End,
    end: End,
}

/// A run cut into pieces no longer than `stock`, lapped by `lap`; the first joint moves back
/// by `shift` (staggering).
fn pieces(
    grade: &str,
    d: f64,
    mandrel: f64,
    run: Run,
    (stock, lap, shift): (f64, f64, f64),
) -> Vec<Bar> {
    let len = norm(sub(run.b, run.a));
    let u = unit(sub(run.b, run.a));
    let at = |s: f64| add(run.a, mul(u, s));
    let (x0, x1) = (end_extra(run.start, d), end_extra(run.end, d));
    let one = || {
        vec![Bar::open(
            grade, d, mandrel, run.a, run.b, run.start, run.end,
        )]
    };
    if len + x0 + x1 <= stock + 1e-9 || stock - lap < 0.5 {
        return one();
    }
    let mut out = vec![];
    let mut s = 0.0;
    let mut first = true;
    for _ in 0..200 {
        let xs = if first { x0 } else { 0.0 };
        let start = if first { run.start } else { End::Straight };
        if len - s + xs + x1 <= stock + 1e-9 {
            out.push(Bar::open(grade, d, mandrel, at(s), run.b, start, run.end));
            return out;
        }
        let mut t = s + stock - xs;
        if first && t - shift - s > lap + 0.3 {
            t -= shift;
        }
        out.push(Bar::open(
            grade,
            d,
            mandrel,
            at(s),
            at(t),
            start,
            End::Straight,
        ));
        s = t - lap;
        first = false;
    }
    one()
}

/// Groups of bars made from `run` (given for the bar at `at[0]`) at each position of `at`,
/// lapped at the stock length with their joints staggered.
#[allow(clippy::too_many_arguments)]
fn lapped(
    ctx: &Ctx,
    out: &mut ElementBars,
    role: &str,
    g: &RebarGrade,
    d: f64,
    run: Run,
    at: &[P3],
    lap: anchorage::Lap,
) {
    let Some(base) = at.first().copied() else {
        return;
    };
    let mandrel = ctx.mandrel(g, d);
    let stock = ctx.stock(g);
    let single = pieces(&g.name, d, mandrel, run, (stock, lap.length, 0.0));
    if single.len() == 1 {
        out.groups.push(BarGroup {
            role: role.into(),
            bar: single.into_iter().next().unwrap(),
            offsets: at.iter().map(|p| sub(*p, base)).collect(),
        });
        return;
    }
    out.lap_used(role, d, lap);
    let (max_d, clause) = anchorage::max_lap_diameter(ctx.code);
    if d > max_d + 1e-6 {
        out.issues.push(Issue {
            kind: "lap_diameter",
            role: role.into(),
            at: "",
            diameter: d,
            required: d,
            available: max_d,
            minimum: 0.0,
            force_from: None,
            clause,
        });
    }
    let fam = ctx.families().min(at.len()).max(1);
    for f in 0..fam {
        let mine: Vec<P3> = at
            .iter()
            .enumerate()
            .filter(|(i, _)| i % fam == f)
            .map(|(_, p)| sub(*p, base))
            .collect();
        let shift = f as f64 * 1.3 * lap.length;
        for bar in pieces(&g.name, d, mandrel, run, (stock, lap.length, shift)) {
            out.groups.push(BarGroup {
                role: role.into(),
                bar,
                offsets: mine.clone(),
            });
        }
    }
}

/// `n` bars across the width at height `y`, their centres `inset` from the side faces.
fn row(n: u32, b: f64, inset: f64, y: f64) -> Vec<P3> {
    let half = (b / 2.0 - inset).max(0.0);
    spread(n, -half, half)
        .into_iter()
        .map(|x| [x, y, 0.0])
        .collect()
}

/// `n` hoops at `spacing` centred on the zone between `z0` and `l − z1` (the count and the
/// spacing of the schedule; when they do not fit, the spacing closes up so that every hoop
/// stays inside the zone).
fn hoops_along(n: u32, spacing: f64, d: f64, l: f64, z0: f64, z1: f64) -> Vec<P3> {
    let gaps = f64::from(n.saturating_sub(1));
    let zone = (l - z0 - z1).max(0.0);
    let room = (zone - d).max(0.0);
    let step = if gaps * spacing > room {
        room / gaps.max(1.0)
    } else {
        spacing
    };
    let start = z0 + (zone - gaps * step) / 2.0;
    (0..n)
        .map(|i| [0.0, 0.0, start + f64::from(i) * step])
        .collect()
}

/// A closed stirrup or tie round a `b × h` section with `cover`, at z = 0.
fn hoop(ctx: &Ctx, g: &RebarGrade, d: f64, b: f64, h: f64, cover: f64) -> Bar {
    let off = cover + d / 2.0;
    let (hx, hy) = ((b / 2.0 - off).max(1e-3), (h / 2.0 - off).max(1e-3));
    Bar::closed(
        &g.name,
        d,
        [0.0; 3],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        hx,
        hy,
        ctx.stirrup_hook(g, d),
    )
}

/// What a member meets at one end.
#[derive(Debug, Clone, Copy, Default)]
struct EndSupport {
    /// Distance from the axis end to the support's face along the member (m).
    face: f64,
    /// A support across the member (a column, a girder, a wall).
    supported: bool,
    /// A member of the same kind continues in line.
    continuous: bool,
}

/// What a member meets at its `end`: supports of the given kinds across it, members of its own
/// kind in line.
fn end_support(model: &Model, e: &Element, end: MemberEnd, kinds: &[MemberKind]) -> EndSupport {
    let (Some(axis), Some(kind)) = (e.axis(), e.member_kind()) else {
        return EndSupport::default();
    };
    let p = match end {
        MemberEnd::Start => &axis.start,
        MemberEnd::End => &axis.end,
    };
    let Some(f) = crate::parts3d::member_frame(e, end) else {
        return EndSupport::default();
    };
    let mut out = EndSupport::default();
    for s in model.elements.values() {
        if s.id == e.id || !crate::drawings::on_axis(s, p) {
            continue;
        }
        let Some(sk) = s.member_kind() else { continue };
        let Some(sa) = s.axis() else { continue };
        let dir = unit(sub(p3(&sa.end), p3(&sa.start)));
        let along = (dir[0] * f.u[0] + dir[1] * f.u[1] + dir[2] * f.u[2]).abs();
        if along > 0.99 {
            let at_end =
                norm(sub(p3(&sa.start), p3(p))) < 1e-3 || norm(sub(p3(&sa.end), p3(p))) < 1e-3;
            if sk == kind && at_end {
                out.continuous = true;
            }
            continue;
        }
        if kinds.contains(&sk) {
            out.supported = true;
            out.face = out.face.max(crate::parts3d::face_offset(Some(s), &f));
        }
    }
    out
}

/// A bar's material and position, for the anchorage of its ends.
struct Anchored<'g> {
    g: &'g RebarGrade,
    fck: f64,
    d: f64,
    bond: Bond,
    cover: f64,
    element: core_bim::Id,
}

/// How far a beam's bottom bar reaches past an axis end (outwards; negative when it stops
/// short) and how it ends there: on past an interior support, anchored straight or hooked up
/// into an end support (an issue when neither fits), or stopping at the cover at a free end.
fn bottom_end(
    ctx: &Ctx,
    a: &Anchored,
    s: EndSupport,
    at: &'static str,
    out: &mut ElementBars,
) -> (f64, End) {
    let (g, fck, d, bond) = (a.g, a.fck, a.d, a.bond);
    if s.continuous {
        // interior support: on past the face by 10 ϕ (NBR 6118 18.3.2.4.1)
        return (10.0 * d - s.face, End::Straight);
    }
    if !s.supported {
        return (-a.cover, End::Straight);
    }
    let available = (2.0 * s.face - a.cover).max(0.0);
    let straight = anchorage::anchorage(ctx.code, g, fck, d, bond, Ending::Straight, 1.0, false);
    if straight.required <= available {
        return (ceil_cm(straight.required) - s.face, End::Straight);
    }
    let hooked = anchorage::anchorage(ctx.code, g, fck, d, bond, Ending::Hooked, 1.0, false);
    if hooked.required > available {
        // at an end support NBR 6118 18.3.2.4.1 asks at least r + 5.5 ϕ and 60 mm
        let minimum = match ctx.code {
            BarCode::Nbr6118 => (ctx.mandrel(g, d) / 2.0 + 5.5 * d).max(0.06),
            _ => hooked.minimum,
        };
        out.issues.push(Issue {
            kind: "anchorage",
            role: "bottom".into(),
            at,
            diameter: d,
            required: hooked.required,
            available,
            minimum,
            force_from: Some(a.element),
            clause: hooked.clause,
        });
    }
    (
        s.face - a.cover - d / 2.0,
        End::Hook {
            hook: ctx.hook90(g, d),
            dir: [0.0, 1.0, 0.0],
        },
    )
}

fn beam(model: &Model, ctx: &Ctx, e: &Element, (b, h, l): (f64, f64, f64), out: &mut ElementBars) {
    let Some(r) = concrete_domain::reinforcement::get(e) else {
        return;
    };
    let (g, gt) = (ctx.grade(e), ctx.transverse_grade(e));
    let fck = ctx.fck(e);
    let kinds = [MemberKind::Column, MemberKind::Beam, MemberKind::Wall];
    let ends = [
        end_support(model, e, MemberEnd::Start, &kinds),
        end_support(model, e, MemberEnd::End, &kinds),
    ];
    let (z0, z1) = crate::drawings::transverse_zone(model, e);
    let st = r.stirrup_diameter;
    let c = r.cover;

    // bottom bars: anchored into the supports (straight, else hooked up), on past interior
    // supports
    let d = r.bottom.diameter;
    let inset = c + st + d / 2.0;
    let a = Anchored {
        g,
        fck,
        d,
        bond: anchorage::bond(ctx.code, h, inset, 0.0),
        cover: c,
        element: e.id,
    };
    let (o0, e0) = bottom_end(ctx, &a, ends[0], "start", out);
    let (o1, e1) = bottom_end(ctx, &a, ends[1], "end", out);
    let at = row(r.bottom.count, b, inset, -h / 2.0 + inset);
    let run = Run {
        a: [at[0][0], at[0][1], -o0],
        b: [at[0][0], at[0][1], l + o1],
        start: e0,
        end: e1,
    };
    let lap = ctx.lap(g, fck, d, a.bond);
    lapped(ctx, out, "bottom", g, d, run, &at, lap);

    // top bars (or two hangers that hold the stirrups' top corners, at least as thick as the
    // stirrup, NBR 6118 18.3.3.2): hooked down into end supports, lapped over interior ones
    let (role, top) = match r.top {
        Some(t) => ("top", t),
        None => (
            "hangers",
            concrete_domain::reinforcement::BarSet {
                count: 2,
                diameter: st,
            },
        ),
    };
    let d = top.diameter;
    let inset = c + st + d / 2.0;
    let bond = anchorage::bond(ctx.code, h, h - inset, 0.0);
    let lap = ctx.lap(g, fck, d, bond);
    let top_end = |s: EndSupport| -> (f64, End) {
        if s.continuous {
            (lap.length / 2.0, End::Straight)
        } else if s.supported {
            (
                s.face - c - d / 2.0,
                End::Hook {
                    hook: ctx.hook90(g, d),
                    dir: [0.0, -1.0, 0.0],
                },
            )
        } else {
            (-c, End::Straight)
        }
    };
    let ((o0, e0), (o1, e1)) = (top_end(ends[0]), top_end(ends[1]));
    let at = row(top.count, b, inset, h / 2.0 - inset);
    let run = Run {
        a: [at[0][0], at[0][1], -o0],
        b: [at[0][0], at[0][1], l + o1],
        start: e0,
        end: e1,
    };
    lapped(ctx, out, role, g, d, run, &at, lap);

    let n = count_at(l - z0 - z1, r.stirrup_spacing);
    out.groups.push(BarGroup {
        role: "stirrups".into(),
        bar: hoop(ctx, gt, st, b, h, c),
        offsets: hoops_along(n, r.stirrup_spacing, st, l, z0, z1),
    });
}

/// The member of `kind` standing in line with `e` at its `end` (the column above or below).
fn stacked<'m>(
    model: &'m Model,
    e: &Element,
    end: MemberEnd,
    kind: MemberKind,
) -> Option<&'m Element> {
    let a = e.axis()?;
    let (p, other) = match end {
        MemberEnd::Start => (&a.start, MemberEnd::End),
        MemberEnd::End => (&a.end, MemberEnd::Start),
    };
    model.elements.values().find(|s| {
        s.id != e.id
            && s.member_kind() == Some(kind)
            && s.axis().is_some_and(|sa| {
                let q = match other {
                    MemberEnd::Start => &sa.start,
                    MemberEnd::End => &sa.end,
                };
                norm(sub(p3(q), p3(p))) < 1e-3
            })
    })
}

/// A footing or pile cap whose top carries the base of member `e`.
fn foundation_under<'m>(model: &'m Model, e: &Element) -> Option<&'m Element> {
    let a = e.axis()?;
    model.elements.values().find(|f| match &f.kind {
        ElementKind::Footing { position, b, l, .. }
        | ElementKind::PileCap { position, b, l, .. } => {
            (a.start.x - position.x).abs() <= b / 2.0
                && (a.start.y - position.y).abs() <= l / 2.0
                && (a.start.z - position.z).abs() < 0.05
        }
        _ => false,
    })
}

/// The longest distance a code lets a longitudinal bar stand from a braced one along a tie
/// (m): NBR 6118 18.2.4 (20 ϕt), else 150 mm (ACI 25.7.2.3, EN 1992 9.5.3(6), IS 456).
pub fn tie_protection(code: BarCode, tie: f64) -> (f64, &'static str) {
    match code {
        BarCode::Nbr6118 => (20.0 * tie, "NBR 6118 18.2.4"),
        BarCode::Aci318 => (0.150, "ACI 318 25.7.2.3"),
        BarCode::Ec2 => (0.150, "EN 1992-1-1 9.5.3(6)"),
        BarCode::Is456 => (0.150, "IS 456 26.5.3.2"),
    }
}

fn column(
    model: &Model,
    ctx: &Ctx,
    e: &Element,
    (b, h, l): (f64, f64, f64),
    out: &mut ElementBars,
) {
    let Some(c) = concrete_domain::reinforcement::column(e) else {
        return;
    };
    let (g, gt) = (ctx.grade(e), ctx.transverse_grade(e));
    let fck = ctx.fck(e);
    let (z0, z1) = crate::drawings::transverse_zone(model, e);
    let d = c.bars.diameter;
    let inset = c.d_prime();
    let below = stacked(model, e, MemberEnd::Start, MemberKind::Column);
    let above = stacked(model, e, MemberEnd::End, MemberKind::Column);
    let on_footing = foundation_under(model, e).is_some();
    let splice = ctx.settings.column_splice();
    let laps = splice == core_bim::ColumnSplice::LapAboveFloor;
    let lap = ctx.lap_compression(g, fck, d);
    let mandrel = ctx.mandrel(g, d);
    // the bars run on a lap above the floor into the column above; at the top storey they end
    // in 90° hooks into the roof
    let top = match above {
        Some(_) if laps => {
            out.lap_used("longitudinal", d, lap);
            l + ceil_cm(lap.length)
        }
        Some(_) => l,
        None => l - c.cover - c.tie_diameter - d / 2.0,
    };
    // the bars of a column with one below are joggled in by one diameter over the lap, at 1:6
    let crank = below.is_some() && laps;
    let bottom = if below.is_some() || on_footing {
        0.0
    } else {
        c.cover
    };
    let lap_below = below
        .and_then(|s| {
            concrete_domain::reinforcement::column(s)
                .map(|r| ctx.lap_compression(ctx.grade(s), fck, r.bars.diameter.max(d)))
        })
        .unwrap_or(lap);
    for (face, n) in [(-1.0, c.bars.count.div_ceil(2)), (1.0, c.bars.count / 2)] {
        let at = row(n, b, inset, face * (h / 2.0 - inset));
        let Some(first) = at.first().copied() else {
            continue;
        };
        let (x, y) = (first[0], first[1]);
        let inward = -face;
        let mut points = vec![];
        if crank {
            let up = ceil_cm(lap_below.length);
            points.push([x, y + inward * d, bottom]);
            points.push([x, y + inward * d, up]);
            points.push([x, y, up + 6.0 * d]);
        } else {
            points.push([x, y, bottom]);
        }
        points.push([x, y, top]);
        if above.is_none() {
            let hk = ctx.hook90(g, d);
            points.push([x, y + inward * (hk.radius(d) + hk.extension), top]);
        }
        let shape = match (crank, above.is_none()) {
            (true, _) => ShapeCode::S41,
            (false, true) => ShapeCode::S11,
            (false, false) => ShapeCode::S00,
        };
        let bar = Bar::polyline(shape, &g.name, d, mandrel, points, [None, None]);
        out.groups.push(BarGroup {
            role: "longitudinal".into(),
            bar,
            offsets: at.iter().map(|p| sub(*p, first)).collect(),
        });
    }
    let n = count_at(l - z0 - z1, c.tie_spacing);
    let tie_at = hoops_along(n, c.tie_spacing, c.tie_diameter, l, z0, z1);
    out.groups.push(BarGroup {
        role: "ties".into(),
        bar: hoop(ctx, gt, c.tie_diameter, b, h, c.cover),
        offsets: tie_at.clone(),
    });
    // supplementary ties across the section at the bars no corner protects
    let (limit, _) = tie_protection(ctx.code, c.tie_diameter);
    let half = (b / 2.0 - inset).max(0.0);
    let xs: Vec<f64> = spread(c.bars.count.div_ceil(2), -half, half)
        .into_iter()
        .filter(|x| (half - x.abs()) > limit + 1e-9)
        .collect();
    if let (Some(&x0), Some(&base)) = (xs.first(), tie_at.first()) {
        let dt = c.tie_diameter;
        let hy = h / 2.0 - c.cover - dt / 2.0;
        let hook = bending::Hook {
            kind: HookKind::Deg135,
            ..ctx.stirrup_hook(gt, dt)
        };
        let end = End::Hook {
            hook,
            dir: [1.0, 0.0, 0.0],
        };
        let bar = Bar::open(
            &gt.name,
            dt,
            hook.mandrel,
            [x0, -hy, base[2]],
            [x0, hy, base[2]],
            end,
            end,
        );
        let offsets = xs
            .iter()
            .flat_map(|x| tie_at.iter().map(move |t| [x - x0, 0.0, t[2] - base[2]]))
            .collect();
        out.groups.push(BarGroup {
            role: "cross ties".into(),
            bar,
            offsets,
        });
    }
}

/// A wall: `b` its thickness (x), `h` its length (y), `l` its height (z). The horizontal bars
/// are the outer layer on both faces, the vertical bars inside them; U-bars close the faces at
/// both ends, lapped with the horizontal bars.
fn wall(model: &Model, ctx: &Ctx, e: &Element, (b, h, l): (f64, f64, f64), out: &mut ElementBars) {
    let Some(r) = concrete_domain::wall::reinforcement(e) else {
        return;
    };
    let g = ctx.grade(e);
    let fck = ctx.fck(e);
    let c = r.cover;
    let above = stacked(model, e, MemberEnd::End, MemberKind::Wall).is_some();
    let below = stacked(model, e, MemberEnd::Start, MemberKind::Wall).is_some()
        || foundation_under(model, e).is_some();
    if let Some(mesh) = r.vertical.mesh {
        // a sheet on each face, its long wires up the wall, lapped above the floor with the
        // wall above
        let m = mesh.mesh();
        let (dl, dc) = (m.long.diameter * 1e-3, m.cross.diameter * 1e-3);
        let grade = concrete_domain::rebar::grade(&mesh.series().grade).unwrap_or(g);
        let (end, _, _) = mesh_laps(ctx, grade, fck, m, Bond::Good);
        let top = if above { l + end } else { l - c };
        let bottom = if below { 0.0 } else { c };
        let region = [
            (bottom - c, -h / 2.0),
            (top + c, -h / 2.0),
            (top + c, h / 2.0),
            (bottom - c, h / 2.0),
        ];
        for sign in [-1.0, 1.0] {
            let x = sign * (b / 2.0 - c - dc - dl / 2.0);
            let place = move |u: f64, v: f64| -> P3 { [x, v, u] };
            lay_mesh(
                ctx,
                e,
                MeshPlace {
                    role: "mesh",
                    mesh,
                    region: &region,
                    cover: c,
                    place: &place,
                    lift: [sign * (dl + dc) / 2.0, 0.0, 0.0],
                    bond: Bond::Good,
                },
                out,
            );
        }
        return;
    }
    let (dv, dh) = (r.vertical.diameter, r.horizontal.diameter);
    let xh = b / 2.0 - c - dh / 2.0;
    let xv = b / 2.0 - c - dh - dv / 2.0;
    let ys = spread(
        count_at(h - 2.0 * c, r.vertical.spacing),
        -h / 2.0 + c,
        h / 2.0 - c,
    );
    let zs = spread(count_at(l - 2.0 * c, r.horizontal.spacing), c, l - c);
    let vertical: Vec<P3> = [-xv, xv]
        .iter()
        .flat_map(|x| ys.iter().map(move |y| [*x, *y, 0.0]))
        .collect();
    // vertical bars lap above the floor with the wall above
    let lapv = ctx.lap_compression(g, fck, dv);
    let top = if above {
        out.lap_used("vertical", dv, lapv);
        l + ceil_cm(lapv.length)
    } else {
        l - c
    };
    let bottom = if below { 0.0 } else { c };
    if let Some(first) = vertical.first().copied() {
        let run = Run {
            a: [first[0], first[1], bottom],
            b: [first[0], first[1], top],
            start: End::Straight,
            end: End::Straight,
        };
        lapped(ctx, out, "vertical", g, dv, run, &vertical, lapv);
    }
    let horizontal: Vec<P3> = [-xh, xh]
        .iter()
        .flat_map(|x| zs.iter().map(move |z| [*x, 0.0, *z]))
        .collect();
    let laph = ctx.lap(g, fck, dh, Bond::Good);
    let Some(first) = horizontal.first().copied() else {
        return;
    };
    let run = Run {
        a: [first[0], -h / 2.0 + c, first[2]],
        b: [first[0], h / 2.0 - c, first[2]],
        start: End::Straight,
        end: End::Straight,
    };
    lapped(ctx, out, "horizontal", g, dh, run, &horizontal, laph);
    // U-bars at the ends: across the thickness, legs a lap long along both faces
    let leg = ceil_cm(laph.length).min(h / 2.0);
    let mandrel = ctx.mandrel(g, dh);
    let yend = h / 2.0 - c - dh / 2.0;
    for sign in [-1.0, 1.0] {
        let along = End::Leg {
            dir: [0.0, -sign, 0.0],
            len: leg,
        };
        let u = Bar::open(
            &g.name,
            dh,
            mandrel,
            [-xh, sign * yend, zs[0]],
            [xh, sign * yend, zs[0]],
            along,
            along,
        );
        out.groups.push(BarGroup {
            role: "end U-bars".into(),
            bar: u,
            offsets: zs.iter().map(|z| [0.0, 0.0, z - zs[0]]).collect(),
        });
    }
}

/// A wire of a welded mesh sheet, in the element's frame.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Wire {
    pub from: P3,
    pub to: P3,
    pub diameter: f64,
}

/// One sheet of welded mesh as laid (RFC 0011 §7.2), in the element's frame.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeshSheet {
    /// "bottom mesh", "top mesh" (slabs), "mesh" (walls, one per face).
    pub role: String,
    /// "Q 138".
    pub mesh: String,
    /// Its series' id ("nbr7481").
    pub series: String,
    pub grade: String,
    /// Its size as laid (m): along its long wires, along its cross wires.
    pub length: f64,
    pub width: f64,
    /// Cut from a whole sheet: shorter or narrower than the series' sheet, or cut to the
    /// outline.
    pub cut: bool,
    /// The area it covers (m²), within the outline, laps included.
    pub area: f64,
    /// Its mass as laid (kg): the area by the mesh's mass per square metre.
    pub mass: f64,
    pub wires: Vec<Wire>,
}

/// The laps of a welded mesh (m): end to end (along its long wires) and side by side, with the
/// clause (RFC 0011 §7.2).
fn mesh_laps(
    ctx: &Ctx,
    g: &RebarGrade,
    fck: f64,
    m: &concrete_domain::mesh::Mesh,
    bond: Bond,
) -> (f64, f64, &'static str) {
    let (dl, dc) = (m.long.diameter * 1e-3, m.cross.diameter * 1e-3);
    let (sl, sc) = (m.long.spacing * 1e-3, m.cross.spacing * 1e-3);
    // every wire of the section lapped: sheets are not staggered
    let lap = anchorage::lap(ctx.code, g, fck, dl, bond, 1.0, false).length;
    let (end, side, clause) = match ctx.code {
        // two cross wires of each sheet in the overlap; one long-wire spacing plus 50 mm across
        BarCode::Nbr6118 => (lap.max(2.0 * sc), sl + 0.05, "9.5.2.4"),
        // deformed wire: 1.3·ld and 200 mm, the cross wires' spacing plus 50 mm in the overlap
        BarCode::Aci318 => (lap.max(0.2).max(sc + 0.05), sl + 0.05, "25.5.3 / 25.5.4"),
        // layered laps of the main wires; distribution wires by Table 8.4
        BarCode::Ec2 => {
            let (min, pitches) = if dc <= 0.006 {
                (0.15, 1.0)
            } else if dc <= 0.0085 {
                (0.25, 2.0)
            } else {
                (0.35, 2.0)
            };
            (lap, (pitches * sl).max(min), "8.7.5")
        }
        BarCode::Is456 => (lap.max(sc + 0.05), sl + 0.05, "26.2.5.1"),
    };
    (ceil_cm(end), ceil_cm(side), clause)
}

/// Where a mesh goes in its element.
struct MeshPlace<'a> {
    role: &'static str,
    mesh: concrete_domain::slab::MeshName,
    /// The region in the sheet's plane, u along the long wires and v across them.
    region: &'a [(f64, f64)],
    /// Cover kept from the region's edges.
    cover: f64,
    /// A point of the long wires' plane.
    place: &'a dyn Fn(f64, f64) -> P3,
    /// From the long wires' axes to the cross wires' (they lie on the long wires).
    lift: P3,
    bond: Bond,
}

/// Sheets of welded mesh over a region: rows of sheets across, sheets along each row, lapped
/// end to end and side by side, the last of each cut to the region; the wires clipped to the
/// region less the cover.
fn lay_mesh(ctx: &Ctx, e: &Element, at: MeshPlace, out: &mut ElementBars) {
    let series = at.mesh.series();
    let m = at.mesh.mesh();
    let Some(g) = concrete_domain::rebar::grade(&series.grade) else {
        return;
    };
    let sheet = series.sheet_of(m);
    let (end, side, clause) = mesh_laps(ctx, g, ctx.fck(e), m, at.bond);
    let (dl, dc) = (m.long.diameter * 1e-3, m.cross.diameter * 1e-3);
    let (sl, sc) = (m.long.spacing * 1e-3, m.cross.spacing * 1e-3);
    let c = at.cover;
    let (u0, v0, u1, v1) = crate::drawings::bbox(at.region.iter().copied());
    let (u0, v0, u1, v1) = (u0 + c, v0 + c, u1 - c, v1 - c);
    if u1 - u0 < 0.05 || v1 - v0 < 0.05 {
        return;
    }
    out.lap_used(
        at.role,
        dl,
        anchorage::Lap {
            length: end,
            clause,
        },
    );
    let starts = |a: f64, b: f64, size: f64, lap: f64| -> Vec<f64> {
        let step = (size - lap).max(0.1);
        let mut s = vec![a];
        while s.last().unwrap() + size < b - 1e-9 {
            let next = s.last().unwrap() + step;
            s.push(next);
        }
        s
    };
    let clip = |s0: f64, s1: f64, a: f64, b: f64| {
        let (p, q) = (s0.max(a), s1.min(b));
        (q - p > 0.01).then_some((p, q))
    };
    for su in starts(u0, u1, sheet.length, end) {
        for sv in starts(v0, v1, sheet.width, side) {
            let (ru1, rv1) = ((su + sheet.length).min(u1), (sv + sheet.width).min(v1));
            let mut wires = vec![];
            let mut cut = ru1 - su < sheet.length - 1e-6 || rv1 - sv < sheet.width - 1e-6;
            let mut long_len = 0.0;
            let mut n_long = 0;
            let mut v = sv + sl / 2.0;
            while v <= rv1 + 1e-9 {
                n_long += 1;
                for (s0, s1) in stretches(at.region, v, true) {
                    if let Some((a, b)) = clip(s0 + c, s1 - c, su, ru1) {
                        cut |= b - a < ru1 - su - 1e-6;
                        long_len += b - a;
                        wires.push(Wire {
                            from: (at.place)(a, v),
                            to: (at.place)(b, v),
                            diameter: dl,
                        });
                    }
                }
                v += sl;
            }
            let mut u = su + sc / 2.0;
            while u <= ru1 + 1e-9 {
                for (s0, s1) in stretches(at.region, u, false) {
                    if let Some((a, b)) = clip(s0 + c, s1 - c, sv, rv1) {
                        cut |= b - a < rv1 - sv - 1e-6;
                        wires.push(Wire {
                            from: add((at.place)(u, a), at.lift),
                            to: add((at.place)(u, b), at.lift),
                            diameter: dc,
                        });
                    }
                }
                u += sc;
            }
            if wires.is_empty() || n_long == 0 {
                continue;
            }
            let area = (ru1 - su) * (rv1 - sv) * long_len / (n_long as f64 * (ru1 - su));
            out.sheets.push(MeshSheet {
                role: at.role.into(),
                mesh: m.name.clone(),
                series: series.id.clone(),
                grade: series.grade.clone(),
                length: ru1 - su,
                width: rv1 - sv,
                cut,
                area,
                mass: area * m.mass_per_m2(),
                wires,
            });
        }
    }
}

/// Where the line at `c` across the outline (`x_axis`: a line y = c, else x = c) crosses it:
/// the stretches inside, as (from, to) along the line.
fn stretches(outline: &[(f64, f64)], c: f64, x_axis: bool) -> Vec<(f64, f64)> {
    let mut xs = vec![];
    let n = outline.len();
    for i in 0..n {
        let (mut p, mut q) = (outline[i], outline[(i + 1) % n]);
        if !x_axis {
            p = (p.1, p.0);
            q = (q.1, q.0);
        }
        // half-open on y so that a vertex is counted once
        if (p.1 <= c) != (q.1 <= c) {
            let t = (c - p.1) / (q.1 - p.1);
            xs.push(p.0 + t * (q.0 - p.0));
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.as_chunks::<2>().0.iter().map(|w| (w[0], w[1])).collect()
}

/// An edge of a slab parallel to X or Y over a support, where top bars cross it.
struct SupportEdge {
    /// The edge runs along Y (x = const) when true; along X otherwise.
    along_y: bool,
    /// Its line (x for along_y, else y).
    at: f64,
    /// Its extent along the edge.
    from: f64,
    to: f64,
    /// +1 when the slab lies on the positive side of the edge.
    inside: f64,
    /// The slab across the edge, when it shares it.
    neighbour: Option<uuid::Uuid>,
}

fn short_span(outline: &[core_bim::Point3]) -> f64 {
    let (x0, y0, x1, y1) = crate::drawings::bbox(outline.iter().map(|p| (p.x, p.y)));
    (x1 - x0).min(y1 - y0)
}

/// The edges of slab `e` that a beam supports or another slab shares, parallel to X or Y.
fn support_edges(model: &Model, e: &Element, outline: &[core_bim::Point3]) -> Vec<SupportEdge> {
    let n = outline.len();
    let (cx, cy) = (
        outline.iter().map(|p| p.x).sum::<f64>() / n as f64,
        outline.iter().map(|p| p.y).sum::<f64>() / n as f64,
    );
    let mut out = vec![];
    for i in 0..n {
        let (p, q) = (&outline[i], &outline[(i + 1) % n]);
        let along_y = (p.x - q.x).abs() < 1e-6 && (p.y - q.y).abs() > 1e-6;
        let along_x = (p.y - q.y).abs() < 1e-6 && (p.x - q.x).abs() > 1e-6;
        if !along_x && !along_y {
            continue;
        }
        let (at, from, to, inside) = if along_y {
            (p.x, p.y.min(q.y), p.y.max(q.y), (cx - p.x).signum())
        } else {
            (p.y, p.x.min(q.x), p.x.max(q.x), (cy - p.y).signum())
        };
        let (mx, my) = ((p.x + q.x) / 2.0, (p.y + q.y) / 2.0);
        let beam = model.elements.values().any(|s| {
            s.member_kind() == Some(MemberKind::Beam)
                && s.axis().is_some_and(|a| {
                    let d = unit(sub(p3(&a.end), p3(&a.start)));
                    let parallel = if along_y { d[1].abs() } else { d[0].abs() };
                    parallel > 0.99
                        && crate::drawings::on_axis(s, &core_bim::Point3::new(mx, my, a.start.z))
                })
        });
        let neighbour = model.elements.values().find_map(|s| {
            let ElementKind::Slab { outline: o, .. } = &s.kind else {
                return None;
            };
            if s.id == e.id {
                return None;
            }
            let m = o.len();
            (0..m).find_map(|j| {
                let (a, b) = (&o[j], &o[(j + 1) % m]);
                let (same, lo, hi) = if along_y {
                    (
                        (a.x - at).abs() < 1e-3 && (b.x - at).abs() < 1e-3,
                        a.y.min(b.y),
                        a.y.max(b.y),
                    )
                } else {
                    (
                        (a.y - at).abs() < 1e-3 && (b.y - at).abs() < 1e-3,
                        a.x.min(b.x),
                        a.x.max(b.x),
                    )
                };
                (same && hi.min(to) - lo.max(from) > 0.1 && (a.z - p.z).abs() < 0.05)
                    .then_some(s.id.0)
            })
        });
        if beam || neighbour.is_some() {
            out.push(SupportEdge {
                along_y,
                at,
                from,
                to,
                inside,
                neighbour,
            });
        }
    }
    out
}

/// One layer of a slab's bars.
struct SlabLayer {
    role: &'static str,
    layer: concrete_domain::slab::BarLayer,
    /// The bars run along X.
    x_axis: bool,
    /// Elevation of their axes.
    z: f64,
    top: bool,
}

/// Slab bars over the outline, clipped to it: X bars along X in the outer layer, Y bars along
/// Y inside them; bars of equal length make one group; lapped at the stock length. The top
/// layers become bars over the supports (beams under the edges, edges shared with another
/// slab) reaching as the project's `slab_top_bars` says, or the slab's own `top_bars`; a slab
/// with no such edge in a direction keeps that top layer over its whole outline.
fn slab(
    model: &Model,
    ctx: &Ctx,
    e: &Element,
    outline: &[core_bim::Point3],
    t: f64,
    out: &mut ElementBars,
) {
    let Some(r) = concrete_domain::slab::get(e) else {
        return;
    };
    if outline.len() < 3 {
        return;
    }
    let g = ctx.grade(e);
    let fck = ctx.fck(e);
    let top = outline.iter().map(|p| p.z).fold(f64::MIN, f64::max);
    let bottom = top - t;
    let pts: Vec<(f64, f64)> = outline.iter().map(|p| (p.x, p.y)).collect();
    let (x0, y0, x1, y1) = crate::drawings::bbox(pts.iter().copied());
    let c = r.cover;
    let edges = support_edges(model, e, outline);
    let rule = r.top_bars.unwrap_or_else(|| ctx.settings.slab_top_bars());
    let dtx = r.top_x.map_or(0.0, |l| l.diameter);
    let (dbx, dby) = (r.bottom_x.diameter, r.bottom_y.diameter);
    let mut layers = vec![
        SlabLayer {
            role: "bottom X",
            layer: r.bottom_x,
            x_axis: true,
            z: bottom + c + dbx / 2.0,
            top: false,
        },
        SlabLayer {
            role: "bottom Y",
            layer: r.bottom_y,
            x_axis: false,
            z: bottom + c + dbx + dby / 2.0,
            top: false,
        },
    ];
    if let Some(l) = r.top_x {
        layers.push(SlabLayer {
            role: "top X",
            layer: l,
            x_axis: true,
            z: top - c - dtx / 2.0,
            top: true,
        });
    }
    if let Some(l) = r.top_y {
        layers.push(SlabLayer {
            role: "top Y",
            layer: l,
            x_axis: false,
            z: top - c - dtx - l.diameter / 2.0,
            top: true,
        });
    }
    // welded mesh (RFC 0011 §7): sheets over the whole outline in place of a face's layers
    for (mesh, is_top) in [
        (r.bottom_x.mesh, false),
        (r.top_x.and_then(|l| l.mesh), true),
    ] {
        let Some(mesh) = mesh else {
            continue;
        };
        let m = mesh.mesh();
        let (dl, dc) = (m.long.diameter * 1e-3, m.cross.diameter * 1e-3);
        let (z, lift) = if is_top {
            (top - c - dl / 2.0, -(dl + dc) / 2.0)
        } else {
            (bottom + c + dl / 2.0, (dl + dc) / 2.0)
        };
        let place = move |u: f64, v: f64| -> P3 { [u, v, z] };
        lay_mesh(
            ctx,
            e,
            MeshPlace {
                role: if is_top { "top mesh" } else { "bottom mesh" },
                mesh,
                region: &pts,
                cover: c,
                place: &place,
                lift: [0.0, 0.0, lift],
                bond: anchorage::bond(ctx.code, t, z - bottom, 0.0),
            },
            out,
        );
    }
    layers.retain(|l| l.layer.mesh.is_none());
    for SlabLayer {
        role,
        layer,
        x_axis,
        z,
        top: is_top,
    } in layers
    {
        let d = layer.diameter;
        let bond = anchorage::bond(ctx.code, t, z - bottom, 0.0);
        let lap = ctx.lap(g, fck, d, bond);
        let p = |u: f64, w: f64| -> P3 { if x_axis { [u, w, z] } else { [w, u, z] } };
        // top bars run across the supports: X bars over edges along Y
        let mine: Vec<&SupportEdge> = edges.iter().filter(|s| s.along_y == x_axis).collect();
        if is_top && !mine.is_empty() {
            let leg = (z - (bottom + c + d / 2.0)).max(0.0);
            let mandrel = ctx.mandrel(g, d);
            let minimum =
                anchorage::anchorage(ctx.code, g, fck, d, bond, Ending::Straight, 1.0, false)
                    .minimum;
            for s in mine {
                // a shared edge is drawn by one of its slabs, the one with the smaller id
                if s.neighbour.is_some_and(|n| n < e.id.0) {
                    continue;
                }
                let neighbour_span = s
                    .neighbour
                    .and_then(|n| model.elements.values().find(|x| x.id.0 == n))
                    .and_then(|n| match &n.kind {
                        ElementKind::Slab { outline, .. } => Some(short_span(outline)),
                        _ => None,
                    });
                let span = short_span(outline).max(neighbour_span.unwrap_or(0.0));
                let reach = match rule {
                    TopBarRule::SpanFraction { fraction } => fraction * span,
                    TopBarRule::Fixed { length } => length,
                    // the moment envelope along the slab is not exposed yet: the usual fraction
                    TopBarRule::Envelope => 0.25 * span,
                };
                let reach = ceil_cm(reach.max(minimum));
                let down = End::Leg {
                    dir: [0.0, 0.0, -1.0],
                    len: leg,
                };
                let (a, b, ea, eb) = if s.neighbour.is_some() {
                    (s.at - s.inside * reach, s.at + s.inside * reach, down, down)
                } else {
                    (
                        s.at + s.inside * c,
                        s.at + s.inside * reach,
                        down,
                        End::Straight,
                    )
                };
                let n = count_at((s.to - s.from - 2.0 * c).max(0.0), layer.spacing);
                let along = spread(n, s.from + c, s.to - c);
                let bar = Bar::open(&g.name, d, mandrel, p(a, along[0]), p(b, along[0]), ea, eb);
                out.groups.push(BarGroup {
                    role: role.into(),
                    offsets: along
                        .iter()
                        .map(|w| sub(p(a, *w), p(a, along[0])))
                        .collect(),
                    bar,
                });
            }
            continue;
        }
        let (a, b) = if x_axis { (y0, y1) } else { (x0, x1) };
        let n = count_at((b - a - 2.0 * c).max(0.0), layer.spacing);
        // bars by their stretch, grouped by length (to the millimetre)
        // (length in mm, [(across, from, to)])
        type ByLength = Vec<(i64, Vec<(f64, f64, f64)>)>;
        let mut groups: ByLength = vec![];
        for across in spread(n, a + c, b - c) {
            for (s0, s1) in stretches(&pts, across, x_axis) {
                let (s0, s1) = (s0 + c, s1 - c);
                if s1 - s0 < 0.05 {
                    continue;
                }
                let key = ((s1 - s0) * 1000.0).round() as i64;
                match groups.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push((across, s0, s1)),
                    None => groups.push((key, vec![(across, s0, s1)])),
                }
            }
        }
        for (_, bars) in groups {
            let (c0, s0, s1) = bars[0];
            let at: Vec<P3> = bars.iter().map(|(cc, ss, _)| p(*ss, *cc)).collect();
            let run = Run {
                a: p(s0, c0),
                b: p(s1, c0),
                start: End::Straight,
                end: End::Straight,
            };
            lapped(ctx, out, role, g, d, run, &at, lap);
        }
    }
}

/// Footing and pile cap bars: X bars along X at the bottom, Y bars on them, both hooked up at
/// their ends (shape 21); the starter bars of the column on it, standing on the bars with a
/// 90° foot and reaching a lap above the top, held by two ties.
fn footing(
    model: &Model,
    ctx: &Ctx,
    e: &Element,
    position: &core_bim::Point3,
    (b, l, h): (f64, f64, f64),
    out: &mut ElementBars,
) {
    let layers = match &e.kind {
        ElementKind::PileCap { .. } => {
            let d = concrete_domain::pile_cap::cap_design(e);
            Some((d.bars_x, d.bars_y, d.cover))
        }
        _ => concrete_domain::footing::design(e).map(|d| (d.bars_x, d.bars_y, d.cover)),
    };
    let Some((bars_x, bars_y, c)) = layers else {
        return;
    };
    let g = ctx.grade(e);
    let fck = ctx.fck(e);
    let bottom = position.z - h;
    let (px, py) = (position.x, position.y);
    let dx = bars_x.map_or(0.0, |l| l.diameter);
    let dy = bars_y.map_or(0.0, |l| l.diameter);
    for (role, layer, along_x) in [("X", bars_x, true), ("Y", bars_y, false)] {
        let Some(layer) = layer else { continue };
        let d = layer.diameter;
        let z = bottom + c + if along_x { d / 2.0 } else { dx + d / 2.0 };
        let (along, across) = if along_x { (b, l) } else { (l, b) };
        let n = count_at(across - 2.0 * c, layer.spacing);
        let at = spread(n, -across / 2.0 + c, across / 2.0 - c);
        let p = |s: f64, t: f64| -> P3 {
            if along_x {
                [px + s, py + t, z]
            } else {
                [px + t, py + s, z]
            }
        };
        let up = End::Leg {
            dir: [0.0, 0.0, 1.0],
            len: (position.z - c - d / 2.0 - z).max(0.0),
        };
        let body = along / 2.0 - c - d / 2.0;
        let first = p(-body, at[0]);
        let bar = Bar::open(&g.name, d, ctx.mandrel(g, d), first, p(body, at[0]), up, up);
        out.groups.push(BarGroup {
            role: role.into(),
            bar,
            offsets: at.iter().map(|t| sub(p(-body, *t), first)).collect(),
        });
    }
    // starter bars of the column standing on it
    let Some(col) = model.elements.values().find(|s| {
        s.member_kind() == Some(MemberKind::Column)
            && foundation_under(model, s).is_some_and(|f| f.id == e.id)
    }) else {
        return;
    };
    let (Some(cr), Some(frame), Some(SectionRef::Rectangular { b: cb, h: ch })) = (
        concrete_domain::reinforcement::column(col),
        member_frame(col),
        col.section().cloned(),
    ) else {
        return;
    };
    let cg = ctx.grade(col);
    let d = cr.bars.diameter;
    let inset = cr.d_prime();
    let lap = ctx.lap_compression(cg, ctx.fck(col), d);
    out.lap_used("starters", d, lap);
    let z_foot = bottom + c + dx + dy + d / 2.0;
    let z_top = position.z + ceil_cm(lap.length);
    // the bars must anchor in compression within the footing's depth
    let room = (h - c - dx - dy).max(0.0);
    let need = anchorage::anchorage(
        ctx.code,
        cg,
        fck,
        d,
        Bond::Good,
        Ending::Straight,
        1.0,
        true,
    );
    if need.required > room {
        out.issues.push(Issue {
            kind: "anchorage",
            role: "starters".into(),
            at: "bottom",
            diameter: d,
            required: need.required,
            available: room,
            minimum: need.minimum,
            force_from: Some(col.id),
            clause: need.clause,
        });
    }
    let foot = (20.0 * d).min((b.min(l) / 2.0 - c).max(0.0));
    let plan = |q: P3| -> P3 {
        let v = frame.to_world([q[0], q[1], 0.0]);
        [v[0], v[1], 0.0]
    };
    for (face, n) in [(-1.0, cr.bars.count.div_ceil(2)), (1.0, cr.bars.count / 2)] {
        let at = row(n, cb, inset, face * (ch / 2.0 - inset));
        let Some(first) = at.first().copied() else {
            continue;
        };
        let outward = unit(frame.dir_to_world([0.0, face, 0.0]));
        let base = plan(first);
        let bar = Bar::open(
            &cg.name,
            d,
            ctx.mandrel(cg, d),
            [base[0], base[1], z_foot],
            [base[0], base[1], z_top],
            End::Leg {
                dir: [outward[0], outward[1], 0.0],
                len: foot,
            },
            End::Straight,
        );
        out.groups.push(BarGroup {
            role: "starters".into(),
            bar,
            offsets: at.iter().map(|q| sub(plan(*q), base)).collect(),
        });
    }
    // two ties hold them in the footing
    let gt = ctx.transverse_grade(col);
    let tie = hoop(ctx, gt, cr.tie_diameter, cb, ch, cr.cover);
    let (za, zb) = (position.z - c - cr.tie_diameter, bottom + h / 2.0);
    let mut placed = tie.clone();
    for q in &mut placed.points {
        let v = frame.to_world([q[0], q[1], 0.0]);
        *q = [v[0], v[1], za];
    }
    out.groups.push(BarGroup {
        role: "starter ties".into(),
        bar: placed,
        offsets: vec![[0.0; 3], [0.0, 0.0, zb - za]],
    });
}

/// Strip footing bars across the strip, along its length at the bottom, hooked up at both
/// ends (shape 21).
fn strip_footing(
    ctx: &Ctx,
    e: &Element,
    axis: &core_bim::Line3,
    b: f64,
    h: f64,
    out: &mut ElementBars,
) {
    let Some(d) = concrete_domain::strip_footing::design(e) else {
        return;
    };
    let Some(bl) = d.bars else { return };
    let g = ctx.grade(e);
    let (s, t) = (p3(&axis.start), p3(&axis.end));
    let len = axis.length();
    if len < 1e-6 {
        return;
    }
    let u = mul(sub(t, s), 1.0 / len);
    let across = unit([-u[1], u[0], 0.0]);
    let c = d.cover;
    let dia = bl.diameter;
    let z = s[2] - h + c + dia / 2.0;
    let n = count_at(len - 2.0 * c, bl.spacing);
    let at = spread(n, c, len - c);
    let p = |along: f64, w: f64| -> P3 {
        let q = add(s, add(mul(u, along), mul(across, w)));
        [q[0], q[1], z + (q[2] - s[2])]
    };
    let body = b / 2.0 - c - dia / 2.0;
    let up = End::Leg {
        dir: [0.0, 0.0, 1.0],
        len: (h - 2.0 * c - dia).max(0.0),
    };
    let first = p(at[0], -body);
    out.groups.push(BarGroup {
        role: "across".into(),
        bar: Bar::open(
            &g.name,
            dia,
            ctx.mandrel(g, dia),
            first,
            p(at[0], body),
            up,
            up,
        ),
        offsets: at.iter().map(|a| sub(p(*a, -body), first)).collect(),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use app_api::{Command, ExecContext, Session};

    pub(crate) fn session(cmds: serde_json::Value) -> Session {
        let mut s = Session::new_in("t", "pt-BR", "br-abnt");
        let cmds: Vec<Command> = serde_json::from_value(cmds).unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        s
    }

    pub(crate) fn named<'m>(m: &'m Model, name: &str) -> &'m Element {
        m.elements.values().find(|e| e.label() == name).unwrap()
    }

    pub(crate) fn member(
        kind: &str,
        name: &str,
        a: [f64; 3],
        b: [f64; 3],
        w: f64,
        h: f64,
    ) -> serde_json::Value {
        serde_json::json!({
            "op": "create_member", "kind": kind, "start": a, "end": b, "material": "C30",
            "section": {"type": "rectangular", "b": w, "h": h}, "name": name
        })
    }

    /// RFC 0011 §5.2: a 14 m beam's bars come in pieces no longer than the 12 m stock length,
    /// lapped by the code's length, half of them with their joints moved on by 1.3 laps.
    #[test]
    fn long_bars_lap_at_the_stock_length_staggered() {
        let s = session(serde_json::json!([
            member("column", "P1", [0.0, 0.0, 0.0], [0.0, 0.0, 3.0], 0.40, 0.40),
            member("column", "P2", [14.0, 0.0, 0.0], [14.0, 0.0, 3.0], 0.40, 0.40),
            member("beam", "V1", [0.0, 0.0, 3.0], [14.0, 0.0, 3.0], 0.20, 0.60),
            {"op": "set_extension", "element": "V1", "key": "concrete.reinforcement",
             "value": {"bottom": {"count": 4, "diameter": 0.016},
                       "top": {"count": 2, "diameter": 0.010},
                       "stirrup_diameter": 0.005, "stirrup_spacing": 0.15, "cover": 0.03}}
        ]));
        let m = s.model();
        let eb = element_bars(m, named(m, "V1"));
        let bottom: Vec<&BarGroup> = eb.groups.iter().filter(|g| g.role == "bottom").collect();
        // two families of two pieces
        assert_eq!(bottom.len(), 4, "{bottom:?}");
        assert_eq!(bottom.iter().map(|g| g.count()).sum::<u32>(), 2 * 4);
        for g in &bottom {
            assert!(g.bar.cut_length() <= 12.0 + 1e-9, "{}", g.bar.cut_length());
        }
        let lap = eb.laps.iter().find(|l| l.role == "bottom").unwrap();
        // ϕ16 CA-50 in C30, good bond, half lapped (α0t = 1.8)
        let fbd = 2.25 * 0.7 * 0.3 * 30f64.powf(2.0 / 3.0) * 1e6 / 1.4;
        let lb = 0.016 / 4.0 * 500e6 / 1.15 / fbd;
        assert!((lap.length - 1.8 * lb).abs() < 1e-9, "{}", lap.length);
        // within a family the second piece starts a lap before the first one ends
        let z = |b: &Bar, i: usize| b.points[i][2];
        let last = |b: &Bar| b.points.len() - 1;
        let joint = z(&bottom[0].bar, last(&bottom[0].bar)) - z(&bottom[1].bar, 0);
        assert!((joint - lap.length).abs() < 1e-9, "{joint}");
        // the second family's joints sit 1.3 laps further back
        let shift =
            z(&bottom[0].bar, last(&bottom[0].bar)) - z(&bottom[2].bar, last(&bottom[2].bar));
        assert!((shift - 1.3 * lap.length).abs() < 1e-9, "{shift}");
    }

    /// RFC 0011 §5.2: a column's bars run a lap above the floor into the column above, whose
    /// bars are joggled in by a diameter over that lap (shape 41) and hooked into the roof.
    #[test]
    fn columns_lap_above_the_floor() {
        let col = |name: &str| {
            serde_json::json!({
                "op": "set_extension", "element": name, "key": "concrete.column_reinforcement",
                "value": {"bars": {"count": 4, "diameter": 0.016}, "tie_diameter": 0.005,
                          "tie_spacing": 0.19, "cover": 0.03}})
        };
        let s = session(serde_json::json!([
            member("column", "P1", [0.0, 0.0, 0.0], [0.0, 0.0, 3.0], 0.30, 0.30),
            member(
                "column",
                "P1b",
                [0.0, 0.0, 3.0],
                [0.0, 0.0, 6.0],
                0.30,
                0.30
            ),
            col("P1"),
            col("P1b"),
        ]));
        let m = s.model();
        let lower = element_bars(m, named(m, "P1"));
        let upper = element_bars(m, named(m, "P1b"));
        let lap = lower
            .laps
            .iter()
            .find(|l| l.role == "longitudinal")
            .unwrap()
            .length;
        let long = |eb: &ElementBars| -> Vec<BarGroup> {
            eb.groups
                .iter()
                .filter(|g| g.role == "longitudinal")
                .cloned()
                .collect()
        };
        assert_eq!(long(&lower).len(), 2);
        for g in long(&lower) {
            assert_eq!(g.bar.shape, ShapeCode::S00);
            assert!((g.bar.points.last().unwrap()[2] - (3.0 + ceil_cm(lap))).abs() < 1e-9);
        }
        for g in long(&upper) {
            assert_eq!(g.bar.shape, ShapeCode::S41);
            let p = &g.bar.points;
            // in by one diameter at the bottom, back out 6 ϕ above the lap
            assert!(((p[0][1] - p[3][1]).abs() - 0.016).abs() < 1e-9, "{p:?}");
            assert!((p[2][2] - p[1][2] - 6.0 * 0.016).abs() < 1e-9);
            assert!(p[1][2] >= lap - 1e-9);
            // and a 90° hook at the top, inwards
            assert_eq!(p.len(), 5);
        }
    }

    /// RFC 0011 §6.3: two slabs sharing an edge over a beam get one set of top bars across it,
    /// bent down at both ends and reaching a quarter of the larger short span each way; the
    /// edge beams take bars bent down into them (shape 11).
    #[test]
    fn slab_top_bars_cross_their_supports() {
        let reinf = |name: &str| {
            serde_json::json!({
                "op": "set_extension", "element": name, "key": "concrete.slab_reinforcement",
                "value": {"bottom_x": {"diameter": 0.008, "spacing": 0.15},
                          "bottom_y": {"diameter": 0.008, "spacing": 0.15},
                          "top_x": {"diameter": 0.010, "spacing": 0.20}, "cover": 0.025}})
        };
        let mut s = session(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            member("beam", "V1", [0.0, 0.0, 3.0], [0.0, 4.0, 3.0], 0.20, 0.50),
            member("beam", "V2", [4.0, 0.0, 3.0], [4.0, 4.0, 3.0], 0.20, 0.50),
            member("beam", "V3", [9.0, 0.0, 3.0], [9.0, 4.0, 3.0], 0.20, 0.50),
            {"op": "create_slab", "level": "L1", "outline": [[0, 0], [4, 0], [4, 4], [0, 4]],
             "thickness": 0.12, "material": "C30", "name": "L1A"},
            {"op": "create_slab", "level": "L1", "outline": [[4, 0], [9, 0], [9, 4], [4, 4]],
             "thickness": 0.12, "material": "C30", "name": "L1B"},
            reinf("L1A"),
            reinf("L1B"),
        ]));
        let shared_of = |m: &Model| -> (Vec<BarGroup>, BarGroup) {
            let all: Vec<BarGroup> = ["L1A", "L1B"]
                .iter()
                .flat_map(|n| element_bars(m, named(m, n)).groups)
                .filter(|g| g.role == "top X")
                .collect();
            let shared = all
                .iter()
                .find(|g| g.bar.shape == ShapeCode::S21)
                .unwrap()
                .clone();
            (all, shared)
        };
        let (all, shared) = shared_of(s.model());
        // over V1 and V3 (edges) shape 11, over V2 (shared, drawn once) shape 21
        assert_eq!(all.len(), 3, "{all:?}");
        assert_eq!(
            all.iter().filter(|g| g.bar.shape == ShapeCode::S21).count(),
            1
        );
        assert_eq!(
            all.iter().filter(|g| g.bar.shape == ShapeCode::S11).count(),
            2
        );
        // 0.25 × 4 m (both short spans are 4 m) each way from the beam's axis
        let p = &shared.bar.points;
        let (x0, x1) = (p[1][0].min(p[2][0]), p[1][0].max(p[2][0]));
        assert!((x0 - 3.0).abs() < 1e-9 && (x1 - 5.0).abs() < 1e-9, "{p:?}");
        // a project setting changes the reach
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "set_detailing_settings",
             "concrete": {"slab_top_bars": {"rule": "fixed", "length": 1.5}}}
        ]))
        .unwrap();
        s.execute(&cmds, &ExecContext::local_human(core_bim::Origin::Cli, "t"))
            .unwrap();
        let (_, shared) = shared_of(s.model());
        let p = &shared.bar.points;
        assert!(((p[1][0] - p[2][0]).abs() - 3.0).abs() < 1e-9, "{p:?}");
    }

    /// RFC 0011 §6.2: ties protect the bars within 20 ϕt of a corner (NBR 6118 18.2.4); the
    /// middle bars of a wide face get a supplementary tie at every tie.
    #[test]
    fn wide_columns_get_supplementary_ties() {
        let s = session(serde_json::json!([
            member("column", "P1", [0.0, 0.0, 0.0], [0.0, 0.0, 3.0], 0.60, 0.25),
            {"op": "set_extension", "element": "P1", "key": "concrete.column_reinforcement",
             "value": {"bars": {"count": 6, "diameter": 0.016}, "tie_diameter": 0.005,
                       "tie_spacing": 0.19, "cover": 0.03}}
        ]));
        let m = s.model();
        let eb = element_bars(m, named(m, "P1"));
        let ties = eb.groups.iter().find(|g| g.role == "ties").unwrap();
        let cross = eb.groups.iter().find(|g| g.role == "cross ties").unwrap();
        // the middle bar of each long face stands 25 cm from the corners, more than 10 cm
        assert_eq!(cross.count(), ties.count());
        assert!(
            cross
                .bar
                .hooks
                .iter()
                .all(|h| h.is_some_and(|h| h.kind == HookKind::Deg135))
        );
    }

    /// RFC 0011 §7.2: a 9 × 4 m slab with Q 138 at the bottom gets sheets of 6.00 × 2.45 m in
    /// two rows of two, lapped end to end by the NBR 6118 9.5.2.4 length and side by side by one
    /// wire spacing plus 50 mm; the last of each row and the second row are cut; every wire
    /// stays within the cover.
    #[test]
    fn slab_mesh_is_laid_in_lapped_sheets() {
        let s = session(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            {"op": "create_slab", "level": "L1", "outline": [[0, 0], [9, 0], [9, 4], [0, 4]],
             "thickness": 0.12, "material": "C30", "name": "L1"},
            {"op": "set_extension", "element": "L1", "key": "concrete.slab_reinforcement",
             "value": {"bottom_x": {"mesh": "Q 138"}, "bottom_y": {"mesh": "Q 138"},
                       "cover": 0.025}}
        ]));
        let m = s.model();
        let eb = element_bars(m, named(m, "L1"));
        assert!(eb.groups.is_empty(), "{:?}", eb.groups);
        assert_eq!(eb.sheets.len(), 4);
        assert_eq!(eb.sheets.iter().filter(|s| s.cut).count(), 3);
        assert!(
            eb.sheets
                .iter()
                .all(|s| s.role == "bottom mesh" && s.grade == "CA-60")
        );
        // ϕ4.2 CA-60 (indented, η1 = 1.4) in C30, every wire lapped: α0t = 2
        let g = concrete_domain::rebar::grade("CA-60").unwrap();
        let lap = anchorage::lap(BarCode::Nbr6118, g, 30e6, 0.0042, Bond::Good, 1.0, false);
        let end = ceil_cm(lap.length.max(0.2));
        let used = eb.laps.iter().find(|l| l.role == "bottom mesh").unwrap();
        assert!((used.length - end).abs() < 1e-9, "{} {end}", used.length);
        assert_eq!(used.clause, "9.5.2.4");
        // the long wires of the two sheets of a row overlap by the lap
        let xs = |s: &MeshSheet| {
            s.wires.iter().fold((f64::MAX, f64::MIN), |(a, b), w| {
                (a.min(w.from[0]).min(w.to[0]), b.max(w.from[0]).max(w.to[0]))
            })
        };
        let (first, second) = (xs(&eb.sheets[0]), xs(&eb.sheets[2]));
        assert!(
            (first.1 - second.0 - end).abs() < 1e-9,
            "{first:?} {second:?}"
        );
        // the rows overlap by 100 + 50 mm
        assert!((eb.sheets[0].width - 2.45).abs() < 1e-9);
        assert!((eb.sheets[1].width - (3.95 - (2.45 - 0.15))).abs() < 1e-9);
        for w in eb.sheets.iter().flat_map(|s| &s.wires) {
            for p in [w.from, w.to] {
                assert!(p[0] >= 0.025 - 1e-9 && p[0] <= 8.975 + 1e-9, "{p:?}");
                assert!(p[1] >= 0.025 - 1e-9 && p[1] <= 3.975 + 1e-9, "{p:?}");
                // on the soffit's cover, the cross wires on the long ones
                assert!(p[2] > 2.88 + 0.025 && p[2] < 2.88 + 0.025 + 0.0085, "{p:?}");
            }
        }
        // the sheets cover the slab less its cover, laps included: (6 + 3.5) × (2.45 + 1.65)
        let area: f64 = eb.sheets.iter().map(|s| s.area).sum();
        let total = (6.0 + (8.95 - (6.0 - end))) * (2.45 + (3.95 - 2.30));
        assert!((area - total).abs() < 1e-6, "{area} {total}");
        let q138 = concrete_domain::mesh::find("Q 138").unwrap().1;
        let mass: f64 = eb.sheets.iter().map(|s| s.mass).sum();
        assert!((mass - area * q138.mass_per_m2()).abs() < 1e-6);
        // and the bill of materials lists them
        let bom = crate::bom::material_list(m);
        assert_eq!(bom.meshes.len(), 1);
        assert_eq!((bom.meshes[0].sheets, bom.meshes[0].cut), (4, 3));
        assert!((bom.totals.rebar_kg - mass).abs() < 1e-6);
    }

    /// RFC 0011 §7.2: a mesh wall has a sheet on each face, its long wires up the wall; a face
    /// cannot mix a mesh with bars, and beams take no mesh.
    #[test]
    fn wall_mesh_on_both_faces() {
        let s = session(serde_json::json!([
            member("wall", "W1", [0.0, 0.0, 0.0], [0.0, 0.0, 3.0], 0.20, 2.0),
            {"op": "set_extension", "element": "W1", "key": "concrete.wall_reinforcement",
             "value": {"vertical": {"mesh": "Q 196"}, "horizontal": {"mesh": "Q 196"},
                       "cover": 0.025}}
        ]));
        let m = s.model();
        let eb = element_bars(m, named(m, "W1"));
        assert!(eb.groups.is_empty());
        assert_eq!(eb.sheets.len(), 2);
        let faces: Vec<f64> = eb.sheets.iter().map(|s| s.wires[0].from[0]).collect();
        assert!(faces[0] < 0.0 && faces[1] > 0.0 && (faces[0] + faces[1]).abs() < 1e-9);
        // up the wall, from the cover to the top less the cover
        assert!((eb.sheets[0].length - (3.0 - 0.05)).abs() < 1e-9);
        let mut s = s;
        let h = ExecContext::local_human(core_bim::Origin::Cli, "t");
        for (key, value) in [
            (
                "concrete.wall_reinforcement",
                serde_json::json!({"vertical": {"mesh": "Q 196"},
                                   "horizontal": {"diameter": 0.008, "spacing": 0.2}}),
            ),
            (
                "concrete.slab_reinforcement",
                serde_json::json!({"bottom_x": {"mesh": "Q 196"}, "bottom_y": {"mesh": "Q 138"},
                                   "cover": 0.025}),
            ),
            (
                "concrete.wall_reinforcement",
                serde_json::json!({"vertical": {"mesh": "Q 1"}, "horizontal": {"mesh": "Q 1"}}),
            ),
            (
                "concrete.reinforcement",
                serde_json::json!({"bottom": {"mesh": "Q 196"}}),
            ),
        ] {
            let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
                {"op": "set_extension", "element": "W1", "key": key, "value": value}
            ]))
            .unwrap();
            assert!(s.execute(&cmds, &h).is_err(), "{key} {value}");
        }
    }
}
