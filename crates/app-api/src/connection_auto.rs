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

/// Automatic paths that are optional in their template: left out, they keep the template's
/// default (as before RFC 0019); only `"auto"` or the `auto` list makes them follow the beam.
const OPTIONAL: &[&str] = &["edge"];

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
            None => !OPTIONAL.contains(p),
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
        ("end_plate" | "shear_tab", "edge") => lay.edge.into(),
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

/// JSON Merge Patch (RFC 7396): objects merge key by key, `null` removes a key, anything else
/// replaces.
fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Default::default());
    }
    let t = target.as_object_mut().expect("object");
    for (k, v) in p {
        if v.is_null() {
            t.remove(k);
        } else {
            merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

/// The spec `set_connection` plans from: the stored `params` with `patch` merged into them
/// (RFC 0019 §1.5). A value the patch gives a number becomes fixed (it leaves the `auto`
/// list); `"auto"` (or `null`, the template's default) makes it automatic again, which
/// [`prepare`] then records. A patch that gives its own `auto` list sets it as it is.
/// The template cannot change.
pub fn merge(before: &Value, patch: &Value) -> Result<Value, String> {
    if !patch.is_object() {
        return Err("the parameters of a connection are an object".into());
    }
    if let Some(t) = patch.get("template")
        && Some(t) != before.get("template")
    {
        return Err(
            "set_connection cannot change the template: delete the connection and create another"
                .into(),
        );
    }
    let mut after = before.clone();
    merge_patch(&mut after, patch);
    // a patch's own list is taken as it is (an editor sends the values and the list together);
    // otherwise a path given a value other than "auto" is fixed
    let kept: Vec<Value> = if patch.get("auto").is_some() {
        listed(patch).into_iter().map(Value::from).collect()
    } else {
        listed(before)
            .into_iter()
            .filter(|p| match get(patch, p) {
                None => true,
                Some(Value::String(s)) => s == AUTO,
                Some(_) => false,
            })
            .map(Value::from)
            .collect()
    };
    let obj = after.as_object_mut().expect("merged into an object");
    if kept.is_empty() {
        obj.remove("auto");
    } else {
        obj.insert("auto".into(), Value::Array(kept));
    }
    Ok(after)
}

/// The merge patch that turns `before` into `after` (what an editor sends to
/// `set_connection`): the changed values, `null` for the removed keys.
pub fn diff(before: &Value, after: &Value) -> Value {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            let mut out = serde_json::Map::new();
            for (k, v) in a {
                match b.get(k) {
                    Some(old) if old == v => {}
                    Some(old) if old.is_object() && v.is_object() => {
                        out.insert(k.clone(), diff(old, v));
                    }
                    _ => {
                        out.insert(k.clone(), v.clone());
                    }
                }
            }
            for k in b.keys().filter(|k| !a.contains_key(*k)) {
                out.insert(k.clone(), Value::Null);
            }
            Value::Object(out)
        }
        _ => after.clone(),
    }
}

/// The issues of the connections whose fixed values no longer fit their beam (RFC 0019 §1.4):
/// warnings, so the user sees which connections a change of section left wrong. Automatic
/// values fit by construction and are not checked.
pub fn fit_issues(m: &Model) -> Vec<core_bim::Issue> {
    let mut out = vec![];
    for e in m.elements.values() {
        let ElementKind::Connection {
            members, params, ..
        } = &e.kind
        else {
            continue;
        };
        let Ok(spec) = ConnectionSpec::from_params(params) else {
            continue;
        };
        let Some(supported) = members.first().and_then(|id| m.elements.get(id)) else {
            continue;
        };
        if !matches!(
            spec.template,
            ConnectionTemplate::EndPlate { .. }
                | ConnectionTemplate::ShearTab { .. }
                | ConnectionTemplate::ClipAngle { .. }
        ) {
            continue;
        }
        let s = crate::parts3d::sizes(supported);
        let fixed = |p: &str| !spec.is_auto(p);
        let Some(b) = spec.template.bolts() else {
            continue;
        };
        let d = b.bolt.diameter;
        let d0 = d + steel_domain::connection::hole_clearance(d);
        let mut push = |code: &str, args: &[(&str, String)]| {
            let mut a: BTreeMap<String, String> = args
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect();
            a.insert("element".into(), e.label());
            a.insert("member".into(), supported.label());
            out.push(core_bim::Issue {
                severity: core_bim::Severity::Warning,
                code: code.into(),
                entity: Some(e.id),
                args: a,
            });
        };
        let mm = |v: f64| format!("{:.0}", v * 1e3);
        // the bolt group between the flanges, root radii taken as the flange thickness
        let clear = s.d - 4.0 * s.tf;
        let edge = match &spec.template {
            ConnectionTemplate::EndPlate { edge, .. }
            | ConnectionTemplate::ShearTab { edge, .. } => edge.unwrap_or(1.5 * d0),
            _ => 1.5 * d0,
        };
        let group = b.rows.saturating_sub(1) as f64 * b.pitch + 2.0 * edge;
        if (fixed("bolts.rows") || fixed("bolts.pitch")) && group > clear + 1e-9 {
            push(
                "issue.connection_bolts_outside_web",
                &[
                    ("group", mm(group)),
                    ("clear", mm(clear)),
                    ("rows", b.rows.to_string()),
                ],
            );
        }
        match &spec.template {
            ConnectionTemplate::EndPlate { .. }
                if fixed("bolts.gauge") && b.cols > 1 && b.gauge > s.bf - 2.0 * edge + 1e-9 =>
            {
                push(
                    "issue.connection_gauge_outside_flange",
                    &[("gauge", mm(b.gauge)), ("bf", mm(s.bf))],
                );
            }
            ConnectionTemplate::ShearTab {
                plate_thickness, ..
            } if fixed("plate_thickness") && *plate_thickness + 1e-9 < s.tw => {
                push(
                    "issue.connection_plate_thinner_than_web",
                    &[
                        ("t", mm(*plate_thickness)),
                        ("tw", format!("{:.1}", s.tw * 1e3)),
                    ],
                );
            }
            ConnectionTemplate::ClipAngle { angle_leg, .. }
                if fixed("bolts.bolt.diameter") || fixed("angle_leg") =>
            {
                let table = crate::components::Detailing::of_model(m).rows;
                if let Some((_, max)) = table.and_then(|t| t.angle(*angle_leg))
                    && d > max + 1e-9
                {
                    push(
                        "issue.connection_bolt_too_large_for_leg",
                        &[("d", mm(d)), ("leg", mm(*angle_leg)), ("max", mm(max))],
                    );
                }
            }
            _ => {}
        }
    }
    out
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
    fn a_patch_fixes_values_and_returns_them_to_auto() {
        let before = serde_json::json!({"template": "end_plate",
            "bolts": {"rows": 3, "pitch": 0.075, "cols": 2},
            "auto": ["bolts.rows", "bolts.pitch"]});
        // a number fixes it, the rest stay automatic
        let after = merge(&before, &serde_json::json!({"bolts": {"rows": 5}})).unwrap();
        assert_eq!(after["bolts"]["rows"], 5);
        assert_eq!(after["bolts"]["cols"], 2, "the rest is kept");
        assert_eq!(after["auto"], serde_json::json!(["bolts.pitch"]));
        // "auto" keeps it automatic; prepare adds the ones that were fixed
        let again = merge(&after, &serde_json::json!({"bolts": {"rows": "auto"}})).unwrap();
        assert_eq!(again["bolts"]["rows"], "auto");
        // an editor's own list wins over the values it sends with it
        let listed = merge(
            &after,
            &serde_json::json!({"bolts": {"rows": 6}, "auto": ["bolts.rows", "bolts.pitch"]}),
        )
        .unwrap();
        assert_eq!(
            listed["auto"],
            serde_json::json!(["bolts.rows", "bolts.pitch"])
        );
        // null removes a key (an optional value back to its default)
        let edged = serde_json::json!({"template": "end_plate", "edge": 0.04});
        let plain = merge(&edged, &serde_json::json!({"edge": null})).unwrap();
        assert!(plain.get("edge").is_none());
        // the template stays
        let other = serde_json::json!({"template": "shear_tab"});
        assert!(merge(&before, &other).is_err());
    }

    #[test]
    fn an_editor_sends_what_it_changed() {
        let before = serde_json::json!({"template": "base_plate", "b": 0.3,
            "stiffeners": {"t": 0.01}, "anchors": {"rows": 2, "cols": 2}});
        let mut after = before.clone();
        after["anchors"]["rows"] = 3.into();
        after.as_object_mut().unwrap().remove("stiffeners");
        let patch = diff(&before, &after);
        assert_eq!(
            patch,
            serde_json::json!({"anchors": {"rows": 3}, "stiffeners": null})
        );
        let mut round = before.clone();
        merge_patch(&mut round, &patch);
        assert_eq!(round, after);
    }
}
