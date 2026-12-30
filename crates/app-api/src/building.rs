//! The building's settings (RFC 0013) on the application side: the merge patches of
//! `set_building`, the check of the material names against the environment, the values a new
//! building is offered in each workspace, and the levels the *New building* assistant makes.

use core_bim::{BuildingSettings, MemberKind, Model};
use serde_json::{Map, Value};

use crate::Command;

/// Applies a JSON merge patch (RFC 7396): objects merge key by key, `null` removes a key,
/// anything else replaces.
pub fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(p) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    let Value::Object(t) = target else {
        unreachable!("made an object above")
    };
    for (k, v) in p {
        if v.is_null() {
            t.remove(k);
        } else {
            merge_patch(t.entry(k.clone()).or_insert(Value::Null), v);
        }
    }
}

/// The merge patch that turns `before` into `after` (`None` when they are equal).
pub fn diff_patch(before: &Value, after: &Value) -> Option<Value> {
    match (before, after) {
        (Value::Object(b), Value::Object(a)) => {
            let mut out = Map::new();
            for k in b.keys().filter(|k| !a.contains_key(*k)) {
                out.insert(k.clone(), Value::Null);
            }
            for (k, v) in a {
                match b.get(k) {
                    None => {
                        out.insert(k.clone(), v.clone());
                    }
                    Some(old) => {
                        if let Some(d) = diff_patch(old, v) {
                            out.insert(k.clone(), d);
                        }
                    }
                }
            }
            (!out.is_empty()).then_some(Value::Object(out))
        }
        _ if before == after => None,
        _ => Some(after.clone()),
    }
}

/// `current` with `patch` applied, checked (values, and material names the workspace's
/// environment offers).
pub fn patched(
    current: &BuildingSettings,
    patch: &Map<String, Value>,
    ws: &crate::workspace::Workspace,
) -> Result<BuildingSettings, String> {
    let mut v = serde_json::to_value(current).map_err(|e| e.to_string())?;
    merge_patch(&mut v, &Value::Object(patch.clone()));
    let out: BuildingSettings =
        serde_json::from_value(v).map_err(|e| format!("building settings: {e}"))?;
    out.validate()?;
    check_materials(&out, ws)?;
    check_choices(&out, ws)?;
    Ok(out)
}

/// The `set_building` command that turns the model's building (none: a new one) into
/// `after`, renaming the project to `name` when it differs; `None` when nothing changes.
pub fn set_building(m: &Model, name: &str, after: &BuildingSettings) -> Option<Command> {
    let before = m.building.clone().unwrap_or_default();
    let to_value = |b: &BuildingSettings| serde_json::to_value(b).unwrap_or_default();
    let patch = diff_patch(&to_value(&before), &to_value(after));
    let name = (name.trim() != m.info.name && !name.trim().is_empty()).then(|| name.trim().into());
    if m.building.is_some() && patch.is_none() && name.is_none() {
        return None;
    }
    let settings = match patch {
        Some(Value::Object(p)) => Some(p),
        _ => None,
    };
    Some(Command::SetBuilding { name, settings })
}

/// Refuses a value the environment's building choices do not offer, and a value for a field
/// the environment does not have (RFC 0014 §7).
fn check_choices(b: &BuildingSettings, ws: &crate::workspace::Workspace) -> Result<(), String> {
    fn one<T: PartialEq + std::fmt::Debug>(
        field: &str,
        v: Option<T>,
        list: &Option<Vec<T>>,
        env: &str,
    ) -> Result<(), String> {
        match (v, list) {
            (None, _) => Ok(()),
            (Some(v), Some(l)) if l.contains(&v) => Ok(()),
            (Some(v), Some(l)) => Err(format!(
                "{field}: {v:?} is not one of the environment '{env}' ({l:?})"
            )),
            (Some(_), None) => Err(format!(
                "{field}: the environment '{env}' has no such setting"
            )),
        }
    }
    let c = ws.building;
    let (d, a) = (&b.durability, &b.actions);
    one(
        "system.occupancy",
        b.system.occupancy,
        &c.occupancies,
        ws.id,
    )?;
    one(
        "durability.exposure_class",
        d.exposure_class,
        &c.exposure_classes,
        ws.id,
    )?;
    one(
        "durability.corrosivity",
        d.corrosivity,
        &c.corrosivity,
        ws.id,
    )?;
    one("durability.protection", d.protection, &c.protection, ws.id)?;
    one(
        "durability.fire_resistance",
        d.fire_resistance,
        &c.fire_resistance,
        ws.id,
    )?;
    one(
        "actions.wind.terrain",
        a.wind.terrain,
        &c.wind_terrain,
        ws.id,
    )?;
    one("actions.wind.class", a.wind.class, &c.wind_classes, ws.id)?;
    one(
        "actions.seismic_zone",
        a.seismic_zone,
        &c.seismic_zones,
        ws.id,
    )?;
    Ok(())
}

/// Refuses material names the environment does not offer (RFC 0014).
fn check_materials(b: &BuildingSettings, ws: &crate::workspace::Workspace) -> Result<(), String> {
    let m = &b.materials;
    for (field, name) in [
        ("concrete_columns", &m.concrete_columns),
        ("concrete_beams", &m.concrete_beams),
        ("concrete_slabs", &m.concrete_slabs),
        ("concrete_walls", &m.concrete_walls),
        ("concrete_foundations", &m.concrete_foundations),
    ] {
        if let Some(n) = name
            && !ws.offers_concrete(n)
        {
            return Err(format!(
                "materials.{field}: '{n}' is not a concrete class of the environment '{}' ({})",
                ws.id,
                ws.concrete_classes.join(", ")
            ));
        }
    }
    for (field, name) in [
        ("steel_shapes", &m.steel_shapes),
        ("steel_plates", &m.steel_plates),
    ] {
        if let Some(n) = name
            && !ws.offers_steel(n)
        {
            return Err(format!(
                "materials.{field}: '{n}' is not a steel grade of the environment '{}' ({})",
                ws.id,
                ws.steel_grades.join(", ")
            ));
        }
    }
    if let Some(n) = &m.rebar
        && !ws.offers_rebar(n)
    {
        return Err(format!(
            "materials.rebar: '{n}' is not a reinforcing steel of the environment '{}' ({})",
            ws.id,
            ws.rebar_grades.join(", ")
        ));
    }
    Ok(())
}

/// Weld electrodes offered for the building.
pub const ELECTRODES: &[&str] = &["E60XX", "E70XX", "E80XX"];

/// The settings a new building is offered in a workspace: its material classes, the usual
/// criteria and, in Brazil, CAA II.
pub fn suggested(ws: &crate::workspace::Workspace) -> BuildingSettings {
    let mut b = BuildingSettings::default();
    let concrete = ws
        .concrete_classes
        .get(2)
        .or(ws.concrete_classes.first())
        .map(|c| c.to_string());
    let m = &mut b.materials;
    m.concrete_columns = concrete.clone();
    m.concrete_beams = concrete.clone();
    m.concrete_slabs = concrete.clone();
    m.concrete_walls = concrete.clone();
    m.concrete_foundations = concrete;
    m.rebar = Some(ws.rebar_grade.to_string()).filter(|r| ws.offers_rebar(r));
    m.steel_shapes = ws.steel_grades.first().map(|g| g.to_string());
    m.steel_plates = ws
        .steel_grades
        .iter()
        .find(|g| ["A36", "S275", "E250"].contains(g))
        .or(ws.steel_grades.first())
        .map(|g| g.to_string());
    m.electrode = Some("E70XX".into());
    b.system.material = Some(core_bim::SystemMaterial::Concrete);
    // class II, the moderate aggressiveness NBR 6118 takes when none is given, where the
    // environment has the classes
    if ws
        .building
        .exposure_classes
        .as_ref()
        .is_some_and(|c| c.contains(&2))
    {
        b.durability.exposure_class = Some(2);
    }
    b.criteria.floor_deflection = Some(350.0);
    b.criteria.roof_deflection = Some(250.0);
    b.criteria.drift = Some(400.0);
    b.criteria.target_utilization = Some(1.0);
    b
}

/// The concrete class the building gives a member kind, if any.
pub fn concrete_class(m: &Model, kind: MemberKind) -> Option<String> {
    m.building
        .as_ref()
        .and_then(|b| b.materials.concrete_for(kind))
        .map(str::to_string)
}

/// The concrete class of the building's foundations, if any.
pub fn foundation_class(m: &Model) -> Option<String> {
    m.building
        .as_ref()
        .and_then(|b| b.materials.concrete_foundations.clone())
}

/// The steel grade of the building's shapes, if any.
pub fn steel_grade(m: &Model) -> Option<String> {
    m.building
        .as_ref()
        .and_then(|b| b.materials.steel_shapes.clone())
}

/// The storeys of a new building, bottom to top.
#[derive(Debug, Clone, PartialEq)]
pub struct Storeys {
    /// Elevation of the lowest level (m), usually 0 (the ground floor).
    pub base: f64,
    /// Height of the first storey (m).
    pub first: f64,
    /// Number of typical storeys above the first.
    pub typical: usize,
    /// Height of the typical storeys (m).
    pub height: f64,
    /// Names: the ground floor, a typical floor ("{n}" is its number) and the roof.
    pub names: [String; 3],
}

impl Storeys {
    /// The levels: the ground floor, the first floor, the typical floors and the roof (the
    /// top one). `typical` 0 gives a one-storey building (ground and roof).
    pub fn levels(&self) -> Result<Vec<(String, f64)>, String> {
        let ok = |v: f64| v.is_finite() && (0.5..=50.0).contains(&v);
        if !self.base.is_finite() || self.base.abs() > 1000.0 {
            return Err("the base elevation must be a length (m)".into());
        }
        if !ok(self.first) || (self.typical > 0 && !ok(self.height)) {
            return Err("storey heights must be between 0.5 and 50 m".into());
        }
        if self.typical > 200 {
            return Err("at most 200 typical storeys".into());
        }
        let mut out = vec![(self.names[0].clone(), self.base)];
        let mut z = self.base + self.first;
        for n in 1..=self.typical {
            out.push((self.names[1].replace("{n}", &n.to_string()), z));
            z += self.height;
        }
        out.push((self.names[2].clone(), z));
        Ok(out)
    }

    /// The commands creating the levels.
    pub fn commands(&self) -> Result<Vec<Command>, String> {
        Ok(self
            .levels()?
            .into_iter()
            .map(|(name, elevation)| Command::CreateLevel {
                name,
                elevation: (elevation * 1e6).round() / 1e6,
            })
            .collect())
    }
}

/// The serde name of a unit enum value ("moment_frame").
pub fn id_of<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(str::to_string))
        .unwrap_or_default()
}

/// The building's settings as labelled rows, by page (`building.page.*` keys), leaving out
/// what is not given: the report's *Building* section.
pub fn rows(b: &BuildingSettings, f: &i18n::Formatter) -> Vec<(String, Vec<(String, String)>)> {
    use i18n::Quantity as Q;
    let t = |k: &str| f.tr(k, &[]);
    let e = |group: &str, id: String| f.tr(&format!("building.{group}.{id}"), &[]);
    let s = |v: &str| (!v.is_empty()).then(|| v.to_string());
    let roman = |n: u8| {
        ["I", "II", "III", "IV", "V"]
            .get(n.wrapping_sub(1) as usize)
            .map(|r| r.to_string())
    };
    let div = |prefix: &str, d: Option<f64>| {
        d.map(|d| {
            format!(
                "{prefix}/{}",
                f.number(d, if d.fract() == 0.0 { 0 } else { 1 })
            )
        })
    };
    let i = &b.identification;
    let sy = &b.system;
    let m = &b.materials;
    let d = &b.durability;
    let a = &b.actions;
    let w = &a.wind;
    let c = &b.criteria;
    let fa = &b.fabrication;
    type Fields<'a> = Vec<(&'a str, Option<String>)>;
    let pages: Vec<(&str, Fields)> = vec![
        (
            "building.page.project",
            vec![
                ("building.number", s(&i.number)),
                ("building.client", s(&i.client)),
                ("building.address", s(&i.address)),
                ("building.city", s(&i.city)),
                ("building.region", s(&i.region)),
                ("building.country", s(&i.country)),
                ("building.engineer", s(&i.engineer)),
                ("building.profession", s(&i.profession)),
                ("building.license", s(&i.license)),
                ("building.registration", s(&i.registration)),
                ("building.company", s(&i.company)),
                ("building.revision", s(&i.revision)),
                ("building.notes", s(&i.notes)),
            ],
        ),
        (
            "building.page.system",
            vec![
                (
                    "building.material",
                    sy.material.map(|v| e("material", id_of(&v))),
                ),
                (
                    "building.occupancy",
                    sy.occupancy.map(|v| e("occupancy", id_of(&v))),
                ),
                (
                    "building.stability_x",
                    sy.stability_x.map(|v| e("stability", id_of(&v))),
                ),
                (
                    "building.stability_y",
                    sy.stability_y.map(|v| e("stability", id_of(&v))),
                ),
            ],
        ),
        (
            "building.page.materials",
            vec![
                ("building.concrete_columns", m.concrete_columns.clone()),
                ("building.concrete_beams", m.concrete_beams.clone()),
                ("building.concrete_slabs", m.concrete_slabs.clone()),
                ("building.concrete_walls", m.concrete_walls.clone()),
                (
                    "building.concrete_foundations",
                    m.concrete_foundations.clone(),
                ),
                ("building.rebar", m.rebar.clone()),
                ("building.steel_shapes", m.steel_shapes.clone()),
                ("building.steel_plates", m.steel_plates.clone()),
                ("building.electrode", m.electrode.clone()),
            ],
        ),
        (
            "building.page.durability",
            vec![
                ("building.exposure_class", d.exposure_class.and_then(roman)),
                (
                    "building.corrosivity",
                    d.corrosivity.map(|v| format!("{v:?}")),
                ),
                (
                    "building.protection",
                    d.protection.map(|v| e("protection", id_of(&v))),
                ),
                (
                    "building.fire_resistance",
                    d.fire_resistance.map(|v| format!("{v} min")),
                ),
            ],
        ),
        (
            "building.page.actions",
            vec![
                (
                    "building.wind_speed",
                    w.speed.map(|v| format!("{} m/s", f.number(v, 1))),
                ),
                ("building.wind_terrain", w.terrain.and_then(roman)),
                ("building.wind_class", w.class.map(|v| format!("{v:?}"))),
                ("building.wind_s1", w.s1.map(|v| f.number(v, 2))),
                ("building.wind_s3", w.s3.map(|v| f.number(v, 2))),
                (
                    "building.seismic_zone",
                    a.seismic_zone.map(|v| v.to_string()),
                ),
                (
                    "building.temperature",
                    a.temperature.map(|v| format!("± {} K", f.number(v, 0))),
                ),
            ],
        ),
        (
            "building.page.criteria",
            vec![
                ("building.floor_deflection", div("L", c.floor_deflection)),
                ("building.roof_deflection", div("L", c.roof_deflection)),
                ("building.drift", div("H", c.drift)),
                (
                    "building.floor_frequency",
                    c.floor_frequency.map(|v| format!("{} Hz", f.number(v, 1))),
                ),
                (
                    "building.target_utilization",
                    c.target_utilization.map(|v| f.number(v, 2)),
                ),
                (
                    "building.steel_joints",
                    c.steel_joints.map(|v| e("joint", id_of(&v))),
                ),
                (
                    "building.uplift_safety",
                    c.uplift_safety.map(|v| f.number(v, 2)),
                ),
                (
                    "building.overturning_safety",
                    c.overturning_safety.map(|v| f.number(v, 2)),
                ),
                (
                    "building.sliding_safety",
                    c.sliding_safety.map(|v| f.number(v, 2)),
                ),
            ],
        ),
        (
            "building.page.fabrication",
            vec![
                (
                    "building.max_length",
                    fa.max_length.map(|v| f.quantity(Q::Length, v)),
                ),
                (
                    "building.max_weight",
                    fa.max_weight.map(|v| f.quantity(Q::Force, v)),
                ),
                (
                    "building.shop_joints",
                    fa.shop_joints.map(|v| e("joining", id_of(&v))),
                ),
                (
                    "building.site_joints",
                    fa.site_joints.map(|v| e("joining", id_of(&v))),
                ),
                (
                    "building.max_sections",
                    fa.max_sections.map(|v| v.to_string()),
                ),
            ],
        ),
    ];
    pages
        .into_iter()
        .filter_map(|(page, fields)| {
            let rows: Vec<(String, String)> = fields
                .into_iter()
                .filter_map(|(k, v)| v.map(|v| (t(k), v)))
                .collect();
            (!rows.is_empty()).then(|| (t(page), rows))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn merge_and_diff_patches_are_inverse() {
        let before = json!({"a": {"x": 1, "y": 2}, "b": "keep", "c": 3});
        let after = json!({"a": {"x": 1, "z": 5}, "b": "keep", "d": [1]});
        let patch = diff_patch(&before, &after).unwrap();
        assert_eq!(
            patch,
            json!({"a": {"y": null, "z": 5}, "c": null, "d": [1]})
        );
        let mut t = before.clone();
        merge_patch(&mut t, &patch);
        assert_eq!(t, after);
        assert!(diff_patch(&after, &after).is_none());
    }

    #[test]
    fn storeys_make_levels() {
        let s = Storeys {
            base: 0.0,
            first: 4.0,
            typical: 2,
            height: 3.0,
            names: ["Ground".into(), "Floor {n}".into(), "Roof".into()],
        };
        let l = s.levels().unwrap();
        assert_eq!(
            l,
            vec![
                ("Ground".into(), 0.0),
                ("Floor 1".into(), 4.0),
                ("Floor 2".into(), 7.0),
                ("Roof".into(), 10.0)
            ]
        );
        let one = Storeys {
            typical: 0,
            ..s.clone()
        };
        assert_eq!(one.levels().unwrap().len(), 2);
        assert!(Storeys { first: 0.0, ..s }.levels().is_err());
    }

    #[test]
    fn materials_outside_the_environment_are_refused() {
        let b = BuildingSettings::default();
        let br = crate::workspace::workspace("brazil");
        let p = json!({"materials": {"concrete_beams": "C99x"}});
        let err = patched(&b, p.as_object().unwrap(), br).unwrap_err();
        assert!(err.contains("concrete_beams"), "{err}");
        let p = json!({"materials": {"concrete_beams": "C30", "steel_shapes": "A572-50"}});
        assert!(patched(&b, p.as_object().unwrap(), br).is_ok());
        let p = json!({"materials": {"steel_shapes": "S999"}});
        assert!(patched(&b, p.as_object().unwrap(), br).is_err());
        // another environment's steel is not this one's
        let p = json!({"materials": {"steel_shapes": "S355"}});
        let err = patched(&b, p.as_object().unwrap(), br).unwrap_err();
        assert!(err.contains("'brazil'"), "{err}");
    }
}
