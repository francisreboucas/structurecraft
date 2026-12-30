//! Resistances of ABNT NBR 14762:2010 (RFC 0020, 4): tension and concentric compression, the
//! latter by the direct strength method of Annex C.
//!
//! The calculations know nothing of the model, of load combinations or of the calculation record.
//! [`Nbr14762`] is the code the environments name: it receives the members, and its checks are
//! connected to the calculations in the next step of the RFC.

use crate::Section;
use crate::buckling::{ElasticBuckling, Mode, ModeKind, Undetermined};
use crate::nbr6355::Properties;
use core_bim::{MaterialFamily, ShapeClass};
use design_codes::{CheckContext, CheckResult, Coverage, DesignCode};
use std::f64::consts::PI;
use thiserror::Error;

const ID: &str = "nbr14762:2010";

/// ABNT NBR 14762:2010 as a design code, for the members of cold-formed U and Ue sections.
pub struct Nbr14762;

impl DesignCode for Nbr14762 {
    fn id(&self) -> &'static str {
        ID
    }
    fn aliases(&self) -> &'static [&'static str] {
        &["nbr14762", "nbr-14762"]
    }
    fn family(&self) -> MaterialFamily {
        MaterialFamily::Steel
    }
    fn coverage(&self) -> Coverage {
        Coverage {
            cold_formed_shapes: &[ShapeClass::Channel, ShapeClass::LippedChannel],
            ..Default::default()
        }
    }
    /// No check is made yet, and the member says so: it must never read as a pass.
    fn check_member(&self, ctx: &CheckContext) -> Vec<CheckResult> {
        vec![ctx.not_covered(ID, "note.nbr14762_not_connected")]
    }
}

/// Partial factor of the yielding of the gross section in tension (9.6.2 a).
pub const GAMMA_TENSION: f64 = 1.10;
/// Partial factor of compression (C.3).
pub const GAMMA_COMPRESSION: f64 = 1.20;
/// Largest KL/r of a compressed member (9.7.4).
pub const MAX_SLENDERNESS: f64 = 200.0;

/// Design resistance to the yielding of the gross section in tension (9.6.2 a). The rupture of the
/// net section, b) and c), needs the holes and the connection, and is not computed here.
pub fn tension_yielding(area: f64, fy: f64) -> f64 {
    area * fy / GAMMA_TENSION
}

/// Effective lengths K·L (m): flexural buckling about x, the axis of symmetry, and about y, and
/// torsion.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveLengths {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Elastic global buckling loads of a section with one axis of symmetry (9.7.2.2), in N.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlobalBuckling {
    pub nex: f64,
    pub ney: f64,
    pub nez: f64,
    /// Flexural-torsional buckling, x with z.
    pub nexz: f64,
}

impl GlobalBuckling {
    /// `e` and `g` are the elastic moduli (Pa).
    pub fn new(p: &Properties, e: f64, g: f64, lengths: EffectiveLengths) -> Self {
        let euler = |rigidity: f64, length: f64| PI * PI * rigidity / (length * length);
        let nex = euler(e * p.ix, lengths.x);
        let ney = euler(e * p.iy, lengths.y);
        let nez = (euler(e * p.cw, lengths.z) + g * p.j) / (p.r0 * p.r0);
        let beta = 1.0 - (p.x0 / p.r0).powi(2);
        let sum = nex + nez;
        let nexz = sum / (2.0 * beta) * (1.0 - (1.0 - 4.0 * nex * nez * beta / (sum * sum)).sqrt());
        Self {
            nex,
            ney,
            nez,
            nexz,
        }
    }

    /// Ne, the lower of the two modes the section can buckle in.
    pub fn critical(&self) -> f64 {
        self.ney.min(self.nexz)
    }
}

/// The larger KL/r of a member, to compare with [`MAX_SLENDERNESS`].
pub fn slenderness(p: &Properties, lengths: EffectiveLengths) -> f64 {
    let ratio = |inertia: f64, length: f64| length / (inertia / p.area).sqrt();
    ratio(p.ix, lengths.x).max(ratio(p.iy, lengths.y))
}

/// The resistance to one buckling mode: the reduced slenderness and the characteristic value (N).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Strength {
    pub lambda: f64,
    pub nominal: f64,
}

/// The mode that gives the resistance of a member.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Governing {
    Global,
    Local,
    Distortional,
}

/// Concentric compression by Annex C, C.3.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Compression {
    pub global: Strength,
    /// `None` when the section does not have the mode, which C.2 then leaves out.
    pub local: Option<Strength>,
    pub distortional: Option<Strength>,
}

/// A mode without a validated elastic load: the member has no resistance to show.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("the {mode:?} buckling load is undetermined: {reason:?}")]
pub struct UndeterminedMode {
    pub mode: ModeKind,
    pub reason: Undetermined,
}

impl Compression {
    /// `ne` is the elastic global load ([`GlobalBuckling::critical`]) and `elastic` the local and
    /// distortional ones, of the same section in compression.
    pub fn new(
        area: f64,
        fy: f64,
        ne: f64,
        elastic: &ElasticBuckling,
    ) -> Result<Self, UndeterminedMode> {
        let squash = area * fy;
        let global = {
            let lambda = (squash / ne).sqrt();
            let chi = if lambda <= 1.5 {
                0.658_f64.powf(lambda * lambda)
            } else {
                0.877 / (lambda * lambda)
            };
            Strength {
                lambda,
                nominal: chi * squash,
            }
        };
        // The local mode interacts with the global one, the distortional mode does not.
        let local = critical(ModeKind::Local, elastic.local)?
            .map(|nl| reduced(global.nominal, nl, 0.776, 0.15, 0.8));
        let distortional = critical(ModeKind::Distortional, elastic.distortional)?
            .map(|nd| reduced(squash, nd, 0.561, 0.25, 1.2));
        Ok(Self {
            global,
            local,
            distortional,
        })
    }

    /// The mode with the lowest characteristic resistance. A local mode that takes nothing from
    /// the global one does not govern.
    pub fn governing(&self) -> (Governing, Strength) {
        let mut lowest = (Governing::Global, self.global);
        for (mode, strength) in [
            (Governing::Local, self.local),
            (Governing::Distortional, self.distortional),
        ] {
            if let Some(s) = strength.filter(|s| s.nominal < lowest.1.nominal) {
                lowest = (mode, s);
            }
        }
        lowest
    }

    /// Nc,Rd (N).
    pub fn design(&self) -> f64 {
        self.governing().1.nominal / GAMMA_COMPRESSION
    }
}

/// The elastic load of a mode, or `None` when the section does not have it.
fn critical(mode: ModeKind, state: Mode) -> Result<Option<f64>, UndeterminedMode> {
    match state {
        Mode::Computed { critical, .. } => Ok(Some(critical)),
        Mode::NotApplicable { .. } => Ok(None),
        Mode::Undetermined { reason } => Err(UndeterminedMode { mode, reason }),
    }
}

/// C.3.2 and C.3.3, which differ in the constants: `full` up to `limit`, and
/// (1 − a/λ^n)·full/λ^n above it.
fn reduced(full: f64, critical: f64, limit: f64, a: f64, n: f64) -> Strength {
    let lambda = (full / critical).sqrt();
    let nominal = if lambda <= limit {
        full
    } else {
        let power = lambda.powf(n);
        (1.0 - a / power) * full / power
    };
    Strength { lambda, nominal }
}

/// The flat elements of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Web,
    Flange,
    Lip,
}

/// Width to thickness of an element and the largest value Table 4 allows (9.1.2).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WidthRatio {
    pub element: Element,
    pub ratio: f64,
    pub limit: f64,
}

/// The elements of a section in uniform compression against Table 4. The widths are the flat ones.
///
/// Table 4 allows 90 for a flange with an adequate stiffener of another type; a simple lip has 60.
pub fn width_ratios(section: Section) -> Vec<WidthRatio> {
    let [h, b, d, t, r] = section.dimensions();
    let corner = r + t;
    let of = |element, width: f64, limit| WidthRatio {
        element,
        ratio: width / t,
        limit,
    };
    match section {
        Section::Channel { .. } => vec![
            of(Element::Web, h - 2.0 * corner, 90.0),
            of(Element::Flange, b - corner, 60.0),
        ],
        Section::LippedChannel { .. } => vec![
            of(Element::Web, h - 2.0 * corner, 500.0),
            of(Element::Flange, b - 2.0 * corner, 60.0),
            of(Element::Lip, d - corner, 60.0),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::buckling::{Elastic, Loading, NotApplicable, Source, analyse};
    use crate::nbr6355::properties;

    /// The elastic constants of the published examples and of the standard.
    const E: f64 = 200e9;
    const G: f64 = 77e9;

    fn computed(critical: f64) -> Mode {
        Mode::Computed {
            critical,
            half_wavelength: 0.1,
            source: Source::Minimum,
        }
    }

    fn within(got: f64, expected: f64, tolerance: f64, what: &str) {
        assert!(
            (got / expected - 1.0).abs() < tolerance,
            "{what}: {got} against {expected}"
        );
    }

    /// The properties that enter the global loads, in the units of the books: cm², cm⁴, cm⁶, cm.
    fn printed([area, ix, iy, j, cw, x0, r0]: [f64; 7]) -> Properties {
        Properties {
            area: area * 1e-4,
            centroid: 0.0,
            ix: ix * 1e-8,
            iy: iy * 1e-8,
            wx: 0.0,
            zx: 0.0,
            wy_web: 0.0,
            wy_free: 0.0,
            j: j * 1e-8,
            x0: x0 * 1e-2,
            cw: cw * 1e-12,
            r0: r0 * 1e-2,
        }
    }

    /// Sources: "Estruturas compostas por perfis formados a frio" (CBCA, 2014), examples 04 and 05
    /// and Annex D, item 4.12; "Steel framing: engenharia" (CBCA, 2016), item 6.4. The books'
    /// properties and lengths (cm), then Nex, Ney and Nexz (kN).
    #[test]
    fn global_loads_match_published_examples() {
        let examples = [
            (
                "Ue 100x50x17x1.2",
                [2.71, 44.15, 10.12, 0.013, 246.61, 4.28, 6.19],
                [400.0, 400.0, 400.0],
                [54.47, 12.49, 9.57],
            ),
            (
                "Ue 150x60x20x3",
                [8.71, 298.07, 41.94, 0.261, 2090.94, 4.55, 7.73],
                [600.0, 300.0, 300.0],
                [163.44, 91.98, 81.89],
            ),
            (
                "Ue 300x85x25x3",
                [15.0, 1952.67, 134.08, 0.449, 23366.27, 5.495, 13.01],
                [1029.0, 257.25, 257.25],
                [364.022, 399.949, 276.483],
            ),
            (
                "Ue 90x40x12x0.95",
                [1.72, 22.35, 3.93, 0.0048, 70.23, 3.19, 5.05],
                [280.0, 140.0, 140.0],
                [56.27, 39.58, 22.91],
            ),
        ];
        for (name, section, [x, y, z], [nex, ney, nexz]) in examples {
            let lengths = EffectiveLengths {
                x: x * 1e-2,
                y: y * 1e-2,
                z: z * 1e-2,
            };
            let n = GlobalBuckling::new(&printed(section), E, G, lengths);
            within(n.nex, nex * 1e3, 0.01, name);
            within(n.ney, ney * 1e3, 0.01, name);
            within(n.nexz, nexz * 1e3, 0.01, name);
            assert_eq!(n.critical(), n.ney.min(n.nexz));
        }
    }

    /// Source: "Steel framing: engenharia" (CBCA, 2016), item 6.5, by Annex C with fy = 230 MPa and
    /// the elastic loads the book took from CUFSM.
    #[test]
    fn compression_matches_a_published_example_of_annex_c() {
        let elastic = ElasticBuckling {
            local: computed(18.15e3),
            distortional: computed(39.03e3),
        };
        let c = Compression::new(1.72e-4, 230e6, 22.91e3, &elastic).unwrap();
        within(c.global.lambda, 1.31, 0.01, "λ0");
        within(c.global.nominal, 19.29e3, 0.01, "Nc,Re");
        within(c.local.unwrap().nominal, 16.07e3, 0.01, "Nc,Rl");
        within(c.distortional.unwrap().nominal, 29.50e3, 0.01, "Nc,Rdist");
        within(c.design(), 13.39e3, 0.01, "Nc,Rd");
        assert_eq!(c.governing().0, Governing::Local);
    }

    /// The same example from the dimensions: the properties and the elastic loads are ours.
    #[test]
    fn compression_from_the_dimensions_matches_the_same_example() {
        let mm = 1e-3;
        let section = Section::LippedChannel {
            h: 89.964 * mm,
            b: 39.964 * mm,
            d: 11.964 * mm,
            t: 0.914 * mm,
            r: 0.914 * mm,
        };
        let p = properties(section).unwrap();
        let lengths = EffectiveLengths {
            x: 2.8,
            y: 1.4,
            z: 1.4,
        };
        let ne = GlobalBuckling::new(&p, E, G, lengths).critical();
        let steel = Elastic { e: E, nu: 0.3 };
        let elastic = analyse(section, steel, Loading::Compression).unwrap();
        let c = Compression::new(p.area, 230e6, ne, &elastic.buckling).unwrap();
        within(c.design(), 13.39e3, 0.02, "Nc,Rd");
        assert_eq!(c.governing().0, Governing::Local);
    }

    /// Source: "Estruturas compostas por perfis formados a frio" (CBCA, 2014), example 06: Ue
    /// 100x50x17x3, fy = 250 MPa and Ndist = 575.6 kN. The distortional mode takes nothing.
    #[test]
    fn a_stocky_section_reaches_yielding_in_the_distortional_mode() {
        let elastic = ElasticBuckling {
            local: computed(1e9),
            distortional: computed(575.6e3),
        };
        let c = Compression::new(6.43e-4, 250e6, 1e12, &elastic).unwrap();
        let d = c.distortional.unwrap();
        within(d.lambda, 0.528, 0.01, "λdist");
        within(d.nominal / GAMMA_COMPRESSION, 133.96e3, 0.001, "Nc,Rdist");
    }

    /// By hand with A·fy = 100 kN. λ0 = 1: 65.8; λ0 = 2: 0.877/4 = 21.925. Local with λℓ = 2 over
    /// 65.8: 2^0.8 = 1.7411, (1 − 0.15/1.7411)·65.8/1.7411 = 34.536. Distortional with λdist = 2:
    /// 2^1.2 = 2.2974, (1 − 0.25/2.2974)·100/2.2974 = 38.791.
    #[test]
    fn the_curves_match_hand_values() {
        let (area, fy) = (1e-3, 100e6);
        let none = Mode::NotApplicable {
            reason: NotApplicable::PlainChannel,
        };
        let elastic = ElasticBuckling {
            local: computed(65.8e3 / 4.0),
            distortional: computed(25e3),
        };
        let c = Compression::new(area, fy, 100e3, &elastic).unwrap();
        within(c.global.nominal, 65.8e3, 1e-9, "λ0 = 1");
        within(c.local.unwrap().nominal, 34.536e3, 1e-4, "λl = 2");
        within(c.distortional.unwrap().nominal, 38.791e3, 1e-4, "λdist = 2");
        let slender = ElasticBuckling {
            local: computed(1e9),
            distortional: none,
        };
        let c = Compression::new(area, fy, 25e3, &slender).unwrap();
        within(c.global.nominal, 21.925e3, 1e-9, "λ0 = 2");
        assert_eq!(c.distortional, None);
        assert_eq!(c.governing().0, Governing::Global);
        within(tension_yielding(area, fy), 90.909e3, 1e-4, "tension");
    }

    /// Ue 300x85x25x1.5 has a distortional mode without a validated load (RFC 0020, 3.3): no
    /// resistance may come out. A plain channel does not have the mode, and has a resistance.
    #[test]
    fn an_undetermined_mode_gives_no_resistance() {
        let mm = 1e-3;
        let steel = Elastic { e: E, nu: 0.3 };
        let lipped = Section::LippedChannel {
            h: 300.0 * mm,
            b: 85.0 * mm,
            d: 25.0 * mm,
            t: 1.5 * mm,
            r: 1.5 * mm,
        };
        let elastic = analyse(lipped, steel, Loading::Compression).unwrap();
        let error = Compression::new(1e-3, 300e6, 1e6, &elastic.buckling).unwrap_err();
        assert_eq!(error.mode, ModeKind::Distortional);
        let plain = Section::Channel {
            h: 150.0 * mm,
            b: 50.0 * mm,
            t: 3.0 * mm,
            r: 3.0 * mm,
        };
        let elastic = analyse(plain, steel, Loading::Compression).unwrap();
        let c = Compression::new(7.2e-4, 300e6, 1e6, &elastic.buckling).unwrap();
        assert!(c.distortional.is_none() && c.local.is_some());
    }

    /// The table of RFC 0020, 3.3, without global buckling and with fy = 300 MPa: 134.5 kN in the
    /// local mode and 140.3 kN in the distortional one for Ue 300x85x25x2, 567.0 and 525.5 kN for
    /// Ue 300x85x25x4.75. By hand, from the elastic loads of the original CUFSM.
    #[test]
    fn sections_of_the_shell_reference_have_a_resistance() {
        let steel = Elastic { e: E, nu: 0.3 };
        for (t, local, distortional, governing) in [
            (0.002, 134.5e3, 140.3e3, Governing::Local),
            (0.00475, 567.0e3, 525.5e3, Governing::Distortional),
        ] {
            let section = Section::LippedChannel {
                h: 0.300,
                b: 0.085,
                d: 0.025,
                t,
                r: t,
            };
            let area = properties(section).unwrap().area;
            let elastic = analyse(section, steel, Loading::Compression).unwrap();
            let c = Compression::new(area, 300e6, 1e12, &elastic.buckling).unwrap();
            within(c.local.unwrap().nominal, local, 0.001, "Nc,Rl");
            within(
                c.distortional.unwrap().nominal,
                distortional,
                0.001,
                "Nc,Rdist",
            );
            assert_eq!(c.governing().0, governing);
        }
    }

    /// By hand: Ue 200x75x25x2.65 has flats of 189.4, 64.4 and 19.7 mm; r = 2.476 cm about y when
    /// Iy = 6.13·A, so 5 m give KL/r = 202. U 300x50x2 has a web of 292/2 = 146, above 90.
    #[test]
    fn the_limits_of_slenderness() {
        let mm = 1e-3;
        let lipped = Section::LippedChannel {
            h: 200.0 * mm,
            b: 75.0 * mm,
            d: 25.0 * mm,
            t: 2.65 * mm,
            r: 2.65 * mm,
        };
        let ratios = width_ratios(lipped);
        for (w, flat) in ratios.iter().zip([189.4, 64.4, 19.7]) {
            within(w.ratio, flat / 2.65, 1e-9, "b/t");
            assert!(w.ratio <= w.limit);
        }
        let web = width_ratios(Section::Channel {
            h: 300.0 * mm,
            b: 50.0 * mm,
            t: 2.0 * mm,
            r: 2.0 * mm,
        })[0];
        assert!((web.ratio - 146.0).abs() < 1e-9 && web.ratio > web.limit);
        let p = printed([10.0, 600.0, 61.3, 0.2, 7000.0, 5.0, 10.0]);
        let lengths = EffectiveLengths {
            x: 5.0,
            y: 5.0,
            z: 5.0,
        };
        let s = slenderness(&p, lengths);
        within(s, 201.95, 1e-4, "KL/r");
        assert!(s > MAX_SLENDERNESS);
    }
}
