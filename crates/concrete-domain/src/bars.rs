//! Bar shapes (RFC 0011 §3): a bar is a shape code (ISO 3766 / BS 8666) with its dimensions,
//! held as the sharp-cornered polyline of its centreline and the mandrel its corners are bent
//! round. The centreline with its arcs, the cut length and the mass follow from those.

use serde::{Deserialize, Serialize};

use crate::bending::{Hook, HookKind};

pub type P3 = [f64; 3];

fn sub(a: P3, b: P3) -> P3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: P3, b: P3) -> P3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: P3, k: f64) -> P3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: P3, b: P3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn norm(a: P3) -> f64 {
    dot(a, a).sqrt()
}
fn unit(a: P3) -> P3 {
    let n = norm(a);
    if n < 1e-15 { a } else { mul(a, 1.0 / n) }
}

/// A piece of a centreline: a straight leg or an arc through three points.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Segment {
    Line {
        from: P3,
        to: P3,
    },
    Arc {
        from: P3,
        mid: P3,
        to: P3,
        radius: f64,
        angle: f64,
    },
}

impl Segment {
    pub fn length(&self) -> f64 {
        match *self {
            Segment::Line { from, to } => norm(sub(to, from)),
            Segment::Arc { radius, angle, .. } => radius * angle,
        }
    }
}

/// ISO 3766 / BS 8666 shape codes the generators use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ShapeCode {
    /// Straight.
    #[serde(rename = "00")]
    S00,
    /// One 90° bend (L).
    #[serde(rename = "11")]
    S11,
    /// Two 90° bends the same way (U).
    #[serde(rename = "21")]
    S21,
    /// Cranked (a joggle).
    #[serde(rename = "41")]
    S41,
    /// Closed stirrup or tie with 135° hooks.
    #[serde(rename = "51")]
    S51,
    /// Closed stirrup or tie with 90° hooks lapped.
    #[serde(rename = "63")]
    S63,
    /// Bent-up bar.
    #[serde(rename = "67")]
    S67,
    /// Spiral.
    #[serde(rename = "77")]
    S77,
    /// Any other, by its centreline.
    #[serde(rename = "99")]
    S99,
}

impl ShapeCode {
    pub fn code(self) -> &'static str {
        match self {
            ShapeCode::S00 => "00",
            ShapeCode::S11 => "11",
            ShapeCode::S21 => "21",
            ShapeCode::S41 => "41",
            ShapeCode::S51 => "51",
            ShapeCode::S63 => "63",
            ShapeCode::S67 => "67",
            ShapeCode::S77 => "77",
            ShapeCode::S99 => "99",
        }
    }
    /// Closed stirrups and ties.
    pub fn is_closed(self) -> bool {
        matches!(self, ShapeCode::S51 | ShapeCode::S63)
    }
}

/// The rounding step of cut lengths (m).
pub const CUT_STEP: f64 = 0.01;

/// How one end of an open bar finishes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum End {
    /// Straight.
    Straight,
    /// A 90° leg of centreline length `len` (sharp corner to the tip) towards `dir`.
    Leg { dir: P3, len: f64 },
    /// A hook bent towards `dir` (a unit vector across the bar).
    Hook { hook: Hook, dir: P3 },
}

/// One bar.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bar {
    pub shape: ShapeCode,
    /// A, B, C… (m), out to out of the bar as the standards measure them.
    pub dims: Vec<f64>,
    pub diameter: f64,
    pub grade: String,
    /// Inside diameter of its bends (m).
    pub mandrel: f64,
    /// The centreline's sharp-cornered polyline (m); its corners are bent round the mandrel.
    pub points: Vec<P3>,
    /// End hooks (start, end) where it has them.
    #[serde(default, skip_serializing_if = "no_hooks")]
    pub hooks: [Option<Hook>; 2],
}

fn no_hooks(h: &[Option<Hook>; 2]) -> bool {
    h[0].is_none() && h[1].is_none()
}

impl Bar {
    /// A straight bar from `a` to `b` (centreline ends).
    pub fn straight(grade: &str, d: f64, a: P3, b: P3) -> Bar {
        Bar {
            shape: ShapeCode::S00,
            dims: vec![norm(sub(b, a))],
            diameter: d,
            grade: grade.into(),
            mandrel: 0.0,
            points: vec![a, b],
            hooks: [None, None],
        }
    }

    /// An open bar whose straight body runs from `a` to `b`, each end finished as given. `a`
    /// and `b` are where the body's centreline meets the end's bend (the sharp corner).
    pub fn open(grade: &str, d: f64, mandrel: f64, a: P3, b: P3, start: End, end: End) -> Bar {
        let rc = mandrel / 2.0 + d / 2.0;
        let along = unit(sub(b, a));
        // the points beyond a body end, from the corner outwards; `out` points away from the body
        let tail = |p: P3, out: P3, e: End| -> Vec<P3> {
            match e {
                End::Straight => vec![],
                End::Leg { dir, len } => vec![add(p, mul(unit(dir), len))],
                End::Hook { hook, dir } => {
                    let dir = unit(dir);
                    let r = hook.radius(d);
                    match hook.kind {
                        HookKind::Deg90 => vec![add(p, mul(dir, r + hook.extension))],
                        HookKind::Deg135 => {
                            let t = 135f64.to_radians();
                            let tail = unit(add(mul(out, t.cos()), mul(dir, t.sin())));
                            vec![add(p, mul(tail, r * (t / 2.0).tan() + hook.extension))]
                        }
                        HookKind::Deg180 => {
                            let q = add(p, mul(dir, 2.0 * r));
                            vec![q, add(q, mul(out, -(r + hook.extension)))]
                        }
                    }
                }
            }
        };
        let mut pts: Vec<P3> = tail(a, mul(along, -1.0), start);
        pts.reverse();
        pts.push(a);
        pts.push(b);
        pts.extend(tail(b, along, end));
        let legs = |e: End| {
            matches!(
                e,
                End::Leg { .. }
                    | End::Hook {
                        hook: Hook {
                            kind: HookKind::Deg90,
                            ..
                        },
                        ..
                    }
            )
        };
        let hook_of = |e: End| match e {
            End::Hook { hook, .. } if hook.kind != HookKind::Deg90 => Some(hook),
            _ => None,
        };
        let shape = match (legs(start), legs(end)) {
            (false, false) => ShapeCode::S00,
            (true, false) | (false, true) => ShapeCode::S11,
            (true, true) => {
                let side = |e: End| match e {
                    End::Leg { dir, .. } | End::Hook { dir, .. } => unit(dir),
                    End::Straight => [0.0; 3],
                };
                if dot(side(start), side(end)) > 0.5 {
                    ShapeCode::S21
                } else {
                    ShapeCode::S41
                }
            }
        };
        let mut bar = Bar {
            shape,
            dims: vec![],
            diameter: d,
            grade: grade.into(),
            mandrel: if pts.len() > 2 { mandrel } else { 0.0 },
            points: pts,
            hooks: [hook_of(start), hook_of(end)],
        };
        bar.dims = bar.open_dims();
        let _ = rc;
        bar
    }

    /// An open bar through `points` (its centreline's sharp corners), bent round `mandrel`.
    pub fn polyline(
        shape: ShapeCode,
        grade: &str,
        d: f64,
        mandrel: f64,
        points: Vec<P3>,
        hooks: [Option<Hook>; 2],
    ) -> Bar {
        let mut bar = Bar {
            shape,
            dims: vec![],
            diameter: d,
            grade: grade.into(),
            mandrel: if points.len() > 2 { mandrel } else { 0.0 },
            points,
            hooks,
        };
        bar.dims = bar.open_dims();
        bar
    }

    /// A closed stirrup or tie round a rectangle whose centreline has half sizes `hx` along
    /// `x` and `hy` along `y` about `centre`; the hooks meet at the corner at (−x, +y) and
    /// point into the core (135°, shape 51) or lap along the legs (90°, shape 63).
    #[allow(clippy::too_many_arguments)]
    pub fn closed(
        grade: &str,
        d: f64,
        centre: P3,
        x: P3,
        y: P3,
        hx: f64,
        hy: f64,
        hook: Hook,
    ) -> Bar {
        let (x, y) = (unit(x), unit(y));
        let at = |sx: f64, sy: f64| add(centre, add(mul(x, sx * hx), mul(y, sy * hy)));
        let (a, b, c, dd) = (at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0));
        let r = hook.radius(d);
        let (first, last, shape) = match hook.kind {
            HookKind::Deg90 => (
                add(dd, mul(x, r + hook.extension)),
                add(dd, mul(y, -(r + hook.extension))),
                ShapeCode::S63,
            ),
            _ => {
                let into = unit(sub(x, y));
                let l = r * (67.5f64.to_radians()).tan() + hook.extension;
                (add(dd, mul(into, l)), add(dd, mul(into, l)), ShapeCode::S51)
            }
        };
        Bar {
            shape,
            dims: vec![2.0 * hx + d, 2.0 * hy + d, hook.extension, hook.extension],
            diameter: d,
            grade: grade.into(),
            mandrel: hook.mandrel,
            points: vec![first, dd, a, b, c, dd, last],
            hooks: [Some(hook), Some(hook)],
        }
    }

    /// The outside dimensions of an open bar: its legs, each measured to the outer face of the
    /// bars it meets (half a diameter added at each bent end).
    fn open_dims(&self) -> Vec<f64> {
        let n = self.points.len();
        (0..n - 1)
            .map(|i| {
                let mut l = norm(sub(self.points[i + 1], self.points[i]));
                if i > 0 {
                    l += self.diameter / 2.0;
                }
                if i + 2 < n {
                    l += self.diameter / 2.0;
                }
                l
            })
            .collect()
    }

    /// Radius of the bends' centreline.
    pub fn bend_radius(&self) -> f64 {
        self.mandrel / 2.0 + self.diameter / 2.0
    }

    /// The centreline: straight legs and arcs round the mandrel at each corner.
    pub fn centreline(&self) -> Vec<Segment> {
        let p = &self.points;
        let n = p.len();
        if n < 2 {
            return vec![];
        }
        let r = self.bend_radius();
        let mut out = vec![];
        let mut from = p[0];
        for i in 1..n - 1 {
            let (u_in, u_out) = (unit(sub(p[i], p[i - 1])), unit(sub(p[i + 1], p[i])));
            let c = dot(u_in, u_out).clamp(-1.0, 1.0);
            let theta = c.acos();
            if theta < 1e-6 || r <= 0.0 {
                continue;
            }
            // shorten the bend where the legs are too short for it
            let half = |a: P3, b: P3, end: bool| norm(sub(a, b)) * if end { 1.0 } else { 0.5 };
            let room = half(p[i], p[i - 1], i == 1).min(half(p[i + 1], p[i], i + 2 == n));
            let rr = r.min(room / (theta / 2.0).tan());
            let t = rr * (theta / 2.0).tan();
            let s = sub(p[i], mul(u_in, t));
            let e = add(p[i], mul(u_out, t));
            let w = unit(sub(u_out, u_in));
            let centre = add(p[i], mul(w, rr / (theta / 2.0).cos()));
            let mid = sub(centre, mul(w, rr));
            if norm(sub(s, from)) > 1e-9 {
                out.push(Segment::Line { from, to: s });
            }
            out.push(Segment::Arc {
                from: s,
                mid,
                to: e,
                radius: rr,
                angle: theta,
            });
            from = e;
        }
        if norm(sub(p[n - 1], from)) > 1e-9 {
            out.push(Segment::Line { from, to: p[n - 1] });
        }
        out
    }

    /// Length of the centreline (m).
    pub fn length(&self) -> f64 {
        self.centreline().iter().map(Segment::length).sum()
    }

    /// The cut length: the centreline's length rounded up to [`CUT_STEP`].
    pub fn cut_length(&self) -> f64 {
        ((self.length() / CUT_STEP) - 1e-6).ceil() * CUT_STEP
    }

    /// Mass of one bar (kg), from its grade's nominal mass where it gives one.
    pub fn mass(&self) -> f64 {
        let per_m = crate::rebar::grade(&self.grade)
            .map(|g| g.mass_per_m(self.diameter))
            .unwrap_or_else(|| crate::rebar::mass_per_m(self.diameter));
        per_m * self.cut_length()
    }

    /// The same bar moved by `v`.
    pub fn translated(&self, v: P3) -> Bar {
        let mut b = self.clone();
        for p in &mut b.points {
            *p = add(*p, v);
        }
        b
    }

    /// The legs between the sharp corners (m) and the bend at each corner (degrees, signed
    /// in the bar's plane where it has one), for the bending machines' files.
    pub fn legs_and_bends(&self) -> (Vec<f64>, Vec<f64>) {
        let p = &self.points;
        let legs = p.windows(2).map(|w| norm(sub(w[1], w[0]))).collect();
        // the plane's normal: the first corner that turns
        let mut normal: Option<P3> = None;
        let mut bends = vec![];
        for i in 1..p.len().saturating_sub(1) {
            let (a, b) = (unit(sub(p[i], p[i - 1])), unit(sub(p[i + 1], p[i])));
            let ang = dot(a, b).clamp(-1.0, 1.0).acos().to_degrees();
            let n = cross(a, b);
            let sign = match normal {
                None if norm(n) > 1e-9 => {
                    normal = Some(unit(n));
                    1.0
                }
                Some(m) if dot(m, n) < 0.0 => -1.0,
                _ => 1.0,
            };
            bends.push(sign * ang);
        }
        (legs, bends)
    }
}

fn cross(a: P3, b: P3) -> P3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bending::{BarCode, BendUse, hook, mandrel};
    use crate::rebar::grade;

    #[test]
    fn an_l_bar_matches_bs8666() {
        // shape 11 of ϕ16 CA-50: outside A = 1.000, B = 0.300
        let ca50 = grade("CA-50").unwrap();
        let d = 0.016;
        let (m, _) = mandrel(BarCode::Nbr6118, ca50, d, BendUse::Hook);
        let a = [0.0, 0.0, 0.0];
        let b = [1.0 - d / 2.0, 0.0, 0.0];
        let bar = Bar::open(
            "CA-50",
            d,
            m,
            a,
            b,
            End::Straight,
            End::Leg {
                dir: [0.0, 1.0, 0.0],
                len: 0.3 - d / 2.0,
            },
        );
        assert_eq!(bar.shape, ShapeCode::S11);
        assert!((bar.dims[0] - 1.0).abs() < 1e-9 && (bar.dims[1] - 0.3).abs() < 1e-9);
        // BS 8666: L = A + B − 0.5 r − d, r the inside radius
        let bs = 1.0 + 0.3 - 0.5 * (m / 2.0) - d;
        assert!(
            (bar.length() - bs).abs() < CUT_STEP,
            "{} {bs}",
            bar.length()
        );
        // the centreline is a leg, a quarter circle and a leg
        let c = bar.centreline();
        assert_eq!(c.len(), 3);
        assert!(
            matches!(c[1], Segment::Arc { angle, .. } if (angle - std::f64::consts::FRAC_PI_2).abs() < 1e-9)
        );
        assert!(bar.cut_length() >= bar.length() && bar.cut_length() - bar.length() < CUT_STEP);
    }

    #[test]
    fn a_closed_stirrup_is_closed_and_its_hooks_cross() {
        let ca60 = grade("CA-60").unwrap();
        let d = 0.005;
        let h = hook(
            BarCode::Nbr6118,
            ca60,
            d,
            HookKind::Deg135,
            BendUse::Stirrup,
        );
        // a 20×40 beam with 25 mm cover: centreline 145 × 345 mm
        let (hx, hy) = (0.0725, 0.1725);
        let s = Bar::closed(
            "CA-60",
            d,
            [0.0; 3],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            hx,
            hy,
            h,
        );
        assert_eq!(s.shape, ShapeCode::S51);
        assert!((s.dims[0] - 0.150).abs() < 1e-9 && (s.dims[1] - 0.350).abs() < 1e-9);
        // the rectangle's legs less what its three 90° corners save, less the two half
        // tangents the 135° bends take at the hook corner, plus the two hooks
        let r = s.bend_radius();
        let t = r * 67.5f64.to_radians().tan();
        let expected =
            4.0 * (hx + hy) - 3.0 * (2.0 * r - r * std::f64::consts::FRAC_PI_2) - 2.0 * t
                + 2.0 * h.length(d);
        assert!(
            (s.length() - expected).abs() < 1e-9,
            "{} {expected}",
            s.length()
        );
        // its legs close: the second pass ends at the corner it started from
        assert_eq!(s.points[1], s.points[5]);
        // both tails point into the core
        for p in [s.points[0], s.points[6]] {
            assert!(p[0] > -hx && p[1] < hy);
        }
        // the hooks bend 135° and the corners 90°
        let (_, bends) = s.legs_and_bends();
        assert_eq!(bends.len(), 5);
        assert!((bends[0].abs() - 135.0).abs() < 1e-6 && (bends[4].abs() - 135.0).abs() < 1e-6);
        assert!((bends[2].abs() - 90.0).abs() < 1e-6);
    }

    #[test]
    fn hooks_and_u_bars() {
        let ca50 = grade("CA-50").unwrap();
        let d = 0.0125;
        let h = hook(BarCode::Nbr6118, ca50, d, HookKind::Deg180, BendUse::Hook);
        let bar = Bar::open(
            "CA-50",
            d,
            h.mandrel,
            [0.0; 3],
            [2.0, 0.0, 0.0],
            End::Hook {
                hook: h,
                dir: [0.0, 1.0, 0.0],
            },
            End::Hook {
                hook: h,
                dir: [0.0, 1.0, 0.0],
            },
        );
        assert_eq!(bar.shape, ShapeCode::S00);
        assert!(bar.hooks[0].is_some());
        // the body up to where each hook starts (a radius short of the sharp corner) and two
        // 180° hooks
        let expected = 2.0 - 2.0 * h.radius(d) + 2.0 * h.length(d);
        assert!(
            (bar.length() - expected).abs() < 1e-9,
            "{} {expected}",
            bar.length()
        );
        let u = Bar::open(
            "CA-50",
            d,
            h.mandrel,
            [0.0; 3],
            [2.0, 0.0, 0.0],
            End::Leg {
                dir: [0.0, 0.0, 1.0],
                len: 0.3,
            },
            End::Leg {
                dir: [0.0, 0.0, 1.0],
                len: 0.3,
            },
        );
        assert_eq!(u.shape, ShapeCode::S21);
        assert_eq!(u.dims.len(), 3);
        assert!((u.dims[1] - (2.0 + d)).abs() < 1e-9);
    }
}
