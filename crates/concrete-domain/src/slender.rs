//! First-order end moments of columns for the second-order (slenderness) methods of the codes.
//! Assumes braced (non-sway) columns with an effective length equal to the member length unless
//! the element sets `concrete.column_design` = {"k_major": .., "k_minor": ..}.

use analysis_engine::MemberResult;
use core_bim::Element;
use serde::{Deserialize, Serialize};

pub const DESIGN_EXT: &str = "concrete.column_design";

/// Effective length factors about the major and minor axes (1.0 when unset).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub struct ColumnDesign {
    #[serde(default)]
    pub k_major: Option<f64>,
    #[serde(default)]
    pub k_minor: Option<f64>,
}

impl ColumnDesign {
    pub fn get(e: &Element) -> Self {
        e.ext
            .get(DESIGN_EXT)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }
    /// Effective length about one axis.
    pub fn le(&self, length: f64, major: bool) -> f64 {
        let k = if major { self.k_major } else { self.k_minor };
        k.unwrap_or(1.0) * length
    }
    pub fn is_default(&self) -> bool {
        self.k_major.is_none() && self.k_minor.is_none()
    }
}

/// First-order moments of one axis in one combination.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndMoments {
    /// The larger end moment in magnitude (≥ 0).
    pub ma: f64,
    /// MB/MA with the internal-moment sign: positive in single curvature, negative in double.
    pub ratio: f64,
    /// Largest magnitude anywhere along the member (≥ ma).
    pub envelope: f64,
}

impl EndMoments {
    /// The equivalent first-order moment max(0.6·MA + 0.4·MB, 0.4·MA) used by NBR 6118 (αb),
    /// EN 1992-1-1 (M0e) and IS 456 (39.7.1, note 1) for braced columns.
    pub fn equivalent(&self) -> f64 {
        (0.6 + 0.4 * self.ratio).max(0.4) * self.ma
    }
}

/// End moments about the major (strong, `mz`) or minor (`my`) axis. Without stations (solvers
/// that only give extremes) the envelope is taken at both ends in single curvature (conservative).
pub fn end_moments(r: &MemberResult, major: bool) -> EndMoments {
    let m = |s: &analysis_engine::Station| if major { s.mz } else { s.my };
    let envelope_fallback = if major {
        r.m_pos.abs().max(r.m_neg.abs())
    } else {
        r.m_minor.abs()
    };
    match (r.stations.first(), r.stations.last()) {
        (Some(a), Some(b)) if r.stations.len() >= 2 => {
            let (m0, m1) = (m(a), m(b));
            let (big, small) = if m0.abs() >= m1.abs() {
                (m0, m1)
            } else {
                (m1, m0)
            };
            let envelope = r
                .stations
                .iter()
                .map(|s| m(s).abs())
                .fold(big.abs(), f64::max);
            let ratio = if big.abs() > 1e-9 { small / big } else { 1.0 };
            EndMoments {
                ma: big.abs(),
                ratio,
                envelope,
            }
        }
        _ => EndMoments {
            ma: envelope_fallback,
            ratio: 1.0,
            envelope: envelope_fallback,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equivalent_moment_bounds() {
        let single = EndMoments {
            ma: 10.0,
            ratio: 1.0,
            envelope: 10.0,
        };
        let double = EndMoments {
            ma: 10.0,
            ratio: -1.0,
            envelope: 10.0,
        };
        assert!((single.equivalent() - 10.0).abs() < 1e-12);
        assert!((double.equivalent() - 4.0).abs() < 1e-12);
    }
}
