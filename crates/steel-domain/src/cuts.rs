//! Copes and cuts of member ends (RFC 0010 §6): a beam framing into the web of another beam
//! is coped where its flanges would run into the supporting flanges, or has its flanges cut
//! back; the sizes follow the detailing table's clearances.

use serde::{Deserialize, Serialize};

use crate::detailing::DetailRules;

/// One cope (top or bottom) of a connection: computed from the sections (`auto`, the
/// default), left out (`none`), or fixed by the user.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CopeSpec {
    #[default]
    #[serde(with = "auto")]
    Auto,
    #[serde(with = "none")]
    None,
    Fixed {
        /// Depth from the flange's outer face (m).
        depth: f64,
        /// Length from the support's web face (m).
        length: f64,
    },
}

/// What a beam framing into a beam's web loses at its end.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CopeKind {
    /// The flange and part of the web cut away, a rectangle with a rounded corner.
    #[default]
    Cope,
    /// Only the flanges cut back flush with the supporting flanges' tips, the web left full
    /// depth (a beam that fits between the supporting flanges).
    FlangeCut,
}

/// The copes of a connection (`"cope": {"top": "auto", "bottom": "none"}`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Copes {
    #[serde(default, skip_serializing_if = "is_auto")]
    pub top: CopeSpec,
    #[serde(default, skip_serializing_if = "is_auto")]
    pub bottom: CopeSpec,
    #[serde(default, skip_serializing_if = "is_cope")]
    pub kind: CopeKind,
}

fn is_auto(c: &CopeSpec) -> bool {
    *c == CopeSpec::Auto
}

fn is_cope(k: &CopeKind) -> bool {
    *k == CopeKind::Cope
}

impl Copes {
    /// No copes at all.
    pub const NONE: Copes = Copes {
        top: CopeSpec::None,
        bottom: CopeSpec::None,
        kind: CopeKind::Cope,
    };

    pub fn is_none(&self) -> bool {
        self.top == CopeSpec::None && self.bottom == CopeSpec::None
    }
}

/// The section of a member at a joint, its heights measured in the supported member's frame
/// (m): the outer faces of its top and bottom flanges, flange thickness, root radius, flange
/// width and web thickness.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct JointSection {
    pub top: f64,
    pub bottom: f64,
    pub tf: f64,
    pub r: f64,
    pub bf: f64,
    pub tw: f64,
}

/// A cope's size (m): depth from the coped flange's outer face, length from the supporting
/// web's face.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CopeSize {
    pub depth: f64,
    pub length: f64,
}

fn round_up(v: f64, step: f64) -> f64 {
    if step <= 0.0 {
        v
    } else {
        (v / step - 1e-9).ceil() * step
    }
}

/// The top and bottom copes of beam `b` framing into the web of `s` (RFC 0010 §6.1): a top
/// cope when b's top is above the underside of s's top flange plus its root radius, as deep
/// as reaches the vertical clearance below that fillet and as long as half s's flange outside
/// its web plus the horizontal clearance, both rounded up; the bottom one likewise.
pub fn cope_sizes(
    b: &JointSection,
    s: &JointSection,
    copes: &Copes,
    rules: &DetailRules,
) -> (Option<CopeSize>, Option<CopeSize>) {
    let mm = |v: f64| v * 1e-3;
    let step = mm(rules.cope_round);
    let length = round_up(s.bf / 2.0 - s.tw / 2.0 + mm(rules.cope_horizontal), step);
    let auto_top = {
        let limit = s.top - s.tf - s.r;
        (b.top > limit + 1e-9).then(|| CopeSize {
            depth: round_up(b.top - (s.top - s.tf) + s.r + mm(rules.cope_vertical), step),
            length,
        })
    };
    let auto_bottom = {
        let limit = s.bottom + s.tf + s.r;
        (b.bottom < limit - 1e-9).then(|| CopeSize {
            depth: round_up(
                (s.bottom + s.tf) - b.bottom + s.r + mm(rules.cope_vertical),
                step,
            ),
            length,
        })
    };
    let pick = |spec: CopeSpec, auto: Option<CopeSize>| match spec {
        CopeSpec::Auto => auto,
        CopeSpec::None => None,
        CopeSpec::Fixed { depth, length } => Some(CopeSize { depth, length }),
    };
    (pick(copes.top, auto_top), pick(copes.bottom, auto_bottom))
}

/// A weld access hole in a web next to a flange welded through (m): length along the member,
/// height down the web, and the radius of its end (RFC 0010 §5.4).
pub fn access_hole(tw: f64, rules: &DetailRules) -> (f64, f64, f64) {
    let mm = |v: f64| v * 1e-3;
    (
        (rules.access_length_tw * tw).max(mm(rules.access_length)),
        tw.max(mm(rules.access_height)),
        mm(rules.access_radius),
    )
}

mod auto {
    pub fn serialize<S: serde::Serializer>(s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str("auto")
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
        let v = String::deserialize(d)?;
        if v == "auto" {
            Ok(())
        } else {
            Err(serde::de::Error::custom("expected \"auto\""))
        }
    }
    use serde::Deserialize;
}

mod none {
    pub fn serialize<S: serde::Serializer>(s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str("none")
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<(), D::Error> {
        let v = String::deserialize(d)?;
        if v == "none" {
            Ok(())
        } else {
            Err(serde::de::Error::custom("expected \"none\""))
        }
    }
    use serde::Deserialize;
}

#[cfg(test)]
mod tests {
    use super::*;

    // W310×38.7 and W530×85 (m); r taken as the shapes' root radii
    const W310: (f64, f64, f64, f64, f64) = (0.310, 0.165, 0.0058, 0.0097, 0.008);
    const W530: (f64, f64, f64, f64, f64) = (0.535, 0.166, 0.0103, 0.0165, 0.013);

    fn at(sec: (f64, f64, f64, f64, f64), top: f64) -> JointSection {
        let (d, bf, tw, tf, r) = sec;
        JointSection {
            top,
            bottom: top - d,
            tf,
            r,
            bf,
            tw,
        }
    }

    /// RFC 0010 §12: a W310 into a W530 at the same top is coped at the top only; into a W310
    /// at the same top, at the top and the bottom.
    #[test]
    fn copes_of_beams_at_the_same_top() {
        let rules = DetailRules::default();
        let b = at(W310, 0.0);
        let (top, bottom) = cope_sizes(&b, &at(W530, 0.0), &Copes::default(), &rules);
        let top = top.unwrap();
        // depth: 16.5 + 13 + 6 = 35.5 → 40 mm; length: 83 − 5.15 + 12 = 89.85 → 90 mm
        assert!((top.depth - 0.040).abs() < 1e-9, "{}", top.depth);
        assert!((top.length - 0.090).abs() < 1e-9, "{}", top.length);
        assert!(bottom.is_none());
        let (top, bottom) = cope_sizes(&b, &at(W310, 0.0), &Copes::default(), &rules);
        // 9.7 + 8 + 6 = 23.7 → 25 mm at both flanges
        assert!((top.unwrap().depth - 0.025).abs() < 1e-9);
        assert!((bottom.unwrap().depth - 0.025).abs() < 1e-9);
        // a beam well below the top flange needs none
        let low = at(W310, -0.1);
        assert_eq!(
            cope_sizes(&low, &at(W530, 0.0), &Copes::default(), &rules),
            (None, None)
        );
    }

    #[test]
    fn copes_read_as_words_or_sizes() {
        let c: Copes =
            serde_json::from_str(r#"{"top": "none", "bottom": {"depth": 0.03, "length": 0.1}}"#)
                .unwrap();
        assert_eq!(c.top, CopeSpec::None);
        assert_eq!(
            c.bottom,
            CopeSpec::Fixed {
                depth: 0.03,
                length: 0.1
            }
        );
        let d: Copes = serde_json::from_str(r#"{"top": "auto", "kind": "flange_cut"}"#).unwrap();
        assert_eq!(d.top, CopeSpec::Auto);
        assert_eq!(d.kind, CopeKind::FlangeCut);
        assert_eq!(
            serde_json::to_value(Copes::default()).unwrap(),
            serde_json::json!({})
        );
        assert_eq!(
            serde_json::to_value(Copes::NONE).unwrap(),
            serde_json::json!({"top": "none", "bottom": "none"})
        );
    }

    #[test]
    fn access_holes_follow_the_web() {
        let rules = DetailRules::default();
        let (l, h, r) = access_hole(0.010, &rules);
        assert!(
            (l - 0.038).abs() < 1e-12 && (h - 0.019).abs() < 1e-12 && (r - 0.010).abs() < 1e-12
        );
        let (l, h, _) = access_hole(0.030, &rules);
        assert!((l - 0.045).abs() < 1e-12 && (h - 0.030).abs() < 1e-12);
    }
}
