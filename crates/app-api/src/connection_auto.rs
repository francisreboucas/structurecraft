//! Connections that follow their members (RFC 0019 §1). A shear tab, end plate or clip angle
//! lists in `auto` the values it takes from the supported beam (bolt diameter, rows, pitch,
//! plate sizes, weld length). The connection stores their current numbers, so every reader
//! (checks, 3D, bill of materials, drawings, IFC) keeps reading plain numbers; the planner
//! recomputes them at the end of every batch ([`refresh`]), so whatever command changed the
//! beam (a new section, a new type, an import, a plugin) the connection follows it in the same
//! transaction, and undo brings both back together. Values not listed are fixed and never move.

use std::collections::{BTreeMap, HashSet};

use core_bim::{Element, ElementKind, Entity, Id, Model, Op};
use serde_json::Value;
use steel_domain::connection::{ConnectionSpec, ConnectionTemplate};

use crate::components::{self, Detailing, Fixed, Layout};
use crate::workspace::Workspace;

/// The word a spec uses for a value that follows the members.
pub const AUTO: &str = "auto";

fn get<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |v, k| v.get(k))
}

fn set(v: &mut Value, path: &str, x: Value) {
    let mut cur = v;
    let mut keys = path.split('.').peekable();
    while let Some(k) = keys.next() {
        if !cur.is_object() {
            *cur = Value::Object(Default::default());
        }
        let obj = cur.as_object_mut().expect("object");
        if keys.peek().is_none() {
            obj.insert(k.to_string(), x);
            return;
        }
        cur = obj
            .entry(k)
            .or_insert_with(|| Value::Object(Default::default()));
    }
}

fn template_of(spec: &Value) -> Option<&str> {
    spec.get("template").and_then(Value::as_str)
}

/// The automatic values a spec lists.
pub fn listed(spec: &Value) -> Vec<String> {
    spec.get("auto")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|p| p.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// Gets a `create_connection` spec ready for [`resolve`]: a value of the template's automatic
/// ones that is `"auto"` or left out joins the spec's `auto` list (with a placeholder until it
/// is resolved), and missing bolts and welds get the template's defaults (the project's bolt
/// standard, one bolt column on a shear tab or clip angle, two on an end plate, a 5 mm fillet).
/// So `{"template": "end_plate"}` is a complete spec. Templates without automatic values are
/// left as they are, `"auto"` in them is refused.
pub fn prepare(spec: &mut Value, ws: &Workspace, det: &Detailing) -> Result<(), String> {
    let Some(template) = template_of(spec).map(str::to_string) else {
        return Ok(());
    };
    let paths = ConnectionTemplate::auto_paths_for(&template);
    let mut auto = listed(spec);
    if paths.is_empty() {
        if !auto.is_empty() {
            return Err(format!("{template} has no automatic values"));
        }
        return Ok(());
    }
    if let Some(p) = auto.iter().find(|p| !paths.contains(&p.as_str())) {
        return Err(format!(
            "'{p}' cannot be automatic in {template} (only {})",
            paths.join(", ")
        ));
    }
    // the groups a template needs, with its defaults
    if get(spec, "bolts").is_none() {
        set(spec, "bolts", Value::Object(Default::default()));
    }
    if get(spec, "bolts.bolt.standard").is_none() {
        let standard = det.bolt(ws, false, 0.019).standard;
        set(spec, "bolts.bolt.standard", standard.into());
    }
    if get(spec, "bolts.cols").is_none() {
        let cols = if template == "end_plate" { 2 } else { 1 };
        set(spec, "bolts.cols", cols.into());
    }
    if template != "end_plate" && get(spec, "bolts.gauge").is_none() {
        set(spec, "bolts.gauge", 0.0.into());
    }
    if paths.contains(&"weld.length") && get(spec, "weld").is_none() {
        set(
            spec,
            "weld",
            serde_json::json!({"type": "fillet", "throat": 0.005}),
        );
    }
    for p in paths {
        let is_auto = match get(spec, p) {
            None => true,
            Some(Value::String(s)) if s == AUTO => true,
            Some(_) => false,
        };
        if is_auto && !auto.iter().any(|a| a == p) {
            auto.push(p.to_string());
        }
        if auto.iter().any(|a| a == p) {
            // a placeholder of the right type, replaced by `resolve`
            set(spec, p, 0.into());
        }
    }
    // the template's order, so that equal lists compare equal
    let ordered: Vec<Value> = paths
        .iter()
        .filter(|p| auto.iter().any(|a| a == *p))
        .map(|p| Value::from(*p))
        .collect();
    let obj = spec
        .as_object_mut()
        .ok_or("a connection spec is an object")?;
    if ordered.is_empty() {
        obj.remove("auto");
    } else {
        obj.insert("auto".into(), Value::Array(ordered));
    }
    Ok(())
}

/// The value of an automatic `path` of `template` in a layout.
fn value_of(template: &str, path: &str, lay: &Layout) -> Option<Value> {
    Some(match (template, path) {
        (_, "bolts.bolt.diameter") => lay.bolt.diameter.into(),
        (_, "bolts.rows") => lay.rows.into(),
        (_, "bolts.pitch") => lay.pitch.into(),
        ("end_plate", "bolts.gauge") => lay.end_gauge.into(),
        ("end_plate", "plate_thickness") => lay.end_plate_thickness.into(),
        ("shear_tab", "plate_thickness") => lay.tab_thickness.into(),
        ("clip_angle", "angle_leg") => lay.angle_leg.into(),
        ("clip_angle", "angle_thickness") => lay.angle_thickness.into(),
        (_, "plate_height" | "angle_length" | "weld.length") => lay.height.into(),
        _ => return None,
    })
}

/// Computes the automatic values of a connection spec (as `create_connection` receives it, or
/// a connection's stored `params`) for its supported member `supported` in model `m`, around
/// its fixed values: a fixed diameter still gets the rows that fill the beam's web at its
/// pitch, fixed rows still get the height they need. Does nothing without automatic values.
pub fn resolve(m: &Model, supported: &Element, spec: &mut Value) -> Result<(), String> {
    let auto = listed(spec);
    if auto.is_empty() {
        return Ok(());
    }
    let template = template_of(spec)
        .ok_or("a connection spec needs its template")?
        .to_string();
    let ws = crate::workspace::of(m);
    let det = Detailing::of_model(m);
    let sizes = crate::parts3d::sizes(supported);
    let fixed_of = |path: &str| {
        (!auto.iter().any(|a| a == path))
            .then(|| get(spec, path))
            .flatten()
    };
    let fixed = Fixed {
        standard: get(spec, "bolts.bolt.standard")
            .and_then(Value::as_str)
            .map(str::to_string),
        diameter: fixed_of("bolts.bolt.diameter").and_then(Value::as_f64),
        rows: fixed_of("bolts.rows")
            .and_then(Value::as_u64)
            .map(|r| r as u32),
        pitch: fixed_of("bolts.pitch").and_then(Value::as_f64),
    };
    let lay = components::layout(ws, &det, sizes, &fixed);
    for p in &auto {
        let v = value_of(&template, p, &lay)
            .ok_or_else(|| format!("'{p}' cannot be automatic in {template}"))?;
        set(spec, p, v);
    }
    Ok(())
}

/// The updates that bring the connections with automatic values in line with their members, as
/// the last operations of a batch whose operations `done` gave model `m` (RFC 0019 §1.3): those
/// on a member the batch changed, and those the batch changed itself. A connection whose values
/// already match, or whose recomputed spec would not be valid, is left alone.
pub fn refresh(m: &Model, done: &[Op]) -> Vec<Op> {
    let touched: HashSet<Id> = done
        .iter()
        .filter_map(|op| match op {
            Op::Insert { after: e } | Op::Update { after: e, .. } => match e {
                Entity::Element(x) => Some(x.id),
                _ => None,
            },
            Op::Delete { .. } => None,
        })
        .collect();
    if touched.is_empty() {
        return vec![];
    }
    let mut ops = vec![];
    for e in m.elements.values() {
        let ElementKind::Connection {
            template,
            members,
            params,
        } = &e.kind
        else {
            continue;
        };
        if !params
            .get("auto")
            .is_some_and(|a| a.as_array().is_some_and(|a| !a.is_empty()))
        {
            continue;
        }
        if !touched.contains(&e.id) && !members.first().is_some_and(|id| touched.contains(id)) {
            continue;
        }
        let Some(supported) = members.first().and_then(|id| m.elements.get(id)) else {
            continue;
        };
        let mut spec = Value::Object(params.clone().into_iter().collect());
        if resolve(m, supported, &mut spec).is_err() {
            continue;
        }
        let fresh: BTreeMap<String, Value> = match spec {
            Value::Object(o) => o.into_iter().collect(),
            _ => continue,
        };
        if &fresh == params {
            continue;
        }
        if !ConnectionSpec::from_params(&fresh).is_ok_and(|s| s.validate().is_ok()) {
            continue;
        }
        let mut after = e.clone();
        after.kind = ElementKind::Connection {
            template: template.clone(),
            members: members.clone(),
            params: fresh,
        };
        ops.push(Op::Update {
            before: Entity::Element(e.clone()),
            after: Entity::Element(after),
        });
    }
    ops
}

/// After an editor changed a spec from `before` to `after`, the automatic values the user
/// typed become fixed: they leave `after`'s `auto` list.
pub fn fix_edited(before: &Value, after: &mut Value) {
    let auto = listed(after);
    if auto.is_empty() {
        return;
    }
    let kept: Vec<Value> = auto
        .iter()
        .filter(|p| get(before, p) == get(after, p))
        .map(|p| Value::from(p.as_str()))
        .collect();
    if let Some(obj) = after.as_object_mut() {
        if kept.is_empty() {
            obj.remove("auto");
        } else {
            obj.insert("auto".into(), Value::Array(kept));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_get_and_set() {
        let mut v = serde_json::json!({"bolts": {"rows": 3}});
        assert_eq!(get(&v, "bolts.rows"), Some(&Value::from(3)));
        set(&mut v, "bolts.bolt.diameter", 0.02.into());
        set(&mut v, "plate_thickness", 0.01.into());
        assert_eq!(v["bolts"]["bolt"]["diameter"], 0.02);
        assert_eq!(v["bolts"]["rows"], 3);
        assert_eq!(v["plate_thickness"], 0.01);
    }

    #[test]
    fn an_edited_value_becomes_fixed() {
        let before = serde_json::json!({"bolts": {"rows": 3, "pitch": 0.075},
            "auto": ["bolts.rows", "bolts.pitch"]});
        let mut after = before.clone();
        after["bolts"]["rows"] = 5.into();
        fix_edited(&before, &mut after);
        assert_eq!(after["auto"], serde_json::json!(["bolts.pitch"]));
        after["bolts"]["pitch"] = 0.08.into();
        let b2 = serde_json::json!({"bolts": {"rows": 5, "pitch": 0.075},
            "auto": ["bolts.pitch"]});
        fix_edited(&b2, &mut after);
        assert!(after.get("auto").is_none());
    }
}
