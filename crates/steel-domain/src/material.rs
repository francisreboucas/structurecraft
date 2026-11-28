#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SteelGrade {
    pub name: &'static str,
    /// Yield strength (Pa).
    pub fy: f64,
    /// Ultimate tensile strength (Pa).
    pub fu: f64,
    pub e: f64,
}

pub const E_STEEL: f64 = 200e9;

const GRADES: &[SteelGrade] = &[
    SteelGrade {
        name: "A36",
        fy: 250e6,
        fu: 400e6,
        e: E_STEEL,
    },
    SteelGrade {
        name: "A572-50",
        fy: 345e6,
        fu: 450e6,
        e: E_STEEL,
    },
    SteelGrade {
        name: "AR350",
        fy: 350e6,
        fu: 450e6,
        e: E_STEEL,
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
