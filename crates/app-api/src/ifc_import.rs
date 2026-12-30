//! IFC import (IFC2x3/IFC4, ISO 10303-21 text): storeys become levels; `IfcBeam`, `IfcColumn`
//! and `IfcMember` with an extruded I or rectangle profile become members (axis from the local
//! placement chain and the extrusion, section rotation from the profile's X direction, grade from
//! the associated material); `IfcSlab` with an extruded closed polyline becomes a slab. The result
//! is a list of ordinary commands, so an import is one journaled, undoable transaction. Elements
//! that cannot be mapped (other profiles, curved axes, unknown sections) are reported, not guessed.

use std::collections::{BTreeMap, HashMap};

use core_bim::{MemberKind, SectionRef};

use crate::command::Command;

// ------------------------------------------------------------------------------- STEP parsing

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Ref(usize),
    Str(String),
    Enum(String),
    Num(f64),
    List(Vec<Value>),
    /// A typed parameter such as IFCLABEL('x') (the inner values).
    Typed(String, Vec<Value>),
    Null,
}

impl Value {
    fn as_ref(&self) -> Option<usize> {
        match self {
            Value::Ref(r) => Some(*r),
            _ => None,
        }
    }
    fn as_num(&self) -> Option<f64> {
        match self {
            Value::Num(v) => Some(*v),
            Value::Typed(_, v) => v.first().and_then(Value::as_num),
            _ => None,
        }
    }
    fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            Value::Typed(_, v) => v.first().and_then(Value::as_str),
            _ => None,
        }
    }
    fn as_list(&self) -> &[Value] {
        match self {
            Value::List(l) => l,
            _ => &[],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entity {
    pub kind: String,
    pub args: Vec<Value>,
}

/// Parses the DATA section of a STEP file into entities by id.
pub fn parse(text: &str) -> Result<HashMap<usize, Entity>, String> {
    let data = text
        .find("DATA;")
        .map(|i| &text[i + 5..])
        .ok_or("not an ISO 10303-21 file (no DATA section)")?;
    let mut out = HashMap::new();
    let b = data.as_bytes();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'#' => {
                let start = i + 1;
                i += 1;
                while i < b.len() && b[i].is_ascii_digit() {
                    i += 1;
                }
                let id: usize = data[start..i].parse().map_err(|_| "bad entity id")?;
                while i < b.len() && b[i] != b'=' {
                    i += 1;
                }
                i += 1;
                skip_ws(b, &mut i);
                let ks = i;
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                    i += 1;
                }
                let kind = data[ks..i].to_ascii_uppercase();
                skip_ws(b, &mut i);
                if i >= b.len() || b[i] != b'(' {
                    return Err(format!("#{id}: expected '('"));
                }
                let args = parse_list(data, b, &mut i)?;
                out.insert(id, Entity { kind, args });
                while i < b.len() && b[i] != b';' {
                    i += 1;
                }
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                i = data[i..].find("*/").map_or(b.len(), |e| i + e + 2);
            }
            b'E' if data[i..].starts_with("ENDSEC;") => break,
            _ => i += 1,
        }
    }
    Ok(out)
}

fn skip_ws(b: &[u8], i: &mut usize) {
    while *i < b.len() && b[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

/// Parses "( v, v, … )" starting at '('.
fn parse_list(s: &str, b: &[u8], i: &mut usize) -> Result<Vec<Value>, String> {
    *i += 1; // '('
    let mut out = vec![];
    loop {
        skip_ws(b, i);
        if *i >= b.len() {
            return Err("unterminated list".into());
        }
        if b[*i] == b')' {
            *i += 1;
            return Ok(out);
        }
        out.push(parse_value(s, b, i)?);
        skip_ws(b, i);
        if *i < b.len() && b[*i] == b',' {
            *i += 1;
        }
    }
}

fn parse_value(s: &str, b: &[u8], i: &mut usize) -> Result<Value, String> {
    match b[*i] {
        b'#' => {
            let st = *i + 1;
            *i += 1;
            while *i < b.len() && b[*i].is_ascii_digit() {
                *i += 1;
            }
            Ok(Value::Ref(s[st..*i].parse().map_err(|_| "bad reference")?))
        }
        b'\'' => {
            *i += 1;
            let mut raw = String::new();
            loop {
                if *i >= b.len() {
                    return Err("unterminated string".into());
                }
                if b[*i] == b'\'' {
                    if b.get(*i + 1) == Some(&b'\'') {
                        raw.push('\'');
                        *i += 2;
                        continue;
                    }
                    *i += 1;
                    break;
                }
                let ch = s[*i..].chars().next().expect("in bounds");
                raw.push(ch);
                *i += ch.len_utf8();
            }
            Ok(Value::Str(decode(&raw)))
        }
        b'.' => {
            let st = *i + 1;
            *i += 1;
            while *i < b.len() && b[*i] != b'.' {
                *i += 1;
            }
            let e = s[st..*i].to_string();
            *i += 1;
            Ok(Value::Enum(e))
        }
        b'(' => Ok(Value::List(parse_list(s, b, i)?)),
        b'$' | b'*' => {
            *i += 1;
            Ok(Value::Null)
        }
        c if c == b'-' || c == b'+' || c.is_ascii_digit() => {
            let st = *i;
            *i += 1;
            while *i < b.len()
                && (b[*i].is_ascii_digit() || matches!(b[*i], b'.' | b'E' | b'e' | b'-' | b'+'))
            {
                *i += 1;
            }
            let t = &s[st..*i];
            t.parse::<f64>()
                .map(Value::Num)
                .map_err(|_| format!("bad number '{t}'"))
        }
        c if c.is_ascii_alphabetic() => {
            let st = *i;
            while *i < b.len() && (b[*i].is_ascii_alphanumeric() || b[*i] == b'_') {
                *i += 1;
            }
            let name = s[st..*i].to_ascii_uppercase();
            skip_ws(b, i);
            if *i < b.len() && b[*i] == b'(' {
                Ok(Value::Typed(name, parse_list(s, b, i)?))
            } else {
                Ok(Value::Enum(name))
            }
        }
        c => Err(format!("unexpected '{}'", c as char)),
    }
}

/// Decodes STEP string escapes: \X2\hhhh…\X0\ (UTF-16), \X\hh (ISO 8859-1), \\ and \S\.
fn decode(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(p) = rest.find('\\') {
        out.push_str(&rest[..p]);
        rest = &rest[p..];
        if let Some(r) = rest.strip_prefix("\\X2\\") {
            let end = r.find("\\X0\\").unwrap_or(r.len());
            let units: Vec<u16> = r.as_bytes()[..end]
                .chunks(4)
                .filter_map(|c| u16::from_str_radix(std::str::from_utf8(c).ok()?, 16).ok())
                .collect();
            out.push_str(&String::from_utf16_lossy(&units));
            rest = &r[(end + 4).min(r.len())..];
        } else if let Some(r) = rest.strip_prefix("\\X\\") {
            if let Some(v) = r.get(..2).and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(v as char);
                rest = &r[2..];
            } else {
                rest = r;
            }
        } else if let Some(r) = rest.strip_prefix("\\\\") {
            out.push('\\');
            rest = r;
        } else {
            out.push('\\');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------------------------- geometry

type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn mul(a: V3, k: f64) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l < 1e-12 { a } else { mul(a, 1.0 / l) }
}

/// A rigid placement: origin and the local X, Y, Z axes in world coordinates.
#[derive(Debug, Clone, Copy)]
struct Frame {
    o: V3,
    x: V3,
    y: V3,
    z: V3,
}

impl Frame {
    const WORLD: Frame = Frame {
        o: [0.0; 3],
        x: [1.0, 0.0, 0.0],
        y: [0.0, 1.0, 0.0],
        z: [0.0, 0.0, 1.0],
    };
    fn point(&self, p: V3) -> V3 {
        add(
            self.o,
            add(mul(self.x, p[0]), add(mul(self.y, p[1]), mul(self.z, p[2]))),
        )
    }
    fn dir(&self, d: V3) -> V3 {
        add(mul(self.x, d[0]), add(mul(self.y, d[1]), mul(self.z, d[2])))
    }
    fn then(&self, local: &Frame) -> Frame {
        Frame {
            o: self.point(local.o),
            x: self.dir(local.x),
            y: self.dir(local.y),
            z: self.dir(local.z),
        }
    }
}

struct Model<'a> {
    e: &'a HashMap<usize, Entity>,
    /// Metres per project length unit.
    scale: f64,
}

impl Model<'_> {
    fn get(&self, id: usize) -> Option<&Entity> {
        self.e.get(&id)
    }
    /// Coordinates of an IfcCartesianPoint (scaled to metres) or the ratios of an IfcDirection.
    fn coords(&self, id: usize) -> Option<V3> {
        let ent = self.get(id)?;
        let c = ent.args.first()?.as_list();
        let k = if ent.kind == "IFCCARTESIANPOINT" {
            self.scale
        } else {
            1.0
        };
        let v = |i: usize| c.get(i).and_then(Value::as_num).unwrap_or(0.0) * k;
        Some([v(0), v(1), v(2)])
    }
    /// A length attribute in metres.
    fn len(&self, v: Option<&Value>) -> Option<f64> {
        v.and_then(Value::as_num).map(|x| x * self.scale)
    }
    /// IfcAxis2Placement3D / 2D → frame.
    fn axis2(&self, id: usize) -> Frame {
        let Some(ent) = self.get(id) else {
            return Frame::WORLD;
        };
        let o = ent
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|r| self.coords(r))
            .unwrap_or([0.0; 3]);
        if ent.kind == "IFCAXIS2PLACEMENT2D" {
            let x = ent
                .args
                .get(1)
                .and_then(Value::as_ref)
                .and_then(|r| self.coords(r))
                .map(unit)
                .unwrap_or([1.0, 0.0, 0.0]);
            return Frame {
                o,
                x,
                y: cross([0.0, 0.0, 1.0], x),
                z: [0.0, 0.0, 1.0],
            };
        }
        let z = ent
            .args
            .get(1)
            .and_then(Value::as_ref)
            .and_then(|r| self.coords(r))
            .map(unit)
            .unwrap_or([0.0, 0.0, 1.0]);
        let xr = ent
            .args
            .get(2)
            .and_then(Value::as_ref)
            .and_then(|r| self.coords(r))
            .unwrap_or(if z[2].abs() < 0.9 {
                [0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 0.0]
            });
        let x = unit(sub(xr, mul(z, dot(xr, z))));
        Frame {
            o,
            x,
            y: cross(z, x),
            z,
        }
    }
    /// IfcLocalPlacement chain → world frame.
    fn placement(&self, id: usize, depth: usize) -> Frame {
        let Some(ent) = self.get(id) else {
            return Frame::WORLD;
        };
        if ent.kind != "IFCLOCALPLACEMENT" || depth > 64 {
            return Frame::WORLD;
        }
        let parent = ent
            .args
            .first()
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| self.placement(p, depth + 1));
        let local = ent
            .args
            .get(1)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |r| self.axis2(r));
        parent.then(&local)
    }
    /// The first IfcExtrudedAreaSolid of a product's 'Body' representation (or any).
    fn extrusion(&self, product: &Entity) -> Option<&Entity> {
        let shape = self.get(product.args.get(6)?.as_ref()?)?;
        for rep in shape.args.get(2)?.as_list() {
            let rep = self.get(rep.as_ref()?)?;
            for item in rep.args.get(3)?.as_list() {
                let it = self.get(item.as_ref()?)?;
                if it.kind == "IFCEXTRUDEDAREASOLID" {
                    return Some(it);
                }
                // mapped items are not followed: report instead
            }
        }
        None
    }
}

// ------------------------------------------------------------------------------- mapping

/// What an import produced: the commands and what was left out.
#[derive(Debug, Default)]
pub struct Import {
    pub commands: Vec<Command>,
    pub skipped: Vec<String>,
    /// Assumptions made for data IFC does not carry (e.g. allowable soil pressure).
    pub notes: Vec<String>,
}

/// Allowable soil pressure given to imported footings (Pa); IFC does not carry it.
pub const DEFAULT_SOIL_PRESSURE: f64 = 150e3;
/// Allowable pile load assumed for imported piles (the geotechnical design is not in IFC).
pub const DEFAULT_PILE_CAPACITY: f64 = 500e3;

/// Grades used when an element's IFC material is not a known grade.
pub struct Defaults<'a> {
    pub steel: &'a str,
    pub concrete: &'a str,
    pub is_steel_grade: &'a dyn Fn(&str) -> bool,
    pub is_concrete_class: &'a dyn Fn(&str) -> bool,
    pub is_profile: &'a dyn Fn(&str) -> bool,
}

/// Metres per length unit of the project (IfcUnitAssignment): SI prefixes and conversion-based
/// units (foot, inch). 1.0 when not stated.
fn length_scale(ents: &HashMap<usize, Entity>) -> f64 {
    let si = |e: &Entity| -> Option<f64> {
        if e.kind != "IFCSIUNIT" || e.args.get(1) != Some(&Value::Enum("LENGTHUNIT".into())) {
            return None;
        }
        Some(match e.args.get(2) {
            Some(Value::Enum(p)) => match p.as_str() {
                "MILLI" => 1e-3,
                "CENTI" => 1e-2,
                "DECI" => 1e-1,
                "KILO" => 1e3,
                _ => 1.0,
            },
            _ => 1.0,
        })
    };
    for ua in ents.values().filter(|e| e.kind == "IFCUNITASSIGNMENT") {
        for u in ua.args.first().map(Value::as_list).unwrap_or(&[]) {
            let Some(e) = u.as_ref().and_then(|r| ents.get(&r)) else {
                continue;
            };
            if let Some(k) = si(e) {
                return k;
            }
            if e.kind == "IFCCONVERSIONBASEDUNIT"
                && e.args.get(1) == Some(&Value::Enum("LENGTHUNIT".into()))
            {
                let factor = e
                    .args
                    .get(3)
                    .and_then(Value::as_ref)
                    .and_then(|r| ents.get(&r));
                if let Some(mwu) = factor {
                    let v = mwu.args.first().and_then(Value::as_num).unwrap_or(1.0);
                    let base = mwu
                        .args
                        .get(1)
                        .and_then(Value::as_ref)
                        .and_then(|r| ents.get(&r))
                        .and_then(si)
                        .unwrap_or(1.0);
                    return v * base;
                }
            }
        }
    }
    1.0
}

pub fn import(text: &str, defaults: &Defaults) -> Result<Import, String> {
    let ents = parse(text)?;
    let m = Model {
        e: &ents,
        scale: length_scale(&ents),
    };
    let mut out = Import::default();
    let by_kind = |k: &str| {
        let mut v: Vec<(usize, &Entity)> = ents
            .iter()
            .filter(|(_, e)| e.kind == k)
            .map(|(i, e)| (*i, e))
            .collect();
        v.sort_by_key(|x| x.0);
        v
    };

    // storeys → levels (unique names, by elevation)
    let mut storey_name: HashMap<usize, String> = HashMap::new();
    let mut storeys: Vec<(String, f64, usize)> = by_kind("IFCBUILDINGSTOREY")
        .into_iter()
        .map(|(id, e)| {
            let name = e
                .args
                .get(2)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("Storey {id}"));
            let elev = m.len(e.args.get(9)).unwrap_or_else(|| {
                e.args
                    .get(5)
                    .and_then(Value::as_ref)
                    .map_or(0.0, |p| m.placement(p, 0).o[2])
            });
            (name, elev, id)
        })
        .collect();
    storeys.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut used = BTreeMap::new();
    for (name, elev, id) in &storeys {
        let n = used.entry(name.clone()).or_insert(0usize);
        *n += 1;
        let unique = if *n == 1 {
            name.clone()
        } else {
            format!("{name} ({n})")
        };
        storey_name.insert(*id, unique.clone());
        out.commands.push(Command::CreateLevel {
            name: unique,
            elevation: *elev,
        });
    }
    // containment and materials
    let mut container: HashMap<usize, usize> = HashMap::new();
    for (_, r) in by_kind("IFCRELCONTAINEDINSPATIALSTRUCTURE") {
        if let Some(s) = r.args.get(5).and_then(Value::as_ref) {
            for el in r.args.get(4).map(Value::as_list).unwrap_or(&[]) {
                if let Some(id) = el.as_ref() {
                    container.insert(id, s);
                }
            }
        }
    }
    let mut material: HashMap<usize, String> = HashMap::new();
    for (_, r) in by_kind("IFCRELASSOCIATESMATERIAL") {
        let Some(name) = r
            .args
            .get(5)
            .and_then(Value::as_ref)
            .and_then(|mid| m.get(mid))
            .filter(|me| me.kind == "IFCMATERIAL")
            .and_then(|me| me.args.first().and_then(Value::as_str))
        else {
            continue;
        };
        for el in r.args.get(4).map(Value::as_list).unwrap_or(&[]) {
            if let Some(id) = el.as_ref() {
                material.insert(id, name.to_string());
            }
        }
    }
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    let mut mark = |raw: Option<&str>| -> Option<String> {
        let n = raw?.trim();
        if n.is_empty() {
            return None;
        }
        let c = names.entry(n.to_string()).or_insert(0);
        *c += 1;
        Some(if *c == 1 {
            n.to_string()
        } else {
            format!("{n}-{c}")
        })
    };

    // members
    let mut kinds: Vec<(usize, &Entity, MemberKind)> = vec![];
    for (k, mk) in [
        ("IFCBEAM", MemberKind::Beam),
        ("IFCCOLUMN", MemberKind::Column),
        ("IFCMEMBER", MemberKind::Brace),
    ] {
        kinds.extend(by_kind(k).into_iter().map(|(i, e)| (i, e, mk)));
    }
    kinds.sort_by_key(|x| x.0);
    for (id, e, kind) in kinds {
        let label = e
            .args
            .get(2)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let who = if label.is_empty() {
            format!("#{id}")
        } else {
            label.clone()
        };
        let Some(solid) = m.extrusion(e) else {
            out.skipped.push(format!("{who}: no extruded body"));
            continue;
        };
        let place = e
            .args
            .get(5)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.placement(p, 0));
        let spos = solid
            .args
            .get(1)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.axis2(p));
        let f = place.then(&spos);
        let dir = solid
            .args
            .get(2)
            .and_then(Value::as_ref)
            .and_then(|d| m.coords(d))
            .map(unit)
            .unwrap_or([0.0, 0.0, 1.0]);
        let depth = m.len(solid.args.get(3)).unwrap_or(0.0);
        let profile = solid
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|p| m.get(p));
        let Some(profile) = profile else {
            out.skipped.push(format!("{who}: no profile"));
            continue;
        };
        // profile position (2D) inside the solid's frame
        let ppos = profile
            .args
            .get(2)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.axis2(p));
        let pf = f.then(&ppos);
        let start = pf.o;
        let end = add(start, mul(f.dir(dir), depth));
        if depth <= 1e-6 {
            out.skipped.push(format!("{who}: zero length"));
            continue;
        }
        let dim = |i: usize| m.len(profile.args.get(i));
        let steel_material = material
            .get(&id)
            .is_some_and(|g| (defaults.is_steel_grade)(g));
        let parametric = |p: core_bim::ParametricSection| {
            let p = p.normalized();
            p.validate().map(|_| SectionRef::Parametric(p))
        };
        let section = match profile.kind.as_str() {
            "IFCRECTANGLEPROFILEDEF" => {
                let (Some(xd), Some(yd)) = (dim(3), dim(4)) else {
                    out.skipped
                        .push(format!("{who}: rectangle without dimensions"));
                    continue;
                };
                if steel_material {
                    // a steel rectangle is a flat bar: depth along the profile's Y
                    match parametric(core_bim::ParametricSection::FlatBar { b: yd, t: xd }) {
                        Ok(s) => s,
                        Err(e) => {
                            out.skipped.push(format!("{who}: {e}"));
                            continue;
                        }
                    }
                } else {
                    SectionRef::Rectangular { b: xd, h: yd }
                }
            }
            "IFCISHAPEPROFILEDEF" => {
                let name = profile
                    .args
                    .get(1)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .replace(' ', "");
                if (defaults.is_profile)(&name) {
                    SectionRef::Catalog { designation: name }
                } else {
                    // not in the catalogs: a welded I with the profile's own dimensions
                    let (Some(bf), Some(d), Some(tw), Some(tf)) = (dim(3), dim(4), dim(5), dim(6))
                    else {
                        out.skipped.push(format!(
                            "{who}: I profile '{name}' is not in the catalogs and has no dimensions"
                        ));
                        continue;
                    };
                    match parametric(core_bim::ParametricSection::WeldedI { d, bf, tw, tf }) {
                        Ok(s) => {
                            let rolled = dim(7).is_some_and(|r| r > 0.0);
                            out.notes.push(format!(
                                "{who}: I profile '{name}' is not in the catalogs; imported as {s}{}",
                                if rolled {
                                    " (the file gives a root radius: it may be a rolled shape)"
                                } else {
                                    ""
                                }
                            ));
                            s
                        }
                        Err(e) => {
                            out.skipped.push(format!("{who}: {e}"));
                            continue;
                        }
                    }
                }
            }
            "IFCCSHAPEPROFILEDEF" | "IFCUSHAPEPROFILEDEF" => {
                let lipped = profile.kind == "IFCCSHAPEPROFILEDEF";
                let name = profile.args.get(1).and_then(Value::as_str).unwrap_or("");
                let (Some(h), Some(b), Some(t)) = (dim(3), dim(4), dim(5)) else {
                    out.skipped
                        .push(format!("{who}: channel '{name}' without dimensions"));
                    continue;
                };
                // a channel with flanges thicker than its web, or tapered, is a rolled one
                let slope = profile.args.get(9).and_then(Value::as_num);
                if !lipped
                    && (dim(6).is_none_or(|tf| (tf - t).abs() > 1e-5)
                        || slope.is_some_and(|s| s.abs() > 1e-9))
                {
                    out.skipped.push(format!(
                        "{who}: rolled channel '{name}' not supported (only cold-formed ones)"
                    ));
                    continue;
                }
                let r = dim(7).unwrap_or_else(|| core_bim::default_corner_radius(t));
                let p = if lipped {
                    let Some(d) = dim(6) else {
                        out.skipped
                            .push(format!("{who}: lipped channel '{name}' without its lips"));
                        continue;
                    };
                    core_bim::ParametricSection::LippedChannel { h, b, d, t, r }
                } else {
                    core_bim::ParametricSection::Channel { h, b, t, r }
                };
                // the same section as one of the catalogs takes its name there
                let designation = p.normalized().to_string();
                if (defaults.is_profile)(&designation) {
                    SectionRef::Catalog { designation }
                } else {
                    match parametric(p) {
                        Ok(s) => s,
                        Err(e) => {
                            out.skipped.push(format!("{who}: {e}"));
                            continue;
                        }
                    }
                }
            }
            "IFCRECTANGLEHOLLOWPROFILEDEF" => {
                let (Some(b), Some(h), Some(t)) = (dim(3), dim(4), dim(5)) else {
                    out.skipped
                        .push(format!("{who}: hollow rectangle without dimensions"));
                    continue;
                };
                match parametric(core_bim::ParametricSection::Rhs { h, b, t }) {
                    Ok(s) => s,
                    Err(e) => {
                        out.skipped.push(format!("{who}: {e}"));
                        continue;
                    }
                }
            }
            "IFCCIRCLEHOLLOWPROFILEDEF" => {
                let (Some(r), Some(t)) = (dim(3), dim(4)) else {
                    out.skipped
                        .push(format!("{who}: hollow circle without dimensions"));
                    continue;
                };
                match parametric(core_bim::ParametricSection::Chs { d: 2.0 * r, t }) {
                    Ok(s) => s,
                    Err(e) => {
                        out.skipped.push(format!("{who}: {e}"));
                        continue;
                    }
                }
            }
            "IFCCIRCLEPROFILEDEF" => {
                let Some(r) = dim(3) else {
                    out.skipped.push(format!("{who}: circle without radius"));
                    continue;
                };
                match parametric(core_bim::ParametricSection::RoundBar { d: 2.0 * r }) {
                    Ok(s) => s,
                    Err(e) => {
                        out.skipped.push(format!("{who}: {e}"));
                        continue;
                    }
                }
            }
            other => {
                out.skipped
                    .push(format!("{who}: profile type {other} not supported"));
                continue;
            }
        };
        let steel = !matches!(section, SectionRef::Rectangular { .. });
        let grade = match material.get(&id) {
            Some(g) if steel && (defaults.is_steel_grade)(g) => g.clone(),
            Some(g) if !steel && (defaults.is_concrete_class)(g) => g.clone(),
            _ => if steel {
                defaults.steel
            } else {
                defaults.concrete
            }
            .to_string(),
        };
        // section rotation: profile X is the section width; depth h = axis × X
        let u = unit(sub(end, start));
        let x = unit(sub(pf.x, mul(u, dot(pf.x, u))));
        // IFC puts the web of a channel at −X, the exporter at +X: half a turn
        let x = if matches!(
            profile.kind.as_str(),
            "IFCCSHAPEPROFILEDEF" | "IFCUSHAPEPROFILEDEF"
        ) {
            mul(x, -1.0)
        } else {
            x
        };
        // the exporter writes X = −w, so Y = u × X = h (the section depth direction)
        let h = cross(u, x);
        let mut h0 = [-u[0] * u[2], -u[1] * u[2], 1.0 - u[2] * u[2]];
        h0 = if dot(h0, h0).sqrt() < 1e-6 {
            [0.0, 1.0, 0.0]
        } else {
            unit(h0)
        };
        let rotation = dot(cross(h0, unit(h)), u)
            .atan2(dot(h0, unit(h)))
            .to_degrees();
        let rotation = if rotation.abs() < 1e-6 {
            0.0
        } else {
            rotation.rem_euclid(360.0)
        };
        let level = container.get(&id).and_then(|s| storey_name.get(s)).cloned();
        let round = |p: V3| p.map(|v| (v * 1e6).round() / 1e6);
        out.commands.push(Command::CreateMember {
            member_type: None,
            kind,
            start: round(start),
            end: round(end),
            material: grade,
            section,
            name: mark(Some(&label)),
            level,
            rotation: (rotation * 1e6).round() / 1e6,
            releases: None,
        });
    }

    // walls: a rectangle (length × thickness) extruded upwards (RFC 0006)
    let mut walls = by_kind("IFCWALL");
    walls.extend(by_kind("IFCWALLSTANDARDCASE"));
    for (id, e) in walls {
        let label = e
            .args
            .get(2)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let who = if label.is_empty() {
            format!("#{id}")
        } else {
            label.clone()
        };
        let Some(solid) = m.extrusion(e) else {
            out.skipped.push(format!("{who}: no extruded body"));
            continue;
        };
        let place = e
            .args
            .get(5)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.placement(p, 0));
        let f = place.then(
            &solid
                .args
                .get(1)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let up = f.dir([0.0, 0.0, 1.0]);
        let depth = m.len(solid.args.get(3)).unwrap_or(0.0);
        let profile = solid
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|p| m.get(p));
        let Some(profile) = profile.filter(|p| p.kind == "IFCRECTANGLEPROFILEDEF") else {
            out.skipped.push(format!(
                "{who}: only walls of a rectangular profile are imported"
            ));
            continue;
        };
        if up[2] < 0.999 {
            out.skipped
                .push(format!("{who}: only walls extruded upwards are imported"));
            continue;
        }
        let pf = f.then(
            &profile
                .args
                .get(2)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let (xd, yd) = (
            m.len(profile.args.get(3)).unwrap_or(0.0),
            m.len(profile.args.get(4)).unwrap_or(0.0),
        );
        // the longer side of the profile is the wall's length
        let (len, t, x) = if xd >= yd {
            (xd, yd, unit(pf.dir([1.0, 0.0, 0.0])))
        } else {
            (yd, xd, unit(pf.dir([0.0, 1.0, 0.0])))
        };
        let (a, b) = (add(pf.o, mul(x, -len / 2.0)), add(pf.o, mul(x, len / 2.0)));
        let grade = material
            .get(&id)
            .filter(|g| (defaults.is_concrete_class)(g))
            .cloned()
            .unwrap_or_else(|| defaults.concrete.to_string());
        out.commands.push(Command::CreateWall {
            start: [a[0], a[1]],
            end: [b[0], b[1]],
            base: pf.o[2],
            top: pf.o[2] + depth,
            thickness: t,
            material: grade,
            name: mark(Some(&label)),
            level: None,
        });
    }

    // piles: a circle extruded upwards from the toe (RFC 0006); placed with their cap below
    struct PileIn {
        who: String,
        head: V3,
        diameter: f64,
        length: f64,
        grade: String,
        label: String,
        used: bool,
    }
    let mut piles: Vec<PileIn> = vec![];
    for (id, e) in by_kind("IFCPILE") {
        let label = e
            .args
            .get(2)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let who = if label.is_empty() {
            format!("#{id}")
        } else {
            label.clone()
        };
        let Some(solid) = m.extrusion(e) else {
            out.skipped.push(format!("{who}: no extruded body"));
            continue;
        };
        let place = e
            .args
            .get(5)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.placement(p, 0));
        let f = place.then(
            &solid
                .args
                .get(1)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let depth = m.len(solid.args.get(3)).unwrap_or(0.0);
        let profile = solid
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|p| m.get(p));
        let Some(profile) = profile.filter(|p| p.kind == "IFCCIRCLEPROFILEDEF") else {
            out.skipped
                .push(format!("{who}: only round piles are imported"));
            continue;
        };
        let up = f.dir([0.0, 0.0, 1.0]);
        if up[2] < 0.999 {
            out.skipped
                .push(format!("{who}: only vertical piles are imported"));
            continue;
        }
        let pf = f.then(
            &profile
                .args
                .get(2)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let r = m.len(profile.args.get(3)).unwrap_or(0.0);
        piles.push(PileIn {
            who,
            head: add(pf.o, mul(up, depth)),
            diameter: 2.0 * r,
            length: depth,
            grade: material
                .get(&id)
                .filter(|g| (defaults.is_concrete_class)(g))
                .cloned()
                .unwrap_or_else(|| defaults.concrete.to_string()),
            label,
            used: false,
        });
    }

    // footings: a rectangle extruded vertically, under the column standing on its top centre;
    // strip footings along their profile's X, pile caps over the piles below them
    for (id, e) in by_kind("IFCFOOTING") {
        let label = e
            .args
            .get(2)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let who = if label.is_empty() {
            format!("#{id}")
        } else {
            label.clone()
        };
        let Some(solid) = m.extrusion(e) else {
            out.skipped.push(format!("{who}: no extruded body"));
            continue;
        };
        let place = e
            .args
            .get(5)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.placement(p, 0));
        let f = place.then(
            &solid
                .args
                .get(1)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let depth = m.len(solid.args.get(3)).unwrap_or(0.0);
        let profile = solid
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|p| m.get(p));
        let Some(profile) = profile.filter(|p| p.kind == "IFCRECTANGLEPROFILEDEF") else {
            out.skipped
                .push(format!("{who}: only rectangular footings are imported"));
            continue;
        };
        let pf = f.then(
            &profile
                .args
                .get(2)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let (b, l) = (
            m.len(profile.args.get(3)).unwrap_or(0.0),
            m.len(profile.args.get(4)).unwrap_or(0.0),
        );
        let top = add(pf.o, mul(f.dir([0.0, 0.0, 1.0]), depth));
        let kind = match e.args.get(8) {
            Some(Value::Enum(k)) => k.as_str(),
            _ => "",
        };
        if kind == "STRIP_FOOTING" {
            let x = unit(pf.dir([1.0, 0.0, 0.0]));
            let (a, c) = (add(top, mul(x, -b / 2.0)), add(top, mul(x, b / 2.0)));
            out.notes.push(format!(
                "{who}: allowable soil pressure not in IFC, {:.0} kPa assumed",
                DEFAULT_SOIL_PRESSURE / 1e3
            ));
            out.commands.push(Command::CreateStripFooting {
                start: [a[0], a[1]],
                end: [c[0], c[1]],
                z: top[2],
                b: l,
                h: depth,
                material: material
                    .get(&id)
                    .filter(|g| (defaults.is_concrete_class)(g))
                    .cloned()
                    .unwrap_or_else(|| defaults.concrete.to_string()),
                soil_pressure: DEFAULT_SOIL_PRESSURE,
                friction: None,
                name: mark(Some(&label)),
                level: None,
            });
            continue;
        }
        // the column whose lower end is at the top centre (imported above, by mark)
        let column = out.commands.iter().find_map(|c| match c {
            Command::CreateMember {
                kind: MemberKind::Column,
                start,
                end,
                name: Some(n),
                ..
            } => {
                let low = if start[2] <= end[2] { start } else { end };
                (dot(sub(*low, top), sub(*low, top)).sqrt() < 1e-3).then(|| n.clone())
            }
            _ => None,
        });
        let Some(column) = column else {
            out.skipped
                .push(format!("{who}: no named column stands on it"));
            continue;
        };
        let grade = material
            .get(&id)
            .filter(|g| (defaults.is_concrete_class)(g))
            .cloned()
            .unwrap_or_else(|| defaults.concrete.to_string());
        if kind == "PILE_CAP" {
            // B along X and L along Y as the cap's profile is turned in plan
            let x = pf.dir([1.0, 0.0, 0.0]);
            let (b, l) = if x[1].abs() > x[0].abs() {
                (l, b)
            } else {
                (b, l)
            };
            let tol = 1e-3;
            // the piles under it, in the order of their marks (they are renamed after the cap)
            let mut under: Vec<(String, [f64; 2])> = vec![];
            let (mut diameter, mut length) = (0.0f64, 0.0f64);
            for p in piles.iter_mut().filter(|p| !p.used) {
                let (dx, dy) = (p.head[0] - top[0], p.head[1] - top[1]);
                if dx.abs() <= b / 2.0 + tol
                    && dy.abs() <= l / 2.0 + tol
                    && p.head[2] >= top[2] - depth - tol
                    && p.head[2] <= top[2] + tol
                {
                    p.used = true;
                    under.push((p.label.clone(), [dx, dy]));
                    diameter = diameter.max(p.diameter);
                    length = length.max(p.length + (p.head[2] - (top[2] - depth)));
                }
            }
            under.sort_by(|a, b| {
                a.0.cmp(&b.0)
                    .then(a.1[0].total_cmp(&b.1[0]))
                    .then(a.1[1].total_cmp(&b.1[1]))
            });
            let offsets: Vec<[f64; 2]> = under.into_iter().map(|u| u.1).collect();
            if offsets.is_empty() {
                out.skipped
                    .push(format!("{who}: pile cap with no pile under it"));
                continue;
            }
            out.notes.push(format!(
                "{who}: pile capacity not in IFC, {:.0} kN assumed; its piles are renamed after it",
                DEFAULT_PILE_CAPACITY / 1e3
            ));
            out.commands.push(Command::CreatePileCap {
                column,
                b,
                l,
                h: depth,
                material: grade,
                piles: offsets,
                pile_diameter: diameter,
                pile_length: length,
                pile_capacity: DEFAULT_PILE_CAPACITY,
                name: mark(Some(&label)),
            });
            continue;
        }
        out.notes.push(format!(
            "{who}: allowable soil pressure not in IFC, {:.0} kPa assumed",
            DEFAULT_SOIL_PRESSURE / 1e3
        ));
        out.commands.push(Command::CreateFooting {
            column,
            b,
            l,
            h: depth,
            material: grade,
            soil_pressure: DEFAULT_SOIL_PRESSURE,
            friction: None,
            name: mark(Some(&label)),
        });
    }

    // piles under no cap
    for p in piles.into_iter().filter(|p| !p.used) {
        out.notes.push(format!(
            "{}: pile capacity not in IFC, {:.0} kN assumed",
            p.who,
            DEFAULT_PILE_CAPACITY / 1e3
        ));
        out.commands.push(Command::CreatePile {
            position: p.head,
            diameter: p.diameter,
            length: p.length,
            material: p.grade,
            capacity: DEFAULT_PILE_CAPACITY,
            name: mark(Some(&p.label)),
            level: None,
        });
    }

    // slabs
    for (id, e) in by_kind("IFCSLAB") {
        let label = e
            .args
            .get(2)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let who = if label.is_empty() {
            format!("#{id}")
        } else {
            label.clone()
        };
        let Some(solid) = m.extrusion(e) else {
            out.skipped.push(format!("{who}: no extruded body"));
            continue;
        };
        let place = e
            .args
            .get(5)
            .and_then(Value::as_ref)
            .map_or(Frame::WORLD, |p| m.placement(p, 0));
        let f = place.then(
            &solid
                .args
                .get(1)
                .and_then(Value::as_ref)
                .map_or(Frame::WORLD, |p| m.axis2(p)),
        );
        let dir = solid
            .args
            .get(2)
            .and_then(Value::as_ref)
            .and_then(|d| m.coords(d))
            .map(unit)
            .unwrap_or([0.0, 0.0, 1.0]);
        let depth = m.len(solid.args.get(3)).unwrap_or(0.0);
        let wdir = f.dir(dir);
        if (wdir[2].abs() - 1.0).abs() > 1e-6 || depth <= 0.0 {
            out.skipped.push(format!(
                "{who}: only horizontal slabs extruded vertically are imported"
            ));
            continue;
        }
        let Some(profile) = solid
            .args
            .first()
            .and_then(Value::as_ref)
            .and_then(|p| m.get(p))
        else {
            continue;
        };
        let pts: Vec<V3> = match profile.kind.as_str() {
            "IFCARBITRARYCLOSEDPROFILEDEF" => {
                let Some(poly) = profile
                    .args
                    .get(2)
                    .and_then(Value::as_ref)
                    .and_then(|p| m.get(p))
                else {
                    continue;
                };
                if poly.kind != "IFCPOLYLINE" {
                    out.skipped
                        .push(format!("{who}: slab outline is not a polyline"));
                    continue;
                }
                poly.args
                    .first()
                    .map(Value::as_list)
                    .unwrap_or(&[])
                    .iter()
                    .filter_map(|p| p.as_ref().and_then(|r| m.coords(r)))
                    .map(|p| f.point(p))
                    .collect()
            }
            "IFCRECTANGLEPROFILEDEF" => {
                let pf = f.then(
                    &profile
                        .args
                        .get(2)
                        .and_then(Value::as_ref)
                        .map_or(Frame::WORLD, |p| m.axis2(p)),
                );
                let (xd, yd) = (
                    m.len(profile.args.get(3)).unwrap_or(0.0),
                    m.len(profile.args.get(4)).unwrap_or(0.0),
                );
                [
                    [-xd / 2.0, -yd / 2.0, 0.0],
                    [xd / 2.0, -yd / 2.0, 0.0],
                    [xd / 2.0, yd / 2.0, 0.0],
                    [-xd / 2.0, yd / 2.0, 0.0],
                ]
                .into_iter()
                .map(|p| pf.point(p))
                .collect()
            }
            other => {
                out.skipped
                    .push(format!("{who}: slab profile {other} not supported"));
                continue;
            }
        };
        let mut pts = pts;
        if pts.len() > 1
            && dot(
                sub(pts[0], pts[pts.len() - 1]),
                sub(pts[0], pts[pts.len() - 1]),
            ) < 1e-12
        {
            pts.pop();
        }
        let Some(level) = container.get(&id).and_then(|s| storey_name.get(s)).cloned() else {
            out.skipped
                .push(format!("{who}: slab not contained in a storey"));
            continue;
        };
        let grade = material
            .get(&id)
            .filter(|g| (defaults.is_concrete_class)(g))
            .cloned()
            .unwrap_or_else(|| defaults.concrete.to_string());
        out.commands.push(Command::CreateSlab {
            level,
            outline: pts
                .iter()
                .map(|p| [(p[0] * 1e6).round() / 1e6, (p[1] * 1e6).round() / 1e6])
                .collect(),
            thickness: depth,
            material: grade,
            name: mark(Some(&label)),
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_strings_lists_and_typed_values() {
        let t = "ISO-10303-21;\nDATA;\n#1=IFCPERSON($,'O''Hara','P\\X2\\00F3\\X0\\rtico',(IFCLABEL('a'),2.5),.T.,-1.E-3);\nENDSEC;";
        let e = parse(t).unwrap();
        let p = &e[&1];
        assert_eq!(p.kind, "IFCPERSON");
        assert_eq!(p.args[1], Value::Str("O'Hara".into()));
        assert_eq!(p.args[2], Value::Str("Pórtico".into()));
        assert_eq!(p.args[3].as_list()[1], Value::Num(2.5));
        assert_eq!(p.args[4], Value::Enum("T".into()));
        assert_eq!(p.args[5], Value::Num(-0.001));
    }

    /// Export the example frame and the slab floor, import them back: same members, positions,
    /// sections, rotations, levels and slabs.
    #[test]
    fn round_trip_through_ifc() {
        use crate::{ExecContext, Session};
        use core_bim::{Author, ElementKind, Origin};
        let ctx = ExecContext {
            author: Author::Human { user: "t".into() },
            origin: Origin::Cli,
            intent: "t".into(),
        };
        for example in [
            include_str!("../../../examples/mixed-frame.json"),
            include_str!("../../../examples/slab-floor.json"),
            include_str!("../../../examples/concrete-foundations.json"),
        ] {
            let mut a = Session::new("a", "en-US");
            a.execute(
                &serde_json::from_str::<Vec<Command>>(example).unwrap(),
                &ctx,
            )
            .unwrap();
            let text = crate::export::ifc(a.model(), "test");
            let defaults = Defaults {
                steel: "A36",
                concrete: "C25",
                is_steel_grade: &|g| steel_domain::material::grade(g).is_some(),
                is_concrete_class: &|g| concrete_domain::material::grade(g).is_some(),
                is_profile: &|p| steel_domain::catalog::contains(p),
            };
            let imp = import(&text, &defaults).unwrap();
            assert!(imp.skipped.is_empty(), "{:?}", imp.skipped);
            let mut b = Session::new("b", "en-US");
            b.execute(&imp.commands, &ctx).unwrap();
            let key = |s: &Session| {
                let mut v: Vec<String> = s
                    .model()
                    .elements
                    .values()
                    .filter(|e| !matches!(e.kind, ElementKind::Connection { .. }))
                    .map(|e| {
                        let geo = match &e.kind {
                            ElementKind::Member {
                                axis,
                                section,
                                rotation,
                                kind,
                                ..
                            } => format!(
                                "{kind:?} {:.4},{:.4},{:.4}>{:.4},{:.4},{:.4} {section} r{:.3}",
                                axis.start.x,
                                axis.start.y,
                                axis.start.z,
                                axis.end.x,
                                axis.end.y,
                                axis.end.z,
                                rotation
                            ),
                            ElementKind::Footing { position, b, l, h } => format!(
                                "footing {:.4},{:.4},{:.4} {b:.3}x{l:.3}x{h:.3}",
                                position.x, position.y, position.z
                            ),
                            ElementKind::Slab { outline, thickness } => format!(
                                "slab {} pts z{:.4} t{thickness:.3}",
                                outline.len(),
                                outline[0].z
                            ),
                            ElementKind::StripFooting { axis, b, h } => format!(
                                "strip {:.4},{:.4}>{:.4},{:.4} z{:.4} {b:.3}x{h:.3}",
                                axis.start.x, axis.start.y, axis.end.x, axis.end.y, axis.start.z
                            ),
                            ElementKind::PileCap { position, b, l, h } => format!(
                                "cap {:.4},{:.4},{:.4} {b:.3}x{l:.3}x{h:.3}",
                                position.x, position.y, position.z
                            ),
                            ElementKind::Pile {
                                position,
                                diameter,
                                length,
                            } => format!(
                                "pile {:.4},{:.4},{:.4} d{diameter:.3} L{length:.3}",
                                position.x, position.y, position.z
                            ),
                            _ => String::new(),
                        };
                        format!("{} {} {geo}", e.label(), e.material.grade)
                    })
                    .collect();
                v.sort();
                v
            };
            assert_eq!(key(&a), key(&b));
            assert_eq!(a.model().levels.len(), b.model().levels.len());
        }
    }

    /// Parametric sections go out as their IFC profiles and come back as the same sections; an
    /// I profile that is not in the catalogs comes back as a welded I with its dimensions.
    #[test]
    fn parametric_sections_round_trip() {
        use crate::{ExecContext, Session};
        use core_bim::{Author, MemberKind, Origin, ParametricSection};
        let ctx = ExecContext {
            author: Author::Human { user: "t".into() },
            origin: Origin::Cli,
            intent: "t".into(),
        };
        let sections = [
            "PS 500x250x8x16",
            "RHS 200x100x8",
            "CHS 168.3x6.4",
            "FB 100x12.5",
            "RB 25",
            "U 150x50x3 r5",
            "Ue 200x75x20x2.65",
        ];
        let cmds: Vec<Command> = sections
            .iter()
            .enumerate()
            .map(|(i, d)| Command::CreateMember {
                member_type: None,
                kind: MemberKind::Beam,
                start: [0.0, i as f64, 3.0],
                end: [5.0, i as f64, 3.0],
                material: "A36".into(),
                section: SectionRef::Parametric(ParametricSection::parse(d).unwrap()),
                name: Some(format!("B{i}")),
                level: None,
                rotation: 0.0,
                releases: None,
            })
            .collect();
        let mut a = Session::new("a", "en-US");
        a.execute(&cmds, &ctx).unwrap();
        let text = crate::export::ifc(a.model(), "test");
        assert!(text.contains("IFCRECTANGLEHOLLOWPROFILEDEF"));
        assert!(text.contains("IFCCIRCLEHOLLOWPROFILEDEF"));
        let defaults = Defaults {
            steel: "A572-50",
            concrete: "C25",
            is_steel_grade: &|g| steel_domain::material::grade(g).is_some(),
            is_concrete_class: &|g| concrete_domain::material::grade(g).is_some(),
            is_profile: &|p| steel_domain::catalog::contains(p),
        };
        let imp = import(&text, &defaults).unwrap();
        assert!(imp.skipped.is_empty(), "{:?}", imp.skipped);
        assert!(imp.notes.iter().any(|n| n.contains("PS 500x250x8x16")));
        let mut b = Session::new("b", "en-US");
        b.execute(&imp.commands, &ctx).unwrap();
        let mut got: Vec<String> = b
            .model()
            .elements
            .values()
            .filter_map(|e| e.section().map(|s| format!("{} {s}", e.material.grade)))
            .collect();
        got.sort();
        let mut want: Vec<String> = sections.iter().map(|d| format!("A36 {d}")).collect();
        want.sort();
        assert_eq!(got, want);
    }

    /// RFC 0020: a channel is not symmetric about its web, so the side it opens to survives the
    /// export and the import: the rotation comes back. A section of the catalog keeps its name.
    #[test]
    fn channels_keep_their_side() {
        use crate::{ExecContext, Session};
        use core_bim::{Author, MemberKind, Origin};
        let ctx = ExecContext {
            author: Author::Human { user: "t".into() },
            origin: Origin::Cli,
            intent: "t".into(),
        };
        let cmds: Vec<Command> = [0.0, 90.0, 180.0]
            .iter()
            .enumerate()
            .map(|(i, rotation)| Command::CreateMember {
                member_type: None,
                kind: MemberKind::Beam,
                start: [0.0, i as f64, 3.0],
                end: [5.0, i as f64, 3.0],
                material: "A36".into(),
                section: SectionRef::Catalog {
                    designation: "Ue 200x75x25x2.65".into(),
                },
                name: Some(format!("B{i}")),
                level: None,
                rotation: *rotation,
                releases: None,
            })
            .collect();
        let mut a = Session::new("a", "en-US");
        a.execute(&cmds, &ctx).unwrap();
        let text = crate::export::ifc(a.model(), "test");
        let defaults = Defaults {
            steel: "A572-50",
            concrete: "C25",
            is_steel_grade: &|g| steel_domain::material::grade(g).is_some(),
            is_concrete_class: &|g| concrete_domain::material::grade(g).is_some(),
            is_profile: &|p| steel_domain::catalog::contains(p),
        };
        let imp = import(&text, &defaults).unwrap();
        assert!(imp.skipped.is_empty(), "{:?}", imp.skipped);
        let mut got: Vec<(String, String, f64)> = imp
            .commands
            .iter()
            .filter_map(|c| match c {
                Command::CreateMember {
                    name,
                    section,
                    rotation,
                    ..
                } => Some((name.clone().unwrap(), section.to_string(), *rotation)),
                _ => None,
            })
            .collect();
        got.sort_by(|a, b| a.0.cmp(&b.0));
        let want: Vec<(String, String, f64)> = [0.0, 90.0, 180.0]
            .iter()
            .enumerate()
            .map(|(i, r)| (format!("B{i}"), "Ue 200x75x25x2.65".to_string(), *r))
            .collect();
        assert_eq!(got, want);
    }
}
