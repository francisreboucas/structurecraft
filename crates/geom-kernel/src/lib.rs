//! `geom-kernel`: primitivas geométricas e tolerâncias.
//!
//! Convenção global: unidades SI internas (m), Z para cima. Conversões de unidade
//! acontecem apenas nas bordas (UI/CLI/MCP via crate `i18n`).
//!
//! Fase 2+: sólidos (B-rep leve ou malhas), planos de trabalho, cortes/vistas, snaps.

use serde::{Deserialize, Serialize};

/// Tolerâncias de modelagem. Centralizadas para que todos os módulos concordem
/// sobre "o mesmo ponto" (crítico na derivação do modelo analítico).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Tolerance {
    /// Distância abaixo da qual dois pontos são considerados coincidentes (m).
    pub length: f64,
}

impl Default for Tolerance {
    fn default() -> Self {
        Self { length: 1e-4 } // 0,1 mm
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Point3 {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

impl Point3 {
    pub const fn new(x: f64, y: f64, z: f64) -> Self {
        Self { x, y, z }
    }

    pub fn distance(&self, o: &Point3) -> f64 {
        ((self.x - o.x).powi(2) + (self.y - o.y).powi(2) + (self.z - o.z).powi(2)).sqrt()
    }

    pub fn approx_eq(&self, o: &Point3, tol: &Tolerance) -> bool {
        self.distance(o) <= tol.length
    }
}

impl From<[f64; 3]> for Point3 {
    fn from(a: [f64; 3]) -> Self {
        Self::new(a[0], a[1], a[2])
    }
}

/// Eixo de uma barra (viga, pilar, diagonal).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Line3 {
    pub start: Point3,
    pub end: Point3,
}

impl Line3 {
    pub const fn new(start: Point3, end: Point3) -> Self {
        Self { start, end }
    }

    pub fn length(&self) -> f64 {
        self.start.distance(&self.end)
    }

    /// Projeção horizontal desprezível => elemento vertical.
    pub fn is_vertical(&self, tol: &Tolerance) -> bool {
        let dx = self.end.x - self.start.x;
        let dy = self.end.y - self.start.y;
        (dx * dx + dy * dy).sqrt() <= tol.length
    }

    pub fn lower(&self) -> Point3 {
        if self.start.z <= self.end.z {
            self.start
        } else {
            self.end
        }
    }

    pub fn upper(&self) -> Point3 {
        if self.start.z <= self.end.z {
            self.end
        } else {
            self.start
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_basics() {
        let l = Line3::new(Point3::new(0.0, 0.0, 0.0), Point3::new(0.0, 0.0, 3.0));
        assert!((l.length() - 3.0).abs() < 1e-12);
        assert!(l.is_vertical(&Tolerance::default()));
        assert_eq!(l.upper().z, 3.0);
    }
}
