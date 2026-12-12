//! `stcad modal`: modal analysis of a project's 3D frame, optionally followed by a response
//! spectrum analysis.

use std::path::PathBuf;
use std::process::ExitCode;

use app_api::dynamics::{
    ModalCombination, ModalResults, Spectrum, SpectrumOptions, SpectrumResults, response_spectrum,
};
use app_api::{ApiError, Session};
use clap::Args;
use serde::Serialize;

#[derive(Args)]
pub struct ModalArgs {
    pub file: PathBuf,
    /// Number of modes (the lowest frequencies).
    #[arg(long, default_value_t = 12)]
    pub modes: usize,
    /// Mass source, CASE=FACTOR (repeatable; e.g. --mass G=1 --mass Q=0.3): the gravity loads
    /// of these cases over g. Default: every permanent case at 1.0, with the self weight.
    #[arg(long = "mass", value_parser = parse_case_factor)]
    pub mass: Vec<(String, f64)>,
    /// Response spectrum, a JSON file, e.g. {"type": "nbr15421", "ag": 1.47, "ca": 1.2,
    /// "cv": 1.7, "r": 3, "importance": 1}; also "eurocode8", "asce7" and "table" (points
    /// [[T, Sa], ...] in s and m/s²).
    #[arg(long)]
    pub spectrum: Option<PathBuf>,
    /// Direction of the ground motion: x, y, z or "dx,dy,dz".
    #[arg(long, default_value = "x")]
    pub direction: String,
    /// Modal combination: cqc or srss.
    #[arg(long, default_value = "cqc")]
    pub combination: String,
    /// Damping ratio of the CQC combination.
    #[arg(long, default_value_t = 0.05)]
    pub damping: f64,
    /// Put the mode shapes and the modal member forces in the JSON output.
    #[arg(long)]
    pub shapes: bool,
}

fn parse_case_factor(s: &str) -> Result<(String, f64), String> {
    let (case, f) = s
        .split_once('=')
        .ok_or_else(|| format!("expected CASE=FACTOR, got '{s}'"))?;
    let f: f64 = f
        .trim()
        .parse()
        .map_err(|_| format!("'{f}' is not a number"))?;
    Ok((case.trim().to_string(), f))
}

fn parse_direction(s: &str) -> Result<[f64; 3], String> {
    match s.trim().to_ascii_lowercase().as_str() {
        "x" => Ok([1.0, 0.0, 0.0]),
        "y" => Ok([0.0, 1.0, 0.0]),
        "z" => Ok([0.0, 0.0, 1.0]),
        other => {
            let v: Vec<f64> = other
                .split(',')
                .map(|c| c.trim().parse::<f64>())
                .collect::<Result<_, _>>()
                .map_err(|_| format!("direction '{s}': expected x, y, z or dx,dy,dz"))?;
            <[f64; 3]>::try_from(v)
                .map_err(|_| format!("direction '{s}': expected three components"))
        }
    }
}

#[derive(Serialize)]
struct Output<'a> {
    modal: &'a ModalResults,
    #[serde(skip_serializing_if = "Option::is_none")]
    spectrum: Option<&'a SpectrumResults>,
}

pub fn run(s: &Session, a: &ModalArgs, json: bool) -> Result<ExitCode, ApiError> {
    // the spectrum is read and checked before the analysis runs
    let spectrum = match &a.spectrum {
        None => None,
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
            let spectrum: Spectrum = serde_json::from_str(&text)
                .map_err(|e| ApiError::Other(format!("{}: {e}", path.display())))?;
            spectrum.validate().map_err(ApiError::Other)?;
            let combination = match a.combination.to_ascii_lowercase().as_str() {
                "cqc" => ModalCombination::Cqc { damping: a.damping },
                "srss" => ModalCombination::Srss,
                other => {
                    return Err(ApiError::Other(format!(
                        "unknown modal combination '{other}' (cqc, srss)"
                    )));
                }
            };
            Some(SpectrumOptions {
                spectrum,
                direction: parse_direction(&a.direction).map_err(ApiError::Other)?,
                combination,
            })
        }
    };
    let mut modal = s.modal(a.modes, a.mass.clone());
    let rs = match &spectrum {
        Some(opts) if !modal.modes.is_empty() => {
            Some(response_spectrum(&modal, opts).map_err(ApiError::Other)?)
        }
        _ => None,
    };
    if json {
        if !a.shapes {
            for m in &mut modal.modes {
                m.shape.clear();
                m.member_forces.clear();
            }
            modal.nodes.clear();
            modal.pieces.clear();
        }
        let out = Output {
            modal: &modal,
            spectrum: rs.as_ref(),
        };
        println!("{}", serde_json::to_string_pretty(&out).unwrap_or_default());
    } else {
        print!("{}", text(&modal, rs.as_ref()));
    }
    Ok(if modal.modes.is_empty() {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    })
}

fn text(modal: &ModalResults, rs: Option<&SpectrumResults>) -> String {
    use std::fmt::Write;
    let mut o = String::new();
    let _ = writeln!(o, "Modal analysis ({})", modal.solver);
    let _ = writeln!(
        o,
        "Mass of the free degrees of freedom: X {:.0} kg, Y {:.0} kg, Z {:.0} kg",
        modal.total_mass[0], modal.total_mass[1], modal.total_mass[2]
    );
    let _ = writeln!(
        o,
        "{:>4} {:>10} {:>10} {:>8} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "mode", "T (s)", "f (Hz)", "X %", "Y %", "Z %", "ΣX %", "ΣY %", "ΣZ %"
    );
    let mut sum = [0.0; 3];
    for m in &modal.modes {
        for (acc, r) in sum.iter_mut().zip(m.mass_ratio) {
            *acc += r;
        }
        let _ = writeln!(
            o,
            "{:>4} {:>10.4} {:>10.4} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2} {:>8.2}",
            m.number,
            m.period,
            m.frequency,
            100.0 * m.mass_ratio[0],
            100.0 * m.mass_ratio[1],
            100.0 * m.mass_ratio[2],
            100.0 * sum[0],
            100.0 * sum[1],
            100.0 * sum[2]
        );
    }
    if let Some(r) = rs {
        let _ = writeln!(
            o,
            "\nResponse spectrum along ({:.3}, {:.3}, {:.3}); the modes hold {:.1}% of its mass",
            r.direction[0],
            r.direction[1],
            r.direction[2],
            100.0 * r.effective_mass_ratio
        );
        let _ = writeln!(
            o,
            "{:>4} {:>10} {:>12} {:>14}",
            "mode", "T (s)", "Sa (m/s²)", "V base (kN)"
        );
        for m in &r.modes {
            let _ = writeln!(
                o,
                "{:>4} {:>10.4} {:>12.4} {:>14.2}",
                m.number,
                m.period,
                m.sa,
                m.base_shear / 1e3
            );
        }
        let _ = writeln!(
            o,
            "Base shear (combined): X {:.2} kN, Y {:.2} kN, Z {:.2} kN",
            r.base_shear[0] / 1e3,
            r.base_shear[1] / 1e3,
            r.base_shear[2] / 1e3
        );
        let peak = r
            .nodes
            .iter()
            .map(|n| (n.u[0].hypot(n.u[1]), n))
            .max_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((d, n)) = peak {
            let _ = writeln!(
                o,
                "Largest horizontal displacement: {:.2} mm at ({:.3}, {:.3}, {:.3})",
                d * 1e3,
                n.position.x,
                n.position.y,
                n.position.z
            );
        }
        for w in &r.warnings {
            let _ = writeln!(o, "warning: {w}");
        }
    }
    for w in &modal.warnings {
        let _ = writeln!(o, "warning: {w}");
    }
    o
}
