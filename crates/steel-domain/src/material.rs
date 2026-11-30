#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteelGrade {
    pub name: &'static str,
    /// Yield strength (Pa) of the thinnest products.
    pub fy: f64,
    /// Ultimate tensile strength (Pa).
    pub fu: f64,
    pub e: f64,
    /// Lower yield strengths of thicker products, as the product standard gives them:
    /// (thickness above which it applies (m), fy (Pa)), thinnest first.
    pub fy_thick: &'static [(f64, f64)],
}

impl SteelGrade {
    /// Yield strength (Pa) of a product of thickness `t` (m): plates and flanges thicker than
    /// the standard's limits have a lower fy (EN 10025-2, IS 2062, ASTM A36 above 200 mm).
    pub fn fy_at(&self, t: f64) -> f64 {
        self.fy_thick
            .iter()
            .take_while(|(above, _)| t > *above + 1e-9)
            .last()
            .map_or(self.fy, |(_, fy)| *fy)
    }

    /// The grade as a product of thickness `t` (m): `fy` is the one at that thickness.
    pub fn at_thickness(&self, t: f64) -> SteelGrade {
        SteelGrade {
            fy: self.fy_at(t),
            ..*self
        }
    }
}

pub const E_STEEL: f64 = 200e9;

const GRADES: &[SteelGrade] = &[
    SteelGrade {
        name: "A36",
        fy: 250e6,
        fu: 400e6,
        e: E_STEEL,
        fy_thick: &[(0.2, 220e6)],
    },
    SteelGrade {
        name: "A572-50",
        fy: 345e6,
        fu: 450e6,
        e: E_STEEL,
        fy_thick: &[],
    },
    SteelGrade {
        name: "A992",
        fy: 345e6,
        fu: 450e6,
        e: E_STEEL,
        fy_thick: &[],
    },
    SteelGrade {
        name: "S235",
        fy: 235e6,
        fu: 360e6,
        e: 210e9,
        fy_thick: &[(0.016, 225e6), (0.04, 215e6), (0.1, 195e6)],
    },
    SteelGrade {
        name: "S275",
        fy: 275e6,
        fu: 430e6,
        e: 210e9,
        fy_thick: &[
            (0.016, 265e6),
            (0.04, 255e6),
            (0.063, 245e6),
            (0.08, 235e6),
            (0.1, 225e6),
        ],
    },
    SteelGrade {
        name: "S355",
        fy: 355e6,
        fu: 490e6,
        e: 210e9,
        fy_thick: &[
            (0.016, 345e6),
            (0.04, 335e6),
            (0.063, 325e6),
            (0.08, 315e6),
            (0.1, 295e6),
        ],
    },
    SteelGrade {
        name: "E250",
        fy: 250e6,
        fu: 410e6,
        e: E_STEEL,
        fy_thick: &[(0.02, 240e6), (0.04, 230e6)],
    },
    SteelGrade {
        name: "E350",
        fy: 350e6,
        fu: 490e6,
        e: E_STEEL,
        fy_thick: &[(0.02, 330e6), (0.04, 320e6)],
    },
    SteelGrade {
        name: "AR350",
        fy: 350e6,
        fu: 450e6,
        e: E_STEEL,
        fy_thick: &[],
    },
];

/// Names of the available steel grades (for UI lists and discovery via MCP).
pub fn grade_names() -> Vec<&'static str> {
    GRADES.iter().map(|g| g.name).collect()
}

pub fn grade(name: &str) -> Option<SteelGrade> {
    let n = name
        .to_ascii_uppercase()
        .replace([' ', '_'], "")
        .replace("GR", "-")
        .replace("--", "-");
    GRADES.iter().copied().find(|g| g.name == n)
}

#[cfg(test)]
mod tests {
    /// EN 10025-2 and IS 2062 lower fy with thickness; the limits belong to the thinner band.
    #[test]
    fn yield_strength_falls_with_thickness() {
        let s355 = super::grade("S355").unwrap();
        assert_eq!(s355.fy_at(0.016), 355e6);
        assert_eq!(s355.fy_at(0.020), 345e6);
        assert_eq!(s355.fy_at(0.050), 335e6);
        assert_eq!(s355.at_thickness(0.12).fy, 295e6);
        let e250 = super::grade("E250").unwrap();
        assert_eq!(e250.fy_at(0.025), 240e6);
        assert_eq!(super::grade("A36").unwrap().fy_at(0.075), 250e6);
    }
}
