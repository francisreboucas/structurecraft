//! Design checks of steel connections, shared by the steel codes: each code supplies its
//! resistance expressions through [`Family`], and the geometry, forces and calculation records are
//! common. Forces come from the supported member at the connection's end (governing ULS
//! combination). Covered: shear tabs (fin plates) with the bolt group eccentricity, end plates
//! (header plates) in shear, and base plates under compression and shear.

use analysis_engine::MemberResult;
use core_bim::{Element, ElementKind, LimitState};
use design_codes::{CheckContext, CheckResult, CheckStep as S};
use i18n::Quantity;

use crate::connection::{
    AnchorShape, BoltGroup, ConnectionSpec, ConnectionTemplate, MemberEnd, Weld, bolt_fub,
    default_lever, embedment as embedment_of, end_clearance,
};
use crate::cuts::CopeSize;
use crate::fasteners::BoltCondition;
use crate::holes::{HoleType, SlotDirection};
use crate::material;
use crate::shape::IShape;

/// The design code whose resistance expressions are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    Nbr8800,
    Aisc360,
    Ec3,
    Is800,
}

/// The resistance factors of yielding (`g0`: γa1, γM0, γm0) and of members (`g1`: γa1, γM1,
/// γm0) of a code, from its parameters (RFC 0014): the values its member checks use.
#[derive(Debug, Clone, Copy)]
pub struct Gammas {
    pub g0: f64,
    pub g1: f64,
}

impl Gammas {
    pub fn of(family: Family, params: &design_codes::Params) -> Gammas {
        match family {
            Family::Nbr8800 => {
                let g = params.get(&crate::nbr8800::GAMMA_A1);
                Gammas { g0: g, g1: g }
            }
            Family::Ec3 => Gammas {
                g0: params.get(&crate::ec3::GAMMA_M0),
                g1: params.get(&crate::ec3::GAMMA_M1),
            },
            Family::Is800 => {
                let g = params.get(&crate::is800::GAMMA_M0);
                Gammas { g0: g, g1: g }
            }
            Family::Aisc360 => Gammas { g0: 1.0, g1: 1.0 },
        }
    }
}

/// Default concrete strength under base plates (Pa).
const DEFAULT_FC: f64 = 25e6;

impl Family {
    /// The plate thickness series of the code's region (RFC 0003).
    pub fn plate_series(self) -> &'static str {
        match self {
            Family::Nbr8800 => "br",
            Family::Aisc360 => "us",
            Family::Ec3 => "eu",
            Family::Is800 => "in",
        }
    }

    /// Whose hole table the code uses (RFC 0010).
    pub fn hole_code(self) -> crate::holes::HoleCode {
        use crate::holes::HoleCode;
        match self {
            Family::Nbr8800 => HoleCode::named("nbr8800"),
            Family::Aisc360 => HoleCode::named("aisc360"),
            Family::Ec3 | Family::Is800 => HoleCode::named("en1090"),
        }
    }

    /// Standard hole diameter for a bolt of diameter `d`.
    fn hole(self, d: f64) -> f64 {
        crate::holes::size(self.hole_code(), d, &crate::holes::HoleType::Standard).width
    }

    /// Design shear resistance of one bolt, one shear plane: through the threads unless the
    /// bolt's condition is X (threads excluded, RFC 0010 §10).
    fn bolt_shear(
        self,
        b: &crate::connection::BoltSpec,
        fub: f64,
    ) -> (f64, &'static str, &'static str) {
        let d = b.diameter;
        let ab = std::f64::consts::PI * d * d / 4.0;
        let x = b.condition == crate::fasteners::BoltCondition::X;
        match (self, x) {
            (Family::Nbr8800, false) => (0.4 * ab * fub / 1.35, "6.3.3.2", "0.4·Ab·fub/γa2"),
            (Family::Nbr8800, true) => (
                0.5 * ab * fub / 1.35,
                "6.3.3.2",
                "0.5·Ab·fub/γa2 (threads excluded)",
            ),
            (Family::Aisc360, false) => (
                0.75 * 0.45 * fub * ab,
                "J3.6",
                "φ·Fnv·Ab, Fnv = 0.450·Fu, φ = 0.75",
            ),
            (Family::Aisc360, true) => (
                0.75 * 0.563 * fub * ab,
                "J3.6",
                "φ·Fnv·Ab, Fnv = 0.563·Fu (X), φ = 0.75",
            ),
            (Family::Ec3, false) => {
                let av = if fub >= 1000e6 { 0.5 } else { 0.6 };
                (
                    av * fub * 0.78 * ab / 1.25,
                    "EN 1993-1-8 Table 3.4",
                    "αv·fub·As/γM2, As ≈ 0.78·A",
                )
            }
            (Family::Ec3, true) => (
                0.6 * fub * ab / 1.25,
                "EN 1993-1-8 Table 3.4",
                "αv·fub·A/γM2, αv = 0.6 (shank in the shear plane)",
            ),
            (Family::Is800, false) => (
                fub / 3f64.sqrt() * 0.78 * ab / 1.25,
                "10.3.3",
                "fub/√3·Anb/γmb, Anb ≈ 0.78·Asb",
            ),
            (Family::Is800, true) => (
                fub / 3f64.sqrt() * ab / 1.25,
                "10.3.3",
                "fub/√3·Asb/γmb (shank in the shear plane)",
            ),
        }
    }

    /// Design tension resistance of one bolt or anchor rod.
    fn bolt_tension(self, d: f64, fub: f64) -> (f64, &'static str, &'static str) {
        let ab = std::f64::consts::PI * d * d / 4.0;
        match self {
            Family::Nbr8800 => (0.75 * ab * fub / 1.35, "6.3.3.1", "0.75·Ab·fub/γa2"),
            Family::Aisc360 => (
                0.75 * 0.75 * fub * ab,
                "J3.6",
                "φ·Fnt·Ab, Fnt = 0.75·Fu, φ = 0.75",
            ),
            Family::Ec3 => (
                0.9 * fub * 0.78 * ab / 1.25,
                "EN 1993-1-8 Table 3.4",
                "k2·fub·As/γM2, k2 = 0.9, As ≈ 0.78·A",
            ),
            Family::Is800 => (
                0.9 * fub * 0.78 * ab / 1.25,
                "10.3.5",
                "0.90·fub·An/γmb, An ≈ 0.78·Asb",
            ),
        }
    }

    /// Combined shear and tension on one bolt: the interaction value (≤ 1).
    fn bolt_interaction(
        self,
        fv: f64,
        fv_rd: f64,
        ft: f64,
        ft_rd: f64,
    ) -> (f64, &'static str, &'static str) {
        let (v, t) = (fv / fv_rd, ft / ft_rd);
        match self {
            Family::Nbr8800 => (v * v + t * t, "6.3.3.4", "(Ft/Ft,Rd)² + (Fv/Fv,Rd)²"),
            Family::Aisc360 => (
                v * v + t * t,
                "J3.7 (Commentary, elliptical)",
                "(ft/φFnt)² + (fv/φFnv)²",
            ),
            Family::Ec3 => (
                v + t / 1.4,
                "EN 1993-1-8 Table 3.4",
                "Fv/Fv,Rd + Ft/(1.4·Ft,Rd)",
            ),
            Family::Is800 => (v * v + t * t, "10.3.6", "(V/Vd)² + (T/Td)²"),
        }
    }

    /// Design bearing resistance of one bolt in a standard hole on a ply of thickness `t` and
    /// strength `fu`, with end distance `e1` and pitch `p1` in the force direction (`None` when
    /// not applicable) and edge distance `e2` across it (`None`: far from edges).
    #[allow(clippy::too_many_arguments)]
    fn bearing(
        self,
        d: f64,
        t: f64,
        fu: f64,
        fub: f64,
        e1: Option<f64>,
        p1: Option<f64>,
        e2: Option<f64>,
    ) -> (f64, &'static str, &'static str) {
        self.bearing_in(&BoltHoles::standard(self, d), d, t, fu, fub, e1, p1, e2)
    }

    /// The bearing resistance of [`Family::bearing`] in holes `h` (RFC 0010 §10): distances
    /// measured to the hole's edge along the slot, and the codes' reductions for oversized and
    /// slotted holes.
    #[allow(clippy::too_many_arguments)]
    fn bearing_in(
        self,
        h: &BoltHoles,
        d: f64,
        t: f64,
        fu: f64,
        fub: f64,
        e1: Option<f64>,
        p1: Option<f64>,
        e2: Option<f64>,
    ) -> (f64, &'static str, &'static str) {
        let d0 = h.d0;
        // clear distance of the critical bolt, to the hole's edge in the force direction
        let lc = [e1.map(|e| e - h.along / 2.0), p1.map(|p| p - h.along)]
            .into_iter()
            .flatten()
            .fold(f64::INFINITY, f64::min);
        // the distances the round-hole formulas take, less the slot's extra length
        let (e1, p1, e2) = (
            e1.map(|e| e - (h.along - d0) / 2.0),
            p1.map(|p| p - (h.along - d0)),
            e2.map(|e| e - (h.across - d0) / 2.0),
        );
        let long_across = h.is_long() && h.across > h.along + 1e-9;
        match self {
            Family::Nbr8800 if long_across => (
                (1.0 * lc * t * fu).min(2.0 * d * t * fu) / 1.35,
                "6.3.3.3",
                "min(1.0·lf·t·fu; 2.0·db·t·fu)/γa2 (long slot ⊥ force)",
            ),
            Family::Nbr8800 => (
                (1.2 * lc * t * fu).min(2.4 * d * t * fu) / 1.35,
                "6.3.3.3",
                "min(1.2·lf·t·fu; 2.4·db·t·fu)/γa2",
            ),
            Family::Aisc360 if long_across => (
                0.75 * (1.0 * lc * t * fu).min(2.0 * d * t * fu),
                "J3.10(c)",
                "φ·min(1.0·lc·t·Fu; 2.0·d·t·Fu), φ = 0.75 (long slot ⊥ force)",
            ),
            Family::Aisc360 => (
                0.75 * (1.2 * lc * t * fu).min(2.4 * d * t * fu),
                "J3.10",
                "φ·min(1.2·lc·t·Fu; 2.4·d·t·Fu), φ = 0.75",
            ),
            Family::Ec3 => {
                let ad = [
                    e1.map(|e| e / (3.0 * d0)),
                    p1.map(|p| p / (3.0 * d0) - 0.25),
                ]
                .into_iter()
                .flatten()
                .fold(1.0, f64::min);
                let ab = ad.min(fub / fu).min(1.0);
                let k1 = e2.map_or(2.5, |e| (2.8 * e / d0 - 1.7).min(2.5));
                // EN 1993-1-8 Table 3.4, note 3
                let (r, f) = if h.kind == HoleType::Oversized {
                    (0.8, "0.8·k1·αb·fu·d·t/γM2 (oversized)")
                } else if h.across > h.along + 1e-9 {
                    (0.6, "0.6·k1·αb·fu·d·t/γM2 (slot ⊥ force)")
                } else {
                    (1.0, "k1·αb·fu·d·t/γM2")
                };
                (r * k1 * ab * fu * d * t / 1.25, "EN 1993-1-8 Table 3.4", f)
            }
            Family::Is800 => {
                let kb = [
                    e1.map(|e| e / (3.0 * d0)),
                    p1.map(|p| p / (3.0 * d0) - 0.25),
                ]
                .into_iter()
                .flatten()
                .fold(1.0, f64::min)
                .min(fub / fu);
                let (r, f) = match h.kind {
                    HoleType::Standard => (1.0, "2.5·kb·d·t·fu/γmb"),
                    HoleType::LongSlot { .. } => (0.5, "0.5·2.5·kb·d·t·fu/γmb (long slot)"),
                    _ => (0.7, "0.7·2.5·kb·d·t·fu/γmb (oversized or short slot)"),
                };
                (r * 2.5 * kb * d * t * fu / 1.25, "10.3.4", f)
            }
        }
        .clamp_resistance()
    }

    /// The holes of bolt group `g` as the checks see them, the force across the member's axis
    /// (`along_member_is_parallel` when a slot along the member runs with the force, as in an
    /// end plate, whose bolts run along the member).
    fn holes(self, g: &BoltGroup, along_member_is_parallel: bool) -> BoltHoles {
        let kind = g.hole_type();
        let h = crate::holes::size(self.hole_code(), g.bolt.diameter, &kind);
        let parallel = match kind {
            HoleType::ShortSlot { direction } | HoleType::LongSlot { direction } => {
                (direction == SlotDirection::Along) == along_member_is_parallel
            }
            _ => false,
        };
        let (along, across) = if parallel {
            (h.length, h.width)
        } else {
            (h.width, h.length)
        };
        BoltHoles {
            d0: h.width,
            along,
            across,
            kind,
        }
    }

    /// Design block shear resistance of a plate or web: shear areas `agv`, `anv` and tension
    /// areas `agt`, `ant`, `ubs` the tension stress factor (1 for one bolt line, 0.5 for more).
    #[allow(clippy::too_many_arguments)]
    fn block_shear(
        self,
        g: Gammas,
        agv: f64,
        anv: f64,
        agt: f64,
        ant: f64,
        fy: f64,
        fu: f64,
        ubs: f64,
    ) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (
                (0.6 * fu * anv + ubs * fu * ant).min(0.6 * fy * agv + ubs * fu * ant) / 1.35,
                "6.5.6",
                "min(0.60·fu·Anv + Cts·fu·Ant; 0.60·fy·Agv + Cts·fu·Ant)/γa2",
            ),
            Family::Aisc360 => (
                0.75 * (0.6 * fu * anv + ubs * fu * ant).min(0.6 * fy * agv + ubs * fu * ant),
                "J4.3",
                "φ·min(0.6·Fu·Anv + Ubs·Fu·Ant; 0.6·Fy·Agv + Ubs·Fu·Ant), φ = 0.75",
            ),
            Family::Ec3 => (
                ubs * fu * ant / 1.25 + fy * anv / (3f64.sqrt() * g.g0),
                "EN 1993-1-8 3.10.2",
                "Veff = k·fu·Ant/γM2 + fy·Anv/(√3·γM0)",
            ),
            Family::Is800 => (
                (agv * fy / (3f64.sqrt() * g.g0) + 0.9 * ant * fu / 1.25)
                    .min(0.9 * anv * fu / (3f64.sqrt() * 1.25) + agt * fy / g.g0),
                "6.4.1",
                "min(Avg·fy/(√3·γm0) + 0.9·Atn·fu/γm1; 0.9·Avn·fu/(√3·γm1) + Atg·fy/γm0)",
            ),
        }
        .clamp_resistance()
    }

    /// Design flexural resistance `Mn/γ` (φ·Mn) for a nominal moment `mn`.
    fn flexure(self, g: Gammas, mn: f64) -> (f64, &'static str) {
        match self {
            Family::Nbr8800 => (mn / g.g1, "Mn/γa1"),
            Family::Aisc360 => (0.9 * mn, "φ·Mn, φ = 0.90"),
            Family::Ec3 => (mn / g.g1, "Mn/γM1"),
            Family::Is800 => (mn / g.g1, "Mn/γm0"),
        }
    }

    /// The code of a code id ("nbr8800:2008", "aisc360:2022", "en1993-1-1:2005",
    /// "is800:2007").
    pub fn of_code(id: &str) -> Option<Family> {
        let name = id.split(':').next()?;
        match name {
            "nbr8800" => Some(Family::Nbr8800),
            "aisc360" => Some(Family::Aisc360),
            n if n.starts_with("en1993") => Some(Family::Ec3),
            "is800" => Some(Family::Is800),
            _ => None,
        }
    }

    /// Gross section shear yielding of a plate of area `ag`.
    fn shear_yield(self, g: Gammas, ag: f64, fy: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (0.6 * ag * fy / g.g0, "6.5.5", "0.6·Ag·fy/γa1"),
            Family::Aisc360 => (0.6 * fy * ag, "J4.2(a)", "φ·0.6·Fy·Agv, φ = 1.00"),
            Family::Ec3 => (ag * fy / (3f64.sqrt() * g.g0), "6.2.6", "Av·fy/(√3·γM0)"),
            Family::Is800 => (ag * fy / (3f64.sqrt() * g.g0), "8.4", "Av·fy/(√3·γm0)"),
        }
    }

    /// Net section shear rupture of a plate of net area `anv`.
    fn shear_rupture(self, anv: f64, fu: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (0.6 * anv * fu / 1.35, "6.5.5", "0.6·Anv·fu/γa2"),
            Family::Aisc360 => (0.75 * 0.6 * fu * anv, "J4.2(b)", "φ·0.6·Fu·Anv, φ = 0.75"),
            Family::Ec3 => (
                anv * fu / (3f64.sqrt() * 1.25),
                "EN 1993-1-8 3.10.2",
                "Anv·fu/(√3·γM2)",
            ),
            Family::Is800 => (
                0.9 * anv * fu / (3f64.sqrt() * 1.25),
                "6.4 / 10.5",
                "0.9·Anv·fu/(√3·γm1)",
            ),
        }
    }

    /// Design resistance of fillet welds with total effective area `aw` (throat × length).
    fn fillet(self, aw: f64, fy: f64, fu: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (
                0.6 * aw * 485e6 / 1.35,
                "6.2.5",
                "0.6·Aw·fw/γw2, fw = 485 MPa (E70XX)",
            ),
            Family::Aisc360 => (
                0.75 * 0.6 * 482e6 * aw,
                "J2.4",
                "φ·0.60·FEXX·Awe, FEXX = 482 MPa, φ = 0.75",
            ),
            Family::Ec3 => {
                let bw = if fy <= 235e6 {
                    0.8
                } else if fy <= 275e6 {
                    0.85
                } else {
                    0.9
                };
                (
                    fu / (3f64.sqrt() * bw * 1.25) * aw,
                    "EN 1993-1-8 4.5.3.3",
                    "fu/(√3·βw·γM2)·a·L",
                )
            }
            Family::Is800 => (fu / (3f64.sqrt() * 1.25) * aw, "10.5.7", "fu/(√3·γmw)·a·L"),
        }
    }

    /// Gross section tension yielding of a plate (or Whitmore section) of area `ag`.
    fn tension_yield(self, g: Gammas, ag: f64, fy: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (ag * fy / g.g0, "5.2.2", "Ag·fy/γa1"),
            Family::Aisc360 => (0.9 * fy * ag, "J4.1(a)", "φ·Fy·Ag, φ = 0.90"),
            Family::Ec3 => (ag * fy / g.g0, "6.2.3", "A·fy/γM0"),
            Family::Is800 => (ag * fy / g.g0, "6.2", "Ag·fy/γm0"),
        }
    }

    /// Net section tension rupture of a plate of net area `an` (bolted, Ae = An).
    fn tension_rupture(self, an: f64, fu: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (an * fu / 1.35, "5.2.2", "Ae·fu/γa2, Ae = An"),
            Family::Aisc360 => (0.75 * fu * an, "J4.1(b)", "φ·Fu·Ae, Ae = An, φ = 0.75"),
            Family::Ec3 => (0.9 * an * fu / 1.25, "6.2.3", "0.9·Anet·fu/γM2"),
            Family::Is800 => (0.9 * an * fu / 1.25, "6.3.1", "0.9·An·fu/γm1"),
        }
    }

    /// Plastic bending resistance of a rectangular strip with plastic modulus `z`.
    fn plate_bending(self, g: Gammas, z: f64, fy: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (z * fy / g.g0, "5.4.2.2", "Z·fy/γa1"),
            Family::Aisc360 => (0.9 * fy * z, "F11.1 / J10", "φ·Fy·Z, φ = 0.90"),
            Family::Ec3 => (z * fy / g.g0, "6.2.5", "Wpl·fy/γM0"),
            Family::Is800 => (z * fy / g.g0, "8.2.1.2", "Zp·fy/γm0"),
        }
    }

    /// Design pullout strength of one cast-in anchor rod with a hook or a head, in cracked
    /// concrete (ψc,P = 1.0). The codes of the four regions defer anchorage in concrete to
    /// their own concrete standards; ACI 318-19 Chapter 17 is used for all of them and said so.
    fn anchor_pullout(
        self,
        shape: AnchorShape,
        d: f64,
        fc: f64,
    ) -> Option<(f64, &'static str, &'static str)> {
        let phi = 0.70;
        match shape {
            AnchorShape::Straight => None,
            // eh = 4.5·da, the largest hook ACI lets count
            AnchorShape::JHook | AnchorShape::LHook => Some((
                phi * 0.9 * fc * 4.5 * d * d,
                "ACI 318-19 17.6.3.2.2(b)",
                "φ·0.9·f'c·eh·da, eh = 4.5·da, φ = 0.70",
            )),
            // a heavy hex nut: bearing area ≈ 1.5·Ab
            AnchorShape::Headed => Some((
                phi * 8.0 * 1.5 * std::f64::consts::PI * d * d / 4.0 * fc,
                "ACI 318-19 17.6.3.2.2(a)",
                "φ·8·Abrg·f'c, Abrg ≈ 1.5·Ab (heavy hex nut), φ = 0.70",
            )),
        }
    }

    /// Design bearing strength of the concrete under a base plate (A2 = A1, conservative).
    fn concrete_bearing(self, fc: f64) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (fc / (1.4 * 1.4), "6.6.1.4", "fck/(γc·γn), A2 = A1"),
            Family::Aisc360 => (0.65 * 0.85 * fc, "J8", "φc·0.85·f'c, A2 = A1, φc = 0.65"),
            Family::Ec3 => (
                2.0 / 3.0 * fc / 1.5,
                "EN 1993-1-8 6.2.5",
                "βj·α·fck/γc, βj = 2/3, α = 1",
            ),
            Family::Is800 => (0.6 * fc, "7.4.1", "0.6·fck"),
        }
    }

    /// Required base plate thickness for a uniform pressure `q` over cantilevers `a` ≥ `b`.
    fn plate_thickness(
        self,
        g: Gammas,
        q: f64,
        a: f64,
        b: f64,
        fy: f64,
    ) -> (f64, &'static str, &'static str) {
        match self {
            Family::Nbr8800 => (
                (2.0 * q * g.g0 / fy).sqrt() * a,
                "6.6 (cantilever)",
                "c·√(2·σ·γa1/fy)",
            ),
            Family::Aisc360 => (
                (2.0 * q / (0.9 * fy)).sqrt() * a,
                "DG1 3.1 / F11",
                "l·√(2·Pu/(φ·Fy·B·N)), φ = 0.90",
            ),
            Family::Ec3 => (
                (3.0 * q * g.g0 / fy).sqrt() * a,
                "EN 1993-1-8 6.2.5",
                "c·√(3·σ·γM0/fy)",
            ),
            Family::Is800 => (
                (2.5 * q * (a * a - 0.3 * b * b).max(0.0) * g.g0 / fy).sqrt(),
                "7.4.3.1",
                "√(2.5·w·(a² − 0.3·b²)·γm0/fy)",
            ),
        }
    }
}

/// A bolt group's holes as a check sees them (RFC 0010 §10): the round size `d0` and the
/// hole's size in the force's direction and across it (longer than `d0` along a slot).
#[derive(Debug, Clone, Copy)]
struct BoltHoles {
    d0: f64,
    along: f64,
    across: f64,
    kind: HoleType,
}

impl BoltHoles {
    fn standard(family: Family, d: f64) -> BoltHoles {
        let d0 = family.hole(d);
        BoltHoles {
            d0,
            along: d0,
            across: d0,
            kind: HoleType::Standard,
        }
    }

    fn is_long(&self) -> bool {
        matches!(self.kind, HoleType::LongSlot { .. })
    }

    /// Whether the slot runs with the force.
    fn parallel(&self) -> bool {
        self.along > self.across + 1e-9
    }
}

/// Oversized holes and slots running with the force call for slip-critical bolts (RFC 0010
/// §10; NBR 8800 6.3.6 and AISC 360 J3.2: in bearing, slots only across the force). EN 1993
/// and IS 800 reduce the bearing resistance instead, in [`Family::bearing_in`].
fn hole_rule(family: Family, h: &BoltHoles, g: &BoltGroup, push: &mut Push) {
    let cl = match family {
        Family::Nbr8800 => "6.3.6",
        Family::Aisc360 => "J3.2",
        Family::Ec3 | Family::Is800 => return,
    };
    let needs = match h.kind {
        HoleType::Standard => return,
        HoleType::Oversized => true,
        _ => h.parallel(),
    };
    if !needs {
        return;
    }
    let sc = g.bolt.condition == BoltCondition::Sc;
    push(
        "check.hole_type",
        cl,
        Quantity::Ratio,
        if sc { 0.0 } else { 1.0 },
        if sc { 1.0 } else { 0.0 },
        &["note.hole_slip_critical"],
        vec![S::number(
            "SC",
            "step.slip_critical",
            "1 = slip critical",
            if sc { 1.0 } else { 0.0 },
            0,
        )],
    );
}

/// Threads excluded from the shear planes (condition X, RFC 0010 §3.2 and §10): the length
/// of thread inside the grip of plies `grip` thick must stay within the ply under the nut,
/// `nut_ply` thick, the nearest shear plane being that ply's inner face.
fn threads_check(family: Family, g: &BoltGroup, grip: f64, nut_ply: f64, push: &mut Push) {
    if g.bolt.condition != BoltCondition::X {
        return;
    }
    let a = crate::fasteners::assembly(&g.bolt, grip);
    let under_head = if a.washers.head() {
        a.size.washer_t
    } else {
        0.0
    };
    let into = (grip + under_head - (a.length - a.size.thread)).max(0.0);
    let cl = match family {
        Family::Nbr8800 => "6.3.3.2",
        Family::Aisc360 => "J3.6",
        Family::Ec3 => "EN 1993-1-8 3.6.1",
        Family::Is800 => "10.3.3",
    };
    push(
        "check.bolt_threads_excluded",
        cl,
        Quantity::SectionLength,
        into,
        nut_ply,
        &["note.threads_excluded"],
        vec![
            S::q("Σt", "step.grip", "", grip, Quantity::SectionLength),
            S::q("L", "step.length", "", a.length, Quantity::SectionLength),
            S::q(
                "ℓt",
                "step.thread_in_grip",
                "Σt + washer − (L − thread)",
                into,
                Quantity::SectionLength,
            ),
            S::q("tn", "step.nut_ply", "", nut_ply, Quantity::SectionLength),
        ],
    );
}

/// The section left at a coped beam end (RFC 0010 §10): its height `h0` and elastic modulus
/// to the coped edge; `dct` and `dcb` the top and bottom cope depths.
fn coped_section(s: &IShape, dct: f64, dcb: f64) -> (f64, f64) {
    let h0 = s.d - dct - dcb;
    if dct > 0.0 && dcb > 0.0 {
        return (h0, s.tw * h0 * h0 / 6.0);
    }
    // a tee: the web down from the cut and the remaining flange
    let hw = (h0 - s.tf).max(0.0);
    let (af, aw) = (s.bf * s.tf, s.tw * hw);
    let yb = (af * s.tf / 2.0 + aw * (s.tf + hw / 2.0)) / (af + aw);
    let i = s.bf * s.tf.powi(3) / 12.0
        + af * (yb - s.tf / 2.0).powi(2)
        + s.tw * hw.powi(3) / 12.0
        + aw * (s.tf + hw / 2.0 - yb).powi(2);
    (h0, i / (h0 - yb))
}

/// Checks of a beam end coped to clear its support's flanges (RFC 0010 §10), after the AISC
/// Steel Construction Manual, Part 9, in every code (none of them has its own): local web
/// buckling and flexural yielding of the coped section under `V·c`, and block shear of the web
/// bolted to a shear tab or double angles, on the reduced section. `copes` are the top and
/// bottom copes the connection makes (from the geometry, `app_api::parts3d::copes`).
pub fn coped_beam(
    family: Family,
    code_id: &str,
    ctx: &CheckContext,
    conn: &Element,
    copes: (Option<CopeSize>, Option<CopeSize>),
) -> Vec<CheckResult> {
    let ((Some(_), _) | (_, Some(_))) = copes else {
        return vec![];
    };
    let ElementKind::Connection { params, .. } = &conn.kind else {
        return vec![];
    };
    let gam = Gammas::of(family, ctx.params);
    let Ok(spec) = ConnectionSpec::from_params(params) else {
        return vec![];
    };
    let (Some(s), Some(g), Some(axis)) = (
        IShape::from(&ctx.props.section),
        material::grade(&ctx.element.material.grade),
        ctx.element.axis(),
    ) else {
        return vec![];
    };
    let end = spec.end(axis.start.z, axis.end.z);
    let Some(r) = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls)
        .max_by(|a, b| end_forces(a, end).0.total_cmp(&end_forces(b, end).0))
    else {
        return vec![];
    };
    let v = end_forces(r, end).0;
    let comb = r.combination.as_str();
    let mut out = vec![];
    let mut push = |key: &str,
                    clause: &str,
                    q: Quantity,
                    demand: f64,
                    cap: f64,
                    notes: &[&str],
                    steps: Vec<S>| {
        out.push(
            ctx.result(code_id, clause, key, comb, q, demand, cap, notes)
                .with_steps(steps)
                .on(conn),
        );
    };
    let dct = copes.0.map_or(0.0, |c| c.depth);
    let dcb = copes.1.map_or(0.0, |c| c.depth);
    let c = copes
        .0
        .map_or(0.0, |c| c.length)
        .max(copes.1.map_or(0.0, |c| c.length));
    let (h0, snet) = coped_section(&s, dct, dcb);
    if h0 <= 0.0 || snet <= 0.0 {
        return out;
    }
    // a top cope buckles (the compressed edge); a bottom one alone only yields
    let fd = 3.5 - 7.5 * (dct / s.d);
    let fcr = if dct > 0.0 {
        (0.62 * std::f64::consts::PI * g.e * s.tw * s.tw * fd / (c * h0)).min(g.fy)
    } else {
        g.fy
    };
    let m = v * c;
    let (mrd, f) = family.flexure(gam, fcr * snet);
    push(
        "check.cope_flexure",
        "AISC Manual Part 9",
        Quantity::Moment,
        m,
        mrd,
        &["note.cope_reference", "note.cope_lever"],
        vec![
            S::q("V", "step.v_sd", "", v, Quantity::Force),
            S::q(
                "dc",
                "step.cope_depth",
                "",
                dct.max(dcb),
                Quantity::SectionLength,
            ),
            S::q("c", "step.cope_length", "", c, Quantity::SectionLength),
            S::q(
                "h0",
                "step.height",
                "d − dct − dcb",
                h0,
                Quantity::SectionLength,
            ),
            S::fixed("Snet", "step.w_el", "", snet, 1e6, "cm³", 1),
            S::number("fd", "step.fd", "3.5 − 7.5·dc/d", fd, 2),
            S::q(
                "Fcr",
                "step.fcr",
                "min(0.62·π·E·tw²·fd/(c·h0); Fy)",
                fcr,
                Quantity::Stress,
            ),
            S::q("M", "step.md", "V · c", m, Quantity::Moment),
            S::q("Mrd", "step.mrd", f, mrd, Quantity::Moment),
        ],
    );
    // block shear of the web, the bolts' shear path up to the cope
    let (bolts, lever) = match &spec.template {
        ConnectionTemplate::ShearTab { bolts, lever, .. } => (
            bolts,
            lever.unwrap_or_else(|| default_lever(bolts.bolt.diameter)),
        ),
        ConnectionTemplate::ClipAngle {
            bolts,
            lever,
            angle_leg,
            ..
        } => (bolts, lever.unwrap_or(0.6 * angle_leg)),
        _ => return out,
    };
    let h = family.holes(bolts, false);
    let rows = bolts.rows as f64;
    let span = (rows - 1.0) * bolts.pitch;
    // from the top (or bottom) bolt to the cut edge, and from the bolt line to the beam's end
    let dc = if dct > 0.0 { dct } else { dcb };
    let lev = s.d / 2.0 - dc - span / 2.0;
    let leh =
        lever - end_clearance(bolts.bolt.diameter) + (bolts.cols.max(1) - 1) as f64 * bolts.gauge;
    if lev <= 0.0 || leh <= 0.0 {
        return out;
    }
    let cols = bolts.cols.max(1) as f64;
    let agv = (lev + span) * s.tw;
    let anv = agv - (rows - 0.5) * h.along * s.tw;
    let agt = leh * s.tw;
    let ant = agt - (cols - 0.5) * h.across * s.tw;
    let ubs = if bolts.cols > 1 { 0.5 } else { 1.0 };
    let (rn, cl, f) = family.block_shear(gam, agv, anv, agt, ant, g.fy, g.fu, ubs);
    push(
        "check.cope_block_shear",
        cl,
        Quantity::Force,
        v,
        rn,
        &["note.cope_block_shear"],
        vec![
            S::q("V", "step.v_sd", "", v, Quantity::Force),
            S::q(
                "Lev",
                "step.end_distance",
                "d/2 − dc − (rows − 1)·p/2",
                lev,
                Quantity::SectionLength,
            ),
            S::q(
                "Leh",
                "step.edge_distance",
                "bolt line → beam end",
                leh,
                Quantity::SectionLength,
            ),
            S::q(
                "Agv",
                "step.area",
                "(Lev + (rows − 1)·p)·tw",
                agv,
                Quantity::Area,
            ),
            S::q(
                "Anv",
                "step.net_area",
                "Agv − (rows − 0.5)·d0·tw",
                anv,
                Quantity::Area,
            ),
            S::q(
                "Ant",
                "step.net_area",
                "(Leh − (cols − 0.5)·d0)·tw",
                ant,
                Quantity::Area,
            ),
            S::q("Rn", "step.vrd", f, rn, Quantity::Force),
        ],
    );
    out
}

trait ClampResistance {
    fn clamp_resistance(self) -> Self;
}

impl ClampResistance for (f64, &'static str, &'static str) {
    fn clamp_resistance(self) -> Self {
        (self.0.max(0.0), self.1, self.2)
    }
}

/// End forces of the supported member in one combination: (shear resultant, axial force with
/// compression positive).
fn end_forces(r: &MemberResult, end: MemberEnd) -> (f64, f64) {
    let st = match end {
        MemberEnd::Start => r.stations.first(),
        MemberEnd::End => r.stations.last(),
    };
    match st {
        Some(s) => (s.vy.hypot(s.vz), s.n),
        None => (r.v_max.abs(), r.n),
    }
}

/// Force on the most loaded bolt of a group under shear `v` with eccentricity `e` (elastic method).
fn critical_bolt(g: &BoltGroup, v: f64, e: f64) -> f64 {
    let n = (g.rows * g.cols) as f64;
    let mut ip = 0.0;
    let (mut xmax, mut ymax) = (0.0f64, 0.0f64);
    for i in 0..g.rows {
        for j in 0..g.cols {
            let y = (i as f64 - (g.rows - 1) as f64 / 2.0) * g.pitch;
            let x = (j as f64 - (g.cols - 1) as f64 / 2.0) * g.gauge;
            ip += x * x + y * y;
            xmax = xmax.max(x.abs());
            ymax = ymax.max(y.abs());
        }
    }
    if ip <= 0.0 {
        return v / n;
    }
    let m = v * e;
    let fx = m * ymax / ip;
    let fy = v / n + m * xmax / ip;
    fx.hypot(fy)
}

/// All checks of one connection element supported by `ctx.element`.
pub fn check(
    family: Family,
    code_id: &str,
    ctx: &CheckContext,
    conn: &Element,
) -> Vec<CheckResult> {
    let ElementKind::Connection { params, .. } = &conn.kind else {
        return vec![];
    };
    let gam = Gammas::of(family, ctx.params);
    let Ok(spec) = ConnectionSpec::from_params(params) else {
        return vec![];
    };
    // the plate's fy is the one of its thickness (thick plates have a lower one)
    let Some(plate) = material::grade(&conn.material.grade)
        .map(|g| g.at_thickness(spec.template.plate_thickness()))
    else {
        return vec![];
    };
    let Some(axis) = ctx.element.axis() else {
        return vec![];
    };
    let end = spec.end(axis.start.z, axis.end.z);
    // governing ULS combination for the connection: largest end shear, plus the compression of
    // a base or the pull or push on an anchor plate
    let pick = |r: &&&MemberResult| {
        let (v, n) = end_forces(r, end);
        match spec.template {
            // (the uplift of a base plate is looked up on its own below)
            ConnectionTemplate::BasePlate { .. } => n.max(0.0) + v,
            ConnectionTemplate::AnchorPlate { .. } => n.abs() + v,
            // braces and rods carry their axial force into the gusset or lug
            ConnectionTemplate::GussetPlate { .. } | ConnectionTemplate::RodEnd { .. } => n.abs(),
            // splices carry the moment
            ConnectionTemplate::BoltedSplice { .. } | ConnectionTemplate::WeldedSplice { .. } => {
                end_moment(r, end) + 0.1 * v
            }
            _ => v,
        }
    };
    let Some(r) = ctx
        .results
        .iter()
        .filter(|r| r.limit_state == LimitState::Uls)
        .max_by(|a, b| pick(a).total_cmp(&pick(b)))
    else {
        return vec![];
    };
    let (v, n) = end_forces(r, end);
    let comb = r.combination.as_str();
    let member_grade = material::grade(&ctx.element.material.grade);
    let shape = IShape::from(&ctx.props.section);
    let mut out = vec![];
    // results in another combination than the governing one (the uplift of a base plate)
    let mut extra: Vec<CheckResult> = vec![];
    let mut push = |key: &str,
                    clause: &str,
                    q: Quantity,
                    demand: f64,
                    cap: f64,
                    notes: &[&str],
                    steps: Vec<S>| {
        out.push(
            ctx.result(code_id, clause, key, comb, q, demand, cap, notes)
                .with_steps(steps)
                .on(conn),
        );
    };
    match &spec.template {
        ConnectionTemplate::ShearTab {
            plate_thickness: t,
            plate_height: hp,
            bolts,
            weld,
            lever,
            edge,
        } => {
            let d = bolts.bolt.diameter;
            let holes = family.holes(bolts, false);
            let d0 = holes.along;
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let e = lever.unwrap_or_else(|| default_lever(d));
            let nb = bolts.rows * bolts.cols;
            let e1 = (hp - (bolts.rows - 1) as f64 * bolts.pitch) / 2.0;
            let e2 = edge.unwrap_or(1.5 * d0);
            let p1 = (bolts.rows > 1).then_some(bolts.pitch);
            let fb = critical_bolt(bolts, v, e);
            let mut lever_notes = vec!["note.bolt_group_elastic"];
            if lever.is_none() {
                lever_notes.push("note.lever_default");
            }
            let common = vec![
                S::q("V", "step.v_sd", "", v, Quantity::Force),
                S::number("n", "step.bolt_count", "rows × columns", nb as f64, 0),
                S::q(
                    "e",
                    "step.lever",
                    "support face → bolt line",
                    e,
                    Quantity::SectionLength,
                ),
                S::q(
                    "Fb",
                    "step.bolt_force",
                    "√((M·ymax/Ip)² + (V/n + M·xmax/Ip)²), M = V·e",
                    fb,
                    Quantity::Force,
                ),
            ];
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            let mut st = common.clone();
            st.push(S::q("Fv,Rd", "step.bolt_shear_rd", f, fv, Quantity::Force));
            push(
                "check.bolt_shear",
                cl,
                Quantity::Force,
                fb,
                fv,
                &lever_notes,
                st,
            );

            let (fbp, cl, f) =
                family.bearing_in(&holes, d, *t, plate.fu, fub, Some(e1), p1, Some(e2));
            let mut st = common.clone();
            st.extend([
                S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                S::q(
                    "e1",
                    "step.end_distance",
                    "(hp − (rows − 1)·p)/2",
                    e1,
                    Quantity::SectionLength,
                ),
                S::q(
                    "e2",
                    "step.edge_distance",
                    if edge.is_some() { "" } else { "1.5·d0" },
                    e2,
                    Quantity::SectionLength,
                ),
                S::q("Fb,Rd", "step.bearing_rd", f, fbp, Quantity::Force),
            ]);
            push(
                "check.bolt_bearing_plate",
                cl,
                Quantity::Force,
                fb,
                fbp,
                &lever_notes,
                st,
            );

            if let (Some(s), Some(g)) = (&shape, &member_grade) {
                let (fbw, cl, f) = family.bearing_in(&holes, d, s.tw, g.fu, fub, None, p1, None);
                let mut st = common.clone();
                st.extend([
                    S::q(
                        "tw",
                        "step.web_thickness",
                        "",
                        s.tw,
                        Quantity::SectionLength,
                    ),
                    S::q("Fb,Rd", "step.bearing_rd", f, fbw, Quantity::Force),
                ]);
                push(
                    "check.bolt_bearing_web",
                    cl,
                    Quantity::Force,
                    fb,
                    fbw,
                    &["note.web_far_from_edges"],
                    st,
                );
                // one shear plane, between the plate and the web; the nut on the web unless
                // the bolts go in from the web's side
                let nut_ply = if bolts.head == Some(crate::fasteners::BoltSide::Second) {
                    *t
                } else {
                    s.tw
                };
                threads_check(family, bolts, t + s.tw, nut_ply, &mut push);
            }
            hole_rule(family, &holes, bolts, &mut push);

            let ag = hp * t;
            let (vy, cl, f) = family.shear_yield(gam, ag, plate.fy);
            push(
                "check.plate_shear_yield",
                cl,
                Quantity::Force,
                v,
                vy,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q("Ag", "step.area", "hp · t", ag, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vy, Quantity::Force),
                ],
            );
            let anv = (hp - bolts.rows as f64 * d0) * t;
            let (vu, cl, f) = family.shear_rupture(anv, plate.fu);
            push(
                "check.plate_shear_rupture",
                cl,
                Quantity::Force,
                v,
                vu,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "Anv",
                        "step.net_area",
                        "(hp − rows·d0)·t",
                        anv,
                        Quantity::Area,
                    ),
                    S::q("Vu,Rd", "step.vrd", f, vu, Quantity::Force),
                ],
            );
            weld_check(family, weld, v, &plate, &mut push);
        }
        ConnectionTemplate::EndPlate {
            plate_thickness: t,
            bolts,
            weld,
            edge,
        } => {
            let d = bolts.bolt.diameter;
            // the bolts run along the member: a slot along it runs up the plate, with the shear
            let holes = family.holes(bolts, true);
            let d0 = holes.d0;
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let nb = (bolts.rows * bolts.cols) as f64;
            let e1 = edge.unwrap_or(1.5 * d0);
            hole_rule(family, &holes, bolts, &mut push);
            let p1 = (bolts.rows > 1).then_some(bolts.pitch);
            let fb = v / nb;
            let hp = (bolts.rows - 1) as f64 * bolts.pitch + 2.0 * e1;
            let released = matches!(
                &ctx.element.kind,
                ElementKind::Member { releases, .. }
                    if if end == MemberEnd::Start { releases.start.major } else { releases.end.major }
            );
            let notes: Vec<&str> = if released {
                vec![]
            } else {
                vec!["note.end_plate_shear_only"]
            };
            let common = vec![
                S::q("V", "step.v_sd", "", v, Quantity::Force),
                S::number("n", "step.bolt_count", "rows × columns", nb, 0),
                S::q("Fb", "step.bolt_force", "V / n", fb, Quantity::Force),
            ];
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            let mut st = common.clone();
            st.push(S::q("Fv,Rd", "step.bolt_shear_rd", f, fv, Quantity::Force));
            push("check.bolt_shear", cl, Quantity::Force, fb, fv, &notes, st);
            let (fbp, cl, f) = family.bearing_in(&holes, d, *t, plate.fu, fub, Some(e1), p1, None);
            let mut st = common;
            st.extend([
                S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                S::q(
                    "e1",
                    "step.end_distance",
                    if edge.is_some() { "" } else { "1.5·d0" },
                    e1,
                    Quantity::SectionLength,
                ),
                S::q("Fb,Rd", "step.bearing_rd", f, fbp, Quantity::Force),
            ]);
            push(
                "check.bolt_bearing_plate",
                cl,
                Quantity::Force,
                fb,
                fbp,
                &notes,
                st,
            );
            // two shear planes, one along each bolt line
            let planes = bolts.cols.clamp(1, 2) as f64;
            let ag = planes * hp * t;
            let (vy, cl, f) = family.shear_yield(gam, ag, plate.fy);
            push(
                "check.plate_shear_yield",
                cl,
                Quantity::Force,
                v,
                vy,
                &notes,
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "hp",
                        "step.plate_height",
                        "(rows − 1)·p + 2·e1",
                        hp,
                        Quantity::SectionLength,
                    ),
                    S::q("Ag", "step.area", "planes · hp · t", ag, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vy, Quantity::Force),
                ],
            );
            let anv = planes * (hp - bolts.rows as f64 * d0) * t;
            let (vu, cl, f) = family.shear_rupture(anv, plate.fu);
            push(
                "check.plate_shear_rupture",
                cl,
                Quantity::Force,
                v,
                vu,
                &notes,
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "Anv",
                        "step.net_area",
                        "planes · (hp − rows·d0)·t",
                        anv,
                        Quantity::Area,
                    ),
                    S::q("Vu,Rd", "step.vrd", f, vu, Quantity::Force),
                ],
            );
            weld_check(family, weld, v, &plate, &mut push);
        }
        ConnectionTemplate::BasePlate {
            plate_thickness: t,
            b,
            l,
            anchors,
            fc,
            anchor_shape,
            embedment,
            stiffeners,
        } => {
            let mut notes = vec!["note.base_plate_axial"];
            if fc.is_none() {
                notes.push("note.fc_default");
            }
            if stiffeners.is_some() {
                notes.push("note.stiffeners_ignored");
            }
            // uplift: the anchors pull, in the combination with the largest tension
            let uplift = ctx
                .results
                .iter()
                .filter(|r| r.limit_state == LimitState::Uls)
                .map(|r| (r, end_forces(r, end)))
                .filter(|(_, (_, n))| *n < 0.0)
                .min_by(|a, b| a.1.1.total_cmp(&b.1.1));
            if let Some((ru, (vu, nu))) = uplift {
                let na = (anchors.rows * anchors.cols) as f64;
                let d = anchors.bolt.diameter;
                let fub = bolt_fub(&anchors.bolt.standard).unwrap_or(400e6);
                let fcv = fc.unwrap_or(DEFAULT_FC);
                let ft = -nu / na;
                let hef = embedment.unwrap_or_else(|| embedment_of(d));
                let comb_u = ru.combination.as_str();
                let mut res = |key: &str, cl: &str, demand: f64, cap: f64, n: &[&str], st| {
                    extra.push(
                        ctx.result(code_id, cl, key, comb_u, Quantity::Force, demand, cap, n)
                            .with_steps(st)
                            .on(conn),
                    );
                };
                let common = vec![
                    S::q("Nt", "step.n_sd", "uplift", -nu, Quantity::Force),
                    S::number("n", "step.bolt_count", "anchor rods", na, 0),
                    S::q("Ft", "step.bolt_tension", "Nt / n", ft, Quantity::Force),
                ];
                let (t_rd, cl, f) = family.bolt_tension(d, fub);
                let mut st = common.clone();
                st.push(S::q(
                    "Ft,Rd",
                    "step.bolt_tension_rd",
                    f,
                    t_rd,
                    Quantity::Force,
                ));
                res("check.anchor_tension", cl, ft, t_rd, &[], st);
                match family.anchor_pullout(*anchor_shape, d, fcv) {
                    Some((np, cl, f)) => {
                        let mut st = common.clone();
                        st.extend([
                            S::q("da", "step.diameter", "", d, Quantity::SectionLength),
                            S::q("hef", "step.embedment", "", hef, Quantity::SectionLength),
                            S::q("fc", "step.fc", "", fcv, Quantity::Stress),
                            S::q("Np,Rd", "step.pullout_rd", f, np, Quantity::Force),
                        ]);
                        res(
                            "check.anchor_pullout",
                            cl,
                            ft,
                            np,
                            &["note.pullout_aci", "note.breakout_not_checked"],
                            st,
                        );
                    }
                    // a straight rod has no mechanical anchorage: say so, do not pass it
                    None => res(
                        "check.anchor_pullout",
                        "ACI 318-19 17.6.3",
                        ft,
                        0.0,
                        &["note.straight_anchor_uplift"],
                        common,
                    ),
                }
                if vu > 0.0 {
                    let (fv_rd, _, _) = family.bolt_shear(&anchors.bolt, fub);
                    let (k, cl, f) = family.bolt_interaction(vu / na, fv_rd, ft, t_rd);
                    extra.push(
                        ctx.result(
                            code_id,
                            cl,
                            "check.anchor_interaction",
                            comb_u,
                            Quantity::Ratio,
                            k,
                            1.0,
                            &[],
                        )
                        .with_steps(vec![
                            S::q("Fv", "step.bolt_force", "V / n", vu / na, Quantity::Force),
                            S::q("Fv,Rd", "step.bolt_shear_rd", "", fv_rd, Quantity::Force),
                            S::q("Ft", "step.bolt_tension", "Nt / n", ft, Quantity::Force),
                            S::q("Ft,Rd", "step.bolt_tension_rd", "", t_rd, Quantity::Force),
                            S::q("k", "step.interaction", f, k, Quantity::Ratio),
                        ])
                        .on(conn),
                    );
                }
            }
            let fc = fc.unwrap_or(DEFAULT_FC);
            let area = b * l;
            let nc = n.max(0.0);
            let q = nc / area;
            let (fp, cl, f) = family.concrete_bearing(fc);
            push(
                "check.concrete_bearing",
                cl,
                Quantity::Stress,
                q,
                fp,
                &notes,
                vec![
                    S::q("N", "step.n_sd", "", nc, Quantity::Force),
                    S::q("A1", "step.area", "b · l", area, Quantity::Area),
                    S::q("σ", "step.pressure", "N / A1", q, Quantity::Stress),
                    S::q("fc", "step.fc", "", fc, Quantity::Stress),
                    S::q("fp,Rd", "step.bearing_strength", f, fp, Quantity::Stress),
                ],
            );
            if let Some(s) = &shape {
                let m = (l - 0.95 * s.d) / 2.0;
                let nn = (b - 0.8 * s.bf) / 2.0;
                let (a, bb) = if m >= nn { (m, nn) } else { (nn, m) };
                let (treq, cl, f) =
                    family.plate_thickness(gam, q, a.max(0.0), bb.max(0.0), plate.fy);
                // the next thickness sold in the region, when the given one is not enough
                let suggested = (treq > *t)
                    .then(|| crate::catalog::plate_series(family.plate_series()))
                    .flatten()
                    .and_then(|ps| ps.at_least(treq).map(|ts| (ps, ts)))
                    .map(|(ps, ts)| {
                        S::q(
                            "t,sug",
                            "step.plate_thickness_suggested",
                            ps.name(),
                            ts,
                            Quantity::SectionLength,
                        )
                    });
                push(
                    "check.base_plate_bending",
                    cl,
                    Quantity::SectionLength,
                    treq,
                    *t,
                    &notes,
                    vec![
                        S::q("σ", "step.pressure", "N / (b·l)", q, Quantity::Stress),
                        S::q(
                            "m",
                            "step.projection",
                            "(l − 0.95·d)/2",
                            m,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "n",
                            "step.projection",
                            "(b − 0.80·bf)/2",
                            nn,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "treq",
                            "step.plate_thickness_req",
                            f,
                            treq,
                            Quantity::SectionLength,
                        ),
                        S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                    ]
                    .into_iter()
                    .chain(suggested)
                    .collect(),
                );
            }
            // welded stiffeners: each takes the concrete pressure on its share of the plate's
            // cantilever and carries it up into the column through its vertical welds
            if let Some(st) = stiffeners {
                let share = b / st.layout.per_side() as f64;
                let fs = q * st.width * share;
                let common = vec![
                    S::q("σ", "step.pressure", "N / (b·l)", q, Quantity::Stress),
                    S::q(
                        "ws",
                        "step.stiffener_width",
                        "",
                        st.width,
                        Quantity::SectionLength,
                    ),
                    S::q(
                        "bs",
                        "step.tributary_width",
                        "b / stiffeners per side",
                        share,
                        Quantity::SectionLength,
                    ),
                    S::q(
                        "Fs",
                        "step.stiffener_force",
                        "σ · ws · bs",
                        fs,
                        Quantity::Force,
                    ),
                ];
                let stiff = material::grade(&conn.material.grade)
                    .map(|g| g.at_thickness(st.thickness))
                    .unwrap_or(plate);
                let ag = st.thickness * st.width;
                let (ny, cl, f) = family.tension_yield(gam, ag, stiff.fy);
                let mut steps = common.clone();
                steps.extend([
                    S::q(
                        "ts",
                        "step.plate_thickness",
                        "",
                        st.thickness,
                        Quantity::SectionLength,
                    ),
                    S::q("As", "step.area", "ts · ws", ag, Quantity::Area),
                    S::q("Ns,Rd", "step.tension_rd", f, ny, Quantity::Force),
                ]);
                push(
                    "check.stiffener_yield",
                    cl,
                    Quantity::Force,
                    fs,
                    ny,
                    &["note.stiffener_share"],
                    steps,
                );
                if let (Weld::Fillet { .. }, Some(aw)) = (&st.weld, st.weld.effective_area()) {
                    // fillets up the column face; the bottom welds are left as reserve
                    let (fw, cl, f) = family.fillet(aw, stiff.fy, stiff.fu);
                    let mut steps = common;
                    steps.extend([
                        S::q(
                            "Aw",
                            "step.weld_area",
                            weld_formula(&st.weld),
                            aw,
                            Quantity::Area,
                        ),
                        S::q("Fw,Rd", "step.weld_rd", f, fw, Quantity::Force),
                    ]);
                    push(
                        "check.stiffener_weld",
                        cl,
                        Quantity::Force,
                        fs,
                        fw,
                        &["note.stiffener_share", "note.stiffener_weld"],
                        steps,
                    );
                }
            }
            let na = (anchors.rows * anchors.cols) as f64;
            let fub = bolt_fub(&anchors.bolt.standard).unwrap_or(400e6);
            let (fv, cl, f) = family.bolt_shear(&anchors.bolt, fub);
            push(
                "check.anchor_shear",
                cl,
                Quantity::Force,
                v / na,
                fv,
                &["note.no_friction"],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::number("n", "step.bolt_count", "anchor rods", na, 0),
                    S::q("Fv", "step.bolt_force", "V / n", v / na, Quantity::Force),
                    S::q("Fv,Rd", "step.bolt_shear_rd", f, fv, Quantity::Force),
                ],
            );
        }
        ConnectionTemplate::AnchorPlate {
            plate_thickness: t,
            b,
            l,
            anchors,
            fc,
        } => {
            // a rigid plate: the anchors share the forces equally and the concrete pressure is
            // uniform; the member's axial force pushes (compression) or pulls (tension) it
            let mut notes = vec!["note.anchor_plate_rigid"];
            if fc.is_none() {
                notes.push("note.fc_default");
            }
            let fc = fc.unwrap_or(DEFAULT_FC);
            let area = b * l;
            let (push_n, pull_n) = (n.max(0.0), (-n).max(0.0));
            if push_n > 0.0 {
                let q = push_n / area;
                let (fp, cl, f) = family.concrete_bearing(fc);
                push(
                    "check.concrete_bearing",
                    cl,
                    Quantity::Stress,
                    q,
                    fp,
                    &notes,
                    vec![
                        S::q("N", "step.n_sd", "", push_n, Quantity::Force),
                        S::q("A1", "step.area", "b · l", area, Quantity::Area),
                        S::q("σ", "step.pressure", "N / A1", q, Quantity::Stress),
                        S::q("fc", "step.fc", "", fc, Quantity::Stress),
                        S::q("fp,Rd", "step.bearing_strength", f, fp, Quantity::Stress),
                    ],
                );
            }
            // rigidity: the plate must carry the uniform pressure (or anchor pull) over its
            // cantilevers beyond the member's footprint without bending noticeably
            if let Some(s) = &shape
                && push_n.max(pull_n) > 0.0
            {
                let q = push_n.max(pull_n) / area;
                let m = (l - 0.95 * s.d) / 2.0;
                let nn = (b - 0.8 * s.bf) / 2.0;
                let (a, bb) = if m >= nn { (m, nn) } else { (nn, m) };
                let (treq, cl, f) =
                    family.plate_thickness(gam, q, a.max(0.0), bb.max(0.0), plate.fy);
                let suggested = (treq > *t)
                    .then(|| crate::catalog::plate_series(family.plate_series()))
                    .flatten()
                    .and_then(|ps| ps.at_least(treq).map(|ts| (ps, ts)))
                    .map(|(ps, ts)| {
                        S::q(
                            "t,sug",
                            "step.plate_thickness_suggested",
                            ps.name(),
                            ts,
                            Quantity::SectionLength,
                        )
                    });
                push(
                    "check.anchor_plate_rigidity",
                    cl,
                    Quantity::SectionLength,
                    treq,
                    *t,
                    &notes,
                    vec![
                        S::q("σ", "step.pressure", "max(N) / (b·l)", q, Quantity::Stress),
                        S::q(
                            "m",
                            "step.projection",
                            "(l − 0.95·d)/2",
                            m,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "n",
                            "step.projection",
                            "(b − 0.80·bf)/2",
                            nn,
                            Quantity::SectionLength,
                        ),
                        S::q(
                            "treq",
                            "step.plate_thickness_req",
                            f,
                            treq,
                            Quantity::SectionLength,
                        ),
                        S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                    ]
                    .into_iter()
                    .chain(suggested)
                    .collect(),
                );
            }
            let na = (anchors.rows * anchors.cols) as f64;
            let d = anchors.bolt.diameter;
            let fub = bolt_fub(&anchors.bolt.standard).unwrap_or(400e6);
            let (fv, v_rd, v_cl, v_f) = {
                let (r, cl, f) = family.bolt_shear(&anchors.bolt, fub);
                (v / na, r, cl, f)
            };
            push(
                "check.anchor_shear",
                v_cl,
                Quantity::Force,
                fv,
                v_rd,
                &["note.no_friction", "note.anchor_plate_rigid"],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::number("n", "step.bolt_count", "anchors", na, 0),
                    S::q("Fv", "step.bolt_force", "V / n", fv, Quantity::Force),
                    S::q("Fv,Rd", "step.bolt_shear_rd", v_f, v_rd, Quantity::Force),
                ],
            );
            if pull_n > 0.0 {
                let ft = pull_n / na;
                let (t_rd, cl, f) = family.bolt_tension(d, fub);
                push(
                    "check.anchor_tension",
                    cl,
                    Quantity::Force,
                    ft,
                    t_rd,
                    &["note.anchor_plate_rigid"],
                    vec![
                        S::q("Nt", "step.n_sd", "", pull_n, Quantity::Force),
                        S::number("n", "step.bolt_count", "anchors", na, 0),
                        S::q("Ft", "step.bolt_tension", "Nt / n", ft, Quantity::Force),
                        S::q("Ft,Rd", "step.bolt_tension_rd", f, t_rd, Quantity::Force),
                    ],
                );
                if fv > 0.0 {
                    let (k, cl, f) = family.bolt_interaction(fv, v_rd, ft, t_rd);
                    push(
                        "check.anchor_interaction",
                        cl,
                        Quantity::Ratio,
                        k,
                        1.0,
                        &["note.anchor_plate_rigid"],
                        vec![
                            S::q("Fv", "step.bolt_force", "V / n", fv, Quantity::Force),
                            S::q("Fv,Rd", "step.bolt_shear_rd", v_f, v_rd, Quantity::Force),
                            S::q("Ft", "step.bolt_tension", "Nt / n", ft, Quantity::Force),
                            S::q("Ft,Rd", "step.bolt_tension_rd", "", t_rd, Quantity::Force),
                            S::q("k", "step.interaction", f, k, Quantity::Ratio),
                        ],
                    );
                }
            }
        }
        ConnectionTemplate::ClipAngle {
            angle_leg,
            angle_thickness: t,
            angle_length: la,
            bolts,
            lever,
        } => {
            let d = bolts.bolt.diameter;
            let holes = family.holes(bolts, false);
            let d0 = holes.along;
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let e = lever.unwrap_or(0.6 * angle_leg);
            let nb = bolts.rows * bolts.cols;
            let p1 = (bolts.rows > 1).then_some(bolts.pitch);
            let e1 = (la - (bolts.rows - 1) as f64 * bolts.pitch) / 2.0;
            let fb = critical_bolt(bolts, v, e);
            let mut notes = vec!["note.bolt_group_elastic", "note.clip_angles"];
            if lever.is_none() {
                notes.push("note.clip_lever_default");
            }
            let common = vec![
                S::q("V", "step.v_sd", "", v, Quantity::Force),
                S::number("n", "step.bolt_count", "web bolts", nb as f64, 0),
                S::q(
                    "e",
                    "step.lever",
                    "support face → bolt line",
                    e,
                    Quantity::SectionLength,
                ),
                S::q(
                    "Fb",
                    "step.bolt_force",
                    "√((M·ymax/Ip)² + (V/n + M·xmax/Ip)²), M = V·e",
                    fb,
                    Quantity::Force,
                ),
            ];
            // web bolts: two shear planes, one through each angle
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            let mut st = common.clone();
            st.push(S::q(
                "Fv,Rd",
                "step.bolt_shear_rd",
                f,
                2.0 * fv,
                Quantity::Force,
            ));
            push(
                "check.bolt_shear",
                cl,
                Quantity::Force,
                fb,
                2.0 * fv,
                &notes,
                st,
            );
            // bearing: both angles together, and the beam web
            hole_rule(family, &holes, bolts, &mut push);
            // two shear planes, at the web's faces: the nut on an angle
            if let Some(s) = &shape {
                threads_check(family, bolts, 2.0 * t + s.tw, *t, &mut push);
            }
            let (fba, cl, f) = family.bearing_in(&holes, d, *t, plate.fu, fub, Some(e1), p1, None);
            let mut st = common.clone();
            st.extend([
                S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                S::q("Fb,Rd", "step.bearing_rd", f, 2.0 * fba, Quantity::Force),
            ]);
            push(
                "check.bolt_bearing_plate",
                cl,
                Quantity::Force,
                fb,
                2.0 * fba,
                &notes,
                st,
            );
            if let (Some(s), Some(g)) = (&shape, &member_grade) {
                let (fbw, cl, f) = family.bearing(d, s.tw, g.fu, fub, None, p1, None);
                let mut st = common.clone();
                st.extend([
                    S::q(
                        "tw",
                        "step.web_thickness",
                        "",
                        s.tw,
                        Quantity::SectionLength,
                    ),
                    S::q("Fb,Rd", "step.bearing_rd", f, fbw, Quantity::Force),
                ]);
                push(
                    "check.bolt_bearing_web",
                    cl,
                    Quantity::Force,
                    fb,
                    fbw,
                    &["note.web_far_from_edges"],
                    st,
                );
            }
            // the outstanding legs: one column of `rows` bolts each, single shear, centred
            let ns = 2 * bolts.rows;
            let (fv1, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            push(
                "check.support_bolt_shear",
                cl,
                Quantity::Force,
                v / ns as f64,
                fv1,
                &["note.clip_angles"],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::number("n", "step.bolt_count", "2 · rows", ns as f64, 0),
                    S::q(
                        "Fv",
                        "step.bolt_force",
                        "V / n",
                        v / ns as f64,
                        Quantity::Force,
                    ),
                    S::q("Fv,Rd", "step.bolt_shear_rd", f, fv1, Quantity::Force),
                ],
            );
            let ag = 2.0 * la * t;
            let (vy, cl, f) = family.shear_yield(gam, ag, plate.fy);
            push(
                "check.plate_shear_yield",
                cl,
                Quantity::Force,
                v,
                vy,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q("Ag", "step.area", "2 · L · t", ag, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vy, Quantity::Force),
                ],
            );
            let anv = 2.0 * (la - bolts.rows as f64 * d0) * t;
            let (vu, cl, f) = family.shear_rupture(anv, plate.fu);
            push(
                "check.plate_shear_rupture",
                cl,
                Quantity::Force,
                v,
                vu,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "Anv",
                        "step.net_area",
                        "2·(L − rows·d0)·t",
                        anv,
                        Quantity::Area,
                    ),
                    S::q("Vu,Rd", "step.vrd", f, vu, Quantity::Force),
                ],
            );
        }
        ConnectionTemplate::GussetPlate {
            plate_thickness: t,
            b,
            l: _,
            bolts,
            weld,
        } => {
            // the brace's axial force, tension or compression
            let f_ax = n.abs();
            let d = bolts.bolt.diameter;
            let d0 = family.hole(d);
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let nb = (bolts.rows * bolts.cols) as f64;
            let fb = f_ax / nb;
            let e1 = 1.5 * d0;
            let e2 = (b - (bolts.cols - 1) as f64 * bolts.gauge) / 2.0;
            let p1 = (bolts.rows > 1).then_some(bolts.pitch);
            let common = vec![
                S::q("N", "step.n_sd", "|N| of the brace", f_ax, Quantity::Force),
                S::number("n", "step.bolt_count", "rows × columns", nb, 0),
                S::q("Fb", "step.bolt_force", "N / n", fb, Quantity::Force),
            ];
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            let mut st = common.clone();
            st.push(S::q("Fv,Rd", "step.bolt_shear_rd", f, fv, Quantity::Force));
            push("check.bolt_shear", cl, Quantity::Force, fb, fv, &[], st);
            let (fbp, cl, f) = family.bearing(d, *t, plate.fu, fub, Some(e1), p1, Some(e2));
            let mut st = common.clone();
            st.extend([
                S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                S::q(
                    "e1",
                    "step.end_distance",
                    "1.5·d0",
                    e1,
                    Quantity::SectionLength,
                ),
                S::q(
                    "e2",
                    "step.edge_distance",
                    "(b − (cols − 1)·g)/2",
                    e2,
                    Quantity::SectionLength,
                ),
                S::q("Fb,Rd", "step.bearing_rd", f, fbp, Quantity::Force),
            ]);
            push(
                "check.bolt_bearing_plate",
                cl,
                Quantity::Force,
                fb,
                fbp,
                &["note.gusset_end_distance"],
                st,
            );
            // Whitmore section: the bolt pattern's width spread at 30° from the first row
            let spread = (bolts.cols - 1) as f64 * bolts.gauge
                + 2.0 * (bolts.rows - 1) as f64 * bolts.pitch * 30f64.to_radians().tan();
            let lw = spread.max(d0).min(*b);
            let ag = lw * t;
            let (ny, cl, f) = family.tension_yield(gam, ag, plate.fy);
            push(
                "check.gusset_whitmore",
                cl,
                Quantity::Force,
                f_ax,
                ny,
                &["note.whitmore", "note.gusset_buckling_not_checked"],
                vec![
                    S::q("N", "step.n_sd", "", f_ax, Quantity::Force),
                    S::q(
                        "Lw",
                        "step.whitmore_width",
                        "(cols − 1)·g + 2·(rows − 1)·p·tan 30°, ≤ b",
                        lw,
                        Quantity::SectionLength,
                    ),
                    S::q("Aw", "step.area", "Lw · t", ag, Quantity::Area),
                    S::q("Nt,Rd", "step.tension_rd", f, ny, Quantity::Force),
                ],
            );
            weld_check(family, weld, f_ax, &plate, &mut push);
        }
        ConnectionTemplate::SeatAngle {
            angle_leg,
            angle_thickness: t,
            angle_length: la,
            bolts,
            bearing,
        } => {
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let nb = (bolts.rows * bolts.cols) as f64;
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            push(
                "check.support_bolt_shear",
                cl,
                Quantity::Force,
                v / nb,
                fv,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::number("n", "step.bolt_count", "rows × columns", nb, 0),
                    S::q("Fv", "step.bolt_force", "V / n", v / nb, Quantity::Force),
                    S::q("Fv,Rd", "step.bolt_shear_rd", f, fv, Quantity::Force),
                ],
            );
            // the outstanding leg bends as a cantilever from the root of the vertical leg, with
            // the reaction at the middle of the bearing length (10 mm setback)
            let nbear = bearing.unwrap_or((angle_leg - 0.02).max(0.01));
            let ef = (0.01 + nbear / 2.0 - t).max(0.0);
            let mu = v * ef;
            let z = la * t * t / 4.0;
            let (mrd, cl, f) = family.plate_bending(gam, z, plate.fy);
            let mut notes = vec!["note.seat_cantilever"];
            if bearing.is_none() {
                notes.push("note.seat_bearing_default");
            }
            push(
                "check.seat_bending",
                cl,
                Quantity::Moment,
                mu,
                mrd,
                &notes,
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "N",
                        "step.bearing_length",
                        "",
                        nbear,
                        Quantity::SectionLength,
                    ),
                    S::q(
                        "e",
                        "step.lever",
                        "10 mm + N/2 − t",
                        ef,
                        Quantity::SectionLength,
                    ),
                    S::q("M", "step.md", "V · e", mu, Quantity::Moment),
                    S::number("Z", "step.plastic_modulus", "L · t² / 4 (cm³)", z * 1e6, 2),
                    S::q("M,Rd", "step.mrd", f, mrd, Quantity::Moment),
                ],
            );
            let ag = la * t;
            let (vy, cl, f) = family.shear_yield(gam, ag, plate.fy);
            push(
                "check.plate_shear_yield",
                cl,
                Quantity::Force,
                v,
                vy,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q("Ag", "step.area", "L · t", ag, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vy, Quantity::Force),
                ],
            );
        }
        ConnectionTemplate::RodEnd {
            plate_thickness: t,
            b: _,
            l,
            bolts,
            weld,
            turnbuckle,
        } => {
            let f_ax = n.abs();
            let mut notes = vec![];
            if n > 0.0 {
                notes.push("note.rod_in_compression");
            }
            if *turnbuckle {
                notes.push("note.turnbuckle");
            }
            // the rod itself at its threads: the bolt tension resistance with its diameter and
            // its steel's fu
            let dr = ctx.props.section.depth;
            if let Some(g) = &member_grade
                && dr > 0.0
            {
                let (tr, cl, f) = family.bolt_tension(dr, g.fu);
                push(
                    "check.rod_tension",
                    cl,
                    Quantity::Force,
                    f_ax,
                    tr,
                    &notes,
                    vec![
                        S::q("N", "step.n_sd", "|N| of the rod", f_ax, Quantity::Force),
                        S::q("d", "step.diameter", "", dr, Quantity::SectionLength),
                        S::q("fu", "step.fu", "", g.fu, Quantity::Stress),
                        S::q("Nt,Rd", "step.tension_rd", f, tr, Quantity::Force),
                    ],
                );
            }
            // the pin: two shear planes through the clevis
            let d = bolts.bolt.diameter;
            let fub = bolt_fub(&bolts.bolt.standard).unwrap_or(400e6);
            let nb = (bolts.rows * bolts.cols) as f64;
            let fb = f_ax / nb;
            let (fv, cl, f) = family.bolt_shear(&bolts.bolt, fub);
            push(
                "check.bolt_shear",
                cl,
                Quantity::Force,
                fb,
                2.0 * fv,
                &["note.pin_double_shear"],
                vec![
                    S::q("N", "step.n_sd", "", f_ax, Quantity::Force),
                    S::number("n", "step.bolt_count", "pins", nb, 0),
                    S::q("Fb", "step.bolt_force", "N / n", fb, Quantity::Force),
                    S::q("Fv,Rd", "step.bolt_shear_rd", f, 2.0 * fv, Quantity::Force),
                ],
            );
            let e1 = l / 2.0;
            let (fbp, cl, f) = family.bearing(d, *t, plate.fu, fub, Some(e1), None, None);
            push(
                "check.bolt_bearing_plate",
                cl,
                Quantity::Force,
                fb,
                fbp,
                &[],
                vec![
                    S::q("Fb", "step.bolt_force", "N / n", fb, Quantity::Force),
                    S::q("t", "step.plate_thickness", "", *t, Quantity::SectionLength),
                    S::q(
                        "e1",
                        "step.end_distance",
                        "l / 2",
                        e1,
                        Quantity::SectionLength,
                    ),
                    S::q("Fb,Rd", "step.bearing_rd", f, fbp, Quantity::Force),
                ],
            );
            weld_check(family, weld, f_ax, &plate, &mut push);
        }
        ConnectionTemplate::BoltedSplice { .. } | ConnectionTemplate::WeldedSplice { .. } => {
            splice_checks(
                family,
                gam,
                &spec.template,
                end_moment(r, end),
                v,
                n,
                shape.as_ref(),
                member_grade.as_ref(),
                &plate,
                &mut push,
            );
        }
    }
    out.extend(extra);
    out
}

/// Strong-axis moment of the supported member at the connection's end, in absolute value.
fn end_moment(r: &MemberResult, end: MemberEnd) -> f64 {
    let st = match end {
        MemberEnd::Start => r.stations.first(),
        MemberEnd::End => r.stations.last(),
    };
    st.map_or(0.0, |s| s.mz.abs())
}

/// Beam splices: the moment goes through the flanges as a couple, F = M/(d − tf) plus each
/// flange's share of the axial force, and the shear through the web.
#[allow(clippy::too_many_arguments)]
fn splice_checks(
    family: Family,
    gam: Gammas,
    template: &ConnectionTemplate,
    m: f64,
    v: f64,
    n: f64,
    shape: Option<&IShape>,
    member_grade: Option<&material::SteelGrade>,
    plate: &material::SteelGrade,
    push: &mut Push,
) {
    let (Some(s), Some(g)) = (shape, member_grade) else {
        return;
    };
    let af = s.bf * s.tf;
    let ff = m / (s.d - s.tf) + n.abs() * af / s.area.max(1e-12);
    let force_steps = || {
        vec![
            S::q("M", "step.md", "", m, Quantity::Moment),
            S::q("N", "step.n_sd", "", n.abs(), Quantity::Force),
            S::q(
                "Ff",
                "step.flange_force",
                "M/(d − tf) + |N|·Af/A",
                ff,
                Quantity::Force,
            ),
        ]
    };
    match template {
        ConnectionTemplate::WeldedSplice { stagger, .. } => {
            let mut notes = vec!["note.cjp_matching"];
            if stagger.is_some_and(|x| x > 0.0) {
                notes.push("note.staggered_web");
            }
            // a complete joint penetration weld with matching filler is as strong as the
            // base metal it joins
            let (nf, cl, f) = family.tension_yield(gam, af, g.fy);
            let mut st = force_steps();
            st.extend([
                S::q("Af", "step.area", "bf · tf", af, Quantity::Area),
                S::q("Nt,Rd", "step.tension_rd", f, nf, Quantity::Force),
            ]);
            push(
                "check.splice_flange_weld",
                cl,
                Quantity::Force,
                ff,
                nf,
                &notes,
                st,
            );
            let aw = (s.d - 2.0 * s.tf) * s.tw;
            let (vr, cl, f) = family.shear_yield(gam, aw, g.fy);
            push(
                "check.splice_web_weld",
                cl,
                Quantity::Force,
                v,
                vr,
                &notes,
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q("Aw", "step.area", "(d − 2·tf) · tw", aw, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vr, Quantity::Force),
                ],
            );
        }
        ConnectionTemplate::BoltedSplice {
            flange_plate_thickness: tp,
            inner_plates,
            flange_bolts: fbg,
            web_plate_thickness: twp,
            web_plate_height: hwp,
            web_bolts: wbg,
            gap,
            ..
        } => {
            let mut notes = vec!["note.splice_flanges_moment"];
            if gap.is_none() {
                notes.push("note.splice_gap_default");
            }
            // flange bolts: the bolts on one side of the joint carry the whole flange force
            let d = fbg.bolt.diameter;
            let d0 = family.hole(d);
            let fub = bolt_fub(&fbg.bolt.standard).unwrap_or(400e6);
            let nb = (fbg.rows * fbg.cols) as f64;
            let planes = if *inner_plates { 2.0 } else { 1.0 };
            let fb = ff / nb;
            let (fv, cl, f) = family.bolt_shear(&fbg.bolt, fub);
            let mut st = force_steps();
            st.extend([
                S::number("n", "step.bolt_count", "rows × columns", nb, 0),
                S::number("m", "step.shear_planes", "", planes, 0),
                S::q("Fb", "step.bolt_force", "Ff / n", fb, Quantity::Force),
                S::q(
                    "Fv,Rd",
                    "step.bolt_shear_rd",
                    f,
                    planes * fv,
                    Quantity::Force,
                ),
            ]);
            push(
                "check.splice_flange_bolts",
                cl,
                Quantity::Force,
                fb,
                planes * fv,
                &notes,
                st,
            );
            let p1 = (fbg.rows > 1).then_some(fbg.pitch);
            let (fbr, cl, f) = family.bearing(d, s.tf, g.fu, fub, Some(1.5 * d0), p1, None);
            push(
                "check.bolt_bearing_flange",
                cl,
                Quantity::Force,
                fb,
                fbr,
                &notes,
                vec![
                    S::q("Fb", "step.bolt_force", "Ff / n", fb, Quantity::Force),
                    S::q("tf", "step.tf", "", s.tf, Quantity::SectionLength),
                    S::q("Fb,Rd", "step.bearing_rd", f, fbr, Quantity::Force),
                ],
            );
            // the cover plates in tension: gross and net section
            let wi = if *inner_plates {
                2.0 * ((s.bf - s.tw) / 2.0 - 0.01).max(0.0)
            } else {
                0.0
            };
            let ag = (s.bf + wi) * tp;
            let an = ag - fbg.cols as f64 * d0 * tp * planes;
            let (ny, cl, f) = family.tension_yield(gam, ag, plate.fy);
            let mut st = force_steps();
            st.extend([
                S::q(
                    "Ag",
                    "step.area",
                    "(bf + inner plates) · t",
                    ag,
                    Quantity::Area,
                ),
                S::q("Nt,Rd", "step.tension_rd", f, ny, Quantity::Force),
            ]);
            push(
                "check.splice_plate_yield",
                cl,
                Quantity::Force,
                ff,
                ny,
                &notes,
                st,
            );
            let (nu, cl, f) = family.tension_rupture(an, plate.fu);
            let mut st = force_steps();
            st.extend([
                S::q("An", "step.net_area", "Ag − holes", an, Quantity::Area),
                S::q("Nu,Rd", "step.tension_rd", f, nu, Quantity::Force),
            ]);
            push(
                "check.splice_plate_rupture",
                cl,
                Quantity::Force,
                ff,
                nu,
                &notes,
                st,
            );
            // web bolts: the shear with its eccentricity from the joint, two shear planes
            let dw = wbg.bolt.diameter;
            let d0w = family.hole(dw);
            let fubw = bolt_fub(&wbg.bolt.standard).unwrap_or(400e6);
            let e = gap.unwrap_or_else(|| crate::connection::splice_gap(fbg.bolt.diameter)) / 2.0
                + 1.5 * d0w
                + (wbg.cols - 1) as f64 * wbg.gauge / 2.0;
            let fbw = critical_bolt(wbg, v, e);
            let (fvw, cl, f) = family.bolt_shear(&wbg.bolt, fubw);
            push(
                "check.splice_web_bolts",
                cl,
                Quantity::Force,
                fbw,
                2.0 * fvw,
                &["note.bolt_group_elastic"],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q(
                        "e",
                        "step.lever",
                        "gap/2 + 1.5·d0 + (cols − 1)·g/2",
                        e,
                        Quantity::SectionLength,
                    ),
                    S::q("Fb", "step.bolt_force", "", fbw, Quantity::Force),
                    S::q("Fv,Rd", "step.bolt_shear_rd", f, 2.0 * fvw, Quantity::Force),
                ],
            );
            let agv = 2.0 * hwp * twp;
            let (vy, cl, f) = family.shear_yield(gam, agv, plate.fy);
            push(
                "check.plate_shear_yield",
                cl,
                Quantity::Force,
                v,
                vy,
                &[],
                vec![
                    S::q("V", "step.v_sd", "", v, Quantity::Force),
                    S::q("Ag", "step.area", "2 · hp · tp", agv, Quantity::Area),
                    S::q("Vy,Rd", "step.vrd", f, vy, Quantity::Force),
                ],
            );
        }
        _ => {}
    }
}

type Push<'a> = dyn FnMut(&str, &str, Quantity, f64, f64, &[&str], Vec<S>) + 'a;

/// The effective weld area as a formula: "2 · a · L", "a · L", "2 · a · Σℓ" (intermittent).
fn weld_formula(w: &Weld) -> &'static str {
    let intermittent = matches!(
        w,
        Weld::Fillet {
            intermittent: Some(_),
            ..
        }
    );
    match (w.sides().count(), intermittent) {
        (2, false) => "2 · a · L",
        (2, true) => "2 · a · Σℓ",
        (_, false) => "a · L",
        (_, true) => "a · Σℓ",
    }
}

/// The shear on the welds of a plate to its support: fillets (on one or both sides, all along
/// or intermittent) and partial penetration welds by their effective throat (RFC 0010 §10);
/// complete penetration welds are as strong as the plate.
fn weld_check(family: Family, weld: &Weld, v: f64, plate: &material::SteelGrade, push: &mut Push) {
    let Some(aw) = weld.effective_area() else {
        return;
    };
    let (fw, cl, f) = family.fillet(aw, plate.fy, plate.fu);
    let note = match (weld, weld.sides()) {
        (Weld::PartialPenetration { .. }, _) => "note.weld_partial_penetration",
        (_, crate::welds::WeldSides::One) => "note.weld_one_side",
        _ => "note.weld_two_sides",
    };
    push(
        "check.weld",
        cl,
        Quantity::Force,
        v,
        fw,
        &[note],
        vec![
            S::q("V", "step.v_sd", "", v, Quantity::Force),
            S::q(
                "Aw",
                "step.weld_area",
                weld_formula(weld),
                aw,
                Quantity::Area,
            ),
            S::q("Fw,Rd", "step.weld_rd", f, fw, Quantity::Force),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connection::BoltSpec;

    fn group(rows: u32, cols: u32) -> BoltGroup {
        BoltGroup {
            bolt: BoltSpec::new("ASTM A325", 0.020),
            rows,
            cols,
            pitch: 0.07,
            gauge: 0.07,
            hole: None,
            head: None,
        }
    }

    #[test]
    fn critical_bolt_force() {
        // three bolts in a line, no eccentricity: V/3
        assert!((critical_bolt(&group(3, 1), 90e3, 0.0) - 30e3).abs() < 1e-9);
        // with eccentricity: Ip = 2·0.07², Fx = V·e·0.07/Ip
        let v: f64 = 90e3;
        let fx = v * 0.05 * 0.07 / (2.0 * 0.07 * 0.07);
        let expect = fx.hypot(v / 3.0);
        assert!((critical_bolt(&group(3, 1), v, 0.05) - expect).abs() < 1e-6);
    }

    #[test]
    fn aisc_bolt_shear_and_bearing() {
        // A325-N 20 mm: φRn = 0.75·0.45·825·π·20²/4 = 87.5 kN
        let mut b = BoltSpec::new("ASTM A325", 0.020);
        let (fv, _, _) = Family::Aisc360.bolt_shear(&b, 825e6);
        assert!((fv - 0.75 * 0.45 * 825e6 * std::f64::consts::PI * 0.0004 / 4.0).abs() < 1e-6);
        // A325-X: Fnv = 0.563·Fu
        b.condition = crate::fasteners::BoltCondition::X;
        let (fx, _, _) = Family::Aisc360.bolt_shear(&b, 825e6);
        assert!((fx / fv - 0.563 / 0.45).abs() < 1e-9);
        // NBR 8800: 0.5 instead of 0.4 with the threads out of the shear plane
        let (nx, _, _) = Family::Nbr8800.bolt_shear(&b, 825e6);
        b.condition = crate::fasteners::BoltCondition::N;
        let (nn, _, _) = Family::Nbr8800.bolt_shear(&b, 825e6);
        assert!((nx / nn - 1.25).abs() < 1e-9);
        // bearing far from edges: φ·2.4·d·t·Fu
        let (fb, _, _) = Family::Aisc360.bearing(0.020, 0.010, 400e6, 825e6, None, Some(0.1), None);
        assert!((fb - 0.75 * 2.4 * 0.020 * 0.010 * 400e6).abs() < 1e-6);
    }

    /// Anchor tension and the tension–shear interaction of each code, by hand.
    #[test]
    fn anchor_tension_and_interaction() {
        let ab = std::f64::consts::PI * 0.019f64.powi(2) / 4.0;
        // NBR 8800 6.3.3.1: 0.75·Ab·fub/γa2, F1554 Gr36 Ø19
        let (ft, _, _) = Family::Nbr8800.bolt_tension(0.019, 400e6);
        assert!((ft - 0.75 * ab * 400e6 / 1.35).abs() < 1e-6);
        // AISC J3.6: φ·0.75·Fu·Ab
        let (ft, _, _) = Family::Aisc360.bolt_tension(0.019, 400e6);
        assert!((ft - 0.75 * 0.75 * 400e6 * ab).abs() < 1e-6);
        // EN 1993-1-8: 0.9·fub·As/γM2
        let (ft, _, _) = Family::Ec3.bolt_tension(0.019, 400e6);
        assert!((ft - 0.9 * 400e6 * 0.78 * ab / 1.25).abs() < 1e-6);
        // elliptical for NBR/AISC/IS, linear with 1.4 for EC3
        let (k, _, _) = Family::Nbr8800.bolt_interaction(30.0, 60.0, 40.0, 80.0);
        assert!((k - 0.5).abs() < 1e-12);
        let (k, _, _) = Family::Ec3.bolt_interaction(30.0, 60.0, 56.0, 80.0);
        assert!((k - 1.0).abs() < 1e-12);
    }

    /// ACI 318-19 17.6.3.2.2: a J hook holds 0.9·f'c·eh·da with eh = 4.5·da, a heavy hex nut
    /// 8·Abrg·f'c; a straight rod has no pullout strength to count on.
    #[test]
    fn anchor_pullout_by_shape() {
        let (d, fc) = (0.019, 25e6);
        let (j, _, _) = Family::Nbr8800
            .anchor_pullout(AnchorShape::JHook, d, fc)
            .unwrap();
        assert!((j - 0.7 * 0.9 * fc * 4.5 * d * d).abs() < 1e-6);
        let (h, _, _) = Family::Ec3
            .anchor_pullout(AnchorShape::Headed, d, fc)
            .unwrap();
        let ab = std::f64::consts::PI * d * d / 4.0;
        assert!((h - 0.7 * 8.0 * 1.5 * ab * fc).abs() < 1e-6);
        assert!(h > j);
        assert!(
            Family::Aisc360
                .anchor_pullout(AnchorShape::Straight, d, fc)
                .is_none()
        );
        // AISC tension yield and plastic bending of a strip
        let (ny, _, _) = Family::Aisc360.tension_yield(Gammas { g0: 1.0, g1: 1.0 }, 0.001, 250e6);
        assert!((ny - 0.9 * 250e6 * 0.001).abs() < 1e-9);
        let (m, _, _) = Family::Nbr8800.plate_bending(Gammas { g0: 1.10, g1: 1.10 }, 1e-6, 250e6);
        assert!((m - 250.0 / 1.10).abs() < 1e-9);
    }
}
