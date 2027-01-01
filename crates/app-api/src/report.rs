//! Localized text reports, shared by CLI and MCP (output parity).

use analysis_engine::AnalysisResults;
use core_bim::{Issue, LimitState, Model};
use design_codes::{CheckResult, CheckStatus, CheckStep, StepUnit};
use i18n::{Formatter, Quantity};

fn status_label(f: &Formatter, s: CheckStatus) -> String {
    f.tr(
        match s {
            CheckStatus::Pass => "status.pass",
            CheckStatus::Fail => "status.fail",
            CheckStatus::NotApplicable => "status.na",
        },
        &[],
    )
}

pub fn checks_table(checks: &[CheckResult], f: &Formatter) -> String {
    let mut out = format!(
        "{:<8} {:<28} {:>14} {:>14} {:>7}  {:<10} {}\n",
        f.tr("report.element", &[]),
        f.tr("report.check", &[]),
        f.tr("report.demand", &[]),
        f.tr("report.capacity", &[]),
        f.tr("report.utilization", &[]),
        f.tr("report.status", &[]),
        f.tr("report.clause", &[]),
    );
    for c in checks {
        // a check that does not apply (a section the code does not cover) has no numbers
        if c.status == CheckStatus::NotApplicable && c.combination.is_empty() {
            out += &format!(
                "{:<8} {:<28} {:>14} {:>14} {:>7}  {:<10} —\n",
                c.element_label,
                f.tr(&c.check, &[]),
                "—",
                "—",
                "—",
                status_label(f, c.status),
            );
            continue;
        }
        out += &format!(
            "{:<8} {:<28} {:>14} {:>14} {:>7}  {:<10} {} [{}]\n",
            c.element_label,
            f.tr(&c.check, &[]),
            f.quantity(c.quantity, c.demand),
            f.quantity(c.quantity, c.capacity),
            f.number(c.utilization, 2),
            status_label(f, c.status),
            c.clause,
            c.combination.split(':').next().unwrap_or(""),
        );
    }
    let mut notes: Vec<&String> = checks.iter().flat_map(|c| &c.notes).collect();
    notes.sort();
    notes.dedup();
    if !notes.is_empty() {
        out += &format!("\n{}\n", f.tr("report.assumptions", &[]));
        for n in notes {
            out += &format!("  • {}\n", f.tr(n, &[]));
        }
    }
    let fails = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail)
        .count();
    let total = checks.len().to_string();
    let fails_s = fails.to_string();
    out += &format!(
        "\n{}\n",
        f.tr("report.summary", &[("total", &total), ("fail", &fails_s)])
    );
    out
}

pub fn analysis_table(r: &AnalysisResults, model: &Model, f: &Formatter) -> String {
    let mut out = format!(
        "{} {} · rev {}\n",
        f.tr("report.solver", &[]),
        r.solver,
        r.model_revision
    );
    for c in &r.combinations {
        out += &format!("  {}\n", c.name);
    }
    out += "\n";
    for m in r
        .members
        .iter()
        .filter(|m| m.limit_state == LimitState::Uls)
    {
        let label = model
            .elements
            .get(&m.element)
            .map(|e| e.label())
            .unwrap_or_default();
        out += &format!(
            "{:<8} {:<22} N={:>12} V={:>12} M={:>13}\n",
            label,
            m.combination.split(':').next().unwrap_or(""),
            f.quantity(Quantity::Force, m.n),
            f.quantity(Quantity::Force, m.shear()),
            f.quantity(Quantity::Moment, m.m_max),
        );
    }
    for w in &r.warnings {
        out += &format!("! {w}\n");
    }
    out
}

/// The load factors of every combination, the critical one, and what the analysis leaves out.
pub fn buckling_table(r: &analysis_engine::buckling::BucklingResults) -> String {
    let mut out = format!(
        "Linear buckling ({}) · rev {}\n",
        r.solver, r.model_revision
    );
    if r.solved {
        out += "Load factors on all the loads of each ultimate combination:\n";
    }
    for c in &r.combinations {
        out += &format!("  {}\n", c.combination);
        if c.modes.is_empty() {
            out += "    does not buckle the structure\n";
        }
        for m in &c.modes {
            let place = match &m.label {
                Some(l) => format!("member {l}"),
                None => "joint".to_string(),
            };
            out += &format!(
                "    {:>2}  λ = {:<10.3} joint share {:>3.0}%  largest at {place} ({:.3}, {:.3}, {:.3})\n",
                m.number,
                m.factor,
                100.0 * m.joint_share,
                m.at.x,
                m.at.y,
                m.at.z
            );
        }
    }
    if let Some((c, m)) = r.critical() {
        out += &format!("Critical: λ = {:.3} in {}\n", m.factor, c.combination);
        match r.critical_sway() {
            Some((c, m)) => {
                out += &format!("Critical sway: λ = {:.3} in {}\n", m.factor, c.combination);
            }
            None => out += "Critical sway: not among these modes (ask for more)\n",
        }
        if m.factor <= 1.0 {
            out += "! the design loads reach the elastic critical load\n";
        }
    }
    if r.solved {
        out += "Flexural buckling only (no lateral-torsional, torsional or local buckling), elastic, gross stiffness (cracked concrete buckles earlier). Bracing that is not in the 3D model does not hold the members.\n";
    }
    for w in &r.warnings {
        out += &format!("! {w}\n");
    }
    out
}

pub fn issues_text(issues: &[Issue], f: &Formatter) -> String {
    if issues.is_empty() {
        return f.tr("issue.none", &[]) + "\n";
    }
    issues
        .iter()
        .map(|i| {
            let args: Vec<(&str, &str)> = i
                .args
                .iter()
                .map(|(k, v)| (k.as_str(), v.as_str()))
                .collect();
            format!("[{:?}] {}\n", i.severity, f.tr(&i.code, &args))
        })
        .collect()
}

/// A step's value in the user's units ("311,1 cm³", "345,0 MPa", "0,658").
pub fn step_value(step: &CheckStep, f: &Formatter) -> String {
    match &step.unit {
        StepUnit::Quantity { quantity } => f.quantity(*quantity, step.value),
        StepUnit::Fixed {
            factor,
            unit,
            decimals,
        } => {
            let n = f.number(step.value * factor, *decimals);
            if unit.is_empty() {
                n
            } else {
                format!("{n} {unit}")
            }
        }
    }
}

/// Plain-text calculation record of one check (CLI `check --explain`, MCP `explain_check`,
/// "copy" in the app).
pub fn explain_text(c: &CheckResult, f: &Formatter) -> String {
    let mut out = format!(
        "{} — {} ({} {})\n{}: {}\n\n",
        c.element_label,
        f.tr(&c.check, &[]),
        c.code.to_uppercase(),
        c.clause,
        f.tr("report.combination", &[]),
        c.combination
    );
    let sym_w = c
        .steps
        .iter()
        .map(|s| s.symbol.chars().count())
        .max()
        .unwrap_or(0)
        + 2;
    for st in &c.steps {
        let formula = if st.formula.is_empty() {
            String::new()
        } else {
            format!(" = {}", st.formula)
        };
        out += &format!(
            "  {:<sym_w$}{:<44} = {}\n",
            st.symbol,
            format!("{}{formula}", f.tr(&st.label, &[])),
            step_value(st, f)
        );
    }
    out += &format!(
        "\n  {}: {}\n  {}: {}\n  {} = {} / {} = {} → {}\n",
        f.tr("report.demand", &[]),
        f.quantity(c.quantity, c.demand),
        f.tr("report.capacity", &[]),
        f.quantity(c.quantity, c.capacity),
        f.tr("report.utilization", &[]),
        f.quantity(c.quantity, c.demand.abs()),
        f.quantity(c.quantity, c.capacity),
        f.number(c.utilization, 3),
        status_label(f, c.status)
    );
    if !c.notes.is_empty() {
        out += &format!("\n{}\n", f.tr("report.assumptions", &[]));
        for n in &c.notes {
            out += &format!("  - {}\n", f.tr(n, &[]));
        }
    }
    out
}

/// Material list section of the HTML report.
fn materials_html(m: &crate::bom::MaterialList, t: &dyn Fn(&str) -> String) -> String {
    let mut h = format!("<h2>{}</h2>", t("report.materials"));
    if !m.steel.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>n</th><th>L (m)</th><th>kg/m</th><th>kg</th></tr>",
            t("bom.steel"),
            t("bom.grade"),
            t("bom.profile")
        );
        for l in &m.steel {
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.2}</td><td>{:.1}</td></tr>",
                esc(&l.grade),
                esc(&l.profile),
                l.count,
                l.length,
                l.kg_per_m,
                l.mass
            );
        }
        h += "</table>";
    }
    if !m.concrete.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>m³</th></tr>",
            t("bom.concrete"),
            t("bom.class"),
            t("bom.element")
        );
        for l in &m.concrete {
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{:.3}</td></tr>",
                esc(&l.class),
                t(&format!("bom.kind.{}", l.kind)),
                l.volume
            );
        }
        h += "</table>";
    }
    if !m.formwork.lines.is_empty() || m.formwork.not_counted > 0 {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>m²</th><th>m²/m³</th></tr>",
            t("bom.formwork"),
            t("bom.element")
        );
        for l in &m.formwork.lines {
            h += &format!(
                "<tr><td>{}</td><td>{:.2}</td><td>{:.2}</td></tr>",
                t(&format!("bom.kind.{}", l.kind)),
                l.area,
                l.m2_per_m3
            );
        }
        h += &format!(
            "<tr><td><b>{}</b></td><td>{:.2}</td><td>{:.2}</td></tr></table><p class=\"muted\">{}</p>",
            t("bom.formwork_total"),
            m.formwork.total,
            m.formwork.m2_per_m3,
            t("bom.formwork_rule")
        );
        if let Some(x) = crate::bom::formwork_left_out(&m.formwork, t) {
            h += &format!("<p class=\"muted\">{x}</p>");
        }
    }
    if !m.rebar.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>ϕ (mm)</th><th>L (m)</th><th>kg</th></tr>",
            t("bom.rebar")
        );
        for l in &m.rebar {
            h += &format!(
                "<tr><td>{:.1}</td><td>{:.1}</td><td>{:.1}</td></tr>",
                l.diameter * 1000.0,
                l.length,
                l.mass
            );
        }
        h += "</table>";
    }
    if !m.meshes.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>m²</th><th>kg</th></tr>",
            t("bom.mesh"),
            t("bom.mesh_name"),
            t("bom.grade"),
            t("bom.mesh_sheets"),
            t("bom.mesh_cut"),
        );
        for l in &m.meshes {
            h += &format!(
                "<tr><td>{} ({})</td><td>{}</td><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.1}</td></tr>",
                esc(&l.mesh),
                esc(&l.series),
                esc(&l.grade),
                l.sheets,
                l.cut,
                l.area,
                l.mass
            );
        }
        h += "</table>";
    }
    if !m.plates.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>{}</th><th>b × h (mm)</th><th>kg</th></tr>",
            t("bom.plates"),
            t("bom.connection"),
            t("bom.grade"),
            t("bom.plate")
        );
        for l in &m.plates {
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.0} × {:.0}</td><td>{:.1}</td></tr>",
                esc(&l.connection),
                esc(&l.grade),
                esc(&l.name),
                l.size[1] * 1000.0,
                l.size[2] * 1000.0,
                l.mass
            );
        }
        h += "</table>";
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>n</th><th>m²</th><th>kg</th></tr>",
            t("bom.plates_by_thickness"),
            t("bom.grade"),
            t("bom.plate")
        );
        for g in &m.plate_groups {
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{:.3}</td><td>{:.1}</td></tr>",
                esc(&g.grade),
                esc(&g.name),
                g.count,
                g.area,
                g.mass
            );
        }
        h += "</table>";
    }
    if !m.bolts.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>ϕ</th><th>L</th><th>n</th><th>{}</th><th>{}</th></tr>",
            t("bom.bolts"),
            t("bom.standard"),
            t("bom.nuts"),
            t("bom.washers")
        );
        for l in &m.bolts {
            let grade = steel_domain::catalog::bolt_grade(&l.standard);
            let d = grade
                .map(|g| g.label(l.diameter))
                .unwrap_or_else(|| format!("{:.0} mm", l.diameter * 1000.0));
            let len = l
                .length
                .map(|x| steel_domain::fasteners::length_label(l.diameter, x))
                .unwrap_or_else(|| "—".into());
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                esc(&l.standard),
                esc(&d),
                esc(&len),
                l.count,
                l.nuts,
                l.washers + l.bevelled_washers
            );
        }
        h += "</table>";
    }
    if !m.welds.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th></th><th>mm</th><th></th><th>m</th><th>kg</th></tr>",
            t("bom.welds")
        );
        for l in &m.welds {
            h += &format!(
                "<tr><td>{}</td><td>{:.0}</td><td>{}</td><td>{:.2}</td><td>{:.1}</td></tr>",
                esc(&t(&format!("bom.weld_{}", l.kind))),
                l.size * 1000.0,
                esc(&t(if l.site { "bom.site" } else { "bom.shop" })),
                l.length,
                l.mass
            );
        }
        h += "</table>";
    }
    if !m.cladding.is_empty() {
        h += &format!(
            "<h3>{}</h3><table><tr><th>{}</th><th>{}</th><th>m²</th><th>kg</th></tr>",
            t("bom.cladding"),
            t("bom.panel"),
            t("bom.manufacturer")
        );
        for l in &m.cladding {
            h += &format!(
                "<tr><td>{}</td><td>{}</td><td>{:.2}</td><td>{:.1}</td></tr>",
                esc(&l.panel),
                esc(&l.manufacturer),
                l.area,
                l.mass
            );
        }
        h += "</table>";
    }
    let tt = &m.totals;
    h += &format!(
        "<p><b>{}</b>: {:.1} kg · <b>{}</b>: {:.1} kg · <b>{}</b>: {:.3} m³ · <b>{}</b>: {:.1} kg ({:.1} kg/m³)</p><p class=\"muted\">{}</p>",
        t("bom.total_steel"),
        tt.steel_kg,
        t("bom.total_plates"),
        tt.plates_kg,
        t("bom.total_concrete"),
        tt.concrete_m3,
        t("bom.total_rebar"),
        tt.rebar_kg,
        tt.rebar_kg_per_m3,
        t("bom.note")
    );
    h
}

/// i18n key of a load case category's name (`load_category.*`; `None`: the simplified factors).
pub fn category_key(c: Option<core_bim::LoadCategory>) -> String {
    match c {
        Some(c) => format!("load_category.{}", c.id()),
        None => "load_category.none".into(),
    }
}

/// i18n keys of the values of the NBR 8681 combination settings (`combo.*`).
pub fn approach_key(a: core_bim::Approach) -> &'static str {
    match a {
        core_bim::Approach::Separated => "combo.approach.separated",
        core_bim::Approach::Grouped => "combo.approach.grouped",
    }
}
pub fn twins_key(r: core_bim::TwinRule) -> &'static str {
    match r {
        core_bim::TwinRule::Auto => "combo.twins.auto",
        core_bim::TwinRule::All => "combo.twins.all",
    }
}
pub fn special_companions_key(p: core_bim::SpecialCompanions) -> &'static str {
    match p {
        core_bim::SpecialCompanions::Psi0 => "combo.special_companions.psi0",
        core_bim::SpecialCompanions::Psi2 => "combo.special_companions.psi2",
    }
}
pub fn exceptional_companions_key(p: core_bim::ExceptionalCompanions) -> &'static str {
    match p {
        core_bim::ExceptionalCompanions::Psi2 => "combo.exc_companions.psi2",
        core_bim::ExceptionalCompanions::Psi0 => "combo.exc_companions.psi0",
        core_bim::ExceptionalCompanions::Fire => "combo.exc_companions.fire",
    }
}

/// The overrides of a load case, e.g. "γ = 1,60 · ψ2 = 0,80" (empty: the table values).
pub fn overrides_text(c: &core_bim::LoadCase, f: &Formatter) -> String {
    let mut parts: Vec<String> = [
        ("γ", c.gamma),
        ("γ fav", c.gamma_fav),
        ("ψ0", c.psi0),
        ("ψ1", c.psi1),
        ("ψ2", c.psi2),
    ]
    .into_iter()
    .filter_map(|(k, v)| v.map(|v| format!("{k} = {}", f.number(v, 2))))
    .collect();
    if c.reverses_permanent {
        parts.push(f.tr("load_category.reverses", &[]));
    }
    parts.join(" · ")
}

/// Type of a combination from its name: "ELU-ESP2: …" → "ELU-ESP".
fn combination_type(name: &str) -> &str {
    let head = name.split(':').next().unwrap_or(name).trim();
    head.trim_end_matches(|c: char| c.is_ascii_digit())
}

/// The loads part of the report: every load case with its nature (and, by NBR 8681, its
/// category and overrides), the loads of each case in words (records of every family and the
/// slabs' area loads, `slab.loads`), the NBR 8681 combination settings, the combinations
/// grouped by type with their expressions, and the notes behind them.
pub fn loads_html(model: &Model, f: &Formatter) -> String {
    let t = |k: &str| esc(&f.tr(k, &[]));
    let ws = crate::workspace::of(model);
    let nbr = ws.combinations_engine == "nbr8681";
    let cases: Vec<core_bim::LoadCase> = model.load_cases.values().cloned().collect();
    let settings = &model.combination_settings;
    let mut h = format!("<h2>{}</h2>", t("report.loads"));
    h += &format!(
        "<h3>{}</h3><table><tr><th>{}</th><th>{}</th>",
        t("report.load_cases"),
        t("report.case"),
        t("report.nature")
    );
    if nbr {
        h += &format!(
            "<th>{}</th><th>{}</th>",
            t("report.category"),
            t("report.overrides")
        );
    }
    h += "</tr>";
    for c in &cases {
        h += &format!(
            "<tr><td>{}</td><td>{}</td>",
            esc(&c.id),
            match &c.exclusive_group {
                Some(g) => format!(
                    "{} ({} {})",
                    t(&format!("ui.nature.{}", c.nature.id())),
                    t("load_case.exclusive_group"),
                    esc(g)
                ),
                None => t(&format!("ui.nature.{}", c.nature.id())),
            }
        );
        if nbr {
            let over = overrides_text(c, f);
            h += &format!(
                "<td>{}</td><td>{}</td>",
                t(&category_key(c.category)),
                if over.is_empty() {
                    "—".to_string()
                } else {
                    esc(&over)
                }
            );
        }
        h += "</tr>";
    }
    h += "</table>";
    h += &case_loads_html(model, f);
    if nbr {
        let s = &settings.nbr8681;
        let yes_no = |b: bool| t(if b { "report.yes" } else { "report.no" });
        h += &format!(
            "<h3>{}</h3><table><tr><td>{}</td><td>{}</td></tr>",
            t("report.combination_settings"),
            t("combo.approach"),
            t(approach_key(s.approach))
        );
        h += &format!(
            "<tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr></table>",
            t("combo.twins"),
            t(twins_key(s.favourable_twins)),
            t("combo.special"),
            yes_no(s.special),
            t("combo.special_companions"),
            t(special_companions_key(s.special_companions)),
            t("combo.exc_companions"),
            t(exceptional_companions_key(s.exceptional_companions))
        );
    }
    let combos = ws.combine(&cases, settings);
    h += &format!(
        "<h3>{}</h3><p class=\"muted\">{}</p><table>",
        t("report.combinations"),
        esc(ws.combinations_name)
    );
    let mut last = "";
    for c in &combos {
        let kind = combination_type(&c.name);
        if kind != last {
            h += &format!("<tr><th colspan=\"2\">{}</th></tr>", esc(kind));
            last = kind;
        }
        let (name, expr) = c.name.split_once(':').unwrap_or((&c.name, ""));
        h += &format!(
            "<tr><td>{}</td><td><code>{}</code></td></tr>",
            esc(name.trim()),
            esc(expr.trim())
        );
    }
    h += "</table>";
    let notes = ws.combination_notes(&cases, settings);
    if !notes.is_empty() {
        h += &format!("<div class=\"muted\">{} ", t("report.assumptions"));
        h += &notes.iter().map(|n| t(n)).collect::<Vec<_>>().join(" · ");
        h += "</div>";
    }
    h
}

/// The loads of each case in words: one table per case (with its nature) of the records of
/// every family and the slabs' area loads (`slab.loads`); "No loads." when there are none.
fn case_loads_html(model: &Model, f: &Formatter) -> String {
    let t = |k: &str| esc(&f.tr(k, &[]));
    let views = load_views(model, None, None, f);
    let slab_loads: Vec<(String, String, f64)> = model
        .elements
        .values()
        .filter_map(|e| {
            let o = e
                .ext
                .get(analysis_engine::grillage::LOADS_EXT)?
                .as_object()?;
            Some(
                o.iter()
                    .filter_map(|(c, v)| v.as_f64().map(|q| (c.clone(), e.label(), q)))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    if views.is_empty() && slab_loads.is_empty() {
        return format!("<p class=\"muted\">{}</p>", t("report.no_loads"));
    }
    let mut cases: Vec<&String> = views
        .iter()
        .map(|v| &v.case)
        .chain(slab_loads.iter().map(|s| &s.0))
        .collect();
    cases.sort();
    cases.dedup();
    let mut h = String::new();
    for c in cases {
        let nature = model
            .load_cases
            .get(c)
            .map(|lc| f.tr(&format!("ui.nature.{}", lc.nature.id()), &[]));
        h += &format!(
            "<h3>{}{}</h3><table>",
            esc(c),
            nature
                .map(|n| format!(" — {}", esc(&n)))
                .unwrap_or_default()
        );
        for v in views.iter().filter(|v| &v.case == c) {
            h += &format!(
                "<tr><td>{}</td><td>{}</td></tr>",
                esc(&v.target),
                esc(&v.text)
            );
        }
        for (_, slab, q) in slab_loads.iter().filter(|s| &s.0 == c) {
            h += &format!(
                "<tr><td>{}</td><td>{}</td></tr>",
                esc(slab),
                esc(&f.tr(
                    "report.slab_pressure",
                    &[("q", &f.quantity(Quantity::Pressure, *q))]
                ))
            );
        }
        h += "</table>";
    }
    h
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The last change of an element in the journal.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct ElementTrace {
    pub element: String,
    pub revision: u64,
    pub author: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proposed_by: Option<String>,
    pub intent: String,
}

/// What a report was computed from, so it can be matched to a model state later: the model's
/// SHA-256 fingerprint and revision, workspace, solver, design codes, generator and, per element,
/// the last change with its author.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct Trace {
    pub project: String,
    pub revision: u64,
    pub fingerprint: String,
    pub workspace: String,
    pub solver: String,
    pub codes: Vec<String>,
    pub generator: String,
    pub elements: Vec<ElementTrace>,
}

/// SHA-256 of the model's canonical JSON (every map in the model is ordered), in hex.
pub fn model_fingerprint(model: &Model) -> String {
    use sha2::{Digest, Sha256};
    let bytes = serde_json::to_vec(model).unwrap_or_default();
    Sha256::digest(&bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub fn trace(session: &crate::Session, generator: &str) -> Trace {
    let model = session.model();
    let mut last: std::collections::BTreeMap<core_bim::Id, ElementTrace> = Default::default();
    for tx in &session.document().journal {
        for key in tx.touched() {
            if let core_bim::EntityKey::Element(id) = key {
                last.insert(
                    id,
                    ElementTrace {
                        element: String::new(),
                        revision: tx.meta.base_revision + 1,
                        author: tx.meta.author.to_string(),
                        proposed_by: tx.meta.proposed_by.as_ref().map(|a| a.to_string()),
                        intent: tx.meta.intent.clone(),
                    },
                );
            }
        }
    }
    let mut elements: Vec<ElementTrace> = model
        .elements
        .values()
        .filter_map(|e| {
            last.remove(&e.id).map(|mut t| {
                t.element = e.label();
                t
            })
        })
        .collect();
    elements.sort_by(|a, b| a.element.cmp(&b.element));
    Trace {
        project: model.info.name.clone(),
        revision: model.revision,
        fingerprint: model_fingerprint(model),
        workspace: session.workspace().id.to_string(),
        solver: match session.slab_model() {
            crate::SlabModel::Grillage => format!("{:?}", session.solver()),
            crate::SlabModel::Shell => format!("{:?}, shell slabs", session.solver()),
        },
        codes: session
            .active_codes()
            .iter()
            .map(|c| c.to_string())
            .collect(),
        generator: generator.to_string(),
        elements,
    }
}

/// The trace embedded in a report written by [`html_report`], if any.
pub fn read_trace(html: &str) -> Option<Trace> {
    let start = html.find(TRACE_OPEN)? + TRACE_OPEN.len();
    let end = html[start..].find(TRACE_CLOSE)? + start;
    serde_json::from_str(&html[start..end]).ok()
}

const TRACE_OPEN: &str = "<!--structurecraft-trace ";
const TRACE_CLOSE: &str = " -->";

/// Self-contained HTML design report: project summary, traceability (model fingerprint,
/// revision, workspace, solver, codes, per-element authorship), the check table sorted by element,
/// the material list and every check's calculation record. Printable (browser → PDF).
pub fn html_report(model: &Model, checks: &[CheckResult], f: &Formatter, trace: &Trace) -> String {
    let generator = trace.generator.as_str();
    let t = |k: &str| esc(&f.tr(k, &[]));
    let fail = checks
        .iter()
        .filter(|c| c.status == CheckStatus::Fail)
        .count();
    let worst = checks.iter().map(|c| c.utilization).fold(0.0, f64::max);
    let mut rows: Vec<&CheckResult> = checks.iter().collect();
    rows.sort_by(|a, b| {
        a.element_label
            .cmp(&b.element_label)
            .then(b.utilization.total_cmp(&a.utilization))
    });
    let color = |u: f64| match u {
        u if u > 1.0 => "#d6322f",
        u if u > 0.9 => "#eb8228",
        u if u > 0.7 => "#d4b82c",
        _ => "#3f9e55",
    };
    let mut h = String::new();
    h += &format!(
        "<!doctype html><html lang=\"{}\"><head><meta charset=\"utf-8\"><title>{} — {}</title><style>{}</style></head><body>",
        esc(f.locale.tag()),
        esc(&model.info.name),
        t("report.title"),
        "body{font:14px/1.45 system-ui,sans-serif;margin:32px;color:#1d2330}h1{margin:0 0 4px}h2{margin-top:32px;border-bottom:2px solid #dde3ea;padding-bottom:4px}h3{margin:20px 0 6px}\
         table{border-collapse:collapse;width:100%;margin:8px 0}th,td{padding:4px 8px;border-bottom:1px solid #e6e9ee;text-align:left;vertical-align:top}\
         th{background:#f3f5f8}td.n{text-align:right;font-variant-numeric:tabular-nums;white-space:nowrap}.muted{color:#667085}\
         .bar{display:inline-block;height:10px;border-radius:3px;vertical-align:middle;margin-right:6px}.fail{color:#d6322f;font-weight:600}.pass{color:#3f9e55;font-weight:600}\
         code{font-family:ui-monospace,monospace;font-size:13px}.box{border:1px solid #e6e9ee;border-radius:6px;padding:8px 14px;margin:10px 0;page-break-inside:avoid}\
         .warn{background:#fff7e6;border:1px solid #f0c36d;padding:8px 12px;border-radius:6px}"
    );
    h += &format!(
        "<h1>{}</h1><div class=\"muted\">{} · rev {} · {}</div>",
        esc(&model.info.name),
        t("report.title"),
        model.revision,
        esc(generator)
    );
    h += &format!("<p class=\"warn\">{}</p>", t("report.disclaimer"));
    // the building's settings (RFC 0013), when it has been set up
    if let Some(b) = &model.building {
        let pages = crate::building::rows(b, f);
        if !pages.is_empty() {
            h += &format!("<h2>{}</h2>", t("report.building"));
            for (page, rows) in pages {
                h += &format!("<h3>{}</h3><table>", esc(&page));
                for (k, v) in rows {
                    h += &format!("<tr><td>{}</td><td>{}</td></tr>", esc(&k), esc(&v));
                }
                h += "</table>";
            }
        }
    }
    // traceability: what this report was computed from (machine-readable copy for --verify)
    h += &format!(
        "<h2>{}</h2><table><tr><td>{}</td><td><code>{}</code></td></tr><tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr><tr><td>{}</td><td>{}</td></tr></table><p class=\"muted\">{}</p>",
        t("report.trace"),
        t("report.fingerprint"),
        esc(&trace.fingerprint),
        t("report.revision"),
        trace.revision,
        t("report.workspace"),
        esc(&trace.workspace),
        t("report.solver"),
        esc(&trace.solver),
        t("report.codes"),
        esc(&trace.codes.join(", ")),
        t("report.verify_hint")
    );
    // machine-readable copy in a comment; "--" escaped inside the JSON so it cannot close it
    h += TRACE_OPEN;
    h += &serde_json::to_string(trace)
        .unwrap_or_default()
        .replace("--", r"-\u002d");
    h += TRACE_CLOSE;
    h += &format!(
        "<p>{} · {}: <b>{}</b></p>",
        esc(&f.tr(
            "report.summary",
            &[
                ("total", &checks.len().to_string()),
                ("fail", &fail.to_string())
            ]
        )),
        t("report.max_ratio"),
        esc(&f.number(worst, 2))
    );
    h += &loads_html(model, f);
    h += &format!(
        "<h2>{}</h2><table><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr>",
        t("report.checks"),
        t("report.element"),
        t("report.check"),
        t("report.demand"),
        t("report.capacity"),
        t("report.utilization"),
        t("report.status"),
        t("report.clause")
    );
    for c in &rows {
        let w = (c.utilization.min(1.0) * 60.0).max(2.0);
        h += &format!(
            "<tr><td><a href=\"#{id}\">{}</a></td><td>{}</td><td class=\"n\">{}</td><td class=\"n\">{}</td>\
             <td class=\"n\"><span class=\"bar\" style=\"width:{w:.0}px;background:{}\"></span>{}</td><td class=\"{}\">{}</td><td>{} {}</td></tr>",
            esc(&c.element_label),
            t(&c.check),
            esc(&f.quantity(c.quantity, c.demand)),
            esc(&f.quantity(c.quantity, c.capacity)),
            color(c.utilization),
            esc(&f.number(c.utilization, 2)),
            if c.status == CheckStatus::Fail {
                "fail"
            } else {
                "pass"
            },
            esc(&status_label(f, c.status)),
            esc(&c.code.to_uppercase()),
            esc(&c.clause),
            id = esc(&c.element_label),
        );
    }
    h += "</table>";
    h += &materials_html(&crate::bom::material_list(model), &t);
    // the bending schedule with each shape's sketch, and the steel summary (RFC 0011 §9)
    let schedule = crate::schedule::bending_schedule(model, false);
    if !schedule.is_empty() {
        let summary = crate::schedule::steel_summary(model, &schedule, 0.0);
        h += &format!("<h2>{}</h2>", t("report.schedule"));
        h += &crate::schedule::schedule_html(&schedule, &summary, &t);
    }
    h += &format!("<h2>{}</h2>", t("report.records"));
    let mut last = String::new();
    for c in &rows {
        if c.element_label != last {
            h += &format!("<h3 id=\"{0}\">{0}</h3>", esc(&c.element_label));
            if let Some(et) = trace.elements.iter().find(|e| e.element == c.element_label) {
                h += &format!(
                    "<div class=\"muted\">{}</div>",
                    esc(&f.tr(
                        "report.last_change",
                        &[
                            ("rev", &et.revision.to_string()),
                            ("author", &et.author),
                            ("intent", &et.intent)
                        ]
                    ))
                );
            }
            last = c.element_label.clone();
        }
        h += &format!(
            "<div class=\"box\"><b>{}</b> <span class=\"muted\">· {} {} · {}</span><table>",
            t(&c.check),
            esc(&c.code.to_uppercase()),
            esc(&c.clause),
            esc(&c.combination)
        );
        for st in &c.steps {
            h += &format!(
                "<tr><td><code>{}</code></td><td>{}</td><td><code>{}</code></td><td class=\"n\">{}</td></tr>",
                esc(&st.symbol),
                t(&st.label),
                esc(&st.formula),
                esc(&step_value(st, f))
            );
        }
        h += &format!(
            "<tr><td></td><td><b>{}</b></td><td></td><td class=\"n\"><b>{} / {} = {}</b> <span class=\"{}\">{}</span></td></tr></table>",
            t("report.utilization"),
            esc(&f.quantity(c.quantity, c.demand.abs())),
            esc(&f.quantity(c.quantity, c.capacity)),
            esc(&f.number(c.utilization, 3)),
            if c.status == CheckStatus::Fail {
                "fail"
            } else {
                "pass"
            },
            esc(&status_label(f, c.status))
        );
        if !c.notes.is_empty() {
            h += &format!("<div class=\"muted\">{} ", t("report.assumptions"));
            h += &c.notes.iter().map(|n| t(n)).collect::<Vec<_>>().join(" · ");
            h += "</div>";
        }
        h += "</div>";
    }
    h += "</body></html>\n";
    h
}

// ------------------------------------------------------------------ loads (RFC 0008)

/// A member load in words, without its case and member: "point 20.00 kN at 2.500 m · gravity",
/// "trapezoidal 0.00 kN/m → 8.00 kN/m from 0.000 m to 3.000 m · gravity · projected".
pub fn member_load_text(l: &core_bim::MemberLoad, length: Option<f64>, f: &Formatter) -> String {
    use core_bim::MemberLoadKind::*;
    let len = |v: f64| f.quantity(Quantity::Length, v);
    let mut text = match l.kind {
        Uniform => f.tr(
            "load.text.uniform",
            &[("q", &f.quantity(Quantity::LinearLoad, l.q))],
        ),
        Point => f.tr(
            "load.text.point",
            &[
                ("p", &f.quantity(Quantity::Force, l.q)),
                ("a", &len(l.a.unwrap_or(0.0))),
            ],
        ),
        Moment => f.tr(
            "load.text.moment",
            &[
                ("m", &f.quantity(Quantity::Moment, l.q)),
                ("a", &len(l.a.unwrap_or(0.0))),
            ],
        ),
        Trapezoidal => {
            let (q1, q2) = l.values();
            let b = match (l.b, length) {
                (Some(b), _) | (None, Some(b)) => len(b),
                (None, None) => "L".to_string(),
            };
            f.tr(
                "load.text.trapezoidal",
                &[
                    ("q1", &f.quantity(Quantity::LinearLoad, q1)),
                    ("q2", &f.quantity(Quantity::LinearLoad, q2)),
                    ("a", &len(l.a.unwrap_or(0.0))),
                    ("b", &b),
                ],
            )
        }
        Temperature => f.tr(
            "load.text.temperature",
            &[
                ("dt", &f.quantity(Quantity::TemperatureDifference, l.dt)),
                ("dty", &f.quantity(Quantity::TemperatureDifference, l.dt_y)),
                ("dtz", &f.quantity(Quantity::TemperatureDifference, l.dt_z)),
            ],
        ),
    };
    if l.kind != Temperature {
        text += &format!(
            " · {}",
            f.tr(&format!("load.dir.{}", l.direction.name()), &[])
        );
    }
    if l.projected {
        text += &format!(" · {}", f.tr("load.projected", &[]));
    }
    text
}

fn triple(f: &Formatter, q: Quantity, v: [f64; 3]) -> String {
    let (unit, k, d) = f.units.unit(q);
    format!(
        "{}; {}; {} {unit}",
        f.number(v[0] * k, d),
        f.number(v[1] * k, d),
        f.number(v[2] * k, d)
    )
}

fn point_text(f: &Formatter, p: &core_bim::Point3) -> String {
    triple(f, Quantity::Length, [p.x, p.y, p.z])
}

/// A panel load in words (RFC 0008): "point 10.00 kN at (2.500; 2.000 m) · normal",
/// "pressure 3.00 kPa over the whole panel · normal", "temperature ΔT 15.0 K, through the
/// thickness 10.0 K". Points are panel coordinates: [x, y] on slabs, [s, z] on walls.
pub fn panel_load_text(l: &core_bim::PanelLoad, f: &Formatter) -> String {
    use core_bim::PanelLoadKind::*;
    let pair = |p: &[f64; 2]| {
        let (unit, k, d) = f.units.unit(Quantity::Length);
        format!(
            "({}; {} {unit})",
            f.number(p[0] * k, d),
            f.number(p[1] * k, d)
        )
    };
    let value = match l.kind {
        Point => f.quantity(Quantity::Force, l.q),
        Line if l.q2.is_some_and(|q2| q2 != l.q) => format!(
            "{} → {}",
            f.quantity(Quantity::LinearLoad, l.q),
            f.quantity(Quantity::LinearLoad, l.q2.unwrap_or(l.q))
        ),
        Line => f.quantity(Quantity::LinearLoad, l.q),
        Pressure => f.quantity(Quantity::Pressure, l.q),
        Hydrostatic => f.tr(
            "load.text.hydrostatic",
            &[
                ("p0", &f.quantity(Quantity::Pressure, l.q)),
                (
                    "gamma",
                    &f.quantity(Quantity::UnitWeight, l.gamma.unwrap_or(0.0)),
                ),
                ("z0", &f.quantity(Quantity::Length, l.z0.unwrap_or(0.0))),
            ],
        ),
        Temperature => {
            return format!(
                "{} {}",
                f.tr("load.panel.temperature", &[]),
                f.tr(
                    "load.text.panel_temperature",
                    &[
                        ("dt", &f.quantity(Quantity::TemperatureDifference, l.dt)),
                        ("dtt", &f.quantity(Quantity::TemperatureDifference, l.dt_t)),
                    ],
                )
            );
        }
    };
    let place = match (l.kind, &l.points[..]) {
        (Point, [p, ..]) => f.tr("load.panel.at", &[("p", &pair(p))]),
        (Line, [a, b, ..]) => f.tr("load.panel.from_to", &[("a", &pair(a)), ("b", &pair(b))]),
        (_, []) => f.tr("load.panel.whole", &[]),
        (_, pts) => f.tr(
            "load.panel.over",
            &[("pts", &pts.iter().map(pair).collect::<Vec<_>>().join(" "))],
        ),
    };
    format!(
        "{} {value} {place} · {}",
        f.tr(&format!("load.panel.{}", l.kind.name()), &[]),
        f.tr(&format!("load.panel_dir.{}", l.direction.name()), &[])
    )
}

/// Where an imposed displacement acts: "C1 base" when a column or wall stands on its point,
/// else the point.
pub fn imposed_target(m: &Model, d: &core_bim::ImposedDisplacement, f: &Formatter) -> String {
    let tol = core_bim::Tolerance::default();
    let mut on: Vec<String> = m
        .elements
        .values()
        .filter(|e| e.member_kind().is_some_and(|k| k.is_vertical()))
        .filter(|e| {
            e.axis()
                .is_some_and(|a| a.lower().approx_eq(&d.position, &tol))
        })
        .map(|e| e.label())
        .collect();
    on.sort();
    match on.first() {
        Some(label) => f.tr("load.base", &[("element", label)]),
        None => format!("({})", point_text(f, &d.position)),
    }
}

/// The case, the target (an element's mark or a point) and the words of a load record of any
/// family; `None` for other entities.
pub fn load_parts(
    m: &Model,
    e: &core_bim::Entity,
    f: &Formatter,
) -> Option<(String, String, String)> {
    use core_bim::Entity;
    let label = |id: &core_bim::Id| m.elements.get(id).map_or_else(|| id.short(), |e| e.label());
    Some(match e {
        Entity::MemberLoad(l) => {
            let length = m
                .elements
                .get(&l.element)
                .and_then(|e| e.axis())
                .map(|a| a.length());
            (
                l.case.clone(),
                label(&l.element),
                member_load_text(l, length, f),
            )
        }
        Entity::NodalLoad(l) => (
            l.case.clone(),
            format!("({})", point_text(f, &l.position)),
            f.tr(
                "load.text.nodal",
                &[
                    ("f", &triple(f, Quantity::Force, l.force)),
                    ("m", &triple(f, Quantity::Moment, l.moment)),
                ],
            ),
        ),
        Entity::ImposedDisplacement(d) => (
            d.case.clone(),
            imposed_target(m, d, f),
            f.tr(
                "load.text.imposed",
                &[
                    ("u", &triple(f, Quantity::Deflection, d.translation)),
                    ("r", &triple(f, Quantity::Rotation, d.rotation)),
                ],
            ),
        ),
        Entity::PanelLoad(l) => (l.case.clone(), label(&l.element), panel_load_text(l, f)),
        _ => return None,
    })
}

/// One load record for listings (`stcad load ls`, MCP `list_loads`): its id, family, case,
/// target, a description in words and the stored record (SI).
#[derive(Debug, Clone, serde::Serialize)]
pub struct LoadView {
    pub id: String,
    /// "member", "nodal", "imposed_displacement" or "panel".
    pub family: &'static str,
    pub case: String,
    /// The element's mark (member and panel loads) or the point (nodal loads, imposed
    /// displacements).
    pub target: String,
    pub text: String,
    pub record: serde_json::Value,
}

/// The model's loads of every family, filtered by element (member and panel loads on it) and by
/// case; ordered by family, case and target.
pub fn load_views(
    m: &Model,
    element: Option<core_bim::Id>,
    case: Option<&str>,
    f: &Formatter,
) -> Vec<LoadView> {
    use core_bim::Entity;
    let records: Vec<(&'static str, core_bim::Id, Option<core_bim::Id>, Entity)> = m
        .member_loads
        .values()
        .map(|l| {
            (
                "member",
                l.id,
                Some(l.element),
                Entity::MemberLoad(l.clone()),
            )
        })
        .chain(
            m.nodal_loads
                .values()
                .map(|l| ("nodal", l.id, None, Entity::NodalLoad(l.clone()))),
        )
        .chain(m.imposed_displacements.values().map(|d| {
            (
                "imposed_displacement",
                d.id,
                None,
                Entity::ImposedDisplacement(d.clone()),
            )
        }))
        .chain(
            m.panel_loads
                .values()
                .map(|l| ("panel", l.id, Some(l.element), Entity::PanelLoad(l.clone()))),
        )
        .collect();
    let mut out: Vec<LoadView> = records
        .into_iter()
        .filter(|(_, _, on, _)| element.is_none() || *on == element)
        .filter_map(|(family, id, _, e)| {
            let (c, target, text) = load_parts(m, &e, f)?;
            if case.is_some_and(|k| k != c) {
                return None;
            }
            let record = serde_json::to_value(&e)
                .ok()
                .map(|mut v| {
                    if let Some(o) = v.as_object_mut() {
                        o.remove("entity");
                    }
                    v
                })
                .unwrap_or_default();
            Some(LoadView {
                id: id.to_string(),
                family,
                case: c,
                target,
                text,
                record,
            })
        })
        .collect();
    let rank = |f: &str| {
        ["member", "nodal", "imposed_displacement", "panel"]
            .iter()
            .position(|x| *x == f)
    };
    out.sort_by(|a, b| {
        rank(a.family)
            .cmp(&rank(b.family))
            .then(a.case.cmp(&b.case))
            .then(a.target.cmp(&b.target))
            .then(a.text.cmp(&b.text))
    });
    out
}

/// Text listing of loads: short id, case, target and description.
pub fn loads_table(views: &[LoadView], f: &Formatter) -> String {
    if views.is_empty() {
        return f.tr("report.no_loads", &[]) + "\n";
    }
    let mut out = format!(
        "{:<10} {:<6} {:<16} {}\n",
        "id",
        f.tr("report.case", &[]),
        f.tr("report.target", &[]),
        f.tr("report.load", &[])
    );
    for v in views {
        out += &format!(
            "{:<10} {:<6} {:<16} {}\n",
            &v.id[..8],
            v.case,
            v.target,
            v.text
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Command, ExecContext, Session};
    use core_bim::Origin;
    use i18n::{Locale, UnitSystem};

    fn checks() -> (Session, Vec<CheckResult>) {
        let mut s = Session::new("t", "en-US");
        let cmds: Vec<Command> =
            serde_json::from_str(include_str!("../../../examples/mixed-frame.json")).unwrap();
        s.execute(&cmds, &ExecContext::local_human(Origin::Cli, "t"))
            .unwrap();
        let c = s.check_all();
        (s, c)
    }

    /// Every record ends with the resistance used in the ratio, so the record and the
    /// verdict can never disagree.
    #[test]
    fn records_end_with_the_capacity() {
        let (_, checks) = checks();
        assert!(checks.len() >= 8);
        for c in &checks {
            let last = c
                .steps
                .last()
                .unwrap_or_else(|| panic!("{} {} has no record", c.element_label, c.check));
            assert!(
                (last.value - c.capacity).abs() <= 1e-9 * c.capacity.abs().max(1.0),
                "{} {}: last step {} != capacity {}",
                c.element_label,
                c.check,
                last.value,
                c.capacity
            );
        }
    }

    #[test]
    fn text_and_html_reports() {
        let (s, checks) = checks();
        let f = Formatter::new(Locale::PtBr, UnitSystem::SiKn);
        let sb1 = checks
            .iter()
            .find(|c| c.element_label == "SB1" && c.check == "check.bending")
            .unwrap();
        let text = explain_text(sb1, &f);
        assert!(
            text.contains("311,1 cm³") && text.contains("governed by FLT"),
            "{text}"
        );
        let html = html_report(s.model(), &checks, &f, &trace(&s, "test"));
        assert!(html.starts_with("<!doctype html>"));
        for c in &checks {
            assert!(html.contains(&format!("id=\"{}\"", c.element_label)));
        }
        assert!(!html.contains("<script"));
        // one loads section: the cases, then each case's loads in words, then the combinations
        assert_eq!(html.matches("<h2>Cargas e combinações</h2>").count(), 1);
        let at = |k: &str| html.find(k).unwrap_or_else(|| panic!("{k} missing"));
        assert!(at("<h3>Casos de carga</h3>") < at("<td>uniforme "));
        assert!(at("<td>uniforme ") < at("<h3>Combinações</h3>"));
        // the embedded trace reads back and pins the model state
        let tr = read_trace(&html).expect("trace");
        assert_eq!(tr, trace(&s, "test"));
        assert_eq!(tr.fingerprint, model_fingerprint(s.model()));
        assert_eq!(tr.fingerprint.len(), 64);
    }

    /// The loads section lists each case's category and overrides, the NBR 8681 settings,
    /// the combinations by type and their notes.
    #[test]
    fn loads_section_shows_categories_settings_combinations_and_notes() {
        let mut s = Session::new("t", "pt-BR");
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_load_case", "id": "G2", "nature": "permanent",
             "category": "self_weight_steel"},
            {"op": "create_load_case", "id": "Q2", "nature": "variable",
             "category": "storage", "psi2": 0.8},
            {"op": "create_load_case", "id": "E1", "nature": "variable",
             "reverses_permanent": true},
            {"op": "set_combination_settings",
             "nbr8681": {"approach": "grouped", "special": true}}
        ]))
        .unwrap();
        s.execute(&cmds, &ctx).unwrap();
        let f = Formatter::new(Locale::PtBr, UnitSystem::SiKn);
        let h = loads_html(s.model(), &f);
        for want in [
            "Cargas e combinações",
            "Peso próprio de estruturas metálicas",
            "Garagens, depósitos e coberturas",
            "ψ2 = 0,80",
            "Inverte o efeito das ações permanentes",
            "Nenhuma (coeficientes simplificados)",
            "Ações agrupadas",
            "Combinações especiais ou de construção",
            "Ações secundárias nas combinações excepcionais",
            "ψ2: explosão, impacto (duração muito curta)",
            "<th colspan=\"2\">ELU</th>",
            "<th colspan=\"2\">ELU-ESP</th>",
            "<th colspan=\"2\">ELS-QP</th>",
            "ABNT NBR 8681",
        ] {
            assert!(h.contains(want), "{want} missing in {h}");
        }
        // each combination's expression, and every note
        for c in s.combinations() {
            let expr = c.name.split_once(':').map_or("", |x| x.1).trim();
            assert!(h.contains(&esc(expr)), "{}", c.name);
        }
        let notes = s.combination_notes();
        assert!(!notes.is_empty());
        for n in notes {
            assert!(h.contains(&esc(&f.tr(n, &[]))), "{n}");
        }
        // and the whole report carries it
        let html = html_report(s.model(), &[], &f, &trace(&s, "test"));
        assert!(html.contains("Garagens, depósitos e coberturas"));
    }

    /// RFC 0008 phase 2: temperature loads and support movements in words, in K and mrad, a
    /// movement named by the column standing on it.
    #[test]
    fn loads_section_lists_temperature_and_support_movements() {
        let mut s = Session::new("t", "en-US");
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_member", "kind": "column", "start": [0, 0, 0], "end": [0, 0, 3],
             "material": "A572-50", "section": {"type": "catalog", "designation": "W200x46.1"},
             "name": "C1"},
            {"op": "create_load_case", "id": "T", "nature": "variable", "category": "temperature"},
            {"op": "create_load_case", "id": "R", "nature": "permanent", "category": "indirect"},
            {"op": "add_member_load", "element": "C1", "case": "T", "kind": "temperature",
             "dt": 15, "dt_y": -10},
            {"op": "add_imposed_displacement", "position": [0, 0, 0], "case": "R",
             "translation": [0, 0, -0.01], "rotation": [0, 0.0025, 0]},
            {"op": "add_imposed_displacement", "position": [5, 0, 0], "case": "R",
             "translation": [0.002, 0, 0]}
        ]))
        .unwrap();
        s.execute(&cmds, &ctx).unwrap();
        let f = Formatter::new(Locale::EnUs, UnitSystem::SiKn);
        let h = loads_html(s.model(), &f);
        for want in [
            "temperature ΔT 15.0 K, ΔTy -10.0 K, ΔTz 0.0 K",
            "<td>C1 base</td>",
            "0.0; 0.0; -10.0 mm",
            "0.00; 2.50; 0.00 mrad",
            "(5.000; 0.000; 0.000 m)",
        ] {
            assert!(h.contains(want), "{want} missing in {h}");
        }
    }

    /// RFC 0008 phase 3: panel loads in words, with pressures in kPa and unit weights in
    /// kN/m³, beside the slabs' `slab.loads`.
    #[test]
    fn loads_section_lists_panel_loads() {
        let mut s = Session::new("t", "en-US");
        let ctx = ExecContext::local_human(Origin::Cli, "t");
        let cmds: Vec<Command> = serde_json::from_value(serde_json::json!([
            {"op": "create_level", "name": "L1", "elevation": 3.0},
            {"op": "create_slab", "level": "L1", "name": "L1A", "thickness": 0.12,
             "outline": [[0, 0], [6, 0], [6, 5], [0, 5]], "material": "C30"},
            {"op": "create_wall", "start": [10, 0], "end": [14, 0], "base": 0, "top": 3,
             "thickness": 0.2, "material": "C30", "name": "PAR1"},
            {"op": "create_load_case", "id": "H", "nature": "variable"},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "kind": "point",
             "q": 10000, "points": [[2.5, 2]]},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "kind": "line",
             "q": 5000, "q2": 2000, "points": [[0, 2], [6, 2]]},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "q": 3000,
             "points": [[0, 0], [2, 0], [2, 1.5]]},
            {"op": "add_panel_load", "element": "PAR1", "case": "H", "kind": "hydrostatic",
             "gamma": 10000, "z0": 3},
            {"op": "add_panel_load", "element": "L1A", "case": "Q", "kind": "temperature",
             "dt": 15, "dt_t": 10},
            {"op": "set_extension", "element": "L1A", "key": "slab.loads", "value": {"Q": 1500}}
        ]))
        .unwrap();
        s.execute(&cmds, &ctx).unwrap();
        let f = Formatter::new(Locale::EnUs, UnitSystem::SiKn);
        let h = loads_html(s.model(), &f);
        for want in [
            "point 10.00 kN at (2.500; 2.000 m) · normal",
            "line 5.00 kN/m → 2.00 kN/m from (0.000; 2.000 m) to (6.000; 2.000 m)",
            "pressure 3.00 kPa over (0.000; 0.000 m) (2.000; 0.000 m) (2.000; 1.500 m)",
            "hydrostatic 0.00 kPa + 10.00 kN/m³ · (3.000 m − z) over the whole panel",
            "temperature ΔT 15.0 K, through the thickness 10.0 K",
            "<td>PAR1</td>",
            "pressure 1.50 kPa over the whole slab",
        ] {
            assert!(h.contains(want), "{want} missing in {h}");
        }
    }

    /// Other workspaces list the cases and combinations without NBR 8681 categories.
    #[test]
    fn loads_section_of_other_workspaces_has_no_categories() {
        let s = Session::new_in("t", "en-US", "us");
        let f = Formatter::new(Locale::EnUs, UnitSystem::SiKn);
        let h = loads_html(s.model(), &f);
        assert!(h.contains("Load cases") && h.contains("ASCE 7"));
        assert!(!h.contains("Category") && !h.contains("NBR 8681 combination settings"));
    }
}
