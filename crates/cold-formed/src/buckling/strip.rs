//! The finite strip models of a section, in the units used inside: mm, N and MPa.

use super::{Elastic, Error, Loading, Minimum, ModeKind, Participation, Point};
use crate::Section;
use cufsm::analysis::logspace;
use cufsm::cfsm::{Norm, Orth, Spaces, classify, stripmain_constrained};
use cufsm::{
    Actions, BoundaryCondition, LengthResult, Material, Model, Shape, Template, grosprop,
    signature_minima, stresgen, stripmain, templatecalc,
};

const MM: f64 = 1e-3;
const MPA: f64 = 1e6;

/// Strips in the web; the flanges have half as many. Twice as many change the critical loads by
/// 0.3 % at most.
const WEB_STRIPS: usize = 16;
const LIP_STRIPS: usize = 4;
const CORNER_STRIPS: usize = 4;

/// With 20 half-wavelengths per decade a shallow minimum can be stepped over (RFC 0020, 2).
const LENGTHS_PER_DECADE: f64 = 100.0;

const ENDS: BoundaryCondition = BoundaryCondition::SS;

/// The load of the models, 1 kN or 1 kN·m, so that a load factor of 1 is 1000 in SI.
const LOAD: f64 = 1e3;

pub(crate) struct Strips {
    /// The section with its corner radii: every critical load comes from it.
    real: Model,
    /// The section with sharp corners, which the cFSM needs: it only names modes and finds the
    /// half-wavelength of a mode on its own.
    sharp: Model,
    lengths: Vec<f64>,
    /// Without lips the cFSM has no distortional deformation to allow.
    distorts: bool,
}

impl Strips {
    pub(crate) fn new(section: Section, elastic: Elastic, loading: Loading) -> Self {
        let [h, b, d, t, r] = section.dimensions().map(|x| x / MM);
        let material = Material::isotropic(elastic.e / MPA, elastic.nu);
        // From well inside one plate to well past the distortional half-wave.
        let (low, high) = (0.2 * h.min(b), 20.0 * h.max(b));
        let decades = (high / low).log10();
        let n = (decades * LENGTHS_PER_DECADE).ceil() as usize + 1;
        Strips {
            real: model([h, b, d, t, r], material, loading),
            sharp: model([h, b, d, t, 0.0], material, loading),
            lengths: logspace(low.log10(), high.log10(), n),
            distorts: d > 0.0,
        }
    }

    pub(crate) fn signature_curve(&self) -> Result<Vec<LengthResult>, Error> {
        stripmain(&self.real, &self.lengths, &self.one_half_wave(), ENDS, 1).map_err(failed)
    }

    pub(crate) fn minima(&self, curve: &[LengthResult]) -> Result<Vec<Minimum>, Error> {
        signature_minima(curve)
            .into_iter()
            .map(|m| {
                Ok(Minimum {
                    at: point(m.length, m.load_factor),
                    participation: self.participation(m.length)?,
                })
            })
            .collect()
    }

    /// The signature curve at the half-wavelength where the section buckles when only `kind` is
    /// allowed (RFC 0020, 3.3 and 3.4). The load of that constrained curve is not used.
    pub(crate) fn at_constrained_length(&self, kind: ModeKind) -> Result<Option<Point>, Error> {
        let spaces = match kind {
            ModeKind::Local => Spaces {
                local: true,
                ..Default::default()
            },
            ModeKind::Distortional if !self.distorts => return Ok(None),
            ModeKind::Distortional => Spaces {
                distortional: true,
                ..Default::default()
            },
        };
        let one = self.one_half_wave();
        let curve = stripmain_constrained(&self.sharp, &self.lengths, &one, ENDS, 1, spaces)
            .map_err(failed)?;
        signature_minima(&curve)
            .into_iter()
            .min_by(|a, b| a.load_factor.total_cmp(&b.load_factor))
            .map(|m| self.critical(m.length))
            .transpose()
    }

    /// The lowest critical load at a half-wavelength in mm.
    fn critical(&self, length: f64) -> Result<Point, Error> {
        let result = buckle(&self.real, length)?;
        let factor = result[0]
            .load_factors
            .first()
            .ok_or_else(|| Error::Analysis(format!("no buckling load at {length:.1} mm")))?;
        Ok(point(length, *factor))
    }

    /// Every half-wavelength is analysed with a single half-wave.
    fn one_half_wave(&self) -> Vec<Vec<f64>> {
        vec![vec![1.0]; self.lengths.len()]
    }

    fn participation(&self, length: f64) -> Result<Participation, Error> {
        let result = buckle(&self.sharp, length)?;
        let classes =
            classify(&self.sharp, &result, ENDS, Orth::Axial, Norm::Vector).map_err(failed)?;
        let [global, distortional, local, other] = *classes
            .first()
            .and_then(|modes| modes.first())
            .ok_or_else(|| Error::Analysis(format!("no buckling mode at {length:.1} mm")))?;
        Ok(Participation {
            global: global / 100.0,
            distortional: distortional / 100.0,
            local: local / 100.0,
            other: other / 100.0,
        })
    }
}

/// A point of the curve in SI, from a half-wavelength in mm and a load factor.
pub(crate) fn point(length: f64, factor: f64) -> Point {
    Point {
        half_wavelength: length * MM,
        critical: factor * LOAD,
    }
}

fn model([h, b, d, t, r]: [f64; 5], material: Material, loading: Loading) -> Model {
    let mut template = Template::outside(Shape::C, h, b, d, t, r, WEB_STRIPS);
    if d > 0.0 {
        template.nd1 = LIP_STRIPS;
        template.nd2 = LIP_STRIPS;
    }
    if r > 0.0 {
        template.nr1 = CORNER_STRIPS;
        template.nr2 = CORNER_STRIPS;
        template.nr3 = CORNER_STRIPS;
        template.nr4 = CORNER_STRIPS;
    }
    let mut model = templatecalc(&template, material);
    // In N and N·mm.
    let (force, moment) = (LOAD, LOAD / MM);
    let mut actions = Actions::default();
    match loading {
        Loading::Compression => actions.p = force,
        Loading::MajorBending => actions.mxx = moment,
        Loading::MinorBendingWebCompressed => actions.mzz = moment,
        Loading::MinorBendingLipsCompressed => actions.mzz = -moment,
    }
    let gross = grosprop(&model);
    stresgen(&mut model, &actions, &gross, false);
    model
}

fn buckle(model: &Model, length: f64) -> Result<Vec<LengthResult>, Error> {
    stripmain(model, &[length], &[vec![1.0]], ENDS, 1).map_err(failed)
}

fn failed(error: cufsm::Error) -> Error {
    Error::Analysis(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Source: CUFSM, commit ab449ce, in GNU Octave (see `tests/cufsm.rs`).
    #[test]
    fn the_curve_agrees_with_cufsm() {
        let steel = Elastic { e: 200e9, nu: 0.3 };
        let mut models: Option<(String, Strips)> = None;
        let mut points = 0;
        for line in include_str!("../../tests/data/cufsm-curve.csv")
            .lines()
            .skip(1)
        {
            let f: Vec<&str> = line.split(',').collect();
            let name = f[..5].join(",");
            if models.as_ref().is_none_or(|(n, _)| *n != name) {
                let [h, b, d, t] = [0, 1, 2, 3].map(|i| f[i].parse::<f64>().unwrap() * MM);
                let section = if d > 0.0 {
                    Section::LippedChannel { h, b, d, t, r: t }
                } else {
                    Section::Channel { h, b, t, r: t }
                };
                let loading = match f[4] {
                    "N" => Loading::Compression,
                    "Mx" => Loading::MajorBending,
                    "MyWeb" => Loading::MinorBendingWebCompressed,
                    "MyLip" => Loading::MinorBendingLipsCompressed,
                    other => panic!("unknown loading {other}"),
                };
                models = Some((name.clone(), Strips::new(section, steel, loading)));
            }
            let (length, expected) = (f[5].parse().unwrap(), f[6].parse::<f64>().unwrap() * 1e3);
            let got = models
                .as_ref()
                .unwrap()
                .1
                .critical(length)
                .unwrap()
                .critical;
            assert!(
                (got / expected - 1.0).abs() < 1e-4,
                "{line}: {got:.6e}, expected {expected:.6e}"
            );
            points += 1;
        }
        assert_eq!(points, 2880);
    }

    #[test]
    fn there_are_a_hundred_half_wavelengths_per_decade() {
        let section = Section::Channel {
            h: 0.1,
            b: 0.05,
            t: 0.002,
            r: 0.002,
        };
        let steel = Elastic { e: 200e9, nu: 0.3 };
        let lengths = Strips::new(section, steel, Loading::Compression).lengths;
        for pair in lengths.windows(2) {
            assert!((pair[1] / pair[0]).log10() <= 0.01 + 1e-12);
        }
    }
}
