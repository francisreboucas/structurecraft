//! Relatórios textuais localizados, compartilhados por CLI e MCP (paridade de saída).

use analysis_engine::AnalysisResults;
use core_bim::{Issue, LimitState, Model};
use design_codes::{CheckResult, CheckStatus};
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
            f.quantity(Quantity::Force, m.v_max),
            f.quantity(Quantity::Moment, m.m_max),
        );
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
