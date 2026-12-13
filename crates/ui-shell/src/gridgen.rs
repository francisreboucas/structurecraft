//! The grid wizard's geometry: from what the user filled in (spans as a count and a length, or
//! one by one; the origin; the rotation; how long the lines are) to the grid lines, which the
//! preview draws and the commands create. X lines (x constant) are numbered 1, 2…; Y lines
//! (y constant) are lettered A, B….
//!
//! An unrotated line of automatic length is an axis of the orthogonal grid (infinite, as the
//! grids made before); a rotated line, or one of a set length, is a free segment.

use app_api::core_bim::{GridDirection, GridShape, LinePattern};
use app_api::{Command, GridLookInput};

/// Which lines the grid has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Directions {
    XOnly,
    YOnly,
    #[default]
    Both,
}

impl Directions {
    pub fn has(self, d: GridDirection) -> bool {
        match self {
            Self::XOnly => d == GridDirection::X,
            Self::YOnly => d == GridDirection::Y,
            Self::Both => true,
        }
    }
}

/// The spans between the lines of one direction.
#[derive(Debug, Clone, PartialEq)]
pub enum Spans {
    /// `count` spans of `length` (m).
    Regular { count: usize, length: f64 },
    /// Each span (m), in order from the origin.
    Irregular(Vec<f64>),
}

/// How long the lines of one direction are.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineLength {
    /// Across the whole grid and `AUTO_EXTENSION` past it.
    Auto,
    /// `length` (m), starting `before` (m) ahead of the origin.
    Fixed { length: f64, before: f64 },
}

/// One direction of the grid.
#[derive(Debug, Clone, PartialEq)]
pub struct DirectionSpec {
    pub spans: Spans,
    pub length: LineLength,
    pub pattern: LinePattern,
}

/// Everything the wizard asks.
#[derive(Debug, Clone, PartialEq)]
pub struct GridSpec {
    pub name: String,
    /// Put before every line's name ("B-1", "B-A") when another grid already uses 1, A….
    pub prefix: String,
    pub color: Option<[u8; 3]>,
    pub base_level: Option<String>,
    pub top_level: Option<String>,
    /// Where the first X line and the first Y line cross (m).
    pub origin: [f64; 2],
    /// Counter-clockwise about the origin (degrees).
    pub rotation: f64,
    pub directions: Directions,
    pub x: DirectionSpec,
    pub y: DirectionSpec,
}

/// How far automatic lines run past the grid (m), as the grids drawn so far.
pub const AUTO_EXTENSION: f64 = 2.0;

/// A line of the grid in plan.
#[derive(Debug, Clone, PartialEq)]
pub struct PlanLine {
    pub name: String,
    pub direction: GridDirection,
    pub pattern: LinePattern,
    /// Ends (m). For an infinite axis, the stretch drawn across the grid.
    pub a: [f64; 2],
    pub b: [f64; 2],
    /// An axis of the orthogonal grid: x (X lines) or y (Y lines).
    pub axis: Option<f64>,
}

impl Spans {
    /// The spans one by one (m).
    pub fn list(&self) -> Vec<f64> {
        match self {
            Spans::Regular { count, length } => vec![*length; *count],
            Spans::Irregular(v) => v.clone(),
        }
    }

    /// Distances of the lines from the origin: 0 and the running sum of the spans.
    pub fn offsets(&self) -> Vec<f64> {
        let mut at = 0.0;
        let mut v = vec![0.0];
        for s in self.list() {
            at += s;
            v.push(at);
        }
        v
    }

    fn check(&self) -> Result<(), &'static str> {
        let l = self.list();
        if l.is_empty() {
            return Err("ui.gridw.err_no_spans");
        }
        if l.len() > 200 {
            return Err("ui.gridw.err_too_many");
        }
        if l.iter().any(|s| !(s.is_finite() && *s >= 0.05)) {
            return Err("ui.gridw.err_span");
        }
        Ok(())
    }
}

/// Spans typed as a sequence (the advanced field): "6 6 4.5", "3*6 4.5" (three of 6 and
/// one of 4.5). Commas are decimal points.
pub fn parse_spans(text: &str) -> Result<Vec<f64>, String> {
    let mut out = vec![];
    for t in text.split([' ', ';', '\t']).filter(|t| !t.is_empty()) {
        let num = |s: &str| -> Result<f64, String> {
            s.replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| s.to_string())
        };
        match t.split_once('*') {
            Some((n, s)) => {
                let n: usize = n.trim().parse().map_err(|_| t.to_string())?;
                let s = num(s.trim())?;
                out.extend(std::iter::repeat_n(s, n.min(200)));
            }
            None => out.push(num(t)?),
        }
    }
    Ok(out)
}

/// A grid line's name: 1, 2… for X lines, A, B… for Y lines, after the prefix.
fn line_name(prefix: &str, d: GridDirection, i: usize) -> String {
    format!("{prefix}{}", app_api::grid_name(d, i))
}

impl GridSpec {
    /// The lines in plan, or why there are none (a translation key).
    pub fn lines(&self) -> Result<Vec<PlanLine>, &'static str> {
        if self.name.trim().is_empty() {
            return Err("ui.gridw.err_name");
        }
        let dirs: Vec<GridDirection> = [GridDirection::X, GridDirection::Y]
            .into_iter()
            .filter(|d| self.directions.has(*d))
            .collect();
        for d in &dirs {
            self.dir(*d).spans.check()?;
            if let LineLength::Fixed { length, before } = self.dir(*d).length
                && !(length.is_finite() && length >= 0.1 && before.is_finite())
            {
                return Err("ui.gridw.err_length");
            }
        }
        if !self.rotation.is_finite() || !self.origin.iter().all(|v| v.is_finite()) {
            return Err("ui.gridw.err_origin");
        }
        let offsets = |d: GridDirection| self.dir(d).spans.offsets();
        let total = |d: GridDirection| *offsets(d).last().unwrap_or(&0.0);
        let rotated = self.rotation.rem_euclid(360.0).abs() > 1e-9;
        let (s, c) = self.rotation.to_radians().sin_cos();
        // local (along the grid's X, along its Y) to plan
        let world = |u: f64, v: f64| {
            [
                self.origin[0] + u * c - v * s,
                self.origin[1] + u * s + v * c,
            ]
        };
        let mut out = vec![];
        for d in dirs {
            let other = match d {
                GridDirection::X => GridDirection::Y,
                GridDirection::Y => GridDirection::X,
            };
            let spec = self.dir(d);
            // the stretch the line covers across: the other direction's spans, else its own
            let across = if self.directions.has(other) {
                total(other)
            } else {
                total(d).max(6.0)
            };
            let (t0, t1) = match spec.length {
                LineLength::Auto => (-AUTO_EXTENSION, across + AUTO_EXTENSION),
                LineLength::Fixed { length, before } => (-before, length - before),
            };
            let axis_line = !rotated && spec.length == LineLength::Auto;
            for (i, o) in offsets(d).into_iter().enumerate() {
                let (a, b) = match d {
                    GridDirection::X => (world(o, t0), world(o, t1)),
                    GridDirection::Y => (world(t0, o), world(t1, o)),
                };
                out.push(PlanLine {
                    name: line_name(&self.prefix, d, i),
                    direction: d,
                    pattern: spec.pattern,
                    a,
                    b,
                    axis: axis_line.then(|| match d {
                        GridDirection::X => self.origin[0] + o,
                        GridDirection::Y => self.origin[1] + o,
                    }),
                });
            }
        }
        Ok(out)
    }

    fn dir(&self, d: GridDirection) -> &DirectionSpec {
        match d {
            GridDirection::X => &self.x,
            GridDirection::Y => &self.y,
        }
    }

    /// The commands creating the grid. Names already used by `taken` are refused (the first
    /// one is returned, to say which).
    pub fn commands(&self, taken: &dyn Fn(&str) -> bool) -> Result<Vec<Command>, GridError> {
        let lines = self.lines().map_err(GridError::Key)?;
        if let Some(l) = lines.iter().find(|l| taken(&l.name)) {
            return Err(GridError::Taken(l.name.clone()));
        }
        Ok(lines
            .into_iter()
            .map(|l| {
                let look = Some(GridLookInput {
                    group: Some(self.name.trim().to_string()),
                    color: self.color,
                    pattern: l.pattern,
                    base_level: self.base_level.clone(),
                    top_level: self.top_level.clone(),
                });
                match l.axis {
                    Some(offset) => Command::CreateGridLine {
                        name: l.name,
                        direction: l.direction,
                        offset,
                        look,
                    },
                    None => Command::CreateGridCurve {
                        name: l.name,
                        shape: GridShape::Line {
                            start: l.a,
                            end: l.b,
                        },
                        look,
                    },
                }
            })
            .collect())
    }
}

/// Why the commands could not be made.
#[derive(Debug, Clone, PartialEq)]
pub enum GridError {
    /// A translation key.
    Key(&'static str),
    /// A line name already in use.
    Taken(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(spans: Spans) -> DirectionSpec {
        DirectionSpec {
            spans,
            length: LineLength::Auto,
            pattern: LinePattern::DashDot,
        }
    }

    fn spec() -> GridSpec {
        GridSpec {
            name: "Main".into(),
            prefix: String::new(),
            color: None,
            base_level: None,
            top_level: None,
            origin: [0.0, 0.0],
            rotation: 0.0,
            directions: Directions::Both,
            x: dir(Spans::Regular {
                count: 3,
                length: 6.0,
            }),
            y: dir(Spans::Irregular(vec![5.0, 4.0])),
        }
    }

    #[test]
    fn regular_and_irregular_spans() {
        let l = spec().lines().unwrap();
        let x: Vec<_> = l
            .iter()
            .filter(|l| l.direction == GridDirection::X)
            .collect();
        let y: Vec<_> = l
            .iter()
            .filter(|l| l.direction == GridDirection::Y)
            .collect();
        assert_eq!(x.len(), 4);
        assert_eq!(y.len(), 3);
        assert_eq!(x[3].axis, Some(18.0));
        assert_eq!(x[3].name, "4");
        assert_eq!(y[2].axis, Some(9.0));
        assert_eq!(y[2].name, "C");
    }

    #[test]
    fn unrotated_auto_lines_are_axes() {
        let cmds = spec().commands(&|_| false).unwrap();
        assert_eq!(cmds.len(), 7);
        assert!(
            cmds.iter()
                .all(|c| matches!(c, Command::CreateGridLine { .. }))
        );
        let Command::CreateGridLine { look, .. } = &cmds[0] else {
            unreachable!()
        };
        assert_eq!(look.as_ref().unwrap().group.as_deref(), Some("Main"));
    }

    #[test]
    fn origin_moves_the_lines() {
        let mut s = spec();
        s.origin = [10.0, -2.0];
        let l = s.lines().unwrap();
        assert_eq!(l[0].axis, Some(10.0));
        assert_eq!(l.iter().find(|l| l.name == "A").unwrap().axis, Some(-2.0));
    }

    #[test]
    fn rotation_makes_free_segments() {
        let mut s = spec();
        s.rotation = 90.0;
        let cmds = s.commands(&|_| false).unwrap();
        assert!(
            cmds.iter()
                .all(|c| matches!(c, Command::CreateGridCurve { .. }))
        );
        // X line 2 (local x = 6) turned 90°: it runs along X at y = 6
        let two = s
            .lines()
            .unwrap()
            .into_iter()
            .find(|l| l.name == "2")
            .unwrap();
        assert!((two.a[1] - 6.0).abs() < 1e-9 && (two.b[1] - 6.0).abs() < 1e-9);
        // across the Y spans (9 m) and 2 m past each side
        assert!(((two.a[0] - two.b[0]).abs() - 13.0).abs() < 1e-9);
    }

    #[test]
    fn fixed_length_and_one_direction() {
        let mut s = spec();
        s.directions = Directions::XOnly;
        s.x.length = LineLength::Fixed {
            length: 10.0,
            before: 1.0,
        };
        let l = s.lines().unwrap();
        assert_eq!(l.len(), 4);
        assert!(
            l.iter()
                .all(|l| l.axis.is_none() && l.a[1] == -1.0 && l.b[1] == 9.0)
        );
    }

    #[test]
    fn prefix_and_taken_names() {
        let mut s = spec();
        assert_eq!(s.commands(&|n| n == "A"), Err(GridError::Taken("A".into())));
        s.prefix = "B-".into();
        assert!(s.commands(&|n| n == "A").is_ok());
        assert_eq!(s.lines().unwrap()[0].name, "B-1");
    }

    #[test]
    fn refuses_bad_input() {
        let mut s = spec();
        s.y.spans = Spans::Irregular(vec![]);
        assert_eq!(s.lines(), Err("ui.gridw.err_no_spans"));
        s.y.spans = Spans::Irregular(vec![5.0, 0.0]);
        assert_eq!(s.lines(), Err("ui.gridw.err_span"));
        s.directions = Directions::XOnly; // Y no longer counts
        assert!(s.lines().is_ok());
        s.name = " ".into();
        assert_eq!(s.lines(), Err("ui.gridw.err_name"));
    }

    #[test]
    fn typed_spans() {
        assert_eq!(parse_spans("3*6 4,5").unwrap(), vec![6.0, 6.0, 6.0, 4.5]);
        assert!(parse_spans("6 x").is_err());
        assert!(parse_spans("6 -1").is_err());
    }
}
