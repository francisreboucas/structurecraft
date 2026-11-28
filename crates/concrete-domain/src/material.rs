#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ConcreteGrade {
    /// Characteristic compressive strength (Pa).
    pub fck: f64,
}

pub const GAMMA_C: f64 = 1.4;
pub const GAMMA_S: f64 = 1.15;
/// CA-50.
pub const FYK: f64 = 500e6;

impl ConcreteGrade {
    pub fn fck_mpa(&self) -> f64 {
        self.fck / 1e6
    }
    pub fn fcd(&self) -> f64 {
        self.fck / GAMMA_C
    }
    /// Secant modulus Ecs (NBR 6118 8.2.8), granite aggregate (αE = 1.0).
    pub fn ecs(&self) -> f64 {
        let eci = 5600.0 * self.fck_mpa().sqrt() * 1e6;
        let alpha_i = (0.8 + 0.2 * self.fck_mpa() / 80.0).min(1.0);
        alpha_i * eci
    }
}

pub fn fyd() -> f64 {
    FYK / GAMMA_S
}

/// Classes available in the MVP (group I).
pub const CLASSES: &[&str] = &["C20", "C25", "C30", "C35", "C40", "C45", "C50"];

/// "C30" (ABNT), "C30/37" (EN 206, cylinder strength first) or "M30" (IS 456) → fck = 30 MPa.
/// Group I classes (20–50 MPa) in the MVP.
pub fn grade(name: &str) -> Option<ConcreteGrade> {
    let n = name.trim().to_ascii_uppercase();
    let rest = n.strip_prefix('C').or_else(|| n.strip_prefix('M'))?;
    let v: f64 = rest.split('/').next()?.trim().parse().ok()?;
    (20.0..=50.0)
        .contains(&v)
        .then_some(ConcreteGrade { fck: v * 1e6 })
}
