//! Brace patterns placed on a panel: the brace tool either draws one brace between two
//! clicks, or takes the four corners of a panel (in an elevation or in 3D) and fills it with
//! an X, K, V or inverted V ("A", chevron) of braces in one step.
//!
//! The four points may be clicked in any order: they are sorted around their centre in the
//! panel's plane. The panel's bottom is its lowest side; in a level panel (horizontal
//! bracing), the side from the first point clicked to the next corner.

use serde::{Deserialize, Serialize};

/// How the brace tool fills what it is given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BracePattern {
    /// One brace between two clicks.
    #[default]
    Single,
    /// Two diagonals crossing.
    X,
    /// Two braces from the ends of one side to the middle of the opposite side.
    K,
    /// From the top corners down to the middle of the bottom.
    V,
    /// Inverted V (chevron): from the bottom corners up to the middle of the top.
    A,
}

impl BracePattern {
    pub const ALL: [BracePattern; 5] = [Self::Single, Self::X, Self::K, Self::V, Self::A];

    /// Points the pattern takes: two for a single brace, the panel's four corners otherwise.
    pub fn points(self) -> usize {
        if self == Self::Single { 2 } else { 4 }
    }

    /// Translation key of its name.
    pub fn key(self) -> &'static str {
        match self {
            Self::Single => "ui.place.brace_single",
            Self::X => "ui.place.brace_x",
            Self::K => "ui.place.brace_k",
            Self::V => "ui.place.brace_v",
            Self::A => "ui.place.brace_a",
        }
    }
}

type P = [f64; 3];

fn sub(a: P, b: P) -> P {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: P, b: P) -> P {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn dot(a: P, b: P) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn len(a: P) -> f64 {
    dot(a, a).sqrt()
}
fn mid(a: P, b: P) -> P {
    [
        (a[0] + b[0]) / 2.0,
        (a[1] + b[1]) / 2.0,
        (a[2] + b[2]) / 2.0,
    ]
}

/// The points sorted around their centre in their best plane, starting with the first one
/// (`None` when they are on one line or repeat a point).
pub fn ring(pts: &[P]) -> Option<Vec<P>> {
    let n = pts.len();
    if n < 3 {
        return None;
    }
    let c = pts.iter().fold([0.0; 3], |s, p| {
        [
            s[0] + p[0] / n as f64,
            s[1] + p[1] / n as f64,
            s[2] + p[2] / n as f64,
        ]
    });
    // the normal of the largest triangle the points make
    let mut normal = [0.0; 3];
    for i in 0..n {
        for j in i + 1..n {
            for k in j + 1..n {
                let t = cross(sub(pts[j], pts[i]), sub(pts[k], pts[i]));
                if len(t) > len(normal) {
                    normal = t;
                }
            }
        }
    }
    let size = (0..n)
        .flat_map(|i| (0..n).map(move |j| (i, j)))
        .map(|(i, j)| len(sub(pts[i], pts[j])))
        .fold(0.0, f64::max);
    if len(normal) < 1e-6 * size.max(1e-9).powi(2) || size < 1e-3 {
        return None;
    }
    for i in 0..n {
        for j in i + 1..n {
            if len(sub(pts[i], pts[j])) < 1e-3 {
                return None;
            }
        }
    }
    let nz = len(normal);
    let normal = [normal[0] / nz, normal[1] / nz, normal[2] / nz];
    let u = sub(pts[0], c);
    let u = if len(u) < 1e-9 { sub(pts[1], c) } else { u };
    let v = cross(normal, u);
    let angle = |p: P| {
        let d = sub(p, c);
        dot(d, v).atan2(dot(d, u)).rem_euclid(std::f64::consts::TAU)
    };
    let mut out: Vec<(f64, P)> = pts.iter().map(|p| (angle(*p), *p)).collect();
    // the first point has angle 0; keep it first even with rounding near 2π
    out[0].0 = -1.0;
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(out.into_iter().map(|x| x.1).collect())
}

/// Why four points do not make a panel (a translation key).
pub fn check(pts: &[P; 4]) -> Result<[P; 4], &'static str> {
    let q = ring(pts).ok_or("ui.err.brace_panel_degenerate")?;
    // the farthest any corner lies from the plane of the other three
    let off = (0..4)
        .map(|i| {
            let (a, b, c) = (q[(i + 1) % 4], q[(i + 2) % 4], q[(i + 3) % 4]);
            let n = cross(sub(b, a), sub(c, a));
            dot(sub(q[i], a), n).abs() / len(n).max(1e-12)
        })
        .fold(0.0, f64::max);
    let diag = len(sub(q[2], q[0])).max(len(sub(q[3], q[1])));
    if off > (0.01 * diag).max(0.02) {
        return Err("ui.err.brace_panel_not_planar");
    }
    Ok([q[0], q[1], q[2], q[3]])
}

/// The panel's corners as (bottom start, bottom end, top end, top start).
fn corners(q: [P; 4]) -> [P; 4] {
    let mean_z = |i: usize| (q[i][2] + q[(i + 1) % 4][2]) / 2.0;
    let mut k = 0;
    for i in 1..4 {
        if mean_z(i) < mean_z(k) - 0.01 {
            k = i;
        }
    }
    [q[k], q[(k + 1) % 4], q[(k + 2) % 4], q[(k + 3) % 4]]
}

/// The braces a pattern puts in a panel, as (start, end), the lower end first.
pub fn braces(pattern: BracePattern, pts: &[P; 4]) -> Result<Vec<(P, P)>, &'static str> {
    let [b0, b1, t1, t0] = corners(check(pts)?);
    let v = match pattern {
        BracePattern::Single => return Err("ui.err.brace_panel_degenerate"),
        BracePattern::X => vec![(b0, t1), (b1, t0)],
        BracePattern::K => {
            let m = mid(b1, t1);
            vec![(b0, m), (m, t0)]
        }
        BracePattern::V => {
            let m = mid(b0, b1);
            vec![(m, t0), (m, t1)]
        }
        BracePattern::A => {
            let m = mid(t0, t1);
            vec![(b0, m), (b1, m)]
        }
    };
    Ok(v.into_iter()
        .map(|(a, b)| if b[2] < a[2] { (b, a) } else { (a, b) })
        .collect())
}

/// Draws a panel being picked: the corners clicked (numbered), the area the bracing will take
/// (the corners and the snapped point under the pointer) and, once that makes four corners,
/// the braces the pattern puts there. `to_screen` projects a model point (m) to the view.
pub fn draw_preview(
    painter: &egui::Painter,
    to_screen: &dyn Fn(P) -> Option<egui::Pos2>,
    pattern: BracePattern,
    picked: &[P],
    hover: Option<P>,
    color: egui::Color32,
) {
    use egui::{Align2, FontId, Shape, Stroke};
    let bad = egui::Color32::from_rgb(230, 80, 70);
    let mut all: Vec<P> = picked.to_vec();
    if let Some(h) = hover
        && all.len() < 4
        && !all.iter().any(|q| len(sub(*q, h)) < 1e-3)
    {
        all.push(h);
    }
    let scr = |q: &[P]| -> Option<Vec<egui::Pos2>> { q.iter().map(|p| to_screen(*p)).collect() };
    let full = all.len() == 4;
    let braces_ok = full.then(|| braces(pattern, &[all[0], all[1], all[2], all[3]]));
    let edge = match braces_ok {
        Some(Err(_)) => bad,
        _ => color,
    };
    if all.len() >= 3
        && let Some(r) = ring(&all)
        && let Some(poly) = scr(&r)
    {
        // the area, as a fan from the first corner (also right for a concave outline drawn
        // in order, which a convex fill is not)
        for i in 1..poly.len() - 1 {
            painter.add(Shape::convex_polygon(
                vec![poly[0], poly[i], poly[i + 1]],
                edge.gamma_multiply(0.12),
                Stroke::NONE,
            ));
        }
        let mut closed = poly.clone();
        closed.push(poly[0]);
        painter.extend(Shape::dashed_line(
            &closed,
            Stroke::new(1.2, edge),
            6.0,
            4.0,
        ));
    } else if all.len() == 2
        && let Some(s) = scr(&all)
    {
        painter.extend(Shape::dashed_line(&s, Stroke::new(1.2, edge), 6.0, 4.0));
    }
    if let Some(Ok(bs)) = braces_ok {
        for (a, b) in bs {
            if let (Some(a), Some(b)) = (to_screen(a), to_screen(b)) {
                painter.line_segment([a, b], Stroke::new(2.5, color));
            }
        }
    }
    for (i, q) in picked.iter().enumerate() {
        if let Some(c) = to_screen(*q) {
            painter.circle_filled(c, 4.5, color);
            painter.text(
                c + egui::vec2(7.0, -7.0),
                Align2::LEFT_BOTTOM,
                (i + 1).to_string(),
                FontId::proportional(12.0),
                color,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // a 6 m × 3 m panel in the XZ plane, clicked in a scrambled order
    const PTS: [P; 4] = [
        [6.0, 0.0, 3.0],
        [0.0, 0.0, 0.0],
        [0.0, 0.0, 3.0],
        [6.0, 0.0, 0.0],
    ];

    fn has(v: &[(P, P)], a: P, b: P) -> bool {
        v.iter()
            .any(|(p, q)| (*p == a && *q == b) || (*p == b && *q == a))
    }

    #[test]
    fn x_crosses_the_diagonals() {
        let v = braces(BracePattern::X, &PTS).unwrap();
        assert_eq!(v.len(), 2);
        assert!(has(&v, [0.0, 0.0, 0.0], [6.0, 0.0, 3.0]));
        assert!(has(&v, [6.0, 0.0, 0.0], [0.0, 0.0, 3.0]));
    }

    #[test]
    fn v_meets_at_the_bottom_middle() {
        let v = braces(BracePattern::V, &PTS).unwrap();
        assert!(v.iter().all(|(a, _)| *a == [3.0, 0.0, 0.0]));
        assert!(has(&v, [3.0, 0.0, 0.0], [0.0, 0.0, 3.0]));
        assert!(has(&v, [3.0, 0.0, 0.0], [6.0, 0.0, 3.0]));
    }

    #[test]
    fn a_meets_at_the_top_middle() {
        let v = braces(BracePattern::A, &PTS).unwrap();
        assert!(v.iter().all(|(_, b)| *b == [3.0, 0.0, 3.0]));
    }

    #[test]
    fn k_meets_at_mid_height_of_a_side() {
        let v = braces(BracePattern::K, &PTS).unwrap();
        let m = v[0].1;
        assert_eq!(m[2], 1.5);
        assert!(m[0] == 0.0 || m[0] == 6.0);
        assert!(v.iter().any(|(a, b)| *a == m || *b == m));
    }

    #[test]
    fn level_panel_uses_the_first_side_as_bottom() {
        let p = [
            [0.0, 0.0, 3.0],
            [5.0, 0.0, 3.0],
            [5.0, 4.0, 3.0],
            [0.0, 4.0, 3.0],
        ];
        let v = braces(BracePattern::V, &p).unwrap();
        assert!(v.iter().all(|(a, _)| *a == [2.5, 0.0, 3.0]));
    }

    #[test]
    fn rejects_bad_panels() {
        let line = [
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [3.0, 0.0, 0.0],
        ];
        assert!(braces(BracePattern::X, &line).is_err());
        let warped = [
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 0.0],
            [6.0, 2.0, 3.0],
            [0.0, 0.0, 3.0],
        ];
        assert_eq!(
            braces(BracePattern::X, &warped),
            Err("ui.err.brace_panel_not_planar")
        );
        let twice = [
            [0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0],
            [6.0, 0.0, 3.0],
            [0.0, 0.0, 3.0],
        ];
        assert!(braces(BracePattern::X, &twice).is_err());
    }
}
