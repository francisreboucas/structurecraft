//! Elastic local and distortional buckling (RFC 0020, 2 and 3), the input of NBR 14762, Annex C.
//!
//! The direct strength method needs the elastic local and distortional buckling loads of the
//! gross section. They come from the finite strip method, through `cufsm-rs`, a port of CUFSM.
//! This module is the only place that names its types. It converts the units, builds the mesh,
//! chooses the half-wavelengths, names each minimum of the signature curve by the constrained
//! finite strip method (cFSM) and says which state each mode is in ([`Mode`]).

mod cache;
mod strip;

pub use cache::Cache;

use crate::{InvalidSection, Section};
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error(transparent)]
    Section(#[from] InvalidSection),
    #[error("invalid elastic constants: {0}")]
    Elastic(&'static str),
    #[error("finite strip analysis failed: {0}")]
    Analysis(String),
}

/// Young's modulus (Pa) and Poisson's ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elastic {
    pub e: f64,
    pub nu: f64,
}

impl Elastic {
    fn validate(self) -> Result<(), Error> {
        if !(self.e.is_finite() && self.e > 0.0) {
            return Err(Error::Elastic("Young's modulus must be positive"));
        }
        if !(self.nu >= 0.0 && self.nu < 0.5) {
            return Err(Error::Elastic("Poisson's ratio must be from 0 to 0.5"));
        }
        Ok(())
    }
}

/// The type of loading, each with a stress distribution of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Loading {
    Compression,
    MajorBending,
    /// Bending about the minor axis with the web in compression and the lips in tension.
    MinorBendingWebCompressed,
    /// Bending about the minor axis with the lips (or the free edges) in compression.
    MinorBendingLipsCompressed,
}

impl Loading {
    pub const ALL: [Loading; 4] = [
        Loading::Compression,
        Loading::MajorBending,
        Loading::MinorBendingWebCompressed,
        Loading::MinorBendingLipsCompressed,
    ];
}

/// The two buckling modes of the cross-section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ModeKind {
    Local,
    Distortional,
}

/// What the finite strip method says about one buckling mode.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mode {
    /// The critical load (N) or moment (N·m), its half-wavelength (m) and where it came from.
    Computed {
        critical: f64,
        half_wavelength: f64,
        source: Source,
    },
    /// The section does not have this mode under this loading.
    NotApplicable { reason: NotApplicable },
    /// The mode exists or may exist, but no validated value is available.
    Undetermined { reason: Undetermined },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A minimum of the signature curve.
    Minimum,
    /// The signature curve at the half-wavelength found with only this mode allowed.
    ConstrainedLength,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotApplicable {
    /// A plain channel has no stiffened flange to distort (NBR 14762, 9.3).
    PlainChannel,
    /// Bending about the minor axis with the web compressed: the lips are in tension.
    LipsInTension,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undetermined {
    /// The signature curve has no minimum of this mode, and the section is outside the range in
    /// which the value that replaces it was validated ([`Analysis::distortional_estimate`]).
    NotValidated,
    /// Neither the signature curve nor the curve of this mode alone has a minimum.
    NoMinimum,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ElasticBuckling {
    pub local: Mode,
    pub distortional: Mode,
}

/// The lowest critical load (N) or moment (N·m) of the section at one half-wavelength (m).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point {
    pub half_wavelength: f64,
    pub critical: f64,
}

/// How much each class of deformation takes part in a buckling shape, as fractions of 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Participation {
    pub global: f64,
    pub distortional: f64,
    pub local: f64,
    pub other: f64,
}

impl Participation {
    /// The mode is named after the larger of the local and distortional shares.
    pub fn kind(&self) -> ModeKind {
        if self.distortional > self.local {
            ModeKind::Distortional
        } else {
            ModeKind::Local
        }
    }
}

/// A minimum of the signature curve.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Minimum {
    pub at: Point,
    pub participation: Participation,
}

/// The signature curve of a section under one loading, and what was read from it.
#[derive(Debug, Clone, PartialEq)]
pub struct Analysis {
    pub curve: Vec<Point>,
    pub minima: Vec<Minimum>,
    pub buckling: ElasticBuckling,
    /// When the curve has no distortional minimum: its value at the half-wavelength of the
    /// distortional mode alone. [`ElasticBuckling::distortional`] takes it only in the range in
    /// which it was validated (RFC 0020, 3.3), and is `Undetermined` outside it.
    pub distortional_estimate: Option<Point>,
}

/// Computes the signature curve and the state of the two modes. It takes tenths of a second:
/// use a [`Cache`] when the same section is asked for again.
pub fn analyse(section: Section, elastic: Elastic, loading: Loading) -> Result<Analysis, Error> {
    section.validate()?;
    elastic.validate()?;
    let strips = strip::Strips::new(section, elastic, loading);
    let curve = strips.signature_curve()?;
    let minima = strips.minima(&curve)?;
    let lowest = |kind| {
        minima
            .iter()
            .filter(|m| m.participation.kind() == kind)
            .map(|m| m.at)
            .min_by(|a, b| a.critical.total_cmp(&b.critical))
    };

    let local = match lowest(ModeKind::Local) {
        Some(at) => computed(at, Source::Minimum),
        None => match strips.at_constrained_length(ModeKind::Local)? {
            Some(at) => computed(at, Source::ConstrainedLength),
            None => undetermined(Undetermined::NoMinimum),
        },
    };

    let mut distortional_estimate = None;
    let distortional = match lowest(ModeKind::Distortional) {
        Some(at) => computed(at, Source::Minimum),
        None => {
            distortional_estimate = strips.at_constrained_length(ModeKind::Distortional)?;
            match (distortional_estimate, exempt(section, loading)) {
                (Some(at), _) if validated(section, elastic, loading) => {
                    computed(at, Source::ConstrainedLength)
                }
                (Some(_), _) => undetermined(Undetermined::NotValidated),
                (None, Some(reason)) => Mode::NotApplicable { reason },
                (None, None) => undetermined(Undetermined::NoMinimum),
            }
        }
    };

    let curve = curve
        .iter()
        .filter_map(|p| Some(strip::point(p.length, *p.load_factors.first()?)))
        .collect();
    Ok(Analysis {
        curve,
        minima,
        buckling: ElasticBuckling {
            local,
            distortional,
        },
        distortional_estimate,
    })
}

/// The range of the shell reference of RFC 0020, 3.3 (`tools/shell_reference`): lipped channels in
/// uniform compression with a 300 mm web, flanges from 85 to 100 mm, 25 mm lips, t from 2.00 to
/// 4.75 mm and an inner radius t. Young's modulus only scales the loads; Poisson's ratio is 0.3.
fn validated(section: Section, elastic: Elastic, loading: Loading) -> bool {
    /// A thousandth of a millimetre, for the rounding of the dimensions.
    const ROUNDING: f64 = 1e-6;
    let Section::LippedChannel { h, b, d, t, r } = section else {
        return false;
    };
    let is = |x: f64, value: f64| (x - value).abs() < ROUNDING;
    let within = |x: f64, from: f64, to: f64| x > from - ROUNDING && x < to + ROUNDING;
    loading == Loading::Compression
        && (elastic.nu - 0.3).abs() < 1e-9
        && is(h, 0.300)
        && within(b, 0.085, 0.100)
        && is(d, 0.025)
        && within(t, 0.002, 0.00475)
        && is(r, t)
}

/// The cases in which a missing distortional mode means that the section does not have it.
fn exempt(section: Section, loading: Loading) -> Option<NotApplicable> {
    match (section, loading) {
        (Section::Channel { .. }, _) => Some(NotApplicable::PlainChannel),
        (Section::LippedChannel { .. }, Loading::MinorBendingWebCompressed) => {
            Some(NotApplicable::LipsInTension)
        }
        _ => None,
    }
}

fn computed(at: Point, source: Source) -> Mode {
    Mode::Computed {
        critical: at.critical,
        half_wavelength: at.half_wavelength,
        source,
    }
}

fn undetermined(reason: Undetermined) -> Mode {
    Mode::Undetermined { reason }
}
