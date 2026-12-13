//! Plane trusses for the truss wizard: the outline (parallel chords, gable or mono-pitch), the
//! web (Pratt, Howe, Warren, Warren with verticals) and where it stands (the bottom chord
//! between two points, in the vertical plane through them).
//!
//! The members are cut at every joint, so the chords and the web share their nodes and the
//! analysis sees one connected truss.

use serde::{Deserialize, Serialize};

/// The outline of the truss.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrussShape {
    /// Top chord parallel to the bottom one.
    #[default]
    Parallel,
    /// Two slopes meeting at mid-span (roof truss).
    Gable,
    /// One slope, rising from the start to the end.
    Mono,
}

/// How the web fills the panels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrussWeb {
    /// Verticals, diagonals sloping down towards mid-span.
    #[default]
    Pratt,
    /// Verticals, diagonals sloping up towards mid-span.
    Howe,
    /// Diagonals alternating, no verticals but at the ends and the ridge.
    Warren,
    /// Diagonals alternating, a vertical at every joint.
    WarrenVerticals,
}

impl TrussShape {
    pub const ALL: [TrussShape; 3] = [Self::Parallel, Self::Gable, Self::Mono];
    pub fn key(self) -> &'static str {
        match self {
            Self::Parallel => "ui.truss.shape_parallel",
            Self::Gable => "ui.truss.shape_gable",
            Self::Mono => "ui.truss.shape_mono",
        }
    }
}

impl TrussWeb {
    pub const ALL: [TrussWeb; 4] = [Self::Pratt, Self::Howe, Self::Warren, Self::WarrenVerticals];
    pub fn key(self) -> &'static str {
        match self {
            Self::Pratt => "ui.truss.web_pratt",
            Self::Howe => "ui.truss.web_howe",
            Self::Warren => "ui.truss.web_warren",
            Self::WarrenVerticals => "ui.truss.web_warren_verticals",
        }
    }
}

/// What a member of the truss is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Role {
    Top,
    Bottom,
    Diagonal,
    Vertical,
}

/// The outline and the web, in the truss's own plane.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TrussSpec {
    pub shape: TrussShape,
    pub web: TrussWeb,
    /// Height at mid-span (parallel: everywhere; mono: at the end) (m).
    pub height: f64,
    /// Height at the ends (gable: both; mono: the start) (m); 0 brings the chords together.
    pub end_height: f64,
    /// Panels along the span.
    pub panels: usize,
}

/// A member in the truss's plane: x along the span from the start, y up from the bottom chord.
pub type Member2 = (Role, [f64; 2], [f64; 2]);

/// A member in the model: (role, start, end) (m).
pub type Member3 = (Role, [f64; 3], [f64; 3]);

const EPS: f64 = 1e-6;

impl TrussSpec {
    /// Height of the top chord at `x` over a span `l`.
    fn top(&self, x: f64, l: f64) -> f64 {
        match self.shape {
            TrussShape::Parallel => self.height,
            TrussShape::Gable => {
                let t = 1.0 - (2.0 * x / l - 1.0).abs();
                self.end_height + (self.height - self.end_height) * t
            }
            TrussShape::Mono => self.end_height + (self.height - self.end_height) * x / l,
        }
    }

    /// Why the spec cannot make a truss over a span `l` (a translation key).
    pub fn check(&self, l: f64) -> Result<(), &'static str> {
        if l < 0.5 {
            return Err("ui.truss.err_span");
        }
        if self.height <= 0.05 || self.end_height < 0.0 {
            return Err("ui.truss.err_height");
        }
        if self.shape != TrussShape::Parallel && self.end_height >= self.height {
            return Err("ui.truss.err_end_height");
        }
        if self.panels < 2 || self.panels > 200 {
            return Err("ui.truss.err_panels");
        }
        let warren = matches!(self.web, TrussWeb::Warren | TrussWeb::WarrenVerticals);
        if (warren || self.shape == TrussShape::Gable) && !self.panels.is_multiple_of(2) {
            return Err("ui.truss.err_panels_even");
        }
        Ok(())
    }

    /// The members over a span `l`, in the truss's plane.
    pub fn members(&self, l: f64) -> Result<Vec<Member2>, &'static str> {
        self.check(l)?;
        let n = self.panels;
        let x = |i: usize| l * i as f64 / n as f64;
        let b = |i: usize| [x(i), 0.0];
        let t = |i: usize| [x(i), self.top(x(i), l)];
        let warren = matches!(self.web, TrussWeb::Warren | TrussWeb::WarrenVerticals);
        let ridge = (self.shape == TrussShape::Gable).then_some(n / 2);
        // the joints of the top chord: all of them, but in a Warren only those the web reaches
        // (odd ones), the ends and the ridge
        let on_top = |i: usize| {
            !warren
                || self.web == TrussWeb::WarrenVerticals
                || i % 2 == 1
                || i == 0
                || i == n
                || Some(i) == ridge
        };
        // likewise the bottom chord's: in a Warren the web reaches the even ones (and the ridge)
        let on_bottom = |i: usize| {
            !warren
                || self.web == TrussWeb::WarrenVerticals
                || i.is_multiple_of(2)
                || Some(i) == ridge
        };
        let mut out: Vec<Member2> = vec![];
        let mut add = |role: Role, a: [f64; 2], c: [f64; 2]| {
            let same =
                |p: [f64; 2], q: [f64; 2]| (p[0] - q[0]).abs() < EPS && (p[1] - q[1]).abs() < EPS;
            if same(a, c) {
                return;
            }
            if out
                .iter()
                .any(|(_, p, q)| (same(*p, a) && same(*q, c)) || (same(*p, c) && same(*q, a)))
            {
                return;
            }
            out.push((role, a, c));
        };
        let bottoms: Vec<usize> = (0..=n).filter(|i| on_bottom(*i)).collect();
        for w in bottoms.windows(2) {
            add(Role::Bottom, b(w[0]), b(w[1]));
        }
        let tops: Vec<usize> = (0..=n).filter(|i| on_top(*i)).collect();
        for w in tops.windows(2) {
            add(Role::Top, t(w[0]), t(w[1]));
        }
        // verticals
        for i in 0..=n {
            let wanted = match self.web {
                TrussWeb::Pratt | TrussWeb::Howe | TrussWeb::WarrenVerticals => true,
                TrussWeb::Warren => i == 0 || i == n || Some(i) == ridge,
            };
            if wanted {
                add(Role::Vertical, b(i), t(i));
            }
        }
        // diagonals
        for i in 0..n {
            let left = 2 * i + 1 < n; // the panel lies left of mid-span
            let down_inwards = match self.web {
                // top at the outer joint, bottom at the inner one
                TrussWeb::Pratt => left,
                TrussWeb::Howe => !left,
                TrussWeb::Warren | TrussWeb::WarrenVerticals => i % 2 == 1,
            };
            if down_inwards {
                add(Role::Diagonal, t(i), b(i + 1));
            } else {
                add(Role::Diagonal, b(i), t(i + 1));
            }
        }
        Ok(out)
    }
}

/// The truss over the bottom chord from `start` to `end`, standing in the vertical plane
/// through them: (role, start, end) in model coordinates (m).
pub fn place(
    spec: &TrussSpec,
    start: [f64; 3],
    end: [f64; 3],
) -> Result<Vec<Member3>, &'static str> {
    let d = [end[0] - start[0], end[1] - start[1], end[2] - start[2]];
    let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    if l < 0.5 {
        return Err("ui.truss.err_span");
    }
    let u = [d[0] / l, d[1] / l, d[2] / l];
    // up: the vertical made square to the span
    let w = [-u[2] * u[0], -u[2] * u[1], 1.0 - u[2] * u[2]];
    let wl = (w[0] * w[0] + w[1] * w[1] + w[2] * w[2]).sqrt();
    if wl < 0.2 {
        return Err("ui.truss.err_vertical");
    }
    let w = [w[0] / wl, w[1] / wl, w[2] / wl];
    let to3 = |p: [f64; 2]| {
        [
            start[0] + u[0] * p[0] + w[0] * p[1],
            start[1] + u[1] * p[0] + w[1] * p[1],
            start[2] + u[2] * p[0] + w[2] * p[1],
        ]
    };
    Ok(spec
        .members(l)?
        .into_iter()
        .map(|(r, a, b)| (r, to3(a), to3(b)))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(shape: TrussShape, web: TrussWeb, panels: usize, end_height: f64) -> TrussSpec {
        TrussSpec {
            shape,
            web,
            height: 2.0,
            end_height,
            panels,
        }
    }

    fn count(m: &[Member2], r: Role) -> usize {
        m.iter().filter(|x| x.0 == r).count()
    }

    /// Every joint is reached by at least two members, and the truss is statically
    /// determinate or better as a pinned plane truss: m + 3 >= 2 j.
    fn stable(m: &[Member2]) {
        let mut joints: Vec<[f64; 2]> = vec![];
        let key = |p: [f64; 2], js: &mut Vec<[f64; 2]>| {
            if let Some(i) = js
                .iter()
                .position(|q| (q[0] - p[0]).abs() < 1e-9 && (q[1] - p[1]).abs() < 1e-9)
            {
                i
            } else {
                js.push(p);
                js.len() - 1
            }
        };
        let mut deg = vec![0usize; 0];
        for (_, a, b) in m {
            for p in [*a, *b] {
                let i = key(p, &mut joints);
                if deg.len() <= i {
                    deg.resize(i + 1, 0);
                }
                deg[i] += 1;
            }
        }
        assert!(
            deg.iter().all(|d| *d >= 2),
            "a joint with one member: {deg:?}"
        );
        // a joint held by two members in line is a hinge in a straight bar: a mechanism
        for (j, p) in joints.iter().enumerate() {
            if deg[j] != 2 {
                continue;
            }
            let dirs: Vec<[f64; 2]> = m
                .iter()
                .filter_map(|(_, a, b)| {
                    let at =
                        |q: &[f64; 2]| (q[0] - p[0]).abs() < 1e-9 && (q[1] - p[1]).abs() < 1e-9;
                    if at(a) {
                        Some([b[0] - a[0], b[1] - a[1]])
                    } else if at(b) {
                        Some([a[0] - b[0], a[1] - b[1]])
                    } else {
                        None
                    }
                })
                .collect();
            let cross = dirs[0][0] * dirs[1][1] - dirs[0][1] * dirs[1][0];
            assert!(cross.abs() > 1e-9, "two members in line at {p:?}");
        }
        assert!(
            m.len() + 3 >= 2 * joints.len(),
            "m={} j={}",
            m.len(),
            joints.len()
        );
    }

    #[test]
    fn pratt_parallel() {
        let m = spec(TrussShape::Parallel, TrussWeb::Pratt, 6, 0.0)
            .members(12.0)
            .unwrap();
        assert_eq!(count(&m, Role::Bottom), 6);
        assert_eq!(count(&m, Role::Top), 6);
        assert_eq!(count(&m, Role::Vertical), 7);
        assert_eq!(count(&m, Role::Diagonal), 6);
        // left half: top outside, bottom inside
        assert!(m.contains(&(Role::Diagonal, [0.0, 2.0], [2.0, 0.0])));
        assert!(m.contains(&(Role::Diagonal, [10.0, 0.0], [12.0, 2.0])));
        stable(&m);
    }

    #[test]
    fn howe_mirrors_pratt() {
        let m = spec(TrussShape::Parallel, TrussWeb::Howe, 6, 0.0)
            .members(12.0)
            .unwrap();
        assert!(m.contains(&(Role::Diagonal, [0.0, 0.0], [2.0, 2.0])));
        stable(&m);
    }

    #[test]
    fn warren_skips_even_top_joints() {
        let m = spec(TrussShape::Parallel, TrussWeb::Warren, 6, 0.0)
            .members(12.0)
            .unwrap();
        assert_eq!(count(&m, Role::Diagonal), 6);
        assert_eq!(count(&m, Role::Vertical), 2);
        // bottom joints: 0, 2, 4, 6
        assert_eq!(count(&m, Role::Bottom), 3);
        // top joints: 0, 1, 3, 5, 6
        assert_eq!(count(&m, Role::Top), 4);
        stable(&m);
        let mv = spec(TrussShape::Parallel, TrussWeb::WarrenVerticals, 6, 0.0)
            .members(12.0)
            .unwrap();
        assert_eq!(count(&mv, Role::Vertical), 7);
        stable(&mv);
    }

    #[test]
    fn gable_meets_at_the_supports() {
        for web in TrussWeb::ALL {
            let m = spec(TrussShape::Gable, web, 8, 0.0).members(16.0).unwrap();
            // the chords meet at the ends: no zero-length vertical there
            assert!(!m.iter().any(|(r, a, b)| *r == Role::Vertical && a == b));
            assert!(
                m.iter()
                    .any(|(r, _, b)| *r == Role::Top && *b == [8.0, 2.0])
            );
            stable(&m);
        }
    }

    #[test]
    fn mono_rises_to_the_end() {
        let m = spec(TrussShape::Mono, TrussWeb::Pratt, 5, 0.5)
            .members(10.0)
            .unwrap();
        assert!(m.contains(&(Role::Vertical, [10.0, 0.0], [10.0, 2.0])));
        assert!(m.contains(&(Role::Vertical, [0.0, 0.0], [0.0, 0.5])));
        stable(&m);
    }

    #[test]
    fn rejects_bad_specs() {
        assert_eq!(
            spec(TrussShape::Parallel, TrussWeb::Warren, 5, 0.0).members(10.0),
            Err("ui.truss.err_panels_even")
        );
        assert_eq!(
            spec(TrussShape::Gable, TrussWeb::Pratt, 6, 3.0).members(10.0),
            Err("ui.truss.err_end_height")
        );
        assert!(
            spec(TrussShape::Parallel, TrussWeb::Pratt, 1, 0.0)
                .members(10.0)
                .is_err()
        );
    }

    #[test]
    fn placed_in_the_vertical_plane() {
        let s = spec(TrussShape::Parallel, TrussWeb::Pratt, 4, 0.0);
        let m = place(&s, [0.0, 0.0, 3.0], [0.0, 8.0, 3.0]).unwrap();
        assert!(
            m.iter()
                .all(|(_, a, b)| a[0].abs() < 1e-12 && b[0].abs() < 1e-12)
        );
        let top = m
            .iter()
            .filter(|x| x.0 == Role::Top)
            .flat_map(|x| [x.1[2], x.2[2]]);
        assert!(top.into_iter().all(|z| (z - 5.0).abs() < 1e-9));
        assert!(place(&s, [0.0, 0.0, 0.0], [0.0, 0.0, 8.0]).is_err());
    }

    #[test]
    fn default_sections_parse() {
        for d in crate::app::truss_wizard::DEFAULT_SECTIONS {
            assert!(
                app_api::core_bim::ParametricSection::parse(d).is_some(),
                "{d}"
            );
        }
    }
}
