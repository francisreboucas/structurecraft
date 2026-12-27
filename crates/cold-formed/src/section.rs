use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Error)]
pub enum Error {
    #[error("invalid section: {0}")]
    Section(&'static str),
    #[error("invalid elastic constants: {0}")]
    Elastic(&'static str),
    #[error("finite strip analysis failed: {0}")]
    Analysis(String),
}

/// A cold-formed section. Dimensions are out to out, in metres; `r` is the inner corner radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Section {
    Channel {
        h: f64,
        b: f64,
        t: f64,
        r: f64,
    },
    LippedChannel {
        h: f64,
        b: f64,
        d: f64,
        t: f64,
        r: f64,
    },
}

/// Young's modulus (Pa) and Poisson's ratio.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Elastic {
    pub e: f64,
    pub nu: f64,
}

impl Section {
    /// h, b, d, t and r; d is zero in a plain channel.
    pub(crate) fn dimensions(self) -> [f64; 5] {
        match self {
            Section::Channel { h, b, t, r } => [h, b, 0.0, t, r],
            Section::LippedChannel { h, b, d, t, r } => [h, b, d, t, r],
        }
    }

    pub(crate) fn validate(self) -> Result<(), Error> {
        let [h, b, d, t, r] = self.dimensions();
        let lipped = matches!(self, Section::LippedChannel { .. });
        if ![h, b, d, t, r].iter().all(|x| x.is_finite()) {
            return Err(Error::Section("a dimension is not a finite number"));
        }
        if t <= 0.0 || r < 0.0 {
            return Err(Error::Section(
                "the thickness must be positive and the corner radius not negative",
            ));
        }
        let corner = r + t;
        if h <= 2.0 * corner {
            return Err(Error::Section("the web has no flat part"));
        }
        if b <= if lipped { 2.0 * corner } else { corner } {
            return Err(Error::Section("the flange has no flat part"));
        }
        if lipped && d <= corner {
            return Err(Error::Section("the lip has no flat part"));
        }
        if lipped && 2.0 * d >= h {
            return Err(Error::Section("the lips meet"));
        }
        Ok(())
    }
}

impl Elastic {
    pub(crate) fn validate(self) -> Result<(), Error> {
        if !(self.e.is_finite() && self.e > 0.0) {
            return Err(Error::Elastic("Young's modulus must be positive"));
        }
        if !(self.nu >= 0.0 && self.nu < 0.5) {
            return Err(Error::Elastic("Poisson's ratio must be from 0 to 0.5"));
        }
        Ok(())
    }
}
