use thiserror::Error;

/// The dimensions do not describe a section; the text says why.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("invalid section: {0}")]
pub struct InvalidSection(pub &'static str);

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

impl Section {
    /// h, b, d, t and r; d is zero in a plain channel.
    pub(crate) fn dimensions(self) -> [f64; 5] {
        match self {
            Section::Channel { h, b, t, r } => [h, b, 0.0, t, r],
            Section::LippedChannel { h, b, d, t, r } => [h, b, d, t, r],
        }
    }

    pub(crate) fn validate(self) -> Result<(), InvalidSection> {
        let [h, b, d, t, r] = self.dimensions();
        let lipped = matches!(self, Section::LippedChannel { .. });
        if ![h, b, d, t, r].iter().all(|x| x.is_finite()) {
            return Err(InvalidSection("a dimension is not a finite number"));
        }
        if t <= 0.0 || r < 0.0 {
            return Err(InvalidSection(
                "the thickness must be positive and the corner radius not negative",
            ));
        }
        let corner = r + t;
        if h <= 2.0 * corner {
            return Err(InvalidSection("the web has no flat part"));
        }
        if b <= if lipped { 2.0 * corner } else { corner } {
            return Err(InvalidSection("the flange has no flat part"));
        }
        if lipped && d <= corner {
            return Err(InvalidSection("the lip has no flat part"));
        }
        if lipped && 2.0 * d >= h {
            return Err(InvalidSection("the lips meet"));
        }
        Ok(())
    }
}
